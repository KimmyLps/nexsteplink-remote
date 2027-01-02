//! Protects control packets with the key that `tls-auth` and `tls-crypt` files hold, so that
//! outsiders can't even begin a handshake.

use super::super::crypto::{Digest, ctr, same};
use crate::{
    domain::{secret::Secret, vpn::openvpn::ControlKey},
    error::{AppError, AppResult},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use zeroize::Zeroizing;

/// The first byte and the sender's session.
pub(super) const HEAD: usize = 9;
/// A packet number and the time at which numbers began.
const COUNT: usize = 8;
const TAG: usize = 32;
/// Tells the gateway that this side can send its own key again when asked.
const CAN_RESEND: u32 = 0x0f00_0000;

type Key = Zeroizing<[u8; 256]>;

// There are only a few of these.
#[allow(clippy::large_enum_variant)]
pub(super) enum Wrap {
    None,
    Auth {
        digest: Digest,
        send: Zeroizing<Vec<u8>>,
        receive: Zeroizing<Vec<u8>>,
    },
    Crypt {
        key: Key,
        /// The client's own key, sealed so that only the gateway can read it.
        sealed: Option<Vec<u8>>,
    },
}

/// Reads the sixteen lines of hexadecimal digits of a static key file.
fn static_key(text: &str) -> Option<Key> {
    let digits: Zeroizing<String> = Zeroizing::new(
        text.lines()
            .map(str::trim)
            .filter(|line| !line.starts_with(['#', ';', '-']))
            .collect(),
    );
    let mut key = Zeroizing::new([0; 256]);
    if digits.len() != 512 || !digits.is_ascii() {
        return None;
    }
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&digits[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(key)
}

fn client_key(text: &str) -> Option<(Key, Vec<u8>)> {
    let body: Zeroizing<String> = Zeroizing::new(
        text.lines()
            .map(str::trim)
            .filter(|line| !line.starts_with('-'))
            .collect(),
    );
    let bytes = Zeroizing::new(STANDARD.decode(body.as_bytes()).ok()?);
    let (key, sealed) = bytes.split_at_checked(256)?;
    (!sealed.is_empty()).then(|| {
        let mut whole = Zeroizing::new([0; 256]);
        whole.copy_from_slice(key);
        (whole, sealed.to_vec())
    })
}

impl Wrap {
    pub(super) fn new(control: Option<&ControlKey>, digest: Digest) -> AppResult<Self> {
        let unreadable = || AppError::validation("The tls-auth or tls-crypt key can't be read.");
        let read = |key: &Secret| static_key(key.expose()).ok_or_else(unreadable);
        Ok(match control {
            None => Self::None,
            Some(ControlKey::Auth { key, direction }) => {
                let key = read(key)?;
                let part = |half: usize| {
                    let start = half * 128 + 64;
                    Zeroizing::new(key[start..start + digest.len()].to_vec())
                };
                let (send, receive) = match direction {
                    None => (0, 0),
                    Some(0) => (0, 1),
                    Some(_) => (1, 0),
                };
                Self::Auth {
                    digest,
                    send: part(send),
                    receive: part(receive),
                }
            }
            Some(ControlKey::Crypt(key)) => Self::Crypt {
                key: read(key)?,
                sealed: None,
            },
            Some(ControlKey::CryptV2(key)) => {
                let (key, sealed) = client_key(key.expose()).ok_or_else(unreadable)?;
                Self::Crypt {
                    key,
                    sealed: Some(sealed),
                }
            }
        })
    }

    /// The client's sealed key, for the packets that carry it.
    pub(super) fn sealed(&self) -> Option<&[u8]> {
        match self {
            Self::Crypt { sealed, .. } => sealed.as_deref(),
            _ => None,
        }
    }

    pub(super) fn first_number(&self) -> u32 {
        match self.sealed() {
            Some(_) => CAN_RESEND,
            None => 0,
        }
    }

    /// `number` goes up by one for each packet sent.
    pub(super) fn seal(&self, head: &[u8; HEAD], number: u32, time: u32, body: &[u8]) -> Vec<u8> {
        let mut count = [0; COUNT];
        count[..4].copy_from_slice(&number.to_be_bytes());
        count[4..].copy_from_slice(&time.to_be_bytes());
        match self {
            Self::None => [head, body].concat(),
            Self::Auth { digest, send, .. } => {
                let tag = digest.hmac(send, &[&count, head, body]);
                [&head[..], &tag, &count, body].concat()
            }
            Self::Crypt { key, .. } => {
                let (cipher, hash) = crypt_keys(key, 1);
                let tag = Digest::Sha256.hmac(&hash[..], &[head, &count, body]);
                let mut sealed = body.to_vec();
                ctr(&cipher, iv(&tag), &mut sealed);
                [&head[..], &count, &tag, &sealed].concat()
            }
        }
    }

    /// Returns what follows the head, or `None` when it isn't from the gateway.
    pub(super) fn open(&self, packet: &[u8]) -> Option<Vec<u8>> {
        let (head, rest) = packet.split_at_checked(HEAD)?;
        match self {
            Self::None => Some(rest.to_vec()),
            Self::Auth {
                digest, receive, ..
            } => {
                let (tag, rest) = rest.split_at_checked(digest.len())?;
                let (count, body) = rest.split_at_checked(COUNT)?;
                same(tag, &digest.hmac(receive, &[count, head, body])).then(|| body.to_vec())
            }
            Self::Crypt { key, .. } => {
                let (count, rest) = rest.split_at_checked(COUNT)?;
                let (tag, body) = rest.split_at_checked(TAG)?;
                let (cipher, hash) = crypt_keys(key, 0);
                let mut body = body.to_vec();
                ctr(&cipher, iv(tag), &mut body);
                same(tag, &Digest::Sha256.hmac(&hash[..], &[head, count, &body])).then_some(body)
            }
        }
    }
}

fn crypt_keys(key: &Key, half: usize) -> (Zeroizing<[u8; 32]>, Zeroizing<[u8; 32]>) {
    let part = |start: usize| {
        let mut part = Zeroizing::new([0; 32]);
        part.copy_from_slice(&key[start..start + 32]);
        part
    };
    (part(half * 128), part(half * 128 + 64))
}

fn iv(tag: &[u8]) -> [u8; 16] {
    let mut iv = [0; 16];
    iv.copy_from_slice(&tag[..16]);
    iv
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_files() {
        let line = "0123456789abcdef".repeat(2);
        let text = format!(
            "# 2048 bit\n-----BEGIN OpenVPN Static key V1-----\n{}-----END OpenVPN Static key V1-----\n",
            format!("{line}\n").repeat(16)
        );
        assert_eq!(static_key(&text).unwrap()[..2], [0x01, 0x23]);
        assert!(static_key(&text.replacen("01", "", 1)).is_none());
    }

    #[test]
    fn only_the_right_key_opens() {
        let key = Zeroizing::new([7; 256]);
        let head = [1; HEAD];
        let crypt = Wrap::Crypt { key, sealed: None };
        // Both halves of this key are the same, so one side can open its own packets.
        let sealed = crypt.seal(&head, 1, 2, b"hello");
        assert_eq!(crypt.open(&sealed).unwrap(), b"hello");
        let other = Wrap::Crypt {
            key: Zeroizing::new([8; 256]),
            sealed: None,
        };
        assert!(other.open(&sealed).is_none());
        let auth = |byte| Wrap::Auth {
            digest: Digest::Sha256,
            send: Zeroizing::new(vec![byte; 32]),
            receive: Zeroizing::new(vec![byte; 32]),
        };
        let sealed = auth(1).seal(&head, 1, 2, b"hello");
        assert_eq!(auth(1).open(&sealed).unwrap(), b"hello");
        assert!(auth(2).open(&sealed).is_none());
    }
}
