use super::{get, parse, require_change};
use crate::{
    application::ports::LogSetRepository,
    domain::{ids::LogSetId, logs::LogSet, now_ms},
    error::{AppError, AppResult},
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use sqlx::SqlitePool;

pub struct SqliteLogSets(pub SqlitePool);

#[async_trait]
impl LogSetRepository for SqliteLogSets {
    async fn list(&self) -> AppResult<Vec<LogSet>> {
        let rows = sqlx::query("SELECT * FROM log_sets ORDER BY created_at, rowid")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(LogSet {
                    id: parse(row, "id", |id| LogSetId::parse(id).ok())?,
                    name: get(row, "name")?,
                    places: parse(row, "places_json", |text| serde_json::from_str(text).ok())?,
                })
            })
            .collect()
    }

    async fn save(&self, set: &LogSet) -> AppResult<()> {
        let places = serde_json::to_string(&set.places).map_err(|_| AppError::internal())?;
        sqlx::query("INSERT INTO log_sets (id, name, places_json, created_at) VALUES (?, ?, ?, ?)")
            .bind(set.id.to_string())
            .bind(&set.name)
            .bind(places)
            .bind(now_ms())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn delete(&self, id: LogSetId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM log_sets WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "log set")
    }
}
