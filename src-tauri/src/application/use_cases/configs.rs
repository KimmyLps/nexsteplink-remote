//! Compares the config of one app in two environments. Reads only.

use super::rancher::RancherService;
use crate::{
    application::ports::ConfigRepository,
    domain::{
        config::*,
        ids::ReleaseAppId,
        rancher::{WorkloadKey, read},
        release::DeployTarget,
        server::Environment,
    },
    error::{AppError, AppResult, ErrorCode},
};
use futures_util::future::try_join_all;
use std::sync::Arc;

pub struct ConfigService {
    pub rancher: Arc<RancherService>,
    pub repository: Arc<dyn ConfigRepository>,
}

struct Read {
    object: ConfigObject,
    stored: StoredBySource,
    is_production: bool,
}

fn place(target: &DeployTarget) -> String {
    place_of(&target.workload, target.container.as_deref())
}

impl ConfigService {
    async fn read(&self, target: &DeployTarget) -> AppResult<Read> {
        let key = target.workload.clone().validated()?;
        let object: ConfigObject = read(&self.rancher.workload_json(&key).await?)?;
        let sources = object.sources(target.container.as_deref());
        let found = try_join_all(sources.into_iter().map(|source| {
            let key = &key;
            async move {
                let stored = match &source {
                    ConfigSource::ConfigMap { name } => self.stored(key, "configmaps", name).await,
                    ConfigSource::Secret { name } => self.stored(key, "secrets", name).await,
                    ConfigSource::Workload => Ok(Stored::Missing),
                }?;
                Ok::<_, AppError>((source, stored))
            }
        }))
        .await?;
        let environment = self.rancher.environment(&key).await?;
        Ok(Read {
            object,
            stored: found.into_iter().collect(),
            is_production: environment.is_none_or(|one| one == Environment::Production),
        })
    }

    async fn stored(&self, key: &WorkloadKey, kind: &str, name: &str) -> AppResult<Stored> {
        match self.rancher.stored_values(key, kind, name).await {
            Ok(values) => Ok(Stored::Values(values)),
            Err(error) if error.code == ErrorCode::NotFound => Ok(Stored::Missing),
            Err(error) if error.code == ErrorCode::RancherForbidden => Ok(Stored::Unreadable),
            Err(error) => Err(error),
        }
    }

    pub async fn compare(
        &self,
        app: ReleaseAppId,
        left: DeployTarget,
        right: DeployTarget,
    ) -> AppResult<ConfigComparison> {
        let (first, second, kept) = tokio::try_join!(
            self.read(&left),
            self.read(&right),
            self.repository.kept(app),
        )?;
        let side = |target: &DeployTarget, read: &Read| -> Vec<String> {
            let is_hidden = |stored: &Stored| matches!(stored, Stored::Unreadable);
            let hidden = read.stored.values().any(is_hidden);
            hidden
                .then(|| target.workload.namespace.clone())
                .into_iter()
                .collect()
        };
        let mut unreadable = side(&left, &first);
        unreadable.extend(side(&right, &second));
        unreadable.dedup();
        let of = |target, read| {
            let DeployTarget { container, .. }: &DeployTarget = target;
            let Read {
                object,
                stored,
                is_production,
            }: &Read = read;
            ConfigSide {
                place: place(target),
                object,
                container: container.as_deref(),
                stored,
                is_production: *is_production,
            }
        };
        let rows = compare(&of(&left, &first), &of(&right, &second), &kept);
        Ok(ConfigComparison { rows, unreadable })
    }

    /// Remembers that a difference is fine for as long as its mark stays, or forgets it.
    pub async fn keep(
        &self,
        app: ReleaseAppId,
        left: &DeployTarget,
        right: &DeployTarget,
        row: String,
        mark: Option<String>,
    ) -> AppResult<()> {
        if row.len() > 2000 || mark.as_ref().is_some_and(|mark| mark.len() > 40) {
            return Err(AppError::validation("This name can't be remembered."));
        }
        let place = pair_of(&place(left), &place(right));
        match mark {
            Some(mark) => {
                let kept = KeptConfig { place, row, mark };
                self.repository.keep(app, &kept).await
            }
            None => self.repository.forget(app, &place, &row).await,
        }
    }
}
