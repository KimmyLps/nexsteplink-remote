//! Terminals that go on without a connection, with a real OpenSSH server and a real tmux.
#![cfg(unix)]

#[path = "support/openssh.rs"]
mod openssh;
mod support;

use nex_remote_lib::{
    application::{
        ports::{TerminalSink, TerminalSize},
        use_cases::{kept::KeepRequest, sessions::TerminalOpened},
    },
    domain::{
        ids::{KeptId, ServerId, SessionId},
        kept::{Ending, Keeping, LeftWork, Snapshot},
        server::AuthMethod,
    },
    events::{EventBody, SessionCloseReason},
};
use openssh::OpenSsh;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::Command,
    sync::{Arc, Mutex},
};
use support::*;

const SIZE: TerminalSize = TerminalSize {
    columns: 90,
    rows: 12,
};

#[derive(Default)]
struct Sink {
    screen: Screen,
    shown: Mutex<Vec<Snapshot>>,
}

impl TerminalSink for Sink {
    fn send(&self, data: Vec<u8>) -> bool {
        self.screen.send(data)
    }

    fn show(&self, snapshot: Snapshot) -> bool {
        self.shown.lock().unwrap().push(snapshot);
        true
    }
}

impl Sink {
    fn last(&self) -> Option<Snapshot> {
        self.shown.lock().unwrap().last().cloned()
    }
}

struct Place {
    app: TestApp,
    server: OpenSsh,
    id: ServerId,
}

impl Place {
    /// `TMUX_TO_TEST` tries another version than the one that is installed.
    async fn new() -> Self {
        let server = OpenSsh::start();
        let app = TestApp::start().await;
        let id = app
            .add_server(server.port, AuthMethod::PrivateKey, Some(&server.key()))
            .await;
        app.trust(id, None).await;
        let place = Self { app, server, id };
        let program = std::env::var("TMUX_TO_TEST").unwrap_or_else(|_| {
            let found = Command::new("sh").args(["-c", "command -v tmux"]).output();
            let path = String::from_utf8(found.unwrap().stdout).unwrap();
            assert!(!path.is_empty(), "these tests need tmux");
            path.trim().into()
        });
        // Each has a tmux of its own, which ends with its last terminal.
        let dir = place.server.dir.path().display().to_string();
        place.tmux(&format!(
            "#!/bin/sh\nTMUX_TMPDIR='{dir}' exec {program} \"$@\"\n"
        ));
        place
    }

    fn tmux(&self, script: &str) {
        let bin = self.server.dir.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("tmux"), script).unwrap();
        fs::set_permissions(bin.join("tmux"), fs::Permissions::from_mode(0o755)).unwrap();
    }

    async fn open(&self, kept: KeptId, sink: &Arc<Sink>) -> TerminalOpened {
        let keep = KeepRequest {
            id: kept,
            history: 2000,
        };
        self.app
            .state
            .sessions
            .open_terminal(request(self.id, None), Some(keep), SIZE, sink.clone())
            .await
            .unwrap()
    }

    async fn write(&self, session: SessionId, text: &str) {
        let sessions = &self.app.state.sessions;
        sessions.write(session, text.into()).await.unwrap();
    }

    async fn ended(&mut self, session: SessionId) -> SessionCloseReason {
        self.app
            .wait_for(|event| match event {
                EventBody::SessionClosed(closed) if closed.session_id == session => {
                    Some(closed.reason)
                }
                _ => None,
            })
            .await
    }

    async fn left(&self, kept: KeptId) -> Option<LeftWork> {
        let all = self.app.state.kept.list(self.id).await.unwrap();
        all.into_iter().find(|one| one.id == kept)
    }

    /// Ends the server's side of the connection, as a broken network would.
    async fn drop_connection(&self) {
        let screen = Arc::new(Screen::default());
        let sessions = &self.app.state.sessions;
        let opened = sessions
            .open_terminal(request(self.id, None), None, SIZE, screen)
            .await
            .unwrap();
        assert_eq!(opened.keeping, Keeping::Off);
        self.write(opened.session_id, "kill -9 $PPID\n").await;
    }
}

#[tokio::test]
async fn work_goes_on_while_the_connection_is_gone() {
    let mut place = Place::new().await;
    let (kept, sink) = (KeptId::new(), Arc::new(Sink::default()));
    let opened = place.open(kept, &sink).await;
    assert_eq!(opened.keeping, Keeping::New);
    let id = opened.session_id;
    place
        .write(id, "sh -c 'echo \"$TERM [$TMUX]\"; stty size; printf \"\\033]133;D;3\\007\\033[31mสวัสดี\\033[0m\\n\"'\r")
        .await;
    sink.screen
        .wait_for("xterm-256color []\r\n12 90\r\n\x1b]133;D;3\x07\x1b[31mสวัสดี\x1b[0m\r\n")
        .await;
    assert!(!sink.last().unwrap().is_back);

    place
        .write(
            id,
            "sh -c 'echo began; sleep 2; seq 1 40; echo went on; read x; echo got $x'\r",
        )
        .await;
    sink.screen.wait_for("began\r\n").await;
    place.drop_connection().await;
    assert_eq!(place.ended(id).await, SessionCloseReason::ConnectionLost);
    tokio::time::sleep(std::time::Duration::from_millis(2300)).await;

    let keep = KeepRequest {
        id: kept,
        history: 2000,
    };
    let again = Arc::new(Sink::default());
    let opened = place
        .app
        .state
        .sessions
        .open_terminal_again(request(place.id, None), keep, SIZE, again.clone())
        .await
        .unwrap();
    assert_eq!(opened.keeping, Keeping::Back);
    eventually("the snapshot", || again.last().is_some()).await;
    let snapshot = again.last().unwrap();
    assert!(snapshot.is_back && snapshot.drawn.is_none());
    for text in ["สวัสดี", "began", "\n1", "\n40", "went on"] {
        assert!(snapshot.text.contains(text), "{text:?} in {snapshot:?}");
    }
    assert!(snapshot.text.contains("\x1b[31m"));
    place.write(opened.session_id, "ไทย\r").await;
    again.screen.wait_for("got ไทย\r\n").await;
    // Nothing that was there before is sent a second time.
    assert!(!again.screen.text().contains("went on"));

    // With nothing running, closing ends it.
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    place.app.state.sessions.close(opened.session_id);
    assert_eq!(
        place.ended(opened.session_id).await,
        SessionCloseReason::Closed
    );
    assert_eq!(place.left(kept).await, None);
    assert_eq!(place.app.state.kept.servers().await.unwrap(), []);
}

#[tokio::test]
async fn work_can_be_left_found_and_stopped() {
    let mut place = Place::new().await;
    let (kept, sink) = (KeptId::new(), Arc::new(Sink::default()));
    let id = place.open(kept, &sink).await.session_id;
    place.write(id, "echo ready; sleep 300\r").await;
    sink.screen.wait_for("ready\r\n").await;
    // The app doesn't know of it here, so it is not ended.
    place.app.state.sessions.close(id);
    place.ended(id).await;
    let left = place.left(kept).await.unwrap();
    assert!(left.is_running && left.seconds.is_some_and(|seconds| seconds < 60));
    assert_eq!(left.command.as_deref(), Some("sleep 300"));
    assert_eq!(place.app.state.kept.servers().await.unwrap(), [place.id]);

    let id = place.open(kept, &sink).await.session_id;
    eventually("the snapshot", || {
        sink.last().is_some_and(|one| one.is_back)
    })
    .await;
    assert!(place.left(kept).await.unwrap().is_attached);
    let ending = Ending::Leave("./migrate.sh 'a b' ไทย".into());
    place.app.state.sessions.close_as(id, ending);
    place.ended(id).await;
    let left = place.left(kept).await.unwrap();
    assert_eq!(left.command.as_deref(), Some("./migrate.sh 'a b' ไทย"));

    place.app.state.kept.stop(place.id, kept).await.unwrap();
    assert_eq!(place.left(kept).await, None);

    // Its name begins a new one then, and leaving the shell ends that.
    let again = Arc::new(Sink::default());
    let opened = place.open(kept, &again).await;
    assert_eq!(opened.keeping, Keeping::New);
    place.write(opened.session_id, "exit\r").await;
    assert_eq!(
        place.ended(opened.session_id).await,
        SessionCloseReason::Exited
    );
}

#[tokio::test]
async fn a_program_that_draws_comes_back_with_its_modes() {
    let mut place = Place::new().await;
    let (kept, sink) = (KeptId::new(), Arc::new(Sink::default()));
    let id = place.open(kept, &sink).await.session_id;
    let draw =
        r"printf 'behind\n\033[?1049h\033[2J\033[H\033[?1002h\033[?1006h\033[?1hdrawn'; sleep 300";
    place.write(id, &format!("{draw}\r")).await;
    sink.screen.wait_for("\x1b[?1hdrawn").await;
    place.app.state.sessions.close(id);
    place.ended(id).await;

    let again = Arc::new(Sink::default());
    let id = place.open(kept, &again).await.session_id;
    eventually("the snapshot", || again.last().is_some()).await;
    let snapshot = again.last().unwrap();
    assert!(snapshot.text.contains("\nbehind"), "{snapshot:?}");
    assert!(snapshot.behind.ends_with(";1H"), "{}", snapshot.behind);
    assert!(snapshot.drawn.unwrap().starts_with("drawn"));
    for mode in ["\x1b[?1h", "\x1b[?1002h", "\x1b[?1006h", "\x1b[1;6H"] {
        assert!(snapshot.state.contains(mode), "{mode:?}");
    }
    place.app.state.sessions.close_as(id, Ending::Stop);
    place.ended(id).await;
    assert_eq!(place.left(kept).await, None);
}

#[tokio::test]
async fn a_flood_ends_when_it_is_stopped() {
    let mut place = Place::new().await;
    let (kept, sink) = (KeptId::new(), Arc::new(Sink::default()));
    let id = place.open(kept, &sink).await.session_id;
    place.write(id, "yes flood\r").await;
    sink.screen.wait_for("flood\r\nflood").await;
    // Nothing is acknowledged here, so the app soon stops reading. tmux may not wait for it.
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    place.write(id, "\x03").await;
    place.write(id, "echo sto''pped\r").await;
    let sessions = place.app.state.sessions.clone();
    eventually("the end of the flood", || {
        sessions.acknowledge(id, usize::MAX);
        let shown = sink.last().is_some_and(|one| one.text.contains("stopped"));
        shown || sink.screen.text().contains("stopped")
    })
    .await;
    place.app.state.sessions.close_as(id, Ending::Stop);
    place.ended(id).await;
}

#[tokio::test]
async fn a_server_without_a_usable_tmux_gets_a_usual_terminal() {
    let mut place = Place::new().await;
    assert!(place.app.state.kept.check(place.id).await.unwrap().can_keep);
    place.tmux("#!/bin/sh\necho tmux 1.8\n");
    let check = place.app.state.kept.check(place.id).await.unwrap();
    assert!(!check.can_keep);
    assert_eq!(check.version.as_deref(), Some("1.8"));
    let sink = Arc::new(Sink::default());
    let opened = place.open(KeptId::new(), &sink).await;
    assert_eq!(opened.keeping, Keeping::OldTmux);
    place.write(opened.session_id, "echo us''ual\r").await;
    sink.screen.wait_for("usual").await;
    assert_eq!(sink.last(), None);
    place.app.state.sessions.close(opened.session_id);
    place.ended(opened.session_id).await;
}
