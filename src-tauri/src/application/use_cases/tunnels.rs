//! Saved SSH tunnels: ports that lead through a server, kept open until the user stops them.

use super::{
    connections::{ConnectionService, ManagedConnection, OpenRequest, lock},
    destinations::arrival,
};
use crate::{
    application::{
        lifecycle::Lifecycle,
        ports::{LocalPrograms, TunnelRepository, TunnelStream},
    },
    domain::{
        ids::{AttemptId, ServerId, TunnelId},
        secret::Secret,
        tunnel::*,
    },
    error::{AppError, AppResult, ErrorCode, ErrorDetails},
    events::{EventBody, EventBus},
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    net::{Ipv4Addr, Ipv6Addr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

const MAX_STREAMS: usize = 256;
const RETRY_SECONDS: [u64; 5] = [1, 2, 5, 10, 30];
const COPY_BYTES: usize = 64 * 1024;
const PROXY_TIMEOUT: Duration = Duration::from_secs(10);
const DIAL_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TunnelStart {
    pub tunnel_id: TunnelId,
    pub attempt_id: AttemptId,
    /// Typed just now by the user; otherwise the vault is used.
    pub secret: Option<Secret>,
    pub remember: bool,
}

struct Active {
    server_id: ServerId,
    status: TunnelStatus,
    cancel: CancellationToken,
}

pub struct TunnelService {
    repository: Arc<dyn TunnelRepository>,
    connections: Arc<ConnectionService>,
    programs: Arc<dyn LocalPrograms>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    /// Tunnels that are running or have failed.
    active: Mutex<HashMap<TunnelId, Active>>,
}

/// Where a tunnel's connections come from.
enum Entrance {
    Here(TcpListener),
    /// The server's port has to be asked for again on every new connection to it.
    Server,
}

impl TunnelService {
    pub fn new(
        repository: Arc<dyn TunnelRepository>,
        connections: Arc<ConnectionService>,
        programs: Arc<dyn LocalPrograms>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
    ) -> Arc<Self> {
        Arc::new(Self {
            repository,
            connections,
            programs,
            events,
            lifecycle,
            active: Mutex::default(),
        })
    }

    pub async fn list(&self) -> AppResult<Vec<Tunnel>> {
        self.repository.list().await
    }

    /// Tunnels that aren't here are off.
    pub fn statuses(&self) -> Vec<TunnelStatus> {
        lock(&self.active)
            .values()
            .map(|active| active.status.clone())
            .collect()
    }

    /// A running tunnel stops when the change affects where it leads.
    pub async fn save(&self, id: Option<TunnelId>, input: TunnelInput) -> AppResult<Tunnel> {
        let content = input.validated()?;
        let moved = match id {
            None => false,
            Some(id) => {
                let old = self.repository.get(id).await?.content;
                let place = |tunnel: &TunnelInput| {
                    let route = &tunnel.route;
                    (
                        tunnel.server_id,
                        route.kind,
                        route.listen_port,
                        route.target.clone(),
                    )
                };
                place(&old) != place(&content)
            }
        };
        let tunnel = Tunnel {
            id: id.unwrap_or_else(TunnelId::new),
            content,
        };
        self.repository.save(&tunnel).await?;
        if moved {
            self.stop(tunnel.id);
        }
        Ok(tunnel)
    }

    pub async fn delete(&self, id: TunnelId) -> AppResult<()> {
        self.repository.delete(id).await?;
        self.stop(id);
        Ok(())
    }

    /// Safe to call for a tunnel that is already off.
    pub fn stop(&self, id: TunnelId) {
        let active = lock(&self.active).remove(&id);
        if let Some(active) = active {
            active.cancel.cancel();
            self.events.publish(EventBody::TunnelUpdated(off(id)));
        }
    }

    pub fn stop_server(&self, server_id: ServerId) {
        let ids: Vec<_> = lock(&self.active)
            .iter()
            .filter(|(_, active)| active.server_id == server_id)
            .map(|(id, _)| *id)
            .collect();
        ids.into_iter().for_each(|id| self.stop(id));
    }

    /// Returns once the tunnel is on. An error that asks the user something leaves it off.
    pub async fn start(self: &Arc<Self>, request: TunnelStart) -> AppResult<()> {
        let tunnel = self.repository.get(request.tunnel_id).await?;
        let Some(cancel) = self.begin(&tunnel)? else {
            return Ok(());
        };
        let open = OpenRequest {
            server_id: tunnel.content.server_id,
            attempt_id: request.attempt_id,
            secret: request.secret,
            secret_for: None,
            remember: request.remember,
        };
        let opened = async {
            let entrance = self.entrance(&tunnel).await?;
            let connection = self.connections.acquire(open).await?;
            let incoming = incoming(&tunnel, &connection).await?;
            Ok::<_, AppError>((entrance, connection, incoming))
        };
        let opened = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(AppError::cancelled()),
            opened = opened => opened,
        };
        match opened {
            Ok((entrance, connection, incoming)) => {
                self.keep(tunnel, entrance, Some((connection, incoming)), cancel);
                Ok(())
            }
            Err(error) => {
                let asks = matches!(
                    error.code,
                    ErrorCode::SshCredentialRequired
                        | ErrorCode::SshHostKeyUnknown
                        | ErrorCode::Cancelled
                );
                if asks {
                    self.stop(tunnel.id);
                } else {
                    self.fail(tunnel.id, &cancel, error.clone());
                }
                Err(error)
            }
        }
    }

    /// Starts the tunnels meant to run whenever the app does. Nobody is asked anything.
    pub async fn start_with_app(self: &Arc<Self>) {
        let tunnels = match self.repository.list().await {
            Ok(tunnels) => tunnels,
            Err(error) => {
                tracing::warn!(code = ?error.code, "saved tunnels could not be read");
                return;
            }
        };
        for tunnel in tunnels {
            if !tunnel.content.start_with_app {
                continue;
            }
            let Ok(Some(cancel)) = self.begin(&tunnel) else {
                continue;
            };
            match self.entrance(&tunnel).await {
                Ok(entrance) => self.keep(tunnel, entrance, None, cancel),
                Err(error) => self.fail(tunnel.id, &cancel, error),
            }
        }
    }

    async fn entrance(&self, tunnel: &Tunnel) -> AppResult<Entrance> {
        let route = &tunnel.content.route;
        if route.kind == TunnelKind::Remote {
            return Ok(Entrance::Server);
        }
        let address = (Ipv4Addr::LOCALHOST, route.listen_port);
        let mut bound = TcpListener::bind(address).await;
        // The same tunnel may have been stopped just now and still be letting go of its port.
        for _ in 0..4 {
            if bound.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            bound = TcpListener::bind(address).await;
        }
        match bound {
            Ok(listener) => Ok(Entrance::Here(listener)),
            Err(error) => {
                tracing::debug!(kind = ?error.kind(), "tunnel port unavailable");
                let message = "Another program on this computer already uses this port.";
                let error = AppError::new(ErrorCode::TunnelPortInUse, message);
                let saved = self.repository.list().await.unwrap_or_default();
                let ports = saved
                    .iter()
                    .filter(|other| {
                        other.id != tunnel.id && other.content.route.kind != TunnelKind::Remote
                    })
                    .map(|other| other.content.route.listen_port)
                    .collect::<Vec<_>>();
                Err(match free_port(route.listen_port, &ports).await {
                    Some(port) => error.with_details(ErrorDetails::FreePort { port }),
                    None => error,
                })
            }
        }
    }

    /// Reserves the tunnel. `None` when it is already running.
    fn begin(&self, tunnel: &Tunnel) -> AppResult<Option<CancellationToken>> {
        self.lifecycle.ensure_running()?;
        let status = TunnelStatus {
            state: TunnelState::Starting,
            ..off(tunnel.id)
        };
        let cancel = self.lifecycle.child_token();
        {
            let mut active = lock(&self.active);
            if active
                .get(&tunnel.id)
                .is_some_and(|other| other.status.state != TunnelState::Failed)
            {
                return Ok(None);
            }
            active.insert(
                tunnel.id,
                Active {
                    server_id: tunnel.content.server_id,
                    status: status.clone(),
                    cancel: cancel.clone(),
                },
            );
        }
        self.events.publish(EventBody::TunnelUpdated(status));
        Ok(Some(cancel))
    }

    /// Changes the status of a run that hasn't been stopped or replaced.
    fn update(
        &self,
        id: TunnelId,
        cancel: &CancellationToken,
        change: impl FnOnce(&mut TunnelStatus),
    ) {
        let status = {
            let mut active = lock(&self.active);
            // `stop` cancels after removing, so a cancelled run never owns the entry.
            let Some(active) = active.get_mut(&id).filter(|_| !cancel.is_cancelled()) else {
                return;
            };
            change(&mut active.status);
            active.status.clone()
        };
        self.events.publish(EventBody::TunnelUpdated(status));
    }

    fn fail(&self, id: TunnelId, cancel: &CancellationToken, error: AppError) {
        self.update(id, cancel, |status| {
            status.state = TunnelState::Failed;
            status.connections = 0;
            status.error = Some(error);
        });
    }

    /// Runs the tunnel until it is stopped, and makes its connection again whenever it drops.
    fn keep(
        self: &Arc<Self>,
        tunnel: Tunnel,
        entrance: Entrance,
        mut opened: Option<(Arc<ManagedConnection>, Incoming)>,
        cancel: CancellationToken,
    ) {
        let service = self.clone();
        self.lifecycle.spawn(async move {
            let mut failures = 0;
            loop {
                let (connection, incoming) = match opened.take() {
                    Some(opened) => opened,
                    None => {
                        let work = service.reopen(&tunnel);
                        let result = tokio::select! {
                            biased;
                            () = cancel.cancelled() => return,
                            result = work => result,
                        };
                        match result {
                            Ok(opened) => opened,
                            // A server that is restarting refuses for a while, and so does a
                            // port it hasn't let go of yet.
                            Err(error)
                                if error.retryable
                                    || (failures > 0
                                        && error.code == ErrorCode::TunnelPortInUse) =>
                            {
                                let seconds = RETRY_SECONDS[failures.min(RETRY_SECONDS.len() - 1)];
                                failures += 1;
                                service.update(tunnel.id, &cancel, |status| {
                                    status.state = TunnelState::Retrying;
                                    status.error = Some(error);
                                });
                                tokio::select! {
                                    () = cancel.cancelled() => return,
                                    () = tokio::time::sleep(Duration::from_secs(seconds)) => {}
                                }
                                continue;
                            }
                            Err(error) => return service.fail(tunnel.id, &cancel, error),
                        }
                    }
                };
                failures = 1;
                service.update(tunnel.id, &cancel, |status| {
                    status.state = TunnelState::On;
                    status.error = None;
                });
                service
                    .serve(&tunnel, &entrance, &connection, incoming, &cancel)
                    .await;
                if tunnel.content.route.kind == TunnelKind::Remote {
                    let port = tunnel.content.route.listen_port;
                    connection.transport.stop_listening(port).await;
                }
                if cancel.is_cancelled() {
                    return;
                }
                service.update(tunnel.id, &cancel, |status| {
                    status.state = TunnelState::Retrying;
                    status.connections = 0;
                    status.error = Some(AppError::new(
                        ErrorCode::SshConnectionLost,
                        "The connection to the server was lost.",
                    ));
                });
            }
        });
    }

    async fn reopen(&self, tunnel: &Tunnel) -> AppResult<(Arc<ManagedConnection>, Incoming)> {
        let connection = self
            .connections
            .acquire_quietly(tunnel.content.server_id)
            .await?;
        let incoming = incoming(tunnel, &connection).await?;
        Ok((connection, incoming))
    }

    /// Carries connections until the tunnel is stopped or the server is gone.
    async fn serve(
        self: &Arc<Self>,
        tunnel: &Tunnel,
        entrance: &Entrance,
        connection: &Arc<ManagedConnection>,
        mut incoming: Incoming,
        cancel: &CancellationToken,
    ) {
        // Dropped on return, which ends every connection still open.
        let mut streams = JoinSet::new();
        let arrival = async |incoming: &mut Incoming| match entrance {
            Entrance::Here(listener) => match arrival(listener, &*self.programs).await {
                Ok(stream) => {
                    let _ = stream.set_nodelay(true);
                    Some(Box::new(stream) as TunnelStream)
                }
                Err(error) => {
                    tracing::warn!(kind = ?error.kind(), "tunnel could not accept a connection");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    None
                }
            },
            Entrance::Server => match incoming {
                Some(incoming) => match incoming.recv().await {
                    Some(stream) => Some(stream),
                    None => std::future::pending().await,
                },
                None => std::future::pending().await,
            },
        };
        loop {
            let has_streams = !streams.is_empty();
            tokio::select! {
                biased;
                () = cancel.cancelled() => return,
                () = connection.transport.closed() => return,
                Some(ended) = streams.join_next(), if has_streams => {
                    let problem = match ended {
                        Ok(Err(error)) => Some(error),
                        _ => None,
                    };
                    let open = streams.len();
                    self.update(tunnel.id, cancel, |status| {
                        status.connections = open;
                        if problem.is_some() {
                            status.error = problem;
                        }
                    });
                }
                stream = arrival(&mut incoming), if streams.len() < MAX_STREAMS => {
                    let Some(stream) = stream else { continue };
                    streams.spawn(carry(stream, tunnel.content.route.clone(), connection.clone()));
                    let open = streams.len();
                    self.update(tunnel.id, cancel, |status| {
                        status.connections = open;
                        status.error = None;
                    });
                }
            }
        }
    }
}

type Incoming = Option<mpsc::Receiver<TunnelStream>>;

fn off(id: TunnelId) -> TunnelStatus {
    TunnelStatus {
        tunnel_id: id,
        state: TunnelState::Off,
        connections: 0,
        error: None,
    }
}

/// The next port up that a program without special rights can use and no other tunnel has.
async fn free_port(taken: u16, saved: &[u16]) -> Option<u16> {
    for port in (taken.max(1023).checked_add(1)?..=u16::MAX).take(100) {
        if !saved.contains(&port) && TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.is_ok() {
            return Some(port);
        }
    }
    None
}

async fn incoming(tunnel: &Tunnel, connection: &ManagedConnection) -> AppResult<Incoming> {
    let route = &tunnel.content.route;
    match route.kind {
        TunnelKind::Remote => connection
            .transport
            .listen(route.listen_port)
            .await
            .map(Some),
        TunnelKind::Local | TunnelKind::Socks => Ok(None),
    }
}

/// Moves one connection's data both ways until both sides are done.
async fn carry(
    mut near: TunnelStream,
    route: TunnelRoute,
    connection: Arc<ManagedConnection>,
) -> AppResult<()> {
    let transport = &connection.transport;
    let mut far = match (route.kind, route.target) {
        (TunnelKind::Local, Some(target)) => {
            transport.connect_to(&target.host, target.port).await?
        }
        (TunnelKind::Remote, Some(target)) => {
            let dialing = TcpStream::connect((target.host.as_str(), target.port));
            let stream = match tokio::time::timeout(DIAL_TIMEOUT, dialing).await {
                Ok(Ok(stream)) => stream,
                _ => {
                    return Err(AppError::new(
                        ErrorCode::TunnelRefused,
                        "This computer can't reach the target. Check its host and port.",
                    ));
                }
            };
            let _ = stream.set_nodelay(true);
            Box::new(stream)
        }
        (TunnelKind::Socks, _) => {
            // Programs that give up or speak something else aren't the tunnel's problem.
            let Ok(Ok(target)) = tokio::time::timeout(PROXY_TIMEOUT, socks_target(&mut near)).await
            else {
                return Ok(());
            };
            let opened = transport.connect_to(&target.host, target.port).await;
            let answer = if opened.is_ok() {
                SOCKS_OK
            } else {
                SOCKS_REFUSED
            };
            if near.write_all(&socks_answer(answer)).await.is_err() {
                return Ok(());
            }
            opened?
        }
        (_, None) => return Err(AppError::internal()),
    };
    // Either side hanging up is how a connection normally ends.
    let _ =
        tokio::io::copy_bidirectional_with_sizes(&mut near, &mut far, COPY_BYTES, COPY_BYTES).await;
    Ok(())
}

const SOCKS_VERSION: u8 = 5;
pub(super) const SOCKS_OK: u8 = 0;
pub(super) const SOCKS_REFUSED: u8 = 5;
const SOCKS_BAD_COMMAND: u8 = 7;
const SOCKS_BAD_ADDRESS: u8 = 8;

/// The bound address is of no use to a program, so it is always 0.0.0.0:0.
pub(super) fn socks_answer(code: u8) -> [u8; 10] {
    [SOCKS_VERSION, code, 0, 1, 0, 0, 0, 0, 0, 0]
}

/// The server's half of a SOCKS 5 greeting (RFC 1928), without passwords: only programs on this
/// computer can get here. Names are passed on, so the server looks them up.
pub(super) async fn socks_target<S>(stream: &mut S) -> std::io::Result<TunnelTarget>
where
    S: AsyncRead + AsyncWrite + Unpin + ?Sized,
{
    let refused = || std::io::Error::from(std::io::ErrorKind::InvalidData);
    let mut head = [0; 2];
    stream.read_exact(&mut head).await?;
    if head[0] != SOCKS_VERSION {
        return Err(refused());
    }
    let mut methods = vec![0; head[1].into()];
    stream.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        stream.write_all(&[SOCKS_VERSION, 0xff]).await?;
        return Err(refused());
    }
    stream.write_all(&[SOCKS_VERSION, 0]).await?;

    let mut request = [0; 4];
    stream.read_exact(&mut request).await?;
    if request[0] != SOCKS_VERSION {
        return Err(refused());
    }
    if request[1] != 1 {
        stream.write_all(&socks_answer(SOCKS_BAD_COMMAND)).await?;
        return Err(refused());
    }
    let host = match request[3] {
        1 => {
            let mut address = [0; 4];
            stream.read_exact(&mut address).await?;
            Ipv4Addr::from(address).to_string()
        }
        3 => {
            let mut name = vec![0; stream.read_u8().await?.into()];
            stream.read_exact(&mut name).await?;
            String::from_utf8(name).map_err(|_| refused())?
        }
        4 => {
            let mut address = [0; 16];
            stream.read_exact(&mut address).await?;
            Ipv6Addr::from(address).to_string()
        }
        _ => {
            stream.write_all(&socks_answer(SOCKS_BAD_ADDRESS)).await?;
            return Err(refused());
        }
    };
    let port = stream.read_u16().await?;
    Ok(TunnelTarget { host, port })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn greet(bytes: &[u8]) -> (std::io::Result<TunnelTarget>, Vec<u8>) {
        let (mut program, mut proxy) = tokio::io::duplex(1024);
        program.write_all(bytes).await.unwrap();
        program.shutdown().await.unwrap();
        let result = socks_target(&mut proxy).await;
        drop(proxy);
        let mut answer = Vec::new();
        program.read_to_end(&mut answer).await.unwrap();
        (result, answer)
    }

    #[tokio::test]
    async fn socks_requests_are_read_or_refused() {
        let named = [&[5, 2, 2, 0, 5, 1, 0, 3, 2][..], b"db", &[0x15, 0x38]].concat();
        let (target, answer) = greet(&named).await;
        let target = target.unwrap();
        assert_eq!((target.host.as_str(), target.port), ("db", 5432));
        assert_eq!(answer, [5, 0]);

        let (target, _) = greet(&[5, 1, 0, 5, 1, 0, 1, 10, 0, 0, 4, 0, 80]).await;
        assert_eq!(target.unwrap().host, "10.0.0.4");
        // SOCKS 4, a password only, a listening request, and a greeting cut short.
        for bad in [
            &[4, 1][..],
            &[5, 1, 2],
            &[5, 1, 0, 5, 2, 0, 1, 1, 1, 1, 1, 0, 80],
            &[5, 1, 0, 5, 1],
        ] {
            assert!(greet(bad).await.0.is_err(), "{bad:?}");
        }
    }
}
