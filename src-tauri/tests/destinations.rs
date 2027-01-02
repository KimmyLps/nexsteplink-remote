#![cfg(unix)]

//! Programs outside the app that use its VPNs: through a port, or in a browser window.

mod support;

use nex_remote_lib::{
    domain::{
        destination::*,
        ids::{DestinationId, VpnId},
        vpn::*,
    },
    error::ErrorCode,
};
use std::{
    sync::atomic::{AtomicU16, Ordering},
    time::Duration,
};
use support::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const DB: &str = "10.20.4.15";

fn content(name: &str) -> VpnInput {
    VpnInput {
        name: name.into(),
        kind: VpnKind::FortiSsl,
        gateway: format!("{}.example.com", name.to_lowercase()),
        port: 443,
        auth: VpnAuth::Password,
        username: Some("kim".into()),
        joins_code: false,
        starts_with_app: false,
        ike: None,
    }
}

async fn add_vpn(app: &TestApp, name: &str, gateway: Gateway) -> VpnId {
    let content = content(name);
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

/// Something on this computer that answers every line with what it got, after its own name.
async fn echo(name: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut bytes = [0; 64];
                while let Ok(length @ 1..) = stream.read(&mut bytes).await {
                    let answer = [name.as_bytes(), b":", &bytes[..length]].concat();
                    if stream.write_all(&answer).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    port
}

fn leads_to(host: &str, port: u16, here: u16) -> Gateway {
    Gateway {
        behind: [((host.to_owned(), port), here)].into(),
        ..Gateway::default()
    }
}

/// Tests run side by side, so each takes ports of its own.
fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(21_000);
    loop {
        let port = NEXT.fetch_add(1, Ordering::Relaxed);
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

async fn database(app: &TestApp, name: &str, vpn: VpnId) -> Destination {
    let input = DestinationInput {
        name: name.into(),
        kind: DestinationKind::Mysql,
        host: DB.into(),
        port: 3306,
        url: None,
        vpn_id: vpn,
        local_port: Some(free_port()),
    };
    app.state.destinations.save(None, input).await.unwrap()
}

/// What a program gets back, or nothing when the connection is closed on it.
async fn talk(stream: &mut TcpStream) -> Option<String> {
    stream.write_all(b"hi").await.ok()?;
    let mut bytes = [0; 64];
    match tokio::time::timeout(Duration::from_secs(5), stream.read(&mut bytes)).await {
        Ok(Ok(length @ 1..)) => Some(String::from_utf8_lossy(&bytes[..length]).into_owned()),
        Ok(_) => None,
        Err(_) => panic!("neither an answer nor an end"),
    }
}

async fn connect(port: u16) -> TcpStream {
    TcpStream::connect(("127.0.0.1", port)).await.unwrap()
}

fn status(app: &TestApp, id: DestinationId) -> DestinationStatus {
    let all = app.state.destinations.statuses();
    all.into_iter()
        .find(|one| one.destination_id == id)
        .unwrap()
}

fn is_on(app: &TestApp, id: VpnId) -> bool {
    app.state.vpns.current(id).is_some()
}

#[tokio::test]
async fn a_program_turns_the_vpn_on_and_keeps_it_on() {
    let app = TestApp::start().await;
    let vpn = add_vpn(&app, "Office", leads_to(DB, 3306, echo("db").await)).await;
    let db = database(&app, "MySQL UAT", vpn).await;
    let port = db.content.local_port.unwrap();
    assert_eq!(
        app.state.destinations.test(db.id).await.unwrap(),
        DestinationTest::VpnOff
    );

    let mut program = connect(port).await;
    assert_eq!(talk(&mut program).await.unwrap(), "db:hi");
    assert_eq!(status(&app, db.id).connections, 1);
    drop(program);
    eventually("the end", || status(&app, db.id).connections == 0).await;
    assert!(is_on(&app, vpn), "it stays on for the next connection");
    assert_eq!(
        app.state.destinations.test(db.id).await.unwrap(),
        DestinationTest::Reached
    );

    // Turned off by the user: the program is cut off, and doesn't turn it on again at once.
    let mut program = connect(port).await;
    talk(&mut program).await.unwrap();
    app.state.vpns.stop(vpn);
    assert_eq!(talk(&mut program).await, None);
    assert_eq!(talk(&mut connect(port).await).await, None);
    assert!(!is_on(&app, vpn) && app.vpns.links.lock().unwrap().len() == 1);
    assert!(!status(&app, db.id).wants_sign_in);
    // The user can at any time.
    app.state.vpns.start(vpn).await.unwrap();
    eventually("the VPN", || is_on(&app, vpn)).await;
    assert!(talk(&mut connect(port).await).await.is_some());
}

#[tokio::test]
async fn another_user_of_this_computer_gets_nowhere() {
    let app = TestApp::start().await;
    let vpn = add_vpn(&app, "Office", leads_to(DB, 3306, echo("db").await)).await;
    let db = database(&app, "MySQL UAT", vpn).await;
    let port = db.content.local_port.unwrap();
    app.vpns.only_strangers.store(true, Ordering::Relaxed);
    assert_eq!(talk(&mut connect(port).await).await, None);
    assert!(!is_on(&app, vpn));
    // The port is still there for the user's own programs.
    app.vpns.only_strangers.store(false, Ordering::Relaxed);
    assert_eq!(talk(&mut connect(port).await).await.unwrap(), "db:hi");
}

#[tokio::test]
async fn many_tries_lead_to_one_sign_in() {
    let app = TestApp::start().await;
    let gateway = Gateway {
        wants_code: true,
        ..leads_to(DB, 3306, echo("db").await)
    };
    let vpn = add_vpn(&app, "Office", gateway).await;
    let db = database(&app, "MySQL UAT", vpn).await;
    let port = db.content.local_port.unwrap();
    for _ in 0..3 {
        assert_eq!(talk(&mut connect(port).await).await, None);
    }
    assert!(status(&app, db.id).wants_sign_in);
    let asking = |app: &TestApp| {
        let all = app.state.vpns.statuses();
        matches!(all.as_slice(), [one] if matches!(one.state, VpnState::Asking { .. }))
    };
    assert!(asking(&app), "the question stays when the program has gone");

    // Turned away by the user: quiet, without a new question.
    app.state.vpns.stop(vpn);
    assert_eq!(talk(&mut connect(port).await).await, None);
    assert!(app.state.vpns.statuses().is_empty());
    assert!(!status(&app, db.id).wants_sign_in);
    assert!(status(&app, db.id).is_kept_off, "and the page can say why");

    app.state.vpns.start(vpn).await.unwrap();
    eventually("a question", || asking(&app)).await;
    let answer = VpnAnswer::Code {
        code: nex_remote_lib::domain::secret::Secret::new(CODE.into()),
    };
    app.state.vpns.answer(vpn, answer).unwrap();
    eventually("the VPN", || is_on(&app, vpn)).await;
    assert_eq!(talk(&mut connect(port).await).await.unwrap(), "db:hi");
}

#[tokio::test]
async fn ports_are_kept_apart_and_never_move() {
    let app = TestApp::start().await;
    let vpn = add_vpn(&app, "Office", leads_to(DB, 3306, echo("db").await)).await;
    let other = add_vpn(&app, "Lab", leads_to(DB, 3306, echo("lab").await)).await;
    let first = database(&app, "MySQL UAT", vpn).await;
    // The same address behind another VPN is another machine, and gets another port.
    let second = database(&app, "MySQL Lab", other).await;
    let (a, b) = (
        first.content.local_port.unwrap(),
        second.content.local_port.unwrap(),
    );
    assert_ne!(a, b);
    assert_eq!(talk(&mut connect(a).await).await.unwrap(), "db:hi");
    assert_eq!(talk(&mut connect(b).await).await.unwrap(), "lab:hi");

    let service = &app.state.destinations;
    let code = async |change: &dyn Fn(&mut DestinationInput)| {
        let mut input = second.content.clone();
        change(&mut input);
        service.save(None, input).await.unwrap_err().code
    };
    assert_eq!(
        code(&|one| one.host = "10.20.9.9".into()).await,
        ErrorCode::Conflict
    );
    let same_place = |one: &mut DestinationInput| one.name = "Other".into();
    assert_eq!(code(&same_place).await, ErrorCode::ValidationFailed);
    let same_port = |one: &mut DestinationInput| {
        one.name = "Other".into();
        one.host = "10.20.9.9".into();
    };
    assert_eq!(code(&same_port).await, ErrorCode::TunnelPortInUse);

    // Held by something else: it says so and waits, without going anywhere else.
    service.delete(second.id).await.unwrap();
    eventually("the port", || {
        std::net::TcpListener::bind(("127.0.0.1", b)).is_ok()
    })
    .await;
    let holder = TcpListener::bind(("127.0.0.1", b)).await.unwrap();
    let back = service
        .save(Some(second.id), second.content.clone())
        .await
        .unwrap();
    assert_eq!(back, second);
    assert!(status(&app, second.id).is_taken);
    service.retry(second.id).await.unwrap();
    assert!(status(&app, second.id).is_taken);
    drop(holder);
    service.retry(second.id).await.unwrap();
    assert!(!status(&app, second.id).is_taken);
    assert_eq!(talk(&mut connect(b).await).await.unwrap(), "lab:hi");

    // A new name doesn't disturb who is connected. A new VPN does.
    let mut program = connect(a).await;
    talk(&mut program).await.unwrap();
    let mut input = first.content.clone();
    input.name = "MySQL".into();
    service.save(Some(first.id), input.clone()).await.unwrap();
    assert!(talk(&mut program).await.is_some());
    service.delete(second.id).await.unwrap();
    input.vpn_id = other;
    service.save(Some(first.id), input).await.unwrap();
    assert_eq!(talk(&mut program).await, None);
    assert_eq!(talk(&mut connect(a).await).await.unwrap(), "lab:hi");
}

#[tokio::test]
async fn without_its_vpn_nothing_goes_another_way() {
    let app = TestApp::start().await;
    let vpn = add_vpn(&app, "Office", leads_to(DB, 3306, echo("db").await)).await;
    let db = database(&app, "MySQL UAT", vpn).await;
    app.state.vpns.delete(vpn).await.unwrap();
    assert_eq!(
        talk(&mut connect(db.content.local_port.unwrap()).await).await,
        None
    );
    assert_eq!(app.state.destinations.list().await.unwrap(), [db]);
}

#[tokio::test]
async fn tests_tell_the_reasons_apart() {
    let app = TestApp::start().await;
    let vpn = add_vpn(&app, "Office", leads_to(DB, 1, 1)).await;
    let db = database(&app, "MySQL UAT", vpn).await;
    let mut far = db.content.clone();
    far.name = "Far".into();
    far.host = "10.99.0.1".into();
    far.local_port = Some(free_port());
    let far = app.state.destinations.save(None, far).await.unwrap();
    app.state.vpns.start(vpn).await.unwrap();
    eventually("the VPN", || is_on(&app, vpn)).await;
    for (one, expected) in [
        (db, DestinationTest::Refused),
        (far, DestinationTest::NoRoute),
    ] {
        let result = app.state.destinations.test(one.id).await.unwrap();
        assert_eq!(result, expected);
    }
}

#[tokio::test]
async fn ports_open_again_with_the_app() {
    let app = TestApp::start().await;
    let vpn = add_vpn(&app, "Office", leads_to(DB, 3306, echo("db").await)).await;
    let port = database(&app, "MySQL UAT", vpn)
        .await
        .content
        .local_port
        .unwrap();
    let dir = app.dir.clone();
    app.state.shutdown().await;
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());

    let app = TestApp::start_in(dir, Default::default()).await;
    app.vpns
        .set("office.example.com", leads_to(DB, 3306, echo("db").await));
    app.state.destinations.refresh().await;
    assert_eq!(talk(&mut connect(port).await).await.unwrap(), "db:hi");
}

#[tokio::test]
async fn a_port_is_suggested_that_nothing_uses() {
    let app = TestApp::start().await;
    let vpn = add_vpn(&app, "Office", leads_to(DB, 3306, 1)).await;
    let db = database(&app, "MySQL UAT", vpn).await;
    let own = db.content.local_port.unwrap();
    let real = own - 10_000;
    let service = &app.state.destinations;
    let suggested = service.suggest_port(real, None).await.unwrap();
    assert!(suggested > own);
    // Held by another program, and not by a destination.
    let next = service
        .suggest_port(suggested - 10_000, None)
        .await
        .unwrap();
    let _holder = TcpListener::bind(("127.0.0.1", next)).await.unwrap();
    assert!(service.suggest_port(next - 10_000, None).await.unwrap() > next);
}

/* Browser windows */

async fn through_proxy(proxy: u16, host: &str, port: u16) -> Option<TcpStream> {
    let mut stream = connect(proxy).await;
    stream.write_all(&[5, 1, 0]).await.unwrap();
    let mut greeting = [0; 2];
    stream.read_exact(&mut greeting).await.unwrap();
    let length = host.len() as u8;
    let request = [
        &[5, 1, 0, 3, length][..],
        host.as_bytes(),
        &port.to_be_bytes(),
    ]
    .concat();
    stream.write_all(&request).await.unwrap();
    let mut answer = [0; 10];
    stream.read_exact(&mut answer).await.unwrap();
    (answer[1] == 0).then_some(stream)
}

#[tokio::test]
async fn a_browser_window_goes_through_the_vpn_only_for_what_is_behind_it() {
    let app = TestApp::start().await;
    let site = echo("site").await;
    let sso = echo("sso").await;
    let public = echo("public").await;
    let mut gateway = leads_to("rancher.example.com", 443, site);
    gateway.behind.insert(("10.20.0.30".into(), 443), sso);
    gateway.behind.insert(("10.20.0.31".into(), 443), site);
    let vpn = add_vpn(&app, "Office", gateway).await;
    let input = DestinationInput {
        name: "Rancher".into(),
        kind: DestinationKind::Web,
        host: String::new(),
        port: 0,
        url: Some("https://rancher.example.com/dashboard".into()),
        vpn_id: vpn,
        local_port: Some(1),
    };
    let saved = app.state.destinations.save(None, input).await.unwrap();
    assert!(
        app.state.destinations.statuses().is_empty(),
        "no port for a website"
    );

    app.state
        .browsing
        .open_destination(saved.id, None)
        .await
        .unwrap();
    assert!(is_on(&app, vpn));
    let (proxy, page) = app.vpns.windows.lock().unwrap()[0].clone();
    assert_eq!(page, "https://rancher.example.com/dashboard");
    assert!(app.state.browsing.windows()[0].is_open);

    let cases = [
        ("Rancher.example.com", 443, "site:hi"),
        ("10.20.0.31", 443, "site:hi"),
        // Found by the VPN's own name server, at an address behind it.
        ("sso.internal.example.com", 443, "sso:hi"),
        // Everything else goes directly.
        ("localhost", public, "public:hi"),
    ];
    for (host, port, expected) in cases {
        let mut stream = through_proxy(proxy, host, port).await.unwrap();
        assert_eq!(talk(&mut stream).await.unwrap(), expected, "{host}");
    }
    assert!(through_proxy(proxy, "10.20.0.99", 443).await.is_none());

    // Another user of this computer isn't even greeted.
    app.vpns.only_strangers.store(true, Ordering::Relaxed);
    let mut stranger = connect(proxy).await;
    let _ = stranger.write_all(&[5, 1, 0]).await;
    assert!(stranger.read_u8().await.is_err());
    app.vpns.only_strangers.store(false, Ordering::Relaxed);

    // What the page uses counts, however long ago it was.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(!app.state.browsing.windows()[0].is_silent);

    // An open browser keeps its proxy, so the port must stay the same.
    app.state
        .browsing
        .open_destination(saved.id, None)
        .await
        .unwrap();
    assert_eq!(app.vpns.windows.lock().unwrap()[1].0, proxy);
    let close = || app.vpns.window_closed.notify_waiters();
    eventually("the window", || {
        close();
        !app.state.browsing.windows()[0].is_open
    })
    .await;
}

#[tokio::test]
async fn a_browser_that_goes_around_the_vpn_is_noticed() {
    let app = TestApp::start().await;
    let site = echo("site").await;
    let vpn = add_vpn(&app, "Office", leads_to("rancher.example.com", 443, site)).await;
    let input = DestinationInput {
        name: "Rancher".into(),
        kind: DestinationKind::Web,
        host: String::new(),
        port: 0,
        url: Some("https://rancher.example.com/".into()),
        vpn_id: vpn,
        local_port: None,
    };
    let saved = app.state.destinations.save(None, input).await.unwrap();
    let browsing = &app.state.browsing;
    assert_eq!(
        browsing.installed().await,
        [BrowserKind::Edge, BrowserKind::Firefox]
    );
    let chosen = Some(BrowserKind::Firefox);
    browsing.open_destination(saved.id, chosen).await.unwrap();
    assert!(!browsing.windows()[0].is_silent);
    eventually("the warning", || browsing.windows()[0].is_silent).await;
    // A page that comes late takes it back.
    let (proxy, _) = app.vpns.windows.lock().unwrap()[0].clone();
    through_proxy(proxy, "rancher.example.com", 443)
        .await
        .unwrap();
    assert!(!browsing.windows()[0].is_silent);
}

#[tokio::test]
async fn a_rancher_that_is_gone_opens_nothing() {
    let app = TestApp::start().await;
    let missing = app
        .state
        .browsing
        .open_rancher(nex_remote_lib::domain::ids::RancherId::new(), None);
    assert_eq!(missing.await.unwrap_err().code, ErrorCode::NotFound);
}
