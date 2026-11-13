//! The scanner's download: it replaces the binary in place only when its
//! sha256 is the pinned one and its provenance verifies, by a verifier
//! whose own sha256 is pinned. Every failure keeps the old binary.

use crate::common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::{Answer, Table};
use patrol::provenance::{Outcome, Tool, Tools, sync_scanner};
use patrol::sha256_hex;
use testing::TestDir;

const SCANNER: &[u8] = b"#!/bin/sh\necho the pinned scanner\n";
const OLD: &[u8] = b"#!/bin/sh\necho the scanner of the old pin\n";
/// Stands in for slsa-verifier: it checks its arguments are the ones
/// `verify-artifact` takes, and passes when the provenance names the source
/// and tag it was asked for.
const VERIFIER: &str = r#"#!/bin/sh
[ "$1" = verify-artifact ] && [ "$3" = --provenance-path ] && [ "$5" = --source-uri ] && [ "$7" = --source-tag ] || exit 2
[ -n "$HOME" ] && [ -z "$GH_TOKEN" ] || exit 3
grep -qx "verifies for $6 at $8" "$4" || { echo "FAILED: SLSA verification failed: source mismatch" >&2; exit 1; }
echo "PASSED: SLSA verification passed"
"#;
const GOOD: &[u8] = b"verifies for github.com/google/osv-scanner at v2.7.0\n";
const OTHER_SOURCE: &[u8] = b"verifies for github.com/someone/osv-scanner at v2.7.0\n";

fn tools() -> Tools {
    Tools {
        scanner: Tool {
            url: "https://releases.example/osv-scanner_linux_amd64".to_owned(),
            sha256: sha256_hex(SCANNER),
        },
        provenance_url: "https://releases.example/multiple.intoto.jsonl".to_owned(),
        verifier: Tool {
            url: "https://releases.example/slsa-verifier-linux-amd64".to_owned(),
            sha256: sha256_hex(VERIFIER.as_bytes()),
        },
        source: "github.com/google/osv-scanner".to_owned(),
        tag: "v2.7.0".to_owned(),
    }
}

fn table(provenance: Option<&[u8]>) -> Table {
    let t = Table::default();
    let tools = tools();
    t.set(&tools.scanner.url, Answer::Body(SCANNER.to_vec(), None));
    t.set(
        &tools.verifier.url,
        Answer::Body(VERIFIER.as_bytes().to_vec(), None),
    );
    if let Some(p) = provenance {
        t.set(&tools.provenance_url, Answer::Body(p.to_vec(), None));
    }
    t
}

/// A patrol folder with the scanner of an earlier pin in place.
fn with_old(d: &Path) {
    testing::write_exe(
        &d.join("bin/osv-scanner"),
        std::str::from_utf8(OLD).unwrap(),
    );
}

fn kept_old(d: &Path) {
    assert_eq!(std::fs::read(d.join("bin/osv-scanner")).unwrap(), OLD);
    for left in [
        "osv-scanner.new",
        "slsa-verifier.new",
        "osv-scanner.intoto.jsonl",
    ] {
        assert!(!d.join("bin").join(left).exists(), "{left} left behind");
    }
}

#[test]
fn a_checked_scanner_replaces_the_old_one() {
    let d = TestDir::new("patrol-provenance");
    with_old(&d);
    assert_eq!(
        sync_scanner(&d, &tools(), &table(Some(GOOD))).unwrap(),
        Outcome::Replaced
    );
    let bin = d.join("bin/osv-scanner");
    assert_eq!(std::fs::read(&bin).unwrap(), SCANNER);
    assert_eq!(
        std::fs::metadata(&bin).unwrap().permissions().mode() & 0o777,
        0o755
    );
    assert_eq!(
        std::fs::read(d.join("bin/slsa-verifier")).unwrap(),
        VERIFIER.as_bytes()
    );

    // The pinned one in place: nothing is downloaded.
    let t = table(Some(GOOD));
    assert_eq!(sync_scanner(&d, &tools(), &t).unwrap(), Outcome::Kept);
    assert!(t.asked.borrow().is_empty());
}

#[test]
fn a_bad_provenance_stops_the_sync() {
    let d = TestDir::new("patrol-provenance");
    with_old(&d);
    let why = sync_scanner(&d, &tools(), &table(Some(OTHER_SOURCE))).unwrap_err();
    assert!(why.contains("does not verify"), "{why}");
    assert!(why.contains("source mismatch"), "{why}");
    kept_old(&d);

    let mut other_tag = tools();
    other_tag.tag = "v2.6.0".to_owned();
    assert!(sync_scanner(&d, &other_tag, &table(Some(GOOD))).is_err());
    kept_old(&d);
}

#[test]
fn a_missing_provenance_stops_the_sync() {
    let d = TestDir::new("patrol-provenance");
    with_old(&d);
    let why = sync_scanner(&d, &tools(), &table(None)).unwrap_err();
    assert!(why.contains("provenance"), "{why}");
    kept_old(&d);

    let t = table(None);
    t.set(
        &tools().provenance_url,
        Answer::Fail("answered 404".to_owned()),
    );
    assert!(sync_scanner(&d, &tools(), &t).is_err());
    kept_old(&d);
}

#[test]
fn a_wrong_verifier_sha256_stops_the_sync() {
    let d = TestDir::new("patrol-provenance");
    with_old(&d);
    let t = table(Some(GOOD));
    let mut v = VERIFIER.as_bytes().to_vec();
    v.extend(b"exit 0\n");
    t.set(&tools().verifier.url, Answer::Body(v, None));
    let why = sync_scanner(&d, &tools(), &t).unwrap_err();
    assert!(why.contains("the verifier"), "{why}");
    assert!(why.contains("is not the pinned"), "{why}");
    assert!(!d.join("bin/slsa-verifier").exists());
    kept_old(&d);

    // A verifier already there with another sha256 is not run either.
    testing::write_exe(&d.join("bin/slsa-verifier"), "#!/bin/sh\nexit 0\n");
    let t = table(Some(GOOD));
    t.answers.borrow_mut().remove(&tools().verifier.url);
    assert!(sync_scanner(&d, &tools(), &t).is_err());
    kept_old(&d);
}

#[test]
fn a_verifier_that_cannot_run_stops_the_sync() {
    let d = TestDir::new("patrol-provenance");
    with_old(&d);
    let body = b"not a program".to_vec();
    let mut t = tools();
    t.verifier.sha256 = sha256_hex(&body);
    let table = table(Some(GOOD));
    table.set(&t.verifier.url, Answer::Body(body, None));
    let why = sync_scanner(&d, &t, &table).unwrap_err();
    assert!(why.contains("the verifier cannot run"), "{why}");
    kept_old(&d);
}

#[test]
fn a_failed_scanner_check_keeps_the_old_binary() {
    let d = TestDir::new("patrol-provenance");
    with_old(&d);
    let t = table(Some(GOOD));
    t.set(
        &tools().scanner.url,
        Answer::Body(b"#!/bin/sh\necho swapped in the release\n".to_vec(), None),
    );
    let why = sync_scanner(&d, &tools(), &t).unwrap_err();
    assert!(why.contains("the scanner"), "{why}");
    assert!(why.contains("is not the pinned"), "{why}");
    kept_old(&d);

    let t = table(Some(GOOD));
    t.set(&tools().scanner.url, Answer::Fail("unreachable".to_owned()));
    assert!(sync_scanner(&d, &tools(), &t).is_err());
    kept_old(&d);
}

#[test]
fn the_pins_name_the_releases() {
    let t = Tools::pinned("x86_64").unwrap();
    assert_eq!(
        t.scanner.url,
        "https://github.com/google/osv-scanner/releases/download/v2.7.0/osv-scanner_linux_amd64"
    );
    assert_eq!(
        t.provenance_url,
        "https://github.com/google/osv-scanner/releases/download/v2.7.0/multiple.intoto.jsonl"
    );
    assert_eq!(t.source, "github.com/google/osv-scanner");
    assert_eq!(t.tag, "v2.7.0");
    assert!(
        t.verifier
            .url
            .ends_with("/v2.7.1/slsa-verifier-linux-amd64")
    );
    let a = Tools::pinned("aarch64").unwrap();
    assert!(a.scanner.url.ends_with("osv-scanner_linux_arm64"));
    assert_ne!(a.scanner.sha256, t.scanner.sha256);
    for s in [
        &t.scanner.sha256,
        &t.verifier.sha256,
        &a.scanner.sha256,
        &a.verifier.sha256,
    ] {
        assert_eq!(s.len(), 64);
    }
    assert!(Tools::pinned("riscv64").is_err());
}
