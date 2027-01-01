use super::Core;
use crate::{
    domain::{config::ConfigComparison, ids::ReleaseAppId, release::DeployTarget},
    error::AppResult,
};

#[tauri::command]
pub async fn config_compare(
    core: Core<'_>,
    app_id: ReleaseAppId,
    left: DeployTarget,
    right: DeployTarget,
) -> AppResult<ConfigComparison> {
    core.configs.compare(app_id, left, right).await
}

#[tauri::command]
pub async fn config_keep(
    core: Core<'_>,
    app_id: ReleaseAppId,
    left: DeployTarget,
    right: DeployTarget,
    row: String,
    mark: Option<String>,
) -> AppResult<()> {
    core.configs.keep(app_id, &left, &right, row, mark).await
}
