use super::{get, parse, require_change};
use crate::{
    application::ports::DestinationRepository,
    domain::{
        destination::*,
        ids::{DestinationId, VpnId},
        now_ms,
    },
    error::AppResult,
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use sqlx::{Executor, Sqlite, SqlitePool, sqlite::SqliteRow};

pub struct SqliteDestinations(pub SqlitePool);

fn destination(row: &SqliteRow) -> AppResult<Destination> {
    Ok(Destination {
        id: parse(row, "id", |id| DestinationId::parse(id).ok())?,
        content: DestinationInput {
            name: get(row, "name")?,
            kind: parse(row, "kind", DestinationKind::parse)?,
            host: get(row, "host")?,
            port: get(row, "port")?,
            url: get(row, "url")?,
            vpn_id: parse(row, "vpn_id", |id| VpnId::parse(id).ok())?,
            local_port: get(row, "local_port")?,
        },
    })
}

pub(super) async fn write_destination(
    executor: impl Executor<'_, Database = Sqlite>,
    destination: &Destination,
) -> AppResult<()> {
    let (now, content) = (now_ms(), &destination.content);
    sqlx::query(
        "INSERT INTO destinations (id, name, kind, host, port, url, vpn_id, local_port,
            created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, kind = excluded.kind,
            host = excluded.host, port = excluded.port, url = excluded.url,
            vpn_id = excluded.vpn_id, local_port = excluded.local_port,
            updated_at = excluded.updated_at",
    )
    .bind(destination.id.to_string())
    .bind(&content.name)
    .bind(content.kind.as_str())
    .bind(&content.host)
    .bind(content.port)
    .bind(&content.url)
    .bind(content.vpn_id.to_string())
    .bind(content.local_port)
    .bind(now)
    .bind(now)
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}

#[async_trait]
impl DestinationRepository for SqliteDestinations {
    async fn list(&self) -> AppResult<Vec<Destination>> {
        let rows = sqlx::query("SELECT * FROM destinations ORDER BY created_at, rowid")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter().map(destination).collect()
    }

    async fn save(&self, destination: &Destination) -> AppResult<()> {
        write_destination(&self.0, destination).await
    }

    async fn delete(&self, id: DestinationId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM destinations WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "destination")
    }

    async fn browser_port(&self, vpn: VpnId) -> AppResult<Option<u16>> {
        sqlx::query_scalar("SELECT port FROM vpn_browser_ports WHERE vpn_id = ?")
            .bind(vpn.to_string())
            .fetch_optional(&self.0)
            .await
            .map_err(db_error)
    }

    async fn set_browser_port(&self, vpn: VpnId, port: u16) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO vpn_browser_ports (vpn_id, port) VALUES (?, ?)
             ON CONFLICT (vpn_id) DO UPDATE SET port = excluded.port",
        )
        .bind(vpn.to_string())
        .bind(port)
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }
}
