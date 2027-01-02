//! IPsec for dial-in users: IKE in both versions, then ESP inside UDP.

mod eap;
mod esp;
mod group;
mod proof;
mod sso;
mod v1;
mod v2;
mod wire;

use super::{
    Carrier, Dialer, Line, QUEUE, Settings, Wires, failed,
    gateway::{Gateway, accept},
    joined, lock, look_up, no_answer,
};
use crate::{
    application::ports::{SignIn, VpnObserver, VpnRequest},
    domain::{
        rancher::CertificateTrust,
        secret::Secret,
        vpn::{DH_GROUPS, IkeMode, IkeSettings, IkeVersion, Net, VpnAuth, VpnStep},
    },
    error::{AppError, AppResult, ErrorCode},
    infrastructure::certificate::check,
};
use async_trait::async_trait;
use esp::Esp;
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU16, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{net::UdpSocket, sync::mpsc};

/// What fits everywhere with the biggest wrapping.
const MTU: usize = 1360;
const MAX_DATAGRAM: usize = 65536;
const TICK: Duration = Duration::from_secs(1);
/// How long to wait for the gateway before something else is tried.
const TRY: Duration = Duration::from_secs(5);
/// After this long without a word, the gateway is asked whether it is there.
const QUIET: Duration = Duration::from_secs(10);
/// Routers on the way forget a connection that sends nothing.
const KEEP: Duration = Duration::from_secs(20);

const PORT: u16 = 500;
const NAT_PORT: u16 = 4500;
/// What an ID payload calls an IPv4 address, in both versions.
const ID_ADDRESS: u8 = 1;

fn no_proposal() -> AppError {
    AppError::new(
        ErrorCode::VpnProposal,
        "The gateway and the app have no IPsec settings in common.",
    )
}

fn wrong_key() -> AppError {
    AppError::new(
        ErrorCode::VpnSharedKey,
        "The pre-shared key or the peer ID isn't the gateway's.",
    )
}

fn refused() -> AppError {
    AppError::new(
        ErrorCode::VpnRefused,
        "The gateway turned the connection away.",
    )
}

/// What the gateway hands out.
#[derive(Debug, Clone, PartialEq)]
struct Given {
    address: Ipv4Addr,
    dns: Vec<Ipv4Addr>,
    domains: Vec<String>,
    /// Empty when everything may go through.
    networks: Vec<Net>,
}

/// Looks after the connection once it is up. All of it happens without waiting.
trait Control: Send {
    /// Deals with an IKE message and returns what to send back.
    fn handle(&mut self, message: &[u8], esp: &mut Esp) -> Vec<Vec<u8>>;
    /// Called every second. `quiet` when nothing came from the gateway for a while.
    fn tick(&mut self, esp: &mut Esp, quiet: bool) -> Vec<Vec<u8>>;
    fn is_over(&self) -> bool;
    fn goodbye(&mut self, esp: &Esp) -> Vec<Vec<u8>>;
}

/// A message that is sent again until it is answered.
struct Resend {
    message: Vec<u8>,
    at: Instant,
    tries: u32,
}

impl Resend {
    fn new(message: Vec<u8>) -> Self {
        Self {
            message,
            at: Instant::now(),
            tries: 0,
        }
    }

    /// The message when it is time to send it again, or an error when that was often enough.
    fn due(&mut self) -> Result<Option<Vec<u8>>, ()> {
        if self.at.elapsed() < Duration::from_secs(2 << self.tries.min(2)) {
            return Ok(None);
        }
        if self.tries == 4 {
            return Err(());
        }
        self.tries += 1;
        self.at = Instant::now();
        Ok(Some(self.message.clone()))
    }
}

struct Udp {
    socket: UdpSocket,
    to: SocketAddr,
    own: Ipv4Addr,
    /// IKE and ESP share a port, and IKE messages have four zeros in front.
    shared: bool,
    buffer: Vec<u8>,
}

enum Arrived {
    Ike(Vec<u8>),
    Esp(Vec<u8>),
    Nothing,
}

impl Udp {
    async fn new(to: SocketAddr) -> AppResult<Self> {
        let socket = super::udp_socket(to).await?;
        // A socket of its own for asking, as the real one has to hear from two ports.
        let probe = super::udp_socket(to).await?;
        let _ = probe.connect(to).await;
        let own = match probe.local_addr().map(|own| own.ip()) {
            Ok(IpAddr::V4(own)) => own,
            _ => Ipv4Addr::LOCALHOST,
        };
        Ok(Self {
            socket,
            shared: to.port() == NAT_PORT,
            to,
            own,
            buffer: vec![0; MAX_DATAGRAM],
        })
    }

    fn own_address(&self) -> Ipv4Addr {
        self.own
    }

    /// The gateway's address and port, as they go into a hash.
    fn place(&self) -> Vec<u8> {
        let mut place = match self.to.ip() {
            IpAddr::V4(ip) => ip.octets().to_vec(),
            IpAddr::V6(ip) => ip.octets().to_vec(),
        };
        place.extend(self.to.port().to_be_bytes());
        place
    }

    /// Goes on where ESP can be sent as well. A gateway with a port of its own stays on it.
    fn float(&mut self) {
        if self.to.port() == PORT {
            self.to.set_port(NAT_PORT);
        }
        self.shared = true;
    }

    async fn send(&self, message: &[u8]) -> AppResult<()> {
        let sent = if self.shared {
            let marked = [&[0; 4], message].concat();
            self.socket.send_to(&marked, self.to).await
        } else {
            self.socket.send_to(message, self.to).await
        };
        sent.map(|_| ()).map_err(|_| no_answer())
    }

    async fn receive(&mut self) -> Arrived {
        // Windows reports here that an earlier packet wasn't delivered.
        let Ok((length, from)) = self.socket.recv_from(&mut self.buffer).await else {
            return Arrived::Nothing;
        };
        let datagram = &self.buffer[..length];
        if from.ip() != self.to.ip() {
            return Arrived::Nothing;
        }
        match datagram.strip_prefix(&[0; 4]) {
            Some(message) => Arrived::Ike(message.to_vec()),
            None if !self.shared || from.port() == PORT => Arrived::Ike(datagram.to_vec()),
            None if length > 8 => Arrived::Esp(datagram.to_vec()),
            None => Arrived::Nothing,
        }
    }

    async fn message(&mut self) -> Vec<u8> {
        loop {
            if let Arrived::Ike(message) = self.receive().await {
                return message;
            }
        }
    }

    /// Sends a message until `accept` finds an answer in what comes back.
    async fn ask<T>(
        &mut self,
        message: &[u8],
        patience: Duration,
        mut accept: impl FnMut(&[u8]) -> Option<AppResult<T>>,
    ) -> AppResult<T> {
        let deadline = tokio::time::Instant::now() + patience;
        let mut wait = Duration::from_secs(1);
        loop {
            self.send(message).await?;
            let again = (tokio::time::Instant::now() + wait).min(deadline);
            while let Ok(answer) = tokio::time::timeout_at(again, self.message()).await {
                if let Some(answer) = accept(&answer) {
                    return answer;
                }
            }
            if again == deadline {
                return Err(no_answer());
            }
            wait *= 2;
        }
    }
}

pub(super) struct Ipsec {
    host: String,
    port: u16,
    settings: IkeSettings,
    auth: VpnAuth,
    joins_code: bool,
    key: Secret,
    trust: Mutex<Option<CertificateTrust>>,
    /// Where the organisation's own page begins.
    sso: Option<Gateway>,
    /// The group that the gateway took the last time, or zero.
    group: AtomicU16,
}

impl Ipsec {
    pub(super) fn new(request: VpnRequest) -> AppResult<Self> {
        let content = &request.vpn.content;
        Ok(Self {
            host: content.host().to_owned(),
            port: content.port,
            sso: content.ike.as_ref().and_then(|ike| {
                let port = ike.sso_port?;
                Some(Gateway::new(
                    content.host(),
                    port,
                    request.vpn.trust.clone(),
                ))
            }),
            settings: content.ike.clone().unwrap_or_default(),
            auth: content.auth,
            joins_code: content.joins_code,
            trust: Mutex::new(request.vpn.trust.clone()),
            key: request.key.unwrap_or_else(|| Secret::new(String::new())),
            group: AtomicU16::new(0),
        })
    }

    async fn sign_in(&self, observer: &dyn VpnObserver, refused: bool) -> AppResult<SignIn> {
        if self.joins_code {
            joined(observer, refused, None).await
        } else {
            observer.sign_in(refused).await
        }
    }

    async fn version_1(&self, to: SocketAddr, observer: &dyn VpnObserver) -> AppResult<Up> {
        let mut wrong = false;
        loop {
            // Asked first, as gateways don't wait long once they have been greeted.
            let sign_in = self.sign_in(observer, wrong).await?;
            let known = match self.group.load(Ordering::Relaxed) {
                0 => None,
                group => Some(group),
            };
            let groups = match (self.settings.group.or(known), self.settings.mode) {
                (Some(group), _) => vec![group],
                // Main mode offers all of them at once.
                (None, IkeMode::Main) => vec![14],
                // The ones that FortiGate has by default come first.
                (None, IkeMode::Aggressive) => {
                    let others = DH_GROUPS
                        .into_iter()
                        .filter(|group| ![14, 5].contains(group));
                    [14, 5].into_iter().chain(others).collect()
                }
            };
            let last = groups.len() - 1;
            for (index, group) in groups.into_iter().enumerate() {
                observer.note(format!("IKEv1 {:?} mode, DH {group}", self.settings.mode));
                let mut udp = Udp::new(to).await?;
                let asked = v1::Asked {
                    settings: &self.settings,
                    key: self.key.expose().as_bytes(),
                    sign_in: &sign_in,
                    group,
                    takes_codes: self.auth == VpnAuth::Code && !self.joins_code,
                };
                match v1::connect(&mut udp, observer, &asked).await {
                    Ok(v1::Outcome::Connected(control, esp, given)) => {
                        self.group.store(group, Ordering::Relaxed);
                        return Ok(Up {
                            udp,
                            control,
                            esp,
                            given,
                        });
                    }
                    Ok(v1::Outcome::Refused) => {
                        self.group.store(group, Ordering::Relaxed);
                        break;
                    }
                    Err(error)
                        if index < last
                            && matches!(
                                error.code,
                                ErrorCode::VpnProposal | ErrorCode::VpnUnreachable
                            ) => {}
                    Err(error) => return Err(error),
                }
            }
            wrong = true;
        }
    }
}

impl Ipsec {
    async fn version_2(&self, to: SocketAddr, observer: &dyn VpnObserver) -> AppResult<Up> {
        let mut wrong = false;
        loop {
            let sign_in = match &self.sso {
                Some(gateway) => sso::sign_in(gateway, observer).await?,
                None => self.sign_in(observer, wrong).await?,
            };
            let judge = Judge {
                ipsec: self,
                observer,
                has_asked: AtomicBool::new(false),
            };
            let outcome = loop {
                let mut udp = Udp::new(to).await?;
                let known = self.group.load(Ordering::Relaxed);
                let asked = v2::Asked {
                    settings: &self.settings,
                    key: self.key.expose().as_bytes(),
                    sign_in: &sign_in,
                    group: self
                        .settings
                        .group
                        .unwrap_or(if known == 0 { 14 } else { known }),
                    takes_codes: self.auth != VpnAuth::Password && !self.joins_code,
                };
                match v2::connect(&mut udp, observer, &asked, &judge).await {
                    Ok(v2::Outcome::Connected {
                        control,
                        esp,
                        given,
                        group,
                    }) => {
                        self.group.store(group, Ordering::Relaxed);
                        break Some(Up {
                            udp,
                            control,
                            esp,
                            given,
                        });
                    }
                    Ok(v2::Outcome::Refused) => break None,
                    // The gateway gave up while the user was looking at its certificate.
                    Err(error)
                        if error.code == ErrorCode::VpnUnreachable
                            && judge.has_asked.swap(false, Ordering::Relaxed) => {}
                    Err(error) => return Err(error),
                }
            };
            if let Some(up) = outcome {
                return Ok(up);
            }
            if self.sso.is_some() {
                return Err(refused());
            }
            wrong = true;
        }
    }
}

struct Judge<'a> {
    ipsec: &'a Ipsec,
    observer: &'a dyn VpnObserver,
    has_asked: AtomicBool,
}

#[async_trait]
impl v2::Judge for Judge<'_> {
    async fn judge(&self, shown: v2::Shown<'_>) -> AppResult<()> {
        let Some(own) = shown.certificates.first() else {
            return Err(failed("the gateway didn't show its certificate"));
        };
        // Anyone can show a certificate. Only its owner can sign with it.
        if !proof::is_signed(own, shown.method, shown.proof, shown.signed) {
            return Err(AppError::new(
                ErrorCode::VpnCertificate,
                "The gateway isn't the owner of the certificate it shows.",
            ));
        }
        let host = &self.ipsec.host;
        let known = lock(&self.ipsec.trust).clone();
        let changed = known.is_some();
        let Err(presented) = check(known, &shown.certificates, host) else {
            return Ok(());
        };
        let presented = presented.ok_or_else(|| failed("an unreadable certificate"))?;
        self.has_asked.store(true, Ordering::Relaxed);
        let trust = accept(self.observer, host, presented, changed).await?;
        *lock(&self.ipsec.trust) = Some(trust);
        Ok(())
    }
}

/// A connection that is ready for packets.
struct Up {
    udp: Udp,
    control: Box<dyn Control>,
    esp: Esp,
    given: Given,
}

#[async_trait]
impl Dialer for Ipsec {
    async fn dial(&self, observer: &dyn VpnObserver) -> AppResult<Carrier> {
        observer.step(VpnStep::FindGateway);
        let addresses = look_up(&self.host, self.port).await?;
        let to = *addresses.first().ok_or_else(no_answer)?;
        observer.step(VpnStep::Verify);
        let up = match self.settings.version {
            IkeVersion::V1 => self.version_1(to, observer).await?,
            IkeVersion::V2 => self.version_2(to, observer).await?,
        };
        let (to_gateway, outgoing) = mpsc::channel(QUEUE);
        let (incoming, from_gateway) = mpsc::channel(QUEUE);
        let line = Line::new();
        let given = up.given.clone();
        line.run(carry(up, line.clone(), outgoing, incoming));
        Ok(Carrier {
            settings: Settings {
                address: given.address,
                mtu: MTU,
                dns: given.dns,
                domains: given.domains,
            },
            strict: !given.networks.is_empty(),
            networks: given.networks,
            wires: Wires {
                to_gateway,
                from_gateway,
            },
            line,
        })
    }
}

async fn carry(
    up: Up,
    line: Arc<Line>,
    mut outgoing: mpsc::Receiver<Vec<u8>>,
    incoming: mpsc::Sender<Vec<u8>>,
) {
    let Up {
        mut udp,
        mut control,
        mut esp,
        ..
    } = up;
    let mut tick = tokio::time::interval(TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut sent = Instant::now();
    loop {
        let messages = tokio::select! {
            () = line.close.cancelled() => {
                for message in control.goodbye(&esp) {
                    let _ = udp.send(&message).await;
                }
                return;
            }
            _ = tick.tick() => {
                if sent.elapsed() > KEEP {
                    sent = Instant::now();
                    let _ = udp.socket.send_to(&[0xff], udp.to).await;
                }
                control.tick(&mut esp, line.silence() > QUIET)
            }
            packet = outgoing.recv() => {
                let Some(packet) = packet else { return };
                if let Some(sealed) = esp.seal(&packet) {
                    sent = Instant::now();
                    let _ = udp.socket.send_to(&sealed, udp.to).await;
                }
                continue;
            }
            arrived = udp.receive() => match arrived {
                Arrived::Esp(sealed) => {
                    if let Some(packet) = esp.open(&sealed) {
                        line.hear();
                        let _ = incoming.send(packet).await;
                    }
                    continue;
                }
                Arrived::Ike(message) => {
                    line.hear();
                    control.handle(&message, &mut esp)
                }
                Arrived::Nothing => continue,
            },
        };
        for message in messages {
            let _ = udp.send(&message).await;
        }
        if control.is_over() {
            return;
        }
    }
}
