use std::collections::BTreeMap;

use queue::{Epic, Item, State, Unnamed, View};
use serde_json::{Value, json};
use workshop::fields::{self, Org};
use workshop::github::Gh;

use testing::fake_github;

const PEM: &str = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
const REPO: &str = "acme/acme-web";

fn options_data(priority: bool) -> Value {
    let mut fields = vec![json!({"__typename": "IssueFieldDate"})];
    if priority {
        fields.push(
            json!({"__typename": "IssueFieldSingleSelect", "id": "F_pri", "name": "Priority",
            "options": [{"id": "O_u", "name": "Urgent"}, {"id": "O_h", "name": "High"},
                        {"id": "O_m", "name": "Medium"}, {"id": "O_l", "name": "Low"}]}),
        );
    }
    fields.push(
        json!({"__typename": "IssueFieldSingleSelect", "id": "F_eff", "name": "Effort",
        "options": [{"id": "E_h", "name": "High"}]}),
    );
    json!({"repository": {
        "issueTypes": {"nodes": [{"id": "T_task", "name": "Task"}, {"id": "T_bug", "name": "Bug"},
                                 {"id": "T_feat", "name": "Feature"}]},
        "owner": {"issueFields": {"nodes": fields}}}})
}

fn actor(kind: &str) -> Value {
    match kind {
        "bot" => json!({"__typename": "Bot", "login": "acme-app"}),
        _ => json!({"__typename": "User", "login": "acme-owner"}),
    }
}

/// A node of the fields query.
fn node(n: u64, title: &str) -> Value {
    json!({"__typename": "Issue", "id": format!("I_{n}"), "number": n, "title": title,
        "labels": {"nodes": []}, "issueType": null, "issueFieldValues": {"nodes": []},
        "blockedBy": {"nodes": []}, "timelineItems": {"nodes": []}})
}

fn item(n: u64, state: State) -> Item {
    Item {
        issue: n,
        title: String::new(),
        state,
    }
}

/// Epic 1 with parts 2 (running) and 3 (waits on 2); loose 5 can start, 6
/// needs approval.
fn view() -> View {
    View {
        epics: BTreeMap::from([(
            1,
            Epic {
                epic: 1,
                title: "Checkout".into(),
                parts: vec![item(2, State::Running), item(3, State::Waits(vec![2]))],
            },
        )]),
        loose: BTreeMap::from([
            (5, item(5, State::CanStart)),
            (6, item(6, State::NeedsApproval)),
        ]),
    }
}

// --- org ---

#[test]
fn the_org_s_types_and_priority_options_are_read() {
    let org = fields::org(&options_data(true));
    assert_eq!(org.options.types, ["Bug", "Feature", "Task"]);
    assert_eq!(
        org.options.priorities.as_deref(),
        Some(&["High", "Low", "Medium", "Urgent"].map(String::from)[..])
    );
    let (id, options) = org.priority.unwrap();
    assert_eq!(id, "F_pri");
    assert_eq!(options["Medium"], "O_m");
    assert_eq!(org.types["Bug"], "T_bug");
}

#[test]
fn no_priority_field_is_none_and_a_personal_repo_has_nothing() {
    let org = fields::org(&options_data(false));
    assert_eq!(org.options.priorities, None);
    assert_eq!(org.priority, None);
    let personal = fields::org(&json!({"repository": {"issueTypes": {"nodes": []}, "owner": {}}}));
    assert_eq!(personal, Org::default());
}

#[test]
fn a_priority_field_that_is_not_a_choice_is_none() {
    let data = json!({"repository": {"issueTypes": {"nodes": []},
        "owner": {"issueFields": {"nodes": [{"__typename": "IssueFieldText", "id": "X", "name": "Priority"}]}}}});
    assert_eq!(fields::org(&data).priority, None);
}

// --- now ---

#[test]
fn a_type_a_person_set_is_theirs_and_the_app_s_is_not() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Task"});
    i["timelineItems"] = json!({"nodes": [
        {"__typename": "IssueTypeAddedEvent", "actor": actor("bot")},
        {"__typename": "IssueTypeChangedEvent", "actor": actor("person")}]});
    let f = fields::now(&i);
    assert_eq!(f.issue_type.as_deref(), Some("Task"));
    assert!(f.type_by_person);

    i["timelineItems"] = json!({"nodes": [
        {"__typename": "IssueTypeAddedEvent", "actor": actor("person")},
        {"__typename": "IssueTypeChangedEvent", "actor": actor("bot")}]});
    assert!(!fields::now(&i).type_by_person);
}

#[test]
fn a_value_with_no_event_seen_counts_as_a_person_s() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Task"});
    assert!(fields::now(&i).type_by_person, "kept, not overwritten");
    assert!(
        !fields::now(&node(5, "fix: x")).type_by_person,
        "nothing set is the App's to set"
    );
}

#[test]
fn the_priority_is_read_from_its_own_field_only() {
    let mut i = node(5, "x");
    i["issueFieldValues"] = json!({"nodes": [
        {"__typename": "IssueFieldSingleSelectValue", "name": "High", "field": {"name": "Effort"}},
        {"__typename": "IssueFieldSingleSelectValue", "name": "Low", "field": {"name": "Priority"}}]});
    i["timelineItems"] = json!({"nodes": [
        {"__typename": "IssueFieldAddedEvent", "actor": actor("bot"), "issueField": {"name": "Priority"}},
        {"__typename": "IssueFieldChangedEvent", "actor": actor("person"), "issueField": {"name": "Effort"}}]});
    i["blockedBy"] = json!({"nodes": [{"number": 2}, {"number": 9}]});
    let f = fields::now(&i);
    assert_eq!(f.priority.as_deref(), Some("Low"));
    assert!(
        !f.priority_by_person,
        "a person's Effort is not their Priority"
    );
    assert_eq!(f.blocked_by, [2, 9]);
}

#[test]
fn a_person_who_clears_the_app_s_type_or_priority_is_not_overruled() {
    let org = fields::org(&options_data(true));
    let mut i = node(5, "fix: header");
    i["timelineItems"] = json!({"nodes": [
        {"__typename": "IssueTypeAddedEvent", "actor": actor("bot")},
        {"__typename": "IssueFieldAddedEvent", "actor": actor("bot"), "issueField": {"name": "Priority"}},
        {"__typename": "IssueTypeRemovedEvent", "actor": actor("person")},
        {"__typename": "IssueFieldRemovedEvent", "actor": actor("person"), "issueField": {"name": "Priority"}}]});
    let f = fields::now(&i);
    assert_eq!(
        (f.issue_type.as_deref(), f.priority.as_deref()),
        (None, None)
    );
    assert!(f.type_by_person && f.priority_by_person, "{f:?}");
    let plan = fields::plan(&[i], &view(), &[], &org);
    assert!(
        plan.is_empty(),
        "the App wrote back a person's removal: {plan:?}"
    );
}

// --- place ---

#[test]
fn a_part_waits_on_the_part_before_it() {
    let p = fields::place(3, &[], &view(), &[]);
    assert_eq!(p.waits_on, [2]);
    assert!(p.in_order);
    assert!(!p.is_epic);
}

#[test]
fn next_is_high_approval_pending_is_outside_the_order() {
    let v = view();
    assert!(fields::place(5, &[], &v, &[5]).next);
    assert!(fields::place(5, &[], &v, &[]).in_order);
    assert!(!fields::place(6, &[], &v, &[]).in_order);
    assert!(fields::place(6, &["tehas:urgent"], &v, &[]).urgent);
    let epic = fields::place(1, &[], &v, &[]);
    assert!(epic.is_epic && epic.in_order && epic.waits_on.is_empty());
}

#[test]
fn a_hold_on_no_named_blocker_writes_what_an_empty_wait_writes() {
    // A marker that does not read changes no field: it stands in the order
    // as a wait on nothing named does, not as an issue needing approval.
    let org = fields::org(&options_data(true));
    let plan_of = |state: State| {
        let mut v = view();
        v.loose.insert(7, item(7, state));
        fields::plan(&[node(7, "feat: held")], &v, &[], &org)
    };
    let unreadable = plan_of(State::Unreadable);
    assert_eq!(unreadable, plan_of(State::Waits(vec![])));
    // Nor does a hold that names no blocker, whatever the reason.
    for why in [Unnamed::NoMarker, Unnamed::Edited, Unnamed::InBody] {
        assert_eq!(plan_of(State::Unnamed(why)), unreadable, "{why:?}");
    }
    assert_eq!(unreadable[0].changes.priority.as_deref(), Some("Medium"));
    let mut v = view();
    v.loose.insert(7, item(7, State::Unreadable));
    let p = fields::place(7, &[], &v, &[]);
    assert!(p.in_order && p.waits_on.is_empty());
}

// --- plan ---

#[test]
fn the_plan_types_ranks_and_links_what_the_queue_knows() {
    let org = fields::org(&options_data(true));
    let mut part = node(3, "feat: payment step");
    part["blockedBy"] = json!({"nodes": [{"number": 2}]});
    let mut by_hand = node(6, "fix: footer");
    by_hand["issueType"] = json!({"name": "Feature"});
    by_hand["issueFieldValues"] = json!({"nodes": [
        {"__typename": "IssueFieldSingleSelectValue", "name": "Low", "field": {"name": "Priority"}}]});
    let issues = vec![
        node(1, "Checkout"),
        node(2, "feat: cart"),
        part,
        node(5, "fix: header"),
        by_hand,
        node(99, "not in the queue"),
    ];
    let plan = fields::plan(&issues, &view(), &[5], &org);
    let got: BTreeMap<u64, _> = plan.iter().map(|w| (w.issue, w)).collect();
    assert!(!got.contains_key(&99), "{plan:?}");
    assert!(!got.contains_key(&6), "a person's type and priority stand");
    // No Epic type in the organisation: an epic is a Feature.
    assert_eq!(got[&1].changes.issue_type.as_deref(), Some("Feature"));
    assert_eq!(got[&2].changes.priority.as_deref(), Some("Medium"));
    assert_eq!(got[&3].changes.add_blocked_by, Vec::<u64>::new());
    assert_eq!(got[&5].changes.issue_type.as_deref(), Some("Bug"));
    assert_eq!(got[&5].changes.priority.as_deref(), Some("High"));
    assert_eq!(got[&5].id, "I_5");
}

#[test]
fn a_link_names_the_blocking_issue_s_id() {
    let org = Org::default();
    let issues = vec![node(2, "x"), node(3, "x")];
    let plan = fields::plan(&issues, &view(), &[], &org);
    assert_eq!(plan.len(), 1, "{plan:?}");
    assert_eq!(plan[0].issue, 3);
    assert_eq!(plan[0].changes.add_blocked_by, [2]);
    assert_eq!(plan[0].blocking, ["I_2"]);
}

#[test]
fn a_blocker_this_read_did_not_see_is_not_linked() {
    let plan = fields::plan(&[node(3, "x")], &view(), &[], &Org::default());
    assert!(plan.is_empty(), "{plan:?}");
}

// --- keep, against the fake ---

fn page(nodes: Vec<Value>) -> Value {
    json!({"data": {"repository": {"issues": {
        "pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": nodes}}}})
}

fn gh(fake: &fake_github::Fake) -> Gh {
    Gh::new(github_app::App {
        id: 12345,
        pem: PEM.to_owned(),
    })
    .with_api(&fake.url)
}

#[tokio::test]
async fn keep_writes_the_changes_as_the_app() {
    let fake = fake_github::start(fake_github::Script {
        options: options_data(true),
        fields: vec![page(vec![node(2, "feat: cart"), node(3, "chore: y")])],
        ..Default::default()
    });
    let r = fields::keep(&gh(&fake), REPO, &view(), &[]).await.unwrap();
    assert_eq!(r.written, [2, 3]);
    assert!(!r.no_priority);
    assert_eq!(
        fake.mutations(),
        vec![
            (
                "updateIssueIssueType".to_owned(),
                json!({"issue": "I_2", "type": "T_feat"})
            ),
            (
                "setIssueFieldValue".to_owned(),
                json!({"issue": "I_2", "field": "F_pri", "option": "O_m"})
            ),
            (
                "updateIssueIssueType".to_owned(),
                json!({"issue": "I_3", "type": "T_task"})
            ),
            (
                "setIssueFieldValue".to_owned(),
                json!({"issue": "I_3", "field": "F_pri", "option": "O_m"})
            ),
            (
                "addBlockedBy".to_owned(),
                json!({"issue": "I_3", "blocking": "I_2"})
            ),
        ]
    );
}

#[tokio::test]
async fn keep_without_a_priority_field_writes_no_priority() {
    let fake = fake_github::start(fake_github::Script {
        options: options_data(false),
        fields: vec![page(vec![node(5, "fix: x")])],
        ..Default::default()
    });
    let r = fields::keep(&gh(&fake), REPO, &view(), &[5]).await.unwrap();
    assert!(r.no_priority);
    assert_eq!(
        fake.mutations(),
        vec![(
            "updateIssueIssueType".to_owned(),
            json!({"issue": "I_5", "type": "T_bug"})
        )]
    );
}

#[tokio::test]
async fn a_ticket_in_step_writes_nothing() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Bug"});
    i["issueFieldValues"] = json!({"nodes": [
        {"__typename": "IssueFieldSingleSelectValue", "name": "Medium", "field": {"name": "Priority"}}]});
    let fake = fake_github::start(fake_github::Script {
        options: options_data(true),
        fields: vec![page(vec![i])],
        ..Default::default()
    });
    let r = fields::keep(&gh(&fake), REPO, &view(), &[]).await.unwrap();
    assert!(r.written.is_empty(), "{r:?}");
    assert!(fake.mutations().is_empty());
}

#[tokio::test]
async fn a_refused_write_is_an_error() {
    let fake = fake_github::start(fake_github::Script {
        options: options_data(true),
        fields: vec![page(vec![node(5, "fix: x")])],
        refuse_mutation: Some("setIssueFieldValue".into()),
        ..Default::default()
    });
    let err = fields::keep(&gh(&fake), REPO, &view(), &[])
        .await
        .unwrap_err();
    assert!(err.contains("priority of #5"), "{err}");
    assert!(err.contains("not allowed"), "{err}");
    assert!(!err.contains(fake_github::TOKEN), "{err}");
}

#[tokio::test]
async fn a_repo_that_is_not_owner_name_asks_nothing() {
    let fake = fake_github::start(fake_github::Script::default());
    assert!(
        fields::keep(&gh(&fake), "acme", &view(), &[])
            .await
            .is_err()
    );
    assert!(fake.requests().is_empty(), "{:?}", fake.requests());
}
