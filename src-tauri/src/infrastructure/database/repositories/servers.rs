use super::{get, parse, parse_optional, require_change};
use crate::{
    application::ports::{GroupRepository, ImportBatch, ServerRepository, TagRepository},
    domain::{
        ids::{GroupId, ServerId, TagId, VpnId},
        now_ms,
        server::{
            AuthMethod, DeletedGroup, DeletedTag, Environment, ServerGroup, ServerPlace,
            ServerProfile, ServerTag,
        },
    },
    error::{AppError, AppResult},
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use sqlx::{Executor, Sqlite, SqlitePool, Transaction, sqlite::SqliteRow};
use std::collections::HashMap;

pub struct SqliteServers(pub SqlitePool);

fn server(row: &SqliteRow, tag_ids: Vec<TagId>) -> AppResult<ServerProfile> {
    Ok(ServerProfile {
        id: parse(row, "id", |id| ServerId::parse(id).ok())?,
        group_id: parse_optional(row, "group_id", |id| GroupId::parse(id).ok())?,
        name: get(row, "name")?,
        environment: parse(row, "environment", Environment::parse)?,
        is_pinned: get(row, "is_pinned")?,
        keeps_work: get(row, "keeps_work")?,
        hostname: get(row, "hostname")?,
        port: get(row, "port")?,
        username: get(row, "username")?,
        auth_method: parse(row, "auth_method", AuthMethod::parse)?,
        credential_ref: get(row, "credential_ref")?,
        identity_path: get(row, "identity_ref")?,
        jump_server_id: parse_optional(row, "jump_server_id", |id| ServerId::parse(id).ok())?,
        vpn_id: parse_optional(row, "vpn_id", |id| VpnId::parse(id).ok())?,
        connect_timeout: get(row, "connect_timeout")?,
        keepalive_interval: get(row, "keepalive_interval")?,
        terminal_type: get(row, "terminal_type")?,
        notes: get(row, "notes")?,
        tag_ids,
        created_at: get(row, "created_at")?,
        updated_at: get(row, "updated_at")?,
    })
}

async fn assign_tags(tx: &mut Transaction<'_, Sqlite>, server: &ServerProfile) -> AppResult<()> {
    for tag in &server.tag_ids {
        sqlx::query("INSERT INTO server_tag_assignments (server_id, tag_id) VALUES (?, ?)")
            .bind(server.id.to_string())
            .bind(tag.to_string())
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
    }
    Ok(())
}

pub(super) async fn insert_server(
    tx: &mut Transaction<'_, Sqlite>,
    server: &ServerProfile,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO servers (id, group_id, name, environment, is_pinned, hostname, port, username, auth_method, credential_ref,
            identity_ref, connect_timeout, keepalive_interval, terminal_type, notes, created_at, updated_at, jump_server_id, keeps_work, vpn_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(server.id.to_string())
    .bind(server.group_id.map(|id| id.to_string()))
    .bind(&server.name)
    .bind(server.environment.as_str())
    .bind(server.is_pinned)
    .bind(&server.hostname)
    .bind(server.port)
    .bind(&server.username)
    .bind(server.auth_method.as_str())
    .bind(&server.credential_ref)
    .bind(&server.identity_path)
    .bind(server.connect_timeout)
    .bind(server.keepalive_interval)
    .bind(&server.terminal_type)
    .bind(&server.notes)
    .bind(server.created_at)
    .bind(server.updated_at)
    .bind(server.jump_server_id.map(|id| id.to_string()))
    .bind(server.keeps_work)
    .bind(server.vpn_id.map(|id| id.to_string()))
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    assign_tags(tx, server).await
}

/// Leaves `credential_ref` alone.
pub(super) async fn update_server(
    tx: &mut Transaction<'_, Sqlite>,
    server: &ServerProfile,
) -> AppResult<()> {
    let result = sqlx::query(
        "UPDATE servers SET group_id = ?, name = ?, environment = ?, is_pinned = ?, hostname = ?, port = ?, username = ?, auth_method = ?,
            identity_ref = ?, connect_timeout = ?, keepalive_interval = ?, terminal_type = ?, notes = ?,
            updated_at = ?, jump_server_id = ?, keeps_work = ?, vpn_id = ?
         WHERE id = ?",
    )
    .bind(server.group_id.map(|id| id.to_string()))
    .bind(&server.name)
    .bind(server.environment.as_str())
    .bind(server.is_pinned)
    .bind(&server.hostname)
    .bind(server.port)
    .bind(&server.username)
    .bind(server.auth_method.as_str())
    .bind(&server.identity_path)
    .bind(server.connect_timeout)
    .bind(server.keepalive_interval)
    .bind(&server.terminal_type)
    .bind(&server.notes)
    .bind(server.updated_at)
    .bind(server.jump_server_id.map(|id| id.to_string()))
    .bind(server.keeps_work)
    .bind(server.vpn_id.map(|id| id.to_string()))
    .bind(server.id.to_string())
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    require_change(&result, "server")?;
    sqlx::query("DELETE FROM server_tag_assignments WHERE server_id = ?")
        .bind(server.id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    assign_tags(tx, server).await
}

#[async_trait]
impl ServerRepository for SqliteServers {
    async fn list(&self) -> AppResult<Vec<ServerProfile>> {
        let mut tags: HashMap<String, Vec<TagId>> = HashMap::new();
        let assignments =
            sqlx::query("SELECT server_id, tag_id FROM server_tag_assignments ORDER BY tag_id")
                .fetch_all(&self.0)
                .await
                .map_err(db_error)?;
        for row in &assignments {
            tags.entry(get(row, "server_id")?)
                .or_default()
                .push(parse(row, "tag_id", |id| TagId::parse(id).ok())?);
        }
        let rows = sqlx::query("SELECT * FROM servers ORDER BY name COLLATE NOCASE, id")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                server(
                    row,
                    tags.remove(get::<&str>(row, "id")?).unwrap_or_default(),
                )
            })
            .collect()
    }

    async fn get(&self, id: ServerId) -> AppResult<ServerProfile> {
        let row = sqlx::query("SELECT * FROM servers WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.0)
            .await
            .map_err(db_error)?
            .ok_or_else(|| AppError::not_found("server"))?;
        let tags = sqlx::query(
            "SELECT tag_id FROM server_tag_assignments WHERE server_id = ? ORDER BY tag_id",
        )
        .bind(id.to_string())
        .fetch_all(&self.0)
        .await
        .map_err(db_error)?;
        let tags = tags
            .iter()
            .map(|row| parse(row, "tag_id", |id| TagId::parse(id).ok()));
        server(&row, tags.collect::<AppResult<_>>()?)
    }

    async fn insert(&self, server: &ServerProfile) -> AppResult<()> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        insert_server(&mut tx, server).await?;
        tx.commit().await.map_err(db_error)
    }

    async fn import(&self, batch: &ImportBatch) -> AppResult<()> {
        super::automation::import(&self.0, batch).await
    }

    /// Leaves `credential_ref` alone; only `set_credential_ref` changes it.
    async fn update(&self, server: &ServerProfile) -> AppResult<()> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        update_server(&mut tx, server).await?;
        tx.commit().await.map_err(db_error)
    }

    async fn set_credential_ref(&self, id: ServerId, reference: Option<&str>) -> AppResult<()> {
        let result =
            sqlx::query("UPDATE servers SET credential_ref = ?, updated_at = ? WHERE id = ?")
                .bind(reference)
                .bind(now_ms())
                .bind(id.to_string())
                .execute(&self.0)
                .await
                .map_err(db_error)?;
        require_change(&result, "server")
    }

    async fn delete(&self, id: ServerId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM servers WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "server")
    }

    async fn place(&self, places: &[ServerPlace]) -> AppResult<()> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        for place in places {
            set_group(&mut tx, place.server_id, place.group_id).await?;
        }
        tx.commit().await.map_err(db_error)
    }
}

async fn set_group(
    tx: &mut Transaction<'_, Sqlite>,
    server: ServerId,
    group: Option<GroupId>,
) -> AppResult<()> {
    sqlx::query("UPDATE servers SET group_id = ?, updated_at = ? WHERE id = ?")
        .bind(group.map(|id| id.to_string()))
        .bind(now_ms())
        .bind(server.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    Ok(())
}

fn server_ids(rows: &[SqliteRow]) -> AppResult<Vec<ServerId>> {
    rows.iter()
        .map(|row| parse(row, "id", |id| ServerId::parse(id).ok()))
        .collect()
}

pub struct SqliteGroups(pub SqlitePool);

#[async_trait]
impl GroupRepository for SqliteGroups {
    async fn list(&self) -> AppResult<Vec<ServerGroup>> {
        let rows =
            sqlx::query("SELECT * FROM server_groups ORDER BY sort_order, name COLLATE NOCASE, id")
                .fetch_all(&self.0)
                .await
                .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(ServerGroup {
                    id: parse(row, "id", |id| GroupId::parse(id).ok())?,
                    name: get(row, "name")?,
                    parent_id: parse_optional(row, "parent_id", |id| GroupId::parse(id).ok())?,
                    sort_order: get(row, "sort_order")?,
                })
            })
            .collect()
    }

    async fn save(&self, group: &ServerGroup) -> AppResult<()> {
        write_group(&self.0, group).await
    }

    async fn delete(
        &self,
        group: &ServerGroup,
        subgroups: &[ServerGroup],
    ) -> AppResult<Vec<ServerId>> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        for subgroup in subgroups {
            write_group(&mut *tx, subgroup).await?;
        }
        let rows = sqlx::query("SELECT id FROM servers WHERE group_id = ?")
            .bind(group.id.to_string())
            .fetch_all(&mut *tx)
            .await
            .map_err(db_error)?;
        let servers = server_ids(&rows)?;
        for server in &servers {
            set_group(&mut tx, *server, group.parent_id).await?;
        }
        let result = sqlx::query("DELETE FROM server_groups WHERE id = ?")
            .bind(group.id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        require_change(&result, "group")?;
        tx.commit().await.map_err(db_error)?;
        Ok(servers)
    }

    async fn restore(&self, deleted: &DeletedGroup) -> AppResult<()> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        write_group(&mut *tx, &deleted.group).await?;
        for subgroup in &deleted.subgroups {
            write_group(&mut *tx, subgroup).await?;
        }
        for server in &deleted.server_ids {
            set_group(&mut tx, *server, Some(deleted.group.id)).await?;
        }
        tx.commit().await.map_err(db_error)
    }
}

pub(super) async fn write_group(
    executor: impl Executor<'_, Database = Sqlite>,
    group: &ServerGroup,
) -> AppResult<()> {
    let now = now_ms();
    sqlx::query(
        "INSERT INTO server_groups (id, name, parent_id, sort_order, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, parent_id = excluded.parent_id,
            sort_order = excluded.sort_order, updated_at = excluded.updated_at",
    )
    .bind(group.id.to_string())
    .bind(&group.name)
    .bind(group.parent_id.map(|id| id.to_string()))
    .bind(group.sort_order)
    .bind(now)
    .bind(now)
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}

pub struct SqliteTags(pub SqlitePool);

#[async_trait]
impl TagRepository for SqliteTags {
    async fn list(&self) -> AppResult<Vec<ServerTag>> {
        let rows = sqlx::query("SELECT * FROM server_tags ORDER BY name, id")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(ServerTag {
                    id: parse(row, "id", |id| TagId::parse(id).ok())?,
                    name: get(row, "name")?,
                    color: get(row, "color")?,
                })
            })
            .collect()
    }

    async fn save(&self, tag: &ServerTag) -> AppResult<()> {
        write_tag(&self.0, tag).await
    }

    async fn delete(&self, id: TagId) -> AppResult<Vec<ServerId>> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        let rows =
            sqlx::query("SELECT server_id AS id FROM server_tag_assignments WHERE tag_id = ?")
                .bind(id.to_string())
                .fetch_all(&mut *tx)
                .await
                .map_err(db_error)?;
        let result = sqlx::query("DELETE FROM server_tags WHERE id = ?")
            .bind(id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db_error)?;
        require_change(&result, "tag")?;
        tx.commit().await.map_err(db_error)?;
        server_ids(&rows)
    }

    async fn restore(&self, deleted: &DeletedTag) -> AppResult<()> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        write_tag(&mut *tx, &deleted.tag).await?;
        for server in &deleted.server_ids {
            set_tag(&mut tx, *server, deleted.tag.id, true).await?;
        }
        tx.commit().await.map_err(db_error)
    }

    async fn assign(&self, id: TagId, servers: &[ServerId], on: bool) -> AppResult<()> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        for server in servers {
            set_tag(&mut tx, *server, id, on).await?;
        }
        tx.commit().await.map_err(db_error)
    }
}

pub(super) async fn write_tag(
    executor: impl Executor<'_, Database = Sqlite>,
    tag: &ServerTag,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO server_tags (id, name, color, created_at) VALUES (?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, color = excluded.color",
    )
    .bind(tag.id.to_string())
    .bind(&tag.name)
    .bind(&tag.color)
    .bind(now_ms())
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}

/// Skips a server that no longer exists.
async fn set_tag(
    tx: &mut Transaction<'_, Sqlite>,
    server: ServerId,
    tag: TagId,
    on: bool,
) -> AppResult<()> {
    let sql = if on {
        "INSERT OR IGNORE INTO server_tag_assignments (tag_id, server_id)
         SELECT ?, id FROM servers WHERE id = ?"
    } else {
        "DELETE FROM server_tag_assignments WHERE tag_id = ? AND server_id = ?"
    };
    sqlx::query(sql)
        .bind(tag.to_string())
        .bind(server.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    Ok(())
}
