//! Checks the gateway by the issuers in the file, not by the ones this computer knows, and by the
//! same rules as OpenVPN itself.

use super::lock;
use crate::{
    domain::{
        rancher::CertificateTrust,
        secret::Secret,
        vpn::openvpn::{NameCheck, OvpnProfile, ServerCert},
    },
    error::{AppError, AppResult},
    infrastructure::certificate::{Presented, ring_provider},
};
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, PeerMisbehaved, RootCertStore,
    SignatureScheme,
    client::{
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        verify_server_cert_signed_by_trust_anchor,
    },
    crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime, pem::PemObject},
    server::ParsedCertificate,
};
use std::sync::{Arc, Mutex};
use x509_cert::{
    Certificate, Version,
    der::{
        AnyRef, Decode, Encode, Reader, SliceReader, Tag, Tagged,
        asn1::{BitStringRef, BmpString, ObjectIdentifier},
        oid::AssociatedOid,
    },
    ext::pkix::{BasicConstraints, ExtendedKeyUsage, KeyUsage},
    name::Name,
};

const FOR_SERVERS: &str = "1.3.6.1.5.5.7.3.1";
/// What certificates said about their purpose before there was an agreed way to.
const NETSCAPE_TYPE: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.16.840.1.113730.1.1");
const COMMON_NAME: ObjectIdentifier = ObjectIdentifier::new_unwrap("2.5.4.3");
/// Key identifiers, names and policies. They may be marked as critical, and need nothing here.
const HARMLESS: [&str; 5] = [
    "2.5.29.14",
    "2.5.29.35",
    "2.5.29.17",
    "2.5.29.32",
    "2.16.840.1.113730.1.1",
];
const LONGEST_CHAIN: usize = 6;

#[derive(Debug)]
struct Checker {
    provider: Arc<CryptoProvider>,
    roots: RootCertStore,
    /// The same issuers, for what the library is too strict about.
    issuers: Vec<CertificateDer<'static>>,
    name: Option<NameCheck>,
    needs_server_cert: Option<ServerCert>,
    doubt: Arc<Doubt>,
}

/// What the user is asked when nothing in the file tells the gateway from others with a certificate
/// of the same issuer.
#[derive(Debug, Default)]
pub(super) struct Doubt {
    pub accepted: Mutex<Option<CertificateTrust>>,
    /// The certificate that is waiting for an answer.
    pub shown: Mutex<Option<Presented>>,
}

fn unreadable(what: &str) -> AppError {
    AppError::validation(format!("The {what} can't be read."))
}

fn checker(profile: &OvpnProfile, doubt: Arc<Doubt>) -> AppResult<Checker> {
    let mut roots = RootCertStore::empty();
    let mut issuers = Vec::new();
    for certificate in CertificateDer::pem_slice_iter(profile.ca.as_bytes()) {
        let certificate = certificate.map_err(|_| unreadable("issuer in the file"))?;
        // One that is out of date or too old in form may sit next to a good one.
        let _ = roots.add(certificate.clone());
        issuers.extend(
            Certificate::from_der(&certificate)
                .is_ok()
                .then_some(certificate),
        );
    }
    if issuers.is_empty() {
        return Err(unreadable("issuer in the file"));
    }
    Ok(Checker {
        provider: ring_provider(),
        roots,
        issuers,
        name: profile.name.clone(),
        needs_server_cert: profile.needs_server_cert,
        doubt,
    })
}

pub(super) fn config(profile: &OvpnProfile, doubt: Arc<Doubt>) -> AppResult<Arc<ClientConfig>> {
    let checker = checker(profile, doubt)?;
    let builder = ClientConfig::builder_with_provider(checker.provider.clone())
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

fn wrong(error: CertificateError) -> Error {
    Error::InvalidCertificate(error)
}

fn bad<T>(_: T) -> Error {
    wrong(CertificateError::BadEncoding)
}

/// The value of an extension, if the certificate has it.
fn extension<'a>(certificate: &'a Certificate, id: &ObjectIdentifier) -> Option<&'a [u8]> {
    let mut all = certificate
        .tbs_certificate()
        .extensions()
        .into_iter()
        .flatten();
    all.find(|extension| extension.extn_id == *id)
        .map(|extension| extension.extn_value.as_bytes())
}

/// The short names that OpenSSL uses, and with it every OpenVPN file.
fn short_name(id: &ObjectIdentifier) -> String {
    let id = id.to_string();
    let name = match id.as_str() {
        "2.5.4.3" => "CN",
        "2.5.4.4" => "SN",
        "2.5.4.5" => "serialNumber",
        "2.5.4.6" => "C",
        "2.5.4.7" => "L",
        "2.5.4.8" => "ST",
        "2.5.4.9" => "street",
        "2.5.4.10" => "O",
        "2.5.4.11" => "OU",
        "2.5.4.12" => "title",
        "2.5.4.13" => "description",
        "2.5.4.15" => "businessCategory",
        "2.5.4.17" => "postalCode",
        "2.5.4.41" => "name",
        "2.5.4.42" => "GN",
        "2.5.4.43" => "initials",
        "2.5.4.46" => "dnQualifier",
        "2.5.4.65" => "pseudonym",
        "0.9.2342.19200300.100.1.1" => "UID",
        "0.9.2342.19200300.100.1.25" => "DC",
        "1.2.840.113549.1.9.1" => "emailAddress",
        "1.2.840.113549.1.9.2" => "unstructuredName",
        "1.2.840.113549.1.9.8" => "unstructuredAddress",
        _ => return id,
    };
    name.to_owned()
}

/// A name as OpenVPN writes it: `C=TH, O=Example, CN=gate, emailAddress=it@example.com`.
fn written(name: &Name) -> (String, Option<String>) {
    let mut common = None;
    let parts = name.iter_rdn().map(|part| {
        let values = part.iter().map(|one| {
            let bytes = one.value.value();
            let value = match one.value.tag() {
                // One byte for each letter, whatever the standard once had in mind.
                Tag::TeletexString => bytes.iter().map(|byte| char::from(*byte)).collect(),
                Tag::BmpString => BmpString::from_ucs2(bytes)
                    .map(|text| text.to_string())
                    .unwrap_or_default(),
                _ => String::from_utf8_lossy(bytes).into_owned(),
            };
            if one.oid == COMMON_NAME {
                common = Some(value.clone());
            }
            format!("{}={value}", short_name(&one.oid))
        });
        values.collect::<Vec<_>>().join(" + ")
    });
    let whole = parts.collect::<Vec<_>>().join(", ");
    (whole, common)
}

/// Whether two ways to write a name mean the same. Files differ in order and spaces.
fn same_name(wanted: &str, subject: &str) -> bool {
    let parts = |text: &str| {
        let parts = text.split(',').map(|part| part.trim().to_owned());
        parts.collect::<Vec<_>>()
    };
    let (wanted, subject) = (parts(wanted), parts(subject));
    wanted == subject || wanted.iter().rev().eq(subject.iter())
}

/// What a signature covers, byte for byte.
struct Signed<'a> {
    content: &'a [u8],
    way: &'a [u8],
    signature: &'a [u8],
}

fn signed<'a>(certificate: &'a CertificateDer<'_>) -> Result<Signed<'a>, Error> {
    let whole = AnyRef::from_der(certificate).map_err(bad)?;
    let mut reader = SliceReader::new(whole.value()).map_err(bad)?;
    let content = reader.tlv_bytes().map_err(bad)?;
    let way = AnyRef::decode(&mut reader).map_err(bad)?;
    let signature = BitStringRef::decode(&mut reader).map_err(bad)?;
    let signature = signature
        .as_bytes()
        .ok_or_else(|| wrong(CertificateError::BadEncoding))?;
    Ok(Signed {
        content,
        way: way.value(),
        signature,
    })
}

/// How the key works, and the key.
fn public_key(certificate: &Certificate) -> Result<(Vec<u8>, &[u8]), Error> {
    let key = certificate.tbs_certificate().subject_public_key_info();
    let way = key.algorithm.to_der().map_err(bad)?;
    let way = AnyRef::from_der(&way).map_err(bad)?.value().to_vec();
    Ok((way, key.subject_public_key.raw_bytes()))
}

fn in_time(certificate: &Certificate, now: UnixTime) -> Result<(), Error> {
    let validity = certificate.tbs_certificate().validity();
    if now.as_secs() < validity.not_before.to_unix_duration().as_secs() {
        return Err(wrong(CertificateError::NotValidYet));
    }
    if now.as_secs() > validity.not_after.to_unix_duration().as_secs() {
        return Err(wrong(CertificateError::Expired));
    }
    Ok(())
}

/// Refuses what this check doesn't know and the issuer says must not be overlooked.
fn is_understood(certificate: &Certificate) -> Result<(), Error> {
    let known = [BasicConstraints::OID, KeyUsage::OID, ExtendedKeyUsage::OID];
    let all = certificate.tbs_certificate().extensions();
    let fits = all.into_iter().flatten().all(|extension| {
        !extension.critical
            || known.contains(&extension.extn_id)
            || HARMLESS.contains(&extension.extn_id.to_string().as_str())
    });
    // Limits on names bind the issuer even when they aren't marked.
    let limits = ObjectIdentifier::new_unwrap("2.5.29.30");
    if !fits || extension(certificate, &limits).is_some() {
        return Err(wrong(CertificateError::UnhandledCriticalExtension));
    }
    Ok(())
}

/// Whether it may sign others, with `below` issuers between it and the gateway.
fn may_sign(certificate: &Certificate, below: usize, is_in_file: bool) -> bool {
    let limits = extension(certificate, &BasicConstraints::OID);
    let limits = limits.map(BasicConstraints::from_der);
    let is_issuer = match limits {
        Some(Ok(limits)) => {
            limits.ca
                && limits
                    .path_len_constraint
                    .is_none_or(|most| below <= usize::from(most))
        }
        Some(Err(_)) => false,
        // The first form of certificates can't say it. Then only the file can.
        None => is_in_file && certificate.tbs_certificate().version() == Version::V1,
    };
    let usage = extension(certificate, &KeyUsage::OID).map(KeyUsage::from_der);
    is_issuer && usage.is_none_or(|usage| usage.is_ok_and(|usage| usage.key_cert_sign()))
}

impl Checker {
    /// Whether `issuer` signed `certificate`.
    fn has_signed(
        &self,
        issuer: &Certificate,
        certificate: &CertificateDer<'_>,
    ) -> Result<(), Error> {
        let Signed {
            content,
            way,
            signature,
        } = signed(certificate)?;
        let (key_way, key) = public_key(issuer)?;
        let mut is_known = false;
        for one in self.provider.signature_verification_algorithms.all {
            if one.signature_alg_id().as_ref() != way || one.public_key_alg_id().as_ref() != key_way
            {
                continue;
            }
            is_known = true;
            if one.verify_signature(key, content, signature).is_ok() {
                return Ok(());
            }
        }
        Err(wrong(if is_known {
            CertificateError::BadSignature
        } else {
            too_weak()
        }))
    }

    /// Follows the signatures up to an issuer in the file.
    fn follow(
        &self,
        certificate: &CertificateDer<'_>,
        others: &[CertificateDer<'_>],
        below: usize,
        now: UnixTime,
    ) -> Result<(), Error> {
        let parsed = Certificate::from_der(certificate).map_err(bad)?;
        let content = parsed.tbs_certificate();
        if content.signature() != parsed.signature_algorithm() {
            return Err(wrong(CertificateError::BadEncoding));
        }
        in_time(&parsed, now)?;
        is_understood(&parsed)?;
        // The very certificate is in the file.
        if self.issuers.iter().any(|issuer| issuer == certificate) {
            return Ok(());
        }
        let mut problem = wrong(CertificateError::UnknownIssuer);
        if below >= LONGEST_CHAIN {
            return Err(problem);
        }
        let all = self.issuers.iter().map(|one| (one, true));
        for (issuer, is_in_file) in all.chain(others.iter().map(|one| (one, false))) {
            let Ok(read) = Certificate::from_der(issuer) else {
                continue;
            };
            if read.tbs_certificate().subject() != content.issuer()
                || issuer == certificate
                || !may_sign(&read, below, is_in_file)
            {
                continue;
            }
            let result = self
                .has_signed(&read, certificate)
                .and_then(|()| match is_in_file {
                    true => in_time(&read, now).and_then(|()| is_understood(&read)),
                    false => self.follow(issuer, others, below + 1, now),
                });
            match result {
                Ok(()) => return Ok(()),
                Err(error) => problem = error,
            }
        }
        Err(problem)
    }

    /// Whether the user has accepted this very certificate. If not, they will be asked.
    fn is_accepted(&self, leaf: &CertificateDer<'_>) -> bool {
        let shown = Presented::read(leaf, &[]);
        let accepted = lock(&self.doubt.accepted);
        if accepted
            .as_ref()
            .is_some_and(|one| one.fingerprint == shown.fingerprint)
        {
            return true;
        }
        *lock(&self.doubt.shown) = Some(shown);
        false
    }

    /// What the file asks for beyond a known issuer.
    fn check(&self, leaf: &CertificateDer<'_>) -> Result<(), Error> {
        let parsed = Certificate::from_der(leaf).map_err(bad)?;
        let usages = extension(&parsed, &ExtendedKeyUsage::OID).map(|usages| {
            ExtendedKeyUsage::from_der(usages).is_ok_and(|usages| {
                let mut usages = usages.0.iter();
                usages.any(|usage| usage.to_string() == FOR_SERVERS)
            })
        });
        let fits = match self.needs_server_cert {
            // The file names the gateway, or has its certificate. If not, one that isn't for
            // servers could be that of another user.
            None => {
                self.name.is_some()
                    || usages == Some(true)
                    || self.issuers.iter().any(|issuer| issuer == leaf)
                    || self.is_accepted(leaf)
            }
            Some(ServerCert::Usage) => usages == Some(true),
            Some(ServerCert::Netscape) => {
                let old = extension(&parsed, &NETSCAPE_TYPE).map(|value| {
                    let bits = BitStringRef::from_der(value);
                    bits.is_ok_and(|bits| {
                        bits.raw_bytes()
                            .first()
                            .is_some_and(|byte| byte & 0x40 != 0)
                    })
                });
                // Like OpenVPN: the old mark is enough, and so is nothing that speaks against it.
                old == Some(true) || (usages != Some(false) && old.is_none())
            }
        };
        if !fits {
            return Err(wrong(CertificateError::InvalidPurpose));
        }
        let (subject, common) = written(parsed.tbs_certificate().subject());
        let fits = match &self.name {
            None => true,
            Some(NameCheck::Name(name)) => common.as_ref() == Some(name),
            Some(NameCheck::Prefix(prefix)) => {
                common.is_some_and(|common| common.starts_with(prefix.as_str()))
            }
            Some(NameCheck::Subject(wanted)) => same_name(wanted, &subject),
        };
        fits.then_some(())
            .ok_or_else(|| wrong(CertificateError::NotValidForName))
    }

    /// The same check as the library's, for certificates in a form that it doesn't read.
    fn verify_old(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let parsed = Certificate::from_der(certificate).map_err(bad)?;
        let (way, key) = public_key(&parsed)?;
        let all = self.provider.signature_verification_algorithms.mapping;
        let fitting = all
            .iter()
            .find(|(scheme, _)| *scheme == signature.scheme)
            .ok_or(PeerMisbehaved::SignedHandshakeWithUnadvertisedSigScheme)?;
        let is_right = fitting.1.iter().any(|one| {
            one.public_key_alg_id().as_ref() == way
                && one
                    .verify_signature(key, message, signature.signature())
                    .is_ok()
        });
        is_right
            .then(HandshakeSignatureValid::assertion)
            .ok_or_else(|| wrong(CertificateError::BadSignature))
    }
}

/// Signed in a way that is no longer safe, such as SHA-1.
fn too_weak() -> CertificateError {
    CertificateError::Other(rustls::OtherError(Arc::new(TooWeak)))
}

#[derive(Debug)]
pub(super) struct TooWeak;

impl std::fmt::Display for TooWeak {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the certificate is signed in a way that isn't supported")
    }
}

impl std::error::Error for TooWeak {}

fn is_first_form(certificate: &CertificateDer<'_>) -> bool {
    Certificate::from_der(certificate)
        .is_ok_and(|parsed| parsed.tbs_certificate().version() == Version::V1)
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
        let strict = ParsedCertificate::try_from(leaf).and_then(|parsed| {
            verify_server_cert_signed_by_trust_anchor(
                &parsed,
                &self.roots,
                others,
                now,
                self.provider.signature_verification_algorithms.all,
            )
        });
        // The library has rules for websites that private issuers often don't follow.
        strict.or_else(|_| self.follow(leaf, others, 0, now))?;
        self.check(leaf)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        if is_first_form(certificate) {
            return self.verify_old(message, certificate, signature);
        }
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls12_signature(message, certificate, signature, algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        use SignatureScheme as S;
        let is_old = matches!(
            signature.scheme,
            S::RSA_PKCS1_SHA256 | S::RSA_PKCS1_SHA384 | S::RSA_PKCS1_SHA512
        );
        if is_first_form(certificate) && !is_old {
            return self.verify_old(message, certificate, signature);
        }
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

    macro_rules! certificate {
        ($name:literal) => {
            include_str!(concat!("certificates/", $name, ".pem"))
        };
    }

    const ISSUER: &str = certificate!("ca");
    const WHOLE: &str = "C=TH, O=Example, CN=gate, emailAddress=it@example.com";

    /// What becomes of a gateway with `chain` when the file holds `issuer` and `lines`.
    fn shown(issuer: &str, lines: &str, chain: &[&str]) -> Result<(), CertificateError> {
        doubted(issuer, lines, chain, &Arc::default())
    }

    fn doubted(
        issuer: &str,
        lines: &str,
        chain: &[&str],
        doubt: &Arc<Doubt>,
    ) -> Result<(), CertificateError> {
        let text = format!("client\nremote a\n{lines}\n<ca>\n{issuer}</ca>\n");
        let checker = checker(&OvpnProfile::read(&text).unwrap(), doubt.clone()).unwrap();
        let chain: Vec<_> = chain
            .iter()
            .map(|one| CertificateDer::from_pem_slice(one.as_bytes()).unwrap())
            .collect();
        let name = ServerName::try_from("openvpn").unwrap();
        // Early in 2027.
        let now = UnixTime::since_unix_epoch(std::time::Duration::from_secs(1_800_000_000));
        match checker.verify_server_cert(&chain[0], &chain[1..], &name, &[], now) {
            Ok(_) => Ok(()),
            Err(Error::InvalidCertificate(why)) => Err(why),
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn accepts_what_openvpn_accepts() {
        let server = certificate!("server");
        for lines in [
            "",
            "remote-cert-tls server",
            "verify-x509-name gate name",
            "verify-x509-name ga name-prefix",
            &format!("verify-x509-name \"{WHOLE}\""),
            &format!("verify-x509-name \"{WHOLE}\" subject"),
        ] {
            assert_eq!(shown(ISSUER, lines, &[server]), Ok(()), "{lines}");
        }
        // Several issuers in the file, and one that only the gateway shows.
        let both = [certificate!("other"), ISSUER].concat();
        assert_eq!(shown(&both, "", &[server]), Ok(()));
        let chain = [certificate!("below"), certificate!("middle")];
        assert_eq!(shown(ISSUER, "remote-cert-tls server", &chain), Ok(()));
        let netscape = [certificate!("netscape")];
        assert_eq!(shown(ISSUER, "ns-cert-type server", &netscape), Ok(()));
        let own = certificate!("self");
        assert_eq!(shown(own, "verify-x509-name gate name", &[own]), Ok(()));
    }

    /// No word about a purpose, another purpose, and the oldest form.
    #[test]
    fn asks_about_one_that_anybody_with_the_same_issuer_could_show() {
        for plain in [
            certificate!("first"),
            certificate!("client"),
            certificate!("netscape"),
        ] {
            let doubt = Arc::default();
            let seen = |doubt| doubted(ISSUER, "", &[plain], doubt);
            assert_eq!(seen(&doubt), Err(CertificateError::InvalidPurpose));
            let asked = lock(&doubt.shown).take().unwrap();
            *lock(&doubt.accepted) = Some(CertificateTrust {
                fingerprint: asked.fingerprint,
                issuer: None,
            });
            assert_eq!(seen(&doubt), Ok(()));
            // Accepting one says nothing about the next.
            let other = doubted(ISSUER, "", &[certificate!("nsclient")], &doubt);
            assert_eq!(other, Err(CertificateError::InvalidPurpose));
            assert!(lock(&doubt.shown).is_some());
        }
        // The file has the gateway's own certificate, or names it.
        let own = certificate!("self");
        assert_eq!(shown(own, "", &[own]), Ok(()));
        let named = shown(
            ISSUER,
            "verify-x509-name gate name",
            &[certificate!("server")],
        );
        assert_eq!(named, Ok(()));
        // What the file does ask for isn't up to the user.
        let doubt = Arc::default();
        let client = [certificate!("client")];
        let refused = doubted(ISSUER, "remote-cert-tls server", &client, &doubt);
        assert_eq!(refused, Err(CertificateError::InvalidPurpose));
        assert!(lock(&doubt.shown).is_none());
    }

    /// Routers write the whole subject into the file, with the address somewhere in the middle.
    #[test]
    fn accepts_a_whole_subject_with_an_address_in_it() {
        let lines = |name: &str| {
            format!(
                "verify-x509-name \"C=TH, ST=Example Province, L=Example City, \
                 O=Example Co., Ltd., emailAddress=it@example.com, CN={name}\" subject\n\
                 remote-cert-tls server"
            )
        };
        let (issuer, gateway) = (certificate!("router-ca"), certificate!("router"));
        assert_eq!(shown(issuer, &lines("Cert-Server"), &[gateway]), Ok(()));
        assert_eq!(
            shown(issuer, &lines("Cert-Other"), &[gateway]),
            Err(CertificateError::NotValidForName)
        );
    }

    #[test]
    fn refuses_everything_else() {
        use CertificateError as Why;
        let server = certificate!("server");
        let unknown = shown(certificate!("other"), "", &[server]);
        assert!(
            matches!(unknown, Err(Why::BadSignature | Why::UnknownIssuer)),
            "{unknown:?}"
        );
        let own = shown(ISSUER, "", &[certificate!("self")]);
        assert_eq!(own, Err(Why::UnknownIssuer));
        for lines in [
            "verify-x509-name other name",
            "verify-x509-name \"C=TH, O=Example, CN=gate\"",
            "verify-x509-name gate",
        ] {
            let shown = shown(ISSUER, lines, &[server]);
            assert_eq!(shown, Err(Why::NotValidForName), "{lines}");
        }
        for (lines, one) in [
            ("remote-cert-tls server", certificate!("client")),
            ("remote-cert-tls server", certificate!("first")),
            ("remote-cert-tls server", certificate!("netscape")),
            ("ns-cert-type server", certificate!("nsclient")),
        ] {
            let shown = shown(ISSUER, lines, &[one]);
            assert_eq!(shown, Err(Why::InvalidPurpose), "{lines}");
        }
        let old = shown(ISSUER, "", &[certificate!("old")]);
        assert!(
            matches!(old, Err(Why::Expired | Why::ExpiredContext { .. })),
            "{old:?}"
        );
        let weak = shown(ISSUER, "", &[certificate!("weak")]);
        assert!(
            matches!(&weak, Err(Why::Other(why)) if why.0.is::<TooWeak>()),
            "{weak:?}"
        );
        let strange = shown(ISSUER, "", &[certificate!("strange")]);
        assert_eq!(strange, Err(Why::UnhandledCriticalExtension));
        // Somebody with an ordinary certificate of the same issuer signs one for the gateway.
        for chain in [
            [certificate!("forged"), certificate!("first")],
            [certificate!("forged3"), certificate!("client")],
        ] {
            let forged = shown(ISSUER, "", &chain);
            assert!(forged.is_err(), "{forged:?}");
        }
        let chain = [certificate!("outside"), certificate!("limited")];
        assert!(shown(ISSUER, "", &chain).is_err());
    }
}
