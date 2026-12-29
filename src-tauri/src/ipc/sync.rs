use super::Core;
use crate::{
    application::use_cases::{
        local_files::LocalPlace,
        sync::{SyncChoice, SyncStart},
    },
    domain::{
        ids::{LocalFolderId, SyncPairId},
        sync::{SyncComparison, SyncPair, SyncPairInput, SyncRun},
    },
    error::AppResult,
};

#[tauri::command]
pub async fn sync_list(core: Core<'_>) -> AppResult<Vec<SyncPair>> {
    core.sync.list().await
}

/// `folder_id` comes from `local_folder_pick`. Without it an existing pair keeps its folder.
#[tauri::command]
pub async fn sync_save(
    core: Core<'_>,
    id: Option<SyncPairId>,
    input: SyncPairInput,
    folder_id: Option<LocalFolderId>,
) -> AppResult<SyncPair> {
    let folder = match folder_id {
        Some(folder_id) => {
            let place = LocalPlace {
                folder_id,
                path: vec![],
            };
            Some(core.local_files.resolve(&place).await?)
        }
        None => None,
    };
    core.sync.save(id, input, folder).await
}

#[tauri::command]
pub async fn sync_delete(core: Core<'_>, id: SyncPairId) -> AppResult<()> {
    core.sync.delete(id).await
}

#[tauri::command]
pub async fn sync_compare(core: Core<'_>, request: SyncStart) -> AppResult<SyncComparison> {
    core.sync.compare(request).await
}

/// Copies and deletes only what is listed in `choice`. The UI asks before anything is deleted.
#[tauri::command]
pub async fn sync_run(core: Core<'_>, id: SyncPairId, choice: SyncChoice) -> AppResult<()> {
    core.sync.run(id, choice).await
}

#[tauri::command]
pub fn sync_cancel(core: Core<'_>, id: SyncPairId) {
    core.sync.cancel(id);
}

#[tauri::command]
pub fn sync_close(core: Core<'_>, id: SyncPairId) {
    core.sync.close(id);
}

#[tauri::command]
pub fn sync_runs(core: Core<'_>) -> Vec<SyncRun> {
    core.sync.runs()
}
