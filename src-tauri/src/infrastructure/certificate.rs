//! Decides whether a certificate is acceptable. The computer's own list of issuers comes first;
//! beyond that only what the user has compared and accepted counts.

use crate::domain::rancher::CertificateTrust;
use rustls::{
    ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    },
    crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use rustls_platform_verifier::Verifier;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex, PoisonError};
use x509_cert::{
    Certificate,
    der::{Decode, Encode},
};

/// What the user needs to compare a certificate.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Presented {
    /// As browsers show it: `A1:B2:…`.
    pub fingerprint: String,
    pub issuer_name: String,
    pub issuer: Option<Vec<u8>>,
    /// In the form `2027-12-29T00:00:00Z`.
    pub valid_until: Option<String>,
}

fn fingerprint(certificate: &[u8]) -> String {
    let digest = Sha256::digest(certificate);
    let pairs: Vec<_> = digest.iter().map(|byte| format!("{byte:02X}")).collect();
    pairs.join(":")
}

impl Presented {
    fn read(leaf: &CertificateDer<'_>, others: &[CertificateDer<'_>]) -> Self {
        let parsed = Certificate::from_der(leaf).ok();
        let content = parsed.as_ref().map(Certificate::tbs_certificate);
        let issuer = content.map(|content| content.issuer());
        let is_issuer = |other: &&CertificateDer<'_>| {
            let other = Certificate::from_der(other).ok();
            let subject = other.and_then(|other| other.tbs_certificate().subject().to_der().ok());
            subject.is_some() && subject == issuer.and_then(|issuer| issuer.to_der().ok())
        };
        // Names come from the server, so they are shortened and cleaned before being shown.
        let name = issuer.map(ToString::to_string).unwrap_or_default();
        let common = name
            .split(',')
            .find_map(|part| part.trim().strip_prefix("CN="))
            .unwrap_or(&name);
        Self {
            fingerprint: fingerprint(leaf),
            issuer_name: common
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect(),
            issuer: others.iter().find(is_issuer).map(|one| one.to_vec()),
            valid_until: content
                .map(|content| content.validity().not_after.to_date_time().to_string()),
        }
    }
}

#[derive(Debug)]
struct Checker {
    provider: Arc<CryptoProvider>,
    /// Missing when this computer has no list of issuers.
    computer: Option<Verifier>,
    accepted: Option<CertificateTrust>,
    /// Accepts what the issuer of the accepted certificate signs for the same host.
    issuer: Option<Arc<WebPkiServerVerifier>>,
    refused: Arc<Mutex<Option<Presented>>>,
}

/// A client that accepts what the computer knows and `accepted`, and nothing else. What it turns
/// away is left in `refused`.
pub(super) fn tls_client(
    accepted: Option<CertificateTrust>,
    refused: &Arc<Mutex<Option<Presented>>>,
) -> Result<ClientConfig, Error> {
    let provider = ring_provider();
    let checker = Checker::new(provider.clone(), accepted, Arc::clone(refused));
    Ok(ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(checker))
        .with_no_client_auth())
}

/// The same decision outside TLS, about a certificate and those that came with it.
pub(super) fn check(
    accepted: Option<CertificateTrust>,
    certificates: &[&[u8]],
    host: &str,
) -> Result<(), Option<Presented>> {
    let refused = Arc::default();
    let checker = Checker::new(ring_provider(), accepted, Arc::clone(&refused));
    let mut all = certificates.iter().map(|one| CertificateDer::from(*one));
    let (leaf, host) = (
        all.next().ok_or(None)?,
        ServerName::try_from(host).map_err(|_| None)?,
    );
    let others: Vec<_> = all.collect();
    match checker.verify_server_cert(&leaf, &others, &host, &[], UnixTime::now()) {
        Ok(_) => Ok(()),
        Err(_) => Err(refused
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()),
    }
}

pub(super) fn ring_provider() -> Arc<CryptoProvider> {
    // The SSH library brings this one along. A second one would only make the app bigger.
    #[allow(deprecated)]
    Arc::new(rustls::crypto::ring::default_provider())
}

impl Checker {
    fn new(
        provider: Arc<CryptoProvider>,
        accepted: Option<CertificateTrust>,
        refused: Arc<Mutex<Option<Presented>>>,
    ) -> Self {
        let issuer = accepted
            .as_ref()
            .and_then(|trust| trust.issuer.clone())
            .and_then(|issuer| {
                let mut roots = RootCertStore::empty();
                roots.add(CertificateDer::from(issuer)).ok()?;
                WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                    .build()
                    .ok()
            });
        let computer = Verifier::new(provider.clone())
            .inspect_err(|error| tracing::warn!(%error, "no certificate issuers on this computer"))
            .ok();
        Self {
            provider,
            computer,
            accepted,
            issuer,
            refused,
        }
    }
}

impl ServerCertVerifier for Checker {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        host: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let by_computer = match &self.computer {
            Some(computer) => computer.verify_server_cert(leaf, others, host, ocsp, now),
            None => Err(Error::General("no issuers".into())),
        };
        let error = match by_computer {
            Ok(verified) => return Ok(verified),
            Err(error) => error,
        };
        if let Some(accepted) = &self.accepted
            && accepted.fingerprint == fingerprint(leaf)
        {
            return Ok(ServerCertVerified::assertion());
        }
        if let Some(issuer) = &self.issuer
            && let Ok(verified) = issuer.verify_server_cert(leaf, others, host, ocsp, now)
        {
            return Ok(verified);
        }
        *self.refused.lock().unwrap_or_else(PoisonError::into_inner) =
            Some(Presented::read(leaf, others));
        Err(error)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signature, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signature, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
