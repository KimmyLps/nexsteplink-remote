//! Commands a server's terminals run by themselves once connected.

use super::ids::ServerId;
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const MAX_COMMANDS: usize = 20;
const MAX_COMMAND_BYTES: usize = 4096;

/// The UI types each command after the prompt returns, so the user sees all of them and can stop
/// the rest. Nothing here runs unless the user wrote or accepted it for this server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OnConnect {
    pub server_id: ServerId,
    pub commands: Vec<String>,
    pub after_reconnect: bool,
    pub in_splits: bool,
}

impl OnConnect {
    pub fn validated(mut self) -> AppResult<Self> {
        self.commands = validated_commands(self.commands)?;
        Ok(self)
    }
}

/// Trims, drops empty lines and refuses anything that isn't one plain line.
pub fn validated_commands(commands: Vec<String>) -> AppResult<Vec<String>> {
    let commands: Vec<String> = commands
        .into_iter()
        .map(|command| command.trim().to_owned())
        .filter(|command| !command.is_empty())
        .collect();
    if commands.len() > MAX_COMMANDS {
        return Err(AppError::validation(format!(
            "A server can run up to {MAX_COMMANDS} commands on connecting."
        )));
    }
    for command in &commands {
        if command.len() > MAX_COMMAND_BYTES {
            return Err(AppError::validation(
                "Each command must be 4 KB or smaller.",
            ));
        }
        // A line break would run a second command before the first one's prompt is back.
        if command.chars().any(char::is_control) {
            return Err(AppError::validation(
                "Each command must be one line without control characters.",
            ));
        }
    }
    Ok(commands)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_single_plain_lines() {
        let valid = validated_commands(vec![" cd /srv/shop ".into(), "  ".into(), "ls".into()]);
        assert_eq!(valid.unwrap(), ["cd /srv/shop", "ls"]);
        for bad in ["a\nb", "a\rb", "\u{1b}[31m", "a\tb"] {
            assert!(validated_commands(vec![bad.into()]).is_err(), "{bad:?}");
        }
        assert!(validated_commands(vec!["x".into(); MAX_COMMANDS + 1]).is_err());
        assert!(validated_commands(vec!["x".repeat(5000)]).is_err());
    }
}
