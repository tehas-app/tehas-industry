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
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use rustls::client::danger::HandshakeSignatureValid;
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms, ring};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, UnixTime};
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{NoServerSessionStorage, ServerConfig};
use rustls::{
    CertificateError, DigitallySignedStruct, DistinguishedName, Error, SignatureScheme, version,
};
use serde::Deserialize;

/// The one application protocol the listener speaks.
pub(crate) const ALPN: &[u8] = b"http/1.1";

/// A factory a certificate maps to: its name, its one repository and the
/// origins its requests may reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bound {
    pub(crate) factory: String,
    pub(crate) repo: String,
    /// The factory's `adapter_origins`: each host it may reach, with its
    /// `credential` flag. `None` for a row and for a factory whose settings
    /// write no list: those reach the origins of the vetted entry. A
    /// written list is held to as it stands, an empty one reaches nothing.
    pub(crate) origins: Option<std::collections::BTreeMap<String, bool>>,
    /// The factory acts as its own App (`[adapter]` in its factory.toml),
    /// whose key the gateway does not hold.
    pub(crate) own_app: bool,
    /// Whether this is a row of the rows file rather than a factory of the
    /// settings: a row's connections stand in the rows' own room (#2913).
    pub(crate) row: bool,
    /// Whether this row is the workshop's: its key is kept in a container,
    /// so the one token handed to it reads the files of the settings
    /// repository, on that repository's row (#3113, #2923).
    pub(crate) workshop: bool,
}

/// The pins: each a sha256 of a subject public key, to the factory it is.
pub(crate) type Pins = BTreeMap<[u8; 32], Bound>;

/// The rows file root writes beside the certificate the listener keeps:
/// its rows and the pins of the factories made since the settings were
/// read. The same file the seam's reader reads.
pub(crate) const ROWS_PATH: &str = "/etc/industry/adapter/rows.json";

/// The place of a row whose key is kept in the workshop's container.
const WORKSHOP: &str = "workshop";

/// The one rows file version this reader takes.
const ROWS_API: u32 = 1;

/// The sha256 of a certificate's subject public key, the whole DER of its
/// `SubjectPublicKeyInfo`. None for a certificate that does not parse. The
/// settings' one reading, which also gives a factory the listener's own
/// pins (#1773).
pub(crate) fn spki_sha256(cert: &CertificateDer<'_>) -> Option<[u8; 32]> {
    settings::view::spki_sha256(cert)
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
/// client certificate required, taken by `live` — the settings' pins with
/// the rows file read again beneath them.
pub(crate) fn server_config(
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
    live: Arc<LivePins>,
) -> Result<ServerConfig, String> {
    let provider = Arc::new(provider());
    let verifier = PinVerifier {
        live,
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

/// Takes a client certificate by its pinned SPKI alone. A key the last
/// read did not see is not refused from memory: the rows are read again
/// first, so a row written since the gateway started is taken without a
/// restart.
#[derive(Debug)]
struct PinVerifier {
    live: Arc<LivePins>,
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
            Some(pin) if self.live.admits(&pin) => Ok(ClientCertVerified::assertion()),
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

/// The pins the listener serves: the settings' own, with the rows file
/// read again beneath them. Each request looks at the file's time again
/// rather than trusting an earlier read; a client that shows a key the
/// last read did not see reads it again before it is refused. A file that
/// does not read keeps the old rows and says so, in a word a test can
/// read back.
#[derive(Debug)]
pub(crate) struct LivePins {
    /// The pins the settings make: factories, each by its `adapter_spki`.
    base: Pins,
    /// The same bindings by factory name, for the file's made pins: a
    /// made pin binds as its factory, never as a row.
    by_factory: BTreeMap<String, Bound>,
    /// The rows file, when one stands where root writes it.
    file: Option<PathBuf>,
    state: Mutex<State>,
}

/// What the last read of the rows saw, and the last refusal said.
#[derive(Debug)]
struct State {
    /// The settings' pins with the file's added to them.
    pins: Pins,
    /// The file's stamp at the last read: its time, inode and length
    /// together. The same stamp means the same file.
    stamp: Option<Stamp>,
    /// The last refusal said, so the same one is not said on every
    /// request.
    said: Option<String>,
}

impl LivePins {
    /// The listener's pins at the start: `base` as the settings give
    /// them, with the file's rows and made pins added. An Err refuses
    /// the start: a pin the settings and the file both claim stands in
    /// two places, and a file that lies about its shape is no file.
    /// Absent file: the settings' pins alone, and the file is taken when
    /// it comes.
    pub(crate) fn new(
        base: Pins,
        by_factory: BTreeMap<String, Bound>,
        file: Option<PathBuf>,
    ) -> Result<LivePins, String> {
        let mut pins = base.clone();
        if let Some(path) = file.as_ref().filter(|p| p.exists()) {
            let (added, said) = read_rows(path, &by_factory)?;
            for why in said {
                eprintln!("adapter listener: {why}");
            }
            for (pin, bound) in added {
                if base.contains_key(&pin) {
                    return Err(format!(
                        "rows: {} gives the pin {} of {} while the settings give it too; a pin stands in one place",
                        path.display(),
                        hex_of(&pin),
                        bound.factory
                    ));
                }
                pins.insert(pin, bound);
            }
        }
        Ok(LivePins {
            base,
            by_factory,
            file,
            state: Mutex::new(State {
                pins,
                stamp: None,
                said: None,
            }),
        })
    }

    /// Whether the file's stamp moved since the last read, reading again
    /// when it did: a request looks at the rows again rather than
    /// trusting what an earlier read saw.
    pub(crate) fn refresh(&self) {
        let Some(path) = &self.file else {
            return;
        };
        let stamp = file_stamp(path);
        if self.state.lock().unwrap().stamp == stamp {
            return;
        }
        self.reload();
    }

    /// Whether `pin` stands in the rows, reading them again first when it
    /// is not among what the last read saw.
    pub(crate) fn admits(&self, pin: &[u8; 32]) -> bool {
        if self.stands(pin) {
            return true;
        }
        self.reload();
        self.stands(pin)
    }

    /// Whether `pin` stands in the rows as they were last read: a pin
    /// that is gone ends the connections it stands for.
    pub(crate) fn stands(&self, pin: &[u8; 32]) -> bool {
        self.state.lock().unwrap().pins.contains_key(pin)
    }

    /// The binding of `pin`, as the last read saw it.
    pub(crate) fn bound(&self, pin: &[u8; 32]) -> Option<Bound> {
        self.state.lock().unwrap().pins.get(pin).cloned()
    }

    /// The refusal the last read said, when the rows still stand on an
    /// older file. The laws read it back; the host hears it on the log.
    #[cfg(test)]
    pub(crate) fn said(&self) -> Option<String> {
        self.state.lock().unwrap().said.clone()
    }

    /// Read the file whole: the settings' pins with its additions, or,
    /// when it does not read or lies about its shape, the old rows kept
    /// and the refusal said. The file's stamp is read before the read
    /// and again under the lock, and the file is read again when it
    /// moved in between: the pins that stand and the stamp they stand
    /// at describe one and the same image, so a read that crossed a
    /// write cannot stamp old rows as new and hold a revoked pin past
    /// the next look.
    fn reload(&self) {
        let Some(path) = &self.file else {
            return;
        };
        let mut stamp = file_stamp(path);
        let mut fresh = match self.gather(path) {
            Ok(fresh) => fresh,
            Err(why) => return self.say(&why),
        };
        let mut state = self.state.lock().unwrap();
        loop {
            let now = file_stamp(path);
            if now == stamp {
                break;
            }
            // The file moved while it was being read: the newer image
            // is the one that may stand, with its own stamp beside it.
            // The newer read joins the commit under this same lock.
            stamp = now;
            fresh = match self.gather(path) {
                Ok(fresh) => fresh,
                Err(why) => {
                    drop(state);
                    return self.say(&why);
                }
            };
        }
        state.pins = fresh;
        state.stamp = stamp;
        state.said = None;
    }

    /// One read of the rows: the settings' pins with the file's added to
    /// them, or the words of the refusal when the file does not read or
    /// gives a pin the settings give too. It takes no lock of its own:
    /// the first read of a reload runs free of the state lock, the
    /// repeated one runs while the caller holds it and is short.
    fn gather(&self, path: &Path) -> Result<Pins, String> {
        if !path.exists() {
            return Ok(self.base.clone());
        }
        let (added, said) = read_rows(path, &self.by_factory)
            .map_err(|e| format!("the rows keep the last read: {e}"))?;
        #[cfg(test)]
        pause_after_read(path);
        let mut merged = self.base.clone();
        for (pin, bound) in added {
            if self.base.contains_key(&pin) {
                return Err(format!(
                    "rows: {} gives the pin {} of {} while the settings give it too; the rows keep the last read",
                    path.display(),
                    hex_of(&pin),
                    bound.factory
                ));
            }
            merged.insert(pin, bound);
        }
        for why in said {
            eprintln!("adapter listener: {why}");
        }
        Ok(merged)
    }

    /// Say `why` once: the same refusal is not said on every request.
    fn say(&self, why: &str) {
        let mut state = self.state.lock().unwrap();
        if state.said.as_deref() != Some(why) {
            eprintln!("adapter listener: {why}");
            state.said = Some(why.to_owned());
        }
    }
}

/// The rows file's stamp: its time, inode and length, taken from one
/// look at its metadata, so a file replaced by rename is a different
/// file even when its time was kept or set back. A file that stands
/// nowhere has no stamp, so its coming back is a change too.
type Stamp = (std::time::SystemTime, u64, u64);

fn file_stamp(path: &Path) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let meta = path.metadata().ok()?;
    Some((meta.modified().ok()?, meta.ino(), meta.len()))
}

/// Test only: the pause between a slow first read of the rows and its
/// commit. A law names the file, takes the two words it drives, and the
/// first read of that file waits there, so two reads can be crossed on
/// purpose, without any wait by time. Nothing outside a test reads it.
#[cfg(test)]
struct ReadPause {
    on: Mutex<Option<PathBuf>>,
    fired: AtomicBool,
    entered: Mutex<Option<std::sync::mpsc::Sender<()>>>,
    resume: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

#[cfg(test)]
impl ReadPause {
    const fn new() -> ReadPause {
        ReadPause {
            on: Mutex::new(None),
            fired: AtomicBool::new(false),
            entered: Mutex::new(None),
            resume: Mutex::new(None),
        }
    }
}

#[cfg(test)]
static PAUSE: ReadPause = ReadPause::new();

/// Test only: plant the pause on the first read of `path`. It gives back
/// the word that the read has been done and the word that lets it go.
#[cfg(test)]
pub(crate) fn plant_read_pause(
    path: &Path,
) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (resume_tx, resume_rx) = std::sync::mpsc::channel();
    *PAUSE.on.lock().unwrap() = Some(path.to_path_buf());
    PAUSE
        .fired
        .store(false, std::sync::atomic::Ordering::SeqCst);
    *PAUSE.entered.lock().unwrap() = Some(entered_tx);
    *PAUSE.resume.lock().unwrap() = Some(resume_rx);
    (entered_rx, resume_tx)
}

/// Test only: lift the pause. A pause left standing would hold the next
/// reader of that file.
#[cfg(test)]
pub(crate) fn lift_read_pause() {
    *PAUSE.on.lock().unwrap() = None;
    *PAUSE.entered.lock().unwrap() = None;
    *PAUSE.resume.lock().unwrap() = None;
}

/// Wait, when a law planted it, between the read of `path` and its
/// commit. The fired word keeps the pause one read deep: the reload's
/// own newer read must not wait behind it.
#[cfg(test)]
fn pause_after_read(path: &Path) {
    {
        let on = PAUSE.on.lock().unwrap();
        if on.as_deref() != Some(path) {
            return;
        }
    }
    if PAUSE.fired.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    if let Some(tx) = PAUSE.entered.lock().unwrap().take() {
        let _ = tx.send(());
    }
    if let Some(rx) = PAUSE.resume.lock().unwrap().as_ref() {
        let _ = rx.recv();
    }
}

/// The rows file read: the pins it adds, each to its binding, and the
/// words of what it skipped. Plain words for the caller to say: a file
/// that does not read, a row that is no row, one pin two places of the
/// file claim. The file's own shape is strict: it is written whole by
/// root, so a key this reader does not knows says a newer world wrote it,
/// and half a read is no read. The keys read nowhere stand named, so the
/// file stays the one file root writes for every reader.
/// What a read of the rows file gives or refuses: the pins it adds, each
/// to its binding, and the words of what it skipped.
type RowsRead = Result<(Vec<([u8; 32], Bound)>, Vec<String>), String>;

fn read_rows(path: &Path, by_factory: &BTreeMap<String, Bound>) -> RowsRead {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("the rows file {} does not read: {e}", path.display()))?;
    let file: RowsFile = serde_json::from_str(&text)
        .map_err(|e| format!("the rows file {} does not read: {e}", path.display()))?;
    if file.api != ROWS_API {
        return Err(format!(
            "the rows file {} names api {}, which this reader does not know (it takes {ROWS_API})",
            path.display(),
            file.api
        ));
    }
    let mut added: Vec<([u8; 32], Bound)> = Vec::new();
    let mut said = Vec::new();
    let mut ids: Vec<&str> = Vec::new();
    for (at, row) in file.rows.iter().enumerate() {
        if !is_row_id(&row.id) {
            return Err(format!(
                "the rows file {}: row {at} names id {:?}, which is not eight lower case hex digits",
                path.display(),
                row.id
            ));
        }
        if !is_place(&row.place) {
            return Err(format!(
                "the rows file {}: row {at} names place {:?}, which is neither host nor workshop",
                path.display(),
                row.place
            ));
        }
        if !is_repository(&row.repository) {
            return Err(format!(
                "the rows file {}: row {at} names repository {:?}, which is no owner/name",
                path.display(),
                row.repository
            ));
        }
        if ids.contains(&row.id.as_str()) {
            return Err(format!(
                "the rows file {}: row {at} repeats the id {}, which two rows may not share",
                path.display(),
                row.id
            ));
        }
        ids.push(row.id.as_str());
        let bound = Bound {
            factory: format!("industry:{}", row.id),
            repo: row.repository.clone(),
            origins: None,
            own_app: false,
            row: true,
            workshop: row.place == WORKSHOP,
        };
        for spki in &row.spki {
            let pin = pin_of_hex(path, spki)?;
            if added.iter().any(|(p, _)| p == &pin) {
                return Err(format!(
                    "the rows file {}: the pin {} stands in two places; a pin binds one thing",
                    path.display(),
                    spki
                ));
            }
            added.push((pin, bound.clone()));
        }
    }
    for entry in &file.factories {
        let Some(bound) = by_factory.get(&entry.factory) else {
            said.push(format!(
                "rows: {} names the factory {}, which the settings do not have; its pins bind nothing",
                path.display(),
                entry.factory
            ));
            continue;
        };
        for spki in &entry.spki {
            let pin = pin_of_hex(path, spki)?;
            if added.iter().any(|(p, _)| p == &pin) {
                return Err(format!(
                    "the rows file {}: the pin {} stands in two places; a pin binds one thing",
                    path.display(),
                    spki
                ));
            }
            added.push((pin, bound.clone()));
        }
    }
    Ok((added, said))
}

/// One pin of the file: 64 lower case hex digits.
fn pin_of_hex(path: &Path, spki: &str) -> Result<[u8; 32], String> {
    if spki.len() != 64
        || !spki
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(format!(
            "the rows file {} names spki {:?}, which is not 64 lower case hex digits",
            path.display(),
            spki
        ));
    }
    let mut pin = [0u8; 32];
    for (i, b) in pin.iter_mut().enumerate() {
        *b = u8::from_str_radix(&spki[2 * i..2 * i + 2], 16).map_err(|_| {
            format!(
                "the rows file {} names spki {:?}, which is not hex",
                path.display(),
                spki
            )
        })?;
    }
    Ok(pin)
}

/// A pin as the file writes it: 64 lower case hex digits.
fn hex_of(pin: &[u8; 32]) -> String {
    pin.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether `id` is eight lower case hex digits. The rows file's own rules,
/// which the seam's reader holds too: this crate reaches no crate of the
/// host's until a dependency line of its own lands, so each reader of the
/// one file holds its words.
fn is_row_id(id: &str) -> bool {
    id.len() == 8
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether `place` is one of the two places.
fn is_place(place: &str) -> bool {
    place == "host" || place == WORKSHOP
}

/// Whether `repository` is an `owner/name` of the plain words a repository
/// goes by. The setting's own rule owns the name; this only refuses what
/// could never be one.
fn is_repository(repository: &str) -> bool {
    match repository.split_once('/') {
        Some((owner, name)) => {
            !owner.is_empty()
                && !name.is_empty()
                && !owner.contains('/')
                && owner
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        }
        None => false,
    }
}

/// The file as it stands on the host. `deny_unknown_fields` is the refusal
/// of unknown keys; the keys this reader takes nothing from stand named
/// and unread, so the file can be the one file root writes for every
/// reader.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowsFile {
    api: u32,
    #[serde(default, rename = "listener")]
    _listener: Option<ListenerFile>,
    #[serde(default, rename = "credential")]
    _credential: Option<String>,
    #[serde(default, rename = "client")]
    _client: Option<String>,
    #[serde(default, rename = "also")]
    _also: Option<Vec<String>>,
    rows: Vec<RowFile>,
    #[serde(default)]
    factories: Vec<FactoryFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListenerFile {
    #[serde(rename = "name")]
    _name: String,
    #[serde(default, rename = "port")]
    _port: Option<u16>,
    #[serde(rename = "addresses")]
    _addresses: Vec<std::net::IpAddr>,
    #[serde(default, rename = "spki")]
    _spki: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowFile {
    id: String,
    place: String,
    repository: String,
    #[serde(default)]
    spki: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactoryFile {
    factory: String,
    #[serde(default)]
    spki: Vec<String>,
}
