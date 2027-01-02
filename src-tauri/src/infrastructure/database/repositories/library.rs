use super::{get, parse, parse_optional, require_change};
use crate::{
    application::ports::{SettingsRepository, SnippetRepository, WorkspaceRepository},
    domain::{
        ids::{ServerId, SnippetId, TabId},
        now_ms,
        settings::AppSettings,
        snippet::{Snippet, SnippetInput},
        workspace::{DEFAULT_WORKSPACE_ID, TabType, WorkspaceTab},
    },
    error::{AppError, AppResult},
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use serde::{Serialize, de::DeserializeOwned};
use sqlx::{Executor, Sqlite, SqlitePool, Transaction};

pub struct SqliteSnippets(pub SqlitePool);

#[async_trait]
impl SnippetRepository for SqliteSnippets {
    async fn list(&self) -> AppResult<Vec<Snippet>> {
        let rows = sqlx::query(
            "SELECT * FROM command_snippets ORDER BY is_favorite DESC, name COLLATE NOCASE, id",
        )
        .fetch_all(&self.0)
        .await
        .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(Snippet {
                    id: parse(row, "id", |id| SnippetId::parse(id).ok())?,
                    content: SnippetInput {
                        name: get(row, "name")?,
                        description: get(row, "description")?,
                        command_text: get(row, "command_text")?,
                        category: get(row, "category")?,
                        is_favorite: get(row, "is_favorite")?,
                    },
                })
            })
            .collect()
    }

    async fn save(&self, snippet: &Snippet) -> AppResult<()> {
        write_snippet(&self.0, snippet).await
    }

    async fn delete(&self, id: SnippetId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM command_snippets WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "snippet")
    }
}

pub struct SqliteWorkspace(pub SqlitePool);

#[async_trait]
impl WorkspaceRepository for SqliteWorkspace {
    async fn load_tabs(&self) -> AppResult<Vec<WorkspaceTab>> {
        let rows = sqlx::query(
            "SELECT * FROM workspace_tabs WHERE workspace_id = ? ORDER BY sort_order, id",
        )
        .bind(DEFAULT_WORKSPACE_ID)
        .fetch_all(&self.0)
        .await
        .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(WorkspaceTab {
                    id: parse(row, "id", |id| TabId::parse(id).ok())?,
                    server_id: parse_optional(row, "server_id", |id| ServerId::parse(id).ok())?,
                    tab_type: parse(row, "tab_type", TabType::parse)?,
                    title: get(row, "title")?,
                    // Layout is a convenience: an unreadable config falls back to the default.
                    config: serde_json::from_str(get(row, "config_json")?).unwrap_or_default(),
                })
            })
            .collect()
    }

    async fn save_tabs(&self, tabs: &[WorkspaceTab]) -> AppResult<()> {
        let now = now_ms();
        let mut tx = self.0.begin().await.map_err(db_error)?;
        sqlx::query("DELETE FROM workspace_tabs WHERE workspace_id = ?")
            .bind(DEFAULT_WORKSPACE_ID)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        for (order, tab) in tabs.iter().enumerate() {
            sqlx::query(
                "INSERT INTO workspace_tabs (id, workspace_id, server_id, tab_type, title, sort_order, config_json,
                    created_at, updated_at)
                 VALUES (?, ?, (SELECT id FROM servers WHERE id = ?), ?, ?, ?, ?, ?, ?)",
            )
            .bind(tab.id.to_string())
            .bind(DEFAULT_WORKSPACE_ID)
            .bind(tab.server_id.map(|id| id.to_string()))
            .bind(tab.tab_type.as_str())
            .bind(&tab.title)
            .bind(order as i64)
            .bind(serde_json::to_string(&tab.config).map_err(|_| AppError::internal())?)
            .bind(now)
            .bind(now)
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        }
        tx.commit().await.map_err(db_error)
    }
}

pub struct SqliteSettings(pub SqlitePool);

impl SqliteSettings {
    /// A missing or unreadable section falls back to its defaults, so settings never block startup.
    async fn section<T: DeserializeOwned + Default>(&self, key: &str) -> AppResult<T> {
        let json: Option<String> =
            sqlx::query_scalar("SELECT value_json FROM app_settings WHERE key = ?")
                .bind(key)
                .fetch_optional(&self.0)
                .await
                .map_err(db_error)?;
        Ok(json
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default())
    }
}

pub(super) async fn put(
    tx: &mut Transaction<'_, Sqlite>,
    key: &str,
    value: &impl Serialize,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO app_settings (key, value_json, updated_at) VALUES (?, ?, ?)
         ON CONFLICT (key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
    )
    .bind(key)
    .bind(serde_json::to_string(value).map_err(|_| AppError::internal())?)
    .bind(now_ms())
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    Ok(())
}

#[async_trait]
impl SettingsRepository for SqliteSettings {
    async fn load(&self) -> AppResult<AppSettings> {
        let settings = AppSettings {
            appearance: self.section("appearance").await?,
            terminal: self.section("terminal").await?,
            connection: self.section("connection").await?,
            security: self.section("security").await?,
            history: self.section("history").await?,
            notify: self.section("notify").await?,
            vpn_browser: self.section("vpnBrowser").await?,
        };
        Ok(settings.validated().unwrap_or_default())
    }

    async fn save(&self, settings: &AppSettings) -> AppResult<()> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        put(&mut tx, "appearance", &settings.appearance).await?;
        put(&mut tx, "terminal", &settings.terminal).await?;
        put(&mut tx, "connection", &settings.connection).await?;
        put(&mut tx, "security", &settings.security).await?;
        put(&mut tx, "history", &settings.history).await?;
        put(&mut tx, "notify", &settings.notify).await?;
        put(&mut tx, "vpnBrowser", &settings.vpn_browser).await?;
        tx.commit().await.map_err(db_error)
    }
}

pub(super) async fn write_snippet(
    executor: impl Executor<'_, Database = Sqlite>,
    snippet: &Snippet,
) -> AppResult<()> {
    let (now, content) = (now_ms(), &snippet.content);
    sqlx::query(
        "INSERT INTO command_snippets (id, name, description, command_text, category, is_favorite,
            created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, description = excluded.description,
            command_text = excluded.command_text, category = excluded.category,
            is_favorite = excluded.is_favorite, updated_at = excluded.updated_at",
    )
    .bind(snippet.id.to_string())
    .bind(&content.name)
    .bind(&content.description)
    .bind(&content.command_text)
    .bind(&content.category)
    .bind(content.is_favorite)
    .bind(now)
    .bind(now)
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}
