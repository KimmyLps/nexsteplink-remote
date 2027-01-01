use super::Core;
use crate::{
    application::{
        ports::{TerminalSink, TerminalSize},
        use_cases::{connections::OpenRequest, rancher::PodTarget},
    },
    domain::{folder::FolderInfo, ids::*, session::SessionView},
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
}

#[tauri::command]
pub async fn terminal_open(
    core: Core<'_>,
    request: OpenRequest,
    size: TerminalSize,
    output: Channel<InvokeResponseBody>,
) -> AppResult<SessionId> {
    core.sessions
        .open_terminal(request, size, Arc::new(ChannelSink(output)))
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

#[tauri::command]
pub fn session_list(core: Core<'_>) -> Vec<SessionView> {
    core.sessions.list()
}
