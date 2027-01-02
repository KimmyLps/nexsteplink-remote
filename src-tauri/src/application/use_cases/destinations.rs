//! Ports on this computer that lead through the app's VPNs, for programs outside the app.
//! They listen for as long as the app is open. A VPN is turned on when a program connects.

use super::{
    connections::lock,
    vpns::{Asking, VpnService},
};
use crate::{
    application::{lifecycle::Lifecycle, ports::*},
    domain::{
        destination::*,
        ids::{DestinationId, VpnId},
        tunnel::TunnelKind,
        vpn::Net,
    },
    error::{AppError, AppResult, ErrorCode},
    events::{EventBody, EventBus},
};
use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

const MAX_STREAMS: usize = 256;
const COPY_BYTES: usize = 64 * 1024;
/// How long a test waits, and how long it does for an address outside the VPN's range.
const TEST_TIME: Duration = Duration::from_secs(20);
const DOUBTFUL_TEST_TIME: Duration = Duration::from_secs(5);

struct Active {
    content: DestinationInput,
    status: DestinationStatus,
    cancel: CancellationToken,
}

pub struct DestinationService {
    repository: Arc<dyn DestinationRepository>,
    tunnels: Arc<dyn TunnelRepository>,
    vpns: Arc<VpnService>,
    programs: Arc<dyn LocalPrograms>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    /// Every destination that has a port.
    active: Mutex<HashMap<DestinationId, Active>>,
    /// One change at a time, so that two can't take the same port.
    changing: tokio::sync::Mutex<()>,
}

impl DestinationService {
    pub fn new(
        repository: Arc<dyn DestinationRepository>,
        tunnels: Arc<dyn TunnelRepository>,
        vpns: Arc<VpnService>,
        programs: Arc<dyn LocalPrograms>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
    ) -> Arc<Self> {
        Arc::new(Self {
            repository,
            tunnels,
            vpns,
            programs,
            events,
            lifecycle,
            active: Mutex::default(),
            changing: tokio::sync::Mutex::default(),
        })
    }

    pub async fn list(&self) -> AppResult<Vec<Destination>> {
        self.repository.list().await
    }

    pub async fn get(&self, id: DestinationId) -> AppResult<Destination> {
        let all = self.repository.list().await?;
        all.into_iter()
            .find(|one| one.id == id)
            .ok_or_else(|| AppError::not_found("destination"))
    }

    pub fn statuses(&self) -> Vec<DestinationStatus> {
        lock(&self.active)
            .values()
            .map(|active| active.status.clone())
            .collect()
    }

    /// Opens and closes ports until they match what is saved.
    pub async fn refresh(self: &Arc<Self>) {
        let _changing = self.changing.lock().await;
        let saved = match self.repository.list().await {
            Ok(saved) => saved,
            Err(error) => {
                tracing::warn!(code = ?error.code, "saved destinations could not be read");
                return;
            }
        };
        let is_same = |id: &DestinationId, active: &Active| {
            saved
                .iter()
                .any(|one| one.id == *id && active.content.leads_like(&one.content))
        };
        let old: Vec<_> = lock(&self.active)
            .iter()
            .filter(|(id, active)| !is_same(id, active))
            .map(|(id, _)| *id)
            .collect();
        old.into_iter().for_each(|id| self.close(id));
        for destination in saved {
            self.open(&destination).await;
        }
    }

    /// Also brings back one that was deleted, when it is given the same id.
    pub async fn save(
        self: &Arc<Self>,
        id: Option<DestinationId>,
        input: DestinationInput,
    ) -> AppResult<Destination> {
        let content = input.validated()?;
        let _changing = self.changing.lock().await;
        for other in self.repository.list().await? {
            if Some(other.id) == id {
                continue;
            }
            let other = other.content;
            if other.name.to_lowercase() == content.name.to_lowercase() {
                let message = "There is already a destination with this name.";
                return Err(AppError::new(ErrorCode::Conflict, message));
            }
            let place =
                |one: &DestinationInput| (one.vpn_id, one.host.clone(), one.port, one.url.clone());
            if place(&other) == place(&content) {
                return Err(AppError::validation(
                    "This address is already in the list, with the same VPN.",
                ));
            }
        }
        if let Some(port) = content.local_port
            && self.used_ports(id).await?.contains(&port)
        {
            return Err(AppError::new(
                ErrorCode::TunnelPortInUse,
                "Another destination or tunnel already uses this port.",
            ));
        }
        let destination = Destination {
            id: id.unwrap_or_else(DestinationId::new),
            content,
        };
        self.repository.save(&destination).await?;
        let is_same = lock(&self.active)
            .get(&destination.id)
            .is_some_and(|active| {
                active.content.leads_like(&destination.content) && !active.status.is_taken
            });
        if !is_same {
            self.close(destination.id);
            self.open(&destination).await;
        }
        Ok(destination)
    }

    pub async fn delete(&self, id: DestinationId) -> AppResult<()> {
        let _changing = self.changing.lock().await;
        self.repository.delete(id).await?;
        self.close(id);
        Ok(())
    }

    /// Tries again to get a port that another program held.
    pub async fn retry(self: &Arc<Self>, id: DestinationId) -> AppResult<()> {
        let destination = self.get(id).await?;
        let _changing = self.changing.lock().await;
        let is_taken = lock(&self.active)
            .get(&id)
            .is_none_or(|active| active.status.is_taken);
        if is_taken {
            self.close(id);
            self.open(&destination).await;
        }
        Ok(())
    }

    /// A port on this computer that is free for a program to use instead of `port`.
    pub async fn suggest_port(&self, port: u16, except: Option<DestinationId>) -> AppResult<u16> {
        let used = self.used_ports(except).await?;
        let first = usual_port(port);
        for port in (first..=u16::MAX).chain(FIRST_PORT..first) {
            if !used.contains(&port) && TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.is_ok()
            {
                return Ok(port);
            }
        }
        Ok(first)
    }

    async fn used_ports(&self, except: Option<DestinationId>) -> AppResult<Vec<u16>> {
        let destinations = self.repository.list().await?;
        let others = destinations.iter().filter(|one| Some(one.id) != except);
        let mut ports: Vec<_> = others.filter_map(|one| one.content.local_port).collect();
        let tunnels = self.tunnels.list().await?;
        let here = tunnels
            .iter()
            .map(|tunnel| &tunnel.content.route)
            .filter(|route| route.kind != TunnelKind::Remote);
        ports.extend(here.map(|route| route.listen_port));
        Ok(ports)
    }

    /// Looks whether the place can be reached, without turning anything on.
    pub async fn test(&self, id: DestinationId) -> AppResult<DestinationTest> {
        let DestinationInput {
            host, port, vpn_id, ..
        } = self.get(id).await?.content;
        let Some(link) = self.vpns.current(vpn_id) else {
            return Ok(DestinationTest::VpnOff);
        };
        // A gateway doesn't always tell everything it leads to, so this only says what to expect.
        let networks = link.summary().networks;
        let is_outside = !networks.is_empty()
            && host.parse().is_ok_and(|address| {
                !networks
                    .iter()
                    .any(|net| net.parse::<Net>().is_ok_and(|net| net.contains(address)))
            });
        let patience = if is_outside {
            DOUBTFUL_TEST_TIME
        } else {
            TEST_TIME
        };
        let opened = tokio::time::timeout(patience, link.open(&host, port)).await;
        let code = match opened {
            Ok(Ok(_)) => return Ok(DestinationTest::Reached),
            Ok(Err(error)) => error.code,
            Err(_) => ErrorCode::SshTimeout,
        };
        Ok(match code {
            ErrorCode::VpnUnreachable => DestinationTest::VpnOff,
            ErrorCode::SshDnsFailed => DestinationTest::UnknownName,
            ErrorCode::VpnNoRoute => DestinationTest::NoRoute,
            _ if is_outside => DestinationTest::NoRoute,
            ErrorCode::SshUnreachable => DestinationTest::Refused,
            _ => DestinationTest::NoAnswer,
        })
    }

    /* Ports */

    fn close(&self, id: DestinationId) {
        let active = lock(&self.active).remove(&id);
        if let Some(active) = active {
            active.cancel.cancel();
        }
    }

    /// Does nothing when it is open already.
    async fn open(self: &Arc<Self>, destination: &Destination) {
        let (id, content) = (destination.id, destination.content.clone());
        let Some(port) = content.local_port else {
            return;
        };
        if self.lifecycle.ensure_running().is_err() || lock(&self.active).contains_key(&id) {
            return;
        }
        let listener = listen(port).await;
        let status = DestinationStatus {
            destination_id: id,
            connections: 0,
            is_taken: listener.is_none(),
            wants_sign_in: false,
            is_kept_off: false,
        };
        let cancel = self.lifecycle.child_token();
        let active = Active {
            content: content.clone(),
            status: status.clone(),
            cancel: cancel.clone(),
        };
        lock(&self.active).insert(id, active);
        self.events.publish(EventBody::DestinationUpdated(status));
        if let Some(listener) = listener {
            let service = self.clone();
            self.lifecycle
                .spawn(async move { service.serve(id, content, listener, cancel).await });
        }
    }

    fn update(
        &self,
        id: DestinationId,
        cancel: &CancellationToken,
        change: impl FnOnce(&mut DestinationStatus),
    ) {
        let status = {
            let mut active = lock(&self.active);
            // `close` cancels after removing, so a cancelled run never owns the entry.
            let Some(active) = active.get_mut(&id).filter(|_| !cancel.is_cancelled()) else {
                return;
            };
            let before = active.status.clone();
            change(&mut active.status);
            if active.status == before {
                return;
            }
            active.status.clone()
        };
        self.events.publish(EventBody::DestinationUpdated(status));
    }

    async fn serve(
        self: Arc<Self>,
        id: DestinationId,
        content: DestinationInput,
        listener: TcpListener,
        cancel: CancellationToken,
    ) {
        // Dropped on return, which ends every connection still open.
        let mut streams = JoinSet::new();
        loop {
            let has_streams = !streams.is_empty();
            tokio::select! {
                biased;
                () = cancel.cancelled() => return,
                Some(_) = streams.join_next(), if has_streams => {}
                arrived = arrival(&listener, &*self.programs), if streams.len() < MAX_STREAMS => match arrived {
                    Ok(near) => {
                        let (service, cancel) = (self.clone(), cancel.clone());
                        let (vpn, host) = (content.vpn_id, content.host.clone());
                        let port = content.port;
                        streams.spawn(async move {
                            service.carry(id, near, vpn, (&host, port), &cancel).await;
                        });
                    }
                    Err(error) => {
                        tracing::warn!(kind = ?error.kind(), "a port could not accept a connection");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                },
            }
        }
    }

    /// Closing the connection is all a program can be told when something is wrong.
    async fn carry(
        &self,
        id: DestinationId,
        mut near: TcpStream,
        vpn: VpnId,
        (host, port): (&str, u16),
        cancel: &CancellationToken,
    ) {
        let _ = near.set_nodelay(true);
        self.update(id, cancel, |status| status.wants_sign_in = false);
        let link = self.vpns.ensure(vpn, Asking::Program).await;
        let why = link.as_ref().err().map(|error| error.code);
        self.update(id, cancel, |status| {
            status.wants_sign_in = why == Some(ErrorCode::VpnSignInNeeded);
            status.is_kept_off = why == Some(ErrorCode::VpnOff);
        });
        let far = match link {
            Ok(link) => link.open(host, port).await,
            Err(error) => Err(error),
        };
        let mut far = match far {
            Ok(far) => far,
            Err(error) => {
                tracing::info!(code = ?error.code, "a program was turned away");
                return;
            }
        };
        self.update(id, cancel, |status| status.connections += 1);
        let _ =
            tokio::io::copy_bidirectional_with_sizes(&mut near, &mut far, COPY_BYTES, COPY_BYTES)
                .await;
        self.update(id, cancel, |status| {
            status.connections = status.connections.saturating_sub(1);
        });
    }
}

/// The next connection from a program that may use the app's ports. Others are closed at once.
pub(super) async fn arrival(
    listener: &TcpListener,
    programs: &dyn LocalPrograms,
) -> std::io::Result<TcpStream> {
    loop {
        let (stream, from) = listener.accept().await?;
        if programs.may_enter(from, stream.local_addr()?) {
            return Ok(stream);
        }
        tracing::warn!("another user of this computer tried to use a port of the app");
    }
}

/// `None` when another program holds the port. Only this computer can connect to it.
pub(super) async fn listen(port: u16) -> Option<TcpListener> {
    for _ in 0..5 {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Ok(listener) => return Some(listener),
            // It may have been closed here just now.
            Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
        }
    }
    tracing::debug!("a port is held by another program");
    None
}
