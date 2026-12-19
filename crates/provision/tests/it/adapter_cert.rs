//! The listener certificate's name and the rows document's shape. The
//! one-liner carries the name beside the common name, an address takes the
//! IP shape, a nameless certificate the industry made is made again from
//! the same key so every pin held of it stays good, the operator's is
//! refused untouched, and the rows file says the credential host's two
//! fields no more. Where the product runs openssl through the runner, the
//! laws drive it for real, as the certificate laws of `adapter.rs` do:
//! every byte of a certificate here is one the product made.

use provision::create::{Runner, System};
use provision::{
    CertSpec, cert_make, cert_names, cert_probe, ensure_cert, parse_rows, render_rows, spki,
};
use std::os::unix::fs::PermissionsExt;

/// The name the listener's certificate must carry.
const CN: &str = "adapter.industry.internal";

/// Runs one line as the product runs its one-liners, and says it went.
fn ask_ok(line: &str) -> bool {
    System
        .ask("sh", &["-c".to_owned(), line.to_owned()])
        .unwrap()
        .ok()
}

/// The listener's one-liner carries the name beside the common name, and
/// the standing check asks the name as well as the days.
#[test]
fn the_listener_one_liner_carries_the_name() {
    let made = cert_make("c.pem", "c.key", CN, "0640", None, Some(CN));
    assert!(
        made.contains(&format!("-addext subjectAltName=DNS:{CN}")),
        "the one-liner carries no name: {made}"
    );
    assert!(made.contains("-subj /CN="), "{made}");
    assert!(made.contains("-newkey ec"), "{made}");
    assert!(
        made.contains("mv c.pem.new c.pem"),
        "not written beside: {made}"
    );
    // The name question escapes the dots for its `grep`; read it unescaped.
    let probe = cert_probe("c.pem", "c.key", Some(CN)).replace('\\', "");
    assert!(
        probe.contains(&format!("DNS:{CN}")),
        "the standing check asks no name: {probe}"
    );
    assert!(
        probe.contains("-checkend"),
        "the days went unasked: {probe}"
    );
}

/// A listener name that is an address takes the IP shape in the
/// alternative name, not the DNS one.
#[test]
fn an_address_takes_the_ip_shape_in_the_name() {
    let made = cert_make(
        "c.pem",
        "c.key",
        "192.0.2.5",
        "0640",
        None,
        Some("192.0.2.5"),
    );
    assert!(
        made.contains("subjectAltName=IP:192.0.2.5"),
        "the address took no IP shape: {made}"
    );
    assert!(!made.contains("DNS:192.0.2.5"), "{made}");
    let asked = cert_names("c.pem", "192.0.2.5").replace('\\', "");
    assert!(
        asked.contains("IP:192.0.2.5"),
        "the name question took no IP shape"
    );
}

/// The rows' and factories' certificates are known by their pins alone:
/// their making carries no name, as it did.
#[test]
fn a_pinned_certificate_is_made_without_a_name() {
    let made = cert_make("c.pem", "c.key", "e304cbd5", "0600", None, None);
    assert!(
        !made.contains("subjectAltName"),
        "a client certificate was given a name: {made}"
    );
    assert!(made.contains("-subj /CN=e304cbd5"), "{made}");
    assert!(
        !cert_probe("c.pem", "c.key", None).contains("subjectAltName"),
        "the standing check asked a name it was given none for"
    );
}

/// A nameless certificate the industry made is made again, and the making
/// keeps the key: the pin before equals the pin after, and the certificate
/// now reads with its name. Driven for real, on bytes the product made.
#[test]
fn a_nameless_certificate_is_made_again_from_the_same_key() {
    let r = testing::TestDir::new("adapter-cert-same-key");
    let dir = r.path().join("etc");
    std::fs::create_dir_all(&dir).unwrap();
    let cert = dir.join("listener.pem");
    let key = dir.join("listener.key");
    // The making of the release before this one, run for real: a nameless
    // certificate stands on the tree.
    assert!(
        ask_ok(&cert_make(
            &cert.display().to_string(),
            &key.display().to_string(),
            CN,
            "0640",
            None,
            None
        )),
        "the pair did not make"
    );
    let before = spki(&System, &cert)
        .unwrap()
        .expect("the nameless certificate has a pin to read");
    // The listener's shape as the product stands it, the group left out:
    // a test host has no industry user to widen the key for.
    let spec = CertSpec {
        base: "listener",
        cn: CN,
        key_mode: "0640",
        group: None,
        name: Some(CN),
    };
    let made = ensure_cert(&System, &dir, &spec, &mut |_| {}).unwrap();
    assert!(made, "the nameless certificate was left to stand");
    let after = spki(&System, &cert)
        .unwrap()
        .expect("the made-again certificate has a pin to read");
    assert_eq!(
        before, after,
        "the remake changed the key the pins stand on"
    );
    assert!(
        ask_ok(&cert_names(&cert.display().to_string(), CN)),
        "the made-again certificate reads without its name"
    );
    // and the standing check lets it stand: nothing is made a third time.
    let again = ensure_cert(&System, &dir, &spec, &mut |_| {}).unwrap();
    assert!(!again, "a named certificate with its days was made again");
}

/// A certificate that carries its name and its days stands untouched: no
/// byte of the pair moves.
#[test]
fn a_certificate_with_the_name_and_its_days_stands_untouched() {
    let r = testing::TestDir::new("adapter-cert-untouched");
    let dir = r.path().join("etc");
    std::fs::create_dir_all(&dir).unwrap();
    let cert = dir.join("listener.pem");
    let key = dir.join("listener.key");
    assert!(
        ask_ok(&cert_make(
            &cert.display().to_string(),
            &key.display().to_string(),
            CN,
            "0640",
            None,
            Some(CN)
        )),
        "the named pair did not make"
    );
    let cert_bytes = std::fs::read(&cert).unwrap();
    let key_bytes = std::fs::read(&key).unwrap();
    let spec = CertSpec {
        base: "listener",
        cn: CN,
        key_mode: "0640",
        group: None,
        name: Some(CN),
    };
    let made = ensure_cert(&System, &dir, &spec, &mut |_| {}).unwrap();
    assert!(!made, "a certificate with its name and days was made again");
    assert_eq!(
        std::fs::read(&cert).unwrap(),
        cert_bytes,
        "the certificate moved"
    );
    assert_eq!(std::fs::read(&key).unwrap(), key_bytes, "the key moved");
}

/// The rows document writes the credential host's two fields no more, and
/// an old file that still carries them reads, rewrites without them and
/// reads again: a file that stands on a machine reads both ways.
#[test]
fn the_rows_document_writes_the_credential_fields_no_more() {
    let old = format!(
        r#"{{"api":1,"listener":{{"name":"{CN}","port":8481,"addresses":["127.0.0.1"],"spki":["{}"]}},
        "credential":"e265b6f5","client":"e265b6f5","also":[],
        "rows":[{{"id":"e304cbd5","place":"host","repository":"acme/repo","spki":["{}"]}}],"factories":[]}}"#,
        "a".repeat(64),
        "b".repeat(64)
    );
    let doc = parse_rows(&old).expect("an old file carrying the two fields must still read");
    let text = render_rows(&doc);
    assert!(
        !text.contains("\"credential\""),
        "the rows document still writes the credential host: {text}"
    );
    assert!(
        !text.contains("\"client\""),
        "the rows document still writes the client host: {text}"
    );
    assert_eq!(
        parse_rows(&text).unwrap(),
        doc,
        "the file does not read back whole"
    );
}

/// A making that fails half way leaves the old pair standing: a broken
/// openssl begins the `.new` certificate and dies there, and the old
/// certificate and the old key keep their bytes, never half-renamed, with
/// no `.new` pair left to be mistaken for the pair. The remake from the
/// standing key is driven the same way.
#[test]
fn a_making_that_fails_half_way_leaves_the_old_pair_standing() {
    let r = testing::TestDir::new("adapter-cert-half-way");
    let dir = r.path().join("etc");
    std::fs::create_dir_all(&dir).unwrap();
    let (cp, kp) = (dir.join("listener.pem"), dir.join("listener.key"));
    let (cp, kp) = (cp.display().to_string(), kp.display().to_string());
    let line = cert_make(&cp, &kp, CN, "0640", None, Some(CN));
    assert!(ask_ok(&line), "the pair did not make");
    let cert_bytes = std::fs::read(&cp).unwrap();
    let key_bytes = std::fs::read(&kp).unwrap();
    let fake = dir.join("openssl");
    std::fs::write(
        &fake,
        "#!/bin/sh\nfor a in \"$@\"; do [ \"$p\" = -out ] && : > \"$a\"; p=$a\ndone\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let broken = Ahead(&dir);
    let old_stands = || {
        assert_eq!(
            (
                std::fs::read(&cp).unwrap().as_slice(),
                std::fs::read(&kp).unwrap().as_slice()
            ),
            (cert_bytes.as_slice(), key_bytes.as_slice()),
            "the old pair did not stand"
        );
        assert!(
            !(dir.join("listener.pem.new").exists() && dir.join("listener.key.new").exists()),
            "a half pair was left to be mistaken for the pair"
        );
    };
    let out = broken.ask("sh", &["-c".to_owned(), line]).unwrap();
    assert!(!out.ok(), "the broken making answered as if it had made");
    old_stands();
    assert!(
        ensure_cert(&broken, &dir, &CertSpec::listener(CN), &mut |_| {}).is_err(),
        "the broken remake answered as if it had made"
    );
    old_stands();
}

/// Runs the real shell with the broken openssl standing ahead of the real
/// one on the command, as the laws beside it drive the real shell.
struct Ahead<'a>(&'a std::path::Path);

impl Runner for Ahead<'_> {
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
        let mut path = std::env::var("PATH").unwrap_or_default();
        path.insert_str(0, &format!("{}:", self.0.display()));
        System.ask_env(program, args, &[("PATH".to_owned(), path)])
    }

    fn run(&self, program: &str, args: &[String]) -> std::io::Result<provision::Output> {
        self.ask(program, args)
    }
}
