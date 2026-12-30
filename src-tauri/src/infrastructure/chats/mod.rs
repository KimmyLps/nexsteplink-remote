//! Sends messages to LINE, Microsoft Teams, Slack, Discord and Telegram.
//!
//! Links and tokens are secrets, and an error of the HTTP library holds the address it called.
//! So nothing here logs or returns such an error as it is.

use crate::{
    application::ports::{ChatApi, ChatText},
    domain::{
        notify::{ChatPlace, ChatPlaces, ChatService},
        secret::Secret,
    },
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use reqwest::{Client, Method, header, redirect::Policy};
use rustls::{ClientConfig, crypto::ring};
use rustls_platform_verifier::BuilderVerifierExt;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::sync::OnceCell;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TIMEOUT: Duration = Duration::from_secs(20);
/// Answers are short. Telegram sends at most a hundred updates.
const MAX_ANSWER_BYTES: usize = 2 * 1024 * 1024;

#[derive(Default)]
pub struct HttpsChats {
    client: OnceCell<Client>,
    /// Tests put a stand-in at this address in place of `https:/`.
    stand_in: Option<String>,
}

struct Answer {
    status: u16,
    body: Vec<u8>,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }

    fn has(&self, words: &[&str]) -> bool {
        let body = String::from_utf8_lossy(&self.body);
        words.iter().any(|word| body.contains(word))
    }
}

fn refused() -> AppError {
    AppError::new(
        ErrorCode::ChatRefused,
        "The chat service no longer accepts this token or link.",
    )
}

fn no_place() -> AppError {
    AppError::new(
        ErrorCode::ChatPlaceMissing,
        "The chat service can't find this group or channel.",
    )
}

/// What an answer means that nothing more is known about.
fn check(answer: &Answer) -> AppResult<()> {
    match answer.status {
        200..=299 => Ok(()),
        401 | 403 | 404 | 410 => Err(refused()),
        429 => Err(AppError::new(
            ErrorCode::ChatLimit,
            "The chat service accepts no more messages for now.",
        )),
        status => Err(AppError::new(
            ErrorCode::ChatFailed,
            format!("The chat service did not accept the message ({status})."),
        )),
    }
}

impl HttpsChats {
    pub fn with_stand_in(address: &str) -> Self {
        Self {
            client: OnceCell::new(),
            stand_in: Some(format!("http://{address}")),
        }
    }

    async fn client(&self) -> AppResult<&Client> {
        let build = async || {
            // The same provider as for Rancher.
            #[allow(deprecated)]
            let provider = Arc::new(ring::default_provider());
            let tls = ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .and_then(|builder| builder.with_platform_verifier())
                .map_err(|_| AppError::internal())?
                .with_no_client_auth();
            Client::builder()
                .tls_backend_preconfigured(tls)
                .https_only(self.stand_in.is_none())
                // A secret in the address must not follow a redirect.
                .redirect(Policy::none())
                .connect_timeout(CONNECT_TIMEOUT)
                .timeout(TIMEOUT)
                .user_agent("Nex-Remote")
                .build()
                .map_err(|_| AppError::internal())
        };
        self.client.get_or_try_init(build).await
    }

    async fn call(
        &self,
        method: Method,
        url: &str,
        token: Option<&Secret>,
        body: Option<Value>,
    ) -> AppResult<Answer> {
        let url = match &self.stand_in {
            Some(base) => url.replacen("https:/", base, 1),
            None => url.to_owned(),
        };
        let mut request = self.client().await?.request(method, url);
        if let Some(token) = token {
            let mut value = header::HeaderValue::from_str(&format!("Bearer {}", token.expose()))
                .map_err(|_| refused())?;
            value.set_sensitive(true);
            request = request.header(header::AUTHORIZATION, value);
        }
        if let Some(body) = body {
            request = request
                .header(header::CONTENT_TYPE, "application/json")
                .body(body.to_string());
        }
        let unreachable = |error: reqwest::Error| {
            tracing::debug!(
                connect = error.is_connect(),
                timeout = error.is_timeout(),
                "a chat service did not answer"
            );
            AppError::new(
                ErrorCode::ChatUnreachable,
                "The chat service can't be reached.",
            )
        };
        let mut answer = request.send().await.map_err(unreachable)?;
        let status = answer.status().as_u16();
        let mut body = Vec::new();
        while let Some(piece) = answer.chunk().await.map_err(unreachable)? {
            body.extend_from_slice(&piece);
            if body.len() > MAX_ANSWER_BYTES {
                break;
            }
        }
        Ok(Answer { status, body })
    }

    async fn telegram(&self, token: &Secret, method: &str, body: Value) -> AppResult<Value> {
        let url = format!("https://api.telegram.org/bot{}/{method}", token.expose());
        let answer = self.call(Method::POST, &url, None, Some(body)).await?;
        let json = answer.json();
        if json["ok"] == true {
            return Ok(json["result"].clone());
        }
        // A group that became a supergroup has another number.
        if let Some(id) = json["parameters"]["migrate_to_chat_id"].as_i64() {
            return Ok(json!({ "movedTo": id }));
        }
        Err(match answer.status {
            400 if answer.has(&["chat not found", "group chat was deactivated"]) => no_place(),
            // The bot was removed, or may not write there.
            403 => no_place(),
            400 if answer.has(&["not enough rights", "CHAT_WRITE_FORBIDDEN"]) => no_place(),
            409 => AppError::new(
                ErrorCode::ChatBotBusy,
                "Another program already receives this bot's messages.",
            ),
            _ => check(&answer).err().unwrap_or_else(refused),
        })
    }

    async fn send_telegram(&self, token: &Secret, chat: &str, text: &str) -> AppResult<()> {
        let message = |chat: &Value| {
            json!({
                "chat_id": chat,
                "text": text,
                "link_preview_options": { "is_disabled": true },
            })
        };
        let sent = self
            .telegram(token, "sendMessage", message(&chat.into()))
            .await?;
        let moved = &sent["movedTo"];
        if moved.is_null() {
            return Ok(());
        }
        let again = self.telegram(token, "sendMessage", message(moved)).await?;
        if again["movedTo"].is_null() {
            Ok(())
        } else {
            Err(no_place())
        }
    }
}

/// Only these three have a meaning in Slack's text.
fn slack_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn discord_text(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(
            c,
            '\\' | '*' | '_' | '~' | '`' | '|' | '>' | '<' | '#' | '[' | ']'
        ) {
            plain.push('\\');
        }
        plain.push(c);
    }
    plain
}

/// Runs of text rather than a text block, which would read Markdown out of names.
fn teams_card(text: &ChatText) -> Value {
    let line = |text: &str, weight: &str| {
        json!({
            "type": "RichTextBlock",
            "inlines": [{ "type": "TextRun", "text": text, "weight": weight }],
        })
    };
    json!({
        "type": "message",
        "attachments": [{
            "contentType": "application/vnd.microsoft.card.adaptive",
            "content": {
                "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                "type": "AdaptiveCard",
                "version": "1.4",
                "body": [line(&text.title, "Bolder"), line(&text.detail, "Default")],
            },
        }],
    })
}

#[async_trait]
impl ChatApi for HttpsChats {
    async fn send(
        &self,
        service: ChatService,
        secret: &Secret,
        place: Option<&str>,
        text: &ChatText,
    ) -> AppResult<()> {
        let plain = format!("{}\n{}", text.title, text.detail);
        let link = secret.expose();
        match service {
            ChatService::Line => {
                let mut body = json!({ "messages": [{ "type": "text", "text": plain }] });
                let how = match place {
                    Some(group) => {
                        body["to"] = group.into();
                        "push"
                    }
                    None => "broadcast",
                };
                let url = format!("https://api.line.me/v2/bot/message/{how}");
                let answer = self
                    .call(Method::POST, &url, Some(secret), Some(body))
                    .await?;
                // The account isn't in the group, or the group is another account's.
                if answer.status == 400 && place.is_some() {
                    return Err(no_place());
                }
                check(&answer)
            }
            ChatService::Teams => {
                let body = teams_card(text);
                check(&self.call(Method::POST, link, None, Some(body)).await?)
            }
            ChatService::Slack => {
                let body = json!({ "text": slack_text(&plain), "mrkdwn": false });
                let answer = self.call(Method::POST, link, None, Some(body)).await?;
                if answer.status >= 400 && answer.has(&["channel_is_archived", "channel_not_found"])
                {
                    return Err(no_place());
                }
                if answer.status == 400 && answer.has(&["no_team", "no_service", "invalid_token"]) {
                    return Err(refused());
                }
                check(&answer)
            }
            ChatService::Discord => {
                let body = json!({
                    "content": format!(
                        "**{}**\n{}",
                        discord_text(&text.title),
                        discord_text(&text.detail)
                    ),
                    "allowed_mentions": { "parse": [] },
                });
                check(&self.call(Method::POST, link, None, Some(body)).await?)
            }
            ChatService::Telegram => {
                let chat = place.ok_or_else(no_place)?;
                self.send_telegram(secret, chat, &plain).await
            }
        }
    }

    async fn places(&self, token: &Secret) -> AppResult<ChatPlaces> {
        let me = self.telegram(token, "getMe", json!({})).await?;
        // Without an offset, Telegram keeps what is read here for other readers.
        let updates = self.telegram(token, "getUpdates", json!({})).await?;
        let mut places = BTreeMap::new();
        for update in updates.as_array().into_iter().flatten() {
            for part in ["message", "channel_post", "my_chat_member"] {
                let chat = &update[part]["chat"];
                let is_shared = matches!(
                    chat["type"].as_str(),
                    Some("group" | "supergroup" | "channel")
                );
                if let (true, Some(id), Some(name)) =
                    (is_shared, chat["id"].as_i64(), chat["title"].as_str())
                {
                    places.insert(id, name.chars().take(120).collect::<String>());
                }
                // The number of a group that has moved no longer works.
                if update[part]["migrate_to_chat_id"].is_i64()
                    && let Some(old) = chat["id"].as_i64()
                {
                    places.remove(&old);
                }
            }
        }
        Ok(ChatPlaces {
            bot: me["username"].as_str().unwrap_or_default().to_owned(),
            places: places
                .into_iter()
                .map(|(id, name)| ChatPlace {
                    id: id.to_string(),
                    name,
                })
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_names() {
        assert_eq!(slack_text("<!channel> a&b"), "&lt;!channel&gt; a&amp;b");
        assert_eq!(discord_text("my_app *1*"), "my\\_app \\*1\\*");
    }
}
