use super::{Core, dialogs};
use crate::{
    application::use_cases::catalog::{Catalog, SavedServer, SecretUpdate},
    domain::{
        ids::*,
        server::{ServerGroup, ServerInput, ServerTag},
    },
    error::{AppError, AppResult},
};
use tauri::{AppHandle, Runtime};

#[tauri::command]
pub async fn catalog_load(core: Core<'_>) -> AppResult<Catalog> {
    core.catalog.load().await
}

#[tauri::command]
pub async fn server_create(
    core: Core<'_>,
    input: ServerInput,
    secret: SecretUpdate,
) -> AppResult<SavedServer> {
    core.catalog.create_server(input, secret).await
}

#[tauri::command]
pub async fn server_update(
    core: Core<'_>,
    id: ServerId,
    input: ServerInput,
    secret: SecretUpdate,
) -> AppResult<SavedServer> {
    core.catalog.update_server(id, input, secret).await
}

#[tauri::command]
pub async fn server_delete(core: Core<'_>, id: ServerId) -> AppResult<()> {
    core.catalog.delete_server(id).await
}

#[tauri::command]
pub async fn group_create(
    core: Core<'_>,
    name: String,
    parent_id: Option<GroupId>,
    sort_order: i32,
) -> AppResult<ServerGroup> {
    core.catalog
        .save_group(None, name, parent_id, sort_order)
        .await
}

#[tauri::command]
pub async fn group_update(
    core: Core<'_>,
    id: GroupId,
    name: String,
    parent_id: Option<GroupId>,
    sort_order: i32,
) -> AppResult<ServerGroup> {
    core.catalog
        .save_group(Some(id), name, parent_id, sort_order)
        .await
}

#[tauri::command]
pub async fn group_delete(core: Core<'_>, id: GroupId) -> AppResult<()> {
    core.catalog.delete_group(id).await
}

#[tauri::command]
pub async fn tag_create(
    core: Core<'_>,
    name: String,
    color: Option<String>,
) -> AppResult<ServerTag> {
    core.catalog.save_tag(None, name, color).await
}

#[tauri::command]
pub async fn tag_update(
    core: Core<'_>,
    id: TagId,
    name: String,
    color: Option<String>,
) -> AppResult<ServerTag> {
    core.catalog.save_tag(Some(id), name, color).await
}

#[tauri::command]
pub async fn tag_delete(core: Core<'_>, id: TagId) -> AppResult<()> {
    core.catalog.delete_tag(id).await
}

/// Fails when the OS password store is locked or missing.
#[tauri::command]
pub async fn vault_check(core: Core<'_>) -> AppResult<()> {
    core.catalog.check_vault().await
}

/// Lets the user choose a private key. Returns its path, never its content.
#[tauri::command]
pub async fn identity_pick<R: Runtime>(app: AppHandle<R>) -> AppResult<Option<String>> {
    let Some(path) = dialogs::open_file(&app, None).await? else {
        return Ok(None);
    };
    path.into_os_string()
        .into_string()
        .map(Some)
        .map_err(|_| AppError::validation("This file's path has characters that can't be used."))
}
