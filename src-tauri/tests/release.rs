//! Releases from the code to Rancher, against a real OpenSSH server and real git.
#![cfg(unix)]

#[path = "support/openssh.rs"]
mod openssh_support;
#[path = "support/rancher.rs"]
mod rancher_support;
mod support;

use nex_remote_lib::{
    application::{
        config::CoreConfig,
        use_cases::{rancher::*, releases::*},
    },
    domain::{ids::*, rancher::*, release::*, secret::Secret, server::*},
    error::{ErrorCode, ErrorDetails},
};
use openssh_support::OpenSsh;
use rancher_support::{FakeRancher, TOKEN};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};
use support::*;
use tempfile::TempDir;

const IMAGE: &str = "registry.example.com:5555/group/project/booking";

fn sh(dir: &Path, script: &str) {
    let result = Command::new("sh")
        .args(["-ec", script])
        .current_dir(dir)
        // The tester's own settings, such as signed commits, would get in the way.
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.com")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.com")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{script}: {said}");
}

fn deployment(name: &str) -> String {
    format!("booking-{name}/app")
}

fn trust(address: &str, trust: Option<String>) -> RancherConnect {
    RancherConnect {
        id: None,
        address: address.to_owned(),
        token: Secret::new(TOKEN.to_owned()),
        trust,
    }
}

async fn connect(app: &TestApp, rancher: &FakeRancher) -> RancherView {
    let service = &app.state.rancher;
    let error = service
        .connect(trust(&rancher.address, None))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::RancherCertificate);
    let Some(ErrorDetails::Certificate { fingerprint, .. }) = error.details.as_deref() else {
        panic!("no certificate to compare");
    };
    let accepted = trust(&rancher.address, Some(fingerprint.clone()));
    service.connect(accepted).await.unwrap()
}

/// One app, with a folder, a branch and a namespace for each environment.
struct Team {
    app: TestApp,
    ssh: OpenSsh,
    rancher: FakeRancher,
    rancher_id: RancherId,
    names: Vec<&'static str>,
    ids: Vec<TrackId>,
    server: ServerId,
    code: TempDir,
}

impl Team {
    async fn start(names: &[&'static str]) -> Self {
        let config = CoreConfig {
            rollout_poll: Duration::from_millis(20),
            rollout_settle: Duration::from_millis(60),
            ..Default::default()
        };
        let app = TestApp::start_in(Arc::new(TempDir::new().unwrap()), config).await;
        let ssh = OpenSsh::start();
        let bin = ssh.dir.path().join("bin");
        fs::create_dir(&bin).unwrap();
        fs::write(bin.join("docker"), include_str!("support/docker.sh")).unwrap();
        fs::set_permissions(bin.join("docker"), fs::Permissions::from_mode(0o755)).unwrap();
        let server = app
            .add_server(ssh.port, AuthMethod::PrivateKey, Some(&ssh.key()))
            .await;
        app.trust(server, None).await;

        let code = TempDir::new().unwrap();
        sh(
            code.path(),
            "git init -q --bare origin.git
             git init -q work
             cd work
             echo one > app.txt
             git add .
             git commit -qm 'Begin'
             git remote add origin ../origin.git",
        );
        for name in names {
            let clone = format!(
                "git -C work push -q origin HEAD:refs/heads/{name}
                 git clone -q -b {name} origin.git {name}"
            );
            sh(code.path(), &clone);
        }
        let running: Vec<_> = names
            .iter()
            .map(|name| (deployment(name), format!("{IMAGE}/{name}:1.0.0")))
            .collect();
        let running: Vec<_> = running
            .iter()
            .map(|(name, image)| (name.as_str(), image.as_str()))
            .collect();
        let rancher = FakeRancher::start(&running).await;
        let rancher_id = connect(&app, &rancher).await.id;
        Self {
            ids: names.iter().map(|_| TrackId::new()).collect(),
            names: names.to_vec(),
            app,
            ssh,
            rancher,
            rancher_id,
            server,
            code,
        }
    }

    fn releases(&self) -> &Arc<ReleaseService> {
        &self.app.state.releases
    }

    async fn mark(&self, name: &str, environment: Environment) {
        let namespace = vec![format!("booking-{name}")];
        let service = &self.app.state.rancher;
        service
            .mark(self.rancher_id, "local".into(), namespace, environment)
            .await
            .unwrap();
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.code.path().join(name)
    }

    fn target(&self, name: &str) -> DeployTarget {
        DeployTarget {
            workload: WorkloadKey {
                rancher_id: self.rancher_id,
                cluster: "local".into(),
                namespace: format!("booking-{name}"),
                kind: WorkloadKind::Deployment,
                name: "app".into(),
            },
            container: None,
        }
    }

    fn deploy(&self, name: &str) -> Step {
        Step::Deploy {
            targets: vec![self.target(name)],
            auto: true,
            image: None,
        }
    }

    /// Builds again for each environment. The names say nothing about what they are.
    fn input(&self) -> ReleaseAppInput {
        let track = |(id, name): (&TrackId, &&str)| TrackInput {
            id: *id,
            name: format!("Stage {name}"),
            folder: self.folder(name).to_str().unwrap().to_owned(),
            branch: (*name).to_owned(),
            image: format!("{IMAGE}/{name}"),
            tag_rule: TagRule::Next,
            compare_with: CompareWith::Before,
            steps: vec![
                Step::Pull,
                Step::Build {
                    name: None,
                    command: "docker build -t {image}:{tag} .".into(),
                    server_id: None,
                },
                Step::Push,
                self.deploy(name),
            ],
        };
        ReleaseAppInput {
            name: "booking".into(),
            server_id: Some(self.server),
            share_id: None,
            tracks: self.ids.iter().zip(&self.names).map(track).collect(),
        }
    }

    async fn save(&self) -> ReleaseApp {
        self.releases().save(None, self.input()).await.unwrap()
    }

    async fn start_run(&self, at: usize, tag: &str) -> ReleaseRun {
        let id = self.ids[at];
        self.releases().start(id, Some(tag.into())).await.unwrap();
        self.rest(at).await
    }

    /// Waits until the run has ended or needs someone.
    async fn rest(&self, at: usize) -> ReleaseRun {
        let run = || {
            let runs = self.releases().runs();
            runs.into_iter()
                .find(|run| run.track_id == self.ids[at])
                .unwrap()
        };
        eventually("the run rests", || !run().state.is_busy()).await;
        run()
    }

    async fn go_on(&self, at: usize) -> ReleaseRun {
        let id = self.ids[at];
        let run = self.rest(at).await;
        let seen = run.planned.into_iter().map(|change| change.from).collect();
        self.releases().proceed(id, seen).unwrap();
        self.rest(at).await
    }

    async fn retry(&self, at: usize, change: impl FnOnce(&mut RetryRequest)) -> ReleaseRun {
        let mut request = RetryRequest {
            track_id: self.ids[at],
            tag: None,
            unchecked: false,
            use_existing: false,
        };
        change(&mut request);
        self.releases().retry(request).await.unwrap();
        self.rest(at).await
    }

    async fn go_back(&self, at: usize, to: BackTo) -> ReleaseRun {
        let id = self.ids[at];
        let plan = self.releases().plan_back(id, to).await.unwrap();
        assert_eq!(plan.missing, None);
        let seen = plan.changes.into_iter().map(|change| change.from).collect();
        self.releases().go_back(id, to, seen).await.unwrap();
        self.rest(at).await
    }

    fn output(&self, run: &ReleaseRun, step: usize) -> String {
        self.releases().output(run.id, step, 0).unwrap().text
    }

    /// Where the stand-in for Docker keeps images.
    fn images(&self) -> PathBuf {
        self.ssh.dir.path().join("images")
    }

    fn put_in_registry(&self, image: &str) {
        let registry = self.images().join("registry");
        fs::create_dir_all(&registry).unwrap();
        fs::write(registry.join(image.replace(['/', ':'], "_")), "old").unwrap();
    }

    fn running(&self, name: &str) -> String {
        let image = self.rancher.running(&deployment(name));
        image.rsplit(':').next().unwrap().to_owned()
    }
}

fn code_of(run: &ReleaseRun) -> ErrorCode {
    run.error.as_ref().expect("it should have failed").code
}

/// Three and four environments, in the team's own order and with names of their own.
#[tokio::test(flavor = "multi_thread")]
async fn each_environment_is_released_by_itself() {
    for names in [&["dev", "uat", "live"][..], &["dev", "sit", "uat", "live"]] {
        let team = Team::start(names).await;
        let last = names.len() - 1;
        for name in &names[..last] {
            team.mark(name, Environment::Staging).await;
        }
        team.save().await;
        for at in 0..last {
            // The one before it is asked about too, though it lies on another branch.
            let run = team.start_run(at, "1.0.1").await;
            assert_eq!(run.state, RunState::Done, "{:?}", run.error);
            let comparison = run.code.unwrap().comparison;
            assert_eq!(comparison.is_some(), at > 0);
            if let Some(comparison) = comparison {
                assert_eq!(comparison.result, CodeMatch::Same);
                assert_eq!(comparison.with, format!("Stage {}", names[at - 1]));
            }
            assert_eq!(team.running(names[at]), "1.0.1");
            assert_eq!(team.running(names[last]), "1.0.0");
        }

        // Nobody marked the last namespace, so it asks although the step is set to go ahead.
        sh(
            &team.folder("work"),
            "echo two > app.txt
             git commit -qam 'Fix the total'
             git push -q origin HEAD:refs/heads/live",
        );
        let run = team.start_run(last, "1.0.1").await;
        assert_eq!(run.state, RunState::Waiting);
        let comparison = run.code.as_ref().unwrap().comparison.clone().unwrap();
        assert_eq!(comparison.result, CodeMatch::Different);
        assert_eq!(comparison.ahead[0].subject, "Fix the total");
        assert_eq!(team.running("live"), "1.0.0");
        assert!(team.output(&run, 1).contains("live:1.0.1"));
        let run = team.go_on(last).await;
        assert_eq!(run.state, RunState::Done);
        assert_eq!(team.running("live"), "1.0.1");
        assert_eq!(team.rancher.world.lock().unwrap().strangers, 0);

        team.put_in_registry(&format!("{IMAGE}/live:1.0.0"));
        let run = team.go_back(last, BackTo::BeforeRun).await;
        assert_eq!(run.state, RunState::WentBack);
        assert_eq!(team.running("live"), "1.0.0");
        assert_eq!(team.running(names[last - 1]), "1.0.1");
        let history = team.releases().history(team.ids[last]).await.unwrap();
        assert_eq!(history[0].outcome, ReleaseOutcome::RolledBack);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn production_asks_whatever_the_setup_says() {
    let team = Team::start(&["dev", "live"]).await;
    team.mark("live", Environment::Production).await;
    team.save().await;
    let run = team.start_run(1, "1.0.1").await;
    assert_eq!(run.state, RunState::Waiting);

    // A yes counts only for what was on the screen.
    team.rancher
        .set(&deployment("live"), &format!("{IMAGE}/live:1.0.9"));
    let seen = run.planned.into_iter().map(|change| change.from).collect();
    team.releases().proceed(team.ids[1], seen).unwrap();
    let run = team.rest(1).await;
    assert_eq!(run.state, RunState::Moved);
    assert_eq!(team.running("live"), "1.0.9");
    assert_eq!(team.go_on(1).await.state, RunState::Done);
    assert_eq!(team.running("live"), "1.0.1");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_thrown_away_or_overwritten() {
    let team = Team::start(&["dev", "uat"]).await;
    team.mark("dev", Environment::Development).await;
    team.save().await;
    team.put_in_registry(&format!("{IMAGE}/dev:1.0.1"));

    let changed = team.folder("dev").join("app.txt");
    fs::write(&changed, "work in progress").unwrap();
    let run = team.start_run(0, "1.0.1").await;
    assert_eq!(code_of(&run), ErrorCode::ReleaseDirty);
    assert!(team.output(&run, 0).contains("app.txt"));
    assert_eq!(fs::read_to_string(&changed).unwrap(), "work in progress");

    sh(&team.folder("dev"), "git checkout -q app.txt");
    let run = team.retry(0, |_| {}).await;
    assert_eq!((code_of(&run), run.step), (ErrorCode::ReleaseTagExists, 1));
    let run = team
        .retry(0, |request| request.tag = Some("1.0.2".into()))
        .await;
    assert_eq!(run.state, RunState::Done);
    assert_eq!(team.running("dev"), "1.0.2");

    let again = team
        .releases()
        .start(team.ids[0], Some("1.0.2".into()))
        .await;
    assert_eq!(again.unwrap_err().code, ErrorCode::ReleaseTagUsed);

    // A registry that doesn't answer isn't an empty one.
    fs::write(team.images().join("registry-is-down"), "").unwrap();
    let run = team.start_run(0, "1.0.3").await;
    assert_eq!(code_of(&run), ErrorCode::ReleaseUnchecked);
    let run = team.retry(0, |request| request.unchecked = true).await;
    assert_eq!(run.state, RunState::Done);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_version_that_does_not_start_can_be_taken_back() {
    let team = Team::start(&["dev"]).await;
    team.mark("dev", Environment::Development).await;
    team.save().await;
    let bad = format!("{IMAGE}/dev:1.0.1");
    team.rancher.world.lock().unwrap().broken.insert(bad);
    let run = team.start_run(0, "1.0.1").await;
    assert_eq!(code_of(&run), ErrorCode::ReleaseRolloutFailed);
    let rollout = &team.app.state.rancher.rollouts()[0];
    assert_eq!(rollout.problem, Some(RolloutProblem::Crash));
    assert_eq!((rollout.old_ready, rollout.new_ready), (1, 0));

    // The registry was cleaned up meanwhile, so the old pods are better left alone.
    let old = format!("{IMAGE}/dev:1.0.0");
    let plan = team
        .releases()
        .plan_back(team.ids[0], BackTo::BeforeRun)
        .await
        .unwrap();
    assert_eq!(plan.missing.as_ref(), Some(&old));
    team.put_in_registry(&old);
    let run = team.go_back(0, BackTo::BeforeRun).await;
    assert_eq!(run.state, RunState::WentBack);
    assert_eq!(team.running("dev"), "1.0.0");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_older_release_can_be_taken_from_the_history() {
    let team = Team::start(&["dev"]).await;
    team.mark("dev", Environment::Development).await;
    team.save().await;
    for tag in ["1.0.1", "1.0.2"] {
        let run = team.start_run(0, tag).await;
        assert_eq!(run.state, RunState::Done, "{:?}", run.error);
    }
    let first = team.releases().history(team.ids[0]).await.unwrap().pop();
    let to = BackTo::Release {
        id: first.unwrap().id,
    };
    // Once in place of the run that has just ended, and once after closing it.
    let run = team.go_back(0, to).await;
    assert_eq!(run.state, RunState::WentBack);
    assert_eq!(team.running("dev"), "1.0.1");
    let run = team.start_run(0, "1.0.3").await;
    assert_eq!(run.state, RunState::Done, "{:?}", run.error);
    team.releases().close(team.ids[0]).unwrap();
    let run = team.go_back(0, to).await;
    assert_eq!(run.state, RunState::WentBack);
    assert_eq!(team.running("dev"), "1.0.1");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_folder_has_one_release_at_a_time() {
    let team = Team::start(&["dev", "uat"]).await;
    let mut input = team.input();
    input.tracks[1].folder = input.tracks[0].folder.clone();
    input.tracks[0].steps[1] = Step::Build {
        name: None,
        command: "echo $$ > pid; sleep 600".into(),
        server_id: None,
    };
    let saved = team.releases().save(None, input.clone()).await.unwrap();
    let first = team.ids[0];
    team.releases()
        .start(first, Some("1.0.1".into()))
        .await
        .unwrap();
    let pid = team.folder("dev").join("pid");
    eventually("the build runs", || {
        fs::read_to_string(&pid).is_ok_and(|id| id.ends_with('\n'))
    })
    .await;

    let other = team
        .releases()
        .start(team.ids[1], Some("1.0.1".into()))
        .await;
    assert_eq!(other.unwrap_err().code, ErrorCode::ReleaseFolderBusy);
    let edit = team.releases().save(Some(saved.id), input).await;
    assert_eq!(edit.unwrap_err().code, ErrorCode::Conflict);

    team.releases().stop(first);
    assert_eq!(team.rest(0).await.state, RunState::Stopped);
    let build = fs::read_to_string(&pid).unwrap();
    let is_gone = || {
        let mut kill = Command::new("kill");
        let result = kill.args(["-0", build.trim()]).output().unwrap();
        !result.status.success()
    };
    eventually("the build ends", is_gone).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_image_can_go_through_several_environments() {
    let team = Team::start(&["dev", "live"]).await;
    team.mark("dev", Environment::Development).await;
    let mut input = team.input();
    input.tracks.truncate(1);
    let mut last = team.deploy("live");
    if let Step::Deploy { image, .. } = &mut last {
        *image = Some(StepImage {
            name: format!("{IMAGE}/live"),
            source: ImageSource::Copy,
        });
    }
    input.tracks[0].steps.push(last);
    team.releases().save(None, input).await.unwrap();
    let run = team.start_run(0, "1.0.1").await;
    assert_eq!((run.state, run.step), (RunState::Waiting, 4));
    assert_eq!(team.running("dev"), "1.0.1");
    assert_eq!(team.go_on(0).await.state, RunState::Done);
    assert_eq!(team.running("live"), "1.0.1");
    let copy = team
        .images()
        .join("registry")
        .join(format!("{IMAGE}/live:1.0.1").replace(['/', ':'], "_"));
    assert_eq!(fs::read_to_string(copy).unwrap(), "one\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shared_file_names_no_ids_and_holds_no_token() {
    let team = Team::start(&["dev", "uat", "live"]).await;
    let saved = team.save().await;
    let file = team.code.path().join("booking.nexrelease.json");
    team.releases().export(saved.id, &file).await.unwrap();
    let text = fs::read_to_string(&file).unwrap();
    for own in [
        team.rancher_id.to_string(),
        team.server.to_string(),
        TOKEN.to_owned(),
        team.rancher.address.clone(),
    ] {
        assert!(!text.contains(&own), "{own} is in the file");
    }
    let shared = team.releases().read_shared(&file).await.unwrap();
    assert_eq!(shared.environments.len(), 3);
    assert_eq!(shared.environments[2].name, "Stage live");
}

#[tokio::test(flavor = "multi_thread")]
async fn rancher_shows_and_changes_what_the_account_may() {
    let image = |tag: &str| format!("{IMAGE}/dev:{tag}");
    let app = TestApp::start().await;
    let rancher = FakeRancher::start(&[("booking-dev/app", &image("1.0.0"))]).await;
    let service = &app.state.rancher;
    let view = connect(&app, &rancher).await;
    assert!(view.is_saved && !view.needs_token);
    assert_eq!(app.vault.secrets(), [TOKEN]);

    // A wrong token changes nothing about the one that works.
    let mut wrong = trust(&rancher.address, None);
    wrong.token = Secret::new("token-abcde:something-else".into());
    let refused = service.connect(wrong).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::RancherTokenRejected);
    let clusters = service.clusters(view.id).await.unwrap();
    assert_eq!(
        (clusters[0].id.as_str(), clusters[0].name.as_str()),
        ("local", "main")
    );

    let contents = service.load(view.id, "local").await.unwrap();
    assert_eq!(contents.namespaces[0].environment, None);
    let workload = &contents.workloads[0];
    assert!(workload.can_change);
    let change = |tag: &str, from: &str, confirmed| WorkloadChange {
        workload: workload.key.clone(),
        container: None,
        action: WorkloadAction::Version { tag: tag.into() },
        from: image(from),
        confirmed,
    };
    let unasked = service.change(change("1.0.1", "1.0.0", false)).await;
    assert_eq!(unasked.unwrap_err().code, ErrorCode::ValidationFailed);
    let late = service.change(change("1.0.1", "0.9.0", true)).await;
    assert_eq!(late.unwrap_err().code, ErrorCode::RancherChanged);
    assert_eq!(rancher.running("booking-dev/app"), image("1.0.0"));
    service
        .change(change("1.0.1", "1.0.0", true))
        .await
        .unwrap();
    let rollout = service.rollouts().remove(0);
    // The old pod still runs, also before anyone has looked at the pods.
    assert_eq!((rollout.old_ready, rollout.new_ready), (1, 0));
    assert_eq!(rancher.running("booking-dev/app"), image("1.0.1"));

    let detail = service.detail(workload.key.clone()).await.unwrap();
    assert_eq!(detail.revisions[0].containers[0].image, image("1.0.0"));
    rancher.world.lock().unwrap().is_read_only = true;
    let refused = service.change(change("1.0.2", "1.0.1", true)).await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::RancherForbidden);
}
