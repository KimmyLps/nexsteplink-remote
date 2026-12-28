//! Typed events published by the core. Payloads never carry secrets or terminal output.

use crate::domain::{connection::ConnectionState, transfer::TransferJob};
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
    #[serde(rename = "session.closed")]
    SessionClosed(SessionClosed),
    #[serde(rename = "transfer.updated")]
    TransferUpdated(TransferJob),
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConnectionStateChanged {
    pub attempt_id: String,
    pub server_id: String,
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
    pub prompt_id: String,
    pub attempt_id: String,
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
    pub session_id: String,
    pub reason: SessionCloseReason,
    pub exit_code: Option<u32>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppEvent {
    pub event_id: String,
    #[ts(type = "number")]
    pub occurred_at: i64,
    #[serde(flatten)]
    pub body: EventBody,
}

impl AppEvent {
    pub fn new(body: EventBody) -> Self {
        Self {
            event_id: crate::domain::new_id(),
            occurred_at: crate::domain::now_ms(),
            body,
        }
    }
}

pub trait EventBus: Send + Sync {
    fn publish(&self, body: EventBody);
}
