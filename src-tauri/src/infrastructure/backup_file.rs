//! The encrypted backup file: a short plain header, then everything else sealed with a key made
//! from the passphrase. Nobody can open it without the passphrase, and any change to it shows.

use crate::{
    application::ports::BackupFiles,
    domain::{backup::unusable, secret::Secret},
    error::{AppError, AppResult, ErrorCode},
    infrastructure::platform::make_private_file,
};
use argon2::{Algorithm, Argon2, Params, Version};
use async_trait::async_trait;
use ring::{
    aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use std::{io::Read, path::Path};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"NEXBKUP1";
const SALT: usize = 16;
/// Magic, memory, rounds, salt, nonce.
const HEADER: usize = 8 + 4 + 4 + SALT + NONCE_LEN;
/// Each guess costs this much memory, in KiB.
const MEMORY: u32 = 64 * 1024;
const ROUNDS: u32 = 3;
/// What a file may ask for, so that a made-up one can't use up the computer.
const MAX_MEMORY: u32 = 256 * 1024;
const MAX_ROUNDS: u32 = 10;
const MAX_FILE: u64 = 32 * 1024 * 1024;

pub struct EncryptedFiles;

fn wrong_passphrase() -> AppError {
    AppError::new(
        ErrorCode::BackupPassphrase,
        "This passphrase doesn't open the file, or the file is damaged.",
    )
}

fn key(passphrase: &Secret, salt: &[u8], memory: u32, rounds: u32) -> AppResult<LessSafeKey> {
    let internal = |_| AppError::internal();
    let params = Params::new(memory, rounds, 1, Some(32)).map_err(|_| AppError::internal())?;
    let mut key = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.expose().as_bytes(), salt, &mut *key)
        .map_err(|_| AppError::internal())?;
    let key = UnboundKey::new(&CHACHA20_POLY1305, &*key).map_err(internal)?;
    Ok(LessSafeKey::new(key))
}

fn seal(plain: &[u8], passphrase: &Secret) -> AppResult<Vec<u8>> {
    let mut random = [0; SALT + NONCE_LEN];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| AppError::internal())?;
    let (salt, nonce) = random.split_at(SALT);
    let mut file = Vec::with_capacity(HEADER + plain.len() + CHACHA20_POLY1305.tag_len());
    file.extend_from_slice(MAGIC);
    file.extend_from_slice(&MEMORY.to_be_bytes());
    file.extend_from_slice(&ROUNDS.to_be_bytes());
    file.extend_from_slice(&random);
    let key = key(passphrase, salt, MEMORY, ROUNDS)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| AppError::internal())?;
    let header = Aad::from(file.clone());
    file.extend_from_slice(plain);
    let tag = key
        .seal_in_place_separate_tag(nonce, header, &mut file[HEADER..])
        .map_err(|_| AppError::internal())?;
    file.extend_from_slice(tag.as_ref());
    Ok(file)
}

fn open(mut file: Vec<u8>, passphrase: &Secret) -> AppResult<Zeroizing<Vec<u8>>> {
    if file.len() < HEADER || &file[..8] != MAGIC {
        return Err(unusable());
    }
    let number =
        |at: usize| u32::from_be_bytes([file[at], file[at + 1], file[at + 2], file[at + 3]]);
    let (memory, rounds) = (number(8), number(12));
    if !(8..=MAX_MEMORY).contains(&memory) || !(1..=MAX_ROUNDS).contains(&rounds) {
        return Err(unusable());
    }
    let header = file[..HEADER].to_vec();
    let (salt, nonce) = header[16..].split_at(SALT);
    let key = key(passphrase, salt, memory, rounds)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| unusable())?;
    let plain = key
        .open_in_place(nonce, Aad::from(&header), &mut file[HEADER..])
        .map_err(|_| wrong_passphrase())?
        .len();
    let mut file = Zeroizing::new(file);
    file.copy_within(HEADER..HEADER + plain, 0);
    file.truncate(plain);
    Ok(file)
}

/// Guessing is slow on purpose, so it stays off the threads that carry connections.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| AppError::internal())?
}

#[async_trait]
impl BackupFiles for EncryptedFiles {
    async fn write(
        &self,
        path: &Path,
        plain: Zeroizing<Vec<u8>>,
        passphrase: Secret,
    ) -> AppResult<()> {
        let path = path.to_owned();
        blocking(move || {
            let sealed = seal(&plain, &passphrase)?;
            // Written beside it first, so that an earlier file survives a full disk.
            let mut draft = path.clone().into_os_string();
            draft.push(".part");
            let draft = std::path::PathBuf::from(draft);
            let written = make_private_file(&draft)
                .and_then(|()| std::fs::write(&draft, &sealed))
                .and_then(|()| std::fs::rename(&draft, &path));
            written.map_err(|_| {
                let _ = std::fs::remove_file(&draft);
                AppError::new(
                    ErrorCode::LocalFileFailed,
                    "The backup couldn't be saved to that location.",
                )
            })
        })
        .await
    }

    async fn read(&self, path: &Path, passphrase: Secret) -> AppResult<Zeroizing<Vec<u8>>> {
        let path = path.to_owned();
        blocking(move || {
            let mut file = Vec::new();
            std::fs::File::open(&path)
                .and_then(|source| source.take(MAX_FILE + 1).read_to_end(&mut file))
                .map_err(|_| {
                    AppError::new(
                        ErrorCode::LocalFileFailed,
                        "The backup file couldn't be read.",
                    )
                })?;
            if file.len() as u64 > MAX_FILE {
                return Err(unusable());
            }
            open(file, &passphrase)
        })
        .await
    }

    fn is_here(&self, path: &str) -> bool {
        Path::new(path).exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_passphrase_opens_an_unchanged_file() {
        let secret = |text: &str| Secret::new(text.into());
        let file = seal(b"db-password", &secret("one two three")).unwrap();
        assert!(!file.windows(11).any(|part| part == b"db-password"));
        let plain = open(file.clone(), &secret("one two three")).unwrap();
        assert_eq!(plain.as_slice(), b"db-password");
        let code = |file, text: &str| open(file, &secret(text)).unwrap_err().code;
        assert_eq!(
            code(file.clone(), "One two three"),
            ErrorCode::BackupPassphrase
        );
        for at in [17, HEADER, file.len() - 1] {
            let mut changed = file.clone();
            changed[at] ^= 1;
            assert_eq!(code(changed, "one two three"), ErrorCode::BackupPassphrase);
        }
        let mut greedy = file.clone();
        greedy[8] = 0xff;
        assert_eq!(code(greedy, "one two three"), ErrorCode::BackupInvalid);
        assert_eq!(
            code(b"SQLite format 3".to_vec(), "x"),
            ErrorCode::BackupInvalid
        );
        assert_ne!(
            seal(b"a", &secret("x")).unwrap(),
            seal(b"a", &secret("x")).unwrap()
        );
    }
}
