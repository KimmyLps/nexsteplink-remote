//! Keeps the vault and the database consistent, since no transaction covers both.

use crate::{
    application::ports::{CredentialStore, LoginRepository, ServerRepository},
    domain::{
        ids::{SavedLoginId, ServerId},
        login::{SavedLogin, SavedLoginView},
        secret::Secret,
    },
    error::{AppError, AppResult},
};
use std::sync::Arc;

pub struct CredentialService {
    vault: Arc<dyn CredentialStore>,
    servers: Arc<dyn ServerRepository>,
    logins: Arc<dyn LoginRepository>,
}

impl CredentialService {
    pub fn new(
        vault: Arc<dyn CredentialStore>,
        servers: Arc<dyn ServerRepository>,
        logins: Arc<dyn LoginRepository>,
    ) -> Self {
        Self {
            vault,
            servers,
            logins,
        }
    }

    /// Stores a new secret under a fresh reference, then retires the old one. The old secret
    /// stays usable until both steps have succeeded.
    pub async fn replace(&self, id: ServerId, old: Option<&str>, secret: &Secret) -> AppResult<()> {
        let reference = format!("server/{id}/{}", uuid::Uuid::new_v4());
        self.vault.put(&reference, secret).await?;
        if let Err(error) = self.servers.set_credential_ref(id, Some(&reference)).await {
            self.discard(&reference).await;
            return Err(error);
        }
        if let Some(old) = old {
            self.discard(old).await;
        }
        Ok(())
    }

    pub async fn clear(&self, id: ServerId, old: Option<&str>) -> AppResult<()> {
        if let Some(old) = old {
            self.servers.set_credential_ref(id, None).await?;
            self.discard(old).await;
        }
        Ok(())
    }

    /// Keeps a secret that doesn't belong to a server, and returns where.
    pub async fn keep(&self, owner: &str, secret: &Secret) -> AppResult<String> {
        let reference = format!("{owner}/{}", uuid::Uuid::new_v4());
        self.vault.put(&reference, secret).await?;
        Ok(reference)
    }

    pub async fn read(&self, reference: Option<&str>) -> AppResult<Option<Secret>> {
        match reference {
            Some(reference) => self.vault.get(reference).await,
            None => Ok(None),
        }
    }

    /* Answers that the user chose to keep */

    pub async fn answer(
        &self,
        server_id: ServerId,
        asker: &str,
        question: &str,
    ) -> AppResult<Option<Secret>> {
        let logins = self.logins.list().await?;
        let login = logins.iter().find(|login| {
            login.server_id == server_id && login.asker == asker && login.question == question
        });
        self.read(login.map(|login| login.secret_ref.as_str()))
            .await
    }

    pub async fn keep_answer(
        &self,
        server_id: ServerId,
        asker: &str,
        question: &str,
        answer: &Secret,
    ) -> AppResult<()> {
        let logins = self.logins.list().await?;
        let old = logins.into_iter().find(|login| {
            login.server_id == server_id && login.asker == asker && login.question == question
        });
        let secret_ref = self.keep(&format!("release/{server_id}"), answer).await?;
        let login = SavedLogin {
            id: old.as_ref().map_or_else(SavedLoginId::new, |old| old.id),
            server_id,
            asker: asker.to_owned(),
            question: question.to_owned(),
            secret_ref,
        };
        if let Err(error) = self.logins.save(&login).await {
            self.discard(&login.secret_ref).await;
            return Err(error);
        }
        if let Some(old) = old {
            self.discard(&old.secret_ref).await;
        }
        Ok(())
    }

    pub async fn answers(&self) -> AppResult<Vec<SavedLoginView>> {
        let view = |login: SavedLogin| SavedLoginView {
            id: login.id,
            server_id: login.server_id,
            asker: login.asker,
            question: login.question,
        };
        Ok(self.logins.list().await?.into_iter().map(view).collect())
    }

    pub async fn forget_answer(&self, id: SavedLoginId) -> AppResult<()> {
        let logins = self.logins.list().await?;
        let login = logins
            .into_iter()
            .find(|login| login.id == id)
            .ok_or_else(|| AppError::not_found("saved answer"))?;
        self.logins.delete(id).await?;
        self.discard(&login.secret_ref).await;
        Ok(())
    }

    /// Where the answers kept for a server are, to discard them once it is gone.
    pub async fn answer_refs(&self, id: ServerId) -> AppResult<Vec<String>> {
        let logins = self.logins.list().await?.into_iter();
        Ok(logins
            .filter(|login| login.server_id == id)
            .map(|login| login.secret_ref)
            .collect())
    }

    /// Reads an entry that never exists, so nothing secret is touched.
    pub async fn check(&self) -> AppResult<()> {
        self.vault.get("availability-check").await.map(drop)
    }

    /// Removes an entry nothing points to any more. A leftover is harmless, so only log it.
    pub async fn discard(&self, reference: &str) {
        if let Err(error) = self.vault.delete(reference).await {
            tracing::warn!(reference, code = ?error.code, "unused vault entry could not be removed");
        }
    }
}
