//! Snippets, settings, workspace layout and history.

use crate::{
    application::ports::{
        HistoryRepository, MonitoringRepository, OnConnectRepository, SettingsRepository,
        SnippetRepository, TransferRepository, WorkspaceRepository,
    },
    domain::{
        history::{Activity, HistoryEntry},
        ids::SnippetId,
        monitoring::MonitoringPreference,
        now_ms,
        on_connect::OnConnect,
        settings::AppSettings,
        snippet::{Snippet, SnippetInput},
        workspace::{WorkspaceTab, validate_tabs},
    },
    error::AppResult,
};
use std::sync::Arc;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

pub struct LibraryService {
    pub snippets: Arc<dyn SnippetRepository>,
    pub settings: Arc<dyn SettingsRepository>,
    pub workspace: Arc<dyn WorkspaceRepository>,
    pub history: Arc<dyn HistoryRepository>,
    pub transfers: Arc<dyn TransferRepository>,
    pub monitoring: Arc<dyn MonitoringRepository>,
    pub on_connect: Arc<dyn OnConnectRepository>,
}

impl LibraryService {
    pub async fn snippets(&self) -> AppResult<Vec<Snippet>> {
        self.snippets.list().await
    }

    pub async fn save_snippet(
        &self,
        id: Option<SnippetId>,
        input: SnippetInput,
    ) -> AppResult<Snippet> {
        let snippet = Snippet {
            id: id.unwrap_or_else(SnippetId::new),
            content: input.validated()?,
        };
        self.snippets.save(&snippet).await?;
        Ok(snippet)
    }

    pub async fn delete_snippet(&self, id: SnippetId) -> AppResult<()> {
        self.snippets.delete(id).await
    }

    pub async fn load_settings(&self) -> AppResult<AppSettings> {
        self.settings.load().await
    }

    pub async fn save_settings(&self, settings: AppSettings) -> AppResult<AppSettings> {
        let settings = settings.validated()?;
        self.settings.save(&settings).await?;
        self.prune(&settings).await?;
        Ok(settings)
    }

    pub async fn monitoring(&self) -> AppResult<Vec<MonitoringPreference>> {
        self.monitoring.list().await
    }

    pub async fn save_monitoring(&self, preference: MonitoringPreference) -> AppResult<()> {
        self.monitoring.save(&preference.validated()?).await
    }

    pub async fn on_connect(&self) -> AppResult<Vec<OnConnect>> {
        self.on_connect.list().await
    }

    pub async fn save_on_connect(&self, value: OnConnect) -> AppResult<OnConnect> {
        let value = value.validated()?;
        self.on_connect.save(&value).await?;
        Ok(value)
    }

    pub async fn load_tabs(&self) -> AppResult<Vec<WorkspaceTab>> {
        self.workspace.load_tabs().await
    }

    pub async fn save_tabs(&self, tabs: Vec<WorkspaceTab>) -> AppResult<()> {
        self.workspace.save_tabs(&validate_tabs(tabs)?).await
    }

    pub async fn history(&self, before: Option<i64>) -> AppResult<Vec<HistoryEntry>> {
        self.history.list(before, 100).await
    }

    /// Attempts from the last 30 days, newest first.
    pub async fn activity(&self) -> AppResult<Vec<Activity>> {
        self.history
            .activity(now_ms() - 30 * 24 * 60 * 60 * 1000)
            .await
    }

    pub async fn clear_history(&self) -> AppResult<()> {
        self.history.clear().await
    }

    /// Startup housekeeping: settles rows left by a crash and applies retention.
    pub async fn tidy(&self) -> AppResult<()> {
        self.history.close_abandoned().await?;
        self.transfers.fail_abandoned(now_ms()).await?;
        self.prune(&self.settings.load().await?).await
    }

    async fn prune(&self, settings: &AppSettings) -> AppResult<()> {
        let before = now_ms() - i64::from(settings.history.retention_days) * DAY_MS;
        self.history.prune(before).await?;
        self.transfers.prune(before).await
    }
}
