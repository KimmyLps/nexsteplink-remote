//! Folder sync against a real OpenSSH server.
#![cfg(unix)]

#[path = "support/openssh.rs"]
mod openssh_support;
mod support;

use nex_remote_lib::{
    application::use_cases::sync::{SyncChoice, SyncStart},
    domain::{ids::*, server::AuthMethod, sync::*, transfer::TransferDirection},
    error::ErrorCode,
    events::EventBody,
};
use openssh_support::OpenSsh;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use support::*;

struct Setup {
    app: TestApp,
    _ssh: OpenSsh,
    pair: SyncPair,
    here: PathBuf,
    there: PathBuf,
}

async fn setup(direction: TransferDirection) -> Setup {
    let (app, ssh) = (TestApp::start().await, OpenSsh::start());
    let server_id = app
        .add_server(ssh.port, AuthMethod::PrivateKey, Some(&ssh.key()))
        .await;
    app.trust(server_id, None).await;
    let (here, there) = (app.dir.path().join("here"), app.dir.path().join("a/there"));
    let source = match direction {
        TransferDirection::Upload => &here,
        TransferDirection::Download => &there,
    };
    fs::create_dir_all(source).unwrap();
    let input = SyncPairInput {
        server_id,
        name: "Shop".into(),
        remote_path: there.to_str().unwrap().into(),
        direction,
        excludes: vec!["node_modules".into(), "*.log".into()],
    };
    let sync = &app.state.sync;
    let pair = sync.save(None, input, Some(here.clone())).await.unwrap();
    Setup {
        app,
        _ssh: ssh,
        pair,
        here,
        there,
    }
}

impl Setup {
    async fn compare(&self) -> SyncComparison {
        let start = SyncStart {
            pair_id: self.pair.id,
            attempt_id: AttemptId::new(),
            secret: None,
            remember: false,
        };
        self.app.state.sync.compare(start).await.unwrap()
    }

    async fn run(&mut self, copy: &[&str], delete: &[&str]) -> SyncRun {
        let texts = |paths: &[&str]| paths.iter().map(|&path| path.into()).collect();
        let choice = SyncChoice {
            copy: texts(copy),
            delete: texts(delete),
        };
        self.app.state.sync.run(self.pair.id, choice).await.unwrap();
        self.app
            .wait_for(|event| match event {
                EventBody::SyncUpdated(run) if run.state != SyncRunState::Running => {
                    Some(run.clone())
                }
                _ => None,
            })
            .await
    }
}

fn paths(comparison: &SyncComparison) -> Vec<&str> {
    comparison
        .rows
        .iter()
        .map(|row| row.path.as_str())
        .collect()
}

fn write(path: &Path, text: &str, age_seconds: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    let time = SystemTime::now() - Duration::from_secs(age_seconds);
    let file = fs::File::options().write(true).open(path).unwrap();
    file.set_modified(time).unwrap();
}

fn leftovers(dir: &Path) -> bool {
    fs::read_dir(dir).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .ends_with(".nexpart")
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn uploads_only_what_changed() {
    let mut test = setup(TransferDirection::Upload).await;
    let (here, there) = (test.here.clone(), test.there.clone());
    write(&here.join("index.html"), "one", 100);
    write(&here.join("src/it's a/ไฟล์.txt"), "deep", 100);
    write(&here.join("node_modules/x/y.js"), "no", 100);
    write(&here.join("debug.log"), "no", 100);
    fs::set_permissions(here.join("index.html"), fs::Permissions::from_mode(0o750)).unwrap();
    std::os::unix::fs::symlink("/etc", here.join("link")).unwrap();

    let first = test.compare().await;
    assert_eq!(paths(&first), ["index.html", "src/it's a/ไฟล์.txt"]);
    assert_eq!(first.skipped, ["link"]);
    let run = test.run(&["index.html", "src/it's a/ไฟล์.txt"], &[]).await;
    assert_eq!(
        (run.state, run.done_files, run.done_bytes),
        (SyncRunState::Finished, 2, 7)
    );
    assert!(run.failures.is_empty(), "{:?}", run.failures);
    assert_eq!(
        fs::read_to_string(there.join("src/it's a/ไฟล์.txt")).unwrap(),
        "deep"
    );
    let mode = fs::metadata(there.join("index.html"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o750);

    // A comparison is good for one run.
    let choice = SyncChoice {
        copy: vec!["index.html".into()],
        delete: vec![],
    };
    let error = test.app.state.sync.run(test.pair.id, choice).await;
    assert_eq!(error.unwrap_err().code, ErrorCode::ValidationFailed);

    // Touched without a change, changed at the same size, and only on the server.
    write(&here.join("index.html"), "one", 5);
    write(&here.join("src/it's a/ไฟล์.txt"), "DEEP", 5);
    write(&there.join("old/gone.txt"), "x", 50);
    let second = test.compare().await;
    assert_eq!(paths(&second), ["old/gone.txt", "src/it's a/ไฟล์.txt"]);
    assert_eq!(second.identical, 1);
    assert_eq!(second.rows[1].newer, Some(SyncSide::Local));
    let run = test.run(&["src/it's a/ไฟล์.txt"], &["old/gone.txt"]).await;
    assert!(run.failures.is_empty(), "{:?}", run.failures);
    assert_eq!(
        fs::read_to_string(there.join("src/it's a/ไฟล์.txt")).unwrap(),
        "DEEP"
    );
    assert!(!there.join("old").exists());
    let third = test.compare().await;
    assert_eq!((third.rows.len(), third.identical), (0, 2));
    assert!(!leftovers(&there));
    let pairs = test.app.state.sync.list().await.unwrap();
    assert!(pairs[0].last_synced_at.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn files_that_changed_after_comparing_are_left_alone() {
    let mut test = setup(TransferDirection::Upload).await;
    let (here, there) = (test.here.clone(), test.there.clone());
    for name in ["a", "b"] {
        write(&here.join(name), "mine", 5);
        write(&there.join(name), "theirs", 100);
    }
    write(&there.join("extra"), "x", 100);
    test.compare().await;
    write(&there.join("a"), "somebody else's", 1);
    write(&there.join("extra"), "in use again", 1);
    let run = test.run(&["a", "b"], &["extra"]).await;
    let failed: Vec<_> = run.failures.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(failed, ["a", "extra"]);
    assert_eq!((run.state, run.done_files), (SyncRunState::Finished, 3));
    assert_eq!(
        fs::read_to_string(there.join("a")).unwrap(),
        "somebody else's"
    );
    assert_eq!(fs::read_to_string(there.join("b")).unwrap(), "mine");
    assert!(there.join("extra").exists());
    // Only what the comparison showed as extra can be deleted.
    test.compare().await;
    let choice = SyncChoice {
        copy: vec![],
        delete: vec!["a".into()],
    };
    assert!(test.app.state.sync.run(test.pair.id, choice).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn downloads_and_cancels() {
    let mut test = setup(TransferDirection::Download).await;
    let (here, there) = (test.here.clone(), test.there.clone());
    write(&there.join("site/a.txt"), "new", 100);
    write(&here.join("site/local.txt"), "mine", 100);
    let comparison = test.compare().await;
    assert_eq!(paths(&comparison), ["site/a.txt", "site/local.txt"]);
    let run = test.run(&["site/a.txt"], &["site/local.txt"]).await;
    assert!(run.failures.is_empty(), "{:?}", run.failures);
    assert_eq!(fs::read_to_string(here.join("site/a.txt")).unwrap(), "new");
    assert!(!here.join("site/local.txt").exists());
    assert_eq!(test.compare().await.identical, 1);

    write(&there.join("site/a.txt"), &"big ".repeat(20_000_000), 1);
    test.compare().await;
    let sync = test.app.state.sync.clone();
    let id = test.pair.id;
    let stop = tokio::spawn(async move {
        while !sync.runs().iter().any(|run| run.done_bytes > 0) {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        sync.cancel(id);
    });
    let run = test.run(&["site/a.txt"], &[]).await;
    stop.await.unwrap();
    assert_eq!(run.state, SyncRunState::Cancelled);
    assert_eq!(fs::read_to_string(here.join("site/a.txt")).unwrap(), "new");
    assert!(!leftovers(&here.join("site")));
}
