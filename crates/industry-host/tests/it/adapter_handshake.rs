//! The whole seam in one run: the certificates the product makes itself,
//! the units it renders itself, and a real rustls handshake over them.
//! Every certificate here is made by `cert_make` and `ensure_cert` through
//! the product's own runner at this run, no fixture bytes stand; the row
//! dials as the console's client does, by the Pinned rules read off its
//! unit, and the listener takes clients as the gateway's listener does, by
//! the rows' pins alone.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex, OnceLock};

use rustls::client::Resumption;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, WebPkiSupportedAlgorithms, ring};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::server::{NoServerSessionStorage, ServerConfig, ServerConnection};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, DistinguishedName,
    Error, SignatureScheme, version,
};

use provision::Output;
use provision::create::{Runner, System};
use provision::layout::Layout;

/// The host as the product's own runner sees it: the certificate commands
/// run as they do on a host, `install` makes its folders, and users, units
/// and systemd answer as where nothing stands yet. The listener key's
/// group names a user no test host has; the running user's own group
/// stands for it, the bytes of the pair untouched.
#[derive(Default)]
struct Prod {
    machines: provision::FakeMachines,
    calls: RefCell<Vec<String>>,
}

fn group() -> &'static str {
    static G: OnceLock<String> = OnceLock::new();
    G.get_or_init(|| {
        let out = std::process::Command::new("id")
            .arg("-gn")
            .output()
            .expect("id -gn");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    })
}

fn said(status: i32) -> Output {
    Output {
        status: Some(status),
        ..Output::default()
    }
}

impl Runner for Prod {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        &self.machines
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.calls
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        match program {
            "sh" => {
                let line = args
                    .get(1)
                    .cloned()
                    .unwrap_or_default()
                    .replace("chgrp industry ", &format!("chgrp {} ", group()));
                <System as Runner>::ask(&System, "sh", &["-c".to_owned(), line])
            }
            "id" => Ok(said(1)),
            "useradd" | "systemctl" | "install" => {
                if program == "install"
                    && let Some(dir) = args.last()
                {
                    std::fs::create_dir_all(dir)?;
                }
                Ok(said(0))
            }
            _ => Ok(said(0)),
        }
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }
}

/// `from`'s tree under `to`.
fn copy(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), &t).unwrap();
        }
    }
}

/// The pin a file's first certificate carries, as the two sides read pins.
fn pin_at(path: &std::path::Path) -> [u8; 32] {
    let der = CertificateDer::pem_file_iter(path)
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    settings::view::spki_sha256(der.as_ref()).expect("the certificate parses and carries a pin")
}

fn hex(pin: &[u8; 32]) -> String {
    pin.iter().map(|b| format!("{b:02x}")).collect()
}

fn pin_of_hex(s: &str) -> [u8; 32] {
    assert_eq!(s.len(), 64, "{s} is no pin");
    let mut pin = [0u8; 32];
    for (i, b) in pin.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex");
    }
    pin
}

/// The listener's taking of a client, as the gateway's adapter listener
/// does it (gateway's `PinVerifier`): a client certificate required, taken
/// by its pinned SPKI alone, no CA chain; the admitted pin recorded for
/// the law to read.
#[derive(Debug)]
struct RowsVerifier {
    pins: BTreeSet<[u8; 32]>,
    admitted: Mutex<Option<[u8; 32]>>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ClientCertVerifier for RowsVerifier {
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
        match settings::view::spki_sha256(end_entity.as_ref()) {
            Some(pin) if self.pins.contains(&pin) => {
                *self.admitted.lock().unwrap() = Some(pin);
                Ok(ClientCertVerified::assertion())
            }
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

/// The row's taking of the listener, as the console's adapter does it
/// (`Pinned`): one of the pinned keys, the name it was told, the
/// certificate naming that name among its subject alternative names.
#[derive(Debug)]
struct Pinned {
    name: ServerName<'static>,
    pins: Vec<[u8; 32]>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let refused =
            || Error::InvalidCertificate(CertificateError::ApplicationVerificationFailure);
        if *server_name != self.name {
            return Err(refused());
        }
        let pin = settings::view::spki_sha256(end_entity.as_ref()).ok_or_else(refused)?;
        if !self.pins.contains(&pin) {
            return Err(refused());
        }
        let parsed = ParsedCertificate::try_from(end_entity).map_err(|_| refused())?;
        rustls::client::verify_server_name(&parsed, &self.name).map_err(|_| refused())?;
        Ok(ServerCertVerified::assertion())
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

/// The suites the listener runs, the gateway's own words.
fn provider() -> CryptoProvider {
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
            s::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
        ],
        ..ring::default_provider()
    }
}

/// Drive both sides in memory until the handshake ends; the refusal of
/// either end comes back as its error.
fn pump(client: &mut ClientConnection, server: &mut ServerConnection) -> Result<(), Error> {
    let mut to_server = Vec::new();
    let mut to_client = Vec::new();
    for _ in 0..64 {
        while client.write_tls(&mut to_server).unwrap() > 0 {}
        while server.write_tls(&mut to_client).unwrap() > 0 {}
        let mut progressed = false;
        if !to_server.is_empty() {
            let mut cur = io::Cursor::new(&to_server);
            while server.read_tls(&mut cur).unwrap() > 0 {
                server.process_new_packets()?;
                progressed = true;
            }
            to_server.clear();
        }
        if !to_client.is_empty() {
            let mut cur = io::Cursor::new(&to_client);
            while client.read_tls(&mut cur).unwrap() > 0 {
                client.process_new_packets()?;
                progressed = true;
            }
            to_client.clear();
        }
        if !client.is_handshaking() && !server.is_handshaking() {
            return Ok(());
        }
        if !progressed {
            break;
        }
    }
    Err(Error::General("the handshake did not end".to_owned()))
}

/// The whole seam end to end: the product makes the certificates and
/// renders the units, each row's unit dials by its own file's listener
/// pins, and the handshake says the trust those names promise: the row's
/// client, pinned by its unit, reaches the listener of the file beside
/// that unit, and the listener takes that row alone.
#[test]
fn a_dial_by_the_units_pins_reaches_the_listener_the_file_vouches_for() {
    let d = testing::TestDir::new("adapter-handshake");
    let at = d.path().join("settings");
    copy(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &at,
    );
    let s = settings::load(&at).expect("the example loads");
    let l = Layout::under(&d);
    let prod = Prod::default();
    let hosts = industry_host::adapter::sync(
        &prod,
        &l,
        &s,
        &settings::view::Named {
            settings: "acme/settings",
            backlog: None,
            components: &[],
            code_host: Some("https://github.com/"),
        },
        &crate::common::carried_pin(),
        None,
        &mut |_| {},
    )
    .unwrap();
    assert!(hosts.failures.is_empty(), "{:?}", hosts.failures);
    let doc = industry_host::adapter::read_rows(&l).unwrap().unwrap();
    assert_eq!(doc.rows.len(), 2, "{:?}", doc.rows);

    // The listener's certificate, made by the product, answers the file:
    // its pin stands in the listener entry, and within its dates.
    let cert = industry_host::adapter::etc(&l).join("listener.pem");
    let key = industry_host::adapter::etc(&l).join("listener.key");
    let listener = pin_at(&cert);
    assert_eq!(doc.listener.spki, [hex(&listener)], "{:?}", doc.listener);
    let days = <System as Runner>::ask(
        &System,
        "sh",
        &[
            "-c".to_owned(),
            format!("openssl x509 -checkend 0 -noout -in {}", cert.display()),
        ],
    )
    .unwrap();
    assert!(days.ok(), "the made certificate is out of its dates");

    // Every row: its entry carries its own client pin, and its unit dials
    // by the listener pins of this very file.
    let unit_pins = |id: &str| -> Vec<String> {
        let at = l
            .units()
            .join(industry_host::adapter::adapter_unit_name(id));
        let text = std::fs::read_to_string(&at).unwrap();
        let mark = "Environment=\"TEHAS_ADAPTER_UPSTREAM_SPKI=";
        let at = text
            .find(mark)
            .unwrap_or_else(|| panic!("the unit of {id} dials by no pins:\n{text}"));
        text[at + mark.len()..]
            .split('"')
            .next()
            .unwrap()
            .split(' ')
            .map(str::to_owned)
            .collect()
    };
    for row in &doc.rows {
        let client = industry_host::adapter::cert_dir(&l, &row.id).join("client.pem");
        assert_eq!(
            row.spki,
            [hex(&pin_at(&client))],
            "the entry of {}",
            row.repository
        );
        assert_eq!(
            unit_pins(&row.id),
            doc.listener.spki,
            "the unit of {} does not dial by its own file's listener pins",
            row.repository
        );
    }

    // The handshake. The listener stands on the made certificate and takes
    // clients by the rows' pins alone; the row dials by the pins its unit
    // names, under the listener's own name.
    let name = settings::view::listener_of(&s).0;
    let provider = Arc::new(provider());
    let verifier = Arc::new(RowsVerifier {
        pins: doc
            .rows
            .iter()
            .flat_map(|r| r.spki.iter().map(|p| pin_of_hex(p)))
            .collect(),
        admitted: Mutex::new(None),
        algorithms: provider.signature_verification_algorithms,
    });
    let mut server_config = Arc::new(
        ServerConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&version::TLS13, &version::TLS12])
            .unwrap()
            .with_client_cert_verifier(verifier.clone())
            .with_single_cert(
                CertificateDer::pem_file_iter(&cert)
                    .unwrap()
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap(),
                PrivateKeyDer::from_pem_file(&key).unwrap(),
            )
            .unwrap(),
    );
    // The listener's own words: ALPN http/1.1, no tickets, no resumption,
    // no early data, as the gateway's `server_config` sets them.
    {
        let sc = Arc::get_mut(&mut server_config).unwrap();
        sc.alpn_protocols = vec![b"http/1.1".to_vec()];
        sc.max_early_data_size = 0;
        sc.send_tls13_tickets = 0;
        sc.session_storage = Arc::new(NoServerSessionStorage {});
    }
    let dial = |name: &str, client_cert: Option<(&std::path::Path, &std::path::Path)>| {
        let pins = unit_pins(&doc.rows[0].id)
            .iter()
            .map(|p| pin_of_hex(p))
            .collect();
        let verifier = Arc::new(Pinned {
            name: ServerName::try_from(name.to_owned()).unwrap(),
            pins,
            algorithms: provider.signature_verification_algorithms,
        });
        let builder = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&version::TLS13, &version::TLS12])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(verifier);
        let mut client_config = match client_cert {
            Some((cert, key)) => builder
                .with_client_auth_cert(
                    CertificateDer::pem_file_iter(cert)
                        .unwrap()
                        .collect::<Result<Vec<_>, _>>()
                        .unwrap(),
                    PrivateKeyDer::from_pem_file(key).unwrap(),
                )
                .unwrap(),
            None => builder.with_no_client_auth(),
        };
        client_config.alpn_protocols = vec![b"http/1.1".to_vec()];
        client_config.resumption = Resumption::disabled();
        client_config.enable_early_data = false;
        client_config.enable_sni = true;
        client_config.require_ems = true;
        let mut client = ClientConnection::new(
            Arc::new(client_config),
            ServerName::try_from(name.to_owned()).unwrap(),
        )
        .unwrap();
        let mut server = ServerConnection::new(server_config.clone()).unwrap();
        let result = pump(&mut client, &mut server);
        (result, client, server)
    };
    let (result, client, server) = dial(
        &name,
        Some((
            industry_host::adapter::cert_dir(&l, &doc.rows[0].id)
                .join("client.pem")
                .as_path(),
            industry_host::adapter::cert_dir(&l, &doc.rows[0].id)
                .join("client.key")
                .as_path(),
        )),
    );
    result.expect("the row's honest dial was refused");
    assert!(!client.is_handshaking() && !server.is_handshaking());
    assert_eq!(server.alpn_protocol(), Some(&b"http/1.1"[..]));
    assert_eq!(
        verifier.admitted.lock().unwrap().unwrap(),
        pin_of_hex(&doc.rows[0].spki[0]),
        "the listener did not take the row by its own pin"
    );
    // The two sides show each other the made files: the listener the row's
    // client pair of its own folder, the row the listener of the file its
    // unit pins.
    let der = |path: &std::path::Path| {
        CertificateDer::pem_file_iter(path)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .as_ref()
            .to_vec()
    };
    assert_eq!(
        server.peer_certificates().map(|c| c[0].as_ref().to_vec()),
        Some(der(
            &industry_host::adapter::cert_dir(&l, &doc.rows[0].id).join("client.pem")
        )),
        "the row showed a certificate other than its made one"
    );
    assert_eq!(
        client.peer_certificates().map(|c| c[0].as_ref().to_vec()),
        Some(der(&cert)),
        "the listener showed a certificate other than the made one"
    );
    // No certificate, no audience: the listener asks for one and refuses
    // the dial without it, as the gateway's listener must.
    let (result, _, _) = dial(&name, None);
    assert!(
        result.is_err(),
        "a dial without a client certificate passed"
    );
    // A name the certificate does not name is refused by the row's own
    // verifier, before the listener answers.
    let (result, _, _) = dial(
        "someone.else.internal",
        Some((
            industry_host::adapter::cert_dir(&l, &doc.rows[0].id)
                .join("client.pem")
                .as_path(),
            industry_host::adapter::cert_dir(&l, &doc.rows[0].id)
                .join("client.key")
                .as_path(),
        )),
    );
    assert!(result.is_err(), "a dial under a borrowed name passed");
    // A client certificate no row carries is refused by the listener,
    // although the dial itself is honest: the rows' pins alone admit. The
    // outsider's pair is not the product's to make, so a plain openssl
    // line stands it.
    let other = d.path().join("outsider");
    std::fs::create_dir_all(&other).unwrap();
    let line = format!(
        "openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 30 \
         -subj /CN=outsider -out {}.pem -keyout {}.key",
        other.join("client").display(),
        other.join("client").display()
    );
    let out = <System as Runner>::ask(&System, "sh", &["-c".to_owned(), line]).unwrap();
    assert!(out.ok(), "the outsider's pair did not make: {}", out.stderr);
    let (result, _, _) = dial(
        &name,
        Some((
            other.join("client.pem").as_path(),
            other.join("client.key").as_path(),
        )),
    );
    assert!(
        result.is_err(),
        "a certificate no row carries was taken by the listener"
    );
}

/// Every file under `dir`, by path: the bytes a sync must leave equal.
fn bytes_under(dir: &std::path::Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(at) = stack.pop() {
        for e in std::fs::read_dir(&at).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p.clone());
            }
            if let Ok(bytes) = std::fs::read(&p) {
                out.insert(p, bytes);
            }
        }
    }
    out
}

/// A listener named by the address 192.0.2.7, on the product's own
/// runner: the made certificate answers the address by the product's name
/// question, and a second sync with nothing changed has no action at all:
/// no row restarted, no turn of the gateway, every made byte standing.
#[test]
fn an_address_named_listener_is_made_once_and_the_second_sync_is_still() {
    let d = testing::TestDir::new("adapter-handshake-address");
    let at = d.path().join("settings");
    copy(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &at,
    );
    let mut s = settings::load(&at).expect("the example loads");
    s.gateway
        .as_mut()
        .expect("the example names a gateway")
        .adapter_name = Some("192.0.2.7".to_owned());
    let l = Layout::under(&d);
    let prod = Prod::default();
    let named = settings::view::Named {
        settings: "acme/settings",
        backlog: None,
        components: &[],
        code_host: Some("https://github.com/"),
    };
    let first = industry_host::adapter::sync(
        &prod,
        &l,
        &s,
        &named,
        &crate::common::carried_pin(),
        None,
        &mut |_| {},
    )
    .unwrap();
    assert!(first.failures.is_empty(), "{:?}", first.failures);
    let cp = industry_host::adapter::etc(&l)
        .join("listener.pem")
        .display()
        .to_string();
    let asked = provision::cert_names(&cp, "192.0.2.7");
    let out = <System as Runner>::ask(&System, "sh", &["-c".to_owned(), asked]).unwrap();
    assert!(
        out.ok(),
        "the made listener certificate did not answer the address it is named by"
    );
    let stood = bytes_under(&l.root);
    let mut said = Vec::new();
    let second = industry_host::adapter::sync(
        &prod,
        &l,
        &s,
        &named,
        &crate::common::carried_pin(),
        None,
        &mut |w| said.push(w.to_owned()),
    )
    .unwrap();
    assert!(second.failures.is_empty(), "{:?}", second.failures);
    assert!(
        !said.iter().any(|w| w.contains("making a certificate")),
        "the second sync made a certificate again: {said:?}"
    );
    assert!(
        second.actions.is_empty(),
        "the second sync planned an action: {:?}",
        second.actions
    );
    assert_eq!(
        bytes_under(&l.root),
        stood,
        "a second sync moved a made byte"
    );
}
