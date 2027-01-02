//! Decides whether a certificate is acceptable. The computer's own list of issuers comes first;
//! beyond that only what the user has compared and accepted counts.

use crate::domain::rancher::CertificateTrust;
use rustls::{
    ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
    client::{
        WebPkiServerVerifier,
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        verify_server_cert_signed_by_trust_anchor,
    },
    crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
    server::ParsedCertificate,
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

fn has_signed(issuer: &CertificateDer<'_>, leaf: &CertificateDer<'_>) -> bool {
    let mut roots = RootCertStore::empty();
    roots.add(issuer.clone().into_owned()).is_ok()
        && ParsedCertificate::try_from(leaf).is_ok_and(|leaf| {
            let algorithms = ring_provider().signature_verification_algorithms.all;
            verify_server_cert_signed_by_trust_anchor(
                &leaf,
                &roots,
                &[],
                UnixTime::now(),
                algorithms,
            )
            .is_ok()
        })
}

impl Presented {
    pub(super) fn read(leaf: &CertificateDer<'_>, others: &[CertificateDer<'_>]) -> Self {
        let parsed = Certificate::from_der(leaf).ok();
        let content = parsed.as_ref().map(Certificate::tbs_certificate);
        let issuer = content.map(|content| content.issuer());
        let is_issuer = |other: &&CertificateDer<'_>| {
            let other = Certificate::from_der(other).ok();
            let subject = other.and_then(|other| other.tbs_certificate().subject().to_der().ok());
            subject.is_some() && subject == issuer.and_then(|issuer| issuer.to_der().ok())
        };
        // Anyone can send a certificate with the right name next to the real one.
        let mut issuers = others.iter().filter(is_issuer);
        let signer = issuers.find(|other| has_signed(other, leaf));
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
            issuer: signer.map(|one| one.to_vec()),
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

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair};

    const HOST: &str = "gateway.test";

    /// Each one has the same name, and a key of its own.
    fn issuer() -> CertifiedIssuer<'static, KeyPair> {
        let mut issuer = CertificateParams::new(Vec::new()).unwrap();
        let name = &mut issuer.distinguished_name;
        name.push(DnType::CommonName, "Company issuer");
        issuer.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        CertifiedIssuer::self_signed(issuer, KeyPair::generate().unwrap()).unwrap()
    }

    fn signed_by(issuer: &CertifiedIssuer<'static, KeyPair>) -> Vec<u8> {
        let key = KeyPair::generate().unwrap();
        let own = CertificateParams::new(vec![HOST.to_owned()]).unwrap();
        own.signed_by(&key, issuer).unwrap().der().to_vec()
    }

    /// What is remembered once the user accepts what was shown.
    fn accepted(certificates: &[&[u8]]) -> CertificateTrust {
        let shown = check(None, certificates, HOST).unwrap_err().unwrap();
        CertificateTrust {
            fingerprint: shown.fingerprint,
            issuer: shown.issuer,
        }
    }

    #[test]
    fn a_renewal_by_the_same_issuer_needs_no_question() {
        let issuer = issuer();
        let trust = accepted(&[&signed_by(&issuer), issuer.der()]);
        assert!(check(Some(trust), &[&signed_by(&issuer)], HOST).is_ok());
    }

    #[test]
    fn an_issuer_that_only_has_the_right_name_is_not_remembered() {
        let (real, other) = (issuer(), issuer());
        let own = signed_by(&real);
        let trust = accepted(&[&own, other.der()]);
        assert!(check(Some(trust.clone()), &[&own], HOST).is_ok());
        assert!(check(Some(trust), &[&signed_by(&other), other.der()], HOST).is_err());
        // The one that did sign it is found behind the other.
        let trust = accepted(&[&own, other.der(), real.der()]);
        assert_eq!(trust.issuer.as_deref(), Some(&real.der()[..]));
    }
}
