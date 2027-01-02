//! Builds the application once and shuts it down in order.

use crate::{
    application::{
        config::CoreConfig,
        lifecycle::Lifecycle,
        ports::{
            BrowserWindows, ChatApi, CredentialStore, DesktopNotices, ImportPlaces, LocalPrograms,
            LocalShell, RancherApi, SshConnector, VpnConnector, WebBrowser,
        },
        use_cases::{
            backup::BackupService,
            browsing::BrowsingService,
            catalog::CatalogService,
            configs::ConfigService,
            connections::ConnectionService,
            credentials::CredentialService,
            destinations::DestinationService,
            edits::EditService,
            imports::ImportService,
            kept::KeptService,
            library::LibraryService,
            local_files::LocalFileService,
            logs::LogService,
            notify::NotifyService,
            rancher::{Pace, RancherService},
            releases::{ReleaseService, WatchPace},
            rounds::RoundService,
            sessions::SessionService,
            sync::SyncService,
            transfers::TransferService,
            tunnels::TunnelService,
            vpns::VpnService,
        },
    },
    domain::ids::ServerId,
    error::AppResult,
    events::BroadcastBus,
    infrastructure::{backup_file::EncryptedFiles, database::*},
};
use std::{path::Path, sync::Arc};

pub struct Adapters {
    pub vault: Arc<dyn CredentialStore>,
    pub connector: Arc<dyn SshConnector>,
    pub local_shell: Arc<dyn LocalShell>,
    pub import_places: ImportPlaces,
    pub rancher: Arc<dyn RancherApi>,
    pub chats: Arc<dyn ChatApi>,
    pub desktop: Arc<dyn DesktopNotices>,
    pub vpn: Arc<dyn VpnConnector>,
    pub browser: Arc<dyn WebBrowser>,
    pub windows: Arc<dyn BrowserWindows>,
    pub programs: Arc<dyn LocalPrograms>,
}

pub struct AppState {
    pub events: Arc<BroadcastBus>,
    pub catalog: CatalogService,
    pub library: LibraryService,
    pub imports: ImportService,
    pub backup: BackupService,
    pub connections: Arc<ConnectionService>,
    pub local_files: LocalFileService,
    pub sessions: Arc<SessionService>,
    pub transfers: Arc<TransferService>,
    pub vpns: Arc<VpnService>,
    /// Ports for programs outside the app.
    pub destinations: Arc<DestinationService>,
    pub browsing: Arc<BrowsingService>,
    pub tunnels: Arc<TunnelService>,
    pub sync: Arc<SyncService>,
    pub rancher: Arc<RancherService>,
    pub releases: Arc<ReleaseService>,
    pub configs: ConfigService,
    pub edits: EditService,
    pub kept: KeptService,
    pub rounds: Arc<RoundService>,
    pub logs: Arc<LogService>,
    pub notify: Arc<NotifyService>,
    database: Arc<Database>,
    lifecycle: Lifecycle,
    config: CoreConfig,
}

impl AppState {
    pub async fn start(data_dir: &Path, adapters: Adapters, config: CoreConfig) -> AppResult<Self> {
        let database = Arc::new(Database::open(data_dir).await?);
        let pool = &database.pool;
        let events = Arc::new(BroadcastBus::default());
        let lifecycle = Lifecycle::new();

        let servers = Arc::new(SqliteServers(pool.clone()));
        let trust = Arc::new(SqliteHostTrust(pool.clone()));
        let history = Arc::new(SqliteHistory(pool.clone()));
        let transfer_log = Arc::new(SqliteTransfers(pool.clone()));
        let credentials = Arc::new(CredentialService::new(
            adapters.vault,
            servers.clone(),
            Arc::new(SqliteLogins(pool.clone())),
        ));

        let catalog = CatalogService {
            servers: servers.clone(),
            groups: Arc::new(SqliteGroups(pool.clone())),
            tags: Arc::new(SqliteTags(pool.clone())),
            trust: trust.clone(),
            credentials: credentials.clone(),
        };
        let imports = ImportService {
            servers: servers.clone(),
            groups: catalog.groups.clone(),
            places: Arc::new(adapters.import_places),
        };
        let library = LibraryService {
            snippets: Arc::new(SqliteSnippets(pool.clone())),
            monitoring: Arc::new(SqliteMonitoring(pool.clone())),
            on_connect: Arc::new(SqliteOnConnect(pool.clone())),
            settings: Arc::new(SqliteSettings(pool.clone())),
            workspace: Arc::new(SqliteWorkspace(pool.clone())),
            history: history.clone(),
            transfers: transfer_log.clone(),
        };
        library.tidy().await?;

        let vpns = VpnService::new(
            Arc::new(SqliteVpns(pool.clone())),
            credentials.clone(),
            adapters.vpn,
            adapters.browser.clone(),
            events.clone(),
            lifecycle.clone(),
            config.prompt_timeout,
        );
        let connections = ConnectionService::new(
            adapters.connector,
            servers.clone(),
            trust,
            history,
            credentials.clone(),
            vpns.clone(),
            events.clone(),
            lifecycle.clone(),
            &config,
        );
        let saved_tunnels = Arc::new(SqliteTunnels(pool.clone()));
        let saved_destinations = Arc::new(SqliteDestinations(pool.clone()));
        let saved_ranchers = Arc::new(SqliteRanchers(pool.clone()));
        let destinations = DestinationService::new(
            saved_destinations.clone(),
            saved_tunnels.clone(),
            vpns.clone(),
            adapters.programs.clone(),
            events.clone(),
            lifecycle.clone(),
        );
        let browsing = BrowsingService::new(
            saved_destinations,
            saved_ranchers.clone(),
            vpns.clone(),
            adapters.windows,
            adapters.browser,
            adapters.programs.clone(),
            events.clone(),
            lifecycle.clone(),
        );
        let tunnels = TunnelService::new(
            saved_tunnels,
            connections.clone(),
            adapters.programs,
            events.clone(),
            lifecycle.clone(),
        );
        let sync = SyncService::new(
            Arc::new(SqliteSyncPairs(pool.clone())),
            connections.clone(),
            events.clone(),
            lifecycle.clone(),
        );
        let rancher = RancherService::new(
            adapters.rancher,
            saved_ranchers,
            credentials.clone(),
            vpns.clone(),
            events.clone(),
            lifecycle.clone(),
            Pace {
                poll: config.rollout_poll,
                settle: config.rollout_settle,
            },
        );
        let releases = ReleaseService::new(
            Arc::new(SqliteReleases(pool.clone())),
            servers,
            credentials.clone(),
            connections.clone(),
            rancher.clone(),
            events.clone(),
            lifecycle.clone(),
            WatchPace {
                poll: config.watch_poll,
                minute: config.watch_minute,
            },
        );
        let edits = EditService::new(lifecycle.clone());
        let kept = KeptService {
            connections: connections.clone(),
            left: Arc::new(SqliteLeftWork(pool.clone())),
        };
        let configs = ConfigService {
            rancher: rancher.clone(),
            repository: Arc::new(SqliteConfigs(pool.clone())),
        };
        let rounds = RoundService::new(releases.clone(), events.clone(), lifecycle.clone());
        let logs = LogService::new(
            Arc::new(SqliteLogSets(pool.clone())),
            connections.clone(),
            rancher.clone(),
            events.clone(),
            lifecycle.clone(),
        );
        let notify = Arc::new(NotifyService {
            notes: Arc::new(SqliteNotes(pool.clone())),
            settings: library.settings.clone(),
            credentials: credentials.clone(),
            chats: adapters.chats,
            desktop: adapters.desktop,
            events: events.clone(),
            lifecycle: lifecycle.clone(),
        });
        let sessions = SessionService::new(
            connections.clone(),
            adapters.local_shell,
            events.clone(),
            lifecycle.clone(),
            config.clone(),
        );
        let transfers =
            TransferService::new(transfer_log, events.clone(), lifecycle.clone(), &config);
        let backup = BackupService::new(
            database.clone(),
            Arc::new(SqliteBelongings(pool.clone())),
            Arc::new(EncryptedFiles),
            credentials,
            releases.clone(),
            vpns.clone(),
            destinations.clone(),
            tunnels.clone(),
            sync.clone(),
        );
        Ok(Self {
            events,
            catalog,
            library,
            imports,
            backup,
            connections,
            local_files: LocalFileService::default(),
            sessions,
            transfers,
            vpns,
            destinations,
            browsing,
            tunnels,
            sync,
            rancher,
            releases,
            configs,
            edits,
            kept,
            rounds,
            logs,
            notify,
            database,
            lifecycle,
            config,
        })
    }

    pub async fn delete_server(&self, id: ServerId) -> AppResult<()> {
        self.catalog.delete_server(id).await?;
        self.tunnels.stop_server(id);
        self.sync.close_server(id);
        Ok(())
    }

    /// Stops new work, lets running work clean up within the deadline, then closes storage.
    pub async fn shutdown(&self) -> bool {
        let finished = self.lifecycle.shutdown(self.config.shutdown_timeout).await;
        if !finished {
            tracing::warn!("some work did not stop in time; remote operations may be incomplete");
        }
        self.backup.finish().await;
        self.vpns.finish().await;
        self.database.close().await;
        finished
    }
}
