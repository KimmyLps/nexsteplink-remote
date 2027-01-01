//! The core against a real OpenSSH server.
#![cfg(unix)]

mod support;

use nex_remote_lib::{
    application::{config::CoreConfig, ports::RemoteKind},
    domain::{
        history::HistoryStatus,
        ids::*,
        secret::Secret,
        server::AuthMethod,
        session::SessionKind,
        transfer::{ConflictChoice, TransferJob, TransferStatus},
    },
    error::{CredentialKind, ErrorCode, ErrorDetails},
    events::{EventBody, SessionCloseReason},
};
use openssh_support::OpenSsh;
use std::{fs, os::unix::fs::PermissionsExt, sync::Arc, time::Duration};
use support::*;

#[path = "support/openssh.rs"]
mod openssh_support;

async fn ready() -> (TestApp, OpenSsh, ServerId) {
    let (app, ssh) = (TestApp::start().await, OpenSsh::start());
    let server = app
        .add_server(ssh.port, AuthMethod::PrivateKey, Some(&ssh.key()))
        .await;
    app.trust(server, None).await;
    (app, ssh, server)
}

async fn closed(app: &mut TestApp, id: SessionId) -> (SessionCloseReason, Option<u32>) {
    app.wait_for(|event| match event {
        EventBody::SessionClosed(closed) if closed.session_id == id => {
            Some((closed.reason, closed.exit_code))
        }
        _ => None,
    })
    .await
}

async fn job(app: &mut TestApp, mut pick: impl FnMut(&TransferJob) -> bool) -> TransferJob {
    app.wait_for(|event| match event {
        EventBody::TransferUpdated(job) if pick(job) => Some(job.clone()),
        _ => None,
    })
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_a_terminal_from_first_trust_to_exit_code() {
    let (mut app, _ssh, server) = ready().await;
    let screen = Arc::new(Screen::default());
    let id = app
        .state
        .sessions
        .open_terminal(request(server, None), None, SIZE, screen.clone())
        .await
        .unwrap()
        .session_id;
    app.state
        .sessions
        .write(id, b"stty size; echo $TERM\n".to_vec())
        .await
        .unwrap();
    screen.wait_for("24 80").await;
    screen.wait_for("xterm-256color\r").await;
    app.state
        .sessions
        .resize(
            id,
            nex_remote_lib::application::ports::TerminalSize {
                columns: 101,
                rows: 33,
            },
        )
        .await
        .unwrap();
    app.state
        .sessions
        .write(id, b"stty size\n".to_vec())
        .await
        .unwrap();
    screen.wait_for("33 101").await;
    app.state
        .sessions
        .write(id, b"exit 7\n".to_vec())
        .await
        .unwrap();
    assert_eq!(
        closed(&mut app, id).await,
        (SessionCloseReason::Exited, Some(7))
    );
    assert!(app.state.sessions.list().is_empty());

    app.state.shutdown().await;
    let app = TestApp::start_in(app.dir.clone(), CoreConfig::default()).await;
    let history = app.state.library.history(None).await.unwrap();
    assert_eq!(
        history.len(),
        1,
        "asking about the host key is not a connection"
    );
    assert_eq!(history[0].status, HistoryStatus::Disconnected);
    assert!(history[0].ended_at.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_host_key_blocks_until_the_old_one_is_revoked_and_the_old_key_stays_revoked() {
    let (app, mut ssh, server) = ready().await;
    app.state
        .connections
        .acquire(request(server, None))
        .await
        .map(drop)
        .unwrap();
    ssh.change_host_key();

    let error = app
        .state
        .connections
        .acquire(request(server, None))
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::SshHostKeyChanged);
    let Some(ErrorDetails::HostKey {
        trusted_fingerprints,
        fingerprint,
        ..
    }) = error.details.as_deref()
    else {
        panic!()
    };
    assert_eq!(trusted_fingerprints.len(), 1);
    assert_ne!(&trusted_fingerprints[0], fingerprint);

    assert!(matches!(
        error.details.as_deref(),
        Some(ErrorDetails::HostKey {
            pending_id: None,
            ..
        })
    ));

    let old = app.state.catalog.trusted_hosts().await.unwrap().remove(0);
    app.state.catalog.revoke_trusted_host(old.id).await.unwrap();
    app.trust(server, None).await;
    app.state
        .connections
        .acquire(request(server, None))
        .await
        .map(drop)
        .unwrap();

    ssh.restore_old_host_key();
    let error = app
        .state
        .connections
        .acquire(request(server, None))
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::SshHostKeyRevoked);
    assert!(
        error.details.is_none(),
        "a revoked key can't be trusted from the prompt"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn tabs_share_one_connection_and_all_end_when_it_drops() {
    let (mut app, _ssh, server) = ready().await;
    let screen = Arc::new(Screen::default());
    let (terminal, files) = tokio::join!(
        app.state
            .sessions
            .open_terminal(request(server, None), None, SIZE, screen.clone()),
        app.state.sessions.open_files(request(server, None)),
    );
    let (terminal, files) = (terminal.unwrap().session_id, files.unwrap().session_id);
    assert_eq!(app.state.library.history(None).await.unwrap().len(), 1);
    let mut kinds: Vec<_> = app
        .state
        .sessions
        .list()
        .iter()
        .map(|session| session.kind.as_str())
        .collect();
    kinds.sort();
    assert_eq!(
        kinds,
        [SessionKind::Sftp.as_str(), SessionKind::Terminal.as_str()]
    );

    app.state
        .sessions
        .write(terminal, b"kill -9 $PPID\n".to_vec())
        .await
        .unwrap();
    let mut left = vec![terminal, files];
    while !left.is_empty() {
        let (id, reason) = app
            .wait_for(|event| match event {
                EventBody::SessionClosed(closed) => Some((closed.session_id, closed.reason)),
                _ => None,
            })
            .await;
        assert_eq!(reason, SessionCloseReason::ConnectionLost);
        left.retain(|open| *open != id);
    }
    // A new tab gets a fresh connection, not the dead one.
    app.state
        .sessions
        .open_files(request(server, None))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn revoking_trust_stops_reuse_of_a_live_connection() {
    let (app, _ssh, server) = ready().await;
    let _live = app
        .state
        .connections
        .acquire(request(server, None))
        .await
        .unwrap();
    let host = app.state.catalog.trusted_hosts().await.unwrap().remove(0);
    app.state
        .catalog
        .delete_trusted_host(host.id)
        .await
        .unwrap();
    let error = app
        .state
        .connections
        .acquire(request(server, None))
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::SshHostKeyUnknown);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_of_output_waits_for_the_screen_and_can_be_interrupted() {
    let (mut app, _ssh, server) = ready().await;
    let screen = Arc::new(Screen::default());
    let id = app
        .state
        .sessions
        .open_terminal(request(server, None), None, SIZE, screen.clone())
        .await
        .unwrap()
        .session_id;
    app.state
        .sessions
        .write(id, b"yes flooding\n".to_vec())
        .await
        .unwrap();
    let limit = CoreConfig::default().terminal_pause_bytes;
    eventually("the pause", || screen.0.lock().unwrap().len() >= limit).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let held = screen.0.lock().unwrap().len();
    assert!(
        held < limit + (64 + 32) * 1024,
        "{held} bytes were sent without acknowledgement"
    );

    app.state.sessions.write(id, vec![3]).await.unwrap();
    app.state
        .sessions
        .write(id, b"echo still-$((40+2))\n".to_vec())
        .await
        .unwrap();
    let (sessions, draining) = (app.state.sessions.clone(), screen.clone());
    let drain = tokio::spawn(async move {
        let mut seen = 0;
        loop {
            let len = draining.0.lock().unwrap().len();
            sessions.acknowledge(id, len - seen);
            seen = len;
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    });
    screen.wait_for("still-42").await;
    drain.abort();
    app.state.sessions.close(id);
    assert_eq!(closed(&mut app, id).await.0, SessionCloseReason::Closed);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_encrypted_key_asks_for_its_passphrase_and_remembers_it_after_login() {
    let (app, ssh) = (TestApp::start().await, OpenSsh::start());
    let server = app
        .add_server(
            ssh.port,
            AuthMethod::PrivateKey,
            Some(&ssh.dir.path().join("locked")),
        )
        .await;
    // The server is verified before the user is asked for anything.
    app.trust(server, None).await;
    for secret in [None, Some("wrong")] {
        let error = app
            .state
            .connections
            .acquire(request(server, secret))
            .await
            .err()
            .unwrap();
        assert_eq!(error.code, ErrorCode::SshCredentialRequired);
        assert_eq!(
            error.details.as_deref(),
            Some(&ErrorDetails::Credential {
                credential: CredentialKind::Passphrase
            })
        );
    }
    let mut remember = request(server, Some("open sesame"));
    remember.remember = true;
    drop(app.state.connections.acquire(remember).await.unwrap());
    assert_eq!(app.vault.secrets(), ["open sesame"]);
    app.state
        .connections
        .acquire(request(server, None))
        .await
        .map(drop)
        .unwrap();

    app.state.shutdown().await;
    for file in fs::read_dir(app.dir.path().join("data")).unwrap() {
        let bytes = fs::read(file.unwrap().path()).unwrap();
        assert!(
            !bytes.windows(11).any(|part| part == b"open sesame"),
            "a secret reached the database"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn browses_and_changes_remote_files() {
    let (app, ssh, server) = ready().await;
    let root = ssh.dir.path().join("files");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("รายงาน.txt"), "hello").unwrap();
    std::os::unix::fs::symlink(root.join("sub"), root.join("link")).unwrap();
    std::os::unix::fs::symlink("/nowhere", root.join("broken")).unwrap();
    let path = root.to_str().unwrap();
    let id = app
        .state
        .sessions
        .open_files(request(server, None))
        .await
        .unwrap()
        .session_id;
    let sessions = &app.state.sessions;

    let entries = sessions.list_files(id, path).await.unwrap();
    let find = |name: &str| entries.iter().find(|entry| entry.name == name).unwrap();
    assert_eq!(
        (find("รายงาน.txt").kind, find("รายงาน.txt").size),
        (RemoteKind::File, Some(5))
    );
    assert_eq!(
        (find("link").kind, find("link").opens_as_directory),
        (RemoteKind::Symlink, true)
    );
    assert!(!find("broken").opens_as_directory);

    sessions.create_dir(id, path, "new").await.unwrap();
    assert_eq!(
        sessions.create_dir(id, path, "new").await.unwrap_err().code,
        ErrorCode::Conflict
    );
    assert_eq!(
        sessions
            .rename(id, &format!("{path}/new"), "sub")
            .await
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    assert!(
        sessions
            .rename(id, &format!("{path}/new"), "../escape")
            .await
            .is_err()
    );
    sessions
        .rename(id, &format!("{path}/new"), "renamed")
        .await
        .unwrap();
    sessions
        .delete(id, &format!("{path}/renamed"), true)
        .await
        .unwrap();
    fs::write(root.join("sub/keep"), "").unwrap();
    assert!(
        sessions
            .delete(id, &format!("{path}/sub"), true)
            .await
            .is_err()
    );
    assert!(root.join("sub/keep").exists());
    assert_eq!(
        sessions.list_files(id, "/no/such").await.unwrap_err().code,
        ErrorCode::SftpNotFound
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn uploads_and_settles_conflicts() {
    let (mut app, ssh, server) = ready().await;
    let (local, remote) = (ssh.dir.path().join("a.txt"), ssh.dir.path().join("remote"));
    fs::create_dir(&remote).unwrap();
    let content: Vec<u8> = (0..3_000_000u32).map(|n| (n % 251) as u8).collect();
    fs::write(&local, &content).unwrap();
    let dir = remote.to_str().unwrap();
    let id = app
        .state
        .sessions
        .open_files(request(server, None))
        .await
        .unwrap()
        .session_id;
    let access = app.state.sessions.file_access(id).unwrap();
    let transfers = app.state.transfers.clone();
    let upload = || transfers.upload(access.clone(), dir, vec![local.clone()]);

    upload().await.unwrap();
    let done = job(&mut app, |job| job.status.is_finished()).await;
    assert_eq!(
        (done.status, done.transferred_bytes),
        (TransferStatus::Completed, 3_000_000)
    );
    assert_eq!(fs::read(remote.join("a.txt")).unwrap(), content);

    fs::write(remote.join("a.txt"), "original").unwrap();
    fs::set_permissions(remote.join("a.txt"), fs::Permissions::from_mode(0o640)).unwrap();
    for (choice, status) in [
        (ConflictChoice::Skip, TransferStatus::Cancelled),
        (ConflictChoice::KeepBoth, TransferStatus::Completed),
        (ConflictChoice::Overwrite, TransferStatus::Completed),
    ] {
        upload().await.unwrap();
        let waiting = job(&mut app, |job| job.needs_decision).await;
        assert_eq!(fs::read(remote.join("a.txt")).unwrap(), b"original");
        transfers.resolve(waiting.id, choice).unwrap();
        assert_eq!(
            job(&mut app, |job| job.id == waiting.id
                && job.status.is_finished())
            .await
            .status,
            status
        );
    }
    assert_eq!(fs::read(remote.join("a (2).txt")).unwrap(), content);
    assert_eq!(fs::read(remote.join("a.txt")).unwrap(), content);
    assert_eq!(
        fs::metadata(remote.join("a.txt"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o640
    );
    assert_eq!(
        fs::read_dir(&remote).unwrap().count(),
        2,
        "temporary files were left behind"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_and_cleans_up_after_cancelling() {
    let (mut app, ssh, server) = ready().await;
    let folder = ssh.dir.path().join("downloads");
    fs::create_dir(&folder).unwrap();
    fs::write(ssh.dir.path().join("small.bin"), vec![9; 700_000]).unwrap();
    // Sparse, so it takes no disk but is far too long to finish before the cancel.
    fs::File::create(ssh.dir.path().join("huge.bin"))
        .unwrap()
        .set_len(200 << 30)
        .unwrap();
    let id = app
        .state
        .sessions
        .open_files(request(server, None))
        .await
        .unwrap()
        .session_id;
    let access = app.state.sessions.file_access(id).unwrap();
    let remote = |name: &str| ssh.dir.path().join(name).to_str().unwrap().to_owned();

    app.state
        .transfers
        .download(access.clone(), vec![remote("small.bin")], &folder)
        .await
        .unwrap();
    let done = job(&mut app, |job| job.status.is_finished()).await;
    assert_eq!(done.status, TransferStatus::Completed, "{done:?}");
    assert_eq!(
        fs::read(folder.join("small.bin")).unwrap(),
        vec![9; 700_000]
    );

    app.state
        .transfers
        .download(access, vec![remote("huge.bin")], &folder)
        .await
        .unwrap();
    let moving =
        |job: &TransferJob| job.transferred_bytes > 0 && job.status == TransferStatus::Running;
    let id_of = job(&mut app, moving).await.id;
    app.state.transfers.set_paused(id_of, true);
    let paused = job(&mut app, |job| job.status == TransferStatus::Paused).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        app.state.transfers.list().await.unwrap()[0].transferred_bytes,
        paused.transferred_bytes
    );
    app.state.transfers.set_paused(id_of, false);
    // The files tab can close without stopping its transfers.
    app.state.sessions.close(id);
    let running = job(&mut app, |job| {
        job.transferred_bytes > 0 && job.status == TransferStatus::Running
    })
    .await;
    app.state.transfers.cancel(running.id);
    app.state.transfers.cancel(running.id);
    let ended = job(&mut app, |job| {
        job.id == running.id && job.status != TransferStatus::Running
    })
    .await;
    assert_eq!(ended.status, TransferStatus::Cancelled);
    assert_eq!(
        fs::read_dir(&folder).unwrap().count(),
        1,
        "a partial download was left behind"
    );
    assert_eq!(app.state.transfers.list().await.unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn shuts_down_in_time_with_work_running() {
    let (app, ssh, server) = ready().await;
    let screen = Arc::new(Screen::default());
    app.state
        .sessions
        .open_terminal(request(server, None), None, SIZE, screen)
        .await
        .unwrap();
    app.state
        .sessions
        .open_local_terminal(SIZE, false, Arc::new(Screen::default()))
        .await
        .unwrap();
    let id = app
        .state
        .sessions
        .open_files(request(server, None))
        .await
        .unwrap()
        .session_id;
    fs::File::create(ssh.dir.path().join("huge.bin"))
        .unwrap()
        .set_len(200 << 30)
        .unwrap();
    let access = app.state.sessions.file_access(id).unwrap();
    let path = ssh.dir.path().join("huge.bin").to_str().unwrap().to_owned();
    app.state
        .transfers
        .download(access, vec![path], app.dir.path())
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    assert!(
        app.state.shutdown().await,
        "work was still running at the deadline"
    );
    let error = app
        .state
        .connections
        .acquire(request(server, None))
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::ShuttingDown);

    let again = TestApp::start_in(app.dir.clone(), CoreConfig::default()).await;
    assert_eq!(
        again.state.transfers.list().await.unwrap()[0].status,
        TransferStatus::Cancelled
    );
    assert_eq!(
        again.state.library.history(None).await.unwrap()[0].status,
        HistoryStatus::Disconnected
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_server_times_out_or_can_be_cancelled() {
    let app = TestApp::start().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut input = server_input(port, AuthMethod::Password, None);
    input.connect_timeout = 1;
    let keep = nex_remote_lib::application::use_cases::catalog::SecretUpdate::Set {
        secret: Secret::new("x".into()),
    };
    let server = app
        .state
        .catalog
        .create_server(input, keep)
        .await
        .unwrap()
        .server
        .id;

    let error = app
        .state
        .connections
        .acquire(request(server, None))
        .await
        .err()
        .unwrap();
    assert_eq!((error.code, error.retryable), (ErrorCode::SshTimeout, true));

    let attempt = request(server, None);
    let id = attempt.attempt_id;
    let connections = app.state.connections.clone();
    let connecting =
        tokio::spawn(async move { connections.acquire(attempt).await.err().unwrap().code });
    tokio::time::sleep(Duration::from_millis(100)).await;
    app.state.connections.cancel(id);
    app.state.connections.cancel(id);
    assert_eq!(connecting.await.unwrap(), ErrorCode::Cancelled);

    app.state.shutdown().await;
    let app = TestApp::start_in(app.dir.clone(), CoreConfig::default()).await;
    let mut seen: Vec<_> = app
        .state
        .library
        .history(None)
        .await
        .unwrap()
        .into_iter()
        .map(|entry| entry.status.as_str())
        .collect();
    seen.sort();
    assert_eq!(seen, ["cancelled", "failed"]);
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn reads_the_state_of_a_linux_server() {
    let (mut app, _ssh, server) = ready().await;
    let sessions = &app.state.sessions;
    let id = sessions.open_monitor(request(server, None)).await.unwrap();
    let access = sessions.monitor_access(id).unwrap();
    let first = access.snapshot().await.unwrap();
    assert!(first.cpu.is_none() && first.core_count > 0);
    assert!(first.memory.unwrap().total > 0);
    assert!(!first.hostname.is_empty() && first.processes.total > 1);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let second = access.snapshot().await.unwrap();
    let cpu = second.cpu.unwrap();
    assert_eq!(cpu.cores.len(), second.core_count);
    assert!((0.0..=100.0).contains(&cpu.total));
    assert!(second.uptime_seconds > first.uptime_seconds);
    // Whether or not Docker is installed here, the answer must be understood.
    access.docker_report().await.unwrap();
    drop(access);
    sessions.close(id);
    assert_eq!(closed(&mut app, id).await.0, SessionCloseReason::Closed);
}

#[tokio::test(flavor = "multi_thread")]
async fn finds_the_git_branch_of_a_terminals_folder() {
    let (app, _ssh, server) = ready().await;
    let root = app.dir.path().canonicalize().unwrap();
    // A name that would run a command if it were not quoted.
    let inside = root.join("it's $(touch oops)/src");
    std::fs::create_dir_all(&inside).unwrap();
    let git = root.join("it's $(touch oops)/.git");
    std::fs::create_dir(&git).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/feature/cart\n").unwrap();

    let sessions = &app.state.sessions;
    let screen = Arc::new(Screen::default());
    let id = sessions
        .open_terminal(request(server, None), None, SIZE, screen.clone())
        .await
        .unwrap()
        .session_id;
    let info = |folder: &str| sessions.folder_info(id, folder.to_owned());
    let found = info(inside.to_str().unwrap()).await.unwrap();
    assert_eq!(found.branch.as_deref(), Some("feature/cart"));
    assert!(found.shell.is_some());
    assert_eq!(info("/").await.unwrap().branch, None);
    assert!(info("a\nb").await.is_err());

    // The prompts of Red Hat systems show only the last part of the folder.
    #[cfg(target_os = "linux")]
    {
        let go = "cd \"$HOME\"; cd '".to_owned() + root.to_str().unwrap();
        let go = go + "'; cd it*/src && echo mo''ved\n";
        sessions.write(id, go.into_bytes()).await.unwrap();
        screen.wait_for("moved").await;
        let found = info("src").await.unwrap();
        assert_eq!(found.branch.as_deref(), Some("feature/cart"));
    }
    sessions.close(id);
}
