use super::Core;
use crate::{
    application::use_cases::rancher::{RancherConnect, WorkloadChange},
    domain::{
        ids::{RancherId, VpnId},
        rancher::*,
        server::Environment,
    },
    error::AppResult,
};

#[tauri::command]
pub async fn rancher_list(core: Core<'_>) -> AppResult<Vec<RancherView>> {
    core.rancher.list().await
}

#[tauri::command]
pub async fn rancher_connect(core: Core<'_>, request: RancherConnect) -> AppResult<RancherView> {
    core.rancher.connect(request).await
}

#[tauri::command]
pub async fn rancher_go_through(
    core: Core<'_>,
    id: RancherId,
    vpn_id: Option<VpnId>,
) -> AppResult<RancherView> {
    core.rancher.go_through(id, vpn_id).await
}

#[tauri::command]
pub async fn rancher_delete(core: Core<'_>, id: RancherId) -> AppResult<()> {
    core.rancher.delete(id).await
}

#[tauri::command]
pub async fn rancher_clusters(core: Core<'_>, id: RancherId) -> AppResult<Vec<Cluster>> {
    core.rancher.clusters(id).await
}

#[tauri::command]
pub async fn rancher_load(
    core: Core<'_>,
    id: RancherId,
    cluster: String,
) -> AppResult<ClusterContents> {
    core.rancher.load(id, &cluster).await
}

#[tauri::command]
pub async fn rancher_mark(
    core: Core<'_>,
    id: RancherId,
    cluster: String,
    namespaces: Vec<String>,
    environment: Environment,
) -> AppResult<()> {
    core.rancher
        .mark(id, cluster, namespaces, environment)
        .await
}

#[tauri::command]
pub async fn workload_detail(core: Core<'_>, workload: WorkloadKey) -> AppResult<WorkloadDetail> {
    core.rancher.detail(workload).await
}

#[tauri::command]
pub async fn workload_log(
    core: Core<'_>,
    workload: WorkloadKey,
    pod: String,
    container: String,
    lines: u32,
    previous: bool,
) -> AppResult<String> {
    core.rancher
        .log(workload, &pod, &container, lines, previous)
        .await
}

#[tauri::command]
pub async fn workload_change(core: Core<'_>, request: WorkloadChange) -> AppResult<()> {
    core.rancher.change(request).await
}

#[tauri::command]
pub fn rollout_list(core: Core<'_>) -> Vec<Rollout> {
    core.rancher.rollouts()
}

#[tauri::command]
pub fn rollout_dismiss(core: Core<'_>, workload: WorkloadKey) {
    core.rancher.dismiss(&workload);
}
