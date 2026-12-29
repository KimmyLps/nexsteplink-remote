use super::{Core, dialogs};
use crate::{
    domain::{
        history::{Activity, HistoryEntry},
        ids::*,
        on_connect::OnConnect,
        settings::AppSettings,
        snippet::{Snippet, SnippetInput},
        workspace::WorkspaceTab,
    },
    error::AppResult,
    infrastructure::platform::fonts,
};
use tauri::{AppHandle, Runtime};

#[tauri::command]
pub async fn snippet_list(core: Core<'_>) -> AppResult<Vec<Snippet>> {
    core.library.snippets().await
}

#[tauri::command]
pub async fn snippet_create(core: Core<'_>, input: SnippetInput) -> AppResult<Snippet> {
    core.library.save_snippet(None, input).await
}

#[tauri::command]
pub async fn snippet_update(
    core: Core<'_>,
    id: SnippetId,
    input: SnippetInput,
) -> AppResult<Snippet> {
    core.library.save_snippet(Some(id), input).await
}

#[tauri::command]
pub async fn snippet_delete(core: Core<'_>, id: SnippetId) -> AppResult<()> {
    core.library.delete_snippet(id).await
}

#[tauri::command]
pub async fn workspace_load(core: Core<'_>) -> AppResult<Vec<WorkspaceTab>> {
    core.library.load_tabs().await
}

#[tauri::command]
pub async fn workspace_save(core: Core<'_>, tabs: Vec<WorkspaceTab>) -> AppResult<()> {
    core.library.save_tabs(tabs).await
}

#[tauri::command]
pub async fn settings_load(core: Core<'_>) -> AppResult<AppSettings> {
    core.library.load_settings().await
}

#[tauri::command]
pub async fn settings_save(core: Core<'_>, settings: AppSettings) -> AppResult<AppSettings> {
    core.library.save_settings(settings).await
}

/// The names of the monospaced fonts on this computer.
#[tauri::command]
pub async fn font_list() -> AppResult<Vec<String>> {
    // Reads every font file, so it stays off the threads that carry connections.
    Ok(tokio::task::spawn_blocking(fonts::monospaced)
        .await
        .unwrap_or_default())
}

#[tauri::command]
pub async fn history_list(core: Core<'_>, before: Option<i64>) -> AppResult<Vec<HistoryEntry>> {
    core.library.history(before).await
}

#[tauri::command]
pub async fn history_activity(core: Core<'_>) -> AppResult<Vec<Activity>> {
    core.library.activity().await
}

#[tauri::command]
pub async fn history_clear(core: Core<'_>) -> AppResult<()> {
    core.library.clear_history().await
}

/// Returns `false` when the user closed the dialog without choosing.
#[tauri::command]
pub async fn backup_create<R: Runtime>(app: AppHandle<R>, core: Core<'_>) -> AppResult<bool> {
    let Some(path) = dialogs::save_file(&app, "nex-remote-backup.db").await? else {
        return Ok(false);
    };
    core.backup.create(&path).await?;
    Ok(true)
}

/// The backup takes effect at the next start; see `app_restart`.
#[tauri::command]
pub async fn backup_restore<R: Runtime>(app: AppHandle<R>, core: Core<'_>) -> AppResult<bool> {
    let Some(path) = dialogs::open_file(&app, Some(("Nex Remote", "db"))).await? else {
        return Ok(false);
    };
    core.backup.restore(&path).await?;
    Ok(true)
}

/// Restarts through the normal exit, so running work is cleaned up first.
#[tauri::command]
pub fn app_restart<R: Runtime>(app: AppHandle<R>) {
    app.request_restart();
}

/// Commands each server runs on connecting. The UI types them once the prompt is there.
#[tauri::command]
pub async fn on_connect_list(core: Core<'_>) -> AppResult<Vec<OnConnect>> {
    core.library.on_connect().await
}

#[tauri::command]
pub async fn on_connect_save(core: Core<'_>, value: OnConnect) -> AppResult<OnConnect> {
    core.library.save_on_connect(value).await
}
