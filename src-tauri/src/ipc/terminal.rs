use super::Core;
use crate::{
    application::{
        ports::{TerminalSink, TerminalSize},
        use_cases::{
            connections::OpenRequest, kept::KeepRequest, rancher::PodTarget,
            sessions::TerminalOpened,
        },
    },
    domain::{
        folder::FolderInfo,
        ids::*,
        kept::{Ending, KeepCheck, LeftWork, Snapshot},
        session::SessionView,
    },
    error::AppResult,
};
use std::sync::Arc;
use tauri::ipc::{Channel, InvokeResponseBody};

/// Terminal bytes go straight to their own channel, never through events.
struct ChannelSink(Channel<InvokeResponseBody>);

impl TerminalSink for ChannelSink {
    fn send(&self, data: Vec<u8>) -> bool {
        self.0.send(InvokeResponseBody::Raw(data)).is_ok()
    }

    fn show(&self, snapshot: Snapshot) -> bool {
        serde_json::to_string(&snapshot)
            .is_ok_and(|json| self.0.send(InvokeResponseBody::Json(json)).is_ok())
    }
}

#[tauri::command]
pub async fn terminal_open(
    core: Core<'_>,
    request: OpenRequest,
    keep: Option<KeepRequest>,
    size: TerminalSize,
    output: Channel<InvokeResponseBody>,
) -> AppResult<TerminalOpened> {
    core.sessions
        .open_terminal(request, keep, size, Arc::new(ChannelSink(output)))
        .await
}

#[tauri::command]
pub async fn terminal_open_again(
    core: Core<'_>,
    request: OpenRequest,
    keep: KeepRequest,
    size: TerminalSize,
    output: Channel<InvokeResponseBody>,
) -> AppResult<TerminalOpened> {
    core.sessions
        .open_terminal_again(request, keep, size, Arc::new(ChannelSink(output)))
        .await
}

#[tauri::command]
pub async fn local_terminal_open(
    core: Core<'_>,
    size: TerminalSize,
    reports: bool,
    output: Channel<InvokeResponseBody>,
) -> AppResult<SessionId> {
    core.sessions
        .open_local_terminal(size, reports, Arc::new(ChannelSink(output)))
        .await
}

#[tauri::command]
pub async fn pod_terminal_open(
    core: Core<'_>,
    target: PodTarget,
    size: TerminalSize,
    output: Channel<InvokeResponseBody>,
) -> AppResult<SessionId> {
    let sink = Arc::new(ChannelSink(output));
    core.sessions
        .open_pod_terminal(&core.rancher, target, size, sink)
        .await
}

#[tauri::command]
pub async fn terminal_write(core: Core<'_>, session_id: SessionId, data: String) -> AppResult<()> {
    core.sessions.write(session_id, data.into_bytes()).await
}

#[tauri::command]
pub fn terminal_ack(core: Core<'_>, session_id: SessionId, bytes: usize) {
    core.sessions.acknowledge(session_id, bytes);
}

#[tauri::command]
pub async fn terminal_resize(
    core: Core<'_>,
    session_id: SessionId,
    size: TerminalSize,
) -> AppResult<()> {
    core.sessions.resize(session_id, size).await
}

#[tauri::command]
pub async fn terminal_folder(
    core: Core<'_>,
    session_id: SessionId,
    folder: String,
) -> AppResult<FolderInfo> {
    core.sessions.folder_info(session_id, folder).await
}

#[tauri::command]
pub fn terminal_close(core: Core<'_>, session_id: SessionId) {
    core.sessions.close(session_id);
}

/// Closes a kept terminal, and says what becomes of it.
#[tauri::command]
pub fn terminal_end(core: Core<'_>, session_id: SessionId, ending: Ending) {
    core.sessions.close_as(session_id, ending);
}

#[tauri::command]
pub async fn kept_check(core: Core<'_>, server_id: ServerId) -> AppResult<KeepCheck> {
    core.kept.check(server_id).await
}

#[tauri::command]
pub async fn kept_list(core: Core<'_>, server_id: ServerId) -> AppResult<Vec<LeftWork>> {
    core.kept.list(server_id).await
}

#[tauri::command]
pub async fn kept_servers(core: Core<'_>) -> AppResult<Vec<ServerId>> {
    core.kept.servers().await
}

#[tauri::command]
pub async fn kept_mark(core: Core<'_>, server_id: ServerId) -> AppResult<()> {
    core.kept.mark(server_id).await
}

#[tauri::command]
pub async fn kept_stop(core: Core<'_>, server_id: ServerId, id: KeptId) -> AppResult<()> {
    core.kept.stop(server_id, id).await
}

#[tauri::command]
pub fn session_list(core: Core<'_>) -> Vec<SessionView> {
    core.sessions.list()
}
