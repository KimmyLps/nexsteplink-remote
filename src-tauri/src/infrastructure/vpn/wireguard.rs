//! WireGuard, with boringtun for the protocol itself.

use super::{
    ANSWER, Carrier, Dialer, Line, QUEUE, Settings, Wires, look_up, no_answer, udp_socket,
};
use crate::{
    application::ports::VpnObserver,
    domain::{
        secret::Secret,
        vpn::{VpnStep, wireguard::WgProfile},
    },
    error::{AppError, AppResult},
};
use async_trait::async_trait;
use boringtun::{
    noise::{Tunn, TunnResult},
    x25519::{PublicKey, StaticSecret},
};
use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{net::UdpSocket, sync::mpsc};

/// What fits in every network on the way, as WireGuard itself assumes.
const MTU: u16 = 1420;
const MAX_PACKET: usize = 65536;
const TICK: Duration = Duration::from_secs(1);
/// A peer answers data within ten seconds, if only to say that it is there.
const SILENCE: Duration = Duration::from_secs(20);

pub(super) struct Wireguard {
    profile: WgProfile,
}

struct Peer {
    tunnel: Tunn,
    endpoint: Option<SocketAddr>,
    allowed: Vec<crate::domain::vpn::Net>,
    /// Since when data has gone out without anything coming back.
    unanswered: Option<Instant>,
}

impl Wireguard {
    pub(super) fn new(file: &Secret) -> AppResult<Self> {
        let profile = WgProfile::read(file.expose())
            .map_err(|_| AppError::validation("The file of this VPN can't be read."))?;
        Ok(Self { profile })
    }
}

#[async_trait]
impl Dialer for Wireguard {
    async fn dial(&self, observer: &dyn VpnObserver) -> AppResult<Carrier> {
        observer.step(VpnStep::FindGateway);
        let mut peers = Vec::new();
        for (index, peer) in self.profile.peers.iter().enumerate() {
            let endpoint = match &peer.endpoint {
                Some((host, port)) => look_up(host, *port).await?.first().copied(),
                None => None,
            };
            peers.push(Peer {
                tunnel: Tunn::new(
                    StaticSecret::from(*self.profile.private_key),
                    PublicKey::from(peer.public_key),
                    peer.shared_key.as_deref().copied(),
                    peer.keepalive,
                    index as u32,
                    None,
                ),
                endpoint,
                allowed: peer.allowed.clone(),
                unanswered: None,
            });
        }
        let towards = peers.iter().find_map(|peer| peer.endpoint);
        let socket = udp_socket(towards.ok_or_else(no_answer)?).await?;

        observer.step(VpnStep::Verify);
        let (to_gateway, outgoing) = mpsc::channel(QUEUE);
        let (incoming, from_gateway) = mpsc::channel(QUEUE);
        let line = Line::new();
        let mut engine = Engine {
            socket,
            peers,
            incoming,
            line: line.clone(),
            packet: vec![0; MAX_PACKET],
        };
        engine.shake_hands().await?;
        line.run(engine.run(outgoing));
        let networks = self
            .profile
            .peers
            .iter()
            .flat_map(|peer| peer.allowed.iter().copied())
            .collect();
        observer.step(VpnStep::GetAddress);
        Ok(Carrier {
            settings: Settings {
                address: self.profile.address,
                mtu: self.profile.mtu.unwrap_or(MTU).into(),
                dns: self.profile.dns.clone(),
                domains: self.profile.domains.clone(),
            },
            networks,
            strict: true,
            wires: Wires {
                to_gateway,
                from_gateway,
            },
            line,
        })
    }
}

struct Engine {
    socket: UdpSocket,
    peers: Vec<Peer>,
    incoming: mpsc::Sender<Vec<u8>>,
    line: Arc<Line>,
    packet: Vec<u8>,
}

impl Engine {
    /// WireGuard never says why it stays silent, so a wrong key and a blocked port look the same.
    async fn shake_hands(&mut self) -> AppResult<()> {
        let mut out = vec![0; MAX_PACKET];
        for peer in &mut self.peers {
            if let (Some(endpoint), TunnResult::WriteToNetwork(packet)) = (
                peer.endpoint,
                peer.tunnel.format_handshake_initiation(&mut out, false),
            ) {
                self.socket
                    .send_to(packet, endpoint)
                    .await
                    .map_err(|_| no_answer())?;
            }
        }
        let deadline = tokio::time::Instant::now() + ANSWER + TICK;
        let mut tick = tokio::time::interval(TICK);
        let mut datagram = vec![0; MAX_PACKET];
        loop {
            tokio::select! {
                () = tokio::time::sleep_until(deadline) => return Err(no_answer()),
                _ = tick.tick() => {
                    self.tick().await;
                }
                received = self.socket.recv_from(&mut datagram) => {
                    if let Ok((length, from)) = received {
                        self.receive(&datagram[..length], from).await;
                    }
                }
            }
            let met = |peer: &Peer| peer.tunnel.time_since_last_handshake().is_some();
            if self.peers.iter().any(met) {
                return Ok(());
            }
        }
    }

    async fn run(mut self, mut outgoing: mpsc::Receiver<Vec<u8>>) {
        let close = self.line.close.clone();
        let mut tick = tokio::time::interval(TICK);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut datagram = vec![0; MAX_PACKET];
        loop {
            tokio::select! {
                () = close.cancelled() => return,
                _ = tick.tick() => if !self.tick().await { return },
                packet = outgoing.recv() => match packet {
                    Some(packet) => self.send(&packet).await,
                    None => return,
                },
                // Windows reports here that an earlier packet wasn't delivered.
                received = self.socket.recv_from(&mut datagram) => {
                    if let Ok((length, from)) = received {
                        self.receive(&datagram[..length], from).await;
                    }
                }
            }
        }
    }

    /// Returns whether the gateway still seems to be there.
    async fn tick(&mut self) -> bool {
        let mut there = true;
        for peer in &mut self.peers {
            if peer
                .unanswered
                .is_some_and(|since| since.elapsed() > SILENCE)
            {
                there = false;
            }
            loop {
                match peer.tunnel.update_timers(&mut self.packet) {
                    TunnResult::WriteToNetwork(packet) => {
                        if let Some(endpoint) = peer.endpoint {
                            let _ = self.socket.send_to(packet, endpoint).await;
                        }
                    }
                    TunnResult::Err(error) => {
                        tracing::debug!(?error, "WireGuard timer");
                        break;
                    }
                    _ => break,
                }
            }
        }
        there
    }

    async fn send(&mut self, packet: &[u8]) {
        let Some(target) = destination(packet) else {
            return;
        };
        // The most exact network wins, as in WireGuard.
        let exact = |peer: &Peer| {
            let nets = peer.allowed.iter().filter(|net| net.contains(target));
            nets.map(crate::domain::vpn::Net::prefix).max()
        };
        let best = (0..self.peers.len())
            .filter_map(|index| Some((exact(&self.peers[index])?, index)))
            .max_by_key(|(prefix, _)| *prefix);
        let Some((_, index)) = best else {
            return;
        };
        let peer = &mut self.peers[index];
        peer.unanswered.get_or_insert_with(Instant::now);
        if let TunnResult::WriteToNetwork(sealed) =
            peer.tunnel.encapsulate(packet, &mut self.packet)
            && let Some(endpoint) = peer.endpoint
        {
            let _ = self.socket.send_to(sealed, endpoint).await;
        }
    }

    async fn receive(&mut self, datagram: &[u8], from: SocketAddr) {
        // Who it is from shows in what opens it. Most often that is the peer at the address.
        let mut order: Vec<usize> = (0..self.peers.len()).collect();
        order.sort_by_key(|index| self.peers[*index].endpoint != Some(from));
        for index in order {
            let peer = &mut self.peers[index];
            let mut input = datagram;
            let mut opened = false;
            loop {
                match peer
                    .tunnel
                    .decapsulate(Some(from.ip()), input, &mut self.packet)
                {
                    TunnResult::WriteToNetwork(answer) => {
                        opened = true;
                        let _ = self.socket.send_to(answer, from).await;
                        // More may be waiting for the handshake that just finished.
                        input = &[];
                    }
                    TunnResult::WriteToTunnelV4(packet, source) => {
                        opened = true;
                        if peer.allowed.iter().any(|net| net.contains(source)) {
                            let _ = self.incoming.send(packet.to_vec()).await;
                        }
                        break;
                    }
                    TunnResult::WriteToTunnelV6(..) | TunnResult::Done => {
                        opened = true;
                        break;
                    }
                    TunnResult::Err(_) => break,
                }
            }
            if opened {
                peer.unanswered = None;
                self.line.hear();
                return;
            }
        }
    }
}

fn destination(packet: &[u8]) -> Option<Ipv4Addr> {
    match Tunn::dst_address(packet)? {
        IpAddr::V4(address) => Some(address),
        IpAddr::V6(_) => None,
    }
}
