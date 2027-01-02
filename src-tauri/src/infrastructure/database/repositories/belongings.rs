//! All of the user's own data at once, for moving to another computer.

use super::{
    automation::{save_on_connect, save_sync_pair, save_tunnel},
    destinations::write_destination,
    host_trust::write_trust,
    library::{put, write_snippet},
    logs::write_log_set,
    notes::write_chat,
    releases::{write_app, write_login, write_mark, write_rancher},
    servers::{insert_server, update_server, write_group, write_tag},
    vpns::write_vpn,
    *,
};
use crate::{
    application::ports::*,
    domain::{
        backup::{Added, Belongings, Look, RancherMark},
        host_trust::TrustStatus,
        server::ServerProfile,
    },
    error::AppResult,
};
use async_trait::async_trait;
use sqlx::{Sqlite, SqlitePool, Transaction};

pub struct SqliteBelongings(pub SqlitePool);

async fn remove(
    tx: &mut Transaction<'_, Sqlite>,
    sql: &'static str,
    ids: impl IntoIterator<Item = impl ToString>,
) -> AppResult<()> {
    for id in ids {
        sqlx::query(sql)
            .bind(id.to_string())
            .execute(&mut **tx)
            .await
            .map_err(db_error)?;
    }
    Ok(())
}

async fn remove_all(tx: &mut Transaction<'_, Sqlite>, added: &Added) -> AppResult<()> {
    for RancherMark { rancher_id, mark } in &added.marks {
        sqlx::query(
            "DELETE FROM namespace_environments
             WHERE rancher_id = ? AND cluster = ? AND namespace = ?",
        )
        .bind(rancher_id.to_string())
        .bind(&mark.cluster)
        .bind(&mark.namespace)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    }
    remove(tx, "DELETE FROM release_logins WHERE id = ?", &added.logins).await?;
    remove(
        tx,
        "DELETE FROM host_trust_records WHERE id = ?",
        &added.hosts,
    )
    .await?;
    remove(tx, "DELETE FROM chats WHERE id = ?", &added.chats).await?;
    remove(tx, "DELETE FROM log_sets WHERE id = ?", &added.log_sets).await?;
    remove(tx, "DELETE FROM sync_pairs WHERE id = ?", &added.sync_pairs).await?;
    remove(tx, "DELETE FROM tunnels WHERE id = ?", &added.tunnels).await?;
    remove(
        tx,
        "DELETE FROM command_snippets WHERE id = ?",
        &added.snippets,
    )
    .await?;
    remove(tx, "DELETE FROM release_apps WHERE id = ?", &added.apps).await?;
    remove(tx, "DELETE FROM ranchers WHERE id = ?", &added.ranchers).await?;
    let commands = "DELETE FROM server_on_connect WHERE server_id = ?";
    remove(tx, commands, &added.on_connect).await?;
    remove(tx, "DELETE FROM servers WHERE id = ?", &added.servers).await?;
    let destinations = "DELETE FROM destinations WHERE id = ?";
    remove(tx, destinations, &added.destinations).await?;
    remove(tx, "DELETE FROM vpns WHERE id = ?", &added.vpns).await?;
    remove(tx, "DELETE FROM server_tags WHERE id = ?", &added.tags).await?;
    // Children were added after their parents.
    let groups = added.groups.iter().rev();
    remove(tx, "DELETE FROM server_groups WHERE id = ?", groups).await
}

async fn write_server(tx: &mut Transaction<'_, Sqlite>, server: &ServerProfile) -> AppResult<()> {
    let set = sqlx::query("UPDATE servers SET credential_ref = ? WHERE id = ?")
        .bind(&server.credential_ref)
        .bind(server.id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
    if set.rows_affected() == 0 {
        insert_server(tx, server).await
    } else {
        update_server(tx, server).await
    }
}

#[async_trait]
impl BelongingsRepository for SqliteBelongings {
    async fn all(&self) -> AppResult<Belongings> {
        let pool = || self.0.clone();
        let ranchers = SqliteRanchers(pool());
        let all_ranchers = ranchers.list().await?;
        let mut marks = Vec::new();
        for rancher in &all_ranchers {
            let own = ranchers.marks(rancher.id).await?.into_iter();
            marks.extend(own.map(|mark| RancherMark {
                rancher_id: rancher.id,
                mark,
            }));
        }
        let settings = SqliteSettings(pool()).load().await?;
        let mut hosts = SqliteHostTrust(pool()).list().await?;
        hosts.retain(|one| one.status != TrustStatus::Pending);
        Ok(Belongings {
            groups: SqliteGroups(pool()).list().await?,
            tags: SqliteTags(pool()).list().await?,
            vpns: SqliteVpns(pool()).list().await?,
            destinations: SqliteDestinations(pool()).list().await?,
            servers: SqliteServers(pool()).list().await?,
            on_connect: SqliteOnConnect(pool()).list().await?,
            apps: SqliteReleases(pool()).list().await?,
            ranchers: all_ranchers,
            marks,
            snippets: SqliteSnippets(pool()).list().await?,
            tunnels: SqliteTunnels(pool()).list().await?,
            sync_pairs: SqliteSyncPairs(pool()).list().await?,
            log_sets: SqliteLogSets(pool()).list().await?,
            chats: SqliteNotes(pool()).chats().await?,
            look: Some(Look::of(&settings)),
            notify: Some(settings.notify),
            hosts,
            logins: SqliteLogins(pool()).list().await?,
        })
    }

    async fn change(&self, save: &Belongings, added: &Added) -> AppResult<()> {
        let mut transaction = self.0.begin().await.map_err(db_error)?;
        let tx = &mut transaction;
        remove_all(tx, added).await?;
        for group in &save.groups {
            write_group(&mut **tx, group).await?;
        }
        for tag in &save.tags {
            write_tag(&mut **tx, tag).await?;
        }
        for vpn in &save.vpns {
            write_vpn(&mut **tx, vpn).await?;
        }
        for destination in &save.destinations {
            write_destination(&mut **tx, destination).await?;
        }
        for server in &save.servers {
            write_server(tx, server).await?;
        }
        for value in &save.on_connect {
            save_on_connect(&mut **tx, value).await?;
        }
        for rancher in &save.ranchers {
            write_rancher(&mut **tx, rancher).await?;
        }
        for RancherMark { rancher_id, mark } in &save.marks {
            write_mark(&mut **tx, *rancher_id, mark).await?;
        }
        for app in &save.apps {
            write_app(tx, app).await?;
        }
        for snippet in &save.snippets {
            write_snippet(&mut **tx, snippet).await?;
        }
        for tunnel in &save.tunnels {
            save_tunnel(&mut **tx, tunnel).await?;
        }
        for pair in &save.sync_pairs {
            save_sync_pair(&mut **tx, pair).await?;
        }
        for set in &save.log_sets {
            write_log_set(&mut **tx, set).await?;
        }
        for chat in &save.chats {
            write_chat(&mut **tx, chat).await?;
        }
        for host in &save.hosts {
            write_trust(&mut **tx, host).await?;
        }
        for login in &save.logins {
            write_login(&mut **tx, login).await?;
        }
        if let Some(notify) = &save.notify {
            put(tx, "notify", notify).await?;
        }
        if let Some(look) = &save.look {
            put(tx, "appearance", &look.appearance).await?;
            put(tx, "terminal", &look.terminal).await?;
            put(tx, "connection", &look.connection).await?;
            put(tx, "history", &look.history).await?;
        }
        transaction.commit().await.map_err(db_error)
    }
}
