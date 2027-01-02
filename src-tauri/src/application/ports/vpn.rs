use super::TunnelStream;
use crate::{
    domain::{
        destination::BrowserKind,
        rancher::CertificateTrust,
        secret::Secret,
        vpn::{Vpn, VpnStep, VpnSummary},
    },
    error::AppResult,
};
use async_trait::async_trait;
use futures_util::future::BoxFuture;
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

pub struct VpnRequest {
    pub vpn: Vpn,
    /// The file or the pre-shared key.
    pub key: Option<Secret>,
}

/// What a gateway presented that this computer can't check by itself.
#[derive(Debug, Clone, PartialEq)]
pub struct UnknownCertificate {
    pub host: String,
    pub fingerprint: String,
    pub issuer: String,
    pub valid_until: Option<String>,
    /// Another one was accepted before.
    pub changed: bool,
    /// What to remember when the user accepts it.
    pub trust: CertificateTrust,
}

#[derive(Clone)]
pub struct SignIn {
    pub username: String,
    pub password: Secret,
}

/// Callbacks made while a VPN connects. An error from any of them ends the attempt.
#[async_trait]
pub trait VpnObserver: Send + Sync {
    fn step(&self, step: VpnStep);
    /// Something for whoever looks into an attempt that failed. Never a secret, a name or an
    /// address, as people send these lines to others.
    fn note(&self, _line: String) {}
    /// Returns once the user accepts it. Nothing secret is sent before that.
    async fn certificate(&self, certificate: UnknownCertificate) -> AppResult<CertificateTrust>;
    /// The saved password, or what the user types. `refused` after the gateway turned the last
    /// one away.
    async fn sign_in(&self, refused: bool) -> AppResult<SignIn>;
    async fn code(&self, refused: bool, prompt: Option<String>) -> AppResult<Secret>;
    /// Opens the page in the user's own browser. Returns at once.
    fn browser(&self, url: &str) -> AppResult<()>;
}

#[async_trait]
pub trait VpnConnector: Send + Sync {
    /// Dropping the future abandons the connection.
    async fn connect(
        &self,
        request: VpnRequest,
        observer: Arc<dyn VpnObserver>,
    ) -> AppResult<Arc<dyn VpnLink>>;
}

/// A VPN that is on. Each has a network of its own, so two may use the same addresses.
#[async_trait]
pub trait VpnLink: Send + Sync {
    /// The address and networks given by the gateway.
    fn summary(&self) -> VpnSummary;
    /// How long ago anything came from the gateway.
    fn last_reply(&self) -> Option<Duration>;
    /// Opens a connection to `host`, which is looked up inside the VPN when it can.
    async fn open(&self, host: &str, port: u16) -> AppResult<TunnelStream>;
    /// The address of a name, from the VPN's name servers and then this computer's own.
    async fn look_up(&self, host: &str) -> AppResult<Ipv4Addr>;
    /// Resolves when the gateway is gone.
    async fn lost(&self);
    /// Connects again. Connections inside carry on when the gateway gives the same address,
    /// otherwise they end.
    async fn resume(&self, observer: Arc<dyn VpnObserver>) -> AppResult<()>;
    async fn close(&self);
}

/// Opens a web page in the user's own browser. Only pages over HTTPS.
pub trait WebBrowser: Send + Sync {
    fn open(&self, url: &str) -> AppResult<()>;
}

/// The programs on this computer that connect to a port of the app.
pub trait LocalPrograms: Send + Sync {
    /// `from` is the program's end of the connection, and `to` the app's.
    fn may_enter(&self, from: SocketAddr, to: SocketAddr) -> bool;
}

/// A browser window of the user's own browser, apart from their usual ones.
pub struct WindowRequest {
    /// Any that is installed when `None`.
    pub browser: Option<BrowserKind>,
    /// Keeps its sign-ins and history apart. The same one is reused the next time.
    pub profile: String,
    /// A SOCKS 5 proxy on this computer that everything goes through.
    pub proxy_port: u16,
    pub url: String,
}

#[async_trait]
pub trait BrowserWindows: Send + Sync {
    fn installed(&self) -> Vec<BrowserKind>;
    /// How long a window may take until its first page comes to the proxy.
    fn patience(&self) -> Duration {
        Duration::from_secs(30)
    }
    /// Opens a page. The future inside resolves once the browser has closed, which is at once when
    /// one with this profile was open already.
    fn open(&self, request: &WindowRequest) -> AppResult<BoxFuture<'static, ()>>;
    /// Deletes what was kept for profiles other than these.
    async fn keep_only(&self, profiles: Vec<String>);
}
