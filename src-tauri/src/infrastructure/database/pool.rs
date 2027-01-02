use super::db_error;
use crate::{
    application::ports::DatabaseBackup,
    domain::now_ms,
    error::{AppError, AppResult, ErrorCode},
    infrastructure::platform::{create_private_dir, make_private_file},
};
use async_trait::async_trait;
use sqlx::{
    Connection, SqliteConnection, SqlitePool,
    migrate::Migrator,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

static MIGRATIONS: Migrator = sqlx::migrate!("./migrations");
const FILE_NAME: &str = "nex-remote.db";
const PENDING_RESTORE: &str = "restore-pending.db";

pub struct Database {
    pub pool: SqlitePool,
    dir: PathBuf,
}

fn options(path: &Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(5))
        .pragma("temp_store", "MEMORY")
        .pragma("cache_size", "-8000")
}

impl Database {
    /// Opens the database in `dir`, completing a staged restore and applying migrations.
    pub async fn open(dir: &Path) -> AppResult<Self> {
        create_private_dir(dir).map_err(file_error)?;
        let path = dir.join(FILE_NAME);
        apply_staged_restore(dir, &path).await?;
        make_private_file(&path).map_err(file_error)?;
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options(&path))
            .await
            .map_err(db_error)?;
        MIGRATIONS.run(&pool).await.map_err(|error| {
            tracing::error!(%error, "database migration failed");
            AppError::new(
                ErrorCode::DbFailed,
                "The database couldn't be updated for this version of Nex Remote. Your data hasn't been removed.",
            )
        })?;
        Ok(Self {
            pool,
            dir: dir.to_owned(),
        })
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }
}

fn file_error(error: std::io::Error) -> AppError {
    tracing::error!(kind = ?error.kind(), "database file operation failed");
    AppError::new(
        ErrorCode::DbFailed,
        "Nex Remote couldn't use its data folder.",
    )
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

async fn apply_staged_restore(dir: &Path, path: &Path) -> AppResult<()> {
    let staged = dir.join(PENDING_RESTORE);
    if !staged.exists() {
        return Ok(());
    }
    if path.exists() {
        // Fold the write-ahead log into the file, so one rename keeps all of the current data.
        let mut current = SqliteConnection::connect_with(&options(path))
            .await
            .map_err(db_error)?;
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&mut current)
            .await
            .map_err(db_error)?;
        current.close().await.map_err(db_error)?;
        let kept = dir.join(format!("before-restore-{}.db", now_ms()));
        std::fs::rename(path, kept).map_err(file_error)?;
        for suffix in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(sidecar(path, suffix));
        }
    }
    std::fs::rename(staged, path).map_err(file_error)
}

/// Checks a copy, never the user's original: opening it may migrate it.
async fn validate(path: &Path) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let options = options(path)
        .create_if_missing(false)
        .journal_mode(SqliteJournalMode::Delete);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;
    let result = validate_open(&pool).await;
    pool.close().await;
    result
}

async fn validate_open(pool: &SqlitePool) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let result: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(pool)
        .await?;
    if result != "ok" {
        return Err("integrity check failed".into());
    }
    // An unrelated SQLite file has no migration history and must not be adopted.
    sqlx::query("SELECT version FROM _sqlx_migrations LIMIT 1")
        .fetch_one(pool)
        .await?;
    MIGRATIONS.run(pool).await?;
    Ok(())
}

#[async_trait]
impl DatabaseBackup for Database {
    async fn backup_to(&self, path: &Path) -> AppResult<()> {
        let temporary = self
            .dir
            .join(format!("backup-{}.tmp", uuid::Uuid::new_v4()));
        let result = async {
            let target = temporary.to_str().ok_or_else(AppError::internal)?;
            // Gives a consistent snapshot while the app keeps writing.
            sqlx::query("VACUUM INTO ?")
                .bind(target)
                .execute(&self.pool)
                .await
                .map_err(db_error)?;
            make_private_file(&temporary).map_err(file_error)?;
            validate(&temporary)
                .await
                .map_err(|_| AppError::internal())?;
            tokio::fs::copy(&temporary, path).await.map_err(|_| {
                AppError::new(
                    ErrorCode::LocalFileFailed,
                    "The backup couldn't be saved to that location.",
                )
            })?;
            Ok(())
        }
        .await;
        let _ = tokio::fs::remove_file(&temporary).await;
        result
    }

    async fn stage_restore(&self, path: &Path) -> AppResult<()> {
        let candidate = self
            .dir
            .join(format!("restore-{}.tmp", uuid::Uuid::new_v4()));
        let result = async {
            tokio::fs::copy(path, &candidate).await.map_err(|_| {
                AppError::new(
                    ErrorCode::LocalFileFailed,
                    "The backup file couldn't be read.",
                )
            })?;
            make_private_file(&candidate).map_err(file_error)?;
            validate(&candidate).await.map_err(|error| {
                tracing::warn!(%error, "backup rejected");
                AppError::new(
                    ErrorCode::BackupInvalid,
                    "This isn't a usable Nex Remote backup, or it comes from a newer version.",
                )
            })?;
            tokio::fs::rename(&candidate, self.dir.join(PENDING_RESTORE))
                .await
                .map_err(file_error)
        }
        .await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&candidate).await;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn issuers_kept_before_they_were_checked_are_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let pool = SqlitePool::connect_with(options(&dir.path().join(FILE_NAME)))
            .await
            .unwrap();
        let before = MIGRATIONS.iter().filter(|one| one.version <= 20).cloned();
        let before = Migrator {
            migrations: before.collect::<Vec<_>>().into(),
            ..Migrator::DEFAULT
        };
        before.run(&pool).await.unwrap();
        sqlx::raw_sql(
            "INSERT INTO ranchers
               (id, address, trusted_fingerprint, trusted_issuer, created_at, updated_at)
               VALUES ('a', 'rancher.test', 'A1:B2', x'30', 0, 0);
             INSERT INTO vpns
               (id, name, settings_json, summary_json, trusted_fingerprint, trusted_issuer,
                created_at, updated_at)
               VALUES ('a', 'Office', '{}', '{}', 'A1:B2', x'30', 0, 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        MIGRATIONS.run(&pool).await.unwrap();
        for table in ["ranchers", "vpns"] {
            let sql = format!("SELECT trusted_fingerprint, trusted_issuer FROM {table}");
            let kept: (String, Option<Vec<u8>>) = sqlx::query_as(sqlx::AssertSqlSafe(sql))
                .fetch_one(&pool)
                .await
                .unwrap();
            assert_eq!(kept, ("A1:B2".to_owned(), None), "{table}");
        }
    }
}
