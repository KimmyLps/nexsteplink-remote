use crate::{
    domain::{
        rancher::{CertificateTrust, RancherAddress},
        secret::Secret,
    },
    error::AppResult,
};
use async_trait::async_trait;

/// How to reach one Rancher.
#[derive(Clone)]
pub struct RancherAccess {
    pub address: RancherAddress,
    pub token: Secret,
    pub trust: Option<CertificateTrust>,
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

#[async_trait]
pub trait RancherApi: Send + Sync {
    /// Sends one request to that address and nowhere else: redirects aren't followed. `path`
    /// begins with a slash. Any answer from Rancher is `Ok`, whatever its status.
    async fn call(&self, access: &RancherAccess, path: &str, call: ApiCall)
    -> AppResult<ApiAnswer>;
    /// What makes the certificate acceptable that Rancher presented just now, when it has this
    /// fingerprint. The token isn't sent before that is settled.
    async fn trust_for(
        &self,
        address: &RancherAddress,
        fingerprint: &str,
    ) -> Option<CertificateTrust>;
}
