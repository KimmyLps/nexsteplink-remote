//! Copies of the user's data: the whole database for this computer, or an encrypted file that
//! joins what is on another one.

use super::{
    connections::lock, credentials::CredentialService, destinations::DestinationService,
    releases::ReleaseService, sync::SyncService, tunnels::TunnelService, vpns::VpnService,
};
use crate::{
    application::ports::{BackupFiles, BelongingsRepository, DatabaseBackup},
    domain::{backup::*, now_ms, secret::Secret, server::AuthMethod},
    error::{AppError, AppResult},
};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use ts_rs::TS;
use zeroize::Zeroizing;

pub type Choices = HashMap<String, BackupChoice>;

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupHolds {
    pub section: BackupSection,
    pub count: usize,
}

/// The import before this moment, to go back.
struct Imported {
    before: Belongings,
    added: Added,
    new_refs: Vec<String>,
    /// Secrets that nothing uses any more, unless the import is undone.
    old_refs: Vec<String>,
}

#[derive(Default)]
struct Moving {
    path: Option<PathBuf>,
    file: Option<BackupFile>,
    last: Option<Imported>,
}

pub struct BackupService {
    database: Arc<dyn DatabaseBackup>,
    belongings: Arc<dyn BelongingsRepository>,
    files: Arc<dyn BackupFiles>,
    credentials: Arc<CredentialService>,
    releases: Arc<ReleaseService>,
    vpns: Arc<VpnService>,
    destinations: Arc<DestinationService>,
    tunnels: Arc<TunnelService>,
    sync: Arc<SyncService>,
    moving: Mutex<Moving>,
}

impl BackupService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        database: Arc<dyn DatabaseBackup>,
        belongings: Arc<dyn BelongingsRepository>,
        files: Arc<dyn BackupFiles>,
        credentials: Arc<CredentialService>,
        releases: Arc<ReleaseService>,
        vpns: Arc<VpnService>,
        destinations: Arc<DestinationService>,
        tunnels: Arc<TunnelService>,
        sync: Arc<SyncService>,
    ) -> Self {
        Self {
            database,
            belongings,
            files,
            credentials,
            releases,
            vpns,
            destinations,
            tunnels,
            sync,
            moving: Mutex::default(),
        }
    }

    pub async fn create(&self, path: &Path) -> AppResult<()> {
        self.database.backup_to(path).await
    }

    /// The caller restarts the app afterwards, which completes the restore.
    pub async fn restore(&self, path: &Path) -> AppResult<()> {
        self.database.stage_restore(path).await
    }

    /* The encrypted file */

    pub async fn holds(&self) -> AppResult<Vec<BackupHolds>> {
        let all = self.belongings.all().await?;
        let count = |section| BackupHolds {
            section,
            count: all.count(section),
        };
        Ok(BackupSection::ALL.into_iter().map(count).collect())
    }

    /// Writes what was ticked. Fails as a whole when a secret can't be read, since a file that
    /// quietly lacks some would only be found out on the other computer.
    pub async fn export(
        &self,
        path: &Path,
        sections: &[BackupSection],
        with_secrets: bool,
        passphrase: Secret,
    ) -> AppResult<()> {
        check_passphrase(&passphrase)?;
        if sections.is_empty() {
            return Err(AppError::validation("Choose what to put in the file."));
        }
        let holds = self.belongings.all().await?.only(sections);
        let mut secrets = Vec::new();
        if with_secrets {
            for (owner, reference) in holds.secret_refs() {
                if let Some(value) = self.credentials.read(Some(&reference)).await? {
                    secrets.push(CarriedSecret { owner, value });
                }
            }
        }
        let file = BackupFile::new(holds, secrets, now_ms());
        let json = Zeroizing::new(serde_json::to_vec(&file).map_err(|_| AppError::internal())?);
        self.files.write(path, json, passphrase).await
    }

    /// Remembers which file the user chose. The UI never names one.
    pub fn choose(&self, path: PathBuf) {
        let mut moving = lock(&self.moving);
        moving.path = Some(path);
        moving.file = None;
    }

    pub async fn open(&self, passphrase: Secret) -> AppResult<BackupPreview> {
        let path = lock(&self.moving).path.clone();
        let path = path.ok_or_else(|| AppError::validation("Choose the file first."))?;
        let json = self.files.read(&path, passphrase).await?;
        let file = BackupFile::read(&json)?;
        lock(&self.moving).file = Some(file);
        self.preview(&Choices::new()).await
    }

    /// Forgets the open file, with the secrets in it.
    pub fn close(&self) {
        let mut moving = lock(&self.moving);
        moving.path = None;
        moving.file = None;
    }

    async fn merge(&self, choices: &Choices) -> AppResult<Merge> {
        let file = lock(&self.moving).file.clone();
        let file = file.ok_or_else(|| AppError::validation("Open the file first."))?;
        let here = self.belongings.all().await?;
        let mut merge = merge(file, &here, choices)?;
        let is_missing = |path: &str| !self.files.is_here(path);
        for server in &merge.save.servers {
            let key = server.identity_path.as_deref();
            if server.auth_method == AuthMethod::PrivateKey && key.is_none_or(is_missing) {
                merge.preview.todo.keys.push(server.name.clone());
            }
        }
        for pair in &merge.save.sync_pairs {
            if is_missing(&pair.local_path) {
                merge.preview.todo.folders.push(pair.content.name.clone());
            }
        }
        Ok(merge)
    }

    /// What an import with these choices would do.
    pub async fn preview(&self, choices: &Choices) -> AppResult<BackupPreview> {
        Ok(self.merge(choices).await?.preview)
    }

    pub async fn import(&self, choices: &Choices) -> AppResult<()> {
        let Merge {
            mut save,
            before,
            added,
            secrets,
            ..
        } = self.merge(choices).await?;
        self.releases
            .close_apps(before.apps.iter().map(|app| app.id))?;
        let mut new_refs = Vec::new();
        let saved = async {
            self.keep(&mut save, &secrets, &mut new_refs).await?;
            self.belongings.change(&save, &Added::default()).await
        }
        .await;
        if let Err(error) = saved {
            self.discard(new_refs).await;
            return Err(error);
        }
        self.settle(&before, &Added::default());
        self.destinations.refresh().await;
        let still_used = save.references();
        let old_refs = before
            .references()
            .into_iter()
            .filter(|old| !still_used.contains(old))
            .collect();
        let earlier = {
            let mut moving = lock(&self.moving);
            moving.path = None;
            moving.file = None;
            moving.last.replace(Imported {
                before,
                added,
                new_refs,
                old_refs,
            })
        };
        if let Some(earlier) = earlier {
            self.discard(earlier.old_refs).await;
        }
        Ok(())
    }

    /// Puts each secret into the vault and notes where it is.
    async fn keep(
        &self,
        save: &mut Belongings,
        secrets: &HashMap<String, Secret>,
        new_refs: &mut Vec<String>,
    ) -> AppResult<()> {
        for one in &mut save.servers {
            let owner = format!("server/{}", one.id);
            if let Some(kept) = self.put(owner, one.id, secrets, new_refs).await? {
                one.credential_ref = Some(kept);
            }
        }
        for one in &mut save.ranchers {
            let owner = format!("rancher/{}", one.id);
            if let Some(kept) = self.put(owner, one.id, secrets, new_refs).await? {
                one.token_ref = Some(kept);
            }
        }
        for one in &mut save.chats {
            let owner = format!("chat/{}", one.id);
            if let Some(kept) = self.put(owner, one.id, secrets, new_refs).await? {
                one.secret_ref = kept;
            }
        }
        for one in &mut save.logins {
            let owner = format!("release/{}", one.server_id);
            if let Some(kept) = self.put(owner, one.id, secrets, new_refs).await? {
                one.secret_ref = kept;
            }
        }
        Ok(())
    }

    async fn put(
        &self,
        owner: String,
        id: impl ToString,
        secrets: &HashMap<String, Secret>,
        new_refs: &mut Vec<String>,
    ) -> AppResult<Option<String>> {
        let Some(secret) = secrets.get(&id.to_string()) else {
            return Ok(None);
        };
        let reference = self.credentials.keep(&owner, secret).await?;
        new_refs.push(reference.clone());
        Ok(Some(reference))
    }

    async fn discard(&self, references: Vec<String>) {
        for reference in references {
            self.credentials.discard(&reference).await;
        }
    }

    /// Stops what still works with things that have just changed or gone.
    fn settle(&self, changed: &Belongings, gone: &Added) {
        for vpn in changed
            .vpns
            .iter()
            .map(|vpn| vpn.id)
            .chain(gone.vpns.iter().copied())
        {
            self.vpns.cut(vpn);
        }
        for tunnel in &changed.tunnels {
            self.tunnels.stop(tunnel.id);
        }
        for tunnel in &gone.tunnels {
            self.tunnels.stop(*tunnel);
        }
        for pair in &changed.sync_pairs {
            self.sync.close_server(pair.content.server_id);
        }
        for server in &gone.servers {
            self.tunnels.stop_server(*server);
            self.sync.close_server(*server);
        }
    }

    /// Takes the last import back. Only until the next one, or until the app closes.
    pub async fn undo(&self) -> AppResult<()> {
        let last = lock(&self.moving).last.take();
        let last = last.ok_or_else(|| AppError::not_found("import"))?;
        let apps = last.before.apps.iter().map(|app| app.id);
        let undone = async {
            self.releases
                .close_apps(apps.chain(last.added.apps.iter().copied()))?;
            self.belongings.change(&last.before, &last.added).await
        }
        .await;
        if let Err(error) = undone {
            lock(&self.moving).last = Some(last);
            return Err(error);
        }
        self.settle(&last.before, &last.added);
        self.destinations.refresh().await;
        self.discard(last.new_refs).await;
        Ok(())
    }

    /// Lets go of secrets that only an undo could still have used.
    pub async fn finish(&self) {
        let last = lock(&self.moving).last.take();
        if let Some(last) = last {
            self.discard(last.old_refs).await;
        }
    }
}
