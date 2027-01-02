#![allow(dead_code)]

mod vpn;

use async_trait::async_trait;
use nex_remote_lib::{
    app::{Adapters, AppState},
    application::{
        config::CoreConfig,
        ports::{CredentialStore, DesktopNotices, ImportPlaces, TerminalSink, TerminalSize},
        use_cases::{catalog::SecretUpdate, connections::OpenRequest},
    },
    domain::{
        ids::*,
        secret::Secret,
        server::{AuthMethod, Environment, ServerInput},
    },
    error::{AppError, AppResult, ErrorCode, ErrorDetails},
    events::{AppEvent, EventBody, Subscription},
    infrastructure::{
        chats::HttpsChats, platform::local_shell::NativeShell, rancher::HttpsRancher,
        ssh::RusshConnector,
    },
};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tempfile::TempDir;
pub use vpn::*;

pub const SIZE: TerminalSize = TerminalSize {
    columns: 80,
    rows: 24,
};

#[derive(Default)]
pub struct FakeVault {
    pub entries: Mutex<HashMap<String, String>>,
    pub unavailable: AtomicBool,
}

impl FakeVault {
    fn check(&self) -> AppResult<()> {
        if self.unavailable.load(Ordering::Relaxed) {
            return Err(AppError::new(ErrorCode::VaultUnavailable, "vault off"));
        }
        Ok(())
    }

    pub fn secrets(&self) -> Vec<String> {
        self.entries.lock().unwrap().values().cloned().collect()
    }
}

#[async_trait]
impl CredentialStore for FakeVault {
    async fn put(&self, reference: &str, secret: &Secret) -> AppResult<()> {
        self.check()?;
        self.entries
            .lock()
            .unwrap()
            .insert(reference.into(), secret.expose().into());
        Ok(())
    }
    async fn get(&self, reference: &str) -> AppResult<Option<Secret>> {
        self.check()?;
        Ok(self
            .entries
            .lock()
            .unwrap()
            .get(reference)
            .cloned()
            .map(Secret::new))
    }
    async fn delete(&self, reference: &str) -> AppResult<()> {
        self.check()?;
        self.entries.lock().unwrap().remove(reference);
        Ok(())
    }
}

type OnPress = Box<dyn Fn() + Send + Sync>;

/// Remembers what the operating system was asked to show.
#[derive(Default)]
pub struct FakeNotices {
    pub is_here: AtomicBool,
    pub shown: Mutex<Vec<(String, OnPress)>>,
}

impl DesktopNotices for FakeNotices {
    fn is_away(&self) -> bool {
        !self.is_here.load(Ordering::Relaxed)
    }

    fn show(&self, title: &str, _detail: &str, open: Box<dyn Fn() + Send + Sync>) {
        self.shown.lock().unwrap().push((title.to_owned(), open));
    }
}

pub struct TestApp {
    pub state: Arc<AppState>,
    pub vault: Arc<FakeVault>,
    pub notices: Arc<FakeNotices>,
    pub vpns: Arc<FakeVpns>,
    pub events: Subscription,
    pub dir: Arc<TempDir>,
}

impl TestApp {
    pub async fn start() -> Self {
        Self::start_in(Arc::new(TempDir::new().unwrap()), CoreConfig::default()).await
    }

    pub async fn start_in(dir: Arc<TempDir>, config: CoreConfig) -> Self {
        // Nothing answers there.
        Self::start_with_chats(dir, config, "127.0.0.1:1".into()).await
    }

    pub async fn start_with_chats(dir: Arc<TempDir>, config: CoreConfig, chats: String) -> Self {
        let vault = Arc::new(FakeVault::default());
        let notices = Arc::new(FakeNotices::default());
        let vpns = Arc::new(FakeVpns::default());
        let adapters = Adapters {
            vault: vault.clone(),
            connector: Arc::new(RusshConnector),
            local_shell: Arc::new(NativeShell::new(dir.path())),
            import_places: ImportPlaces {
                home: dir.path().join("home"),
                mobaxterm: vec![dir.path().join("MobaXterm.ini")],
                username: "local-user".into(),
                decode: |bytes| String::from_utf8_lossy(bytes).into_owned(),
            },
            rancher: Arc::new(HttpsRancher::default()),
            chats: Arc::new(HttpsChats::with_stand_in(&chats)),
            desktop: notices.clone(),
            vpn: vpns.clone(),
            browser: vpns.clone(),
            windows: vpns.clone(),
            programs: vpns.clone(),
        };
        let state = Arc::new(
            AppState::start(&dir.path().join("data"), adapters, config)
                .await
                .unwrap(),
        );
        Self {
            events: state.events.subscribe(),
            state,
            vault,
            notices,
            vpns,
            dir,
        }
    }

    pub async fn add_server(&self, port: u16, method: AuthMethod, key: Option<&Path>) -> ServerId {
        let input = ServerInput {
            username: username(),
            ..server_input(port, method, key)
        };
        self.state
            .catalog
            .create_server(input, SecretUpdate::Keep)
            .await
            .unwrap()
            .server
            .id
    }

    /// Waits for the first event that `pick` accepts.
    pub async fn wait_for<T>(&mut self, mut pick: impl FnMut(&EventBody) -> Option<T>) -> T {
        let search = async {
            loop {
                let AppEvent { body, .. } = self.events.next().await.expect("event bus closed");
                if let Some(found) = pick(&body) {
                    return found;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(15), search)
            .await
            .expect("expected event never arrived")
    }

    /// Connects once to learn the host key, and trusts it.
    pub async fn trust(&self, server: ServerId, secret: Option<&str>) {
        let error = self
            .state
            .connections
            .acquire(request(server, secret))
            .await
            .err()
            .expect("host was already known");
        assert_eq!(error.code, ErrorCode::SshHostKeyUnknown, "{error}");
        self.state
            .connections
            .trust_host_key(pending_key(&error))
            .await
            .unwrap();
    }
}

pub fn username() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_else(|_| "root".into())
}

pub fn server_input(port: u16, auth_method: AuthMethod, key: Option<&Path>) -> ServerInput {
    ServerInput {
        group_id: None,
        name: "Test".into(),
        environment: Environment::Production,
        is_pinned: true,
        keeps_work: false,
        hostname: "127.0.0.1".into(),
        port,
        username: "kim".into(),
        auth_method,
        identity_path: key.map(|path| path.to_str().unwrap().into()),
        jump_server_id: None,
        vpn_id: None,
        connect_timeout: 10,
        keepalive_interval: 0,
        terminal_type: "xterm-256color".into(),
        notes: None,
        tag_ids: vec![],
    }
}

pub fn request(server_id: ServerId, secret: Option<&str>) -> OpenRequest {
    OpenRequest {
        server_id,
        attempt_id: AttemptId::new(),
        secret: secret.map(|secret| Secret::new(secret.into())),
        secret_for: None,
        remember: false,
    }
}

pub fn pending_key(error: &AppError) -> PendingKeyId {
    match error.details.as_deref() {
        Some(ErrorDetails::HostKey {
            pending_id: Some(id),
            ..
        }) => *id,
        other => panic!("no host key in {other:?}"),
    }
}

/// Collects terminal output.
#[derive(Default)]
pub struct Screen(pub Mutex<Vec<u8>>);

impl TerminalSink for Screen {
    fn send(&self, data: Vec<u8>) -> bool {
        self.0.lock().unwrap().extend(data);
        true
    }
}

impl Screen {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }

    pub async fn wait_for(&self, text: &str) {
        eventually(&format!("{text:?} on screen"), || {
            self.text().contains(text)
        })
        .await;
    }
}

pub async fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    for _ in 0..1500 {
        if check() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("timed out waiting for {what}");
}
