use super::{Core, dialogs};
use crate::{
    application::use_cases::vpns::VpnFile,
    domain::{ids::VpnId, secret::Secret, vpn::*},
    error::AppResult,
};
use tauri::{AppHandle, Runtime};

#[tauri::command]
pub async fn vpn_list(core: Core<'_>) -> AppResult<Vec<VpnView>> {
    core.vpns.list().await
}

/// What a pasted text says, or the chosen file when there is none.
#[tauri::command]
pub fn vpn_read(core: Core<'_>, kind: VpnKind, text: Option<Secret>) -> VpnReading {
    core.vpns.read(kind, text)
}

#[tauri::command]
pub async fn vpn_pick<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    kind: VpnKind,
) -> AppResult<Option<VpnFile>> {
    match dialogs::open_file(&app, None).await? {
        Some(path) => core.vpns.read_file(kind, &path).await.map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn vpn_save(core: Core<'_>, input: VpnSave) -> AppResult<VpnView> {
    core.vpns.save(input).await
}

#[tauri::command]
pub async fn vpn_delete(core: Core<'_>, id: VpnId) -> AppResult<()> {
    core.vpns.delete(id).await
}

/// Brings the last one back that was deleted.
#[tauri::command]
pub async fn vpn_restore(core: Core<'_>) -> AppResult<()> {
    core.vpns.restore().await
}

#[tauri::command]
pub async fn vpn_password_forget(core: Core<'_>, id: VpnId) -> AppResult<()> {
    core.vpns.forget_password(id).await
}

/// Returns at once. The events say what happens next.
#[tauri::command]
pub async fn vpn_start(core: Core<'_>, id: VpnId) -> AppResult<()> {
    core.vpns.start(id).await
}

#[tauri::command]
pub fn vpn_stop(core: Core<'_>, id: VpnId) {
    core.vpns.stop(id);
}

#[tauri::command]
pub fn vpn_answer(core: Core<'_>, id: VpnId, answer: VpnAnswer) -> AppResult<()> {
    core.vpns.answer(id, answer)
}

/// How the last attempt went, without secrets.
#[tauri::command]
pub fn vpn_notes(core: Core<'_>, id: VpnId) -> Vec<String> {
    core.vpns.notes(id)
}

#[tauri::command]
pub fn vpn_statuses(core: Core<'_>) -> Vec<VpnStatus> {
    core.vpns.statuses()
}
