//! Protects the packets themselves.

use super::super::crypto::{BLOCK, Digest, Replay, cbc_decrypt, cbc_encrypt, random, same, sign};
use crate::domain::vpn::openvpn::Compression;
use ring::{aead, hmac};
use std::time::Instant;
use zeroize::Zeroizing;

pub(super) const DATA_V1: u8 = 6;
pub(super) const DATA_V2: u8 = 9;
const TAG: usize = 16;
/// A key has to be replaced before its packet numbers run out.
const TIRED: u32 = 0xff00_0000;

const NO_LZO: u8 = 0xfa;
const NO_COMPRESSION_SWAP: u8 = 0xfb;
const V2_MARK: u8 = 0x50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cipher {
    Aead(&'static aead::Algorithm),
    /// The length of the key.
    Cbc(usize),
}

impl Cipher {
    pub(super) fn named(name: &str) -> Option<Self> {
        Some(match name.to_ascii_uppercase().as_str() {
            "AES-256-GCM" => Self::Aead(&aead::AES_256_GCM),
            "AES-128-GCM" => Self::Aead(&aead::AES_128_GCM),
            "CHACHA20-POLY1305" => Self::Aead(&aead::CHACHA20_POLY1305),
            "AES-256-CBC" => Self::Cbc(32),
            "AES-192-CBC" => Self::Cbc(24),
            "AES-128-CBC" => Self::Cbc(16),
            _ => return None,
        })
    }
}

/// What both directions need, in the order in which OpenVPN makes them.
pub(super) type KeyMaterial = Zeroizing<[u8; 256]>;

// There are only a few of these, and every packet needs one.
#[allow(clippy::large_enum_variant)]
enum Lock {
    Aead {
        key: aead::LessSafeKey,
        /// The part of the nonce that isn't sent.
        salt: [u8; 8],
    },
    Cbc {
        key: Zeroizing<Vec<u8>>,
        hash: hmac::Key,
        tag: usize,
    },
}

impl Lock {
    fn new(cipher: Cipher, digest: Digest, half: &[u8]) -> Option<Self> {
        let (key, hash) = half.split_at(64);
        Some(match cipher {
            Cipher::Aead(algorithm) => Self::Aead {
                key: aead::LessSafeKey::new(
                    aead::UnboundKey::new(algorithm, &key[..algorithm.key_len()]).ok()?,
                ),
                salt: hash[..8].try_into().ok()?,
            },
            Cipher::Cbc(length) => Self::Cbc {
                key: Zeroizing::new(key[..length].to_vec()),
                hash: digest.key(&hash[..digest.len()]),
                tag: digest.len(),
            },
        })
    }
}

fn nonce(number: [u8; 4], salt: &[u8; 8]) -> aead::Nonce {
    let mut nonce = [0; 12];
    nonce[..4].copy_from_slice(&number);
    nonce[4..].copy_from_slice(salt);
    aead::Nonce::assume_unique_for_key(nonce)
}

pub(super) struct DataKey {
    pub id: u8,
    pub made: Instant,
    seal: Lock,
    open: Lock,
    sent: u32,
    replay: Replay,
}

impl DataKey {
    pub(super) fn new(
        id: u8,
        cipher: Cipher,
        digest: Digest,
        material: &KeyMaterial,
    ) -> Option<Self> {
        let (ours, theirs) = material.split_at(128);
        Some(Self {
            id,
            made: Instant::now(),
            seal: Lock::new(cipher, digest, ours)?,
            open: Lock::new(cipher, digest, theirs)?,
            sent: 0,
            replay: Replay::default(),
        })
    }

    pub(super) fn is_tired(&self) -> bool {
        self.sent >= TIRED
    }

    pub(super) fn seal(&mut self, peer: Option<u32>, payload: &[u8]) -> Option<Vec<u8>> {
        self.sent = self.sent.checked_add(1)?;
        let number = self.sent.to_be_bytes();
        let mut packet = Vec::with_capacity(payload.len() + 80);
        match peer {
            Some(peer) => {
                let first = u32::from(DATA_V2 << 3 | self.id) << 24 | peer & 0xff_ffff;
                packet.extend(first.to_be_bytes());
            }
            None => packet.push(DATA_V1 << 3 | self.id),
        }
        match &self.seal {
            Lock::Aead { key, salt } => {
                packet.extend(number);
                // The older form leaves its first byte unprotected.
                let covered = if peer.is_some() { &packet[..] } else { &number };
                let covered = aead::Aad::from(covered.to_vec());
                let mut body = payload.to_vec();
                let tag = key
                    .seal_in_place_separate_tag(nonce(number, salt), covered, &mut body)
                    .ok()?;
                packet.extend(tag.as_ref());
                packet.extend(body);
            }
            Lock::Cbc { key, hash, .. } => {
                let iv: [u8; BLOCK] = random();
                let mut body = number.to_vec();
                body.extend(payload);
                let padding = BLOCK - body.len() % BLOCK;
                body.extend(std::iter::repeat_n(padding as u8, padding));
                cbc_encrypt(key, &iv, &mut body)?;
                packet.extend(sign(hash, &[&iv, &body]));
                packet.extend(iv);
                packet.extend(body);
            }
        }
        Some(packet)
    }

    /// `packet` is everything that came, with the first byte.
    pub(super) fn open(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        let second = packet.first()? >> 3 == DATA_V2;
        let header = if second { 4 } else { 1 };
        let (number, payload) = match &self.open {
            Lock::Aead { key, salt } => {
                let number: [u8; 4] = packet.get(header..header + 4)?.try_into().ok()?;
                let covered = &packet[if second { 0 } else { header }..header + 4];
                let rest = packet.get(header + 4..)?;
                let (tag, body) = rest.split_at_checked(TAG)?;
                // `ring` wants the tag at the end.
                let mut body = [body, tag].concat();
                let length = key
                    .open_in_place(nonce(number, salt), aead::Aad::from(covered), &mut body)
                    .ok()?
                    .len();
                body.truncate(length);
                (number, body)
            }
            Lock::Cbc { key, hash, tag } => {
                let (tag, rest) = packet.get(header..)?.split_at_checked(*tag)?;
                let (iv, body) = rest.split_at_checked(BLOCK)?;
                if !same(tag, &sign(hash, &[iv, body])) || body.is_empty() {
                    return None;
                }
                let mut body = body.to_vec();
                cbc_decrypt(key, iv, &mut body)?;
                let padding = usize::from(*body.last()?);
                body.truncate(body.len().checked_sub(padding)?);
                let number = body.get(..4)?.try_into().ok()?;
                (number, body.split_off(4))
            }
        };
        self.replay
            .accept(u32::from_be_bytes(number).into())
            .then_some(payload)
    }
}

/// Marks a packet as not compressed, in the way that the gateway expects.
pub(super) fn mark(compression: Option<Compression>, mut packet: Vec<u8>) -> Vec<u8> {
    match compression {
        None => {}
        Some(Compression::Lzo) => packet.insert(0, NO_LZO),
        Some(Compression::Swap) => {
            if let Some(first) = packet.first_mut() {
                let moved = std::mem::replace(first, NO_COMPRESSION_SWAP);
                packet.push(moved);
            }
        }
        Some(Compression::V2) if packet.first() == Some(&V2_MARK) => {
            packet.splice(0..0, [V2_MARK, 0]);
        }
        Some(Compression::V2) => {}
    }
    packet
}

/// `None` for a packet that really is compressed. That was never agreed to.
pub(super) fn unmark(compression: Option<Compression>, mut packet: Vec<u8>) -> Option<Vec<u8>> {
    match (compression, packet.first()?) {
        (None, _) => {}
        (Some(Compression::Lzo), &NO_LZO) => {
            packet.remove(0);
        }
        (Some(Compression::Swap), &NO_COMPRESSION_SWAP) => {
            let last = packet.pop()?;
            *packet.first_mut()? = last;
        }
        (Some(Compression::V2), &V2_MARK) => {
            if packet.get(1) != Some(&0) {
                return None;
            }
            packet.drain(..2);
        }
        (Some(Compression::V2), _) => {}
        _ => return None,
    }
    Some(packet)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(cipher: &str) -> (DataKey, DataKey) {
        let mut material = Zeroizing::new([0; 256]);
        (0..=255).for_each(|index| material[usize::from(index)] = index);
        let mut turned = material.clone();
        turned.rotate_left(128);
        let cipher = Cipher::named(cipher).unwrap();
        let key = |material| DataKey::new(3, cipher, Digest::Sha256, material).unwrap();
        (key(&material), key(&turned))
    }

    #[test]
    fn packets_come_through_once() {
        for cipher in ["AES-128-GCM", "CHACHA20-POLY1305", "AES-256-CBC"] {
            for peer in [None, Some(7)] {
                let (mut here, mut there) = pair(cipher);
                for text in [&b"hello"[..], &[0; 16], &[9; 1400]] {
                    let sealed = here.seal(peer, text).unwrap();
                    let mut changed = sealed.clone();
                    *changed.last_mut().unwrap() ^= 1;
                    assert!(there.open(&changed).is_none());
                    assert_eq!(there.open(&sealed).unwrap(), text, "{cipher}");
                    assert!(there.open(&sealed).is_none());
                }
                assert!(there.open(&[DATA_V1 << 3]).is_none());
            }
        }
    }

    #[test]
    fn marks_go_on_and_off() {
        for kind in [
            None,
            Some(Compression::Lzo),
            Some(Compression::Swap),
            Some(Compression::V2),
        ] {
            for packet in [&[0x45, 1, 2, 3][..], &[0x50, 0, 1]] {
                let marked = mark(kind, packet.to_vec());
                assert_eq!(unmark(kind, marked).unwrap(), packet);
            }
        }
        assert!(unmark(Some(Compression::Lzo), vec![0x66, 1]).is_none());
    }
}
