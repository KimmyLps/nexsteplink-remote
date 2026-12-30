use crate::{
    domain::{
        ids::{ChatId, NoteId},
        notify::*,
        secret::Secret,
    },
    error::AppResult,
};
use async_trait::async_trait;

#[async_trait]
pub trait NoteRepository: Send + Sync {
    /// Newest first.
    async fn notes(&self) -> AppResult<Vec<Note>>;
    /// Also forgets the oldest ones.
    async fn add(&self, note: &Note) -> AppResult<()>;
    async fn set_unsent(&self, id: NoteId, unsent: &[Unsent]) -> AppResult<()>;
    async fn mark_seen(&self) -> AppResult<()>;
    async fn clear(&self) -> AppResult<()>;
    async fn chats(&self) -> AppResult<Vec<Chat>>;
    async fn save_chat(&self, chat: &Chat) -> AppResult<()>;
    async fn delete_chat(&self, id: ChatId) -> AppResult<()>;
}

/// Sends messages to the services that teams chat in.
#[async_trait]
pub trait ChatApi: Send + Sync {
    async fn send(
        &self,
        service: ChatService,
        secret: &Secret,
        place: Option<&str>,
        text: &ChatText,
    ) -> AppResult<()>;
    /// Asks Telegram who the bot is and where someone has spoken to it.
    async fn places(&self, token: &Secret) -> AppResult<ChatPlaces>;
}

pub struct ChatText {
    pub title: String,
    pub detail: String,
}

/// Notifications of the operating system.
pub trait DesktopNotices: Send + Sync {
    /// Whether the user is looking at something else.
    fn is_away(&self) -> bool;
    /// `open` runs when the user presses the notification. By then the app is in front.
    fn show(&self, title: &str, detail: &str, open: Box<dyn Fn() + Send + Sync>);
}
