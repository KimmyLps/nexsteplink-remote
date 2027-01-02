//! Talks to Rancher over HTTPS.

mod inside;
mod shell;

use crate::{
    application::ports::{
        ApiAnswer, ApiCall, PodShellAnswer, RancherAccess, RancherApi, TerminalSize, VpnLink,
    },
    domain::{
        ids::VpnId,
        rancher::{CertificateTrust, RancherAddress},
    },
    error::{AppError, AppResult, ErrorCode, ErrorDetails},
    infrastructure::certificate::{Presented, tls_client},
};
use async_trait::async_trait;
use inside::Idle;
use reqwest::{Client, Method, header, redirect::Policy};
use rustls::ClientConfig;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TIMEOUT: Duration = Duration::from_secs(30);
/// Large clusters send a few megabytes.
const MAX_ANSWER_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone)]
struct Line {
    trust: Option<CertificateTrust>,
    client: Client,
    /// For going through a VPN.
    tls: Arc<ClientConfig>,
    idle: Arc<Idle>,
    /// The VPN that `idle` goes through.
    vpn: Option<Weak<dyn VpnLink>>,
    /// The certificate that was refused last.
    refused: Arc<Mutex<Option<Presented>>>,
}

#[derive(Default)]
pub struct HttpsRancher {
    lines: Mutex<HashMap<(RancherAddress, Option<VpnId>), Line>>,
}

fn bearer(access: &RancherAccess) -> AppResult<header::HeaderValue> {
    let mut token = header::HeaderValue::from_str(&format!("Bearer {}", access.token.expose()))
        .map_err(|_| AppError::validation("This isn't a valid token."))?;
    token.set_sensitive(true);
    Ok(token)
}

fn failed() -> AppError {
    AppError::internal()
}

impl HttpsRancher {
    /// Connections are kept, so only the first request pays for the handshake.
    fn line(&self, access: &RancherAccess) -> AppResult<Line> {
        let mut lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
        let key = (
            access.address.clone(),
            access.vpn.as_ref().map(|(id, _)| *id),
        );
        if let Some(line) = lines.get(&key)
            && line.trust == access.trust
            && line.is_through(access)
        {
            return Ok(line.clone());
        }
        let refused: Arc<Mutex<Option<Presented>>> = Arc::default();
        let tls = tls_client(access.trust.clone(), &refused).map_err(|_| failed())?;
        let client = Client::builder()
            .tls_backend_preconfigured(tls.clone())
            .https_only(true)
            .redirect(Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(TIMEOUT)
            .user_agent("Nex-Remote")
            .build()
            .map_err(|error| {
                tracing::error!(%error, "no HTTPS client");
                failed()
            })?;
        let line = Line {
            trust: access.trust.clone(),
            client,
            tls: Arc::new(tls),
            idle: Arc::default(),
            vpn: access.vpn.as_ref().map(|(_, vpn)| Arc::downgrade(vpn)),
            refused,
        };
        lines.insert(key, line.clone());
        Ok(line)
    }
}

impl Line {
    fn refused(&self) -> MutexGuard<'_, Option<Presented>> {
        self.refused.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A VPN that was turned on again is another one, and has none of the old connections.
    fn is_through(&self, access: &RancherAccess) -> bool {
        match (&self.vpn, &access.vpn) {
            (None, None) => true,
            (Some(own), Some((_, vpn))) => own.upgrade().is_some_and(|own| Arc::ptr_eq(&own, vpn)),
            _ => false,
        }
    }

    fn unknown(&self, address: &RancherAddress, presented: Presented) -> AppError {
        AppError::new(
            ErrorCode::RancherCertificate,
            "This computer doesn't know the issuer of Rancher's certificate.",
        )
        .with_details(ErrorDetails::Certificate {
            host: address.as_str().to_owned(),
            fingerprint: presented.fingerprint,
            issuer: presented.issuer_name,
            valid_until: presented.valid_until,
            changed: self.trust.is_some(),
        })
    }

    fn error(&self, address: &RancherAddress, error: &reqwest::Error) -> AppError {
        if error.is_connect()
            && let Some(presented) = self.refused().clone()
        {
            return self.unknown(address, presented);
        }
        // The text of the error holds the address, which is the user's own business.
        tracing::debug!(
            connect = error.is_connect(),
            timeout = error.is_timeout(),
            "Rancher did not answer"
        );
        AppError::new(
            ErrorCode::RancherUnreachable,
            if error.is_timeout() {
                "Rancher took too long to answer."
            } else {
                "Rancher can't be reached. Check the address, and whether you need a VPN."
            },
        )
    }

    /// The whole answer, as long as it isn't absurdly large.
    async fn whole(
        &self,
        address: &RancherAddress,
        mut answer: reqwest::Response,
    ) -> AppResult<ApiAnswer> {
        let status = answer.status().as_u16();
        let mut body = Vec::new();
        while let Some(piece) = answer
            .chunk()
            .await
            .map_err(|error| self.error(address, &error))?
        {
            if body.len() + piece.len() > MAX_ANSWER_BYTES {
                return Err(AppError::new(
                    ErrorCode::LimitReached,
                    "Rancher sent more than Nex Remote can show.",
                ));
            }
            body.extend_from_slice(&piece);
        }
        Ok(ApiAnswer { status, body })
    }
}

#[async_trait]
impl RancherApi for HttpsRancher {
    async fn call(
        &self,
        access: &RancherAccess,
        path: &str,
        call: ApiCall,
    ) -> AppResult<ApiAnswer> {
        let line = self.line(access)?;
        let (method, content) = match call {
            ApiCall::Get => (Method::GET, None),
            ApiCall::JsonPatch(json) => {
                (Method::PATCH, Some(("application/json-patch+json", json)))
            }
            ApiCall::MergePatch(json) => {
                (Method::PATCH, Some(("application/merge-patch+json", json)))
            }
        };
        // So that a network problem isn't taken for the certificate refused before it.
        *line.refused() = None;
        let bearer = bearer(access)?;
        if let Some((_, vpn)) = &access.vpn {
            let token = bearer.to_str().map_err(|_| failed())?;
            let mut headers = vec![("Authorization", token), ("Accept", "application/json")];
            let mut body = None;
            if let Some((kind, json)) = content {
                headers.push(("Content-Type", kind));
                body = Some(json.to_string());
            }
            let body = body.as_deref().map(str::as_bytes);
            return line
                .call_inside(access, vpn.as_ref(), method.as_str(), path, &headers, body)
                .await;
        }
        let url = format!("https://{}{path}", access.address.as_str());
        let mut request = line
            .client
            .request(method, url)
            .header(header::AUTHORIZATION, bearer)
            .header(header::ACCEPT, "application/json");
        if let Some((kind, json)) = content {
            request = request
                .header(header::CONTENT_TYPE, kind)
                .body(json.to_string());
        }
        let answer = request
            .send()
            .await
            .map_err(|error| line.error(&access.address, &error))?;
        line.whole(&access.address, answer).await
    }

    async fn open_shell(
        &self,
        access: &RancherAccess,
        path: &str,
        size: TerminalSize,
    ) -> AppResult<PodShellAnswer> {
        shell::open(&self.line(access)?, access, path, size).await
    }

    async fn trust_for(
        &self,
        access: &RancherAccess,
        fingerprint: &str,
    ) -> Option<CertificateTrust> {
        let line = {
            let lines = self.lines.lock().unwrap_or_else(PoisonError::into_inner);
            let vpn = access.vpn.as_ref().map(|(id, _)| *id);
            lines.get(&(access.address.clone(), vpn))?.clone()
        };
        let presented = line.refused().clone()?;
        (presented.fingerprint == fingerprint).then_some(CertificateTrust {
            fingerprint: presented.fingerprint,
            issuer: presented.issuer,
        })
    }
}
