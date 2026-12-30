use super::{get, parse, require_change};
use crate::{
    application::ports::NoteRepository,
    domain::{
        ids::{ChatId, NoteId},
        notify::*,
        now_ms,
    },
    error::{AppError, AppResult},
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use serde::Serialize;
use sqlx::{Executor, Sqlite, SqlitePool, sqlite::SqliteRow};

/// Enough to look back over a few days.
const MOST_NOTES: i64 = 100;

pub struct SqliteNotes(pub SqlitePool);

fn json(value: &impl Serialize) -> AppResult<String> {
    serde_json::to_string(value).map_err(|_| AppError::internal())
}

fn chat(row: &SqliteRow) -> AppResult<Chat> {
    Ok(Chat {
        id: parse(row, "id", |id| ChatId::parse(id).ok())?,
        service: parse(row, "service", ChatService::parse)?,
        name: get(row, "name")?,
        place: get(row, "place")?,
        place_name: get(row, "place_name")?,
        is_production_only: get(row, "is_production_only")?,
        kinds: parse(row, "kinds_json", |text| serde_json::from_str(text).ok())?,
        secret_ref: get(row, "secret_ref")?,
    })
}

#[async_trait]
impl NoteRepository for SqliteNotes {
    async fn notes(&self) -> AppResult<Vec<Note>> {
        let rows = sqlx::query("SELECT * FROM notes ORDER BY created_at DESC, rowid DESC")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(Note {
                    id: parse(row, "id", |id| NoteId::parse(id).ok())?,
                    kind: parse(row, "kind", NoteKind::parse)?,
                    title: get(row, "title")?,
                    detail: get(row, "detail")?,
                    target: parse(row, "target_json", |text| serde_json::from_str(text).ok())?,
                    at: get(row, "created_at")?,
                    is_seen: get(row, "is_seen")?,
                    unsent: parse(row, "unsent_json", |text| serde_json::from_str(text).ok())?,
                })
            })
            .collect()
    }

    async fn add(&self, note: &Note) -> AppResult<()> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        sqlx::query(
            "INSERT INTO notes (id, kind, title, detail, target_json, created_at)
             VALUES (?, ?, ?, ?, ?, ?)",
        )
        .bind(note.id.to_string())
        .bind(note.kind.as_str())
        .bind(&note.title)
        .bind(&note.detail)
        .bind(json(&note.target)?)
        .bind(note.at)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        sqlx::query(
            "DELETE FROM notes WHERE id NOT IN
                (SELECT id FROM notes ORDER BY created_at DESC, rowid DESC LIMIT ?)",
        )
        .bind(MOST_NOTES)
        .execute(&mut *tx)
        .await
        .map_err(db_error)?;
        tx.commit().await.map_err(db_error)
    }

    async fn set_unsent(&self, id: NoteId, unsent: &[Unsent]) -> AppResult<()> {
        let result = sqlx::query("UPDATE notes SET unsent_json = ?, is_seen = 0 WHERE id = ?")
            .bind(json(&unsent)?)
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "note")
    }

    async fn mark_seen(&self) -> AppResult<()> {
        sqlx::query("UPDATE notes SET is_seen = 1 WHERE is_seen = 0")
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn clear(&self) -> AppResult<()> {
        sqlx::query("DELETE FROM notes")
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn chats(&self) -> AppResult<Vec<Chat>> {
        let rows = sqlx::query("SELECT * FROM chats ORDER BY created_at, rowid")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter().map(chat).collect()
    }

    async fn save_chat(&self, chat: &Chat) -> AppResult<()> {
        write_chat(&self.0, chat).await
    }

    async fn delete_chat(&self, id: ChatId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM chats WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "chat")
    }
}

pub(super) async fn write_chat(
    executor: impl Executor<'_, Database = Sqlite>,
    chat: &Chat,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO chats (id, service, name, place, place_name, is_production_only,
            kinds_json, secret_ref, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET service = excluded.service, name = excluded.name,
            place = excluded.place, place_name = excluded.place_name,
            is_production_only = excluded.is_production_only,
            kinds_json = excluded.kinds_json, secret_ref = excluded.secret_ref",
    )
    .bind(chat.id.to_string())
    .bind(chat.service.as_str())
    .bind(&chat.name)
    .bind(&chat.place)
    .bind(&chat.place_name)
    .bind(chat.is_production_only)
    .bind(json(&chat.kinds)?)
    .bind(&chat.secret_ref)
    .bind(now_ms())
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}
