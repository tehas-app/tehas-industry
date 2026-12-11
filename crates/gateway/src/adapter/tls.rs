//! The adapter listener's TLS (spec 5.3 and 10.4): TLS 1.3, or 1.2 with
//! AEAD suites only; no 0-RTT early data and no resumption, so every
//! connection shows its certificate again; no renegotiation, which rustls
//! never does; ALPN `http/1.1` alone. A client certificate is required, and
//! it is taken by its pinned SPKI alone, with no CA chain: its subject
//! public key's sha256 must be one factory's pin (`adapter_spki`, the
//! current and the next during a rotation). The handshake's signature is
//! checked against that key, so a client shows it holds the key, not only
//! the certificate.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use rustls::client::danger::HandshakeSignatureValid;
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms, ring};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{NoServerSessionStorage, ServerConfig};
use rustls::{
    CertificateError, DigitallySignedStruct, DistinguishedName, Error, SignatureScheme, version,
};
use sha2::{Digest, Sha256};

/// The one application protocol the listener speaks.
pub(crate) const ALPN: &[u8] = b"http/1.1";

/// A factory a certificate maps to: its name, its one repository and the
/// origins its requests may reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bound {
    pub(crate) factory: String,
    pub(crate) repo: String,
    /// The factory's `adapter_origins`: each host it may reach, with its
    /// `credential` flag.
    pub(crate) origins: std::collections::BTreeMap<String, bool>,
    /// The factory acts as its own App (`[github]` in its factory.toml),
    /// whose key the gateway does not hold.
    pub(crate) own_app: bool,
}

/// The pins: each a sha256 of a subject public key, to the factory it is.
pub(crate) type Pins = BTreeMap<[u8; 32], Bound>;

/// The sha256 of a certificate's subject public key, the whole DER of its
/// `SubjectPublicKeyInfo`. None for a certificate that does not parse.
pub(crate) fn spki_sha256(cert: &CertificateDer<'_>) -> Option<[u8; 32]> {
    let parsed = webpki::EndEntityCert::try_from(cert).ok()?;
    Some(Sha256::digest(parsed.subject_public_key_info().as_ref()).into())
}

/// The provider the listener runs: ring's, with its suites narrowed to
/// the AEAD ones named here, so a later default that adds another suite
/// does not reach the listener.
pub(crate) fn provider() -> CryptoProvider {
    use ring::cipher_suite as s;
    CryptoProvider {
        cipher_suites: vec![
            s::TLS13_AES_256_GCM_SHA384,
            s::TLS13_AES_128_GCM_SHA256,
            s::TLS13_CHACHA20_POLY1305_SHA256,
            s::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
            s::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
            s::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
            s::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
            s::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
            s::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
        ],
        ..ring::default_provider()
    }
}

/// The certificate chain and key at these paths, PEM.
pub(crate) fn read_identity(
    cert: &Path,
    key: &Path,
) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), String> {
    let chain = CertificateDer::pem_file_iter(cert)
        .and_then(|it| it.collect::<Result<Vec<_>, _>>())
        .map_err(|e| format!("adapter_cert {}: {e}", cert.display()))?;
    if chain.is_empty() {
        return Err(format!(
            "adapter_cert {}: no certificate in it",
            cert.display()
        ));
    }
    // The error names the path alone: the key's text is never said.
    let key = PrivateKeyDer::from_pem_file(key)
        .map_err(|_| format!("adapter_cert_key {}: no private key read", key.display()))?;
    Ok((chain, key))
}

/// The listener's server config: `chain` and `key` as its identity, and a
/// client certificate required, taken by `pins`.
pub(crate) fn server_config(
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
    pins: Arc<Pins>,
) -> Result<ServerConfig, String> {
    let provider = Arc::new(provider());
    let verifier = PinVerifier {
        pins,
        algorithms: provider.signature_verification_algorithms,
    };
    let mut config = ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&version::TLS13, &version::TLS12])
        .map_err(|e| format!("adapter TLS: {e}"))?
        .with_client_cert_verifier(Arc::new(verifier))
        .with_single_cert(chain, key)
        .map_err(|e| format!("adapter_cert and adapter_cert_key: {e}"))?;
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.max_early_data_size = 0;
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(NoServerSessionStorage {});
    Ok(config)
}

/// Takes a client certificate by its pinned SPKI alone.
#[derive(Debug)]
struct PinVerifier {
    pins: Arc<Pins>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ClientCertVerifier for PinVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn offer_client_auth(&self) -> bool {
        true
    }

    fn client_auth_mandatory(&self) -> bool {
        true
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        match spki_sha256(end_entity) {
            Some(pin) if self.pins.contains_key(&pin) => Ok(ClientCertVerified::assertion()),
            Some(_) => Err(Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            )),
            None => Err(Error::InvalidCertificate(CertificateError::BadEncoding)),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}
