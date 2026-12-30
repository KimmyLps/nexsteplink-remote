//! Notes under the bell, and what the desktop and the team chats hear of them.

mod support;

use nex_remote_lib::{
    application::config::CoreConfig,
    domain::{ids::ServerId, notify::*, secret::Secret},
    error::ErrorCode,
    events::EventBody,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, atomic::Ordering};
use support::*;
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const BOT: &str = "110201543:not-a-real-token-only-a-test";
const SLACK: &str = "https://hooks.slack.com/services/T0/B0/not-real";

#[derive(Clone)]
struct Asked {
    /// The host the app wanted, then the path.
    path: String,
    token: Option<String>,
    body: Value,
}

/// Stands in for all the services. `answer` decides what each request gets.
struct Services {
    address: String,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl Services {
    async fn start(answer: fn(&Asked) -> (u16, Value)) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let mut bytes = Vec::new();
                let (head, body) = loop {
                    let mut piece = [0; 4096];
                    let read = stream.read(&mut piece).await.unwrap();
                    bytes.extend_from_slice(&piece[..read]);
                    let text = String::from_utf8_lossy(&bytes).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        continue;
                    };
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_lowercase()
                                .strip_prefix("content-length: ")?
                                .parse()
                                .ok()
                        })
                        .unwrap_or(0);
                    if body.len() >= length {
                        break (head.to_owned(), body.to_owned());
                    }
                };
                let token = head.lines().find_map(|line| {
                    let (name, value) = line.split_once(": ")?;
                    (name.eq_ignore_ascii_case("authorization")).then(|| value.to_owned())
                });
                let one = Asked {
                    path: head.split(' ').nth(1).unwrap().to_owned(),
                    token,
                    body: serde_json::from_str(&body).unwrap_or_default(),
                };
                let (status, reply) = answer(&one);
                seen.lock().unwrap().push(one);
                let reply = reply.to_string();
                let text = format!(
                    "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\nlocation: /elsewhere\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = stream.write_all(text.as_bytes()).await;
            }
        });
        Self { address, asked }
    }

    async fn app(&self) -> TestApp {
        let dir = Arc::new(TempDir::new().unwrap());
        TestApp::start_with_chats(dir, CoreConfig::default(), self.address.clone()).await
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
}

fn chat(service: ChatService, secret: &str) -> ChatInput {
    ChatInput {
        service,
        name: format!("{} team", service.as_str()),
        place: (service == ChatService::Telegram).then(|| "-100".into()),
        place_name: None,
        is_production_only: false,
        kinds: vec![NoteKind::Done, NoteKind::Fail],
        secret: Some(Secret::new(secret.into())),
    }
}

fn note(kind: NoteKind, is_production: bool) -> NoteInput {
    NoteInput {
        kind,
        title: "booking_app Production 1.4.1 is out".into(),
        detail: "Every pod is <healthy>".into(),
        target: NoteTarget::Server {
            server_id: ServerId::new(),
        },
        is_production,
    }
}

#[tokio::test]
async fn every_service_gets_the_message_in_its_own_form() {
    let services = Services::start(|_| (200, json!({ "ok": true, "result": {} }))).await;
    let app = services.app().await;
    let teams = "https://a.environment.api.powerplatform.com:443/powerautomate/x?sig=not-real";
    let discord = "https://discord.com/api/webhooks/1/not-real";
    let line = "not-a-real-line-channel-access-token";
    for (service, secret) in [
        (ChatService::Line, line),
        (ChatService::Teams, teams),
        (ChatService::Slack, SLACK),
        (ChatService::Discord, discord),
        (ChatService::Telegram, BOT),
    ] {
        let input = chat(service, secret);
        app.state.notify.save_chat(None, input).await.unwrap();
    }
    app.state
        .notify
        .add(note(NoteKind::Done, true))
        .await
        .unwrap();
    eventually("all five are told", || services.asked().len() == 5).await;
    let asked = services.asked();
    let bearer = format!("Bearer {line}");
    assert_eq!(asked[0].path, "/api.line.me/v2/bot/message/broadcast");
    assert_eq!(asked[0].token.as_deref(), Some(bearer.as_str()));
    let words = "booking_app Production 1.4.1 is out\nEvery pod is <healthy>";
    assert_eq!(asked[0].body["messages"][0]["text"], words);
    assert_eq!(
        asked[1].body["attachments"][0]["contentType"],
        "application/vnd.microsoft.card.adaptive"
    );
    assert_eq!(asked[2].path, "/hooks.slack.com/services/T0/B0/not-real");
    assert!(
        asked[2].body["text"]
            .as_str()
            .unwrap()
            .contains("&lt;healthy&gt;")
    );
    assert_eq!(asked[3].body["allowed_mentions"]["parse"], json!([]));
    assert!(
        asked[3].body["content"]
            .as_str()
            .unwrap()
            .contains("booking\\_app")
    );
    assert_eq!(
        asked[4].path,
        format!("/api.telegram.org/bot{BOT}/sendMessage")
    );
    assert_eq!(asked[4].body["chat_id"], "-100");
    assert!(asked[1..].iter().all(|one| one.token.is_none()));

    // The secrets are in the vault and nowhere else.
    assert_eq!(app.vault.secrets().len(), 5);
    app.state.shutdown().await;
    for file in std::fs::read_dir(app.dir.path().join("data")).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("not-real") && !text.contains("not-a-real"));
    }
}

#[tokio::test]
async fn the_rules_decide_who_hears_what() {
    let services = Services::start(|_| (200, json!("ok"))).await;
    let mut app = services.app().await;
    let notify = app.state.notify.clone();
    let mut input = chat(ChatService::Slack, SLACK);
    input.is_production_only = true;
    let saved = notify.save_chat(None, input).await.unwrap();

    notify.add(note(NoteKind::Done, false)).await.unwrap();
    notify.add(note(NoteKind::Drop, true)).await.unwrap();
    // Servers that drop are not shown by default.
    assert_eq!(app.notices.shown.lock().unwrap().len(), 1);
    app.notices.is_here.store(true, Ordering::Relaxed);
    let last = notify.add(note(NoteKind::Fail, true)).await.unwrap();
    assert_eq!(app.notices.shown.lock().unwrap().len(), 1);
    eventually("only the failure is sent", || services.asked().len() == 1).await;

    let mut settings = app.state.library.load_settings().await.unwrap();
    settings.notify.is_always = true;
    app.state.library.save_settings(settings).await.unwrap();
    notify.add(note(NoteKind::Fail, false)).await.unwrap();
    assert_eq!(app.notices.shown.lock().unwrap().len(), 2);

    let notes = notify.load().await.unwrap().notes;
    assert_eq!(notes.len(), 4);
    assert_eq!(notes[1].id, last.id);
    (app.notices.shown.lock().unwrap()[1].1)();
    let opened = app
        .wait_for(|event| match event {
            EventBody::NoteOpened { id } => Some(*id),
            _ => None,
        })
        .await;
    assert_eq!(opened, notes[0].id);
    notify.mark_seen().await.unwrap();
    assert!(
        notify
            .load()
            .await
            .unwrap()
            .notes
            .iter()
            .all(|one| one.is_seen)
    );
    notify.clear().await.unwrap();
    notify.delete_chat(saved.id).await.unwrap();
    let all = notify.load().await.unwrap();
    assert!(all.notes.is_empty() && all.chats.is_empty());
    assert!(app.vault.secrets().is_empty());
}

#[tokio::test]
async fn a_chat_that_refuses_is_named_under_the_bell() {
    let services = Services::start(|asked| {
        if asked.path.contains("slack") {
            (404, json!("no_service"))
        } else if asked.path.contains("discord") {
            // Would carry the secret in its address to somewhere else.
            (302, json!("moved"))
        } else {
            (
                429,
                json!({ "message": "You have reached your monthly limit." }),
            )
        }
    })
    .await;
    let mut app = services.app().await;
    let notify = app.state.notify.clone();
    for (service, secret) in [
        (ChatService::Slack, SLACK),
        (
            ChatService::Discord,
            "https://discord.com/api/webhooks/1/not-real",
        ),
        (ChatService::Line, "not-a-real-line-channel-access-token"),
    ] {
        notify.save_chat(None, chat(service, secret)).await.unwrap();
    }
    let added = notify.add(note(NoteKind::Done, true)).await.unwrap();
    let unsent = app
        .wait_for(|event| match event {
            EventBody::NoteUnsent { id, unsent } if *id == added.id => Some(unsent.clone()),
            _ => None,
        })
        .await;
    let reasons: Vec<_> = unsent.iter().map(|one| one.reason.as_str()).collect();
    assert_eq!(reasons, ["CHAT_REFUSED", "CHAT_FAILED", "CHAT_LIMIT"]);
    assert_eq!(notify.load().await.unwrap().notes[0].unsent, unsent);
    assert_eq!(services.asked().len(), 3);
}

#[tokio::test]
async fn telegram_groups_are_found_and_followed_when_they_move() {
    let services = Services::start(|asked| {
        let result = if asked.path.ends_with("getMe") {
            json!({ "username": "booking_bot" })
        } else if asked.path.ends_with("getUpdates") {
            let chat = |id: i64, kind: &str| json!({ "id": id, "type": kind, "title": "Ops" });
            json!([
                { "message": { "chat": { "id": 5, "type": "private" } } },
                { "message": { "chat": chat(-1, "group"), "migrate_to_chat_id": -1002 } },
                { "my_chat_member": { "chat": chat(-1002, "supergroup") } },
            ])
        } else if asked.body["chat_id"] == -1002 {
            json!({})
        } else {
            let moved = json!({ "migrate_to_chat_id": -1002 });
            return (400, json!({ "ok": false, "parameters": moved }));
        };
        (200, json!({ "ok": true, "result": result }))
    })
    .await;
    let app = services.app().await;
    let notify = &app.state.notify;
    let token = Secret::new(BOT.into());
    let found = notify.places(None, Some(token)).await.unwrap();
    assert_eq!(found.bot, "booking_bot");
    let ids: Vec<_> = found.places.iter().map(|place| place.id.as_str()).collect();
    assert_eq!(ids, ["-1002"]);

    let input = chat(ChatService::Telegram, BOT);
    let send = notify.try_chat(None, input, "Test".into(), "From Nex Remote".into());
    send.await.unwrap();
    assert_eq!(services.asked().len(), 4);

    // Changing the name keeps the token that is in the vault.
    let saved = notify
        .save_chat(None, chat(ChatService::Telegram, BOT))
        .await
        .unwrap();
    let mut input = chat(ChatService::Telegram, BOT);
    (input.name, input.secret) = ("Ops".into(), None);
    notify
        .save_chat(Some(saved.id), input.clone())
        .await
        .unwrap();
    assert_eq!(app.vault.secrets(), [BOT]);
    let missing = notify.save_chat(None, input).await.unwrap_err();
    assert_eq!(missing.code, ErrorCode::ValidationFailed);
}
