//! What the VPN protocols share: older ciphers, keyed hashes and replay protection.

use aes::cipher::{
    BlockCipherEncrypt, BlockModeDecrypt, BlockModeEncrypt, KeyInit, KeyIvInit,
    block_padding::NoPadding,
};
use ring::{
    hmac,
    rand::{SecureRandom, SystemRandom},
};

pub(super) const BLOCK: usize = 16;

pub(super) fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // Going on with a predictable key would be worse than stopping.
    SystemRandom::new()
        .fill(&mut bytes)
        .expect("the system has no random numbers");
    bytes
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Digest {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Digest {
    pub(super) fn len(self) -> usize {
        match self {
            Self::Sha1 => 20,
            Self::Sha256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }

    pub(super) fn hash(self, parts: &[&[u8]]) -> Vec<u8> {
        let algorithm = match self {
            Self::Sha1 => &ring::digest::SHA1_FOR_LEGACY_USE_ONLY,
            Self::Sha256 => &ring::digest::SHA256,
            Self::Sha384 => &ring::digest::SHA384,
            Self::Sha512 => &ring::digest::SHA512,
        };
        let mut context = ring::digest::Context::new(algorithm);
        parts.iter().for_each(|part| context.update(part));
        context.finish().as_ref().to_vec()
    }

    pub(super) fn key(self, key: &[u8]) -> hmac::Key {
        let algorithm = match self {
            Self::Sha1 => hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY,
            Self::Sha256 => hmac::HMAC_SHA256,
            Self::Sha384 => hmac::HMAC_SHA384,
            Self::Sha512 => hmac::HMAC_SHA512,
        };
        hmac::Key::new(algorithm, key)
    }

    pub(super) fn hmac(self, key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
        sign(&self.key(key), parts)
    }
}

pub(super) fn sign(key: &hmac::Key, parts: &[&[u8]]) -> Vec<u8> {
    let mut context = hmac::Context::with_key(key);
    parts.iter().for_each(|part| context.update(part));
    context.sign().as_ref().to_vec()
}

/// Compares without telling through its timing where the difference is.
pub(super) fn same(one: &[u8], other: &[u8]) -> bool {
    one.len() == other.len()
        && one
            .iter()
            .zip(other)
            .fold(0, |difference, (one, other)| difference | (one ^ other))
            == 0
}

/// AES-CBC without padding. `None` when the key, IV or data don't have a usable length.
pub(super) fn cbc_encrypt(key: &[u8], iv: &[u8], data: &mut [u8]) -> Option<()> {
    fn run<C: BlockModeEncrypt + KeyIvInit>(key: &[u8], iv: &[u8], data: &mut [u8]) -> Option<()> {
        let length = data.len();
        let cipher = C::new_from_slices(key, iv).ok()?;
        cipher.encrypt_padded::<NoPadding>(data, length).ok()?;
        Some(())
    }
    match key.len() {
        16 => run::<cbc::Encryptor<aes::Aes128>>(key, iv, data),
        24 => run::<cbc::Encryptor<aes::Aes192>>(key, iv, data),
        32 => run::<cbc::Encryptor<aes::Aes256>>(key, iv, data),
        _ => None,
    }
}

pub(super) fn cbc_decrypt(key: &[u8], iv: &[u8], data: &mut [u8]) -> Option<()> {
    fn run<C: BlockModeDecrypt + KeyIvInit>(key: &[u8], iv: &[u8], data: &mut [u8]) -> Option<()> {
        let cipher = C::new_from_slices(key, iv).ok()?;
        cipher.decrypt_padded::<NoPadding>(data).ok()?;
        Some(())
    }
    match key.len() {
        16 => run::<cbc::Decryptor<aes::Aes128>>(key, iv, data),
        24 => run::<cbc::Decryptor<aes::Aes192>>(key, iv, data),
        32 => run::<cbc::Decryptor<aes::Aes256>>(key, iv, data),
        _ => None,
    }
}

/// AES-256 in counter mode, which is its own reverse.
pub(super) fn ctr(key: &[u8; 32], iv: [u8; BLOCK], data: &mut [u8]) {
    let cipher = aes::Aes256::new(key.into());
    let mut counter = u128::from_be_bytes(iv);
    for chunk in data.chunks_mut(BLOCK) {
        let mut block = counter.to_be_bytes().into();
        cipher.encrypt_block(&mut block);
        chunk
            .iter_mut()
            .zip(block.iter())
            .for_each(|(byte, mask)| *byte ^= mask);
        counter = counter.wrapping_add(1);
    }
}

/// Refuses packets that were seen before or are too old to tell.
#[derive(Default)]
pub(super) struct Replay {
    highest: u64,
    seen: [u64; Self::WORDS],
}

impl Replay {
    const WORDS: usize = 16;
    const SIZE: u64 = Self::WORDS as u64 * 64 - 64;

    /// Call only for packets that proved to be genuine. Numbers start at one.
    pub(super) fn accept(&mut self, number: u64) -> bool {
        if number == 0 || number + Self::SIZE <= self.highest {
            return false;
        }
        let word = |number: u64| (number / 64) as usize % Self::WORDS;
        if number > self.highest {
            let skipped = (number / 64 - self.highest / 64).min(Self::WORDS as u64);
            for step in 1..=skipped {
                self.seen[word(self.highest + step * 64)] = 0;
            }
            self.highest = number;
        }
        let bit = 1 << (number % 64);
        let seen = &mut self.seen[word(number)];
        let new = *seen & bit == 0;
        *seen |= bit;
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_count_once() {
        let mut replay = Replay::default();
        assert!(!replay.accept(0));
        assert!(replay.accept(1) && replay.accept(3) && replay.accept(2));
        assert!(!replay.accept(2) && !replay.accept(3));
        assert!(replay.accept(5000) && replay.accept(4100));
        assert!(!replay.accept(4100) && !replay.accept(3000));
        // Nothing of the old numbers is left in the places they shared.
        assert!((4101..5000).all(|number| replay.accept(number)));
        assert!((4101..=5000).all(|number| !replay.accept(number)));
    }

    #[test]
    fn counter_mode() {
        // NIST SP 800-38A, F.5.5.
        let key = hex("603deb1015ca71be2b73aef0857d77811f352c073b6108d72d9810a30914dff4");
        let iv = hex("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff");
        let mut data = hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
        ctr(
            key.as_slice().try_into().unwrap(),
            iv.try_into().unwrap(),
            &mut data,
        );
        let expected = "601ec313775789a5b7a7f504bbf3d228f443e3ca4d62b59aca84e990cacaf5c5";
        assert_eq!(data, hex(expected));
    }

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
            .collect()
    }
}
