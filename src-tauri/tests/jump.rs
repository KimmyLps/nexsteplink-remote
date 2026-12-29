#![cfg(unix)]

//! Reaching a server through another one, with two real OpenSSH servers.

mod support;

use nex_remote_lib::{
    application::use_cases::{catalog::SecretUpdate, connections::OpenRequest},
    domain::{
        ids::ServerId,
        server::{AuthMethod, ServerInput},
    },
    error::{AppError, ErrorCode},
};
use openssh_support::OpenSsh;
use std::time::Duration;
use support::*;

#[path = "support/openssh.rs"]
mod openssh_support;

struct Pair {
    app: TestApp,
    gate_ssh: OpenSsh,
    _inner_ssh: OpenSsh,
    gate: ServerId,
    inner: ServerId,
}

fn input(ssh: &OpenSsh, key: &str, jump: Option<ServerId>) -> ServerInput {
    ServerInput {
        username: username(),
        jump_server_id: jump,
        ..server_input(
            ssh.port,
            AuthMethod::PrivateKey,
            Some(&ssh.dir.path().join(key)),
        )
    }
}

async fn pair(key: &str) -> Pair {
    let app = TestApp::start().await;
    let (gate_ssh, inner_ssh) = (OpenSsh::start(), OpenSsh::start());
    let create = async |input| {
        let saved = app.state.catalog.create_server(input, SecretUpdate::Keep);
        saved.await.unwrap().server.id
    };
    let gate = create(input(&gate_ssh, key, None)).await;
    let inner = create(input(&inner_ssh, key, Some(gate))).await;
    Pair {
        gate_ssh,
        _inner_ssh: inner_ssh,
        gate,
        inner,
        app,
    }
}

impl Pair {
    async fn refused(&self, request: OpenRequest) -> AppError {
        let opened = self.app.state.connections.acquire(request).await;
        opened.err().expect("it connected")
    }

    async fn trust(&self, error: &AppError) {
        assert_eq!(error.code, ErrorCode::SshHostKeyUnknown, "{error}");
        let trusting = self
            .app
            .state
            .connections
            .trust_host_key(pending_key(error));
        trusting.await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_server_on_the_way_is_checked_and_the_way_stays_open() {
    let pair = pair("user").await;
    let first = pair.refused(request(pair.inner, None)).await;
    assert_eq!(first.jump_server_id, Some(pair.gate));
    pair.trust(&first).await;
    let second = pair.refused(request(pair.inner, None)).await;
    assert_eq!(second.jump_server_id, None);
    pair.trust(&second).await;

    let connections = pair.app.state.connections.clone();
    let inner = connections
        .acquire(request(pair.inner, None))
        .await
        .unwrap();
    let gate = connections.acquire(request(pair.gate, None)).await.unwrap();
    let (script, wait) = ("echo \"$SSH_CONNECTION\"", Duration::from_secs(10));
    let output = inner.transport.run_script(script, wait).await.unwrap();
    assert!(
        output.contains(&pair._inner_ssh.port.to_string()),
        "{output}"
    );

    // Closing the last use of the jump server itself leaves the connection inside alone.
    drop(gate);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(inner.transport.run_script("true", wait).await.is_ok());

    let gate = connections.acquire(request(pair.gate, None)).await.unwrap();
    gate.transport.close().await;
    tokio::time::timeout(wait, inner.transport.closed())
        .await
        .expect("the connection outlived the way to it");
}

#[tokio::test(flavor = "multi_thread")]
async fn each_server_gets_only_its_own_passphrase() {
    let pair = pair("locked").await;
    let typed = |server| OpenRequest {
        secret_for: Some(server),
        ..request(pair.inner, Some("open sesame"))
    };
    let first = pair.refused(request(pair.inner, None)).await;
    pair.trust(&first).await;
    let needed = pair.refused(request(pair.inner, None)).await;
    assert_eq!(needed.code, ErrorCode::SshCredentialRequired);
    assert_eq!(needed.jump_server_id, Some(pair.gate));

    let second = pair.refused(typed(pair.gate)).await;
    assert_eq!(second.jump_server_id, None);
    pair.trust(&second).await;
    // The way stayed open, so the jump server doesn't ask again.
    let needed = pair.refused(request(pair.inner, None)).await;
    assert_eq!(needed.code, ErrorCode::SshCredentialRequired);
    assert_eq!(needed.jump_server_id, None);
    let connections = &pair.app.state.connections;
    let request = OpenRequest {
        remember: true,
        ..request(pair.inner, Some("open sesame"))
    };
    connections.acquire(request).await.unwrap();
    assert_eq!(pair.app.vault.secrets().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_end_and_a_circle_are_explained() {
    let pair = pair("user").await;
    let catalog = &pair.app.state.catalog;
    let circle = input(&pair.gate_ssh, "user", Some(pair.inner));
    let error = catalog.update_server(pair.gate, circle, SecretUpdate::Keep);
    assert_eq!(error.await.unwrap_err().code, ErrorCode::ValidationFailed);

    pair.app.trust(pair.gate, None).await;
    let nowhere = ServerInput {
        port: 1,
        ..input(&pair._inner_ssh, "user", Some(pair.gate))
    };
    let saving = catalog.update_server(pair.inner, nowhere, SecretUpdate::Keep);
    saving.await.unwrap();
    let error = pair.refused(request(pair.inner, None)).await;
    assert_eq!(error.code, ErrorCode::SshUnreachable);
    assert_eq!(error.jump_server_id, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_server_that_forbids_it_is_named_as_the_reason() {
    let pair = pair("user").await;
    let keys = pair.gate_ssh.dir.path().join("authorized");
    let key = std::fs::read_to_string(pair.gate_ssh.dir.path().join("user.pub")).unwrap();
    std::fs::write(keys, format!("no-port-forwarding {key}")).unwrap();
    pair.app.trust(pair.gate, None).await;
    let error = pair.refused(request(pair.inner, None)).await;
    assert_eq!(error.code, ErrorCode::SshJumpRefused);
    assert_eq!(error.jump_server_id, None);
}
