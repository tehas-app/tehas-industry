//! Slice 4's code host reads over hand-made replays: the project's facts,
//! a branch, a file, the changes a filter takes and the checks on a
//! commit, each whole, each failure as its named outcome, and what each
//! costs.

use tehas_ports::{
    ALL_MAX, AccountKind, Actor, At, Author, BlueprintNo, Bound, Branch, ChangeFilter, ChangeNo,
    ChangeState, ChangeStates, CheckStatus, Cite, CommitId, Conclusion, ItemName, Login, Mark,
    MarkName, Mergeable, NotMergeable, Outcome, Overall, Pool, ProjectName, Ref, Refusal, RepoPath,
    Rev, TagName, TicketKey, Unread,
};

use super::super::code_host::{
    PAGES_MAX, branch_question, changes_ask, conclusion, mergeable, runs_path, status_state,
    statuses_path,
};
use super::REPO_PATH;
use super::reads::{
    Played, Q, Read, answer, code_host_of, every_failure, ok, ours, played, sample,
};

const HEAD: &str = "2222222222222222222222222222222222222222";
const BASE: &str = "3333333333333333333333333333333333333333";

fn commit(c: &str) -> CommitId {
    CommitId::new(c).expect("a commit")
}

fn mark(name: &str) -> Mark {
    Mark::Project(MarkName::new(name).expect("a mark name"))
}

fn facts_q() -> Q {
    Q::Get(REPO_PATH.to_owned())
}

fn branch_q(name: &str) -> Q {
    let (query, ask) = branch_question("acme", "web", &Branch::new(name).expect("a branch"));
    Q::ask(query, &ask)
}

pub(super) fn changes_q(filter: &ChangeFilter, after: Option<&str>) -> Q {
    let (query, mut ask) = changes_ask("acme", "web", filter).expect("a question");
    if let Some(c) = after {
        ask.after(c);
    }
    Q::ask(&query, &ask)
}

fn runs_q(name: Option<&str>, page: u32) -> Q {
    Q::Get(runs_path("acme", "web", &commit(HEAD), name, page))
}

pub(super) fn every() -> ChangeFilter {
    ChangeFilter {
        states: ChangeStates::All,
        ..Default::default()
    }
}

// ----- the pull requests' answers, in GitHub's GraphQL shape -----

/// An account as GraphQL names it: an App's login without `[bot]`.
pub(super) fn who(kind: &str, login: &str, id: u64) -> String {
    format!(r#"{{"__typename":"{kind}","login":"{login}","databaseId":{id}}}"#)
}

/// A pull request numbered `no` in `state`, with `labels` and an author.
pub(super) fn pr(no: u64, state: &str, labels: &[&str], author: &str) -> String {
    let merged = state == "MERGED";
    let closed = state != "OPEN";
    let labels: Vec<String> = labels
        .iter()
        .map(|l| format!(r#"{{"name":"{l}"}}"#))
        .collect();
    let (merged_at, merged_by, merge_commit) = if merged {
        (
            r#""2026-11-21T12:00:00Z""#,
            who("User", "Octo-Person", 101),
            r#"{"oid":"4444444444444444444444444444444444444444"}"#.to_owned(),
        )
    } else {
        ("null", "null".to_owned(), "null".to_owned())
    };
    let closed_at = if closed {
        r#""2026-11-21T12:00:00Z""#
    } else {
        "null"
    };
    let closing = if no == 1 {
        r#"{"totalCount":1,"nodes":[{"number":7,"repository":{"databaseId":4242,"nameWithOwner":"acme/web"}}]}"#
    } else if no == 3 {
        r#"{"totalCount":1,"nodes":[{"number":4,"repository":{"databaseId":999,"nameWithOwner":"acme/tools"}}]}"#
    } else {
        r#"{"totalCount":0,"nodes":[]}"#
    };
    let edited = if no == 2 {
        format!(
            r#""lastEditedAt":"2026-11-20T09:00:00Z","editor":{}"#,
            who("User", "Octo-Person", 101)
        )
    } else {
        r#""lastEditedAt":null,"editor":null"#.to_owned()
    };
    format!(
        r#"{{"number":{no},"title":"Change {no}","state":"{state}","isDraft":false,"isCrossRepository":false,"headRefName":"feature-{no}","headRefOid":"{HEAD}","baseRefName":"main","baseRefOid":"{BASE}","createdAt":"2026-11-19T08:00:00Z","updatedAt":"2026-11-22T08:00:00Z","mergedAt":{merged_at},"closedAt":{closed_at},{edited},"additions":10,"deletions":2,"changedFiles":3,"mergeable":"MERGEABLE","mergeStateStatus":"CLEAN","url":"https://github.com/acme/web/pull/{no}","authorAssociation":"MEMBER","author":{author},"mergedBy":{merged_by},"mergeCommit":{merge_commit},"labels":{{"totalCount":{n},"nodes":[{labels}]}},"closingIssuesReferences":{closing}}}"#,
        n = labels.len(),
        labels = labels.join(","),
    )
}

/// One page of the question's answer.
pub(super) fn page(
    total: u64,
    next: Option<&str>,
    nodes: &[String],
    viewer: Option<u64>,
) -> String {
    let info = match next {
        Some(c) => format!(r#"{{"hasNextPage":true,"endCursor":"{c}"}}"#),
        None => r#"{"hasNextPage":false,"endCursor":null}"#.to_owned(),
    };
    let viewer = viewer
        .map(|id| format!(r#""viewer":{{"databaseId":{id}}},"#))
        .unwrap_or_default();
    format!(
        r#"{{"data":{{{viewer}"repository":{{"databaseId":4242,"pullRequests":{{"totalCount":{total},"pageInfo":{info},"nodes":[{}]}}}}}}}}"#,
        nodes.join(",")
    )
}

/// The fixture's three pull requests: 1 open carrying `bug` and `area:
/// docs` by a person, 2 merged carrying `bug` by an App, 3 closed by an
/// account since deleted.
fn three() -> Vec<String> {
    vec![
        pr(
            1,
            "OPEN",
            &["bug", "area: docs"],
            &who("User", "Octo-Person", 101),
        ),
        pr(2, "MERGED", &["bug"], &who("Bot", "helper", 202)),
        pr(3, "CLOSED", &[], "null"),
    ]
}

fn nos(list: &[tehas_ports::ChangeDigest]) -> Vec<u64> {
    list.iter().map(|d| d.no.get()).collect()
}

fn changes(p: &Played, filter: &ChangeFilter, bound: Bound) -> Result<Vec<u64>, Outcome> {
    p.code_host(&ours())
        .changes(filter, bound)
        .map(|w| nos(w.items()))
}

// ----- facts -----

#[test]
fn facts_give_the_configured_name_when_github_differs_in_case_alone() {
    let p = played(vec![facts_q().step(ok(sample!("repo.json")))]);
    let f = p.code_host(&ours()).facts().expect("the facts");
    assert_eq!(f.name, ProjectName::new("acme/web"));
    assert!(!f.public && f.tracker_on && !f.archived);
    assert_eq!(f.default_branch, Branch::new("main").unwrap());
    p.all_asked();
    assert_eq!((p.calls(Pool::Calls), p.calls(Pool::Priced)), (1, 0));
}

#[test]
fn facts_of_a_moved_project_give_githubs_name() {
    let p = played(vec![facts_q().step(ok(sample!("repo_moved.json")))]);
    let f = p.code_host(&Actor::Anonymous).facts().expect("the facts");
    assert_eq!(f.name, ProjectName::new("acme/web-app"));
    assert!(f.public && !f.tracker_on && f.archived);
    assert_eq!(f.default_branch, Branch::new("trunk").unwrap());
    p.all_asked();
}

/// A `private` that is not a bool is no answer, never a public project:
/// read as public, a private project's words would go where anyone reads.
#[test]
fn facts_whose_private_is_not_a_bool_are_malformed() {
    let repo: serde_json::Value = serde_json::from_str(sample!("repo.json")).unwrap();
    let mut text = repo.clone();
    text["private"] = serde_json::json!("true");
    let mut null = repo.clone();
    null["private"] = serde_json::Value::Null;
    let mut missing = repo;
    missing.as_object_mut().unwrap().remove("private");
    for (case, body) in [("text", text), ("null", null), ("missing", missing)] {
        let p = played(vec![facts_q().step(ok(&body.to_string()))]);
        assert_eq!(
            p.code_host(&ours()).facts().map(|_| ()),
            Err(Outcome::Unread(Unread::Malformed)),
            "{case}"
        );
        p.all_asked();
    }
}

fn moved(location: &str) -> super::super::replay::Heard {
    super::super::replay::Heard::Answer {
        status: 301,
        headers: vec![("location".to_owned(), location.to_owned())],
        body: r#"{"message":"Moved Permanently","url":"see location"}"#.to_owned(),
    }
}

#[test]
fn facts_of_a_renamed_project_follow_githubs_id_once() {
    let by_id = format!("{}/repositories/4242", crate::API);
    let p = played(vec![
        facts_q().step(moved(&by_id)),
        Q::Get("/repositories/4242".to_owned()).step(ok(sample!("repo_moved.json"))),
    ]);
    let f = p.code_host(&ours()).facts().expect("the facts");
    assert_eq!(f.name, ProjectName::new("acme/web-app"));
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 2);
}

#[test]
fn a_move_to_anywhere_but_githubs_id_is_not_followed() {
    for location in [
        "https://elsewhere.example.test/repositories/4242".to_owned(),
        format!("{}{REPO_PATH}-app", crate::API),
        format!("{}/repositories/4242?x=1", crate::API),
        format!("{}/repositories/", crate::API),
    ] {
        let p = played(vec![facts_q().step(moved(&location))]);
        assert_eq!(
            p.code_host(&ours()).facts().map(|_| ()),
            Err(Outcome::Unread(Unread::Malformed)),
            "{location}"
        );
        p.all_asked();
    }
}

// ----- branch -----

#[test]
fn a_branch_is_its_commit_or_none() {
    let p = played(vec![
        branch_q("main").step(ok(sample!("branch.json"))),
        branch_q("gone").step(ok(sample!("branch_none.json"))),
    ]);
    let mut h = p.code_host(&ours());
    assert_eq!(
        h.branch(&Branch::new("main").unwrap()),
        Ok(Some(commit(HEAD)))
    );
    assert_eq!(h.branch(&Branch::new("gone").unwrap()), Ok(None));
    p.all_asked();
    assert_eq!((p.calls(Pool::Calls), p.calls(Pool::Priced)), (0, 2));
}

#[test]
fn a_graphql_read_is_not_asked_anonymously() {
    let p = played(Vec::new());
    let mut h = p.code_host(&Actor::Anonymous);
    let refused = Err(Outcome::Refused(Refusal::Unsupported));
    assert_eq!(h.branch(&Branch::new("main").unwrap()), refused);
    assert_eq!(
        h.changes(&every(), ALL_MAX).map(|_| ()),
        Err(Outcome::Refused(Refusal::Unsupported))
    );
    let mut numbers = every();
    numbers.numbers = vec![ChangeNo::new(1).unwrap()];
    assert_eq!(
        h.changes(&numbers, ALL_MAX).map(|_| ()),
        Err(Outcome::Refused(Refusal::Unsupported))
    );
    p.all_asked();
}

// ----- file -----

fn contents_q(path: &str, rev: &str) -> Q {
    Q::Get(format!("{REPO_PATH}/contents/{path}?ref={rev}"))
}

fn blob_q() -> Q {
    Q::Get(format!(
        "{REPO_PATH}/git/blobs/3b18e512dba79e4c8300dd08aeb37f8e728b8dad"
    ))
}

fn readme() -> RepoPath {
    RepoPath::new("docs/README.md").unwrap()
}

fn main_rev() -> Rev {
    Rev::Branch(Branch::new("main").unwrap())
}

#[test]
fn a_file_is_its_bytes_in_one_request() {
    let p = played(vec![
        contents_q("docs/README.md", "refs%2Fheads%2Fmain").step(ok(sample!("contents_file.json"))),
    ]);
    let bytes = p.code_host(&ours()).file(&readme(), &main_rev(), 100);
    assert_eq!(bytes.as_deref(), Ok(&b"hello, world\n"[..]));
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 1);
}

#[test]
fn a_file_past_what_github_gives_inline_is_read_by_its_blob() {
    let p = played(vec![
        contents_q("docs/README.md", HEAD).step(ok(sample!("contents_large.json"))),
        blob_q().step(ok(sample!("blob.json"))),
    ]);
    let bytes = p
        .code_host(&ours())
        .file(&readme(), &Rev::Commit(commit(HEAD)), 100);
    assert_eq!(bytes.as_deref(), Ok(&b"hello, world\n"[..]));
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 2);
}

#[test]
fn a_file_past_its_limit_a_folder_and_a_tag_are_told_apart() {
    let p = played(vec![
        contents_q("docs/README.md", "refs%2Ftags%2Fv1.0").step(ok(sample!("contents_large.json"))),
    ]);
    let tag = Rev::Tag(TagName::new("v1.0").unwrap());
    assert_eq!(
        p.code_host(&ours()).file(&readme(), &tag, 12),
        Err(Outcome::Unread(Unread::TooLarge))
    );
    p.all_asked();
    let folder = played(vec![
        contents_q("docs", "refs%2Fheads%2Fmain").step(ok(sample!("contents_dir.json"))),
    ]);
    assert_eq!(
        folder
            .code_host(&ours())
            .file(&RepoPath::new("docs").unwrap(), &main_rev(), 100),
        Err(Outcome::NotFound)
    );
    let spaced = played(vec![
        contents_q("my%20docs/a%23b.md", "refs%2Fheads%2Fmain")
            .step(ok(sample!("contents_file.json"))),
    ]);
    assert!(
        spaced
            .code_host(&ours())
            .file(&RepoPath::new("my docs/a#b.md").unwrap(), &main_rev(), 100)
            .is_ok()
    );
    spaced.all_asked();
}

#[test]
fn a_blob_of_another_sha_or_size_is_not_the_file() {
    let other = sample!("blob.json").replace("3b18e512", "9b18e512");
    let p = played(vec![
        contents_q("docs/README.md", HEAD).step(ok(sample!("contents_large.json"))),
        blob_q().step(ok(&other)),
    ]);
    assert_eq!(
        p.code_host(&ours())
            .file(&readme(), &Rev::Commit(commit(HEAD)), 100),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
    let short = sample!("contents_file.json").replace("\"size\": 13", "\"size\": 14");
    let p = played(vec![contents_q("docs/README.md", HEAD).step(ok(&short))]);
    assert_eq!(
        p.code_host(&ours())
            .file(&readme(), &Rev::Commit(commit(HEAD)), 100),
        Err(Outcome::Unread(Unread::Malformed))
    );
}

// ----- changes -----

#[test]
fn the_changes_of_one_page_are_read_whole_in_one_request() {
    let p = played(vec![changes_q(&every(), None).step(ok(&page(
        3,
        None,
        &three(),
        None,
    )))]);
    let list = p
        .code_host(&ours())
        .changes(&every(), ALL_MAX)
        .expect("the changes")
        .into_items();
    p.all_asked();
    assert_eq!((p.calls(Pool::Calls), p.calls(Pool::Priced)), (0, 1));
    assert_eq!(nos(&list), [1, 2, 3]);
    let (one, two, three) = (&list[0], &list[1], &list[2]);
    assert_eq!(one.state, ChangeState::Open);
    assert_eq!(one.merge_state, Mergeable::Yes);
    assert_eq!(one.author_relation, Some(tehas_ports::Relation::Member));
    assert_eq!(one.marks, [mark("bug"), mark("area: docs")]);
    assert_eq!(one.closes, [Ref::Here(BlueprintNo::new(7).unwrap())]);
    assert_eq!(one.head_commit, commit(HEAD));
    assert_eq!(one.base_commit, commit(BASE));
    assert!(one.says_closes.is_empty() && one.body.is_none());
    let author = one.author.as_ref().expect("an author");
    assert_eq!(
        (author.login.as_str(), author.kind),
        ("octo-person", AccountKind::Person)
    );
    let size = one.size.expect("a size");
    assert_eq!((size.files, size.added, size.deleted), (3, 10, 2));
    assert_eq!(one.editor, None);
    let ChangeState::Merged { by, commit: c, .. } = &two.state else {
        panic!("2 is merged: {:?}", two.state);
    };
    assert_eq!(
        c.as_ref(),
        Some(&commit("4444444444444444444444444444444444444444"))
    );
    assert_eq!(by.as_ref().map(|a| a.login.as_str()), Some("octo-person"));
    // GraphQL names the App `helper`; REST `helper[bot]`: one login.
    let app = two.author.as_ref().expect("the App");
    assert_eq!(app.login, super::super::identity::login("helper[bot]").0);
    assert_eq!(app.kind, AccountKind::Bot);
    assert!(two.edited.is_some() && two.editor.is_some());
    assert!(matches!(three.state, ChangeState::Closed { .. }));
    assert_eq!(three.author, None);
    assert_eq!(
        three.closes,
        [Ref::Elsewhere {
            project: ProjectName::new("acme/tools"),
            item: ItemName::new("4"),
        }]
    );
}

/// A change holding a label that equals a row of tehas's table ignoring
/// ASCII case holds that row's mark, as the site holds one label per name
/// whatever the case: `Epic` is read as tehas's epic mark, while `epic `
/// and `epics`, which no row names, stay the project's own marks by their
/// names.
#[test]
fn a_change_holding_a_table_label_in_another_case_reads_its_mark() {
    let p = played(vec![changes_q(&every(), None).step(ok(&page(
        1,
        None,
        &[pr(
            1,
            "OPEN",
            &["Epic", "epic ", "epics"],
            &who("User", "Octo-Person", 101),
        )],
        None,
    )))]);
    let list = p
        .code_host(&ours())
        .changes(&every(), ALL_MAX)
        .expect("the change")
        .into_items();
    p.all_asked();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].marks, [Mark::Epic, mark("epic "), mark("epics"),]);
}

#[test]
fn a_merged_change_with_a_null_merge_commit_reads_with_no_commit() {
    let merged = pr(2, "MERGED", &[], "null");
    let oid = r#""mergeCommit":{"oid":"4444444444444444444444444444444444444444"}"#;
    let read = |node: String| {
        let p = played(vec![changes_q(&every(), None).step(ok(&page(
            1,
            None,
            &[node],
            None,
        )))]);
        p.code_host(&ours())
            .changes(&every(), ALL_MAX)
            .map(|w| w.into_items())
    };
    let list = read(merged.replace(oid, r#""mergeCommit":null"#)).expect("the change");
    assert!(
        matches!(list[0].state, ChangeState::Merged { commit: None, .. }),
        "{:?}",
        list[0].state
    );
    // A missing field, or a null merge time, still does not read.
    for node in [
        merged.replace(&format!("{oid},"), ""),
        merged.replace(r#""mergedAt":"2026-11-21T12:00:00Z""#, r#""mergedAt":null"#),
    ] {
        assert_eq!(
            read(node).map(|_| ()),
            Err(Outcome::Unread(Unread::Malformed))
        );
    }
}

#[test]
fn one_rule_reads_whether_a_change_can_merge() {
    const STATES: [&str; 8] = [
        "BEHIND",
        "BLOCKED",
        "CLEAN",
        "DIRTY",
        "DRAFT",
        "HAS_HOOKS",
        "UNKNOWN",
        "UNSTABLE",
    ];
    // A conflict wins, whatever the other word says.
    for status in STATES {
        assert_eq!(
            mergeable("CONFLICTING", status),
            Mergeable::No(NotMergeable::Conflict)
        );
    }
    for word in ["MERGEABLE", "UNKNOWN", "NEW"] {
        assert_eq!(
            mergeable(word, "DIRTY"),
            Mergeable::No(NotMergeable::Conflict)
        );
    }
    // Not worked out yet: Unknown, never another reason.
    for status in STATES.into_iter().filter(|s| *s != "DIRTY") {
        assert_eq!(mergeable("UNKNOWN", status), Mergeable::Unknown, "{status}");
    }
    assert_eq!(mergeable("MERGEABLE", "UNKNOWN"), Mergeable::Unknown);
    for status in ["CLEAN", "HAS_HOOKS", "UNSTABLE"] {
        assert_eq!(mergeable("MERGEABLE", status), Mergeable::Yes);
    }
    assert_eq!(
        mergeable("MERGEABLE", "BEHIND"),
        Mergeable::No(NotMergeable::Behind)
    );
    assert_eq!(
        mergeable("MERGEABLE", "BLOCKED"),
        Mergeable::No(NotMergeable::Blocked)
    );
    assert_eq!(
        mergeable("MERGEABLE", "DRAFT"),
        Mergeable::No(NotMergeable::Draft)
    );
    assert_eq!(
        mergeable("MERGEABLE", "NEW"),
        Mergeable::No(NotMergeable::Unknown)
    );
}

#[test]
fn carrying_asks_the_labels_and_takes_changes_with_every_mark() {
    let carrying = ChangeFilter {
        carrying: vec![mark("bug"), mark("area: docs")],
        ..every()
    };
    // GitHub's label filter takes any of the labels: 1 and 2.
    let nodes = three()[..2].to_vec();
    let p = played(vec![
        changes_q(&carrying, None).step(ok(&page(2, None, &nodes, None))),
    ]);
    assert_eq!(changes(&p, &carrying, ALL_MAX), Ok(vec![1]));
    p.all_asked();
}

#[test]
fn a_mark_no_label_can_be_asks_nothing() {
    let p = played(Vec::new());
    let unknown = ChangeFilter {
        carrying: vec![Mark::Unknown],
        ..every()
    };
    assert_eq!(
        changes(&p, &unknown, ALL_MAX),
        Err(Outcome::Refused(Refusal::Invalid))
    );
    p.all_asked();
    assert_eq!(p.calls(Pool::Priced), 0);
}

#[test]
fn the_filter_narrows_what_it_answers() {
    let all = |f: &ChangeFilter| vec![changes_q(f, None).step(ok(&page(3, None, &three(), None)))];
    let cases: Vec<(ChangeFilter, Vec<u64>)> = vec![
        (
            ChangeFilter {
                author: Some(Author::Account(tehas_ports::AccountId::new("101"))),
                ..every()
            },
            vec![1],
        ),
        (
            ChangeFilter {
                merged_since: Some(At::new(1_700_000_000)),
                ..every()
            },
            vec![2],
        ),
        (
            ChangeFilter {
                closing: vec![BlueprintNo::new(7).unwrap()],
                ..every()
            },
            vec![1],
        ),
        (
            ChangeFilter {
                updated_since: Some(At::new(4_000_000_000)),
                ..every()
            },
            vec![],
        ),
    ];
    for (filter, want) in cases {
        let p = played(all(&filter));
        assert_eq!(changes(&p, &filter, ALL_MAX), Ok(want), "{filter:?}");
        p.all_asked();
    }
    let me = ChangeFilter {
        author: Some(Author::Me),
        ..every()
    };
    let p = played(vec![changes_q(&me, None).step(ok(&page(
        3,
        None,
        &three(),
        Some(202),
    )))]);
    assert_eq!(changes(&p, &me, ALL_MAX), Ok(vec![2]));
    p.all_asked();
}

#[test]
fn changes_past_the_bound_or_with_a_part_past_a_page_are_cut() {
    let p = played(vec![changes_q(&every(), None).step(ok(&page(
        3,
        None,
        &three(),
        None,
    )))]);
    assert_eq!(
        changes(&p, &every(), Bound::new(2).unwrap()),
        Err(Outcome::Unread(Unread::Cut))
    );
    let many = pr(1, "OPEN", &["bug"], "null").replace(
        r#""labels":{"totalCount":1"#,
        r#""labels":{"totalCount":101"#,
    );
    let p = played(vec![changes_q(&every(), None).step(ok(&page(
        1,
        None,
        &[many],
        None,
    )))]);
    assert_eq!(
        changes(&p, &every(), ALL_MAX),
        Err(Outcome::Unread(Unread::Cut))
    );
}

#[test]
fn changes_over_two_pages_are_one_list() {
    let t = three();
    let p = played(vec![
        changes_q(&every(), None).step(ok(&page(3, Some("c1"), &t[..2], None))),
        changes_q(&every(), Some("c1")).step(ok(&page(3, None, &t[2..], None))),
    ]);
    assert_eq!(changes(&p, &every(), ALL_MAX), Ok(vec![1, 2, 3]));
    p.all_asked();
    assert_eq!(p.calls(Pool::Priced), 2);
}

#[test]
fn changes_that_moved_between_pages_are_inconsistent() {
    let t = three();
    let first = || changes_q(&every(), None).step(ok(&page(3, Some("c1"), &t[..2], None)));
    let second = |body: String| changes_q(&every(), Some("c1")).step(ok(&body));
    let moved = [
        // A pull request opened between the pages: the total grew.
        page(4, None, &t[2..], None),
        // One read twice: the list shifted under the cursor.
        page(3, None, &t[1..], None),
        // The pages ended short of the total.
        page(3, None, &[], None),
    ];
    for body in moved {
        let p = played(vec![first(), second(body.clone())]);
        assert_eq!(
            changes(&p, &every(), ALL_MAX),
            Err(Outcome::Unread(Unread::Inconsistent)),
            "{body}"
        );
        p.all_asked();
    }
}

#[test]
fn changes_past_the_pages_one_read_takes_are_cut() {
    let mut steps = Vec::new();
    let mut after: Option<String> = None;
    for n in 1..=u64::from(PAGES_MAX) {
        let cursor = format!("c{n}");
        let node = pr(n, "OPEN", &[], "null");
        steps.push(changes_q(&every(), after.as_deref()).step(ok(&page(
            20,
            Some(&cursor),
            &[node],
            None,
        ))));
        after = Some(cursor);
    }
    let p = played(steps);
    assert_eq!(
        changes(&p, &every(), ALL_MAX),
        Err(Outcome::Unread(Unread::Cut))
    );
    p.all_asked();
    assert_eq!(p.calls(Pool::Priced), PAGES_MAX);
}

/// A pull request updated at `updated`, merged then when `merged`.
fn pr_at(no: u64, updated: &str, merged: bool) -> String {
    let state = if merged { "MERGED" } else { "OPEN" };
    pr(no, state, &[], "null")
        .replace(
            r#""updatedAt":"2026-11-22T08:00:00Z""#,
            &format!(r#""updatedAt":"{updated}""#),
        )
        .replace(
            r#""mergedAt":"2026-11-21T12:00:00Z""#,
            &format!(r#""mergedAt":"{updated}""#),
        )
}

/// 2026-11-23T00:00:00Z, the time "merged since yesterday" asks.
const YESTERDAY: i64 = 1_795_392_000;

#[test]
fn merged_since_reads_newest_updated_first_and_stops_at_the_since() {
    let since = ChangeFilter {
        states: ChangeStates::Merged,
        merged_since: Some(At::new(YESTERDAY)),
        ..Default::default()
    };
    // 1500 merged pull requests; three merged since, the rest long before.
    let mut nodes = vec![
        pr_at(1500, "2026-11-24T09:00:00Z", true),
        pr_at(1499, "2026-11-23T18:00:00Z", true),
        pr_at(1498, "2026-11-23T01:00:00Z", true),
    ];
    for no in (1401..1498).rev() {
        nodes.push(pr_at(no, "2026-10-01T00:00:00Z", true));
    }
    let p = played(vec![changes_q(&since, None).step(ok(&page(
        1500,
        Some("c1"),
        &nodes,
        None,
    )))]);
    // Whole, in the order of their numbers, from one page: never Cut.
    assert_eq!(changes(&p, &since, ALL_MAX), Ok(vec![1498, 1499, 1500]));
    p.all_asked();
    assert_eq!(p.calls(Pool::Priced), 1);
    let (query, _) = changes_ask("acme", "web", &since).unwrap();
    assert!(query.contains("UPDATED_AT, direction: DESC"), "{query}");
    let (query, _) = changes_ask("acme", "web", &every()).unwrap();
    assert!(query.contains("CREATED_AT, direction: ASC"), "{query}");
}

#[test]
fn the_stop_at_the_since_holds_across_a_page_boundary() {
    let since = ChangeFilter {
        states: ChangeStates::Merged,
        merged_since: Some(At::new(YESTERDAY)),
        ..Default::default()
    };
    // The first page is all since; the second starts before it.
    let first: Vec<String> = (1401..=1500)
        .rev()
        .map(|no| pr_at(no, "2026-11-23T12:00:00Z", no % 2 == 0))
        .collect();
    let second = vec![
        pr_at(1400, "2026-11-22T23:59:59Z", true),
        pr_at(1399, "2026-11-22T00:00:00Z", true),
    ];
    let p = played(vec![
        changes_q(&since, None).step(ok(&page(1500, Some("c1"), &first, None))),
        changes_q(&since, Some("c1")).step(ok(&page(1500, Some("c2"), &second, None))),
    ]);
    let got = changes(&p, &since, ALL_MAX).expect("the changes");
    assert_eq!(got.len(), 50);
    assert!(
        got.windows(2).all(|w| w[0] < w[1]),
        "in the order of numbers"
    );
    assert!(!got.contains(&1400));
    p.all_asked();
    assert_eq!(p.calls(Pool::Priced), 2);
    // A pull request read twice across the pages: the list moved.
    let p = played(vec![
        changes_q(&since, None).step(ok(&page(1500, Some("c1"), &first, None))),
        changes_q(&since, Some("c1")).step(ok(&page(1500, None, &first[99..], None))),
    ]);
    assert_eq!(
        changes(&p, &since, ALL_MAX),
        Err(Outcome::Unread(Unread::Inconsistent))
    );
}

// ----- checks -----

fn statuses_q(page: u32) -> Q {
    Q::Get(statuses_path("acme", "web", &commit(HEAD), page))
}

/// Page 1 of the commit's workflow runs, written out so the test holds
/// GitHub's path on its own.
fn workflows_q() -> Q {
    Q::Get(format!(
        "{REPO_PATH}/actions/runs?head_sha={HEAD}&exclude_pull_requests=true&per_page=100&page=1"
    ))
}

/// No workflow run places a suite.
const NO_WORKFLOW_RUN: &str = r#"{"total_count":0,"workflow_runs":[]}"#;

fn checks_of(runs: &str, statuses: &str) -> (Played, Result<tehas_ports::Checks, Outcome>) {
    let p = played(vec![
        runs_q(None, 1).step(ok(runs)),
        statuses_q(1).step(ok(statuses)),
    ]);
    let got = p.code_host(&ours()).checks(&commit(HEAD), None);
    (p, got)
}

fn named(checks: &tehas_ports::Checks) -> Vec<(&str, CheckStatus)> {
    checks
        .runs
        .iter()
        .map(|r| (r.name.as_str(), r.status))
        .collect()
}

#[test]
fn checks_ask_for_every_run_and_the_combined_status() {
    let Q::Get(path) = runs_q(None, 1) else {
        unreachable!()
    };
    assert!(path.contains("filter=all"), "{path}");
    // Two runs of build by one App: the workflow runs are read, and place
    // no suite.
    let p = played(vec![
        runs_q(None, 1).step(ok(sample!("check_runs_rerun.json"))),
        workflows_q().step(ok(NO_WORKFLOW_RUN)),
        statuses_q(1).step(ok(sample!("statuses_none.json"))),
    ]);
    let checks = p
        .code_host(&ours())
        .checks(&commit(HEAD), None)
        .expect("the checks");
    // The old failure of build beside its passing re-run by the same App
    // is not read; a neutral end passes.
    assert_eq!(
        named(&checks),
        [
            ("build", CheckStatus::Done(Conclusion::Passed)),
            ("lint", CheckStatus::Done(Conclusion::Passed)),
        ]
    );
    assert_eq!(checks.overall, Overall::Pass);
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 3);
}

#[test]
fn one_apps_failure_is_never_hidden_by_another_apps_pass() {
    let (p, got) = checks_of(sample!("check_runs.json"), sample!("statuses_none.json"));
    let checks = got.expect("the checks");
    assert_eq!(
        named(&checks),
        [
            ("build", CheckStatus::Done(Conclusion::Failed)),
            ("lint", CheckStatus::Done(Conclusion::Passed)),
            ("build", CheckStatus::Done(Conclusion::Passed)),
        ]
    );
    assert_eq!(checks.overall, Overall::Fail);
    p.all_asked();
}

#[test]
fn a_failed_commit_status_beside_a_passing_run_fails_the_checks() {
    let one_pass = r#"{"total_count":1,"check_runs":[{"id":12,"name":"build","status":"completed","conclusion":"success","app":{"id":2}}]}"#;
    let (p, got) = checks_of(one_pass, sample!("statuses_failed.json"));
    let checks = got.expect("the checks");
    assert_eq!(
        named(&checks),
        [
            ("build", CheckStatus::Done(Conclusion::Passed)),
            ("ci/external", CheckStatus::Done(Conclusion::Failed)),
            ("deploy/preview", CheckStatus::Done(Conclusion::Passed)),
        ]
    );
    assert_eq!(checks.overall, Overall::Fail);
    p.all_asked();
    // A pending status is held running, as the ports fold it, and keeps
    // the checks pending.
    let (_, got) = checks_of(one_pass, sample!("statuses_pending.json"));
    let checks = got.expect("the checks");
    assert_eq!(
        named(&checks),
        [
            ("build", CheckStatus::Done(Conclusion::Passed)),
            ("ci/external", CheckStatus::Running),
        ]
    );
    assert_eq!(checks.overall, Overall::Pending);
    // Statuses alone, and runs alone.
    let none = r#"{"total_count":0,"check_runs":[]}"#;
    let (_, got) = checks_of(none, sample!("statuses_failed.json"));
    let checks = got.expect("statuses alone");
    assert_eq!((checks.runs.len(), checks.overall), (2, Overall::Fail));
    let (_, got) = checks_of(one_pass, sample!("statuses_none.json"));
    assert_eq!(got.expect("runs alone").overall, Overall::Pass);
    let (_, got) = checks_of(none, sample!("statuses_none.json"));
    assert_eq!(got.expect("nothing").overall, Overall::None);
    for (word, want) in [
        ("success", CheckStatus::Done(Conclusion::Passed)),
        ("failure", CheckStatus::Done(Conclusion::Failed)),
        ("error", CheckStatus::Done(Conclusion::Failed)),
        ("pending", CheckStatus::Running),
        ("stale", CheckStatus::Done(Conclusion::Unknown)),
    ] {
        assert_eq!(status_state(word), want, "{word}");
    }
}

/// A status word GitHub may add later is done in a way not known, and
/// `Overall::of` never reads that as a pass: beside a passing run, alone,
/// or beside a passing status.
#[test]
fn a_status_of_an_unknown_word_never_makes_the_checks_pass() {
    let one_pass = r#"{"total_count":1,"check_runs":[{"id":12,"name":"build","status":"completed","conclusion":"success","app":{"id":2}}]}"#;
    let none = r#"{"total_count":0,"check_runs":[]}"#;
    let stale = statuses_page(1, 1..2, "stale");
    let (p, got) = checks_of(one_pass, &stale);
    let checks = got.expect("the checks");
    assert_eq!(
        named(&checks),
        [
            ("build", CheckStatus::Done(Conclusion::Passed)),
            ("ctx/1", CheckStatus::Done(Conclusion::Unknown)),
        ]
    );
    assert_eq!(checks.overall, Overall::Unknown);
    p.all_asked();
    let (_, got) = checks_of(none, &stale);
    assert_eq!(got.expect("the status alone").overall, Overall::Unknown);
    let passing = r#"{"state":"success","total_count":2,"statuses":[{"context":"a","state":"success"},{"context":"b","state":"stale"}]}"#;
    let (_, got) = checks_of(one_pass, passing);
    assert_eq!(got.expect("beside a pass").overall, Overall::Unknown);
}

#[test]
fn a_failed_statuses_request_fails_the_checks() {
    let one_pass = r#"{"total_count":1,"check_runs":[{"id":12,"name":"build","status":"completed","conclusion":"success","app":{"id":2}}]}"#;
    let p = played(vec![
        runs_q(None, 1).step(ok(one_pass)),
        statuses_q(1).step(answer(502, "")),
    ]);
    assert_eq!(
        p.code_host(&ours()).checks(&commit(HEAD), None).map(|_| ()),
        Err(Outcome::Unavailable {
            why: tehas_ports::Passing::Server,
            sent: tehas_ports::Sent::Maybe,
        })
    );
    p.all_asked();
}

fn statuses_page(total: u64, ids: std::ops::Range<u64>, state: &str) -> String {
    let statuses: Vec<String> = ids
        .map(|id| format!(r#"{{"id":{id},"context":"ctx/{id}","state":"{state}"}}"#))
        .collect();
    format!(
        r#"{{"state":"{state}","total_count":{total},"statuses":[{}]}}"#,
        statuses.join(",")
    )
}

#[test]
fn statuses_over_two_pages_hold_together_or_are_inconsistent() {
    let none = r#"{"total_count":0,"check_runs":[]}"#;
    let p = played(vec![
        runs_q(None, 1).step(ok(none)),
        statuses_q(1).step(ok(&statuses_page(101, 1..101, "success"))),
        statuses_q(2).step(ok(&statuses_page(101, 101..102, "failure"))),
    ]);
    let checks = p
        .code_host(&ours())
        .checks(&commit(HEAD), None)
        .expect("the checks");
    assert_eq!((checks.runs.len(), checks.overall), (101, Overall::Fail));
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 3);
    for second in [
        statuses_page(102, 101..102, "success"),
        statuses_page(101, 100..101, "success"),
        statuses_page(101, 0..0, "success"),
    ] {
        let p = played(vec![
            runs_q(None, 1).step(ok(none)),
            statuses_q(1).step(ok(&statuses_page(101, 1..101, "success"))),
            statuses_q(2).step(ok(&second)),
        ]);
        assert_eq!(
            p.code_host(&ours()).checks(&commit(HEAD), None).map(|_| ()),
            Err(Outcome::Unread(Unread::Inconsistent)),
            "{second}"
        );
    }
}

#[test]
fn checks_add_up_by_the_ports_rule() {
    let run = |id: u64, status: &str, conclusion: &str| {
        format!(
            r#"{{"id":{id},"name":"check-{id}","status":"{status}","conclusion":{conclusion}}}"#
        )
    };
    let cases: Vec<(Vec<String>, Overall)> = vec![
        (vec![], Overall::None),
        (vec![run(1, "completed", r#""success""#)], Overall::Pass),
        (vec![run(1, "completed", r#""neutral""#)], Overall::Pass),
        (
            vec![
                run(1, "completed", r#""success""#),
                run(2, "completed", r#""skipped""#),
            ],
            Overall::Pass,
        ),
        (
            vec![
                run(1, "completed", r#""success""#),
                run(2, "completed", r#""failure""#),
            ],
            Overall::Fail,
        ),
        (
            vec![
                run(1, "in_progress", "null"),
                run(2, "completed", r#""timed_out""#),
            ],
            Overall::Fail,
        ),
        (
            vec![
                run(1, "completed", r#""success""#),
                run(2, "in_progress", "null"),
            ],
            Overall::Pending,
        ),
        (
            vec![
                run(1, "completed", r#""success""#),
                run(2, "queued", "null"),
            ],
            Overall::Pending,
        ),
        (
            vec![
                run(1, "completed", r#""success""#),
                run(2, "completed", r#""cancelled""#),
            ],
            Overall::Unknown,
        ),
        (
            vec![run(1, "completed", r#""action_required""#)],
            Overall::Unknown,
        ),
        (vec![run(1, "completed", "null")], Overall::Unknown),
        (
            vec![run(1, "completed", r#""startup_failure""#)],
            Overall::Fail,
        ),
    ];
    for (runs, want) in cases {
        let body = format!(
            r#"{{"total_count":{},"check_runs":[{}]}}"#,
            runs.len(),
            runs.join(",")
        );
        let (_, got) = checks_of(&body, sample!("statuses_none.json"));
        let checks = got.expect("the checks");
        assert_eq!(checks.overall, want, "{body}");
        assert_eq!(checks.overall, Overall::of(&checks.runs));
    }
    for (word, want) in [
        (Some("success"), Conclusion::Passed),
        (Some("neutral"), Conclusion::Passed),
        (Some("skipped"), Conclusion::Skipped),
        (Some("failure"), Conclusion::Failed),
        (Some("timed_out"), Conclusion::Failed),
        (Some("startup_failure"), Conclusion::Failed),
        (Some("cancelled"), Conclusion::Cancelled),
        (Some("action_required"), Conclusion::Unknown),
        (Some("stale"), Conclusion::Unknown),
        (None, Conclusion::Unknown),
    ] {
        assert_eq!(conclusion(word), want, "{word:?}");
    }
}

#[test]
fn checks_of_a_name_and_of_a_commit_the_project_does_not_hold() {
    // Two runs of build by one App: the workflow runs are read, and place
    // no suite.
    let p = played(vec![
        runs_q(Some("build"), 1).step(ok(sample!("check_runs_build.json"))),
        workflows_q().step(ok(NO_WORKFLOW_RUN)),
        statuses_q(1).step(ok(sample!("statuses_failed.json"))),
    ]);
    let checks = p
        .code_host(&ours())
        .checks(&commit(HEAD), Some("build"))
        .expect("the checks of build");
    // The statuses of other contexts are not the check named.
    assert_eq!(
        named(&checks),
        [("build", CheckStatus::Done(Conclusion::Passed))]
    );
    p.all_asked();
    let p = played(vec![
        runs_q(Some("ci/external"), 1).step(ok(r#"{"total_count":0,"check_runs":[]}"#)),
        statuses_q(1).step(ok(sample!("statuses_failed.json"))),
    ]);
    let checks = p
        .code_host(&ours())
        .checks(&commit(HEAD), Some("ci/external"))
        .expect("the checks of a context");
    assert_eq!(
        named(&checks),
        [("ci/external", CheckStatus::Done(Conclusion::Failed))]
    );
    let p = played(vec![runs_q(None, 1).step(answer(
        422,
        r#"{"message":"No commit found for SHA: 2222222"}"#,
    ))]);
    assert_eq!(
        p.code_host(&ours()).checks(&commit(HEAD), None).map(|_| ()),
        Err(Outcome::NotFound)
    );
}

fn runs_page(total: u64, ids: std::ops::Range<u64>) -> String {
    let runs: Vec<String> = ids
        .map(|id| {
            format!(r#"{{"id":{id},"name":"c{id}","status":"completed","conclusion":"success"}}"#)
        })
        .collect();
    format!(
        r#"{{"total_count":{total},"check_runs":[{}]}}"#,
        runs.join(",")
    )
}

#[test]
fn checks_over_two_pages_hold_together_or_are_inconsistent() {
    let p = played(vec![
        runs_q(None, 1).step(ok(&runs_page(101, 1..101))),
        runs_q(None, 2).step(ok(&runs_page(101, 101..102))),
        statuses_q(1).step(ok(sample!("statuses_none.json"))),
    ]);
    let checks = p
        .code_host(&ours())
        .checks(&commit(HEAD), None)
        .expect("the checks");
    assert_eq!(checks.runs.len(), 101);
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls), 3);
    for second in [
        runs_page(102, 101..102),
        runs_page(101, 100..101),
        runs_page(101, 0..0),
    ] {
        let p = played(vec![
            runs_q(None, 1).step(ok(&runs_page(101, 1..101))),
            runs_q(None, 2).step(ok(&second)),
        ]);
        assert_eq!(
            p.code_host(&ours()).checks(&commit(HEAD), None).map(|_| ()),
            Err(Outcome::Unread(Unread::Inconsistent)),
            "{second}"
        );
    }
    let p = played(vec![runs_q(None, 1).step(ok(&runs_page(1001, 1..101)))]);
    assert_eq!(
        p.code_host(&ours()).checks(&commit(HEAD), None).map(|_| ()),
        Err(Outcome::Unread(Unread::Cut))
    );
}

// ----- every failure, the reads not built, the deadline, citing -----

#[test]
fn every_code_host_read_fails_as_its_named_outcome_on_each_request() {
    let t = three();
    let reads = [
        Read {
            name: "facts",
            steps: vec![(facts_q(), ok(sample!("repo.json")))],
            run: |p| p.code_host(&ours()).facts().map(|_| ()),
            unlike: Vec::new(),
        },
        Read {
            name: "branch",
            steps: vec![(branch_q("main"), ok(sample!("branch.json")))],
            run: |p| {
                p.code_host(&ours())
                    .branch(&Branch::new("main").unwrap())
                    .map(|_| ())
            },
            unlike: Vec::new(),
        },
        Read {
            name: "file by its blob",
            steps: vec![
                (
                    contents_q("docs/README.md", HEAD),
                    ok(sample!("contents_large.json")),
                ),
                (blob_q(), ok(sample!("blob.json"))),
            ],
            run: |p| {
                p.code_host(&ours())
                    .file(&readme(), &Rev::Commit(commit(HEAD)), 100)
                    .map(|_| ())
            },
            unlike: Vec::new(),
        },
        Read {
            name: "changes over two pages",
            steps: vec![
                (
                    changes_q(&every(), None),
                    ok(&page(3, Some("c1"), &t[..2], None)),
                ),
                (
                    changes_q(&every(), Some("c1")),
                    ok(&page(3, None, &t[2..], None)),
                ),
            ],
            run: |p| changes(p, &every(), ALL_MAX).map(|_| ()),
            unlike: Vec::new(),
        },
        Read {
            name: "checks",
            steps: vec![
                (runs_q(None, 1), ok(sample!("check_runs.json"))),
                (statuses_q(1), ok(sample!("statuses_failed.json"))),
            ],
            run: |p| p.code_host(&ours()).checks(&commit(HEAD), None).map(|_| ()),
            unlike: Vec::new(),
        },
    ];
    for read in &reads {
        every_failure(read);
    }
}

#[test]
fn every_read_not_built_yet_is_unsupported_with_no_request() {
    let p = played(Vec::new());
    let mut h = p.code_host(&ours());
    let answers = [
        h.changed(None).map(|_| ()),
        h.remote(tehas_ports::Access::Fetch).map(|_| ()),
    ];
    for a in answers {
        assert_eq!(a, Err(Outcome::Refused(Refusal::Unsupported)));
    }
    p.all_asked();
    assert_eq!(p.calls(Pool::Calls) + p.calls(Pool::Priced), 0);
}

#[test]
fn past_the_deadline_every_code_host_read_times_out_with_no_request() {
    let p = played(Vec::new());
    let view = p.site.until_at(At::new(net::now() - 1));
    let mut h = code_host_of(&view, &ours(), view.deadline());
    let tag = TagName::new("v1.0").unwrap();
    let file = tehas_ports::FileName::new("a.tar.gz").unwrap();
    let mut sink = Vec::new();
    let timeout = Err(Outcome::Unavailable {
        why: tehas_ports::Passing::Timeout,
        sent: tehas_ports::Sent::No,
    });
    let answers = [
        h.facts().map(|_| ()),
        h.branch(&Branch::new("main").unwrap()).map(|_| ()),
        h.file(&readme(), &main_rev(), 10).map(|_| ()),
        h.changes(&every(), ALL_MAX).map(|_| ()),
        h.change(ChangeNo::new(1).unwrap(), ALL_MAX).map(|_| ()),
        h.checks(&commit(HEAD), None).map(|_| ()),
        h.tags(ALL_MAX).map(|_| ()),
        h.releases(ALL_MAX).map(|_| ()),
        h.latest_release().map(|_| ()),
        h.download(&tag, &file, 10, &mut sink),
        h.archive(&commit(HEAD), 10, &mut sink),
    ];
    for a in answers {
        assert_eq!(a, timeout);
    }
    assert!(sink.is_empty());
    p.all_asked();
}

#[test]
fn a_cite_names_an_item_as_github_links_it() {
    let p = played(Vec::new());
    let h = p.code_host(&ours());
    let cases = [
        (Cite::Change(Ref::Here(ChangeNo::new(3).unwrap())), "#3"),
        (
            Cite::Ticket(Ref::Here(TicketKey::Number(
                std::num::NonZeroU64::new(5).unwrap(),
            ))),
            "#5",
        ),
        (
            Cite::Blueprint(Ref::Elsewhere {
                project: ProjectName::new("acme/tools"),
                item: ItemName::new("4"),
            }),
            "acme/tools#4",
        ),
        (Cite::Account(Login::new("octo-person")), "@octo-person"),
        (Cite::Mark(mark("bug")), "`bug`"),
        (Cite::Mark(Mark::Unknown), ""),
        (Cite::Marker(tehas_ports::Marker::HoldCleared), ""),
    ];
    for (what, want) in cases {
        assert_eq!(h.cite(&what), want, "{what:?}");
    }
}

/// The ports' law (Decided 129), read from every run: two workflows of
/// one App, each with a job named `test`, are two check suites in two
/// workflows, both in the answer, and neither hides the other. A rerun in
/// one suite still folds to its newest.
#[test]
fn a_failed_job_of_one_name_in_another_workflow_fails_the_checks() {
    let runs = r#"{"total_count":3,"check_runs":[
        {"id":21,"name":"test","status":"completed","conclusion":"failure","app":{"id":15368},"check_suite":{"id":501}},
        {"id":22,"name":"test","status":"completed","conclusion":"success","app":{"id":15368},"check_suite":{"id":502}},
        {"id":23,"name":"test","status":"completed","conclusion":"success","app":{"id":15368},"check_suite":{"id":502}}
    ]}"#;
    let workflows = r#"{"total_count":2,"workflow_runs":[
        {"id":71,"workflow_id":7,"event":"push","check_suite_id":501},
        {"id":72,"workflow_id":8,"event":"push","check_suite_id":502}
    ]}"#;
    let p = played(vec![
        runs_q(None, 1).step(ok(runs)),
        workflows_q().step(ok(workflows)),
        statuses_q(1).step(ok(sample!("statuses_none.json"))),
    ]);
    let got = p.code_host(&ours()).checks(&commit(HEAD), None);
    p.all_asked();
    let checks = got.expect("the checks");
    assert_eq!(
        named(&checks),
        [
            ("test", CheckStatus::Done(Conclusion::Failed)),
            ("test", CheckStatus::Done(Conclusion::Passed)),
        ]
    );
    assert_eq!(checks.overall, Overall::Fail);
}
