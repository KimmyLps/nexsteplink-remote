//! Saved tunnels through a real OpenSSH server.
#![cfg(unix)]

#[path = "support/openssh.rs"]
mod openssh_support;
mod support;

use nex_remote_lib::{
    application::use_cases::tunnels::TunnelStart,
    domain::{ids::*, server::AuthMethod, tunnel::*},
    error::{ErrorCode, ErrorDetails},
    events::EventBody,
};
use openssh_support::OpenSsh;
use std::sync::atomic::Ordering;
use support::*;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

async fn ready() -> (TestApp, OpenSsh, ServerId) {
    let (app, ssh) = (TestApp::start().await, OpenSsh::start());
    let server = app
        .add_server(ssh.port, AuthMethod::PrivateKey, Some(&ssh.key()))
        .await;
    app.trust(server, None).await;
    (app, ssh, server)
}

/// Answers every connection with what it sent, in capitals, once it stops sending.
async fn shouting_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut heard = String::new();
                stream.read_to_string(&mut heard).await.unwrap();
                let _ = stream.write_all(heard.to_uppercase().as_bytes()).await;
            });
        }
    });
    port
}

async fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

async fn shout(mut stream: TcpStream) -> String {
    stream.write_all(b"hello").await.unwrap();
    stream.shutdown().await.unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer).await;
    answer
}

fn input(server_id: ServerId, kind: TunnelKind, listen_port: u16, target: u16) -> TunnelInput {
    TunnelInput {
        server_id,
        route: TunnelRoute {
            name: "Test".into(),
            kind,
            listen_port,
            target: Some(TunnelTarget {
                host: "127.0.0.1".into(),
                port: target,
            }),
        },
        start_with_app: false,
    }
}

fn start(tunnel_id: TunnelId) -> TunnelStart {
    TunnelStart {
        tunnel_id,
        attempt_id: AttemptId::new(),
        secret: None,
        remember: false,
    }
}

async fn state(app: &mut TestApp, id: TunnelId, state: TunnelState) -> TunnelStatus {
    app.wait_for(|event| match event {
        EventBody::TunnelUpdated(status) if status.tunnel_id == id && status.state == state => {
            Some(status.clone())
        }
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_local_tunnel_carries_data_comes_back_and_stops() {
    let (mut app, _ssh, server) = ready().await;
    let (port, target) = (free_port().await, shouting_server().await);
    let tunnels = app.state.tunnels.clone();
    let saved = tunnels.save(None, input(server, TunnelKind::Local, port, target));
    let id = saved.await.unwrap().id;
    tunnels.start(start(id)).await.unwrap();
    // Starting it again changes nothing.
    tunnels.start(start(id)).await.unwrap();
    state(&mut app, id, TunnelState::On).await;
    let dial = async || TcpStream::connect(("127.0.0.1", port)).await;
    assert_eq!(shout(dial().await.unwrap()).await, "HELLO");

    // Another user of this computer has no business here.
    app.vpns.only_strangers.store(true, Ordering::Relaxed);
    let mut stranger = dial().await.unwrap();
    let _ = stranger.write_all(b"hello").await;
    assert!(stranger.read_u8().await.is_err());
    app.vpns.only_strangers.store(false, Ordering::Relaxed);

    // The server goes away. A program that connects meanwhile waits for the new connection.
    let connection = app.state.connections.acquire(request(server, None)).await;
    connection.unwrap().transport.close().await;
    state(&mut app, id, TunnelState::Retrying).await;
    assert_eq!(shout(dial().await.unwrap()).await, "HELLO");

    // Renaming leaves it running, a new port doesn't.
    let mut change = input(server, TunnelKind::Local, port, target);
    change.route.name = "Renamed".into();
    tunnels.save(Some(id), change.clone()).await.unwrap();
    assert_eq!(tunnels.statuses().len(), 1);
    change.route.listen_port = free_port().await;
    tunnels.save(Some(id), change).await.unwrap();
    state(&mut app, id, TunnelState::Off).await;
    assert!(tunnels.statuses().is_empty());
    let mut closed = false;
    for _ in 0..200 {
        closed = dial().await.is_err();
        if closed {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(closed, "the port is still open");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_taken_port_and_a_dead_target_are_explained() {
    let (mut app, _ssh, server) = ready().await;
    let tunnels = app.state.tunnels.clone();
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = taken.local_addr().unwrap().port();
    let dead = free_port().await;
    let saved = tunnels.save(None, input(server, TunnelKind::Local, port, dead));
    let id = saved.await.unwrap().id;
    let next = port.max(1023) + 1;
    let other = tunnels.save(None, input(server, TunnelKind::Local, next, dead));
    let other = other.await.unwrap().id;
    let error = tunnels.start(start(id)).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::TunnelPortInUse);
    // A port that another saved tunnel will want isn't offered either.
    assert!(
        matches!(error.details.as_deref(), Some(ErrorDetails::FreePort { port: free }) if *free > next)
    );
    tunnels.delete(other).await.unwrap();
    assert_eq!(tunnels.statuses()[0].state, TunnelState::Failed);

    drop(taken);
    tunnels.start(start(id)).await.unwrap();
    let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    assert_eq!(shout(stream).await, "");
    let error = app
        .wait_for(|event| match event {
            EventBody::TunnelUpdated(status) if status.state == TunnelState::On => {
                status.error.clone()
            }
            _ => None,
        })
        .await;
    assert_eq!(error.code, ErrorCode::TunnelRefused);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_remote_tunnel_leads_back_to_this_computer() {
    let (_app, _ssh, server) = ready().await;
    let app = _app;
    let (port, target) = (free_port().await, shouting_server().await);
    let tunnels = &app.state.tunnels;
    let saved = tunnels.save(None, input(server, TunnelKind::Remote, port, target));
    let id = saved.await.unwrap().id;
    // Stopping must let go of the server's port, or the second round would be refused.
    for _ in 0..2 {
        tunnels.start(start(id)).await.unwrap();
        let stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        assert_eq!(shout(stream).await, "HELLO");
        tunnels.stop(id);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn socks_reaches_what_the_server_can() {
    let (app, _ssh, server) = ready().await;
    let (port, target) = (free_port().await, shouting_server().await);
    let tunnels = &app.state.tunnels;
    let saved = tunnels.save(None, input(server, TunnelKind::Socks, port, 1));
    let id = saved.await.unwrap().id;
    tunnels.start(start(id)).await.unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let [high, low] = target.to_be_bytes();
    let ask = [&[5, 1, 0, 5, 1, 0, 3, 9][..], b"localhost", &[high, low]].concat();
    stream.write_all(&ask).await.unwrap();
    let mut answer = [0; 12];
    stream.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer[..4], [5, 0, 5, 0]);
    assert_eq!(shout(stream).await, "HELLO");
}

#[tokio::test(flavor = "multi_thread")]
async fn tunnels_that_start_with_the_app_ask_nothing() {
    let (mut app, ssh, server) = ready().await;
    let locked = ssh.dir.path().join("locked");
    let protected = app
        .add_server(ssh.port, AuthMethod::PrivateKey, Some(&locked))
        .await;
    let tunnels = app.state.tunnels.clone();
    let mut ids = Vec::new();
    for server in [server, protected] {
        let mut tunnel = input(server, TunnelKind::Local, free_port().await, 1);
        tunnel.start_with_app = true;
        ids.push(tunnels.save(None, tunnel).await.unwrap().id);
    }
    tunnels.start_with_app().await;
    state(&mut app, ids[0], TunnelState::On).await;
    let failed = loop {
        let status = tunnels
            .statuses()
            .into_iter()
            .find(|s| s.tunnel_id == ids[1]);
        if let Some(status) = status.filter(|s| s.state == TunnelState::Failed) {
            break status;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    };
    assert_eq!(failed.error.unwrap().code, ErrorCode::SshCredentialRequired);
    app.state.delete_server(server).await.unwrap();
    assert_eq!(tunnels.statuses().len(), 1);
}
