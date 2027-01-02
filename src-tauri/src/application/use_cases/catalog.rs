//! Servers, groups and tags.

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
        let (id, input) = (ServerId::new(), input.validated()?);
        self.check_jump(id, input.jump_server_id).await?;
        let server = profile(id, input, None, now, now);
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
        self.check_jump(id, input.jump_server_id).await?;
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

    async fn check_jump(&self, id: ServerId, jump: Option<ServerId>) -> AppResult<()> {
        if jump.is_none() {
            return Ok(());
        }
        let servers = self.servers.list().await?;
        check_jumps(id, jump, |jump| {
            let found = servers.iter().find(|server| server.id == jump);
            Ok(found
                .ok_or_else(|| AppError::not_found("jump server"))?
                .jump_server_id)
        })
    }

    /// Not while others are reached through it: they would silently be tried directly.
    pub async fn delete_server(&self, id: ServerId) -> AppResult<()> {
        let server = self.servers.get(id).await?;
        let servers = self.servers.list().await?;
        if let Some(other) = servers
            .iter()
            .find(|other| other.jump_server_id == Some(id))
        {
            return Err(AppError::new(
                ErrorCode::Conflict,
                format!("{} is reached through this server.", other.name),
            ));
        }
        let mut references = self.credentials.answer_refs(id).await?;
        references.extend(server.credential_ref);
        self.servers.delete(id).await?;
        for reference in references {
            self.credentials.discard(&reference).await;
        }
        Ok(())
    }

    pub async fn place_servers(&self, places: Vec<ServerPlace>) -> AppResult<()> {
        self.servers.place(&places).await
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
            return Err(AppError::not_found("group"));
        }
        let group = ServerGroup {
            id: id.unwrap_or_else(GroupId::new),
            name: required_text("Group name", &name, GROUP_NAME_LENGTH)?,
            parent_id,
            sort_order,
        };
        check_group_parent(&groups, group.id, parent_id)?;
        check_group_name(&groups, &group)?;
        self.groups.save(&group).await?;
        Ok(group)
    }

    /// Never deletes a server: everything inside moves up to the parent, or to the top level.
    pub async fn delete_group(&self, id: GroupId) -> AppResult<DeletedGroup> {
        let mut groups = self.groups.list().await?;
        let position = groups
            .iter()
            .position(|group| group.id == id)
            .ok_or_else(|| AppError::not_found("group"))?;
        let group = groups.remove(position);
        let (subgroups, mut others): (Vec<_>, Vec<_>) = groups
            .into_iter()
            .partition(|other| other.parent_id == Some(id));
        let moved: Vec<ServerGroup> = subgroups
            .iter()
            .map(|subgroup| {
                let mut moved = subgroup.clone();
                moved.parent_id = group.parent_id;
                moved.name = free_group_name(&others, &moved);
                others.push(moved.clone());
                moved
            })
            .collect();
        let server_ids = self.groups.delete(&group, &moved).await?;
        Ok(DeletedGroup {
            group,
            subgroups,
            server_ids,
        })
    }

    /// Undoes `delete_group`, unless later changes stand in the way.
    pub async fn restore_group(&self, deleted: DeletedGroup) -> AppResult<()> {
        let restored = || std::iter::once(&deleted.group).chain(&deleted.subgroups);
        let mut groups = self.groups.list().await?;
        groups.retain(|group| restored().all(|other| other.id != group.id));
        groups.extend(restored().cloned());
        for group in restored() {
            required_text("Group name", &group.name, GROUP_NAME_LENGTH)?;
            check_group_parent(&groups, group.id, group.parent_id)?;
            check_group_name(&groups, group)?;
        }
        self.groups.restore(&deleted).await
    }

    pub async fn save_tag(
        &self,
        id: Option<TagId>,
        name: String,
        color: Option<String>,
    ) -> AppResult<ServerTag> {
        let tags = self.tags.list().await?;
        if id.is_some_and(|id| tags.iter().all(|tag| tag.id != id)) {
            return Err(AppError::not_found("tag"));
        }
        let tag = ServerTag {
            id: id.unwrap_or_else(TagId::new),
            name,
            color,
        }
        .validated(&tags)?;
        self.tags.save(&tag).await?;
        Ok(tag)
    }

    pub async fn delete_tag(&self, id: TagId) -> AppResult<DeletedTag> {
        let tag = self
            .tags
            .list()
            .await?
            .into_iter()
            .find(|tag| tag.id == id)
            .ok_or_else(|| AppError::not_found("tag"))?;
        let server_ids = self.tags.delete(id).await?;
        Ok(DeletedTag { tag, server_ids })
    }

    /// Undoes `delete_tag`.
    pub async fn restore_tag(&self, mut deleted: DeletedTag) -> AppResult<()> {
        deleted.tag = deleted.tag.validated(&self.tags.list().await?)?;
        self.tags.restore(&deleted).await
    }

    pub async fn assign_tag(&self, id: TagId, servers: &[ServerId], on: bool) -> AppResult<()> {
        self.tags.assign(id, servers, on).await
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

pub(super) fn profile(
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
        keeps_work: input.keeps_work,
        hostname: input.hostname,
        port: input.port,
        username: input.username,
        auth_method: input.auth_method,
        credential_ref,
        identity_path: input.identity_path,
        jump_server_id: input.jump_server_id,
        vpn_id: input.vpn_id,
        connect_timeout: input.connect_timeout,
        keepalive_interval: input.keepalive_interval,
        terminal_type: input.terminal_type,
        notes: input.notes,
        tag_ids: input.tag_ids,
        created_at,
        updated_at,
    }
}
