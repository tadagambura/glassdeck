//! Long-lived key pairs for hosts and decks, as self-signed certificates.
//!
//! An identity's id is the hex SHA-256 of its certificate's
//! SubjectPublicKeyInfo. Peers pin that id, so the certificate's other
//! fields (names, dates) carry no trust.

use std::path::Path;

use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P256_SHA256};
use rustls_pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("couldn't make a key: {0}")]
    Generate(String),
    #[error("couldn't read the identity in {path}: {why}")]
    Load { path: String, why: String },
    #[error("the identity isn't valid: {0}")]
    Parse(String),
    #[error("couldn't save the identity: {0}")]
    Save(#[from] std::io::Error),
}

/// A key pair and its self-signed certificate.
#[derive(Clone)]
pub struct Identity {
    cert: CertificateDer<'static>,
    key_pkcs8: Vec<u8>,
    id: String,
}

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity").field("id", &self.id).finish_non_exhaustive()
    }
}

/// Hex SHA-256 of a certificate's SubjectPublicKeyInfo, or `None` if it doesn't parse.
pub fn spki_id(cert: &[u8]) -> Option<String> {
    let (_, parsed) = x509_parser::parse_x509_certificate(cert).ok()?;
    Some(hex::encode(Sha256::digest(parsed.tbs_certificate.subject_pki.raw)))
}

impl Identity {
    /// A new P-256 identity. `name` only labels the certificate.
    pub fn generate(name: &str) -> Result<Self, IdentityError> {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(|e| IdentityError::Generate(e.to_string()))?;
        let mut params = CertificateParams::new(vec!["glassdeck.invalid".to_string()])
            .map_err(|e| IdentityError::Generate(e.to_string()))?;
        params.distinguished_name.push(rcgen::DnType::CommonName, name);
        let now = time::OffsetDateTime::now_utc();
        params.not_before = now - time::Duration::days(1);
        params.not_after = now + time::Duration::days(365 * 30);
        let cert = params.self_signed(&key).map_err(|e| IdentityError::Generate(e.to_string()))?;
        Self::from_parts(cert.der().to_vec(), key.serialize_der()).map_err(IdentityError::Generate)
    }

    fn from_parts(cert: Vec<u8>, key_pkcs8: Vec<u8>) -> Result<Self, String> {
        let id = spki_id(&cert).ok_or("the certificate doesn't parse")?;
        Ok(Self { cert: CertificateDer::from(cert), key_pkcs8, id })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn cert(&self) -> CertificateDer<'static> {
        self.cert.clone()
    }

    pub fn key(&self) -> PrivateKeyDer<'static> {
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_pkcs8.clone()))
    }

    /// Loads `path`, or makes a new identity there if the file doesn't exist.
    /// The file holds the certificate and key as PEM and is readable only by its owner.
    pub fn load_or_create(path: &Path, name: &str) -> Result<Self, IdentityError> {
        if path.exists() {
            return Self::load(path);
        }
        let id = Self::generate(name)?;
        id.save(path)?;
        Ok(id)
    }

    pub fn load(path: &Path) -> Result<Self, IdentityError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| IdentityError::Load { path: path.display().to_string(), why: e.to_string() })?;
        Self::from_pem(&text).map_err(|e| match e {
            IdentityError::Parse(why) => IdentityError::Load { path: path.display().to_string(), why },
            other => other,
        })
    }

    pub fn save(&self, path: &Path) -> Result<(), IdentityError> {
        crate::fsutil::write_private(path, self.to_pem().as_bytes())?;
        Ok(())
    }

    /// The certificate and private key as PEM. This is secret: store it
    /// encrypted (DPAPI on Windows) or in a file only the owner can read.
    pub fn to_pem(&self) -> String {
        format!("{}{}", pem("CERTIFICATE", &self.cert), pem("PRIVATE KEY", &self.key_pkcs8))
    }

    /// Reads what [`Identity::to_pem`] wrote.
    pub fn from_pem(text: &str) -> Result<Self, IdentityError> {
        let mut cert = None;
        let mut key = None;
        for p in pem_blocks(text) {
            match p.0.as_str() {
                "CERTIFICATE" => cert = Some(p.1),
                "PRIVATE KEY" => key = Some(p.1),
                _ => {}
            }
        }
        let (Some(cert), Some(key)) = (cert, key) else {
            return Err(IdentityError::Parse("it needs a CERTIFICATE and a PRIVATE KEY block".into()));
        };
        Self::from_parts(cert, key).map_err(IdentityError::Parse)
    }
}

fn pem(label: &str, der: &[u8]) -> String {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

fn pem_blocks(text: &str) -> Vec<(String, Vec<u8>)> {
    use base64::Engine;
    let mut out = Vec::new();
    let mut label: Option<String> = None;
    let mut body = String::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(l) = line.strip_prefix("-----BEGIN ").and_then(|l| l.strip_suffix("-----")) {
            label = Some(l.to_string());
            body.clear();
        } else if line.starts_with("-----END ") {
            if let Some(l) = label.take()
                && let Ok(der) = base64::engine::general_purpose::STANDARD.decode(&body)
            {
                out.push((l, der));
            }
        } else if label.is_some() {
            body.push_str(line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn pem_round_trip() {
        let a = Identity::generate("x").unwrap();
        let b = Identity::from_pem(&a.to_pem()).unwrap();
        assert_eq!(a.id(), b.id());
        assert_eq!(a.key_pkcs8, b.key_pkcs8);
        assert!(matches!(Identity::from_pem("nope"), Err(IdentityError::Parse(_))));
    }

    #[test]
    fn saves_and_loads_the_same_identity() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub/id.pem");
        let a = Identity::load_or_create(&p, "test").unwrap();
        let b = Identity::load_or_create(&p, "test").unwrap();
        assert_eq!(a.id(), b.id());
        assert_eq!(a.id().len(), 64);
        assert_ne!(Identity::generate("x").unwrap().id(), a.id());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn a_broken_file_is_an_error_not_a_new_key() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("id.pem");
        std::fs::write(&p, "nonsense").unwrap();
        assert!(Identity::load_or_create(&p, "x").is_err());
    }
}
