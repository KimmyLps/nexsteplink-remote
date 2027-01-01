//! The desktop shell's side of the contract in `docs/specs/06-IPC-Contract-Specification.md`.
//! Commands only translate; every rule lives in the use cases.

mod catalog;
mod configs;
mod connection;
mod data;
mod dialogs;
mod edits;
mod files;
mod imports;
mod logs;
mod monitoring;
mod notify;
mod rancher;
mod releases;
mod sync;
mod terminal;
mod title_bar;
mod tunnels;
mod updates;

use crate::{app::AppState, events::Subscription};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Runtime, ipc::Invoke};

type Core<'a> = tauri::State<'a, Arc<AppState>>;

/// The only event name the UI listens to. Event types travel inside the payload.
pub const EVENT: &str = "app-event";

pub fn handler<R: Runtime>() -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![
        catalog::catalog_load,
        catalog::server_create,
        catalog::server_update,
        catalog::server_delete,
        catalog::server_place,
        catalog::group_create,
        catalog::group_update,
        catalog::group_delete,
        catalog::group_restore,
        catalog::tag_create,
        catalog::tag_update,
        catalog::tag_delete,
        catalog::tag_restore,
        catalog::tag_assign,
        catalog::identity_pick,
        catalog::vault_check,
        connection::connection_cancel,
        connection::auth_prompt_respond,
        connection::host_key_trust,
        connection::host_key_list,
        connection::host_key_revoke,
        connection::host_key_delete,
        terminal::terminal_open,
        terminal::terminal_open_again,
        terminal::terminal_end,
        terminal::kept_check,
        terminal::kept_list,
        terminal::kept_servers,
        terminal::kept_mark,
        terminal::kept_stop,
        terminal::local_terminal_open,
        terminal::pod_terminal_open,
        terminal::terminal_write,
        terminal::terminal_ack,
        terminal::terminal_resize,
        terminal::terminal_folder,
        terminal::terminal_close,
        files::files_open,
        files::files_close,
        files::files_list,
        files::files_mkdir,
        files::files_rename,
        files::files_delete,
        edits::edit_open,
        edits::edit_save,
        edits::edit_version,
        edits::edit_unsaved,
        edits::nginx_check,
        edits::nginx_reload,
        files::local_folder_pick,
        files::local_folder_list,
        files::transfer_upload,
        files::transfer_download,
        files::transfer_resolve,
        files::transfer_pause,
        files::transfer_cancel,
        files::transfer_list,
        files::transfer_clear,
        monitoring::monitoring_load,
        monitoring::monitoring_save,
        monitoring::monitor_open,
        monitoring::monitor_read,
        monitoring::monitor_close,
        monitoring::docker_read,
        monitoring::docker_stats,
        monitoring::docker_disk_use,
        monitoring::docker_logs,
        monitoring::docker_control,
        data::snippet_list,
        data::snippet_create,
        data::snippet_update,
        data::snippet_delete,
        data::workspace_load,
        data::workspace_save,
        data::settings_load,
        data::settings_save,
        data::font_list,
        imports::import_sources,
        imports::import_read,
        imports::import_pick,
        imports::import_add,
        data::on_connect_list,
        data::on_connect_save,
        tunnels::tunnel_list,
        tunnels::tunnel_save,
        tunnels::tunnel_delete,
        tunnels::tunnel_start,
        tunnels::tunnel_stop,
        tunnels::tunnel_statuses,
        sync::sync_list,
        sync::sync_save,
        sync::sync_delete,
        sync::sync_compare,
        sync::sync_run,
        sync::sync_cancel,
        sync::sync_close,
        sync::sync_runs,
        releases::release_list,
        releases::release_save,
        releases::release_accept,
        releases::release_delete,
        releases::release_history,
        releases::release_tags,
        releases::release_images,
        releases::release_connect,
        releases::release_start,
        releases::release_proceed,
        releases::release_go_on,
        releases::release_stop,
        releases::release_retry,
        releases::release_close,
        releases::release_answer,
        releases::release_logins,
        releases::release_login_forget,
        releases::release_runs,
        releases::release_output,
        releases::release_plan_back,
        releases::release_go_back,
        releases::release_export,
        releases::release_import,
        logs::logs_sets,
        logs::logs_set_save,
        logs::logs_set_delete,
        logs::logs_show,
        logs::logs_close,
        logs::logs_retry,
        logs::logs_answer,
        logs::logs_query,
        logs::logs_around,
        logs::logs_export,
        releases::round_get,
        releases::round_start,
        releases::round_proceed,
        releases::round_halt,
        releases::round_carry_on,
        releases::round_close,
        releases::round_plan_back,
        releases::round_go_back,
        rancher::rancher_list,
        rancher::rancher_connect,
        rancher::rancher_delete,
        rancher::rancher_clusters,
        rancher::rancher_load,
        rancher::rancher_mark,
        rancher::workload_detail,
        rancher::workload_log,
        rancher::workload_change,
        configs::config_compare,
        configs::config_keep,
        rancher::rollout_list,
        rancher::rollout_dismiss,
        data::history_list,
        data::history_activity,
        data::history_clear,
        terminal::session_list,
        data::backup_create,
        data::backup_restore,
        data::move_holds,
        data::move_export,
        data::move_choose,
        data::move_open,
        data::move_preview,
        data::move_import,
        data::move_undo,
        data::move_close,
        data::app_restart,
        notify::notes_load,
        notify::note_add,
        notify::notes_seen,
        notify::notes_clear,
        notify::notice_try,
        notify::chat_save,
        notify::chat_delete,
        notify::chat_try,
        notify::chat_places,
        updates::update_check,
        updates::update_open,
        title_bar::title_button_area,
    ]
}

/// Passes core events to the UI until the core goes away.
pub async fn forward_events<R: Runtime>(app: AppHandle<R>, mut events: Subscription) {
    while let Some(event) = events.next().await {
        if let Err(error) = app.emit(EVENT, event) {
            tracing::warn!(%error, "an event did not reach the window");
        }
    }
}
