//! The local advisory copy: what the sync keeps, and that a failed sync
//! leaves the old copy as it was.

use crate::common;

use common::{Answer, NOW, Table, kev, osv_url, osv_zip, record, sources, synced, zip_names};
use patrol::copy::{self, Copy, KEV_URL};
use testing::TestDir;

#[test]
fn the_sync_drops_other_prefixes() {
    let d = TestDir::new("patrol-copy");
    let t = sources();
    // A record named as allowed whose id is not: dropped too.
    let mut disguised = record("PYSEC-2026-3", "crates.io", "evil", "2026-01-01T00:00:00Z");
    let crates = {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let o = zip::write::SimpleFileOptions::default();
        for r in [
            record(
                "RUSTSEC-2024-0421",
                "crates.io",
                "idna",
                "2025-10-28T06:02:18Z",
            ),
            record("PYSEC-2026-1", "crates.io", "evil", "2026-01-01T00:00:00Z"),
        ] {
            w.start_file(format!("{}.json", r["id"].as_str().unwrap()), o)
                .unwrap();
            std::io::Write::write_all(&mut w, r.to_string().as_bytes()).unwrap();
        }
        w.start_file("GHSA-dddd-eeee-ffff.json", o).unwrap();
        disguised["summary"] = "named as GHSA".into();
        std::io::Write::write_all(&mut w, disguised.to_string().as_bytes()).unwrap();
        w.finish().unwrap().into_inner()
    };
    t.body(&osv_url("crates.io"), &crates, "\"c2\"");
    let c = copy::sync(&d, &t, NOW).unwrap();

    let at = d.join("copy/osv/osv-scalibr");
    assert_eq!(
        zip_names(&at.join("crates.io/all.zip")),
        ["RUSTSEC-2024-0421.json"]
    );
    // OpenSSF's malicious package records are kept (decided question 2).
    assert_eq!(
        zip_names(&at.join("npm/all.zip")),
        ["GHSA-xvch-5gv4-984h.json", "MAL-2026-2.json"]
    );
    let index = c.index();
    assert_eq!(
        index.keys().collect::<Vec<_>>(),
        ["GHSA-xvch-5gv4-984h", "MAL-2026-2", "RUSTSEC-2024-0421"]
    );
    assert_eq!(index["MAL-2026-2"].packages, ["npm/stealer"]);
    let notice = std::fs::read_to_string(d.join("copy/NOTICE")).unwrap();
    assert!(notice.contains("OpenSSF Malicious Packages"), "{notice}");
    assert!(notice.contains("Apache License, Version 2.0"), "{notice}");
    assert_eq!(index["RUSTSEC-2024-0421"].packages, ["crates.io/idna"]);
    assert_eq!(index["RUSTSEC-2024-0421"].modified, "2025-10-28T06:02:18Z");
    assert_eq!(
        c.kev().unwrap().into_iter().collect::<Vec<_>>(),
        ["CVE-2021-44906"]
    );
    assert_eq!(c.db(), d.join("copy/osv"));
}

#[test]
fn the_copy_says_its_age() {
    let d = TestDir::new("patrol-copy");
    synced(&d, NOW - 7200);
    let c = Copy::open(&d).unwrap();
    assert_eq!(c.synced_at(), NOW - 7200);
    assert_eq!(c.age(NOW), 7200);
}

#[test]
fn no_copy_is_named_as_such() {
    let d = TestDir::new("patrol-copy");
    let why = Copy::open(&d).unwrap_err();
    assert!(why.contains("no advisory copy"), "{why}");
    assert!(why.contains("industry-patrol sync"), "{why}");
}

#[test]
fn a_failed_sync_keeps_the_old_copy() {
    let d = TestDir::new("patrol-copy");
    synced(&d, NOW - 3600);
    let before = std::fs::read(d.join("copy/copy.json")).unwrap();
    type Breaks = Box<dyn Fn(&Table)>;
    let broken: Vec<(&str, Breaks)> = vec![
        (
            "an unreachable source",
            Box::new(|t: &Table| {
                t.answers.borrow_mut().remove(&osv_url("npm"));
            }),
        ),
        (
            "a failed download",
            Box::new(|t: &Table| {
                t.set(
                    &osv_url("crates.io"),
                    Answer::Fail("answered 503".to_owned()),
                );
            }),
        ),
        (
            "a file that is not a zip",
            Box::new(|t: &Table| {
                t.body(&osv_url("npm"), b"<html>", "\"n9\"");
            }),
        ),
        (
            "a file with no allowed record",
            Box::new(|t: &Table| {
                t.body(
                    &osv_url("npm"),
                    &osv_zip(&[record("PYSEC-2026-2", "npm", "x", "2026-01-01T00:00:00Z")]),
                    "\"n8\"",
                );
            }),
        ),
        (
            "a KEV that does not read",
            Box::new(|t: &Table| {
                t.body(KEV_URL, b"{}", "\"k9\"");
            }),
        ),
        (
            "a KEV with no entry",
            Box::new(|t: &Table| {
                t.body(KEV_URL, &kev(&[]), "\"k8\"");
            }),
        ),
    ];
    for (what, breaks) in broken {
        let t = sources();
        // New tags, so the sync downloads rather than keeps.
        t.body(
            &osv_url("crates.io"),
            &osv_zip(&[record(
                "RUSTSEC-2026-0001",
                "crates.io",
                "a",
                "2026-11-08T00:00:00Z",
            )]),
            "\"c3\"",
        );
        breaks(&t);
        assert!(copy::sync(&d, &t, NOW).is_err(), "{what}: synced");
        assert_eq!(
            std::fs::read(d.join("copy/copy.json")).unwrap(),
            before,
            "{what}"
        );
        assert!(!d.join("copy.new").exists(), "{what}: left copy.new");
        let c = Copy::open(&d).unwrap();
        assert_eq!(c.synced_at(), NOW - 3600, "{what}");
        assert!(c.index().contains_key("RUSTSEC-2024-0421"), "{what}");
    }
}

/// A source that has not changed is not downloaded again: the server's tag
/// goes with the request, and the old file is kept.
#[test]
fn the_sync_downloads_only_what_changed() {
    let d = TestDir::new("patrol-copy");
    synced(&d, NOW - 3600);
    let t = sources();
    t.body(
        &osv_url("npm"),
        &osv_zip(&[record(
            "GHSA-1111-2222-3333",
            "npm",
            "left-pad",
            "2026-11-08T00:00:00Z",
        )]),
        "\"n2\"",
    );
    let c = copy::sync(&d, &t, NOW).unwrap();
    let asked = t.asked.borrow();
    assert!(asked.contains(&(osv_url("crates.io"), Some("\"c1\"".to_owned()))));
    assert!(asked.contains(&(osv_url("npm"), Some("\"n1\"".to_owned()))));
    assert!(asked.contains(&(KEV_URL.to_owned(), Some("\"k1\"".to_owned()))));
    assert_eq!(c.synced_at(), NOW);
    let index = c.index();
    assert!(
        index.contains_key("RUSTSEC-2024-0421"),
        "kept from the old copy"
    );
    assert!(
        index.contains_key("GHSA-1111-2222-3333"),
        "the new npm file"
    );
    assert!(
        !index.contains_key("GHSA-xvch-5gv4-984h"),
        "the old npm file is gone"
    );
    assert_eq!(
        zip_names(&d.join("copy/osv/osv-scalibr/crates.io/all.zip")),
        ["RUSTSEC-2024-0421.json", "GHSA-h97m-ww89-6jmq.json"]
    );
    assert_eq!(c.kev().unwrap().len(), 1);
}

#[test]
fn two_syncs_never_run_at_once() {
    let d = TestDir::new("patrol-copy");
    let held = std::fs::File::create(d.join("sync.lock")).unwrap();
    held.lock().unwrap();
    assert_eq!(
        copy::sync(&d, &sources(), NOW).unwrap_err(),
        "another sync is running"
    );
    // Unlocked, not only closed: a child another test forks may hold a copy.
    held.unlock().unwrap();
    drop(held);
    assert!(copy::sync(&d, &sources(), NOW).is_ok());
}

#[test]
fn the_allowed_prefixes_are_the_three_read_licences() {
    for id in ["RUSTSEC-2024-0421", "GHSA-xvch-5gv4-984h", "MAL-2026-2"] {
        assert!(patrol::allowed(id), "{id}");
    }
    for id in ["PYSEC-2026-1", "GO-2026-1", "CVE-2021-44906", "mal-2026-2"] {
        assert!(!patrol::allowed(id), "{id}");
    }
    assert_eq!(
        patrol::source_url("MAL-2026-2"),
        "https://osv.dev/vulnerability/MAL-2026-2"
    );
}
