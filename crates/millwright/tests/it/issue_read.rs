//! `Gh::issue`, the one read of an issue a run decides on, against a fake
//! GitHub: it reads both lists whole, page by page, and a page it cannot
//! read is an error, never an empty list (tehas-industry#1263).

use std::collections::BTreeSet;

use millwright::facts::{self, EventKind, Factory, Issue, Read, StartBy};
use millwright::github::{Gh, GitHub};
use serde_json::{Value, json};
use testing::fake_http::Answer;

const TOKEN: &str = "gho_not_a_real_token_0123";
const SIG: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn factory() -> Factory {
    Factory {
        project: "acme-web".into(),
        repo: "acme/web".into(),
        bot: "acme-bot".into(),
        me: "acme-millwright".into(),
        allowed: vec!["alice".into()],
        control: 1,
        max_starts: 2,
        gives_files: true,
        start_by: StartBy::Label,
    }
}

fn labelled(by: &str, at: &str) -> Value {
    json!({"__typename": "LabeledEvent", "createdAt": at,
           "actor": {"login": by}, "label": {"name": "tehas:ready"}})
}

fn said(id: u64, by: &str, at: &str, body: &str) -> Value {
    json!({"databaseId": id, "author": {"login": by}, "createdAt": at,
           "lastEditedAt": null, "editor": null, "body": body})
}

fn page(more: Option<&str>, nodes: Vec<Value>) -> Value {
    json!({"pageInfo": {"hasPreviousPage": more.is_some(), "startCursor": more},
           "nodes": nodes})
}

/// An issue whose approval and park are older than the newest page of each
/// list: the person's `tehas:ready`, one of millwright's and the factory's
/// park are on the page before.
fn paged(seen: &testing::fake_http::Seen) -> Answer {
    let body: Value = serde_json::from_str(&seen.body).unwrap();
    let query = body["query"].as_str().unwrap();
    assert!(!query.contains("last: 250"), "{query}");
    let issue = match body["variables"]["before"].as_str() {
        None => json!({
            "number": 7, "state": "OPEN", "title": "Export", "body": "Add an export.",
            "lastEditedAt": null,
            "labels": {"totalCount": 1, "nodes": [{"name": "needs-human-attention"}]},
            "timelineItems": page(Some("E1"), vec![
                labelled("acme-millwright", "2026-10-21T09:00:00Z")]),
            "comments": page(Some("M1"), vec![
                said(72, "bob", "2026-10-22T09:00:00Z", "Any news?")]),
        }),
        Some("E1") => {
            assert!(
                query.contains("timelineItems(last: 100, before: $before"),
                "{query}"
            );
            json!({"timelineItems": page(None, vec![
                labelled("alice", "2026-10-20T10:00:00Z"),
                labelled("acme-millwright", "2026-10-20T12:00:00Z")])})
        }
        Some("M1") => {
            assert!(
                query.contains("comments(last: 100, before: $before"),
                "{query}"
            );
            json!({"comments": page(None, vec![said(71, "acme-bot", "2026-10-21T10:00:00Z",
                &format!("Parked.\n<!-- tehas:park issue=7 step=gate kind=test provider=0 sig={SIG} -->"))])})
        }
        Some(other) => panic!("no page before {other}"),
    };
    Answer::new(
        200,
        json!({"data": {"repository": {"issue": issue}}}).to_string(),
    )
}

#[test]
fn both_lists_are_read_back_to_their_first_page() {
    let fake = testing::fake_http::start_with(paged);
    let gh = Gh::new(TOKEN.to_owned()).with_api(&fake.url);
    let issue = gh.issue("acme/web", 7).unwrap();
    assert_eq!(fake.seen().len(), 3, "one page more of each list");

    let by: Vec<&str> = issue.events.iter().map(|e| e.actor.as_str()).collect();
    assert_eq!(
        by,
        ["alice", "acme-millwright", "acme-millwright"],
        "oldest first"
    );
    assert!(
        issue
            .events
            .iter()
            .all(|e| e.kind == EventKind::Labeled("tehas:ready".into()))
    );
    let ids: Vec<u64> = issue.comments.iter().map(|c| c.id).collect();
    assert_eq!(ids, [71, 72]);

    let Read::Decide(x) = facts::read(&issue, &factory(), &BTreeSet::new()) else {
        panic!("an approval on an older page still approves");
    };
    assert_eq!(x.starts, 2, "both of millwright's starts count");
    assert_eq!(x.parks.len(), 1, "the park on an older page is read");
    assert_eq!(x.since, "2026-10-21T10:00:00Z");
    assert_eq!(x.script_question, None, "no question of a missing park");
}

/// Issue 7 read from a fake whose one page has `edit` made to it.
fn one_page(edit: impl Fn(&mut Value) + Send + Sync + 'static) -> Result<Issue, String> {
    let fake = testing::fake_http::start_with(move |_| {
        let mut issue = json!({
            "number": 7, "state": "OPEN", "title": "t", "body": "b", "lastEditedAt": null,
            "labels": {"totalCount": 0, "nodes": []},
            "timelineItems": page(None, vec![]),
            "comments": page(None, vec![]),
        });
        edit(&mut issue);
        Answer::new(
            200,
            json!({"data": {"repository": {"issue": issue}}}).to_string(),
        )
    });
    Gh::new(TOKEN.to_owned())
        .with_api(&fake.url)
        .issue("acme/web", 7)
}

#[test]
fn a_whole_issue_on_one_page_is_read() {
    let issue = one_page(|_| {}).unwrap();
    assert!(issue.events.is_empty() && issue.comments.is_empty());
}

#[test]
fn a_list_that_does_not_read_is_an_error_not_an_empty_list() {
    type Edit = fn(&mut Value);
    let cases: [(&str, Edit); 6] = [
        ("timelineItems: the answer holds no list of nodes", |i| {
            i["timelineItems"]["nodes"] = Value::Null;
        }),
        ("comments: the answer holds no list of nodes", |i| {
            i["comments"] = Value::Null;
        }),
        (
            "comments: the answer does not say whether there is more",
            |i| {
                i["comments"]["pageInfo"] = Value::Null;
            },
        ),
        (
            "timelineItems: the answer names no page before this one",
            |i| {
                i["timelineItems"]["pageInfo"]["hasPreviousPage"] = json!(true);
            },
        ),
        ("a comment with no id", |i| {
            i["comments"]["nodes"] = json!([{"author": {"login": "bob"}, "body": "x"}]);
        }),
        ("101 labels, more than 100", |i| {
            i["labels"]["totalCount"] = json!(101);
        }),
    ];
    for (want, edit) in cases {
        let e = one_page(edit).unwrap_err();
        assert!(e.starts_with("acme/web#7: "), "{e}");
        assert!(e.ends_with(want), "{want}: {e}");
    }
}
