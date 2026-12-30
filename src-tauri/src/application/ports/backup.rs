use crate::{
    domain::{
        backup::{Added, Belongings},
        secret::Secret,
    },
    error::AppResult,
};
use async_trait::async_trait;
use std::path::Path;
use zeroize::Zeroizing;

#[async_trait]
pub trait BelongingsRepository: Send + Sync {
    /// Everything the user set up here.
    async fn all(&self) -> AppResult<Belongings>;
    /// Takes out `remove` and saves `save`, or does nothing at all.
    async fn change(&self, save: &Belongings, remove: &Added) -> AppResult<()>;
}

/// Files that only their passphrase opens.
#[async_trait]
pub trait BackupFiles: Send + Sync {
    async fn write(
        &self,
        path: &Path,
        plain: Zeroizing<Vec<u8>>,
        passphrase: Secret,
    ) -> AppResult<()>;
    async fn read(&self, path: &Path, passphrase: Secret) -> AppResult<Zeroizing<Vec<u8>>>;
    /// Whether a file or folder of this name is on this computer.
    fn is_here(&self, path: &str) -> bool;
}
