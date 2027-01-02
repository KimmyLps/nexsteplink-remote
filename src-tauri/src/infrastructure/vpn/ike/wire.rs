//! What IKE messages look like. Both versions share the header and the way payloads are chained.

pub(super) const HEADER: usize = 28;

/// The fields in front of every message.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Header {
    /// The SPI of whoever started the security association, then the other's.
    pub spis: [u8; 16],
    /// The kind of the first payload.
    pub first: u8,
    pub version: u8,
    pub exchange: u8,
    pub flags: u8,
    pub id: u32,
}

impl Header {
    /// Reads a message and checks that it is as long as it says.
    pub(super) fn read(message: &[u8]) -> Option<(Self, &[u8])> {
        let (head, _) = message.split_first_chunk::<HEADER>()?;
        let length = u32::from_be_bytes(head[24..28].try_into().ok()?) as usize;
        let header = Self {
            spis: head[..16].try_into().ok()?,
            first: head[16],
            version: head[17],
            exchange: head[18],
            flags: head[19],
            id: u32::from_be_bytes(head[20..24].try_into().ok()?),
        };
        Some((header, message.get(HEADER..length)?))
    }

    /// `length` is that of everything after the header.
    pub(super) fn write(&self, length: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER + length);
        out.extend(self.spis);
        out.extend([self.first, self.version, self.exchange, self.flags]);
        out.extend(self.id.to_be_bytes());
        out.extend(((HEADER + length) as u32).to_be_bytes());
        out
    }

    pub(super) fn message(&self, body: &[u8]) -> Vec<u8> {
        let mut out = self.write(body.len());
        out.extend(body);
        out
    }

    pub(super) fn starter(&self) -> &[u8] {
        &self.spis[..8]
    }

    pub(super) fn answerer(&self) -> &[u8] {
        &self.spis[8..]
    }
}

pub(super) struct Payload {
    pub kind: u8,
    pub body: Vec<u8>,
}

/// The payloads of one message, in order.
#[derive(Default)]
pub(super) struct Payloads(pub Vec<Payload>);

impl Payloads {
    pub(super) fn with(mut self, kind: u8, body: impl Into<Vec<u8>>) -> Self {
        self.0.push(Payload {
            kind,
            body: body.into(),
        });
        self
    }

    pub(super) fn first(&self) -> u8 {
        self.0.first().map_or(0, |payload| payload.kind)
    }

    pub(super) fn write(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (index, payload) in self.0.iter().enumerate() {
            let next = self.0.get(index + 1).map_or(0, |next| next.kind);
            out.extend([next, 0]);
            out.extend((payload.body.len() as u16 + 4).to_be_bytes());
            out.extend(&payload.body);
        }
        out
    }

    /// Reads the chain that starts with a `first`, and returns how long it is as well. Padding may
    /// follow.
    pub(super) fn read(first: u8, data: &[u8]) -> Option<(Self, usize)> {
        let mut payloads = Self::default();
        let (mut kind, mut at) = (first, 0);
        while kind != 0 {
            let [next, _, high, low] = *data.get(at..at + 4)? else {
                return None;
            };
            let length = usize::from(u16::from_be_bytes([high, low]));
            let body = data.get(at + 4..at + length)?;
            payloads = payloads.with(kind, body);
            kind = next;
            at += length;
        }
        Some((payloads, at))
    }

    pub(super) fn get(&self, kind: u8) -> Option<&[u8]> {
        self.all(kind).next()
    }

    pub(super) fn all(&self, kind: u8) -> impl Iterator<Item = &[u8]> {
        let wanted = self.0.iter().filter(move |payload| payload.kind == kind);
        wanted.map(|payload| payload.body.as_slice())
    }
}

/// Writes `kind, length, value`, or the short form with the value in place of the length.
pub(super) fn attribute(kind: u16, value: &[u8]) -> Vec<u8> {
    let mut out = kind.to_be_bytes().to_vec();
    out.extend((value.len() as u16).to_be_bytes());
    out.extend(value);
    out
}

pub(super) fn short(kind: u16, value: u16) -> [u8; 4] {
    let [a, b] = (kind | 0x8000).to_be_bytes();
    let [c, d] = value.to_be_bytes();
    [a, b, c, d]
}

/// Reads a list of attributes in either form. What is cut off at the end is left out.
pub(super) fn attributes(mut data: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    while let Some((head, rest)) = data.split_first_chunk::<4>() {
        let kind = u16::from_be_bytes([head[0], head[1]]);
        if kind & 0x8000 != 0 {
            out.push((kind & 0x7fff, &data[2..4]));
            data = rest;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([head[2], head[3]]));
        let Some(value) = rest.get(..length) else {
            break;
        };
        out.push((kind, value));
        data = &rest[length..];
    }
    out
}

/// A number of up to four bytes.
pub(super) fn number(value: &[u8]) -> Option<u32> {
    (value.len() <= 4).then(|| {
        value
            .iter()
            .fold(0, |number, byte| number << 8 | u32::from(*byte))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_go_there_and_back() {
        let payloads = Payloads::default()
            .with(33, *b"offer")
            .with(40, *b"nonce")
            .with(33, *b"");
        let header = Header {
            spis: *b"12345678abcdefgh",
            first: payloads.first(),
            version: 0x20,
            exchange: 34,
            flags: 8,
            id: 7,
        };
        let mut message = header.message(&payloads.write());
        message.extend([0; 3]);
        let (read, body) = Header::read(&message).unwrap();
        assert_eq!(read, header);
        let (read, length) = Payloads::read(read.first, body).unwrap();
        assert_eq!((read.0.len(), length), (3, 4 * 3 + 10));
        assert_eq!(read.get(40), Some(&b"nonce"[..]));
        assert!(Header::read(&message[..HEADER + 2]).is_none());
        assert!(Payloads::read(33, &[0, 0, 0, 2]).is_none());
        assert!(Payloads::read(33, &body[..6]).is_none());
    }

    #[test]
    fn attributes_in_both_forms() {
        let data = [&short(14, 256)[..], &attribute(12, &[0, 1, 0x51, 0x80])].concat();
        let read = attributes(&data);
        assert_eq!(read[0], (14, &[1, 0][..]));
        assert_eq!(number(read[1].1), Some(86400));
        assert!(attributes(&data[..9]).len() == 1);
    }
}
