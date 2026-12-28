use super::{get, parse, parse_optional};
use crate::{
    application::ports::{HistoryRepository, TransferRepository},
    domain::{
        history::{Activity, HistoryEntry, HistoryStatus},
        ids::{HistoryId, ServerId, TransferId},
        transfer::{TransferDirection, TransferJob, TransferStatus},
    },
    error::{AppResult, ErrorCode},
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use sqlx::SqlitePool;

pub struct SqliteHistory(pub SqlitePool);

#[async_trait]
impl HistoryRepository for SqliteHistory {
    async fn insert(&self, entry: &HistoryEntry) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO connection_history (id, server_id, status, started_at, ended_at, latency_ms, error_code)
             VALUES (?, (SELECT id FROM servers WHERE id = ?), ?, ?, ?, ?, ?)",
        )
        .bind(entry.id.to_string())
        .bind(entry.server_id.map(|id| id.to_string()))
        .bind(entry.status.as_str())
        .bind(entry.started_at)
        .bind(entry.ended_at)
        .bind(entry.latency_ms)
        .bind(&entry.error_code)
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn finish(&self, id: HistoryId, status: HistoryStatus, ended_at: i64) -> AppResult<()> {
        // The system clock may have moved backwards since the connection started.
        sqlx::query(
            "UPDATE connection_history SET status = ?, ended_at = max(started_at, ?) WHERE id = ?",
        )
        .bind(status.as_str())
        .bind(ended_at)
        .bind(id.to_string())
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn list(&self, before: Option<i64>, limit: u32) -> AppResult<Vec<HistoryEntry>> {
        let rows = sqlx::query(
            "SELECT * FROM connection_history WHERE started_at < ? ORDER BY started_at DESC, id LIMIT ?",
        )
        .bind(before.unwrap_or(i64::MAX))
        .bind(limit)
        .fetch_all(&self.0)
        .await
        .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(HistoryEntry {
                    id: parse(row, "id", |id| HistoryId::parse(id).ok())?,
                    server_id: parse_optional(row, "server_id", |id| ServerId::parse(id).ok())?,
                    status: parse(row, "status", HistoryStatus::parse)?,
                    started_at: get(row, "started_at")?,
                    ended_at: get(row, "ended_at")?,
                    latency_ms: get(row, "latency_ms")?,
                    error_code: get(row, "error_code")?,
                })
            })
            .collect()
    }

    async fn activity(&self, since: i64) -> AppResult<Vec<Activity>> {
        let rows = sqlx::query(
            "SELECT server_id, started_at, latency_ms, status = 'failed' AS failed FROM connection_history
             WHERE started_at >= ? AND server_id IS NOT NULL AND status <> 'cancelled'
             ORDER BY started_at DESC LIMIT 5000",
        )
        .bind(since)
        .fetch_all(&self.0)
        .await
        .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(Activity {
                    server_id: parse(row, "server_id", |id| ServerId::parse(id).ok())?,
                    started_at: get(row, "started_at")?,
                    latency_ms: get(row, "latency_ms")?,
                    failed: get(row, "failed")?,
                })
            })
            .collect()
    }

    async fn clear(&self) -> AppResult<()> {
        // Open connections still need their row.
        sqlx::query("DELETE FROM connection_history WHERE status <> 'connected'")
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn prune(&self, before: i64) -> AppResult<()> {
        sqlx::query(
            "DELETE FROM connection_history WHERE started_at < ? AND status <> 'connected'",
        )
        .bind(before)
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn close_abandoned(&self) -> AppResult<()> {
        sqlx::query(
            "UPDATE connection_history SET status = 'disconnected' WHERE status = 'connected'",
        )
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }
}

pub struct SqliteTransfers(pub SqlitePool);

#[async_trait]
impl TransferRepository for SqliteTransfers {
    async fn save(&self, job: &TransferJob) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO transfer_jobs (id, server_id, direction, status, local_path, remote_path, file_size,
                transferred_bytes, error_code, created_at, started_at, completed_at)
             VALUES (?, (SELECT id FROM servers WHERE id = ?), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET status = excluded.status, local_path = excluded.local_path,
                remote_path = excluded.remote_path, file_size = excluded.file_size,
                transferred_bytes = excluded.transferred_bytes, error_code = excluded.error_code,
                started_at = excluded.started_at, completed_at = excluded.completed_at",
        )
        .bind(job.id.to_string())
        .bind(job.server_id.map(|id| id.to_string()))
        .bind(job.direction.as_str())
        .bind(job.status.as_str())
        .bind(&job.local_path)
        .bind(&job.remote_path)
        .bind(job.file_size)
        .bind(job.transferred_bytes)
        .bind(&job.error_code)
        .bind(job.created_at)
        .bind(job.started_at)
        .bind(job.completed_at)
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn list(&self, limit: u32) -> AppResult<Vec<TransferJob>> {
        let rows = sqlx::query("SELECT * FROM transfer_jobs ORDER BY created_at DESC, id LIMIT ?")
            .bind(limit)
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(TransferJob {
                    id: parse(row, "id", |id| TransferId::parse(id).ok())?,
                    server_id: parse_optional(row, "server_id", |id| ServerId::parse(id).ok())?,
                    direction: parse(row, "direction", TransferDirection::parse)?,
                    status: parse(row, "status", TransferStatus::parse)?,
                    local_path: get(row, "local_path")?,
                    remote_path: get(row, "remote_path")?,
                    file_size: get(row, "file_size")?,
                    transferred_bytes: get(row, "transferred_bytes")?,
                    error_code: get(row, "error_code")?,
                    error_message: None,
                    needs_decision: false,
                    created_at: get(row, "created_at")?,
                    started_at: get(row, "started_at")?,
                    completed_at: get(row, "completed_at")?,
                })
            })
            .collect()
    }

    async fn clear_finished(&self) -> AppResult<()> {
        sqlx::query(
            "DELETE FROM transfer_jobs WHERE status IN ('completed', 'failed', 'cancelled')",
        )
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn prune(&self, before: i64) -> AppResult<()> {
        sqlx::query(
            "DELETE FROM transfer_jobs WHERE created_at < ? AND status IN ('completed', 'failed', 'cancelled')",
        )
        .bind(before)
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }

    async fn fail_abandoned(&self, at: i64) -> AppResult<()> {
        sqlx::query(
            "UPDATE transfer_jobs SET status = 'failed', error_code = ?, completed_at = ?
             WHERE status IN ('queued', 'running', 'paused')",
        )
        .bind(ErrorCode::TransferInterrupted.as_string())
        .bind(at)
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }
}
