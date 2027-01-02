//! FortiGate's SSL VPN: a sign-in over HTTPS, then PPP on the same kind of connection.

use super::{
    ANSWER, Carrier, Dialer, Line, QUEUE, Settings, Wires,
    crypto::random,
    failed,
    gateway::{Gateway, Return, Secure, decode, encode, escape},
    joined, lock, no_answer,
};
use crate::{
    application::ports::{SignIn, VpnObserver},
    domain::vpn::{Net, Vpn, VpnAuth, VpnStep},
    error::{AppError, AppResult, ErrorCode},
    infrastructure::http::Answer,
};
use async_trait::async_trait;
use regex::Regex;
use std::{
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::mpsc,
};

const LIMIT: usize = 4 * 1024 * 1024;
const MTU: usize = 1354;
const ECHO: Duration = Duration::from_secs(10);
const SILENCE: Duration = Duration::from_secs(35);

const LCP: u16 = 0xc021;
const IPCP: u16 = 0x8021;
const IPV4: u16 = 0x0021;

const REQUEST: u8 = 1;
const ACK: u8 = 2;
const NAK: u8 = 3;
const REJECT: u8 = 4;
const TERMINATE: u8 = 5;
const TERMINATED: u8 = 6;
const UNKNOWN_PROTOCOL: u8 = 8;
const ECHO_REQUEST: u8 = 9;
const ECHO_REPLY: u8 = 10;

pub(super) struct FortiSsl {
    gateway: Arc<Gateway>,
    realm: String,
    auth: VpnAuth,
    joins_code: bool,
    /// What the gateway knows the signed-in user by.
    cookie: Mutex<Option<String>>,
}

#[derive(Debug, Default, PartialEq)]
struct Given {
    address: Option<Ipv4Addr>,
    networks: Vec<Net>,
    dns: Vec<Ipv4Addr>,
    domains: Vec<String>,
}

enum SignedIn {
    Cookie(String),
    Refused,
    /// A code is needed, sent back together with these.
    Code {
        fields: Vec<(String, String)>,
        /// The field for the code.
        name: &'static str,
        prompt: Option<String>,
    },
}

impl FortiSsl {
    pub(super) fn new(vpn: &Vpn) -> Self {
        let content = &vpn.content;
        Self {
            gateway: Arc::new(Gateway::new(
                content.host(),
                content.port,
                vpn.trust.clone(),
            )),
            realm: content.realm().unwrap_or_default().to_owned(),
            auth: content.auth,
            joins_code: content.joins_code,
            cookie: Mutex::default(),
        }
    }

    async fn ask(
        &self,
        http: &mut Secure,
        observer: &dyn VpnObserver,
        method: &str,
        path: &str,
        cookie: Option<&str>,
        form: Option<&str>,
    ) -> AppResult<Answer> {
        if !http.is_reusable() {
            *http = self.gateway.connect(observer).await?;
        }
        let mut headers = Vec::new();
        if let Some(cookie) = cookie {
            headers.push(("Cookie", cookie));
        }
        if form.is_some() {
            headers.push(("Content-Type", "application/x-www-form-urlencoded"));
        }
        let exchange = async {
            http.send(method, path, &headers, form.map(str::as_bytes))
                .await?;
            http.answer(LIMIT).await
        };
        match tokio::time::timeout(ANSWER * 3, exchange).await {
            Ok(Ok(answer)) => Ok(answer),
            _ => Err(no_answer()),
        }
    }

    async fn sign_in(&self, http: &mut Secure, observer: &dyn VpnObserver) -> AppResult<String> {
        if self.auth == VpnAuth::Sso {
            return self.by_browser(http, observer).await;
        }
        const PATH: &str = "/remote/logincheck";
        let mut refused = false;
        loop {
            let SignIn { username, password } = if self.joins_code {
                joined(observer, refused, None).await?
            } else {
                observer.sign_in(refused).await?
            };
            let form = encode(&[
                ("username", &username),
                ("credential", password.expose()),
                ("realm", &self.realm),
                ("ajax", "1"),
            ]);
            let answer = self
                .ask(http, observer, "POST", PATH, None, Some(&form))
                .await?;
            let mut result = read_sign_in(&answer)?;
            observer.note(format!(
                "sign-in page answered {}: {}",
                answer.status,
                match &result {
                    SignedIn::Cookie(_) => "accepted",
                    SignedIn::Refused => "refused",
                    SignedIn::Code { .. } => "asks for a code",
                }
            ));
            if self.joins_code && matches!(result, SignedIn::Code { .. }) {
                // The password went with a code that can't be used again.
                result = SignedIn::Refused;
            }
            let mut wrong = false;
            while let SignedIn::Code {
                fields,
                name,
                prompt,
            } = &result
            {
                let code = observer.code(wrong, prompt.clone()).await?;
                let mut form = vec![("username", username.as_str()), ("realm", &self.realm)];
                form.extend(
                    fields
                        .iter()
                        .map(|(name, value)| (name.as_str(), value.as_str())),
                );
                form.push((name, code.expose()));
                let form = encode(&form);
                let answer = self
                    .ask(http, observer, "POST", PATH, None, Some(&form))
                    .await?;
                match read_sign_in(&answer)? {
                    // Each question takes one answer, so the way back is the password again.
                    SignedIn::Refused => {
                        wrong = true;
                        let form = encode(&[
                            ("username", &username),
                            ("credential", password.expose()),
                            ("realm", &self.realm),
                            ("ajax", "1"),
                        ]);
                        let answer = self
                            .ask(http, observer, "POST", PATH, None, Some(&form))
                            .await?;
                        result = read_sign_in(&answer)?;
                    }
                    next => result = next,
                }
            }
            match result {
                SignedIn::Cookie(cookie) => return Ok(cookie),
                _ => refused = true,
            }
        }
    }

    async fn by_browser(&self, http: &mut Secure, observer: &dyn VpnObserver) -> AppResult<String> {
        let back = Return::listen().await?;
        let mut url = format!(
            "https://{}/remote/saml/start?redirect=1",
            self.gateway.authority()
        );
        if !self.realm.is_empty() {
            url.push_str(&format!("&realm={}", escape(&self.realm)));
        }
        observer.browser(&url)?;
        let query = back.query("id").await?;
        let id = query.iter().find(|(name, _)| name == "id");
        let id = escape(id.map_or("", |(_, id)| id));
        // The connection has been idle for as long as the user took.
        *http = self.gateway.connect(observer).await?;
        let path = format!("/remote/saml/auth_id?id={id}");
        let answer = self.ask(http, observer, "GET", &path, None, None).await?;
        cookie(&answer).ok_or_else(|| {
            AppError::new(
                ErrorCode::VpnRefused,
                "The gateway didn't accept the sign-in from the browser.",
            )
        })
    }

    /// `None` when the gateway no longer knows the user.
    async fn settings(
        &self,
        http: &mut Secure,
        observer: &dyn VpnObserver,
        cookie: &str,
    ) -> AppResult<Option<Given>> {
        let path = "/remote/fortisslvpn_xml";
        let answer = self
            .ask(http, observer, "GET", path, Some(cookie), None)
            .await?;
        match answer.status {
            200 if answer.text().contains("<sslvpn-tunnel") => Ok(Some(given(&answer.text()))),
            200 | 302 | 401 | 403 => Ok(None),
            404 => Err(no_ssl()),
            _ => Err(failed("no settings from the SSL VPN")),
        }
    }
}

#[async_trait]
impl Dialer for FortiSsl {
    async fn dial(&self, observer: &dyn VpnObserver) -> AppResult<Carrier> {
        observer.step(VpnStep::FindGateway);
        observer.step(VpnStep::Verify);
        let mut http = self.gateway.connect(observer).await?;
        observer.step(VpnStep::SignIn);
        let known = lock(&self.cookie).take();
        let mut given = None;
        let mut cookie = String::new();
        if let Some(known) = known {
            given = self.settings(&mut http, observer, &known).await?;
            cookie = known;
        }
        let given = match given {
            Some(given) => given,
            None => {
                cookie = self.sign_in(&mut http, observer).await?;
                let given = self.settings(&mut http, observer, &cookie).await?;
                given.ok_or_else(|| {
                    AppError::new(
                        ErrorCode::VpnRefused,
                        "The gateway signed the user in, but doesn't let them use the VPN.",
                    )
                })?
            }
        };
        *lock(&self.cookie) = Some(cookie.clone());

        observer.step(VpnStep::GetAddress);
        if !http.is_reusable() {
            http = self.gateway.connect(observer).await?;
        }
        let headers = [("Cookie", cookie.as_str())];
        let asked = http.send("GET", "/remote/sslvpn-tunnel", &headers, None);
        asked.await.map_err(|_| no_answer())?;
        let (read, mut write) = tokio::io::split(http.into_stream());
        let mut ppp = Ppp::new(read, given.address);
        let meeting = tokio::time::timeout(ANSWER * 2, ppp.meet(&mut write));
        let address = meeting.await.map_err(|_| no_answer())??;

        let mut dns = given.dns;
        if dns.is_empty() {
            dns = ppp
                .dns
                .iter()
                .copied()
                .filter(|dns| !dns.is_unspecified())
                .collect();
        }
        let (to_gateway, outgoing) = mpsc::channel(QUEUE);
        let (incoming, from_gateway) = mpsc::channel(QUEUE);
        let line = Line::new();
        let gateway = self.gateway.clone();
        let work = carry(
            ppp,
            write,
            line.clone(),
            outgoing,
            incoming,
            gateway,
            cookie,
        );
        line.run(work);
        Ok(Carrier {
            settings: Settings {
                address,
                mtu: MTU,
                dns,
                domains: given.domains,
            },
            networks: given.networks,
            strict: false,
            wires: Wires {
                to_gateway,
                from_gateway,
            },
            line,
        })
    }
}

fn no_ssl() -> AppError {
    AppError::new(ErrorCode::VpnNoSsl, "This gateway has no SSL VPN.")
}

fn cookie(answer: &Answer) -> Option<String> {
    answer
        .headers
        .iter()
        .filter(|(name, _)| name == "set-cookie")
        .filter_map(|(_, value)| value.split(';').next())
        // Signing out empties it.
        .find(|cookie| {
            let value = cookie.trim().strip_prefix("SVPNCOOKIE=");
            value.is_some_and(|value| !value.is_empty())
        })
        .map(|cookie| cookie.trim().to_owned())
}

/// Reads `ret=2,reqid=…,magic=…`, or the page with a form that some settings lead to.
fn read_sign_in(answer: &Answer) -> AppResult<SignedIn> {
    if answer.status == 404 {
        return Err(no_ssl());
    }
    let text = answer.text();
    if text.contains("hostcheck") {
        return Err(AppError::new(
            ErrorCode::VpnClientRequired,
            "This gateway only lets in computers that FortiClient has checked.",
        ));
    }
    if let Some(cookie) = cookie(answer) {
        return Ok(SignedIn::Cookie(cookie));
    }
    let pairs = decode(&text.trim().replace(',', "&"));
    let value = |name: &str| {
        let found = pairs.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.clone())
    };
    if answer.status == 200 && value("ret").as_deref() == Some("2") {
        let sent_back = ["reqid", "polid", "grp", "portal", "peer", "magic"];
        return Ok(SignedIn::Code {
            fields: sent_back
                .iter()
                .filter_map(|name| Some(((*name).to_owned(), value(name)?)))
                .collect(),
            name: "code",
            prompt: value("chal_msg").filter(|text| !text.trim().is_empty()),
        });
    }
    // A question from a RADIUS server comes as a page.
    if matches!(answer.status, 200 | 401) && text.to_lowercase().contains("name=\"magic\"") {
        let input = Regex::new(r#"(?i)<input[^>]*type="?hidden"?[^>]*>"#);
        let attribute = Regex::new(r#"(?i)\b(name|value)="([^"]*)""#);
        let (Ok(input), Ok(attribute)) = (input, attribute) else {
            return Err(AppError::internal());
        };
        let fields = input.find_iter(&text).filter_map(|input| {
            let (mut name, mut value) = (None, String::new());
            for found in attribute.captures_iter(input.as_str()) {
                match found[1].to_ascii_lowercase().as_str() {
                    "name" => name = Some(found[2].to_owned()),
                    _ => value = found[2].to_owned(),
                }
            }
            Some((name?, value))
        });
        return Ok(SignedIn::Code {
            fields: fields
                .filter(|(name, _)| !matches!(name.as_str(), "username" | "realm" | "credential"))
                .collect(),
            name: "credential",
            prompt: None,
        });
    }
    match answer.status {
        200..=299 | 302 | 401 | 403 | 405 => Ok(SignedIn::Refused),
        _ => Err(failed("unknown answer to the sign-in")),
    }
}

/// Picks out the settings that matter here from the gateway's XML.
fn given(xml: &str) -> Given {
    let mut given = Given::default();
    let (Ok(tag), Ok(attribute)) = (
        Regex::new(r"<(/?)([A-Za-z0-9_-]+)([^>]*)>"),
        Regex::new(r#"([A-Za-z0-9_-]+)\s*=\s*['"]([^'"]*)['"]"#),
    ) else {
        return given;
    };
    let mut excluded = false;
    for found in tag.captures_iter(xml) {
        let value = |name: &str| {
            attribute
                .captures_iter(found.get(3).map_or("", |text| text.as_str()))
                .find(|pair| &pair[1] == name)
                .map(|pair| pair[2].to_owned())
        };
        let address = |name: &str| value(name).and_then(|text| text.parse::<Ipv4Addr>().ok());
        match &found[2] {
            "assigned-addr" => given.address = given.address.or(address("ipv4")),
            "split-tunnel-info" => {
                excluded = value("negate").is_some_and(|negate| negate == "1");
            }
            "addr" if !excluded => {
                let net = address("ip").zip(address("mask"));
                given
                    .networks
                    .extend(net.and_then(|(ip, mask)| Net::with_netmask(ip, mask)));
            }
            "dns" => {
                given.dns.extend(address("ip"));
                given.domains.extend(value("domain"));
            }
            "split-dns" => {
                given.dns.extend(address("dnsserver1"));
                given.dns.extend(address("dnsserver2"));
            }
            _ => {}
        }
    }
    given.domains.retain(|domain| !domain.is_empty());
    given.dns.retain(|server| !server.is_unspecified());
    given
}

/// Wraps a PPP packet the way the gateway wants it.
fn frame(protocol: u16, payload: &[u8]) -> Vec<u8> {
    let length = payload.len() as u16 + 4;
    let mut frame = Vec::with_capacity(payload.len() + 10);
    for part in [length + 6, 0x5050, length, 0xff03, protocol] {
        frame.extend(part.to_be_bytes());
    }
    frame.extend(payload);
    frame
}

fn control(protocol: u16, code: u8, id: u8, data: &[u8]) -> Vec<u8> {
    let mut packet = vec![code, id];
    packet.extend((data.len() as u16 + 4).to_be_bytes());
    packet.extend(data);
    frame(protocol, &packet)
}

/// Splits `kind, length, value` options.
fn options(mut data: &[u8]) -> Vec<(u8, &[u8])> {
    let mut options = Vec::new();
    while let [kind, length, ..] = *data {
        let Some(option) = data.get(2..usize::from(length)) else {
            break;
        };
        options.push((kind, option));
        data = &data[usize::from(length)..];
    }
    options
}

struct Ppp<R> {
    read: R,
    buffer: Vec<u8>,
    magic: [u8; 4],
    address: Ipv4Addr,
    dns: [Ipv4Addr; 2],
    /// Options that the gateway doesn't know.
    rejected: Vec<u8>,
    next_id: u8,
    /// Both sides agreed on the addresses.
    open: bool,
}

/// What came of one packet.
enum Came {
    Packet(Vec<u8>),
    Answers(Vec<Vec<u8>>),
    End,
}

impl<R: AsyncReadExt + Unpin> Ppp<R> {
    fn new(read: R, address: Option<Ipv4Addr>) -> Self {
        Self {
            read,
            buffer: Vec::new(),
            magic: random(),
            address: address.unwrap_or(Ipv4Addr::UNSPECIFIED),
            dns: [Ipv4Addr::UNSPECIFIED; 2],
            rejected: Vec::new(),
            next_id: 1,
            open: false,
        }
    }

    fn id(&mut self) -> u8 {
        self.next_id = self.next_id.wrapping_add(1);
        self.next_id
    }

    fn ask_for_address(&mut self) -> Vec<u8> {
        let mut wanted = Vec::new();
        for (kind, address) in [(3, self.address), (129, self.dns[0]), (131, self.dns[1])] {
            if !self.rejected.contains(&kind) {
                wanted.extend([kind, 6]);
                wanted.extend(address.octets());
            }
        }
        let id = self.id();
        control(IPCP, REQUEST, id, &wanted)
    }

    /// Talks until both sides know the address.
    async fn meet(&mut self, write: &mut (impl AsyncWriteExt + Unpin)) -> AppResult<Ipv4Addr> {
        let mtu = (MTU as u16).to_be_bytes();
        let hello = [&[1, 4][..], &mtu, &[5, 6], &self.magic].concat();
        let id = self.id();
        let mut answers = vec![control(LCP, REQUEST, id, &hello)];
        loop {
            for answer in answers.drain(..) {
                write.write_all(&answer).await.map_err(|_| no_answer())?;
            }
            write.flush().await.map_err(|_| no_answer())?;
            if self.open {
                return Ok(self.address);
            }
            match self.next().await? {
                Came::Answers(more) => answers = more,
                Came::Packet(_) => {}
                Came::End => return Err(failed("the gateway ended the PPP session")),
            }
        }
    }

    /// Nothing is lost when the future is dropped.
    async fn next(&mut self) -> AppResult<Came> {
        loop {
            if let Some(head) = self.buffer.first_chunk::<6>() {
                if head[2..4] != [0x50, 0x50] {
                    // The gateway has something to say in HTTP instead.
                    return Err(failed("no tunnel"));
                }
                let end = 6 + usize::from(u16::from_be_bytes([head[4], head[5]]));
                if self.buffer.len() >= end {
                    let packet = self.buffer[6..end].to_vec();
                    self.buffer.drain(..end);
                    return Ok(self.take(&packet));
                }
            }
            let read = self.read.read_buf(&mut self.buffer).await;
            if read.map_err(|_| no_answer())? == 0 {
                return Ok(Came::End);
            }
        }
    }

    fn take(&mut self, packet: &[u8]) -> Came {
        let none = || Came::Answers(Vec::new());
        let packet = packet.strip_prefix(&[0xff, 0x03]).unwrap_or(packet);
        // The short form of a protocol number ends in a one.
        let (protocol, packet) = match packet {
            [short, rest @ ..] if short & 1 == 1 => (u16::from(*short), rest),
            [high, low, rest @ ..] => (u16::from_be_bytes([*high, *low]), rest),
            _ => return none(),
        };
        if protocol == IPV4 {
            return Came::Packet(packet.to_vec());
        }
        let [code, id, high, low, ..] = *packet else {
            return none();
        };
        let length = usize::from(u16::from_be_bytes([high, low]));
        let Some(data) = packet.get(4..length) else {
            return none();
        };
        let mut answers = Vec::new();
        match (protocol, code) {
            (LCP, REQUEST) => {
                // Size, control characters, a magic number and two ways to shorten.
                let unknown: Vec<u8> = options(data)
                    .into_iter()
                    .filter(|(kind, _)| !matches!(kind, 1 | 2 | 5 | 7 | 8))
                    .flat_map(|(kind, value)| [&[kind, value.len() as u8 + 2][..], value].concat())
                    .collect();
                answers.push(if unknown.is_empty() {
                    control(LCP, ACK, id, data)
                } else {
                    control(LCP, REJECT, id, &unknown)
                });
            }
            (LCP, ACK) => answers.push(self.ask_for_address()),
            (LCP, NAK | REJECT) => {
                // Without any options the defaults apply, which suit as well.
                let id = self.id();
                answers.push(control(LCP, REQUEST, id, &[]));
            }
            (LCP, TERMINATE) => return Came::End,
            (LCP, ECHO_REQUEST) => answers.push(control(LCP, ECHO_REPLY, id, &self.magic)),
            (IPCP, REQUEST) => answers.push(control(IPCP, ACK, id, data)),
            (IPCP, ACK) => self.open = true,
            (IPCP, NAK) => {
                for (kind, value) in options(data) {
                    let Ok(value) = <[u8; 4]>::try_from(value) else {
                        continue;
                    };
                    match kind {
                        3 => self.address = value.into(),
                        129 => self.dns[0] = value.into(),
                        131 => self.dns[1] = value.into(),
                        _ => {}
                    }
                }
                answers.push(self.ask_for_address());
            }
            (IPCP, REJECT) => {
                let kinds = options(data).into_iter().map(|(kind, _)| kind);
                self.rejected.extend(kinds.filter(|kind| *kind != 3));
                answers.push(self.ask_for_address());
            }
            (LCP | IPCP, _) => {}
            _ if code == REQUEST => {
                let id = self.id();
                let refused = [&protocol.to_be_bytes()[..], packet].concat();
                answers.push(control(LCP, UNKNOWN_PROTOCOL, id, &refused));
            }
            _ => {}
        }
        Came::Answers(answers)
    }
}

async fn carry(
    mut ppp: Ppp<impl AsyncReadExt + Unpin>,
    mut write: impl AsyncWriteExt + Unpin + Send + 'static,
    line: Arc<Line>,
    mut outgoing: mpsc::Receiver<Vec<u8>>,
    incoming: mpsc::Sender<Vec<u8>>,
    gateway: Arc<Gateway>,
    cookie: String,
) {
    // Both sides may be sending a lot, so writing never keeps this from reading.
    let (answers, mut answered) = mpsc::channel::<Vec<u8>>(16);
    let writing = async move {
        loop {
            let frame = tokio::select! {
                Some(answer) = answered.recv() => answer,
                packet = outgoing.recv() => match packet {
                    Some(packet) => frame(IPV4, &packet),
                    None => return,
                },
            };
            let sent = async {
                write.write_all(&frame).await?;
                while let Ok(packet) = outgoing.try_recv() {
                    write.write_all(&self::frame(IPV4, &packet)).await?;
                }
                write.flush().await
            };
            if sent.await.is_err() {
                return;
            }
        }
    };
    let reading = async {
        let mut echo = tokio::time::interval(ECHO);
        let mut heard = Instant::now();
        loop {
            tokio::select! {
                () = line.close.cancelled() => {
                    let _ = answers.try_send(control(LCP, TERMINATE, 0, &[]));
                    return true;
                }
                came = ppp.next() => {
                    heard = Instant::now();
                    line.hear();
                    match came {
                        Ok(Came::Packet(packet)) => {
                            let _ = incoming.send(packet).await;
                        }
                        Ok(Came::Answers(more)) => {
                            for answer in more {
                                let _ = answers.try_send(answer);
                            }
                        }
                        Ok(Came::End) | Err(_) => {
                            let _ = answers.try_send(control(LCP, TERMINATED, 0, &[]));
                            return false;
                        }
                    }
                }
                _ = echo.tick() => {
                    if heard.elapsed() > SILENCE {
                        return false;
                    }
                    let id = ppp.id();
                    let _ = answers.try_send(control(LCP, ECHO_REQUEST, id, &ppp.magic));
                }
            }
        }
    };
    let asked = tokio::select! {
        () = writing => false,
        asked = reading => asked,
    };
    if asked {
        // Otherwise the sign-in stays valid on the gateway, and counts against the user's limit.
        sign_out(&gateway, &cookie).await;
    }
}

async fn sign_out(gateway: &Gateway, cookie: &str) {
    struct Nobody;
    #[async_trait]
    impl VpnObserver for Nobody {
        fn step(&self, _: VpnStep) {}
        async fn certificate(
            &self,
            _: crate::application::ports::UnknownCertificate,
        ) -> AppResult<crate::domain::rancher::CertificateTrust> {
            Err(AppError::cancelled())
        }
        async fn sign_in(&self, _: bool) -> AppResult<SignIn> {
            Err(AppError::cancelled())
        }
        async fn code(
            &self,
            _: bool,
            _: Option<String>,
        ) -> AppResult<crate::domain::secret::Secret> {
            Err(AppError::cancelled())
        }
        fn browser(&self, _: &str) -> AppResult<()> {
            Err(AppError::cancelled())
        }
    }
    let goodbye = async {
        let mut http = gateway.connect(&Nobody).await.ok()?;
        let headers = [("Cookie", cookie)];
        http.send("GET", "/remote/logout", &headers, None)
            .await
            .ok()?;
        http.head().await.ok()
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), goodbye).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: u16, headers: &[(&str, &str)], body: &str) -> Answer {
        Answer {
            status,
            headers: headers
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            body: body.into(),
        }
    }

    #[test]
    fn answers_to_a_sign_in() {
        let yes = answer(
            200,
            &[("set-cookie", "SVPNCOOKIE=abc; path=/; secure")],
            "ret=1,redir=/remote/index",
        );
        assert!(matches!(
            read_sign_in(&yes).unwrap(),
            SignedIn::Cookie(cookie) if cookie == "SVPNCOOKIE=abc"
        ));
        let ask = "ret=2,reqid=5,polid=1-1-9,grp=g,portal=p,magic=1-777,tokeninfo=,chal_msg=Code";
        let SignedIn::Code {
            fields,
            name,
            prompt,
        } = read_sign_in(&answer(200, &[], ask)).unwrap()
        else {
            panic!("no code asked");
        };
        assert_eq!(
            (fields.len(), name, prompt.as_deref()),
            (5, "code", Some("Code"))
        );
        let page = "<form><input type=\"hidden\" name=\"magic\" value=\"1-2\">\
            <input type=\"hidden\" name=\"reqid\" value=\"7\"><input name=\"credential\"></form>";
        let SignedIn::Code { fields, name, .. } = read_sign_in(&answer(401, &[], page)).unwrap()
        else {
            panic!("no code asked");
        };
        assert_eq!((fields.len(), name), (2, "credential"));
        let no = answer(200, &[("set-cookie", "SVPNCOOKIE=; path=/")], "ret=0");
        assert!(matches!(read_sign_in(&no).unwrap(), SignedIn::Refused));
        let gone = read_sign_in(&answer(404, &[], "")).err().unwrap();
        assert_eq!(gone.code, ErrorCode::VpnNoSsl);
        let checked = answer(200, &[], "ret=1,redir=/remote/hostcheck_install?x");
        let checked = read_sign_in(&checked).err().unwrap();
        assert_eq!(checked.code, ErrorCode::VpnClientRequired);
    }

    #[test]
    fn settings_of_the_gateway() {
        let xml = "<?xml version='1.0'?><sslvpn-tunnel ver='2'><ipv4>\
            <dns ip='10.20.0.5' /><dns domain=\"corp.example\"/>\
            <assigned-addr ipv4='10.212.134.200' />\
            <split-tunnel-info><addr ip='10.20.0.0' mask='255.255.0.0' /></split-tunnel-info>\
            <split-tunnel-info negate='1'><addr ip='10.9.0.0' mask='255.255.0.0' />\
            </split-tunnel-info></ipv4></sslvpn-tunnel>";
        let given = given(xml);
        assert_eq!(given.address, Some(Ipv4Addr::new(10, 212, 134, 200)));
        assert_eq!(given.dns, [Ipv4Addr::new(10, 20, 0, 5)]);
        assert_eq!(given.domains, ["corp.example"]);
        assert_eq!(given.networks, ["10.20.0.0/16".parse().unwrap()]);
    }

    #[tokio::test]
    async fn cut_up_frames_come_whole() {
        let (near, mut far) = tokio::io::duplex(64);
        let mut ppp = Ppp::new(near, None);
        let sent = frame(IPV4, &[0x45, 1, 2, 3]);
        let reading = async {
            let Came::Packet(packet) = ppp.next().await.unwrap() else {
                panic!("no packet");
            };
            assert_eq!(packet, [0x45, 1, 2, 3]);
            assert!(matches!(ppp.next().await.unwrap(), Came::Answers(_)));
            assert!(ppp.next().await.is_err());
        };
        tokio::join!(reading, async {
            for byte in sent {
                far.write_all(&[byte]).await.unwrap();
            }
            far.write_all(&control(LCP, ECHO_REQUEST, 1, &[0; 4]))
                .await
                .unwrap();
            far.write_all(b"HTTP/1.1 403").await.unwrap();
        });
    }
}
