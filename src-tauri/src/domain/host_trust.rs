use super::{
    ids::{ServerId, TrustRecordId},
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
pub fn evaluate(records: &[HostTrustRecord], presented: &PresentedKey) -> TrustDecision {
    let same_key = records
        .iter()
        .find(|record| record.key.public_key == presented.public_key);
    match same_key {
        Some(record) if record.status == TrustStatus::Trusted => {
            return TrustDecision::Trusted {
                record_id: record.id,
            };
        }
        Some(record) if record.status == TrustStatus::Revoked => return TrustDecision::Revoked,
        _ => {}
    }
    let trusted_fingerprints: Vec<String> = records
        .iter()
        .filter(|record| record.status == TrustStatus::Trusted)
        .map(|record| record.key.fingerprint.clone())
        .collect();
    if trusted_fingerprints.is_empty() {
        TrustDecision::Unknown
    } else {
        TrustDecision::Changed {
            trusted_fingerprints,
        }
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
            key: key(n),
            status,
            first_seen_at: 0,
            last_verified_at: None,
        }
    }

    #[test]
    fn distinguishes_every_trust_state() {
        use TrustStatus::*;
        assert_eq!(evaluate(&[], &key(1)), TrustDecision::Unknown);
        assert_eq!(
            evaluate(&[record(1, Pending)], &key(1)),
            TrustDecision::Unknown
        );
        let known = record(1, Trusted);
        assert_eq!(
            evaluate(std::slice::from_ref(&known), &key(1)),
            TrustDecision::Trusted {
                record_id: known.id
            }
        );
        assert_eq!(
            evaluate(&[record(1, Trusted)], &key(2)),
            TrustDecision::Changed {
                trusted_fingerprints: vec!["SHA256:1".into()]
            }
        );
        assert_eq!(
            evaluate(&[record(1, Trusted), record(2, Revoked)], &key(2)),
            TrustDecision::Revoked
        );
    }
}
