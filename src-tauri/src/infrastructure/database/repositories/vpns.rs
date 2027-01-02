use super::{get, parse, require_change};
use crate::{
    application::ports::VpnRepository,
    domain::{
        ids::{ServerId, VpnId},
        now_ms,
        rancher::CertificateTrust,
        vpn::Vpn,
    },
    error::{AppError, AppResult},
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use sqlx::{Executor, Sqlite, SqlitePool, sqlite::SqliteRow};

pub struct SqliteVpns(pub SqlitePool);

fn vpn(row: &SqliteRow) -> AppResult<Vpn> {
    let fingerprint: Option<String> = get(row, "trusted_fingerprint")?;
    let issuer: Option<Vec<u8>> = get(row, "trusted_issuer")?;
    Ok(Vpn {
        id: parse(row, "id", |id| VpnId::parse(id).ok())?,
        content: parse(row, "settings_json", |text| serde_json::from_str(text).ok())?,
        summary: parse(row, "summary_json", |text| serde_json::from_str(text).ok())?,
        key_ref: get(row, "key_ref")?,
        password_ref: get(row, "password_ref")?,
        trust: fingerprint.map(|fingerprint| CertificateTrust {
            fingerprint,
            issuer,
        }),
    })
}

pub(super) async fn write_vpn(
    executor: impl Executor<'_, Database = Sqlite>,
    vpn: &Vpn,
) -> AppResult<()> {
    let (now, trust) = (now_ms(), vpn.trust.as_ref());
    let settings = serde_json::to_string(&vpn.content).map_err(|_| AppError::internal())?;
    let summary = serde_json::to_string(&vpn.summary).map_err(|_| AppError::internal())?;
    sqlx::query(
        "INSERT INTO vpns (id, name, settings_json, summary_json, key_ref, password_ref,
            trusted_fingerprint, trusted_issuer, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name,
            settings_json = excluded.settings_json, summary_json = excluded.summary_json,
            key_ref = excluded.key_ref, password_ref = excluded.password_ref,
            trusted_fingerprint = excluded.trusted_fingerprint,
            trusted_issuer = excluded.trusted_issuer, updated_at = excluded.updated_at",
    )
    .bind(vpn.id.to_string())
    .bind(&vpn.content.name)
    .bind(settings)
    .bind(summary)
    .bind(&vpn.key_ref)
    .bind(&vpn.password_ref)
    .bind(trust.map(|trust| &trust.fingerprint))
    .bind(trust.and_then(|trust| trust.issuer.as_ref()))
    .bind(now)
    .bind(now)
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}

#[async_trait]
impl VpnRepository for SqliteVpns {
    async fn list(&self) -> AppResult<Vec<Vpn>> {
        let rows = sqlx::query("SELECT * FROM vpns ORDER BY name COLLATE NOCASE, id")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter().map(vpn).collect()
    }

    async fn find(&self, id: VpnId) -> AppResult<Option<Vpn>> {
        let row = sqlx::query("SELECT * FROM vpns WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.0)
            .await
            .map_err(db_error)?;
        row.as_ref().map(vpn).transpose()
    }

    async fn save(&self, vpn: &Vpn, servers: Option<&[ServerId]>) -> AppResult<()> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        write_vpn(&mut *tx, vpn).await?;
        if let Some(servers) = servers {
            let id = vpn.id.to_string();
            sqlx::query("UPDATE servers SET vpn_id = NULL WHERE vpn_id = ?")
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(db_error)?;
            for server in servers {
                // One reached through another goes the way of that one.
                sqlx::query(
                    "UPDATE servers SET vpn_id = ? WHERE id = ? AND jump_server_id IS NULL",
                )
                .bind(&id)
                .bind(server.to_string())
                .execute(&mut *tx)
                .await
                .map_err(db_error)?;
            }
        }
        tx.commit().await.map_err(db_error)
    }

    async fn delete(&self, id: VpnId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM vpns WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "VPN")
    }
}
