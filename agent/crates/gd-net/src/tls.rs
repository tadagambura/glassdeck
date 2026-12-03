//! TLS 1.3 configuration with pinned self-signed identities on both sides.
//!
//! There is no certificate authority. The server accepts any client
//! certificate at the TLS layer (proof of key possession is still checked by
//! TLS); whether that key belongs to a paired deck is decided per request
//! against the device store. The client accepts only the server key it pinned
//! at pairing, or, while pairing, records whichever key it saw so SPAKE2 can
//! confirm it.

use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms, verify_tls13_signature};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{ClientConfig, DigitallySignedStruct, DistinguishedName, Error, ServerConfig, SignatureScheme};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};

use crate::identity::{Identity, spki_id};

// ring rather than aws-lc-rs: it builds on Windows without CMake/NASM, which
// the EliteBook deck needs. rustls deprecates it only for lacking post-quantum
// key exchange; revisit when the deck toolchain can take aws-lc-rs.
#[allow(deprecated)]
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

#[allow(deprecated)]
fn algorithms() -> WebPkiSupportedAlgorithms {
    rustls::crypto::ring::default_provider().signature_verification_algorithms
}

#[derive(Debug)]
struct AnyClientKey {
    algs: WebPkiSupportedAlgorithms,
}

impl ClientCertVerifier for AnyClientKey {
    fn offer_client_auth(&self) -> bool {
        true
    }
    fn client_auth_mandatory(&self) -> bool {
        false
    }
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }
    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        spki_id(end_entity).ok_or(Error::General("unreadable client certificate".into()))?;
        Ok(ClientCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _m: &[u8],
        _c: &CertificateDer<'_>,
        _d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.2 is not allowed".into()))
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.algs)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

/// Server certificate check for the deck: matches the pinned id, and records
/// the id it saw (needed while pairing, when there is no pin yet).
#[derive(Debug)]
pub struct PinnedServerKey {
    pin: Option<String>,
    seen: Mutex<Option<String>>,
    algs: WebPkiSupportedAlgorithms,
}

impl PinnedServerKey {
    pub fn pinned(id: &str) -> Arc<Self> {
        Arc::new(Self { pin: Some(id.to_string()), seen: Mutex::new(None), algs: algorithms() })
    }

    /// For pairing only: accept any key, to be confirmed by SPAKE2.
    pub fn unpinned() -> Arc<Self> {
        Arc::new(Self { pin: None, seen: Mutex::new(None), algs: algorithms() })
    }

    pub fn seen(&self) -> Option<String> {
        self.seen.lock().ok().and_then(|s| s.clone())
    }
}

impl ServerCertVerifier for PinnedServerKey {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let id = spki_id(end_entity).ok_or(Error::General("unreadable server certificate".into()))?;
        if let Some(pin) = &self.pin
            && *pin != id
        {
            return Err(Error::General("this is not the paired PC".into()));
        }
        if let Ok(mut s) = self.seen.lock() {
            *s = Some(id);
        }
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _m: &[u8],
        _c: &CertificateDer<'_>,
        _d: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::General("TLS 1.2 is not allowed".into()))
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.algs)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

pub fn server_config(identity: &Identity) -> Result<Arc<ServerConfig>, Error> {
    let cfg = ServerConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(Arc::new(AnyClientKey { algs: algorithms() }))
        .with_single_cert(vec![identity.cert()], identity.key())?;
    Ok(Arc::new(cfg))
}

pub fn client_config(identity: &Identity, verifier: Arc<PinnedServerKey>) -> Result<Arc<ClientConfig>, Error> {
    let cfg = ClientConfig::builder_with_provider(provider())
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_client_auth_cert(vec![identity.cert()], identity.key())?;
    Ok(Arc::new(cfg))
}
