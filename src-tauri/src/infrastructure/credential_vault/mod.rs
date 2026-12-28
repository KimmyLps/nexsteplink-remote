use crate::{
    application::ports::CredentialStore,
    domain::secret::Secret,
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use keyring::{Entry, Error};

const SERVICE: &str = "Nex Remote";

/// Windows Credential Manager, macOS Keychain or the Linux Secret Service.
pub struct OsCredentialStore;

#[async_trait]
impl CredentialStore for OsCredentialStore {
    async fn put(&self, reference: &str, secret: &Secret) -> AppResult<()> {
        let secret = secret.clone();
        with_entry(reference, move |entry| entry.set_password(secret.expose())).await
    }

    async fn get(&self, reference: &str) -> AppResult<Option<Secret>> {
        with_entry(reference, |entry| match entry.get_password() {
            Ok(password) => Ok(Some(Secret::new(password))),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(error),
        })
        .await
    }

    async fn delete(&self, reference: &str) -> AppResult<()> {
        with_entry(reference, |entry| match entry.delete_credential() {
            Err(Error::NoEntry) => Ok(()),
            result => result,
        })
        .await
    }
}

/// Vault calls block, and may wait for the user to unlock a keychain.
async fn with_entry<T: Send + 'static>(
    reference: &str,
    action: impl FnOnce(Entry) -> keyring::Result<T> + Send + 'static,
) -> AppResult<T> {
    let reference = reference.to_owned();
    tokio::task::spawn_blocking(move || Entry::new(SERVICE, &reference).and_then(action))
        .await
        .map_err(|_| AppError::internal())?
        .map_err(vault_error)
}

fn vault_error(error: Error) -> AppError {
    match error {
        Error::NoStorageAccess(_) => AppError::new(
            ErrorCode::VaultAccessDenied,
            "Your system's password store is locked or refused access. Unlock it and try again.",
        ),
        Error::TooLong(..) => {
            AppError::validation("This secret is too long for your system's password store.")
        }
        // Other variants may carry credential bytes, so the error itself is never logged.
        _ => AppError::new(
            ErrorCode::VaultUnavailable,
            "Your system's password store isn't available, so the password wasn't saved.",
        ),
    }
}
