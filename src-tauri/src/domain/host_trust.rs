use super::{
    ids::{ServerId, TrustRecordId, VpnId},
    text_enum,
};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

text_enum!(TrustStatus {
    Pending => "pending",
    Trusted => "trusted",
    Revoked => "revoked",
});

/// A host key as the server presented it during the handshake.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresentedKey {
    pub algorithm: String,
    pub fingerprint: String,
    pub public_key: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostTrustRecord {
    pub id: TrustRecordId,
    pub server_id: Option<ServerId>,
    pub hostname: String,
    pub port: u16,
    /// The VPN it is reached through. The same address behind another one is another machine.
    #[serde(default)]
    pub vpn_id: Option<VpnId>,
    pub key: PresentedKey,
    pub status: TrustStatus,
    pub first_seen_at: i64,
    pub last_verified_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HostTrustView {
    pub id: TrustRecordId,
    pub hostname: String,
    pub port: u16,
    pub vpn_id: Option<VpnId>,
    pub algorithm: String,
    pub fingerprint: String,
    pub status: TrustStatus,
    #[ts(type = "number")]
    pub first_seen_at: i64,
}

impl From<HostTrustRecord> for HostTrustView {
    fn from(record: HostTrustRecord) -> Self {
        Self {
            id: record.id,
            hostname: record.hostname,
            port: record.port,
            vpn_id: record.vpn_id,
            algorithm: record.key.algorithm,
            fingerprint: record.key.fingerprint,
            status: record.status,
            first_seen_at: record.first_seen_at,
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum TrustDecision {
    Trusted {
        record_id: TrustRecordId,
    },
    Unknown,
    /// The host is known, but by other keys.
    Changed {
        trusted_fingerprints: Vec<String>,
    },
    Revoked,
}

/// Compares full public keys. Anything other than an exact trusted match blocks the connection.
/// `records` are those of the address, however it was reached. What is known behind this VPN
/// decides; only when nothing is, a key trusted elsewhere shows that it's the same machine.
pub fn evaluate(
    records: &[HostTrustRecord],
    vpn_id: Option<VpnId>,
    presented: &PresentedKey,
) -> TrustDecision {
    let is_presented = |record: &&HostTrustRecord| record.key.public_key == presented.public_key;
    if records
        .iter()
        .filter(is_presented)
        .any(|record| record.status == TrustStatus::Revoked)
    {
        return TrustDecision::Revoked;
    }
    let trusted = || {
        records
            .iter()
            .filter(|record| record.status == TrustStatus::Trusted)
    };
    let here: Vec<_> = trusted().filter(|record| record.vpn_id == vpn_id).collect();
    let same = if here.is_empty() {
        trusted().find(is_presented)
    } else {
        here.iter().copied().find(is_presented)
    };
    match same {
        Some(record) => TrustDecision::Trusted {
            record_id: record.id,
        },
        None if here.is_empty() => TrustDecision::Unknown,
        None => TrustDecision::Changed {
            trusted_fingerprints: here
                .iter()
                .map(|record| record.key.fingerprint.clone())
                .collect(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u8) -> PresentedKey {
        PresentedKey {
            algorithm: "ssh-ed25519".into(),
            fingerprint: format!("SHA256:{n}"),
            public_key: vec![n],
        }
    }

    fn record(n: u8, status: TrustStatus) -> HostTrustRecord {
        HostTrustRecord {
            id: TrustRecordId::new(),
            server_id: None,
            hostname: "h".into(),
            port: 22,
            vpn_id: None,
            key: key(n),
            status,
            first_seen_at: 0,
            last_verified_at: None,
        }
    }

    #[test]
    fn distinguishes_every_trust_state() {
        use TrustStatus::*;
        assert_eq!(evaluate(&[], None, &key(1)), TrustDecision::Unknown);
        assert_eq!(
            evaluate(&[record(1, Pending)], None, &key(1)),
            TrustDecision::Unknown
        );
        let known = record(1, Trusted);
        assert_eq!(
            evaluate(std::slice::from_ref(&known), None, &key(1)),
            TrustDecision::Trusted {
                record_id: known.id
            }
        );
        assert_eq!(
            evaluate(&[record(1, Trusted)], None, &key(2)),
            TrustDecision::Changed {
                trusted_fingerprints: vec!["SHA256:1".into()]
            }
        );
        assert_eq!(
            evaluate(&[record(1, Trusted), record(2, Revoked)], None, &key(2)),
            TrustDecision::Revoked
        );
    }

    #[test]
    fn a_vpn_is_judged_by_what_is_known_behind_it() {
        use TrustStatus::*;
        let (a, b) = (Some(VpnId::new()), Some(VpnId::new()));
        let behind = |n, vpn_id, status| HostTrustRecord {
            vpn_id,
            ..record(n, status)
        };
        let known = [behind(1, a, Trusted), behind(2, b, Trusted)];
        let is_trusted = |vpn_id, n| {
            matches!(
                evaluate(&known, vpn_id, &key(n)),
                TrustDecision::Trusted { .. }
            )
        };
        assert!(is_trusted(a, 1) && is_trusted(b, 2));
        // The same machine without a VPN, or another one that nobody has seen.
        assert!(is_trusted(None, 1));
        assert_eq!(evaluate(&known, None, &key(3)), TrustDecision::Unknown);
        // The other VPN's machine must not pass for this one.
        assert_eq!(
            evaluate(&known, a, &key(2)),
            TrustDecision::Changed {
                trusted_fingerprints: vec!["SHA256:1".into()]
            }
        );
        let revoked = [behind(1, a, Revoked), behind(1, b, Trusted)];
        assert_eq!(evaluate(&revoked, b, &key(1)), TrustDecision::Revoked);
    }
}
