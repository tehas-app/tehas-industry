//! Slice 4b's reads over hand-made replays of GitHub's GraphQL answers:
//! `change`, one pull request whole in one question, its lists read on
//! past a page, cut past the bound and never short; a filter of bodies;
//! what a text says it closes; and the laws of the code host that read a
//! change or bodies.

use std::sync::Arc;

use serde_json::json;
use tehas_ports::{
    ALL_MAX, AccountKind, Actor, BlueprintNo, Bound, Change, ChangeFilter, ChangeNo, ChangeStates,
    CommitId, ItemName, Marker, Outcome, Pool, ProjectName, Ref, Refusal, Relation, Unread,
    Verdict, Whole, laws,
};

use super::super::bridge::blocking;
use super::super::code_host::{
    List, change_query, change_vars, changes_ask, notes_query, notes_vars, numbers_query,
    numbers_vars, page_query, page_vars, says_closes, verdict,
};
use super::super::issue_reads::body;
use super::super::marker_text::typed;
use super::C;
use super::code_host_reads::{every, pr, who};
use super::reads::{Played, Q, answer, code_host_of, ok, ours, played, played_with_bot};

const BASE: &str = "3333333333333333333333333333333333333333";
const HEAD: &str = "2222222222222222222222222222222222222222";

/// The user id of the App's bot account the site is given.
const BOT: u64 = 909;

fn no(n: u64) -> ChangeNo {
    ChangeNo::new(n).expect("a change")
}

fn bound(n: u32) -> Bound {
    Bound::new(n).expect("a bound")
}

fn here(n: u64) -> Ref<BlueprintNo> {
    Ref::Here(BlueprintNo::new(n).expect("a blueprint"))
}

fn change_q(n: u64, b: Bound) -> Q {
    Q::ask(&change_query(), &change_vars("acme", "web", no(n), b))
}

fn page_q(list: List, after: &str) -> Q {
    Q::ask(&page_query(list), &page_vars("acme", "web", no(1), after))
}

fn notes_q(review: &str, after: &str) -> Q {
    Q::ask(&notes_query(), &notes_vars(review, after))
}

/// A text as JSON writes it, quoted and escaped.
fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("a text")
}

/// The JSON object `node` with `fields` (`"name":value`, comma between)
/// added at its end.
fn with(node: &str, fields: &str) -> String {
    let open = node.strip_suffix('}').expect("a JSON object");
    format!("{open},{fields}}}")
}

/// A list of `total` with `nodes` on this page, `next` its cursor.
fn list(total: usize, nodes: &[String], next: Option<&str>) -> String {
    let info = match next {
        Some(c) => format!(r#"{{"hasNextPage":true,"endCursor":"{c}"}}"#),
        None => r#"{"hasNextPage":false,"endCursor":null}"#.to_owned(),
    };
    format!(
        r#"{{"totalCount":{total},"pageInfo":{info},"nodes":[{}]}}"#,
        nodes.join(",")
    )
}

/// A list with nothing in it.
fn none() -> String {
    list(0, &[], None)
}

fn file(path: &str) -> String {
    format!(r#"{{"path":{},"additions":4,"deletions":1}}"#, quoted(path))
}

/// The reviewer of every review and note.
fn reviewer() -> String {
    who("User", "Rev-Iewer", 303)
}

fn note(id: u64, path: &str, body: &str) -> String {
    format!(
        r#"{{"databaseId":{id},"path":{},"body":{},"author":{}}}"#,
        quoted(path),
        quoted(body),
        reviewer()
    )
}

fn review(id: u64, state: &str, body: &str, notes: &str) -> String {
    let submitted = if state == "PENDING" {
        "null"
    } else {
        r#""2026-11-21T10:00:00Z""#
    };
    format!(
        r#"{{"id":"PRR_{id}","databaseId":{id},"state":"{state}","body":{},"submittedAt":{submitted},"createdAt":"2026-11-21T09:00:00Z","author":{},"comments":{notes}}}"#,
        quoted(body),
        reviewer()
    )
}

/// A comment by `author`, GraphQL's account or `null`.
fn comment(id: u64, body: &str, author: &str) -> String {
    format!(
        r#"{{"databaseId":{id},"url":"https://github.com/acme/web/pull/1#issuecomment-{id}","body":{},"createdAt":"2026-11-21T11:00:00Z","lastEditedAt":null,"author":{author},"editor":null}}"#,
        quoted(body)
    )
}

/// The text of pull request 1 without our marker: two closing words, one
/// of another project.
const TEXT: &str = "Adds the export button.\n\nFixes #7, resolves acme/tools#4.";

/// The body of pull request 1: `TEXT` and a marker of ours, as the writer
/// of markers writes it.
fn body_text() -> String {
    format!("{TEXT}\n\n{}", hold_cleared())
}

/// A marker of ours, written by the adapter's writer.
fn hold_cleared() -> String {
    typed(&Marker::HoldCleared).expect("a marker with a row")
}

/// Pull request 1 as `change` asks it, by the factory's bot, with `files`,
/// `reviews` and `comments`.
fn pull(files: &str, reviews: &str, comments: &str) -> String {
    with(
        &pr(1, "OPEN", &["bug"], &who("Bot", "acme-industry", BOT)),
        &format!(
            r#""body":{},"files":{files},"reviews":{reviews},"comments":{comments}"#,
            quoted(&body_text())
        ),
    )
}

fn data(pull: &str) -> String {
    format!(r#"{{"data":{{"repository":{{"databaseId":4242,"pullRequest":{pull}}}}}}}"#)
}

/// The fixture's pull request with one of each list, in one answer.
fn whole() -> String {
    pull(
        &list(2, &[file("src/export.rs"), file("README.md")], None),
        &list(
            4,
            &[
                review(
                    51,
                    "CHANGES_REQUESTED",
                    "Please name the button.",
                    &list(1, &[note(61, "src/export.rs", "Name it.")], None),
                ),
                review(52, "DISMISSED", "", &none()),
                review(53, "APPROVED", "", &none()),
                review(54, "PENDING", "", &none()),
            ],
            None,
        ),
        &list(
            1,
            &[comment(
                71,
                &format!("Looks fine.\n{}", hold_cleared()),
                &who("Bot", "acme-industry", BOT),
            )],
            None,
        ),
    )
}

fn read(p: &Played, n: u64, b: Bound) -> Result<Change, Outcome> {
    p.code_host(&ours()).change(no(n), b)
}

#[test]
fn a_change_is_read_whole_in_one_question() {
    let p = played_with_bot(
        vec![change_q(1, ALL_MAX).step(ok(&data(&whole())))],
        Some(BOT),
    );
    let c = read(&p, 1, ALL_MAX).expect("the change");
    p.all_asked();
    assert_eq!((p.calls(Pool::Priced), p.calls(Pool::Calls)), (1, 0));
    let d = &c.digest;
    assert_eq!(d.no, no(1));
    assert_eq!(d.base_commit, CommitId::new(BASE).unwrap());
    assert_eq!(d.head_commit, CommitId::new(HEAD).unwrap());
    assert_eq!(d.author_relation, Some(Relation::Member));
    // The factory's bot, by its id: the Ours rule.
    assert_eq!(d.author.as_ref().map(|a| a.kind), Some(AccountKind::Ours));
    // The body without our marker, and what it says it closes.
    let text = TEXT;
    assert_eq!(c.body, text);
    assert_eq!(d.body.as_deref(), Some(text));
    assert_eq!(
        d.says_closes,
        [
            here(7),
            Ref::Elsewhere {
                project: ProjectName::new("acme/tools"),
                item: ItemName::new("4"),
            }
        ]
    );
    let paths: Vec<&str> = c.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/export.rs", "README.md"]);
    assert_eq!((c.files[0].added, c.files[0].deleted), (4, 1));
    // Every review, in GitHub's order; dismissed and pending are Unknown.
    let verdicts: Vec<Verdict> = c.reviews.iter().map(|r| r.verdict).collect();
    assert_eq!(
        verdicts,
        [
            Verdict::ChangesAsked,
            Verdict::Unknown,
            Verdict::Approved,
            Verdict::Unknown
        ]
    );
    // A review's own text is a note on the whole change, then its notes on
    // files.
    let first = &c.reviews[0];
    assert_eq!(
        first.by.as_ref().map(|a| (a.login.as_str(), a.kind)),
        Some(("rev-iewer", AccountKind::Person))
    );
    let notes: Vec<(Option<&str>, &str)> = first
        .notes
        .iter()
        .map(|n| (n.path.as_ref().map(|p| p.as_str()), n.body.as_str()))
        .collect();
    assert_eq!(
        notes,
        [
            (None, "Please name the button."),
            (Some("src/export.rs"), "Name it.")
        ]
    );
    assert!(c.reviews[1].notes.is_empty());
    // A comment without our marker, its marker typed beside it.
    let comment = &c.comments[0];
    assert_eq!(comment.body, "Looks fine.");
    assert_eq!(comment.id.as_str(), "71");
    assert!(
        matches!(comment.markers.as_slice(), [Marker::HoldCleared]),
        "{:?}",
        comment.markers
    );
    assert_eq!(
        comment.author.as_ref().map(|a| a.kind),
        Some(AccountKind::Ours)
    );
}

#[test]
fn with_no_bot_id_known_nothing_is_ours() {
    let p = played(vec![change_q(1, ALL_MAX).step(ok(&data(&whole())))]);
    let c = read(&p, 1, ALL_MAX).expect("the change");
    assert_eq!(
        c.digest.author.as_ref().map(|a| a.kind),
        Some(AccountKind::Bot)
    );
    assert_eq!(
        c.comments[0].author.as_ref().map(|a| a.kind),
        Some(AccountKind::Bot)
    );
}

#[test]
fn a_small_bound_asks_for_a_small_answer() {
    let small = pull(&list(1, &[file("a.rs")], None), &none(), &none());
    let p = played(vec![change_q(1, bound(3)).step(ok(&data(&small)))]);
    assert_eq!(read(&p, 1, bound(3)).expect("the change").files.len(), 1);
    p.all_asked();
    let first = |b: Bound| {
        serde_json::to_value(change_vars("acme", "web", no(1), b)).unwrap()["first"].clone()
    };
    assert_eq!(first(bound(3)), json!(3));
    assert_eq!(first(ALL_MAX), json!(100));
}

#[test]
fn every_list_past_the_bound_is_cut_on_the_first_answer() {
    let notes = || list(1, &[note(61, "a.rs", "x")], None);
    let cases = [
        pull(&list(3, &[file("a.rs")], Some("f1")), &none(), &none()),
        pull(
            &none(),
            &list(3, &[review(51, "COMMENTED", "", &none())], Some("r1")),
            &none(),
        ),
        pull(
            &none(),
            &none(),
            &list(3, &[comment(71, "x", "null")], Some("c1")),
        ),
        // The notes on files of every review count together.
        pull(
            &none(),
            &list(
                2,
                &[
                    review(51, "COMMENTED", "", &notes()),
                    review(52, "COMMENTED", "", &notes()),
                ],
                None,
            ),
            &none(),
        ),
    ];
    for case in cases {
        let p = played(vec![change_q(1, bound(1)).step(ok(&data(&case)))]);
        assert_eq!(read(&p, 1, bound(1)), Err(Outcome::Unread(Unread::Cut)));
        p.all_asked();
        assert_eq!(p.calls(Pool::Priced), 1);
    }
}

/// A page of one of pull request 1's lists, at update time `updated`.
fn list_page(name: &str, updated: &str, page: &str) -> String {
    format!(
        r#"{{"data":{{"repository":{{"pullRequest":{{"number":1,"updatedAt":"{updated}","{name}":{page}}}}}}}}}"#
    )
}

const UPDATED: &str = "2026-11-22T08:00:00Z";

/// A hundred files, the first page of 101.
fn hundred() -> Vec<String> {
    (0..100).map(|i| file(&format!("f{i}.rs"))).collect()
}

#[test]
fn a_list_past_a_page_is_read_on_within_the_bound() {
    let p = played(vec![
        change_q(1, ALL_MAX).step(ok(&data(&pull(
            &list(101, &hundred(), Some("F1")),
            &none(),
            &none(),
        )))),
        page_q(List::Files, "F1").step(ok(&list_page(
            "files",
            UPDATED,
            &list(101, &[file("last.rs")], None),
        ))),
    ]);
    let c = read(&p, 1, ALL_MAX).expect("the change");
    p.all_asked();
    assert_eq!(c.files.len(), 101);
    assert_eq!(c.files[100].path.as_str(), "last.rs");
    assert_eq!(p.calls(Pool::Priced), 2);
}

#[test]
fn a_list_that_moved_between_pages_is_inconsistent() {
    let start = || {
        change_q(1, ALL_MAX).step(ok(&data(&pull(
            &list(101, &hundred(), Some("F1")),
            &none(),
            &none(),
        ))))
    };
    let pages = [
        // The pull request changed between the questions.
        list_page(
            "files",
            "2026-11-23T08:00:00Z",
            &list(101, &[file("last.rs")], None),
        ),
        // Its count moved.
        list_page("files", UPDATED, &list(102, &[file("last.rs")], None)),
        // A file read twice.
        list_page("files", UPDATED, &list(101, &[file("f0.rs")], None)),
        // The pages end short of the count.
        list_page("files", UPDATED, &list(101, &[], None)),
    ];
    for page in pages {
        let p = played(vec![start(), page_q(List::Files, "F1").step(ok(&page))]);
        assert_eq!(
            read(&p, 1, ALL_MAX),
            Err(Outcome::Unread(Unread::Inconsistent))
        );
        p.all_asked();
    }
}

#[test]
fn a_reviews_notes_past_a_page_are_read_by_its_node() {
    let first: Vec<String> = (0..100).map(|i| note(i, "a.rs", "n")).collect();
    let rest = list(101, &[note(500, "b.rs", "last")], None);
    let p = played(vec![
        change_q(1, ALL_MAX).step(ok(&data(&pull(
            &none(),
            &list(
                1,
                &[review(51, "COMMENTED", "", &list(101, &first, Some("N1")))],
                None,
            ),
            &none(),
        )))),
        notes_q("PRR_51", "N1").step(ok(&format!(
            r#"{{"data":{{"node":{{"pullRequest":{{"number":1,"updatedAt":"{UPDATED}"}},"comments":{rest}}}}}}}"#
        ))),
    ]);
    let c = read(&p, 1, ALL_MAX).expect("the change");
    p.all_asked();
    let notes = &c.reviews[0].notes;
    assert_eq!(notes.len(), 101);
    assert_eq!(notes[100].body, "last");
}

#[test]
fn a_number_github_holds_no_pull_request_of_is_not_found() {
    let p = played(vec![change_q(5, ALL_MAX).step(ok(
        r#"{"data":{"repository":{"databaseId":4242,"pullRequest":null}},"errors":[{"type":"NOT_FOUND","path":["repository","pullRequest"],"message":"Could not resolve to a PullRequest with the number of 5."}]}"#,
    ))]);
    assert_eq!(read(&p, 5, ALL_MAX), Err(Outcome::NotFound));
    p.all_asked();
}

#[test]
fn an_answer_of_another_number_or_a_bad_one_fails() {
    let other = whole().replace(r#""number":1,"#, r#""number":2,"#);
    assert_ne!(other, whole());
    let p = played(vec![change_q(1, ALL_MAX).step(ok(&data(&other)))]);
    assert_eq!(
        read(&p, 1, ALL_MAX),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    let p = played(vec![change_q(1, ALL_MAX).step(answer(502, "bad gateway"))]);
    assert!(read(&p, 1, ALL_MAX).is_err());
    let p = played(vec![change_q(1, ALL_MAX).step(ok(
        r#"{"data":{"repository":{"databaseId":4242,"pullRequest":null}}}"#,
    ))]);
    assert_eq!(
        read(&p, 1, ALL_MAX),
        Err(Outcome::Unread(Unread::Malformed))
    );
}

#[test]
fn a_change_is_not_asked_anonymously() {
    let p = played(Vec::new());
    let got = p.code_host(&Actor::Anonymous).change(no(1), ALL_MAX);
    assert_eq!(got, Err(Outcome::Refused(Refusal::Unsupported)));
    p.all_asked();
}

#[test]
fn a_reviews_verdict_never_reads_approval_from_another_word() {
    assert_eq!(verdict("APPROVED"), Verdict::Approved);
    assert_eq!(verdict("CHANGES_REQUESTED"), Verdict::ChangesAsked);
    assert_eq!(verdict("COMMENTED"), Verdict::Commented);
    for other in ["DISMISSED", "PENDING", "APPROVED_LATER", ""] {
        assert_eq!(verdict(other), Verdict::Unknown, "{other}");
    }
}

// ----- a filter of bodies -----

fn bodies() -> ChangeFilter {
    ChangeFilter {
        bodies: true,
        ..every()
    }
}

fn changes_q(filter: &ChangeFilter) -> Q {
    let (query, ask) = changes_ask("acme", "web", filter).expect("a question");
    Q::ask(&query, &ask)
}

/// One page of the list question holding pull request 1 with `body`.
fn listed(body: Option<&str>) -> String {
    let mut node = pr(1, "OPEN", &[], "null");
    if let Some(b) = body {
        node = with(&node, &format!(r#""body":{}"#, quoted(b)));
    }
    format!(
        r#"{{"data":{{"repository":{{"databaseId":4242,"pullRequests":{}}}}}}}"#,
        list(1, &[node], None)
    )
}

#[test]
fn a_filter_of_bodies_gives_each_body_and_what_it_closes() {
    let (query, _) = changes_ask("acme", "web", &bodies()).expect("a question");
    let (plain, _) = changes_ask("acme", "web", &every()).expect("a question");
    assert!(query.contains(" body ") && !plain.contains(" body "));
    let p = played(vec![
        changes_q(&bodies()).step(ok(&listed(Some(&body_text())))),
    ]);
    let list = p
        .code_host(&ours())
        .changes(&bodies(), ALL_MAX)
        .expect("the changes")
        .into_items();
    p.all_asked();
    assert_eq!(
        list[0].body.as_deref(),
        Some("Adds the export button.\n\nFixes #7, resolves acme/tools#4.")
    );
    assert_eq!(list[0].says_closes.len(), 2);
    // Without bodies, neither.
    let p = played(vec![changes_q(&every()).step(ok(&listed(None)))]);
    let list = p
        .code_host(&ours())
        .changes(&every(), ALL_MAX)
        .expect("the changes")
        .into_items();
    assert!(list[0].body.is_none() && list[0].says_closes.is_empty());
}

// ----- a filter of numbers -----

fn numbers_q(nos: &[u64], bodies: bool) -> Q {
    let nos: Vec<ChangeNo> = nos.iter().map(|n| no(*n)).collect();
    Q::Ask(body(
        &numbers_query(nos.len(), bodies),
        &numbers_vars("acme", "web", &nos),
    ))
}

fn by_numbers(nos: &[u64], bodies: bool) -> ChangeFilter {
    ChangeFilter {
        numbers: nos.iter().map(|n| no(*n)).collect(),
        bodies,
        ..every()
    }
}

/// The answer to a question of numbers: each alias's node or `null`, and
/// GitHub's errors.
fn numbered(nodes: &[(&str, String)], errors: &[String]) -> String {
    let aliased: Vec<String> = nodes.iter().map(|(a, n)| format!(r#""{a}":{n}"#)).collect();
    format!(
        r#"{{"data":{{"repository":{{"databaseId":4242,{}}}}},"errors":[{}]}}"#,
        aliased.join(","),
        errors.join(",")
    )
}

fn not_found(alias: &str) -> String {
    format!(
        r#"{{"type":"NOT_FOUND","path":["repository","{alias}"],"message":"Could not resolve to a PullRequest."}}"#
    )
}

fn null() -> String {
    "null".to_owned()
}

#[test]
fn a_filter_of_numbers_asks_for_those_alone_in_one_question() {
    let three = with(&pr(3, "CLOSED", &[], "null"), r#""body":"Fixes #9""#);
    let p = played(vec![numbers_q(&[3, 5], true).step(ok(&numbered(
        &[("k0", three), ("k1", null())],
        &[not_found("k1")],
    )))]);
    let list = p
        .code_host(&ours())
        .changes(&by_numbers(&[5, 3, 3], true), ALL_MAX)
        .expect("the changes")
        .into_items();
    p.all_asked();
    assert_eq!(p.calls(Pool::Priced), 1);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].no, no(3));
    assert_eq!(list[0].says_closes, [here(9)]);
}

#[test]
fn a_filter_of_numbers_fails_on_any_other_error_or_answer() {
    let cases = [
        // Another error beside a NOT_FOUND: never read as not found.
        numbered(
            &[("k0", null())],
            &[r#"{"type":"FORBIDDEN","path":["repository","k0"],"message":"no"}"#.to_owned()],
        ),
        // A null no error names.
        numbered(&[("k0", null())], &[]),
        // A NOT_FOUND of no number asked.
        numbered(&[("k0", null())], &[not_found("k7")]),
        // Another pull request than the one asked.
        numbered(&[("k0", pr(4, "OPEN", &[], "null"))], &[]),
    ];
    for answer in cases {
        let p = played(vec![numbers_q(&[3], false).step(ok(&answer))]);
        let got = p
            .code_host(&ours())
            .changes(&by_numbers(&[3], false), ALL_MAX);
        assert!(got.is_err(), "{answer}: {got:?}");
        p.all_asked();
    }
}

#[test]
fn a_filter_of_numbers_past_the_bound_is_cut() {
    let p = played(vec![numbers_q(&[1, 2], false).step(ok(&numbered(
        &[
            ("k0", pr(1, "OPEN", &[], "null")),
            ("k1", pr(2, "OPEN", &[], "null")),
        ],
        &[],
    )))]);
    let got = p
        .code_host(&ours())
        .changes(&by_numbers(&[1, 2], false), bound(1));
    assert_eq!(
        got.map(|w| w.into_items().len()),
        Err(Outcome::Unread(Unread::Cut))
    );
}

#[test]
fn closing_words_name_issues_here_and_elsewhere() {
    let p = "acme/web";
    assert_eq!(says_closes("Fixes #12", p), [here(12)]);
    assert_eq!(
        says_closes("closes: #3 and CLOSED #4.", p),
        [here(3), here(4)]
    );
    assert_eq!(says_closes("(resolves acme/WEB#5)", p), [here(5)]);
    assert_eq!(
        says_closes("fixed https://github.com/acme/web/issues/6", p),
        [here(6)]
    );
    assert_eq!(says_closes("fixes:#8, fixes #8", p), [here(8)]);
    assert_eq!(
        says_closes("Resolves other/repo#9", p),
        [Ref::Elsewhere {
            project: ProjectName::new("other/repo"),
            item: ItemName::new("9"),
        }]
    );
    for none in [
        "Fixes the bug in #12",
        "see #12",
        "fixes #0",
        "fixes #012",
        "fixes #12a",
        "fixes a/b/c#1",
        "fixes https://github.com/acme/web/pull/6",
        "prefixes #3",
        "fixes",
    ] {
        assert!(says_closes(none, p).is_empty(), "{none}");
    }
}

// ----- the laws -----

fn ok_law(law: Result<laws::Law, Outcome>) {
    match law {
        Ok(Ok(())) => {}
        Ok(Err(broken)) => panic!("{}: {}", broken.law, broken.what),
        Err(o) => panic!("the pass: {o:?}"),
    }
}

#[tokio::test]
async fn a_changes_files_past_the_bound_are_unread() {
    let three = pull(
        &list(3, &[file("a.rs"), file("b.rs"), file("c.rs")], None),
        &none(),
        &none(),
    );
    let p = played(vec![
        change_q(1, bound(3)).step(ok(&data(&three))),
        // One under: GitHub gives two of three, with a cursor.
        change_q(1, bound(2)).step(ok(&data(&pull(
            &list(3, &[file("a.rs"), file("b.rs")], Some("F1")),
            &none(),
            &none(),
        )))),
    ]);
    let site = Arc::clone(&p.site);
    let law = blocking(&p.site, C, move |_| {
        let mut ch = code_host_of(&site, &ours(), site.deadline());
        Ok(laws::lists::past_the_bound_is_unread(
            |b| ch.change(no(1), b).map(|c| Whole::new(c.files)),
            3,
        ))
    })
    .await;
    ok_law(law);
    p.all_asked();
}

#[tokio::test]
async fn updated_is_at_or_after_every_time() {
    let all = ChangeFilter {
        states: ChangeStates::All,
        bodies: true,
        ..Default::default()
    };
    let p = played(vec![changes_q(&all).step(ok(&listed(Some(&body_text()))))]);
    let site = Arc::clone(&p.site);
    let law = blocking(&p.site, C, move |_| {
        let mut ch = code_host_of(&site, &ours(), site.deadline());
        Ok(laws::code_host::updated_is_at_or_after_every_time(&mut *ch))
    })
    .await;
    ok_law(law);
    p.all_asked();
}

#[tokio::test]
async fn a_change_gives_its_base_and_what_its_text_closes() {
    let open = ChangeFilter::default();
    let with_bodies = ChangeFilter {
        bodies: true,
        ..Default::default()
    };
    let p = played(vec![
        changes_q(&open).step(ok(&listed(None))),
        changes_q(&with_bodies).step(ok(&listed(Some(&body_text())))),
        change_q(1, ALL_MAX).step(ok(&data(&whole()))),
    ]);
    let site = Arc::clone(&p.site);
    let law = blocking(&p.site, C, move |_| {
        let mut ch = code_host_of(&site, &ours(), site.deadline());
        Ok(
            laws::code_host::a_change_gives_its_base_and_what_its_text_closes(
                &mut *ch,
                no(1),
                &CommitId::new(BASE).unwrap(),
                &[
                    here(7),
                    Ref::Elsewhere {
                        project: ProjectName::new("acme/tools"),
                        item: ItemName::new("4"),
                    },
                ],
            ),
        )
    })
    .await;
    ok_law(law);
    p.all_asked();
}
