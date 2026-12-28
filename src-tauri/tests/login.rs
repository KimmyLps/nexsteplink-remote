//! Login methods against an in-process server, so prompts and refusals are exact.

mod support;

use nex_remote_lib::{
    application::use_cases::catalog::SecretUpdate,
    domain::{ids::*, secret::Secret, server::AuthMethod},
    error::ErrorCode,
    events::{AuthPromptEvent, EventBody},
};
use russh::{
    MethodKind, MethodSet,
    keys::{Algorithm, PrivateKey},
    server::{Auth, Config, Handler, Response},
};
use std::{borrow::Cow, sync::Arc, time::Duration};
use support::*;

#[derive(Clone, Copy)]
enum Mode {
    Password,
    /// Asks for the password through keyboard-interactive only.
    PasswordPrompt,
    /// Asks for a password and a code together, then for one more visible answer.
    TwoFactor,
}

struct Server {
    mode: Mode,
    round: usize,
}

fn refuse(methods: &[MethodKind]) -> Auth {
    Auth::Reject {
        proceed_with_methods: Some(MethodSet::from(methods)),
        partial_success: false,
    }
}

impl Handler for Server {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, Self::Error> {
        Ok(match self.mode {
            Mode::Password if password == "correct" => Auth::Accept,
            Mode::Password => refuse(&[MethodKind::Password]),
            _ => refuse(&[MethodKind::KeyboardInteractive]),
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _: &str,
        _: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let answers: Vec<String> = response
            .into_iter()
            .flatten()
            .map(|answer| String::from_utf8_lossy(&answer).into_owned())
            .collect();
        let ask = |prompts: Vec<(&'static str, bool)>| Auth::Partial {
            name: "Sign in".into(),
            instructions: "Company policy".into(),
            prompts: Cow::Owned(
                prompts
                    .into_iter()
                    .map(|(text, echo)| (Cow::Borrowed(text), echo))
                    .collect(),
            ),
        };
        self.round += 1;
        let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
        Ok(match (self.mode, self.round, answers.as_slice()) {
            (Mode::PasswordPrompt, 1, _) => ask(vec![("Password: ", false)]),
            (Mode::PasswordPrompt, 2, ["correct"]) => Auth::Accept,
            (Mode::TwoFactor, 1, _) => ask(vec![("Password: ", false), ("Code: ", false)]),
            (Mode::TwoFactor, 2, ["correct", "123456"]) => ask(vec![("Reason: ", true)]),
            (Mode::TwoFactor, 3, ["maintenance"]) => Auth::Accept,
            _ => refuse(&[]),
        })
    }
}

async fn serve(mode: Mode) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut config = Config::default();
    config.keys =
        vec![PrivateKey::random(&mut russh::keys::key::safe_rng(), Algorithm::Ed25519).unwrap()];
    config.auth_rejection_time = Duration::ZERO;
    config.auth_rejection_time_initial = Some(Duration::ZERO);
    let config = Arc::new(config);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let running =
                russh::server::run_stream(config.clone(), stream, Server { mode, round: 0 }).await;
            tokio::spawn(async move {
                if let Ok(session) = running {
                    let _ = session.await;
                }
            });
        }
    });
    port
}

async fn prompt(app: &mut TestApp) -> AuthPromptEvent {
    app.wait_for(|event| match event {
        EventBody::AuthPrompt(prompt) => Some(prompt.clone()),
        _ => None,
    })
    .await
}

fn secrets(values: &[&str]) -> Vec<Secret> {
    values
        .iter()
        .map(|value| Secret::new((*value).into()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_is_saved_only_after_it_works() {
    let app = TestApp::start().await;
    let server = app
        .add_server(serve(Mode::Password).await, AuthMethod::Password, None)
        .await;
    app.trust(server, None).await;
    let error = app
        .state
        .connections
        .acquire(request(server, None))
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::SshCredentialRequired);

    let attempt = |secret| {
        let mut attempt = request(server, Some(secret));
        attempt.remember = true;
        app.state.connections.acquire(attempt)
    };
    assert_eq!(
        attempt("wrong").await.err().unwrap().code,
        ErrorCode::SshAuthFailed
    );
    assert!(app.vault.secrets().is_empty());
    attempt("correct").await.map(drop).unwrap();
    assert_eq!(app.vault.secrets(), ["correct"]);
    app.state
        .connections
        .acquire(request(server, None))
        .await
        .map(drop)
        .unwrap();

    app.vault
        .unavailable
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let error = app
        .state
        .connections
        .acquire(request(server, None))
        .await
        .err()
        .unwrap();
    assert_eq!(
        error.code,
        ErrorCode::SshCredentialRequired,
        "a locked vault only means asking"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_also_answers_a_single_hidden_prompt() {
    let app = TestApp::start().await;
    let server = app
        .add_server(
            serve(Mode::PasswordPrompt).await,
            AuthMethod::Password,
            None,
        )
        .await;
    app.trust(server, Some("correct")).await;
    app.state
        .connections
        .acquire(request(server, Some("correct")))
        .await
        .map(drop)
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn server_questions_reach_the_user_over_several_rounds() {
    let mut app = TestApp::start().await;
    let server = app
        .add_server(
            serve(Mode::TwoFactor).await,
            AuthMethod::KeyboardInteractive,
            None,
        )
        .await;
    app.trust(server, None).await;
    let connections = app.state.connections.clone();
    let connecting =
        tokio::spawn(async move { connections.acquire(request(server, None)).await.map(drop) });

    let first = prompt(&mut app).await;
    let labels: Vec<_> = first
        .fields
        .iter()
        .map(|field| (field.label.as_str(), field.echo))
        .collect();
    assert_eq!(labels, [("Password: ", false), ("Code: ", false)]);
    app.state
        .connections
        .answer_prompt(first.prompt_id, secrets(&["correct", "123456"]))
        .unwrap();
    let second = prompt(&mut app).await;
    assert!(second.fields[0].echo);
    app.state
        .connections
        .answer_prompt(second.prompt_id, secrets(&["maintenance"]))
        .unwrap();
    connecting.await.unwrap().unwrap();
    assert!(
        app.state
            .connections
            .answer_prompt(second.prompt_id, vec![])
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_ends_an_unanswered_question() {
    let mut app = TestApp::start().await;
    let server = app
        .add_server(
            serve(Mode::TwoFactor).await,
            AuthMethod::KeyboardInteractive,
            None,
        )
        .await;
    app.trust(server, None).await;
    let attempt = request(server, None);
    let id: AttemptId = attempt.attempt_id;
    let connections = app.state.connections.clone();
    let connecting =
        tokio::spawn(async move { connections.acquire(attempt).await.err().unwrap().code });
    let question = prompt(&mut app).await;
    app.state.connections.cancel(id);
    assert_eq!(connecting.await.unwrap(), ErrorCode::Cancelled);
    assert!(
        app.state
            .connections
            .answer_prompt(question.prompt_id, secrets(&["a", "b"]))
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_vault_failure_is_reported_without_losing_the_server_or_the_old_secret() {
    use std::sync::atomic::Ordering;
    let app = TestApp::start().await;
    let set = |secret: &str| SecretUpdate::Set {
        secret: Secret::new(secret.into()),
    };
    let input = server_input(22, AuthMethod::Password, None);
    let saved = app
        .state
        .catalog
        .create_server(input.clone(), set("one"))
        .await
        .unwrap();
    assert!(saved.credential_error.is_none() && saved.server.has_credential);

    app.vault.unavailable.store(true, Ordering::Relaxed);
    let saved = app
        .state
        .catalog
        .update_server(saved.server.id, input.clone(), set("two"))
        .await
        .unwrap();
    assert_eq!(
        saved.credential_error.unwrap().code,
        ErrorCode::VaultUnavailable
    );
    assert!(saved.server.has_credential);
    app.vault.unavailable.store(false, Ordering::Relaxed);
    assert_eq!(app.vault.secrets(), ["one"]);

    app.state
        .catalog
        .update_server(saved.server.id, input, set("two"))
        .await
        .unwrap();
    assert_eq!(app.vault.secrets(), ["two"]);
    app.state
        .catalog
        .delete_server(saved.server.id)
        .await
        .unwrap();
    assert!(app.vault.secrets().is_empty());
}
