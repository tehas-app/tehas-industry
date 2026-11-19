//! What Obeya's routes read out of tickets and releases, with no network,
//! clock or store (`workshop::obeya`).

use std::collections::{BTreeMap, BTreeSet};

use queue::milestone::{self as ms, Version};
use queue::release::{Slot, Stage};
use queue::ticket::{Hold, Ticket};
use queue::{Epic, Item, Order, Pin, State, View};
use serde_json::{Value, json};
use workshop::milestones::{Shown, View as Milestones};
use workshop::obeya::{self, Ask};

fn v(major: u64, minor: u64) -> Version {
    Version {
        major,
        minor,
        patch: 0,
    }
}

fn title(major: u64, minor: u64) -> String {
    let ver = v(major, minor);
    ms::title(ver, &ms::next_name(&[], ver))
}

fn shown(number: u64, minor: u64) -> Shown {
    Shown {
        number,
        title: title(0, minor),
        version: format!("0.{minor}"),
        open_issues: 0,
        closed_issues: 0,
        epics: Vec::new(),
    }
}

/// Live 0.9, then 0.10, 0.11 and 0.12 open after it.
fn milestones() -> Milestones {
    Milestones {
        repo: "acme/acme-web".into(),
        latest: Some("0.9.0".into()),
        current: Some(shown(1, 9)),
        next: Some(shown(2, 10)),
        later: vec![shown(3, 11), shown(4, 12)],
        ..Milestones::default()
    }
}

fn comment(body: &str) -> Value {
    json!({
        "createdAt": "2026-11-04T09:00:00Z",
        "url": "https://github.com/acme/acme-web/issues/1#issuecomment-1",
        "author": {"login": "acme-bot"},
        "editor": null,
        "body": body,
    })
}

/// A comment by `login`.
fn said_by(login: &str, body: &str) -> Value {
    let mut c = comment(body);
    c["author"]["login"] = json!(login);
    c
}

/// Logins known to write to the repository.
fn writers(logins: &[&str]) -> BTreeSet<String> {
    logins.iter().map(|l| l.to_string()).collect()
}

fn issue(n: u64, labels: &[&str], comments: Vec<Value>) -> Value {
    json!({
        "number": n,
        "title": format!("Issue {n}"),
        "state": "OPEN",
        "url": format!("https://github.com/acme/acme-web/issues/{n}"),
        "createdAt": "2026-11-04T08:40:00Z",
        "body": "What it asks for.",
        "author": {"login": "janit"},
        "labels": {"nodes": labels.iter().map(|l| json!({"name": l})).collect::<Vec<_>>()},
        "comments": {"nodes": comments},
        "timelineItems": {"nodes": []},
    })
}

fn ask(n: u64) -> String {
    format!(
        "<!-- tehas:millwright issue={n} action=ask -->\n\
         _Millwright, read by the model `m`._\n\n\
         **Decision:** ask a person before going on.\n\n\
         The tests disagree.\n\n\
         **The question**\n\n\
         > Per account,\n\
         > or per address?\n\n\
         **The answers I see**\n\n\
         - Per account\n\
         - Per address\n\n\
         Reply in a comment."
    )
}

fn item(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: format!("Issue {issue}"),
        state,
    }
}

/// Loose 431 and 432, epic 405 with 406 running and 407 to start.
fn view() -> View {
    View {
        epics: BTreeMap::from([(
            405,
            Epic {
                epic: 405,
                title: "The epic".into(),
                parts: vec![item(406, State::Running), item(407, State::CanStart)],
            },
        )]),
        loose: BTreeMap::from([
            (431, item(431, State::CanStart)),
            (432, item(432, State::NeedsApproval)),
        ]),
        releases: BTreeMap::from([(431, v(0, 10)), (405, v(0, 11))]),
        ..View::default()
    }
}

fn order() -> Order {
    Order {
        priority: vec![Pin::Epic(405)],
        epics: vec![405],
        loose: vec![431, 432],
    }
}

#[test]
fn each_state_has_its_kind() {
    let hold = Hold {
        by: "janit".into(),
        reason: "wait".into(),
        waited_on: Vec::new(),
    };
    let cases = [
        (Ticket::Queued, "queued"),
        (Ticket::Running, "running"),
        (Ticket::Planning, "planning"),
        (Ticket::Refreshing, "refreshing"),
        (Ticket::Held(hold), "held"),
        (Ticket::Waits(vec![1]), "waits"),
        (Ticket::Blocked, "blocked"),
        (Ticket::Question, "question"),
        (Ticket::NeedsPerson, "needs_person"),
        (Ticket::InReview, "in_review"),
        (Ticket::Done, "done"),
        (Ticket::NotReady, "not_ready"),
    ];
    for (t, k) in cases {
        assert_eq!(obeya::kind(&t), k);
    }
}

#[test]
fn an_ask_with_no_answer_after_it_is_open() {
    let i = issue(431, &[], vec![comment("hello"), comment(&ask(431))]);
    assert_eq!(
        obeya::open_ask(&i, 431, &writers(&["acme-bot"])),
        Some(Ask {
            question: "Per account,\nor per address?".into(),
            options: vec!["Per account".into(), "Per address".into()],
        })
    );
}

#[test]
fn a_writers_comment_after_the_ask_answers_it() {
    let i = issue(
        431,
        &[],
        vec![comment(&ask(431)), said_by("Janit", "Per account.")],
    );
    assert_eq!(obeya::open_ask(&i, 431, &writers(&["janit"])), None);
    assert_eq!(obeya::ask_candidates(&i, 431), writers(&["janit"]));
}

#[test]
fn a_comment_of_someone_who_cannot_write_answers_nothing() {
    // The millwright passes over a reader's comment (facts.rs), so the ask
    // stays open, and a writer's comment would still be taken as the answer.
    let i = issue(
        431,
        &[],
        vec![comment(&ask(431)), said_by("passer-by", "Per address!")],
    );
    assert!(obeya::open_ask(&i, 431, &writers(&["janit"])).is_some());
    assert!(
        obeya::open_ask(&i, 431, &BTreeSet::new()).is_some(),
        "a login not known to write counts as not answering"
    );
    assert_eq!(obeya::ask_candidates(&i, 431), writers(&["passer-by"]));
}

#[test]
fn the_factorys_and_the_millwrights_own_comments_answer_nothing() {
    // Machine comments about another ticket: no answer, and nothing that
    // moves this ticket's ask on.
    let park = "<!-- tehas:park issue=9 step=build kind=stop provider=0 sig=x -->\nStopped.";
    let retry = "<!-- tehas:millwright issue=9 action=retry -->\nAgain.";
    let i = issue(
        431,
        &[],
        vec![comment(&ask(431)), comment(park), comment(retry)],
    );
    assert!(obeya::open_ask(&i, 431, &writers(&["acme-bot"])).is_some());
    assert!(obeya::ask_candidates(&i, 431).is_empty());
}

#[test]
fn an_ask_the_millwright_has_moved_past_waits_on_nobody() {
    // The millwright reads an answer only to its last decision since the
    // last park (facts.rs): a later decision, or a park of the factory
    // after the ask, leaves the ask with no one to answer it.
    let park = "<!-- tehas:park issue=431 step=build kind=stop provider=0 sig=x -->\nStopped.";
    let retry = "<!-- tehas:millwright issue=431 action=retry -->\nAgain.";
    for later in [park, retry] {
        let i = issue(
            431,
            &[],
            vec![
                comment(&ask(431)),
                comment(later),
                said_by("janit", "Per account."),
            ],
        );
        assert_eq!(obeya::open_ask(&i, 431, &BTreeSet::new()), None, "{later}");
        assert!(obeya::ask_candidates(&i, 431).is_empty(), "{later}");
    }
    // A new ask after a park waits again.
    let i = issue(
        431,
        &[],
        vec![comment(&ask(431)), comment(park), comment(&ask(431))],
    );
    assert!(obeya::open_ask(&i, 431, &BTreeSet::new()).is_some());
}

#[test]
fn an_ask_about_another_ticket_is_not_this_ones() {
    let i = issue(431, &[], vec![comment(&ask(9))]);
    assert_eq!(obeya::open_ask(&i, 431, &writers(&["acme-bot"])), None);
}

#[test]
fn the_millwrights_acts_are_told_in_obeyas_words() {
    let i = issue(
        431,
        &[],
        vec![
            comment("<!-- tehas:millwright issue=431 action=retry -->\nx"),
            comment("<!-- tehas:millwright issue=431 action=change -->\nx"),
            comment("<!-- tehas:millwright issue=431 action=person -->\nx"),
            comment(&ask(431)),
            comment("A person's word."),
            comment("<!-- tehas:millwright issue=9 action=retry -->\nx"),
        ],
    );
    let what: Vec<String> = obeya::millwright_acts(&i, 431)
        .iter()
        .map(|a| a["what"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        what,
        [
            "The millwright asked the factory to try again.",
            "The millwright asked the factory to try again, working differently.",
            "The millwright left this to a person.",
            "The millwright asks: Per account,\nor per address?",
        ]
    );
    let mut i = issue(431, &[], vec![comment(&ask(431))]);
    i["body"] = json!("What it asks.\n\n## Decisions by millwright (2026-11-18)\n\nNone.");
    let acts = obeya::millwright_acts(&i, 431);
    assert_eq!(
        acts[0],
        json!({"what": "The millwright changed the ticket's text.", "at": null})
    );
    assert_eq!(acts.len(), 2);
    i["body"] = json!("It says Decisions by millwright in a sentence.");
    assert_eq!(obeya::millwright_acts(&i, 431).len(), 1);
}

#[test]
fn no_act_of_the_millwright_goes_untold() {
    let i = issue(
        431,
        &[],
        vec![
            comment("<!-- tehas:millwright issue=431 action=finish -->\nOutside."),
            comment("<!-- tehas:millwright issue=431 action=answer -->\nYes."),
            comment("<!-- tehas:millwright issue=431 action=split -->\nx"),
            comment("A note first.\n<!-- tehas:millwright issue=431 action=retry -->"),
            comment("Quoted.\n<!-- tehas:millwright issue=431 action=ask -->"),
        ],
    );
    let what: Vec<String> = obeya::millwright_acts(&i, 431)
        .iter()
        .map(|a| a["what"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        what,
        [
            "The millwright asked the factory to finish this as it is, since what failed is outside the change.",
            "The millwright answered the factory's question.",
            "The millwright commented on this.",
            "The millwright asked the factory to try again.",
            "The millwright commented on this.",
        ]
    );
}

#[test]
fn tehas_and_industry_labels_are_not_shown() {
    let labels = BTreeSet::from(["bug", "tehas:ready", "industry:held", "ui"]);
    assert_eq!(obeya::shown_labels(&labels), ["bug", "ui"]);
}

#[test]
fn a_tickets_row_says_its_state_its_epic_and_what_is_urgent() {
    let view = view();
    let row = obeya::ticket_row(
        432,
        &issue(432, &["bug"], vec![]),
        &view,
        &order(),
        &[431, 432],
        true,
        &BTreeSet::new(),
    );
    assert_eq!(row["state"]["kind"], "not_ready");
    assert_eq!(row["urgent"], true, "{row}");
    assert_eq!(row["pinned"], false);
    assert_eq!(row["labels"], json!(["bug"]));
    assert_eq!(row["queue"], "NeedsApproval");
    assert_eq!(row["release"], Value::Null);
    assert_eq!(row["place"], 2, "second in the start order");

    let row = obeya::ticket_row(
        407,
        &issue(407, &["tehas:ready"], vec![comment(&ask(407))]),
        &view,
        &order(),
        &[431, 432],
        true,
        &BTreeSet::new(),
    );
    assert_eq!(
        row["state"]["kind"], "waits",
        "its epic's part before it is open"
    );
    assert_eq!(row["waits"], json!([406]));
    assert_eq!(row["epic"], json!({"epic": 405, "part": 2}));
    assert_eq!(row["pinned"], true, "its epic is pinned");
    assert_eq!(row["asked"], true);
    assert_eq!(row["urgent"], false);
    assert_eq!(row["labels"], json!([]));
    assert_eq!(row["place"], Value::Null, "not in the start order");

    let row = obeya::ticket_row(
        405,
        &issue(405, &["epic"], vec![]),
        &view,
        &order(),
        &[431, 432],
        true,
        &BTreeSet::new(),
    );
    assert_eq!(row["isEpic"], true);
    assert_eq!(row["parts"], json!([406, 407]));
    assert_eq!(row["release"], "0.11.0");
}

#[test]
fn a_waiting_approval_alone_is_not_urgent() {
    let view = view();
    assert!(!obeya::urgent_of(
        &issue(432, &[], vec![]),
        &view,
        432,
        true
    ));
    assert!(obeya::urgent_of(
        &issue(432, &["urgent"], vec![]),
        &view,
        432,
        true
    ));
}

#[test]
fn the_slots_are_the_milestones_after_live() {
    let r = obeya::releases_of(&milestones()).unwrap();
    assert_eq!(r.slots.live, Some(v(0, 9)));
    assert_eq!(r.slots.current, v(0, 10));
    assert_eq!(r.slots.next, v(0, 11));
    assert_eq!(r.slots.backlog, v(0, 12));
    assert_eq!(r.shown[&Slot::Current].number, 2);
    assert_eq!(r.shown[&Slot::Backlog].number, 4);
    assert_eq!(r.live.as_ref().map(|m| m.number), Some(1));
    assert_eq!(r.milestone(v(0, 11)).map(|m| m.number), Some(3));
}

#[test]
fn too_few_milestones_or_no_release_are_no_slots() {
    let mut m = milestones();
    m.later.pop();
    assert!(obeya::releases_of(&m).is_none());
    let mut m = milestones();
    m.latest = None;
    assert!(obeya::releases_of(&m).is_none());
}

#[test]
fn the_board_shows_each_release_with_its_cap_and_its_units() {
    let view = view();
    let r = obeya::releases_of(&milestones()).unwrap();
    let open: BTreeMap<u64, Value> = [431, 432, 405, 406, 407]
        .into_iter()
        .map(|n| {
            let labels: &[&str] = if n == 432 { &["bug"] } else { &[] };
            (n, issue(n, labels, vec![]))
        })
        .collect();
    let board = obeya::board_of(&order(), &view, &open, true, &r.slots);
    let chosen = BTreeMap::from([(431, 2)]);
    let b = obeya::board_json(&board, &r, &view, &order(), &chosen);
    let slots = b["slots"].as_array().unwrap();
    assert_eq!(slots[0]["slot"], "current");
    assert_eq!(slots[0]["number"], 2);
    assert_eq!(slots[0]["cap"], 10);
    assert_eq!(slots[2]["cap"], Value::Null);
    let current = &slots[0]["units"][0];
    assert_eq!(current["pin"], json!({"issue": 431}));
    assert_eq!(current["tickets"][0]["chosen"], true);
    let next = &slots[1]["units"][0];
    assert_eq!(next["pin"], json!({"epic": 405}));
    assert_eq!(next["frozen"], true);
    assert_eq!(next["pinned"], true);
    assert_eq!(next["tickets"][0]["stage"], "underway");
    assert_eq!(next["title"], "The epic");
    let backlog = &slots[2]["units"][0];
    assert_eq!(backlog["pin"], json!({"issue": 432}));
    assert_eq!(backlog["urgent"], true);
    assert_eq!(backlog["tickets"][0]["chosen"], false);
    assert_eq!(b["live"]["number"], 1);
    assert_eq!(b["basis"], queue::release::basis(&board));
    assert_eq!(board.backlog[0].tickets[0].stage, Stage::Open);
}

#[test]
fn a_part_or_an_epics_issue_moves_the_epic() {
    let view = view();
    assert_eq!(obeya::unit_of(&view, &Pin::Issue(406)), Pin::Epic(405));
    assert_eq!(obeya::unit_of(&view, &Pin::Issue(405)), Pin::Epic(405));
    assert_eq!(obeya::unit_of(&view, &Pin::Issue(431)), Pin::Issue(431));
    assert_eq!(obeya::unit_of(&view, &Pin::Epic(405)), Pin::Epic(405));
}

#[test]
fn a_filing_is_checked_before_anything_is_filed() {
    let ok = json!({"draft": "d-1", "kind": "idea", "title": "T", "body": "B",
                    "epic": 405, "subs": [{"title": "S", "body": "SB"}]});
    let f = obeya::filing(&ok).unwrap();
    assert_eq!(f.epic, Some(405));
    assert_eq!(f.subs, vec![("S".to_owned(), "SB".to_owned())]);
    assert!(!f.problem);

    let refused = |mut v: Value, key: &str, val: Value| {
        v[key] = val;
        obeya::filing(&v).unwrap_err()
    };
    assert_eq!(
        refused(ok.clone(), "kind", json!("problem")),
        "A problem is filed as one ticket, with no sub-tickets."
    );
    assert_eq!(
        refused(ok.clone(), "draft", json!("a b")),
        "The draft is not a draft id."
    );
    assert_eq!(
        refused(ok.clone(), "draft", json!("x".repeat(49))),
        "The draft is not a draft id."
    );
    assert_eq!(
        refused(ok.clone(), "kind", json!("wish")),
        "A ticket is an idea or a problem."
    );
    assert_eq!(
        refused(ok.clone(), "epic", json!("405")),
        "The epic is not a ticket number."
    );
    let many: Vec<Value> = (0..11).map(|_| json!({"title": "S", "body": ""})).collect();
    assert_eq!(
        refused(ok.clone(), "subs", json!(many)),
        "At most 10 sub-tickets are filed at once."
    );
    assert_eq!(
        refused(ok, "subs", json!([{"title": "S"}])),
        "Each sub-ticket needs a title and a text."
    );
    let problem = json!({"draft": "d", "kind": "problem", "title": "T", "body": "B"});
    assert!(obeya::filing(&problem).unwrap().problem);
}

#[test]
fn sub_tickets_into_an_epic_join_its_parts_and_a_new_idea_gets_a_parent() {
    let filing = |epic: Value, subs: usize| {
        let subs: Vec<Value> = (0..subs)
            .map(|_| json!({"title": "S", "body": "B"}))
            .collect();
        obeya::filing(
            &json!({"draft": "d", "kind": "idea", "title": "T", "body": "B",
            "epic": epic, "subs": subs}),
        )
        .unwrap()
    };
    let into = filing(json!(405), 2);
    assert!(obeya::joins_epic(&into));
    assert_eq!(
        obeya::sub_links(into.epic, true, &[43, 44]),
        [(405, 43), (405, 44)]
    );
    // One ticket into an epic is one sub-issue of it.
    let one = filing(json!(405), 0);
    assert!(!obeya::joins_epic(&one));
    assert_eq!(obeya::sub_links(one.epic, false, &[42]), [(405, 42)]);
    // A new idea with sub-tickets is a parent with its sub-issues.
    let new = filing(Value::Null, 2);
    assert!(!obeya::joins_epic(&new));
    assert_eq!(
        obeya::sub_links(new.epic, false, &[42, 43, 44]),
        [(42, 43), (42, 44)]
    );
    assert!(obeya::sub_links(None, false, &[42]).is_empty());
    assert!(obeya::sub_links(None, false, &[]).is_empty());
}

#[test]
fn an_epics_address_is_its_new_parts_neighbour() {
    assert_eq!(
        obeya::sibling_url("https://tracker.example/a/b/issues/43", 405),
        "https://tracker.example/a/b/issues/405"
    );
}

#[test]
fn obeyas_drafts_are_kept_apart_from_the_wizards() {
    assert_eq!(obeya::draft_id("d1", None), "obeya-p-d1");
    assert_eq!(obeya::draft_id("d1", Some(3)), "obeya-s3-d1");
    assert!(obeya::draft_id(&"x".repeat(48), Some(10)).len() <= 64);
    // A draft whose id looks like another's part files apart from it.
    assert_ne!(obeya::draft_id("a-1", None), obeya::draft_id("a", Some(1)));
    assert_ne!(
        obeya::draft_id("1-a", Some(1)),
        obeya::draft_id("a", Some(11))
    );
    assert_ne!(obeya::draft_id("s1-a", None), obeya::draft_id("a", Some(1)));
}

#[test]
fn a_refused_token_is_told_from_any_other_failure() {
    assert!(obeya::sign_in_refused(
        "GitHub answered 401 to the comment on #431"
    ));
    assert!(obeya::sign_in_refused(
        "the milestone of #431: GitHub answered 401 to the milestone of #431"
    ));
    assert!(!obeya::sign_in_refused(
        "GitHub answered 403 to the comment on #431"
    ));
    assert!(!obeya::sign_in_refused("GitHub answered 4010 to it"));
    assert!(!obeya::sign_in_refused("the connection was refused"));
}

#[test]
fn a_release_tracker_is_named_by_a_version_and_lists_its_parts() {
    let tracker = json!({"title": "Release v0.10.0: exports",
                         "body": "## Parts\n\n1. [ ] #431 Export\n\n## Done when\n"});
    assert!(obeya::release_tracker(&tracker));
    let no_parts = json!({"title": "Release v0.10.0", "body": "What ships."});
    assert!(!obeya::release_tracker(&no_parts));
    let no_version = json!({"title": "The vision of v1", "body": "## Parts\n- #1"});
    assert!(!obeya::release_tracker(&no_version));
    let open = BTreeMap::from([(9, tracker), (10, no_parts)]);
    assert_eq!(obeya::not_placed(&open), BTreeSet::from([9]));
}

#[test]
fn an_issue_in_the_projects_own_milestone_is_not_placed() {
    let mut own = issue(7, &[], vec![]);
    own["milestone"] = json!({"number": 3, "title": "Q4 goals", "state": "OPEN"});
    let mut ours = issue(8, &[], vec![]);
    ours["milestone"] = json!({"number": 4, "title": title(0, 10), "state": "OPEN"});
    let mut closed = issue(9, &[], vec![]);
    closed["milestone"] = json!({"number": 5, "title": "Old goals", "state": "CLOSED"});
    let none = issue(10, &[], vec![]);
    assert!(obeya::in_own_milestone(&own));
    assert!(!obeya::in_own_milestone(&ours));
    assert!(!obeya::in_own_milestone(&closed));
    assert!(!obeya::in_own_milestone(&none));
    let open = BTreeMap::from([(7, own), (8, ours), (9, closed), (10, none)]);
    assert_eq!(obeya::not_placed(&open), BTreeSet::from([7]));
}
