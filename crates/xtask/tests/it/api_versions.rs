//! The served APIs held to their records (docs/specs/2026-12-01-ui-layer.md,
//! section 11.2, #2226). For each of `obeya`, `view-list`, `a2ui` and
//! `gateway`: what the code, the samples and the schemas make is the
//! current version's record; every earlier record of the same major is in
//! it; nothing is added on an unchanged version; and each record is locked
//! by its sha256 in `api/versions.lock`. A removal or a changed shape fails
//! unless the major moves. `scripts/verify.sh` runs this with every test.
//!
//! The check is pure, so most tests here run it on small made up records.

use std::collections::{BTreeMap, BTreeSet};

use xtask::{ApiTree, ApiVersion, api_check, api_tree, root, sha256_hex};

fn v(s: &str) -> ApiVersion {
    ApiVersion::parse(s).unwrap_or_else(|| panic!("{s} is no version"))
}

/// A record's text: one line each, sorted.
fn text(lines: &BTreeSet<String>) -> String {
    lines.iter().map(|l| format!("{l}\n")).collect()
}

fn lines(all: &[&str]) -> BTreeSet<String> {
    all.iter().map(|l| (*l).to_owned()).collect()
}

/// A tree of one API, `obeya`, at `now`, with `records` on disk, each
/// locked as written, and the code making `made`.
fn tree(now: &str, made: &[&str], records: &[(&str, &[&str])]) -> ApiTree {
    let mut t = ApiTree {
        current: BTreeMap::from([("obeya".to_owned(), v(now))]),
        made: BTreeMap::from([("obeya".to_owned(), lines(made))]),
        ..ApiTree::default()
    };
    for (version, record) in records {
        let body = text(&lines(record));
        let sha = sha256_hex(body.as_bytes());
        t.lock.push_str(&format!("{sha}  obeya/{version}.txt\n"));
        t.records.insert(("obeya".to_owned(), v(version)), body);
    }
    t
}

const A: &str = "route GET /annex/obeya/who";
const B: &str = "shape who 200 .login string";
const C: &str = "route GET /annex/obeya/serves";

fn says(problems: &[String], part: &str) -> bool {
    problems.iter().any(|p| p.contains(part))
}

#[test]
fn records_that_match_the_code_pass() {
    let t = tree("2.0", &[A, B], &[("2.0", &[A, B])]);
    assert_eq!(api_check(&t), Vec::<String>::new());
}

#[test]
fn an_addition_on_a_new_minor_passes() {
    let t = tree("2.1", &[A, B, C], &[("2.0", &[A, B]), ("2.1", &[A, B, C])]);
    assert_eq!(api_check(&t), Vec::<String>::new());
}

#[test]
fn an_addition_on_an_unchanged_version_fails() {
    let t = tree("2.0", &[A, B, C], &[("2.0", &[A, B])]);
    let problems = api_check(&t);
    assert!(says(&problems, "with no new version"), "{problems:#?}");
    assert!(says(&problems, C), "{problems:#?}");
}

#[test]
fn a_record_rewritten_with_an_addition_fails_by_its_lock() {
    // The record and the code agree, but the record is not the one locked:
    // more lines on an unchanged version.
    let mut t = tree("2.0", &[A, B, C], &[("2.0", &[A, B])]);
    t.records
        .insert(("obeya".to_owned(), v("2.0")), text(&lines(&[A, B, C])));
    let problems = api_check(&t);
    assert!(says(&problems, "never edited"), "{problems:#?}");
}

#[test]
fn a_removal_within_a_major_fails() {
    // The code drops B: the current record no longer matches.
    let t = tree("2.0", &[A], &[("2.0", &[A, B])]);
    let problems = api_check(&t);
    assert!(says(&problems, "moves obeya's major"), "{problems:#?}");
    // And written as a new minor, the earlier record is not contained.
    let t = tree("2.1", &[A], &[("2.0", &[A, B]), ("2.1", &[A])]);
    let problems = api_check(&t);
    assert!(
        says(&problems, &format!("`{B}` of 2.0 is not in 2.1")),
        "{problems:#?}"
    );
}

#[test]
fn a_changed_shape_within_a_major_fails() {
    let retyped = "shape who 200 .login integer";
    let t = tree(
        "2.1",
        &[A, retyped],
        &[("2.0", &[A, B]), ("2.1", &[A, retyped])],
    );
    let problems = api_check(&t);
    assert!(
        says(&problems, &format!("`{B}` of 2.0 is not in 2.1")),
        "{problems:#?}"
    );
}

#[test]
fn a_major_move_may_drop_anything() {
    let t = tree(
        "3.0",
        &[C],
        &[("2.0", &[A, B]), ("2.1", &[A, B, C]), ("3.0", &[C])],
    );
    assert_eq!(api_check(&t), Vec::<String>::new());
}

#[test]
fn a_record_removed_or_unlocked_fails() {
    let mut t = tree("2.1", &[A, B], &[("2.0", &[A]), ("2.1", &[A, B])]);
    t.records.remove(&("obeya".to_owned(), v("2.0")));
    let problems = api_check(&t);
    assert!(says(&problems, "never removed"), "{problems:#?}");

    let mut t = tree("2.0", &[A], &[("2.0", &[A])]);
    t.lock.clear();
    let problems = api_check(&t);
    assert!(
        says(&problems, "is not in api/versions.lock"),
        "{problems:#?}"
    );
}

#[test]
fn a_version_with_no_record_or_a_record_above_it_fails() {
    let t = tree("2.1", &[A], &[("2.0", &[A])]);
    assert!(says(&api_check(&t), "2.1 has no record"));
    let t = tree("2.0", &[A], &[("2.0", &[A]), ("2.1", &[A])]);
    assert!(says(&api_check(&t), "a record above the version"));
}

#[test]
fn a_version_is_major_dot_minor() {
    assert_eq!(
        v("2.10"),
        ApiVersion {
            major: 2,
            minor: 10
        }
    );
    for bad in ["2", "2.", ".1", "2.0.1", "v2.0", "2.x", ""] {
        assert_eq!(ApiVersion::parse(bad), None, "{bad}");
    }
    assert!(v("2.10") > v("2.9"));
}

/// The tree as it is, read once for the tests below.
fn real() -> ApiTree {
    api_tree(&root(), wire::SERVED_APIS).unwrap_or_else(|e| panic!("cargo xtask api-versions: {e}"))
}

/// The four served APIs, each at a version, compiled from
/// `api/versions.toml`, each with its generator.
#[test]
fn industry_serves_the_four_apis() {
    let tree = real();
    let names: Vec<&str> = tree.current.keys().map(String::as_str).collect();
    assert_eq!(names, ["a2ui", "gateway", "obeya", "view-list"]);
    assert_eq!(
        tree.made.keys().collect::<Vec<_>>(),
        tree.current.keys().collect::<Vec<_>>(),
        "a generator for each served API, and no other"
    );
}

/// The tree as it is: the records hold.
#[test]
fn the_served_apis_hold_to_their_records() {
    let problems = api_check(&real());
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Each record holds what its API is said to hold: the routes, headers
/// and sentences of the annex door and the answers' shapes; the view
/// list's words; the catalog's components; the gateway's surface and its
/// own answers.
#[test]
fn each_record_holds_its_apis_parts() {
    let made = real().made;
    let has = |api: &str, line: &str| {
        assert!(made[api].contains(line), "{api} has no `{line}`");
    };
    has("obeya", "route GET /annex/obeya/who");
    has("obeya", "header x-industry-apis");
    has("obeya", "shape who 200 .login string");
    has("obeya", "obeya-sentence Obeya is not on for that factory");
    has("view-list", "word list .views[].place.kind menu");
    has("view-list", "closed list .views[]");
    has("a2ui", "component Card");
    has("gateway", "gateway-route GET /<pool>/v1/models");
    has(
        "gateway",
        "shape 503 application/json .error.message string",
    );
    assert!(
        !made["obeya"].contains("header x-industry-wizard"),
        "the wizard's header is not Obeya's"
    );
}
