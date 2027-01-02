#![cfg(unix)]

//! Turning VPNs on, what goes through them, and what happens when they end.

#[path = "support/openssh.rs"]
mod openssh_support;
#[allow(dead_code)]
#[path = "support/rancher.rs"]
mod rancher;
mod support;

use nex_remote_lib::{
    application::{
        config::CoreConfig,
        use_cases::{
            catalog::SecretUpdate,
            connections::OpenRequest,
            rancher::{PodTarget, RancherConnect},
            vpns::Asking,
        },
    },
    domain::{
        ids::{ServerId, VpnId},
        rancher::{WorkloadKey, WorkloadKind},
        secret::Secret,
        server::{AuthMethod, ServerInput},
        vpn::*,
    },
    error::{AppError, ErrorCode, ErrorDetails},
};
use openssh_support::OpenSsh;
use rancher::{FakeRancher, TOKEN};
use std::{sync::Arc, time::Duration};
use support::*;
use tempfile::TempDir;

const WAIT: Duration = Duration::from_secs(10);
const ADDRESS: &str = "10.20.0.11";

fn ssl(name: &str, auth: VpnAuth) -> VpnInput {
    VpnInput {
        name: name.into(),
        kind: VpnKind::FortiSsl,
        gateway: format!("{}.example.com", name.to_lowercase()),
        port: 443,
        auth,
        joins_code: false,
        username: Some("kim".into()),
        starts_with_app: false,
        ike: None,
    }
}

async fn add_vpn(app: &TestApp, content: VpnInput, gateway: Gateway) -> VpnId {
    app.vpns.set(&content.gateway, gateway);
    let input = VpnSave {
        id: None,
        content,
        key: None,
        has_file: false,
        servers: Vec::new(),
    };
    app.state.vpns.save(input).await.unwrap().id
}

async fn add_server(app: &TestApp, ssh: &OpenSsh, name: &str, vpn: Option<VpnId>) -> ServerId {
    let input = ServerInput {
        name: name.into(),
        hostname: ADDRESS.into(),
        username: username(),
        vpn_id: vpn,
        ..server_input(
            22,
            AuthMethod::PrivateKey,
            Some(&ssh.dir.path().join("user")),
        )
    };
    let saved = app.state.catalog.create_server(input, SecretUpdate::Keep);
    saved.await.unwrap().server.id
}

fn leads_to(ssh: &OpenSsh) -> Gateway {
    Gateway {
        behind: [((ADDRESS.to_owned(), 22), ssh.port)].into(),
        ..Gateway::default()
    }
}

fn state(app: &TestApp, id: VpnId) -> VpnState {
    let all = app.state.vpns.statuses();
    let found = all.into_iter().find(|status| status.vpn_id == id);
    found.map_or(VpnState::Off, |status| status.state)
}

async fn question(app: &TestApp, id: VpnId) -> VpnQuestion {
    let mut found = None;
    eventually("a question", || {
        if let VpnState::Asking { question, .. } = state(app, id) {
            found = Some(question);
        }
        found.is_some()
    })
    .await;
    found.unwrap()
}

async fn is_on(app: &TestApp, id: VpnId) {
    eventually("the VPN", || matches!(state(app, id), VpnState::On { .. })).await;
}

async fn refused(app: &TestApp, request: OpenRequest) -> AppError {
    let opened = app.state.connections.acquire(request).await;
    opened.err().expect("it connected")
}

#[tokio::test(flavor = "multi_thread")]
async fn it_asks_what_is_missing_and_remembers_what_it_may() {
    let app = TestApp::start().await;
    let vpns = &app.state.vpns;
    let gateway = Gateway {
        has_unknown_certificate: true,
        wants_password: true,
        wants_code: true,
        ..Gateway::default()
    };
    let id = add_vpn(&app, ssl("Office", VpnAuth::Code), gateway).await;
    vpns.start(id).await.unwrap();
    let VpnQuestion::Certificate { fingerprint, .. } = question(&app, id).await else {
        panic!("the certificate comes first");
    };
    let other = VpnAnswer::Trust {
        fingerprint: "CC".into(),
    };
    assert!(vpns.answer(id, other).is_err(), "another certificate");
    vpns.answer(id, VpnAnswer::Trust { fingerprint }).unwrap();
    let asks = |state: VpnState, was_refused: bool| match state {
        VpnState::Asking {
            question: VpnQuestion::Password { refused, .. },
            ..
        } => refused == was_refused,
        _ => false,
    };
    eventually("the password", || asks(state(&app, id), false)).await;
    vpns.answer(id, password("wrong", true)).unwrap();
    eventually("another try", || asks(state(&app, id), true)).await;
    let notes = vpns.notes(id).join("\n");
    assert!(
        notes.contains("FortiSsl") && notes.contains("the user answered"),
        "{notes}"
    );
    for secret in ["wrong", "kim", "example.com"] {
        assert!(!notes.contains(secret), "{notes}");
    }
    assert!(app.vault.secrets().is_empty(), "nothing wrong is kept");
    vpns.answer(id, password(PASSWORD, true)).unwrap();
    eventually("the code", || {
        matches!(
            state(&app, id),
            VpnState::Asking {
                question: VpnQuestion::Code {
                    saved_password: false,
                    ..
                },
                ..
            }
        )
    })
    .await;
    let code = |code: &str| VpnAnswer::Code {
        code: Secret::new(code.into()),
    };
    vpns.answer(id, code(CODE)).unwrap();
    is_on(&app, id).await;
    assert_eq!(app.vault.secrets(), [PASSWORD], "the code is never kept");
    let status = vpns.statuses().remove(0);
    assert_eq!(status.address.as_deref(), Some("10.9.0.2"));
    let link = app.vpns.last();
    vpns.stop(id);
    tokio::time::timeout(WAIT, link.closed.cancelled())
        .await
        .expect("still open");
    assert_eq!(state(&app, id), VpnState::Off);

    // The next time only the code is missing, and the password can still be another one.
    vpns.start(id).await.unwrap();
    let asked = question(&app, id).await;
    let VpnQuestion::Code { saved_password, .. } = asked else {
        panic!("{asked:?}");
    };
    assert!(saved_password);
    vpns.answer(id, VpnAnswer::OtherPassword).unwrap();
    eventually("the password", || asks(state(&app, id), false)).await;
    vpns.answer(id, password(PASSWORD, false)).unwrap();
    eventually("the code", || {
        matches!(
            state(&app, id),
            VpnState::Asking {
                question: VpnQuestion::Code { .. },
                ..
            }
        )
    })
    .await;
    vpns.answer(id, code(CODE)).unwrap();
    is_on(&app, id).await;
    assert!(app.vault.secrets().is_empty(), "no longer to be kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_address_behind_two_vpns_is_two_servers() {
    let app = TestApp::start().await;
    let (ssh_a, ssh_b) = (OpenSsh::start(), OpenSsh::start());
    let a = add_vpn(&app, ssl("Office", VpnAuth::Password), leads_to(&ssh_a)).await;
    let b = add_vpn(&app, ssl("Partner", VpnAuth::Password), leads_to(&ssh_b)).await;
    let on_a = add_server(&app, &ssh_a, "erp", Some(a)).await;
    let on_b = add_server(&app, &ssh_b, "api", Some(b)).await;
    app.trust(on_a, None).await;
    // Another key at the same address isn't a change, because it is another machine.
    app.trust(on_b, None).await;
    let connections = &app.state.connections;
    let first = connections.acquire(request(on_a, None)).await.unwrap();
    let second = connections.acquire(request(on_b, None)).await.unwrap();
    for (connection, ssh) in [(&first, &ssh_a), (&second, &ssh_b)] {
        let script = "echo \"$SSH_CONNECTION\"";
        let output = connection.transport.run_script(script, WAIT).await.unwrap();
        assert!(output.contains(&ssh.port.to_string()), "{output}");
    }
    let hosts = app.state.catalog.trusted_hosts().await.unwrap();
    assert_eq!(hosts.len(), 2);

    // Another machine behind the same VPN stands out, even one that is trusted elsewhere.
    app.vpns
        .last()
        .change(|gateway| *gateway = leads_to(&ssh_a));
    drop(second);
    let error = refused(&app, request(on_b, None)).await;
    assert_eq!(error.code, ErrorCode::SshHostKeyChanged, "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_outlive_a_drop_and_end_with_the_sign_in() {
    let app = TestApp::start().await;
    let ssh = OpenSsh::start();
    let id = add_vpn(&app, ssl("Office", VpnAuth::Password), leads_to(&ssh)).await;
    let server = add_server(&app, &ssh, "erp", Some(id)).await;
    app.trust(server, None).await;
    let connections = &app.state.connections;
    let connection = connections.acquire(request(server, None)).await.unwrap();
    let link = app.vpns.last();
    link.change(|gateway| gateway.is_down = true);
    link.cut();
    eventually("the drop", || {
        matches!(state(&app, id), VpnState::Retrying { .. })
    })
    .await;
    link.change(|gateway| gateway.is_down = false);
    is_on(&app, id).await;
    assert!(connection.transport.run_script("true", WAIT).await.is_ok());

    link.change(|gateway| gateway.forgets = true);
    link.cut();
    eventually("the end", || state(&app, id) == VpnState::Expired).await;
    tokio::time::timeout(WAIT, connection.transport.closed())
        .await
        .expect("the session went on without the VPN");
    // Nobody is there to sign in, and the user is.
    let quiet = connections.acquire_quietly(server).await.err().unwrap();
    assert_eq!(
        (quiet.code, quiet.vpn_id),
        (ErrorCode::VpnExpired, Some(id))
    );
    assert!(connections.acquire(request(server, None)).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_goes_around_a_vpn_that_is_off_or_gone() {
    let app = TestApp::start().await;
    let ssh = OpenSsh::start();
    let id = add_vpn(&app, ssl("Office", VpnAuth::Password), leads_to(&ssh)).await;
    let server = add_server(&app, &ssh, "erp", Some(id)).await;
    app.trust(server, None).await;
    let connections = &app.state.connections;
    let connection = connections.acquire(request(server, None)).await.unwrap();
    app.state.vpns.stop(id);
    tokio::time::timeout(WAIT, connection.transport.closed())
        .await
        .expect("the session went on without the VPN");
    // What tries again by itself must not turn it on again.
    let quiet = connections.acquire_quietly(server).await.err().unwrap();
    assert_eq!(quiet.code, ErrorCode::VpnSignInNeeded);
    assert_eq!(state(&app, id), VpnState::Off);

    app.state.vpns.delete(id).await.unwrap();
    let error = refused(&app, request(server, None)).await;
    assert_eq!((error.code, error.vpn_id), (ErrorCode::VpnGone, Some(id)));
    app.state.vpns.restore().await.unwrap();
    assert!(connections.acquire(request(server, None)).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn giving_up_on_a_server_gives_up_on_its_vpn() {
    let app = TestApp::start().await;
    let ssh = OpenSsh::start();
    let gateway = Gateway {
        wants_password: true,
        ..leads_to(&ssh)
    };
    let id = add_vpn(&app, ssl("Office", VpnAuth::Password), gateway).await;
    let server = add_server(&app, &ssh, "erp", Some(id)).await;
    let attempt = request(server, None);
    let attempt_id = attempt.attempt_id;
    let connections = app.state.connections.clone();
    let opening = tokio::spawn(async move { connections.acquire(attempt).await.err() });
    question(&app, id).await;
    app.state.connections.cancel(attempt_id);
    let error = opening.await.unwrap().unwrap();
    assert_eq!(error.code, ErrorCode::Cancelled);
    eventually("it to be off", || state(&app, id) == VpnState::Off).await;

    // Work that can't ask finds out without leaving a question behind.
    let quiet = app
        .state
        .vpns
        .ensure(id, Asking::Nobody)
        .await
        .err()
        .unwrap();
    assert_eq!(quiet.code, ErrorCode::VpnExpired);
    // A gateway that doesn't answer says so, and a page that looks again doesn't wake it.
    app.vpns
        .change("office.example.com", |gateway| gateway.is_down = true);
    let error = refused(&app, request(server, None)).await;
    assert_eq!(error.code, ErrorCode::VpnUnreachable);
    let page = app.state.vpns.ensure(id, Asking::Page).await.err().unwrap();
    assert_eq!(page.code, ErrorCode::VpnUnreachable);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sign_in_page_opens_in_the_browser() {
    let app = TestApp::start().await;
    let gateway = Gateway {
        wants_browser: true,
        ..Gateway::default()
    };
    let id = add_vpn(&app, ssl("Office", VpnAuth::Sso), gateway).await;
    app.state.vpns.start(id).await.unwrap();
    assert_eq!(question(&app, id).await, VpnQuestion::Browser);
    app.state.vpns.answer(id, VpnAnswer::OpenBrowser).unwrap();
    assert_eq!(app.vpns.pages.lock().unwrap().len(), 2);
    app.vpns.signed_in.notify_one();
    is_on(&app, id).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn rancher_and_its_pods_go_through_it() {
    let app = TestApp::start().await;
    let image = "registry.example.com/booking:1.0.0";
    let rancher = FakeRancher::start(&[("booking-uat/app", image)]).await;
    let (host, port) = rancher.address.split_once(':').unwrap();
    let port: u16 = port.parse().unwrap();
    let gateway = Gateway {
        behind: [((host.to_owned(), port), port)].into(),
        ..Gateway::default()
    };
    let id = add_vpn(&app, ssl("Office", VpnAuth::Password), gateway).await;
    let connect = |trust| RancherConnect {
        id: None,
        address: rancher.address.clone(),
        token: Secret::new(TOKEN.to_owned()),
        trust,
        vpn_id: Some(id),
    };
    let state = &app.state;
    let error = state.rancher.connect(connect(None)).await.unwrap_err();
    let Some(ErrorDetails::Certificate { fingerprint, .. }) = error.details.as_deref() else {
        panic!("{error:?}");
    };
    let trusted = connect(Some(fingerprint.clone()));
    let view = state.rancher.connect(trusted).await.unwrap();
    assert_eq!(view.vpn_id, Some(id));
    let clusters = state.rancher.clusters(view.id).await.unwrap();
    assert_eq!(clusters.len(), 1);
    let opened = app.vpns.last().opened.lock().unwrap().len();
    state.rancher.clusters(view.id).await.unwrap();
    let again = app.vpns.last().opened.lock().unwrap().len();
    assert_eq!(opened, again, "connections are used again");

    let screen = Arc::new(Screen::default());
    let target = PodTarget {
        workload: WorkloadKey {
            rancher_id: view.id,
            cluster: "local".into(),
            namespace: "booking-uat".into(),
            kind: WorkloadKind::Deployment,
            name: "app".into(),
        },
        pod: "app-0-x".into(),
        container: "app".into(),
    };
    let opening = state
        .sessions
        .open_pod_terminal(&state.rancher, target, SIZE, screen.clone());
    let session = opening.await.unwrap();
    screen.wait_for("/app $ ").await;
    state
        .sessions
        .write(session, b"hello".to_vec())
        .await
        .unwrap();
    screen.wait_for("heard hello").await;
    assert!(app.vpns.last().opened.lock().unwrap().len() > again);

    state.vpns.stop(id);
    let error = state.rancher.clusters(view.id).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::VpnSignInNeeded);
}

/// Only the user knows that a code goes behind the password. What the file says itself stays.
#[tokio::test(flavor = "multi_thread")]
async fn a_code_can_be_added_to_what_the_file_asks_for() {
    let app = TestApp::start().await;
    let vpns = &app.state.vpns;
    let save = |id, auth, name: &str, file: Option<&str>| VpnSave {
        id,
        content: VpnInput {
            kind: VpnKind::Openvpn,
            ..ssl(name, auth)
        },
        key: file.map(|more| {
            let text = format!("client\nremote vpn.example.com\n{more}\n<ca>\nx\n</ca>\n");
            Secret::new(text)
        }),
        has_file: false,
        servers: vec![],
    };
    let (password, code) = (VpnAuth::Password, VpnAuth::Code);
    for (more, chosen, kept) in [
        ("auth-user-pass", password, [password, code, password]),
        ("auth-user-pass", code, [code, code, password]),
        (
            "auth-user-pass\nstatic-challenge Code 1",
            password,
            [code, code, code],
        ),
        ("", code, [VpnAuth::Key; 3]),
    ] {
        let name = format!("{} {chosen:?}", more.replace('\n', " "));
        let new = vpns.save(save(None, chosen, &name, Some(more))).await;
        let new = new.unwrap();
        assert_eq!(new.content.auth, kept[0], "{name}");
        // Changed later, without choosing the file again.
        for (chosen, kept) in [(code, kept[1]), (password, kept[2])] {
            let later = vpns.save(save(Some(new.id), chosen, &name, None)).await;
            assert_eq!(later.unwrap().content.auth, kept, "{name}");
        }
    }
    app.state.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn files_keys_and_servers_are_saved_together() {
    let app = TestApp::start().await;
    let ssh = OpenSsh::start();
    let (one, two) = (
        add_server(&app, &ssh, "one", None).await,
        add_server(&app, &ssh, "two", None).await,
    );
    let vpns = &app.state.vpns;
    let key = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    let text = format!(
        "[Interface]\nPrivateKey = {key}\nAddress = 10.7.0.4/32\n[Peer]\nPublicKey = {key}\n\
         AllowedIPs = 10.7.0.0/24\nEndpoint = lab.example.org:51820\n"
    );
    let path = app.dir.path().join("lab.conf");
    std::fs::write(&path, &text).unwrap();
    let file = vpns.read_file(VpnKind::Wireguard, &path).await.unwrap();
    assert_eq!(file.name, "lab.conf");
    assert!(matches!(file.reading, VpnReading::Usable(_)));
    let input = |id, has_file, servers| VpnSave {
        id,
        content: VpnInput {
            kind: VpnKind::Wireguard,
            auth: VpnAuth::Key,
            gateway: "lab.example.org".into(),
            port: 51820,
            ..ssl("Lab", VpnAuth::Key)
        },
        key: None,
        has_file,
        servers,
    };
    assert!(
        vpns.save(input(None, false, vec![])).await.is_err(),
        "no file"
    );
    let saved = vpns.save(input(None, true, vec![one, two])).await.unwrap();
    assert!(saved.has_key);
    assert_eq!(saved.content.port, 51820);
    assert_eq!(app.vault.secrets(), [text]);
    vpns.save(input(Some(saved.id), false, vec![two]))
        .await
        .unwrap();
    let all = app.state.catalog.load().await.unwrap().servers;
    let vpn_of = |id| all.iter().find(|server| server.id == id).unwrap().vpn_id;
    assert_eq!((vpn_of(one), vpn_of(two)), (None, Some(saved.id)));
    assert!(
        vpns.save(input(None, true, vec![])).await.is_err(),
        "the same name twice"
    );
    vpns.delete(saved.id).await.unwrap();
    assert_eq!(app.vault.secrets().len(), 1, "until the app closes");
    app.state.shutdown().await;
    assert!(app.vault.secrets().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_carries_vpns_without_their_secrets() {
    let app = TestApp::start().await;
    let ssh = OpenSsh::start();
    let gateway = Gateway {
        wants_password: true,
        ..leads_to(&ssh)
    };
    let id = add_vpn(&app, ssl("Office", VpnAuth::Password), gateway).await;
    add_server(&app, &ssh, "erp", Some(id)).await;
    app.state.vpns.start(id).await.unwrap();
    question(&app, id).await;
    let answer = password(PASSWORD, true);
    app.state.vpns.answer(id, answer).unwrap();
    is_on(&app, id).await;
    let path = app.dir.path().join("all.nexbackup");
    let passphrase = || Secret::new("four plain words here".into());
    let sections = nex_remote_lib::domain::backup::BackupSection::ALL;
    let backup = &app.state.backup;
    backup
        .export(&path, &sections, true, passphrase())
        .await
        .unwrap();

    let dir = Arc::new(TempDir::new().unwrap());
    let new = TestApp::start_in(dir, CoreConfig::default()).await;
    new.state.backup.choose(path);
    new.state.backup.open(passphrase()).await.unwrap();
    new.state.backup.import(&Default::default()).await.unwrap();
    let vpns = new.state.vpns.list().await.unwrap();
    assert_eq!(vpns.len(), 1);
    assert!(!vpns[0].has_password);
    let servers = new.state.catalog.load().await.unwrap().servers;
    assert_eq!(servers[0].vpn_id, Some(vpns[0].id));
    new.state.backup.undo().await.unwrap();
    assert!(new.state.vpns.list().await.unwrap().is_empty());
}
