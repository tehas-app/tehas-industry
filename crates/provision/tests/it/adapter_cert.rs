//! The listener certificate's name and the rows document's shape. The
//! one-liner carries the name beside the common name, an address takes the
//! IP shape, a made certificate answers its own name and no other, a
//! nameless certificate the industry made is made again from the same key
//! so every pin held of it stays good, the operator's is refused
//! untouched, and the rows file says the credential host's two fields no
//! more. Where the product runs openssl through the runner, the laws drive
//! it for real, as the certificate laws of `adapter.rs` do: every byte of a
//! certificate here is one the product made.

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

/// openssl that reads no certificate hands the digest no bytes, and the
/// digest of none is printed with a good end. It is no pin.
#[test]
fn a_certificate_that_does_not_read_has_no_pin() {
    let r = testing::TestDir::new("adapter-cert-unread");
    let cert = r.path().join("client.pem");
    std::fs::write(&cert, "no certificate\n").unwrap();
    let got = spki(&System, &cert);
    assert!(got.is_err(), "{got:?}");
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
/// alternative name, not the DNS one, and the question runs: the made
/// certificate answers its own address, and no other.
#[test]
fn an_address_takes_the_ip_shape_in_the_name() {
    let r = testing::TestDir::new("adapter-cert-ip-shape");
    let dir = r.path().join("etc");
    std::fs::create_dir_all(&dir).unwrap();
    let (cert, key) = (dir.join("c.pem"), dir.join("c.key"));
    let (cp, kp) = (cert.display().to_string(), key.display().to_string());
    let line = cert_make(&cp, &kp, "192.0.2.5", "0640", None, Some("192.0.2.5"));
    assert!(
        line.contains("subjectAltName=IP:192.0.2.5"),
        "the address took no IP shape: {line}"
    );
    assert!(!line.contains("DNS:192.0.2.5"), "{line}");
    assert!(ask_ok(&line), "the address pair did not make");
    assert!(
        ask_ok(&cert_names(&cp, "192.0.2.5")),
        "the made certificate did not answer its own address"
    );
    assert!(
        !ask_ok(&cert_names(&cp, "192.0.2.6")),
        "the certificate answered another address"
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

/// What both files of a pair say is their public key, asked of each alone.
fn public_keys(cert: &str, key: &str) -> [String; 2] {
    [
        format!("openssl x509 -in {cert} -noout -pubkey"),
        format!("openssl pkey -in {key} -pubout"),
    ]
    .map(|line| {
        let out = System.ask("sh", &["-c".to_owned(), line]).unwrap();
        assert!(out.ok(), "{}", out.stderr);
        String::from_utf8(out.stdout).unwrap()
    })
}

/// A certificate that has its name and its days beside a key that is not its
/// own is made again from the key that stands, once, for the listener and
/// for a pair known by its pin: after a making that was cut between its two
/// files, and where the certificate is the newer of the two.
#[test]
fn a_certificate_beside_another_key_is_made_again_from_that_key() {
    let r = testing::TestDir::new("adapter-cert-another-key");
    let listener = CertSpec {
        group: None,
        ..CertSpec::listener(CN)
    };
    for spec in [listener, CertSpec::client("e304cbd5")] {
        let dir = r.path().join(spec.base);
        std::fs::create_dir(&dir).unwrap();
        let cert = dir.join(format!("{}.pem", spec.base)).display().to_string();
        let key = dir.join(format!("{}.key", spec.base)).display().to_string();
        let make = cert_make(&cert, &key, spec.cn, spec.key_mode, None, spec.name);
        let (cut, _) = make.rsplit_once(" && mv ").unwrap();
        assert!(ask_ok(&make), "the pair did not make");
        let old = std::fs::read(&key).unwrap();
        for what in [
            "the key is the newer one",
            "the certificate is the newer one",
        ] {
            if what.starts_with("the key") {
                std::fs::remove_file(&key).unwrap();
                assert!(ask_ok(cut), "{what}: the cut making went wrong");
            } else {
                std::fs::write(&key, &old).unwrap();
            }
            let [of_cert, of_key] = public_keys(&cert, &key);
            assert_ne!(of_cert, of_key, "{what}: the two files are a pair");
            let made = ensure_cert(&System, &dir, &spec, &mut |_| {}).unwrap();
            assert!(made, "{}: {what}: the certificate was kept", spec.base);
            let now = public_keys(&cert, &key);
            assert_eq!(now, [of_key.clone(), of_key], "{what}: no pair of that key");
            let again = ensure_cert(&System, &dir, &spec, &mut |_| {}).unwrap();
            assert!(!again, "{what}: a whole pair was made again");
        }
    }
}

/// The made listener certificate answers its own name, and the standing
/// check lets it stand: nothing is made again, no made byte moves.
fn answers_its_own_name(slug: &str, name: &str) {
    let r = testing::TestDir::new(slug);
    let dir = r.path().join("etc");
    std::fs::create_dir_all(&dir).unwrap();
    let (cert, key) = (dir.join("listener.pem"), dir.join("listener.key"));
    let (cp, kp) = (cert.display().to_string(), key.display().to_string());
    assert!(
        ask_ok(&cert_make(&cp, &kp, name, "0640", None, Some(name))),
        "the named pair did not make"
    );
    let made = std::fs::read(&cert).unwrap();
    assert!(
        ask_ok(&cert_names(&cp, name)),
        "the made certificate did not answer its own name {name}"
    );
    // The listener's shape as the product stands it, the group left out:
    // a test host has no industry user to widen the key for.
    let spec = CertSpec {
        base: "listener",
        cn: name,
        key_mode: "0640",
        group: None,
        name: Some(name),
    };
    let again = ensure_cert(&System, &dir, &spec, &mut |_| {}).unwrap();
    assert!(
        !again,
        "the certificate answering its own name was made again"
    );
    assert_eq!(std::fs::read(&cert).unwrap(), made, "a made byte moved");
}

/// A listener certificate answers the host name it was made for.
#[test]
fn a_listener_certificate_answers_its_own_host_name() {
    answers_its_own_name("adapter-cert-answer-host", CN);
}

/// A listener whose name is an IPv4 address answers that address: the
/// question asks `-checkip` of the openssl and believes its words.
#[test]
fn a_listener_certificate_answers_its_own_ipv4_address() {
    answers_its_own_name("adapter-cert-answer-v4", "192.0.2.7");
}

/// The same for an IPv6 address, which openssl prints expanded while the
/// rows name it short.
#[test]
fn a_listener_certificate_answers_its_own_ipv6_address() {
    answers_its_own_name("adapter-cert-answer-v6", "2001:db8::1");
}

/// A certificate answers its own name alone: one made for
/// evil-adapter.industry.internal does not answer this listener's name,
/// and one made for another address does not answer 192.0.2.7.
#[test]
fn a_certificate_refuses_a_name_that_is_not_its_own() {
    let r = testing::TestDir::new("adapter-cert-refuses");
    let dir = r.path().join("etc");
    std::fs::create_dir_all(&dir).unwrap();
    let (cert, key) = (dir.join("evil.pem"), dir.join("evil.key"));
    let evil = "evil-adapter.industry.internal";
    assert!(
        ask_ok(&cert_make(
            &cert.display().to_string(),
            &key.display().to_string(),
            evil,
            "0640",
            None,
            Some(evil)
        )),
        "the evil pair did not make"
    );
    assert!(
        !ask_ok(&cert_names(&cert.display().to_string(), CN)),
        "a certificate for another host answered this one"
    );
    let (cert, key) = (dir.join("other.pem"), dir.join("other.key"));
    assert!(
        ask_ok(&cert_make(
            &cert.display().to_string(),
            &key.display().to_string(),
            "198.51.100.7",
            "0640",
            None,
            Some("198.51.100.7")
        )),
        "the other pair did not make"
    );
    assert!(
        !ask_ok(&cert_names(&cert.display().to_string(), "192.0.2.7")),
        "a certificate for another address answered this one"
    );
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

/// A making that fails half way leaves the old pair standing: the broken
/// openssl begins the `.new` certificate and dies there, and the old pair
/// keeps its bytes, never half-renamed, with no `.new` pair left standing.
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
    std::fs::write(
        dir.join("openssl"),
        "#!/bin/sh\nfor a in \"$@\"; do [ \"$p\" = -out ] && : > \"$a\"; p=$a\ndone\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(dir.join("openssl"), std::fs::Permissions::from_mode(0o755)).unwrap();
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
