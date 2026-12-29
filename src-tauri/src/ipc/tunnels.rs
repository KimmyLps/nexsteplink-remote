use super::Core;
use crate::{
    application::use_cases::tunnels::TunnelStart,
    domain::{
        ids::TunnelId,
        tunnel::{Tunnel, TunnelInput, TunnelStatus},
    },
    error::AppResult,
};

#[tauri::command]
pub async fn tunnel_list(core: Core<'_>) -> AppResult<Vec<Tunnel>> {
    core.tunnels.list().await
}

#[tauri::command]
pub async fn tunnel_save(
    core: Core<'_>,
    id: Option<TunnelId>,
    input: TunnelInput,
) -> AppResult<Tunnel> {
    core.tunnels.save(id, input).await
}

#[tauri::command]
pub async fn tunnel_delete(core: Core<'_>, id: TunnelId) -> AppResult<()> {
    core.tunnels.delete(id).await
}

#[tauri::command]
pub async fn tunnel_start(core: Core<'_>, request: TunnelStart) -> AppResult<()> {
    core.tunnels.start(request).await
}

#[tauri::command]
pub fn tunnel_stop(core: Core<'_>, id: TunnelId) {
    core.tunnels.stop(id);
}

#[tauri::command]
pub fn tunnel_statuses(core: Core<'_>) -> Vec<TunnelStatus> {
    core.tunnels.statuses()
}
