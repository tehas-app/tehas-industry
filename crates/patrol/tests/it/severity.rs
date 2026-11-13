//! A finding's severity: a pure function of its score, KEV, reach and fix
//! (spec, "Severity").

use patrol::Reach::{NotReached, Reached, Unknown};
use patrol::SeverityInputs;
use patrol::parse;
use patrol::severity::{Severity, cvss3_base, plain_bump, score, severity};

const OUTPUT: &str = include_str!("../fixtures/osv-scanner-output.json");

#[test]
fn cvss_bands() {
    for (s, want) in [
        (10.0, Severity::Critical),
        (9.0, Severity::Critical),
        (8.9, Severity::High),
        (7.0, Severity::High),
        (6.9, Severity::Medium),
        (4.0, Severity::Medium),
        (3.9, Severity::Low),
        (0.0, Severity::Low),
    ] {
        assert_eq!(severity(Some(s), false, Reached, false), want, "{s}");
    }
}

#[test]
fn no_score_is_medium() {
    assert_eq!(severity(None, false, Reached, false), Severity::Medium);
    assert_eq!(severity(None, false, Unknown, true), Severity::Medium);
    assert_eq!(score(&SeverityInputs::default()), None);
}

#[test]
fn kev_is_at_least_high() {
    assert_eq!(severity(Some(2.0), true, Reached, false), Severity::High);
    assert_eq!(severity(None, true, Reached, false), Severity::High);
    assert_eq!(
        severity(Some(9.8), true, Reached, false),
        Severity::Critical
    );
}

#[test]
fn not_reached_plain_bump_is_low() {
    assert_eq!(severity(Some(9.8), false, NotReached, true), Severity::Low);
    // Unknown counts as reached, and a fix that needs a manifest change is
    // not a plain bump.
    assert_eq!(
        severity(Some(9.8), false, Unknown, true),
        Severity::Critical
    );
    assert_eq!(
        severity(Some(9.8), false, NotReached, false),
        Severity::Critical
    );

    assert!(plain_bump("1.2.5", Some("1.2.6")));
    assert!(plain_bump("1.2.5", Some("1.4.0")));
    assert!(plain_bump("0.3.1", Some("0.3.5")));
    assert!(!plain_bump("0.5.0", Some("1.0.0")));
    assert!(!plain_bump("0.3.1", Some("0.4.0")));
    assert!(!plain_bump("0.0.3", Some("0.0.4")));
    assert!(!plain_bump("1.2.5", None));
    assert!(!plain_bump("1.2.5", Some("1.2.4")));
    assert!(!plain_bump("1.2.5", Some("not a version")));
}

#[test]
fn kev_and_not_reached_is_high() {
    assert_eq!(severity(Some(9.8), true, NotReached, true), Severity::High);
    assert_eq!(severity(Some(3.0), true, NotReached, true), Severity::High);
}

#[test]
fn an_unscorable_vector_is_no_score() {
    for v in [
        "CVSS:4.0/AV:N/AC:H/AT:N/PR:N/UI:N/VC:L/VI:L/VA:N/SC:N/SI:N/SA:N",
        "AV:N/AC:L/Au:N/C:P/I:P/A:P",
        "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H",
        "CVSS:3.1/AV:X/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H",
        "CVSS:3.1/AV:N/AV:L/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H",
        "not a vector",
    ] {
        assert_eq!(cvss3_base(v), None, "{v}");
        let inputs = SeverityInputs {
            cvss: vec![v.to_owned()],
            ..Default::default()
        };
        assert_eq!(score(&inputs), None, "{v}");
    }
}

#[test]
fn a_vector_is_scored_when_the_scanner_gives_no_score() {
    for (v, want) in [
        ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H", 9.8),
        ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H", 7.5),
        ("CVSS:3.1/AV:N/AC:L/PR:N/UI:R/S:C/C:L/I:L/A:N", 6.1),
        ("CVSS:3.0/AV:L/AC:L/PR:L/UI:N/S:U/C:H/I:N/A:N", 5.5),
        ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:N", 0.0),
        ("CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:C/C:H/I:H/A:H/E:P", 10.0),
    ] {
        assert_eq!(cvss3_base(v), Some(want), "{v}");
    }
    // The scanner's score wins; the highest vector is the fallback.
    let inputs = SeverityInputs {
        max_severity: Some("4.2".to_owned()),
        cvss: vec!["CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:H/I:H/A:H".to_owned()],
        kev: false,
    };
    assert_eq!(score(&inputs), Some(4.2));
    let inputs = SeverityInputs {
        max_severity: None,
        cvss: vec![
            "CVSS:3.1/AV:N/AC:L/PR:N/UI:R/S:C/C:L/I:L/A:N".to_owned(),
            "CVSS:3.1/AV:N/AC:L/PR:N/UI:N/S:U/C:N/I:N/A:H".to_owned(),
        ],
        kev: false,
    };
    assert_eq!(score(&inputs), Some(7.5));
}

#[test]
fn the_parse_gives_each_candidate_its_level() {
    let c = parse::candidates(OUTPUT.as_bytes()).unwrap();
    // 6.3, reach unknown: medium. 9.8: critical.
    assert_eq!(c[0].severity, Severity::Medium);
    assert_eq!(c[1].severity, Severity::Critical);
    let json = serde_json::to_value(&c[1]).unwrap();
    assert_eq!(json["severity"], "critical");
}
