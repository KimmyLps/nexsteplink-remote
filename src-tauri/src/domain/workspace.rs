use super::{
    ids::{ServerId, TabId},
    required_text, text_enum,
};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const DEFAULT_WORKSPACE_ID: &str = "00000000-0000-4000-8000-000000000001";
const MAX_TABS: usize = 64;

text_enum!(TabType {
    Terminal => "terminal",
    Sftp => "sftp",
    LocalTerminal => "local_terminal",
});

/// A tab as it survives a restart: a disconnected placeholder, never a live session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkspaceTab {
    pub id: TabId,
    pub server_id: Option<ServerId>,
    pub tab_type: TabType,
    pub title: String,
    pub config: TabConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export)]
pub struct TabConfig {
    pub version: u32,
    /// Last folder shown in a files tab.
    pub path: Option<String>,
}

impl Default for TabConfig {
    fn default() -> Self {
        Self {
            version: 1,
            path: None,
        }
    }
}

pub fn validate_tabs(tabs: Vec<WorkspaceTab>) -> AppResult<Vec<WorkspaceTab>> {
    if tabs.len() > MAX_TABS {
        return Err(AppError::validation(format!(
            "A workspace can hold {MAX_TABS} tabs."
        )));
    }
    tabs.into_iter()
        .map(|mut tab| {
            tab.title = required_text("Tab title", &tab.title, 120)?;
            if tab.config.version != 1
                || tab
                    .config
                    .path
                    .as_ref()
                    .is_some_and(|path| path.len() > 4096)
            {
                return Err(AppError::validation("Invalid tab."));
            }
            Ok(tab)
        })
        .collect()
}
