//! A release setup as a file for the team. It names servers, clusters and workloads instead of
//! pointing at saved ones, and holds no address of a Rancher, no token and no password.

use super::{
    ids::{RancherId, ReleaseAppId, ServerId, TrackId},
    login::RunAs,
    rancher::{WorkloadKey, WorkloadKind},
    release::*,
};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const FORMAT: &str = "nex-remote-release";
const VERSION: u32 = 1;
pub const MAX_FILE: u64 = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SharedTarget {
    pub cluster: String,
    pub namespace: String,
    pub workload_kind: WorkloadKind,
    pub name: String,
    pub container: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum SharedStep {
    Pull,
    Build {
        name: Option<String>,
        command: String,
        /// Missing for the build machine.
        server: Option<String>,
    },
    Push,
    Command {
        name: Option<String>,
        command: String,
        server: Option<String>,
    },
    Ask {
        message: String,
    },
    Deploy {
        targets: Vec<SharedTarget>,
        auto: bool,
        image: Option<StepImage>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional = nullable)]
        watch: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SharedTrack {
    pub name: String,
    pub folder: String,
    pub branch: String,
    pub image: String,
    pub tag_rule: TagRule,
    /// The name of another environment, an empty text for none, or missing for the one before.
    pub compare_with: Option<String>,
    pub steps: Vec<SharedStep>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SharedApp {
    pub format: String,
    pub version: u32,
    /// Tells a newer copy of the same setup from another one.
    pub share_id: String,
    pub name: String,
    pub server: Option<String>,
    /// Never with a password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional = nullable)]
    pub run_as: Option<RunAs>,
    pub environments: Vec<SharedTrack>,
}

fn unusable() -> AppError {
    AppError::new(
        crate::error::ErrorCode::ImportUnreadable,
        "This isn't a release setup that Nex Remote can use.",
    )
}

impl SharedApp {
    pub fn new(
        app: &ReleaseApp,
        share_id: String,
        server: impl Fn(ServerId) -> Option<String>,
        cluster: impl Fn(&WorkloadKey) -> String,
    ) -> Self {
        let step = |step: &Step| match step {
            Step::Pull => SharedStep::Pull,
            Step::Push => SharedStep::Push,
            Step::Build {
                name,
                command,
                server_id,
            } => SharedStep::Build {
                name: name.clone(),
                command: command.clone(),
                server: server_id.and_then(&server),
            },
            Step::Command {
                name,
                command,
                server_id,
            } => SharedStep::Command {
                name: name.clone(),
                command: command.clone(),
                server: server_id.and_then(&server),
            },
            Step::Ask { message } => SharedStep::Ask {
                message: message.clone(),
            },
            Step::Deploy {
                targets,
                auto,
                image,
                watch,
            } => SharedStep::Deploy {
                targets: targets
                    .iter()
                    .map(|target| SharedTarget {
                        cluster: cluster(&target.workload),
                        namespace: target.workload.namespace.clone(),
                        workload_kind: target.workload.kind,
                        name: target.workload.name.clone(),
                        container: target.container.clone(),
                    })
                    .collect(),
                auto: *auto,
                image: image.clone(),
                watch: *watch,
            },
        };
        let name_of = |id: TrackId| {
            let found = app.tracks.iter().find(|track| track.id == id);
            found.map(|track| track.name.clone())
        };
        Self {
            format: FORMAT.to_owned(),
            version: VERSION,
            share_id,
            name: app.name.clone(),
            server: app.server_id.and_then(&server),
            run_as: app.run_as.clone(),
            environments: app
                .tracks
                .iter()
                .map(|track| SharedTrack {
                    name: track.name.clone(),
                    folder: track.folder.clone(),
                    branch: track.branch.clone(),
                    image: track.image.clone(),
                    tag_rule: track.tag_rule,
                    compare_with: match track.compare_with {
                        CompareWith::Before => None,
                        CompareWith::Nothing => Some(String::new()),
                        CompareWith::Track { id } => name_of(id),
                    },
                    steps: track.steps.iter().map(step).collect(),
                })
                .collect(),
        }
    }

    pub fn to_text(&self) -> AppResult<String> {
        let mut text = serde_json::to_string_pretty(self).map_err(|_| AppError::internal())?;
        text.push('\n');
        Ok(text)
    }

    /// Everything in the file has to pass the checks a setup typed by the user passes, so
    /// what is shown for review is what would run.
    pub fn read(text: &str) -> AppResult<Self> {
        let app: Self =
            serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| unusable())?;
        if app.format != FORMAT || uuid::Uuid::parse_str(&app.share_id).is_err() {
            return Err(unusable());
        }
        if app.version > VERSION {
            return Err(AppError::new(
                crate::error::ErrorCode::ImportUnreadable,
                "This file comes from a newer version of Nex Remote.",
            ));
        }
        let checked = app.stand_in().validated(ReleaseAppId::new())?;
        let mut app = app;
        app.name = checked.name;
        app.run_as = checked.run_as;
        for (shared, checked) in app.environments.iter_mut().zip(checked.tracks) {
            shared.name = checked.name;
            shared.folder = checked.folder;
            shared.branch = checked.branch;
            shared.image = checked.image;
        }
        Ok(app)
    }

    /// The same setup with made-up places, to check it by the usual rules.
    fn stand_in(&self) -> ReleaseAppInput {
        let (server, rancher_id) = (Some(ServerId::new()), RancherId::new());
        let ids: Vec<_> = self.environments.iter().map(|_| TrackId::new()).collect();
        let named = |name: &str| {
            let found = self.environments.iter().position(|one| one.name == name);
            found.map_or_else(TrackId::new, |index| ids[index])
        };
        let step = |step: &SharedStep| match step.clone() {
            SharedStep::Pull => Step::Pull,
            SharedStep::Push => Step::Push,
            SharedStep::Build { name, command, .. } => Step::Build {
                name,
                command,
                server_id: None,
            },
            SharedStep::Command { name, command, .. } => Step::Command {
                name,
                command,
                server_id: None,
            },
            SharedStep::Ask { message } => Step::Ask { message },
            SharedStep::Deploy {
                targets,
                auto,
                image,
                watch,
            } => Step::Deploy {
                targets: targets
                    .into_iter()
                    .enumerate()
                    .map(|(index, target)| DeployTarget {
                        workload: WorkloadKey {
                            rancher_id,
                            // Clusters are named here, and an id takes fewer characters.
                            cluster: format!("c{index}"),
                            namespace: target.namespace,
                            kind: target.workload_kind,
                            name: target.name,
                        },
                        container: target.container,
                    })
                    .collect(),
                auto,
                image,
                watch,
            },
        };
        ReleaseAppInput {
            name: self.name.clone(),
            server_id: server,
            run_as: self.run_as.clone(),
            tracks: self
                .environments
                .iter()
                .zip(&ids)
                .map(|(track, id)| TrackInput {
                    id: *id,
                    name: track.name.clone(),
                    folder: track.folder.clone(),
                    branch: track.branch.clone(),
                    image: track.image.clone(),
                    tag_rule: track.tag_rule,
                    compare_with: match track.compare_with.as_deref() {
                        None => CompareWith::Before,
                        Some("") => CompareWith::Nothing,
                        Some(name) => CompareWith::Track { id: named(name) },
                    },
                    steps: track.steps.iter().map(step).collect(),
                })
                .collect(),
            share_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_setup_reads_back_without_ids_or_secrets() {
        let track = |name: &str, compare_with| TrackInput {
            id: TrackId::new(),
            name: name.into(),
            folder: "~/uat/booking".into(),
            branch: "uat".into(),
            image: "registry.example.com:5555/group/project/booking/uat".into(),
            tag_rule: TagRule::Next,
            compare_with,
            steps: vec![
                Step::Pull,
                Step::Build {
                    name: None,
                    command: "docker build -t {image}:{tag} .".into(),
                    server_id: None,
                },
                Step::Push,
                Step::Deploy {
                    targets: vec![crate::domain::release::tests::target("booking")],
                    auto: true,
                    image: None,
                    watch: Some(10),
                },
            ],
        };
        let uat = track("UAT", CompareWith::Before);
        let production = track("Production", CompareWith::Track { id: uat.id });
        let input = ReleaseAppInput {
            name: "booking".into(),
            server_id: Some(ServerId::new()),
            run_as: Some(RunAs {
                with: crate::domain::login::SwitchWith::SudoSu,
                user: "root".into(),
            }),
            tracks: vec![uat, production],
            share_id: None,
        };
        let app = input.validated(ReleaseAppId::new()).unwrap();
        let share_id = uuid::Uuid::new_v4().to_string();
        let shared = SharedApp::new(
            &app,
            share_id,
            |_| Some("build-runner".into()),
            |_| "shop-prod".into(),
        );
        let text = shared.to_text().unwrap();
        assert!(!text.contains("rancherId") && !text.contains("serverId"));
        let back = SharedApp::read(&text).unwrap();
        assert_eq!(back, shared);
        assert_eq!(back.environments[1].compare_with.as_deref(), Some("UAT"));

        let evil = text.replacen("\"uat\"", "\"uat;id\"", 1);
        assert!(SharedApp::read(&evil).is_err());
        assert!(SharedApp::read(&text.replace(FORMAT, "other")).is_err());
        assert!(SharedApp::read(&text.replace("\"version\": 1", "\"version\": 2")).is_err());
        assert!(SharedApp::read("{}").is_err());
    }
}
