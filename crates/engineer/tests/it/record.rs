//! A cycle's record: the parts the models read, cut to their bounds.

use engineer::record::{self, CHANGE_MAX, Cycle, FILES_MAX, LOG_BLOCK};
use factory_api::mcp::SessionDetail;
use serde_json::{Value, json};
use tehas_ports::{
    Account, AccountKind, At, Branch, Change, ChangeDigest, ChangeNo, ChangeState, ChangedFile,
    CommitId, Login, Realm, RepoPath, Review, ReviewNote, Size, Verdict, WebLink,
};

fn detail(v: Value) -> SessionDetail {
    serde_json::from_value(v).unwrap()
}

fn ids(c: &Cycle) -> Vec<String> {
    record::build(c).parts.into_iter().map(|p| p.id).collect()
}

fn text(c: &Cycle, id: &str) -> String {
    record::build(c)
        .parts
        .into_iter()
        .find(|p| p.id == id)
        .unwrap_or_else(|| panic!("no part {id}"))
        .text
}

fn file(path: &str, added: u32, deleted: u32) -> ChangedFile {
    let mut f = ChangedFile::new(RepoPath::new(path).unwrap());
    f.added = added;
    f.deleted = deleted;
    f
}

/// A review with one note, by `by` when named.
fn review(by: Option<&str>, path: Option<&str>, body: &str) -> Review {
    let mut note = ReviewNote::default();
    note.by = by.map(|l| Account::new(Realm::CodeHost, Login::new(l), AccountKind::Person));
    note.path = path.map(|p| RepoPath::new(p).unwrap());
    note.body = body.to_owned();
    let mut r = Review::new(Verdict::Commented, At::new(0));
    r.notes = vec![note];
    r
}

fn change() -> Change {
    let commit = CommitId::new("abc1234").unwrap();
    let mut d = ChangeDigest::new(
        ChangeNo::new(9).unwrap(),
        ChangeState::Merged {
            at: At::new(100),
            by: None,
            commit: Some(commit.clone()),
        },
        Branch::new("feature/issue-5-x").unwrap(),
        commit.clone(),
        Branch::new("main").unwrap(),
        commit,
        At::new(0),
        At::new(100),
        WebLink::new("https://github.com/acme/web/pull/9").unwrap(),
    );
    d.title = "Add the export button".to_owned();
    let mut size = Size::default();
    size.files = 1;
    d.size = Some(size);
    let mut c = Change::new(d);
    c.body = "Adds it.".to_owned();
    c.files = vec![file("src/export.rs", 40, 2)];
    c.reviews = vec![review(Some("a-reviewer"), Some("src/export.rs"), "Fine.")];
    c
}

fn cycle() -> Cycle {
    Cycle {
        issue: 5,
        session: detail(json!({
            "id": "work-5-1", "attempt": 2, "how": "label", "outcome": "pr",
            "seconds": 1800, "failedStep": "", "tehasVersion": "v0.25.6",
            "steps": [
                {"step": "develop", "round": 1, "seconds": 1200},
                {"step": "review", "round": 1, "seconds": 300},
            ],
            "roles": [{"role": "developer", "model": "qwen3.8-flash-next", "turns": 40,
                       "input": 90000, "output": 8000, "ms": 61000}],
        })),
        log: Some((1..=LOG_BLOCK + 2).map(|n| format!("line {n}\n")).collect()),
        change: change(),
        cut: false,
    }
}

#[test]
fn the_parts_come_in_order_with_their_pointers() {
    let c = cycle();
    assert_eq!(
        ids(&c),
        [
            "cycle", "tools", "step.1", "step.2", "role.1", "pr.title", "pr.body", "pr.files",
            "review.1", "log.1", "log.41",
        ]
    );
    assert_eq!(
        text(&c, "cycle"),
        "issue #5, attempt 2, started by label, outcome pr, 1800 s"
    );
    assert_eq!(text(&c, "step.2"), "review round 1: 300 s");
    assert_eq!(
        text(&c, "role.1"),
        "developer: qwen3.8-flash-next, 40 turns, 90000 input tokens, 8000 output tokens, 61 s of model time"
    );
    assert_eq!(text(&c, "pr.files"), "src/export.rs +40 -2");
    assert_eq!(text(&c, "review.1"), "a-reviewer on src/export.rs: Fine.");
    assert_eq!(text(&c, "log.41"), "line 41\nline 42");
}

#[test]
fn long_parts_are_cut_and_missing_ones_said() {
    let mut c = cycle();
    c.change.body = "x".repeat(record::BODY_MAX + 10);
    c.change.files = (0..FILES_MAX + 3)
        .map(|n| file(&format!("f{n}"), 0, 0))
        .collect();
    c.log = None;
    let body = text(&c, "pr.body");
    assert!(body.ends_with(" [cut]"));
    assert_eq!(body.chars().count(), record::BODY_MAX + " [cut]".len());
    assert!(text(&c, "pr.files").ends_with("\nand 3 more"));
    // The digest's size counts more files than were read: it says the rest.
    let mut size = Size::default();
    size.files = 1500;
    c.change.digest.size = Some(size);
    assert!(text(&c, "pr.files").ends_with("\nand 1440 more"));
    assert!(!ids(&c).iter().any(|i| i.starts_with("log.")));

    c.change.body = "  \n".to_owned();
    assert_eq!(text(&c, "pr.body"), "(no body)");
    assert_eq!(record::cut("äö", 1), "ä [cut]");
}

#[test]
fn the_cost_and_context_come_from_the_session() {
    let c = cycle();
    assert_eq!(record::run_seconds(&c.session), Some(1800));
    assert_eq!(record::tokens(&c.session), Some(98000));
    assert_eq!(record::tokens(&detail(json!({"roles": []}))), None);
    assert_eq!(
        record::context(&c.session, &["lang=rust".to_owned()], "0.22.0"),
        json!({"tehas": "v0.25.6", "scored_by_release": "0.22.0",
               "traits_at_scoring": "lang=rust", "tool_counts": "missing"})
    );
    assert!(detail(json!({"logs": [{"file": "console"}]})).has_log("console"));
    assert!(!detail(json!({"logs": []})).has_log("console"));
}

#[test]
fn tool_call_counts_are_read_when_the_session_holds_them() {
    let mut c = cycle();
    assert_eq!(text(&c, "tools"), record::TOOLS_MISSING);
    assert_eq!(record::tools(&c.session), None);

    // Per role only: the run's counts are the sum, and each role says its own.
    c.session.roles = serde_json::from_value(json!([
        {"role": "developer", "turns": 40, "toolCalls": 30, "toolErrors": 4},
        {"role": "reviewer", "turns": 3, "toolCalls": 5, "toolErrors": 0},
    ]))
    .unwrap();
    assert_eq!(
        record::tools(&c.session),
        Some(record::Tools {
            calls: 35,
            errors: 4
        })
    );
    assert_eq!(text(&c, "tools"), "35 tool calls, 4 failed");
    assert_eq!(
        text(&c, "role.1"),
        "developer, 40 turns, 30 tool calls, 4 failed"
    );
    assert_eq!(
        record::context(&c.session, &[], "0.22.0")["tool_counts"],
        json!("recorded")
    );

    // One role without them: no sum that passes a part off as the whole.
    c.session.roles[1] = serde_json::from_value(json!({"role": "reviewer", "turns": 3})).unwrap();
    assert_eq!(record::tools(&c.session), None);
    assert_eq!(text(&c, "tools"), record::TOOLS_MISSING);
    assert_eq!(text(&c, "role.2"), "reviewer, 3 turns");

    // The run's own counts come first.
    c.session.tool_calls = Some(50);
    c.session.tool_errors = Some(9);
    assert_eq!(text(&c, "tools"), "50 tool calls, 9 failed");

    // A count without its pair is not read.
    c.session = detail(json!({"toolCalls": 5, "roles": [{"role": "developer", "toolErrors": 1}]}));
    assert_eq!(record::tools(&c.session), None);
    assert_eq!(
        record::context(&c.session, &[], "0.22.0")["tool_counts"],
        json!("missing")
    );
}

#[test]
fn review_notes_name_their_author_and_file() {
    let mut c = cycle();
    c.change.reviews = vec![
        review(None, None, "Why?"),
        review(Some("r"), Some("a.rs"), "Here."),
    ];
    assert_eq!(text(&c, "review.1"), "someone: Why?");
    assert_eq!(text(&c, "review.2"), "r on a.rs: Here.");
}

#[test]
fn a_change_past_the_bound_is_its_digest_and_says_so() {
    let mut c = cycle();
    c.change.files.clear();
    c.change.reviews.clear();
    let mut size = Size::default();
    size.files = 1200;
    c.change.digest.size = Some(size);
    c.cut = true;
    let ids = ids(&c);
    assert!(!ids.contains(&"pr.files".to_owned()), "{ids:?}");
    assert!(!ids.iter().any(|i| i.starts_with("review.")), "{ids:?}");
    assert_eq!(
        text(&c, "pr.cut"),
        format!(
            "1200 files; one of its files, reviews or comments runs past {CHANGE_MAX}, so none of them was read"
        )
    );
    assert_eq!(text(&c, "pr.title"), "Add the export button");
}

#[test]
fn a_session_ages_out_at_the_end_of_the_window() {
    let now = 1_800_000_000;
    assert_eq!(
        record::session_started("work-12-1792485967"),
        Some(1_792_485_967)
    );
    assert_eq!(record::session_started("plan-3-17"), Some(17));
    for id in ["work-12-", "work-12-x1", "work", "work-12-+5"] {
        assert_eq!(record::session_started(id), None, "{id}");
        assert!(!record::aged_out(id, now), "{id}");
    }
    let edge = now - record::WINDOW + record::WINDOW_MARGIN;
    assert!(record::aged_out(&format!("work-1-{edge}"), now));
    assert!(!record::aged_out(&format!("work-1-{}", edge + 1), now));
    assert!(record::aged_out(
        &format!("work-1-{}", now - 31 * 86400),
        now
    ));
    assert!(!record::aged_out(&format!("work-1-{}", now - 86400), now));
}
