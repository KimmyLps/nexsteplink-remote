//! ESP: how the packets themselves are protected, once IKE has agreed on the keys.

use super::super::crypto::{BLOCK, Digest, Replay, cbc_decrypt, cbc_encrypt, random, same, sign};
use crate::domain::vpn::Net;
use ring::{
    aead::{AES_128_GCM, AES_256_GCM, Aad, LessSafeKey, Nonce, Tag, UnboundKey},
    hmac,
};
use std::{
    net::Ipv4Addr,
    time::{Duration, Instant},
};

const IPV4: u8 = 4;
const TAG: usize = 16;
/// How long the keys before the last may still open packets that were on their way.
const OLD: Duration = Duration::from_secs(60);
/// Far from where the numbers of packets would start again.
const MANY: u32 = 1 << 31;

/// How packets are protected.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Suite {
    /// In bytes.
    pub key: usize,
    /// `None` when the cipher, AES-GCM, does this itself.
    pub digest: Option<Digest>,
}

/// The strongest first. CBC with SHA-1 is what older gateways are set to.
pub(super) const SUITES: [Suite; 10] = {
    const fn suite(key: usize, digest: Option<Digest>) -> Suite {
        Suite { key, digest }
    }
    [
        suite(32, None),
        suite(16, None),
        suite(32, Some(Digest::Sha512)),
        suite(32, Some(Digest::Sha384)),
        suite(32, Some(Digest::Sha256)),
        suite(16, Some(Digest::Sha256)),
        suite(16, Some(Digest::Sha384)),
        suite(16, Some(Digest::Sha512)),
        suite(32, Some(Digest::Sha1)),
        suite(16, Some(Digest::Sha1)),
    ]
};

impl Suite {
    /// How many bytes of key each direction takes.
    pub(super) fn material(self) -> usize {
        // AES-GCM has four more bytes that go into every nonce.
        self.key + self.digest.map_or(4, Digest::len)
    }
}

/// How much of a hash goes along with a message.
pub(super) fn shortened(digest: Digest) -> usize {
    match digest {
        Digest::Sha1 => 12,
        longer => longer.len() / 2,
    }
}

// There are only a few of these, and every packet needs one.
#[allow(clippy::large_enum_variant)]
enum Keys {
    Gcm {
        key: LessSafeKey,
        salt: [u8; 4],
    },
    Cbc {
        key: Vec<u8>,
        sign: hmac::Key,
        icv: usize,
    },
}

impl Keys {
    fn new(suite: Suite, material: &[u8]) -> Option<Self> {
        let (key, rest) = material.get(..suite.material())?.split_at(suite.key);
        Some(match suite.digest {
            None => Self::Gcm {
                key: gcm(key)?,
                salt: rest.try_into().ok()?,
            },
            Some(digest) => Self::Cbc {
                key: key.to_vec(),
                sign: digest.key(rest),
                icv: shortened(digest),
            },
        })
    }
}

pub(super) fn gcm(key: &[u8]) -> Option<LessSafeKey> {
    let algorithm = match key.len() {
        16 => &AES_128_GCM,
        32 => &AES_256_GCM,
        _ => return None,
    };
    Some(LessSafeKey::new(UnboundKey::new(algorithm, key).ok()?))
}

/// The nonce of AES-GCM in IKE and ESP.
pub(super) fn nonce(salt: [u8; 4], iv: [u8; 8]) -> Nonce {
    let mut nonce = [0; 12];
    nonce[..4].copy_from_slice(&salt);
    nonce[4..].copy_from_slice(&iv);
    Nonce::assume_unique_for_key(nonce)
}

struct Outbound {
    spi: u32,
    keys: Keys,
    sent: u32,
}

struct Inbound {
    spi: u32,
    keys: Keys,
    replay: Replay,
}

impl Outbound {
    fn seal(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        // The same number twice would undo the protection.
        self.sent = self.sent.checked_add(1)?;
        let mut out = Vec::with_capacity(packet.len() + 80);
        out.extend(self.spi.to_be_bytes());
        out.extend(self.sent.to_be_bytes());
        let align = match self.keys {
            Keys::Gcm { .. } => 4,
            Keys::Cbc { .. } => BLOCK,
        };
        let padding = (align - (packet.len() + 2) % align) % align;
        let inside = |out: &mut Vec<u8>| {
            out.extend(packet);
            out.extend(1..=padding as u8);
            out.extend([padding as u8, IPV4]);
        };
        match &self.keys {
            Keys::Gcm { key, salt } => {
                let iv = u64::from(self.sent).to_be_bytes();
                out.extend(iv);
                inside(&mut out);
                let (head, data) = out.split_at_mut(16);
                let aad = Aad::from(&head[..8]);
                let tag = key
                    .seal_in_place_separate_tag(nonce(*salt, iv), aad, data)
                    .ok()?;
                out.extend(tag.as_ref());
            }
            Keys::Cbc { key, sign: by, icv } => {
                let iv = random::<BLOCK>();
                out.extend(iv);
                inside(&mut out);
                cbc_encrypt(key, &iv, &mut out[8 + BLOCK..])?;
                let proof = sign(by, &[&out]);
                out.extend(&proof[..*icv]);
            }
        }
        Some(out)
    }
}

impl Inbound {
    /// The IPv4 packet inside, when it is genuine and new.
    fn open(&mut self, sealed: &[u8]) -> Option<Vec<u8>> {
        let number = u32::from_be_bytes(sealed.get(4..8)?.try_into().ok()?);
        let mut inside = match &self.keys {
            Keys::Gcm { key, salt } => {
                let iv: [u8; 8] = sealed.get(8..16)?.try_into().ok()?;
                let (data, tag) =
                    sealed[16..].split_at_checked(sealed.len().checked_sub(16 + TAG)?)?;
                let mut data = data.to_vec();
                let tag = Tag::try_from(tag).ok()?;
                let aad = Aad::from(&sealed[..8]);
                key.open_in_place_separate_tag(nonce(*salt, iv), aad, tag, &mut data, 0..)
                    .ok()?;
                data
            }
            Keys::Cbc { key, sign: by, icv } => {
                let (sealed, proof) = sealed.split_at_checked(sealed.len().checked_sub(*icv)?)?;
                if !same(&sign(by, &[sealed])[..*icv], proof) {
                    return None;
                }
                let iv = sealed.get(8..8 + BLOCK)?;
                let mut data = sealed[8 + BLOCK..].to_vec();
                cbc_decrypt(key, iv, &mut data)?;
                data
            }
        };
        if !self.replay.accept(number.into()) {
            return None;
        }
        let [.., padding, next] = *inside.as_slice() else {
            return None;
        };
        // The other kind is a dummy, sent to hide how much traffic there is.
        if next != IPV4 {
            return None;
        }
        let end = inside.len().checked_sub(2 + usize::from(padding))?;
        inside.truncate(end);
        Some(inside)
    }
}

/// What IKE agreed on for one pair of directions.
pub(super) struct Agreed {
    /// Where it leads.
    pub networks: Vec<Net>,
    pub suite: Suite,
    /// What the gateway puts on packets to us, and we on packets to it.
    pub spi_in: u32,
    pub spi_out: u32,
    pub keys_in: Vec<u8>,
    pub keys_out: Vec<u8>,
    /// When to agree on new keys.
    pub renew_after: Duration,
}

struct Way {
    networks: Vec<Net>,
    suite: Suite,
    out: Outbound,
    inbound: Inbound,
    renew_at: Instant,
}

/// Every pair of directions in use.
#[derive(Default)]
pub(super) struct Esp {
    ways: Vec<Way>,
    old: Vec<(Inbound, Instant)>,
}

/// One pair, as IKE speaks about it.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Known {
    pub spi_in: u32,
    pub spi_out: u32,
    pub suite: Suite,
    pub networks: Vec<Net>,
}

impl Esp {
    /// A number that the gateway isn't using to reach us yet. Lower ones are reserved.
    pub(super) fn new_spi(&self) -> u32 {
        loop {
            let spi = u32::from_be_bytes(random());
            let old = self.old.iter().map(|(old, _)| old.spi);
            if spi > 255
                && self
                    .ways
                    .iter()
                    .map(|way| way.inbound.spi)
                    .chain(old)
                    .all(|used| used != spi)
            {
                return spi;
            }
        }
    }

    /// Starts to use new keys. They come before any that lead to the same place.
    pub(super) fn add(&mut self, agreed: Agreed) -> Option<()> {
        let way = Way {
            out: Outbound {
                spi: agreed.spi_out,
                keys: Keys::new(agreed.suite, &agreed.keys_out)?,
                sent: 0,
            },
            inbound: Inbound {
                spi: agreed.spi_in,
                keys: Keys::new(agreed.suite, &agreed.keys_in)?,
                replay: Replay::default(),
            },
            suite: agreed.suite,
            networks: agreed.networks,
            renew_at: Instant::now() + agreed.renew_after,
        };
        self.ways.insert(0, way);
        Some(())
    }

    /// Stops sending with these keys. Packets on their way still get in for a moment.
    pub(super) fn retire(&mut self, spi_in: u32) -> Option<Known> {
        let at = self.ways.iter().position(|way| way.inbound.spi == spi_in)?;
        let way = self.ways.remove(at);
        let known = way.known();
        self.old.push((way.inbound, Instant::now()));
        Some(known)
    }

    pub(super) fn by_gateway_spi(&self, spi_out: u32) -> Option<Known> {
        let way = self.ways.iter().find(|way| way.out.spi == spi_out)?;
        Some(way.known())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.ways.is_empty()
    }

    pub(super) fn known(&self) -> Vec<Known> {
        self.ways.iter().map(Way::known).collect()
    }

    /// The pairs that should get new keys soon.
    pub(super) fn due(&mut self) -> Vec<Known> {
        self.old.retain(|(_, since)| since.elapsed() < OLD);
        let now = Instant::now();
        let due = self.ways.iter().filter(|way| {
            let newest = !self
                .ways
                .iter()
                .take_while(|other| other.inbound.spi != way.inbound.spi)
                .any(|other| other.networks == way.networks);
            newest && (now >= way.renew_at || way.out.sent > MANY)
        });
        due.map(Way::known).collect()
    }

    /// Asks again later when new keys couldn't be had.
    pub(super) fn postpone(&mut self, spi_in: u32, by: Duration) {
        if let Some(way) = self.ways.iter_mut().find(|way| way.inbound.spi == spi_in) {
            way.renew_at = Instant::now() + by;
        }
    }

    /// `None` when the packet doesn't belong in this VPN.
    pub(super) fn seal(&mut self, packet: &[u8]) -> Option<Vec<u8>> {
        let target: [u8; 4] = packet.get(16..20)?.try_into().ok()?;
        let target = Ipv4Addr::from(target);
        let leads = |way: &&mut Way| way.networks.iter().any(|net| net.contains(target));
        self.ways.iter_mut().find(leads)?.out.seal(packet)
    }

    pub(super) fn open(&mut self, sealed: &[u8]) -> Option<Vec<u8>> {
        let spi = u32::from_be_bytes(sealed.get(..4)?.try_into().ok()?);
        let current = self.ways.iter_mut().map(|way| &mut way.inbound);
        let old = self.old.iter_mut().map(|(old, _)| old);
        current
            .chain(old)
            .find(|inbound| inbound.spi == spi)?
            .open(sealed)
    }
}

impl Way {
    fn known(&self) -> Known {
        Known {
            spi_in: self.inbound.spi,
            spi_out: self.out.spi,
            suite: self.suite,
            networks: self.networks.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(target: [u8; 4], length: usize) -> Vec<u8> {
        let mut packet = vec![0x45; 20 + length];
        packet[16..20].copy_from_slice(&target);
        packet
    }

    /// Two ends that know each other's keys.
    fn pair(suite: Suite, net: &str) -> (Esp, Esp) {
        let (a, b) = (vec![1; suite.material()], vec![2; suite.material()]);
        let side = |spi_in, spi_out, keys_in: &[u8], keys_out: &[u8]| Agreed {
            networks: vec![net.parse().unwrap()],
            suite,
            spi_in,
            spi_out,
            keys_in: keys_in.to_vec(),
            keys_out: keys_out.to_vec(),
            renew_after: Duration::from_secs(60),
        };
        let (mut one, mut other) = (Esp::default(), Esp::default());
        one.add(side(300, 400, &a, &b)).unwrap();
        other.add(side(400, 300, &b, &a)).unwrap();
        (one, other)
    }

    #[test]
    fn packets_come_through_once_and_unchanged() {
        for suite in SUITES {
            let (mut one, mut other) = pair(suite, "10.20.0.0/16");
            for length in 0..40 {
                let sent = packet([10, 20, 0, 5], length);
                let sealed = one.seal(&sent).unwrap();
                let mut changed = sealed.clone();
                changed[20] ^= 1;
                assert!(other.open(&changed).is_none());
                assert_eq!(other.open(&sealed), Some(sent), "{suite:?}");
                assert!(other.open(&sealed).is_none());
            }
            assert!(other.open(&[0, 0, 1, 144]).is_none());
            assert!(one.seal(&packet([10, 21, 0, 5], 9)).is_none());
        }
    }

    #[test]
    fn old_keys_still_open_what_was_on_its_way() {
        let (mut one, mut other) = pair(SUITES[0], "0.0.0.0/0");
        let late = one.seal(&packet([1, 1, 1, 1], 1)).unwrap();
        assert_eq!(other.retire(400).unwrap().spi_out, 300);
        assert!(other.is_empty() && other.open(&late).is_some());
        assert!(other.seal(&packet([1, 1, 1, 1], 1)).is_none());
        assert!(one.due().is_empty());
        one.postpone(300, Duration::ZERO);
        assert_eq!(one.due()[0].spi_in, 300);
    }
}
