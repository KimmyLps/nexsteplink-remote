use super::{auth, ssh_error, timed_out, transport::RusshTransport};
use crate::{
    application::ports::{
        ConnectObserver, ConnectRequest, SshConnector, SshTransport, TunnelStream,
    },
    domain::{connection::ConnectionState, host_trust::PresentedKey},
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use russh::{
    Channel, Preferred,
    client::{self, ChannelOpenHandle, Msg, Session},
    keys::{Algorithm, HashAlg, PublicKeyOrCertificate},
};
use std::{
    borrow::Cow,
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tokio::{
    net::{TcpStream, lookup_host},
    sync::mpsc,
};
use tokio_util::sync::{CancellationToken, DropGuard};

pub struct RusshConnector;

/// Ports the server listens on for us, and where their connections go.
pub(super) type Forwards = Arc<Mutex<HashMap<u32, mpsc::Sender<TunnelStream>>>>;

/// Receives callbacks from the SSH event loop.
pub(super) struct Handler {
    observer: Arc<dyn ConnectObserver>,
    /// Why the host was refused. `russh` may report only that the connection ended.
    refusal: Arc<Mutex<Option<AppError>>>,
    forwards: Forwards,
    /// Dropped with the event loop, which signals that the transport is gone.
    _closed: DropGuard,
}

impl client::Handler for Handler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        presented: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let result = match presented {
            PublicKeyOrCertificate::PublicKey { key, .. } => match key.to_bytes() {
                Ok(public_key) => {
                    self.observer
                        .verify_host_key(PresentedKey {
                            algorithm: key.algorithm().to_string(),
                            fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
                            public_key,
                        })
                        .await
                }
                Err(_) => Err(AppError::new(
                    ErrorCode::SshProtocol,
                    "The server's key couldn't be read.",
                )),
            },
            // Never requested, so a server that sends one is misbehaving.
            PublicKeyOrCertificate::Certificate(_) => Err(AppError::new(
                ErrorCode::SshProtocol,
                "The server identified itself in an unsupported way.",
            )),
        };
        match result {
            Ok(()) => Ok(true),
            Err(error) => {
                *self.refusal.lock().unwrap_or_else(PoisonError::into_inner) = Some(error);
                Ok(false)
            }
        }
    }

    /// Only ports we asked for are answered. Dropping `reply` refuses the rest.
    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: Channel<Msg>,
        _connected_address: &str,
        connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let sender = self
            .forwards
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&connected_port)
            .cloned();
        if let Some(sender) = sender
            && let Ok(place) = sender.try_reserve()
        {
            reply.accept().await;
            place.send(Box::new(channel.into_stream()));
        }
        Ok(())
    }
}

/// Puts algorithms already trusted for this host first, so a server with several keys
/// presents the one we know.
fn preferred(known: &[String]) -> Preferred {
    let mut preferred = Preferred::default();
    let is_known = |algorithm: &Algorithm| {
        known.iter().any(|name| match algorithm {
            Algorithm::Rsa { .. } => name.contains("rsa"),
            other => *name == other.to_string(),
        })
    };
    let (mut first, rest): (Vec<_>, Vec<_>) = preferred.key.iter().cloned().partition(is_known);
    first.extend(rest);
    preferred.key = Cow::Owned(first);
    preferred
}

async fn dial(addresses: Vec<SocketAddr>, timeout: Duration) -> AppResult<TcpStream> {
    let attempt = async {
        for address in addresses {
            match TcpStream::connect(address).await {
                Ok(stream) => return Some(stream),
                Err(error) => tracing::debug!(kind = ?error.kind(), "address unreachable"),
            }
        }
        None
    };
    tokio::time::timeout(timeout, attempt)
        .await
        .map_err(|_| timed_out())?
        .ok_or_else(|| {
            AppError::new(
                ErrorCode::SshUnreachable,
                "The server refused the connection or can't be reached on this port.",
            )
        })
}

async fn direct(
    request: &ConnectRequest,
    observer: &dyn ConnectObserver,
) -> AppResult<TunnelStream> {
    observer.state(ConnectionState::Resolving)?;
    let lookup = lookup_host((request.hostname.as_str(), request.port));
    let addresses: Vec<SocketAddr> = match tokio::time::timeout(request.timeout, lookup).await {
        Err(_) => return Err(timed_out()),
        Ok(Ok(addresses)) => addresses.collect(),
        Ok(Err(_)) => vec![],
    };
    if addresses.is_empty() {
        return Err(AppError::new(
            ErrorCode::SshDnsFailed,
            "No server was found with this hostname.",
        ));
    }
    observer.state(ConnectionState::Connecting)?;
    let stream = dial(addresses, request.timeout).await?;
    let _ = stream.set_nodelay(true);
    Ok(Box::new(stream))
}

/// The SSH connection inside is encrypted end to end, so the jump server can't read it.
async fn through(via: &dyn SshTransport, request: &ConnectRequest) -> AppResult<TunnelStream> {
    let opening = via.connect_to(&request.hostname, request.port);
    let opened = tokio::time::timeout(request.timeout, opening)
        .await
        .map_err(|_| timed_out())?;
    opened.map_err(|error| match error.code {
        ErrorCode::TunnelForbidden => AppError::new(
            ErrorCode::SshJumpRefused,
            "The jump server doesn't allow connections through it.",
        ),
        ErrorCode::TunnelRefused => AppError::new(
            ErrorCode::SshUnreachable,
            "The jump server can't reach this server.",
        ),
        _ => error,
    })
}

#[async_trait]
impl SshConnector for RusshConnector {
    async fn connect(
        &self,
        request: ConnectRequest,
        observer: Arc<dyn ConnectObserver>,
    ) -> AppResult<Arc<dyn SshTransport>> {
        let stream = match &request.via {
            Some(via) => {
                observer.state(ConnectionState::Resolving)?;
                observer.state(ConnectionState::Connecting)?;
                through(via.as_ref(), &request).await?
            }
            None => match &request.vpn {
                Some(vpn) => {
                    observer.state(ConnectionState::Resolving)?;
                    observer.state(ConnectionState::Connecting)?;
                    let opening = vpn.open(&request.hostname, request.port);
                    tokio::time::timeout(request.timeout, opening)
                        .await
                        .map_err(|_| timed_out())??
                }
                None => direct(&request, observer.as_ref()).await?,
            },
        };

        observer.state(ConnectionState::VerifyingHost)?;
        let mut config = client::Config::default();
        config.keepalive_interval = Some(request.keepalive).filter(|interval| !interval.is_zero());
        config.preferred = preferred(&request.known_algorithms);
        let refusal = Arc::new(Mutex::new(None));
        let closed = CancellationToken::new();
        let forwards = Forwards::default();
        let handler = Handler {
            observer: observer.clone(),
            refusal: refusal.clone(),
            forwards: forwards.clone(),
            _closed: closed.clone().drop_guard(),
        };
        let connecting = client::connect_stream(Arc::new(config), stream, handler);
        let connected = tokio::time::timeout(request.timeout, connecting)
            .await
            .map_err(|_| timed_out())?;
        if let Some(error) = refusal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            return Err(error);
        }
        let mut handle = connected.map_err(ssh_error)?;

        observer.state(ConnectionState::Authenticating)?;
        // Only now, so the user is never asked for a secret on behalf of an unverified server.
        let credentials = auth::prepare(request.auth).await?;
        auth::authenticate(
            &mut handle,
            &request.username,
            credentials,
            observer.as_ref(),
            request.timeout,
        )
        .await?;
        Ok(Arc::new(RusshTransport::new(
            handle,
            closed,
            forwards,
            request.timeout,
        )))
    }
}
