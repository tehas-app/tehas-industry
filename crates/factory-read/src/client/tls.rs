//! The connection's TLS: 1.3 alone, no resumption and no early data, so each
//! connection shows its certificate and nothing is sent before it was looked
//! at. A certificate is taken by its pinned public key and the end that
//! stands beside the pin, and by the handshake's signature, which shows that
//! the other side has the private key. Names and authorities say nothing here.

use std::io;
use std::sync::Arc;
use std::time::SystemTime;

use rustls::client::Resumption;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{WebPkiSupportedAlgorithms, ring as provider, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::time_provider::TimeProvider;
use rustls::{
    CertificateError, ClientConfig, DigitallySignedStruct, Error, OtherError, PeerIncompatible,
    SignatureScheme, version,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use super::{Failure, Pin};

/// The one application protocol asked for.
const ALPN: &[u8] = b"http/1.1";

/// The system's clock. One that stands before the epoch gives no time, and
/// no certificate is taken without one.
#[derive(Debug)]
pub(super) struct SystemClock;

impl TimeProvider for SystemClock {
    fn current_time(&self) -> Option<UnixTime> {
        since_epoch(SystemTime::now())
    }
}

pub(super) fn since_epoch(now: SystemTime) -> Option<UnixTime> {
    let since = now.duration_since(SystemTime::UNIX_EPOCH);
    since.ok().map(UnixTime::since_unix_epoch)
}

/// What every connection to the factory with these `pins` begins with.
pub(super) fn config(
    pins: Vec<Pin>,
    clock: Arc<dyn TimeProvider>,
) -> Result<ClientConfig, Failure> {
    let provider = Arc::new(provider::default_provider());
    let verifier = PinVerifier {
        pins,
        algorithms: provider.signature_verification_algorithms,
    };
    let mut config = ClientConfig::builder_with_details(provider, clock)
        .with_protocol_versions(&[&version::TLS13])
        .map_err(|_| Failure::Unusable("this program's TLS"))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    config.alpn_protocols = vec![ALPN.to_vec()];
    config.resumption = Resumption::disabled();
    config.enable_early_data = false;
    Ok(config)
}

/// The connection after its handshake, with the certificate taken.
pub(super) async fn shake<S: AsyncRead + AsyncWrite + Unpin>(
    config: &Arc<ClientConfig>,
    name: &ServerName<'static>,
    stream: S,
) -> Result<TlsStream<S>, Failure> {
    TlsConnector::from(Arc::clone(config))
        .connect(name.clone(), stream)
        .await
        .map_err(|e| failure(&e))
}

/// What a handshake that did not end well means.
fn failure(e: &io::Error) -> Failure {
    match e.get_ref().and_then(|e| e.downcast_ref::<Error>()) {
        None => Failure::NotReached,
        // With no time the end cannot be judged, so it counts as passed.
        Some(Error::FailedToGetCurrentTime) => Failure::Ended(None),
        Some(Error::InvalidCertificate(CertificateError::Other(OtherError(why)))) => why
            .downcast_ref::<Failure>()
            .cloned()
            .unwrap_or(Failure::NotUnderstood),
        Some(_) => Failure::NotUnderstood,
    }
}

/// `why` as the verifier says it, for [`failure`] to find again.
fn refused(why: Failure) -> Error {
    Error::InvalidCertificate(CertificateError::Other(OtherError(Arc::new(why))))
}

/// Takes a certificate by its pin, until the pin's end.
#[derive(Debug)]
struct PinVerifier {
    pins: Vec<Pin>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl PinVerifier {
    /// The hash of the public key in `cert`.
    fn shown(&self, cert: &CertificateDer<'_>) -> Result<[u8; 32], Error> {
        let parsed = ParsedCertificate::try_from(cert).map_err(|_| self.not_ours(None))?;
        let key = parsed.subject_public_key_info();
        let hash = ring::digest::digest(&ring::digest::SHA256, key.as_ref());
        hash.as_ref().try_into().map_err(|_| self.not_ours(None))
    }

    fn not_ours(&self, seen: Option<[u8; 32]>) -> Error {
        let held = self.pins.clone();
        refused(Failure::NotThisFactory { seen, held })
    }
}

impl ServerCertVerifier for PinVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let shown = self.shown(end_entity)?;
        // A pin given twice is good until the earlier end.
        let same = self.pins.iter().filter(|pin| pin.spki == shown);
        let Some(pin) = same.min_by_key(|pin| pin.ends) else {
            return Err(self.not_ours(Some(shown)));
        };
        if u64::try_from(pin.ends).map_or(true, |ends| now.as_secs() > ends) {
            return Err(refused(Failure::Ended(Some(pin.clone()))));
        }
        Ok(ServerCertVerified::assertion())
    }

    /// TLS 1.2 is never agreed on.
    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(PeerIncompatible::ServerDoesNotSupportTls12Or13.into())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(message, cert, dss, &self.algorithms).map_err(|e| match e {
            Error::InvalidCertificate(_) => match self.shown(cert) {
                Ok(shown) => self.not_ours(Some(shown)),
                Err(unread) => unread,
            },
            other => other,
        })
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}
