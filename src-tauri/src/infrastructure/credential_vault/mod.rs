use crate::{
    application::ports::CredentialStore,
    domain::secret::Secret,
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use keyring::{Entry, Error};
use zeroize::Zeroizing;

const SERVICE: &str = "Nex Remote";

/// Windows Credential Manager, macOS Keychain or the Linux Secret Service.
pub struct OsCredentialStore;

#[async_trait]
impl CredentialStore for OsCredentialStore {
    async fn put(&self, reference: &str, secret: &Secret) -> AppResult<()> {
        let secret = secret.clone();
        let pieces = in_pieces(secret.expose(), PIECE);
        if pieces.len() == 1 {
            return with_entry(reference, move |entry| entry.set_password(secret.expose())).await;
        }
        let count = pieces.len();
        for (index, piece) in pieces.into_iter().enumerate() {
            with_entry(&piece_reference(reference, index), move |entry| {
                entry.set_password(&piece)
            })
            .await?;
        }
        // Last, so that the secret is never found half there.
        with_entry(reference, move |entry| {
            entry.set_password(&format!("{PIECES}{count}"))
        })
        .await
    }

    async fn get(&self, reference: &str) -> AppResult<Option<Secret>> {
        let Some(found) = read(reference).await? else {
            return Ok(None);
        };
        let Some(count) = pieces_of(&found) else {
            return Ok(Some(found));
        };
        let mut whole = Zeroizing::new(String::with_capacity(count * PIECE));
        for index in 0..count {
            match read(&piece_reference(reference, index)).await? {
                Some(piece) => whole.push_str(piece.expose()),
                None => return Ok(None),
            }
        }
        Ok(Some(Secret::new(whole.to_string())))
    }

    async fn delete(&self, reference: &str) -> AppResult<()> {
        let found = read(reference).await?;
        remove(reference).await?;
        for index in 0..found.as_ref().and_then(pieces_of).unwrap_or(0) {
            remove(&piece_reference(reference, index)).await?;
        }
        Ok(())
    }
}

/// Windows keeps at most 2560 bytes in one entry, and uses two for each character. The files of
/// VPNs are longer than that. Elsewhere one entry is enough.
const PIECE: usize = if cfg!(windows) { 1200 } else { 1024 * 1024 };
/// What stands in the entry itself when the secret is in several others.
const PIECES: &str = "\u{1}pieces:";

fn piece_reference(reference: &str, index: usize) -> String {
    format!("{reference}#{index}")
}

fn pieces_of(found: &Secret) -> Option<usize> {
    found.expose().strip_prefix(PIECES)?.parse().ok()
}

/// Splits into pieces of at most `size` bytes, which is never fewer than in UTF-16.
fn in_pieces(mut text: &str, size: usize) -> Vec<Zeroizing<String>> {
    let mut pieces = Vec::new();
    while text.len() > size {
        let (piece, rest) = text.split_at(text.floor_char_boundary(size));
        pieces.push(Zeroizing::new(piece.to_owned()));
        text = rest;
    }
    pieces.push(Zeroizing::new(text.to_owned()));
    pieces
}

async fn read(reference: &str) -> AppResult<Option<Secret>> {
    with_entry(reference, |entry| match entry.get_password() {
        Ok(password) => Ok(Some(Secret::new(password))),
        Err(Error::NoEntry) => Ok(None),
        Err(error) => Err(error),
    })
    .await
}

async fn remove(reference: &str) -> AppResult<()> {
    with_entry(reference, |entry| match entry.delete_credential() {
        Err(Error::NoEntry) => Ok(()),
        result => result,
    })
    .await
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_secrets_come_back_whole() {
        let long = "กข-".repeat(700);
        let pieces = in_pieces(&long, 1200);
        assert!(pieces.len() > 3 && pieces.iter().all(|piece| piece.len() <= 1200));
        let whole: String = pieces.iter().map(|piece| piece.as_str()).collect();
        assert_eq!(whole, long);
        assert_eq!(in_pieces("short", 1200).len(), 1);
        assert_eq!(pieces_of(&Secret::new(format!("{PIECES}4"))), Some(4));
        assert_eq!(pieces_of(&Secret::new("pieces:4".into())), None);
    }
}
