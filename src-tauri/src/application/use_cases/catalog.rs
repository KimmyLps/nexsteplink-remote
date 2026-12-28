//! Servers, folders and tags.

use super::credentials::CredentialService;
use crate::{
    application::ports::{GroupRepository, HostTrustRepository, ServerRepository, TagRepository},
    domain::{
        host_trust::HostTrustView,
        ids::{GroupId, ServerId, TagId, TrustRecordId},
        now_ms, required_text,
        secret::Secret,
        server::*,
    },
    error::{AppError, AppResult, ErrorCode},
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use ts_rs::TS;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Catalog {
    pub servers: Vec<ServerView>,
    pub groups: Vec<ServerGroup>,
    pub tags: Vec<ServerTag>,
}

#[derive(Debug, Deserialize, TS)]
#[serde(tag = "action", rename_all = "camelCase")]
#[ts(export)]
pub enum SecretUpdate {
    Keep,
    Set { secret: Secret },
    Clear,
}

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SavedServer {
    pub server: ServerView,
    /// The profile was saved but its secret wasn't, for example when the vault is locked.
    pub credential_error: Option<AppError>,
}

pub struct CatalogService {
    pub servers: Arc<dyn ServerRepository>,
    pub groups: Arc<dyn GroupRepository>,
    pub tags: Arc<dyn TagRepository>,
    pub trust: Arc<dyn HostTrustRepository>,
    pub credentials: Arc<CredentialService>,
}

impl CatalogService {
    pub async fn load(&self) -> AppResult<Catalog> {
        Ok(Catalog {
            servers: self
                .servers
                .list()
                .await?
                .into_iter()
                .map(Into::into)
                .collect(),
            groups: self.groups.list().await?,
            tags: self.tags.list().await?,
        })
    }

    pub async fn create_server(
        &self,
        input: ServerInput,
        secret: SecretUpdate,
    ) -> AppResult<SavedServer> {
        let now = now_ms();
        let server = profile(ServerId::new(), input.validated()?, None, now, now);
        self.servers.insert(&server).await?;
        self.finish_save(server, secret).await
    }

    pub async fn update_server(
        &self,
        id: ServerId,
        input: ServerInput,
        secret: SecretUpdate,
    ) -> AppResult<SavedServer> {
        let input = input.validated()?;
        let old = self.servers.get(id).await?;
        // A saved secret belongs to one login method: a password is no use as a passphrase.
        let secret = match secret {
            SecretUpdate::Keep if old.auth_method != input.auth_method => SecretUpdate::Clear,
            other => other,
        };
        let server = profile(id, input, old.credential_ref, old.created_at, now_ms());
        self.servers.update(&server).await?;
        self.finish_save(server, secret).await
    }

    async fn finish_save(
        &self,
        server: ServerProfile,
        secret: SecretUpdate,
    ) -> AppResult<SavedServer> {
        let old = server.credential_ref.as_deref();
        let stored = match &secret {
            SecretUpdate::Keep => Ok(()),
            SecretUpdate::Clear => self.credentials.clear(server.id, old).await,
            SecretUpdate::Set { secret } => self.credentials.replace(server.id, old, secret).await,
        };
        Ok(SavedServer {
            server: self.servers.get(server.id).await?.into(),
            credential_error: stored.err(),
        })
    }

    pub async fn delete_server(&self, id: ServerId) -> AppResult<()> {
        let server = self.servers.get(id).await?;
        self.servers.delete(id).await?;
        if let Some(reference) = server.credential_ref {
            self.credentials.discard(&reference).await;
        }
        Ok(())
    }

    pub async fn save_group(
        &self,
        id: Option<GroupId>,
        name: String,
        parent_id: Option<GroupId>,
        sort_order: i32,
    ) -> AppResult<ServerGroup> {
        let groups = self.groups.list().await?;
        if id.is_some_and(|id| groups.iter().all(|group| group.id != id)) {
            return Err(AppError::not_found("folder"));
        }
        let id = id.unwrap_or_else(GroupId::new);
        check_group_parent(&groups, id, parent_id)?;
        let group = ServerGroup {
            id,
            name: required_text("Folder name", &name, 80)?,
            parent_id,
            sort_order,
        };
        self.groups.save(&group).await?;
        Ok(group)
    }

    /// Servers inside move to the top level. A folder with subfolders has to be emptied first.
    pub async fn delete_group(&self, id: GroupId) -> AppResult<()> {
        if self
            .groups
            .list()
            .await?
            .iter()
            .any(|group| group.parent_id == Some(id))
        {
            return Err(AppError::new(
                ErrorCode::Conflict,
                "Move or delete the folders inside this one first.",
            ));
        }
        self.groups.delete(id).await
    }

    pub async fn save_tag(
        &self,
        id: Option<TagId>,
        name: String,
        color: Option<String>,
    ) -> AppResult<ServerTag> {
        let name = required_text("Tag name", &name, 40)?;
        validate_tag_color(color.as_deref())?;
        let tag = ServerTag {
            id: id.unwrap_or_else(TagId::new),
            name,
            color,
        };
        self.tags.save(&tag).await?;
        Ok(tag)
    }

    pub async fn delete_tag(&self, id: TagId) -> AppResult<()> {
        self.tags.delete(id).await
    }

    pub async fn trusted_hosts(&self) -> AppResult<Vec<HostTrustView>> {
        Ok(self
            .trust
            .list()
            .await?
            .into_iter()
            .map(Into::into)
            .collect())
    }

    pub async fn revoke_trusted_host(&self, id: TrustRecordId) -> AppResult<()> {
        self.trust.revoke(id).await
    }

    /// Whether the OS vault can be used right now.
    pub async fn check_vault(&self) -> AppResult<()> {
        self.credentials.check().await
    }

    pub async fn delete_trusted_host(&self, id: TrustRecordId) -> AppResult<()> {
        self.trust.delete(id).await
    }
}

fn profile(
    id: ServerId,
    input: ServerInput,
    credential_ref: Option<String>,
    created_at: i64,
    updated_at: i64,
) -> ServerProfile {
    ServerProfile {
        id,
        group_id: input.group_id,
        name: input.name,
        environment: input.environment,
        is_pinned: input.is_pinned,
        hostname: input.hostname,
        port: input.port,
        username: input.username,
        auth_method: input.auth_method,
        credential_ref,
        identity_path: input.identity_path,
        connect_timeout: input.connect_timeout,
        keepalive_interval: input.keepalive_interval,
        terminal_type: input.terminal_type,
        notes: input.notes,
        tag_ids: input.tag_ids,
        created_at,
        updated_at,
    }
}
