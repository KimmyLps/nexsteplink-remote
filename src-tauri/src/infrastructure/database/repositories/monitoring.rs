use super::{get, parse};
use crate::{
    application::ports::MonitoringRepository,
    domain::{ids::ServerId, monitoring::MonitoringPreference, now_ms},
    error::AppResult,
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use sqlx::SqlitePool;

pub struct SqliteMonitoring(pub SqlitePool);

#[async_trait]
impl MonitoringRepository for SqliteMonitoring {
    async fn list(&self) -> AppResult<Vec<MonitoringPreference>> {
        let rows = sqlx::query("SELECT * FROM monitoring_preferences")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(MonitoringPreference {
                    server_id: parse(row, "server_id", |id| ServerId::parse(id).ok())?,
                    enabled: get(row, "enabled")?,
                    interval_seconds: get(row, "interval_seconds")?,
                })
            })
            .collect()
    }

    async fn save(&self, preference: &MonitoringPreference) -> AppResult<()> {
        let now = now_ms();
        sqlx::query(
            "INSERT INTO monitoring_preferences
                (server_id, enabled, interval_seconds, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (server_id) DO UPDATE SET enabled = excluded.enabled,
                interval_seconds = excluded.interval_seconds, updated_at = excluded.updated_at",
        )
        .bind(preference.server_id.to_string())
        .bind(preference.enabled)
        .bind(preference.interval_seconds)
        .bind(now)
        .bind(now)
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }
}
