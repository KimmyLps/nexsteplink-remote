//! An OpenVPN client: what gateways from 2.4 on speak, with the older ciphers they still allow.

mod data;
mod push;
mod talk;
mod tls;
mod wrap;

use super::{
    ANSWER, Carrier, Dialer, Line, QUEUE, Settings, Wires,
    crypto::{Digest, random},
    failed,
    gateway::accept,
    lock, look_up, no_answer, udp_socket,
};
use crate::{
    application::ports::{SignIn, VpnObserver},
    domain::{
        rancher::CertificateTrust,
        secret::Secret,
        vpn::{
            VpnAuth, VpnStep,
            openvpn::{Challenge, Compression, OvpnProfile, Remote},
        },
    },
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use data::{Cipher, DATA_V1, DATA_V2, DataKey};
use push::Pushed;
use rustls::ClientConfig;
use std::{
    collections::VecDeque,
    io,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use talk::{Heard, SessionId, Talk};
use tls::Doubt;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket, tcp},
    sync::mpsc,
};
use wrap::{HEAD, Wrap};

const MAX_PACKET: usize = 65536;
/// Keeps packets whole on the way, with room for what protects them.
const MTU: usize = 1400;
/// A gateway gives up on a handshake after a minute.
const PATIENCE: Duration = Duration::from_secs(25);
const SIGN_IN: Duration = Duration::from_secs(30);
const PUSH_AGAIN: Duration = Duration::from_secs(3);
/// How long packets under the previous key are still taken.
const OVERLAP: Duration = Duration::from_secs(60);
/// The gateway may need a moment before it takes packets under a new key.
const SETTLE: Duration = Duration::from_secs(3);

/// When the gateway pings but doesn't say how long a silence may last.
const DEAD: Duration = Duration::from_secs(120);

const PING: [u8; 16] = [
    0x2a, 0x18, 0x7b, 0xf3, 0x64, 0x1e, 0xb4, 0xcb, 0x07, 0xed, 0x2d, 0x0a, 0x98, 0x1f, 0xc7, 0x48,
];
const GOODBYE: [u8; 17] = [
    0x28, 0x7f, 0x34, 0x6b, 0xd4, 0xef, 0x7a, 0x81, 0x2d, 0x56, 0xb8, 0xd3, 0xaf, 0xc5, 0x45, 0x9c,
    6,
];

pub(super) struct Openvpn {
    profile: OvpnProfile,
    config: Arc<ClientConfig>,
    doubt: Arc<Doubt>,
    digest: Digest,
    /// Stands in for the password once the gateway gave one out.
    token: Arc<Mutex<Option<SignIn>>>,
}

/// Why one attempt ended without a connection.
enum Stop {
    Error(AppError),
    /// The gateway didn't take the name, password or code. With its own words, if any.
    Refused(Option<String>),
    /// It asks a question that only a new connection can answer.
    Question(Question),
    /// The user took so long that the gateway has given up by now, or had to be asked about it.
    Again,
}

struct Question {
    state: String,
    username: String,
    text: String,
}

impl From<AppError> for Stop {
    fn from(error: AppError) -> Self {
        Self::Error(error)
    }
}

impl Question {
    /// `CRV1:flags:state:username:text`.
    fn read(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix("CRV1:")?.splitn(4, ':').skip(1);
        let state = parts.next()?.to_owned();
        let username = STANDARD.decode(parts.next()?).ok()?;
        Some(Self {
            state,
            username: String::from_utf8(username).ok()?,
            text: parts.next()?.to_owned(),
        })
    }
}

impl Openvpn {
    pub(super) fn new(
        file: &Secret,
        auth: VpnAuth,
        trust: Option<CertificateTrust>,
    ) -> AppResult<Self> {
        let mut profile = OvpnProfile::read(file.expose())
            .map_err(|_| AppError::validation("The file of this VPN can't be read."))?;
        if auth == VpnAuth::Code && profile.asks_password && profile.static_challenge.is_none() {
            profile.static_challenge = Some(Challenge {
                text: String::new(),
                joined: true,
            });
        }
        let digest = match profile.digest.as_str() {
            "SHA1" | "RSA-SHA1" => Digest::Sha1,
            "SHA256" | "RSA-SHA256" => Digest::Sha256,
            "SHA384" | "RSA-SHA384" => Digest::Sha384,
            "SHA512" | "RSA-SHA512" => Digest::Sha512,
            _ => return Err(unsupported()),
        };
        // Finds keys that can't be used before anything is sent.
        Wrap::new(profile.control.as_ref(), digest)?;
        let doubt = Arc::new(Doubt {
            accepted: Mutex::new(trust),
            shown: Mutex::default(),
        });
        Ok(Self {
            config: tls::config(&profile, doubt.clone())?,
            doubt,
            digest,
            profile,
            token: Arc::default(),
        })
    }

    /// Asks for what the gateway wants to know, in the form it wants it in.
    async fn sign_in(
        &self,
        observer: &dyn VpnObserver,
        refused: bool,
    ) -> AppResult<Option<SignIn>> {
        if !self.profile.asks_password {
            return Ok(None);
        }
        let Some(challenge) = &self.profile.static_challenge else {
            return observer.sign_in(refused).await.map(Some);
        };
        let prompt = (!challenge.text.is_empty()).then(|| challenge.text.clone());
        // Nothing says which of the two was wrong. Most often it is the code.
        let sign_in = observer.sign_in(false).await?;
        let code = observer.code(refused, prompt).await?;
        let encode = |secret: &Secret| STANDARD.encode(secret.expose());
        let password = if challenge.joined {
            format!("{}{}", sign_in.password.expose(), code.expose())
        } else {
            format!("SCRV1:{}:{}", encode(&sign_in.password), encode(&code))
        };
        Ok(Some(SignIn {
            username: sign_in.username,
            password: Secret::new(password),
        }))
    }

    async fn connect(&self, remote: &Remote, config: &Arc<ClientConfig>) -> AppResult<Engine> {
        let mut last = no_answer();
        for address in look_up(&remote.host, remote.port)
            .await?
            .into_iter()
            .take(3)
        {
            let opened = async {
                let transport = Transport::open(address, remote.tcp).await?;
                let mut engine = Engine::new(self, transport, config.clone())?;
                engine.meet().await?;
                Ok(engine)
            };
            match opened.await {
                Ok(engine) => return Ok(engine),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    async fn attempt(
        &self,
        observer: &dyn VpnObserver,
        sign_in: &mut Option<Option<SignIn>>,
        refused: bool,
    ) -> Result<Carrier, Stop> {
        observer.step(VpnStep::FindGateway);
        let mut remotes: Vec<_> = self.profile.remotes.iter().collect();
        if self.profile.random_remote {
            let turn = usize::from(random::<1>()[0]) % remotes.len();
            remotes.rotate_left(turn);
        }
        let mut found = Err(no_answer());
        for remote in remotes {
            found = self
                .connect(remote, &self.config)
                .await
                .map(|engine| (engine, &remote.host));
            if found.is_ok() {
                break;
            }
        }
        let (mut engine, host) = found?;
        observer.step(VpnStep::Verify);
        if let Err(error) = engine.verify().await {
            let shown = lock(&self.doubt.shown).take();
            let shown = shown.ok_or(error)?;
            let changed = lock(&self.doubt.accepted).is_some();
            let trust = accept(observer, host, shown, changed).await?;
            *lock(&self.doubt.accepted) = Some(trust);
            return Err(Stop::Again);
        }

        observer.step(VpnStep::SignIn);
        if sign_in.is_none() {
            let started = Instant::now();
            *sign_in = Some(self.sign_in(observer, refused).await?);
            if started.elapsed() > PATIENCE {
                return Err(Stop::Again);
            }
        }
        engine.sign_in = sign_in.clone().flatten();
        let pushed = engine.settle(observer).await?;
        observer.step(VpnStep::GetAddress);
        engine.keep_token(&pushed);

        let address = pushed
            .address
            .ok_or_else(|| failed("no IPv4 address pushed"))?;
        let (to_gateway, outgoing) = mpsc::channel(QUEUE);
        let (incoming, from_gateway) = mpsc::channel(QUEUE);
        let line = Line::new();
        let mut networks = self.profile.routes.clone();
        networks.extend(pushed.networks);
        let mut dns = pushed.dns;
        dns.extend(&self.profile.dns);
        line.run(engine.run(line.clone(), outgoing, incoming));
        Ok(Carrier {
            settings: Settings {
                address,
                mtu: pushed.mtu.unwrap_or(MTU).clamp(576, MTU),
                dns,
                domains: pushed.domains,
            },
            networks,
            strict: false,
            wires: Wires {
                to_gateway,
                from_gateway,
            },
            line,
        })
    }
}

#[async_trait]
impl Dialer for Openvpn {
    async fn dial(&self, observer: &dyn VpnObserver) -> AppResult<Carrier> {
        let token = lock(&self.token).take();
        let mut by_token = token.is_some();
        let mut sign_in = token.map(Some);
        let mut refused = false;
        loop {
            match self.attempt(observer, &mut sign_in, refused).await {
                Ok(carrier) => return Ok(carrier),
                Err(Stop::Error(error)) => {
                    if by_token && error.retryable {
                        *lock(&self.token) = sign_in.flatten();
                    }
                    return Err(error);
                }
                Err(Stop::Again) => {}
                Err(Stop::Refused(_)) if by_token => {
                    by_token = false;
                    sign_in = None;
                }
                Err(Stop::Refused(words)) if !self.profile.asks_password => {
                    let words = words.unwrap_or_else(|| "The gateway refused this user.".into());
                    return Err(AppError::new(ErrorCode::VpnRefused, words));
                }
                Err(Stop::Refused(_)) => {
                    refused = true;
                    sign_in = None;
                }
                Err(Stop::Question(question)) => {
                    let code = observer.code(false, Some(question.text)).await?;
                    let answer = format!("CRV1::{}::{}", question.state, code.expose());
                    sign_in = Some(Some(SignIn {
                        username: question.username,
                        password: Secret::new(answer),
                    }));
                }
            }
        }
    }
}

fn unsupported() -> AppError {
    AppError::new(
        ErrorCode::VpnProposal,
        "The gateway uses a cipher that the app doesn't support.",
    )
}

enum Transport {
    Udp(UdpSocket),
    Tcp {
        read: tcp::OwnedReadHalf,
        write: tcp::OwnedWriteHalf,
        /// What came of a packet whose end isn't here yet.
        partial: Vec<u8>,
    },
}

impl Transport {
    async fn open(address: SocketAddr, tcp: bool) -> AppResult<Self> {
        if tcp {
            let connecting = tokio::time::timeout(ANSWER, TcpStream::connect(address));
            let stream = connecting.await.map_err(|_| no_answer())?;
            let stream = stream.map_err(|_| no_answer())?;
            let _ = stream.set_nodelay(true);
            let (read, write) = stream.into_split();
            return Ok(Self::Tcp {
                read,
                write,
                partial: Vec::new(),
            });
        }
        let socket = udp_socket(address).await?;
        socket.connect(address).await.map_err(|_| no_answer())?;
        Ok(Self::Udp(socket))
    }

    async fn send(&mut self, packet: &[u8]) -> io::Result<()> {
        match self {
            Self::Udp(socket) => match socket.send(packet).await {
                // An earlier packet wasn't taken. Silence will tell if that goes on.
                Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => Ok(()),
                result => result.map(drop),
            },
            Self::Tcp { write, .. } => {
                let mut framed = (packet.len() as u16).to_be_bytes().to_vec();
                framed.extend(packet);
                write.write_all(&framed).await
            }
        }
    }

    /// Nothing is lost when the future is dropped.
    async fn receive(&mut self, buffer: &mut [u8]) -> io::Result<Vec<u8>> {
        match self {
            Self::Udp(socket) => loop {
                match socket.recv(buffer).await {
                    Ok(length) => return Ok(buffer[..length].to_vec()),
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::ConnectionRefused | io::ErrorKind::ConnectionReset
                        ) =>
                    {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    Err(error) => return Err(error),
                }
            },
            Self::Tcp { read, partial, .. } => loop {
                if let Some((length, rest)) = partial.split_first_chunk::<2>() {
                    let length = usize::from(u16::from_be_bytes(*length));
                    if let Some(packet) = rest.get(..length) {
                        let packet = packet.to_vec();
                        partial.drain(..2 + length);
                        return Ok(packet);
                    }
                }
                let length = read.read(buffer).await?;
                if length == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                partial.extend(&buffer[..length]);
            },
        }
    }

    fn is_udp(&self) -> bool {
        matches!(self, Self::Udp(_))
    }
}

enum Event {
    Heard(Heard),
    Data(Vec<u8>),
}

/// How data is protected, once the gateway has said so.
#[derive(Clone, Copy)]
struct Protection {
    cipher: Cipher,
    from_tls: bool,
    peer: Option<u32>,
    compression: Option<Compression>,
}

struct Engine {
    transport: Transport,
    buffer: Vec<u8>,
    wrap: Wrap,
    sent_control: u32,
    time: u32,
    local: SessionId,
    remote: Option<SessionId>,
    config: Arc<ClientConfig>,
    /// The newest is last. Older ones stay a while to answer what was lost on the way.
    talks: Vec<(Talk, Instant)>,
    keys: Vec<DataKey>,
    /// Packets have come in under the newest key.
    newest_works: bool,
    events: VecDeque<Event>,
    digest: Digest,
    sign_in: Option<SignIn>,
    token: Arc<Mutex<Option<SignIn>>>,
    protection: Option<Protection>,
    /// What the file allows, for choosing a cipher and telling the gateway.
    ciphers: Vec<String>,
    fallback: Option<String>,
    compression: Option<Compression>,
    renegotiate: Duration,
    ping: Option<Duration>,
    ping_restart: Option<Duration>,
    heard: Instant,
    spoke: Instant,
}

impl Engine {
    fn new(vpn: &Openvpn, transport: Transport, config: Arc<ClientConfig>) -> AppResult<Self> {
        let wrap = Wrap::new(vpn.profile.control.as_ref(), vpn.digest)?;
        let reset = match wrap.sealed() {
            Some(_) => talk::RESET_CLIENT_V3,
            None => talk::RESET_CLIENT,
        };
        Ok(Self {
            transport,
            buffer: vec![0; MAX_PACKET],
            sent_control: wrap.first_number(),
            wrap,
            time: (crate::domain::now_ms() / 1000) as u32,
            local: random(),
            remote: None,
            talks: vec![(Talk::new(0, reset, &config)?, Instant::now())],
            config,
            keys: Vec::new(),
            newest_works: false,
            events: VecDeque::new(),
            digest: vpn.digest,
            sign_in: None,
            token: vpn.token.clone(),
            protection: None,
            ciphers: vpn
                .profile
                .ciphers
                .iter()
                // Files made for older versions name theirs only here.
                .chain(&vpn.profile.cipher)
                .filter(|name| Cipher::named(name).is_some())
                .cloned()
                .collect(),
            fallback: vpn.profile.cipher.clone(),
            compression: vpn.profile.compression,
            renegotiate: Duration::from_secs(vpn.profile.renegotiate_seconds),
            ping: None,
            ping_restart: None,
            heard: Instant::now(),
            spoke: Instant::now(),
        })
    }

    /// Sends whatever the handshakes want to send now.
    async fn flush(&mut self) -> io::Result<()> {
        for index in 0..self.talks.len() {
            let talk = &mut self.talks[index].0;
            let key = talk.id;
            for (kind, body) in talk.due(self.remote.as_ref()) {
                self.sent_control += 1;
                let head = talk::head(kind, key, &self.local);
                let mut packet = self.wrap.seal(&head, self.sent_control, self.time, &body);
                if matches!(kind, talk::RESET_CLIENT_V3 | talk::CONTROL_WITH_KEY) {
                    packet.extend(self.wrap.sealed().unwrap_or_default());
                }
                self.transport.send(&packet).await?;
                self.spoke = Instant::now();
            }
        }
        Ok(())
    }

    /// Takes in one packet. Anything that isn't from the gateway is left alone.
    fn take(&mut self, packet: &[u8]) -> AppResult<()> {
        let Some(&first) = packet.first() else {
            return Ok(());
        };
        let (kind, id) = (first >> 3, first & 7);
        if matches!(kind, DATA_V1 | DATA_V2) {
            let newest = self.keys.len().wrapping_sub(1);
            let found = self
                .keys
                .iter_mut()
                .enumerate()
                .rev()
                .find(|(_, key)| key.id == id)
                .and_then(|(index, key)| Some((index, key.open(packet)?)));
            if let Some((index, payload)) = found {
                self.newest_works |= index == newest;
                self.heard = Instant::now();
                let compression = self.protection.and_then(|used| used.compression);
                if let Some(payload) = data::unmark(compression, payload) {
                    self.events.push_back(Event::Data(payload));
                }
            }
            return Ok(());
        }
        let Some(body) = self.wrap.open(packet) else {
            return Ok(());
        };
        let Ok(session) = SessionId::try_from(&packet[1..HEAD]) else {
            return Ok(());
        };
        if kind == talk::RESET_SERVER && self.remote.is_none() {
            self.remote = Some(session);
            self.heard = Instant::now();
            let talk = &mut self.talks[0].0;
            let resend = wants_key_again(&body);
            talk.hear(kind, &body)?;
            talk.begin()?;
            if resend {
                talk.repeat_key();
            }
            return Ok(());
        }
        if self.remote != Some(session) {
            return Ok(());
        }
        self.heard = Instant::now();
        let known = self.talks.iter().any(|(talk, _)| talk.id == id);
        if kind == talk::SOFT_RESET && !known && self.protection.is_some() {
            self.renew(id)?;
        }
        let Some((talk, _)) = self.talks.iter_mut().rev().find(|(talk, _)| talk.id == id) else {
            return Ok(());
        };
        let heard = talk.hear(kind, &body)?;
        self.events.extend(heard.into_iter().map(Event::Heard));
        Ok(())
    }

    /// Begins a new handshake next to the running one, for new keys.
    fn renew(&mut self, id: u8) -> AppResult<()> {
        let mut talk = Talk::new(id, talk::SOFT_RESET, &self.config)?;
        talk.begin()?;
        self.talks.push((talk, Instant::now()));
        Ok(())
    }

    fn newest(&mut self) -> &mut Talk {
        let last = self.talks.len() - 1;
        &mut self.talks[last].0
    }

    async fn next(&mut self, deadline: Instant) -> AppResult<Event> {
        loop {
            if let Some(event) = self.events.pop_front() {
                // What answers it goes out with the next packet.
                return Ok(event);
            }
            self.flush().await.map_err(|_| no_answer())?;
            let due = self.talks.iter().filter_map(|(talk, _)| talk.next_due());
            let until = due.min().map_or(deadline, |due| due.min(deadline));
            tokio::select! {
                packet = self.transport.receive(&mut self.buffer) => {
                    let packet = packet.map_err(|_| no_answer())?;
                    self.take(&packet)?;
                }
                () = tokio::time::sleep_until(until.into()) => {
                    if Instant::now() >= deadline {
                        return Err(no_answer());
                    }
                }
            }
        }
    }

    /// Waits for the first answer.
    async fn meet(&mut self) -> AppResult<()> {
        let deadline = Instant::now() + ANSWER;
        while self.remote.is_none() {
            self.flush().await.map_err(|_| no_answer())?;
            let again = tokio::time::Instant::now() + Duration::from_secs(1);
            tokio::select! {
                packet = self.transport.receive(&mut self.buffer) => {
                    let packet = packet.map_err(|_| no_answer())?;
                    self.take(&packet)?;
                }
                () = tokio::time::sleep_until(again.min(deadline.into())) => {}
            }
            if Instant::now() >= deadline {
                return Err(no_answer());
            }
        }
        Ok(())
    }

    async fn verify(&mut self) -> AppResult<()> {
        let deadline = Instant::now() + SIGN_IN;
        loop {
            if let Event::Heard(Heard::Verified) = self.next(deadline).await? {
                // The last answer of the handshake shouldn't wait for the user.
                return self.flush().await.map_err(|_| no_answer());
            }
        }
    }

    fn say_keys(&mut self) -> AppResult<()> {
        let proto = if self.transport.is_udp() {
            "UDPv4"
        } else {
            "TCPv4_CLIENT"
        };
        let cipher = self.fallback.as_deref().unwrap_or("AES-256-GCM");
        let settings = format!(
            "V4,dev-type tun,link-mtu 1549,tun-mtu 1500,proto {proto},cipher {cipher},\
             auth {},keysize 256,key-method 2,tls-client",
            format!("{:?}", self.digest).to_uppercase()
        );
        let about = format!(
            "IV_VER=2.6.0\nIV_PLAT={}\nIV_TCPNL=1\nIV_NCP=2\nIV_PROTO=30\nIV_CIPHERS={}\n\
             IV_LZO_STUB=1\nIV_COMP_STUB=1\nIV_COMP_STUBv2=1\nIV_GUI_VER=Nex_Remote_{}\n\
             IV_SSO=openurl,webauth,crtext\n",
            match std::env::consts::OS {
                "windows" => "win",
                "macos" => "mac",
                other => other,
            },
            self.ciphers.join(":"),
            env!("CARGO_PKG_VERSION"),
        );
        let sign_in = self.sign_in.clone();
        self.newest().say_keys(&settings, sign_in.as_ref(), &about)
    }

    /// Signs in, and waits until the gateway has sent the settings.
    async fn settle(&mut self, observer: &dyn VpnObserver) -> Result<Pushed, Stop> {
        self.say_keys()?;
        let mut deadline = Instant::now() + SIGN_IN;
        let mut pushed = Pushed::default();
        let mut keys = false;
        let mut ask_at: Option<Instant> = None;
        loop {
            let until = ask_at.map_or(deadline, |ask| ask.min(deadline));
            let event = match self.next(until).await {
                Ok(event) => event,
                // Only time ran out, and not all of it.
                Err(error)
                    if error.code == ErrorCode::VpnUnreachable
                        && Instant::now() < deadline
                        && ask_at.is_some_and(|at| at <= Instant::now()) =>
                {
                    self.newest().say(b"PUSH_REQUEST\0")?;
                    ask_at = Some(Instant::now() + PUSH_AGAIN);
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            let message = match event {
                Event::Heard(Heard::Keys) => {
                    keys = true;
                    // Newer gateways send the settings without being asked.
                    ask_at = Some(Instant::now() + Duration::from_millis(300));
                    continue;
                }
                Event::Heard(Heard::Message(message)) => message,
                _ => continue,
            };
            let (name, rest) = message.split_once(',').unwrap_or((&message, ""));
            match name {
                "PUSH_REPLY" => {
                    pushed.read(&message);
                    if !pushed.more && keys {
                        self.protect(&pushed)?;
                        return Ok(pushed);
                    }
                }
                "AUTH_FAILED" => {
                    if let Some(question) = Question::read(rest) {
                        return Err(Stop::Question(question));
                    }
                    let words = rest.trim();
                    return Err(Stop::Refused((!words.is_empty()).then(|| words.to_owned())));
                }
                "AUTH_PENDING" => {
                    let seconds = rest
                        .split(',')
                        .find_map(|part| part.strip_prefix("timeout "))
                        .and_then(|seconds| seconds.trim().parse().ok());
                    let wait = Duration::from_secs(seconds.unwrap_or(120).min(900));
                    deadline = Instant::now() + wait;
                }
                "INFO_PRE" | "INFO" => {
                    deadline = deadline.max(Instant::now() + Duration::from_secs(300));
                    self.answer(observer, rest).await?;
                }
                "HALT" | "RESTART" => return Err(no_answer().into()),
                _ => {}
            }
        }
    }

    async fn answer(&mut self, observer: &dyn VpnObserver, request: &str) -> AppResult<()> {
        let url = if let Some(url) = request.strip_prefix("OPEN_URL:") {
            Some(url)
        } else {
            // Flags for how to show the page come first.
            let rest = request.strip_prefix("WEB_AUTH:");
            rest.and_then(|rest| Some(rest.split_once(':')?.1))
        };
        if let Some(url) = url {
            return observer.browser(url);
        }
        if let Some((_, text)) = request
            .strip_prefix("CR_TEXT:")
            .and_then(|rest| rest.split_once(':'))
        {
            let code = observer.code(false, Some(text.to_owned())).await?;
            let answer = format!("CR_RESPONSE,{}\0", STANDARD.encode(code.expose()));
            self.newest().say(answer.as_bytes())?;
        }
        Ok(())
    }

    /// The gateway gives out a new one each time the keys change, and then refuses the old one.
    fn keep_token(&mut self, pushed: &Pushed) {
        let Some(token) = &pushed.token else {
            return;
        };
        let given = pushed.token_user.as_ref().and_then(|user| {
            let user = STANDARD.decode(user).ok()?;
            String::from_utf8(user).ok()
        });
        let used = self.sign_in.as_ref().map(|used| used.username.clone());
        let token = SignIn {
            username: given.or(used).unwrap_or_default(),
            password: Secret::new(token.clone()),
        };
        self.sign_in = Some(token.clone());
        *lock(&self.token) = Some(token);
    }

    fn protect(&mut self, pushed: &Pushed) -> AppResult<()> {
        let theirs = self
            .newest()
            .settings
            .split(',')
            .find_map(|part| part.strip_prefix("cipher "))
            .map(str::to_owned);
        let allowed = |name: &String| {
            self.ciphers
                .iter()
                .any(|own| own.eq_ignore_ascii_case(name))
                || self
                    .fallback
                    .as_ref()
                    .is_some_and(|own| own.eq_ignore_ascii_case(name))
        };
        let cipher = pushed
            .cipher
            .clone()
            .or(theirs.filter(allowed))
            .or_else(|| self.fallback.clone())
            .filter(allowed)
            .and_then(|name| Cipher::named(&name))
            .ok_or_else(unsupported)?;
        self.protection = Some(Protection {
            cipher,
            from_tls: pushed.tls_keys,
            peer: pushed.peer,
            compression: pushed.compression.unwrap_or(self.compression),
        });
        self.ping = pushed.ping;
        self.ping_restart = pushed.ping_restart.or(pushed.ping.map(|_| DEAD));
        self.new_key()
    }

    fn new_key(&mut self) -> AppResult<()> {
        let (Some(used), Some(remote)) = (self.protection, self.remote) else {
            return Err(AppError::internal());
        };
        let local = self.local;
        let digest = self.digest;
        let talk = self.newest();
        let material = talk.material(used.from_tls, &local, &remote)?;
        let key = DataKey::new(talk.id, used.cipher, digest, &material);
        self.keys.push(key.ok_or_else(AppError::internal)?);
        self.newest_works = self.keys.len() == 1;
        Ok(())
    }

    async fn send_data(&mut self, payload: &[u8]) -> io::Result<()> {
        let Some(used) = self.protection else {
            return Ok(());
        };
        let count = self.keys.len();
        let ready = self.newest_works
            || self
                .keys
                .last()
                .is_some_and(|key| key.made.elapsed() > SETTLE);
        let index = if ready {
            count - 1
        } else {
            count.saturating_sub(2)
        };
        let marked = data::mark(used.compression, payload.to_vec());
        let sealed = self
            .keys
            .get_mut(index)
            .and_then(|key| key.seal(used.peer, &marked));
        let Some(sealed) = sealed else {
            return Err(io::ErrorKind::InvalidData.into());
        };
        self.spoke = Instant::now();
        self.transport.send(&sealed).await
    }

    async fn run(
        mut self,
        line: Arc<Line>,
        mut outgoing: mpsc::Receiver<Vec<u8>>,
        incoming: mpsc::Sender<Vec<u8>>,
    ) {
        let result = self.carry(&line, &mut outgoing, &incoming).await;
        if let Err(why) = result {
            tracing::info!(why, "OpenVPN connection ended");
        } else if self.transport.is_udp() {
            let _ = self.send_data(&GOODBYE).await;
        }
    }

    /// Ends with `Ok` only when asked to.
    async fn carry(
        &mut self,
        line: &Line,
        outgoing: &mut mpsc::Receiver<Vec<u8>>,
        incoming: &mpsc::Sender<Vec<u8>>,
    ) -> Result<(), &'static str> {
        let (ping, restart) = (self.ping, self.ping_restart);
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            while let Some(event) = self.events.pop_front() {
                match event {
                    Event::Data(packet) if packet == PING => {}
                    Event::Data(packet) => {
                        if packet.first().is_some_and(|first| first >> 4 == 4) {
                            let _ = incoming.send(packet).await;
                        }
                    }
                    Event::Heard(Heard::Verified) => {
                        self.say_keys().map_err(|_| "new keys couldn't be sent")?;
                    }
                    Event::Heard(Heard::Keys) => {
                        self.new_key().map_err(|_| "new keys couldn't be made")?;
                    }
                    Event::Heard(Heard::Message(message)) => {
                        let name = message.split(',').next().unwrap_or_default();
                        if matches!(name, "AUTH_FAILED" | "RESTART" | "HALT") {
                            return Err("the gateway ended it");
                        }
                        if name == "PUSH_REPLY" {
                            let mut pushed = Pushed::default();
                            pushed.read(&message);
                            self.keep_token(&pushed);
                        }
                    }
                }
            }
            self.flush().await.map_err(|_| "sending failed")?;
            tokio::select! {
                () = line.close.cancelled() => return Ok(()),
                packet = outgoing.recv() => match packet {
                    Some(packet) => {
                        self.send_data(&packet).await.map_err(|_| "sending failed")?;
                    }
                    None => return Ok(()),
                },
                packet = self.transport.receive(&mut self.buffer) => {
                    let packet = packet.map_err(|_| "receiving failed")?;
                    self.take(&packet).map_err(|_| "renewing the keys failed")?;
                    if self.heard.elapsed() < Duration::from_millis(50) {
                        line.hear();
                    }
                }
                _ = tick.tick() => {
                    if ping.is_some_and(|ping| self.spoke.elapsed() >= ping) {
                        self.send_data(&PING).await.map_err(|_| "sending failed")?;
                    }
                    if restart.is_some_and(|restart| self.heard.elapsed() >= restart) {
                        return Err("the gateway went silent");
                    }
                    self.keep_keys_fresh()?;
                }
            }
        }
    }

    fn keep_keys_fresh(&mut self) -> Result<(), &'static str> {
        let count = self.keys.len();
        if count > 1 && self.keys[count - 1].made.elapsed() > OVERLAP {
            self.keys.drain(..count - 1);
        }
        let Some(key) = self.keys.last() else {
            return Ok(());
        };
        let (id, made, tired) = (key.id, key.made, key.is_tired());
        let Some((talk, started)) = self.talks.last() else {
            return Ok(());
        };
        if talk.id == id {
            if self.talks.len() > 1 && made.elapsed() > OVERLAP {
                let count = self.talks.len();
                self.talks.drain(..count - 1);
            }
            let old = !self.renegotiate.is_zero() && made.elapsed() > self.renegotiate;
            if old || tired {
                let next = if id == 7 { 1 } else { id + 1 };
                self.renew(next).map_err(|_| "renewing the keys failed")?;
            }
        } else if started.elapsed() > OVERLAP {
            return Err("renewing the keys took too long");
        }
        Ok(())
    }
}

/// Whether the gateway's first answer asks for the client's sealed key again. The flag sits
/// behind the numbers that every control packet begins with.
fn wants_key_again(body: &[u8]) -> bool {
    let acks = body.first().map_or(0, |count| usize::from(*count));
    let skip = 1 + acks * 4 + if acks == 0 { 0 } else { 8 } + 4;
    let mut rest = body.get(skip..).unwrap_or_default();
    while let Some((head, more)) = rest.split_first_chunk::<4>() {
        let kind = u16::from_be_bytes([head[0], head[1]]);
        let length = usize::from(u16::from_be_bytes([head[2], head[3]]));
        let Some((value, more)) = more.split_at_checked(length) else {
            return false;
        };
        if kind == 1 && value.last().is_some_and(|flags| flags & 1 != 0) {
            return true;
        }
        rest = more;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_from_the_gateway() {
        let question =
            Question::read("CRV1:R,E:Om01u7Fh4LrGBS7uh0SWmzwabUiGiW6l:Y3Ix:Your PIN: please");
        let question = question.unwrap();
        assert_eq!(question.username, "cr1");
        assert_eq!(question.text, "Your PIN: please");
        assert!(Question::read("wrong password").is_none());
    }

    #[test]
    fn the_flag_for_sending_the_key_again() {
        let plain = [0, 0, 0, 0, 0];
        assert!(!wants_key_again(&plain));
        assert!(wants_key_again(&[&plain[..], &[0, 1, 0, 2, 0, 1]].concat()));
        assert!(!wants_key_again(
            &[&plain[..], &[0, 1, 0, 2, 0, 0]].concat()
        ));
        assert!(!wants_key_again(&[&plain[..], &[0, 1, 0, 9, 0]].concat()));
    }
}
