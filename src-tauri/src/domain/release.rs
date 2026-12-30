//! How an app gets from its code to its users: the steps of a release, and what a run reports.

use super::{
    ids::{ReleaseAppId, ReleaseId, RunId, ServerId, TrackId},
    image::{image_name, image_tag},
    login::{LoginQuestion, RunAs},
    rancher::{Pod, PodEnd, WorkloadKey, is_resource_name},
    required_text, text_enum,
};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use ts_rs::TS;

const MAX_TRACKS: usize = 10;
const MAX_STEPS: usize = 40;
const MAX_TARGETS: usize = 20;
const MAX_COMMAND: usize = 4000;
const MAX_WATCH: u32 = 60;

text_enum!(TagRule {
    // The number after the one that runs now.
    Next => "next",
    Date => "date",
    // Known once the code has been pulled.
    Commit => "commit",
    GitTag => "gitTag",
    // One of the images already on the build machine.
    Pick => "pick",
    Typed => "typed",
});

impl TagRule {
    pub fn is_late(self) -> bool {
        matches!(self, Self::Commit | Self::GitTag)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeployTarget {
    pub workload: WorkloadKey,
    /// Missing when the workload has only one.
    pub container: Option<String>,
}

/// Where an image comes from whose name differs from the step before.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "how", rename_all = "camelCase")]
#[ts(export)]
pub enum ImageSource {
    /// The same image under another name.
    Copy,
    Build {
        command: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StepImage {
    pub name: String,
    #[serde(flatten)]
    pub source: ImageSource,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum Step {
    Pull,
    Build {
        name: Option<String>,
        command: String,
        /// Missing for the setup's build machine.
        server_id: Option<ServerId>,
    },
    Push,
    Command {
        name: Option<String>,
        command: String,
        server_id: Option<ServerId>,
    },
    /// Waits for the user.
    Ask {
        message: String,
    },
    Deploy {
        targets: Vec<DeployTarget>,
        /// Goes ahead without asking. Never honoured for Production or unmarked namespaces.
        auto: bool,
        /// Set when this step doesn't use the image of the step before.
        image: Option<StepImage>,
        /// How many minutes the new pods are watched. 0 turns it off, and missing leaves it to
        /// the environment.
        #[serde(default)]
        watch: Option<u32>,
    },
}

/// How long new pods are watched when the step doesn't say.
pub fn usual_watch(is_production: bool) -> u32 {
    if is_production { 5 } else { 2 }
}

/// Whose code a release is compared with after the pull.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum CompareWith {
    /// The environment before this one, if there is one.
    #[default]
    Before,
    Nothing,
    Track {
        id: TrackId,
    },
}

/// One environment's way out: its own folder, branch, image, steps and history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TrackInput {
    /// A new one gets its id where it is made, so that others can name it before it is saved.
    pub id: TrackId,
    /// Empty when the app has only one.
    pub name: String,
    pub folder: String,
    pub branch: String,
    pub image: String,
    pub tag_rule: TagRule,
    pub compare_with: CompareWith,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReleaseAppInput {
    pub name: String,
    /// The build machine.
    pub server_id: Option<ServerId>,
    /// The account that does the work on the build machine, when it isn't the one signed in.
    pub run_as: Option<RunAs>,
    pub tracks: Vec<TrackInput>,
    /// The same for everyone who uses the same shared file.
    pub share_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS, Deserialize)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub folder: String,
    pub branch: String,
    pub image: String,
    pub tag_rule: TagRule,
    pub compare_with: CompareWith,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS, Deserialize)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReleaseApp {
    pub id: ReleaseAppId,
    pub name: String,
    pub server_id: Option<ServerId>,
    pub run_as: Option<RunAs>,
    pub tracks: Vec<Track>,
    pub share_id: Option<String>,
    /// It came from a backup file, and nobody has read its commands on this computer yet.
    #[serde(default)]
    pub needs_review: bool,
}

/// Checks a branch name. What passes means nothing special to a shell or to git's options.
pub fn branch_name(text: &str) -> AppResult<String> {
    let name = text.trim();
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-/+#@".contains(c);
    let is_bad = name.is_empty()
        || name.len() > 200
        || !name.starts_with(|c: char| c.is_ascii_alphanumeric())
        || !name.chars().all(is_plain)
        || name.contains("..")
        || name.contains("@{")
        || name.ends_with(['/', '.']);
    if is_bad {
        return Err(AppError::validation("This isn't a valid branch name."));
    }
    Ok(name.to_owned())
}

/// Checks a folder on a server: `/srv/shop`, `~` or `~/shop`.
pub fn code_folder(text: &str) -> AppResult<String> {
    let folder = text.trim();
    let is_full = folder.starts_with('/') || folder == "~" || folder.starts_with("~/");
    if !is_full || folder.len() > 1000 || folder.chars().any(char::is_control) {
        return Err(AppError::validation(
            "Enter the full code folder, such as ~/shop.",
        ));
    }
    let trimmed = folder.trim_end_matches('/');
    Ok(if trimmed.is_empty() { "/" } else { trimmed }.to_owned())
}

fn command(text: &str) -> AppResult<String> {
    let text = text.trim();
    // Line breaks are fine: this is what the user's own shell reads.
    let is_odd = |c: char| c.is_control() && c != '\n' && c != '\t';
    if text.is_empty() {
        return Err(AppError::validation("There is no command."));
    }
    if text.chars().count() > MAX_COMMAND || text.chars().any(is_odd) {
        return Err(AppError::validation("This command can't be used."));
    }
    Ok(text.to_owned())
}

fn optional_name(name: Option<String>) -> AppResult<Option<String>> {
    name.filter(|name| !name.trim().is_empty())
        .map(|name| required_text("The step name", &name, 120))
        .transpose()
}

impl Step {
    fn validated(self) -> AppResult<Self> {
        Ok(match self {
            Self::Pull => Self::Pull,
            Self::Push => Self::Push,
            Self::Build {
                name,
                command: text,
                server_id,
            } => Self::Build {
                name: optional_name(name)?,
                command: command(&text)?,
                server_id,
            },
            Self::Command {
                name,
                command: text,
                server_id,
            } => Self::Command {
                name: optional_name(name)?,
                command: command(&text)?,
                server_id,
            },
            Self::Ask { message } => {
                let message = message.trim();
                if message.chars().count() > 500 || message.chars().any(char::is_control) {
                    return Err(AppError::validation("The message is too long."));
                }
                Self::Ask {
                    message: message.to_owned(),
                }
            }
            Self::Deploy {
                targets,
                auto,
                image,
                watch,
            } => {
                if watch.is_some_and(|minutes| minutes > MAX_WATCH) {
                    return Err(AppError::validation("Watch for up to 60 minutes."));
                }
                if targets.is_empty() || targets.len() > MAX_TARGETS {
                    return Err(AppError::validation("Choose a workload."));
                }
                let mut checked: Vec<DeployTarget> = Vec::new();
                for target in targets {
                    if let Some(container) = &target.container
                        && !is_resource_name(container)
                    {
                        return Err(AppError::validation("This isn't a valid container."));
                    }
                    let target = DeployTarget {
                        workload: target.workload.validated()?,
                        ..target
                    };
                    if checked.iter().any(|one| one.workload == target.workload) {
                        return Err(AppError::validation("A workload is listed twice."));
                    }
                    checked.push(target);
                }
                let image = match image {
                    None => None,
                    Some(image) => Some(StepImage {
                        name: image_name(&image.name)?,
                        source: match image.source {
                            ImageSource::Copy => ImageSource::Copy,
                            ImageSource::Build { command: text } => ImageSource::Build {
                                command: command(&text)?,
                            },
                        },
                    }),
                };
                Self::Deploy {
                    targets: checked,
                    auto,
                    image,
                    watch,
                }
            }
        })
    }

    /// Runs on a server, not in Rancher.
    fn needs_server(&self) -> bool {
        match self {
            Self::Ask { .. } => false,
            Self::Deploy { image, .. } => image.is_some(),
            _ => true,
        }
    }

    /// Works in the code folder.
    pub fn uses_folder(&self) -> bool {
        match self {
            Self::Pull | Self::Build { .. } | Self::Command { .. } => true,
            Self::Push | Self::Ask { .. } => false,
            Self::Deploy { image, .. } => image
                .as_ref()
                .is_some_and(|image| matches!(image.source, ImageSource::Build { .. })),
        }
    }

    pub fn targets(&self) -> &[DeployTarget] {
        match self {
            Self::Deploy { targets, .. } => targets,
            _ => &[],
        }
    }

    fn command(&self) -> Option<&str> {
        match self {
            Self::Build { command, .. } | Self::Command { command, .. } => Some(command),
            _ => None,
        }
    }
}

impl TrackInput {
    /// The server is needed to tell whether every step has a place to run.
    fn validated(self, has_server: bool, needs_name: bool) -> AppResult<Track> {
        let name = if needs_name {
            required_text("The environment name", &self.name, 60)?
        } else {
            String::new()
        };
        if self.steps.is_empty() || self.steps.len() > MAX_STEPS {
            return Err(AppError::validation("Add at least one step."));
        }
        let mut steps = Vec::with_capacity(self.steps.len());
        for (index, step) in self.steps.into_iter().enumerate() {
            steps.push(step.validated().map_err(|mut error| {
                error.message = format!("Step {}: {}", index + 1, error.message);
                error
            })?);
        }
        let place = |wanted: fn(&Step) -> bool| steps.iter().position(wanted);
        let last = |wanted: fn(&Step) -> bool| steps.iter().rposition(wanted);
        let pull = place(|step| matches!(step, Step::Pull));
        let push = place(|step| matches!(step, Step::Push));
        let deploy = place(|step| matches!(step, Step::Deploy { .. }));
        let builds = |step: &Step| matches!(step, Step::Build { .. });
        let last_build = last(|step| matches!(step, Step::Build { .. }));
        let made = last(|step| matches!(step, Step::Build { .. } | Step::Push));
        if deploy.is_some_and(|deploy| made.is_some_and(|made| made > deploy)) {
            return Err(AppError::validation(
                "Build and push must come before the deploy.",
            ));
        }
        if push.is_some_and(|push| last_build.is_some_and(|build| build > push)) {
            return Err(AppError::validation("Build must come before the push."));
        }
        if !has_server && steps.iter().any(Step::needs_server) {
            return Err(AppError::validation("Choose the build machine."));
        }
        // What a step uses before the pull has answered it would be empty.
        let is_early = |index: usize| pull.is_none_or(|pull| index < pull);
        let is_late = self.tag_rule.is_late();
        for (index, step) in steps.iter().enumerate() {
            let text = step.command().unwrap_or_default();
            let uses_tag = text.contains("{tag}")
                || matches!(step, Step::Build { .. } | Step::Push | Step::Deploy { .. });
            if is_early(index) && ((is_late && uses_tag) || text.contains("{commit}")) {
                return Err(AppError::validation(format!(
                    "Step {}: pull the code before this step, because it uses the commit.",
                    index + 1
                )));
            }
        }
        let folder = if self.folder.trim().is_empty() && pull.is_none() && !steps.iter().any(builds)
        {
            String::new()
        } else {
            code_folder(&self.folder)?
        };
        Ok(Track {
            id: self.id,
            name,
            folder,
            branch: if self.branch.trim().is_empty() && pull.is_none() {
                String::new()
            } else {
                branch_name(&self.branch)?
            },
            image: image_name(&self.image)?,
            tag_rule: self.tag_rule,
            compare_with: self.compare_with,
            steps,
        })
    }
}

impl ReleaseAppInput {
    pub fn validated(self, id: ReleaseAppId) -> AppResult<ReleaseApp> {
        let name = required_text("The name", &self.name, 120)?;
        if self.tracks.is_empty() || self.tracks.len() > MAX_TRACKS {
            return Err(AppError::validation("Add at least one environment."));
        }
        let (has_server, several) = (self.server_id.is_some(), self.tracks.len() > 1);
        let tracks = self
            .tracks
            .into_iter()
            .map(|track| {
                let label = track.name.trim().to_owned();
                track.validated(has_server, several).map_err(|mut error| {
                    if several && !label.is_empty() {
                        error.message = format!("{label}: {}", error.message);
                    }
                    error
                })
            })
            .collect::<AppResult<Vec<_>>>()?;
        for (index, track) in tracks.iter().enumerate() {
            let mut before = tracks[..index].iter();
            if before.any(|other| {
                other.id == track.id || (several && other.name.eq_ignore_ascii_case(&track.name))
            }) {
                return Err(AppError::validation("Two environments have the same name."));
            }
        }
        let ids: Vec<_> = tracks.iter().map(|track| track.id).collect();
        if tracks.iter().any(|track| match track.compare_with {
            CompareWith::Track { id } => id == track.id || !ids.contains(&id),
            _ => false,
        }) {
            return Err(AppError::validation(
                "Choose another environment to compare with.",
            ));
        }
        let share_id = self.share_id.filter(|id| uuid::Uuid::parse_str(id).is_ok());
        Ok(ReleaseApp {
            needs_review: false,
            id,
            name,
            server_id: self.server_id,
            run_as: self.run_as.map(RunAs::validated).transpose()?,
            tracks,
            share_id,
        })
    }
}

impl ReleaseApp {
    /// The environment that a release to `track` is compared with.
    pub fn compared_with(&self, track: TrackId) -> Option<&Track> {
        let index = self.tracks.iter().position(|one| one.id == track)?;
        match self.tracks[index].compare_with {
            CompareWith::Before => index.checked_sub(1).map(|before| &self.tracks[before]),
            CompareWith::Nothing => None,
            CompareWith::Track { id } => self.tracks.iter().find(|one| one.id == id),
        }
    }
}

/// What goes where `{image}`, `{tag}`, `{branch}` and `{commit}` stand in a command.
#[derive(Debug, Clone, Default)]
pub struct Values {
    pub image: String,
    pub tag: String,
    pub branch: String,
    pub commit: String,
}

impl Values {
    /// Every value has passed a check that leaves nothing a shell would act on. Goes through the
    /// text once, so a value can't bring in another placeholder.
    pub fn fill(&self, text: &str) -> String {
        let all = [
            ("{image}", &self.image),
            ("{tag}", &self.tag),
            ("{branch}", &self.branch),
            ("{commit}", &self.commit),
        ];
        let mut filled = String::with_capacity(text.len() + 64);
        let mut rest = text;
        while let Some(open) = rest.find('{') {
            filled.push_str(&rest[..open]);
            rest = &rest[open..];
            match all.iter().find(|(mark, _)| rest.starts_with(mark)) {
                Some((mark, value)) => {
                    filled.push_str(value);
                    rest = &rest[mark.len()..];
                }
                None => {
                    filled.push('{');
                    rest = &rest[1..];
                }
            }
        }
        filled.push_str(rest);
        filled
    }
}

impl Track {
    /// The image that the step at `index` works with.
    pub fn image_at(&self, index: usize) -> &str {
        let own = self.steps.iter().take(index + 1).rev();
        own.filter_map(|step| match step {
            Step::Deploy {
                image: Some(image), ..
            } => Some(image.name.as_str()),
            _ => None,
        })
        .next()
        .unwrap_or(&self.image)
    }

    /// Where to get the image of the deploy at `index`, when it isn't the one from before.
    pub fn source_at(&self, index: usize) -> Option<&ImageSource> {
        let Some(Step::Deploy {
            image: Some(image), ..
        }) = self.steps.get(index)
        else {
            return None;
        };
        let before = index
            .checked_sub(1)
            .map_or(self.image.as_str(), |before| self.image_at(before));
        (image.name != before).then_some(&image.source)
    }

    /// Makes images itself, so a tag must be new.
    pub fn makes_images(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step, Step::Build { .. } | Step::Push))
    }

    /// Where the release ends up.
    pub fn last_targets(&self) -> &[DeployTarget] {
        self.steps
            .iter()
            .rev()
            .map(Step::targets)
            .find(|targets| !targets.is_empty())
            .unwrap_or_default()
    }
}

/// What one release did to one container.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Change {
    pub target: DeployTarget,
    pub from: String,
    pub to: String,
}

text_enum!(ReleaseOutcome {
    // Some steps are still to come, or never will.
    Partial => "partial",
    Released => "released",
    RolledBack => "rolledBack",
});

/// A version that reached at least one workload.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Release {
    pub id: ReleaseId,
    pub track_id: TrackId,
    pub tag: String,
    pub commit: Option<String>,
    pub outcome: ReleaseOutcome,
    pub changes: Vec<Change>,
    #[ts(type = "number")]
    pub released_at: i64,
}

impl Release {
    /// The changes that bring this version back to `targets`, or `None` when it never reached
    /// all of them.
    pub fn return_to(&self, targets: &[DeployTarget]) -> Option<Vec<(DeployTarget, String)>> {
        let image = |target: &DeployTarget| {
            let mut changes = self.changes.iter().rev();
            changes
                .find(|change| change.target.workload == target.workload)
                .map(|change| (change.target.clone(), change.to.clone()))
        };
        targets.iter().map(image).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Commit {
    pub id: String,
    pub subject: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum CodeMatch {
    Same,
    Different,
    /// That version wasn't released from here, or its commit isn't in this folder.
    Unknown,
}

/// How the code compares to what runs in the environment before this one.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Comparison {
    /// The other environment's name.
    pub with: String,
    pub version: Option<String>,
    pub result: CodeMatch,
    /// In this release but not there.
    pub ahead: Vec<Commit>,
    /// There but not in this release.
    pub behind: Vec<Commit>,
}

/// What the pull brought.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Code {
    pub commit: String,
    /// New since the last release from here, or since the pull. Newest first.
    pub commits: Vec<Commit>,
    pub comparison: Option<Comparison>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RunState {
    Running,
    /// Rancher is replacing pods.
    Deploying,
    /// The new version is up, and its pods are watched for a while.
    Watching,
    /// A new pod kept falling over. The user decides.
    Unwell,
    /// The user has to say yes.
    Waiting,
    /// Someone else changed a workload since the run began.
    Moved,
    Failed,
    Stopped,
    Done,
    GoingBack,
    WentBack,
}

impl RunState {
    /// Something happens, or is about to, so the setup must not change.
    pub fn is_live(self) -> bool {
        self.is_busy() || matches!(self, Self::Waiting | Self::Moved | Self::Watching)
    }

    pub fn is_busy(self) -> bool {
        matches!(self, Self::Running | Self::Deploying | Self::GoingBack)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StepRun {
    #[ts(type = "number | null")]
    pub started_at: Option<i64>,
    /// Set once the step has ended well.
    #[ts(type = "number | null")]
    pub took_ms: Option<i64>,
    /// How much output there is to ask for.
    #[ts(type = "number")]
    pub output_bytes: u64,
    /// What watching the new pods found. Missing when nobody watched.
    pub watched: Option<Watched>,
}

/// How the new pods did while they were watched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum Watched {
    Healthy,
    Restarted {
        times: u32,
    },
    /// Rancher stopped answering, someone changed the workload, or the user had seen enough.
    Unfinished,
}

/// One new pod while it is watched.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WatchedPod {
    pub workload: WorkloadKey,
    pub name: String,
    pub is_ready: bool,
    /// When it was first seen, and when it fell over, in milliseconds since the watch began.
    #[ts(type = "number")]
    pub since: i64,
    #[ts(type = "number[]")]
    pub falls: Vec<i64>,
}

/// The pod that a run stopped for.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FallenPod {
    pub workload: WorkloadKey,
    pub pod: String,
    pub container: String,
    /// Whether it ran before, so that there is a log of the run that ended.
    pub has_previous: bool,
    pub end: Option<PodEnd>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Watch {
    /// How long it has been going on, and how long it goes on, in milliseconds.
    #[ts(type = "number")]
    pub elapsed: i64,
    #[ts(type = "number")]
    pub total: i64,
    pub pods: Vec<WatchedPod>,
    /// The user has seen the trouble and wants to go on watching.
    pub is_accepted: bool,
}

/// Falling over once may be bad luck.
const MOST_FALLS: usize = 1;

impl Watch {
    pub fn new(total: i64) -> Self {
        Self {
            elapsed: 0,
            total,
            pods: Vec::new(),
            is_accepted: false,
        }
    }

    /// Takes in how the new pods of one workload are now. `before` holds the restarts that were
    /// counted already.
    pub fn see(&mut self, key: &WorkloadKey, pods: &[Pod], before: &mut HashMap<String, u32>) {
        let at = self.elapsed;
        for pod in pods.iter().filter(|pod| pod.is_new) {
            let known = before.insert(pod.name.clone(), pod.restarts);
            let is_same = |one: &WatchedPod| one.workload == *key && one.name == pod.name;
            let index = self.pods.iter().position(is_same).unwrap_or_else(|| {
                self.pods.push(WatchedPod {
                    workload: key.clone(),
                    name: pod.name.clone(),
                    is_ready: pod.is_ready,
                    since: at,
                    falls: Vec::new(),
                });
                self.pods.len() - 1
            });
            let watched = &mut self.pods[index];
            watched.is_ready = pod.is_ready;
            // A pod that is new since the last look has fallen as often as it says.
            let is_first_look = at == 0 && known.is_none();
            let base = known.unwrap_or(if is_first_look { pod.restarts } else { 0 });
            for _ in 0..pod.restarts.saturating_sub(base).min(20) {
                watched.falls.push(at);
            }
        }
    }

    pub fn falls(&self) -> u32 {
        self.pods.iter().map(|pod| pod.falls.len() as u32).sum()
    }

    /// A pod that needs the user to look at it.
    pub fn trouble(&self) -> Option<&WatchedPod> {
        if self.is_accepted {
            return None;
        }
        self.pods.iter().find(|pod| pod.falls.len() > MOST_FALLS)
    }

    pub fn result(&self) -> Watched {
        match self.falls() {
            0 if self.pods.iter().all(|pod| pod.is_ready) => Watched::Healthy,
            0 => Watched::Unfinished,
            times => Watched::Restarted { times },
        }
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReleaseRun {
    pub id: RunId,
    pub app_id: ReleaseAppId,
    pub track_id: TrackId,
    pub state: RunState,
    /// Missing until the pull has answered it.
    pub tag: Option<String>,
    /// The step the run is at, or the number of steps when it is past the last.
    pub step: usize,
    pub steps: Vec<StepRun>,
    pub code: Option<Code>,
    /// What the workloads of the current step run now, and what they will run.
    pub planned: Vec<Change>,
    /// What this run has changed in Rancher.
    pub changes: Vec<Change>,
    /// Going back is all that is left to try. The steps can't carry on.
    pub is_going_back: bool,
    /// What the command that runs now waits for.
    pub question: Option<LoginQuestion>,
    /// Set while new pods are watched, and when one of them kept falling over.
    pub watch: Option<Watch>,
    /// The pod that shows what went wrong.
    pub fallen: Option<FallenPod>,
    pub error: Option<AppError>,
}

/// What the build machine says about an image in the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RegistryAnswer {
    Present,
    Missing,
    /// It couldn't be asked.
    Unknown,
}

/// Reads what `docker manifest inspect` and similar commands print.
pub fn registry_answer(text: &str, succeeded: bool) -> RegistryAnswer {
    if succeeded {
        return RegistryAnswer::Present;
    }
    let text = text.to_ascii_lowercase();
    let says = |words: &[&str]| words.iter().any(|word| text.contains(word));
    // "Not found" alone may be about a host, a program or a certificate.
    if says(&[
        "no such manifest",
        "manifest unknown",
        "manifest_unknown",
        "name unknown",
        "name_unknown",
        "repository name not known",
    ]) || text
        .lines()
        .any(|line| line.starts_with("error: ") && line.trim_end().ends_with(": not found"))
    {
        return RegistryAnswer::Missing;
    }
    RegistryAnswer::Unknown
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LocalImage {
    pub tag: String,
    /// As the build machine writes it.
    pub created: String,
}

/// Reads lines of `tag<tab>created`.
pub fn read_local_images(text: &str) -> Vec<LocalImage> {
    text.lines()
        .filter_map(|line| line.split_once('\t'))
        .filter_map(|(tag, created)| {
            Some(LocalImage {
                tag: image_tag(tag).ok()?,
                created: created.trim().to_owned(),
            })
        })
        .take(50)
        .collect()
}

/// Reads lines of `commit<tab>subject`.
pub fn read_commits(text: &str) -> Vec<Commit> {
    text.lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(id, _)| is_commit(id))
        .map(|(id, subject)| Commit {
            id: id.to_owned(),
            subject: subject.to_owned(),
        })
        .collect()
}

pub fn is_commit(text: &str) -> bool {
    (7..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::domain::{ids::RancherId, rancher::WorkloadKind};

    pub fn target(name: &str) -> DeployTarget {
        DeployTarget {
            workload: WorkloadKey {
                rancher_id: RancherId::parse("7f1f4a86-9a0a-4a8b-8d8e-000000000001").unwrap(),
                cluster: "local".into(),
                namespace: "shop".into(),
                kind: WorkloadKind::Deployment,
                name: name.into(),
            },
            container: None,
        }
    }

    fn build() -> Step {
        Step::Build {
            name: None,
            command: "docker build -t {image}:{tag} .".into(),
            server_id: None,
        }
    }

    fn deploy(image: Option<StepImage>) -> Step {
        Step::Deploy {
            targets: vec![target("shop")],
            auto: false,
            image,
            watch: None,
        }
    }

    fn app(steps: Vec<Step>, rule: TagRule) -> ReleaseAppInput {
        ReleaseAppInput {
            name: "shop".into(),
            server_id: Some(ServerId::new()),
            run_as: None,
            tracks: vec![TrackInput {
                id: TrackId::new(),
                name: String::new(),
                folder: "~/shop/".into(),
                branch: "main".into(),
                image: "registry.example.com:5555/group/project/shop/uat".into(),
                tag_rule: rule,
                compare_with: CompareWith::Before,
                steps,
            }],
            share_id: None,
        }
    }

    fn check(steps: Vec<Step>, rule: TagRule) -> AppResult<ReleaseApp> {
        app(steps, rule).validated(ReleaseAppId::new())
    }

    #[test]
    fn steps_must_be_in_an_order_that_works() {
        let usual = || vec![Step::Pull, build(), Step::Push, deploy(None)];
        let app = check(usual(), TagRule::Next).unwrap();
        assert_eq!(app.tracks[0].folder, "~/shop");
        assert!(check(usual(), TagRule::Commit).is_ok());

        let early = vec![build(), Step::Pull, Step::Push, deploy(None)];
        assert!(check(early.clone(), TagRule::Next).is_ok());
        assert!(check(early, TagRule::Commit).is_err());
        for steps in [
            vec![],
            vec![Step::Pull, deploy(None), build()],
            vec![Step::Push, build(), deploy(None)],
            vec![Step::Deploy {
                targets: vec![],
                auto: true,
                image: None,
                watch: None,
            }],
            vec![Step::Deploy {
                targets: vec![target("a"), target("a")],
                auto: true,
                image: None,
                watch: None,
            }],
            vec![Step::Command {
                name: None,
                command: "echo {commit}".into(),
                server_id: None,
            }],
        ] {
            assert!(check(steps.clone(), TagRule::Next).is_err(), "{steps:?}");
        }
    }

    #[test]
    fn a_server_is_needed_only_for_work_on_one() {
        let without = |steps| {
            let mut input = app(steps, TagRule::Typed);
            input.server_id = None;
            input.validated(ReleaseAppId::new())
        };
        assert!(without(vec![deploy(None)]).is_ok());
        assert!(without(vec![Step::Push, deploy(None)]).is_err());
    }

    #[test]
    fn environments_need_names_of_their_own() {
        let mut input = app(vec![deploy(None)], TagRule::Next);
        input.tracks.push(input.tracks[0].clone());
        input.tracks[1].id = TrackId::new();
        assert!(input.clone().validated(ReleaseAppId::new()).is_err());
        input.tracks[0].name = "UAT".into();
        input.tracks[1].name = "uat".into();
        assert!(input.clone().validated(ReleaseAppId::new()).is_err());
        input.tracks[1].name = "Production".into();
        assert!(input.validated(ReleaseAppId::new()).is_ok());
    }

    #[test]
    fn each_of_four_environments_can_choose_what_it_is_compared_with() {
        let mut input = app(
            vec![Step::Pull, build(), Step::Push, deploy(None)],
            TagRule::Next,
        );
        let first = input.tracks[0].clone();
        input.tracks = ["Dev", "SIT", "UAT", "Live"]
            .map(|name| TrackInput {
                id: TrackId::new(),
                name: name.into(),
                ..first.clone()
            })
            .to_vec();
        input.tracks[2].compare_with = CompareWith::Nothing;
        input.tracks[3].compare_with = CompareWith::Track {
            id: input.tracks[0].id,
        };
        let saved = input.clone().validated(ReleaseAppId::new()).unwrap();
        let with: Vec<_> = saved
            .tracks
            .iter()
            .map(|track| {
                saved
                    .compared_with(track.id)
                    .map(|other| other.name.as_str())
            })
            .collect();
        assert_eq!(with, [None, Some("Dev"), None, Some("Dev")]);

        input.tracks.remove(0);
        assert!(input.validated(ReleaseAppId::new()).is_err());
    }

    #[test]
    fn branches_and_folders_are_safe_in_a_shell() {
        for good in ["main", "release/2.0", "feat/a_b-c", "fix#12"] {
            assert_eq!(branch_name(good).unwrap(), good);
        }
        for bad in [
            "", "-f", "a b", "a;b", "$(id)", "a..b", "a/", "@{1}", "a\nb",
        ] {
            assert!(branch_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(code_folder(" /srv/my app/ ").unwrap(), "/srv/my app");
        for bad in ["shop", "", "~other/shop", "C:\\shop", "/a\nb"] {
            assert!(code_folder(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn values_are_filled_in_once() {
        let values = Values {
            image: "example.com/shop".into(),
            tag: "1.8.2".into(),
            branch: "main".into(),
            commit: "a41f9c2".into(),
        };
        assert_eq!(
            values.fill("docker build -t {image}:{tag} --label c={commit} {other} ${HOME} ."),
            "docker build -t example.com/shop:1.8.2 --label c=a41f9c2 {other} ${HOME} ."
        );
    }

    #[test]
    fn a_later_environment_can_use_another_image() {
        let copy = |name: &str| {
            deploy(Some(StepImage {
                name: name.into(),
                source: ImageSource::Copy,
            }))
        };
        let steps = vec![
            build(),
            deploy(None),
            copy("example.com/shop/prod"),
            deploy(None),
        ];
        let app = check(steps, TagRule::Next).unwrap();
        let track = &app.tracks[0];
        assert!(track.image_at(1).ends_with("/uat"));
        assert_eq!(track.image_at(2), "example.com/shop/prod");
        assert_eq!(track.image_at(3), "example.com/shop/prod");
        assert_eq!(track.source_at(1), None);
        assert_eq!(track.source_at(2), Some(&ImageSource::Copy));
        assert_eq!(track.source_at(3), None);
    }

    #[test]
    fn only_versions_that_reached_every_workload_can_come_back() {
        let release = Release {
            id: ReleaseId::new(),
            track_id: TrackId::new(),
            tag: "1.8.1".into(),
            commit: None,
            outcome: ReleaseOutcome::Released,
            changes: vec![Change {
                target: target("shop"),
                from: "shop:1.8.0".into(),
                to: "shop:1.8.1".into(),
            }],
            released_at: 0,
        };
        let back = release.return_to(&[target("shop")]).unwrap();
        assert_eq!(back[0].1, "shop:1.8.1");
        assert!(
            release
                .return_to(&[target("shop"), target("worker")])
                .is_none()
        );
    }

    #[test]
    fn a_registry_that_cannot_be_asked_is_not_an_empty_one() {
        use RegistryAnswer::*;
        for (text, answer) in [
            ("no such manifest: registry.example.com/shop:1.8.2", Missing),
            ("manifest unknown: manifest unknown", Missing),
            ("ERROR: registry.example.com/shop:1.8.2: not found", Missing),
            ("unauthorized: authentication required", Unknown),
            (
                "dial tcp: lookup registry.example.com: no such host",
                Unknown,
            ),
            ("sh: docker: not found", Unknown),
            ("x509: certificate signed by unknown authority", Unknown),
        ] {
            assert_eq!(registry_answer(text, false), answer, "{text}");
        }
        assert_eq!(registry_answer("{}", true), Present);
    }

    #[test]
    fn steps_read_back_as_written() {
        let step = deploy(Some(StepImage {
            name: "example.com/shop".into(),
            source: ImageSource::Build {
                command: "make".into(),
            },
        }));
        let json = serde_json::to_string(&step).unwrap();
        assert!(json.contains(r#""how":"build""#), "{json}");
        assert_eq!(serde_json::from_str::<Step>(&json).unwrap(), step);
    }
}
