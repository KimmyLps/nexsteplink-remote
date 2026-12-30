use super::{ids::SnippetId, required_text};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, TS, Deserialize)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Snippet {
    pub id: SnippetId,
    #[serde(flatten)]
    pub content: SnippetInput,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SnippetInput {
    pub name: String,
    pub description: Option<String>,
    pub command_text: String,
    pub category: Option<String>,
    pub is_favorite: bool,
}

impl SnippetInput {
    pub fn validated(mut self) -> AppResult<Self> {
        self.name = required_text("Name", &self.name, 120)?;
        if self.command_text.trim().is_empty() {
            return Err(AppError::validation("Command is required."));
        }
        if self.command_text.len() > 16 * 1024 {
            return Err(AppError::validation("Command must be 16 KB or smaller."));
        }
        // Escape sequences could break out of bracketed paste and run on their own.
        if self
            .command_text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        {
            return Err(AppError::validation(
                "Command contains control characters that can't be used.",
            ));
        }
        let optional = |label: &str, value: Option<String>, max| match value {
            Some(text) if !text.trim().is_empty() => required_text(label, &text, max).map(Some),
            _ => Ok(None),
        };
        self.description = optional("Description", self.description, 500)?;
        self.category = optional("Category", self.category, 60)?;
        Ok(self)
    }
}
