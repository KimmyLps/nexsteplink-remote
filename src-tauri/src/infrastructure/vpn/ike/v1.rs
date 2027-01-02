//! IKE version 1: main or aggressive mode with a pre-shared key, XAuth for the user, and Mode
//! Config for the address.

use super::{
    super::{
        crypto::{BLOCK, Digest, cbc_decrypt, cbc_encrypt, random, same},
        failed, no_answer,
    },
    Control, Given, ID_ADDRESS, Resend, TRY, Udp,
    esp::{Agreed, Esp, SUITES, Suite},
    group::Half,
    no_proposal, refused,
    wire::{Header, Payloads, attribute, attributes, number, short},
    wrong_key,
};
use crate::{
    application::ports::{SignIn, VpnObserver},
    domain::vpn::{DH_GROUPS, IkeMode, IkeSettings, Net, VpnStep},
    error::{AppResult, ErrorCode},
};
use std::{collections::VecDeque, net::Ipv4Addr, time::Duration};

const VERSION: u8 = 0x10;
const ENCRYPTED: u8 = 1;

const MAIN: u8 = 2;
const AGGRESSIVE: u8 = 4;
const INFORMATIONAL: u8 = 5;
const TRANSACTION: u8 = 6;
const QUICK: u8 = 32;

const SA: u8 = 1;
const KE: u8 = 4;
const ID: u8 = 5;
const HASH: u8 = 8;
const NONCE: u8 = 10;
const NOTIFY: u8 = 11;
const DELETE: u8 = 12;
const VENDOR: u8 = 13;
const CONFIG: u8 = 14;
const NAT: u8 = 20;

const ID_KEY: u8 = 11;
const ID_NET: u8 = 4;

const XAUTH_SHARED_KEY: u16 = 65001;

const ASK: u8 = 1;
const REPLY: u8 = 2;
const SET: u8 = 3;
const TAKEN: u8 = 4;

const XAUTH_USER: u16 = 16521;
const XAUTH_PASSWORD: u16 = 16522;
const XAUTH_CODE: u16 = 16523;
const XAUTH_MESSAGE: u16 = 16524;
const XAUTH_STATUS: u16 = 16527;
const XAUTH_ANSWER: u16 = 16529;

const ADDRESS: u16 = 1;
const NETMASK: u16 = 2;
const DNS: u16 = 3;
const DOMAIN: u16 = 28674;
const SPLIT_NETWORKS: u16 = 28676;

const INITIAL_CONTACT: u16 = 24578;
const LIFETIME: u16 = 24576;
const ARE_YOU_THERE: u16 = 36136;
const I_AM_THERE: u16 = 36137;

const VENDOR_NAT: [u8; 16] = *b"\x4a\x13\x1c\x81\x07\x03\x58\x45\x5c\x57\x28\xf2\x0e\x95\x45\x2f";
const VENDOR_DPD: [u8; 16] = *b"\xaf\xca\xd7\x13\x68\xa1\xf1\xc9\x6b\x86\x96\xfc\x77\x57\x01\x00";
const VENDOR_XAUTH: [u8; 8] = *b"\x09\x00\x26\x89\xdf\xd6\xb7\x12";
/// Asks for the list of networks behind the gateway.
const VENDOR_UNITY: [u8; 16] = *b"\x12\xf5\xf2\x8c\x45\x71\x68\xa9\x70\x2d\x9f\xe2\x74\xcc\x01\x00";

/// How long the keys of both phases are good for, as FortiGate has it by default.
const LIFE_1: u32 = 86400;
const LIFE_2: u32 = 43200;
/// The DOI for IPsec, and the situation that says nothing more.
const DOI: [u8; 4] = [0, 0, 0, 1];

/// What both sides prove things with, once they have the keys.
struct Phase1 {
    spis: [u8; 16],
    digest: Digest,
    key: Vec<u8>,
    /// For new keys, and for checking messages.
    derive: Vec<u8>,
    check: Vec<u8>,
    iv: [u8; BLOCK],
}

/// One exchange under those keys. Each message continues the encryption of the one before.
#[derive(Clone)]
struct Talk {
    id: u32,
    iv: [u8; BLOCK],
}

impl Phase1 {
    fn talk(&self, id: u32) -> Talk {
        let hash = self.digest.hash(&[&self.iv, &id.to_be_bytes()]);
        let mut iv = [0; BLOCK];
        iv.copy_from_slice(&hash[..BLOCK]);
        Talk { id, iv }
    }

    fn new_talk(&self) -> Talk {
        loop {
            let id = u32::from_be_bytes(random());
            if id != 0 {
                return self.talk(id);
            }
        }
    }

    fn proof(&self, parts: &[&[u8]]) -> Vec<u8> {
        self.digest.hmac(&self.check, parts)
    }

    /// Writes an encrypted message that starts with a proof over `extra` and the payloads.
    fn seal(&self, talk: &mut Talk, exchange: u8, extra: &[u8], payloads: Payloads) -> Vec<u8> {
        let hash = self.proof(&[&talk.id.to_be_bytes(), extra, &payloads.write()]);
        let mut all = Payloads::default().with(HASH, hash);
        all.0.extend(payloads.0);
        self.encrypt(talk, exchange, &all)
    }

    fn encrypt(&self, talk: &mut Talk, exchange: u8, payloads: &Payloads) -> Vec<u8> {
        let mut body = payloads.write();
        body.resize(body.len().next_multiple_of(BLOCK), 0);
        cbc_encrypt(&self.key, &talk.iv, &mut body).expect("whole blocks and a proper key");
        talk.iv.copy_from_slice(&body[body.len() - BLOCK..]);
        Header {
            spis: self.spis,
            first: payloads.first(),
            version: VERSION,
            exchange,
            flags: ENCRYPTED,
            id: talk.id,
        }
        .message(&body)
    }

    /// Returns the payloads and how they stood in the message.
    fn decrypt(
        &self,
        talk: &mut Talk,
        header: &Header,
        body: &[u8],
    ) -> Option<(Payloads, Vec<u8>)> {
        let last = *body.last_chunk::<BLOCK>()?;
        let mut body = body.to_vec();
        cbc_decrypt(&self.key, &talk.iv, &mut body)?;
        let (payloads, length) = Payloads::read(header.first, &body)?;
        body.truncate(length);
        talk.iv = last;
        Some((payloads, body))
    }

    /// The payloads of an encrypted message, when the proof at its start is right.
    fn open(
        &self,
        talk: &mut Talk,
        header: &Header,
        body: &[u8],
        extra: &[u8],
    ) -> Option<Payloads> {
        if header.flags & ENCRYPTED == 0 || header.spis != self.spis {
            return None;
        }
        let mut next = talk.clone();
        let (payloads, body) = self.decrypt(&mut next, header, body)?;
        let first = payloads.0.first().filter(|first| first.kind == HASH)?;
        let rest = &body[4 + first.body.len()..];
        if !same(
            &self.proof(&[&talk.id.to_be_bytes(), extra, rest]),
            &first.body,
        ) {
            return None;
        }
        *talk = next;
        Some(payloads)
    }

    fn inform(&self, payloads: Payloads) -> Vec<u8> {
        self.seal(&mut self.new_talk(), INFORMATIONAL, &[], payloads)
    }

    /// Asks or says whether this side is still there.
    fn presence(&self, kind: u16, number: &[u8]) -> Vec<u8> {
        let notify = notify(1, &self.spis, kind, number);
        self.inform(Payloads::default().with(NOTIFY, notify))
    }

    /// The keys for one direction of a phase 2.
    fn material(&self, secret: &[u8], spi: u32, nonces: &[u8], length: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut last = Vec::new();
        while out.len() < length {
            let parts = [&last[..], secret, &[3], &spi.to_be_bytes(), nonces];
            last = self.digest.hmac(&self.derive, &parts);
            out.extend(&last);
        }
        out.truncate(length);
        out
    }
}

fn notify(protocol: u8, spi: &[u8], kind: u16, data: &[u8]) -> Vec<u8> {
    let mut out = DOI.to_vec();
    out.extend([protocol, spi.len() as u8]);
    out.extend(kind.to_be_bytes());
    out.extend(spi);
    out.extend(data);
    out
}

/// The kind of a notification and what comes with it.
fn read_notify(body: &[u8]) -> Option<(u16, &[u8])> {
    let kind = u16::from_be_bytes(body.get(6..8)?.try_into().ok()?);
    Some((kind, body.get(8 + usize::from(body[5])..)?))
}

fn delete(protocol: u8, spis: &[&[u8]]) -> Vec<u8> {
    let mut out = DOI.to_vec();
    out.extend([protocol, spis.first().map_or(0, |spi| spi.len()) as u8]);
    out.extend((spis.len() as u16).to_be_bytes());
    spis.iter().for_each(|spi| out.extend(*spi));
    out
}

/// One proposal with a choice of transforms. Each is a number and its attributes.
fn offer(protocol: u8, spi: &[u8], transforms: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut inside = vec![1, protocol, spi.len() as u8, transforms.len() as u8];
    inside.extend(spi);
    for (index, (id, attributes)) in transforms.iter().enumerate() {
        let more = index + 1 < transforms.len();
        inside.extend([if more { 3 } else { 0 }, 0]);
        inside.extend((attributes.len() as u16 + 8).to_be_bytes());
        inside.extend([index as u8 + 1, *id, 0, 0]);
        inside.extend(attributes);
    }
    let mut out = [DOI, DOI].concat();
    out.extend([0, 0]);
    out.extend((inside.len() as u16 + 4).to_be_bytes());
    out.extend(inside);
    out
}

struct Transform {
    protocol: u8,
    spi: Vec<u8>,
    id: u8,
    /// Everything after the number of the transform.
    attributes: Vec<u8>,
}

impl Transform {
    fn value(&self, kind: u16) -> Option<u32> {
        let all = attributes(&self.attributes);
        number(all.iter().find(|(found, _)| *found == kind)?.1)
    }
}

/// Every transform of the first proposals that stand for one protocol each.
fn transforms(sa: &[u8]) -> Option<Vec<Transform>> {
    let mut out = Vec::new();
    let (proposals, _) = Payloads::read(2, sa.get(8..)?)?;
    for proposal in &proposals.0 {
        let [_, protocol, size, _, rest @ ..] = proposal.body.as_slice() else {
            return None;
        };
        let (spi, rest) = rest.split_at_checked((*size).into())?;
        let (list, _) = Payloads::read(3, rest)?;
        for transform in &list.0 {
            out.push(Transform {
                protocol: *protocol,
                spi: spi.to_vec(),
                id: *transform.body.get(1)?,
                attributes: transform.body.get(4..)?.to_vec(),
            });
        }
    }
    Some(out)
}

fn hash_number(digest: Digest) -> u16 {
    match digest {
        Digest::Sha1 => 2,
        Digest::Sha256 => 4,
        Digest::Sha384 => 5,
        Digest::Sha512 => 6,
    }
}

fn esp_number(digest: Digest) -> u16 {
    match digest {
        Digest::Sha1 => 2,
        Digest::Sha256 => 5,
        Digest::Sha384 => 6,
        Digest::Sha512 => 7,
    }
}

/// What phase 1 can use: no AES-GCM there in version 1.
fn suites_1() -> impl Iterator<Item = (usize, Digest)> {
    let known = SUITES.iter();
    known.filter_map(|suite| Some((suite.key, suite.digest?)))
}

fn offer_1(groups: &[u16]) -> Vec<u8> {
    let mut transforms = Vec::new();
    for group in groups {
        for (key, digest) in suites_1() {
            let attributes = [
                &short(1, 7)[..],
                &short(14, key as u16 * 8),
                &short(2, hash_number(digest)),
                &short(3, XAUTH_SHARED_KEY),
                &short(4, *group),
                &short(11, 1),
                &attribute(12, &LIFE_1.to_be_bytes()),
            ]
            .concat();
            transforms.push((1, attributes));
        }
    }
    offer(1, &[], &transforms)
}

/// What the gateway picked for phase 1.
fn picked_1(sa: &[u8], groups: &[u16]) -> Option<(usize, Digest, u16)> {
    let found = transforms(sa)?;
    let [one] = found.as_slice() else {
        return None;
    };
    let group = groups
        .iter()
        .find(|group| one.value(4) == Some(u32::from(**group)))?;
    let (key, digest) = suites_1().find(|(key, digest)| {
        one.value(1) == Some(7)
            && one.value(14).unwrap_or(128) == *key as u32 * 8
            && one.value(2) == Some(hash_number(*digest).into())
    })?;
    Some((key, digest, *group))
}

fn offer_2(spi: u32, group: Option<u16>) -> Vec<u8> {
    let transforms = SUITES.iter().map(|suite| {
        let mut attributes = [
            &short(1, 1)[..],
            &attribute(2, &LIFE_2.to_be_bytes()),
            // A tunnel inside UDP.
            &short(4, 3),
            &short(6, suite.key as u16 * 8),
        ]
        .concat();
        if let Some(digest) = suite.digest {
            attributes.extend(short(5, esp_number(digest)));
        }
        if let Some(group) = group {
            attributes.extend(short(3, group));
        }
        (if suite.digest.is_some() { 12 } else { 20 }, attributes)
    });
    offer(3, &spi.to_be_bytes(), &transforms.collect::<Vec<_>>())
}

fn suite_2(transform: &Transform) -> Option<Suite> {
    let value = |kind| transform.value(kind);
    let suite = SUITES.iter().find(|suite| {
        let cipher = if suite.digest.is_some() { 12 } else { 20 };
        transform.protocol == 3
            && transform.id == cipher
            && value(6).unwrap_or(128) == suite.key as u32 * 8
            && suite
                .digest
                .is_none_or(|digest| value(5) == Some(esp_number(digest).into()))
    })?;
    // A tunnel, plain or inside UDP.
    matches!(value(4), None | Some(1 | 3)).then_some(*suite)
}

/// How long until new keys are due, from what the gateway says about theirs.
fn renewal(life: Option<u32>) -> Duration {
    let life = life.unwrap_or(LIFE_2).min(LIFE_2);
    Duration::from_secs(u64::from(life) * 4 / 5)
}

/// The number of seconds among attributes that name a kind of life and how much of it.
fn seconds(data: &[u8]) -> Option<u32> {
    let mut is_time = false;
    for (kind, value) in attributes(data) {
        match kind {
            1 => is_time = number(value) == Some(1),
            2 if is_time => return number(value),
            _ => {}
        }
    }
    None
}

fn net_id(net: Net) -> Vec<u8> {
    let (first, _) = net.bounds();
    if net.prefix() == 32 {
        return [&[ID_ADDRESS, 0, 0, 0][..], &first.octets()].concat();
    }
    let mask = u32::MAX
        .checked_shl(32 - u32::from(net.prefix()))
        .unwrap_or(0);
    [&[ID_NET, 0, 0, 0][..], &first.octets(), &mask.to_be_bytes()].concat()
}

fn read_net_id(body: &[u8]) -> Option<Net> {
    let address = |at: usize| -> Option<Ipv4Addr> {
        let four: [u8; 4] = body.get(at..at + 4)?.try_into().ok()?;
        Some(four.into())
    };
    match *body.first()? {
        ID_ADDRESS => Net::new(address(4)?, 32),
        ID_NET => Net::with_netmask(address(4)?, address(8)?),
        _ => None,
    }
}

/// Agreeing on the keys for packets, started by this side.
struct Quick {
    talk: Talk,
    nonce: Vec<u8>,
    half: Option<Half>,
    spi: u32,
    network: Net,
    message: Vec<u8>,
}

impl Quick {
    fn start(
        one: &Phase1,
        spi: u32,
        address: Ipv4Addr,
        network: Net,
        group: Option<u16>,
    ) -> Option<Self> {
        let mut talk = one.new_talk();
        let nonce = random::<32>().to_vec();
        let half = match group {
            Some(group) => Some(Half::new(group)?),
            None => None,
        };
        let mut payloads = Payloads::default()
            .with(SA, offer_2(spi, group))
            .with(NONCE, nonce.clone());
        if let Some(half) = &half {
            payloads = payloads.with(KE, half.public.clone());
        }
        payloads = payloads
            .with(ID, net_id(Net::new(address, 32)?))
            .with(ID, net_id(network));
        let message = one.seal(&mut talk, QUICK, &[], payloads);
        Some(Self {
            talk,
            nonce,
            half,
            spi,
            network,
            message,
        })
    }

    /// Takes the gateway's answer. Returns the last message and the keys.
    fn finish(mut self, one: &Phase1, answer: &Payloads) -> Option<(Vec<u8>, Agreed)> {
        let found = transforms(answer.get(SA)?)?;
        let [picked] = found.as_slice() else {
            return None;
        };
        let suite = suite_2(picked)?;
        let spi_out = u32::from_be_bytes(picked.spi.as_slice().try_into().ok()?);
        let nonce = answer.get(NONCE)?;
        let secret = match self.half {
            Some(half) => half.agree(answer.get(KE)?)?,
            None => Vec::new(),
        };
        let nonces = [&self.nonce, nonce].concat();
        let shorter = answer.all(NOTIFY).filter_map(read_notify);
        let shorter = shorter
            .filter(|(kind, _)| *kind == LIFETIME)
            .find_map(|(_, data)| seconds(data));
        let length = suite.material();
        let agreed = Agreed {
            networks: vec![self.network],
            suite,
            spi_in: self.spi,
            spi_out,
            keys_in: one.material(&secret, self.spi, &nonces, length),
            keys_out: one.material(&secret, spi_out, &nonces, length),
            renew_after: renewal(shorter.or_else(|| seconds(&picked.attributes))),
        };
        let proof = one.proof(&[&[0], &self.talk.id.to_be_bytes(), &nonces]);
        let payloads = Payloads::default().with(HASH, proof);
        Some((one.encrypt(&mut self.talk, QUICK, &payloads), agreed))
    }
}

/// The same, started by the gateway: its keys are ready but not proven yet.
struct Answered {
    talk: Talk,
    nonces: Vec<u8>,
    agreed: Agreed,
}

impl Answered {
    fn answer(
        one: &Phase1,
        esp: &Esp,
        mut talk: Talk,
        asked: &Payloads,
    ) -> Option<(Vec<u8>, Self)> {
        let found = transforms(asked.get(SA)?)?;
        let (picked, suite) = found
            .iter()
            .find_map(|transform| Some((transform, suite_2(transform)?)))?;
        let spi_out = u32::from_be_bytes(picked.spi.as_slice().try_into().ok()?);
        let spi_in = esp.new_spi();
        let (theirs, ours) = (asked.get(NONCE)?, random::<32>());
        let nonces = [theirs, &ours].concat();
        let sa = offer(
            3,
            &spi_in.to_be_bytes(),
            &[(picked.id, picked.attributes.clone())],
        );
        let mut payloads = Payloads::default().with(SA, sa).with(NONCE, ours);
        let secret = match (picked.value(3), asked.get(KE)) {
            (Some(group), Some(public)) => {
                let half = Half::new(group.try_into().ok()?)?;
                payloads = payloads.with(KE, half.public.clone());
                half.agree(public)?
            }
            _ => Vec::new(),
        };
        let mut ids = asked.all(ID);
        let network = read_net_id(ids.next()?)?;
        for id in asked.all(ID) {
            payloads = payloads.with(ID, id);
        }
        let length = suite.material();
        let agreed = Agreed {
            networks: vec![network],
            suite,
            spi_in,
            spi_out,
            keys_in: one.material(&secret, spi_in, &nonces, length),
            keys_out: one.material(&secret, spi_out, &nonces, length),
            renew_after: renewal(seconds(&picked.attributes)),
        };
        let message = one.seal(&mut talk, QUICK, theirs, payloads);
        Some((
            message,
            Self {
                talk,
                nonces,
                agreed,
            },
        ))
    }

    /// Checks the gateway's last message.
    fn is_proven(&self, one: &Phase1, header: &Header, body: &[u8]) -> bool {
        let mut talk = self.talk.clone();
        let proof = one.proof(&[&[0], &self.talk.id.to_be_bytes(), &self.nonces]);
        one.decrypt(&mut talk, header, body)
            .is_some_and(|(payloads, _)| payloads.get(HASH).is_some_and(|hash| same(hash, &proof)))
    }
}

/// What the gateway is told and asked while connecting.
pub(super) struct Asked<'a> {
    pub settings: &'a IkeSettings,
    pub key: &'a [u8],
    pub sign_in: &'a SignIn,
    /// The only group that aggressive mode offers, as it takes no more.
    pub group: u16,
    /// The user has codes, and the gateway asks for them by themselves.
    pub takes_codes: bool,
}

/// How signing in went.
pub(super) enum Outcome {
    Connected(Box<V1>, Esp, Given),
    /// The user name, password or code was wrong.
    Refused,
}

struct Session<'a> {
    observer: &'a dyn VpnObserver,
    udp: &'a mut Udp,
    one: Phase1,
    /// Sent again when nothing comes, as the gateway may never have got it.
    last: Vec<u8>,
    /// Messages that were dealt with. The gateway sends them again as well.
    seen: VecDeque<Vec<u8>>,
    has_presence: bool,
    /// The group of phase 1, which phase 2 most often uses too.
    group: u16,
}

/// Phase 1 as either mode leaves it.
struct Begun {
    one: Phase1,
    last: Vec<u8>,
    has_presence: bool,
    group: u16,
}

pub(super) async fn connect(
    udp: &mut Udp,
    observer: &dyn VpnObserver,
    asked: &Asked<'_>,
) -> AppResult<Outcome> {
    let begun = match asked.settings.mode {
        IkeMode::Aggressive => aggressive(udp, asked).await?,
        IkeMode::Main => main(udp, asked).await?,
    };
    observer.note(format!(
        "phase 1 is up: AES-{} {:?}, DH {}, DPD {}",
        begun.one.key.len() * 8,
        begun.one.digest,
        begun.group,
        begun.has_presence,
    ));
    let mut session = Session {
        observer,
        udp,
        one: begun.one,
        last: begun.last,
        seen: VecDeque::new(),
        has_presence: begun.has_presence,
        group: begun.group,
    };
    observer.step(VpnStep::SignIn);
    if !session.sign_in(asked).await? {
        return Ok(Outcome::Refused);
    }
    observer.step(VpnStep::GetAddress);
    let given = session.address().await?;
    let (esp, group) = session.networks(asked, &given).await?;
    let control = V1 {
        one: session.one,
        address: given.address,
        group,
        has_presence: session.has_presence,
        renewing: None,
        answered: None,
        seen: VecDeque::new(),
        question: None,
        over: false,
    };
    Ok(Outcome::Connected(Box::new(control), esp, given))
}

fn first_header(spis: [u8; 16], exchange: u8, first: u8) -> Header {
    Header {
        spis,
        first,
        version: VERSION,
        exchange,
        flags: 0,
        id: 0,
    }
}

fn vendors(mut payloads: Payloads) -> Payloads {
    let all: [&[u8]; 4] = [&VENDOR_XAUTH, &VENDOR_NAT, &VENDOR_DPD, &VENDOR_UNITY];
    for vendor in all {
        payloads = payloads.with(VENDOR, vendor);
    }
    payloads
}

/// Who this side says it is, before the user signs in.
fn own_id(asked: &Asked<'_>, udp: &Udp) -> Vec<u8> {
    match &asked.settings.peer_id {
        Some(id) => [&[ID_KEY, 0, 0, 0], id.as_bytes()].concat(),
        None => [&[ID_ADDRESS, 0, 0, 0][..], &udp.own_address().octets()].concat(),
    }
}

/// An answer in phase 1 that isn't encrypted, or an error that the gateway reports the same way.
fn plain_answer(
    message: &[u8],
    ours: &[u8; 16],
    exchange: u8,
) -> Option<AppResult<(Header, Payloads)>> {
    let (header, body) = Header::read(message)?;
    if header.starter() != &ours[..8] || header.flags & ENCRYPTED != 0 {
        return None;
    }
    let (payloads, _) = Payloads::read(header.first, body)?;
    if header.exchange == INFORMATIONAL {
        let (kind, _) = read_notify(payloads.get(NOTIFY)?)?;
        return problem(kind).map(Err);
    }
    (header.exchange == exchange && header.answerer() != [0; 8]).then_some(Ok((header, payloads)))
}

fn problem(kind: u16) -> Option<crate::error::AppError> {
    Some(match kind {
        14 | 15 => no_proposal(),
        // The ID, the proof, or a message that the gateway's key turned into nonsense.
        18 | 23 | 24 | 16 => wrong_key(),
        1..=30 => failed("the gateway reported an IKEv1 error"),
        _ => return None,
    })
}

/// What both modes need after the keys were exchanged.
struct Met {
    spis: [u8; 16],
    digest: Digest,
    public: Vec<u8>,
    their_public: Vec<u8>,
    offer: Vec<u8>,
    /// Keyed by the pre-shared key and both nonces.
    root: Vec<u8>,
}

impl Met {
    /// The proof of who is who. Each side puts its own half and SPI first.
    fn proof(&self, ours: bool, id: &[u8]) -> Vec<u8> {
        let (i, r) = self.spis.split_at(8);
        let parts: [&[u8]; 6] = if ours {
            [&self.public, &self.their_public, i, r, &self.offer, id]
        } else {
            [&self.their_public, &self.public, r, i, &self.offer, id]
        };
        self.digest.hmac(&self.root, &parts)
    }

    fn phase_1(&self, secret: &[u8], key: usize) -> Phase1 {
        let prf = |last: &[u8], number: u8| {
            let parts = [last, secret, &self.spis, &[number]];
            self.digest.hmac(&self.root, &parts)
        };
        let derive = prf(&[], 0);
        let check = prf(&derive, 1);
        let encrypt = prf(&check, 2);
        let mut long = encrypt.clone();
        if long.len() < key {
            long = self.digest.hmac(&encrypt, &[&[0]]);
            while long.len() < key {
                let last = &long[long.len() - self.digest.len()..];
                let more = self.digest.hmac(&encrypt, &[last]);
                long.extend(more);
            }
        }
        long.truncate(key);
        let hash = self.digest.hash(&[&self.public, &self.their_public]);
        let mut iv = [0; BLOCK];
        iv.copy_from_slice(&hash[..BLOCK]);
        Phase1 {
            spis: self.spis,
            digest: self.digest,
            key: long,
            derive,
            check,
            iv,
        }
    }
}

/// What tells each side whether addresses were changed on the way. Ours is never right, so that
/// packets travel inside UDP: an app can't send them any other way.
fn places(payloads: Payloads, digest: Digest, spis: &[u8; 16], udp: &Udp) -> Payloads {
    let there = digest.hash(&[spis, &udp.place()]);
    let here = digest.hash(&[&random::<32>()]);
    payloads.with(NAT, there).with(NAT, here)
}

fn needs_udp(payloads: &Payloads) -> AppResult<()> {
    if payloads.get(NAT).is_none() {
        return Err(failed("the gateway has NAT traversal turned off"));
    }
    Ok(())
}

fn has_presence(payloads: &Payloads) -> bool {
    payloads.all(VENDOR).any(|vendor| vendor == VENDOR_DPD)
}

async fn aggressive(udp: &mut Udp, asked: &Asked<'_>) -> AppResult<Begun> {
    let mut spis = [0; 16];
    spis[..8].copy_from_slice(&random::<8>());
    let half = Half::new(asked.group).ok_or_else(no_proposal)?;
    let (offer, nonce, id) = (offer_1(&[asked.group]), random::<32>(), own_id(asked, udp));
    let payloads = vendors(
        Payloads::default()
            .with(SA, offer.clone())
            .with(KE, half.public.clone())
            .with(NONCE, nonce)
            .with(ID, id.clone()),
    );
    let hello = first_header(spis, AGGRESSIVE, payloads.first()).message(&payloads.write());
    let (header, answer) = udp
        .ask(&hello, TRY, |message| {
            plain_answer(message, &spis, AGGRESSIVE)
        })
        .await?;
    spis = header.spis;
    let strange = || failed("an incomplete answer in aggressive mode");
    let sa = answer.get(SA).ok_or_else(strange)?;
    let (key, digest, _) = picked_1(sa, &[asked.group]).ok_or_else(no_proposal)?;
    let their_public = answer.get(KE).ok_or_else(strange)?.to_vec();
    let their_nonce = answer.get(NONCE).ok_or_else(strange)?;
    let met = Met {
        spis,
        digest,
        public: half.public.clone(),
        root: digest.hmac(asked.key, &[&nonce, their_nonce]),
        offer,
        their_public,
    };
    let their_id = answer.get(ID).ok_or_else(strange)?;
    let proof = answer.get(HASH).ok_or_else(strange)?;
    if !same(&met.proof(false, their_id), proof) {
        return Err(wrong_key());
    }
    needs_udp(&answer)?;
    let secret = half.agree(&met.their_public).ok_or_else(strange)?;
    let mut one = met.phase_1(&secret, key);
    udp.float();
    let payloads = places(
        Payloads::default().with(HASH, met.proof(true, &id)),
        digest,
        &spis,
        udp,
    )
    .with(NOTIFY, notify(1, &spis, INITIAL_CONTACT, &[]));
    let mut talk = Talk { id: 0, iv: one.iv };
    let last = one.encrypt(&mut talk, AGGRESSIVE, &payloads);
    one.iv = talk.iv;
    udp.send(&last).await?;
    Ok(Begun {
        one,
        last,
        has_presence: has_presence(&answer),
        group: asked.group,
    })
}

async fn main(udp: &mut Udp, asked: &Asked<'_>) -> AppResult<Begun> {
    let mut spis = [0; 16];
    spis[..8].copy_from_slice(&random::<8>());
    let chosen = asked.settings.group.map(|group| vec![group]);
    let groups = chosen.unwrap_or_else(|| DH_GROUPS.to_vec());
    let strange = || failed("an incomplete answer in main mode");

    let offer = offer_1(&groups);
    let payloads = vendors(Payloads::default().with(SA, offer.clone()));
    let hello = first_header(spis, MAIN, payloads.first()).message(&payloads.write());
    let (header, answer) = udp
        .ask(&hello, TRY * 2, |message| {
            plain_answer(message, &spis, MAIN)
        })
        .await?;
    spis = header.spis;
    let sa = answer.get(SA).ok_or_else(strange)?;
    let (key, digest, group) = picked_1(sa, &groups).ok_or_else(no_proposal)?;
    let presence = has_presence(&answer);

    let half = Half::new(group).ok_or_else(no_proposal)?;
    let nonce = random::<32>();
    let payloads = Payloads::default()
        .with(KE, half.public.clone())
        .with(NONCE, nonce);
    let payloads = places(payloads, digest, &spis, udp);
    let keys = first_header(spis, MAIN, payloads.first()).message(&payloads.write());
    let asking = udp.ask(&keys, TRY * 2, |message| {
        plain_answer(message, &spis, MAIN)
            .filter(|answer| !matches!(answer, Ok((_, payloads)) if payloads.get(KE).is_none()))
    });
    let (_, answer) = asking.await?;
    needs_udp(&answer)?;
    let their_public = answer.get(KE).ok_or_else(strange)?.to_vec();
    let their_nonce = answer.get(NONCE).ok_or_else(strange)?;
    let met = Met {
        spis,
        digest,
        public: half.public.clone(),
        root: digest.hmac(asked.key, &[&nonce, their_nonce]),
        offer,
        their_public,
    };
    let secret = half.agree(&met.their_public).ok_or_else(strange)?;
    let mut one = met.phase_1(&secret, key);

    udp.float();
    let id = own_id(asked, udp);
    let payloads = Payloads::default()
        .with(ID, id.clone())
        .with(HASH, met.proof(true, &id))
        .with(NOTIFY, notify(1, &spis, INITIAL_CONTACT, &[]));
    let mut talk = Talk { id: 0, iv: one.iv };
    let last = one.encrypt(&mut talk, MAIN, &payloads);
    let asking = udp.ask(&last, TRY * 2, |message| {
        if let Some(Err(error)) = plain_answer(message, &spis, MAIN) {
            return Some(Err(error));
        }
        let (header, body) = Header::read(message)?;
        if header.spis != spis || header.exchange != MAIN || header.flags & ENCRYPTED == 0 {
            return None;
        }
        let mut next = talk.clone();
        let Some((payloads, _)) = one.decrypt(&mut next, &header, body) else {
            return Some(Err(wrong_key()));
        };
        let right = payloads
            .get(ID)
            .zip(payloads.get(HASH))
            .is_some_and(|(id, proof)| same(&met.proof(false, id), proof));
        Some(if right { Ok(next.iv) } else { Err(wrong_key()) })
    });
    // With another key the gateway can't read the message, and many say nothing then.
    let iv = asking.await.map_err(|error| match error.code {
        ErrorCode::VpnUnreachable => wrong_key(),
        _ => error,
    })?;
    one.iv = iv;
    Ok(Begun {
        one,
        last,
        has_presence: presence,
        group,
    })
}

/// What came in an exchange that the gateway started, or answered.
struct Message {
    talk: Talk,
    payloads: Payloads,
}

impl Session<'_> {
    async fn send(&mut self, message: Vec<u8>) -> AppResult<()> {
        self.udp.send(&message).await?;
        self.last = message;
        Ok(())
    }

    /// Waits for a message of this kind, in `talk` when it is an answer. Everything else that
    /// comes is dealt with here.
    async fn next(
        &mut self,
        exchange: u8,
        talk: Option<&Talk>,
        extra: &[u8],
        patience: Duration,
    ) -> AppResult<Message> {
        let deadline = tokio::time::Instant::now() + patience;
        let mut wait = Duration::from_secs(2);
        loop {
            let again = (tokio::time::Instant::now() + wait).min(deadline);
            let message = match tokio::time::timeout_at(again, self.udp.message()).await {
                Ok(message) => message,
                Err(_) if again == deadline => return Err(no_answer()),
                Err(_) => {
                    self.udp.send(&self.last).await?;
                    wait *= 2;
                    continue;
                }
            };
            if self.seen.contains(&message) {
                continue;
            }
            let Some((header, body)) = Header::read(&message) else {
                continue;
            };
            let answers = talk.is_some_and(|talk| talk.id == header.id);
            let mut heard = match talk {
                Some(talk) if answers => talk.clone(),
                _ => self.one.talk(header.id),
            };
            let extra = if answers { extra } else { &[] };
            let Some(payloads) = self.one.open(&mut heard, &header, body, extra) else {
                continue;
            };
            self.seen.push_back(message);
            if self.seen.len() > 16 {
                self.seen.pop_front();
            }
            if header.exchange == exchange && (answers || talk.is_none()) {
                return Ok(Message {
                    talk: heard,
                    payloads,
                });
            }
            if header.exchange != INFORMATIONAL {
                continue;
            }
            for (kind, data) in payloads.all(NOTIFY).filter_map(read_notify) {
                if kind == ARE_YOU_THERE {
                    let here = self.one.presence(I_AM_THERE, data);
                    self.udp.send(&here).await?;
                } else if let Some(error) = problem(kind) {
                    tracing::info!(kind, "the gateway refused");
                    self.observer.note(format!("the gateway sent error {kind}"));
                    return Err(error);
                }
            }
            if payloads.all(DELETE).any(|body| body.get(4) == Some(&1)) {
                self.observer.note("the gateway closed phase 1".into());
                return Err(refused());
            }
        }
    }

    /// Answers XAuth's questions. Returns whether the gateway was content.
    async fn sign_in(&mut self, asked: &Asked<'_>) -> AppResult<bool> {
        let observer = self.observer;
        let user = asked.sign_in;
        let takes_codes = asked.takes_codes;
        let (mut gave_password, mut gave_code) = (false, false);
        loop {
            // The gateway may have to ask another server before it knows.
            let next = self.next(TRANSACTION, None, &[], TRY * 7).await;
            let mut message = match next {
                Err(error) if error.code == ErrorCode::VpnRefused && gave_password => {
                    return Ok(false);
                }
                // Without the right key the gateway doesn't even begin.
                Err(error) if error.code == ErrorCode::VpnUnreachable && !gave_password => {
                    return Err(failed("no sign-in was asked for"));
                }
                next => next?,
            };
            let Some([kind, _, a, b, rest @ ..]) = message.payloads.get(CONFIG) else {
                continue;
            };
            let number = [*a, *b];
            let asked = attributes(rest);
            let value = |wanted| asked.iter().find(|(kind, _)| *kind == wanted);
            observer.note(format!(
                "XAuth {}: {}",
                name_of_message(*kind),
                names(&asked)
            ));
            let (kind, answer, over) = match *kind {
                SET => {
                    let status = value(XAUTH_STATUS).and_then(|(_, value)| number_of(value));
                    observer.note(format!("XAuth result: {status:?}"));
                    let answer = status.map(|_| attribute(XAUTH_STATUS, &[]));
                    (
                        TAKEN,
                        answer.unwrap_or_default(),
                        status.map(|status| status == 1),
                    )
                }
                ASK => {
                    let prompt = value(XAUTH_MESSAGE)
                        .map(|(_, text)| String::from_utf8_lossy(text).trim().to_owned())
                        .filter(|text| !text.is_empty());
                    let wants = |kind| value(kind).is_some();
                    let only_code = !wants(XAUTH_PASSWORD) && wants(XAUTH_CODE);
                    // FortiGate repeats its question without a word when it didn't accept the
                    // password. Some gateways ask for the code like that, so one is tried.
                    let is_repeat = gave_password && !only_code && prompt.is_none();
                    if is_repeat && (gave_code || !takes_codes) {
                        observer.note("the same question again: the sign-in was refused".into());
                        let over = delete(1, &[&self.one.spis]);
                        let over = self.one.inform(Payloads::default().with(DELETE, over));
                        self.udp.send(&over).await?;
                        return Ok(false);
                    }
                    let code = if gave_password || only_code {
                        let code = observer.code(gave_code, prompt).await?;
                        gave_code = true;
                        Some(code)
                    } else {
                        None
                    };
                    let mut answer = Vec::new();
                    for (kind, _) in &asked {
                        let secret = code.as_ref().unwrap_or(&user.password);
                        match *kind {
                            XAUTH_USER => answer.extend(attribute(*kind, user.username.as_bytes())),
                            XAUTH_PASSWORD => {
                                answer.extend(attribute(*kind, secret.expose().as_bytes()))
                            }
                            XAUTH_CODE | XAUTH_ANSWER => {
                                let code = code.as_ref().map_or("", |code| code.expose());
                                answer.extend(attribute(*kind, code.as_bytes()));
                            }
                            _ => {}
                        }
                    }
                    gave_password = true;
                    observer.note(format!(
                        "answered with {}",
                        if gave_code {
                            "the code"
                        } else {
                            "the password field"
                        }
                    ));
                    (REPLY, answer, None)
                }
                _ => continue,
            };
            let body = [&[kind, 0], &number[..], &answer].concat();
            let payloads = Payloads::default().with(CONFIG, body);
            let message = self.one.seal(&mut message.talk, TRANSACTION, &[], payloads);
            self.send(message).await?;
            if let Some(fine) = over {
                return Ok(fine);
            }
        }
    }

    /// Asks for an address inside.
    async fn address(&mut self) -> AppResult<Given> {
        let mut talk = self.one.new_talk();
        let mut body = [&[ASK, 0][..], &random::<2>()].concat();
        for kind in [ADDRESS, NETMASK, DNS, DOMAIN, SPLIT_NETWORKS] {
            body.extend(attribute(kind, &[]));
        }
        let payloads = Payloads::default().with(CONFIG, body);
        let message = self.one.seal(&mut talk, TRANSACTION, &[], payloads);
        self.send(message).await?;
        let answer = self.next(TRANSACTION, Some(&talk), &[], TRY * 2).await?;
        let body = answer.payloads.get(CONFIG).and_then(|body| body.get(4..));
        let given = body.and_then(|body| read_given(&attributes(body)));
        if let Some(given) = &given {
            self.observer.note(format!(
                "the gateway gave an address, {} name servers and {} networks",
                given.dns.len(),
                given.networks.len()
            ));
        }
        given.ok_or_else(|| failed("the gateway gave no address"))
    }

    /// Agrees on keys for the packets. Returns the group that the gateway took for them.
    async fn networks(
        &mut self,
        asked: &Asked<'_>,
        given: &Given,
    ) -> AppResult<(Esp, Option<u16>)> {
        let mut groups = vec![Some(self.group), None];
        if asked.settings.group.is_none() {
            groups.extend(
                [14, 5, 19, 20]
                    .map(Some)
                    .into_iter()
                    .filter(|group| *group != Some(self.group)),
            );
        }
        let everything = Net::new(Ipv4Addr::UNSPECIFIED, 0).expect("a proper prefix");
        // Gateways that lead to chosen networks only may want to hear exactly those.
        let mut choices = vec![vec![everything]];
        if !given.networks.is_empty() {
            choices.push(given.networks.clone());
        }
        let mut problem = None;
        for networks in choices {
            'groups: for group in &groups {
                let mut esp = Esp::default();
                self.observer.note(format!(
                    "phase 2: {} networks, DH {group:?}",
                    networks.len()
                ));
                for network in &networks {
                    match self.quick(&esp, given.address, *network, *group).await {
                        Ok(agreed) => esp.add(agreed).ok_or_else(no_proposal)?,
                        Err(error) => match error.code {
                            ErrorCode::VpnRefused | ErrorCode::VpnFailed => return Err(error),
                            // The ID is that of the network here.
                            ErrorCode::VpnSharedKey => {
                                problem = Some(no_proposal());
                                break 'groups;
                            }
                            _ => {
                                problem = Some(no_proposal());
                                continue 'groups;
                            }
                        },
                    }
                }
                return Ok((esp, *group));
            }
        }
        Err(problem.unwrap_or_else(no_proposal))
    }

    async fn quick(
        &mut self,
        esp: &Esp,
        address: Ipv4Addr,
        network: Net,
        group: Option<u16>,
    ) -> AppResult<Agreed> {
        let mut quick = Quick::start(&self.one, esp.new_spi(), address, network, group)
            .ok_or_else(no_proposal)?;
        self.send(quick.message.clone()).await?;
        let nonce = quick.nonce.clone();
        let answer = self.next(QUICK, Some(&quick.talk), &nonce, TRY).await?;
        quick.talk = answer.talk;
        let (last, agreed) = quick
            .finish(&self.one, &answer.payloads)
            .ok_or_else(no_proposal)?;
        self.send(last).await?;
        Ok(agreed)
    }
}

fn name_of_message(kind: u8) -> String {
    match kind {
        ASK => "question".into(),
        SET => "status".into(),
        kind => format!("message {kind}"),
    }
}

/// What a message speaks of, without what it says.
fn names(asked: &[(u16, &[u8])]) -> String {
    let names = asked.iter().map(|(kind, value)| match *kind {
        16520 => format!("type {}", number(value).unwrap_or_default()),
        XAUTH_USER => "user name".into(),
        XAUTH_PASSWORD => "password".into(),
        XAUTH_CODE => "passcode".into(),
        XAUTH_MESSAGE => "text".into(),
        XAUTH_STATUS => "status".into(),
        XAUTH_ANSWER => "answer".into(),
        kind => format!("attribute {kind}"),
    });
    names.collect::<Vec<_>>().join(", ")
}

fn number_of(value: &[u8]) -> Option<u32> {
    number(value)
}

/// Reads the address, the servers for names and the networks behind the gateway.
fn read_given(asked: &[(u16, &[u8])]) -> Option<Given> {
    let address = |value: &[u8]| -> Option<Ipv4Addr> {
        let four: [u8; 4] = value.get(..4)?.try_into().ok()?;
        Some(four.into()).filter(|address: &Ipv4Addr| !address.is_unspecified())
    };
    let all = |wanted| {
        let found = asked.iter().filter(move |(kind, _)| *kind == wanted);
        found.map(|(_, value)| *value)
    };
    Some(Given {
        address: all(ADDRESS).find_map(address)?,
        dns: all(DNS).filter_map(address).collect(),
        domains: all(DOMAIN)
            .filter_map(|name| String::from_utf8(name.to_vec()).ok())
            .flat_map(|names| {
                names
                    .split([',', ' ', '\0'])
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .filter(|name| !name.is_empty())
            .collect(),
        networks: all(SPLIT_NETWORKS)
            .flat_map(|list| list.as_chunks::<14>().0)
            .filter_map(|one| {
                let mask: [u8; 4] = one[4..8].try_into().ok()?;
                let first: [u8; 4] = one[..4].try_into().ok()?;
                Net::with_netmask(first.into(), mask.into())
            })
            .collect(),
    })
}

/// Looks after a connection that is up.
pub(super) struct V1 {
    one: Phase1,
    address: Ipv4Addr,
    group: Option<u16>,
    has_presence: bool,
    renewing: Option<(Quick, u32, Resend)>,
    answered: Option<Answered>,
    /// What came and what was answered, as either may get lost.
    seen: VecDeque<(Vec<u8>, Option<Vec<u8>>)>,
    question: Option<Resend>,
    over: bool,
}

impl V1 {
    fn delete_esp(&self, spi: u32) -> Vec<u8> {
        let body = delete(3, &[&spi.to_be_bytes()]);
        self.one.inform(Payloads::default().with(DELETE, body))
    }

    fn informed(&mut self, esp: &mut Esp, payloads: &Payloads) -> Option<Vec<u8>> {
        let mut answer = None;
        for (kind, data) in payloads.all(NOTIFY).filter_map(read_notify) {
            match kind {
                ARE_YOU_THERE => answer = Some(self.one.presence(I_AM_THERE, data)),
                I_AM_THERE => self.question = None,
                1..=30 => {
                    tracing::info!(kind, "the gateway reported an error");
                    if let Some((_, old, _)) = self.renewing.take() {
                        esp.postpone(old, Duration::from_secs(60));
                    }
                }
                _ => {}
            }
        }
        for body in payloads.all(DELETE) {
            match body.get(4) {
                Some(1) => self.over = true,
                Some(3) => {
                    for spi in body.get(8..).unwrap_or_default().as_chunks::<4>().0 {
                        let spi = u32::from_be_bytes(*spi);
                        if let Some(known) = esp.by_gateway_spi(spi) {
                            esp.retire(known.spi_in);
                        }
                    }
                }
                _ => {}
            }
        }
        answer
    }

    fn quick(&mut self, esp: &mut Esp, header: &Header, body: &[u8]) -> Option<Vec<u8>> {
        if let Some((quick, _, _)) = &self.renewing
            && quick.talk.id == header.id
        {
            let mut talk = quick.talk.clone();
            let payloads = self.one.open(&mut talk, header, body, &quick.nonce)?;
            let (mut quick, old, _) = self.renewing.take()?;
            quick.talk = talk;
            let (last, agreed) = quick.finish(&self.one, &payloads)?;
            esp.add(agreed)?;
            esp.retire(old);
            return Some(last);
        }
        if let Some(answered) = &self.answered
            && answered.talk.id == header.id
        {
            if answered.is_proven(&self.one, header, body) {
                let agreed = self.answered.take()?.agreed;
                let networks = agreed.networks.clone();
                let before = esp.known();
                esp.add(agreed)?;
                for old in before {
                    if old.networks == networks {
                        esp.retire(old.spi_in);
                    }
                }
            }
            return None;
        }
        let mut talk = self.one.talk(header.id);
        let asked = self.one.open(&mut talk, header, body, &[])?;
        let (message, answered) = Answered::answer(&self.one, esp, talk, &asked)?;
        self.answered = Some(answered);
        Some(message)
    }
}

impl Control for V1 {
    fn handle(&mut self, message: &[u8], esp: &mut Esp) -> Vec<Vec<u8>> {
        if let Some((_, answer)) = self.seen.iter().find(|(seen, _)| seen == message) {
            return answer.iter().cloned().collect();
        }
        let Some((header, body)) = Header::read(message) else {
            return Vec::new();
        };
        if header.spis != self.one.spis || header.flags & ENCRYPTED == 0 {
            return Vec::new();
        }
        let answer = match header.exchange {
            QUICK => self.quick(esp, &header, body),
            INFORMATIONAL => {
                let mut talk = self.one.talk(header.id);
                let payloads = self.one.open(&mut talk, &header, body, &[]);
                payloads.and_then(|payloads| self.informed(esp, &payloads))
            }
            _ => None,
        };
        self.seen.push_back((message.to_vec(), answer.clone()));
        if self.seen.len() > 8 {
            self.seen.pop_front();
        }
        answer.into_iter().collect()
    }

    fn tick(&mut self, esp: &mut Esp, quiet: bool) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        if !quiet {
            self.question = None;
        }
        match &mut self.question {
            Some(question) => match question.due() {
                Ok(again) => out.extend(again),
                Err(()) => self.over = true,
            },
            None if quiet && self.has_presence => {
                let number = random::<4>();
                let message = self.one.presence(ARE_YOU_THERE, &number);
                self.question = Some(Resend::new(message.clone()));
                out.push(message);
            }
            None => {}
        }
        if let Some((_, old, resend)) = &mut self.renewing {
            match resend.due() {
                Ok(again) => out.extend(again),
                Err(()) => {
                    esp.postpone(*old, Duration::from_secs(60));
                    self.renewing = None;
                }
            }
        } else if self.answered.is_none()
            && let Some(due) = esp.due().first()
            && let Some(quick) = Quick::start(
                &self.one,
                esp.new_spi(),
                self.address,
                due.networks[0],
                self.group,
            )
        {
            out.push(quick.message.clone());
            let resend = Resend::new(quick.message.clone());
            self.renewing = Some((quick, due.spi_in, resend));
        }
        // All keys are gone, and the gateway isn't about to give new ones.
        if esp.is_empty() && self.answered.is_none() {
            self.over = true;
        }
        out
    }

    fn is_over(&self) -> bool {
        self.over
    }

    fn goodbye(&mut self, esp: &Esp) -> Vec<Vec<u8>> {
        let known = esp.known().into_iter();
        let mut out: Vec<_> = known.map(|known| self.delete_esp(known.spi_in)).collect();
        let body = delete(1, &[&self.one.spis]);
        out.push(self.one.inform(Payloads::default().with(DELETE, body)));
        out
    }
}
