//! The shaping of millwright's records: the decisions verb's lines, the
//! inbox's, and the precedent rule that decides which of them a caller sees.

use mcp::records::{self, Citation, Decision, Left, Said};
use serde_json::json;

fn cited(project: &str, issue: u64) -> Citation {
    Citation::new(project, issue, None, "text")
}

fn decision(
    project: &str,
    issue: u64,
    comment: u64,
    action: &str,
    at: &str,
    precedents: Vec<Citation>,
) -> Decision {
    Decision {
        project: project.into(),
        issue,
        comment,
        action: action.into(),
        at: at.into(),
        then: "parked again".into(),
        sig: None,
        precedents,
        comments: Vec::new(),
    }
}

fn left(project: &str, issue: u64, at: &str) -> Left {
    Left {
        project: project.into(),
        issue,
        title: format!("Ticket {issue}"),
        state: "open".into(),
        resolution: "open, parked".into(),
        at: at.into(),
        said: None,
    }
}

/// The projects the caller may read, as the settings give them.
fn allowed(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_owned()).collect()
}

fn kinds<'a>(k: &'a [&'a str]) -> Vec<&'a str> {
    k.to_vec()
}

const ACME: &[&str] = &["acme-web"];

#[test]
fn decisions_are_newest_first_and_one_json_record_a_line() {
    let found = [
        decision(
            "acme-web",
            3,
            30,
            "retry",
            "2026-10-02T00:00:00Z",
            Vec::new(),
        ),
        decision(
            "acme-web",
            7,
            71,
            "change",
            "2026-10-06T00:00:00Z",
            Vec::new(),
        ),
        decision(
            "acme-web",
            4,
            41,
            "person",
            "2026-10-04T00:00:00Z",
            Vec::new(),
        ),
    ];
    let out = records::decisions(&found, &allowed(ACME), &kinds(&[]));
    let got: Vec<(u64, &str, &str)> = out
        .iter()
        .map(|v| {
            (
                v["issue"].as_u64().unwrap(),
                v["action"].as_str().unwrap(),
                v["at"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (7, "change", "2026-10-06T00:00:00Z"),
            (4, "person", "2026-10-04T00:00:00Z"),
            (3, "retry", "2026-10-02T00:00:00Z"),
        ],
        "newest first, and an action that started no cycle is still a decision"
    );
    // One record a line: no key is left out and none is added.
    assert_eq!(
        out[0],
        json!({
            "project": "acme-web", "issue": 7, "comment": 71, "action": "change",
            "at": "2026-10-06T00:00:00Z", "then": "parked again",
        })
    );
}

#[test]
fn a_decision_carries_the_precedent_it_rested_on() {
    let mut d = decision(
        "acme-web",
        7,
        71,
        "retry",
        "2026-10-06T00:00:00Z",
        vec![cited("acme-web", 3)],
    );
    d.sig = Some("a".repeat(64));
    d.comments = vec![Said {
        id: 31,
        by: "alice".into(),
        at: "2026-10-02T01:00:00Z".into(),
        text: "Retry it; the gate was flaky.".into(),
    }];
    let out = records::decisions(&[d], &allowed(ACME), &kinds(&[]));
    assert_eq!(
        out[0],
        json!({
            "project": "acme-web", "issue": 7, "comment": 71, "action": "retry",
            "at": "2026-10-06T00:00:00Z", "then": "parked again",
            "sig": "a".repeat(64),
            "precedents": [{"project": "acme-web", "issue": 3, "found_by": "text"}],
            "comments": [{"id": 31, "by": "alice", "at": "2026-10-02T01:00:00Z",
                          "text": "Retry it; the gate was flaky."}],
        })
    );
}

#[test]
fn a_kind_filter_keeps_only_that_kind() {
    let found = [
        decision(
            "acme-web",
            3,
            30,
            "retry",
            "2026-10-02T00:00:00Z",
            Vec::new(),
        ),
        decision(
            "acme-web",
            4,
            41,
            "person",
            "2026-10-04T00:00:00Z",
            Vec::new(),
        ),
    ];
    let out = records::decisions(&found, &allowed(ACME), &kinds(&["person"]));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["action"], "person");
    // The four kinds are the words of the marker; nothing else is a kind.
    assert!(records::is_kind("retry") && records::is_kind("change"));
    assert!(records::is_kind("person") && records::is_kind("ask"));
    assert!(!records::is_kind("close"));
    assert!(!records::is_kind("answer"));
}

#[test]
fn a_record_of_a_factory_the_caller_may_not_read_is_not_answered() {
    let found = [
        decision(
            "acme-web",
            3,
            30,
            "retry",
            "2026-10-02T00:00:00Z",
            Vec::new(),
        ),
        decision("secret", 9, 90, "retry", "2026-10-03T00:00:00Z", Vec::new()),
    ];
    let out = records::decisions(&found, &allowed(ACME), &kinds(&[]));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["project"], "acme-web");
}

#[test]
fn a_decision_resting_only_on_another_project_s_precedent_is_left_out() {
    // The precedent rule of the spec: one project's private text must not
    // answer for another, so a decision the caller cannot check is not shown.
    let found = [decision(
        "acme-web",
        7,
        71,
        "retry",
        "2026-10-06T00:00:00Z",
        vec![cited("secret", 3)],
    )];
    assert!(
        records::decisions(&found, &allowed(ACME), &kinds(&[])).is_empty(),
        "a decision that rests only on a project the caller may not read"
    );
}

#[test]
fn a_decision_with_a_readable_precedent_shows_it_and_leaves_the_other_out() {
    let found = [decision(
        "acme-web",
        7,
        71,
        "retry",
        "2026-10-06T00:00:00Z",
        vec![cited("secret", 3), cited("acme-web", 4)],
    )];
    let out = records::decisions(&found, &allowed(ACME), &kinds(&[]));
    assert_eq!(out.len(), 1, "a readable precedent carries the decision");
    assert_eq!(
        out[0]["precedents"],
        json!([{"project": "acme-web", "issue": 4, "found_by": "text"}]),
        "the unreadable citation is not printed"
    );
}

#[test]
fn a_precedent_of_the_decision_s_own_project_is_read_the_same_way() {
    let found = [decision(
        "acme-web",
        7,
        71,
        "retry",
        "2026-10-06T00:00:00Z",
        vec![cited("acme-web", 3)],
    )];
    let out = records::decisions(&found, &allowed(ACME), &kinds(&[]));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0]["precedents"][0]["project"], "acme-web");
}

#[test]
fn a_sig_is_printed_only_beside_a_precedent_the_caller_may_read() {
    // Beside a readable precedent the sig is shown; with none behind it, it
    // is a fact no one can check and it is left out.
    let mut with = decision(
        "acme-web",
        7,
        71,
        "retry",
        "2026-10-06T00:00:00Z",
        vec![cited("secret", 3), cited("acme-web", 4)],
    );
    with.sig = Some("b".repeat(64));
    let out = records::decisions(&[with], &allowed(ACME), &kinds(&[]));
    assert_eq!(out[0]["sig"], json!("b".repeat(64)));

    let mut none = decision(
        "acme-web",
        7,
        71,
        "retry",
        "2026-10-06T00:00:00Z",
        Vec::new(),
    );
    none.sig = Some("b".repeat(64));
    let out = records::decisions(&[none], &allowed(ACME), &kinds(&[]));
    assert!(
        out[0].get("sig").is_none(),
        "a sig no precedent backs is not a fact anyone can check: {}",
        out[0]
    );
}

#[test]
fn the_inbox_is_newest_first_and_of_the_allowed_factories_only() {
    let found = [
        left("acme-web", 3, "2026-10-02T00:00:00Z"),
        left("acme-web", 9, "2026-10-06T00:00:00Z"),
        left("secret", 5, "2026-10-05T00:00:00Z"),
    ];
    let out = records::inbox(&found, &allowed(ACME));
    let got: Vec<(&str, u64)> = out
        .iter()
        .map(|v| (v["project"].as_str().unwrap(), v["issue"].as_u64().unwrap()))
        .collect();
    assert_eq!(got, [("acme-web", 9), ("acme-web", 3)]);
    assert_eq!(
        out[0],
        json!({
            "project": "acme-web", "issue": 9, "title": "Ticket 9", "state": "open",
            "resolution": "open, parked", "at": "2026-10-06T00:00:00Z",
        })
    );
}

#[test]
fn the_inbox_says_what_was_left_and_who_last_spoke() {
    let mut r = left("acme-web", 7, "2026-10-07T00:00:00Z");
    r.said = Some(Said {
        id: 70,
        by: "acme-millwright".into(),
        at: "2026-10-07T00:00:00Z".into(),
        text: "Which column is the total?".into(),
    });
    let out = records::inbox(&[r], &allowed(ACME));
    assert_eq!(
        out[0]["said"],
        json!({"id": 70, "by": "acme-millwright", "at": "2026-10-07T00:00:00Z",
               "text": "Which column is the total?"})
    );
}

#[test]
fn a_precedent_is_named_by_its_project_when_it_names_one() {
    let body = "Same as other#12 and #4, but not #7 or #not-a-number.";
    let found = records::cited(body, "acme-web", 7, |_, n| n == 12 || n == 4);
    assert_eq!(
        found,
        [
            Citation::new("other", 12, None, "text"),
            Citation::new("acme-web", 4, None, "text"),
        ]
    );
}

#[test]
fn a_precedent_named_as_a_repository_is_read_as_its_project() {
    let found = records::cited("As acme/other#12.", "acme-web", 7, |_, _| true);
    assert_eq!(found, [Citation::new("acme/other", 12, None, "text")]);
}

#[test]
fn a_precedent_the_index_does_not_hold_is_not_a_precedent() {
    // A marker of a ticket no one can open is not evidence: the millwright's
    // own rule refuses a decision that rests on one.
    let found = records::cited("Like #3.", "acme-web", 7, |_, _| false);
    assert!(found.is_empty());
}

#[test]
fn a_ticket_is_not_its_own_precedent() {
    let found = records::cited("As #7 says.", "acme-web", 7, |_, _| true);
    assert!(found.is_empty());
}

#[test]
fn the_precedents_of_one_decision_are_capped() {
    let body = (1..=40)
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(" and ");
    let found = records::cited(&body, "acme-web", 99, |_, _| true);
    assert_eq!(found.len(), records::PRECEDENTS_MAX);
}

#[test]
fn a_marker_line_is_not_the_words_a_person_reads() {
    let said = records::said_text(
        "<!-- tehas:millwright issue=7 action=ask -->\nWhich column is the total?",
    );
    assert_eq!(said, "Which column is the total?");
    // A comment with no marker is shown as it is.
    assert_eq!(records::said_text("Plain words."), "Plain words.");
    // A long comment is cut, and the cut is marked.
    let long = records::said_text(&"x".repeat(records::TEXT_MAX + 10));
    assert_eq!(long.chars().count(), records::TEXT_MAX + 1);
    assert!(long.ends_with('…'));
}

#[test]
fn a_marker_line_is_bookkeeping_and_not_the_words() {
    // millwright's decision marker is the first line; tehas's park marker
    // sits above or below the words of the stop. Neither is what a person
    // reads, and the sig of the park is the index's to keep.
    let sig = "a".repeat(64);
    let body =
        format!("Parked.\n<!-- tehas:park issue=7 step=gate kind=test provider=0 sig={sig} -->");
    assert_eq!(records::said_text(&body), "Parked.");
    assert_eq!(
        records::said_text(&format!(
            "<!-- tehas:park issue=7 step=gate kind=test provider=0 sig={sig} -->\nParked."
        )),
        "Parked."
    );
    assert!(records::is_sig(&sig));
    assert!(!records::is_sig("nothex"));
    assert!(!records::is_sig(&"a".repeat(63)));
}

#[test]
fn how_a_ticket_ended_is_the_index_s_words() {
    for (pull, state, reason, merged, labels, want) in [
        (true, "open", None, true, "[]", "merged"),
        (true, "closed", None, false, "[]", "closed without merging"),
        (
            false,
            "closed",
            None,
            false,
            r#"["tehas:shipped"]"#,
            "shipped: a merged pull request closed it",
        ),
        (
            false,
            "closed",
            Some("not_planned"),
            false,
            "[]",
            "closed as not planned",
        ),
        (false, "closed", None, false, "[]", "closed"),
        (
            false,
            "open",
            None,
            false,
            r#"["needs-human-attention"]"#,
            "open, parked",
        ),
        (
            true,
            "open",
            None,
            false,
            r#"["tehas:awaiting-merge"]"#,
            "open, awaiting merge",
        ),
        (false, "open", None, false, "[]", "open"),
    ] {
        assert_eq!(
            records::resolution(pull, state, reason, merged, labels),
            want,
            "{pull} {state} {labels}"
        );
    }
    // A list of labels that does not parse names no label.
    assert_eq!(records::resolution(false, "open", None, false, "{"), "open");
}

#[test]
fn a_park_after_a_decision_says_it_parked_again() {
    assert_eq!(records::then(true, || "merged".into()), "parked again");
    assert_eq!(records::then(false, || "merged".into()), "merged");
}

#[test]
fn only_an_allowed_project_may_be_asked_about() {
    assert!(records::readable(&allowed(&["acme-web"]), "acme-web"));
    assert!(!records::readable(&allowed(&["acme-web"]), "acme-web2"));
    assert!(!records::readable(&allowed(&[]), "acme-web"));
}
