//! The adapter rules: the certificate making and renewal, the pin shape
//! and the one run shift, and the rules a rows file must pass. Each law
//! here stands beside the rule it holds, in this crate, where the
//! machine's adapter hosts and the workshop container's call the one copy.

use crate::common;
use provision::layout::Layout;
use provision::{
    ADAPTER_PIN, CertSpec, Listener, RowEntry, RowsDoc, change_rows, ensure_cert, is_hex64,
    parse_pin, parse_rows, pin_of, read_rows, render_rows, rows_file, shift_pins,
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
    ensure_cert(&h, &dir, &CertSpec::client("acme"), &mut |s| {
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
    let renewed = ensure_cert(&h, &dir, &CertSpec::client("acme"), &mut |_| {}).unwrap();
    assert!(!renewed, "a certificate with its days was made again");
    assert_eq!(h.count("sh -c openssl req -x509"), 1);
    // Fewer than four hundred days left: the probe says no again, and
    // the pair is made anew.
    h.answer("sh -c test -f", 1, "");
    let renewed = ensure_cert(&h, &dir, &CertSpec::client("acme"), &mut |_| {}).unwrap();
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
    assert_eq!(pin.tag, "v2.4.0-alpha.5");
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
    // The old key back within the run of its renewal: each pin once, since
    // the writer refuses a file that holds one twice.
    assert_eq!(shift_pins(&[b.clone(), a.clone()], &a), vec![a, b]);
}

/// The example's settings, its factory acme-web given the pin `pin`.
fn settings_with(dir: &std::path::Path, pin: u8) -> settings::Settings {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let at = dir.join("settings");
    testing::copy_example(&example, &at, settings::adapter_cert_set);
    let mut s = settings::load(&at).unwrap();
    s.factories.get_mut("acme-web").unwrap().adapter_spki = vec![[pin; 32]];
    s
}

/// What the writer takes the gateway takes: the gateway reads the same
/// table in its rows laws, and refuses each file of it. A file it refuses
/// keeps it from starting, so none is ever put in place.
#[test]
fn what_the_writer_takes_the_gateway_takes() {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/rows-refused.json")).unwrap();
    let d = testing::TestDir::new("rows-refused");
    let l = Layout::under(&d);
    let s = settings_with(d.path(), 0xcc);
    assert_eq!(table["settings"], "c".repeat(64));
    let write = |text: &str| change_rows(&l, &s, |_| parse_rows(text));
    let good = table["good"].as_str().unwrap();
    write(good).expect("the good file is written");
    let stood = std::fs::read(rows_file(&l)).unwrap();
    let refused = table["refused"].as_array().unwrap();
    assert!(refused.len() >= 14, "{}", refused.len());
    for case in refused {
        let (from, to) = (case["from"].as_str().unwrap(), case["to"].as_str().unwrap());
        assert!(good.contains(from), "{from}");
        assert!(write(&good.replace(from, to)).is_err(), "{}", case["why"]);
        assert_eq!(
            std::fs::read(rows_file(&l)).unwrap(),
            stood,
            "{}",
            case["why"]
        );
    }
    // The gateway reads past a pin of its own listener, which no client may
    // have all the same.
    let own = good.replace(&"d".repeat(64), &"a".repeat(64));
    let e = write(&own).unwrap_err();
    assert!(e.contains("acme/web") && e.contains("listener"), "{e}");
    assert_eq!(std::fs::read(rows_file(&l)).unwrap(), stood);
}

/// The gateway and an upgrade read the rows file as another user than the root
/// that wrote it, whatever the umask of root's shell.
#[test]
fn the_rows_file_is_open_to_readers_under_a_strict_umask() {
    use std::os::unix::fs::PermissionsExt;
    if !testing::under_umask(
        "077",
        "adapter::the_rows_file_is_open_to_readers_under_a_strict_umask",
    ) {
        return;
    }
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/rows-refused.json")).unwrap();
    let d = testing::TestDir::new("rows-umask");
    let l = Layout::under(&d);
    let s = settings_with(d.path(), 0xcc);
    let good = table["good"].as_str().unwrap();
    change_rows(&l, &s, |_| parse_rows(good)).unwrap();
    let mode = std::fs::metadata(rows_file(&l))
        .unwrap()
        .permissions()
        .mode()
        & 0o7777;
    assert_eq!(mode, 0o644, "the rows file has {mode:o}");
}

/// Runs that write at one time lose no row of each other: each changes the
/// file as it stands under the lock. The file is never read half written,
/// and every reader of the host may read it.
#[test]
fn two_writers_lose_no_row() {
    use std::os::unix::fs::PermissionsExt;
    let d = testing::TestDir::new("rows-writers");
    let l = Layout::under(&d);
    let s = settings_with(d.path(), 0xcc);
    let empty = RowsDoc {
        listener: Listener {
            name: "adapter.industry.internal".to_owned(),
            port: 8481,
            addresses: vec!["192.0.2.1".to_owned()],
            spki: vec!["a".repeat(64)],
        },
        also: Vec::new(),
        rows: Vec::new(),
        factories: Vec::new(),
    };
    change_rows(&l, &s, |_| Ok(empty)).unwrap();
    const WRITERS: usize = 8;
    const ROWS: usize = 12;
    std::thread::scope(|on| {
        for w in 0..WRITERS {
            let (l, s) = (&l, &s);
            on.spawn(move || {
                for n in 0..ROWS {
                    let id = format!("{:08x}", w * ROWS + n);
                    change_rows(l, s, |standing| {
                        let mut d = standing.expect("the file stands");
                        d.rows.push(RowEntry {
                            repository: format!("acme/r{id}"),
                            place: "workshop".to_owned(),
                            spki: vec![format!("{id:0>64}")],
                            id,
                        });
                        Ok(d)
                    })
                    .unwrap();
                }
            });
        }
    });
    let stands = read_rows(&l).unwrap().unwrap();
    assert_eq!(stands.rows.len(), WRITERS * ROWS);
    let mode = std::fs::metadata(rows_file(&l)).unwrap().permissions();
    assert_eq!(mode.mode() & 0o444, 0o444, "the gateway is no root");
}
