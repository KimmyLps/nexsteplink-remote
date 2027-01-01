use super::{db_error, get};
use crate::{
    application::ports::ConfigRepository,
    domain::{config::KeptConfig, ids::ReleaseAppId},
    error::AppResult,
};
use async_trait::async_trait;
use sqlx::SqlitePool;

pub struct SqliteConfigs(pub SqlitePool);

#[async_trait]
impl ConfigRepository for SqliteConfigs {
    async fn kept(&self, app: ReleaseAppId) -> AppResult<Vec<KeptConfig>> {
        let rows = sqlx::query("SELECT * FROM kept_config WHERE app_id = ?")
            .bind(app.to_string())
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(KeptConfig {
                    place: get(row, "place")?,
                    row: get(row, "row_name")?,
                    mark: get(row, "mark")?,
                })
            })
            .collect()
    }

    async fn keep(&self, app: ReleaseAppId, kept: &KeptConfig) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO kept_config (app_id, place, row_name, mark) VALUES (?, ?, ?, ?)
             ON CONFLICT (app_id, place, row_name) DO UPDATE SET mark = excluded.mark",
        )
        .bind(app.to_string())
        .bind(&kept.place)
        .bind(&kept.row)
        .bind(&kept.mark)
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn forget(&self, app: ReleaseAppId, place: &str, row: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM kept_config WHERE app_id = ? AND place = ? AND row_name = ?")
            .bind(app.to_string())
            .bind(place)
            .bind(row)
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        Ok(())
    }
}
