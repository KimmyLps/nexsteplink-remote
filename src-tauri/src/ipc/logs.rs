use super::{Core, dialogs};
use crate::{
    domain::{ids::*, logs::*, secret::Secret},
    error::{AppError, AppResult, ErrorCode},
};
use tauri::{AppHandle, Runtime};

#[tauri::command]
pub async fn logs_sets(core: Core<'_>) -> AppResult<Vec<LogSet>> {
    core.logs.sets().await
}

#[tauri::command]
pub async fn logs_set_save(
    core: Core<'_>,
    name: String,
    places: Vec<LogPlace>,
) -> AppResult<LogSet> {
    core.logs.save_set(&name, places).await
}

#[tauri::command]
pub async fn logs_set_delete(core: Core<'_>, id: LogSetId) -> AppResult<()> {
    core.logs.delete_set(id).await
}

/// Reads exactly these from now on.
#[tauri::command]
pub async fn logs_show(core: Core<'_>, places: Vec<LogPlace>, minutes: u32) -> AppResult<()> {
    core.logs.show(places, minutes)
}

#[tauri::command]
pub fn logs_close(core: Core<'_>) {
    core.logs.close();
}

#[tauri::command]
pub async fn logs_retry(core: Core<'_>, id: LogSourceId, as_root: bool) -> AppResult<()> {
    core.logs.retry(id, as_root)
}

#[tauri::command]
pub fn logs_answer(core: Core<'_>, id: LogSourceId, password: Option<Secret>) -> AppResult<()> {
    core.logs.answer(id, password)
}

#[tauri::command]
pub async fn logs_query(core: Core<'_>, query: LogQuery) -> AppResult<LogPage> {
    Ok(core.logs.query(&query))
}

#[tauri::command]
pub async fn logs_around(core: Core<'_>, id: u64) -> AppResult<Vec<LogLine>> {
    Ok(core.logs.around(id))
}

/// Returns how many lines the file got, or nothing when no place was chosen.
#[tauri::command]
pub async fn logs_export<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    query: LogQuery,
) -> AppResult<Option<usize>> {
    // What is on the screen now, not what it is once a place is chosen.
    let (text, lines) = core.logs.text(&query);
    let Some(path) = dialogs::save_file(&app, "logs.txt").await? else {
        return Ok(None);
    };
    tokio::fs::write(&path, text)
        .await
        .map_err(|_| AppError::new(ErrorCode::LocalFileFailed, "The file couldn't be saved."))?;
    Ok(Some(lines))
}
