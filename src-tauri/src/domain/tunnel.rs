//! Saved SSH tunnels. Whatever listens, on either side, is reachable from that machine only.

use super::{
    ids::{ServerId, TunnelId},
    required_text,
    server::canonical_hostname,
    text_enum,
};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

text_enum!(TunnelKind {
    // A port on this computer leads to a host the server can reach.
    Local => "local",
    // A port on the server leads to a host this computer can reach.
    Remote => "remote",
    // A SOCKS 5 proxy on this computer that reaches whatever the server can.
    Socks => "socks",
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TunnelInput {
    pub server_id: ServerId,
    #[serde(flatten)]
    pub route: TunnelRoute,
    pub start_with_app: bool,
}

/// What a tunnel connects, apart from the server it goes through.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TunnelRoute {
    pub name: String,
    pub kind: TunnelKind,
    /// Where it listens: on the server for a remote tunnel, otherwise on this computer.
    pub listen_port: u16,
    /// Missing for SOCKS, where each connection names its own target.
    pub target: Option<TunnelTarget>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TunnelTarget {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS, Deserialize)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Tunnel {
    pub id: TunnelId,
    #[serde(flatten)]
    pub content: TunnelInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TunnelState {
    Off,
    Starting,
    On,
    /// The connection dropped and is being made again.
    Retrying,
    Failed,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TunnelStatus {
    pub tunnel_id: TunnelId,
    pub state: TunnelState,
    /// Programs using the tunnel right now.
    pub connections: usize,
    /// Why it failed or is retrying. While on, why the last program couldn't get through.
    pub error: Option<AppError>,
}

impl TunnelInput {
    pub fn validated(mut self) -> AppResult<Self> {
        self.route = self.route.validated()?;
        Ok(self)
    }
}

impl TunnelRoute {
    pub fn validated(mut self) -> AppResult<Self> {
        let port = |label: &str, port: u16| match port {
            0 => Err(AppError::validation(format!(
                "{label} must be between 1 and 65535."
            ))),
            _ => Ok(()),
        };
        self.name = required_text("Name", &self.name, 120)?;
        port("The port to listen on", self.listen_port)?;
        self.target = match (self.kind, self.target) {
            (TunnelKind::Socks, _) => None,
            (_, Some(target)) => {
                port("The target port", target.port)?;
                Some(TunnelTarget {
                    host: canonical_hostname(&target.host)?,
                    port: target.port,
                })
            }
            (_, None) => return Err(AppError::validation("Enter where the tunnel leads.")),
        };
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(kind: TunnelKind, listen_port: u16, target: Option<(&str, u16)>) -> TunnelRoute {
        TunnelRoute {
            name: " db ".into(),
            kind,
            listen_port,
            target: target.map(|(host, port)| TunnelTarget {
                host: host.into(),
                port,
            }),
        }
    }

    #[test]
    fn routes_need_ports_and_a_target() {
        let valid = route(TunnelKind::Local, 5432, Some(("[::1]", 5432))).validated();
        let valid = valid.unwrap();
        assert_eq!(
            (valid.name.as_str(), valid.target.unwrap().host.as_str()),
            ("db", "::1")
        );
        assert!(
            route(TunnelKind::Local, 0, Some(("db", 1)))
                .validated()
                .is_err()
        );
        assert!(
            route(TunnelKind::Remote, 1, Some(("db", 0)))
                .validated()
                .is_err()
        );
        assert!(
            route(TunnelKind::Local, 1, Some(("a b", 1)))
                .validated()
                .is_err()
        );
        assert!(route(TunnelKind::Local, 1, None).validated().is_err());
        let socks = route(TunnelKind::Socks, 1080, Some(("x", 1))).validated();
        assert_eq!(socks.unwrap().target, None);
    }
}
