use super::{
    ids::{ServerId, VpnId},
    server::{AuthMethod, ServerProfile},
};
use crate::error::ErrorCode;
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "status", rename_all = "camelCase")]
#[ts(export)]
pub enum ConnectionState {
    Disconnected,
    Resolving,
    Connecting,
    VerifyingHost,
    Authenticating,
    Ready,
    Closing,
    Closed,
    Failed { code: ErrorCode },
}

impl ConnectionState {
    pub fn can_become(self, next: Self) -> bool {
        use ConnectionState::*;
        matches!(
            (self, next),
            (Disconnected, Resolving)
                | (Resolving, Connecting)
                | (Connecting, VerifyingHost)
                | (VerifyingHost, Authenticating)
                | (Authenticating, Ready)
                | (Ready, Closing | Closed)
                | (Closing, Closed)
                | (
                    Disconnected | Resolving | Connecting | VerifyingHost | Authenticating,
                    Failed { .. } | Closed,
                )
        )
    }
}

/// Two sessions may share a transport only when every field matches.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConnectionKey {
    server_id: ServerId,
    hostname: String,
    port: u16,
    username: String,
    auth_method: AuthMethod,
    credential_ref: Option<String>,
    identity_path: Option<String>,
    jump_server_id: Option<ServerId>,
    vpn_id: Option<VpnId>,
}

impl From<&ServerProfile> for ConnectionKey {
    fn from(server: &ServerProfile) -> Self {
        Self {
            server_id: server.id,
            hostname: server.hostname.clone(),
            port: server.port,
            username: server.username.clone(),
            auth_method: server.auth_method,
            credential_ref: server.credential_ref.clone(),
            identity_path: server.identity_path.clone(),
            jump_server_id: server.jump_server_id,
            vpn_id: server.vpn_id,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ConnectionState::*, *};
    use proptest::prelude::*;

    const ORDER: [ConnectionState; 6] = [
        Disconnected,
        Resolving,
        Connecting,
        VerifyingHost,
        Authenticating,
        Ready,
    ];

    proptest! {
        /// No sequence of accepted transitions reaches `Ready` without verifying the host first.
        #[test]
        fn ready_always_follows_host_verification(steps in prop::collection::vec(0usize..9, 0..60)) {
            let all = [
                Disconnected, Resolving, Connecting, VerifyingHost, Authenticating, Ready, Closing, Closed,
                Failed { code: ErrorCode::Internal },
            ];
            let (mut state, mut path) = (Disconnected, vec![Disconnected]);
            for step in steps {
                if state.can_become(all[step]) {
                    state = all[step];
                    path.push(state);
                }
            }
            if path.contains(&Ready) {
                prop_assert_eq!(&path[..6], &ORDER[..]);
            }
        }
    }

    #[test]
    fn finished_states_are_final() {
        for state in [
            Closed,
            Failed {
                code: ErrorCode::Internal,
            },
        ] {
            assert!(ORDER.iter().all(|next| !state.can_become(*next)));
        }
    }
}
