use crate::{application::ports::DatabaseBackup, error::AppResult};
use std::{path::Path, sync::Arc};

pub struct BackupService {
    pub database: Arc<dyn DatabaseBackup>,
}

impl BackupService {
    pub async fn create(&self, path: &Path) -> AppResult<()> {
        self.database.backup_to(path).await
    }

    /// The caller restarts the app afterwards, which completes the restore.
    pub async fn restore(&self, path: &Path) -> AppResult<()> {
        self.database.stage_restore(path).await
    }
}
