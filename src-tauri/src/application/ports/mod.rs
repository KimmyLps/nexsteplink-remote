//! Interfaces the core needs from the outside world. Infrastructure implements them.

mod repositories;
mod shell;
mod ssh;

pub use repositories::*;
pub use shell::*;
pub use ssh::*;

use crate::{domain::secret::Secret, error::AppResult};
use async_trait::async_trait;
use std::path::Path;

/// The OS credential vault. There is no plaintext fallback.
#[async_trait]
pub trait CredentialStore: Send + Sync {
    async fn put(&self, reference: &str, secret: &Secret) -> AppResult<()>;
    /// `None` means the vault works but has no such entry.
    async fn get(&self, reference: &str) -> AppResult<Option<Secret>>;
    /// Succeeds when the entry is already gone.
    async fn delete(&self, reference: &str) -> AppResult<()>;
}

#[async_trait]
pub trait DatabaseBackup: Send + Sync {
    async fn backup_to(&self, path: &Path) -> AppResult<()>;
    /// Validates a backup and sets it aside to replace the database at the next start.
    async fn stage_restore(&self, path: &Path) -> AppResult<()>;
}
