//! The title bar that the page draws.

use crate::infrastructure::platform::title_bar::ButtonArea;
use tauri::{Runtime, WebviewWindow};

/// Tells Windows where the maximize button is, so pointing at it offers the snap layouts. The page hears what
/// the pointer does there as `maximize-button`. Runs on the main thread, as every command that isn't async.
#[tauri::command]
pub fn title_button_area<R: Runtime>(window: WebviewWindow<R>, area: ButtonArea) {
    #[cfg(windows)]
    {
        use crate::infrastructure::platform::title_bar::place;
        use tauri::Emitter;
        let Ok(owner) = window.hwnd() else { return };
        place(owner.0, area, move |state| {
            let _ = window.emit("maximize-button", state);
        });
    }
    #[cfg(not(windows))]
    let _ = (window, area);
}
