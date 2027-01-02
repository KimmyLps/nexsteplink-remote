use super::{get, parse, parse_optional, require_change};
use crate::{
    application::ports::HostTrustRepository,
    domain::{
        host_trust::{HostTrustRecord, PresentedKey, TrustStatus},
        ids::{ServerId, TrustRecordId, VpnId},
    },
    error::AppResult,
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use sqlx::{Executor, Sqlite, SqlitePool, sqlite::SqliteRow};

pub struct SqliteHostTrust(pub SqlitePool);

fn record(row: &SqliteRow) -> AppResult<HostTrustRecord> {
    Ok(HostTrustRecord {
        id: parse(row, "id", |id| TrustRecordId::parse(id).ok())?,
        server_id: parse_optional(row, "server_id", |id| ServerId::parse(id).ok())?,
        hostname: get(row, "hostname")?,
        port: get(row, "port")?,
        vpn_id: match get(row, "vpn_id")? {
            "" => None,
            _ => Some(parse(row, "vpn_id", |id| VpnId::parse(id).ok())?),
        },
        key: PresentedKey {
            algorithm: get(row, "algorithm")?,
            fingerprint: get(row, "fingerprint")?,
            public_key: get(row, "public_key")?,
        },
        status: parse(row, "trust_status", TrustStatus::parse)?,
        first_seen_at: get(row, "first_seen_at")?,
        last_verified_at: get(row, "last_verified_at")?,
    })
}

#[async_trait]
impl HostTrustRepository for SqliteHostTrust {
    async fn find(&self, hostname: &str, port: u16) -> AppResult<Vec<HostTrustRecord>> {
        let rows = sqlx::query("SELECT * FROM host_trust_records WHERE hostname = ? AND port = ?")
            .bind(hostname)
            .bind(port)
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter().map(record).collect()
    }

    async fn list(&self) -> AppResult<Vec<HostTrustRecord>> {
        let rows =
            sqlx::query("SELECT * FROM host_trust_records ORDER BY hostname, port, first_seen_at")
                .fetch_all(&self.0)
                .await
                .map_err(db_error)?;
        rows.iter().map(record).collect()
    }

    async fn trust(&self, record: &HostTrustRecord) -> AppResult<()> {
        write_trust(&self.0, record).await
    }

    async fn revoke(&self, id: TrustRecordId) -> AppResult<()> {
        let result =
            sqlx::query("UPDATE host_trust_records SET trust_status = 'revoked' WHERE id = ?")
                .bind(id.to_string())
                .execute(&self.0)
                .await
                .map_err(db_error)?;
        require_change(&result, "trusted host")
    }

    async fn mark_verified(&self, id: TrustRecordId, at: i64) -> AppResult<()> {
        sqlx::query("UPDATE host_trust_records SET last_verified_at = ? WHERE id = ?")
            .bind(at)
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn delete(&self, id: TrustRecordId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM host_trust_records WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "trusted host")
    }
}

pub(super) async fn write_trust(
    executor: impl Executor<'_, Database = Sqlite>,
    record: &HostTrustRecord,
) -> AppResult<()> {
    // The server may have been deleted while the question was open; trust belongs to the host.
    sqlx::query(
        "INSERT INTO host_trust_records (id, server_id, hostname, port, algorithm, fingerprint, public_key,
            trust_status, first_seen_at, last_verified_at, vpn_id)
         VALUES (?, (SELECT id FROM servers WHERE id = ?), ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (hostname, port, vpn_id, algorithm, fingerprint) DO UPDATE SET
            trust_status = excluded.trust_status, last_verified_at = excluded.last_verified_at",
    )
    .bind(record.id.to_string())
    .bind(record.server_id.map(|id| id.to_string()))
    .bind(&record.hostname)
    .bind(record.port)
    .bind(&record.key.algorithm)
    .bind(&record.key.fingerprint)
    .bind(&record.key.public_key)
    .bind(record.status.as_str())
    .bind(record.first_seen_at)
    .bind(record.last_verified_at)
    .bind(record.vpn_id.map(|id| id.to_string()).unwrap_or_default())
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}
