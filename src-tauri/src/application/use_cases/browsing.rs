//! Websites behind a VPN, in a window of the user's own browser that goes through it. Their usual
//! windows don't.

use super::{
    connections::lock,
    destinations::{arrival, listen},
    tunnels::{SOCKS_OK, SOCKS_REFUSED, socks_answer, socks_target},
    vpns::{Asking, VpnService},
};
use crate::{
    application::{lifecycle::Lifecycle, ports::*},
    domain::{
        destination::{BrowserKind, BrowserWindow, DestinationKind, belongs_inside, page_place},
        ids::{DestinationId, RancherId, VpnId},
        tunnel::TunnelTarget,
    },
    error::{AppError, AppResult, ErrorCode},
    events::{EventBody, EventBus},
};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};

const MAX_STREAMS: usize = 512;
const COPY_BYTES: usize = 64 * 1024;
const PROXY_TIMEOUT: Duration = Duration::from_secs(10);
const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
/// A name server that says nothing must not hold up pages that have nothing to do with the VPN.
const LOOKUP_TIME: Duration = Duration::from_secs(3);
/// Away from what systems hand out by themselves and from the ports of destinations.
const FIRST_PROXY_PORT: u16 = 28_100;

struct Proxy {
    port: u16,
    /// Browsers started from here that are still open.
    browsers: usize,
    /// A browser left from the last time the app was open is only known by these.
    streams: usize,
    /// Any of them has come here since the app started.
    was_used: bool,
    is_silent: bool,
}

impl Proxy {
    fn is_open(&self) -> bool {
        self.browsers > 0 || self.streams > 0
    }

    fn view(&self, vpn_id: VpnId) -> BrowserWindow {
        BrowserWindow {
            vpn_id,
            is_open: self.is_open(),
            is_silent: self.is_silent,
        }
    }
}

pub struct BrowsingService {
    destinations: Arc<dyn DestinationRepository>,
    ranchers: Arc<dyn RancherRepository>,
    vpns: Arc<VpnService>,
    windows: Arc<dyn BrowserWindows>,
    usual: Arc<dyn WebBrowser>,
    programs: Arc<dyn LocalPrograms>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    proxies: Mutex<HashMap<VpnId, Proxy>>,
    opening: tokio::sync::Mutex<()>,
}

impl BrowsingService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        destinations: Arc<dyn DestinationRepository>,
        ranchers: Arc<dyn RancherRepository>,
        vpns: Arc<VpnService>,
        windows: Arc<dyn BrowserWindows>,
        usual: Arc<dyn WebBrowser>,
        programs: Arc<dyn LocalPrograms>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
    ) -> Arc<Self> {
        Arc::new(Self {
            destinations,
            ranchers,
            vpns,
            windows,
            usual,
            programs,
            events,
            lifecycle,
            proxies: Mutex::default(),
            opening: tokio::sync::Mutex::default(),
        })
    }

    pub fn windows(&self) -> Vec<BrowserWindow> {
        lock(&self.proxies)
            .iter()
            .map(|(id, proxy)| proxy.view(*id))
            .collect()
    }

    /// The browsers on this computer that can open such a window.
    pub async fn installed(&self) -> Vec<BrowserKind> {
        let windows = self.windows.clone();
        let found = tokio::task::spawn_blocking(move || windows.installed()).await;
        found.unwrap_or_default()
    }

    /// Lets go of the sign-ins that were kept for VPNs that are gone.
    pub async fn tidy(&self) {
        if let Ok(vpns) = self.vpns.list().await {
            let ids = vpns.iter().map(|vpn| vpn.id.to_string()).collect();
            self.windows.keep_only(ids).await;
        }
    }

    pub async fn open_destination(
        self: &Arc<Self>,
        id: DestinationId,
        browser: Option<BrowserKind>,
    ) -> AppResult<()> {
        let all = self.destinations.list().await?;
        let found = all.into_iter().find(|one| one.id == id);
        let content = found
            .ok_or_else(|| AppError::not_found("destination"))?
            .content;
        let url = content.url.ok_or_else(AppError::internal)?;
        self.open(content.vpn_id, url, browser).await
    }

    /// One that is reached directly opens where the user's other pages do.
    pub async fn open_rancher(
        self: &Arc<Self>,
        id: RancherId,
        browser: Option<BrowserKind>,
    ) -> AppResult<()> {
        let rancher = self.ranchers.get(id).await?;
        let url = format!("https://{}/", rancher.address.as_str());
        match rancher.vpn_id {
            Some(vpn) => self.open(vpn, url, browser).await,
            None => self.usual.open(&url),
        }
    }

    async fn open(
        self: &Arc<Self>,
        vpn: VpnId,
        url: String,
        browser: Option<BrowserKind>,
    ) -> AppResult<()> {
        page_place(&url)?;
        self.vpns.ensure(vpn, Asking::User).await?;
        let _opening = self.opening.lock().await;
        let request = WindowRequest {
            browser,
            profile: vpn.to_string(),
            proxy_port: self.proxy(vpn).await?,
            url,
        };
        let closed = self.windows.open(&request)?;
        self.update(vpn, |proxy| {
            proxy.browsers += 1;
            // Pages that are open already may need no new connection.
            proxy.was_used = proxy.streams > 0;
            proxy.is_silent = false;
        });
        let service = self.clone();
        let stop = self.lifecycle.child_token();
        self.lifecycle.spawn(async move {
            tokio::select! {
                () = stop.cancelled() => {}
                () = closed => service.update(vpn, |proxy| proxy.browsers -= 1),
            }
        });
        // A browser may have been told by its organisation, or decided by itself, to use another
        // proxy. Its pages then don't open, and only this can tell why.
        let (service, patience) = (self.clone(), self.windows.patience());
        let stop = self.lifecycle.child_token();
        self.lifecycle.spawn(async move {
            tokio::select! {
                () = stop.cancelled() => {}
                () = tokio::time::sleep(patience) => {
                    service.update(vpn, |proxy| proxy.is_silent = !proxy.was_used);
                }
            }
        });
        Ok(())
    }

    fn update(&self, vpn: VpnId, change: impl FnOnce(&mut Proxy)) {
        let view = {
            let mut proxies = lock(&self.proxies);
            let Some(proxy) = proxies.get_mut(&vpn) else {
                return;
            };
            let before = proxy.view(vpn);
            change(proxy);
            if proxy.view(vpn) == before {
                return;
            }
            proxy.view(vpn)
        };
        self.events.publish(EventBody::BrowserUpdated(view));
    }

    /// The port of the proxy for this VPN, which stays the same: a browser that is open keeps the
    /// one it was started with, whatever it is told later.
    async fn proxy(self: &Arc<Self>, vpn: VpnId) -> AppResult<u16> {
        if let Some(proxy) = lock(&self.proxies).get(&vpn) {
            return Ok(proxy.port);
        }
        let saved = self.destinations.browser_port(vpn).await?;
        let mut listener = match saved {
            Some(port) => listen(port).await,
            None => None,
        };
        if listener.is_none() {
            for port in FIRST_PROXY_PORT..FIRST_PROXY_PORT + 400 {
                if let Ok(free) = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
                    self.destinations.set_browser_port(vpn, port).await?;
                    listener = Some(free);
                    break;
                }
            }
        }
        let listener = listener.ok_or_else(AppError::internal)?;
        let port = listener
            .local_addr()
            .map_err(|_| AppError::internal())?
            .port();
        lock(&self.proxies).insert(
            vpn,
            Proxy {
                port,
                browsers: 0,
                streams: 0,
                was_used: false,
                is_silent: false,
            },
        );
        let service = self.clone();
        let stop = self.lifecycle.child_token();
        self.lifecycle.spawn(async move {
            tokio::select! {
                () = stop.cancelled() => {}
                () = service.serve(vpn, listener) => {}
            }
        });
        Ok(port)
    }

    async fn serve(self: Arc<Self>, vpn: VpnId, listener: TcpListener) {
        let room = Arc::new(Semaphore::new(MAX_STREAMS));
        loop {
            let Ok(place) = room.clone().acquire_owned().await else {
                return;
            };
            let Ok(near) = arrival(&listener, &*self.programs).await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let service = self.clone();
            let stop = self.lifecycle.child_token();
            self.lifecycle.spawn(async move {
                let _place = place;
                service.update(vpn, |proxy| {
                    proxy.streams += 1;
                    proxy.was_used = true;
                    proxy.is_silent = false;
                });
                tokio::select! {
                    () = stop.cancelled() => {}
                    () = service.carry(vpn, near) => {}
                }
                service.update(vpn, |proxy| proxy.streams -= 1);
            });
        }
    }

    async fn carry(&self, vpn: VpnId, mut near: TcpStream) {
        let _ = near.set_nodelay(true);
        let asked = tokio::time::timeout(PROXY_TIMEOUT, socks_target(&mut near)).await;
        let Ok(Ok(target)) = asked else {
            return;
        };
        let far = self.reach(vpn, &target).await;
        let answer = match &far {
            Ok(_) => SOCKS_OK,
            Err(error) => {
                tracing::debug!(code = ?error.code, "a page could not be reached");
                SOCKS_REFUSED
            }
        };
        if near.write_all(&socks_answer(answer)).await.is_err() {
            return;
        }
        if let Ok(mut far) = far {
            let _ = tokio::io::copy_bidirectional_with_sizes(
                &mut near, &mut far, COPY_BYTES, COPY_BYTES,
            )
            .await;
        }
    }

    /// Through the VPN for what is behind it, and directly for everything else, so that signing in
    /// at another company's page works as usual.
    async fn reach(&self, vpn: VpnId, target: &TunnelTarget) -> AppResult<TunnelStream> {
        let (host, port) = (
            target.host.trim_end_matches('.').to_lowercase(),
            target.port,
        );
        if self.is_own(vpn, &host).await? {
            let link = self.vpns.ensure(vpn, Asking::Program).await?;
            return link.open(&host, port).await;
        }
        let networks = self.vpns.networks(vpn).await?;
        let address = match host.parse::<IpAddr>() {
            Ok(IpAddr::V4(address)) => Some(address),
            Ok(IpAddr::V6(_)) => None,
            Err(_) => self.look_up(vpn, &host).await,
        };
        match address.filter(|address| belongs_inside(&networks, *address)) {
            Some(address) => {
                let link = self.vpns.ensure(vpn, Asking::Program).await?;
                link.open(&address.to_string(), port).await
            }
            None => dial(&host, port, &networks).await,
        }
    }

    async fn look_up(&self, vpn: VpnId, host: &str) -> Option<Ipv4Addr> {
        let link = self.vpns.current(vpn)?;
        let found = tokio::time::timeout(LOOKUP_TIME, link.look_up(host)).await;
        found.ok()?.ok()
    }

    /// Hosts that the user has said to be behind this VPN.
    async fn is_own(&self, vpn: VpnId, host: &str) -> AppResult<bool> {
        let is_site = self.destinations.list().await?.iter().any(|one| {
            let one = &one.content;
            one.kind == DestinationKind::Web && one.vpn_id == vpn && one.host == host
        });
        if is_site {
            return Ok(true);
        }
        let ranchers = self.ranchers.list().await?;
        Ok(ranchers.iter().any(|one| {
            let place = page_place(&format!("https://{}/", one.address.as_str()));
            one.vpn_id == Some(vpn) && place.is_ok_and(|(own, _)| own == host)
        }))
    }
}

/// Never to an address that is the VPN's: outside it, that may be another machine.
async fn dial(host: &str, port: u16, networks: &[String]) -> AppResult<TunnelStream> {
    let failed = || AppError::new(ErrorCode::SshUnreachable, "The page could not be reached.");
    let dialing = async {
        let found = tokio::net::lookup_host((host, port)).await.ok()?;
        for address in found {
            let is_inside = matches!(address.ip(), IpAddr::V4(ip) if belongs_inside(networks, ip));
            if !is_inside && let Ok(stream) = TcpStream::connect(address).await {
                return Some(stream);
            }
        }
        None
    };
    let stream = tokio::time::timeout(DIAL_TIMEOUT, dialing).await;
    let stream = stream.ok().flatten().ok_or_else(failed)?;
    let _ = stream.set_nodelay(true);
    Ok(Box::new(stream))
}
