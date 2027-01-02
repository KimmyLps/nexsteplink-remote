use super::{Shell, TerminalSize, VpnLink};
use crate::{
    domain::{connection::ConnectionState, host_trust::PresentedKey, secret::Secret},
    error::AppResult,
    events::PromptField,
};
use async_trait::async_trait;
use serde::Serialize;
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::mpsc,
};
use ts_rs::TS;

pub enum AuthMaterial {
    /// `None` when nothing was typed or saved; the user is asked once the server is verified.
    Password(Option<Secret>),
    PrivateKey {
        path: PathBuf,
        passphrase: Option<Secret>,
    },
    Agent,
    KeyboardInteractive,
}

pub struct ConnectRequest {
    pub hostname: String,
    pub port: u16,
    pub username: String,
    pub auth: AuthMaterial,
    pub timeout: Duration,
    /// Zero turns keepalives off.
    pub keepalive: Duration,
    /// Host key algorithms already trusted for this host, to be negotiated first.
    pub known_algorithms: Vec<String>,
    /// The jump server to go through. It also looks up the hostname.
    pub via: Option<Arc<dyn SshTransport>>,
    /// The VPN to go through when there is no jump server.
    pub vpn: Option<Arc<dyn VpnLink>>,
}

/// Callbacks made while connecting.
#[async_trait]
pub trait ConnectObserver: Send + Sync {
    fn state(&self, state: ConnectionState) -> AppResult<()>;
    /// Called before any credential is sent. An error aborts the connection.
    async fn verify_host_key(&self, key: PresentedKey) -> AppResult<()>;
    /// Asks the user to answer questions from the server.
    async fn prompt(
        &self,
        title: String,
        instructions: String,
        fields: Vec<PromptField>,
    ) -> AppResult<Vec<Secret>>;
}

#[async_trait]
pub trait SshConnector: Send + Sync {
    /// Dropping the future abandons the connection.
    async fn connect(
        &self,
        request: ConnectRequest,
        observer: Arc<dyn ConnectObserver>,
    ) -> AppResult<Arc<dyn SshTransport>>;
}

pub trait Duplex: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Duplex for T {}

/// One connection inside a tunnel.
pub type TunnelStream = Box<dyn Duplex>;

#[async_trait]
pub trait SshTransport: Send + Sync {
    async fn open_shell(&self, terminal_type: &str, size: TerminalSize) -> AppResult<Shell>;
    async fn open_files(&self) -> AppResult<Arc<dyn RemoteFiles>>;
    /// Runs a fixed script with the server's `sh` and returns what it prints. The script goes to
    /// the shell's input, so the account's own login shell doesn't matter. Text
    /// from the UI or the server must go through `shell_quote` first.
    async fn run_script(&self, script: &str, timeout: Duration) -> AppResult<String>;
    /// Runs a script with a terminal of its own, so that programs can ask for something, and
    /// hands on its output as it comes, however long it takes. An account that isn't given a
    /// terminal gets an empty input instead.
    async fn start_script(&self, script: &str) -> AppResult<Shell>;
    /// Runs a script that talks with a program of its own, without a terminal in between.
    async fn open_pipe(&self, script: &str) -> AppResult<Shell>;
    /// Opens a connection from the server to `host`, which the server looks up.
    async fn connect_to(&self, host: &str, port: u16) -> AppResult<TunnelStream>;
    /// Listens on the server, for programs on the server only. Connections arrive on the
    /// returned channel until `stop_listening`.
    async fn listen(&self, port: u16) -> AppResult<mpsc::Receiver<TunnelStream>>;
    async fn stop_listening(&self, port: u16);
    fn is_closed(&self) -> bool;
    /// Resolves when the transport is gone, whoever closed it.
    async fn closed(&self);
    async fn close(&self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RemoteKind {
    File,
    Directory,
    Symlink,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RemoteEntry {
    pub name: String,
    pub kind: RemoteKind,
    /// For a symlink, whether it leads to a folder.
    pub opens_as_directory: bool,
    pub size: Option<u64>,
    pub modified_at: Option<i64>,
    /// Unix permission bits without the file type.
    pub permissions: Option<u32>,
    pub owner: Option<String>,
    /// The name isn't valid UTF-8, so it is shown approximately and can't be acted on.
    pub unsupported_name: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteStat {
    pub is_directory: bool,
    pub size: Option<u64>,
    pub modified_at: Option<i64>,
    pub permissions: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMode {
    /// Fails when the file exists.
    CreateNew,
    /// Rewrites an existing file in place, keeping its owner and permissions.
    Overwrite,
}

pub type RemoteReader = Box<dyn AsyncRead + Send + Sync + Unpin>;
pub type RemoteWriter = Box<dyn AsyncWrite + Send + Sync + Unpin>;

/// File operations over SFTP. Paths are absolute and already validated.
#[async_trait]
pub trait RemoteFiles: Send + Sync {
    async fn home(&self) -> AppResult<String>;
    async fn list(&self, path: &str) -> AppResult<Vec<RemoteEntry>>;
    /// Follows symlinks. `None` when nothing exists at the path.
    async fn stat(&self, path: &str) -> AppResult<Option<RemoteStat>>;
    async fn create_dir(&self, path: &str) -> AppResult<()>;
    /// Fails rather than replacing an existing target.
    async fn rename(&self, from: &str, to: &str) -> AppResult<()>;
    /// Puts `from` where `to` is, in one step when the server can.
    async fn replace(&self, from: &str, to: &str) -> AppResult<()>;
    /// Sets the modification time in milliseconds and, when given, the permission bits.
    async fn set_attributes(
        &self,
        path: &str,
        modified_at: i64,
        permissions: Option<u32>,
    ) -> AppResult<()>;
    async fn remove_file(&self, path: &str) -> AppResult<()>;
    async fn remove_dir(&self, path: &str) -> AppResult<()>;
    async fn open_read(&self, path: &str) -> AppResult<RemoteReader>;
    async fn open_write(&self, path: &str, mode: WriteMode) -> AppResult<RemoteWriter>;
    async fn close(&self);
}
