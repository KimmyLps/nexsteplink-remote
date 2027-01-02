//! Checks what a gateway signs with the key of its certificate.

use ring::signature::{
    ECDSA_P256_SHA256_ASN1, ECDSA_P256_SHA256_FIXED, ECDSA_P384_SHA384_ASN1,
    ECDSA_P384_SHA384_FIXED, RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
    RSA_PKCS1_2048_8192_SHA256, RSA_PKCS1_2048_8192_SHA384, RSA_PKCS1_2048_8192_SHA512,
    RSA_PSS_2048_8192_SHA256, RSA_PSS_2048_8192_SHA384, RSA_PSS_2048_8192_SHA512,
    UnparsedPublicKey, VerificationAlgorithm,
};
use x509_cert::{Certificate, der::Decode};

const RSA: u8 = 1;
const ECDSA_256: u8 = 9;
const ECDSA_384: u8 = 10;
const NAMED: u8 = 14;

// The ends of object identifiers, which tell the algorithms apart.
const PKCS1: &[u8] = b"\x2a\x86\x48\x86\xf7\x0d\x01\x01";
const PSS: u8 = 10;
const ECDSA: &[u8] = b"\x2a\x86\x48\xce\x3d\x04\x03";
const SHA2: &[u8] = b"\x60\x86\x48\x01\x65\x03\x04\x02";

/// What follows `prefix` in an algorithm's description.
fn after(data: &[u8], prefix: &[u8]) -> Option<u8> {
    let at = data.windows(prefix.len()).position(|part| part == prefix)?;
    data.get(at + prefix.len()).copied()
}

/// The algorithm of a signature that names it, and the signature itself.
fn named(proof: &[u8]) -> Option<(&'static dyn VerificationAlgorithm, &[u8])> {
    let (length, rest) = proof.split_first()?;
    let (name, signature) = rest.split_at_checked((*length).into())?;
    let algorithm: &'static dyn VerificationAlgorithm =
        match (after(name, PKCS1), after(name, ECDSA)) {
            (Some(PSS), _) => match after(name, SHA2)? {
                1 => &RSA_PSS_2048_8192_SHA256,
                2 => &RSA_PSS_2048_8192_SHA384,
                3 => &RSA_PSS_2048_8192_SHA512,
                _ => return None,
            },
            (Some(11), _) => &RSA_PKCS1_2048_8192_SHA256,
            (Some(12), _) => &RSA_PKCS1_2048_8192_SHA384,
            (Some(13), _) => &RSA_PKCS1_2048_8192_SHA512,
            (_, Some(2)) => &ECDSA_P256_SHA256_ASN1,
            (_, Some(3)) => &ECDSA_P384_SHA384_ASN1,
            _ => return None,
        };
    Some((algorithm, signature))
}

/// Whether `proof` is a signature over `signed` by the owner of the certificate.
pub(super) fn is_signed(certificate: &[u8], method: u8, proof: &[u8], signed: &[u8]) -> bool {
    let check = || {
        let certificate = Certificate::from_der(certificate).ok()?;
        let key = certificate.tbs_certificate().subject_public_key_info();
        let key = key.subject_public_key.as_bytes()?;
        let (algorithm, signature): (&'static dyn VerificationAlgorithm, _) = match method {
            // What is signed here was made by both sides just now, so SHA-1 can't be abused for it.
            RSA => (&RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY, proof),
            ECDSA_256 => (&ECDSA_P256_SHA256_FIXED, proof),
            ECDSA_384 => (&ECDSA_P384_SHA384_FIXED, proof),
            NAMED => named(proof)?,
            _ => return None,
        };
        UnparsedPublicKey::new(algorithm, key)
            .verify(signed, signature)
            .ok()
    };
    check().is_some()
}
