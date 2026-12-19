//! The adapter rules: the certificate making and renewal, the pin shape
//! and the one run shift, and the rules a rows file must pass. Each law
//! here stands beside the rule it holds, in this crate, where the
//! machine's adapter hosts and the workshop container's call the one copy.

use crate::common;
use provision::{
    ADAPTER_PIN, Listener, RowEntry, RowsDoc, ensure_cert, is_hex64, parse_pin, parse_rows, pin_of,
    render_rows, shift_pins,
};

/// A certificate stands until its days run low: made once, asked about
/// every run, and made again only when the check of its days says no.
#[test]
fn a_certificate_is_made_once_and_renewed_only_when_its_days_run_low() {
    let r = testing::TestDir::new("adapter-cert");
    let dir = r.path().join("etc");
    let h = common::Host::default();
    let mut said = Vec::new();
    // Nothing stands yet: the probe says no, and openssl makes the pair.
    h.answer("sh -c test -f", 1, "");
    ensure_cert(&h, &dir, "client", "acme", "0600", None, &mut |s| {
        said.push(s.to_owned())
    })
    .unwrap();
    assert_eq!(
        h.count("sh -c openssl req -x509"),
        1,
        "the pair was not made once"
    );
    assert!(
        said.iter().any(|s| s.contains("making a certificate")),
        "{said:?}"
    );
    // It stands with its days: the probe says yes, and nothing is made.
    h.answer("sh -c test -f", 0, "");
    let renewed = ensure_cert(&h, &dir, "client", "acme", "0600", None, &mut |_| {}).unwrap();
    assert!(!renewed, "a certificate with its days was made again");
    assert_eq!(h.count("sh -c openssl req -x509"), 1);
    // Fewer than four hundred days left: the probe says no again, and
    // the pair is made anew.
    h.answer("sh -c test -f", 1, "");
    let renewed = ensure_cert(&h, &dir, "client", "acme", "0600", None, &mut |_| {}).unwrap();
    assert!(renewed, "a certificate past its days was left to run out");
    assert_eq!(h.count("sh -c openssl req -x509"), 2);
    // The documented one-liner, a key of the caller's mode, and the
    // ten years the rows outlive.
    let made = h
        .calls
        .borrow()
        .clone()
        .into_iter()
        .find(|c| c.starts_with("sh -c openssl req"))
        .unwrap();
    assert!(
        made.contains("-newkey ec") && made.contains("ec_paramgen_curve:P-256"),
        "{made}"
    );
    assert!(made.contains("-days 3650"), "{made}");
    assert!(made.contains("-subj /CN=acme"), "{made}");
}

/// A renewal keeps the old pin for exactly one run: the rows trust both
/// while an old host still knocks with the key it was given, and only
/// the new one after that.
#[test]
fn a_renewed_pin_keeps_the_old_one_for_one_run() {
    let old = "a".repeat(64);
    let new = "b".repeat(64);
    assert_eq!(shift_pins(&[], &new), [new.as_str()]);
    assert_eq!(
        shift_pins(std::slice::from_ref(&old), &new),
        [new.as_str(), old.as_str()]
    );
    assert_eq!(shift_pins(&[new.clone(), old], &new), [new.as_str()]);
}

/// The rows file refuses a key it does not know, whole: a file that
/// does not read never answers for the rows.
#[test]
fn the_rows_file_refuses_a_key_it_does_not_know() {
    let good = RowsDoc {
        listener: Listener {
            name: "adapter.industry.internal".to_owned(),
            port: 8481,
            addresses: vec!["127.0.0.1".to_owned()],
            spki: vec!["a".repeat(64)],
        },
        credential: "e265b6f5".to_owned(),
        client: "e265b6f5".to_owned(),
        also: Vec::new(),
        rows: vec![RowEntry {
            id: "e304cbd5".to_owned(),
            place: "host".to_owned(),
            repository: "acme/repo".to_owned(),
            spki: vec!["b".repeat(64)],
        }],
        factories: Vec::new(),
    };
    let text = render_rows(&good);
    assert_eq!(parse_rows(&text).unwrap(), good);
    for bad in [
        text.replace("\"api\": 1", "\"api\": 1, \"secrets\": []"),
        text.replace(
            "\"repository\": \"acme/repo\"",
            "\"repository\": \"acme/repo\", \"token\": \"x\"",
        ),
        text.replace(
            "\"name\": \"adapter.industry.internal\"",
            "\"name\": \"adapter.industry.internal\", \"ca\": \"x\"",
        ),
        text.replace("\"spki\": [\n", "\"keys\": [\"x\"],\n      \"spki\": [\n"),
    ] {
        assert!(
            parse_rows(&bad).is_err(),
            "a file with a key it does not know read: {bad}"
        );
    }
}

/// The pin compiled into the host program reads, and names the tag and
/// every member; a line it does not know stops it.
#[test]
fn the_adapter_pin_reads_and_names_every_member() {
    let pin = parse_pin(ADAPTER_PIN).unwrap();
    assert_eq!(pin.tag, "v2.2.0-alpha.14");
    let members: Vec<&str> = pin.files.keys().map(String::as_str).collect();
    assert_eq!(
        members,
        [
            "adapter/adapter.wasm",
            "adapter/dist/operations.json",
            "adapter/dist/routes.json",
            "tehas-adapter"
        ]
    );
    for hash in pin.files.values() {
        assert_eq!(hash.len(), 64, "{hash}");
        assert!(
            hash.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "{hash}"
        );
    }
    assert!(parse_pin("tag v1.0.0\ncurious line\n").is_err());
    assert!(
        parse_pin("file aa libexec/x\n").is_err(),
        "a pin of no tag read"
    );
}

/// A pin is sixty-four lower case hex digits, and the shift across a
/// renewal keeps the old pin for exactly one run, the machine's rule.
#[test]
fn pins_are_pins_and_they_shift_by_keeping_the_old_one_run() {
    let a = "a".repeat(64);
    let b = "b".repeat(64);
    assert!(is_hex64(&a));
    assert!(!is_hex64(&a.to_uppercase()));
    assert!(!is_hex64(&a[..63]));
    assert!(!is_hex64(&format!("{a}0")));
    assert_eq!(
        pin_of(&format!("SHA256(stdin)= {a}")).as_deref(),
        Some(a.as_str())
    );
    assert_eq!(pin_of(&a).as_deref(), Some(a.as_str()));
    assert_eq!(pin_of(""), None);
    assert_eq!(pin_of("not a pin"), None);
    assert_eq!(shift_pins(&[], &a), vec![a.clone()]);
    assert_eq!(shift_pins(std::slice::from_ref(&a), &a), vec![a.clone()]);
    assert_eq!(
        shift_pins(std::slice::from_ref(&a), &b),
        vec![b.clone(), a.clone()]
    );
    assert_eq!(shift_pins(&[b.clone(), a.clone()], &b), vec![b.clone()]);
}
