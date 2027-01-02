use super::{get, parse, parse_optional, require_change};
use crate::{
    application::ports::{LoginRepository, RancherRepository, ReleaseRepository},
    domain::{
        ids::*,
        login::SavedLogin,
        now_ms,
        rancher::{CertificateTrust, NamespaceMark, Rancher, RancherAddress},
        release::{Release, ReleaseApp, ReleaseOutcome, TagRule, Track},
        server::Environment,
    },
    error::{AppError, AppResult},
    infrastructure::database::db_error,
};
use async_trait::async_trait;
use serde::{Serialize, de::DeserializeOwned};
use sqlx::{Executor, Sqlite, SqlitePool, Transaction, sqlite::SqliteRow};

fn json(value: &impl Serialize) -> AppResult<String> {
    serde_json::to_string(value).map_err(|_| AppError::internal())
}

fn from_json<T: DeserializeOwned>(row: &SqliteRow, column: &'static str) -> AppResult<T> {
    parse(row, column, |text| serde_json::from_str(text).ok())
}

pub struct SqliteRanchers(pub SqlitePool);

fn rancher(row: &SqliteRow) -> AppResult<Rancher> {
    let fingerprint: Option<String> = get(row, "trusted_fingerprint")?;
    let issuer: Option<Vec<u8>> = get(row, "trusted_issuer")?;
    Ok(Rancher {
        id: parse(row, "id", |id| RancherId::parse(id).ok())?,
        address: parse(row, "address", |text| RancherAddress::parse(text).ok())?,
        token_ref: get(row, "token_ref")?,
        token_expires_at: get(row, "token_expires_at")?,
        trust: fingerprint.map(|fingerprint| CertificateTrust {
            fingerprint,
            issuer,
        }),
        vpn_id: parse_optional(row, "vpn_id", |id| VpnId::parse(id).ok())?,
    })
}

#[async_trait]
impl RancherRepository for SqliteRanchers {
    async fn list(&self) -> AppResult<Vec<Rancher>> {
        let rows = sqlx::query("SELECT * FROM ranchers ORDER BY address")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter().map(rancher).collect()
    }

    async fn get(&self, id: RancherId) -> AppResult<Rancher> {
        let row = sqlx::query("SELECT * FROM ranchers WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.0)
            .await
            .map_err(db_error)?;
        rancher(&row.ok_or_else(|| AppError::not_found("Rancher"))?)
    }

    async fn save(&self, rancher: &Rancher) -> AppResult<()> {
        write_rancher(&self.0, rancher).await
    }

    async fn delete(&self, id: RancherId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM ranchers WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "Rancher")
    }

    async fn marks(&self, id: RancherId) -> AppResult<Vec<NamespaceMark>> {
        let rows = sqlx::query("SELECT * FROM namespace_environments WHERE rancher_id = ?")
            .bind(id.to_string())
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(NamespaceMark {
                    cluster: get(row, "cluster")?,
                    namespace: get(row, "namespace")?,
                    environment: parse(row, "environment", Environment::parse)?,
                })
            })
            .collect()
    }

    async fn mark(&self, id: RancherId, mark: &NamespaceMark) -> AppResult<()> {
        write_mark(&self.0, id, mark).await
    }
}

pub struct SqliteReleases(pub SqlitePool);

fn app(row: &SqliteRow) -> AppResult<ReleaseApp> {
    Ok(ReleaseApp {
        id: parse(row, "id", |id| ReleaseAppId::parse(id).ok())?,
        name: get(row, "name")?,
        server_id: parse_optional(row, "server_id", |id| ServerId::parse(id).ok())?,
        run_as: parse_optional(row, "run_as_json", |text| serde_json::from_str(text).ok())?,
        share_id: get(row, "share_id")?,
        tracks: Vec::new(),
        needs_review: get(row, "needs_review")?,
    })
}

fn track(row: &SqliteRow) -> AppResult<(ReleaseAppId, Track)> {
    let track = Track {
        id: parse(row, "id", |id| TrackId::parse(id).ok())?,
        name: get(row, "name")?,
        folder: get(row, "folder")?,
        branch: get(row, "branch")?,
        image: get(row, "image")?,
        tag_rule: parse(row, "tag_rule", TagRule::parse)?,
        compare_with: from_json(row, "compare_json")?,
        steps: from_json(row, "steps_json")?,
    };
    Ok((
        parse(row, "app_id", |id| ReleaseAppId::parse(id).ok())?,
        track,
    ))
}

fn release(row: &SqliteRow) -> AppResult<Release> {
    Ok(Release {
        id: parse(row, "id", |id| ReleaseId::parse(id).ok())?,
        track_id: parse(row, "track_id", |id| TrackId::parse(id).ok())?,
        tag: get(row, "tag")?,
        commit: get(row, "commit_id")?,
        outcome: parse(row, "outcome", ReleaseOutcome::parse)?,
        changes: from_json(row, "changes_json")?,
        released_at: get(row, "released_at")?,
    })
}

#[async_trait]
impl ReleaseRepository for SqliteReleases {
    async fn list(&self) -> AppResult<Vec<ReleaseApp>> {
        let mut read = self.0.begin().await.map_err(db_error)?;
        let apps = sqlx::query("SELECT * FROM release_apps ORDER BY name COLLATE NOCASE, id")
            .fetch_all(&mut *read)
            .await
            .map_err(db_error)?;
        let tracks = sqlx::query("SELECT * FROM release_tracks ORDER BY position")
            .fetch_all(&mut *read)
            .await
            .map_err(db_error)?;
        let mut apps = apps.iter().map(app).collect::<AppResult<Vec<_>>>()?;
        for row in &tracks {
            let (id, track) = track(row)?;
            if let Some(app) = apps.iter_mut().find(|app| app.id == id) {
                app.tracks.push(track);
            }
        }
        Ok(apps)
    }

    async fn get(&self, id: ReleaseAppId) -> AppResult<ReleaseApp> {
        let mut apps = self.list().await?.into_iter();
        apps.find(|app| app.id == id)
            .ok_or_else(|| AppError::not_found("release setup"))
    }

    async fn save(&self, app: &ReleaseApp) -> AppResult<()> {
        let mut tx = self.0.begin().await.map_err(db_error)?;
        write_app(&mut tx, app).await?;
        tx.commit().await.map_err(db_error)
    }

    async fn delete(&self, id: ReleaseAppId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM release_apps WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "release setup")
    }

    async fn releases(&self, id: TrackId, limit: u32) -> AppResult<Vec<Release>> {
        let rows = sqlx::query(
            "SELECT * FROM releases WHERE track_id = ? ORDER BY released_at DESC, rowid DESC
             LIMIT ?",
        )
        .bind(id.to_string())
        .bind(limit)
        .fetch_all(&self.0)
        .await
        .map_err(db_error)?;
        rows.iter().map(release).collect()
    }

    async fn save_release(&self, release: &Release) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO releases (id, track_id, tag, commit_id, outcome, changes_json, released_at)
             VALUES (?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET outcome = excluded.outcome,
                changes_json = excluded.changes_json",
        )
        .bind(release.id.to_string())
        .bind(release.track_id.to_string())
        .bind(&release.tag)
        .bind(&release.commit)
        .bind(release.outcome.as_str())
        .bind(json(&release.changes)?)
        .bind(release.released_at)
        .execute(&self.0)
        .await
        .map_err(db_error)?;
        Ok(())
    }
}

pub struct SqliteLogins(pub SqlitePool);

#[async_trait]
impl LoginRepository for SqliteLogins {
    async fn list(&self) -> AppResult<Vec<SavedLogin>> {
        let rows = sqlx::query("SELECT * FROM release_logins ORDER BY question, created_at")
            .fetch_all(&self.0)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|row| {
                Ok(SavedLogin {
                    id: parse(row, "id", |id| SavedLoginId::parse(id).ok())?,
                    server_id: parse(row, "server_id", |id| ServerId::parse(id).ok())?,
                    asker: get(row, "asker")?,
                    question: get(row, "question")?,
                    secret_ref: get(row, "secret_ref")?,
                })
            })
            .collect()
    }

    async fn save(&self, login: &SavedLogin) -> AppResult<()> {
        write_login(&self.0, login).await
    }

    async fn delete(&self, id: SavedLoginId) -> AppResult<()> {
        let result = sqlx::query("DELETE FROM release_logins WHERE id = ?")
            .bind(id.to_string())
            .execute(&self.0)
            .await
            .map_err(db_error)?;
        require_change(&result, "saved answer")
    }
}

pub(super) async fn write_rancher(
    executor: impl Executor<'_, Database = Sqlite>,
    rancher: &Rancher,
) -> AppResult<()> {
    let now = now_ms();
    let trust = rancher.trust.as_ref();
    sqlx::query(
        "INSERT INTO ranchers (id, address, token_ref, token_expires_at, trusted_fingerprint,
            trusted_issuer, created_at, updated_at, vpn_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET address = excluded.address,
            token_ref = excluded.token_ref, token_expires_at = excluded.token_expires_at,
            trusted_fingerprint = excluded.trusted_fingerprint,
            trusted_issuer = excluded.trusted_issuer, updated_at = excluded.updated_at,
            vpn_id = excluded.vpn_id",
    )
    .bind(rancher.id.to_string())
    .bind(rancher.address.as_str())
    .bind(&rancher.token_ref)
    .bind(&rancher.token_expires_at)
    .bind(trust.map(|trust| &trust.fingerprint))
    .bind(trust.and_then(|trust| trust.issuer.as_ref()))
    .bind(now)
    .bind(now)
    .bind(rancher.vpn_id.map(|id| id.to_string()))
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}

pub(super) async fn write_mark(
    executor: impl Executor<'_, Database = Sqlite>,
    id: RancherId,
    mark: &NamespaceMark,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO namespace_environments (rancher_id, cluster, namespace, environment)
         VALUES (?, ?, ?, ?)
         ON CONFLICT DO UPDATE SET environment = excluded.environment",
    )
    .bind(id.to_string())
    .bind(&mark.cluster)
    .bind(&mark.namespace)
    .bind(mark.environment.as_str())
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}

pub(super) async fn write_login(
    executor: impl Executor<'_, Database = Sqlite>,
    login: &SavedLogin,
) -> AppResult<()> {
    sqlx::query(
        "INSERT INTO release_logins (id, server_id, asker, question, secret_ref, created_at)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT (server_id, asker, question) DO UPDATE SET
            secret_ref = excluded.secret_ref, created_at = excluded.created_at",
    )
    .bind(login.id.to_string())
    .bind(login.server_id.to_string())
    .bind(&login.asker)
    .bind(&login.question)
    .bind(&login.secret_ref)
    .bind(now_ms())
    .execute(executor)
    .await
    .map_err(db_error)?;
    Ok(())
}

pub(super) async fn write_app(tx: &mut Transaction<'_, Sqlite>, app: &ReleaseApp) -> AppResult<()> {
    let now = now_ms();
    sqlx::query(
        "INSERT INTO release_apps (id, name, server_id, run_as_json, share_id, needs_review,
            created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, server_id = excluded.server_id,
            run_as_json = excluded.run_as_json, share_id = excluded.share_id,
            needs_review = excluded.needs_review, updated_at = excluded.updated_at",
    )
    .bind(app.id.to_string())
    .bind(&app.name)
    .bind(app.server_id.map(|id| id.to_string()))
    .bind(app.run_as.as_ref().map(json).transpose()?)
    .bind(&app.share_id)
    .bind(app.needs_review)
    .bind(now)
    .bind(now)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    let kept: Vec<_> = app
        .tracks
        .iter()
        .map(|track| track.id.to_string())
        .collect();
    sqlx::query(
        "DELETE FROM release_tracks
         WHERE app_id = ? AND id NOT IN (SELECT value FROM json_each(?))",
    )
    .bind(app.id.to_string())
    .bind(json(&kept)?)
    .execute(&mut **tx)
    .await
    .map_err(db_error)?;
    for (position, track) in app.tracks.iter().enumerate() {
        let result = sqlx::query(
            "INSERT INTO release_tracks (id, app_id, position, name, folder, branch, image,
                tag_rule, compare_json, steps_json)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (id) DO UPDATE SET position = excluded.position,
                name = excluded.name, folder = excluded.folder, branch = excluded.branch,
                image = excluded.image, tag_rule = excluded.tag_rule,
                compare_json = excluded.compare_json,
                steps_json = excluded.steps_json
             WHERE app_id = excluded.app_id",
        )
        .bind(track.id.to_string())
        .bind(app.id.to_string())
        .bind(position as i64)
        .bind(&track.name)
        .bind(&track.folder)
        .bind(&track.branch)
        .bind(&track.image)
        .bind(track.tag_rule.as_str())
        .bind(json(&track.compare_with)?)
        .bind(json(&track.steps)?)
        .execute(&mut **tx)
        .await
        .map_err(db_error)?;
        require_change(&result, "environment")?;
    }
    Ok(())
}
