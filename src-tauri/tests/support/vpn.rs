//! Gateways that exist only in the test. What they lead to is on this computer.

use async_trait::async_trait;
use nex_remote_lib::{
    application::ports::*,
    domain::{
        destination::BrowserKind,
        rancher::CertificateTrust,
        secret::Secret,
        vpn::{VpnAnswer, VpnStep, VpnSummary},
    },
    error::{AppError, AppResult, ErrorCode},
};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{net::TcpStream, sync::watch};
use tokio_util::sync::CancellationToken;

pub const PASSWORD: &str = "correct horse";
pub const CODE: &str = "246810";

#[derive(Clone, Default)]
pub struct Gateway {
    /// Ports on this computer that stand for addresses behind the gateway.
    pub behind: HashMap<(String, u16), u16>,
    pub has_unknown_certificate: bool,
    pub wants_password: bool,
    pub wants_code: bool,
    pub wants_browser: bool,
    /// Nothing answers.
    pub is_down: bool,
    /// Signing in again is the only way back after a drop.
    pub forgets: bool,
}

#[derive(Default)]
pub struct FakeVpns {
    pub gateways: Mutex<HashMap<String, Gateway>>,
    /// Every link made, oldest first.
    pub links: Mutex<Vec<Arc<FakeLink>>>,
    pub tried: Mutex<Vec<String>>,
    pub pages: Mutex<Vec<String>>,
    pub signed_in: Arc<tokio::sync::Notify>,
    /// Browsers that were opened: the port of their proxy, and the page.
    pub windows: Mutex<Vec<(u16, String)>>,
    pub window_closed: Arc<tokio::sync::Notify>,
    /// Every connection to a port of the app comes from another user of this computer.
    pub only_strangers: AtomicBool,
}

impl FakeVpns {
    pub fn set(&self, host: &str, gateway: Gateway) {
        self.gateways.lock().unwrap().insert(host.into(), gateway);
    }

    pub fn change(&self, host: &str, change: impl FnOnce(&mut Gateway)) {
        change(self.gateways.lock().unwrap().get_mut(host).unwrap());
    }

    fn gateway(&self, host: &str) -> Gateway {
        self.gateways.lock().unwrap()[host].clone()
    }

    pub fn last(&self) -> Arc<FakeLink> {
        self.links.lock().unwrap().last().unwrap().clone()
    }
}

pub struct FakeLink {
    gateway: Mutex<Gateway>,
    dropped: watch::Sender<bool>,
    pub closed: CancellationToken,
    pub opened: Mutex<Vec<(String, u16)>>,
}

impl FakeLink {
    pub fn change(&self, change: impl FnOnce(&mut Gateway)) {
        change(&mut self.gateway.lock().unwrap());
    }

    pub fn cut(&self) {
        self.dropped.send_replace(true);
    }
}

#[async_trait]
impl VpnConnector for FakeVpns {
    async fn connect(
        &self,
        request: VpnRequest,
        observer: Arc<dyn VpnObserver>,
    ) -> AppResult<Arc<dyn VpnLink>> {
        let host = request.vpn.content.host().to_owned();
        let gateway = self.gateway(&host);
        observer.step(VpnStep::FindGateway);
        if gateway.is_down {
            return Err(AppError::new(ErrorCode::VpnUnreachable, "down"));
        }
        observer.step(VpnStep::Verify);
        if gateway.has_unknown_certificate && request.vpn.trust.is_none() {
            let trust = CertificateTrust {
                fingerprint: "AA:BB".into(),
                issuer: None,
            };
            let asked = UnknownCertificate {
                host: host.clone(),
                fingerprint: "AA:BB".into(),
                issuer: "Test".into(),
                valid_until: None,
                changed: false,
                trust: trust.clone(),
            };
            assert_eq!(observer.certificate(asked).await?, trust);
        }
        observer.step(VpnStep::SignIn);
        if gateway.wants_browser {
            observer.browser("https://sign-in.example.com/")?;
            self.signed_in.notified().await;
        }
        if gateway.wants_password {
            let mut refused = false;
            loop {
                let SignIn { username, password } = observer.sign_in(refused).await?;
                self.tried
                    .lock()
                    .unwrap()
                    .push(format!("{username}:{}", password.expose()));
                refused = password.expose() != PASSWORD;
                if !refused {
                    break;
                }
            }
        }
        if gateway.wants_code {
            let mut refused = false;
            while observer.code(refused, None).await?.expose() != CODE {
                refused = true;
            }
        }
        observer.step(VpnStep::GetAddress);
        let link = Arc::new(FakeLink {
            gateway: Mutex::new(gateway),
            dropped: watch::Sender::new(false),
            closed: CancellationToken::new(),
            opened: Mutex::default(),
        });
        self.links.lock().unwrap().push(link.clone());
        Ok(link)
    }
}

impl LocalPrograms for FakeVpns {
    fn may_enter(&self, _: SocketAddr, _: SocketAddr) -> bool {
        !self.only_strangers.load(Ordering::Relaxed)
    }
}

impl WebBrowser for FakeVpns {
    fn open(&self, url: &str) -> AppResult<()> {
        self.pages.lock().unwrap().push(url.into());
        Ok(())
    }
}

#[async_trait]
impl BrowserWindows for FakeVpns {
    fn installed(&self) -> Vec<BrowserKind> {
        vec![BrowserKind::Edge, BrowserKind::Firefox]
    }

    fn patience(&self) -> std::time::Duration {
        std::time::Duration::from_millis(300)
    }

    fn open(
        &self,
        request: &WindowRequest,
    ) -> AppResult<futures_util::future::BoxFuture<'static, ()>> {
        let window = (request.proxy_port, request.url.clone());
        self.windows.lock().unwrap().push(window);
        let closed = self.window_closed.clone();
        Ok(Box::pin(async move { closed.notified().await }))
    }

    async fn keep_only(&self, _profiles: Vec<String>) {}
}

#[async_trait]
impl VpnLink for FakeLink {
    fn summary(&self) -> VpnSummary {
        VpnSummary {
            address: Some("10.9.0.2".into()),
            networks: vec!["10.20.0.0/16".into()],
            ..VpnSummary::default()
        }
    }

    fn last_reply(&self) -> Option<Duration> {
        Some(Duration::from_secs(3))
    }

    async fn open(&self, host: &str, port: u16) -> AppResult<TunnelStream> {
        self.opened.lock().unwrap().push((host.into(), port));
        let behind = self.gateway.lock().unwrap().behind.clone();
        let Some(port) = behind.get(&(host.to_owned(), port)) else {
            return Err(AppError::new(ErrorCode::SshUnreachable, "nothing there"));
        };
        let mut there = TcpStream::connect(("127.0.0.1", *port)).await.unwrap();
        let (here, mut inside) = tokio::io::duplex(64 * 1024);
        let closed = self.closed.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = closed.cancelled() => {}
                _ = tokio::io::copy_bidirectional(&mut inside, &mut there) => {}
            }
        });
        Ok(Box::new(here))
    }

    async fn look_up(&self, host: &str) -> AppResult<std::net::Ipv4Addr> {
        match host {
            "sso.internal.example.com" => Ok([10, 20, 0, 30].into()),
            _ => Err(AppError::new(ErrorCode::SshDnsFailed, "unknown")),
        }
    }

    async fn lost(&self) {
        let mut dropped = self.dropped.subscribe();
        let _ = dropped.wait_for(|dropped| *dropped).await;
    }

    async fn resume(&self, observer: Arc<dyn VpnObserver>) -> AppResult<()> {
        let gateway = self.gateway.lock().unwrap().clone();
        if gateway.is_down {
            return Err(AppError::new(ErrorCode::VpnUnreachable, "down"));
        }
        if gateway.wants_password {
            assert_eq!(observer.sign_in(false).await?.password.expose(), PASSWORD);
        }
        if gateway.forgets {
            observer.code(false, None).await?;
        }
        self.dropped.send_replace(false);
        Ok(())
    }

    async fn close(&self) {
        self.closed.cancel();
    }
}

pub fn password(password: &str, keep: bool) -> VpnAnswer {
    VpnAnswer::Password {
        username: "kim".into(),
        password: Secret::new(password.into()),
        keep,
    }
}
