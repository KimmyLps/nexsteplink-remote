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
        use_cases::{rancher::*, releases::*, rounds::RoundService},
    },
    domain::{
        ids::*, login::*, logs::*, now_ms, rancher::*, release::*, round::*, secret::Secret,
        server::*,
    },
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

const PASSWORD: &str = "Correct horse 1";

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
        vpn_id: None,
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
            watch_poll: Duration::from_millis(20),
            watch_minute: Duration::from_millis(40),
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
            watch: None,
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
            run_as: None,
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
        eventually("the run rests", || {
            let state = run().state;
            !state.is_busy() && state != RunState::Watching
        })
        .await;
        run()
    }

    /// Does the work as root, which takes a password.
    async fn save_with_sudo(&self, with: SwitchWith) -> ReleaseApp {
        let dir = self.ssh.dir.path();
        for name in ["sudo", "su"] {
            let path = dir.join("bin").join(name);
            fs::write(&path, include_str!("support/sudo.sh")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(dir.join("password"), PASSWORD).unwrap();
        let mut input = self.input();
        input.run_as = Some(RunAs {
            with,
            user: "root".into(),
        });
        self.releases().save(None, input).await.unwrap()
    }

    fn run(&self, at: usize) -> ReleaseRun {
        let runs = self.releases().runs();
        runs.into_iter()
            .find(|run| run.track_id == self.ids[at])
            .unwrap()
    }

    async fn begin(&self, at: usize, tag: &str) {
        let start = self.releases().start(self.ids[at], Some(tag.into()));
        start.await.unwrap();
    }

    /// Waits for a question that has these words and answers it.
    async fn answer(
        &self,
        at: usize,
        words: &str,
        answer: Option<&str>,
        remember: bool,
    ) -> LoginQuestion {
        eventually(words, || {
            let run = self.run(at);
            assert!(run.state.is_busy(), "{words}: {:?}", run.error);
            run.question.is_some_and(|asked| asked.text.contains(words))
        })
        .await;
        let question = self.run(at).question.unwrap();
        let answer = LoginAnswer {
            track_id: self.ids[at],
            question_id: Some(question.id),
            answer: answer.map(|answer| Secret::new(answer.to_owned())),
            remember,
        };
        self.releases().answer(answer).unwrap();
        question
    }

    fn switches(&self) -> usize {
        let switches = fs::read_to_string(self.ssh.dir.path().join("switches"));
        switches.map_or(0, |lines| lines.lines().count())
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
async fn new_pods_are_watched_after_they_started() {
    let team = Team::start(&["dev"]).await;
    team.mark("dev", Environment::Development).await;
    let mut input = team.input();
    let long = |input: &mut ReleaseAppInput, minutes| {
        if let Some(Step::Deploy { watch, .. }) = input.tracks[0].steps.last_mut() {
            *watch = Some(minutes);
        }
    };
    long(&mut input, 60);
    let app = team.releases().save(None, input.clone()).await.unwrap();

    // Healthy so far, and the user has seen enough.
    team.begin(0, "1.0.1").await;
    let watching = || team.run(0).state == RunState::Watching;
    eventually("the pods are watched", watching).await;
    eventually("a pod was seen", || {
        team.run(0)
            .watch
            .is_some_and(|watch| !watch.pods.is_empty())
    })
    .await;
    team.releases().go_on(team.ids[0]).unwrap();
    eventually("the run ends", || team.run(0).state == RunState::Done).await;
    assert_eq!(team.run(0).steps[3].watched, Some(Watched::Unfinished));

    // Two falls are too many. Nothing goes back by itself.
    team.begin(0, "1.0.2").await;
    eventually("the pods are watched", watching).await;
    eventually("a pod was seen", || {
        team.run(0)
            .watch
            .is_some_and(|watch| !watch.pods.is_empty())
    })
    .await;
    let image = format!("{IMAGE}/dev:1.0.2");
    team.rancher.fall(&image, 1);
    eventually("one fall is noted", || {
        team.run(0).watch.is_some_and(|watch| watch.falls() == 1)
    })
    .await;
    assert_eq!(team.run(0).state, RunState::Watching);
    team.rancher.fall(&image, 2);
    eventually("it is unwell", || team.run(0).state == RunState::Unwell).await;
    let fallen = team.run(0).fallen.unwrap();
    assert!(fallen.has_previous);
    let end = fallen.end.unwrap();
    assert_eq!((end.reason.as_str(), end.exit_code), ("OOMKilled", 137));
    assert_eq!(team.running("dev"), "1.0.2");

    // The user keeps it: no second deploy, and the falls are still told at the end.
    team.releases().go_on(team.ids[0]).unwrap();
    eventually("the pods are watched", watching).await;
    let changes = team.rancher.world.lock().unwrap().deployments[&deployment("dev")].len();
    team.releases().go_on(team.ids[0]).unwrap();
    eventually("the run ends", || team.run(0).state == RunState::Done).await;
    assert_eq!(
        team.run(0).steps[3].watched,
        Some(Watched::Restarted { times: 2 })
    );
    let after = team.rancher.world.lock().unwrap().deployments[&deployment("dev")].len();
    assert_eq!(after, changes);

    // Unwell again, and this time the version before comes back.
    team.begin(0, "1.0.3").await;
    eventually("the pods are watched", watching).await;
    eventually("a pod was seen", || {
        team.run(0)
            .watch
            .is_some_and(|watch| !watch.pods.is_empty())
    })
    .await;
    team.rancher.fall(&format!("{IMAGE}/dev:1.0.3"), 5);
    eventually("it is unwell", || team.run(0).state == RunState::Unwell).await;
    let run = team.go_back(0, BackTo::BeforeRun).await;
    assert_eq!(run.state, RunState::WentBack);
    assert_eq!(team.running("dev"), "1.0.2");

    long(&mut input, 0);
    team.releases().save(Some(app.id), input).await.unwrap();
    let run = team.start_run(0, "1.0.4").await;
    assert_eq!((run.state, run.steps[3].watched), (RunState::Done, None));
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

#[tokio::test(flavor = "multi_thread")]
async fn a_release_runs_as_another_user_after_asking_once() {
    let team = Team::start(&["dev"]).await;
    team.mark("dev", Environment::Development).await;
    for (with, tag) in [
        (SwitchWith::Sudo, "1.0.1"),
        (SwitchWith::SudoSu, "1.0.2"),
        (SwitchWith::Su, "1.0.3"),
    ] {
        let app = team.save_with_sudo(with).await;
        let before = team.switches();
        team.begin(0, tag).await;
        let first = team.answer(0, "assword", Some("wrong"), false).await;
        assert!(first.is_secret && !first.is_again);
        let user = LoginFor::Account {
            user: "root".into(),
        };
        assert_eq!(first.login, user);
        let again = team.answer(0, "assword", Some(PASSWORD), false).await;
        assert!(again.is_again);
        let run = team.rest(0).await;
        assert_eq!(run.state, RunState::Done, "{with:?} {:?}", run.error);
        assert!(run.question.is_none());
        // Every step signed in, and nobody had to type it again.
        assert!(team.switches() - before > 3);
        for step in 0..3 {
            let output = team.output(&run, step);
            assert!(
                !output.contains(PASSWORD) && !output.contains("@@nex"),
                "{output}"
            );
        }
        assert!(team.output(&run, 1).contains("building"));
        assert!(team.releases().kept_answers().await.unwrap().is_empty());
        team.releases().close(team.ids[0]).unwrap();
        team.releases().delete(app.id).await.unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_password_is_kept_only_when_asked_to_and_only_when_right() {
    let team = Team::start(&["dev"]).await;
    team.mark("dev", Environment::Development).await;
    team.save_with_sudo(SwitchWith::Sudo).await;
    let (id, releases) = (team.ids[0], team.releases());

    // Turned down, and then wrong until sudo gives up.
    team.begin(0, "1.0.1").await;
    team.answer(0, "assword", None, true).await;
    let run = team.rest(0).await;
    assert_eq!(code_of(&run), ErrorCode::ReleaseSwitchFailed);
    let request = RetryRequest {
        track_id: id,
        tag: None,
        unchecked: false,
        use_existing: false,
    };
    releases.retry(request).await.unwrap();
    for _ in 0..3 {
        team.answer(0, "assword", Some("wrong"), true).await;
    }
    let run = team.rest(0).await;
    assert_eq!(code_of(&run), ErrorCode::ReleaseSwitchFailed);
    let error = run.error.unwrap();
    assert_eq!(error.message, "sudo: 3 incorrect password attempts");
    assert!(releases.kept_answers().await.unwrap().is_empty());

    // Outside a run there is nobody to ask.
    let error = releases.local_images(id, None).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ReleaseLoginNeeded);
    let password = Some(Secret::new(PASSWORD.into()));
    assert_eq!(releases.local_images(id, password).await.unwrap().len(), 1);

    releases.close(id).unwrap();
    team.begin(0, "1.0.1").await;
    team.answer(0, "assword", Some(PASSWORD), true).await;
    assert_eq!(team.rest(0).await.state, RunState::Done);
    let kept = releases.kept_answers().await.unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].question, "[sudo] password for dev:");
    // Nobody is asked now.
    let run = team.start_run(0, "1.0.2").await;
    assert_eq!(run.state, RunState::Done, "{:?}", run.error);
    assert_eq!(releases.local_images(id, None).await.unwrap().len(), 1);

    // It was changed on the server, so the kept one doesn't open anything any more.
    fs::write(team.ssh.dir.path().join("password"), "Other horse 2").unwrap();
    team.begin(0, "1.0.3").await;
    let asked = team
        .answer(0, "assword", Some("Other horse 2"), false)
        .await;
    assert!(asked.is_again);
    assert_eq!(team.rest(0).await.state, RunState::Done);
    releases.forget_answer(kept[0].id).await.unwrap();
    assert!(releases.kept_answers().await.unwrap().is_empty());
    assert!(!team.app.vault.secrets().contains(&PASSWORD.to_owned()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_registry_and_any_command_can_ask() {
    let team = Team::start(&["dev"]).await;
    team.mark("dev", Environment::Development).await;
    let mut input = team.input();
    let ask = "printf 'Deploy key PIN: '; read pin; printf 'Region? '; read region; echo \"$pin-$region\" > said";
    input.tracks[0].steps.insert(
        1,
        Step::Command {
            name: None,
            command: ask.into(),
            server_id: None,
        },
    );
    team.releases().save(None, input).await.unwrap();
    fs::create_dir_all(team.images()).unwrap();
    fs::write(team.images().join("locked"), PASSWORD).unwrap();

    team.begin(0, "1.0.1").await;
    let pin = team.answer(0, "PIN", Some("0042"), false).await;
    assert!(pin.is_secret);
    assert_eq!(pin.login, LoginFor::Command);
    let region = team.answer(0, "Region", Some("bkk"), false).await;
    assert!(!region.is_secret);
    // The registry is asked about the tag before the build, and wants to know who asks.
    let name = team.answer(0, "Username", Some("dev"), true).await;
    let registry = "registry.example.com:5555".to_owned();
    assert_eq!(name.login, LoginFor::Registry { registry });
    team.answer(0, "Password", Some("wrong"), true).await;
    // The name wasn't kept yet, because the sign-in failed.
    let name = team.answer(0, "Username", Some("dev"), true).await;
    assert!(name.is_again);
    team.answer(0, "Password", Some(PASSWORD), true).await;
    let run = team.rest(0).await;
    assert_eq!(run.state, RunState::Done, "{:?}", run.error);
    assert_eq!(
        fs::read_to_string(team.folder("dev").join("said")).unwrap(),
        "0042-bkk\n"
    );
    assert_eq!(team.releases().kept_answers().await.unwrap().len(), 2);

    // Signed out again. This time nobody has to be asked.
    fs::write(team.images().join("locked"), PASSWORD).unwrap();
    team.begin(0, "1.0.2").await;
    team.answer(0, "PIN", Some("1"), false).await;
    team.answer(0, "Region", Some("2"), false).await;
    let run = team.rest(0).await;
    assert_eq!(run.state, RunState::Done, "{:?}", run.error);
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_ends_what_another_user_runs() {
    let team = Team::start(&["dev"]).await;
    let mut app = team.save_with_sudo(SwitchWith::Sudo).await;
    let mut input = team.input();
    input.run_as = app.run_as.take();
    // Deaf to Ctrl+C, so only the end of the terminal is left.
    let command = "trap '' INT; echo $$ > pid; sleep 600";
    input.tracks[0].steps[1] = Step::Command {
        name: None,
        command: command.into(),
        server_id: None,
    };
    team.releases().save(Some(app.id), input).await.unwrap();
    team.begin(0, "1.0.1").await;
    team.answer(0, "assword", Some(PASSWORD), false).await;
    let pid = team.folder("dev").join("pid");
    eventually("the command runs", || {
        fs::read_to_string(&pid).is_ok_and(|id| id.ends_with('\n'))
    })
    .await;
    team.releases().stop(team.ids[0]);
    let id = fs::read_to_string(&pid).unwrap();
    eventually("the command ends", || {
        let kill = Command::new("kill").args(["-0", id.trim()]).output();
        !kill.unwrap().status.success()
    })
    .await;
}

/// Asked for again and again, without showing a line twice.
#[tokio::test]
async fn the_logs_of_every_pod_are_followed() {
    let team = Team::start(&["dev"]).await;
    let line = |ago: i64, text: &str| format!("{} {text}\n", utc_text(now_ms() - ago));
    let first = line(9000, "started") + &line(8000, "ERROR no database");
    team.rancher.world.lock().unwrap().log.clone_from(&first);
    let logs = &team.app.state.logs;
    let workload = team.target("dev").workload;
    logs.show(vec![LogPlace::Pods { workload }], 60).unwrap();
    let query = LogQuery {
        text: String::new(),
        level: LogLevel::Normal,
        minutes: 60,
        hidden: Vec::new(),
        names: Vec::new(),
        until: None,
        around: None,
        limit: 100,
    };
    eventually("the log is read", || logs.query(&query).total == 2).await;
    let page = logs.query(&query);
    assert_eq!((page.errors, page.lines[0].text.as_str()), (1, "started"));
    assert!(page.lines[0].origin.is_some());
    team.rancher.world.lock().unwrap().log = first + &line(0, "ready");
    eventually("the new line is here", || logs.query(&query).total == 3).await;
}

/* Several apps in one round */

impl Team {
    fn rounds(&self) -> &Arc<RoundService> {
        &self.app.state.rounds
    }

    async fn start_round(&self, tags: &[&str], stops_on_failure: bool) -> RoundId {
        let items = self.ids.iter().zip(tags).map(|(id, tag)| RoundItem {
            track_id: *id,
            tag: Some((*tag).to_owned()),
        });
        let input = RoundInput {
            items: items.collect(),
            stops_on_failure,
        };
        self.rounds().start(input).await.unwrap()
    }

    async fn round_is(&self, state: RoundState) -> Round {
        eventually(&format!("the round is {state:?}"), || {
            self.rounds()
                .get()
                .is_some_and(|round| round.state == state)
        })
        .await;
        self.rounds().get().unwrap()
    }

    /// What the user sees on the page.
    fn seen(&self) -> Vec<RoundSeen> {
        let ready = self.rounds().get().unwrap().ready;
        let runs = self.releases().runs();
        let seen = ready.into_iter().map(|track_id| {
            let run = runs.iter().find(|run| run.track_id == track_id).unwrap();
            let seen = run.planned.iter().map(|change| change.from.clone());
            RoundSeen {
                track_id,
                seen: seen.collect(),
            }
        });
        seen.collect()
    }

    fn break_build(&self, name: &str) {
        fs::remove_file(self.folder(name).join("app.txt")).unwrap();
        let commit =
            format!("cd {name} && git commit -qam 'Break it' && git push -q origin HEAD:{name}");
        sh(self.code.path(), &commit);
    }
}

#[tokio::test]
async fn a_round_builds_everything_before_one_yes_changes_it() {
    let team = Team::start(&["dev", "shop", "pay"]).await;
    team.mark("dev", Environment::Development).await;
    team.save().await;
    let id = team.start_round(&["1.0.1", "2.0.0", "3.0.0"], true).await;
    let round = team.round_is(RoundState::Asking).await;
    // The one that needs no yes changed as it was built. The rest are built and wait.
    assert_eq!(round.ready, team.ids[1..]);
    assert_eq!(team.running("dev"), "1.0.1");
    assert_eq!(
        (team.running("shop"), team.running("pay")),
        ("1.0.0".into(), "1.0.0".into())
    );
    assert!(team.images().join("registry").read_dir().unwrap().count() >= 3);
    let second = RoundInput {
        items: Vec::new(),
        stops_on_failure: true,
    };
    assert!(team.rounds().start(second).await.is_err());

    team.rounds().proceed(id, team.seen()).unwrap();
    team.round_is(RoundState::Done).await;
    assert_eq!(
        (team.running("shop"), team.running("pay")),
        ("2.0.0".into(), "3.0.0".into())
    );

    // Everything goes back, the last one first.
    for at in 0..3 {
        team.rest(at).await;
    }
    let plans = team.rounds().plan_back(id).await.unwrap();
    let order: Vec<_> = plans.iter().map(|one| one.track_id).collect();
    assert_eq!(order, [team.ids[2], team.ids[1], team.ids[0]]);
    let seen = plans.into_iter().map(|one| RoundSeen {
        track_id: one.track_id,
        seen: one
            .plan
            .unwrap()
            .changes
            .into_iter()
            .map(|change| change.from)
            .collect(),
    });
    team.rounds().go_back(id, seen.collect()).await.unwrap();
    for (at, name) in ["dev", "shop", "pay"].into_iter().enumerate() {
        assert_eq!(team.rest(at).await.state, RunState::WentBack);
        assert_eq!(team.running(name), "1.0.0");
    }
    assert!(team.rounds().get().unwrap().went_back);
    assert!(team.rounds().plan_back(id).await.unwrap().is_empty());
    team.rounds().close(id).unwrap();
    assert!(team.rounds().get().is_none());
}

#[tokio::test]
async fn a_failed_build_stops_the_round_before_anything_changes() {
    let team = Team::start(&["shop", "pay", "mail"]).await;
    team.save().await;
    team.break_build("pay");
    let id = team.start_round(&["2.0.0", "2.0.0", "2.0.0"], true).await;
    let round = team.round_is(RoundState::Halted).await;
    assert!(!round.is_halted_by_user && round.can_carry_on);
    assert!(!round.tracks[2].has_started);
    assert_eq!(team.run(1).state, RunState::Failed);
    for name in ["shop", "pay", "mail"] {
        assert_eq!(team.running(name), "1.0.0");
    }
    // The rest can still go out, and only those are part of the yes.
    team.rounds().carry_on(id).unwrap();
    let round = team.round_is(RoundState::Asking).await;
    assert_eq!(round.ready, [team.ids[0], team.ids[2]]);
    team.rounds().halt(id).unwrap();
    assert!(team.round_is(RoundState::Halted).await.is_halted_by_user);
    team.rounds().carry_on(id).unwrap();
    team.round_is(RoundState::Asking).await;
    team.rounds().proceed(id, team.seen()).unwrap();
    team.round_is(RoundState::Done).await;
    assert_eq!(
        (team.running("shop"), team.running("mail")),
        ("2.0.0".into(), "2.0.0".into())
    );
    assert_eq!(team.running("pay"), "1.0.0");

    // Chosen beforehand, a failure doesn't stop the others.
    for at in 0..3 {
        team.rest(at).await;
    }
    team.start_round(&["2.1.0", "2.1.0", "2.1.0"], false).await;
    let round = team.round_is(RoundState::Asking).await;
    assert_eq!(round.ready, [team.ids[0], team.ids[2]]);
}

#[tokio::test]
async fn a_round_stops_between_apps_and_asks_again_about_what_moved() {
    let team = Team::start(&["shop", "pay"]).await;
    team.save().await;
    let id = team.start_round(&["2.0.0", "2.0.0"], true).await;
    team.round_is(RoundState::Asking).await;
    let seen = team.seen();
    // Someone else deploys the first one after the user has looked.
    team.rancher
        .set(&deployment("shop"), &format!("{IMAGE}/shop:1.5.0"));
    team.rounds().proceed(id, seen).unwrap();
    eventually("the app asks by itself", || {
        team.run(0).state == RunState::Moved
    })
    .await;
    assert_eq!(team.running("shop"), "1.5.0");
    assert_eq!(team.rounds().get().unwrap().state, RoundState::Changing);
    team.rounds().halt(id).unwrap();
    team.round_is(RoundState::Halted).await;
    assert_eq!(team.running("pay"), "1.0.0");

    // A second yes for that one, and the round goes on where it was.
    team.go_on(0).await;
    team.rounds().carry_on(id).unwrap();
    team.round_is(RoundState::Done).await;
    assert_eq!(
        (team.running("shop"), team.running("pay")),
        ("2.0.0".into(), "2.0.0".into())
    );
}

#[tokio::test]
async fn a_round_asks_for_the_password_of_the_account_once() {
    let team = Team::start(&["shop", "pay"]).await;
    team.save_with_sudo(SwitchWith::SudoSu).await;
    let id = team.start_round(&["2.0.0", "2.0.0"], true).await;
    eventually("the first run began", || !team.releases().runs().is_empty()).await;
    team.answer(0, "password", Some(PASSWORD), false).await;
    team.round_is(RoundState::Asking).await;
    assert_eq!(
        team.app.state.releases.kept_answers().await.unwrap().len(),
        0
    );
    team.rounds().halt(id).unwrap();
    team.rounds().close(id).unwrap();
    // Outside the round, it is asked for again.
    team.releases().stop(team.ids[1]);
    team.begin(1, "2.0.1").await;
    team.answer(1, "password", Some(PASSWORD), false).await;
}
