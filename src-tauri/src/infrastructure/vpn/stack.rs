//! A private TCP/IP stack for one VPN. Packets go in and out over channels, never through the
//! operating system, so no adapter, no rights and no routes are needed.

use crate::{
    application::ports::TunnelStream,
    error::{AppError, AppResult, ErrorCode},
};
use smoltcp::{
    iface::{Config, Interface, SocketHandle, SocketSet},
    phy::{self, Device, DeviceCapabilities, Medium},
    socket::{
        dns,
        tcp::{self, CongestionControl, SocketBuffer},
    },
    time::Instant as StackInstant,
    wire::{DnsQueryType, HardwareAddress, IpAddress, IpCidr},
};
use std::{
    collections::VecDeque,
    future::poll_fn,
    io,
    net::{IpAddr, Ipv4Addr},
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    task::{Context, Poll},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::{Notify, mpsc},
};
use tokio_util::sync::{CancellationToken, DropGuard};

/// Enough for about 100 Mbit/s over a connection that takes 20 ms each way.
const BUFFER: usize = 256 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a connection may take to say goodbye.
const CLOSING: Duration = Duration::from_secs(10);
/// Packets taken in before the stack answers them.
const BATCH: usize = 64;

/// The two ends of whatever moves packets to the gateway and back.
pub(super) struct Wires {
    pub to_gateway: mpsc::Sender<Vec<u8>>,
    pub from_gateway: mpsc::Receiver<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Settings {
    pub address: Ipv4Addr,
    pub mtu: usize,
    pub dns: Vec<Ipv4Addr>,
    /// Names without a dot are looked up in these.
    pub domains: Vec<String>,
}

pub(super) struct Stack {
    shared: Arc<Shared>,
    wires: mpsc::Sender<mpsc::Receiver<Vec<u8>>>,
    _stop: DropGuard,
}

struct Shared {
    inner: Mutex<Inner>,
    /// Something changed that the stack should act on.
    wake: Notify,
}

struct Inner {
    interface: Interface,
    device: Packets,
    sockets: SocketSet<'static>,
    names: Option<SocketHandle>,
    domains: Vec<String>,
    /// Streams that were dropped, and when to stop waiting for the other side.
    closing: Vec<(SocketHandle, Instant)>,
    next_port: u16,
    /// Goes up when every connection is thrown away, so old streams don't touch new sockets.
    generation: u64,
    /// The VPN was turned off: nothing opens any more.
    ended: bool,
    started: Instant,
}

/// The stack's only "network card".
struct Packets {
    incoming: VecDeque<Vec<u8>>,
    /// Missing while there is no connection to the gateway.
    outgoing: Option<mpsc::Sender<Vec<u8>>>,
    mtu: usize,
}

struct Incoming(Vec<u8>);
struct Outgoing(mpsc::OwnedPermit<Vec<u8>>);

impl phy::RxToken for Incoming {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, work: F) -> R {
        work(&self.0)
    }
}

impl phy::TxToken for Outgoing {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, length: usize, work: F) -> R {
        let mut packet = vec![0; length];
        let result = work(&mut packet);
        self.0.send(packet);
        result
    }
}

impl Packets {
    fn permit(&self) -> Option<Outgoing> {
        let permit = self.outgoing.clone()?.try_reserve_owned().ok()?;
        Some(Outgoing(permit))
    }
}

impl Device for Packets {
    type RxToken<'a> = Incoming;
    type TxToken<'a> = Outgoing;

    fn receive(&mut self, _: StackInstant) -> Option<(Incoming, Outgoing)> {
        // Every packet may need an answer, so none is taken without room for one.
        if self.incoming.is_empty() {
            return None;
        }
        let permit = self.permit()?;
        Some((Incoming(self.incoming.pop_front()?), permit))
    }

    fn transmit(&mut self, _: StackInstant) -> Option<Outgoing> {
        self.permit()
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut capabilities = DeviceCapabilities::default();
        capabilities.medium = Medium::Ip;
        capabilities.max_transmission_unit = self.mtu;
        capabilities
    }
}

impl Inner {
    fn new(settings: &Settings, outgoing: mpsc::Sender<Vec<u8>>, generation: u64) -> Self {
        let mut device = Packets {
            incoming: VecDeque::new(),
            outgoing: Some(outgoing),
            mtu: settings.mtu,
        };
        let mut config = Config::new(HardwareAddress::Ip);
        // Ports and sequence numbers must not be guessable.
        config.random_seed = uuid::Uuid::new_v4().as_u64_pair().0;
        let mut interface = Interface::new(config, &mut device, StackInstant::ZERO);
        interface.update_ip_addrs(|addresses| {
            let _ = addresses.push(IpCidr::new(settings.address.into(), 32));
        });
        // There is no neighbour to ask, so any address does.
        let _ = interface
            .routes_mut()
            .add_default_ipv4_route(Ipv4Addr::new(192, 0, 2, 1));
        let mut sockets = SocketSet::new(Vec::new());
        let servers: Vec<IpAddress> = settings
            .dns
            .iter()
            .take(3)
            .map(|server| IpAddress::from(*server))
            .collect();
        let names =
            (!servers.is_empty()).then(|| sockets.add(dns::Socket::new(&servers, Vec::new())));
        Self {
            interface,
            device,
            sockets,
            names,
            domains: settings.domains.clone(),
            closing: Vec::new(),
            next_port: 49152 + (config_seed() % 16000) as u16,
            generation,
            ended: false,
            started: Instant::now(),
        }
    }

    fn now(&self) -> StackInstant {
        StackInstant::from_micros(self.started.elapsed().as_micros() as i64)
    }

    /// Does whatever is due, and says how long there is nothing more to do.
    fn run(&mut self) -> Option<Duration> {
        // Without a gateway time stands still, so nothing counts as lost on the way.
        self.device.outgoing.as_ref()?;
        let now = self.now();
        self.interface
            .poll(now, &mut self.device, &mut self.sockets);
        let clock = Instant::now();
        let sockets = &mut self.sockets;
        let before = self.closing.len();
        self.closing.retain(|(handle, deadline)| {
            let socket = sockets.get_mut::<tcp::Socket>(*handle);
            if socket.is_open() && clock < *deadline {
                return true;
            }
            if socket.is_open() {
                socket.abort();
                return true;
            }
            sockets.remove(*handle);
            false
        });
        if before != 0 && self.closing.iter().any(|(_, deadline)| clock >= *deadline) {
            // Lets an aborted socket tell the other side.
            self.interface
                .poll(now, &mut self.device, &mut self.sockets);
        }
        let delay = self.interface.poll_delay(now, &self.sockets);
        let delay = delay.map(|delay| Duration::from_micros(delay.total_micros()));
        let closing = self.closing.iter().map(|(_, deadline)| {
            deadline
                .saturating_duration_since(clock)
                .max(Duration::from_millis(50))
        });
        delay.into_iter().chain(closing).min()
    }

    fn abort_all(&mut self) {
        for (_, socket) in self.sockets.iter_mut() {
            if let smoltcp::socket::Socket::Tcp(socket) = socket {
                // Wakes whoever waits for it.
                socket.abort();
            }
        }
    }

    fn port(&mut self) -> u16 {
        loop {
            self.next_port = match self.next_port {
                u16::MAX => 49152,
                port => port + 1,
            };
            let port = self.next_port;
            let used = self.sockets.iter().any(|(_, socket)| match socket {
                smoltcp::socket::Socket::Tcp(socket) => {
                    socket.local_endpoint().is_some_and(|end| end.port == port)
                }
                _ => false,
            });
            if !used {
                return port;
            }
        }
    }
}

fn config_seed() -> u64 {
    uuid::Uuid::new_v4().as_u64_pair().1
}

impl Drop for Stack {
    fn drop(&mut self) {
        self.end();
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Stack {
    /// Must be called inside a Tokio runtime.
    pub(super) fn new(settings: &Settings, wires: Wires) -> Self {
        let shared = Arc::new(Shared {
            inner: Mutex::new(Inner::new(settings, wires.to_gateway, 0)),
            wake: Notify::new(),
        });
        let stop = CancellationToken::new();
        let (sender, receiver) = mpsc::channel(1);
        tokio::spawn(drive(
            shared.clone(),
            wires.from_gateway,
            receiver,
            stop.clone(),
        ));
        Self {
            shared,
            wires: sender,
            _stop: stop.drop_guard(),
        }
    }

    /// Stops using the old connection to the gateway. Everything inside waits.
    pub(super) fn pause(&self) {
        let mut inner = self.shared.lock();
        inner.device.outgoing = None;
        inner.device.incoming.clear();
    }

    /// Carries on over a new connection to the gateway.
    pub(super) async fn resume(&self, wires: Wires) {
        self.shared.lock().device.outgoing = Some(wires.to_gateway);
        let _ = self.wires.send(wires.from_gateway).await;
    }

    /// Ends every connection, and starts again with other settings.
    pub(super) async fn restart(&self, settings: &Settings, wires: Wires) {
        {
            let mut inner = self.shared.lock();
            let generation = inner.generation + 1;
            inner.abort_all();
            *inner = Inner::new(settings, wires.to_gateway, generation);
        }
        let _ = self.wires.send(wires.from_gateway).await;
    }

    /// Ends every connection for good. Whoever uses one hears of it at once.
    pub(super) fn end(&self) {
        let mut inner = self.shared.lock();
        if inner.ended {
            return;
        }
        inner.ended = true;
        inner.abort_all();
        // Tells the other sides too, when the gateway still listens.
        inner.run();
        inner.generation += 1;
        inner.sockets = SocketSet::new(Vec::new());
        inner.names = None;
        inner.closing.clear();
        inner.device.outgoing = None;
        inner.device.incoming.clear();
    }

    pub(super) async fn open(&self, host: &str, port: u16) -> AppResult<TunnelStream> {
        let address = self.look_up(host).await?;
        let generation;
        let stream = {
            let mut inner = self.shared.lock();
            let inner = &mut *inner;
            generation = inner.generation;
            if inner.ended {
                return Err(dropped());
            }
            let local = inner.port();
            let buffer = || SocketBuffer::new(vec![0; BUFFER]);
            let mut socket = tcp::Socket::new(buffer(), buffer());
            // Without this, a full queue on the way makes uploads stall.
            socket.set_congestion_control(CongestionControl::Cubic);
            socket.set_nagle_enabled(false);
            socket
                .connect(
                    inner.interface.context(),
                    (IpAddress::from(address), port),
                    local,
                )
                .map_err(|_| unreachable())?;
            VpnStream {
                shared: self.shared.clone(),
                handle: inner.sockets.add(socket),
                generation,
            }
        };
        self.shared.wake.notify_one();
        let connected = poll_fn(|context| {
            stream
                .with(|socket| match socket.state() {
                    tcp::State::SynSent | tcp::State::SynReceived => {
                        socket.register_send_waker(context.waker());
                        Poll::Pending
                    }
                    tcp::State::Closed => Poll::Ready(false),
                    _ => Poll::Ready(true),
                })
                .unwrap_or(Poll::Ready(false))
        });
        match tokio::time::timeout(CONNECT_TIMEOUT, connected).await {
            Ok(true) => Ok(Box::new(stream)),
            // Answered with a refusal, unless it was this side that ended everything.
            Ok(false) if self.is_still(generation) => Err(unreachable()),
            Ok(false) => Err(dropped()),
            Err(_) => {
                let _ = stream.with(|socket| socket.abort());
                Err(AppError::new(
                    ErrorCode::SshTimeout,
                    "The server didn't answer through the VPN.",
                ))
            }
        }
    }

    fn is_still(&self, generation: u64) -> bool {
        let inner = self.shared.lock();
        !inner.ended && inner.generation == generation
    }

    /// Asks the VPN's name servers, then this computer's own.
    pub(super) async fn look_up(&self, host: &str) -> AppResult<Ipv4Addr> {
        match host.parse::<IpAddr>() {
            Ok(IpAddr::V4(address)) => return Ok(address),
            Ok(IpAddr::V6(_)) => {
                return Err(AppError::new(
                    ErrorCode::VpnNoRoute,
                    "The VPN only carries IPv4 addresses.",
                ));
            }
            Err(_) => {}
        }
        let mut names = Vec::new();
        if !host.contains('.') {
            let inner = self.shared.lock();
            names.extend(
                inner
                    .domains
                    .iter()
                    .map(|domain| format!("{host}.{domain}")),
            );
        }
        names.push(host.to_owned());
        for name in &names {
            let asked = tokio::time::timeout(LOOKUP_TIMEOUT, self.ask(name)).await;
            if let Ok(Some(address)) = asked {
                return Ok(address);
            }
        }
        let found = tokio::net::lookup_host((host, 0)).await;
        found
            .ok()
            .and_then(|mut found| {
                found.find_map(|address| match address.ip() {
                    IpAddr::V4(address) => Some(address),
                    IpAddr::V6(_) => None,
                })
            })
            .ok_or_else(|| {
                AppError::new(ErrorCode::SshDnsFailed, "The hostname could not be found.")
            })
    }

    async fn ask(&self, name: &str) -> Option<Ipv4Addr> {
        struct Query<'a> {
            shared: &'a Shared,
            socket: SocketHandle,
            generation: u64,
            handle: Option<dns::QueryHandle>,
        }
        impl Drop for Query<'_> {
            fn drop(&mut self) {
                let mut inner = self.shared.lock();
                if let Some(handle) = self.handle.take()
                    && inner.generation == self.generation
                {
                    let socket = inner.sockets.get_mut::<dns::Socket>(self.socket);
                    socket.cancel_query(handle);
                }
            }
        }
        let mut query = {
            let mut inner = self.shared.lock();
            let inner = &mut *inner;
            let socket = inner.names?;
            let handle = inner
                .sockets
                .get_mut::<dns::Socket>(socket)
                .start_query(inner.interface.context(), name, DnsQueryType::A)
                .ok()?;
            Query {
                shared: &self.shared,
                socket,
                generation: inner.generation,
                handle: Some(handle),
            }
        };
        self.shared.wake.notify_one();
        poll_fn(|context| {
            let mut inner = self.shared.lock();
            let Some(handle) = query.handle else {
                return Poll::Ready(None);
            };
            if inner.generation != query.generation {
                query.handle = None;
                return Poll::Ready(None);
            }
            let socket = inner.sockets.get_mut::<dns::Socket>(query.socket);
            match socket.get_query_result(handle) {
                Err(dns::GetQueryResultError::Pending) => {
                    socket.register_query_waker(handle, context.waker());
                    Poll::Pending
                }
                result => {
                    // The slot is free again either way.
                    query.handle = None;
                    Poll::Ready(result.ok().and_then(|found| {
                        found.iter().map(|IpAddress::Ipv4(address)| *address).next()
                    }))
                }
            }
        })
        .await
    }
}

fn dropped() -> AppError {
    AppError::new(ErrorCode::VpnUnreachable, "The VPN dropped.")
}

fn unreachable() -> AppError {
    AppError::new(
        ErrorCode::SshUnreachable,
        "The server refused the connection or can't be reached through the VPN.",
    )
}

async fn drive(
    shared: Arc<Shared>,
    mut incoming: mpsc::Receiver<Vec<u8>>,
    mut next: mpsc::Receiver<mpsc::Receiver<Vec<u8>>>,
    stop: CancellationToken,
) {
    let mut open = true;
    loop {
        let (delay, full) = {
            let mut inner = shared.lock();
            let delay = inner.run();
            let outgoing = inner.device.outgoing.clone();
            (delay, outgoing.filter(|outgoing| outgoing.capacity() == 0))
        };
        // While the way out is full there is no point in trying before there is room.
        let due = async {
            match (full, delay) {
                (Some(outgoing), _) => drop(outgoing.reserve().await),
                (None, Some(delay)) => tokio::time::sleep(delay).await,
                (None, None) => std::future::pending().await,
            }
        };
        tokio::select! {
            () = stop.cancelled() => return,
            packet = incoming.recv(), if open => match packet {
                Some(packet) => {
                    let mut inner = shared.lock();
                    let queue = &mut inner.device.incoming;
                    queue.push_back(packet);
                    while queue.len() < BATCH
                        && let Ok(packet) = incoming.try_recv()
                    {
                        queue.push_back(packet);
                    }
                }
                None => open = false,
            },
            Some(wires) = next.recv() => {
                incoming = wires;
                open = true;
            }
            () = shared.wake.notified() => {}
            () = due => {}
        }
    }
}

/// One connection inside the VPN.
struct VpnStream {
    shared: Arc<Shared>,
    handle: SocketHandle,
    generation: u64,
}

impl VpnStream {
    /// `None` once the VPN started again without this connection.
    fn with<R>(&self, work: impl FnOnce(&mut tcp::Socket<'static>) -> R) -> Option<R> {
        let mut inner = self.shared.lock();
        (inner.generation == self.generation)
            .then(|| work(inner.sockets.get_mut::<tcp::Socket>(self.handle)))
    }
}

fn reset() -> io::Error {
    io::ErrorKind::ConnectionReset.into()
}

impl AsyncRead for VpnStream {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let result = self.with(|socket| {
            if socket.can_recv() {
                let read = socket.recv_slice(buffer.initialize_unfilled());
                buffer.advance(read.map_err(|_| reset())?);
                return Ok(true);
            }
            if socket.may_recv() {
                socket.register_recv_waker(context.waker());
                return Ok(false);
            }
            match socket.recv_slice(&mut []) {
                Err(tcp::RecvError::Finished) => Ok(true),
                _ => Err(reset()),
            }
        });
        match result.unwrap_or_else(|| Err(reset())) {
            Ok(true) => {
                // The other side may be waiting to hear that there is room again.
                self.shared.wake.notify_one();
                Poll::Ready(Ok(()))
            }
            Ok(false) => Poll::Pending,
            Err(error) => Poll::Ready(Err(error)),
        }
    }
}

impl AsyncWrite for VpnStream {
    fn poll_write(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = self.with(|socket| {
            if !socket.may_send() {
                return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
            }
            if !socket.can_send() {
                socket.register_send_waker(context.waker());
                return Poll::Pending;
            }
            Poll::Ready(socket.send_slice(data).map_err(|_| reset()))
        });
        let result = result.unwrap_or_else(|| Poll::Ready(Err(reset())));
        if result.is_ready() {
            self.shared.wake.notify_one();
        }
        result
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        let _ = self.with(tcp::Socket::close);
        self.shared.wake.notify_one();
        Poll::Ready(Ok(()))
    }
}

impl Drop for VpnStream {
    fn drop(&mut self) {
        {
            let mut inner = self.shared.lock();
            if inner.generation != self.generation {
                return;
            }
            inner.sockets.get_mut::<tcp::Socket>(self.handle).close();
            let deadline = Instant::now() + CLOSING;
            inner.closing.push((self.handle, deadline));
        }
        self.shared.wake.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    fn settings(address: [u8; 4]) -> Settings {
        Settings {
            address: address.into(),
            mtu: 1400,
            dns: Vec::new(),
            domains: Vec::new(),
        }
    }

    /// A stack, and a machine behind it that accepts one connection on port 22.
    fn lab() -> (Stack, Stack) {
        let (to_far, from_near) = mpsc::channel(64);
        let (to_near, from_far) = mpsc::channel(64);
        let near = Stack::new(
            &settings([10, 0, 0, 1]),
            Wires {
                to_gateway: to_far,
                from_gateway: from_far,
            },
        );
        let far = Stack::new(
            &settings([10, 0, 0, 2]),
            Wires {
                to_gateway: to_near,
                from_gateway: from_near,
            },
        );
        let buffer = || SocketBuffer::new(vec![0; 4096]);
        let mut socket = tcp::Socket::new(buffer(), buffer());
        socket.listen(22).unwrap();
        far.shared.lock().sockets.add(socket);
        (near, far)
    }

    #[tokio::test]
    async fn turning_it_off_ends_what_is_open() {
        let soon = Duration::from_secs(2);
        for dropped in [false, true] {
            let (near, _far) = lab();
            let mut stream = near.open("10.0.0.2", 22).await.unwrap();
            stream.write_all(b"hello").await.unwrap();
            let waiting = tokio::spawn(async move { stream.read_u8().await });
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(!waiting.is_finished());
            if dropped {
                drop(near);
            } else {
                near.end();
                assert!(near.open("10.0.0.2", 22).await.is_err());
            }
            let heard = tokio::time::timeout(soon, waiting).await.unwrap().unwrap();
            assert_eq!(heard.unwrap_err().kind(), io::ErrorKind::ConnectionReset);
        }
    }

    #[tokio::test]
    async fn turning_it_off_ends_what_is_being_opened() {
        let (near, _far) = lab();
        let (opened, ()) = tokio::join!(near.open("10.0.0.9", 22), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            near.end();
        });
        assert!(opened.is_err());
    }
}
