#[allow(dead_code)]
#[path = "support/rancher.rs"]
mod rancher;
mod support;

use nex_remote_lib::{
    application::use_cases::rancher::{PodTarget, RancherConnect},
    domain::{
        ids::SessionId,
        rancher::{WorkloadKey, WorkloadKind},
        secret::Secret,
        session::SessionKind,
    },
    error::{AppResult, ErrorCode, ErrorDetails},
    events::{EventBody, SessionCloseReason},
};
use rancher::{FakeRancher, ShellTrouble, TOKEN};
use std::sync::Arc;
use support::*;

struct Setup {
    app: TestApp,
    rancher: FakeRancher,
    target: PodTarget,
    screen: Arc<Screen>,
}

impl Setup {
    async fn start() -> Self {
        let app = TestApp::start().await;
        let image = "registry.example.com/booking:1.0.0";
        let rancher = FakeRancher::start(&[("booking-uat/app", image)]).await;
        let request = |trust| RancherConnect {
            id: None,
            address: rancher.address.clone(),
            token: Secret::new(TOKEN.to_owned()),
            trust,
            vpn_id: None,
        };
        let error = app.state.rancher.connect(request(None)).await.unwrap_err();
        let Some(ErrorDetails::Certificate { fingerprint, .. }) = error.details.as_deref() else {
            panic!("{error:?}");
        };
        let view = app
            .state
            .rancher
            .connect(request(Some(fingerprint.clone())))
            .await
            .unwrap();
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
        Self {
            app,
            rancher,
            target,
            screen: Arc::default(),
        }
    }

    async fn open(&self) -> AppResult<SessionId> {
        let state = &self.app.state;
        state
            .sessions
            .open_pod_terminal(
                &state.rancher,
                self.target.clone(),
                SIZE,
                self.screen.clone(),
            )
            .await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_in_a_pod_works_like_any_terminal() {
    let mut setup = Setup::start().await;
    let id = setup.open().await.unwrap();
    let sessions = setup.app.state.sessions.clone();
    assert_eq!(sessions.list()[0].kind, SessionKind::Pod);
    setup.screen.wait_for("/app $ ").await;
    sessions.write(id, b"hello".to_vec()).await.unwrap();
    setup.screen.wait_for("heard hello").await;
    eventually("the size", || {
        setup
            .rancher
            .world
            .lock()
            .unwrap()
            .shell_size
            .contains("Width")
    })
    .await;
    // A folder in the pod must never be looked up on this computer.
    let error = sessions.folder_info(id, "/".into()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);

    sessions.write(id, b"exit 3".to_vec()).await.unwrap();
    let end = setup
        .app
        .wait_for(|event| match event {
            EventBody::SessionClosed(closed) => Some((closed.reason, closed.exit_code)),
            _ => None,
        })
        .await;
    assert_eq!(end, (SessionCloseReason::Exited, Some(3)));
    assert!(sessions.list().is_empty());

    let path = setup.rancher.world.lock().unwrap().shell_paths[0].clone();
    assert!(path.starts_with(
        "/k8s/clusters/local/api/v1/namespaces/booking-uat/pods/app-0-x/exec?container=app&"
    ));
    assert!(!path.contains(TOKEN));
}

#[tokio::test(flavor = "multi_thread")]
async fn says_why_a_pod_has_no_shell() {
    let setup = Setup::start().await;
    let missing = "Internal error occurred: failed to exec in container: OCI runtime exec failed: \
                   exec: \"/bin/sh\": stat /bin/sh: no such file or directory";
    let cases = [
        (ShellTrouble::Status(missing), ErrorCode::PodShellMissing),
        (
            ShellTrouble::Status("command terminated with exit code 127"),
            ErrorCode::PodShellMissing,
        ),
        (
            ShellTrouble::Status("container not found (\"app\")"),
            ErrorCode::PodNotRunning,
        ),
        (
            ShellTrouble::Answer(500, "unable to upgrade connection: container not found"),
            ErrorCode::PodNotRunning,
        ),
        (
            ShellTrouble::Answer(
                403,
                "pods \"app-0-x\" is forbidden: cannot create pods/exec",
            ),
            ErrorCode::RancherForbidden,
        ),
        (
            ShellTrouble::Answer(404, "pods \"app-0-x\" not found"),
            ErrorCode::PodGone,
        ),
    ];
    for (trouble, code) in cases {
        setup.rancher.world.lock().unwrap().shell_trouble = Some(trouble);
        assert_eq!(setup.open().await.unwrap_err().code, code);
    }
    assert!(setup.app.state.sessions.list().is_empty());

    let mut odd = setup.target.clone();
    odd.pod = "x/exec?container=y".into();
    let asked = setup.rancher.world.lock().unwrap().shell_paths.len();
    let state = &setup.app.state;
    let refused = state
        .sessions
        .open_pod_terminal(&state.rancher, odd, SIZE, setup.screen.clone())
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ValidationFailed);
    assert_eq!(setup.rancher.world.lock().unwrap().shell_paths.len(), asked);
}
