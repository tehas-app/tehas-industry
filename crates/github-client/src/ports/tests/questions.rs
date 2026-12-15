//! The law of the questions: GitHub refuses a question that does not fit
//! its schema, whole, so every GraphQL text the adapter can send fits it
//! (#2879). `every_question` builds each text by the code that sends it, in
//! each form that code gives it; `fits_the_schema` holds what any other
//! test sends to the same schema.
//!
//! The schema is the cut at `src/fake/schema.graphql`. When a question asks
//! for a field the cut does not hold, make the cut again from the schema
//! GitHub publishes (<https://docs.github.com/public/fpt/schema.docs.graphql>):
//! `INDUSTRY_GITHUB_SCHEMA=<the file> cargo test -p github-client --lib
//! cut_the_schema_again -- --ignored`. It holds every question to the whole
//! schema first.

use tehas_ports::{ALL_MAX, Branch, Filter, HappenedKind, Mark, TargetId, Window};

use super::super::blueprints::{self, Take};
use super::super::board::{self, Closers, Which};
use super::super::code_host::{self, List, changes};
use super::super::issue_reads::{of_item, of_items};
use super::super::tickets::{self, narrow};
use super::super::{code_host_writes, deltas, edit_writes, kinds, link_writes, search};
use super::super::{pools::GRAPHQL, ticket_writes, wire::Ask};
use super::board::{bound, n};
use crate::fake::schema::{Schema, Used, refusal};

/// Holds a request a test sends to the schema, when it is a question.
pub(in super::super) fn fits_the_schema(ask: &Ask) {
    if ask.path != GRAPHQL {
        return;
    }
    let body: serde_json::Value = serde_json::from_str(ask.body.as_deref().unwrap_or_default())
        .expect("a question's body is JSON");
    let question = body["query"].as_str().expect("a question has a text");
    assert_eq!(refusal(question), None, "GitHub refuses {question}");
}

const KINDS: [HappenedKind; 13] = [
    HappenedKind::Marked,
    HappenedKind::Unmarked,
    HappenedKind::Kind,
    HappenedKind::Priority,
    HappenedKind::BlockerAdded,
    HappenedKind::BlockerRemoved,
    HappenedKind::Assigned,
    HappenedKind::Unassigned,
    HappenedKind::Targeted,
    HappenedKind::Retitled,
    HappenedKind::Closed,
    HappenedKind::Reopened,
    HappenedKind::Unknown,
];

/// Every text the adapter can send, by the name of what asks it.
fn every_question() -> Vec<(String, String)> {
    let windows = [Window::Whole(ALL_MAX), Window::Last(n(5))];
    let mut all: Vec<(String, String)> = Vec::new();
    let mut add = |name: &str, text: String| all.push((name.to_owned(), text));

    let filter = |open, marked: bool, target: bool| {
        let mut f = Filter {
            open,
            ..Filter::default()
        };
        if marked {
            f.carrying = vec![Mark::Epic];
        }
        f.target = target.then(|| TargetId::new("1"));
        narrow(&f).expect("a filter GitHub narrows by")
    };
    for (open, marked, target) in [
        (None, false, false),
        (Some(true), true, false),
        (Some(false), false, true),
        (Some(true), true, true),
    ] {
        let by = filter(open, marked, target);
        add("tickets list", tickets::list_question(&by));
        add("tickets recent", tickets::recent_question(&by));
        add("tickets count", tickets::count_question(&by));
    }
    add("ticket", tickets::ticket_question(None));
    for window in windows {
        add("ticket, history", tickets::ticket_question(Some(window)));
        add("history", tickets::history_question(None, window));
        for kind in KINDS {
            let text = tickets::history_question(Some(&[kind]), window);
            add(&format!("history of {kind:?}"), text);
        }
    }
    for closers in [false, true] {
        add("several", tickets::several_question(2, closers));
    }
    add("mentions", tickets::mentions_question());
    add("marks", tickets::MARKS.to_owned());
    add("targets", tickets::TARGETS.to_owned());
    add("kinds", kinds::KINDS.to_owned());
    add("search", search::search_question());
    add("delta of issues", deltas::issues_question());

    // One issue by number, with what each read before a write asks of it.
    for fields in [
        "",
        &tickets::parts_fields(),
        &tickets::blockers_fields(),
        ticket_writes::STATE_FIELDS,
        ticket_writes::LABELS_FIELDS,
        edit_writes::EDIT_FIELDS,
        link_writes::KIND_FIELDS,
        link_writes::PARENT_FIELDS,
        link_writes::TARGET_FIELDS,
    ] {
        add(&format!("item {fields}"), of_item("", fields));
    }
    for fields in [
        "",
        link_writes::WAITS_FIELDS,
        link_writes::BLOCKERS_FIELDS,
        link_writes::PART_FIELDS,
    ] {
        add(&format!("items {fields}"), of_items(2, fields));
    }
    add("label", ticket_writes::LABEL.to_owned());
    add("labels", ticket_writes::labels_question(2));

    let takes = [Take::Last { n: 5, cut: false }, Take::All { bound: 100 }];
    for take in takes {
        add("blueprint", blueprints::blueprint_question(take));
        add("comments, first", blueprints::comments_first_question(take));
        add("comments", blueprints::comments_question(take));
    }
    add("comments, again", blueprints::again_question());
    add("body", blueprints::body_question());

    // The board: each ask's history, with each way its closers are read.
    let mut whole = super::board::queue_ask();
    whole.history = Some(Window::Whole(ALL_MAX));
    let mut by_kind = super::board::queue_ask();
    by_kind.history_by_kind = KINDS.map(|k| (k, windows[0])).to_vec();
    let mut by_kind_last = super::board::queue_ask();
    by_kind_last.history_by_kind = KINDS.map(|k| (k, windows[1])).to_vec();
    let nested = |first, closed| Closers::Nested { first, closed };
    for ask in [super::board::queue_ask(), whole, by_kind, by_kind_last] {
        for closers in [
            Closers::None,
            nested(board::CLOSERS_IN_LIST, false),
            nested(board::CLOSERS_IN_LIST, true),
        ] {
            let fields = board::item_fields(&ask, closers);
            for which in [
                Which::Open(filter(Some(true), true, false)),
                Which::ClosedSince("2026-01-01T00:00:00Z".to_owned()),
                Which::Target(filter(None, false, true)),
            ] {
                let counted = closers == Closers::None;
                add("board", board::list_question(&which, &fields, counted));
            }
        }
        add("board item", board::item_question(&ask, Closers::None));
        let one = nested(board::CLOSERS_OF_ONE, true);
        add("board item, closers", board::item_question(&ask, one));
    }
    add("closing", board::closing_question(2));
    add("head", board::HEAD_QUESTION.to_owned());
    let since = Which::ClosedSince("2026-01-01T00:00:00Z".to_owned());
    let closed = board::list_question(&since, &tickets::closed_fields(), false);
    add("tickets closed since", closed);
    for (files, closing) in [
        (None, true),
        (Some(bound(20)), false),
        (Some(bound(20)), true),
    ] {
        let parts = board::parts_fields(files, closing);
        let page = board::PARTS_PAGE;
        let text = changes::pulls_query(false, false, true, page, &parts);
        add("changes, parts", text);
    }

    for (me, newest, bodies) in [(false, false, false), (true, true, true)] {
        add("changes", changes::changes_query(me, newest, bodies));
        add("changes by number", changes::numbers_query(2, bodies));
    }
    add("delta of changes", changes::delta_query());
    add("change", code_host::change_query());
    for list in [List::Files, List::Reviews, List::Comments] {
        add(&format!("change's {list:?}"), code_host::page_query(list));
    }
    add("review's notes", code_host::notes_query());
    add("activity", code_host::activity_query());
    let main = Branch::new("main").expect("a branch");
    add(
        "branch",
        code_host::branch_question("a", "b", &main).0.to_owned(),
    );
    add("tags", code_host::tags_ask("a", "b", 5).0.to_owned());
    add("change before a write", code_host_writes::PULL.to_owned());
    add("before a proposal", code_host_writes::PROPOSE.to_owned());

    add("wait on", link_writes::WAIT_ON.to_owned());
    add("stop waiting", link_writes::STOP_WAITING.to_owned());
    add("add a part", link_writes::ADD_PART.to_owned());
    add("remove a part", link_writes::REMOVE_PART.to_owned());
    all
}

#[test]
fn every_question_fits_githubs_schema() {
    let refused: Vec<String> = every_question()
        .iter()
        .filter_map(|(name, text)| Some(format!("{name}: {}", refusal(text)?)))
        .collect();
    assert!(refused.is_empty(), "{}", refused.join("\n"));
}

/// GitHub's refusals, each in the words it answers or near them: the
/// fragment that lost the workshop every ticket first.
#[test]
fn a_question_github_refuses_is_refused() {
    let of = |fields: &str| refusal(&of_item("", fields)).unwrap_or_default();
    let account = super::super::issue_reads::ACCOUNT;
    for (fields, why) in [
        (
            format!("assignees(first: 1) {{ nodes {{ {account} }} }}"),
            "Fragment on Bot can't be spread inside User",
        ),
        (
            "author { databaseId }".to_owned(),
            "Field 'databaseId' doesn't exist on type 'Actor'",
        ),
        (
            "labels(number: 1) { totalCount }".to_owned(),
            "'labels' doesn't accept argument 'number'",
        ),
        (
            "labels(first: $cursor) { totalCount }".to_owned(),
            "Variable $cursor is used but not declared",
        ),
        (
            "labels(first: $name) { totalCount }".to_owned(),
            "Type mismatch on variable $name and argument first",
        ),
        (
            "timelineItems(first: 1, itemTypes: [CLOSED]) { nodes { __typename } }".to_owned(),
            "Argument 'itemTypes' has an invalid value CLOSED, not a IssueTimelineItemsItemType",
        ),
        (
            "author".to_owned(),
            "Field 'author' of type Actor must have selections",
        ),
        (
            "title { name }".to_owned(),
            "Field 'title' of type String has no selections",
        ),
    ] {
        assert_eq!(of(&fields), why, "{fields}");
    }
    assert_eq!(
        refusal("query($name: String!) { repository(name: $name) { name } }").as_deref(),
        Some("'repository' is missing required argument 'owner'")
    );
    assert_eq!(
        refusal("query($a: Int) { viewer { databaseId } }").as_deref(),
        Some("Variable $a is declared but not used")
    );
}

/// Holds every question to the whole schema GitHub publishes, and writes
/// the cut of it they need. Run by hand, never by the gate.
#[test]
#[ignore = "needs the schema GitHub publishes; run by hand to cut it again"]
fn cut_the_schema_again() {
    let whole = std::env::var("INDUSTRY_GITHUB_SCHEMA").expect("INDUSTRY_GITHUB_SCHEMA");
    let whole = std::fs::read_to_string(whole).expect("the published schema");
    let whole = Schema::read(&whole).expect("the published schema, read");
    let mut used = Used::new();
    for (name, text) in every_question() {
        let names = whole.check(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        for (ty, fields) in names {
            used.entry(ty).or_default().extend(fields);
        }
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fake/schema.graphql");
    std::fs::write(path, whole.cut(&used)).expect("the cut written");
}
