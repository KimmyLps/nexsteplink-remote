use super::Core;
use crate::{
    application::use_cases::connections::OpenRequest,
    domain::{
        containers::{ContainerAction, ContainerId, ContainerStats, DockerDiskUse, DockerReport},
        ids::SessionId,
        monitoring::{MonitorSnapshot, MonitoringPreference},
    },
    error::AppResult,
};

#[tauri::command]
pub async fn monitoring_load(core: Core<'_>) -> AppResult<Vec<MonitoringPreference>> {
    core.library.monitoring().await
}

#[tauri::command]
pub async fn monitoring_save(core: Core<'_>, preference: MonitoringPreference) -> AppResult<()> {
    core.library.save_monitoring(preference).await
}

#[tauri::command]
pub async fn monitor_open(core: Core<'_>, request: OpenRequest) -> AppResult<SessionId> {
    core.sessions.open_monitor(request).await
}

#[tauri::command]
pub async fn monitor_read(core: Core<'_>, session_id: SessionId) -> AppResult<MonitorSnapshot> {
    core.sessions.monitor_access(session_id)?.snapshot().await
}

#[tauri::command]
pub fn monitor_close(core: Core<'_>, session_id: SessionId) {
    core.sessions.close(session_id);
}

#[tauri::command]
pub async fn docker_read(core: Core<'_>, session_id: SessionId) -> AppResult<DockerReport> {
    core.sessions
        .monitor_access(session_id)?
        .docker_report()
        .await
}

#[tauri::command]
pub async fn docker_stats(core: Core<'_>, session_id: SessionId) -> AppResult<Vec<ContainerStats>> {
    core.sessions
        .monitor_access(session_id)?
        .docker_stats()
        .await
}

#[tauri::command]
pub async fn docker_disk_use(core: Core<'_>, session_id: SessionId) -> AppResult<DockerDiskUse> {
    core.sessions
        .monitor_access(session_id)?
        .docker_disk_use()
        .await
}

#[tauri::command]
pub async fn docker_logs(
    core: Core<'_>,
    session_id: SessionId,
    container_id: String,
    lines: u32,
) -> AppResult<String> {
    let id = ContainerId::parse(&container_id)?;
    core.sessions
        .monitor_access(session_id)?
        .docker_logs(&id, lines)
        .await
}

/// Starts, stops or restarts one container. The UI asks first on Production servers.
#[tauri::command]
pub async fn docker_control(
    core: Core<'_>,
    session_id: SessionId,
    container_id: String,
    action: ContainerAction,
) -> AppResult<()> {
    let id = ContainerId::parse(&container_id)?;
    core.sessions
        .monitor_access(session_id)?
        .docker_control(&id, action)
        .await
}
