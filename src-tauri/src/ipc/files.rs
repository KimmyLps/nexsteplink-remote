use super::{Core, dialogs};
use crate::{
    application::{
        ports::RemoteEntry,
        use_cases::{
            connections::OpenRequest,
            local_files::{LocalEntry, LocalFolder, LocalPlace},
            sessions::FilesOpened,
        },
    },
    domain::{
        ids::*,
        transfer::{ConflictChoice, TransferJob},
    },
    error::AppResult,
};
use tauri::{AppHandle, Runtime};

#[tauri::command]
pub async fn files_open(core: Core<'_>, request: OpenRequest) -> AppResult<FilesOpened> {
    core.sessions.open_files(request).await
}

/// Transfers already queued from this tab carry on.
#[tauri::command]
pub fn files_close(core: Core<'_>, session_id: SessionId) {
    core.sessions.close(session_id);
}

#[tauri::command]
pub async fn files_list(
    core: Core<'_>,
    session_id: SessionId,
    path: String,
) -> AppResult<Vec<RemoteEntry>> {
    core.sessions.list_files(session_id, &path).await
}

#[tauri::command]
pub async fn files_mkdir(
    core: Core<'_>,
    session_id: SessionId,
    parent: String,
    name: String,
) -> AppResult<()> {
    core.sessions.create_dir(session_id, &parent, &name).await
}

#[tauri::command]
pub async fn files_rename(
    core: Core<'_>,
    session_id: SessionId,
    path: String,
    name: String,
) -> AppResult<()> {
    core.sessions.rename(session_id, &path, &name).await
}

#[tauri::command]
pub async fn files_delete(
    core: Core<'_>,
    session_id: SessionId,
    path: String,
    is_directory: bool,
) -> AppResult<()> {
    core.sessions.delete(session_id, &path, is_directory).await
}

/// Lets the user choose a folder on this computer to work with in the files view.
#[tauri::command]
pub async fn local_folder_pick<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
) -> AppResult<Option<LocalFolder>> {
    match dialogs::folder(&app).await? {
        Some(folder) => core.local_files.allow(&folder).await.map(Some),
        None => Ok(None),
    }
}

#[tauri::command]
pub async fn local_folder_list(core: Core<'_>, place: LocalPlace) -> AppResult<Vec<LocalEntry>> {
    core.local_files.list(&place).await
}

/// Uploads files from a folder chosen earlier, or asks for files when `from` is missing.
/// Returns `false` when the user closed the dialog without choosing.
#[tauri::command]
pub async fn transfer_upload<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    session_id: SessionId,
    remote_dir: String,
    from: Option<LocalPlace>,
    names: Vec<String>,
) -> AppResult<bool> {
    // Taken before the dialog, so a tab closed meanwhile doesn't lose the choice.
    let access = core.sessions.file_access(session_id)?;
    let files = match from {
        Some(place) => core.local_files.files(&place, &names).await?,
        None => match dialogs::open_files(&app).await? {
            Some(files) => files,
            None => return Ok(false),
        },
    };
    core.transfers.upload(access, &remote_dir, files).await?;
    Ok(true)
}

/// Downloads into a folder chosen earlier, or asks for one when `to` is missing.
#[tauri::command]
pub async fn transfer_download<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    session_id: SessionId,
    paths: Vec<String>,
    to: Option<LocalPlace>,
) -> AppResult<bool> {
    let access = core.sessions.file_access(session_id)?;
    let folder = match to {
        Some(place) => core.local_files.resolve(&place).await?,
        None => match dialogs::folder(&app).await? {
            Some(folder) => folder,
            None => return Ok(false),
        },
    };
    core.transfers.download(access, paths, &folder).await?;
    Ok(true)
}

#[tauri::command]
pub fn transfer_pause(core: Core<'_>, id: TransferId, paused: bool) {
    core.transfers.set_paused(id, paused);
}

#[tauri::command]
pub fn transfer_resolve(core: Core<'_>, id: TransferId, choice: ConflictChoice) -> AppResult<()> {
    core.transfers.resolve(id, choice)
}

#[tauri::command]
pub fn transfer_cancel(core: Core<'_>, id: TransferId) {
    core.transfers.cancel(id);
}

#[tauri::command]
pub async fn transfer_list(core: Core<'_>) -> AppResult<Vec<TransferJob>> {
    core.transfers.list().await
}

#[tauri::command]
pub async fn transfer_clear(core: Core<'_>) -> AppResult<()> {
    core.transfers.clear_finished().await
}
