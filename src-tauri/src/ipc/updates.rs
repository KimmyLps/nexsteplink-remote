//! Updates through the Microsoft Store. Nothing here applies to other installations.

use crate::error::AppResult;
use tauri::{Runtime, WebviewWindow};

/// The app's id in the Store, from Partner Center. The page also opens for a private audience.
#[cfg(windows)]
const PAGE: &str = "ms-windows-store://pdp/?ProductId=9PKG7DPQPKX3";

/// Whether the Store has a newer version.
#[tauri::command]
pub async fn update_check<R: Runtime>(window: WebviewWindow<R>) -> bool {
    has_update(&window).await
}

/// Opens the app's page in the Store, where the user starts the update.
#[tauri::command]
pub fn update_open() -> AppResult<()> {
    open_page()
}

#[cfg(windows)]
async fn has_update<R: Runtime>(window: &WebviewWindow<R>) -> bool {
    use crate::infrastructure::platform::package;
    use std::time::Duration;
    if !package::is_packaged() {
        return false;
    }
    match tokio::time::timeout(Duration::from_secs(60), windows_store::has_update(window)).await {
        Ok(Ok(found)) => found,
        Ok(Err(error)) => {
            tracing::warn!(%error, "the Store could not be asked about updates");
            false
        }
        Err(_) => {
            tracing::warn!("the Store did not answer about updates");
            false
        }
    }
}

#[cfg(not(windows))]
async fn has_update<R: Runtime>(_window: &WebviewWindow<R>) -> bool {
    false
}

#[cfg(windows)]
fn open_page() -> AppResult<()> {
    use crate::error::AppError;
    use std::ptr;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let page: Vec<u16> = PAGE.encode_utf16().chain([0]).collect();
    // SAFETY: `page` ends with a zero and lives through the call. The others may be null.
    let result = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            page.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // Windows documents values up to 32 as errors.
    if result as usize > 32 {
        Ok(())
    } else {
        Err(AppError::internal())
    }
}

#[cfg(not(windows))]
fn open_page() -> AppResult<()> {
    Ok(())
}

#[cfg(windows)]
mod windows_store {
    use tauri::{Runtime, WebviewWindow};
    use tokio::sync::oneshot;
    use windows::{
        Services::Store::{StoreContext, StorePackageUpdate},
        Win32::UI::Shell::IInitializeWithWindow,
        core::{Error, Interface, Result},
    };
    use windows_collections::IVectorView;
    use windows_future::IAsyncOperation;

    type Updates = IAsyncOperation<IVectorView<StorePackageUpdate>>;

    pub(super) async fn has_update<R: Runtime>(window: &WebviewWindow<R>) -> Result<bool> {
        let (sender, receiver) = oneshot::channel();
        let owner = window.clone();
        // The Store wants to be asked on the window's own thread.
        window
            .run_on_main_thread(move || {
                let _ = sender.send(ask(&owner));
            })
            .map_err(other)?;
        let updates = receiver.await.map_err(other)??.await?;
        Ok(updates.Size()? > 0)
    }

    fn ask<R: Runtime>(window: &WebviewWindow<R>) -> Result<Updates> {
        let context = StoreContext::GetDefault()?;
        let owner = window.hwnd().map_err(other)?;
        // SAFETY: the handle belongs to a window of this thread.
        unsafe { context.cast::<IInitializeWithWindow>()?.Initialize(owner)? };
        context.GetAppAndOptionalStorePackageUpdatesAsync()
    }

    fn other(error: impl std::fmt::Display) -> Error {
        Error::new(windows::Win32::Foundation::E_FAIL, error.to_string())
    }
}
