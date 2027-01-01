use super::{get, parse, require_change};
use crate::{
    application::ports::{
        ImportBatch, LeftWorkRepository, OnConnectRepository, SyncPairRepository, TunnelRepository,
    },
    domain::{
        ids::{ServerId, SyncPairId, TunnelId},
        now_ms,
        on_connect::OnConnect,
        sync::{SyncPair, SyncPairInput},
        transfer::TransferDirection,
        tunnel::{Tunnel, TunnelInput, TunnelKind, TunnelRoute, TunnelTarget},
    },
    error::{AppError, AppResult},
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use sqlx::{Executor, Sqlite, SqlitePool, sqlite::SqliteRow};

fn texts(row: &SqliteRow, column: &'static str) -> AppResult<Vec<String>> {
    parse(row, column, |json| serde_json::from_str(json).ok())
}

fn json(texts: &[String]) -> AppResult<String> {
    serde_json::to_string(texts).map_err(|_| AppError::internal())
}

pub struct SqliteOnConnect(pub SqlitePool);

pub(super) async fn save_on_connect(
    executor: impl Executor<'_, Database = Sqlite>,
    value: &OnConnect,
) -> AppResult<()> {
    let now = now_ms();
    sqlx::query(
        "INSERT INTO server_on_connect
            (server_id, commands_json, after_reconnect, in_splits, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (server_id) DO UPDATE SET commands_json = excluded.commands_json,
            after_reconnect = excluded.after_reconnect, in_splits = excluded.in_splits,
            updated_at = excluded.updated_at",
    )
    .bind(value.server_id.to_string())
    .bind(json(&value.commands)?)
    .bind(value.after_reconnect)
    .bind(value.in_splits)
    .bind(now)
    .bind(now)
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}

#[async_trait]
impl OnConnectRepository for SqliteOnConnect {
    async fn list(&self) -> AppResult<Vec<OnConnect>> {
        let rows = sqlx::query("SELECT * FROM server_on_connect")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(OnConnect {
                    server_id: parse(row, "server_id", |id| ServerId::parse(id).ok())?,
                    commands: texts(row, "commands_json")?,
                    after_reconnect: get(row, "after_reconnect")?,
                    in_splits: get(row, "in_splits")?,
                })
            })
            .collect()
    }

    async fn save(&self, value: &OnConnect) -> AppResult<()> {
        save_on_connect(&self.0, value).await
    }
}

pub struct SqliteTunnels(pub SqlitePool);

fn tunnel(row: &SqliteRow) -> AppResult<Tunnel> {
    let target = get::<Option<String>>(row, "target_host")?
        .zip(get::<Option<u16>>(row, "target_port")?)
        .map(|(host, port)| TunnelTarget { host, port });
    Ok(Tunnel {
        id: parse(row, "id", |id| TunnelId::parse(id).ok())?,
        content: TunnelInput {
            server_id: parse(row, "server_id", |id| ServerId::parse(id).ok())?,
            route: TunnelRoute {
                name: get(row, "name")?,
                kind: parse(row, "kind", TunnelKind::parse)?,
                listen_port: get(row, "listen_port")?,
                target,
            },
            start_with_app: get(row, "start_with_app")?,
        },
    })
}

pub(super) async fn save_tunnel(
    executor: impl Executor<'_, Database = Sqlite>,
    tunnel: &Tunnel,
) -> AppResult<()> {
    let (now, content) = (now_ms(), &tunnel.content);
    let target = content.route.target.as_ref();
    sqlx::query(
        "INSERT INTO tunnels (id, server_id, name, kind, listen_port, target_host, target_port,
            start_with_app, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET server_id = excluded.server_id, name = excluded.name,
            kind = excluded.kind, listen_port = excluded.listen_port,
            target_host = excluded.target_host, target_port = excluded.target_port,
            start_with_app = excluded.start_with_app, updated_at = excluded.updated_at",
    )
    .bind(tunnel.id.to_string())
    .bind(content.server_id.to_string())
    .bind(&content.route.name)
    .bind(content.route.kind.as_str())
    .bind(content.route.listen_port)
    .bind(target.map(|target| &target.host))
    .bind(target.map(|target| target.port))
    .bind(content.start_with_app)
    .bind(now)
    .bind(now)
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}

#[async_trait]
impl TunnelRepository for SqliteTunnels {
    async fn list(&self) -> AppResult<Vec<Tunnel>> {
        let rows = sqlx::query("SELECT * FROM tunnels ORDER BY name COLLATE NOCASE, id")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter().map(tunnel).collect()
    }

    async fn get(&self, id: TunnelId) -> AppResult<Tunnel> {
        let row = sqlx::query("SELECT * FROM tunnels WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.0)
            .await
            .map_err(db_error)?;
        tunnel(&row.ok_or_else(|| AppError::not_found("tunnel"))?)
    }

    async fn save(&self, tunnel: &Tunnel) -> AppResult<()> {
        save_tunnel(&self.0, tunnel).await
    }

    async fn delete(&self, id: TunnelId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM tunnels WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "tunnel")
    }
}

pub struct SqliteSyncPairs(pub SqlitePool);

fn sync_pair(row: &SqliteRow) -> AppResult<SyncPair> {
    Ok(SyncPair {
        id: parse(row, "id", |id| SyncPairId::parse(id).ok())?,
        content: SyncPairInput {
            server_id: parse(row, "server_id", |id| ServerId::parse(id).ok())?,
            name: get(row, "name")?,
            remote_path: get(row, "remote_path")?,
            direction: parse(row, "direction", TransferDirection::parse)?,
            excludes: texts(row, "excludes_json")?,
        },
        local_path: get(row, "local_path")?,
        last_synced_at: get(row, "last_synced_at")?,
    })
}

#[async_trait]
impl SyncPairRepository for SqliteSyncPairs {
    async fn list(&self) -> AppResult<Vec<SyncPair>> {
        let rows = sqlx::query("SELECT * FROM sync_pairs ORDER BY name COLLATE NOCASE, id")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter().map(sync_pair).collect()
    }

    async fn get(&self, id: SyncPairId) -> AppResult<SyncPair> {
        let row = sqlx::query("SELECT * FROM sync_pairs WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.0)
            .await
            .map_err(db_error)?;
        sync_pair(&row.ok_or_else(|| AppError::not_found("folder pair"))?)
    }

    async fn save(&self, pair: &SyncPair) -> AppResult<()> {
        save_sync_pair(&self.0, pair).await
    }

    async fn mark_synced(&self, id: SyncPairId, at: i64) -> AppResult<()> {
        sqlx::query("UPDATE sync_pairs SET last_synced_at = ? WHERE id = ?")
            .bind(at)
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn delete(&self, id: SyncPairId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM sync_pairs WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "folder pair")
    }
}

/// Writes everything chosen in an import, or nothing.
pub(super) async fn import(pool: &SqlitePool, batch: &ImportBatch) -> AppResult<()> {
    let mut tx = pool.begin().await.map_err(db_error)?;
    for group in &batch.groups {
        super::servers::write_group(&mut *tx, group).await?;
    }
    for server in &batch.servers {
        super::servers::insert_server(&mut tx, server).await?;
    }
    for value in &batch.on_connect {
        save_on_connect(&mut *tx, value).await?;
    }
    for tunnel in &batch.tunnels {
        save_tunnel(&mut *tx, tunnel).await?;
    }
    tx.commit().await.map_err(db_error)
}

pub(super) async fn save_sync_pair(
    executor: impl Executor<'_, Database = Sqlite>,
    pair: &SyncPair,
) -> AppResult<()> {
    let (now, content) = (now_ms(), &pair.content);
    sqlx::query(
        "INSERT INTO sync_pairs (id, server_id, name, local_path, remote_path, direction,
            excludes_json, last_synced_at, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET server_id = excluded.server_id, name = excluded.name,
            local_path = excluded.local_path, remote_path = excluded.remote_path,
            direction = excluded.direction, excludes_json = excluded.excludes_json,
            last_synced_at = excluded.last_synced_at, updated_at = excluded.updated_at",
    )
    .bind(pair.id.to_string())
    .bind(content.server_id.to_string())
    .bind(&content.name)
    .bind(&pair.local_path)
    .bind(&content.remote_path)
    .bind(content.direction.as_str())
    .bind(json(&content.excludes)?)
    .bind(pair.last_synced_at)
    .bind(now)
    .bind(now)
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}

pub struct SqliteLeftWork(pub SqlitePool);

#[async_trait]
impl LeftWorkRepository for SqliteLeftWork {
    async fn list(&self) -> AppResult<Vec<ServerId>> {
        let rows = sqlx::query("SELECT server_id FROM left_work")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| parse(row, "server_id", |id| ServerId::parse(id).ok()))
            .collect()
    }

    async fn mark(&self, server_id: ServerId, is_left: bool) -> AppResult<()> {
        // The server may have been deleted meanwhile.
        let query = if is_left {
            "INSERT INTO left_work (server_id) SELECT id FROM servers WHERE id = ? ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM left_work WHERE server_id = ?"
        };
        sqlx::query(query)
            .bind(server_id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        Ok(())
    }
}
