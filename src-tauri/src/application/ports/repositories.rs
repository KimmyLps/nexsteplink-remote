use crate::{
    domain::{
        config::KeptConfig,
        destination::Destination,
        history::{Activity, HistoryEntry, HistoryStatus},
        host_trust::HostTrustRecord,
        ids::*,
        login::SavedLogin,
        monitoring::MonitoringPreference,
        on_connect::OnConnect,
        rancher::{NamespaceMark, Rancher},
        release::{Release, ReleaseApp},
        server::{DeletedGroup, DeletedTag, ServerGroup, ServerPlace, ServerProfile, ServerTag},
        settings::AppSettings,
        snippet::Snippet,
        sync::SyncPair,
        transfer::TransferJob,
        tunnel::Tunnel,
        vpn::Vpn,
        workspace::WorkspaceTab,
    },
    error::AppResult,
};
use async_trait::async_trait;

#[async_trait]
pub trait ServerRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<ServerProfile>>;
    async fn get(&self, id: ServerId) -> AppResult<ServerProfile>;
    async fn insert(&self, server: &ServerProfile) -> AppResult<()>;
    async fn update(&self, server: &ServerProfile) -> AppResult<()>;
    async fn set_credential_ref(&self, id: ServerId, reference: Option<&str>) -> AppResult<()>;
    async fn delete(&self, id: ServerId) -> AppResult<()>;
    /// Puts all of them in place or none. Servers that no longer exist are skipped.
    async fn place(&self, places: &[ServerPlace]) -> AppResult<()>;
    /// Writes all of it or nothing.
    async fn import(&self, batch: &ImportBatch) -> AppResult<()>;
}

/// Servers from another program's file, with everything they bring along.
#[derive(Default)]
pub struct ImportBatch {
    /// Parents before their children.
    pub groups: Vec<ServerGroup>,
    pub servers: Vec<ServerProfile>,
    pub on_connect: Vec<OnConnect>,
    pub tunnels: Vec<Tunnel>,
}

#[async_trait]
pub trait OnConnectRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<OnConnect>>;
    async fn save(&self, value: &OnConnect) -> AppResult<()>;
}

/// Servers where work was left running.
#[async_trait]
pub trait LeftWorkRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<ServerId>>;
    async fn mark(&self, server_id: ServerId, is_left: bool) -> AppResult<()>;
}

#[async_trait]
pub trait TunnelRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<Tunnel>>;
    async fn get(&self, id: TunnelId) -> AppResult<Tunnel>;
    async fn save(&self, tunnel: &Tunnel) -> AppResult<()>;
    async fn delete(&self, id: TunnelId) -> AppResult<()>;
}

#[async_trait]
pub trait VpnRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<Vpn>>;
    async fn find(&self, id: VpnId) -> AppResult<Option<Vpn>>;
    /// With `servers`, those go through it from now on and no others.
    async fn save(&self, vpn: &Vpn, servers: Option<&[ServerId]>) -> AppResult<()>;
    /// Servers and Ranchers keep pointing to it, so that they aren't tried without it.
    async fn delete(&self, id: VpnId) -> AppResult<()>;
}

#[async_trait]
pub trait DestinationRepository: Send + Sync {
    /// In the order they were added.
    async fn list(&self) -> AppResult<Vec<Destination>>;
    async fn save(&self, destination: &Destination) -> AppResult<()>;
    async fn delete(&self, id: DestinationId) -> AppResult<()>;
    /// The port that the browser of a VPN was started with the last time.
    async fn browser_port(&self, vpn: VpnId) -> AppResult<Option<u16>>;
    async fn set_browser_port(&self, vpn: VpnId, port: u16) -> AppResult<()>;
}

#[async_trait]
pub trait SyncPairRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<SyncPair>>;
    async fn get(&self, id: SyncPairId) -> AppResult<SyncPair>;
    async fn save(&self, pair: &SyncPair) -> AppResult<()>;
    async fn mark_synced(&self, id: SyncPairId, at: i64) -> AppResult<()>;
    async fn delete(&self, id: SyncPairId) -> AppResult<()>;
}

#[async_trait]
pub trait GroupRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<ServerGroup>>;
    async fn save(&self, group: &ServerGroup) -> AppResult<()>;
    /// Moves the servers inside up to the parent, saves `subgroups` as given, and deletes the
    /// group. Returns the servers that moved.
    async fn delete(
        &self,
        group: &ServerGroup,
        subgroups: &[ServerGroup],
    ) -> AppResult<Vec<ServerId>>;
    async fn restore(&self, deleted: &DeletedGroup) -> AppResult<()>;
}

#[async_trait]
pub trait TagRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<ServerTag>>;
    async fn save(&self, tag: &ServerTag) -> AppResult<()>;
    /// Returns the servers that had the tag.
    async fn delete(&self, id: TagId) -> AppResult<Vec<ServerId>>;
    async fn restore(&self, deleted: &DeletedTag) -> AppResult<()>;
    /// Adds the tag to every server, or takes it off.
    async fn assign(&self, id: TagId, servers: &[ServerId], on: bool) -> AppResult<()>;
}

#[async_trait]
pub trait HostTrustRepository: Send + Sync {
    async fn find(&self, hostname: &str, port: u16) -> AppResult<Vec<HostTrustRecord>>;
    async fn list(&self) -> AppResult<Vec<HostTrustRecord>>;
    /// Stores a trusted key.
    async fn trust(&self, record: &HostTrustRecord) -> AppResult<()>;
    async fn revoke(&self, id: TrustRecordId) -> AppResult<()>;
    async fn mark_verified(&self, id: TrustRecordId, at: i64) -> AppResult<()>;
    async fn delete(&self, id: TrustRecordId) -> AppResult<()>;
}

#[async_trait]
pub trait HistoryRepository: Send + Sync {
    async fn insert(&self, entry: &HistoryEntry) -> AppResult<()>;
    async fn finish(&self, id: HistoryId, status: HistoryStatus, ended_at: i64) -> AppResult<()>;
    /// Newest first, starting before `before` when given.
    async fn list(&self, before: Option<i64>, limit: u32) -> AppResult<Vec<HistoryEntry>>;
    async fn activity(&self, since: i64) -> AppResult<Vec<Activity>>;
    async fn clear(&self) -> AppResult<()>;
    async fn prune(&self, before: i64) -> AppResult<()>;
    /// Closes entries left open by a crash. Their end time is unknown.
    async fn close_abandoned(&self) -> AppResult<()>;
}

#[async_trait]
pub trait TransferRepository: Send + Sync {
    async fn save(&self, job: &TransferJob) -> AppResult<()>;
    async fn list(&self, limit: u32) -> AppResult<Vec<TransferJob>>;
    async fn clear_finished(&self) -> AppResult<()>;
    async fn prune(&self, before: i64) -> AppResult<()>;
    /// Fails jobs left unfinished by a crash.
    async fn fail_abandoned(&self, at: i64) -> AppResult<()>;
}

#[async_trait]
pub trait SnippetRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<Snippet>>;
    async fn save(&self, snippet: &Snippet) -> AppResult<()>;
    async fn delete(&self, id: SnippetId) -> AppResult<()>;
}

#[async_trait]
pub trait MonitoringRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<MonitoringPreference>>;
    async fn save(&self, preference: &MonitoringPreference) -> AppResult<()>;
}

#[async_trait]
pub trait WorkspaceRepository: Send + Sync {
    async fn load_tabs(&self) -> AppResult<Vec<WorkspaceTab>>;
    async fn save_tabs(&self, tabs: &[WorkspaceTab]) -> AppResult<()>;
}

#[async_trait]
pub trait SettingsRepository: Send + Sync {
    async fn load(&self) -> AppResult<AppSettings>;
    async fn save(&self, settings: &AppSettings) -> AppResult<()>;
}

#[async_trait]
pub trait RancherRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<Rancher>>;
    async fn get(&self, id: RancherId) -> AppResult<Rancher>;
    async fn save(&self, rancher: &Rancher) -> AppResult<()>;
    async fn delete(&self, id: RancherId) -> AppResult<()>;
    async fn marks(&self, id: RancherId) -> AppResult<Vec<NamespaceMark>>;
    async fn mark(&self, id: RancherId, mark: &NamespaceMark) -> AppResult<()>;
}

#[async_trait]
pub trait ReleaseRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<ReleaseApp>>;
    async fn get(&self, id: ReleaseAppId) -> AppResult<ReleaseApp>;
    /// Tracks that are no longer in the app go, with their history.
    async fn save(&self, app: &ReleaseApp) -> AppResult<()>;
    async fn delete(&self, id: ReleaseAppId) -> AppResult<()>;
    /// Newest first.
    async fn releases(&self, id: TrackId, limit: u32) -> AppResult<Vec<Release>>;
    async fn save_release(&self, release: &Release) -> AppResult<()>;
}

#[async_trait]
pub trait ConfigRepository: Send + Sync {
    async fn kept(&self, app: ReleaseAppId) -> AppResult<Vec<KeptConfig>>;
    /// Takes the place of an earlier mark for the same row.
    async fn keep(&self, app: ReleaseAppId, kept: &KeptConfig) -> AppResult<()>;
    async fn forget(&self, app: ReleaseAppId, place: &str, row: &str) -> AppResult<()>;
}

#[async_trait]
pub trait LoginRepository: Send + Sync {
    async fn list(&self) -> AppResult<Vec<SavedLogin>>;
    /// Takes the place of an earlier answer to the same question.
    async fn save(&self, login: &SavedLogin) -> AppResult<()>;
    async fn delete(&self, id: SavedLoginId) -> AppResult<()>;
}
