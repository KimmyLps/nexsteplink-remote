use super::Core;
use crate::{
    domain::{host_trust::HostTrustView, ids::*, secret::Secret},
    error::AppResult,
};

#[tauri::command]
pub fn connection_cancel(core: Core<'_>, attempt_id: AttemptId) {
    core.connections.cancel(attempt_id);
}

#[tauri::command]
pub fn auth_prompt_respond(
    core: Core<'_>,
    prompt_id: PromptId,
    answers: Vec<Secret>,
) -> AppResult<()> {
    core.connections.answer_prompt(prompt_id, answers)
}

/// The key itself stays in Rust, so the UI can only trust one that a server really presented.
#[tauri::command]
pub async fn host_key_trust(core: Core<'_>, pending_id: PendingKeyId) -> AppResult<()> {
    core.connections.trust_host_key(pending_id).await
}

#[tauri::command]
pub async fn host_key_list(core: Core<'_>) -> AppResult<Vec<HostTrustView>> {
    core.catalog.trusted_hosts().await
}

/// Refuses this key from now on, including on connections that are open.
#[tauri::command]
pub async fn host_key_revoke(core: Core<'_>, id: TrustRecordId) -> AppResult<()> {
    core.catalog.revoke_trusted_host(id).await
}

#[tauri::command]
pub async fn host_key_delete(core: Core<'_>, id: TrustRecordId) -> AppResult<()> {
    core.catalog.delete_trusted_host(id).await
}
