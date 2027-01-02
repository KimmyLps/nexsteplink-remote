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
            self,
            browser::{OwnWindows, SystemBrowser},
            local_shell::NativeShell,
            notices::SystemNotices,
            package::package_data_dir,
            programs::SameUser,
        },
        rancher::HttpsRancher,
        ssh::RusshConnector,
        vpn::VpnClient,
    },
    ipc,
};
use std::sync::{Arc, atomic::Ordering};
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
            #[cfg(windows)]
            if let tauri::WindowEvent::Focused(is_focused) = event {
                memory::on_focus(window, *is_focused);
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let core = app.state::<Arc<AppState>>();
                if core.transfers.active_count() > 0
                    || core.sync.is_running()
                    || core.releases.is_running()
                    || core.edits.unsaved.load(Ordering::Relaxed) > 0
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
        vpn: Arc::new(VpnClient),
        browser: Arc::new(SystemBrowser),
        windows: Arc::new(OwnWindows::new(&data_dir)),
        programs: Arc::new(SameUser),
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
    let (vpns, tunnels) = (core.vpns.clone(), core.tunnels.clone());
    let (destinations, browsing) = (core.destinations.clone(), core.browsing.clone());
    tauri::async_runtime::spawn(async move {
        destinations.refresh().await;
        browsing.tidy().await;
        vpns.start_with_app().await;
        tunnels.start_with_app().await;
    });
    app.manage(core);
    let mut window = WebviewWindowBuilder::from_config(app, &app.config().app.windows[0])?;
    // The page's top bar is the title bar. macOS keeps its own buttons, at the left of that bar.
    #[cfg(target_os = "macos")]
    {
        window = window
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .traffic_light_position(tauri::LogicalPosition::new(14.0, 16.0))
            .hidden_title(true);
    }
    #[cfg(not(target_os = "macos"))]
    {
        window = window.decorations(false);
    }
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
    let is_unsaved = core.edits.unsaved.load(Ordering::Relaxed) > 0;
    let (message, quit, stay) = match language {
        Language::Th => (
            if core.releases.is_running() {
                "ยัง Release ไม่เสร็จ ปิดโปรแกรมแล้วจะหยุดที่ขั้นตอนนี้ ปิดเลยหรือไม่"
            } else if is_unsaved {
                "มีไฟล์บนเซิร์ฟเวอร์ที่แก้แล้วยังไม่ได้บันทึก ปิดโปรแกรมแล้วสิ่งที่แก้จะหายไป ปิดเลยหรือไม่"
            } else {
                "ยังโอนหรือซิงก์ไฟล์ไม่เสร็จ ปิดโปรแกรมและยกเลิกหรือไม่"
            },
            "ปิดและยกเลิก",
            "ทำต่อ",
        ),
        Language::En => (
            if core.releases.is_running() {
                "A release isn't finished. Quitting stops it at this step. Quit now?"
            } else if is_unsaved {
                "A file on a server has changes that aren't saved. Quitting loses them. Quit now?"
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

/// Lets the page's engine hand back memory it only keeps to be quick, while nobody looks at the window. The
/// page keeps running, so sessions, releases and notifications go on.
#[cfg(windows)]
mod memory {
    use std::{
        sync::atomic::{AtomicU64, Ordering::Relaxed},
        time::Duration,
    };
    use tauri::{Manager, WebviewWindow, Window, Wry};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_19,
    };
    use windows::core::Interface;

    const AWAY: Duration = Duration::from_secs(60);
    /// Counts changes of focus, so an old wait knows it is out of date.
    static CHANGES: AtomicU64 = AtomicU64::new(0);

    pub fn on_focus(window: &Window<Wry>, is_focused: bool) {
        let change = CHANGES.fetch_add(1, Relaxed) + 1;
        let Some(window) = window.app_handle().get_webview_window(window.label()) else {
            return;
        };
        if is_focused {
            return aim(&window, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
        }
        tauri::async_runtime::spawn(async move {
            // The focus goes before the window counts as minimised.
            tokio::time::sleep(Duration::from_secs(1)).await;
            if !window.is_minimized().unwrap_or(false) {
                tokio::time::sleep(AWAY).await;
            }
            if CHANGES.load(Relaxed) == change {
                aim(&window, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
            }
        });
    }

    fn aim(window: &WebviewWindow<Wry>, level: COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL) {
        let _ = window.with_webview(move |webview| {
            // SAFETY: Tauri runs this on the thread that owns the live webview.
            let result = unsafe {
                webview
                    .controller()
                    .CoreWebView2()
                    .and_then(|view| view.cast::<ICoreWebView2_19>())
                    .and_then(|view| view.SetMemoryUsageTargetLevel(level))
            };
            if let Err(error) = result {
                tracing::debug!(%error, "this webview has no memory level");
            }
        });
    }
}
