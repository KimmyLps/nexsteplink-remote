use super::{destination::BrowserKind, notify::NotifySettings};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Accent {
    Teal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Language {
    Th,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum Density {
    Cozy,
    Compact,
}

/// The interface's typeface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum AppFont {
    /// The terminal font, everywhere.
    Developer,
    Standard,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AppearanceSettings {
    pub language: Language,
    pub density: Density,
    pub font: AppFont,
    pub theme: Theme,
    pub accent: Accent,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            language: Language::Th,
            density: Density::Cozy,
            font: AppFont::Developer,
            theme: Theme::System,
            accent: Accent::Teal,
        }
    }
}

/// The terminal's colours. The interface holds the colours themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum TerminalTheme {
    /// Follows the app's light or dark theme.
    Nex,
    Tokyo,
    Mocha,
    Dracula,
    Nord,
    Gruvbox,
    Rose,
    OneDark,
    Github,
    Forest,
    Latte,
    Solar,
}

/// How the server's own prompt is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum PromptStyle {
    Ribbon,
    Pills,
    Plain,
    /// As the server sends it.
    Raw,
}

/// Which shells are asked to say whether a command worked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum CommandResults {
    Off,
    /// This computer's own shell.
    Local,
    /// Servers too, by typing one line after connecting.
    All,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TerminalSettings {
    pub font_size: u16,
    pub font_family: String,
    pub cursor_blink: bool,
    pub scrollback: u32,
    /// Colours the parts of a command while it is typed.
    pub color_commands: bool,
    /// Offers the rest of a command used before.
    pub suggest_commands: bool,
    pub theme: TerminalTheme,
    pub prompt_style: PromptStyle,
    /// How long each command took, and when it ran.
    pub show_times: bool,
    /// The git branch of the current folder.
    pub show_branch: bool,
    pub command_results: CommandResults,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            font_size: 13,
            font_family: "JetBrains Mono".into(),
            cursor_blink: true,
            scrollback: 5000,
            color_commands: true,
            suggest_commands: true,
            theme: TerminalTheme::Nex,
            prompt_style: PromptStyle::Ribbon,
            show_times: true,
            show_branch: true,
            command_results: CommandResults::Local,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ConnectionSettings {
    pub default_port: u16,
    pub connect_timeout: u32,
}

impl Default for ConnectionSettings {
    fn default() -> Self {
        Self {
            default_port: 22,
            connect_timeout: 15,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SecuritySettings {
    pub verify_host_key: bool,
    pub remember_credentials: bool,
}

impl Default for SecuritySettings {
    fn default() -> Self {
        Self {
            verify_host_key: true,
            remember_credentials: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct HistorySettings {
    pub retention_days: u32,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self { retention_days: 30 }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppSettings {
    pub appearance: AppearanceSettings,
    pub terminal: TerminalSettings,
    pub connection: ConnectionSettings,
    pub security: SecuritySettings,
    pub history: HistorySettings,
    #[serde(default)]
    pub notify: NotifySettings,
    /// Opens the websites behind a VPN. `None` until the user has picked one.
    #[serde(default)]
    pub vpn_browser: Option<BrowserKind>,
}

/// Whether a font name can go into a style sheet as it is.
pub fn is_font_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= 80
        && !name.contains(['"', '\'', ';', '{', '}', '\\'])
        && !name.contains(char::is_control)
}

impl AppSettings {
    pub fn validated(mut self) -> AppResult<Self> {
        let family = super::required_text("Terminal font", &self.terminal.font_family, 80)?;
        if !is_font_name(&family) {
            return Err(AppError::validation(
                "Enter a font name without quotes or symbols.",
            ));
        }
        self.terminal.font_family = family;
        let in_range = [
            ("Font size", self.terminal.font_size as u32, 8, 32),
            ("Scrollback", self.terminal.scrollback, 0, 50_000),
            (
                "Default port",
                self.connection.default_port as u32,
                1,
                65_535,
            ),
            (
                "Connection timeout",
                self.connection.connect_timeout,
                1,
                300,
            ),
            ("Disk limit", self.notify.disk_limit as u32, 50, 99),
            ("History retention", self.history.retention_days, 1, 3650),
        ];
        for (label, value, min, max) in in_range {
            if !(min..=max).contains(&value) {
                return Err(AppError::validation(format!(
                    "{label} must be between {min} and {max}."
                )));
            }
        }
        if !self.security.verify_host_key {
            return Err(AppError::validation(
                "Host key verification can't be turned off.",
            ));
        }
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_verification_is_mandatory() {
        assert!(AppSettings::default().validated().is_ok());
        let mut settings = AppSettings::default();
        settings.security.verify_host_key = false;
        assert!(settings.validated().is_err());
    }

    #[test]
    fn settings_saved_before_fonts_could_be_chosen_get_the_developer_look() {
        let saved = r#"{"language":"en","density":"compact","theme":"dark","accent":"teal"}"#;
        let appearance: AppearanceSettings = serde_json::from_str(saved).unwrap();
        assert_eq!(appearance.font, AppFont::Developer);
        assert_eq!(appearance.theme, Theme::Dark);
    }
}
