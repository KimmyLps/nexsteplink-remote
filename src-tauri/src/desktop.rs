//! The Tauri application: one window, one core, one instance.

use crate::{
    app::{Adapters, AppState},
    application::config::CoreConfig,
    domain::settings::Language,
    error::{AppError, AppResult},
    infrastructure::{
        chats::HttpsChats,
        credential_vault::OsCredentialStore,
        logging,
        platform::{
            self, local_shell::NativeShell, notices::SystemNotices, package::package_data_dir,
        },
        rancher::HttpsRancher,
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
                let core = app.state::<Arc<AppState>>();
                if core.transfers.active_count() > 0
                    || core.sync.is_running()
                    || core.releases.is_running()
                {
                    api.prevent_close();
                    tauri::async_runtime::spawn(confirm_exit(app.clone()));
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
    let data_dir = match package_data_dir() {
        Some(folder) => folder,
        None => app.path().app_data_dir().map_err(|error| {
            tracing::error!(%error, "no data folder");
            AppError::internal()
        })?,
    };
    let adapters = Adapters {
        vault: Arc::new(OsCredentialStore),
        connector: Arc::new(RusshConnector),
        local_shell: Arc::new(NativeShell::new(&data_dir)),
        import_places: platform::imports::places(),
        rancher: Arc::new(HttpsRancher::default()),
        chats: Arc::new(HttpsChats::default()),
        desktop: Arc::new(notices(app)),
    };
    let core = AppState::start(&data_dir, adapters, CoreConfig::default());
    tauri::async_runtime::block_on(core).map(Arc::new)
}

fn notices(app: &App) -> SystemNotices {
    let (looking, showing) = (app.handle().clone(), app.handle().clone());
    SystemNotices {
        app_id: app.config().identifier.clone(),
        is_away: Box::new(move || {
            let window = looking.get_webview_window("main");
            window.is_none_or(|window| !window.is_focused().unwrap_or(false))
        }),
        come_forward: Arc::new(move || show_window(&showing)),
    }
}

/// The window opens only once the core can answer it.
fn open_window(app: &App, core: Arc<AppState>) -> tauri::Result<()> {
    tauri::async_runtime::spawn(ipc::forward_events(
        app.handle().clone(),
        core.events.subscribe(),
    ));
    // After the window can hear about it.
    let tunnels = core.tunnels.clone();
    tauri::async_runtime::spawn(async move { tunnels.start_with_app().await });
    app.manage(core);
    let mut window = WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?;
    if let Some(folder) = package_data_dir() {
        window = window.data_directory(folder.join("webview"));
    }
    window.build()?;
    Ok(())
}

fn refuse_to_start(app: &AppHandle<Wry>, reason: &str) {
    let handle = app.clone();
    app.dialog()
        // The chosen language is in the data that could not be opened.
        .message(format!(
            "ข้อมูลของคุณไม่ถูกเปลี่ยนแปลง\n\n{reason} Your data was not changed."
        ))
        .title("เปิด Nex Remote ไม่ได้ / Nex Remote could not start")
        .kind(MessageDialogKind::Error)
        .show(move |_| handle.exit(1));
}

async fn confirm_exit(app: AppHandle<Wry>) {
    let core = Arc::clone(&app.state::<Arc<AppState>>());
    let language = match core.library.load_settings().await {
        Ok(settings) => settings.appearance.language,
        Err(_) => Language::Th,
    };
    let (message, quit, stay) = match language {
        Language::Th => (
            if core.releases.is_running() {
                "ยัง Release ไม่เสร็จ ปิดโปรแกรมแล้วจะหยุดที่ขั้นตอนนี้ ปิดเลยหรือไม่"
            } else {
                "ยังโอนหรือซิงก์ไฟล์ไม่เสร็จ ปิดโปรแกรมและยกเลิกหรือไม่"
            },
            "ปิดและยกเลิก",
            "ทำต่อ",
        ),
        Language::En => (
            if core.releases.is_running() {
                "A release isn't finished. Quitting stops it at this step. Quit now?"
            } else {
                "Files are still being transferred or synced. Quit and cancel?"
            },
            "Quit",
            "Keep going",
        ),
    };
    let handle = app.clone();
    app.dialog()
        .message(message)
        .title("Nex Remote")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            quit.into(),
            stay.into(),
        ))
        .show(move |confirmed| {
            if confirmed {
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
