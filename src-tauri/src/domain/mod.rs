//! Entities, value objects and policies. No dependency on Tauri, SQLite, SSH or React.

pub mod backup;
pub mod config;
pub mod connection;
pub mod containers;
pub mod destination;
pub mod folder;
pub mod history;
pub mod host_trust;
pub mod ids;
pub mod image;
pub mod import;
pub mod kept;
pub mod login;
pub mod logs;
pub mod monitoring;
pub mod notify;
pub mod on_connect;
pub mod path;
pub mod rancher;
pub mod release;
pub mod release_file;
pub mod report;
pub mod round;
pub mod secret;
pub mod server;
pub mod session;
pub mod settings;
pub mod snippet;
pub mod sync;
pub mod transfer;
pub mod tunnel;
pub mod vpn;
pub mod workspace;

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// Declares an enum stored in SQLite as text, with one spelling for storage and IPC.
macro_rules! text_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, ts_rs::TS)]
        #[ts(export)]
        pub enum $name { $(#[serde(rename = $text)] $variant),+ }

        impl $name {
            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $text),+ }
            }

            pub fn parse(text: &str) -> Option<Self> {
                match text { $($text => Some(Self::$variant),)+ _ => None }
            }
        }
    };
}
pub(crate) use text_enum;

/// Trims `value` and checks it is present, printable and at most `max` characters.
pub(crate) fn required_text(
    label: &str,
    value: &str,
    max: usize,
) -> crate::error::AppResult<String> {
    use crate::error::AppError;
    let value = value.trim();
    if value.is_empty() {
        return Err(AppError::validation(format!("{label} is required.")));
    }
    if value.chars().count() > max {
        return Err(AppError::validation(format!(
            "{label} must be {max} characters or fewer."
        )));
    }
    if value.chars().any(char::is_control) {
        return Err(AppError::validation(format!(
            "{label} contains characters that can't be used."
        )));
    }
    Ok(value.to_owned())
}
