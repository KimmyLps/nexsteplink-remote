//! What the user is told about, and the team chats that hear about it too.
//!
//! The UI words every note, since it knows the language. Nothing here holds logs, passwords or
//! server addresses.

use super::{
    ids::{ChatId, NoteId, ServerId, TrackId},
    required_text,
    secret::Secret,
    text_enum,
};
use crate::error::{AppError, AppResult, ErrorCode};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

text_enum!(
    /// Things worth telling, in the order of the settings page.
    NoteKind {
        Built => "built",
        Ask => "ask",
        Done => "done",
        Fail => "fail",
        Sick => "sick",
        Disk => "disk",
        Drop => "drop",
    }
);

text_enum!(
    ChatService {
        Line => "line",
        Teams => "teams",
        Slack => "slack",
        Discord => "discord",
        Telegram => "telegram",
    }
);

/// What opens when the user presses a note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum NoteTarget {
    Release {
        track_id: TrackId,
    },
    Round,
    Server {
        server_id: ServerId,
    },
    /// Work that was left on a server.
    Work {
        server_id: ServerId,
    },
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoteInput {
    pub kind: NoteKind,
    pub title: String,
    pub detail: String,
    pub target: NoteTarget,
    /// About Production, or about something nobody has marked.
    pub is_production: bool,
}

impl NoteInput {
    pub fn validated(mut self) -> AppResult<Self> {
        self.title = required_text("Title", &self.title, 200)?;
        self.detail = required_text("Detail", &self.detail, 400)?;
        Ok(self)
    }
}

/// A chat that a note didn't reach.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Unsent {
    pub chat: String,
    /// The code of the error, as the UI knows it.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Note {
    pub id: NoteId,
    pub kind: NoteKind,
    pub title: String,
    pub detail: String,
    pub target: NoteTarget,
    #[ts(type = "number")]
    pub at: i64,
    pub is_seen: bool,
    pub unsent: Vec<Unsent>,
}

/// How this computer shows notes, and when a disk counts as nearly full.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct NotifySettings {
    pub desktop: Vec<NoteKind>,
    /// Also while the user is looking at the app.
    pub is_always: bool,
    /// In percent. The monitor uses the same number.
    pub disk_limit: u8,
}

impl Default for NotifySettings {
    fn default() -> Self {
        use NoteKind::*;
        Self {
            desktop: vec![Built, Ask, Done, Fail, Sick, Disk],
            is_always: false,
            disk_limit: 85,
        }
    }
}

/// A chat as it is stored. The token or link is in the operating system's vault.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chat {
    pub id: ChatId,
    pub service: ChatService,
    pub name: String,
    /// The LINE group or the Telegram chat. Nothing else needs one.
    pub place: Option<String>,
    pub place_name: Option<String>,
    pub is_production_only: bool,
    pub kinds: Vec<NoteKind>,
    #[serde(skip)]
    pub secret_ref: String,
}

impl Chat {
    pub fn wants(&self, note: &NoteInput) -> bool {
        self.kinds.contains(&note.kind) && (note.is_production || !self.is_production_only)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChatView {
    pub id: ChatId,
    pub service: ChatService,
    pub name: String,
    pub place: Option<String>,
    pub place_name: Option<String>,
    pub is_production_only: bool,
    pub kinds: Vec<NoteKind>,
}

impl From<Chat> for ChatView {
    fn from(chat: Chat) -> Self {
        Self {
            id: chat.id,
            service: chat.service,
            name: chat.name,
            place: chat.place,
            place_name: chat.place_name,
            is_production_only: chat.is_production_only,
            kinds: chat.kinds,
        }
    }
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChatInput {
    pub service: ChatService,
    pub name: String,
    pub place: Option<String>,
    pub place_name: Option<String>,
    pub is_production_only: bool,
    pub kinds: Vec<NoteKind>,
    /// The token or link. Left out to keep the one from before.
    #[ts(type = "string | null")]
    pub secret: Option<Secret>,
}

impl ChatInput {
    pub fn validated(mut self) -> AppResult<Self> {
        self.name = required_text("Name", &self.name, 80)?;
        if let Some(secret) = &self.secret {
            check_secret(self.service, secret.expose())?;
        }
        match self.service {
            ChatService::Line => {
                if let Some(group) = &mut self.place {
                    *group = group.trim().to_owned();
                    if !is_line_group(group) {
                        return Err(AppError::validation("Enter a LINE group ID."));
                    }
                }
            }
            ChatService::Telegram => {
                let id = self.place.as_deref().unwrap_or_default();
                if id.parse::<i64>().is_err() {
                    return Err(AppError::validation("Choose a Telegram group."));
                }
            }
            _ => self.place = None,
        }
        self.kinds.sort_by_key(|kind| *kind as u8);
        self.kinds.dedup();
        Ok(self)
    }
}

/// `C` and 32 hexadecimal digits.
fn is_line_group(id: &str) -> bool {
    id.strip_prefix('C')
        .is_some_and(|rest| rest.len() == 32 && rest.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Where each service gives out its links. A link to anywhere else is a mistake, or worse.
const TEAMS_HOSTS: [&str; 4] = [
    ".logic.azure.com",
    ".powerplatform.com",
    ".logic.azure.us",
    ".powerplatform.microsoft.us",
];
const OLD_TEAMS_HOSTS: [&str; 2] = ["webhook.office.com", "outlook.office.com"];

/// Splits `https://host[:443]/path`, and refuses anything that a link of these services never has.
fn https_parts(link: &str) -> Option<(&str, &str)> {
    let rest = link.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    let host = host.strip_suffix(":443").unwrap_or(host);
    let is_host = !host.is_empty()
        && host
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-'));
    let is_path = path.bytes().all(|byte| byte.is_ascii_graphic());
    (is_host && is_path).then_some((host, path))
}

pub fn check_secret(service: ChatService, secret: &str) -> AppResult<()> {
    let wrong = |text: &str| Err(AppError::validation(text));
    let link = https_parts(secret);
    match service {
        ChatService::Line => {
            // A long random text. Its form isn't documented, only that it goes into a header.
            if secret.len() < 20 || !secret.bytes().all(|byte| byte.is_ascii_graphic()) {
                return wrong("This isn't a LINE channel access token.");
            }
        }
        ChatService::Telegram => {
            let is_token = secret.split_once(':').is_some_and(|(bot, key)| {
                !bot.is_empty()
                    && bot.bytes().all(|byte| byte.is_ascii_digit())
                    && key.len() >= 20
                    && key
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            });
            if !is_token {
                return wrong("This isn't a Telegram bot token.");
            }
        }
        ChatService::Teams => {
            let Some((host, _)) = link else {
                return wrong("This isn't a webhook link.");
            };
            if OLD_TEAMS_HOSTS.iter().any(|old| host.ends_with(old)) {
                return Err(AppError::new(
                    ErrorCode::ChatLinkRetired,
                    "Microsoft stopped this kind of Teams link in May 2026.",
                ));
            }
            if !TEAMS_HOSTS.iter().any(|end| host.ends_with(end)) {
                return wrong("This isn't a webhook link from Teams Workflows.");
            }
        }
        ChatService::Slack => {
            let is_slack = link.is_some_and(|(host, path)| {
                matches!(host, "hooks.slack.com" | "hooks.slack-gov.com")
                    && path.starts_with("services/")
            });
            if !is_slack {
                return wrong("This isn't a Slack webhook link.");
            }
        }
        ChatService::Discord => {
            let is_discord = link.is_some_and(|(host, path)| {
                let is_host = ["discord.com", "discordapp.com"].iter().any(|domain| {
                    host == *domain
                        || host
                            .strip_suffix(domain)
                            .is_some_and(|rest| rest.ends_with('.'))
                });
                is_host && path.starts_with("api/webhooks/")
            });
            if !is_discord {
                return wrong("This isn't a Discord webhook link.");
            }
        }
    }
    Ok(())
}

/// A chat that a Telegram bot has been spoken to in.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChatPlace {
    pub id: String,
    pub name: String,
}

/// The bot, and the groups it knows of.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChatPlaces {
    pub bot: String,
    pub places: Vec<ChatPlace>,
}

/// Everything about notifications that the UI starts with.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Notices {
    pub notes: Vec<Note>,
    pub chats: Vec<ChatView>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_go_only_to_their_own_service() {
        use ChatService::*;
        let good = [
            (Slack, "https://hooks.slack.com/services/T0/B0/abc"),
            (Discord, "https://discord.com/api/webhooks/1/abc"),
            (Discord, "https://canary.discord.com/api/webhooks/1/abc"),
            (
                Teams,
                "https://prod-1.westus.logic.azure.com:443/workflows/a?sig=b",
            ),
            (
                Teams,
                "https://default1.aa.environment.api.powerplatform.com:443/powerautomate/x?sig=b",
            ),
            (Telegram, "110201543:AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"),
            (Line, "an-access-token-that-is-long-enough/+="),
        ];
        for (service, secret) in good {
            assert!(check_secret(service, secret).is_ok(), "{secret}");
        }
        let bad = [
            (Slack, "http://hooks.slack.com/services/T0/B0/abc"),
            (
                Slack,
                "https://hooks.slack.com.example.com/services/T0/B0/abc",
            ),
            (Slack, "https://me@hooks.slack.com/services/T0"),
            (Discord, "https://notdiscord.com/api/webhooks/1/abc"),
            (Discord, "https://discord.com/channels/1"),
            (Teams, "https://example.com/workflows"),
            (Telegram, "AAHdqTcvCH1vGWJxfSeofSAs0K5PALDsaw"),
            (Telegram, "1:../../x/aaaaaaaaaaaaaaaaaaaaaaa"),
            (Line, "short"),
            (Line, "with\nnew line in the middle of it"),
        ];
        for (service, secret) in bad {
            assert!(check_secret(service, secret).is_err(), "{secret}");
        }
        let old = check_secret(Teams, "https://team.webhook.office.com/webhookb2/x");
        assert_eq!(old.unwrap_err().code, ErrorCode::ChatLinkRetired);
    }

    #[test]
    fn a_chat_hears_only_what_it_wants() {
        let chat = Chat {
            id: ChatId::new(),
            service: ChatService::Slack,
            name: "ops".into(),
            place: None,
            place_name: None,
            is_production_only: true,
            kinds: vec![NoteKind::Done],
            secret_ref: String::new(),
        };
        let note = |kind, is_production| NoteInput {
            kind,
            title: "t".into(),
            detail: "d".into(),
            target: NoteTarget::Round,
            is_production,
        };
        assert!(chat.wants(&note(NoteKind::Done, true)));
        assert!(!chat.wants(&note(NoteKind::Done, false)));
        assert!(!chat.wants(&note(NoteKind::Disk, true)));
    }
}
