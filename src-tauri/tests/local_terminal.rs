mod support;

use nex_remote_lib::events::{EventBody, SessionCloseReason};
use std::sync::Arc;
use support::*;

#[tokio::test(flavor = "multi_thread")]
async fn runs_the_default_shell_and_reports_its_exit() {
    let mut app = TestApp::start().await;
    let screen = Arc::new(Screen::default());
    let id = app
        .state
        .sessions
        .open_local_terminal(SIZE, screen.clone())
        .await
        .unwrap();
    // The Windows console asks where the cursor is and waits for the terminal to answer.
    #[cfg(windows)]
    app.state
        .sessions
        .write(id, b"\x1b[1;1R".to_vec())
        .await
        .unwrap();
    app.state
        .sessions
        .write(id, b"echo sum-$(40+2)-$((40+2))\r".to_vec())
        .await
        .unwrap();
    // PowerShell evaluates the first form and POSIX shells the second.
    screen.wait_for("42").await;
    app.state
        .sessions
        .write(id, b"exit 3\r".to_vec())
        .await
        .unwrap();
    let end = app
        .wait_for(|event| match event {
            EventBody::SessionClosed(closed) if closed.session_id == id => {
                Some((closed.reason, closed.exit_code))
            }
            _ => None,
        })
        .await;
    assert_eq!(end, (SessionCloseReason::Exited, Some(3)));
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_the_tab_ends_the_shell() {
    let mut app = TestApp::start().await;
    let id = app
        .state
        .sessions
        .open_local_terminal(SIZE, Arc::new(Screen::default()))
        .await
        .unwrap();
    app.state.sessions.close(id);
    app.wait_for(|event| {
        matches!(event, EventBody::SessionClosed(closed) if closed.session_id == id).then_some(())
    })
    .await;
    assert!(app.state.sessions.list().is_empty());
    assert!(app.state.shutdown().await);
}
