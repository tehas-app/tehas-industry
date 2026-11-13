//! The KEV join, end to end through a scan: which candidates count as on
//! KEV, and what that does to their level. Each test builds the scanner's
//! output and the copy's KEV list itself, so each arm of the join is driven
//! by its own data rather than by a fixture that happens to hold both.

use crate::common;

use common::setup::Setup;
use patrol::copy::kev_ids;
use patrol::scan;
use patrol::severity::Severity;
use patrol::{Candidate, Reach};
use serde_json::{Value, json};

/// Replace the synced copy's KEV list with one naming `cves`.
fn kev_names(s: &Setup, cves: &[&str]) {
    std::fs::write(s.dir.join("patrol/copy/kev.json"), common::kev(cves)).unwrap();
}

/// An OSV record of `id` for idna, fixed in 0.5.1, with these aliases.
fn idna_record(id: &str, aliases: &[&str]) -> Value {
    json!({
        "id": id,
        "modified": "2026-01-01T00:00:00Z",
        "summary": format!("{id} in idna"),
        "aliases": aliases,
        "affected": [{
            "package": {"name": "idna", "ecosystem": "crates.io"},
            "ranges": [{"type": "SEMVER", "events": [{"introduced": "0"}, {"fixed": "0.5.1"}]}]
        }]
    })
}

/// What the scanner prints for a Cargo.lock locking idna 0.5.0, with one
/// group of `ids` whose own aliases are `group_aliases`, made of `records`.
/// Its score of 2.0 is low, and 0.5.1 is a plain bump: without KEV the
/// candidate is low.
fn idna_output(ids: &[&str], group_aliases: &[&str], records: &[Value]) -> String {
    json!({
        "results": [{
            "source": {"path": "@SRC@/Cargo.lock", "type": "lockfile"},
            "packages": [{
                "package": {"name": "idna", "version": "0.5.0", "ecosystem": "crates.io"},
                "groups": [{"ids": ids, "aliases": group_aliases, "max_severity": "2.0"}],
                "vulnerabilities": records
            }]
        }]
    })
    .to_string()
}

fn scan_idna(output: &str, kev: &[&str]) -> Vec<Candidate> {
    let s = Setup::new();
    s.commit(&[("Cargo.lock", "version = 4\n")], Some("v1.0.0"));
    s.scanner_prints(output);
    kev_names(&s, kev);
    scan::scan("tehas/tools", &s.clone, &s.options())
        .unwrap()
        .candidates
}

#[test]
fn a_kev_cve_only_in_the_advisory_records_aliases_is_on_kev() {
    // The group carries no alias; the CVE is only in the record's own
    // aliases, as the copy holds it and the scanner prints it.
    let out = idna_output(
        &["GHSA-aaaa-bbbb-cccc"],
        &[],
        &[idna_record("GHSA-aaaa-bbbb-cccc", &["CVE-2026-1001"])],
    );
    let c = scan_idna(&out, &["CVE-2026-1001"]);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].advisory, "GHSA-aaaa-bbbb-cccc");
    assert!(c[0].severity_inputs.kev);
    // Low by its score and a plain bump, high because it is exploited.
    assert_eq!(c[0].reach, Reach::Unknown);
    assert_eq!(c[0].severity, Severity::High);

    let c = scan_idna(&out, &["CVE-2026-9999"]);
    assert!(!c[0].severity_inputs.kev);
    assert_eq!(c[0].severity, Severity::Low);
}

#[test]
fn a_rustsec_advisory_whose_cve_is_on_kev_is_on_kev() {
    // The candidate goes by its RustSec id. The CVE is only in the group's
    // aliases: neither record lists it.
    let ids = ["GHSA-dddd-eeee-ffff", "RUSTSEC-2026-0001"];
    let out = idna_output(
        &ids,
        &["CVE-2026-1002", "GHSA-dddd-eeee-ffff", "RUSTSEC-2026-0001"],
        &[
            idna_record("GHSA-dddd-eeee-ffff", &[]),
            idna_record("RUSTSEC-2026-0001", &[]),
        ],
    );
    let c = scan_idna(&out, &["CVE-2026-1002"]);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].advisory, "RUSTSEC-2026-0001");
    assert!(c[0].aliases.contains(&"CVE-2026-1002".to_owned()));
    assert!(c[0].severity_inputs.kev);
    assert_eq!(c[0].severity, Severity::High);

    // The same, with the CVE in the RustSec record's aliases only.
    let out = idna_output(
        &ids,
        &[],
        &[
            idna_record("GHSA-dddd-eeee-ffff", &[]),
            idna_record("RUSTSEC-2026-0001", &["CVE-2026-1002"]),
        ],
    );
    let c = scan_idna(&out, &["CVE-2026-1002"]);
    assert_eq!(c[0].advisory, "RUSTSEC-2026-0001");
    assert!(c[0].severity_inputs.kev);
    assert_eq!(c[0].severity, Severity::High);
}

#[test]
fn a_kev_cve_no_candidate_carries_changes_nothing() {
    let scan_with = |kev: &[&str]| {
        let s = Setup::new();
        s.commit(
            &[
                ("Cargo.lock", "version = 4\n"),
                ("host/package-lock.json", "{\"lockfileVersion\": 3}\n"),
            ],
            Some("v1.0.0"),
        );
        kev_names(&s, kev);
        scan::scan("tehas/tools", &s.clone, &s.options())
            .unwrap()
            .candidates
    };
    // The recorded output's two candidates carry CVE-2024-12224 and
    // CVE-2021-44906. A KEV of neither marks neither.
    let none = scan_with(&["CVE-1999-0001"]);
    assert_eq!(none.len(), 2);
    assert!(none.iter().all(|c| !c.severity_inputs.kev));
    assert_eq!(none[0].severity, Severity::Medium);

    // Adding an unrelated CVE to a KEV that marks one leaves the result as
    // it was.
    let one = scan_with(&["CVE-2021-44906"]);
    let more = scan_with(&["CVE-2021-44906", "CVE-1999-0001"]);
    assert_eq!(one, more);
    assert!(!one[0].severity_inputs.kev);
    assert!(one[1].severity_inputs.kev);
}

#[test]
fn kev_ids_keeps_the_string_cve_ids_and_drops_the_rest() {
    let list = json!({"vulnerabilities": [
        {"cveID": "CVE-2026-1001"},
        {"cveId": "CVE-2026-1002"},
        {"cveID": 2026},
        {"cveID": null},
        {},
        {"cveID": "CVE-2026-1003", "vendorProject": "x"}
    ]});
    let ids = kev_ids(list.to_string().as_bytes()).unwrap();
    assert_eq!(
        ids.into_iter().collect::<Vec<_>>(),
        ["CVE-2026-1001", "CVE-2026-1003"]
    );
}
