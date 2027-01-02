//! Typed events published by the core. Payloads never carry secrets or terminal output.

mod bus;

pub use bus::{BroadcastBus, Subscription};

use crate::domain::{
    connection::ConnectionState,
    destination::{BrowserWindow, DestinationStatus},
    ids::{AttemptId, EventId, NoteId, PromptId, ServerId, SessionId},
    notify::Unsent,
    rancher::Rollout,
    release::ReleaseRun,
    round::Round,
    session::SessionView,
    sync::SyncRun,
    transfer::TransferJob,
    tunnel::TunnelStatus,
    vpn::VpnStatus,
};
use serde::Serialize;
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "eventType", content = "payload")]
#[ts(export)]
pub enum EventBody {
    #[serde(rename = "connection.state_changed")]
    ConnectionStateChanged(ConnectionStateChanged),
    #[serde(rename = "auth.prompt")]
    AuthPrompt(AuthPromptEvent),
    #[serde(rename = "session.created")]
    SessionCreated(SessionView),
    #[serde(rename = "session.closed")]
    SessionClosed(SessionClosed),
    #[serde(rename = "transfer.updated")]
    TransferUpdated(TransferJob),
    #[serde(rename = "tunnel.updated")]
    TunnelUpdated(TunnelStatus),
    #[serde(rename = "vpn.updated")]
    VpnUpdated(VpnStatus),
    #[serde(rename = "destination.updated")]
    DestinationUpdated(DestinationStatus),
    #[serde(rename = "browser.updated")]
    BrowserUpdated(BrowserWindow),
    #[serde(rename = "sync.updated")]
    SyncUpdated(SyncRun),
    #[serde(rename = "rollout.updated")]
    RolloutUpdated(Rollout),
    /// Says where a run is. Its output is asked for separately.
    #[serde(rename = "release.updated")]
    ReleaseUpdated(Box<ReleaseRun>),
    #[serde(rename = "round.updated")]
    RoundUpdated(Box<Round>),
    /// There are new lines, or a source changed. The page asks for what it shows.
    #[serde(rename = "logs.updated")]
    LogsUpdated,
    /// Chats that a note didn't reach.
    #[serde(rename = "note.unsent")]
    NoteUnsent { id: NoteId, unsent: Vec<Unsent> },
    /// The user pressed a notification of the operating system.
    #[serde(rename = "note.opened")]
    NoteOpened { id: NoteId },
    /// The listener fell behind and must query current state again.
    #[serde(rename = "events.missed")]
    EventsMissed,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConnectionStateChanged {
    pub attempt_id: AttemptId,
    pub server_id: ServerId,
    pub state: ConnectionState,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PromptField {
    pub label: String,
    pub echo: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AuthPromptEvent {
    pub prompt_id: PromptId,
    pub attempt_id: AttemptId,
    pub title: String,
    pub instructions: String,
    pub fields: Vec<PromptField>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SessionCloseReason {
    /// The remote shell ended normally.
    Exited,
    /// The transport dropped underneath the session.
    ConnectionLost,
    /// The user closed the session.
    Closed,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionClosed {
    pub session_id: SessionId,
    pub reason: SessionCloseReason,
    pub exit_code: Option<u32>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppEvent {
    pub event_id: EventId,
    #[ts(type = "number")]
    pub occurred_at: i64,
    #[serde(flatten)]
    pub body: EventBody,
}

impl AppEvent {
    pub fn new(body: EventBody) -> Self {
        Self {
            event_id: EventId::new(),
            occurred_at: crate::domain::now_ms(),
            body,
        }
    }
}

/// Notifications only: publishing never blocks, and state is always queryable elsewhere.
pub trait EventBus: Send + Sync {
    fn publish(&self, body: EventBody);
}
