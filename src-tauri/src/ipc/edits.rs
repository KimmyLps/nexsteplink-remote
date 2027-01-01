use super::Core;
use crate::{
    application::use_cases::edits::{EditOutcome, EditSave, EditedFile, NginxCheck},
    domain::{ids::SessionId, secret::Secret},
    error::AppResult,
};
use std::sync::atomic::Ordering;

#[tauri::command]
pub async fn edit_open(
    core: Core<'_>,
    session_id: SessionId,
    path: String,
    as_root: bool,
    password: Option<Secret>,
) -> AppResult<EditedFile> {
    let access = core.sessions.file_access(session_id)?;
    core.edits.open(&access, &path, as_root, password).await
}

#[tauri::command]
pub async fn edit_save(
    core: Core<'_>,
    session_id: SessionId,
    path: String,
    save: EditSave,
) -> AppResult<EditOutcome> {
    let access = core.sessions.file_access(session_id)?;
    core.edits.save(&access, &path, save).await
}

#[tauri::command]
pub async fn edit_version(
    core: Core<'_>,
    session_id: SessionId,
    path: String,
    at: i64,
) -> AppResult<String> {
    let access = core.sessions.file_access(session_id)?;
    core.edits.version(&access, &path, at).await
}

/// How many files have changes that aren't saved.
#[tauri::command]
pub fn edit_unsaved(core: Core<'_>, count: usize) {
    core.edits.unsaved.store(count, Ordering::Relaxed);
}

#[tauri::command]
pub async fn nginx_check(
    core: Core<'_>,
    session_id: SessionId,
    password: Option<Secret>,
) -> AppResult<NginxCheck> {
    let access = core.sessions.file_access(session_id)?;
    core.edits.check_nginx(&access, password).await
}

#[tauri::command]
pub async fn nginx_reload(
    core: Core<'_>,
    session_id: SessionId,
    password: Option<Secret>,
) -> AppResult<()> {
    let access = core.sessions.file_access(session_id)?;
    core.edits.reload_nginx(&access, password).await
}
