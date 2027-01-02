//! IKE version 2: the gateway proves itself with a certificate or a pre-shared key, and the user
//! signs in inside.

use super::{
    super::{
        crypto::{BLOCK, Digest, cbc_decrypt, cbc_encrypt, random, same},
        failed,
    },
    Control, Given, ID_ADDRESS, Resend, TRY, Udp,
    eap::{Eap, Next},
    esp::{Agreed, Esp, Known, SUITES, Suite, gcm, nonce, shortened},
    group::Half,
    no_proposal, refused,
    wire::{HEADER, Header, Payloads, attribute, attributes, short},
    wrong_key,
};
use crate::{
    application::ports::{SignIn, VpnObserver},
    domain::vpn::{DH_GROUPS, IkeProof, IkeSettings, Net, VpnStep},
    error::AppResult,
};
use ring::aead::{Aad, Tag};
use std::{net::Ipv4Addr, time::Duration};

const VERSION: u8 = 0x20;
const STARTER: u8 = 0x08;
const ANSWERING: u8 = 0x20;

const INIT: u8 = 34;
const AUTH: u8 = 35;
const CHILD: u8 = 36;
const INFORMATIONAL: u8 = 37;

const SA: u8 = 33;
const KE: u8 = 34;
const ID_OURS: u8 = 35;
const ID_THEIRS: u8 = 36;
const CERTIFICATE: u8 = 37;
const WANTS_CERTIFICATE: u8 = 38;
const PROOF: u8 = 39;
const NONCE: u8 = 40;
const NOTIFY: u8 = 41;
const DELETE: u8 = 42;
const VENDOR: u8 = 43;
const FROM: u8 = 44;
const TO: u8 = 45;
const SEALED: u8 = 46;
const CONFIG: u8 = 47;
const EAP: u8 = 48;
const PIECE: u8 = 53;

const ID_NAME: u8 = 2;
const ID_MAIL: u8 = 3;

const NO_PROPOSAL: u16 = 14;
const OTHER_GROUP: u16 = 17;
const AUTH_FAILED: u16 = 24;
const NO_CHILDREN: u16 = 35;
const LATER: u16 = 43;
const NO_SUCH_CHILD: u16 = 44;
const INITIAL_CONTACT: u16 = 16384;
const PLACE_OURS: u16 = 16388;
const PLACE_THEIRS: u16 = 16389;
const COOKIE: u16 = 16390;
const RENEWS: u16 = 16393;
const TAKES_PIECES: u16 = 16430;
const HASHES: u16 = 16431;

const ADDRESS: u16 = 1;
const DNS: u16 = 3;
const SUBNET: u16 = 13;
const DOMAIN: u16 = 25;
const SPLIT_NETWORKS: u16 = 28676;

/// Tells FortiGate that this side understands its question for a code.
const VENDOR_CODES: [u8; 16] = *b"\xc1\xdc\x43\x50\x47\x6b\x98\xa4\x29\xb9\x17\x81\x91\x4c\xa4\x3e";
/// What every proof with a shared key is made with.
const PAD: &[u8] = b"Key Pad for IKEv2";
/// Gateways renew keys themselves, most of them long before this.
const RENEW: Duration = Duration::from_secs(43200 * 4 / 5);

/// How IKE messages are protected, and what keys are made with.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Way {
    suite: Suite,
    prf: Digest,
    group: u16,
}

fn prf_number(digest: Digest) -> u16 {
    match digest {
        Digest::Sha1 => 2,
        Digest::Sha256 => 5,
        Digest::Sha384 => 6,
        Digest::Sha512 => 7,
    }
}

fn integrity_number(digest: Digest) -> u16 {
    match digest {
        Digest::Sha1 => 2,
        Digest::Sha256 => 12,
        Digest::Sha384 => 13,
        Digest::Sha512 => 14,
    }
}

const HASHES_KNOWN: [Digest; 4] = [Digest::Sha512, Digest::Sha384, Digest::Sha256, Digest::Sha1];

/// A kind of transform, its number, and the length of its key in bits.
type Transform = (u8, u16, Option<u16>);

struct Proposal {
    number: u8,
    protocol: u8,
    spi: Vec<u8>,
    transforms: Vec<Transform>,
}

fn write_proposals(proposals: &[Proposal]) -> Vec<u8> {
    let mut out = Vec::new();
    for (index, proposal) in proposals.iter().enumerate() {
        let mut inside = vec![
            proposal.number,
            proposal.protocol,
            proposal.spi.len() as u8,
            proposal.transforms.len() as u8,
        ];
        inside.extend(&proposal.spi);
        for (index, (kind, number, bits)) in proposal.transforms.iter().enumerate() {
            let more = index + 1 < proposal.transforms.len();
            let length = if bits.is_some() { 12 } else { 8 };
            inside.extend([if more { 3 } else { 0 }, 0, 0, length, *kind, 0]);
            inside.extend(number.to_be_bytes());
            inside.extend(bits.iter().flat_map(|bits| short(14, *bits)));
        }
        out.extend([if index + 1 < proposals.len() { 2 } else { 0 }, 0]);
        out.extend((inside.len() as u16 + 4).to_be_bytes());
        out.extend(inside);
    }
    out
}

fn read_proposals(sa: &[u8]) -> Option<Vec<Proposal>> {
    let (list, _) = Payloads::read(2, sa)?;
    let read = |body: &[u8]| {
        let [number, protocol, size, _, rest @ ..] = body else {
            return None;
        };
        let (spi, rest) = rest.split_at_checked((*size).into())?;
        let (list, _) = Payloads::read(3, rest)?;
        let transforms = list.0.iter().map(|transform| {
            let [kind, _, high, low, rest @ ..] = transform.body.as_slice() else {
                return None;
            };
            let bits = attributes(rest)
                .iter()
                .find(|(kind, _)| *kind == 14)
                .and_then(|(_, bits)| Some(u16::from_be_bytes((*bits).try_into().ok()?)));
            Some((*kind, u16::from_be_bytes([*high, *low]), bits))
        });
        Some(Proposal {
            number: *number,
            protocol: *protocol,
            spi: spi.to_vec(),
            transforms: transforms.collect::<Option<_>>()?,
        })
    };
    list.0.iter().map(|proposal| read(&proposal.body)).collect()
}

impl Proposal {
    fn has(&self, transform: Transform) -> bool {
        self.transforms.contains(&transform)
    }

    fn group(&self, groups: &[u16]) -> Option<u16> {
        groups
            .iter()
            .copied()
            .find(|group| self.has((4, *group, None)))
    }

    fn suite(&self) -> Option<Suite> {
        SUITES.into_iter().find(|suite| {
            suite_transforms(*suite)
                .iter()
                .all(|wanted| self.has(*wanted))
        })
    }

    /// The best way for IKE itself among what is offered here.
    fn way(&self, groups: &[u16]) -> Option<Way> {
        Some(Way {
            suite: self.suite().filter(|_| self.protocol == 1)?,
            prf: HASHES_KNOWN
                .into_iter()
                .find(|digest| self.has((2, prf_number(*digest), None)))?,
            group: self.group(groups)?,
        })
    }
}

fn suite_transforms(suite: Suite) -> Vec<Transform> {
    let bits = Some(suite.key as u16 * 8);
    match suite.digest {
        None => vec![(1, 20, bits)],
        Some(digest) => vec![(1, 12, bits), (3, integrity_number(digest), None)],
    }
}

fn way_transforms(way: Way) -> Vec<Transform> {
    let mut all = suite_transforms(way.suite);
    all.extend([(2, prf_number(way.prf), None), (4, way.group, None)]);
    all
}

/// Ciphers that check their data can't stand in one proposal with those that don't.
fn cipher_choices() -> [Vec<Transform>; 2] {
    let (mut with, mut without) = (Vec::new(), Vec::new());
    for suite in SUITES {
        let list = if suite.digest.is_some() {
            &mut without
        } else {
            &mut with
        };
        for transform in suite_transforms(suite) {
            if !list.contains(&transform) {
                list.push(transform);
            }
        }
    }
    [with, without]
}

fn offer_ike(groups: &[u16]) -> Vec<u8> {
    let proposals = cipher_choices()
        .into_iter()
        .zip(1..)
        .map(|(mut transforms, number)| {
            transforms.extend(HASHES_KNOWN.map(|digest| (2, prf_number(digest), None)));
            transforms.extend(groups.iter().map(|group| (4, *group, None)));
            Proposal {
                number,
                protocol: 1,
                spi: Vec::new(),
                transforms,
            }
        });
    write_proposals(&proposals.collect::<Vec<_>>())
}

fn offer_esp(spi: u32, group: Option<u16>) -> Vec<u8> {
    let proposals = cipher_choices()
        .into_iter()
        .zip(1..)
        .map(|(mut transforms, number)| {
            transforms.extend(group.map(|group| (4, group, None)));
            transforms.push((5, 0, None));
            Proposal {
                number,
                protocol: 3,
                spi: spi.to_be_bytes().into(),
                transforms,
            }
        });
    write_proposals(&proposals.collect::<Vec<_>>())
}

fn notify(kind: u16, data: &[u8]) -> Vec<u8> {
    [&[0, 0], &kind.to_be_bytes()[..], data].concat()
}

fn read_notify(body: &[u8]) -> Option<(u16, &[u8])> {
    let kind = u16::from_be_bytes(body.get(2..4)?.try_into().ok()?);
    Some((kind, body.get(4 + usize::from(body[1])..)?))
}

fn notices(payloads: &Payloads) -> impl Iterator<Item = (u16, &[u8])> {
    payloads.all(NOTIFY).filter_map(read_notify)
}

/// The first error that the gateway reports.
fn error_of(payloads: &Payloads) -> Option<u16> {
    notices(payloads)
        .map(|(kind, _)| kind)
        .find(|kind| *kind < 16384)
}

fn prf_plus(prf: Digest, key: &[u8], seed: &[u8], length: usize) -> Vec<u8> {
    let (mut out, mut last) = (Vec::new(), Vec::new());
    for number in 1..=255 {
        last = prf.hmac(key, &[&last, seed, &[number]]);
        out.extend(&last);
        if out.len() >= length {
            break;
        }
    }
    out.truncate(length);
    out
}

/// Protects messages in one direction.
struct Seal {
    suite: Suite,
    integrity: Vec<u8>,
    key: Vec<u8>,
}

impl Seal {
    /// Encrypts payloads into a message.
    fn seal(&self, mut header: Header, payloads: &Payloads) -> Vec<u8> {
        let mut inside = payloads.write();
        let (iv, tag, align) = match self.suite.digest {
            None => (random::<8>().to_vec(), 16, 1),
            Some(digest) => (random::<BLOCK>().to_vec(), shortened(digest), BLOCK),
        };
        let padding = (align - (inside.len() + 1) % align) % align;
        inside.extend(std::iter::repeat_n(0, padding));
        inside.push(padding as u8);
        header.first = SEALED;
        let length = 4 + iv.len() + inside.len() + tag;
        let mut out = header.write(length);
        out.extend([payloads.first(), 0]);
        out.extend((length as u16).to_be_bytes());
        match self.suite.digest {
            None => {
                let (key, salt) = self.gcm();
                let iv: [u8; 8] = iv.try_into().expect("eight bytes");
                let tag = key
                    .seal_in_place_separate_tag(nonce(salt, iv), Aad::from(&out), &mut inside)
                    .expect("a short message");
                out.extend(iv);
                out.extend(inside);
                out.extend(tag.as_ref());
            }
            Some(digest) => {
                cbc_encrypt(&self.key, &iv, &mut inside).expect("whole blocks and a proper key");
                out.extend(iv);
                out.extend(inside);
                let proof = digest.hmac(&self.integrity, &[&out]);
                out.extend(&proof[..tag]);
            }
        }
        out
    }

    fn gcm(&self) -> (ring::aead::LessSafeKey, [u8; 4]) {
        let (key, salt) = self.key.split_at(self.suite.key);
        (
            gcm(key).expect("a proper key"),
            salt.try_into().expect("four bytes"),
        )
    }

    /// Decrypts what starts at `at` in the message, and takes the padding off.
    fn open(&self, message: &[u8], at: usize) -> Option<Vec<u8>> {
        let mut inside = match self.suite.digest {
            None => {
                let (key, salt) = self.gcm();
                let iv: [u8; 8] = message.get(at..at + 8)?.try_into().ok()?;
                let rest = &message[at + 8..];
                let (data, tag) = rest.split_at_checked(rest.len().checked_sub(16)?)?;
                let mut data = data.to_vec();
                let aad = Aad::from(&message[..at]);
                let tag = Tag::try_from(tag).ok()?;
                key.open_in_place_separate_tag(nonce(salt, iv), aad, tag, &mut data, 0..)
                    .ok()?;
                data
            }
            Some(digest) => {
                let end = message.len().checked_sub(shortened(digest))?;
                let (signed, proof) = message.split_at(end);
                let right = digest.hmac(&self.integrity, &[signed]);
                if !same(&right[..proof.len()], proof) {
                    return None;
                }
                let mut data = signed.get(at + BLOCK..)?.to_vec();
                cbc_decrypt(&self.key, &signed[at..at + BLOCK], &mut data)?;
                data
            }
        };
        let padding = usize::from(*inside.last()?);
        inside.truncate(inside.len().checked_sub(padding + 1)?);
        Some(inside)
    }
}

/// The number of a message, the kind of its first payload, and its parts.
type Pieces = (u32, u8, Vec<Option<Vec<u8>>>);

/// What both sides know of each other, and every message goes under.
struct Ike {
    spis: [u8; 16],
    /// This side started it, which every message says.
    is_ours: bool,
    way: Way,
    /// Makes the keys for packets.
    derive: Vec<u8>,
    /// Go into the proofs of who is who.
    prove_ours: Vec<u8>,
    prove_theirs: Vec<u8>,
    ours: Seal,
    theirs: Seal,
    /// The number of this side's next request, and of the gateway's.
    next: u32,
    expected: u32,
    last_answer: Option<Vec<u8>>,
    /// A long message that is still coming in, with the kind of its first payload.
    pieces: Option<Pieces>,
}

impl Ike {
    fn new(way: Way, seed: &[u8], nonces: &[u8], spis: [u8; 16], is_ours: bool) -> Self {
        let size = way.prf.len();
        let integrity = way.suite.digest.map_or(0, Digest::len);
        let cipher = way.suite.key + if way.suite.digest.is_some() { 0 } else { 4 };
        let seeds = [nonces, &spis].concat();
        let all = prf_plus(way.prf, seed, &seeds, size * 3 + integrity * 2 + cipher * 2);
        let mut rest = all.as_slice();
        let mut take = |length: usize| {
            let (part, left) = rest.split_at(length);
            rest = left;
            part.to_vec()
        };
        let derive = take(size);
        let (check_i, check_r) = (take(integrity), take(integrity));
        let (key_i, key_r) = (take(cipher), take(cipher));
        let (prove_i, prove_r) = (take(size), take(size));
        let seal = |integrity, key| Seal {
            suite: way.suite,
            integrity,
            key,
        };
        let (starter, answerer) = (seal(check_i, key_i), seal(check_r, key_r));
        let (ours, theirs, prove_ours, prove_theirs) = if is_ours {
            (starter, answerer, prove_i, prove_r)
        } else {
            (answerer, starter, prove_r, prove_i)
        };
        Self {
            spis,
            is_ours,
            way,
            derive,
            prove_ours,
            prove_theirs,
            ours,
            theirs,
            next: 0,
            expected: 0,
            last_answer: None,
            pieces: None,
        }
    }

    fn header(&self, exchange: u8, id: u32, is_answer: bool) -> Header {
        Header {
            spis: self.spis,
            first: 0,
            version: VERSION,
            exchange,
            flags: if self.is_ours { STARTER } else { 0 } | if is_answer { ANSWERING } else { 0 },
            id,
        }
    }

    /// Writes the next request and returns its number too.
    fn request(&mut self, exchange: u8, payloads: &Payloads) -> (u32, Vec<u8>) {
        let id = self.next;
        self.next += 1;
        (
            id,
            self.ours.seal(self.header(exchange, id, false), payloads),
        )
    }

    fn answer(&mut self, header: &Header, payloads: &Payloads) -> Vec<u8> {
        let message = self
            .ours
            .seal(self.header(header.exchange, header.id, true), payloads);
        self.expected = header.id + 1;
        self.last_answer = Some(message.clone());
        message
    }

    /// Opens a message from the gateway. `None` when it isn't genuine, or not all here yet.
    fn open(&mut self, message: &[u8]) -> Option<(Header, Payloads)> {
        let (header, body) = Header::read(message)?;
        let message = &message[..HEADER + body.len()];
        let from_starter = header.flags & STARTER != 0;
        if header.spis != self.spis || from_starter == self.is_ours {
            return None;
        }
        let first = *body.first()?;
        let inside = match header.first {
            SEALED => self.theirs.open(message, HEADER + 4)?,
            PIECE => {
                let inside = self.theirs.open(message, HEADER + 8)?;
                let number = usize::from(u16::from_be_bytes([body[4], body[5]]));
                let total = usize::from(u16::from_be_bytes([body[6], body[7]]));
                if number == 0 || number > total || total > 64 {
                    return None;
                }
                let is_same = |(id, _, all): &Pieces| *id == header.id && all.len() == total;
                if !self.pieces.as_ref().is_some_and(is_same) {
                    self.pieces = Some((header.id, 0, vec![None; total]));
                }
                let (_, kind, all) = self.pieces.as_mut()?;
                if number == 1 {
                    *kind = first;
                }
                all[number - 1] = Some(inside);
                if all.iter().any(Option::is_none) {
                    return None;
                }
                let (_, kind, all) = self.pieces.take()?;
                let inside: Vec<u8> = all.into_iter().flatten().flatten().collect();
                return Some((header, Payloads::read(kind, &inside)?.0));
            }
            _ => return None,
        };
        Some((header, Payloads::read(first, &inside)?.0))
    }

    /// Takes the answer to request `id` out of whatever comes.
    fn answer_to(&mut self, id: u32, message: &[u8]) -> Option<Payloads> {
        let (header, payloads) = self.open(message)?;
        (header.id == id && header.flags & ANSWERING != 0).then_some(payloads)
    }

    /// The keys for packets, each direction apart.
    fn packet_keys(&self, suite: Suite, secret: &[u8], nonces: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let length = suite.material();
        let seed = [secret, nonces].concat();
        let mut all = prf_plus(self.way.prf, &self.derive, &seed, length * 2);
        let second = all.split_off(length);
        (all, second)
    }

    /// Signs what one side said at the very start, and who it is.
    fn proof(
        &self,
        secret: &[u8],
        is_ours: bool,
        hello: &[u8],
        nonce: &[u8],
        id: &[u8],
    ) -> Vec<u8> {
        let prf = self.way.prf;
        let key = prf.hmac(secret, &[PAD]);
        prf.hmac(&key, &[&self.signed(is_ours, hello, nonce, id)])
    }

    fn signed(&self, is_ours: bool, hello: &[u8], nonce: &[u8], id: &[u8]) -> Vec<u8> {
        let key = if is_ours {
            &self.prove_ours
        } else {
            &self.prove_theirs
        };
        [hello, nonce, &self.way.prf.hmac(key, &[id])].concat()
    }
}

/// The traffic that goes through: everything between two ranges of addresses.
fn selector(net: Net) -> Vec<u8> {
    let (first, last) = net.bounds();
    let mut out = vec![1, 0, 0, 0, 7, 0, 0, 16, 0, 0, 0xff, 0xff];
    out.extend(first.octets());
    out.extend(last.octets());
    out
}

/// Networks out of a list of ranges. A range that is no network becomes several.
fn read_selectors(body: &[u8]) -> Vec<Net> {
    let mut out = Vec::new();
    let mut rest = body.get(4..).unwrap_or_default();
    while let [kind, _, high, low, ..] = *rest {
        let length = usize::from(u16::from_be_bytes([high, low]));
        let Some(one) = rest.get(..length).filter(|one| one.len() >= 8) else {
            break;
        };
        rest = &rest[length..];
        let Some(ends) = one.get(8..16).filter(|_| kind == 7) else {
            continue;
        };
        let [a, b, c, d, e, f, g, h] = ends.try_into().expect("eight bytes");
        let mut first = u64::from(u32::from_be_bytes([a, b, c, d]));
        let last = u64::from(u32::from_be_bytes([e, f, g, h]));
        while first <= last {
            // The biggest network that starts here and doesn't go too far.
            let bits = (0..=32)
                .rev()
                .find(|bits| first % (1u64 << bits) == 0 && first + (1u64 << bits) - 1 <= last);
            let bits = bits.unwrap_or(0);
            out.extend(Net::new(Ipv4Addr::from_bits(first as u32), 32 - bits as u8));
            first += 1 << bits;
        }
    }
    out
}

/// What the gateway is told and asked while connecting.
pub(super) struct Asked<'a> {
    pub settings: &'a IkeSettings,
    pub key: &'a [u8],
    pub sign_in: &'a SignIn,
    /// The group to begin with. The gateway may name another.
    pub group: u16,
    /// Whether FortiGate may ask for a code in its own way.
    pub takes_codes: bool,
}

/// What a gateway shows to prove who it is.
pub(super) struct Shown<'a> {
    /// Its certificate first, then those of its issuers.
    pub certificates: Vec<&'a [u8]>,
    /// The number of the method in the proof, and what it says.
    pub method: u8,
    pub proof: &'a [u8],
    pub signed: &'a [u8],
}

/// Looks at a certificate and the proof made with it.
#[async_trait::async_trait]
pub(super) trait Judge: Sync {
    async fn judge(&self, shown: Shown<'_>) -> AppResult<()>;
}

pub(super) enum Outcome {
    Connected {
        control: Box<V2>,
        esp: Esp,
        given: Given,
        group: u16,
    },
    Refused,
}

struct Hello {
    ike: Ike,
    nonce: [u8; 32],
    their_nonce: Vec<u8>,
    message: Vec<u8>,
    answer: Vec<u8>,
    their_group: u16,
}

/// The first exchange: keys for everything that follows, without knowing yet with whom.
async fn hello(udp: &mut Udp, asked: &Asked<'_>) -> AppResult<Hello> {
    let groups = asked
        .settings
        .group
        .map_or_else(|| DH_GROUPS.to_vec(), |group| vec![group]);
    let ours: [u8; 8] = random();
    let nonce = random::<32>();
    let mut spis = [0; 16];
    spis[..8].copy_from_slice(&ours);
    let mut half = Half::new(asked.group).ok_or_else(no_proposal)?;
    let mut cookie: Option<Vec<u8>> = None;
    // Once for the cookie, once for the group, and once more in case both change.
    for _ in 0..4 {
        let mut payloads = Payloads::default();
        if let Some(cookie) = &cookie {
            payloads = payloads.with(NOTIFY, notify(COOKIE, cookie));
        }
        let key = [&half.group.to_be_bytes()[..], &[0, 0], &half.public].concat();
        // Our own place is never right, so that packets travel inside UDP.
        let there = Digest::Sha1.hash(&[&spis, &udp.place()]);
        let hashes: Vec<u8> = [2u16, 3, 4]
            .iter()
            .flat_map(|hash| hash.to_be_bytes())
            .collect();
        payloads = payloads
            .with(SA, offer_ike(&groups))
            .with(KE, key)
            .with(NONCE, nonce)
            .with(NOTIFY, notify(PLACE_OURS, &random::<20>()))
            .with(NOTIFY, notify(PLACE_THEIRS, &there))
            .with(NOTIFY, notify(TAKES_PIECES, &[]))
            .with(NOTIFY, notify(HASHES, &hashes));
        if asked.takes_codes {
            payloads = payloads.with(VENDOR, VENDOR_CODES);
        }
        let header = Header {
            spis,
            first: payloads.first(),
            version: VERSION,
            exchange: INIT,
            flags: STARTER,
            id: 0,
        };
        let message = header.message(&payloads.write());
        let (header, payloads, answer) = udp
            .ask(&message, TRY * 2, |answer| {
                let (header, body) = Header::read(answer)?;
                if header.starter() != ours
                    || header.exchange != INIT
                    || header.flags & ANSWERING == 0
                {
                    return None;
                }
                let (payloads, _) = Payloads::read(header.first, body)?;
                Some(Ok((
                    header,
                    payloads,
                    answer[..HEADER + body.len()].to_vec(),
                )))
            })
            .await?;
        if let Some((_, value)) = notices(&payloads).find(|(kind, _)| *kind == COOKIE) {
            cookie = Some(value.to_vec());
            continue;
        }
        match error_of(&payloads) {
            Some(OTHER_GROUP) => {
                let wanted = notices(&payloads).find(|(kind, _)| *kind == OTHER_GROUP);
                let wanted =
                    wanted.and_then(|(_, group)| Some(u16::from_be_bytes(group.try_into().ok()?)));
                let wanted = wanted.filter(|group| groups.contains(group) && *group != half.group);
                half = wanted.and_then(Half::new).ok_or_else(no_proposal)?;
                continue;
            }
            Some(NO_PROPOSAL) => return Err(no_proposal()),
            Some(_) => return Err(failed("an error in the first answer")),
            None => {}
        }
        let strange = || failed("an incomplete first answer");
        let picked = read_proposals(payloads.get(SA).ok_or_else(strange)?).ok_or_else(strange)?;
        let way = picked
            .first()
            .and_then(|one| one.way(&[half.group]))
            .ok_or_else(no_proposal)?;
        let their_key = payloads
            .get(KE)
            .and_then(|body| body.get(4..))
            .ok_or_else(strange)?;
        let their_nonce = payloads.get(NONCE).ok_or_else(strange)?.to_vec();
        let secret = half.agree(their_key).ok_or_else(strange)?;
        let nonces = [&nonce[..], &their_nonce].concat();
        let seed = way.prf.hmac(&nonces, &[&secret]);
        let mut ike = Ike::new(way, &seed, &nonces, header.spis, true);
        ike.next = 1;
        return Ok(Hello {
            ike,
            nonce,
            their_nonce,
            message,
            answer,
            their_group: way.group,
        });
    }
    Err(no_proposal())
}

fn everything() -> Net {
    Net::new(Ipv4Addr::UNSPECIFIED, 0).expect("a proper prefix")
}

pub(super) async fn connect(
    udp: &mut Udp,
    observer: &dyn VpnObserver,
    asked: &Asked<'_>,
    judge: &dyn Judge,
) -> AppResult<Outcome> {
    let mut hello = hello(udp, asked).await?;
    udp.float();
    let ike = &mut hello.ike;
    let mut esp = Esp::default();
    let spi = esp.new_spi();
    let id = match &asked.settings.peer_id {
        Some(id) => {
            let kind = if id.contains('@') { ID_MAIL } else { ID_NAME };
            [&[kind, 0, 0, 0], id.as_bytes()].concat()
        }
        None => [&[ID_ADDRESS, 0, 0, 0][..], &udp.own_address().octets()].concat(),
    };
    let mut wanted = vec![1, 0, 0, 0];
    for kind in [ADDRESS, DNS, SUBNET, DOMAIN, SPLIT_NETWORKS] {
        wanted.extend(attribute(kind, &[]));
    }
    // Leaving out the proof here means that the user signs in instead.
    let mut payloads = Payloads::default()
        .with(ID_OURS, id.clone())
        .with(NOTIFY, notify(INITIAL_CONTACT, &[]));
    if asked.settings.proof == IkeProof::Certificate {
        payloads = payloads.with(WANTS_CERTIFICATE, [4]);
    }
    payloads = payloads
        .with(CONFIG, wanted)
        .with(SA, offer_esp(spi, None))
        .with(FROM, selector(everything()))
        .with(TO, selector(everything()));
    let answer = exchange(udp, ike, &payloads).await?;
    match error_of(&answer) {
        Some(AUTH_FAILED) => {
            return Err(match asked.settings.proof {
                IkeProof::SharedKey => wrong_key(),
                IkeProof::Certificate => refused(),
            });
        }
        Some(NO_PROPOSAL) => return Err(no_proposal()),
        Some(_) => return Err(failed("an error before signing in")),
        None => {}
    }

    // Nothing about the user goes out before the gateway has proven itself.
    let strange = || failed("the gateway didn't prove who it is");
    let their_id = answer.get(ID_THEIRS).ok_or_else(strange)?.to_vec();
    let (&[method, _, _, _], proof) = answer
        .get(PROOF)
        .and_then(|body| body.split_first_chunk::<4>())
        .ok_or_else(strange)?;
    match (asked.settings.proof, method) {
        (IkeProof::SharedKey, 2) => {
            let right = ike.proof(asked.key, false, &hello.answer, &hello.nonce, &their_id);
            if !same(&right, proof) {
                return Err(wrong_key());
            }
        }
        (IkeProof::Certificate, 1..) if method != 2 => {
            let certificates = answer
                .all(CERTIFICATE)
                .filter(|body| body.first() == Some(&4));
            let signed = ike.signed(false, &hello.answer, &hello.nonce, &their_id);
            let shown = Shown {
                certificates: certificates.map(|body| &body[1..]).collect(),
                method,
                proof,
                signed: &signed,
            };
            judge.judge(shown).await?;
        }
        _ => {
            return Err(failed(
                "the gateway proves itself in another way than set up",
            ));
        }
    }

    observer.step(VpnStep::SignIn);
    let mut eap = Eap::new(&asked.sign_in.username, asked.sign_in.password.expose());
    let mut question = answer;
    let mut wrong = false;
    let key = loop {
        if let Some(kind) = error_of(&question) {
            tracing::info!(kind, "the gateway ended the sign-in");
            observer.note(format!("the gateway ended the sign-in with {kind}"));
            return Ok(Outcome::Refused);
        }
        let next = eap.take(
            question
                .get(EAP)
                .ok_or_else(|| failed("no sign-in was asked for"))?,
        );
        observer.note(format!("EAP: {}", next.name()));
        let message = match next {
            Next::Send(message) => message,
            Next::Code(prompt) => {
                let code = observer.code(wrong, prompt).await?;
                wrong = true;
                eap.code(code.expose())
            }
            Next::Refused => return Ok(Outcome::Refused),
            Next::Done(key) => break key,
            Next::Strange => return Err(failed("an unknown message in the sign-in")),
        };
        question = exchange(udp, ike, &Payloads::default().with(EAP, message)).await?;
    };

    observer.step(VpnStep::GetAddress);
    // Some ways to sign in leave no key of their own.
    let secret = |own: &[u8]| key.map_or_else(|| own.to_vec(), |key| key.to_vec());
    let proof = ike.proof(
        &secret(&ike.prove_ours),
        true,
        &hello.message,
        &hello.their_nonce,
        &id,
    );
    let payloads = Payloads::default().with(PROOF, [&[2, 0, 0, 0], &proof[..]].concat());
    let answer = exchange(udp, ike, &payloads).await?;
    if let Some(kind) = error_of(&answer) {
        tracing::info!(kind, "the gateway ended the attempt");
        observer.note(format!("the gateway ended the attempt with {kind}"));
        return match kind {
            AUTH_FAILED => Ok(Outcome::Refused),
            NO_PROPOSAL => Err(no_proposal()),
            _ => Err(refused()),
        };
    }
    let right = ike.proof(
        &secret(&ike.prove_theirs),
        false,
        &hello.answer,
        &hello.nonce,
        &their_id,
    );
    let given_proof = answer.get(PROOF).and_then(|body| body.get(4..));
    if !given_proof.is_some_and(|proof| same(proof, &right)) {
        return Err(failed(
            "the gateway didn't prove that it signed the user in",
        ));
    }
    let given = answer.get(CONFIG).and_then(read_given);
    let mut given = given.ok_or_else(|| failed("the gateway gave no address"))?;
    let nonces = [&hello.nonce[..], &hello.their_nonce].concat();
    let agreed = take_child(ike, &answer, spi, &[], &nonces).ok_or_else(no_proposal)?;
    let leads: Vec<Net> = agreed
        .networks
        .iter()
        .copied()
        .filter(|net| !net.is_everything())
        .collect();
    if given.networks.is_empty() {
        given.networks = leads;
    }
    esp.add(agreed).ok_or_else(no_proposal)?;
    Ok(Outcome::Connected {
        control: Box::new(V2 {
            ike: hello.ike,
            old: Vec::new(),
            waiting: None,
            plain_renewal: false,
            over: false,
            address: given.address,
        }),
        esp,
        given,
        group: hello.their_group,
    })
}

async fn exchange(udp: &mut Udp, ike: &mut Ike, payloads: &Payloads) -> AppResult<Payloads> {
    let (id, message) = ike.request(AUTH, payloads);
    // Checking a password can take the gateway a while, as another server may have to.
    udp.ask(&message, TRY * 7, |answer| {
        ike.answer_to(id, answer).map(Ok)
    })
    .await
}

fn read_given(body: &[u8]) -> Option<Given> {
    let all = attributes(body.get(4..)?);
    let address = |value: &[u8]| -> Option<Ipv4Addr> {
        let four: [u8; 4] = value.get(..4)?.try_into().ok()?;
        Some(four.into()).filter(|address: &Ipv4Addr| !address.is_unspecified())
    };
    let each = |wanted| {
        let found = all.iter().filter(move |(kind, _)| *kind == wanted);
        found.map(|(_, value)| *value)
    };
    let subnets = each(SUBNET).chain(each(SPLIT_NETWORKS).flat_map(|list| {
        let (each, _) = list.as_chunks::<14>();
        each.iter().map(<[u8; 14]>::as_slice)
    }));
    Some(Given {
        address: each(ADDRESS).find_map(address)?,
        dns: each(DNS).filter_map(address).collect(),
        domains: each(DOMAIN)
            .filter_map(|name| String::from_utf8(name.to_vec()).ok())
            .filter(|name| !name.is_empty())
            .collect(),
        networks: subnets
            .filter_map(|one| {
                let first: [u8; 4] = one.get(..4)?.try_into().ok()?;
                let mask: [u8; 4] = one.get(4..8)?.try_into().ok()?;
                Net::with_netmask(first.into(), mask.into())
            })
            .collect(),
    })
}

/// Reads the gateway's pick for packets, asked for by this side.
fn take_child(
    ike: &Ike,
    answer: &Payloads,
    spi: u32,
    secret: &[u8],
    nonces: &[u8],
) -> Option<Agreed> {
    let picked = read_proposals(answer.get(SA)?)?;
    let picked = picked.first().filter(|picked| picked.protocol == 3)?;
    let suite = picked.suite()?;
    let (keys_out, keys_in) = ike.packet_keys(suite, secret, nonces);
    Some(Agreed {
        networks: read_selectors(answer.get(TO)?),
        suite,
        spi_in: spi,
        spi_out: u32::from_be_bytes(picked.spi.as_slice().try_into().ok()?),
        keys_in,
        keys_out,
        renew_after: RENEW,
    })
}

/// What an answer is awaited for.
enum Wait {
    /// Whether the gateway is there.
    Presence,
    Child {
        spi: u32,
        old: Known,
        nonce: [u8; 32],
        half: Option<Half>,
    },
    /// Nothing depends on it.
    Goodbye,
}

struct Waiting {
    id: u32,
    what: Wait,
    resend: Resend,
}

/// Looks after a connection that is up.
pub(super) struct V2 {
    ike: Ike,
    /// Keys that the gateway has replaced but not taken away yet.
    old: Vec<Ike>,
    waiting: Option<Waiting>,
    /// The gateway didn't want a new exchange of keys with every renewal.
    plain_renewal: bool,
    over: bool,
    address: Ipv4Addr,
}

impl V2 {
    fn ask(&mut self, exchange: u8, payloads: &Payloads, what: Wait) -> Vec<u8> {
        let (id, message) = self.ike.request(exchange, payloads);
        self.waiting = Some(Waiting {
            id,
            what,
            resend: Resend::new(message.clone()),
        });
        message
    }

    fn renew(&mut self, esp: &Esp, old: Known) -> Option<Vec<u8>> {
        let spi = esp.new_spi();
        let nonce = random::<32>();
        let half = (!self.plain_renewal)
            .then(|| Half::new(self.ike.way.group))
            .flatten();
        let group = half.as_ref().map(|half| half.group);
        let renews = [
            &[3, 4],
            &RENEWS.to_be_bytes()[..],
            &old.spi_in.to_be_bytes(),
        ]
        .concat();
        let mut payloads = Payloads::default()
            .with(NOTIFY, renews)
            .with(SA, offer_esp(spi, group))
            .with(NONCE, nonce);
        if let Some(half) = &half {
            let key = [&half.group.to_be_bytes()[..], &[0, 0], &half.public].concat();
            payloads = payloads.with(KE, key);
        }
        payloads = payloads
            .with(FROM, selector(Net::new(self.address, 32)?))
            .with(TO, selectors(&old.networks));
        let what = Wait::Child {
            spi,
            old,
            nonce,
            half,
        };
        Some(self.ask(CHILD, &payloads, what))
    }

    /// Takes the answer to a request of this side.
    fn answered(&mut self, esp: &mut Esp, payloads: &Payloads) -> Option<Vec<u8>> {
        let Wait::Child {
            spi,
            old,
            nonce,
            half,
        } = self.waiting.take()?.what
        else {
            return None;
        };
        if let Some(kind) = error_of(payloads) {
            tracing::info!(kind, "the gateway didn't renew the keys");
            // Once more without a new exchange of keys, or again after a while.
            let is_plain = !self.plain_renewal && matches!(kind, NO_PROPOSAL | OTHER_GROUP);
            self.plain_renewal |= is_plain;
            let wait = if is_plain { 1 } else { 60 };
            esp.postpone(old.spi_in, Duration::from_secs(wait));
            return None;
        }
        let secret = match (half, payloads.get(KE).and_then(|body| body.get(4..))) {
            (Some(half), Some(public)) => half.agree(public)?,
            _ => Vec::new(),
        };
        let nonces = [&nonce[..], payloads.get(NONCE)?].concat();
        let agreed = take_child(&self.ike, payloads, spi, &secret, &nonces)?;
        esp.add(agreed)?;
        esp.retire(old.spi_in);
        let body = [&[3, 4, 0, 1][..], &old.spi_in.to_be_bytes()].concat();
        let payloads = Payloads::default().with(DELETE, body);
        Some(self.ask(INFORMATIONAL, &payloads, Wait::Goodbye))
    }

    /// Answers a request for new keys, for packets or for IKE itself.
    fn create(&mut self, esp: &mut Esp, asked: &Payloads) -> Result<Payloads, u16> {
        let offered = asked.get(SA).and_then(read_proposals).ok_or(NO_PROPOSAL)?;
        let their_nonce = asked.get(NONCE).ok_or(NO_PROPOSAL)?;
        let nonce = random::<32>();
        let nonces = [their_nonce, &nonce].concat();
        let key = asked.get(KE).and_then(|body| body.split_first_chunk::<4>());
        let agree = |wanted: u16| {
            let (head, public) = key.ok_or(OTHER_GROUP)?;
            if u16::from_be_bytes([head[0], head[1]]) != wanted {
                return Err(OTHER_GROUP);
            }
            let half = Half::new(wanted).ok_or(NO_PROPOSAL)?;
            let ours = [&wanted.to_be_bytes()[..], &[0, 0], &half.public].concat();
            Ok((ours, half.agree(public).ok_or(NO_PROPOSAL)?))
        };
        // The group of the key that came along is the one to take.
        let mut groups: Vec<u16> = key
            .iter()
            .map(|(head, _)| u16::from_be_bytes([head[0], head[1]]))
            .collect();
        groups.extend(DH_GROUPS);

        if offered.first().is_some_and(|offer| offer.protocol == 1) {
            let found = offered
                .iter()
                .find_map(|offer| Some((offer, offer.way(&groups)?)));
            let (offer, way) = found.ok_or(NO_PROPOSAL)?;
            let (ours, secret) = agree(way.group)?;
            let mut spis = [0; 16];
            let theirs = offer.spi.as_slice().try_into().map_err(|_| NO_PROPOSAL)?;
            let theirs: [u8; 8] = theirs;
            let own: [u8; 8] = random();
            spis[..8].copy_from_slice(&theirs);
            spis[8..].copy_from_slice(&own);
            let parts: [&[u8]; 2] = [&secret, &nonces];
            let seed = self.ike.way.prf.hmac(&self.ike.derive, &parts);
            let new = Ike::new(way, &seed, &nonces, spis, false);
            let picked = Proposal {
                number: offer.number,
                protocol: 1,
                spi: own.to_vec(),
                transforms: way_transforms(way),
            };
            // The answer still goes under the old keys.
            self.old.push(std::mem::replace(&mut self.ike, new));
            return Ok(Payloads::default()
                .with(SA, write_proposals(&[picked]))
                .with(NONCE, nonce)
                .with(KE, ours));
        }

        let renews = asked
            .all(NOTIFY)
            .find(|body| body.get(2..4) == Some(&RENEWS.to_be_bytes()));
        let old =
            renews.and_then(|body| Some(u32::from_be_bytes(body.get(4..8)?.try_into().ok()?)));
        // Only one connection is wanted, so there is nothing to add to it.
        let old = old.ok_or(NO_CHILDREN)?;
        let old = esp.by_gateway_spi(old).ok_or(NO_SUCH_CHILD)?;
        let found = offered.iter().find_map(|offer| {
            let suite = offer
                .suite()
                .filter(|_| offer.protocol == 3 && offer.has((5, 0, None)))?;
            Some((offer, suite))
        });
        let (offer, suite) = found.ok_or(NO_PROPOSAL)?;
        let group = offer.group(&groups);
        let (ours, secret) = match group {
            Some(group) => {
                let (ours, secret) = agree(group)?;
                (Some(ours), secret)
            }
            None => (None, Vec::new()),
        };
        let spi = esp.new_spi();
        let mut transforms = suite_transforms(suite);
        transforms.extend(group.map(|group| (4, group, None)));
        transforms.push((5, 0, None));
        let picked = Proposal {
            number: offer.number,
            protocol: 3,
            spi: spi.to_be_bytes().into(),
            transforms,
        };
        let (keys_in, keys_out) = self.ike.packet_keys(suite, &secret, &nonces);
        let (from, to) = asked.get(FROM).zip(asked.get(TO)).ok_or(NO_PROPOSAL)?;
        let agreed = Agreed {
            networks: read_selectors(from),
            suite,
            spi_in: spi,
            spi_out: u32::from_be_bytes(offer.spi.as_slice().try_into().map_err(|_| NO_PROPOSAL)?),
            keys_in,
            keys_out,
            renew_after: RENEW,
        };
        let mut payloads = Payloads::default()
            .with(SA, write_proposals(&[picked]))
            .with(NONCE, nonce);
        if let Some(ours) = ours {
            payloads = payloads.with(KE, ours);
        }
        payloads = payloads.with(FROM, from).with(TO, to);
        esp.add(agreed).ok_or(NO_PROPOSAL)?;
        // The gateway takes the old ones away itself.
        let _ = old;
        Ok(payloads)
    }

    /// Takes away what the gateway no longer wants. Returns what belongs to it on this side.
    fn removed(&mut self, esp: &mut Esp, asked: &Payloads) -> Payloads {
        let mut gone = Vec::new();
        for body in asked.all(DELETE).filter(|body| body.first() == Some(&3)) {
            for spi in body.get(4..).unwrap_or_default().as_chunks::<4>().0 {
                let spi = u32::from_be_bytes(*spi);
                if let Some(known) = esp.by_gateway_spi(spi) {
                    esp.retire(known.spi_in);
                    gone.extend(known.spi_in.to_be_bytes());
                }
            }
        }
        if gone.is_empty() {
            return Payloads::default();
        }
        let count = (gone.len() / 4) as u16;
        let body = [&[3, 4][..], &count.to_be_bytes(), &gone].concat();
        Payloads::default().with(DELETE, body)
    }

    /// Deals with a request that came under keys that were replaced.
    fn under_old(&mut self, message: &[u8]) -> Option<Vec<u8>> {
        for at in 0..self.old.len() {
            let old = &mut self.old[at];
            let Some((header, payloads)) = old.open(message) else {
                continue;
            };
            if header.flags & ANSWERING != 0 {
                return None;
            }
            if header.id + 1 == old.expected {
                return old.last_answer.clone();
            }
            let answer = old.answer(&header, &Payloads::default());
            if payloads.all(DELETE).any(|body| body.first() == Some(&1)) {
                self.old.remove(at);
            }
            return Some(answer);
        }
        None
    }
}

fn selectors(nets: &[Net]) -> Vec<u8> {
    let mut out = vec![nets.len() as u8, 0, 0, 0];
    nets.iter().for_each(|net| out.extend(&selector(*net)[4..]));
    out
}

impl Control for V2 {
    fn handle(&mut self, message: &[u8], esp: &mut Esp) -> Vec<Vec<u8>> {
        let Some((header, payloads)) = self.ike.open(message) else {
            return self.under_old(message).into_iter().collect();
        };
        if header.flags & ANSWERING != 0 {
            if !self
                .waiting
                .as_ref()
                .is_some_and(|waiting| waiting.id == header.id)
            {
                return Vec::new();
            }
            return self.answered(esp, &payloads).into_iter().collect();
        }
        if header.id + 1 == self.ike.expected {
            return self.ike.last_answer.iter().cloned().collect();
        }
        if header.id != self.ike.expected {
            return Vec::new();
        }
        let answer = match header.exchange {
            CHILD => {
                let is_busy = self
                    .waiting
                    .as_ref()
                    .is_some_and(|waiting| matches!(waiting.what, Wait::Child { .. }));
                let before = self.old.len();
                let made = if is_busy {
                    Err(LATER)
                } else {
                    self.create(esp, &payloads)
                };
                let answer = made.unwrap_or_else(|kind| {
                    let group = if kind == OTHER_GROUP {
                        self.ike.way.group.to_be_bytes().to_vec()
                    } else {
                        Vec::new()
                    };
                    Payloads::default().with(NOTIFY, notify(kind, &group))
                });
                if self.old.len() > before {
                    // A question under the old keys gets no answer any more.
                    self.waiting = None;
                    let old = self.old.last_mut().expect("it was just put there");
                    return vec![old.answer(&header, &answer)];
                }
                answer
            }
            INFORMATIONAL => {
                if payloads.all(DELETE).any(|body| body.first() == Some(&1)) {
                    self.over = true;
                }
                self.removed(esp, &payloads)
            }
            _ => Payloads::default(),
        };
        vec![self.ike.answer(&header, &answer)]
    }

    fn tick(&mut self, esp: &mut Esp, quiet: bool) -> Vec<Vec<u8>> {
        if esp.is_empty() {
            self.over = true;
        }
        if let Some(waiting) = &mut self.waiting {
            return match waiting.resend.due() {
                Ok(again) => again.into_iter().collect(),
                Err(()) => {
                    self.over = true;
                    Vec::new()
                }
            };
        }
        if let Some(due) = esp.due().into_iter().next() {
            return self.renew(esp, due).into_iter().collect();
        }
        if quiet {
            return vec![self.ask(INFORMATIONAL, &Payloads::default(), Wait::Presence)];
        }
        Vec::new()
    }

    fn is_over(&self) -> bool {
        self.over
    }

    fn goodbye(&mut self, _: &Esp) -> Vec<Vec<u8>> {
        let payloads = Payloads::default().with(DELETE, [1, 0, 0, 0]);
        vec![self.ike.request(INFORMATIONAL, &payloads).1]
    }
}
