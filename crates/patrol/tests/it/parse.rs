//! The scanner's output read into candidates: a pure function, on recorded
//! output (fixtures/SOURCE says where it is from).

use std::cmp::Ordering;

use patrol::severity::{self, compare};

const OUTPUT: &str = include_str!("../fixtures/osv-scanner-output.json");

#[test]
fn parse_reads_recorded_output() {
    let out = severity::output(OUTPUT.as_bytes()).unwrap();
    assert_eq!(
        out.sources,
        ["@SRC@/Cargo.lock", "@SRC@/host/package-lock.json"]
    );
    let c = &out.candidates;
    assert_eq!(c.len(), 2, "{c:#?}");

    // One advisory under two ids is one candidate, by RustSec's id.
    assert_eq!(c[0].advisory, "RUSTSEC-2024-0421");
    assert_eq!(c[0].aliases, ["CVE-2024-12224", "GHSA-h97m-ww89-6jmq"]);
    assert_eq!(
        c[0].source_url,
        "https://rustsec.org/advisories/RUSTSEC-2024-0421.html"
    );
    assert_eq!(
        (
            c[0].package.as_str(),
            c[0].version.as_str(),
            c[0].ecosystem.as_str()
        ),
        ("idna", "0.5.0", "crates.io")
    );
    assert_eq!(c[0].lockfile, "@SRC@/Cargo.lock");
    assert_eq!(c[0].fixed.as_deref(), Some("1.0.0"));
    assert_eq!(c[0].severity_inputs.max_severity.as_deref(), Some("6.3"));
    assert_eq!(
        c[0].severity_inputs.cvss,
        ["CVSS:4.0/AV:N/AC:H/AT:N/PR:N/UI:N/VC:L/VI:L/VA:N/SC:N/SI:N/SA:N"]
    );
    assert!(c[0].summary.starts_with("`idna` accepts Punycode labels"));
    assert!(!c[0].severity_inputs.kev, "the parse never sets kev");

    // Of two ranges, the one the version is in gives the fix.
    assert_eq!(c[1].advisory, "GHSA-xvch-5gv4-984h");
    assert_eq!(
        c[1].source_url,
        "https://github.com/advisories/GHSA-xvch-5gv4-984h"
    );
    assert_eq!(c[1].aliases, ["CVE-2021-44906"]);
    assert_eq!(
        (c[1].package.as_str(), c[1].version.as_str()),
        ("minimist", "1.2.5")
    );
    assert_eq!(c[1].lockfile, "@SRC@/host/package-lock.json");
    assert_eq!(c[1].fixed.as_deref(), Some("1.2.6"));
    assert_eq!(c[1].severity_inputs.max_severity.as_deref(), Some("9.8"));

    assert_eq!(
        severity::candidates(OUTPUT.as_bytes()).unwrap(),
        out.candidates
    );
}

/// Output that does not read is an error, never an empty list: the scan
/// then reports nothing, not "nothing found".
#[test]
fn an_unparsed_output_reports_nothing() {
    for bad in [
        "",
        "not json",
        "{}",
        r#"{"results": {}}"#,
        r#"{"results": [{"packages": []}]}"#,
        r#"{"results": [{"source": {"path": ""}}]}"#,
        r#"{"results": [{"source": {"path": "/x/Cargo.lock"}, "packages": [{"package": {"name": "a", "version": "1.0.0", "ecosystem": ""}}]}]}"#,
        r#"{"results": [{"source": {"path": "/x/Cargo.lock"}, "packages": [{"package": {"name": "a", "version": "1.0.0", "ecosystem": "crates.io"}, "vulnerabilities": [{"summary": "no id"}]}]}]}"#,
        r#"{"results": [{"source": {"path": "/x/Cargo.lock"}, "packages": [{"package": {"name": "a", "version": "1.0.0", "ecosystem": "crates.io"}, "groups": [{"ids": ["RUSTSEC-1"]}], "vulnerabilities": []}]}]}"#,
    ] {
        assert!(
            severity::candidates(bad.as_bytes()).is_err(),
            "{bad:?} read"
        );
    }
}

/// A clean scan still lists its sources: that is how a lockfile read with
/// nothing found is told from one not read at all.
#[test]
fn a_clean_output_lists_its_sources_and_no_candidates() {
    let out = severity::output(
        br#"{"results": [{"source": {"path": "/x/bun.lock", "type": "lockfile"}, "packages": [{"package": {"name": "a", "version": "1.0.0", "ecosystem": "npm"}}]}]}"#,
    )
    .unwrap();
    assert_eq!(out.sources, ["/x/bun.lock"]);
    assert!(out.candidates.is_empty());
    // Every package is kept for the record, named as the copy's index
    // names them.
    assert_eq!(out.packages.into_iter().collect::<Vec<_>>(), ["npm/a"]);
    assert!(
        severity::output(br#"{"results": []}"#)
            .unwrap()
            .sources
            .is_empty()
    );
}

/// A record no group names is a candidate of its own, and without a range
/// that holds the version there is no fixed version.
#[test]
fn an_ungrouped_record_is_its_own_candidate() {
    let out = severity::candidates(
        br#"{"results": [{"source": {"path": "/x/Cargo.lock"}, "packages": [{"package": {"name": "a", "version": "2.0.0", "ecosystem": "crates.io"}, "vulnerabilities": [{"id": "GHSA-aaaa-bbbb-cccc", "affected": [{"package": {"name": "a", "ecosystem": "crates.io"}, "ranges": [{"type": "SEMVER", "events": [{"introduced": "0"}, {"fixed": "1.5.0"}]}]}]}]}]}]}"#,
    )
    .unwrap();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].advisory, "GHSA-aaaa-bbbb-cccc");
    assert_eq!(out[0].fixed, None);
    assert_eq!(out[0].severity_inputs.max_severity, None);
}

#[test]
fn versions_compare_as_semver() {
    assert_eq!(compare("1.2.5", "1.2.6"), Some(Ordering::Less));
    assert_eq!(compare("1.10.0", "1.9.0"), Some(Ordering::Greater));
    assert_eq!(compare("1.0.0-rc.1", "1.0.0"), Some(Ordering::Less));
    assert_eq!(compare("0.0.0-0", "0.0.0"), Some(Ordering::Less));
    assert_eq!(
        compare("1.0.0-alpha.2", "1.0.0-alpha.10"),
        Some(Ordering::Less)
    );
    assert_eq!(compare("1.0.0+build", "1.0.0"), Some(Ordering::Equal));
    assert_eq!(compare("v2.7.0", "2.7.0"), Some(Ordering::Equal));
    assert_eq!(compare("1.0", "1.0.0"), None);
    assert_eq!(compare("abc", "1.0.0"), None);
}
