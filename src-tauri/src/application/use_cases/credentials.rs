//! Keeps the vault and the database consistent, since no transaction covers both.

use crate::{
    application::ports::{CredentialStore, ServerRepository},
    domain::{ids::ServerId, secret::Secret},
    error::AppResult,
};
use std::sync::Arc;

pub struct CredentialService {
    vault: Arc<dyn CredentialStore>,
    servers: Arc<dyn ServerRepository>,
}

impl CredentialService {
    pub fn new(vault: Arc<dyn CredentialStore>, servers: Arc<dyn ServerRepository>) -> Self {
        Self { vault, servers }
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
