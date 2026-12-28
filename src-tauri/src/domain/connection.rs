use super::server::{AuthMethod, ServerProfile};
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ConnectionState {
    Resolving,
    Connecting,
    VerifyingHost,
    Authenticating,
    Ready,
    Closed,
}

/// Two sessions may share a transport only when every field matches.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConnectionKey {
    server_id: String,
    hostname: String,
    port: u16,
    username: String,
    auth_method: AuthMethod,
    credential_ref: Option<String>,
    identity_path: Option<String>,
}

impl From<&ServerProfile> for ConnectionKey {
    fn from(server: &ServerProfile) -> Self {
        Self {
            server_id: server.id.clone(),
            hostname: server.hostname.clone(),
            port: server.port,
            username: server.username.clone(),
            auth_method: server.auth_method,
            credential_ref: server.credential_ref.clone(),
            identity_path: server.identity_path.clone(),
        }
    }
}
