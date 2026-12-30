//! Runs releases step by step: pull, build and push on servers, then a new version in Rancher.

use super::{
    connections::{ConnectionService, ManagedConnection, OpenRequest, lock},
    credentials::CredentialService,
    rancher::{MAX_FAILED_READS, RancherService},
    remote_run::{self, NO_FOLDER, Order, Talk, Work, quoted},
};
use crate::{
    application::{
        lifecycle::Lifecycle,
        ports::{ReleaseRepository, ServerRepository},
    },
    domain::{
        ids::*,
        image::{self, ImageRef, Part, image_tag},
        login::*,
        now_ms,
        rancher::{Rollout, RolloutKind, RolloutState, WorkloadKey},
        release::*,
        release_file::{MAX_FILE, SharedApp},
        secret::Secret,
        server::Environment,
    },
    error::{AppError, AppResult, ErrorCode, ErrorDetails},
    events::{EventBody, EventBus},
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Notify, mpsc, watch},
    time::Instant,
};
use tokio_util::sync::CancellationToken;
use ts_rs::TS;

const BUILT_IN: &str = include_str!("scripts/release.sh");
/// Asking git or a registry something.
const QUICK: Duration = Duration::from_secs(60);
/// How long a sign-in is kept for the run it was made for.
const HOLD: Duration = Duration::from_secs(180);
const HISTORY: u32 = 100;
const MAX_OUTPUT: usize = 4 * 1024 * 1024;
/// Where a failure says why.
const MAX_TAIL: usize = 16 * 1024;
const MAX_PIECE: usize = 256 * 1024;
const MAX_CAPTURE: usize = 1024 * 1024;
/// How often a registry that says no is asked again in one go.
const SIGN_IN_TRIES: usize = 3;
/// Output arrives in many small pieces, and the window needs to hear of it only now and then.
const TELL_EVERY: Duration = Duration::from_millis(250);

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RetryRequest {
    pub track_id: TrackId,
    /// Another tag, after the first one turned out to be taken.
    pub tag: Option<String>,
    /// Goes on although the registry couldn't be asked.
    pub unchecked: bool,
    /// Uses the image that is in the registry already instead of making it.
    pub use_existing: bool,
}

/// What the user types for the command that runs now.
#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LoginAnswer {
    pub track_id: TrackId,
    /// Missing when the command didn't seem to ask anything.
    pub question_id: Option<QuestionId>,
    /// Missing to turn the question down, which ends the command.
    pub answer: Option<Secret>,
    /// Keeps the answer in the vault once it has turned out to be right.
    pub remember: bool,
}

#[derive(Debug, Clone, Copy, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum BackTo {
    /// Before the run that is on the screen.
    BeforeRun,
    Release {
        id: ReleaseId,
    },
}

/// What a run needs before a round can go on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Standing {
    Busy,
    /// Its next change waits for the user's yes.
    NeedsYes,
    /// It waits at a step of the setup that asks.
    NeedsUser,
    /// Every change is made. Its pods are watched.
    Up,
    Over,
    Trouble,
}

/// What going back would do, for the user to confirm.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackPlan {
    /// Without the workloads that run it already.
    pub changes: Vec<Change>,
    pub registry: RegistryAnswer,
    /// The image that is gone.
    pub missing: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TagReason {
    Fix,
    Feature,
    Major,
    Date,
    /// What runs in the environment this one is compared with.
    Same,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TagIdea {
    pub tag: String,
    pub reason: TagReason,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OutputPiece {
    pub text: String,
    /// Where the piece begins. Later than asked for when the beginning was dropped.
    #[ts(type = "number")]
    pub from: u64,
    #[ts(type = "number")]
    pub to: u64,
}

#[derive(Default)]
struct Output {
    kept: Vec<u8>,
    dropped: u64,
}

impl Output {
    fn end(&self) -> u64 {
        self.dropped + self.kept.len() as u64
    }

    fn push(&mut self, data: &[u8]) {
        self.kept.extend_from_slice(data);
        if self.kept.len() > MAX_OUTPUT {
            let cut = self.kept.len() - MAX_OUTPUT / 2;
            self.kept.drain(..cut);
            self.dropped += cut as u64;
        }
    }

    /// The end of what came since `from`.
    fn last(&self, from: u64) -> String {
        let from = from.clamp(self.dropped, self.end()) - self.dropped;
        let rest = &self.kept[from as usize..];
        String::from_utf8_lossy(&rest[rest.len().saturating_sub(MAX_TAIL)..]).into_owned()
    }

    fn piece(&self, from: u64) -> OutputPiece {
        let from = from.clamp(self.dropped, self.end());
        let rest = &self.kept[(from - self.dropped) as usize..];
        let mut piece = &rest[..rest.len().min(MAX_PIECE)];
        // A character that isn't all here yet comes with the next piece.
        if let Err(error) = std::str::from_utf8(piece)
            && error.error_len().is_none()
            && error.valid_up_to() > 0
        {
            piece = &piece[..error.valid_up_to()];
        }
        OutputPiece {
            text: String::from_utf8_lossy(piece).into_owned(),
            from,
            to: from + piece.len() as u64,
        }
    }
}

struct Run {
    view: ReleaseRun,
    track: Track,
    /// The build machine.
    server_id: Option<ServerId>,
    run_as: Option<RunAs>,
    /// The answer that let the run into the other account. Every step has to sign in anew, and
    /// the user is asked once. Never written anywhere.
    held: Option<Secret>,
    /// Takes answers to the command that runs now.
    input: Option<mpsc::Sender<Typed>>,
    /// Registries that were signed in to, or where the user didn't want to.
    asked_for: HashSet<Option<String>>,
    compared_with: Option<Track>,
    /// What the workloads ran when the run began, or what the user has seen since.
    baseline: HashMap<DeployTarget, String>,
    commit: Option<String>,
    outputs: Vec<Output>,
    /// Images that were checked and can be made, or are there.
    checked: HashSet<String>,
    /// Deploy steps whose own image is ready.
    prepared: HashSet<usize>,
    release: Option<Release>,
    /// Restarts of the new pods that were counted already.
    restarts: HashMap<String, u32>,
    /// Ends the watching early.
    enough: Arc<Notify>,
    /// Kept while the run goes on, so nobody has to sign in twice.
    connections: Vec<Arc<ManagedConnection>>,
    cancel: CancellationToken,
}

impl Run {
    fn end(&mut self, state: RunState) {
        self.view.state = state;
        self.view.question = None;
        self.input = None;
        self.connections.clear();
        // A failed run may go on once the cause is fixed.
        if state != RunState::Failed {
            self.held = None;
        }
    }

    /// The account that does the work, on the server where there is one.
    fn run_as_on(&self, server: ServerId) -> Option<RunAs> {
        self.run_as
            .clone()
            .filter(|_| self.server_id == Some(server))
    }
}

struct Typed {
    answer: Option<Secret>,
    remember: bool,
}

/// Work for one command of a run.
struct Job<'a> {
    id: TrackId,
    cancel: &'a CancellationToken,
    at: usize,
    server: ServerId,
    folder: Option<&'a str>,
    work: &'a Work,
    login: LoginFor,
    /// Tells apart what may ask with the same words.
    asker: String,
    /// The same has just failed, so whatever it asks is asked again.
    is_retry: bool,
}

/// Where the output of a job goes.
enum Sink {
    /// The step it belongs to.
    Step,
    /// The app reads it.
    Read(Vec<u8>),
}

/// Speaks for the user while a run is on the screen.
struct RunTalk<'a> {
    service: &'a ReleaseService,
    job: &'a Job<'a>,
    run_as: Option<RunAs>,
    sink: Sink,
    typed: mpsc::Receiver<Typed>,
    /// The question on the screen.
    shown: Option<Asked>,
    /// Questions that got an answer already.
    answered: HashSet<String>,
    /// Kept once the command has accepted them.
    to_keep: Vec<(String, String, Secret)>,
    /// The last answer to the question of the other account.
    switch_answer: Option<Secret>,
    has_switched: bool,
}

impl RunTalk<'_> {
    fn asker(&self, is_switching: bool) -> String {
        match &self.run_as {
            Some(run_as) if is_switching => switch_asker(run_as),
            _ => self.job.asker.clone(),
        }
    }

    fn change(&self, change: impl FnOnce(&mut Run)) {
        let _ = self.service.with(self.job.id, self.job.cancel, change);
    }

    /// Keeps what turned out to be right.
    async fn keep_answers(&mut self, has_succeeded: bool) {
        let switch = self.run_as.as_ref().map(switch_asker);
        for (asker, question, answer) in self.to_keep.drain(..) {
            let is_right = has_succeeded || (self.has_switched && Some(&asker) == switch.as_ref());
            if !is_right {
                continue;
            }
            let kept =
                self.service
                    .credentials
                    .keep_answer(self.job.server, &asker, &question, &answer);
            if let Err(error) = kept.await {
                tracing::warn!(code = ?error.code, "an answer could not be kept");
            }
        }
    }
}

fn switch_asker(run_as: &RunAs) -> String {
    format!("{} {}", run_as.with.as_str(), run_as.user)
}

#[async_trait]
impl Talk for RunTalk<'_> {
    fn output(&mut self, data: &[u8]) {
        match &mut self.sink {
            Sink::Read(text) => {
                if text.len() < MAX_CAPTURE {
                    text.extend_from_slice(data);
                }
            }
            Sink::Step => {
                let mut runs = lock(&self.service.runs);
                let run = runs.get_mut(&self.job.id);
                if let Some(run) = run.filter(|_| !self.job.cancel.is_cancelled()) {
                    run.outputs[self.job.at].push(data);
                    run.view.steps[self.job.at].output_bytes = run.outputs[self.job.at].end();
                }
            }
        }
    }

    async fn answer(&mut self, asked: Option<&Asked>, is_switching: bool) -> Option<Secret> {
        let asker = self.asker(is_switching);
        if let Some(asked) = asked
            && self.shown.is_none()
        {
            let question = question_key(&asked.text);
            let is_again =
                self.answered.contains(&question) || (self.job.is_retry && !is_switching);
            if !is_again {
                let held = self
                    .service
                    .read(self.job.id, self.job.cancel, |run| run.held.clone());
                let held = held
                    .ok()
                    .flatten()
                    .or_else(|| self.service.shared(self.job.server, &asker));
                let known = match held.filter(|_| is_switching) {
                    Some(held) => Some(held),
                    None => self.service.kept(self.job.server, &asker, &question).await,
                };
                if let Some(known) = known {
                    self.answered.insert(question);
                    if is_switching {
                        self.switch_answer = Some(known.clone());
                    }
                    return Some(known);
                }
            }
            self.shown = Some(asked.clone());
            let login = match &self.run_as {
                Some(run_as) if is_switching => LoginFor::Account {
                    user: run_as.user.clone(),
                },
                _ => self.job.login.clone(),
            };
            let question = LoginQuestion {
                id: QuestionId::new(),
                server_id: self.job.server,
                login,
                text: asked.text.clone(),
                is_secret: asked.is_secret,
                is_again,
            };
            self.change(|run| run.view.question = Some(question));
        }
        let Some(Typed { answer, remember }) = self.typed.recv().await else {
            // The run is over, and so is this.
            return std::future::pending().await;
        };
        if let Some(asked) = self.shown.take() {
            let question = question_key(&asked.text);
            self.to_keep
                .retain(|(one, other, _)| (one, other) != (&asker, &question));
            if let Some(answer) = answer.clone().filter(|_| remember) {
                self.to_keep.push((asker, question.clone(), answer));
            }
            self.answered.insert(question);
            if is_switching {
                self.switch_answer.clone_from(&answer);
            } else if !asked.is_secret {
                // What was typed isn't shown, but the next line should begin where one does.
                self.output(b"\n");
            }
        }
        answer
    }

    fn withdraw(&mut self) {
        if self.shown.take().is_some() {
            self.change(|run| run.view.question = None);
        }
    }

    fn switched(&mut self) {
        self.has_switched = true;
        let answer = self.switch_answer.take();
        if let Some(answer) = answer {
            self.service
                .share(self.job.server, self.asker(true), Some(&answer));
            self.change(|run| run.held = Some(answer));
        }
    }
}

/// Speaks for the user where nobody can be asked.
struct QuietTalk<'a> {
    service: &'a ReleaseService,
    server: ServerId,
    run_as: Option<&'a RunAs>,
    /// Typed or kept for the other account.
    password: Option<Secret>,
    was_asked: bool,
    has_answered: bool,
    text: Vec<u8>,
}

#[async_trait]
impl Talk for QuietTalk<'_> {
    fn output(&mut self, data: &[u8]) {
        if self.text.len() < MAX_CAPTURE {
            self.text.extend_from_slice(data);
        }
    }

    async fn answer(&mut self, asked: Option<&Asked>, _: bool) -> Option<Secret> {
        let Some(asked) = asked else {
            return std::future::pending().await;
        };
        if !std::mem::replace(&mut self.has_answered, true) {
            if self.password.is_some() {
                return self.password.take();
            }
            if let Some(run_as) = self.run_as {
                let (asker, question) = (switch_asker(run_as), question_key(&asked.text));
                let kept = self.service.kept(self.server, &asker, &question).await;
                if kept.is_some() {
                    return kept;
                }
            }
        }
        self.was_asked = true;
        None
    }

    fn withdraw(&mut self) {}

    fn switched(&mut self) {}
}

/// What `step` has left for the run.
enum Next {
    Go,
    /// The state says what the user is asked.
    Wait,
}

/// The user's yes to one deploy, with what they saw running.
type Seen = Vec<String>;

#[derive(Clone, Copy)]
pub struct WatchPace {
    pub poll: Duration,
    pub minute: Duration,
}

pub struct ReleaseService {
    repository: Arc<dyn ReleaseRepository>,
    servers: Arc<dyn ServerRepository>,
    credentials: Arc<CredentialService>,
    connections: Arc<ConnectionService>,
    rancher: Arc<RancherService>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    pace: WatchPace,
    /// Goes up with every change to a run, for a round that waits for one.
    turns: watch::Sender<u64>,
    /// At most one for each environment of an app.
    runs: Mutex<HashMap<TrackId, Run>>,
    /// Sign-ins made for a run that is about to start.
    held: Mutex<HashMap<ServerId, (Arc<ManagedConnection>, Instant)>>,
    /// Shared by the apps of a round. Missing when there is none.
    round: Mutex<Option<Shared>>,
}

/// Kept in memory until a round ends, so nobody has to sign in for each app again.
#[derive(Default)]
struct Shared {
    connections: Vec<Arc<ManagedConnection>>,
    /// Passwords that opened another account, by server and way to switch.
    held: HashMap<(ServerId, String), Secret>,
}

fn not_running() -> AppError {
    AppError::not_found("run")
}

fn call(function: &str, arguments: &[&str]) -> Work {
    let arguments: Vec<_> = arguments.iter().map(|text| quoted(text)).collect();
    Work::BuiltIn(format!("{BUILT_IN}\n{function} {}\n", arguments.join(" ")))
}

fn command_failed(code: Option<u32>) -> AppError {
    let message = match code {
        Some(code) => format!("The command failed (exit {code})."),
        None => "The command was stopped on the server.".to_owned(),
    };
    AppError::new(ErrorCode::ReleaseCommandFailed, message)
        .with_details(ErrorDetails::ExitCode { code })
}

/// Later changes to a workload hide earlier ones, but it goes back to where the first one began.
fn undo(changes: &[Change]) -> Vec<(DeployTarget, String)> {
    let mut back: Vec<(DeployTarget, String)> = Vec::new();
    for change in changes {
        if !back.iter().any(|(target, _)| *target == change.target) {
            back.push((change.target.clone(), change.from.clone()));
        }
    }
    back
}

impl ReleaseService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        repository: Arc<dyn ReleaseRepository>,
        servers: Arc<dyn ServerRepository>,
        credentials: Arc<CredentialService>,
        connections: Arc<ConnectionService>,
        rancher: Arc<RancherService>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
        pace: WatchPace,
    ) -> Arc<Self> {
        Arc::new(Self {
            repository,
            servers,
            credentials,
            connections,
            rancher,
            events,
            lifecycle,
            pace,
            turns: watch::Sender::new(0),
            runs: Mutex::default(),
            held: Mutex::default(),
            round: Mutex::default(),
        })
    }

    pub async fn list(&self) -> AppResult<Vec<ReleaseApp>> {
        self.repository.list().await
    }

    pub async fn get(&self, id: ReleaseAppId) -> AppResult<ReleaseApp> {
        self.repository.get(id).await
    }

    /// Refused while one of the environments has something going on.
    pub async fn save(
        &self,
        id: Option<ReleaseAppId>,
        input: ReleaseAppInput,
    ) -> AppResult<ReleaseApp> {
        let app = input.validated(id.unwrap_or_else(ReleaseAppId::new))?;
        self.close_app(app.id)?;
        self.repository.save(&app).await?;
        Ok(app)
    }

    pub async fn delete(&self, id: ReleaseAppId) -> AppResult<()> {
        self.close_app(id)?;
        self.repository.delete(id).await
    }

    fn close_app(&self, id: ReleaseAppId) -> AppResult<()> {
        let mut runs = lock(&self.runs);
        let mut own = runs.values().filter(|run| run.view.app_id == id);
        if own.any(|run| run.view.state.is_live()) {
            return Err(AppError::new(
                ErrorCode::Conflict,
                "Wait for the release to finish, or stop it first.",
            ));
        }
        runs.retain(|_, run| run.view.app_id != id);
        Ok(())
    }

    /// Forgets the runs of these setups, unless one is still at work.
    pub(super) fn close_apps(&self, ids: impl Iterator<Item = ReleaseAppId>) -> AppResult<()> {
        ids.into_iter().try_for_each(|id| self.close_app(id))
    }

    /// The user has read the commands of a setup that came from a backup file.
    pub async fn accept(&self, id: ReleaseAppId) -> AppResult<ReleaseApp> {
        let mut app = self.repository.get(id).await?;
        app.needs_review = false;
        self.repository.save(&app).await?;
        Ok(app)
    }

    pub async fn history(&self, id: TrackId) -> AppResult<Vec<Release>> {
        self.repository.releases(id, HISTORY).await
    }

    async fn track(&self, id: TrackId) -> AppResult<(ReleaseApp, Track)> {
        for app in self.repository.list().await? {
            if let Some(track) = app.tracks.iter().find(|track| track.id == id).cloned() {
                return Ok((app, track));
            }
        }
        Err(AppError::not_found("release setup"))
    }

    /// Tags that would make sense next. `now` and `same` are versions that run now, here and in
    /// the environment this one is compared with. `day` is today where the user is.
    pub async fn tag_ideas(
        &self,
        id: TrackId,
        now: Option<&str>,
        same: Option<&str>,
        day: &str,
    ) -> AppResult<Vec<TagIdea>> {
        let (_, track) = self.track(id).await?;
        let history = self.history(id).await?;
        let is_used =
            |tag: &str| now == Some(tag) || history.iter().any(|release| release.tag == tag);
        let mut ideas = Vec::new();
        let mut add = |tag: Option<String>, reason| {
            if let Some(tag) = tag.filter(|tag| image_tag(tag).is_ok()) {
                ideas.push(TagIdea { tag, reason });
            }
        };
        match track.tag_rule {
            TagRule::Next => {
                for (part, reason) in [
                    (Part::Patch, TagReason::Fix),
                    (Part::Minor, TagReason::Feature),
                    (Part::Major, TagReason::Major),
                ] {
                    let next = now.and_then(|now| image::next_unused(now, part, is_used));
                    add(next, reason);
                }
            }
            TagRule::Date => add(Some(image::dated(day, is_used)), TagReason::Date),
            _ => {}
        }
        if let Some(same) = same
            && !track.tag_rule.is_late()
            && track.tag_rule != TagRule::Pick
            && !is_used(same)
        {
            match ideas.iter_mut().find(|idea| idea.tag == same) {
                Some(idea) => idea.reason = TagReason::Same,
                None if image_tag(same).is_ok() => ideas.push(TagIdea {
                    tag: same.to_owned(),
                    reason: TagReason::Same,
                }),
                None => {}
            }
        }
        Ok(ideas)
    }

    /* Files for the team */

    /// Writes the setup to a file the user just chose.
    pub async fn export(&self, id: ReleaseAppId, path: &Path) -> AppResult<()> {
        let mut app = self.repository.get(id).await?;
        let share_id = match &app.share_id {
            Some(share_id) => share_id.clone(),
            None => {
                let share_id = uuid::Uuid::new_v4().to_string();
                app.share_id = Some(share_id.clone());
                self.repository.save(&app).await?;
                share_id
            }
        };
        let targets = app.tracks.iter().flat_map(|track| &track.steps);
        let ranchers: HashSet<RancherId> = targets
            .flat_map(Step::targets)
            .map(|target| target.workload.rancher_id)
            .collect();
        for rancher in ranchers {
            // Only for the names. Without them the file holds the ids of the clusters.
            let _ = self.rancher.clusters(rancher).await;
        }
        let servers = self.servers.list().await?;
        let shared = SharedApp::new(
            &app,
            share_id,
            |id| {
                let server = servers.iter().find(|server| server.id == id);
                server.map(|server| server.name.clone())
            },
            |key| self.rancher.cluster_name(key.rancher_id, &key.cluster),
        );
        tokio::fs::write(path, shared.to_text()?)
            .await
            .map_err(|error| {
                tracing::debug!(%error, "a release setup could not be written");
                AppError::new(ErrorCode::LocalFileFailed, "The file couldn't be saved.")
            })
    }

    /// Reads a file the user just chose. Saves nothing: the user reviews every command first.
    pub async fn read_shared(&self, path: &Path) -> AppResult<SharedApp> {
        let unreadable = |error: std::io::Error| {
            tracing::debug!(%error, "a release setup could not be read");
            AppError::new(ErrorCode::LocalFileFailed, "The file couldn't be read.")
        };
        let size = tokio::fs::metadata(path).await.map_err(unreadable)?.len();
        if size > MAX_FILE {
            return Err(AppError::validation("This file is too large."));
        }
        SharedApp::read(&tokio::fs::read_to_string(path).await.map_err(unreadable)?)
    }

    /* Servers */

    /// Signs in to a server that a run is about to need.
    pub async fn connect(self: &Arc<Self>, request: OpenRequest) -> AppResult<()> {
        let id = request.server_id;
        let connection = self.connections.acquire(request).await?;
        let mut held = lock(&self.held);
        held.insert(id, (connection, Instant::now()));
        drop(held);
        let (service, stop) = (self.clone(), self.lifecycle.child_token());
        self.lifecycle.spawn(async move {
            let _ = tokio::time::timeout(HOLD, stop.cancelled()).await;
            lock(&service.held)
                .retain(|_, (_, since)| since.elapsed() < HOLD && !stop.is_cancelled());
        });
        Ok(())
    }

    /// Asks the user nothing. What they have to answer comes back as an error.
    async fn connection(&self, id: ServerId) -> AppResult<Arc<ManagedConnection>> {
        let held = lock(&self.held).get(&id).map(|(held, _)| held.clone());
        if let Some(held) = held.filter(|held| !held.transport.is_closed()) {
            return Ok(held);
        }
        self.connections.acquire_quietly(id).await
    }

    /// An answer from the vault. Without the vault, the user is asked.
    async fn kept(&self, server: ServerId, asker: &str, question: &str) -> Option<Secret> {
        let kept = self.credentials.answer(server, asker, question).await;
        kept.unwrap_or_else(|error| {
            tracing::warn!(code = ?error.code, "a kept answer could not be read");
            None
        })
    }

    /// Runs something short while no run is there to ask the user for a sign-in.
    async fn ask(
        &self,
        server: ServerId,
        run_as: Option<&RunAs>,
        password: Option<Secret>,
        work: &Work,
    ) -> AppResult<(String, Option<u32>)> {
        let connection = self.connection(server).await?;
        let mut talk = QuietTalk {
            service: self,
            server,
            run_as,
            password,
            was_asked: false,
            has_answered: false,
            text: Vec::new(),
        };
        let order = Order {
            folder: None,
            work,
            run_as,
            limit: Some(QUICK),
        };
        let ended = remote_run::run(&connection, &self.lifecycle, &order, &mut talk).await;
        match ended {
            Err(error) if error.code == ErrorCode::ReleaseSwitchFailed && talk.was_asked => {
                Err(AppError::new(
                    ErrorCode::ReleaseLoginNeeded,
                    "The password of the build machine is needed first.",
                ))
            }
            ended => Ok((String::from_utf8_lossy(&talk.text).into_owned(), ended?)),
        }
    }

    /// Runs something short for a run, and returns what it prints.
    async fn quick(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        server: ServerId,
        folder: Option<&str>,
        work: &Work,
    ) -> AppResult<(String, Option<u32>)> {
        let job = Job {
            id,
            cancel,
            at,
            server,
            folder,
            work,
            login: LoginFor::Command,
            asker: String::new(),
            is_retry: false,
        };
        let (code, sink) = self.converse(&job, Sink::Read(Vec::new())).await?;
        let text = match sink {
            Sink::Read(text) => String::from_utf8_lossy(&text).into_owned(),
            Sink::Step => String::new(),
        };
        Ok((text, code))
    }

    /// Runs a command and passes its questions on to the user.
    async fn converse(&self, job: &Job<'_>, sink: Sink) -> AppResult<(Option<u32>, Sink)> {
        let connection = self.connection(job.server).await?;
        let (sender, typed) = mpsc::channel(1);
        let run_as = {
            let mut runs = lock(&self.runs);
            let run = runs
                .get_mut(&job.id)
                .filter(|_| !job.cancel.is_cancelled())
                .ok_or_else(AppError::cancelled)?;
            run.input = Some(sender);
            run.run_as_on(job.server)
        };
        let order = Order {
            folder: job.folder,
            work: job.work,
            run_as: run_as.as_ref(),
            limit: matches!(sink, Sink::Read(_)).then_some(QUICK),
        };
        let mut talk = RunTalk {
            service: self,
            job,
            run_as: run_as.clone(),
            sink,
            typed,
            shown: None,
            answered: HashSet::new(),
            to_keep: Vec::new(),
            switch_answer: None,
            has_switched: false,
        };
        let code = remote_run::run(&connection, &self.lifecycle, &order, &mut talk).await;
        talk.change(|run| {
            run.view.question = None;
            run.input = None;
        });
        talk.keep_answers(matches!(code, Ok(Some(0)))).await;
        let code = match code {
            Err(error) if error.code == ErrorCode::ReleaseSwitchFailed => {
                // What was held doesn't open the account any more.
                self.share(job.server, talk.asker(true), None);
                talk.change(|run| run.held = None);
                return Err(error);
            }
            code => code?,
        };
        Ok((code, talk.sink))
    }

    /// What the user typed for the command that runs now.
    pub fn answer(&self, answer: LoginAnswer) -> AppResult<()> {
        let view = {
            let mut runs = lock(&self.runs);
            let run = runs.get_mut(&answer.track_id).ok_or_else(not_running)?;
            let asked = run.view.question.as_ref().map(|question| question.id);
            // Another question may have come up while this one was being answered.
            if asked != answer.question_id {
                return Err(not_running());
            }
            let input = run.input.as_ref().ok_or_else(not_running)?;
            let typed = Typed {
                answer: answer.answer,
                remember: answer.remember,
            };
            input.try_send(typed).map_err(|_| not_running())?;
            run.view.question = None;
            run.view.clone()
        };
        self.tell(view);
        Ok(())
    }

    pub async fn kept_answers(&self) -> AppResult<Vec<SavedLoginView>> {
        self.credentials.answers().await
    }

    pub async fn forget_answer(&self, id: SavedLoginId) -> AppResult<()> {
        self.credentials.forget_answer(id).await
    }

    /// The images of this environment that are on the build machine, newest first.
    pub async fn local_images(
        &self,
        id: TrackId,
        password: Option<Secret>,
    ) -> AppResult<Vec<LocalImage>> {
        let (app, track) = self.track(id).await?;
        let server = app
            .server_id
            .ok_or_else(|| AppError::validation("Choose the build machine."))?;
        let images = call("images", &[&track.image]);
        let (text, code) = self
            .ask(server, app.run_as.as_ref(), password, &images)
            .await?;
        match code {
            Some(0) => Ok(read_local_images(&text)),
            code => Err(failure(text.trim(), code)),
        }
    }

    /* Runs */

    pub fn runs(&self) -> Vec<ReleaseRun> {
        lock(&self.runs)
            .values()
            .map(|run| run.view.clone())
            .collect()
    }

    /// Signs in to every server that the round needs, before anything is built.
    pub(super) async fn open_round(&self, tracks: &[TrackId]) -> AppResult<()> {
        let mut needed: Vec<ServerId> = Vec::new();
        for id in tracks {
            let (app, track) = self.track(*id).await?;
            needed.extend(servers(&track, app.server_id));
        }
        needed.sort_unstable();
        needed.dedup();
        let mut shared = Shared::default();
        for server in needed {
            shared.connections.push(self.connection(server).await?);
        }
        *lock(&self.round) = Some(shared);
        Ok(())
    }

    pub(super) fn close_round(&self) {
        *lock(&self.round) = None;
    }

    fn shared(&self, server: ServerId, asker: &str) -> Option<Secret> {
        let round = lock(&self.round);
        let held = &round.as_ref()?.held;
        held.get(&(server, asker.to_owned())).cloned()
    }

    fn share(&self, server: ServerId, asker: String, password: Option<&Secret>) {
        if let Some(round) = lock(&self.round).as_mut() {
            match password {
                Some(password) => round.held.insert((server, asker), password.clone()),
                None => round.held.remove(&(server, asker)),
            };
        }
    }

    /// Where a run is, for a round that waits for it. Missing when there is none.
    pub(super) fn standing(&self, id: TrackId) -> Option<Standing> {
        let runs = lock(&self.runs);
        let run = runs.get(&id)?;
        let at = run.view.step;
        let has_later_change = run
            .track
            .steps
            .iter()
            .skip(at + 1)
            .any(|step| matches!(step, Step::Deploy { .. }));
        Some(match run.view.state {
            RunState::Running | RunState::Deploying | RunState::GoingBack => Standing::Busy,
            RunState::Watching if has_later_change => Standing::Busy,
            RunState::Watching => Standing::Up,
            RunState::Waiting | RunState::Moved => match run.track.steps.get(at) {
                Some(Step::Deploy { .. }) => Standing::NeedsYes,
                _ => Standing::NeedsUser,
            },
            RunState::Failed | RunState::Unwell | RunState::Stopped => Standing::Trouble,
            RunState::Done | RunState::WentBack => Standing::Over,
        })
    }

    /// Whether the run has changed something in Rancher that is still so.
    pub(super) fn has_changed(&self, id: TrackId) -> bool {
        let runs = lock(&self.runs);
        runs.get(&id).is_some_and(|run| {
            !run.view.changes.is_empty()
                && !matches!(run.view.state, RunState::GoingBack | RunState::WentBack)
        })
    }

    /// Tells of every change to a run.
    pub(super) fn turns(&self) -> watch::Receiver<u64> {
        self.turns.subscribe()
    }

    pub(super) fn nudge(&self) {
        self.turns.send_modify(|turn| *turn += 1);
    }

    /// Closing the app now would lose something.
    pub fn is_running(&self) -> bool {
        lock(&self.runs)
            .values()
            .any(|run| run.view.state.is_live())
    }

    pub fn output(&self, id: RunId, step: usize, from: u64) -> AppResult<OutputPiece> {
        let runs = lock(&self.runs);
        let run = runs.values().find(|run| run.view.id == id);
        run.and_then(|run| run.outputs.get(step))
            .map(|output| output.piece(from))
            .ok_or_else(not_running)
    }

    /// Changes a run that hasn't been stopped or replaced, and tells the window.
    fn with<T>(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        change: impl FnOnce(&mut Run) -> T,
    ) -> AppResult<T> {
        let (result, view) = {
            let mut runs = lock(&self.runs);
            let run = runs
                .get_mut(&id)
                .filter(|_| !cancel.is_cancelled())
                .ok_or_else(AppError::cancelled)?;
            (change(run), run.view.clone())
        };
        self.tell(view);
        Ok(result)
    }

    /// Reads from a run that hasn't been stopped or replaced.
    fn read<T>(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        read: impl FnOnce(&Run) -> T,
    ) -> AppResult<T> {
        let runs = lock(&self.runs);
        let run = runs.get(&id).filter(|_| !cancel.is_cancelled());
        run.map(read).ok_or_else(AppError::cancelled)
    }

    fn tell(&self, view: ReleaseRun) {
        self.events
            .publish(EventBody::ReleaseUpdated(Box::new(view)));
        self.nudge();
    }

    /// Two runs in one folder would build each other's code.
    fn ensure_folder_is_free(
        runs: &HashMap<TrackId, Run>,
        track: &Track,
        server: Option<ServerId>,
    ) -> AppResult<()> {
        let uses = |steps: &[Step]| steps.iter().any(Step::uses_folder);
        if track.folder.is_empty() || !uses(&track.steps) {
            return Ok(());
        }
        let is_taken = runs.values().any(|run| {
            let rest = run.track.steps.get(run.view.step..).unwrap_or_default();
            run.track.id != track.id
                && run.server_id == server
                && run.track.folder == track.folder
                && run.view.state.is_live()
                && uses(rest)
        });
        if is_taken {
            return Err(AppError::new(
                ErrorCode::ReleaseFolderBusy,
                "Another release is still using this folder. Wait for it to finish.",
            ));
        }
        Ok(())
    }

    pub async fn start(self: &Arc<Self>, id: TrackId, tag: Option<String>) -> AppResult<()> {
        self.lifecycle.ensure_running()?;
        let (app, track) = self.track(id).await?;
        if app.needs_review {
            return Err(AppError::new(
                ErrorCode::ReleaseReviewNeeded,
                "This setup came from a backup file. Read its commands first.",
            ));
        }
        let tag = match tag.filter(|_| !track.tag_rule.is_late()) {
            Some(tag) => Some(image_tag(&tag)?),
            None if track.tag_rule.is_late() => None,
            None => return Err(AppError::validation("Enter the tag of the new version.")),
        };
        let mut baseline = HashMap::new();
        for target in track.steps.iter().flat_map(Step::targets) {
            if !baseline.contains_key(target) {
                baseline.insert(target.clone(), self.running(target).await?);
            }
        }
        if let Some(tag) = &tag
            && track.makes_images()
            && track.tag_rule != TagRule::Pick
        {
            let history = self.history(id).await?;
            let runs_now = track.last_targets().iter().any(|target| {
                let image = baseline.get(target).map(|image| ImageRef::parse(image));
                image.is_some_and(|image| image.tag == Some(tag) && image.name == track.image)
            });
            if runs_now || history.iter().any(|release| release.tag == *tag) {
                return Err(tag_used(tag));
            }
        }
        // Better to find out now than after a long build.
        let mut connections = Vec::new();
        for server in servers(&track, app.server_id) {
            connections.push(self.connection(server).await?);
        }
        let run = Run {
            view: ReleaseRun {
                id: RunId::new(),
                app_id: app.id,
                track_id: id,
                state: RunState::Running,
                tag,
                step: 0,
                steps: vec![StepRun::default(); track.steps.len()],
                code: None,
                planned: Vec::new(),
                changes: Vec::new(),
                is_going_back: false,
                question: None,
                watch: None,
                fallen: None,
                error: None,
            },
            server_id: app.server_id,
            run_as: app.run_as.clone(),
            held: None,
            input: None,
            asked_for: HashSet::new(),
            compared_with: app.compared_with(id).cloned(),
            baseline,
            commit: None,
            outputs: track.steps.iter().map(|_| Output::default()).collect(),
            checked: HashSet::new(),
            prepared: HashSet::new(),
            release: None,
            restarts: HashMap::new(),
            enough: Arc::default(),
            connections,
            cancel: self.lifecycle.child_token(),
            track,
        };
        let (cancel, view) = (run.cancel.clone(), run.view.clone());
        {
            let mut runs = lock(&self.runs);
            if runs.get(&id).is_some_and(|run| run.view.state.is_live()) {
                return Err(AppError::new(
                    ErrorCode::Conflict,
                    "This environment already has a release running.",
                ));
            }
            Self::ensure_folder_is_free(&runs, &run.track, run.server_id)?;
            runs.insert(id, run);
        }
        self.tell(view);
        self.drive(id, cancel, None);
        Ok(())
    }

    /// The user's yes to what the run is waiting for. `seen` is what they saw running in each
    /// workload of the step; when that isn't true any more, they are asked again.
    pub fn proceed(self: &Arc<Self>, id: TrackId, seen: Seen) -> AppResult<()> {
        let (cancel, view) = {
            let mut runs = lock(&self.runs);
            let run = runs.get_mut(&id).ok_or_else(not_running)?;
            if !matches!(run.view.state, RunState::Waiting | RunState::Moved) {
                return Err(not_running());
            }
            run.view.state = RunState::Running;
            (run.cancel.clone(), run.view.clone())
        };
        self.tell(view);
        self.drive(id, cancel, Some(seen));
        Ok(())
    }

    /// Ends the command that runs now. Pods that are being replaced are left to Kubernetes.
    pub fn stop(&self, id: TrackId) {
        let view = {
            let mut runs = lock(&self.runs);
            let Some(run) = runs.get_mut(&id) else {
                return;
            };
            if !matches!(
                run.view.state,
                RunState::Running | RunState::Waiting | RunState::Moved
            ) {
                return;
            }
            run.cancel.cancel();
            run.end(RunState::Stopped);
            run.view.clone()
        };
        self.tell(view);
    }

    /// Carries on from the step that failed or was stopped.
    pub async fn retry(self: &Arc<Self>, request: RetryRequest) -> AppResult<()> {
        self.lifecycle.ensure_running()?;
        let id = request.track_id;
        let tag = request.tag.as_deref().map(image_tag).transpose()?;
        if let Some(tag) = &tag {
            let history = self.history(id).await?;
            if history.iter().any(|release| release.tag == *tag) {
                return Err(tag_used(tag));
            }
        }
        let (track, server) = {
            let runs = lock(&self.runs);
            let run = runs.get(&id).ok_or_else(not_running)?;
            (run.track.clone(), run.server_id)
        };
        let mut connections = Vec::new();
        for server in servers(&track, server) {
            connections.push(self.connection(server).await?);
        }
        let (cancel, view) = {
            let mut runs = lock(&self.runs);
            Self::ensure_folder_is_free(&runs, &track, server)?;
            let run = runs.get_mut(&id).ok_or_else(not_running)?;
            let can_retry = matches!(run.view.state, RunState::Failed | RunState::Stopped);
            let step = run.view.step;
            if !can_retry || run.view.is_going_back || step >= run.track.steps.len() {
                return Err(not_running());
            }
            if let Some(tag) = tag {
                // Workloads that already run the first tag would be left behind with it.
                if !run.view.changes.is_empty() || run.view.tag.as_ref() == Some(&tag) {
                    return Err(tag_used(&tag));
                }
                run.view.tag = Some(tag);
                // What was made with the first tag has to be made again.
                let makes = |step: &Step| matches!(step, Step::Build { .. } | Step::Push);
                if let Some(first) = run.track.steps.iter().position(makes) {
                    run.view.step = first.min(step);
                }
            }
            let step = run.view.step;
            let image = format!(
                "{}:{}",
                run.track.image_at(step),
                run.view.tag.as_deref().unwrap_or_default()
            );
            if request.unchecked {
                run.checked.insert(image);
            }
            if request.use_existing {
                match &run.track.steps[step] {
                    Step::Deploy { .. } => {
                        run.prepared.insert(step);
                    }
                    Step::Push => run.view.step += 1,
                    _ => return Err(not_running()),
                }
            }
            let step = run.view.step;
            for index in step..run.outputs.len() {
                run.outputs[index] = Output::default();
                run.view.steps[index] = StepRun::default();
            }
            run.connections = connections;
            run.asked_for.clear();
            run.cancel = self.lifecycle.child_token();
            run.view.state = RunState::Running;
            run.view.watch = None;
            run.view.fallen = None;
            run.view.error = None;
            (run.cancel.clone(), run.view.clone())
        };
        self.tell(view);
        self.drive(id, cancel, None);
        Ok(())
    }

    /// Takes a finished run off the screen.
    pub fn close(&self, id: TrackId) -> AppResult<()> {
        let mut runs = lock(&self.runs);
        if runs.get(&id).is_some_and(|run| run.view.state.is_live()) {
            return Err(AppError::new(
                ErrorCode::Conflict,
                "Stop the release first.",
            ));
        }
        runs.remove(&id);
        drop(runs);
        self.nudge();
        Ok(())
    }

    fn drive(self: &Arc<Self>, id: TrackId, cancel: CancellationToken, seen: Option<Seen>) {
        let service = self.clone();
        self.lifecycle.spawn(async move {
            let steps = service.steps(id, &cancel, seen);
            let result = tokio::select! {
                biased;
                () = cancel.cancelled() => return,
                result = steps => result,
            };
            if let Err(error) = result {
                let _ = service.with(id, &cancel, |run| {
                    run.end(RunState::Failed);
                    run.view.error = Some(error);
                });
            }
        });
    }

    async fn steps(
        self: &Arc<Self>,
        id: TrackId,
        cancel: &CancellationToken,
        mut seen: Option<Seen>,
    ) -> AppResult<()> {
        loop {
            let step = self.with(id, cancel, |run| {
                let at = run.view.step;
                let step = run.track.steps.get(at).cloned();
                if step.is_some() {
                    run.view.state = RunState::Running;
                    run.view.steps[at].started_at.get_or_insert_with(now_ms);
                }
                step.map(|step| (at, step))
            })?;
            let Some((at, step)) = step else {
                return self.finish(id, cancel).await;
            };
            match self.step(id, cancel, at, step, seen.take()).await? {
                Next::Wait => return Ok(()),
                Next::Go => self.with(id, cancel, |run| {
                    let step = &mut run.view.steps[at];
                    let started_at = step.started_at.unwrap_or_else(now_ms);
                    step.took_ms = Some((now_ms() - started_at).max(0));
                    run.view.step = at + 1;
                })?,
            }
        }
    }

    async fn step(
        self: &Arc<Self>,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        step: Step,
        seen: Option<Seen>,
    ) -> AppResult<Next> {
        match step {
            Step::Pull => self.pull(id, cancel, at).await?,
            Step::Build {
                command, server_id, ..
            } => {
                self.check_tag(id, cancel, at, server_id).await?;
                self.typed(id, cancel, at, &command, server_id).await?;
            }
            Step::Command {
                command, server_id, ..
            } => self.typed(id, cancel, at, &command, server_id).await?,
            Step::Push => {
                let server_id = self.read(id, cancel, |run| {
                    let before = run.track.steps[..at].iter().rev();
                    before
                        .filter_map(|step| match step {
                            Step::Build { server_id, .. } => Some(*server_id),
                            _ => None,
                        })
                        .next()
                        .flatten()
                })?;
                self.check_tag(id, cancel, at, server_id).await?;
                self.push(id, cancel, at, server_id).await?;
            }
            Step::Ask { .. } => {
                if seen.is_none() {
                    self.with(id, cancel, |run| run.view.state = RunState::Waiting)?;
                    return Ok(Next::Wait);
                }
            }
            Step::Deploy {
                targets,
                auto,
                watch,
                ..
            } => {
                // Already up when the user wants to go on watching.
                if self.read(id, cancel, |run| run.view.watch.is_none())? {
                    self.prepare(id, cancel, at).await?;
                    let next = self.deploy(id, cancel, at, targets.clone(), auto, seen);
                    if matches!(next.await?, Next::Wait) {
                        return Ok(Next::Wait);
                    }
                }
                return self.watch(id, cancel, at, &targets, watch).await;
            }
        }
        Ok(Next::Go)
    }

    /// The image of a step with its tag.
    fn image(&self, id: TrackId, cancel: &CancellationToken, at: usize) -> AppResult<String> {
        self.read(id, cancel, |run| {
            let tag = run.view.tag.as_deref().unwrap_or("latest");
            format!("{}:{tag}", run.track.image_at(at))
        })
    }

    async fn typed(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        command: &str,
        server_id: Option<ServerId>,
    ) -> AppResult<()> {
        let (text, folder) = self.read(id, cancel, |run| {
            let values = Values {
                image: run.track.image_at(at).to_owned(),
                tag: run.view.tag.clone().unwrap_or_default(),
                branch: run.track.branch.clone(),
                commit: run
                    .view
                    .code
                    .as_ref()
                    .map(|code| code.commit.clone())
                    .unwrap_or_default(),
            };
            // Another server doesn't have the code.
            let is_here = server_id.is_none_or(|id| Some(id) == run.server_id);
            let folder = Some(run.track.folder.clone()).filter(|folder| !folder.is_empty());
            (values.fill(command), folder.filter(|_| is_here))
        })?;
        let job = Job {
            id,
            cancel,
            at,
            server: self.server(id, cancel, server_id)?,
            folder: folder.as_deref(),
            work: &Work::Typed(text),
            login: LoginFor::Command,
            asker: command.to_owned(),
            is_retry: false,
        };
        self.with_registry(&job, &self.image(id, cancel, at)?).await
    }

    async fn push(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        server_id: Option<ServerId>,
    ) -> AppResult<()> {
        let image = self.image(id, cancel, at)?;
        let work = call("push", &[&image]);
        self.send(id, cancel, at, server_id, &work, &image).await
    }

    /// Runs a built-in step that sends `image` to its registry.
    async fn send(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        server_id: Option<ServerId>,
        work: &Work,
        image: &str,
    ) -> AppResult<()> {
        let job = Job {
            id,
            cancel,
            at,
            server: self.server(id, cancel, server_id)?,
            folder: None,
            work,
            login: LoginFor::Command,
            asker: "push".to_owned(),
            is_retry: false,
        };
        self.with_registry(&job, image).await
    }

    /// Where a step runs that names no server or this one.
    fn server(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        server_id: Option<ServerId>,
    ) -> AppResult<ServerId> {
        let own = self.read(id, cancel, |run| run.server_id)?;
        server_id
            .or(own)
            .ok_or_else(|| AppError::validation("Choose the build machine."))
    }

    /// Runs a job of the current step and shows its output. Fails when the command does.
    async fn execute(&self, job: &Job<'_>) -> AppResult<()> {
        let work = self.converse(job, Sink::Step);
        tokio::pin!(work);
        let mut sent = 0;
        // The end of the step tells of the last piece.
        let (code, _) = loop {
            tokio::select! {
                ended = &mut work => break ended?,
                () = tokio::time::sleep(TELL_EVERY) => {}
            }
            let view = {
                let runs = lock(&self.runs);
                let run = runs.get(&job.id).filter(|_| !job.cancel.is_cancelled());
                run.map(|run| run.view.clone())
            };
            if let Some(view) = view
                && view.steps[job.at].output_bytes != sent
            {
                sent = view.steps[job.at].output_bytes;
                self.tell(view);
            }
        };
        match code {
            Some(0) => Ok(()),
            Some(NO_FOLDER) => Err(AppError::new(
                ErrorCode::ReleaseCommandFailed,
                "The code folder couldn't be opened.",
            )
            .with_details(ErrorDetails::ExitCode {
                code: Some(NO_FOLDER),
            })),
            code => Err(command_failed(code)),
        }
    }

    /// Runs something that may need a registry. When that turns it away, the user can sign in
    /// and the same command runs once more.
    async fn with_registry(&self, job: &Job<'_>, image: &str) -> AppResult<()> {
        let start = self.read(job.id, job.cancel, |run| run.outputs[job.at].end())?;
        let error = match self.execute(job).await {
            Err(error) if error.code == ErrorCode::ReleaseCommandFailed => error,
            ended => return ended,
        };
        let said = self.read(job.id, job.cancel, |run| run.outputs[job.at].last(start))?;
        let Some(named) = wants_registry_login(&said) else {
            return Err(error);
        };
        let registry = named.or_else(|| registry_of(image).map(str::to_owned));
        if self
            .sign_in(job.id, job.cancel, job.at, job.server, registry)
            .await?
        {
            return self.execute(job).await;
        }
        Err(error)
    }

    /// Lets the user sign in to a registry. Asks once in a run, and returns whether it worked.
    async fn sign_in(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        server: ServerId,
        registry: Option<String>,
    ) -> AppResult<bool> {
        let is_first = self.with(id, cancel, |run| run.asked_for.insert(registry.clone()))?;
        if !is_first {
            return Ok(false);
        }
        let name = registry.clone().unwrap_or_else(|| "Docker Hub".to_owned());
        let work = call(
            "login",
            &registry.as_deref().map_or(vec![], |one| vec![one]),
        );
        let mut job = Job {
            id,
            cancel,
            at,
            server,
            folder: None,
            work: &work,
            asker: format!("login {name}"),
            is_retry: false,
            login: LoginFor::Registry { registry: name },
        };
        for _ in 0..SIGN_IN_TRIES {
            match self.execute(&job).await {
                Ok(()) => return Ok(true),
                // Turned down by the user, or by the registry.
                Err(error) if error.code == ErrorCode::ReleaseCommandFailed => {
                    let is_wrong = matches!(
                        error.details.as_deref(),
                        Some(ErrorDetails::ExitCode { code: Some(1) })
                    );
                    if !is_wrong {
                        return Ok(false);
                    }
                    job.is_retry = true;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(false)
    }

    async fn registry(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        server: ServerId,
        image: &str,
    ) -> AppResult<RegistryAnswer> {
        let check = call("check", &[image]);
        let mut can_sign_in = true;
        loop {
            let (text, code) = self.quick(id, cancel, at, server, None, &check).await?;
            let answer = registry_answer(&text, code == Some(0));
            if answer != RegistryAnswer::Unknown || !std::mem::take(&mut can_sign_in) {
                return Ok(answer);
            }
            let Some(named) = wants_registry_login(&text) else {
                return Ok(answer);
            };
            let registry = named.or_else(|| registry_of(image).map(str::to_owned));
            if !self.sign_in(id, cancel, at, server, registry).await? {
                return Ok(answer);
            }
        }
    }

    async fn pull(&self, id: TrackId, cancel: &CancellationToken, at: usize) -> AppResult<()> {
        let (track, server, other) = self.read(id, cancel, |run| {
            (run.track.clone(), run.server_id, run.compared_with.clone())
        })?;
        let server = server.ok_or_else(|| AppError::validation("Choose the build machine."))?;
        let folder = Some(track.folder.as_str());
        let (before, _) = self
            .quick(id, cancel, at, server, folder, &call("head", &[]))
            .await?;
        let pull = call("pull", &[&track.branch]);
        let job = Job {
            id,
            cancel,
            at,
            server,
            folder,
            work: &pull,
            login: LoginFor::Code,
            asker: "git pull".to_owned(),
            is_retry: false,
        };
        self.execute(&job)
            .await
            .map_err(|error| match error.details.as_deref() {
                Some(ErrorDetails::ExitCode { code: Some(90) }) => AppError::new(
                    ErrorCode::ReleaseDirty,
                    "The code folder has changes that nobody committed.",
                ),
                _ => error,
            })?;
        let released = self.history(id).await?;
        let released = released
            .iter()
            .find(|release| release.outcome == ReleaseOutcome::Released)
            .and_then(|release| release.commit.as_deref())
            .unwrap_or("-");
        let code = call("code", &[released, before.trim()]);
        let (text, _) = self.quick(id, cancel, at, server, folder, &code).await?;
        let value = |name: &str| {
            text.lines()
                .filter_map(|line| line.split_once('\t'))
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_owned())
        };
        let commit = value("commit").filter(|commit| is_commit(commit));
        let short = value("short").filter(|commit| is_commit(commit));
        let (Some(commit), Some(short)) = (commit, short) else {
            return Err(AppError::new(
                ErrorCode::ReleaseCommandFailed,
                "The code was pulled, but its commit couldn't be read.",
            ));
        };
        let late_tag = match track.tag_rule {
            TagRule::Commit => Some(short.clone()),
            TagRule::GitTag => {
                let tag = value("tag").filter(|tag| !tag.is_empty()).ok_or_else(|| {
                    AppError::validation("There is no git tag on this branch yet.")
                })?;
                Some(image_tag(&tag)?)
            }
            _ => None,
        };
        let commits = section(&text, "new");
        let comparison = match other {
            Some(other) => Some(self.compare(id, cancel, at, &track, &other).await),
            None => None,
        };
        self.with(id, cancel, |run| {
            run.commit = Some(commit);
            if late_tag.is_some() {
                run.view.tag = late_tag;
            }
            run.view.code = Some(Code {
                commit: short,
                commits,
                comparison,
            });
        })
    }

    /// Informs only, so whatever goes wrong here just means that nothing is known.
    async fn compare(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        track: &Track,
        other: &Track,
    ) -> Comparison {
        let mut comparison = Comparison {
            with: other.name.clone(),
            version: None,
            result: CodeMatch::Unknown,
            ahead: Vec::new(),
            behind: Vec::new(),
        };
        let Some(target) = other.last_targets().first() else {
            return comparison;
        };
        let Ok(image) = self.running(target).await else {
            return comparison;
        };
        comparison.version = Some(ImageRef::parse(&image).version().to_owned());
        let history = self.history(other.id).await.unwrap_or_default();
        let Some(commit) = history
            .iter()
            .find(|release| {
                let mut changes = release.changes.iter();
                changes
                    .any(|change| change.target.workload == target.workload && change.to == image)
            })
            .and_then(|release| release.commit.clone())
        else {
            return comparison;
        };
        let compare = call("compare", &[&commit, &other.branch]);
        let folder = Some(track.folder.as_str());
        let Ok(server) = self.server(id, cancel, None) else {
            return comparison;
        };
        let compared = self.quick(id, cancel, at, server, folder, &compare);
        let Ok((text, Some(0))) = compared.await else {
            return comparison;
        };
        comparison.result = match text.lines().next() {
            Some("same") => CodeMatch::Same,
            Some("different") => CodeMatch::Different,
            _ => CodeMatch::Unknown,
        };
        comparison.ahead = section(&text, "ahead");
        comparison.behind = section(&text, "behind");
        comparison
    }

    /// Makes sure that nothing in the registry is overwritten, before time goes into a build.
    async fn check_tag(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        server_id: Option<ServerId>,
    ) -> AppResult<()> {
        let image = self.image(id, cancel, at)?;
        let (is_checked, own) = self.read(id, cancel, |run| {
            (run.checked.contains(&image), run.server_id)
        })?;
        let Some(server) = server_id.or(own).filter(|_| !is_checked) else {
            return Ok(());
        };
        match self.registry(id, cancel, at, server, &image).await? {
            RegistryAnswer::Missing => self.with(id, cancel, |run| {
                run.checked.insert(image);
            }),
            RegistryAnswer::Present => Err(AppError::new(
                ErrorCode::ReleaseTagExists,
                "This tag is already in the registry.",
            )),
            RegistryAnswer::Unknown => Err(AppError::new(
                ErrorCode::ReleaseUnchecked,
                "The registry couldn't be asked whether this tag is already there.",
            )),
        }
    }

    /// Gets the image of a deploy step ready, when it isn't the one from the step before.
    async fn prepare(&self, id: TrackId, cancel: &CancellationToken, at: usize) -> AppResult<()> {
        let (track, server, is_prepared) = self.read(id, cancel, |run| {
            (run.track.clone(), run.server_id, run.prepared.contains(&at))
        })?;
        if is_prepared {
            return Ok(());
        }
        let image = self.image(id, cancel, at)?;
        match track.source_at(at) {
            Some(source) => {
                self.check_tag(id, cancel, at, None).await?;
                match source {
                    ImageSource::Copy => {
                        let from = self.image(id, cancel, at.saturating_sub(1))?;
                        let copy = call("copy", &[&from, &image]);
                        self.send(id, cancel, at, None, &copy, &image).await?;
                    }
                    ImageSource::Build { command } => {
                        self.typed(id, cancel, at, command, None).await?;
                        self.push(id, cancel, at, None).await?;
                    }
                }
            }
            None if track.makes_images() => {}
            // Made elsewhere. Without this the pods would find out.
            None => {
                if let Some(server) = server
                    && let Ok(RegistryAnswer::Missing) =
                        self.registry(id, cancel, at, server, &image).await
                {
                    return Err(AppError::new(
                        ErrorCode::ReleaseImageMissing,
                        "This image isn't in the registry.",
                    ));
                }
            }
        }
        self.with(id, cancel, |run| {
            run.prepared.insert(at);
        })
    }

    async fn running(&self, target: &DeployTarget) -> AppResult<String> {
        self.rancher
            .image(&target.workload, target.container.as_deref())
            .await
    }

    async fn deploy(
        self: &Arc<Self>,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        targets: Vec<DeployTarget>,
        auto: bool,
        seen: Option<Seen>,
    ) -> AppResult<Next> {
        let image = self.image(id, cancel, at)?;
        let mut planned = Vec::new();
        let mut must_ask = !auto;
        for target in targets {
            let from = self.running(&target).await?;
            let environment = self.rancher.environment(&target.workload).await?;
            must_ask |= environment.is_none_or(|one| one == Environment::Production);
            planned.push(Change {
                target,
                from,
                to: image.clone(),
            });
        }
        let now: Seen = planned.iter().map(|change| change.from.clone()).collect();
        let has_said_yes = seen.as_ref() == Some(&now);
        let wait = self.with(id, cancel, |run| {
            let is_moved = planned.iter().any(|change| {
                let known = run.baseline.get(&change.target);
                change.from != change.to && known.is_some_and(|known| *known != change.from)
            });
            for change in &planned {
                run.baseline
                    .insert(change.target.clone(), change.from.clone());
            }
            run.view.planned = planned.clone();
            if has_said_yes || !(must_ask || is_moved) {
                run.view.state = RunState::Deploying;
                return false;
            }
            run.view.state = if is_moved {
                RunState::Moved
            } else {
                RunState::Waiting
            };
            true
        })?;
        if wait {
            return Ok(Next::Wait);
        }
        self.roll(id, cancel, planned, RolloutKind::Change).await?;
        Ok(Next::Go)
    }

    /// Changes every workload, then waits until all of them have settled.
    async fn roll(
        self: &Arc<Self>,
        id: TrackId,
        cancel: &CancellationToken,
        changes: Vec<Change>,
        kind: RolloutKind,
    ) -> AppResult<()> {
        let mut rollouts = Vec::new();
        let mut refused = None;
        for change in changes {
            let DeployTarget {
                workload,
                container,
            } = change.target.clone();
            if change.from == change.to {
                // Changed by an earlier try, or by someone else. It still has to be running.
                let follow = self.rancher.follow(workload, container, &change.to);
                rollouts.push(follow.await?);
                continue;
            }
            let roll = self
                .rancher
                .roll(workload, container, kind, &change.from, &change.to);
            match roll.await {
                Ok(rollout) => {
                    rollouts.push(rollout);
                    let release = self.with(id, cancel, |run| {
                        run.baseline
                            .insert(change.target.clone(), change.to.clone());
                        if kind == RolloutKind::Back {
                            return None;
                        }
                        run.view.changes.push(change);
                        Some(record(run, ReleaseOutcome::Partial))
                    })?;
                    if let Some(release) = release {
                        self.save_release(&release).await;
                    }
                }
                Err(error) => {
                    refused = Some(error);
                    break;
                }
            }
        }
        let mut failed = None;
        for rollout in rollouts {
            let rollout = settled(rollout).await?;
            if rollout.state == RolloutState::Failed {
                failed.get_or_insert(rollout);
            }
        }
        if let Some(error) = refused {
            return Err(error);
        }
        if let Some(rollout) = failed {
            let container = rollout.container.as_deref();
            let fallen = self.fallen(&rollout.workload, container).await;
            self.with(id, cancel, |run| run.view.fallen = fallen)?;
            return Err(AppError::new(
                ErrorCode::ReleaseRolloutFailed,
                format!("{} doesn't run the new version.", rollout.workload.name),
            ));
        }
        Ok(())
    }

    /* Afterwards */

    /// Looks after the new pods for a while. A version can start well and fall over later.
    async fn watch(
        &self,
        id: TrackId,
        cancel: &CancellationToken,
        at: usize,
        targets: &[DeployTarget],
        minutes: Option<u32>,
    ) -> AppResult<Next> {
        let minutes = match minutes {
            Some(minutes) => minutes,
            None => {
                let mut is_production = false;
                for target in targets {
                    let environment = self.rancher.environment(&target.workload).await?;
                    is_production |= environment.is_none_or(|one| one == Environment::Production);
                }
                usual_watch(is_production)
            }
        };
        if minutes == 0 {
            return Ok(Next::Go);
        }
        let total = (self.pace.minute * minutes).as_millis() as i64;
        let (enough, before) = self.with(id, cancel, |run| {
            run.view.state = RunState::Watching;
            run.view.fallen = None;
            run.enough = Arc::default();
            let watch = run.view.watch.get_or_insert_with(|| Watch::new(total));
            (run.enough.clone(), watch.elapsed)
        })?;
        let started = Instant::now();
        let (mut failed_reads, mut is_cut_short) = (0, false);
        // The first look only counts what happened before.
        let mut pause = Duration::ZERO;
        loop {
            tokio::select! {
                () = enough.notified() => is_cut_short = true,
                () = tokio::time::sleep(pause) => {}
            }
            pause = self.pace.poll;
            if is_cut_short {
                break;
            }
            let image = self.image(id, cancel, at)?;
            let mut seen = Vec::new();
            for target in targets {
                let pods = self
                    .rancher
                    .pods(&target.workload, target.container.as_deref());
                match pods.await {
                    Ok((running, _)) if running != image => is_cut_short = true,
                    Ok((_, pods)) => seen.push((&target.workload, pods)),
                    Err(error) => {
                        tracing::debug!(code = ?error.code, "the new pods could not be read");
                        failed_reads += 1;
                    }
                }
            }
            if seen.len() == targets.len() {
                failed_reads = 0;
            }
            if is_cut_short || failed_reads >= MAX_FAILED_READS {
                is_cut_short = true;
                break;
            }
            let trouble = self.with(id, cancel, |run| {
                let watch = run.view.watch.as_mut()?;
                for (key, pods) in seen {
                    watch.see(key, &pods, &mut run.restarts);
                }
                watch.elapsed = (before + started.elapsed().as_millis() as i64).min(total);
                watch.trouble().map(|pod| pod.workload.clone())
            })?;
            if let Some(workload) = trouble {
                let target = targets.iter().find(|target| target.workload == workload);
                let container = target.and_then(|target| target.container.as_deref());
                let fallen = self.fallen(&workload, container).await;
                self.with(id, cancel, |run| {
                    run.view.fallen = fallen;
                    run.view.state = RunState::Unwell;
                })?;
                return Ok(Next::Wait);
            }
            if self.read(id, cancel, |run| {
                let watch = run.view.watch.as_ref();
                watch.is_none_or(|watch| watch.elapsed >= total)
            })? {
                break;
            }
        }
        self.with(id, cancel, |run| {
            run.view.steps[at].watched = run.view.watch.take().map(|watch| match watch.result() {
                Watched::Healthy if is_cut_short => Watched::Unfinished,
                result => result,
            });
            run.restarts.clear();
        })?;
        Ok(Next::Go)
    }

    /// The new pod that says most about what went wrong.
    async fn fallen(&self, key: &WorkloadKey, container: Option<&str>) -> Option<FallenPod> {
        let (_, pods) = self.rancher.pods(key, container).await.ok()?;
        let pod = pods
            .into_iter()
            .filter(|pod| pod.is_new)
            .max_by_key(|pod| (!pod.is_ready, pod.restarts))?;
        let first = pod.containers.first().map(|one| one.name.clone());
        let end = pod.last_end;
        Some(FallenPod {
            workload: key.clone(),
            container: end
                .as_ref()
                .map(|end| end.container.clone())
                .or(container.map(str::to_owned))
                .or(first)?,
            pod: pod.name,
            has_previous: pod.restarts > 0,
            end,
        })
    }

    /// The user has seen enough of healthy pods, or wants to go on in spite of trouble.
    pub fn go_on(self: &Arc<Self>, id: TrackId) -> AppResult<()> {
        let (cancel, view) = {
            let mut runs = lock(&self.runs);
            let run = runs.get_mut(&id).ok_or_else(not_running)?;
            match run.view.state {
                RunState::Watching => {
                    run.enough.notify_one();
                    return Ok(());
                }
                RunState::Unwell => {}
                _ => return Err(not_running()),
            }
            if let Some(watch) = &mut run.view.watch {
                watch.is_accepted = true;
            }
            run.view.state = RunState::Watching;
            run.view.fallen = None;
            (run.cancel.clone(), run.view.clone())
        };
        self.tell(view);
        self.drive(id, cancel, None);
        Ok(())
    }

    /// Changes to pods have happened by now, so a failure to write them down can't undo the run.
    async fn save_release(&self, release: &Release) {
        if let Err(error) = self.repository.save_release(release).await {
            tracing::warn!(code = ?error.code, "a release could not be saved");
        }
    }

    async fn finish(&self, id: TrackId, cancel: &CancellationToken) -> AppResult<()> {
        let release = self.with(id, cancel, |run| {
            run.view.planned.clear();
            record(run, ReleaseOutcome::Released)
        })?;
        // Before the window hears that it is done, because it reads the history then.
        self.save_release(&release).await;
        self.with(id, cancel, |run| run.end(RunState::Done))
    }

    /* Going back */

    async fn way_back(
        &self,
        id: TrackId,
        to: BackTo,
    ) -> AppResult<(ReleaseApp, Track, Vec<Change>, String)> {
        let (app, track) = self.track(id).await?;
        let (images, tag) = match to {
            BackTo::BeforeRun => {
                let runs = lock(&self.runs);
                let run = runs.get(&id).ok_or_else(not_running)?;
                let images = undo(&run.view.changes);
                let tag = images
                    .last()
                    .map(|(_, image)| ImageRef::parse(image).version().to_owned());
                (images, tag.unwrap_or_default())
            }
            BackTo::Release { id: release } => {
                let history = self.history(id).await?;
                let release = history
                    .into_iter()
                    .find(|one| one.id == release)
                    .ok_or_else(|| AppError::not_found("version"))?;
                let images = release.return_to(track.last_targets()).ok_or_else(|| {
                    AppError::validation("This version never ran in every workload of this setup.")
                })?;
                (images, release.tag)
            }
        };
        let mut changes = Vec::new();
        for (target, to) in images {
            let from = self.running(&target).await?;
            if from != to {
                changes.push(Change { target, from, to });
            }
        }
        Ok((app, track, changes, tag))
    }

    /// Says what going back would do, after asking the registry whether the old image is there.
    pub async fn plan_back(&self, id: TrackId, to: BackTo) -> AppResult<BackPlan> {
        let (app, _, changes, _) = self.way_back(id, to).await?;
        let held = lock(&self.runs).get(&id).and_then(|run| run.held.clone());
        let mut plan = BackPlan {
            registry: RegistryAnswer::Present,
            missing: None,
            changes,
        };
        let mut images: Vec<_> = plan.changes.iter().map(|change| &change.to).collect();
        images.dedup();
        for image in images {
            let answer = match app.server_id {
                Some(server) => {
                    let check = call("check", &[image]);
                    let asked = self.ask(server, app.run_as.as_ref(), held.clone(), &check);
                    match asked.await {
                        Ok((text, code)) => registry_answer(&text, code == Some(0)),
                        Err(error) => {
                            tracing::debug!(code = ?error.code, "the registry could not be asked");
                            RegistryAnswer::Unknown
                        }
                    }
                }
                None => RegistryAnswer::Unknown,
            };
            match answer {
                RegistryAnswer::Missing => {
                    plan.missing = Some(image.clone());
                    plan.registry = answer;
                    break;
                }
                RegistryAnswer::Unknown => plan.registry = answer,
                RegistryAnswer::Present => {}
            }
        }
        Ok(plan)
    }

    /// The user has said yes to the plan. `seen` is what each of its workloads ran.
    pub async fn go_back(self: &Arc<Self>, id: TrackId, to: BackTo, seen: Seen) -> AppResult<()> {
        self.lifecycle.ensure_running()?;
        let (app, track, changes, tag) = self.way_back(id, to).await?;
        if changes.is_empty() {
            return Err(AppError::validation("This version already runs."));
        }
        let from: Seen = changes.iter().map(|change| change.from.clone()).collect();
        if from != seen {
            return Err(AppError::new(
                ErrorCode::RancherChanged,
                "Someone changed a workload in the meantime.",
            ));
        }
        let history = self.history(id).await?;
        let mut left: Vec<_> = history
            .into_iter()
            .filter(|release| {
                release.changes.iter().any(|change| {
                    changes.iter().any(|back| {
                        back.target.workload == change.target.workload && back.from == change.to
                    })
                })
            })
            .collect();
        left.truncate(1);
        let (cancel, view) = {
            let mut runs = lock(&self.runs);
            if runs.get(&id).is_some_and(|run| {
                run.view.state.is_busy()
                    || (run.view.state.is_live() && matches!(to, BackTo::Release { .. }))
            }) {
                return Err(AppError::new(
                    ErrorCode::Conflict,
                    "Wait for the release to finish, or stop it first.",
                ));
            }
            let cancel = self.lifecycle.child_token();
            if matches!(to, BackTo::Release { .. }) {
                let steps = track.steps.len();
                let before = runs.insert(
                    id,
                    Run {
                        view: ReleaseRun {
                            id: RunId::new(),
                            app_id: app.id,
                            track_id: id,
                            state: RunState::GoingBack,
                            tag: None,
                            step: steps,
                            steps: vec![StepRun::default(); steps],
                            code: None,
                            planned: Vec::new(),
                            changes: Vec::new(),
                            is_going_back: true,
                            question: None,
                            watch: None,
                            fallen: None,
                            error: None,
                        },
                        server_id: app.server_id,
                        run_as: None,
                        held: None,
                        input: None,
                        asked_for: HashSet::new(),
                        compared_with: None,
                        baseline: HashMap::new(),
                        commit: None,
                        outputs: track.steps.iter().map(|_| Output::default()).collect(),
                        checked: HashSet::new(),
                        prepared: HashSet::new(),
                        release: None,
                        restarts: HashMap::new(),
                        enough: Arc::default(),
                        connections: Vec::new(),
                        cancel: CancellationToken::new(),
                        track,
                    },
                );
                if let Some(before) = before {
                    before.cancel.cancel();
                }
            }
            let run = runs.get_mut(&id).ok_or_else(not_running)?;
            run.cancel.cancel();
            run.cancel = cancel.clone();
            run.view.is_going_back = true;
            run.view.state = RunState::GoingBack;
            run.view.tag = Some(tag);
            run.view.watch = None;
            run.view.fallen = None;
            run.view.error = None;
            run.view.planned = changes.clone();
            (cancel, run.view.clone())
        };
        self.tell(view);
        let service = self.clone();
        self.lifecycle.spawn(async move {
            let work = async {
                service
                    .roll(id, &cancel, changes, RolloutKind::Back)
                    .await?;
                for release in &mut left {
                    release.outcome = ReleaseOutcome::RolledBack;
                    service.save_release(release).await;
                }
                Ok(())
            };
            let result = tokio::select! {
                biased;
                () = cancel.cancelled() => return,
                result = work => result,
            };
            let _ = service.with(id, &cancel, |run| match result {
                Ok(()) => run.end(RunState::WentBack),
                Err(error) => {
                    run.end(RunState::Failed);
                    run.view.error = Some(error);
                }
            });
        });
        Ok(())
    }
}

/// What the run has done so far, as an entry of the history.
fn record(run: &mut Run, outcome: ReleaseOutcome) -> Release {
    let release = run.release.get_or_insert_with(|| Release {
        id: ReleaseId::new(),
        track_id: run.track.id,
        tag: run.view.tag.clone().unwrap_or_default(),
        commit: run.commit.clone(),
        outcome,
        changes: Vec::new(),
        released_at: now_ms(),
    });
    release.outcome = outcome;
    release.changes.clone_from(&run.view.changes);
    release.clone()
}

fn tag_used(tag: &str) -> AppError {
    AppError::new(
        ErrorCode::ReleaseTagUsed,
        format!("{tag} was used before. Use a new tag, so you can still go back to it."),
    )
}

/// The servers that the steps run on.
fn servers(track: &Track, own: Option<ServerId>) -> Vec<ServerId> {
    let mut servers: Vec<ServerId> = Vec::new();
    for step in &track.steps {
        let server = match step {
            Step::Ask { .. } | Step::Deploy { image: None, .. } => None,
            Step::Build { server_id, .. } | Step::Command { server_id, .. } => server_id.or(own),
            Step::Pull | Step::Push | Step::Deploy { .. } => own,
        };
        if let Some(server) = server.filter(|server| !servers.contains(server)) {
            servers.push(server);
        }
    }
    servers
}

fn section(text: &str, name: &str) -> Vec<Commit> {
    let lines: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix(name)?.strip_prefix('\t'))
        .collect();
    read_commits(&lines.join("\n"))
}

fn failure(text: &str, code: Option<u32>) -> AppError {
    let mut error = command_failed(code);
    if let Some(line) = text.lines().last() {
        error.message = line.chars().filter(|c| !c.is_control()).take(300).collect();
    }
    error
}

async fn settled(mut rollout: watch::Receiver<Rollout>) -> AppResult<Rollout> {
    let ended = rollout
        .wait_for(|rollout| rollout.state != RolloutState::Running)
        .await;
    match ended {
        Ok(rollout) => Ok(rollout.clone()),
        // Another change took its place.
        Err(_) => Err(AppError::new(
            ErrorCode::RancherChanged,
            "Someone changed a workload in the meantime.",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_comes_in_whole_characters_and_drops_its_beginning() {
        let mut output = Output::default();
        let thai = "ดึงโค้ด".as_bytes();
        output.push(&thai[..4]);
        let first = output.piece(0);
        assert_eq!((first.text.as_str(), first.to), ("ด", 3));
        output.push(&thai[4..]);
        assert_eq!(output.piece(first.to).text, "ึงโค้ด");

        output.push(&vec![b'x'; MAX_OUTPUT]);
        let piece = output.piece(0);
        assert!(piece.from > 0 && piece.text.starts_with('x'));
        assert_eq!(output.piece(output.end()).text, "");
        assert_eq!(output.piece(u64::MAX).from, output.end());
    }

    #[test]
    fn going_back_returns_to_where_the_run_began() {
        let target = crate::domain::release::tests::target("shop");
        let change = |from: &str, to: &str| Change {
            target: target.clone(),
            from: from.into(),
            to: to.into(),
        };
        let back = undo(&[change("shop:1", "shop:2"), change("shop:2", "shop:3")]);
        assert_eq!(back, [(target.clone(), "shop:1".to_owned())]);
    }
}
