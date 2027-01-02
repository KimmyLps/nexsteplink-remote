use super::Core;
use crate::{
    domain::{
        ids::ChatId,
        notify::{ChatInput, ChatPlaces, ChatView, Note, NoteInput, Notices},
        secret::Secret,
    },
    error::AppResult,
};

#[tauri::command]
pub async fn notes_load(core: Core<'_>) -> AppResult<Notices> {
    core.notify.load().await
}

#[tauri::command]
pub async fn note_add(core: Core<'_>, note: NoteInput) -> AppResult<Note> {
    core.notify.add(note).await
}

#[tauri::command]
pub async fn notes_seen(core: Core<'_>) -> AppResult<()> {
    core.notify.mark_seen().await
}

#[tauri::command]
pub async fn notes_clear(core: Core<'_>) -> AppResult<()> {
    core.notify.clear().await
}

/// Shows an example the way the operating system shows it.
#[tauri::command]
pub async fn notice_try(core: Core<'_>, title: String, detail: String) -> AppResult<()> {
    core.notify.try_desktop(&title, &detail);
    Ok(())
}

/// Calls the user over when they are looking at something else.
#[tauri::command]
pub async fn notice_call(core: Core<'_>, title: String, detail: String) -> AppResult<()> {
    core.notify.call_over(&title, &detail);
    Ok(())
}

#[tauri::command]
pub async fn chat_save(
    core: Core<'_>,
    id: Option<ChatId>,
    input: ChatInput,
) -> AppResult<ChatView> {
    core.notify.save_chat(id, input).await
}

#[tauri::command]
pub async fn chat_delete(core: Core<'_>, id: ChatId) -> AppResult<()> {
    core.notify.delete_chat(id).await
}

#[tauri::command]
pub async fn chat_try(
    core: Core<'_>,
    id: Option<ChatId>,
    input: ChatInput,
    title: String,
    detail: String,
) -> AppResult<()> {
    core.notify.try_chat(id, input, title, detail).await
}

/// The groups that a Telegram bot has been added to.
#[tauri::command]
pub async fn chat_places(
    core: Core<'_>,
    id: Option<ChatId>,
    token: Option<Secret>,
) -> AppResult<ChatPlaces> {
    core.notify.places(id, token).await
}
