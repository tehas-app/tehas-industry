//! The two reads #1736's production paths reach that slice 18 left
//! unbuilt, over replays: `Tickets::kinds`, the organisation's issue types
//! (the fields pass asks it first on every sync), and
//! `CodeHost::changed_files`, REST's list of a pull request's files (the
//! sync's and the loop's reads of a change past the board's files bound).
//! tehas-ports' laws run over each: `tickets::kinds_hold_no_unknown` and
//! `lists::past_the_bound_is_unread`. The organisation's answers are
//! shaped as GitHub answered the question live (2026-11-24, read only).

use tehas_ports::{
    ALL_MAX, Bound, ChangeNo, Kind, MarkName, Outcome, PortName, Reports, Tickets, Unread, laws,
};

use super::super::code_host::files::{LISTED_MAX, files_path};
use super::super::kinds::KINDS;
use super::super::replay::Step;
use super::issues::{all_played, body, data, items, ok, played, status, step, vars};
use super::reads::{self, Q, Read, every_failure, ours};

fn ok_law(law: laws::Law) {
    if let Err(broken) = law {
        panic!("{}: {}", broken.law, broken.what);
    }
}

/// The question of the page of types after `cursor`.
fn kinds_q(cursor: Option<&str>, answer: String) -> Step {
    step(body(KINDS, &vars(None, Some(cursor))), ok(answer))
}

/// An organisation's page of `types` (name, enabled), of `total`, with the
/// cursor of the next page when there is one.
fn org_page(total: usize, next: Option<&str>, types: &[(&str, bool)]) -> String {
    let nodes: Vec<String> = types
        .iter()
        .map(|(n, on)| format!(r#"{{"name":{},"isEnabled":{on}}}"#, serde_json::json!(n)))
        .collect();
    let info = match next {
        Some(c) => format!(r#"{{"hasNextPage":true,"endCursor":"{c}"}}"#),
        None => r#"{"hasNextPage":false,"endCursor":"Mw"}"#.to_owned(),
    };
    data(format!(
        r#"{{"owner":{{"__typename":"Organization","issueTypes":{{"totalCount":{total},"pageInfo":{info},"nodes":[{}]}}}}}}"#,
        nodes.join(",")
    ))
}

/// A person's project: GitHub's answer names the owner's type alone.
fn user_answer() -> String {
    data(r#"{"owner":{"__typename":"User"}}"#.to_owned())
}

fn other(name: &str) -> Kind {
    Kind::Other(MarkName::new(name).unwrap())
}

#[test]
fn an_organisations_kinds_hold_no_unknown() {
    // A type no kind can be named is left out, as is one turned off.
    let types = [
        ("Task", true),
        ("Bug", true),
        ("Feature", true),
        ("Won't fix \u{1f680}", true),
        ("Spike", false),
        ("Chore", true),
    ];
    let (site, player) = played(vec![kinds_q(None, org_page(6, None, &types))]);
    let mut h = items(&site);
    ok_law(laws::tickets::kinds_hold_no_unknown(&mut h));
    all_played(&player);

    let (site, player) = played(vec![kinds_q(None, org_page(6, None, &types))]);
    let mut h = items(&site);
    let kinds = h.kinds().unwrap().into_items();
    assert_eq!(
        kinds,
        [Kind::Task, Kind::Bug, Kind::Feature, other("Chore")]
    );
    let reports = h.take_reports();
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(
        (reports[0].port, &reports[0].outcome, reports[0].calls),
        (PortName::Tickets, &Outcome::Unread(Unread::Malformed), 1),
        "the type left out is reported once"
    );
    all_played(&player);
}

#[test]
fn a_persons_project_has_no_kinds() {
    let (site, player) = played(vec![kinds_q(None, user_answer())]);
    let mut h = items(&site);
    ok_law(laws::tickets::kinds_hold_no_unknown(&mut h));
    all_played(&player);

    let (site, player) = played(vec![kinds_q(None, user_answer())]);
    let mut h = items(&site);
    assert_eq!(h.kinds().map(|k| k.into_items()), Ok(Vec::new()));
    assert!(h.take_reports().is_empty());
    all_played(&player);
}

#[test]
fn kinds_are_read_page_by_page_and_cut_past_the_bound() {
    let first: Vec<(String, bool)> = (0..100).map(|i| (format!("Type {i}"), true)).collect();
    let first: Vec<(&str, bool)> = first.iter().map(|(n, on)| (n.as_str(), *on)).collect();
    let (site, player) = played(vec![
        kinds_q(None, org_page(101, Some("c1"), &first)),
        kinds_q(Some("c1"), org_page(101, None, &[("Bug", true)])),
    ]);
    let mut h = items(&site);
    let kinds = h.kinds().unwrap().into_items();
    assert_eq!(kinds.len(), 101);
    assert_eq!((&kinds[0], &kinds[100]), (&other("Type 0"), &Kind::Bug));
    all_played(&player);

    // Past `ALL_MAX` by the first page's count: no page more is asked.
    let past = ALL_MAX.get() as usize + 1;
    let (site, player) = played(vec![kinds_q(None, org_page(past, Some("c1"), &first))]);
    let mut h = items(&site);
    assert_eq!(h.kinds().map(|_| ()), Err(Outcome::Unread(Unread::Cut)));
    all_played(&player);
}

#[test]
fn a_malformed_kinds_answer_is_unread() {
    let malformed = Err(Outcome::Unread(Unread::Malformed));
    for answer in [
        // An organisation's answer without its page.
        data(r#"{"owner":{"__typename":"Organization","issueTypes":null}}"#.to_owned()),
        // An owner of a type GitHub has no types on, or none named.
        data(r#"{"owner":{"__typename":"Enterprise"}}"#.to_owned()),
        data(r#"{"owner":{}}"#.to_owned()),
        // A page without its count, and a node that is not one.
        data(
            r#"{"owner":{"__typename":"Organization","issueTypes":{"pageInfo":{"hasNextPage":false},"nodes":[]}}}"#
                .to_owned(),
        ),
        data(
            r#"{"owner":{"__typename":"Organization","issueTypes":{"totalCount":1,"pageInfo":{"hasNextPage":false},"nodes":[{"name":"Bug"}]}}}"#
                .to_owned(),
        ),
        // No project.
        r#"{"data":{"repository":null}}"#.to_owned(),
    ] {
        let (site, player) = played(vec![kinds_q(None, answer.clone())]);
        let mut h = items(&site);
        assert_eq!(h.kinds().map(|_| ()), malformed, "{answer}");
        all_played(&player);
    }
    // A page that holds fewer types than its count says, and one type
    // twice.
    for answer in [
        org_page(2, None, &[("Bug", true)]),
        org_page(2, None, &[("Bug", true), ("Bug", true)]),
    ] {
        let (site, player) = played(vec![kinds_q(None, answer.clone())]);
        let mut h = items(&site);
        assert_eq!(
            h.kinds().map(|_| ()),
            Err(Outcome::Unread(Unread::Inconsistent)),
            "{answer}"
        );
        all_played(&player);
    }
    // An actor that may not read the organisation's types, as GitHub
    // answered it live: refused, never an empty list.
    let forbidden = r#"{"data":{"repository":{"owner":{"__typename":"Organization","issueTypes":null}}},"errors":[{"type":"FORBIDDEN","path":["repository","owner","issueTypes"],"locations":[{"line":1,"column":141}],"message":"x does not have permission to retrieve issueType information."}]}"#;
    let (site, player) = played(vec![step(
        body(KINDS, &vars(None, Some(None))),
        status(200, forbidden),
    )]);
    let mut h = items(&site);
    assert_eq!(h.kinds().map(|_| ()), Err(Outcome::Forbidden));
    all_played(&player);
}

fn no(n: u64) -> ChangeNo {
    ChangeNo::new(n).unwrap()
}

/// The list of pull request 7's files, page `page` of `per`.
fn files_q(per: u32, page: u32) -> Q {
    Q::Get(files_path("acme", "web", 7, per, page))
}

/// GitHub's REST list of `paths`, each one line added and none deleted.
fn files_page<S: AsRef<str>>(paths: &[S]) -> String {
    let files: Vec<String> = paths
        .iter()
        .map(|p| {
            format!(
                r#"{{"sha":"bbcd538c8e72b8c175046e27cc8f907076331401","filename":"{}","status":"modified","additions":1,"deletions":0,"changes":1}}"#,
                p.as_ref()
            )
        })
        .collect();
    format!("[{}]", files.join(","))
}

fn named(from: usize, to: usize) -> Vec<String> {
    (from..to).map(|i| format!("src/f{i}.rs")).collect()
}

#[test]
fn changed_files_past_the_bound_are_unread() {
    let three = files_page(&["src/a.rs", "src/b.rs", "docs/c.md"]);
    let p = reads::played(vec![
        files_q(4, 1).step(reads::ok(&three)),
        files_q(3, 1).step(reads::ok(&three)),
    ]);
    let mut h = p.code_host(&ours());
    ok_law(laws::lists::past_the_bound_is_unread(
        |b| h.changed_files(no(7), b),
        3,
    ));
    p.all_asked();
}

#[test]
fn changed_files_are_read_page_by_page() {
    let p = reads::played(vec![
        files_q(100, 1).step(reads::ok(&files_page(&named(0, 100)))),
        files_q(100, 2).step(reads::ok(&files_page(&named(100, 105)))),
    ]);
    let files = p
        .code_host(&ours())
        .changed_files(no(7), ALL_MAX)
        .unwrap()
        .into_items();
    assert_eq!(files.len(), 105);
    assert_eq!(files[104].path.as_str(), "src/f104.rs");
    assert_eq!((files[0].added, files[0].deleted), (1, 0));
    p.all_asked();
    // A list that ends on a full page asks one page more, which is empty.
    let p = reads::played(vec![
        files_q(100, 1).step(reads::ok(&files_page(&named(0, 100)))),
        files_q(100, 2).step(reads::ok("[]")),
    ]);
    let files = p.code_host(&ours()).changed_files(no(7), ALL_MAX).unwrap();
    assert_eq!(files.items().len(), 100);
    p.all_asked();
}

#[test]
fn a_list_github_may_have_cut_is_cut() {
    // GitHub lists at most `LISTED_MAX` files and says nothing of more: a
    // list that reaches it is never whole, whatever the bound.
    let pages = LISTED_MAX / 100;
    let steps = (0..pages)
        .map(|i| {
            let page = u32::try_from(i + 1).unwrap();
            files_q(100, page).step(reads::ok(&files_page(&named(i * 100, i * 100 + 100))))
        })
        .collect();
    let p = reads::played(steps);
    let bound = Bound::new(5000).unwrap();
    assert_eq!(
        p.code_host(&ours()).changed_files(no(7), bound).map(|_| ()),
        Err(Outcome::Unread(Unread::Cut))
    );
    p.all_asked();
}

#[test]
fn a_bad_list_of_files_is_unread() {
    for (answer, want) in [
        (files_page(&["src/a.rs", "src/a.rs"]), Unread::Inconsistent),
        (files_page(&["/etc/passwd"]), Unread::Malformed),
        (r#"[{"filename":"src/a.rs"}]"#.to_owned(), Unread::Malformed),
        (r#"{"message":"x"}"#.to_owned(), Unread::Malformed),
    ] {
        let p = reads::played(vec![files_q(100, 1).step(reads::ok(&answer))]);
        assert_eq!(
            p.code_host(&ours())
                .changed_files(no(7), ALL_MAX)
                .map(|_| ()),
            Err(Outcome::Unread(want)),
            "{answer}"
        );
        p.all_asked();
    }
}

#[test]
fn changed_files_answers_each_failure_as_its_outcome() {
    every_failure(&Read {
        name: "changed_files",
        steps: vec![(files_q(100, 1), reads::ok(&files_page(&["src/a.rs"])))],
        run: |p| {
            p.code_host(&ours())
                .changed_files(ChangeNo::new(7).unwrap(), ALL_MAX)
                .map(|_| ())
        },
        unlike: Vec::new(),
    });
}
