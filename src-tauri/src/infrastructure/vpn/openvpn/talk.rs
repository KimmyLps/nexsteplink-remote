//! One handshake with the gateway: a small reliable channel over packets, TLS inside it, and the
//! exchange of keys and messages inside that.

use super::{data::KeyMaterial, tls::TooWeak, wrap::HEAD};
use crate::{
    application::ports::SignIn,
    error::{AppError, AppResult, ErrorCode},
    infrastructure::vpn::{crypto::Digest, failed},
};
use hmac::{KeyInit, Mac};
use rustls::{ClientConfig, ClientConnection, pki_types::ServerName};
use std::{
    collections::{BTreeMap, VecDeque},
    io::{Read, Write},
    net::Ipv4Addr,
    sync::Arc,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

pub(super) const SOFT_RESET: u8 = 3;
pub(super) const CONTROL: u8 = 4;
pub(super) const ACK: u8 = 5;
pub(super) const RESET_CLIENT: u8 = 7;
pub(super) const RESET_SERVER: u8 = 8;
pub(super) const RESET_CLIENT_V3: u8 = 10;
/// A control packet that carries the client's sealed key again.
pub(super) const CONTROL_WITH_KEY: u8 = 11;

/// Leaves room for what protects the packet on networks with short ones.
const PIECE: usize = 1100;
/// Gateways keep only a few packets that came too early.
const WINDOW: usize = 4;
const MAX_ACKS: usize = 4;
const FIRST_WAIT: Duration = Duration::from_secs(1);
const LAST_WAIT: Duration = Duration::from_secs(8);
const MAX_TEXT: usize = 256 * 1024;

pub(super) type SessionId = [u8; 8];

struct Piece {
    number: u32,
    kind: u8,
    body: Vec<u8>,
    sent: Option<Instant>,
    wait: Duration,
}

pub(super) enum Heard {
    /// The gateway proved who it is.
    Verified,
    /// Both sides have what they need to make keys.
    Keys,
    Message(String),
}

pub(super) struct Talk {
    pub id: u8,
    out: VecDeque<Piece>,
    next_out: u32,
    next_in: u32,
    early: BTreeMap<u32, Vec<u8>>,
    acks: VecDeque<u32>,
    tls: ClientConnection,
    verified: bool,
    /// What this side adds to the keys: 48 secret bytes, then two times 32.
    ours: Zeroizing<[u8; 112]>,
    theirs: Option<[u8; 64]>,
    /// The gateway's settings, in which older ones name their cipher.
    pub settings: String,
    text: Zeroizing<Vec<u8>>,
}

impl Talk {
    pub(super) fn new(id: u8, reset: u8, config: &Arc<ClientConfig>) -> AppResult<Self> {
        // No name is sent, and the file says which one to expect.
        let nobody = ServerName::from(std::net::IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        let tls =
            ClientConnection::new(config.clone(), nobody).map_err(|_| AppError::internal())?;
        let mut talk = Self {
            id,
            out: VecDeque::new(),
            next_out: 0,
            next_in: 0,
            early: BTreeMap::new(),
            acks: VecDeque::new(),
            tls,
            verified: false,
            ours: Zeroizing::new(crate::infrastructure::vpn::crypto::random()),
            theirs: None,
            settings: String::new(),
            text: Zeroizing::default(),
        };
        talk.queue(reset, Vec::new());
        Ok(talk)
    }

    fn queue(&mut self, kind: u8, body: Vec<u8>) {
        self.out.push_back(Piece {
            number: self.next_out,
            kind,
            body,
            sent: None,
            wait: FIRST_WAIT,
        });
        self.next_out += 1;
    }

    /// The gateway forgot the client's key and wants it again with the next packet.
    pub(super) fn repeat_key(&mut self) {
        if let Some(piece) = self.out.iter_mut().find(|piece| piece.kind == CONTROL) {
            piece.kind = CONTROL_WITH_KEY;
        }
    }

    /// Starts TLS, once the gateway answered the reset.
    pub(super) fn begin(&mut self) -> AppResult<()> {
        self.push_tls()
    }

    fn push_tls(&mut self) -> AppResult<()> {
        let mut bytes = Vec::new();
        while self.tls.wants_write() {
            self.tls
                .write_tls(&mut bytes)
                .map_err(|_| AppError::internal())?;
        }
        for piece in bytes.chunks(PIECE) {
            self.queue(CONTROL, piece.to_vec());
        }
        Ok(())
    }

    pub(super) fn say(&mut self, text: &[u8]) -> AppResult<()> {
        let sent = self.tls.writer().write_all(text);
        sent.map_err(|_| AppError::internal())?;
        self.push_tls()
    }

    /// Everything that should go out now, as kind and body.
    pub(super) fn due(&mut self, remote: Option<&SessionId>) -> Vec<(u8, Vec<u8>)> {
        let now = Instant::now();
        let mut due = Vec::new();
        for piece in self.out.iter_mut().take(WINDOW) {
            if piece.sent.is_some_and(|sent| now < sent + piece.wait) {
                continue;
            }
            if piece.sent.is_some() {
                piece.wait = (piece.wait * 2).min(LAST_WAIT);
            }
            piece.sent = Some(now);
            let mut body = acks(&mut self.acks, remote);
            body.extend(piece.number.to_be_bytes());
            body.extend(&piece.body);
            due.push((piece.kind, body));
        }
        while !self.acks.is_empty() && remote.is_some() {
            due.push((ACK, acks(&mut self.acks, remote)));
        }
        due
    }

    /// When something has to be sent again.
    pub(super) fn next_due(&self) -> Option<Instant> {
        self.out
            .iter()
            .take(WINDOW)
            .map(|piece| {
                piece
                    .sent
                    .map_or_else(Instant::now, |sent| sent + piece.wait)
            })
            .min()
    }

    /// Takes in what follows the head of a control packet.
    pub(super) fn hear(&mut self, kind: u8, body: &[u8]) -> AppResult<Vec<Heard>> {
        let cut = || failed("short control packet");
        let (count, rest) = body.split_first().ok_or_else(cut)?;
        let (acks, mut rest) = rest
            .split_at_checked(usize::from(*count) * 4)
            .ok_or_else(cut)?;
        for number in acks.as_chunks::<4>().0 {
            let number = u32::from_be_bytes(*number);
            self.out.retain(|piece| piece.number != number);
        }
        if *count != 0 {
            rest = rest.get(size_of::<SessionId>()..).ok_or_else(cut)?;
        }
        if kind == ACK {
            return Ok(Vec::new());
        }
        let (id, payload) = rest.split_at_checked(4).ok_or_else(cut)?;
        let id = number(id).ok_or_else(cut)?;
        // Even one that was seen before: the gateway may have missed the answer.
        if !self.acks.contains(&id) {
            self.acks.push_back(id);
        }
        if id >= self.next_in && id - self.next_in < 64 {
            self.early.insert(id, payload.to_vec());
        }
        let mut heard = Vec::new();
        while let Some(payload) = self.early.remove(&self.next_in) {
            self.next_in += 1;
            // The first one only says that the gateway is there.
            if self.next_in > 1 {
                self.hear_tls(&payload, &mut heard)?;
            }
        }
        Ok(heard)
    }

    fn hear_tls(&mut self, mut bytes: &[u8], heard: &mut Vec<Heard>) -> AppResult<()> {
        while !bytes.is_empty() {
            let read = self.tls.read_tls(&mut bytes);
            read.map_err(|_| failed("TLS buffer"))?;
            let state = self.tls.process_new_packets().map_err(refused)?;
            let start = self.text.len();
            self.text.resize(start + state.plaintext_bytes_to_read(), 0);
            let read = self.tls.reader().read_exact(&mut self.text[start..]);
            read.map_err(|_| AppError::internal())?;
            if self.text.len() > MAX_TEXT {
                return Err(failed("endless message"));
            }
        }
        self.push_tls()?;
        if !self.verified && !self.tls.is_handshaking() {
            self.verified = true;
            heard.push(Heard::Verified);
        }
        if self.theirs.is_none() {
            if !self.hear_keys()? {
                return Ok(());
            }
            heard.push(Heard::Keys);
        }
        while let Some(&first) = self.text.first() {
            if first == 0 {
                // Names and passwords that only clients send, left empty.
                let Some(length) = self.text.get(1) else {
                    break;
                };
                let end = 2 + usize::from(*length);
                if self.text.len() < end {
                    break;
                }
                self.text.drain(..end);
                continue;
            }
            let Some(end) = self.text.iter().position(|byte| *byte == 0) else {
                break;
            };
            let message = String::from_utf8_lossy(&self.text[..end]).into_owned();
            self.text.drain(..=end);
            heard.push(Heard::Message(message));
        }
        Ok(())
    }

    /// Returns whether the gateway's part of the keys is there.
    fn hear_keys(&mut self) -> AppResult<bool> {
        const RANDOM: usize = 5;
        const LENGTH: usize = RANDOM + 64;
        let Some(length) = self.text.get(LENGTH..LENGTH + 2) else {
            return Ok(false);
        };
        let end = LENGTH + 2 + usize::from(u16::from_be_bytes([length[0], length[1]]));
        if self.text.len() < end {
            return Ok(false);
        }
        if self.text[..4] != [0; 4] || self.text[4] & 0x0f != 2 {
            return Err(failed("unknown way to exchange keys"));
        }
        let mut theirs = [0; 64];
        theirs.copy_from_slice(&self.text[RANDOM..LENGTH]);
        self.theirs = Some(theirs);
        let settings = &self.text[LENGTH + 2..end];
        self.settings = String::from_utf8_lossy(settings)
            .trim_end_matches('\0')
            .to_owned();
        self.text.drain(..end);
        Ok(true)
    }

    /// Sends this side's part of the keys, with the name and password.
    pub(super) fn say_keys(
        &mut self,
        settings: &str,
        sign_in: Option<&SignIn>,
        about: &str,
    ) -> AppResult<()> {
        let mut text = Zeroizing::new(vec![0, 0, 0, 0, 2]);
        text.extend(self.ours.iter());
        let mut add = |value: &str| {
            if value.is_empty() {
                text.extend([0, 0]);
                return;
            }
            text.extend((value.len() as u16 + 1).to_be_bytes());
            text.extend(value.as_bytes());
            text.push(0);
        };
        add(settings);
        add(sign_in.map_or("", |sign_in| &sign_in.username));
        add(sign_in.map_or("", |sign_in| sign_in.password.expose()));
        add(about);
        self.say(&text)
    }

    pub(super) fn material(
        &self,
        from_tls: bool,
        local: &SessionId,
        remote: &SessionId,
    ) -> AppResult<KeyMaterial> {
        if from_tls {
            let keys = Zeroizing::new([0; 256]);
            let exported =
                self.tls
                    .export_keying_material(*keys, b"EXPORTER-OpenVPN-datakeys", None);
            return exported
                .map(Zeroizing::new)
                .map_err(|_| failed("no keys from TLS"));
        }
        let theirs = self.theirs.ok_or_else(|| failed("no key exchange"))?;
        let (secret, ours) = self.ours.split_at(48);
        let seed = [b"OpenVPN master secret", &ours[..32], &theirs[..32]].concat();
        let master = tls1_prf(secret, &seed, 48);
        let seed = [
            b"OpenVPN key expansion",
            &ours[32..],
            &theirs[32..],
            local,
            remote,
        ]
        .concat();
        let mut keys = Zeroizing::new([0; 256]);
        keys.copy_from_slice(&tls1_prf(&master, &seed, 256));
        Ok(keys)
    }
}

fn number(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.try_into().ok()?))
}

fn acks(waiting: &mut VecDeque<u32>, remote: Option<&SessionId>) -> Vec<u8> {
    let Some(remote) = remote else {
        return vec![0];
    };
    let now: Vec<_> = waiting.drain(..waiting.len().min(MAX_ACKS)).collect();
    let mut body = vec![now.len() as u8];
    now.iter().for_each(|id| body.extend(id.to_be_bytes()));
    if !now.is_empty() {
        body.extend(remote);
    }
    body
}

pub(super) fn head(kind: u8, key: u8, session: &SessionId) -> [u8; HEAD] {
    let mut head = [0; HEAD];
    head[0] = kind << 3 | key;
    head[1..].copy_from_slice(session);
    head
}

fn refused(error: rustls::Error) -> AppError {
    tracing::warn!(%error, "OpenVPN handshake");
    use rustls::CertificateError as Why;
    match error {
        rustls::Error::InvalidCertificate(why) => {
            let (code, message) = match why {
                Why::UnknownIssuer | Why::BadSignature => (
                    ErrorCode::VpnCertificateIssuer,
                    "The issuer of the gateway's certificate isn't the one in the file.",
                ),
                Why::NotValidForName | Why::NotValidForNameContext { .. } => (
                    ErrorCode::VpnCertificateName,
                    "The name in the gateway's certificate isn't the one in the file.",
                ),
                Why::Expired
                | Why::ExpiredContext { .. }
                | Why::NotValidYet
                | Why::NotValidYetContext { .. } => (
                    ErrorCode::VpnCertificateDate,
                    "The gateway's certificate isn't valid today.",
                ),
                Why::InvalidPurpose | Why::InvalidPurposeContext { .. } => (
                    ErrorCode::VpnCertificatePurpose,
                    "The gateway's certificate isn't one for servers.",
                ),
                Why::Other(ref other) if other.0.is::<TooWeak>() => (
                    ErrorCode::VpnCertificateWeak,
                    "The gateway's certificate is signed in a way that is no longer safe.",
                ),
                _ => (
                    ErrorCode::VpnCertificate,
                    "The gateway's certificate doesn't match the file.",
                ),
            };
            AppError::new(code, message)
        }
        rustls::Error::NoCertificatesPresented => AppError::new(
            ErrorCode::VpnCertificate,
            "The gateway showed no certificate.",
        ),
        rustls::Error::AlertReceived(_) => AppError::new(
            ErrorCode::VpnRefused,
            "The gateway doesn't accept the certificate in the file.",
        ),
        _ => failed("TLS"),
    }
}

/// How TLS 1.0 makes keys, which OpenVPN still uses for its own: MD5 and SHA-1 together.
fn tls1_prf(secret: &[u8], seed: &[u8], length: usize) -> Zeroizing<Vec<u8>> {
    fn stretch(hash: impl Fn(&[&[u8]]) -> Vec<u8>, seed: &[u8], length: usize) -> Vec<u8> {
        let mut out = Vec::new();
        let mut link = hash(&[seed]);
        while out.len() < length {
            out.extend(hash(&[&link, seed]));
            link = hash(&[&link]);
        }
        out.truncate(length);
        out
    }
    let half = secret.len().div_ceil(2);
    let (first, second) = (&secret[..half], &secret[secret.len() - half..]);
    let md5 = |parts: &[&[u8]]| {
        let mut mac = hmac::Hmac::<md5::Md5>::new_from_slice(first).expect("any length works");
        parts.iter().for_each(|part| mac.update(part));
        mac.finalize().into_bytes().to_vec()
    };
    let mut out = Zeroizing::new(stretch(md5, seed, length));
    let other = stretch(|parts| Digest::Sha1.hmac(second, parts), seed, length);
    out.iter_mut()
        .zip(&other)
        .for_each(|(byte, other)| *byte ^= other);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_way_to_make_keys() {
        // A well-known test vector for the TLS 1.0 PRF.
        let secret = [0xab; 48];
        let seed = [&b"PRF Testvector"[..], &[0xcd; 64]].concat();
        let out = tls1_prf(&secret, &seed, 104);
        assert_eq!(out[..8], [0xd3, 0xd4, 0xd1, 0xe3, 0x49, 0xb5, 0xd5, 0x15]);
        assert_eq!(out.len(), 104);
    }
}
