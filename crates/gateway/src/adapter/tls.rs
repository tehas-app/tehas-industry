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
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

/// What the settings give of the factories: each `adapter_spki` pin to its
/// factory, and every factory's binding by its name, for the rows file's
/// made pins: a made pin binds as its factory, never as a row.
#[derive(Clone, Debug)]
struct Given {
    pins: Pins,
    by_factory: BTreeMap<String, Bound>,
}

/// The factories' pins and bindings that the settings `s` give.
pub(crate) fn given_by(s: &settings::Settings) -> (Pins, BTreeMap<String, Bound>) {
    let mut pins = Pins::new();
    let mut by_factory = BTreeMap::new();
    for f in s.factories.values() {
        let bound = Bound {
            factory: f.name.clone(),
            repo: f.repo.clone(),
            origins: f.adapter_origins.clone(),
            own_app: f.app.is_some(),
            row: false,
            workshop: false,
        };
        by_factory.insert(f.name.clone(), bound.clone());
        for pin in &f.adapter_spki {
            pins.insert(*pin, bound.clone());
        }
    }
    (pins, by_factory)
}

/// The settings at `root` as they stand, or why they cannot be read now:
/// they do not load, or their files change. A lock of git's that a run left
/// behind stops no read: no run is under way, root reads the same files
/// beside it, and it may stay for good.
fn settings_now(root: &Path) -> Result<Given, String> {
    let (before, git) = settings::files_now(root);
    let read = settings::load(root);
    #[cfg(test)]
    pause_after_read(root);
    let (after, git_after) = settings::files_now(root);
    if git == Ok(true) || git_after == Ok(true) || before != after {
        return Err("a git run changes them now".to_owned());
    }
    let s =
        read.map_err(|why| format!("they do not load: {}", why.to_string().replace('\n', "; ")))?;
    let (pins, by_factory) = given_by(&s);
    Ok(Given { pins, by_factory })
}

/// The least between two reads of the settings while the rows file stays
/// the same: a read that did not go well is tried again after it, however
/// many connections come meanwhile.
const AGAIN: Duration = Duration::from_secs(10);

/// The log's word when a refusal is over.
const GOOD_AGAIN: &str = "the settings and the rows were read, and the pins are as they name them";

/// How often the rows file is looked at with no connection to ask for it.
const LOOK: Duration = Duration::from_secs(5);

/// Look at the rows file for ever, every [`LOOK`]: a pull counts also where
/// nothing connects before the next one.
pub(crate) async fn look(live: Arc<LivePins>) {
    let mut every = tokio::time::interval(LOOK);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let live = Arc::clone(&live);
        let _ = tokio::task::spawn_blocking(move || live.refresh()).await;
    }
}

/// The pins the listener serves: the settings' own, with the rows file
/// read again beneath them. Root writes that file anew at the end of every
/// pull of the settings, also where its text stays the same, so a new
/// stamp of it is the word to read the settings again too. Each request
/// looks at the file's time again rather than trusting an earlier read, and
/// so does [`look`] with no request; a client that shows a key the last read
/// did not see reads it again before it is refused. A file that does not
/// read keeps the old rows and says so, in a word a test can read back.
/// Until the settings and the file have both read well, both are read again
/// after [`AGAIN`]. A file that cannot be looked at is one that does not
/// read: the rows stay, a pin that was refused is refused still, and one that
/// leaves the settings goes.
#[derive(Debug)]
pub(crate) struct LivePins {
    /// The settings folder. None keeps what the settings gave at the start.
    settings: Option<PathBuf>,
    /// The rows file, when one stands where root writes it.
    file: Option<PathBuf>,
    state: Mutex<State>,
    /// How many times the settings were read.
    #[cfg(test)]
    reads: std::sync::atomic::AtomicUsize,
}

/// What the last read of the rows saw, and the last refusal said.
#[derive(Debug)]
struct State {
    /// What the last good read of the settings gave.
    given: Given,
    /// The settings' pins with the file's added to them.
    pins: Pins,
    /// The file's stamp at the last read: its time, inode and length
    /// together, None where no file stood, or why it could not be looked at.
    /// The same stamp means the same file. None before the first read.
    seen: Option<Look>,
    /// Why that read did not get the settings, where it did not.
    unread: Option<String>,
    /// When to read again although the stamp is the same: the settings did
    /// not read, or the rows were refused.
    again: Option<Instant>,
    /// Counts the reads committed: a read that another one passed is not.
    commits: u64,
    /// The last refusal said, so the same one is not said on every
    /// request.
    said: Option<String>,
    /// The lines the log was given.
    #[cfg(test)]
    log: Vec<String>,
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
            settings: None,
            file,
            state: Mutex::new(State {
                given: Given {
                    pins: base,
                    by_factory,
                },
                pins,
                seen: None,
                unread: None,
                again: None,
                commits: 0,
                said: None,
                #[cfg(test)]
                log: Vec::new(),
            }),
            #[cfg(test)]
            reads: std::sync::atomic::AtomicUsize::new(0),
        })
    }

    /// The same pins, with the settings folder to read them again from.
    pub(crate) fn with_settings(self, settings: Option<PathBuf>) -> LivePins {
        LivePins { settings, ..self }
    }

    /// Read again where the file's stamp moved since the last read, or
    /// where that read did not go well and its pause is over: a request
    /// looks at the rows again rather than trusting what an earlier read
    /// saw.
    pub(crate) fn refresh(&self) {
        let Some(path) = &self.file else {
            return;
        };
        let stamp = file_stamp(path);
        if self.state.lock().unwrap().settled(&stamp) {
            return;
        }
        self.reload(false);
    }

    /// Whether `pin` stands in the rows, reading them again first when it
    /// is not among what the last read saw.
    pub(crate) fn admits(&self, pin: &[u8; 32]) -> bool {
        if self.stands(pin) {
            return true;
        }
        self.reload(true);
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

    /// Test only: end the pause before the next read.
    #[cfg(test)]
    pub(crate) fn wait(&self) {
        let again = &mut self.state.lock().unwrap().again;
        if again.is_some() {
            *again = Some(Instant::now());
        }
    }

    /// Test only: the lines the log was given.
    #[cfg(test)]
    pub(crate) fn log(&self) -> Vec<String> {
        self.state.lock().unwrap().log.clone()
    }

    /// Test only: how many times the settings were read.
    #[cfg(test)]
    pub(crate) fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Read the file whole: the settings' pins with its additions, or,
    /// when it does not read or lies about its shape, the old rows kept
    /// and the refusal said. The settings are read with it where its stamp
    /// is a new one or the pause of a read that did not go well is over; a
    /// key nobody pinned (`asked`) has the file alone read again, since that
    /// is no word of a pull. Settings that cannot be read keep the pins they
    /// gave last, and the reason is said.
    ///
    /// Nothing is read under the state's lock. The file's stamp is taken
    /// before the read and again at the commit, with the count of the
    /// commits that read the settings: where the file moved or such a read
    /// was committed meanwhile, this one is dropped and looked at anew. So the pins that stand and the
    /// stamp they stand at describe one and the same image, and a slow read
    /// brings no revoked pin back.
    fn reload(&self, mut asked: bool) {
        let Some(path) = &self.file else {
            return;
        };
        loop {
            let stamp = file_stamp(path);
            let (mut given, mut unread, commits, whole) = {
                let mut state = self.state.lock().unwrap();
                let whole = !state.settled(&stamp);
                if !whole && !asked {
                    return;
                }
                if whole && state.seen.as_ref() == Some(&stamp) {
                    // The pause is over for one reader, not for each that
                    // comes while it reads.
                    state.again = Some(Instant::now() + AGAIN);
                }
                (
                    state.given.clone(),
                    state.unread.clone(),
                    state.commits,
                    whole,
                )
            };
            if whole && let Some(root) = &self.settings {
                #[cfg(test)]
                self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                unread = match settings_now(root) {
                    Ok(now) => {
                        given = now;
                        None
                    }
                    Err(why) => Some(format!(
                        "the factories' pins stay as the settings gave them last: {why}"
                    )),
                };
            }
            let rows = gather(path, &given);
            let mut state = self.state.lock().unwrap();
            if state.commits != commits || file_stamp(path) != stamp {
                // What was asked is answered by the read that came between,
                // or by the next one of the file that moved.
                asked = false;
                continue;
            }
            let new = state.seen.as_ref() != Some(&stamp);
            let refused = state.commit(given, rows, new).map(|why| {
                format!("{why}, and a new pin of the settings waits until they are read")
            });
            let why: Vec<String> = refused.into_iter().chain(unread.clone()).collect();
            if why.is_empty() {
                state.again = None;
            } else if whole || state.again.is_none() {
                state.again = Some(Instant::now() + AGAIN);
            }
            state.seen = Some(stamp);
            state.unread = unread;
            // A read of the rows alone says nothing new of the settings, so it
            // stops no read of them that is under way.
            state.commits += u64::from(whole);
            state.say((!why.is_empty()).then(|| why.join("; ")));
            return;
        }
    }
}

impl State {
    /// Whether the last read was of the file with `stamp` and nothing is to
    /// be read again yet.
    fn settled(&self, stamp: &Look) -> bool {
        self.seen.as_ref() == Some(stamp) && self.again.is_none_or(|at| at > Instant::now())
    }

    /// Take what one read gave: the settings' pins, and with them the rows.
    /// Refused rows stay as they were, and the refusal is the answer; a pin
    /// that the settings gave before then goes with them or binds as they
    /// have it now, and one that is new waits for the rows. The words of
    /// what the file skips are logged where it is a `new` one.
    fn commit(&mut self, given: Given, rows: Gathered, new: bool) -> Option<String> {
        let before = std::mem::replace(&mut self.given, given);
        match rows {
            Ok((pins, skipped)) => {
                self.pins = pins;
                for why in skipped.iter().filter(|_| new) {
                    eprintln!("adapter listener: {why}");
                }
                None
            }
            Err(why) => {
                for pin in before.pins.keys() {
                    if self.pins.get(pin).is_none_or(|bound| bound.row) {
                        continue;
                    }
                    match self.given.pins.get(pin) {
                        Some(now) => self.pins.insert(*pin, now.clone()),
                        None => self.pins.remove(pin),
                    };
                }
                Some(why)
            }
        }
    }

    /// Log `why` once: the same refusal is not said at every look, and the
    /// first look after it that finds nothing to refuse is said too.
    fn say(&mut self, why: Option<String>) {
        if self.said != why {
            let line = why.as_deref().unwrap_or(GOOD_AGAIN);
            eprintln!("adapter listener: {line}");
            #[cfg(test)]
            self.log.push(line.to_owned());
            self.said = why;
        }
    }
}

/// What [`gather`] answers: the pins and the words of what the file skipped,
/// or why the rows are refused.
type Gathered = Result<(Pins, Vec<String>), String>;

/// One read of the rows: the settings' pins with the file's added to
/// them, or the words of the refusal when the file does not read or
/// gives a pin the settings give too.
fn gather(path: &Path, given: &Given) -> Gathered {
    let stands = file_stamp(path).map_err(|e| format!("{e}; the rows keep the last read"))?;
    if stands.is_none() {
        return Ok((given.pins.clone(), Vec::new()));
    }
    let (added, said) = read_rows(path, &given.by_factory)
        .map_err(|e| format!("{e}; the rows keep the last read"))?;
    #[cfg(test)]
    pause_after_read(path);
    let mut merged = given.pins.clone();
    for (pin, bound) in added {
        if given.pins.contains_key(&pin) {
            return Err(format!(
                "rows: {} gives the pin {} of {} while the settings give it too; the rows keep the last read",
                path.display(),
                hex_of(&pin),
                bound.factory
            ));
        }
        merged.insert(pin, bound);
    }
    Ok((merged, said))
}

/// The rows file's stamp: its time, inode and length, taken from one
/// look at its metadata, so a file replaced by rename is a different
/// file even when its time was kept or set back. A file that stands
/// nowhere has no stamp, so its coming back is a change too.
type Stamp = (std::time::SystemTime, u64, u64);

/// One look at the rows file: its stamp, None where no file stands, or why
/// nobody can tell. A folder this user may not enter hides the file, and
/// hidden is not gone.
type Look = Result<Option<Stamp>, String>;

fn file_stamp(path: &Path) -> Look {
    use std::os::unix::fs::MetadataExt;
    let hidden = |e| format!("the rows file {} cannot be looked at: {e}", path.display());
    let meta = match path.metadata() {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(hidden(e)),
    };
    let modified = meta.modified().map_err(hidden)?;
    Ok(Some((modified, meta.ino(), meta.len())))
}

/// Test only: the pauses that stand, each by the path it is for, with the
/// word that a read reached it and the word that lets the read go. A law
/// crosses two reads by one on purpose, without any wait by time. Nothing
/// outside a test reads it.
#[cfg(test)]
type ReadPause = (
    PathBuf,
    std::sync::mpsc::Sender<()>,
    std::sync::mpsc::Receiver<()>,
);

#[cfg(test)]
static PAUSES: Mutex<Vec<ReadPause>> = Mutex::new(Vec::new());

/// Test only: plant the pause on the first read of `path`, the rows file or
/// the settings folder. It gives back the word that the read has been done
/// and the word that lets it go.
#[cfg(test)]
pub(crate) fn plant_read_pause(
    path: &Path,
) -> (std::sync::mpsc::Receiver<()>, std::sync::mpsc::Sender<()>) {
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (resume_tx, resume_rx) = std::sync::mpsc::channel();
    let pause = (path.to_path_buf(), entered_tx, resume_rx);
    PAUSES.lock().unwrap().push(pause);
    (entered_rx, resume_tx)
}

/// Wait, when a law planted it, between the read of `path` and its commit.
/// A pause is one read deep: the reload's own newer read must not wait
/// behind it.
#[cfg(test)]
fn pause_after_read(path: &Path) {
    let mut pauses = PAUSES.lock().unwrap();
    let Some(at) = pauses.iter().position(|(on, ..)| on == path) else {
        return;
    };
    let (_, entered, resume) = pauses.remove(at);
    drop(pauses);
    let _ = entered.send(());
    let _ = resume.recv();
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
