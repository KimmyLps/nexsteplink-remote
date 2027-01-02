//! VPN clients that run inside the app. Each protocol only moves packets; `stack` turns them
//! into connections.

mod crypto;
mod forti_ssl;
mod gateway;
mod ike;
mod openvpn;
mod stack;
mod wireguard;

use crate::{
    application::ports::{TunnelStream, VpnConnector, VpnLink, VpnObserver, VpnRequest},
    domain::vpn::{Net, VpnKind, VpnSummary},
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use stack::{Settings, Stack, Wires};
use std::{
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

/// How long a gateway may take to answer.
const ANSWER: Duration = Duration::from_secs(10);
/// How long saying goodbye may take.
const GOODBYE: Duration = Duration::from_secs(2);
/// Packets waiting in each direction.
const QUEUE: usize = 256;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One connection to a gateway, ready to move packets.
struct Carrier {
    settings: Settings,
    networks: Vec<Net>,
    /// Only these can be reached. Elsewhere the gateway decides.
    strict: bool,
    wires: Wires,
    line: Arc<Line>,
}

/// The state of the tasks behind a carrier.
struct Line {
    /// Cancelled to ask the tasks to say goodbye and stop.
    close: CancellationToken,
    /// Cancelled by the tasks when the gateway is gone.
    gone: CancellationToken,
    heard: Mutex<Instant>,
    tasks: TaskTracker,
}

impl Line {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            close: CancellationToken::new(),
            gone: CancellationToken::new(),
            heard: Mutex::new(Instant::now()),
            tasks: TaskTracker::new(),
        })
    }

    /// Something came from the gateway.
    fn hear(&self) {
        *lock(&self.heard) = Instant::now();
    }

    fn silence(&self) -> Duration {
        lock(&self.heard).elapsed()
    }

    /// Runs until the work ends by itself, which means that the gateway is gone.
    fn run(self: &Arc<Self>, work: impl Future<Output = ()> + Send + 'static) {
        let line = self.clone();
        self.tasks.spawn(async move {
            let _gone = line.gone.clone().drop_guard();
            work.await;
        });
    }

    async fn stop(&self) {
        self.close.cancel();
        self.tasks.close();
        let _ = tokio::time::timeout(GOODBYE, self.tasks.wait()).await;
    }
}

/// How one kind of VPN connects. It remembers what the gateway needs to take it back.
#[async_trait]
trait Dialer: Send + Sync {
    async fn dial(&self, observer: &dyn VpnObserver) -> AppResult<Carrier>;
}

struct Link {
    dialer: Box<dyn Dialer>,
    stack: Stack,
    current: Mutex<Current>,
}

struct Current {
    settings: Settings,
    networks: Vec<Net>,
    strict: bool,
    line: Arc<Line>,
}

pub struct VpnClient;

#[async_trait]
impl VpnConnector for VpnClient {
    async fn connect(
        &self,
        request: VpnRequest,
        observer: Arc<dyn VpnObserver>,
    ) -> AppResult<Arc<dyn VpnLink>> {
        let dialer = dialer(request)?;
        let carrier = dialer.dial(&*observer).await?;
        let stack = Stack::new(&carrier.settings, carrier.wires);
        Ok(Arc::new(Link {
            dialer,
            stack,
            current: Mutex::new(Current {
                settings: carrier.settings,
                networks: carrier.networks,
                strict: carrier.strict,
                line: carrier.line,
            }),
        }))
    }
}

fn dialer(request: VpnRequest) -> AppResult<Box<dyn Dialer>> {
    let key_missing = || {
        AppError::new(
            ErrorCode::VpnKeyMissing,
            "The file or key of this VPN isn't on this computer.",
        )
    };
    Ok(match request.vpn.content.kind {
        VpnKind::Wireguard => Box::new(wireguard::Wireguard::new(
            &request.key.ok_or_else(key_missing)?,
        )?),
        VpnKind::Openvpn => Box::new(openvpn::Openvpn::new(
            &request.key.ok_or_else(key_missing)?,
            request.vpn.content.auth,
        )?),
        VpnKind::FortiSsl => Box::new(forti_ssl::FortiSsl::new(&request.vpn)),
        VpnKind::FortiIpsec => {
            if request.vpn.content.needs_key() && request.key.is_none() {
                return Err(key_missing());
            }
            Box::new(ike::Ipsec::new(request)?)
        }
    })
}

#[async_trait]
impl VpnLink for Link {
    fn summary(&self) -> VpnSummary {
        let current = lock(&self.current);
        VpnSummary {
            address: Some(current.settings.address.to_string()),
            networks: current.networks.iter().map(ToString::to_string).collect(),
            dns: current
                .settings
                .dns
                .iter()
                .map(ToString::to_string)
                .collect(),
            ..VpnSummary::default()
        }
    }

    fn last_reply(&self) -> Option<Duration> {
        Some(lock(&self.current).line.silence())
    }

    async fn open(&self, host: &str, port: u16) -> AppResult<TunnelStream> {
        if let Ok(IpAddr::V4(address)) = host.parse() {
            self.check_route(address)?;
        }
        self.stack.open(host, port).await
    }

    async fn look_up(&self, host: &str) -> AppResult<Ipv4Addr> {
        self.stack.look_up(host).await
    }

    async fn lost(&self) {
        let gone = lock(&self.current).line.gone.clone();
        gone.cancelled().await;
        self.stack.pause();
    }

    async fn resume(&self, observer: Arc<dyn VpnObserver>) -> AppResult<()> {
        let old = lock(&self.current).line.clone();
        old.stop().await;
        let carrier = self.dialer.dial(&*observer).await?;
        let same = lock(&self.current).settings == carrier.settings;
        if same {
            self.stack.resume(carrier.wires).await;
        } else {
            self.stack.restart(&carrier.settings, carrier.wires).await;
        }
        *lock(&self.current) = Current {
            settings: carrier.settings,
            networks: carrier.networks,
            strict: carrier.strict,
            line: carrier.line,
        };
        Ok(())
    }

    async fn close(&self) {
        self.stack.end();
        let line = lock(&self.current).line.clone();
        line.stop().await;
    }
}

impl Link {
    fn check_route(&self, address: Ipv4Addr) -> AppResult<()> {
        let current = lock(&self.current);
        if current.strict && !current.networks.iter().any(|net| net.contains(address)) {
            return Err(AppError::new(
                ErrorCode::VpnNoRoute,
                "This address isn't one that the VPN leads to.",
            ));
        }
        Ok(())
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        lock(&self.current).line.close.cancel();
    }
}

fn no_answer() -> AppError {
    AppError::new(ErrorCode::VpnUnreachable, "The VPN gateway didn't answer.")
}

fn failed(why: &'static str) -> AppError {
    tracing::warn!(why, "VPN protocol failure");
    AppError::new(
        ErrorCode::VpnFailed,
        "The VPN gateway answered in a way the app doesn't understand.",
    )
}

/// Every address of the gateway, IPv4 first.
async fn look_up(host: &str, port: u16) -> AppResult<Vec<std::net::SocketAddr>> {
    let found = tokio::time::timeout(ANSWER, tokio::net::lookup_host((host, port))).await;
    let mut found: Vec<_> = match found {
        Ok(Ok(found)) => found.collect(),
        _ => Vec::new(),
    };
    found.sort_by_key(|address| !address.is_ipv4());
    if found.is_empty() {
        return Err(AppError::new(
            ErrorCode::VpnUnreachable,
            "The VPN gateway's name could not be found.",
        ));
    }
    Ok(found)
}

/// A socket for talking with that address, and with others of its kind.
async fn udp_socket(towards: std::net::SocketAddr) -> AppResult<tokio::net::UdpSocket> {
    let any: std::net::SocketAddr = if towards.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
    };
    tokio::net::UdpSocket::bind(any)
        .await
        .map_err(|_| no_answer())
}
