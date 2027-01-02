//! Keeps notes under the bell and passes them on to the desktop and to team chats.

use crate::{
    application::{
        lifecycle::Lifecycle,
        ports::{ChatApi, ChatText, DesktopNotices, NoteRepository, SettingsRepository},
        use_cases::credentials::CredentialService,
    },
    domain::{
        ids::{ChatId, NoteId},
        notify::*,
        now_ms,
        secret::Secret,
    },
    error::{AppError, AppResult},
    events::{EventBody, EventBus},
};
use std::sync::Arc;

pub struct NotifyService {
    pub notes: Arc<dyn NoteRepository>,
    pub settings: Arc<dyn SettingsRepository>,
    pub credentials: Arc<CredentialService>,
    pub chats: Arc<dyn ChatApi>,
    pub desktop: Arc<dyn DesktopNotices>,
    pub events: Arc<dyn EventBus>,
    pub lifecycle: Lifecycle,
}

impl NotifyService {
    pub async fn load(&self) -> AppResult<Notices> {
        let chats = self.notes.chats().await?;
        Ok(Notices {
            notes: self.notes.notes().await?,
            chats: chats.into_iter().map(ChatView::from).collect(),
        })
    }

    /// Keeps a note and tells whoever wants to hear of it. Doesn't wait for the chats.
    pub async fn add(self: &Arc<Self>, input: NoteInput) -> AppResult<Note> {
        let input = input.validated()?;
        let note = Note {
            id: NoteId::new(),
            kind: input.kind,
            title: input.title.clone(),
            detail: input.detail.clone(),
            target: input.target.clone(),
            at: now_ms(),
            is_seen: false,
            unsent: Vec::new(),
        };
        self.notes.add(&note).await?;
        let settings = self.settings.load().await?.notify;
        if settings.desktop.contains(&note.kind) && (settings.is_always || self.desktop.is_away()) {
            self.show(&note.title, &note.detail, Some(note.id));
        }
        let mut chats = self.notes.chats().await?;
        chats.retain(|chat| chat.wants(&input));
        if !chats.is_empty() {
            let (service, id) = (Arc::clone(self), note.id);
            self.lifecycle.spawn(async move {
                service.pass_on(id, chats, input).await;
            });
        }
        Ok(note)
    }

    async fn pass_on(&self, id: NoteId, chats: Vec<Chat>, input: NoteInput) {
        let text = ChatText {
            title: input.title,
            detail: input.detail,
        };
        let mut unsent = Vec::new();
        for chat in chats {
            let sent = async {
                let secret = self.credentials.read(Some(&chat.secret_ref)).await?;
                let secret = secret.ok_or_else(|| AppError::not_found("token"))?;
                self.chats
                    .send(chat.service, &secret, chat.place.as_deref(), &text)
                    .await
            };
            if let Err(error) = sent.await {
                tracing::warn!(service = chat.service.as_str(), code = ?error.code, "a chat was not told");
                unsent.push(Unsent {
                    chat: chat.name,
                    reason: error.code.as_string(),
                });
            }
        }
        if unsent.is_empty() {
            return;
        }
        // The user may have cleared the list meanwhile.
        if self.notes.set_unsent(id, &unsent).await.is_ok() {
            self.events.publish(EventBody::NoteUnsent { id, unsent });
        }
    }

    fn show(&self, title: &str, detail: &str, id: Option<NoteId>) {
        let events = self.events.clone();
        self.desktop.show(
            title,
            detail,
            Box::new(move || {
                if let Some(id) = id {
                    events.publish(EventBody::NoteOpened { id });
                }
            }),
        );
    }

    /// Lets the user see what a notification of the system looks like.
    pub fn try_desktop(&self, title: &str, detail: &str) {
        self.show(title, detail, None);
    }

    /// Calls the user over when they are looking at something else. Leaves no note.
    pub fn call_over(&self, title: &str, detail: &str) {
        if self.desktop.is_away() {
            self.show(title, detail, None);
        }
    }

    pub async fn mark_seen(&self) -> AppResult<()> {
        self.notes.mark_seen().await
    }

    pub async fn clear(&self) -> AppResult<()> {
        self.notes.clear().await
    }

    /* Chats */

    async fn chat(&self, id: ChatId) -> AppResult<Chat> {
        let chats = self.notes.chats().await?;
        chats
            .into_iter()
            .find(|chat| chat.id == id)
            .ok_or_else(|| AppError::not_found("chat"))
    }

    pub async fn save_chat(&self, id: Option<ChatId>, input: ChatInput) -> AppResult<ChatView> {
        let input = input.validated()?;
        let old = match id {
            Some(id) => Some(self.chat(id).await?),
            None => None,
        };
        let secret_ref = match (&input.secret, &old) {
            (Some(secret), _) => self.credentials.keep("notify", secret).await?,
            (None, Some(old)) => old.secret_ref.clone(),
            (None, None) => return Err(AppError::validation("Enter the token or link.")),
        };
        let chat = Chat {
            id: id.unwrap_or_else(ChatId::new),
            service: input.service,
            name: input.name,
            place: input.place,
            place_name: input.place_name,
            is_production_only: input.is_production_only,
            kinds: input.kinds,
            secret_ref,
        };
        if let Err(error) = self.notes.save_chat(&chat).await {
            if input.secret.is_some() {
                self.credentials.discard(&chat.secret_ref).await;
            }
            return Err(error);
        }
        if let Some(old) = old
            && old.secret_ref != chat.secret_ref
        {
            self.credentials.discard(&old.secret_ref).await;
        }
        Ok(chat.into())
    }

    pub async fn delete_chat(&self, id: ChatId) -> AppResult<()> {
        let chat = self.chat(id).await?;
        self.notes.delete_chat(id).await?;
        self.credentials.discard(&chat.secret_ref).await;
        Ok(())
    }

    async fn secret(&self, id: Option<ChatId>, typed: Option<Secret>) -> AppResult<Secret> {
        if let Some(secret) = typed {
            return Ok(secret);
        }
        let missing = || AppError::validation("Enter the token or link.");
        let chat = self.chat(id.ok_or_else(missing)?).await?;
        let kept = self.credentials.read(Some(&chat.secret_ref)).await?;
        kept.ok_or_else(missing)
    }

    /// Sends one message before anything is saved.
    pub async fn try_chat(
        &self,
        id: Option<ChatId>,
        input: ChatInput,
        title: String,
        detail: String,
    ) -> AppResult<()> {
        let input = input.validated()?;
        let secret = self.secret(id, input.secret).await?;
        let text = ChatText { title, detail };
        self.chats
            .send(input.service, &secret, input.place.as_deref(), &text)
            .await
    }

    pub async fn places(&self, id: Option<ChatId>, token: Option<Secret>) -> AppResult<ChatPlaces> {
        let token = self.secret(id, token).await?;
        check_secret(ChatService::Telegram, token.expose())?;
        self.chats.places(&token).await
    }
}
