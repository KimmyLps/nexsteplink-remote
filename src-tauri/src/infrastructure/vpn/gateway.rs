//! What both FortiGate VPNs need: HTTPS to the gateway, and the way back from a browser.

use super::{ANSWER, lock, look_up, no_answer};
use crate::{
    application::ports::{LocalPrograms, UnknownCertificate, VpnObserver},
    domain::rancher::CertificateTrust,
    error::{AppError, AppResult, ErrorCode},
    infrastructure::{
        certificate::{Presented, tls_client},
        http::Http,
        platform::programs::SameUser,
    },
};
use rustls::pki_types::ServerName;
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};
use tokio_rustls::{TlsConnector, client::TlsStream};

/// FortiGate sends browsers back here. The port is fixed on its side.
const BACK: (Ipv4Addr, u16) = (Ipv4Addr::LOCALHOST, 8020);
/// How long the user may take on the organisation's page.
const BROWSER: Duration = Duration::from_secs(300);
/// Gateways look for the last word.
const AGENT: &str = "Mozilla/5.0 SV1";

pub(super) type Secure = Http<TlsStream<TcpStream>>;

pub(super) struct Gateway {
    pub host: String,
    pub port: u16,
    trust: Mutex<Option<CertificateTrust>>,
}

impl Gateway {
    pub(super) fn new(host: &str, port: u16, trust: Option<CertificateTrust>) -> Self {
        Self {
            host: host.to_owned(),
            port,
            trust: Mutex::new(trust),
        }
    }

    /// The host as it stands in a URL.
    pub(super) fn authority(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }

    /// Connects, and has the user look at a certificate that nobody here knows.
    pub(super) async fn connect(&self, observer: &dyn VpnObserver) -> AppResult<Secure> {
        let addresses = look_up(&self.host, self.port).await?;
        let name = ServerName::try_from(self.host.clone())
            .map_err(|_| AppError::validation("This isn't a valid gateway address."))?;
        let mut asked = false;
        loop {
            let mut stream = None;
            for address in addresses.iter().take(3) {
                let connecting = tokio::time::timeout(ANSWER, TcpStream::connect(address));
                if let Ok(Ok(connected)) = connecting.await {
                    stream = Some(connected);
                    break;
                }
            }
            let stream = stream.ok_or_else(no_answer)?;
            let _ = stream.set_nodelay(true);
            let refused: Arc<Mutex<Option<Presented>>> = Arc::default();
            let trust = lock(&self.trust).clone();
            let changed = trust.is_some();
            let config = tls_client(trust, &refused).map_err(|_| AppError::internal())?;
            let connector = TlsConnector::from(Arc::new(config));
            let connecting = connector.connect(name.clone(), stream);
            match tokio::time::timeout(ANSWER, connecting).await {
                Err(_) => return Err(no_answer()),
                Ok(Ok(stream)) => return Ok(Http::new(stream, self.authority(), AGENT)),
                Ok(Err(error)) => {
                    let presented = lock(&refused).take();
                    let Some(presented) = presented.filter(|_| !asked) else {
                        tracing::debug!(kind = ?error.kind(), "no TLS with the gateway");
                        return Err(no_answer());
                    };
                    let trust = accept(observer, &self.host, presented, changed);
                    *lock(&self.trust) = Some(trust.await?);
                    asked = true;
                }
            }
        }
    }
}

/// Has the user look at a certificate. Returns what to remember when they accept it.
pub(super) async fn accept(
    observer: &dyn VpnObserver,
    host: &str,
    presented: Presented,
    changed: bool,
) -> AppResult<CertificateTrust> {
    let question = UnknownCertificate {
        host: host.to_owned(),
        fingerprint: presented.fingerprint.clone(),
        issuer: presented.issuer_name,
        valid_until: presented.valid_until,
        changed,
        trust: CertificateTrust {
            fingerprint: presented.fingerprint,
            issuer: presented.issuer,
        },
    };
    observer.certificate(question).await
}

/// Waits for the browser to come back from the sign-in page.
pub(super) struct Return(TcpListener);

impl Return {
    /// Only one sign-in at a time can use the port.
    pub(super) async fn listen() -> AppResult<Self> {
        let busy = || {
            AppError::new(
                ErrorCode::TunnelPortInUse,
                "Port 8020 on this computer is in use, and the sign-in page comes back to it.",
            )
        };
        TcpListener::bind(BACK).await.map(Self).map_err(|_| busy())
    }

    /// Returns the first query that has `name` in it, as names and values.
    pub(super) async fn query(&self, name: &str) -> AppResult<Vec<(String, String)>> {
        let waiting = async {
            loop {
                let Ok((mut stream, from)) = self.0.accept().await else {
                    continue;
                };
                if !SameUser.may_enter(from, SocketAddr::from(BACK)) {
                    continue;
                }
                let asked = tokio::time::timeout(Duration::from_secs(5), request(&mut stream));
                let Ok(Some(path)) = asked.await else {
                    continue;
                };
                let query = path.split_once('?').map_or("", |(_, query)| query);
                let query = decode(query);
                let found = query.iter().any(|(key, _)| key == name);
                let (status, text) = if found {
                    ("200 OK", DONE)
                } else {
                    ("404 Not Found", "")
                };
                let answer = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n{text}",
                    text.len()
                );
                let _ = stream.write_all(answer.as_bytes()).await;
                let _ = stream.shutdown().await;
                if found {
                    return query;
                }
            }
        };
        tokio::time::timeout(BROWSER, waiting).await.map_err(|_| {
            AppError::new(
                ErrorCode::VpnSignInNeeded,
                "Nobody finished the sign-in in the browser.",
            )
        })
    }
}

const DONE: &str = "<!doctype html><meta charset=utf-8><title>Nex Remote</title>\
    <body style=\"font:18px/1.6 system-ui;max-width:32em;margin:20vh auto;padding:0 1em\">\
    <h1 style=\"font-size:24px\">เข้าระบบแล้ว</h1><p>ปิดหน้านี้แล้วกลับไปที่ Nex Remote ได้เลย</p>\
    <p lang=en>You are signed in. Close this page and go back to Nex Remote.</p>";

/// The path that a browser asks for.
async fn request(stream: &mut TcpStream) -> Option<String> {
    let mut reader = BufReader::new(stream).take(16 * 1024);
    let mut first = String::new();
    reader.read_line(&mut first).await.ok()?;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).await.ok()? == 0 || line.trim().is_empty() {
            break;
        }
    }
    let mut words = first.split(' ');
    (words.next()? == "GET").then(|| words.next().map(str::to_owned))?
}

/// Writes names and values the way a form does.
pub(super) fn encode(pairs: &[(&str, &str)]) -> String {
    let mut text = String::new();
    for (name, value) in pairs {
        if !text.is_empty() {
            text.push('&');
        }
        text.push_str(name);
        text.push('=');
        text.push_str(&escape(value));
    }
    text
}

pub(super) fn escape(value: &str) -> String {
    let mut text = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            text.push(byte.into());
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
    }
    text
}

pub(super) fn decode(query: &str) -> Vec<(String, String)> {
    let plain = |text: &str| {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let escaped = (bytes[at] == b'%')
                .then(|| u8::from_str_radix(text.get(at + 1..at + 3)?, 16).ok())
                .flatten();
            match (escaped, bytes[at]) {
                (Some(byte), _) => {
                    out.push(byte);
                    at += 2;
                }
                (None, b'+') => out.push(b' '),
                (None, byte) => out.push(byte),
            }
            at += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| pair.split_once('=').unwrap_or((pair, "")))
        .map(|(name, value)| (plain(name), plain(value)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_go_there_and_back() {
        let text = encode(&[("credential", "a&b=c d%+ก"), ("ajax", "1")]);
        assert_eq!(text, "credential=a%26b%3Dc%20d%25%2B%E0%B8%81&ajax=1");
        let pairs = decode(&text);
        assert_eq!(pairs[0].1, "a&b=c d%+ก");
        assert_eq!(decode("id=1%2&x")[0].1, "1%2");
    }
}
