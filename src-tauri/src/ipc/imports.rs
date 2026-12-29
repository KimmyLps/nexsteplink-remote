use super::{Core, dialogs};
use crate::{
    application::use_cases::imports::{ImportChoice, ImportFormat, ImportPreview, ImportSource},
    domain::ids::ServerId,
    error::AppResult,
};
use tauri::{AppHandle, Runtime};

#[tauri::command]
pub async fn import_sources(core: Core<'_>) -> AppResult<Vec<ImportSource>> {
    core.imports.sources().await
}

#[tauri::command]
pub async fn import_read(core: Core<'_>, format: ImportFormat) -> AppResult<ImportPreview> {
    core.imports.read(format).await
}

/// Lets the user choose a file to import. Returns nothing when they close the dialog.
#[tauri::command]
pub async fn import_pick<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
) -> AppResult<Option<ImportPreview>> {
    match dialogs::open_file(&app, None).await? {
        Some(file) => core.imports.read_file(file).await.map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn import_add(core: Core<'_>, choices: Vec<ImportChoice>) -> AppResult<Vec<ServerId>> {
    core.imports.add(choices).await
}
