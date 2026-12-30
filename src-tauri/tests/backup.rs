//! Moving to another computer: what goes into the encrypted file, and how it joins what is there.

mod support;

use nex_remote_lib::{
    application::use_cases::{backup::Choices, catalog::SecretUpdate},
    domain::{
        backup::{BackupChoice, BackupSection},
        on_connect::OnConnect,
        release::ReleaseAppInput,
        secret::Secret,
        server::{AuthMethod, ServerInput},
        snippet::SnippetInput,
    },
    error::ErrorCode,
};
use serde_json::json;
use std::path::{Path, PathBuf};
use support::*;

const PASSPHRASE: &str = "one two three four";

fn secret(text: &str) -> Secret {
    Secret::new(text.into())
}

fn web(hostname: &str) -> ServerInput {
    ServerInput {
        name: "web".into(),
        hostname: hostname.into(),
        ..server_input(22, AuthMethod::Password, None)
    }
}

async fn add_web(app: &TestApp, hostname: &str, password: &str) {
    let password = SecretUpdate::Set {
        secret: secret(password),
    };
    let saved = app.state.catalog.create_server(web(hostname), password);
    assert!(saved.await.unwrap().credential_error.is_none());
}

fn snippet(command: &str) -> SnippetInput {
    let json = json!({ "name": "disk", "commandText": command, "isFavorite": false });
    serde_json::from_value(json).unwrap()
}

/// A computer with a server, a command, and a release setup that builds on the server.
async fn old_computer() -> (TestApp, PathBuf) {
    let app = TestApp::start().await;
    add_web(&app, "10.0.0.1", "old-password").await;
    let server = app.state.catalog.load().await.unwrap().servers[0].id;
    app.state
        .library
        .save_on_connect(OnConnect {
            server_id: server,
            commands: vec!["cd /srv".into()],
            after_reconnect: false,
            in_splits: false,
        })
        .await
        .unwrap();
    let library = &app.state.library;
    library.save_snippet(None, snippet("df -h")).await.unwrap();
    let setup: ReleaseAppInput = serde_json::from_value(json!({
        "name": "booking", "serverId": server, "runAs": null, "shareId": null,
        "tracks": [{
            "id": "5d2c1f5e-0c53-4c39-9a55-0d2f7a3b8c11", "name": "", "folder": "~/booking",
            "branch": "main", "image": "registry.example.com/booking", "tagRule": "next",
            "compareWith": { "kind": "before" },
            "steps": [{ "kind": "build", "name": null, "command": "docker build -t {image}:{tag} .",
                "serverId": null }],
        }],
    }))
    .unwrap();
    app.state.releases.save(None, setup).await.unwrap();
    let path = app.dir.path().join("move.nexbackup");
    (app, path)
}

async fn export(app: &TestApp, path: &Path, with_secrets: bool) {
    let sections = BackupSection::ALL;
    let passphrase = secret(PASSPHRASE);
    app.state
        .backup
        .export(path, &sections, with_secrets, passphrase)
        .await
        .unwrap();
}

#[tokio::test]
async fn everything_arrives_on_a_new_computer_and_can_be_taken_back() {
    let (old, path) = old_computer().await;
    export(&old, &path, true).await;
    let raw = std::fs::read(&path).unwrap();
    for text in ["old-password", "10.0.0.1", "booking"] {
        let is_there = raw.windows(text.len()).any(|part| part == text.as_bytes());
        assert!(!is_there, "{text} can be read in the file");
    }

    let new = TestApp::start().await;
    let backup = &new.state.backup;
    backup.choose(path);
    let refused = backup.open(secret("one two three five")).await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::BackupPassphrase);
    let preview = backup.open(secret(PASSPHRASE)).await.unwrap();
    assert!(preview.clashes.is_empty());
    assert_eq!(preview.todo.reviews, ["booking"]);
    assert_eq!(preview.todo.commands, ["web"]);
    assert!(preview.todo.passwords.is_empty());
    assert!(new.state.catalog.load().await.unwrap().servers.is_empty());

    backup.import(&Choices::new()).await.unwrap();
    let servers = new.state.catalog.load().await.unwrap().servers;
    assert!(servers[0].has_credential);
    assert_eq!(new.vault.secrets(), ["old-password"]);
    let app = new.state.releases.list().await.unwrap().remove(0);
    assert_eq!(app.server_id, Some(servers[0].id));
    let track = app.tracks[0].id;
    let started = new.state.releases.start(track, Some("1.0.1".into())).await;
    assert_eq!(started.unwrap_err().code, ErrorCode::ReleaseReviewNeeded);
    assert!(
        !new.state
            .releases
            .accept(app.id)
            .await
            .unwrap()
            .needs_review
    );
    let again = backup.open(secret(PASSPHRASE)).await;
    assert!(again.is_err(), "the file is forgotten after the import");

    backup.undo().await.unwrap();
    assert!(new.state.catalog.load().await.unwrap().servers.is_empty());
    assert!(new.state.releases.list().await.unwrap().is_empty());
    assert!(new.state.library.snippets().await.unwrap().is_empty());
    assert!(new.vault.secrets().is_empty());
    assert_eq!(backup.undo().await.unwrap_err().code, ErrorCode::NotFound);
}

#[tokio::test]
async fn what_differs_is_the_users_choice() {
    let (old, path) = old_computer().await;
    export(&old, &path, true).await;
    let new = TestApp::start().await;
    add_web(&new, "10.0.0.2", "new-password").await;
    let library = &new.state.library;
    library.save_snippet(None, snippet("df -hT")).await.unwrap();
    let backup = &new.state.backup;
    let load = async || new.state.catalog.load().await.unwrap().servers;

    backup.choose(path.clone());
    let preview = backup.open(secret(PASSPHRASE)).await.unwrap();
    let ids: Vec<_> = preview.clashes.iter().map(|one| one.id.clone()).collect();
    assert_eq!(ids.len(), 2);
    let all = |choice| ids.iter().map(|id| (id.clone(), choice)).collect();
    backup.import(&all(BackupChoice::File)).await.unwrap();
    assert_eq!(load().await[0].hostname, "10.0.0.1");
    let snippets = library.snippets().await.unwrap();
    assert_eq!(snippets[0].content.command_text, "df -h");
    assert_eq!(new.vault.secrets().len(), 2, "the old one is kept for undo");
    backup.undo().await.unwrap();
    let servers = load().await;
    assert_eq!(
        (servers.len(), servers[0].hostname.as_str()),
        (1, "10.0.0.2")
    );
    assert!(servers[0].has_credential);
    assert_eq!(new.vault.secrets(), ["new-password"]);

    backup.choose(path.clone());
    backup.open(secret(PASSPHRASE)).await.unwrap();
    backup.import(&all(BackupChoice::Both)).await.unwrap();
    let names: Vec<_> = load().await.into_iter().map(|one| one.name).collect();
    assert_eq!(names, ["web", "web 2"]);
    backup.finish().await;
    assert_eq!(new.vault.secrets().len(), 2);
}

#[tokio::test]
async fn secrets_go_along_only_when_ticked() {
    let (old, path) = old_computer().await;
    export(&old, &path, false).await;
    let new = TestApp::start().await;
    new.state.backup.choose(path.clone());
    let opened = new.state.backup.open(secret(PASSPHRASE)).await.unwrap();
    assert_eq!(opened.todo.passwords, ["web"]);
    new.state.backup.import(&Choices::new()).await.unwrap();
    assert!(new.vault.secrets().is_empty());

    let only = [BackupSection::Snippets];
    let backup = &old.state.backup;
    let weak = backup.export(&path, &only, false, secret("short")).await;
    assert_eq!(weak.unwrap_err().code, ErrorCode::ValidationFailed);
    backup
        .export(&path, &only, true, secret(PASSPHRASE))
        .await
        .unwrap();
    let new = TestApp::start().await;
    new.state.backup.choose(path);
    let opened = new.state.backup.open(secret(PASSPHRASE)).await.unwrap();
    let sections: Vec<_> = opened.counts.iter().map(|one| one.section).collect();
    assert_eq!(sections, only);
}
