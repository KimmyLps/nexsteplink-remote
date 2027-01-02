//! Checks the gateway by the issuers in the file, not by the ones this computer knows.

use crate::{
    domain::{
        secret::Secret,
        vpn::openvpn::{NameCheck, OvpnProfile},
    },
    error::{AppError, AppResult},
    infrastructure::certificate::ring_provider,
};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, RootCertStore, SignatureScheme,
    client::{
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        verify_server_cert_signed_by_trust_anchor,
    },
    crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem::PemObject},
    server::ParsedCertificate,
};
use std::sync::Arc;
use x509_cert::{
    Certificate,
    der::{Decode, oid::AssociatedOid},
    ext::pkix::ExtendedKeyUsage,
};

const FOR_SERVERS: &str = "1.3.6.1.5.5.7.3.1";

#[derive(Debug)]
struct Checker {
    provider: Arc<CryptoProvider>,
    roots: RootCertStore,
    name: Option<NameCheck>,
    needs_server_cert: bool,
}

pub(super) fn config(profile: &OvpnProfile) -> AppResult<Arc<ClientConfig>> {
    let unreadable = |what: &str| AppError::validation(format!("The {what} can't be read."));
    let provider = ring_provider();
    let mut roots = RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(profile.ca.as_bytes()) {
        let certificate = certificate.map_err(|_| unreadable("issuer in the file"))?;
        // One that is out of date or too old in form may sit next to a good one.
        let _ = roots.add(certificate);
    }
    if roots.is_empty() {
        return Err(unreadable("issuer in the file"));
    }
    let checker = Checker {
        provider: provider.clone(),
        roots,
        name: profile.name.clone(),
        needs_server_cert: profile.needs_server_cert,
    };
    let builder = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| AppError::internal())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(checker));
    let mut config = match (&profile.cert, &profile.key) {
        (Some(chain), Some(key)) => {
            let chain = CertificateDer::pem_slice_iter(chain.as_bytes())
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| unreadable("certificate in the file"))?;
            let key = private_key(key).ok_or_else(|| unreadable("private key in the file"))?;
            builder
                .with_client_auth_cert(chain, key)
                .map_err(|_| unreadable("private key in the file"))?
        }
        _ => builder.with_no_client_auth(),
    };
    config.enable_sni = false;
    Ok(Arc::new(config))
}

fn private_key(text: &Secret) -> Option<PrivateKeyDer<'static>> {
    PrivateKeyDer::from_pem_slice(text.expose().as_bytes()).ok()
}

impl Checker {
    fn check(&self, leaf: &CertificateDer<'_>) -> Result<(), Error> {
        let wrong = |error| Error::InvalidCertificate(error);
        let parsed =
            Certificate::from_der(leaf).map_err(|_| wrong(CertificateError::BadEncoding))?;
        let content = parsed.tbs_certificate();
        if self.needs_server_cert {
            let usages = content
                .extensions()
                .into_iter()
                .flatten()
                .filter(|extension| extension.extn_id == ExtendedKeyUsage::OID)
                .filter_map(|extension| {
                    ExtendedKeyUsage::from_der(extension.extn_value.as_bytes()).ok()
                });
            let fits = usages
                .flat_map(|usages| usages.0)
                .any(|usage| usage.to_string() == FOR_SERVERS);
            if !fits {
                return Err(wrong(CertificateError::InvalidPurpose));
            }
        }
        // `RFC 4514` puts the most exact part first, OpenVPN the other way round.
        let subject = content.subject().to_string();
        let parts: Vec<_> = subject.split(',').map(str::trim).collect();
        let common = parts.iter().find_map(|part| part.strip_prefix("CN="));
        let fits = match &self.name {
            None => true,
            Some(NameCheck::Name(name)) => common == Some(name),
            Some(NameCheck::Prefix(prefix)) => {
                common.is_some_and(|common| common.starts_with(prefix.as_str()))
            }
            Some(NameCheck::Subject(subject)) => {
                let wanted: Vec<_> = subject.split(',').map(str::trim).collect();
                wanted.iter().rev().eq(parts.iter()) || wanted == parts
            }
        };
        fits.then_some(())
            .ok_or_else(|| wrong(CertificateError::NotValidForName))
    }
}

impl ServerCertVerifier for Checker {
    fn verify_server_cert(
        &self,
        leaf: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        verify_server_cert_signed_by_trust_anchor(
            &ParsedCertificate::try_from(leaf)?,
            &self.roots,
            others,
            now,
            self.provider.signature_verification_algorithms.all,
        )?;
        self.check(leaf)?;
        Ok(ServerCertVerified::assertion())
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
