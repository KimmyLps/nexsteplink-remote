//! The Tauri application: one window, one core, one instance.

use crate::{
    app::{Adapters, AppState},
    application::config::CoreConfig,
    error::{AppError, AppResult},
    infrastructure::{
        credential_vault::OsCredentialStore, logging, platform::local_shell::NativeShell,
        ssh::RusshConnector,
    },
    ipc,
};
use std::sync::Arc;
use tauri::{App, AppHandle, Manager, RunEvent, WebviewWindowBuilder, Wry};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

pub fn run() {
    logging::init();
    tauri::Builder::default()
        // First, so a second copy exits before it touches the first one's database.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_window(app)
        }))
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(ipc::handler())
        .setup(|app| {
            match start_core(app) {
                Ok(core) => open_window(app, core)?,
                Err(error) => refuse_to_start(app.handle(), &error.message),
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                if app.state::<Arc<AppState>>().transfers.active_count() > 0 {
                    api.prevent_close();
                    confirm_exit(app);
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("the desktop shell could not start")
        .run(|app, event| {
            // Reached on every platform and exit path, including restart and Cmd+Q.
            if let RunEvent::Exit = event
                && let Some(core) = app.try_state::<Arc<AppState>>()
            {
                tauri::async_runtime::block_on(core.shutdown());
            }
        });
}

fn start_core(app: &App) -> AppResult<Arc<AppState>> {
    let data_dir = app.path().app_data_dir().map_err(|error| {
        tracing::error!(%error, "no data folder");
        AppError::internal()
    })?;
    let adapters = Adapters {
        vault: Arc::new(OsCredentialStore),
        connector: Arc::new(RusshConnector),
        local_shell: Arc::new(NativeShell),
    };
    let core = AppState::start(&data_dir, adapters, CoreConfig::default());
    tauri::async_runtime::block_on(core).map(Arc::new)
}

/// The window opens only once the core can answer it.
fn open_window(app: &App, core: Arc<AppState>) -> tauri::Result<()> {
    tauri::async_runtime::spawn(ipc::forward_events(
        app.handle().clone(),
        core.events.subscribe(),
    ));
    app.manage(core);
    WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?.build()?;
    Ok(())
}

fn refuse_to_start(app: &AppHandle<Wry>, reason: &str) {
    let handle = app.clone();
    app.dialog()
        .message(format!("{reason}\n\nYour data was not changed."))
        .title("Nex Remote could not start")
        .kind(MessageDialogKind::Error)
        .show(move |_| handle.exit(1));
}

fn confirm_exit(app: &AppHandle<Wry>) {
    let handle = app.clone();
    app.dialog()
        .message("Files are still being transferred. Quit and cancel them?")
        .title("Nex Remote")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit".into(),
            "Keep transferring".into(),
        ))
        .show(move |quit| {
            if quit {
                handle.exit(0);
            }
        });
}

fn show_window(app: &AppHandle<Wry>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
