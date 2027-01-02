use super::Core;
use crate::{
    domain::{
        destination::*,
        ids::{DestinationId, RancherId},
    },
    error::AppResult,
};

#[tauri::command]
pub async fn destination_list(core: Core<'_>) -> AppResult<Vec<Destination>> {
    core.destinations.list().await
}

#[tauri::command]
pub fn destination_statuses(core: Core<'_>) -> Vec<DestinationStatus> {
    core.destinations.statuses()
}

/// An id that isn't there any more brings that destination back.
#[tauri::command]
pub async fn destination_save(
    core: Core<'_>,
    id: Option<DestinationId>,
    input: DestinationInput,
) -> AppResult<Destination> {
    core.destinations.save(id, input).await
}

#[tauri::command]
pub async fn destination_delete(core: Core<'_>, id: DestinationId) -> AppResult<()> {
    core.destinations.delete(id).await
}

/// Tries again to get a port that another program held.
#[tauri::command]
pub async fn destination_retry(core: Core<'_>, id: DestinationId) -> AppResult<()> {
    core.destinations.retry(id).await
}

/// A free port on this computer to use instead of `port`.
#[tauri::command]
pub async fn destination_port(
    core: Core<'_>,
    port: u16,
    except: Option<DestinationId>,
) -> AppResult<u16> {
    core.destinations.suggest_port(port, except).await
}

#[tauri::command]
pub async fn destination_test(core: Core<'_>, id: DestinationId) -> AppResult<DestinationTest> {
    core.destinations.test(id).await
}

/// Opens a website in a window of its own. Waits for the VPN, and for the user to sign in to it.
#[tauri::command]
pub async fn destination_open(
    core: Core<'_>,
    id: DestinationId,
    browser: Option<BrowserKind>,
) -> AppResult<()> {
    core.browsing.open_destination(id, browser).await
}

#[tauri::command]
pub async fn rancher_page_open(
    core: Core<'_>,
    id: RancherId,
    browser: Option<BrowserKind>,
) -> AppResult<()> {
    core.browsing.open_rancher(id, browser).await
}

#[tauri::command]
pub async fn browser_list(core: Core<'_>) -> AppResult<Vec<BrowserKind>> {
    Ok(core.browsing.installed().await)
}

#[tauri::command]
pub fn browser_windows(core: Core<'_>) -> Vec<BrowserWindow> {
    core.browsing.windows()
}
