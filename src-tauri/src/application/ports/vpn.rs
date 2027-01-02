use super::TunnelStream;
use crate::{
    domain::{
        ids::VpnId,
        rancher::CertificateTrust,
        secret::Secret,
        vpn::{Vpn, VpnStep, VpnSummary},
    },
    error::AppResult,
};
use async_trait::async_trait;
use std::{sync::Arc, time::Duration};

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
    /// Resolves when the gateway is gone.
    async fn lost(&self);
    /// Connects again. Connections inside carry on when the gateway gives the same address,
    /// otherwise they end.
    async fn resume(&self, observer: Arc<dyn VpnObserver>) -> AppResult<()>;
    async fn close(&self);
}

/// Opens streams through VPNs by id, turning them on first when needed.
#[async_trait]
pub trait VpnRoutes: Send + Sync {
    async fn open(&self, vpn: VpnId, host: &str, port: u16) -> AppResult<TunnelStream>;
}

/// Opens a web page in the user's own browser.
pub trait WebBrowser: Send + Sync {
    fn open(&self, url: &str) -> AppResult<()>;
}
