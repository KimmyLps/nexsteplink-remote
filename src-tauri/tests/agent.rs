//! Login through ssh-agent. Alone in its binary, because it sets SSH_AUTH_SOCK.
#![cfg(unix)]

#[path = "support/openssh.rs"]
mod openssh_support;
mod support;

use nex_remote_lib::{domain::server::AuthMethod, error::ErrorCode};
use openssh_support::OpenSsh;
use std::process::{Child, Command, Stdio};
use support::*;

struct Agent(Child);

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn logs_in_with_the_right_key_among_the_agents_keys() {
    let ssh = OpenSsh::start();
    let socket = ssh.dir.path().join("agent");
    let agent = Command::new("ssh-agent")
        .arg("-D")
        .arg("-a")
        .arg(&socket)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let _agent = Agent(agent);
    // SAFETY: no other thread exists in this test binary yet.
    unsafe { std::env::set_var("SSH_AUTH_SOCK", &socket) };

    tokio::runtime::Runtime::new().unwrap().block_on(async {
        eventually("the agent", || socket.exists()).await;
        let app = TestApp::start().await;
        let server = app.add_server(ssh.port, AuthMethod::Agent, None).await;
        let connect = || async {
            app.state
                .connections
                .acquire(request(server, None))
                .await
                .map(drop)
        };
        assert_eq!(
            connect().await.unwrap_err().code,
            ErrorCode::SshAgentUnavailable,
            "no keys yet"
        );

        openssh_support::keygen(&ssh.dir.path().join("other"), "");
        let add = |key| {
            let added = Command::new("ssh-add")
                .arg("-q")
                .arg(ssh.dir.path().join(key))
                .status()
                .unwrap();
            assert!(added.success());
        };
        add("other");
        app.trust(server, None).await;
        assert_eq!(connect().await.unwrap_err().code, ErrorCode::SshAuthFailed);
        add("user");
        connect().await.unwrap();

        std::fs::remove_file(&socket).unwrap();
        app.state.shutdown().await;
        let app = TestApp::start_in(app.dir.clone(), Default::default()).await;
        let error = app
            .state
            .connections
            .acquire(request(server, None))
            .await
            .err()
            .unwrap();
        assert_eq!(error.code, ErrorCode::SshAgentUnavailable, "{error}");
    });
}
