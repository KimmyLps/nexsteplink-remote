//! Reads workloads through Rancher and changes the version they run.

use super::{
    connections::lock,
    credentials::CredentialService,
    vpns::{Asking, VpnService},
};
use crate::{
    application::{
        lifecycle::Lifecycle,
        ports::{
            ApiAnswer, ApiCall, PodShellAnswer, RancherAccess, RancherApi, RancherRepository,
            Shell, TerminalSize, VpnLink,
        },
    },
    domain::{
        ids::{RancherId, VpnId},
        image::{ImageRef, image_tag},
        now_ms,
        rancher::*,
        secret::Secret,
        server::Environment,
    },
    error::{AppError, AppResult, ErrorCode, ErrorDetails},
    events::{EventBody, EventBus},
};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::watch, time::Instant};
use tokio_util::sync::CancellationToken;
use ts_rs::TS;
use zeroize::Zeroizing;

const MAX_LOG_LINES: u32 = 2000;
/// Rancher may be restarting, or the computer may have changed networks.
pub(super) const MAX_FAILED_READS: u32 = 15;
const MAX_PAGES: usize = 50;

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RancherConnect {
    /// Set to give an existing one another address or token.
    pub id: Option<RancherId>,
    pub address: String,
    pub token: Secret,
    /// The fingerprint that the user compared and accepted.
    pub trust: Option<String>,
    /// The VPN inside the app that leads to it.
    pub vpn_id: Option<VpnId>,
}

#[derive(Debug, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum WorkloadAction {
    /// Another tag of the same image.
    Version {
        tag: String,
    },
    /// An image that ran before.
    Back {
        image: String,
    },
    Restart,
}

#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WorkloadChange {
    pub workload: WorkloadKey,
    /// Missing when the workload has only one.
    pub container: Option<String>,
    pub action: WorkloadAction,
    /// The image the user saw. The change is refused when something else runs by now.
    pub from: String,
    /// The user has said yes to changing Production.
    pub confirmed: bool,
}

/// One container, to open a shell in.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PodTarget {
    pub workload: WorkloadKey,
    pub pod: String,
    pub container: String,
}

/// The best shell the image has. Nothing here comes from the user.
const POD_SHELL: &str = "TERM=xterm-256color; export TERM; \
    if command -v bash >/dev/null 2>&1; then exec bash; else exec sh; fi";

struct Watched {
    view: watch::Sender<Rollout>,
    cancel: CancellationToken,
}

#[derive(Clone, Copy)]
pub struct Pace {
    pub poll: Duration,
    /// How long new pods must run before a change counts as done.
    pub settle: Duration,
}

pub struct RancherService {
    api: Arc<dyn RancherApi>,
    repository: Arc<dyn RancherRepository>,
    credentials: Arc<CredentialService>,
    vpns: Arc<VpnService>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    pace: Pace,
    /// Read from the vault once, or typed and not saved.
    tokens: Mutex<HashMap<RancherId, Secret>>,
    clusters: Mutex<HashMap<(RancherId, String), String>>,
    rollouts: Mutex<HashMap<WorkloadKey, Watched>>,
}

fn changed(now: &str) -> AppError {
    AppError::new(
        ErrorCode::RancherChanged,
        format!(
            "Someone changed this workload in the meantime. It runs {now} now.",
            now = version(now)
        ),
    )
}

/// What Rancher or Kubernetes says about a request it refused.
fn refusal(answer: &ApiAnswer) -> AppError {
    let said = serde_json::from_slice::<serde_json::Value>(&answer.body)
        .ok()
        .and_then(|body| Some(body.get("message")?.as_str()?.to_owned()))
        .map(|text| text.chars().filter(|c| !c.is_control()).take(300).collect())
        .filter(|text: &String| !text.is_empty());
    let with = |code, text: &str| {
        let detail = said.as_ref().map(|said| format!(" {said}"));
        AppError::new(code, format!("{text}{}", detail.unwrap_or_default()))
    };
    match answer.status {
        401 => AppError::new(
            ErrorCode::RancherTokenRejected,
            "Rancher doesn't accept this token. It may have expired or been deleted.",
        ),
        403 => with(
            ErrorCode::RancherForbidden,
            "Your Rancher account isn't allowed to do this.",
        ),
        404 => AppError::not_found("workload"),
        409 | 422 => with(ErrorCode::RancherChanged, "Rancher refused the change."),
        // Not JSON from Rancher at all, such as a page that asks to sign in.
        300..=399 => AppError::new(
            ErrorCode::RancherFailed,
            "This address leads somewhere else. Enter the address that Rancher itself uses.",
        ),
        502..=504 => with(
            ErrorCode::RancherUnreachable,
            "Rancher can't reach this cluster right now.",
        ),
        status => with(
            ErrorCode::RancherFailed,
            &format!("Rancher answered with error {status}."),
        ),
    }
}

/// Why there is no shell. Kubernetes uses the same status for all of these, so its words decide.
fn shell_refusal(answer: &ApiAnswer) -> AppError {
    let error = refusal(answer);
    let said = String::from_utf8_lossy(&answer.body).to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
    if answer.status == 404 {
        return AppError::new(ErrorCode::PodGone, "This pod no longer exists.");
    }
    if matches!(answer.status, 401 | 403) {
        return error;
    }
    if has(&[
        "no such file or directory",
        "executable file not found",
        "exit code 126",
        "exit code 127",
    ]) {
        return AppError::new(ErrorCode::PodShellMissing, "This container has no shell.");
    }
    if has(&[
        "container not found",
        "is not running",
        "not created or running",
        "not running state",
        "does not have a host assigned",
        "completed pod",
    ]) {
        return AppError::new(ErrorCode::PodNotRunning, "This pod isn't running.");
    }
    error
}

fn kubernetes(key: &WorkloadKey) -> String {
    format!("/k8s/clusters/{}", key.cluster)
}

fn workload_path(key: &WorkloadKey) -> String {
    format!(
        "{}/apis/apps/v1/namespaces/{}/{}/{}",
        kubernetes(key),
        key.namespace,
        key.kind.resource(),
        key.name
    )
}

impl RancherService {
    pub fn new(
        api: Arc<dyn RancherApi>,
        repository: Arc<dyn RancherRepository>,
        credentials: Arc<CredentialService>,
        vpns: Arc<VpnService>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
        pace: Pace,
    ) -> Arc<Self> {
        Arc::new(Self {
            api,
            repository,
            credentials,
            vpns,
            events,
            lifecycle,
            pace,
            tokens: Mutex::default(),
            clusters: Mutex::default(),
            rollouts: Mutex::default(),
        })
    }

    fn view(&self, rancher: Rancher) -> RancherView {
        RancherView {
            needs_token: rancher.token_ref.is_none()
                && !lock(&self.tokens).contains_key(&rancher.id),
            is_saved: rancher.token_ref.is_some(),
            id: rancher.id,
            address: rancher.address,
            token_expires_at: rancher.token_expires_at,
            vpn_id: rancher.vpn_id,
        }
    }

    pub async fn list(&self) -> AppResult<Vec<RancherView>> {
        let all = self.repository.list().await?;
        Ok(all.into_iter().map(|one| self.view(one)).collect())
    }

    /// Checks the address, the certificate and the token before anything is saved.
    pub async fn connect(&self, request: RancherConnect) -> AppResult<RancherView> {
        let address = RancherAddress::parse(&request.address)?;
        let token = Secret::new(request.token.expose().trim().to_owned());
        if !is_token(token.expose()) {
            return Err(AppError::validation("Paste the whole token."));
        }
        let saved = self.repository.list().await?;
        let old = saved
            .into_iter()
            .find(|one| request.id.map_or(one.address == address, |id| one.id == id));
        let mut access = RancherAccess {
            // What was accepted for one address says nothing about another.
            trust: old
                .as_ref()
                .filter(|old| old.address == address)
                .and_then(|old| old.trust.clone()),
            address,
            token,
            vpn: self.link(request.vpn_id, Asking::User).await?,
        };
        let mut checked = self.check(&access).await;
        if let (Err(error), Some(accepted)) = (&checked, &request.trust)
            && let Some(ErrorDetails::Certificate { fingerprint, .. }) = error.details.as_deref()
            && fingerprint == accepted
            && let Some(trust) = self.api.trust_for(&access, accepted).await
        {
            access.trust = Some(trust);
            checked = self.check(&access).await;
        }
        let token_expires_at = checked?;
        let id = old.as_ref().map_or_else(RancherId::new, |old| old.id);
        let token_ref = match self
            .credentials
            .keep(&format!("rancher/{id}"), &access.token)
            .await
        {
            Ok(reference) => Some(reference),
            Err(error) => {
                // It works until the app closes, and the user is told so.
                tracing::warn!(code = ?error.code, "Rancher token could not be saved");
                None
            }
        };
        let rancher = Rancher {
            id,
            address: access.address,
            token_ref: token_ref.clone(),
            token_expires_at,
            trust: access.trust,
            vpn_id: request.vpn_id,
        };
        if let Err(error) = self.repository.save(&rancher).await {
            if let Some(reference) = &token_ref {
                self.credentials.discard(reference).await;
            }
            return Err(error);
        }
        if let Some(reference) = old.and_then(|old| old.token_ref) {
            self.credentials.discard(&reference).await;
        }
        lock(&self.tokens).insert(id, access.token);
        Ok(self.view(rancher))
    }

    async fn link(
        &self,
        vpn: Option<VpnId>,
        asking: Asking,
    ) -> AppResult<Option<(VpnId, Arc<dyn VpnLink>)>> {
        match vpn {
            Some(id) => Ok(Some((id, self.vpns.ensure(id, asking).await?))),
            None => Ok(None),
        }
    }

    /// Changes only the way to it, without asking for the token again.
    pub async fn go_through(&self, id: RancherId, vpn: Option<VpnId>) -> AppResult<RancherView> {
        let mut rancher = self.repository.get(id).await?;
        rancher.vpn_id = vpn;
        self.repository.save(&rancher).await?;
        Ok(self.view(rancher))
    }

    /// Returns when the token expires, if Rancher says.
    async fn check(&self, access: &RancherAccess) -> AppResult<Option<String>> {
        let answer = self
            .api
            .call(access, "/v3/clusters?limit=1", ApiCall::Get)
            .await?;
        if answer.status != 200 {
            return Err(refusal(&answer));
        }
        read::<Items<ClusterObject>>(&answer.body).map_err(|_| {
            AppError::new(
                ErrorCode::RancherFailed,
                "There is no Rancher at this address.",
            )
        })?;
        let name = access.token.expose().split(':').next().unwrap_or_default();
        if !is_resource_name(name) {
            return Ok(None);
        }
        let path = format!("/v3/tokens/{name}");
        let answer = self.api.call(access, &path, ApiCall::Get).await;
        Ok(answer
            .ok()
            .filter(|answer| answer.status == 200)
            .and_then(|answer| read::<TokenObject>(&answer.body).ok())
            .map(|token| token.expires_at)
            .filter(|at| !at.is_empty()))
    }

    pub async fn delete(&self, id: RancherId) -> AppResult<()> {
        let rancher = self.repository.get(id).await?;
        self.repository.delete(id).await?;
        lock(&self.tokens).remove(&id);
        lock(&self.rollouts).retain(|key, watched| {
            let stays = key.rancher_id != id;
            if !stays {
                watched.cancel.cancel();
            }
            stays
        });
        if let Some(reference) = rancher.token_ref {
            self.credentials.discard(&reference).await;
        }
        Ok(())
    }

    async fn access(&self, id: RancherId) -> AppResult<RancherAccess> {
        let rancher = self.repository.get(id).await?;
        let known = lock(&self.tokens).get(&id).cloned();
        let token = match known {
            Some(token) => token,
            None => {
                let saved = self.credentials.read(rancher.token_ref.as_deref()).await?;
                let token = saved.ok_or_else(|| {
                    AppError::new(
                        ErrorCode::RancherTokenRequired,
                        "Paste a new token for this Rancher.",
                    )
                })?;
                lock(&self.tokens).insert(id, token.clone());
                token
            }
        };
        Ok(RancherAccess {
            address: rancher.address,
            token,
            trust: rancher.trust,
            vpn: self.link(rancher.vpn_id, Asking::Page).await?,
        })
    }

    async fn ask(&self, access: &RancherAccess, path: &str) -> AppResult<Vec<u8>> {
        let answer = self.api.call(access, path, ApiCall::Get).await?;
        match answer.status {
            200 => Ok(answer.body),
            _ => Err(refusal(&answer)),
        }
    }

    async fn all<T: DeserializeOwned>(
        &self,
        access: &RancherAccess,
        path: &str,
    ) -> AppResult<Vec<T>> {
        let mut all = Vec::new();
        let mut next: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let mark = if path.contains('?') { '&' } else { '?' };
            let path = match &next {
                Some(next) => format!("{path}{mark}continue={}", encoded(next)),
                None => path.to_owned(),
            };
            let (items, more) = read::<Items<T>>(&self.ask(access, &path).await?)?.split();
            all.extend(items);
            next = more;
            if next.is_none() {
                break;
            }
        }
        Ok(all)
    }

    pub async fn clusters(&self, id: RancherId) -> AppResult<Vec<Cluster>> {
        let access = self.access(id).await?;
        let clusters: Vec<ClusterObject> = self.all(&access, "/v3/clusters").await?;
        let mut clusters: Vec<Cluster> = clusters.into_iter().map(Cluster::from).collect();
        clusters.retain(|cluster| is_resource_name(&cluster.id));
        clusters.sort_by_key(|cluster| cluster.name.to_lowercase());
        let mut names = lock(&self.clusters);
        for cluster in &clusters {
            names.insert((id, cluster.id.clone()), cluster.name.clone());
        }
        Ok(clusters)
    }

    /// The name people use, once the clusters have been listed.
    pub fn cluster_name(&self, id: RancherId, cluster: &str) -> String {
        let names = lock(&self.clusters);
        names
            .get(&(id, cluster.to_owned()))
            .map_or_else(|| cluster.to_owned(), Clone::clone)
    }

    /// Asks Rancher's own lists, because Kubernetes refuses to list a whole cluster to someone
    /// who may only see a project.
    pub async fn load(&self, id: RancherId, cluster: &str) -> AppResult<ClusterContents> {
        if !is_resource_name(cluster) {
            return Err(AppError::validation("This isn't a valid cluster."));
        }
        let access = &self.access(id).await?;
        let list = format!("/k8s/clusters/{cluster}/v1");
        let workloads = |kind: WorkloadKind| {
            let path = format!(
                "{list}/apps.{}?exclude=metadata.managedFields",
                kind.resource()
            );
            async move { self.all::<WorkloadObject>(access, &path).await }
        };
        let namespace_path = format!("{list}/namespaces?exclude=metadata.managedFields");
        let project_path = format!("/v3/projects?clusterId={cluster}");
        let (projects, namespaces, deployments, stateful, daemons, marks) = tokio::try_join!(
            self.all::<ProjectObject>(access, &project_path),
            self.all::<NamespaceObject>(access, &namespace_path),
            workloads(WorkloadKind::Deployment),
            workloads(WorkloadKind::StatefulSet),
            workloads(WorkloadKind::DaemonSet),
            self.repository.marks(id),
        )?;
        let marks: HashMap<_, _> = marks
            .into_iter()
            .filter(|mark| mark.cluster == cluster)
            .map(|mark| (mark.namespace, mark.environment))
            .collect();
        let mut namespaces: Vec<_> = namespaces
            .into_iter()
            .map(|namespace| namespace.view(&marks))
            .collect();
        namespaces.sort_by(|a, b| a.name.cmp(&b.name));
        let kinds = [
            (WorkloadKind::Deployment, deployments),
            (WorkloadKind::StatefulSet, stateful),
            (WorkloadKind::DaemonSet, daemons),
        ];
        let mut workloads: Vec<_> = kinds
            .into_iter()
            .flat_map(|(kind, objects)| objects.into_iter().map(move |object| (kind, object)))
            .filter_map(|(kind, object)| {
                let key = WorkloadKey {
                    rancher_id: id,
                    cluster: cluster.to_owned(),
                    namespace: object.metadata.namespace.clone(),
                    kind,
                    name: object.metadata.name.clone(),
                };
                Some(object.view(key.validated().ok()?))
            })
            .collect();
        workloads
            .sort_by(|a, b| (&a.key.namespace, &a.key.name).cmp(&(&b.key.namespace, &b.key.name)));
        Ok(ClusterContents {
            projects: projects.into_iter().map(Project::from).collect(),
            namespaces,
            workloads,
        })
    }

    pub async fn mark(
        &self,
        id: RancherId,
        cluster: String,
        namespaces: Vec<String>,
        environment: Environment,
    ) -> AppResult<()> {
        if !is_resource_name(&cluster) || !namespaces.iter().all(|name| is_resource_name(name)) {
            return Err(AppError::validation("This isn't a valid namespace."));
        }
        for namespace in namespaces {
            let mark = NamespaceMark {
                cluster: cluster.clone(),
                namespace,
                environment,
            };
            self.repository.mark(id, &mark).await?;
        }
        Ok(())
    }

    /// `None` for a namespace nobody has marked, which counts as Production.
    pub async fn environment(&self, key: &WorkloadKey) -> AppResult<Option<Environment>> {
        let marks = self.repository.marks(key.rancher_id).await?;
        Ok(marks
            .into_iter()
            .find(|mark| mark.cluster == key.cluster && mark.namespace == key.namespace)
            .map(|mark| mark.environment))
    }

    async fn family(&self, access: &RancherAccess, key: &WorkloadKey) -> AppResult<Family> {
        let object: WorkloadObject = read(&self.ask(access, &workload_path(key)).await?)?;
        let (at, selector) = (kubernetes(key), object.selector());
        let versions = match key.kind {
            WorkloadKind::Deployment => "replicasets",
            _ => "controllerrevisions",
        };
        let namespace = &key.namespace;
        let versions =
            format!("{at}/apis/apps/v1/namespaces/{namespace}/{versions}?labelSelector={selector}");
        let pods = format!("{at}/api/v1/namespaces/{namespace}/pods?labelSelector={selector}");
        let (revisions, pods) =
            tokio::try_join!(self.all(access, &versions), self.all(access, &pods))?;
        Ok(Family {
            key: key.clone(),
            object,
            revisions,
            pods,
        })
    }

    pub async fn detail(&self, key: WorkloadKey) -> AppResult<WorkloadDetail> {
        let key = key.validated()?;
        let access = self.access(key.rancher_id).await?;
        // Rancher's own answer says what this account may do.
        let rights = format!(
            "{}/v1/apps.{}/{}/{}",
            kubernetes(&key),
            key.kind.resource(),
            key.namespace,
            key.name
        );
        let events = format!(
            "{}/api/v1/namespaces/{}/events",
            kubernetes(&key),
            key.namespace
        );
        let (family, rights, events) = tokio::join!(
            self.family(&access, &key),
            self.ask(&access, &rights),
            // Not everyone may read events, and the rest is useful without them.
            self.all::<EventObject>(&access, &events),
        );
        let mut detail = family?.detail(events.unwrap_or_default());
        detail.workload.can_change = rights
            .and_then(|body| read::<WorkloadObject>(&body))
            .is_ok_and(|object| object.can_change());
        Ok(detail)
    }

    /// The newest lines, oldest first, each starting with its time.
    pub async fn log(
        &self,
        key: WorkloadKey,
        pod: &str,
        container: &str,
        lines: u32,
        previous: bool,
    ) -> AppResult<String> {
        let key = key.validated()?;
        if !is_resource_name(pod) || !is_resource_name(container) {
            return Err(AppError::validation("This isn't a valid pod."));
        }
        let access = self.access(key.rancher_id).await?;
        let path = format!(
            "{}/api/v1/namespaces/{}/pods/{pod}/log?container={container}&timestamps=true\
             &tailLines={}&limitBytes=1000000&previous={previous}",
            kubernetes(&key),
            key.namespace,
            lines.clamp(1, MAX_LOG_LINES)
        );
        let text = self.ask(&access, &path).await?;
        Ok(String::from_utf8_lossy(&text).into_owned())
    }

    pub async fn open_shell(&self, target: PodTarget, size: TerminalSize) -> AppResult<Shell> {
        let key = target.workload.validated()?;
        let (pod, container) = (target.pod, target.container);
        if !is_resource_name(&pod) || !is_resource_name(&container) {
            return Err(AppError::validation("This isn't a valid pod."));
        }
        let access = self.access(key.rancher_id).await?;
        let command: String = ["/bin/sh", "-c", POD_SHELL]
            .iter()
            .map(|word| format!("&command={}", encoded(word)))
            .collect();
        let path = format!(
            "{}/api/v1/namespaces/{}/pods/{pod}/exec?container={container}\
             &stdin=true&stdout=true&stderr=true&tty=true{command}",
            kubernetes(&key),
            key.namespace,
        );
        match self.api.open_shell(&access, &path, size).await? {
            PodShellAnswer::Open(shell) => Ok(shell),
            PodShellAnswer::Refused(answer) => Err(shell_refusal(&answer)),
        }
    }

    /// The workload as Kubernetes has it.
    pub(super) async fn workload_json(&self, key: &WorkloadKey) -> AppResult<Vec<u8>> {
        let access = self.access(key.rancher_id).await?;
        self.ask(&access, &workload_path(key)).await
    }

    /// What a ConfigMap or Secret in the workload's namespace holds.
    pub(super) async fn stored_values(
        &self,
        key: &WorkloadKey,
        kind: &str,
        name: &str,
    ) -> AppResult<BTreeMap<String, Zeroizing<String>>> {
        if !is_resource_name(name) {
            return Err(AppError::not_found("ConfigMap or Secret"));
        }
        let access = self.access(key.rancher_id).await?;
        let path = format!(
            "{}/api/v1/namespaces/{}/{kind}/{name}",
            kubernetes(key),
            key.namespace
        );
        let body = Zeroizing::new(self.ask(&access, &path).await?);
        Ok(read::<StoredObject>(&body)?.values(kind == "secrets"))
    }

    /// Lines of the last seconds, the newest where there are too many.
    pub(super) async fn log_since(
        &self,
        key: &WorkloadKey,
        pod: &str,
        container: &str,
        seconds: i64,
        lines: usize,
    ) -> AppResult<String> {
        if !is_resource_name(pod) || !is_resource_name(container) {
            return Err(AppError::validation("This isn't a valid pod."));
        }
        let access = self.access(key.rancher_id).await?;
        let path = format!(
            "{}/api/v1/namespaces/{}/pods/{pod}/log?container={container}&timestamps=true\
             &tailLines={lines}&sinceSeconds={}",
            kubernetes(key),
            key.namespace,
            seconds.max(1)
        );
        let text = self.ask(&access, &path).await?;
        Ok(String::from_utf8_lossy(&text).into_owned())
    }

    /// The image a container runs now.
    pub async fn image(&self, key: &WorkloadKey, container: Option<&str>) -> AppResult<String> {
        let access = self.access(key.rancher_id).await?;
        let object: WorkloadObject = read(&self.ask(&access, &workload_path(key)).await?)?;
        container_of(&object, container).map(|(_, container)| container.image)
    }

    /// The pods of a workload, and the image its container is meant to run.
    pub(super) async fn pods(
        &self,
        key: &WorkloadKey,
        container: Option<&str>,
    ) -> AppResult<(String, Vec<Pod>)> {
        let access = self.access(key.rancher_id).await?;
        let family = self.family(&access, key).await?;
        let (_, running) = container_of(&family.object, container)?;
        Ok((running.image, family.pods()))
    }

    /// Returns once Kubernetes has taken the change. Its way to the pods is reported as events.
    pub async fn change(self: &Arc<Self>, request: WorkloadChange) -> AppResult<()> {
        let key = request.workload.validated()?;
        let environment = self.environment(&key).await?;
        if environment.is_none_or(|one| one == Environment::Production) && !request.confirmed {
            return Err(AppError::validation("Confirm the change to Production."));
        }
        let (kind, to) = match request.action {
            WorkloadAction::Version { tag } => {
                let name = ImageRef::parse(&request.from).name;
                (RolloutKind::Change, format!("{name}:{}", image_tag(&tag)?))
            }
            WorkloadAction::Back { image } => {
                let access = self.access(key.rancher_id).await?;
                let earlier = self
                    .family(&access, &key)
                    .await?
                    .detail(Vec::new())
                    .revisions;
                let mut ran = earlier.iter().flat_map(|revision| &revision.containers);
                if !ran.any(|container| container.image == image) {
                    return Err(AppError::not_found("version"));
                }
                (RolloutKind::Back, image)
            }
            WorkloadAction::Restart => (RolloutKind::Restart, request.from.clone()),
        };
        self.roll(key, request.container, kind, &request.from, &to)
            .await?;
        Ok(())
    }

    /// Changes an image without asking anything, for callers that have.
    pub(super) async fn roll(
        self: &Arc<Self>,
        key: WorkloadKey,
        container: Option<String>,
        kind: RolloutKind,
        from: &str,
        to: &str,
    ) -> AppResult<watch::Receiver<Rollout>> {
        self.apply(key, container, Some(kind), from, to).await
    }

    /// Watches a workload that is meant to run this image already.
    pub(super) async fn follow(
        self: &Arc<Self>,
        key: WorkloadKey,
        container: Option<String>,
        image: &str,
    ) -> AppResult<watch::Receiver<Rollout>> {
        self.apply(key, container, None, image, image).await
    }

    async fn apply(
        self: &Arc<Self>,
        key: WorkloadKey,
        container: Option<String>,
        kind: Option<RolloutKind>,
        from: &str,
        to: &str,
    ) -> AppResult<watch::Receiver<Rollout>> {
        self.lifecycle.ensure_running()?;
        let access = self.access(key.rancher_id).await?;
        let path = workload_path(&key);
        let object: WorkloadObject = read(&self.ask(&access, &path).await?)?;
        let (index, found) = container_of(&object, container.as_deref())?;
        if found.image != from {
            return Err(changed(&found.image));
        }
        let call = match kind {
            None => ApiCall::Get,
            Some(RolloutKind::Restart) => ApiCall::MergePatch(restart_patch(&now_text())),
            Some(_) => ApiCall::JsonPatch(image_patch(index, &found.name, from, to)),
        };
        let answer = self.api.call(&access, &path, call).await?;
        if answer.status == 422 {
            // The check inside the change failed, or the change itself made no sense.
            let now = self.image(&key, Some(&found.name)).await?;
            return Err(if now == from {
                refusal(&answer)
            } else {
                changed(&now)
            });
        }
        if answer.status != 200 {
            return Err(refusal(&answer));
        }
        let view = Rollout {
            workload: key.clone(),
            container: (object.containers().len() > 1).then(|| found.name.clone()),
            kind: kind.unwrap_or(RolloutKind::Change),
            from: from.to_owned(),
            to: to.to_owned(),
            desired: object.wanted(key.kind),
            new_ready: 0,
            // Until the pods are read: a change just made hasn't stopped any yet.
            old_ready: if kind.is_some() {
                object.ready(key.kind)
            } else {
                0
            },
            state: RolloutState::Running,
            problem: None,
            message: None,
            started_at: now_ms(),
        };
        let (sender, receiver) = watch::channel(view.clone());
        let cancel = self.lifecycle.child_token();
        let watched = Watched {
            view: sender,
            cancel: cancel.clone(),
        };
        {
            // Cancelled under the lock, so the earlier watch can't write into this one.
            let mut rollouts = lock(&self.rollouts);
            if let Some(before) = rollouts.insert(key.clone(), watched) {
                before.cancel.cancel();
            }
        }
        self.events.publish(EventBody::RolloutUpdated(view));
        let service = self.clone();
        self.lifecycle.spawn(async move {
            tokio::select! {
                () = cancel.cancelled() => {}
                () = service.watch(&key, &found.name, &cancel) => {}
            }
        });
        Ok(receiver)
    }

    /// Those that run, and those that ended and haven't been dismissed.
    pub fn rollouts(&self) -> Vec<Rollout> {
        let mut all: Vec<_> = lock(&self.rollouts)
            .values()
            .map(|watched| watched.view.borrow().clone())
            .collect();
        all.sort_by_key(|rollout| rollout.started_at);
        all
    }

    pub fn dismiss(&self, key: &WorkloadKey) {
        lock(&self.rollouts).retain(|other, watched| {
            other != key || watched.view.borrow().state == RolloutState::Running
        });
    }

    fn update(
        &self,
        key: &WorkloadKey,
        cancel: &CancellationToken,
        change: impl FnOnce(&mut Rollout),
    ) {
        let view = {
            let rollouts = lock(&self.rollouts);
            let Some(watched) = rollouts.get(key).filter(|_| !cancel.is_cancelled()) else {
                return;
            };
            let mut view = watched.view.borrow().clone();
            change(&mut view);
            if *watched.view.borrow() == view {
                return;
            }
            watched.view.send_replace(view.clone());
            view
        };
        self.events.publish(EventBody::RolloutUpdated(view));
    }

    /// Follows a change until every pod runs it and keeps running.
    async fn watch(&self, key: &WorkloadKey, container: &str, cancel: &CancellationToken) {
        let Some(to) = lock(&self.rollouts)
            .get(key)
            .map(|watched| watched.view.borrow().to.clone())
        else {
            return;
        };
        let end = |problem: Option<RolloutProblem>, message: String| {
            self.update(key, cancel, |view| {
                view.state = match problem {
                    Some(_) => RolloutState::Failed,
                    None => RolloutState::Done,
                };
                view.problem = problem;
                view.message = Some(message).filter(|message| !message.is_empty());
            });
        };
        let mut failed_reads = 0;
        let mut complete: Option<(Instant, u32)> = None;
        loop {
            tokio::time::sleep(self.pace.poll).await;
            let read = async {
                let access = self.access(key.rancher_id).await?;
                self.family(&access, key).await
            };
            let family = match read.await {
                Ok(family) => family,
                Err(error) => {
                    failed_reads += 1;
                    let passes = matches!(
                        error.code,
                        ErrorCode::RancherUnreachable | ErrorCode::RancherFailed
                    );
                    if !passes || failed_reads >= MAX_FAILED_READS {
                        return end(Some(RolloutProblem::Lost), error.message);
                    }
                    continue;
                }
            };
            failed_reads = 0;
            let running = container_of(&family.object, Some(container));
            if running.map_or(true, |(_, running)| running.image != to) {
                return end(Some(RolloutProblem::Replaced), String::new());
            }
            let progress = family.progress();
            self.update(key, cancel, |view| {
                view.desired = progress.desired;
                view.new_ready = progress.new_ready;
                view.old_ready = progress.old_ready;
            });
            if let Some((problem, message)) = progress.problem {
                return end(Some(problem), message);
            }
            if !progress.is_complete {
                complete = None;
                continue;
            }
            // Without a health check in the workload, a program that stops right after its start
            // counts as ready for a moment.
            let (since, restarts) = *complete.get_or_insert((Instant::now(), progress.restarts));
            if progress.restarts > restarts {
                complete = Some((Instant::now(), progress.restarts));
                continue;
            }
            let settle = match progress.restarts {
                0 => self.pace.settle,
                _ => self.pace.settle * 3,
            };
            if since.elapsed() >= settle {
                return end(None, String::new());
            }
        }
    }
}

fn container_of(
    object: &WorkloadObject,
    name: Option<&str>,
) -> AppResult<(usize, WorkloadContainer)> {
    object.container(name).ok_or_else(|| match name {
        Some(_) => AppError::not_found("container"),
        None => AppError::validation("This workload has several containers. Choose one."),
    })
}

/// The time as Kubernetes writes it.
fn now_text() -> String {
    timestamp(now_ms() / 1000)
}
