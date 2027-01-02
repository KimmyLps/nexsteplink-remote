use super::{Shell, TerminalSize, VpnLink};
use crate::{
    domain::{
        ids::VpnId,
        rancher::{CertificateTrust, RancherAddress},
        secret::Secret,
    },
    error::AppResult,
};
use async_trait::async_trait;
use std::sync::Arc;

/// How to reach one Rancher.
#[derive(Clone)]
pub struct RancherAccess {
    pub address: RancherAddress,
    pub token: Secret,
    pub trust: Option<CertificateTrust>,
    /// The VPN to go through.
    pub vpn: Option<(VpnId, Arc<dyn VpnLink>)>,
}

pub enum ApiCall {
    Get,
    /// A change that lists its steps, some of which only check what is there.
    JsonPatch(serde_json::Value),
    MergePatch(serde_json::Value),
}

pub struct ApiAnswer {
    pub status: u16,
    pub body: Vec<u8>,
}

/// What came of asking for a shell in a container.
pub enum PodShellAnswer {
    Open(Shell),
    /// The shell never started, with what Kubernetes or Rancher says about it.
    Refused(ApiAnswer),
}

#[async_trait]
pub trait RancherApi: Send + Sync {
    /// Sends one request to that address and nowhere else: redirects aren't followed. `path`
    /// begins with a slash. Any answer from Rancher is `Ok`, whatever its status.
    async fn call(&self, access: &RancherAccess, path: &str, call: ApiCall)
    -> AppResult<ApiAnswer>;
    /// Runs the command in `path` with a terminal of this size. It counts as open once it has written
    /// something, because a container without a shell only says so after the connection is there.
    async fn open_shell(
        &self,
        access: &RancherAccess,
        path: &str,
        size: TerminalSize,
    ) -> AppResult<PodShellAnswer>;
    /// What makes the certificate acceptable that Rancher presented just now, when it has this
    /// fingerprint. The token isn't sent before that is settled.
    async fn trust_for(
        &self,
        access: &RancherAccess,
        fingerprint: &str,
    ) -> Option<CertificateTrust>;
}
