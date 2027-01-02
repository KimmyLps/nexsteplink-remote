//! How the user signs in with IKE version 2: a user name, then MSCHAPv2 or a plain password, and a
//! code when the gateway wants one.

use super::super::crypto::{random, same};
use des::cipher::{BlockCipherEncrypt, KeyInit};
use md4::{Digest, Md4};
use sha1::Sha1;

const REQUEST: u8 = 1;
const RESPONSE: u8 = 2;
const SUCCESS: u8 = 3;
const FAILURE: u8 = 4;

const IDENTITY: u8 = 1;
const NOTICE: u8 = 2;
const REFUSE: u8 = 3;
const TOKEN: u8 = 6;
const MSCHAP: u8 = 26;

const CHALLENGE: u8 = 1;
const ANSWER: u8 = 2;

/// What to do after a message from the gateway.
#[derive(Debug, PartialEq)]
pub(super) enum Next {
    Send(Vec<u8>),
    /// Ask the user for a code, then `code`.
    Code(Option<String>),
    Refused,
    /// Signed in. Holds the key that both sides now share, when the method makes one.
    Done(Option<[u8; 64]>),
    /// Not something that a gateway in order would say.
    Strange,
}

impl Next {
    /// What it is, without what it holds.
    pub(super) fn name(&self) -> String {
        match self {
            Self::Send(message) => format!("answered method {}", message.get(4).unwrap_or(&0)),
            Self::Code(_) => "asked for a code".into(),
            Self::Refused => "refused".into(),
            Self::Done(_) => "accepted".into(),
            Self::Strange => "unknown message".into(),
        }
    }
}

pub(super) struct Eap<'a> {
    username: &'a str,
    password: &'a str,
    /// What the gateway will prove it knows, and the key that follows from it.
    expected: Option<([u8; 20], [u8; 64])>,
    key: Option<[u8; 64]>,
    gave_password: bool,
    /// The number of the question for a code.
    asked: u8,
}

fn packet(id: u8, kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = vec![RESPONSE, id];
    out.extend((data.len() as u16 + 5).to_be_bytes());
    out.push(kind);
    out.extend(data);
    out
}

impl<'a> Eap<'a> {
    pub(super) fn new(username: &'a str, password: &'a str) -> Self {
        Self {
            username,
            password,
            expected: None,
            key: None,
            gave_password: false,
            asked: 0,
        }
    }

    pub(super) fn take(&mut self, message: &[u8]) -> Next {
        let Some((&[code, id, high, low], data)) = message.split_first_chunk::<4>() else {
            return Next::Strange;
        };
        let length = usize::from(u16::from_be_bytes([high, low]));
        let data = &data[..length.saturating_sub(4).min(data.len())];
        match (code, data) {
            // FortiGate's own addition: the password was right, and now it wants a code.
            (SUCCESS, [TOKEN, ..]) if self.key.is_some() => {
                Next::Send(packet(id, MSCHAP, &[SUCCESS]))
            }
            (SUCCESS, _) => Next::Done(self.key),
            (FAILURE, _) => Next::Refused,
            (REQUEST, [IDENTITY, ..]) => Next::Send(packet(id, IDENTITY, self.username.as_bytes())),
            (REQUEST, [NOTICE, ..]) => Next::Send(packet(id, NOTICE, &[])),
            (REQUEST, [MSCHAP, data @ ..]) => self.mschap(id, data),
            (REQUEST, [TOKEN, prompt @ ..]) => {
                if !self.gave_password {
                    self.gave_password = true;
                    return Next::Send(packet(id, TOKEN, self.password.as_bytes()));
                }
                self.asked = id;
                let prompt = String::from_utf8_lossy(prompt).trim().to_owned();
                Next::Code(Some(prompt).filter(|prompt| !prompt.is_empty()))
            }
            // Something else: say what would do.
            (REQUEST, [_, ..]) => Next::Send(packet(id, REFUSE, &[MSCHAP, TOKEN])),
            _ => Next::Strange,
        }
    }

    pub(super) fn code(&mut self, code: &str) -> Vec<u8> {
        // The key from the password no longer counts.
        self.key = None;
        packet(self.asked, TOKEN, code.as_bytes())
    }

    fn mschap(&mut self, id: u8, data: &[u8]) -> Next {
        match *data {
            [CHALLENGE, number, _, _, 16, ref rest @ ..] if rest.len() >= 16 => {
                let Some((theirs, _)) = rest.split_first_chunk::<16>() else {
                    return Next::Strange;
                };
                let ours = random::<16>();
                let proof = Proof::new(self.username, self.password, theirs, &ours);
                self.expected = Some((proof.theirs, proof.key));
                self.gave_password = true;
                let mut answer = vec![ANSWER, number];
                let length = 4 + 1 + 49 + self.username.len();
                answer.extend((length as u16).to_be_bytes());
                answer.push(49);
                answer.extend(ours);
                answer.extend([0; 8]);
                answer.extend(proof.ours);
                answer.push(0);
                answer.extend(self.username.as_bytes());
                Next::Send(packet(id, MSCHAP, &answer))
            }
            [SUCCESS, _, _, _, ref text @ ..] => {
                // The gateway knows the password too, or it is someone else.
                let Some((expected, key)) = self.expected.take() else {
                    return Next::Strange;
                };
                let hex: String = expected.iter().map(|byte| format!("{byte:02X}")).collect();
                let given = text.strip_prefix(b"S=").and_then(|text| text.get(..40));
                if !given.is_some_and(|given| same(&given.to_ascii_uppercase(), hex.as_bytes())) {
                    return Next::Strange;
                }
                self.key = Some(key);
                Next::Send(packet(id, MSCHAP, &[SUCCESS]))
            }
            [FAILURE, ..] => Next::Refused,
            _ => Next::Strange,
        }
    }
}

/// The calculations of MSCHAPv2 (RFC 2759) and the key from it (RFC 3079).
struct Proof {
    ours: [u8; 24],
    theirs: [u8; 20],
    key: [u8; 64],
}

fn sha1(parts: &[&[u8]]) -> [u8; 20] {
    let mut hash = Sha1::new();
    parts.iter().for_each(|part| hash.update(part));
    hash.finalize().into()
}

impl Proof {
    fn new(username: &str, password: &str, theirs: &[u8; 16], ours: &[u8; 16]) -> Self {
        // The domain in front of a user name isn't part of it here.
        let name = username
            .rsplit_once('\\')
            .map_or(username, |(_, name)| name);
        let short = sha1(&[ours, theirs, name.as_bytes()]);
        let challenge: [u8; 8] = short[..8].try_into().expect("eight bytes");
        let wide: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let hash: [u8; 16] = Md4::digest(&wide).into();
        let twice: [u8; 16] = Md4::digest(hash).into();

        let mut long = [0; 21];
        long[..16].copy_from_slice(&hash);
        let mut answer = [0; 24];
        let blocks = answer.as_chunks_mut::<8>().0;
        for (key, out) in long.as_chunks::<7>().0.iter().zip(blocks) {
            *out = des(*key, challenge);
        }

        let first = sha1(&[&twice, &answer, b"Magic server to client signing constant"]);
        let proof = sha1(&[
            &first,
            &challenge,
            b"Pad to make it do more than one iteration",
        ]);

        let master = sha1(&[&twice, &answer, b"This is the MPPE Master Key"]);
        let part = |what: &[u8]| sha1(&[&master[..16], &[0; 40], what, &[0xf2; 40]]);
        let received = part(
            b"On the client side, this is the send key; on the server side, it is the receive key.",
        );
        let sent = part(
            b"On the client side, this is the receive key; on the server side, it is the send key.",
        );
        let mut key = [0; 64];
        key[..16].copy_from_slice(&received[..16]);
        key[16..32].copy_from_slice(&sent[..16]);
        Self {
            ours: answer,
            theirs: proof,
            key,
        }
    }
}

fn des(key: [u8; 7], block: [u8; 8]) -> [u8; 8] {
    let bits = key
        .iter()
        .fold(0u64, |bits, byte| bits << 8 | u64::from(*byte));
    // Seven bits in each byte. The eighth is a check that nobody looks at.
    let spread: [u8; 8] = std::array::from_fn(|at| ((bits >> (49 - at * 7)) as u8) << 1);
    let mut block = block.into();
    des::Des::new(&spread.into()).encrypt_block(&mut block);
    block.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_mschap() {
        // RFC 2759, 9.2.
        let theirs = *b"\x5b\x5d\x7c\x7d\x7b\x3f\x2f\x3e\x3c\x2c\x60\x21\x32\x26\x26\x28";
        let ours = *b"\x21\x40\x23\x24\x25\x5e\x26\x2a\x28\x29\x5f\x2b\x3a\x33\x7c\x7e";
        let proof = Proof::new("User", "clientPass", &theirs, &ours);
        assert_eq!(proof.ours[..6], [0x82, 0x30, 0x9e, 0xcd, 0x8d, 0x70]);
        assert_eq!(proof.theirs[..6], [0x40, 0x7a, 0x55, 0x89, 0x11, 0x5f]);
        let named = Proof::new("OFFICE\\User", "clientPass", &theirs, &ours);
        assert_eq!(named.ours, proof.ours);
    }

    #[test]
    fn password_then_code() {
        let mut eap = Eap::new("kim", "secret");
        let ask = |kind: u8, data: &[u8]| {
            let mut message = packet(9, kind, data);
            message[0] = REQUEST;
            message
        };
        assert_eq!(
            eap.take(&ask(IDENTITY, b"")),
            Next::Send(packet(9, IDENTITY, b"kim"))
        );
        // A method that the app doesn't know.
        assert_eq!(
            eap.take(&ask(21, &[0x20])),
            Next::Send(packet(9, REFUSE, &[MSCHAP, TOKEN]))
        );
        assert_eq!(
            eap.take(&ask(TOKEN, b"Password")),
            Next::Send(packet(9, TOKEN, b"secret"))
        );
        assert_eq!(
            eap.take(&ask(TOKEN, b"Code: ")),
            Next::Code(Some("Code:".into()))
        );
        assert_eq!(eap.code("123"), packet(9, TOKEN, b"123"));
        assert_eq!(eap.take(&[SUCCESS, 9, 0, 4]), Next::Done(None));
        assert_eq!(eap.take(&[FAILURE, 9, 0, 4]), Next::Refused);
        assert_eq!(eap.take(&[SUCCESS]), Next::Strange);
    }

    #[test]
    fn a_gateway_that_does_not_know_the_password() {
        let mut eap = Eap::new("kim", "secret");
        let challenge = [
            &[REQUEST, 1, 0, 30, MSCHAP, CHALLENGE, 1, 0, 25, 16][..],
            &[7; 20],
        ]
        .concat();
        assert!(matches!(eap.take(&challenge), Next::Send(_)));
        let claim = [
            &[REQUEST, 2, 0, 51, MSCHAP, SUCCESS, 1, 0, 46][..],
            b"S=",
            &[b'0'; 40],
        ]
        .concat();
        assert_eq!(eap.take(&claim), Next::Strange);
    }
}
