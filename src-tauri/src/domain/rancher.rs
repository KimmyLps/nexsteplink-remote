//! Workloads that run in clusters managed by Rancher, read from what its Kubernetes API answers.

use super::{
    ids::{RancherId, VpnId},
    image::ImageRef,
    server::Environment,
    text_enum,
};
use crate::error::{AppError, AppResult};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap};
use ts_rs::TS;
use zeroize::Zeroizing;

const REVISION: &str = "deployment.kubernetes.io/revision";
const PROJECT: &str = "field.cattle.io/projectId";
const MAX_TOKEN: usize = 8192;

/// A saved Rancher. The token lives in the OS vault, or only in memory without one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rancher {
    pub id: RancherId,
    pub address: RancherAddress,
    #[serde(skip)]
    pub token_ref: Option<String>,
    pub token_expires_at: Option<String>,
    pub trust: Option<CertificateTrust>,
    /// The VPN inside the app that leads to it.
    #[serde(default)]
    pub vpn_id: Option<VpnId>,
}

/// What makes a certificate acceptable that this computer doesn't know the issuer of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateTrust {
    /// SHA-256 of the certificate the user compared.
    pub fingerprint: String,
    /// The issuer's own certificate, when it came along. Renewals signed by it need no question,
    /// so it isn't taken from a file.
    #[serde(skip)]
    pub issuer: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RancherView {
    pub id: RancherId,
    pub address: RancherAddress,
    /// There is no token to use.
    pub needs_token: bool,
    /// The token outlives the app.
    pub is_saved: bool,
    pub token_expires_at: Option<String>,
    pub vpn_id: Option<VpnId>,
}

/// What the user calls a namespace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamespaceMark {
    pub cluster: String,
    pub namespace: String,
    pub environment: Environment,
}

/// `https://` and a host, perhaps with a port. Nothing else, so the token can't go elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, TS)]
#[ts(export, type = "string")]
pub struct RancherAddress(String);

impl<'de> Deserialize<'de> for RancherAddress {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::parse(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

impl RancherAddress {
    /// Accepts what people copy from the browser, such as `https://rancher.example.com/dashboard`.
    pub fn parse(text: &str) -> AppResult<Self> {
        let bad = || AppError::validation("Enter an address such as rancher.example.com.");
        let text = text.trim();
        let rest = match text.split_once("://") {
            Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => rest,
            Some(_) => {
                return Err(AppError::validation(
                    "Use https, because your token is sent to this address.",
                ));
            }
            None => text,
        };
        let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let (name, port) = match host.rsplit_once(':') {
            Some((name, port)) if !port.contains(']') => (
                name,
                port.parse::<u16>()
                    .ok()
                    .filter(|port| *port > 0)
                    .map(Some)
                    .ok_or_else(bad)?,
            ),
            _ => (host, None),
        };
        let name = super::server::canonical_hostname(name).map_err(|_| bad())?;
        let is_plain = |c: char| c.is_ascii_alphanumeric() || ".-_:".contains(c);
        if !name.chars().all(is_plain) {
            return Err(bad());
        }
        let name = if name.contains(':') {
            format!("[{name}]")
        } else {
            name
        };
        Ok(Self(match port {
            Some(443) | None => name,
            Some(port) => format!("{name}:{port}"),
        }))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Checks a token without saying anything about it.
pub fn is_token(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_TOKEN && text.bytes().all(|b| b.is_ascii_graphic())
}

text_enum!(WorkloadKind {
    Deployment => "deployment",
    StatefulSet => "statefulSet",
    DaemonSet => "daemonSet",
});

impl WorkloadKind {
    pub const ALL: [Self; 3] = [Self::Deployment, Self::StatefulSet, Self::DaemonSet];

    /// Its name in API paths.
    pub fn resource(self) -> &'static str {
        match self {
            Self::Deployment => "deployments",
            Self::StatefulSet => "statefulsets",
            Self::DaemonSet => "daemonsets",
        }
    }
}

/// Where a workload is. Names are checked before they become part of an API path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkloadKey {
    pub rancher_id: RancherId,
    pub cluster: String,
    pub namespace: String,
    pub kind: WorkloadKind,
    pub name: String,
}

/// Kubernetes names, and Rancher's cluster ids.
pub fn is_resource_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 253
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}

impl WorkloadKey {
    pub fn validated(self) -> AppResult<Self> {
        let names = [&self.cluster, &self.namespace, &self.name];
        if names.into_iter().all(|name| is_resource_name(name)) {
            return Ok(self);
        }
        Err(AppError::validation("This isn't a valid workload."))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Cluster {
    pub id: String,
    pub name: String,
    /// Rancher can reach it now.
    pub is_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Project {
    pub id: String,
    pub name: String,
    /// Holds what the cluster itself needs.
    pub is_system: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Namespace {
    pub name: String,
    pub project_id: Option<String>,
    /// `None` until the user marks it. Treated as Production until then.
    pub environment: Option<Environment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkloadContainer {
    pub name: String,
    pub image: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum WorkloadHealth {
    Healthy,
    Updating,
    Failing,
    /// Asked to run no pods.
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Workload {
    pub key: WorkloadKey,
    pub containers: Vec<WorkloadContainer>,
    pub desired: u32,
    pub ready: u32,
    pub health: WorkloadHealth,
    /// What Kubernetes says about it when something is wrong.
    pub message: Option<String>,
    /// `Fleet`, `Helm` or `Argo CD`: its next deploy may undo a change made here.
    pub owner: Option<String>,
    pub changed_at: Option<String>,
    /// The account may change it.
    pub can_change: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Pod {
    pub name: String,
    pub is_ready: bool,
    /// Kubernetes' word, such as `Running` or `CrashLoopBackOff`.
    pub status: String,
    pub message: Option<String>,
    pub restarts: u32,
    /// Belongs to the newest version.
    pub is_new: bool,
    pub containers: Vec<WorkloadContainer>,
    /// How the container that is in the most trouble ended last.
    pub last_end: Option<PodEnd>,
}

/// How a container ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PodEnd {
    pub container: String,
    /// Kubernetes' word, such as `Error` or `OOMKilled`.
    pub reason: String,
    pub exit_code: i32,
}

/// An earlier state of a workload that can be put back.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Revision {
    #[ts(type = "number")]
    pub number: i64,
    pub containers: Vec<WorkloadContainer>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClusterEvent {
    pub is_warning: bool,
    pub reason: String,
    pub message: String,
    /// The pod or workload it is about.
    pub about: String,
    pub at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkloadDetail {
    pub workload: Workload,
    pub pods: Vec<Pod>,
    /// Newest first, without the version that runs now.
    pub revisions: Vec<Revision>,
    pub events: Vec<ClusterEvent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RolloutProblem {
    /// The image isn't in the registry, or the cluster may not read it.
    Image,
    /// The new version keeps stopping.
    Crash,
    /// Nothing moved for too long.
    Stuck,
    /// The workload is paused, or only replaces pods that are deleted by hand.
    Paused,
    /// Someone changed the workload again in the meantime.
    Replaced,
    /// Rancher could not be asked any more.
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RolloutState {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RolloutKind {
    Change,
    Back,
    Restart,
}

/// A change on its way to the pods.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Rollout {
    pub workload: WorkloadKey,
    /// Set when the workload has several.
    pub container: Option<String>,
    pub kind: RolloutKind,
    /// Whole images. The same for a restart.
    pub from: String,
    pub to: String,
    pub desired: u32,
    pub new_ready: u32,
    pub old_ready: u32,
    pub state: RolloutState,
    pub problem: Option<RolloutProblem>,
    /// What Kubernetes says about the problem.
    pub message: Option<String>,
    #[ts(type = "number")]
    pub started_at: i64,
}

/// How far a change has come.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Progress {
    pub desired: u32,
    pub new_ready: u32,
    pub old_ready: u32,
    pub is_complete: bool,
    /// Restarts of the new pods. A new version isn't settled while this goes up.
    pub restarts: u32,
    pub problem: Option<(RolloutProblem, String)>,
}

/* What the API sends. Only the parts that are used. */

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Meta {
    pub name: String,
    pub namespace: String,
    pub generation: i64,
    pub creation_timestamp: Option<String>,
    pub deletion_timestamp: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub labels: HashMap<String, String>,
    #[serde(deserialize_with = "or_default")]
    pub annotations: HashMap<String, String>,
    #[serde(deserialize_with = "or_default")]
    pub owner_references: Vec<Owner>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Owner {
    pub kind: String,
    pub name: String,
}

pub(super) fn or_default<'de, D: serde::Deserializer<'de>, T: Default + Deserialize<'de>>(
    source: D,
) -> Result<T, D::Error> {
    Ok(Option::deserialize(source)?.unwrap_or_default())
}

/// A list from the Kubernetes API (`items`) or from Rancher's own (`data`).
#[derive(Debug, Deserialize)]
pub struct Items<T> {
    #[serde(alias = "data", default = "Option::default")]
    items: Option<Vec<T>>,
    /// Where the next page starts.
    #[serde(default, rename = "continue")]
    next: Option<String>,
    #[serde(default)]
    metadata: ListMeta,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ListMeta {
    #[serde(rename = "continue")]
    next: Option<String>,
}

impl<T> Items<T> {
    pub fn split(self) -> (Vec<T>, Option<String>) {
        let next = self.next.or(self.metadata.next);
        (
            self.items.unwrap_or_default(),
            next.filter(|next| !next.is_empty()),
        )
    }
}

pub fn read<T: DeserializeOwned>(json: &[u8]) -> AppResult<T> {
    serde_json::from_slice(json).map_err(|error| {
        // The text of the error may quote the answer, so only its place is logged.
        tracing::warn!(
            line = error.line(),
            column = error.column(),
            "unexpected answer from Rancher"
        );
        AppError::new(
            crate::error::ErrorCode::RancherFailed,
            "Rancher sent an answer that Nex Remote doesn't understand.",
        )
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ClusterObject {
    id: String,
    name: String,
    state: String,
}

impl From<ClusterObject> for Cluster {
    fn from(object: ClusterObject) -> Self {
        Self {
            name: if object.name.is_empty() {
                object.id.clone()
            } else {
                object.name
            },
            id: object.id,
            is_ready: matches!(object.state.as_str(), "active" | "updating" | ""),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProjectObject {
    id: String,
    name: String,
    #[serde(deserialize_with = "or_default")]
    labels: HashMap<String, String>,
}

impl From<ProjectObject> for Project {
    fn from(object: ProjectObject) -> Self {
        let is_system = object
            .labels
            .get("authz.management.cattle.io/system-project")
            .is_some_and(|value| value == "true");
        Self {
            id: object.id,
            name: object.name,
            is_system,
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TokenObject {
    pub expires_at: String,
}

/// A ConfigMap or a Secret.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct StoredObject {
    #[serde(deserialize_with = "or_default")]
    data: BTreeMap<String, Zeroizing<String>>,
    #[serde(deserialize_with = "or_default")]
    binary_data: BTreeMap<String, Zeroizing<String>>,
}

impl StoredObject {
    /// Kubernetes sends what a Secret holds as Base64.
    pub fn values(self, is_secret: bool) -> BTreeMap<String, Zeroizing<String>> {
        let decode = |value: Zeroizing<String>| {
            let bytes = BASE64.decode(value.as_bytes()).ok().map(Zeroizing::new);
            let text = bytes.and_then(|bytes| {
                let text = std::str::from_utf8(&bytes).ok()?;
                Some(Zeroizing::new(text.to_owned()))
            });
            // What isn't text can still be compared as it is.
            text.unwrap_or(value)
        };
        let mut all = self.binary_data;
        all.extend(self.data.into_iter().map(|(key, value)| {
            let value = if is_secret { decode(value) } else { value };
            (key, value)
        }));
        all
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct NamespaceObject {
    metadata: Meta,
}

impl NamespaceObject {
    pub fn view(self, marks: &HashMap<String, Environment>) -> Namespace {
        Namespace {
            environment: marks.get(&self.metadata.name).copied(),
            project_id: self.metadata.annotations.get(PROJECT).cloned(),
            name: self.metadata.name,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ContainerSpec {
    name: String,
    image: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct PodSpec {
    #[serde(deserialize_with = "or_default")]
    containers: Vec<ContainerSpec>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Template {
    spec: PodSpec,
}

impl Template {
    fn containers(&self) -> Vec<WorkloadContainer> {
        self.spec
            .containers
            .iter()
            .map(|container| WorkloadContainer {
                name: container.name.clone(),
                image: container.image.clone(),
            })
            .collect()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Strategy {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Selector {
    #[serde(deserialize_with = "or_default")]
    match_labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct WorkloadSpec {
    replicas: Option<u32>,
    paused: bool,
    selector: Selector,
    template: Template,
    update_strategy: Strategy,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Condition {
    #[serde(rename = "type")]
    kind: String,
    status: String,
    reason: String,
    message: String,
    last_update_time: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct WorkloadStatus {
    observed_generation: i64,
    replicas: u32,
    ready_replicas: u32,
    updated_replicas: u32,
    available_replicas: u32,
    update_revision: String,
    current_number_scheduled: u32,
    desired_number_scheduled: u32,
    number_ready: u32,
    number_available: u32,
    updated_number_scheduled: u32,
    #[serde(deserialize_with = "or_default")]
    conditions: Vec<Condition>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct WorkloadObject {
    pub metadata: Meta,
    spec: WorkloadSpec,
    status: WorkloadStatus,
    /// Rancher leaves out what the account may not do.
    #[serde(deserialize_with = "or_default")]
    links: HashMap<String, String>,
}

impl WorkloadObject {
    pub fn containers(&self) -> Vec<WorkloadContainer> {
        self.spec.template.containers()
    }

    /// The position of a container, and its image. Without a name, the only one there is.
    pub fn container(&self, name: Option<&str>) -> Option<(usize, WorkloadContainer)> {
        let all = self.containers();
        match name {
            Some(name) => all
                .into_iter()
                .enumerate()
                .find(|(_, container)| container.name == name),
            None if all.len() == 1 => all.into_iter().enumerate().next(),
            None => None,
        }
    }

    /// Known only from Rancher's own lists.
    pub fn can_change(&self) -> bool {
        self.links
            .get("update")
            .is_some_and(|link| link != "blocked")
    }

    /// How many pods there should be.
    pub fn wanted(&self, kind: WorkloadKind) -> u32 {
        match kind {
            WorkloadKind::DaemonSet => self.status.desired_number_scheduled,
            _ => self.spec.replicas.unwrap_or(1),
        }
    }

    pub fn ready(&self, kind: WorkloadKind) -> u32 {
        match kind {
            WorkloadKind::DaemonSet => self.status.number_ready,
            _ => self.status.ready_replicas,
        }
    }

    fn owner(&self) -> Option<String> {
        let Meta {
            labels,
            annotations,
            ..
        } = &self.metadata;
        let has = |start: &str| {
            let starts = |name: &String| name.starts_with(start);
            annotations.keys().any(starts) || labels.keys().any(starts)
        };
        let owner = if has("objectset.rio.cattle.io/") || has("fleet.cattle.io/") {
            "Fleet"
        } else if has("argocd.argoproj.io/") {
            "Argo CD"
        } else if has("meta.helm.sh/")
            || labels
                .get("app.kubernetes.io/managed-by")
                .is_some_and(|by| by == "Helm")
        {
            "Helm"
        } else {
            return None;
        };
        Some(owner.to_owned())
    }

    fn condition(&self, kind: &str) -> Option<&Condition> {
        self.status
            .conditions
            .iter()
            .find(|condition| condition.kind == kind)
    }

    /// The controller has seen the last change and every pod runs it.
    fn is_complete(&self, kind: WorkloadKind) -> bool {
        let (status, desired) = (&self.status, self.wanted(kind));
        let is_seen = status.observed_generation >= self.metadata.generation;
        is_seen
            && match kind {
                WorkloadKind::Deployment => {
                    status.updated_replicas >= desired
                        && status.replicas <= status.updated_replicas
                        && status.available_replicas >= desired
                }
                WorkloadKind::StatefulSet => {
                    status.updated_replicas >= desired && status.ready_replicas >= desired
                }
                WorkloadKind::DaemonSet => {
                    status.updated_number_scheduled >= desired && status.number_available >= desired
                }
            }
    }

    pub fn view(&self, key: WorkloadKey) -> Workload {
        let kind = key.kind;
        let desired = self.wanted(kind);
        let ready = self.ready(kind);
        let stuck = self
            .condition("Progressing")
            .filter(|condition| condition.status == "False");
        let health = if desired == 0 {
            WorkloadHealth::Stopped
        } else if stuck.is_some() {
            WorkloadHealth::Failing
        } else if self.is_complete(kind) {
            WorkloadHealth::Healthy
        } else {
            WorkloadHealth::Updating
        };
        let changed = self
            .condition("Progressing")
            .and_then(|condition| condition.last_update_time.clone());
        Workload {
            containers: self.containers(),
            desired,
            ready,
            health,
            message: stuck.map(|condition| condition.message.clone()),
            owner: self.owner(),
            changed_at: changed.or_else(|| self.metadata.creation_timestamp.clone()),
            can_change: self.can_change(),
            key,
        }
    }

    /// The query that finds its pods and versions, perhaps with a few others.
    pub fn selector(&self) -> String {
        let labels = &self.spec.selector.match_labels;
        let all: Vec<_> = labels
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        encoded(&all.join(","))
    }

    /// Why a change would never reach the pods.
    pub fn holds_still(&self) -> bool {
        self.spec.paused || self.spec.update_strategy.kind == "OnDelete"
    }
}

/// A ReplicaSet of a Deployment, or a ControllerRevision of the other kinds.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct RevisionObject {
    metadata: Meta,
    revision: i64,
    /// Only in a ReplicaSet.
    spec: RevisionSpec,
    /// Only in a ControllerRevision.
    data: RevisionData,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct RevisionSpec {
    template: Template,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct RevisionData {
    spec: RevisionSpec,
}

impl RevisionObject {
    fn belongs_to(&self, name: &str) -> bool {
        self.metadata
            .owner_references
            .iter()
            .any(|owner| owner.name == name)
    }

    fn number(&self) -> i64 {
        let annotated = self.metadata.annotations.get(REVISION);
        annotated
            .and_then(|number| number.parse().ok())
            .unwrap_or(self.revision)
    }

    fn containers(&self) -> Vec<WorkloadContainer> {
        let own = self.spec.template.containers();
        if own.is_empty() {
            self.data.spec.template.containers()
        } else {
            own
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ContainerStatus {
    name: String,
    ready: bool,
    restart_count: u32,
    state: ContainerState,
    last_state: ContainerState,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct ContainerState {
    waiting: Option<Reason>,
    terminated: Option<Reason>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Reason {
    reason: String,
    message: String,
    exit_code: i32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PodStatus {
    phase: String,
    reason: String,
    #[serde(deserialize_with = "or_default")]
    container_statuses: Vec<ContainerStatus>,
    #[serde(deserialize_with = "or_default")]
    init_container_statuses: Vec<ContainerStatus>,
    #[serde(deserialize_with = "or_default")]
    conditions: Vec<Condition>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct PodObject {
    metadata: Meta,
    spec: PodSpec,
    status: PodStatus,
}

impl PodObject {
    fn belongs_to(&self, owners: &[&str]) -> bool {
        self.metadata
            .owner_references
            .iter()
            .any(|owner| owners.contains(&owner.name.as_str()))
    }

    /// The label that names the version a pod was made from.
    fn is_of(&self, revision: &str) -> bool {
        let labels = &self.metadata.labels;
        let of = labels
            .get("pod-template-hash")
            .or_else(|| labels.get("controller-revision-hash"));
        // ControllerRevisions are named `workload-hash`, and DaemonSets label pods with the hash.
        of.is_some_and(|hash| {
            revision == hash
                || revision
                    .strip_suffix(hash.as_str())
                    .is_some_and(|rest| rest.ends_with('-'))
        })
    }

    fn view(&self, current: Option<&str>) -> Pod {
        let status = &self.status;
        let all = status
            .init_container_statuses
            .iter()
            .chain(&status.container_statuses);
        let trouble = all.clone().find_map(|container| {
            let ended = |reason: &&Reason| reason.reason != "Completed";
            let state = &container.state;
            state
                .waiting
                .as_ref()
                .or(state.terminated.as_ref().filter(ended))
        });
        let unscheduled = status
            .conditions
            .iter()
            .find(|condition| condition.kind == "PodScheduled" && condition.status == "False");
        let (word, message) = if self.metadata.deletion_timestamp.is_some() {
            ("Terminating", "")
        } else if let Some(trouble) = trouble {
            (trouble.reason.as_str(), trouble.message.as_str())
        } else if let Some(condition) = unscheduled {
            (condition.reason.as_str(), condition.message.as_str())
        } else if !status.reason.is_empty() {
            (status.reason.as_str(), "")
        } else {
            (status.phase.as_str(), "")
        };
        let template = Template {
            spec: self.spec.clone(),
        };
        let last_end = all
            .clone()
            .filter_map(|container| {
                let state = &container.state;
                let end = state.terminated.as_ref();
                let end = end.or(container.last_state.terminated.as_ref())?;
                let is_fine = end.reason == "Completed" && container.restart_count == 0;
                (!is_fine).then(|| {
                    let end = PodEnd {
                        container: container.name.clone(),
                        reason: end.reason.clone(),
                        exit_code: end.exit_code,
                    };
                    (container.restart_count, end)
                })
            })
            .max_by_key(|(restarts, _)| *restarts)
            .map(|(_, end)| end);
        Pod {
            name: self.metadata.name.clone(),
            is_ready: word != "Terminating"
                && !status.container_statuses.is_empty()
                && status.container_statuses.iter().all(|one| one.ready),
            status: if word.is_empty() { "Unknown" } else { word }.to_owned(),
            message: Some(message.to_owned()).filter(|message| !message.is_empty()),
            restarts: all.map(|container| container.restart_count).sum(),
            is_new: current.is_some_and(|revision| self.is_of(revision)),
            containers: template.containers(),
            last_end,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EventObject {
    metadata: Meta,
    #[serde(rename = "type")]
    kind: String,
    reason: String,
    message: String,
    involved_object: Owner,
    last_timestamp: Option<String>,
    event_time: Option<String>,
}

/// A workload together with its pods and earlier versions.
pub struct Family {
    pub key: WorkloadKey,
    pub object: WorkloadObject,
    pub revisions: Vec<RevisionObject>,
    pub pods: Vec<PodObject>,
}

impl Family {
    fn revisions(&self) -> impl Iterator<Item = &RevisionObject> {
        self.revisions
            .iter()
            .filter(|revision| revision.belongs_to(&self.key.name))
    }

    /// The name of the newest version, once the controller has made it.
    fn current(&self) -> Option<&RevisionObject> {
        if self.object.status.observed_generation < self.object.metadata.generation {
            return None;
        }
        let containers = self.object.containers();
        let update = &self.object.status.update_revision;
        if !update.is_empty() {
            return self
                .revisions()
                .find(|revision| revision.metadata.name == *update);
        }
        self.revisions()
            .filter(|revision| revision.containers() == containers)
            .max_by_key(|revision| revision.number())
    }

    pub fn pods(&self) -> Vec<Pod> {
        let mut owners: Vec<&str> = vec![&self.key.name];
        if self.key.kind == WorkloadKind::Deployment {
            owners = self
                .revisions()
                .map(|revision| revision.metadata.name.as_str())
                .collect();
        }
        let current = self
            .current()
            .map(|revision| revision.metadata.name.as_str());
        let mut pods: Vec<_> = self
            .pods
            .iter()
            .filter(|pod| pod.belongs_to(&owners))
            .map(|pod| pod.view(current))
            .collect();
        pods.sort_by(|a, b| (a.is_new, &a.name).cmp(&(b.is_new, &b.name)));
        pods
    }

    pub fn detail(&self, events: Vec<EventObject>) -> WorkloadDetail {
        let pods = self.pods();
        let current = self.current().map(RevisionObject::number);
        let running = self.object.containers();
        let mut revisions: Vec<_> = self
            .revisions()
            .filter(|revision| Some(revision.number()) != current)
            .map(|revision| Revision {
                number: revision.number(),
                containers: revision.containers(),
                created_at: revision.metadata.creation_timestamp.clone(),
            })
            // A restart makes a version that differs in nothing the user could go back to.
            .filter(|revision| !revision.containers.is_empty() && revision.containers != running)
            .collect();
        revisions.sort_by_key(|revision| std::cmp::Reverse(revision.number));
        let mut seen = Vec::new();
        revisions.retain(|revision| {
            let is_first = !seen.contains(&revision.containers);
            seen.push(revision.containers.clone());
            is_first
        });
        let is_ours = |event: &EventObject| {
            let about = event.involved_object.name.as_str();
            about == self.key.name
                || pods.iter().any(|pod| pod.name == about)
                || self
                    .revisions()
                    .any(|revision| revision.metadata.name == about)
        };
        let mut events: Vec<_> = events
            .into_iter()
            .filter(is_ours)
            .map(|event| ClusterEvent {
                is_warning: event.kind == "Warning",
                reason: event.reason,
                message: event.message,
                about: event.involved_object.name,
                at: event
                    .last_timestamp
                    .or(event.event_time)
                    .or(event.metadata.creation_timestamp),
            })
            .collect();
        events.sort_by(|a, b| b.at.cmp(&a.at));
        events.truncate(30);
        let mut workload = self.object.view(self.key.clone());
        // One failing pod says more than the workload does until its deadline has passed.
        if let Some((_, message)) = trouble(pods.iter()) {
            workload.health = WorkloadHealth::Failing;
            workload.message = Some(message);
        }
        WorkloadDetail {
            workload,
            pods,
            revisions,
            events,
        }
    }

    pub fn progress(&self) -> Progress {
        let pods = self.pods();
        let ready = |is_new| {
            pods.iter()
                .filter(|pod| pod.is_new == is_new && pod.is_ready)
                .count() as u32
        };
        let new = || pods.iter().filter(|pod| pod.is_new);
        let object = &self.object;
        let late = object
            .condition("Progressing")
            .filter(|condition| condition.reason == "ProgressDeadlineExceeded")
            .filter(|_| object.status.observed_generation >= object.metadata.generation);
        let problem = if object.holds_still() {
            Some((RolloutProblem::Paused, String::new()))
        } else {
            trouble(new()).or_else(|| {
                late.map(|condition| (RolloutProblem::Stuck, condition.message.clone()))
            })
        };
        Progress {
            desired: object.wanted(self.key.kind),
            new_ready: ready(true),
            old_ready: ready(false),
            is_complete: self.current().is_some() && object.is_complete(self.key.kind),
            restarts: new().map(|pod| pod.restarts).sum(),
            problem,
        }
    }
}

/// What keeps pods from starting. A first failed pull may be a passing network problem.
fn trouble<'a>(pods: impl Iterator<Item = &'a Pod>) -> Option<(RolloutProblem, String)> {
    pods.filter(|pod| !pod.is_ready).find_map(|pod| {
        let problem = match pod.status.as_str() {
            "ImagePullBackOff" | "InvalidImageName" | "ErrImageNeverPull" => RolloutProblem::Image,
            "CrashLoopBackOff"
            | "CreateContainerConfigError"
            | "CreateContainerError"
            | "RunContainerError" => RolloutProblem::Crash,
            _ => return None,
        };
        let detail = pod.message.as_deref().unwrap_or_default();
        Some((problem, format!("{}: {detail}", pod.status)))
    })
}

/// Everything the account can see in one cluster.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClusterContents {
    pub projects: Vec<Project>,
    pub namespaces: Vec<Namespace>,
    pub workloads: Vec<Workload>,
}

/// The change to one container, refused by the server when it runs something else by then.
pub fn image_patch(index: usize, container: &str, from: &str, to: &str) -> serde_json::Value {
    let place = format!("/spec/template/spec/containers/{index}");
    serde_json::json!([
        { "op": "test", "path": format!("{place}/name"), "value": container },
        { "op": "test", "path": format!("{place}/image"), "value": from },
        { "op": "replace", "path": format!("{place}/image"), "value": to },
    ])
}

/// Makes text safe inside a query.
pub fn encoded(text: &str) -> String {
    let mut encoded = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(byte.into());
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// What `kubectl rollout restart` does.
pub fn restart_patch(now: &str) -> serde_json::Value {
    let annotations = BTreeMap::from([("kubectl.kubernetes.io/restartedAt", now)]);
    serde_json::json!({
        "spec": { "template": { "metadata": { "annotations": annotations } } }
    })
}

/// Seconds since 1970 as `2026-12-29T17:22:00Z`.
pub fn timestamp(seconds: i64) -> String {
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let (year, month, day) = civil_date(days);
    let (hour, minute, second) = (rest / 3600, rest / 60 % 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// The year, month and day of a number of days since 1970.
fn civil_date(days: i64) -> (i64, i64, i64) {
    // Counts in 400-year cycles that begin on 1 March, so a leap day ends a year.
    let days = days + 719_468;
    let cycle = days.div_euclid(146_097);
    let of_cycle = days.rem_euclid(146_097);
    let year = (of_cycle - of_cycle / 1460 + of_cycle / 36_524 - of_cycle / 146_096) / 365;
    let of_year = of_cycle - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (cycle * 400 + year + i64::from(month <= 2), month, day)
}

/// The version part of an image, for messages.
pub fn version(image: &str) -> &str {
    ImageRef::parse(image).version()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn family(
        object: serde_json::Value,
        revisions: serde_json::Value,
        pods: serde_json::Value,
    ) -> Family {
        let key = WorkloadKey {
            rancher_id: RancherId::new(),
            cluster: "local".into(),
            namespace: "shop".into(),
            kind: WorkloadKind::Deployment,
            name: "app".into(),
        };
        Family {
            key,
            object: serde_json::from_value(object).unwrap(),
            revisions: serde_json::from_value(revisions).unwrap(),
            pods: serde_json::from_value(pods).unwrap(),
        }
    }

    fn deployment(image: &str, status: serde_json::Value) -> serde_json::Value {
        json!({
            "metadata": { "name": "app", "generation": 3, "labels": null },
            "spec": { "replicas": 2, "template": { "spec": { "containers": [{ "name": "app", "image": image }] } } },
            "status": status,
        })
    }

    fn replica_set(hash: &str, number: &str, image: &str) -> serde_json::Value {
        json!({
            "metadata": {
                "name": format!("app-{hash}"),
                "annotations": { "deployment.kubernetes.io/revision": number },
                "ownerReferences": [{ "kind": "Deployment", "name": "app" }],
            },
            "spec": { "template": { "spec": { "containers": [{ "name": "app", "image": image }] } } },
        })
    }

    fn pod(hash: &str, name: &str, status: serde_json::Value) -> serde_json::Value {
        json!({
            "metadata": {
                "name": name,
                "labels": { "pod-template-hash": hash },
                "ownerReferences": [{ "kind": "ReplicaSet", "name": format!("app-{hash}") }],
            },
            "status": { "phase": "Running", "containerStatuses": [status] },
        })
    }

    #[test]
    fn a_file_brings_no_issuer_along() {
        let file = r#"{"fingerprint":"A1:B2","issuer":[48]}"#;
        let trust: CertificateTrust = serde_json::from_str(file).unwrap();
        assert_eq!(trust.fingerprint, "A1:B2");
        assert_eq!(trust.issuer, None);
    }

    #[test]
    fn addresses_keep_only_the_host() {
        for (text, address) in [
            (
                "https://rancher.example.com/dashboard/home",
                "rancher.example.com",
            ),
            (" Rancher.example.com:443 ", "rancher.example.com"),
            (
                "https://rancher.example.com:8443?x=1",
                "rancher.example.com:8443",
            ),
        ] {
            assert_eq!(RancherAddress::parse(text).unwrap().as_str(), address);
        }
        for text in [
            "http://rancher.example.com",
            "",
            "https://",
            "a@b.example.com",
            "x:0",
            "a b",
        ] {
            assert!(RancherAddress::parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_failing_version_is_told_from_the_one_that_still_runs() {
        let status = json!({ "observedGeneration": 3, "replicas": 3, "updatedReplicas": 1, "availableReplicas": 2, "readyReplicas": 2 });
        let up = json!({ "ready": true, "restartCount": 1, "state": {} });
        let down = json!({ "ready": false, "restartCount": 0, "state": { "waiting": { "reason": "ImagePullBackOff", "message": "not found" } } });
        let family = family(
            deployment("shop:2", status),
            json!([
                replica_set("aaa", "1", "shop:1"),
                replica_set("bbb", "2", "shop:2")
            ]),
            json!([
                pod("aaa", "one", up.clone()),
                pod("aaa", "two", up.clone()),
                pod("bbb", "three", down),
                // The selector may find pods of someone else.
                pod("zzz", "other", up),
            ]),
        );
        let progress = family.progress();
        assert_eq!(
            (progress.desired, progress.new_ready, progress.old_ready),
            (2, 0, 2)
        );
        assert!(!progress.is_complete);
        let (problem, message) = progress.problem.unwrap();
        assert_eq!(problem, RolloutProblem::Image);
        assert!(message.contains("not found"));
        let detail = family.detail(Vec::new());
        assert_eq!(detail.workload.health, WorkloadHealth::Failing);
        assert_eq!(detail.pods.len(), 3);
        assert_eq!(detail.revisions[0].containers[0].image, "shop:1");
    }

    #[test]
    fn a_change_is_complete_only_once_the_controller_has_seen_it() {
        let all = |seen: u32| json!({ "observedGeneration": seen, "replicas": 2, "updatedReplicas": 2, "availableReplicas": 2, "readyReplicas": 2 });
        let versions = json!([replica_set("bbb", "2", "shop:2")]);
        for (seen, is_complete) in [(2, false), (3, true)] {
            let family = family(deployment("shop:2", all(seen)), versions.clone(), json!([]));
            assert_eq!(family.progress().is_complete, is_complete);
        }
    }

    #[test]
    fn earlier_versions_are_listed_once_and_without_restarts() {
        let status = json!({ "observedGeneration": 3 });
        let versions = json!([
            replica_set("a", "1", "shop:1"),
            replica_set("b", "2", "shop:2"),
            replica_set("c", "3", "shop:1"),
            replica_set("d", "4", "shop:3"),
            replica_set("e", "5", "shop:3"),
        ]);
        let detail = family(deployment("shop:3", status), versions, json!([])).detail(Vec::new());
        let found: Vec<_> = detail
            .revisions
            .iter()
            .map(|one| (one.number, one.containers[0].image.as_str()))
            .collect();
        assert_eq!(found, [(3, "shop:1"), (2, "shop:2")]);
    }

    #[test]
    fn lists_come_from_both_apis_in_pages() {
        let page: Items<ProjectObject> =
            read(br#"{"data":[{"id":"p"}],"continue":"next"}"#).unwrap();
        let (projects, next) = page.split();
        assert_eq!((projects.len(), next.as_deref()), (1, Some("next")));
        let page: Items<ProjectObject> =
            read(br#"{"items":null,"metadata":{"continue":""}}"#).unwrap();
        assert_eq!(page.split().1, None);
        assert!(read::<Items<ProjectObject>>(b"<html>").is_err());
    }

    #[test]
    fn times_are_written_as_kubernetes_does() {
        assert_eq!(timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(timestamp(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(timestamp(1_798_737_720), "2026-12-31T17:22:00Z");
    }

    #[test]
    fn queries_are_encoded() {
        assert_eq!(
            encoded("app=shop,tier in (a)"),
            "app%3Dshop%2Ctier%20in%20%28a%29"
        );
    }
}
