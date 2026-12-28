//! Native file dialogs. Opening them here means the UI never names a local file.

use crate::error::{AppError, AppResult};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::{DialogExt, FileDialogBuilder, FilePath};
use tokio::sync::oneshot;

fn builder<R: Runtime>(app: &AppHandle<R>) -> FileDialogBuilder<R> {
    let dialog = app.dialog().file();
    match app.get_webview_window("main") {
        Some(window) => dialog.set_parent(&window),
        None => dialog,
    }
}

fn local(path: FilePath) -> AppResult<PathBuf> {
    path.into_path()
        .map_err(|_| AppError::validation("Choose a file on this computer."))
}

/// Waits without holding a thread. A dialog that vanishes counts as cancelled.
async fn answer<T>(open: impl FnOnce(oneshot::Sender<Option<T>>)) -> Option<T> {
    let (sender, receiver) = oneshot::channel();
    open(sender);
    receiver.await.ok().flatten()
}

pub async fn open_file<R: Runtime>(
    app: &AppHandle<R>,
    filter: Option<(&str, &str)>,
) -> AppResult<Option<PathBuf>> {
    let mut dialog = builder(app);
    if let Some((name, extension)) = filter {
        dialog = dialog.add_filter(name, &[extension]);
    }
    let choice = answer(|done| dialog.pick_file(move |path| drop(done.send(path)))).await;
    choice.map(local).transpose()
}

pub async fn open_files<R: Runtime>(app: &AppHandle<R>) -> AppResult<Option<Vec<PathBuf>>> {
    let dialog = builder(app);
    let choice = answer(|done| dialog.pick_files(move |paths| drop(done.send(paths)))).await;
    choice
        .map(|paths| paths.into_iter().map(local).collect())
        .transpose()
}

pub async fn folder<R: Runtime>(app: &AppHandle<R>) -> AppResult<Option<PathBuf>> {
    let dialog = builder(app);
    let choice = answer(|done| dialog.pick_folder(move |path| drop(done.send(path)))).await;
    choice.map(local).transpose()
}

pub async fn save_file<R: Runtime>(app: &AppHandle<R>, name: &str) -> AppResult<Option<PathBuf>> {
    let dialog = builder(app).set_file_name(name);
    let choice = answer(|done| dialog.save_file(move |path| drop(done.send(path)))).await;
    choice.map(local).transpose()
}
