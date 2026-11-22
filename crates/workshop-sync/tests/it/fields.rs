use std::collections::BTreeMap;

use queue::fields::Refused;
use queue::{Epic, Item, State, Unnamed, View};
use serde_json::{Value, json};
use workshop_sync::fields::{self, Org};
use workshop_sync::github::Gh;

use testing::fake_github;

const PEM: &str = include_str!("../../../github-client/tests/fixtures/test-app-key.pem");
const REPO: &str = "acme/acme-web";
/// The App's login, as GraphQL names it.
const APP: &str = "acme-app";
const RULES: fields::Rules<'static> = fields::Rules {
    login: APP,
    retract: true,
};

/// The options query's `data`: three issue types and, when `priority`, a
/// Priority field of the kind industry once wrote to.
fn options_data(priority: bool) -> Value {
    let mut fields = vec![json!({"__typename": "IssueFieldDate"})];
    if priority {
        fields.push(
            json!({"__typename": "IssueFieldSingleSelect", "id": "F_pri", "name": "Priority",
            "options": [{"id": "O_u", "name": "Urgent"}, {"id": "O_h", "name": "High"},
                        {"id": "O_m", "name": "Medium"}, {"id": "O_l", "name": "Low"}]}),
        );
    }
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
        "issueType": null, "blockedBy": {"totalCount": 0, "nodes": []}, "timelineItems": {"nodes": []}})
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
        releases: BTreeMap::new(),
        working: Default::default(),
        refreshing: Default::default(),
    }
}

// --- org ---

#[test]
fn the_org_s_types_are_read() {
    let org = fields::org(&options_data(true));
    assert_eq!(org.options.types, ["Bug", "Feature", "Task"]);
    assert_eq!(org.types["Bug"], "T_bug");
}

#[test]
fn a_personal_repo_has_no_types() {
    let personal = fields::org(&json!({"repository": {"issueTypes": {"nodes": []}, "owner": {}}}));
    assert_eq!(personal, Org::default());
}

// --- now ---

#[test]
fn a_type_a_person_set_is_theirs_and_the_app_s_is_not() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Task"});
    i["timelineItems"] = json!({"nodes": [
        {"__typename": "IssueTypeAddedEvent", "actor": actor("bot")},
        {"__typename": "IssueTypeChangedEvent", "actor": actor("person")}]});
    let f = fields::now(&i, REPO, APP);
    assert_eq!(f.issue_type.as_deref(), Some("Task"));
    assert!(f.type_by_person);

    i["timelineItems"] = json!({"nodes": [
        {"__typename": "IssueTypeAddedEvent", "actor": actor("person")},
        {"__typename": "IssueTypeChangedEvent", "actor": actor("bot")}]});
    assert!(!fields::now(&i, REPO, APP).type_by_person);
}

#[test]
fn a_value_with_no_event_seen_counts_as_a_person_s() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Task"});
    assert!(
        fields::now(&i, REPO, APP).type_by_person,
        "kept, not overwritten"
    );
    assert!(
        !fields::now(&node(5, "fix: x"), REPO, APP).type_by_person,
        "nothing set is the App's to set"
    );
}

fn link(n: u64, state: &str, repo: &str) -> Value {
    json!({"number": n, "state": state, "repository": {"nameWithOwner": repo}})
}

#[test]
fn the_blocked_by_links_are_read() {
    // Through queue::blocked, the one reader of links: every link of this
    // repository, a closed one too, and none of another.
    let mut i = node(5, "x");
    i["blockedBy"] = json!({"totalCount": 3, "nodes": [
        link(9, "OPEN", REPO), link(2, "CLOSED", REPO), link(4, "OPEN", "acme/api")]});
    let numbers: Vec<u64> = fields::now(&i, REPO, APP)
        .blocked_by
        .iter()
        .map(|l| l.number)
        .collect();
    assert_eq!(numbers, [2, 9]);
}

#[test]
fn a_link_already_there_is_not_written_again_even_to_a_closed_issue() {
    let mut v = view();
    v.loose.insert(8, item(8, State::Waits(vec![2, 5])));
    let mut i = node(8, "x");
    i["blockedBy"] = json!({"totalCount": 1, "nodes": [link(2, "CLOSED", REPO)]});
    let issues = vec![node(2, "x"), node(5, "x"), i];
    let plan = fields::plan(&issues, REPO, &v, &Org::default(), RULES, &Value::Null);
    let w = plan.iter().find(|w| w.issue == 8).expect("a write for #8");
    assert_eq!(w.changes.add_blocked_by, [5]);
}

#[test]
fn a_person_who_clears_the_app_s_type_is_not_overruled() {
    let org = fields::org(&options_data(true));
    let mut i = node(5, "fix: header");
    i["timelineItems"] = json!({"nodes": [
        {"__typename": "IssueTypeAddedEvent", "actor": actor("bot")},
        {"__typename": "IssueTypeRemovedEvent", "actor": actor("person")}]});
    let f = fields::now(&i, REPO, APP);
    assert_eq!(f.issue_type, None);
    assert!(f.type_by_person, "{f:?}");
    let plan = fields::plan(&[i], REPO, &view(), &org, RULES, &Value::Null);
    assert!(
        plan.is_empty(),
        "the App wrote back a person's removal: {plan:?}"
    );
}

// --- place ---

#[test]
fn a_part_waits_only_on_what_holds_it_not_on_the_part_before_it() {
    // #3 waits on #2 as the queue reads it: a marker or a link names it.
    let p = fields::place(3, &view(), None);
    assert_eq!(p.waits_on, [2]);
    assert!(!p.is_epic);
    // A part after another that nothing names waits on nothing.
    let mut v = view();
    v.epics.get_mut(&1).unwrap().parts[1].state = State::CanStart;
    assert!(fields::place(3, &v, None).waits_on.is_empty());
}

#[test]
fn an_epic_waits_on_nothing() {
    let epic = fields::place(1, &view(), None);
    assert!(epic.is_epic && epic.waits_on.is_empty());
}

#[test]
fn a_hold_on_no_named_blocker_writes_what_an_empty_wait_writes() {
    // A marker that does not read changes no field: it stands as a wait on
    // nothing named does.
    let org = fields::org(&options_data(true));
    let plan_of = |state: State| {
        let mut v = view();
        v.loose.insert(7, item(7, state));
        fields::plan(
            &[node(7, "feat: held")],
            REPO,
            &v,
            &org,
            RULES,
            &Value::Null,
        )
    };
    let unreadable = plan_of(State::Unreadable);
    assert_eq!(unreadable, plan_of(State::Waits(vec![])));
    // Nor does a hold that names no blocker, whatever the reason.
    for why in [
        Unnamed::NoMarker,
        Unnamed::Edited,
        Unnamed::InBody,
        Unnamed::Linked,
    ] {
        assert_eq!(plan_of(State::Unnamed(why)), unreadable, "{why:?}");
    }
    assert_eq!(unreadable[0].changes.issue_type.as_deref(), Some("Feature"));
    let mut v = view();
    v.loose.insert(7, item(7, State::Unreadable));
    assert!(fields::place(7, &v, None).waits_on.is_empty());
}

// --- plan ---

#[test]
fn the_plan_types_and_links_what_the_queue_knows() {
    let org = fields::org(&options_data(true));
    let mut part = node(3, "feat: payment step");
    part["blockedBy"] = json!({"totalCount": 1, "nodes": [link(2, "OPEN", REPO)]});
    let mut by_hand = node(6, "fix: footer");
    by_hand["issueType"] = json!({"name": "Feature"});
    let issues = vec![
        node(1, "Checkout"),
        node(2, "feat: cart"),
        part,
        node(5, "fix: header"),
        by_hand,
        node(99, "not in the queue"),
    ];
    let plan = fields::plan(&issues, REPO, &view(), &org, RULES, &Value::Null);
    let got: BTreeMap<u64, _> = plan.iter().map(|w| (w.issue, w)).collect();
    assert!(!got.contains_key(&99), "{plan:?}");
    assert!(!got.contains_key(&6), "a person's type stands");
    // No Epic type in the organisation: an epic is a Feature.
    assert_eq!(got[&1].changes.issue_type.as_deref(), Some("Feature"));
    assert_eq!(got[&2].changes.issue_type.as_deref(), Some("Feature"));
    assert_eq!(got[&3].changes.issue_type.as_deref(), Some("Feature"));
    assert_eq!(got[&3].changes.add_blocked_by, Vec::<u64>::new());
    assert_eq!(got[&5].changes.issue_type.as_deref(), Some("Bug"));
    assert_eq!(got[&5].id, "I_5");
}

#[test]
fn a_link_names_the_blocking_issue_s_id() {
    let org = Org::default();
    let issues = vec![node(2, "x"), node(3, "x")];
    let plan = fields::plan(&issues, REPO, &view(), &org, RULES, &Value::Null);
    assert_eq!(plan.len(), 1, "{plan:?}");
    assert_eq!(plan[0].issue, 3);
    assert_eq!(plan[0].changes.add_blocked_by, [2]);
    assert_eq!(plan[0].blocking, ["I_2"]);
}

#[test]
fn a_blocker_this_read_did_not_see_is_not_linked() {
    let plan = fields::plan(
        &[node(3, "x")],
        REPO,
        &view(),
        &Org::default(),
        RULES,
        &Value::Null,
    );
    assert!(plan.is_empty(), "{plan:?}");
}

// --- keep, against the fake ---

fn page(nodes: Vec<Value>) -> Value {
    json!({"data": {"repository": {"issues": {
        "pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": nodes}}}})
}

fn gh(fake: &fake_github::Fake) -> Gh {
    Gh::new(github_client::app::App {
        id: 12345,
        pem: PEM.to_owned(),
    })
    .with_api(&fake.url)
}

const NOW: i64 = 1_800_000_000;

async fn keep(fake: &fake_github::Fake) -> Result<fields::Report, String> {
    fields::keep(
        &gh(fake),
        REPO,
        &view(),
        RULES,
        &mut Refused::default(),
        NOW,
    )
    .await
}

#[tokio::test]
async fn keep_writes_the_changes_as_the_app() {
    let fake = fake_github::start(fake_github::Script {
        options: options_data(true),
        fields: vec![page(vec![node(2, "feat: cart"), node(3, "chore: y")])],
        ..Default::default()
    });
    let r = keep(&fake).await.unwrap();
    assert_eq!(r.written, [2, 3]);
    assert_eq!(
        fake.mutations(),
        vec![
            (
                "updateIssueIssueType".to_owned(),
                json!({"issue": "I_2", "type": "T_feat"})
            ),
            (
                "updateIssueIssueType".to_owned(),
                json!({"issue": "I_3", "type": "T_task"})
            ),
            (
                "addBlockedBy".to_owned(),
                json!({"issue": "I_3", "blocking": "I_2"})
            ),
        ]
    );
}

/// The start order is the one signal of order the factory gets (#822): an
/// organisation with a Priority field gets no write to it.
#[tokio::test]
async fn keep_writes_no_priority_even_where_the_field_exists() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Bug"});
    let fake = fake_github::start(fake_github::Script {
        options: options_data(true),
        fields: vec![page(vec![i, node(6, "fix: y")])],
        ..Default::default()
    });
    let r = keep(&fake).await.unwrap();
    assert_eq!(r.written, [6]);
    assert_eq!(
        fake.mutations(),
        vec![(
            "updateIssueIssueType".to_owned(),
            json!({"issue": "I_6", "type": "T_bug"})
        )]
    );
}

#[tokio::test]
async fn a_ticket_in_step_writes_nothing() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Bug"});
    let fake = fake_github::start(fake_github::Script {
        options: options_data(true),
        fields: vec![page(vec![i])],
        ..Default::default()
    });
    let r = keep(&fake).await.unwrap();
    assert!(r.written.is_empty(), "{r:?}");
    assert!(fake.mutations().is_empty());
}

#[tokio::test]
async fn a_refused_write_is_an_error() {
    let fake = fake_github::start(fake_github::Script {
        options: options_data(true),
        fields: vec![page(vec![node(5, "fix: x")])],
        refuse_mutation: Some("updateIssueIssueType".into()),
        ..Default::default()
    });
    let err = keep(&fake).await.unwrap_err();
    assert!(err.contains("type of #5"), "{err}");
    assert!(err.contains("not allowed"), "{err}");
    assert!(!err.contains(fake_github::TOKEN), "{err}");
}

#[tokio::test]
async fn a_repo_that_is_not_owner_name_asks_nothing() {
    let fake = fake_github::start(fake_github::Script::default());
    let mut refused = Refused::default();
    assert!(
        fields::keep(&gh(&fake), "acme", &view(), RULES, &mut refused, NOW)
            .await
            .is_err()
    );
    assert!(fake.requests().is_empty(), "{:?}", fake.requests());
}

#[test]
fn a_write_costs_a_request_for_its_type_and_one_for_each_link() {
    let org = Org {
        types: BTreeMap::from([("Bug".to_owned(), "T_1".to_owned())]),
        ..Org::default()
    };
    let w = |t: Option<&str>, links: usize| fields::Write {
        issue: 1,
        id: "I_1".to_owned(),
        changes: queue::fields::Changes {
            issue_type: t.map(str::to_owned),
            add_blocked_by: (0..links as u64).collect(),
            ..Default::default()
        },
        blocking: (0..links).map(|i| format!("I_{i}")).collect(),
        unblocking: Vec::new(),
    };
    assert_eq!(fields::cost(&w(Some("Bug"), 2), &org), 3);
    // A type the organisation lacks is not written, so it costs nothing.
    assert_eq!(fields::cost(&w(Some("Task"), 0), &org), 0);
    assert_eq!(fields::cost(&w(None, 1), &org), 1);
}

// --- a link GitHub refuses for good ---

/// #3 waits on #2, and GitHub refuses the link: it would make a cycle.
fn cycle() -> fake_github::Fake {
    fake_github::start(fake_github::Script {
        options: options_data(false),
        fields: vec![page(vec![typed(2), typed(3)])],
        invalid_mutation: Some("addBlockedBy".into()),
        ..Default::default()
    })
}

/// A node already of the type its title gives, so only links are written.
fn typed(n: u64) -> Value {
    let mut i = node(n, "chore: x");
    i["issueType"] = json!({"name": "Task"});
    i["updatedAt"] = json!("2026-11-19T08:00:00Z");
    i
}

fn links(fake: &fake_github::Fake) -> usize {
    fake.mutations()
        .iter()
        .filter(|(f, _)| f == "addBlockedBy")
        .count()
}

#[tokio::test]
async fn a_refused_link_is_said_once_and_not_tried_again() {
    let fake = cycle();
    let mut refused = Refused::default();
    let r = fields::keep(&gh(&fake), REPO, &view(), RULES, &mut refused, NOW)
        .await
        .expect("a refusal for good does not fail the pass");
    assert_eq!(links(&fake), 1);
    assert!(r.written.is_empty(), "{r:?}");
    assert_eq!(r.refused.len(), 1, "{r:?}");
    assert!(r.refused[0].contains("#3"), "{r:?}");
    assert!(r.refused[0].contains("would create a cycle"), "{r:?}");
    assert!(!r.refused[0].contains(fake_github::TOKEN));
    for later in [120, 3600, 12 * 3600] {
        let r = fields::keep(&gh(&fake), REPO, &view(), RULES, &mut refused, NOW + later)
            .await
            .unwrap();
        assert!(r.refused.is_empty(), "said again: {r:?}");
    }
    assert_eq!(links(&fake), 1, "tried again: {:?}", fake.mutations());
    // After the hold it is tried once more.
    let after = NOW + queue::fields::REFUSED_HOLD_SECS;
    let r = fields::keep(&gh(&fake), REPO, &view(), RULES, &mut refused, after)
        .await
        .unwrap();
    assert_eq!(links(&fake), 2);
    assert_eq!(r.refused.len(), 1, "a refusal after the hold is news");
}

#[tokio::test]
async fn a_refused_link_is_tried_again_once_either_issue_changes() {
    let fake = cycle();
    let mut refused = Refused::default();
    fields::keep(&gh(&fake), REPO, &view(), RULES, &mut refused, NOW)
        .await
        .unwrap();
    // The blocker's links change: the cycle may be gone.
    let mut blocker = typed(2);
    blocker["blockedBy"] = json!({"totalCount": 1, "nodes": [link(9, "OPEN", REPO)]});
    fake.with(|s| fake_github::Script {
        fields: vec![page(vec![blocker, typed(3)])],
        ..s
    });
    fields::keep(&gh(&fake), REPO, &view(), RULES, &mut refused, NOW + 120)
        .await
        .unwrap();
    assert_eq!(links(&fake), 2);
    // The issue's text changes.
    let mut issue = typed(3);
    issue["updatedAt"] = json!("2026-11-19T09:00:00Z");
    fake.with(|s| fake_github::Script {
        fields: vec![page(vec![typed(2), issue])],
        ..s
    });
    fields::keep(&gh(&fake), REPO, &view(), RULES, &mut refused, NOW + 240)
        .await
        .unwrap();
    assert_eq!(links(&fake), 3);
}

#[tokio::test]
async fn a_failure_that_is_not_a_refusal_is_tried_again() {
    let fake = fake_github::start(fake_github::Script {
        options: options_data(false),
        fields: vec![page(vec![typed(2), typed(3)])],
        refuse_mutation: Some("addBlockedBy".into()),
        ..Default::default()
    });
    let mut refused = Refused::default();
    for at in [NOW, NOW + 120] {
        let err = fields::keep(&gh(&fake), REPO, &view(), RULES, &mut refused, at)
            .await
            .unwrap_err();
        assert!(err.contains("blocked by link of #3"), "{err}");
    }
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn a_held_link_costs_no_write_and_a_write_left_empty_goes() {
    let issues = vec![typed(2), typed(3)];
    let plan = fields::plan(&issues, REPO, &view(), &Org::default(), RULES, &Value::Null);
    assert_eq!(plan.len(), 1, "{plan:?}");
    let mut refused = Refused::default();
    let seen = fields::seen(&issues[1], &issues[0], REPO);
    refused.refused(3, 2, seen, NOW);
    let held = fields::held_back(plan.clone(), &issues, REPO, &refused, NOW + 60);
    assert!(held.is_empty(), "{held:?}");
    // Another factory's memory, or none, holds nothing back.
    let none = fields::held_back(plan.clone(), &issues, REPO, &Refused::default(), NOW);
    assert_eq!(none, plan);
}

#[test]
fn a_held_link_leaves_the_type_and_the_other_links() {
    let mut v = view();
    v.loose.insert(8, item(8, State::Waits(vec![2, 5])));
    let mut eight = node(8, "fix: y");
    eight["updatedAt"] = json!("2026-11-19T08:00:00Z");
    let issues = vec![typed(2), typed(5), eight];
    let org = fields::org(&options_data(false));
    let plan = fields::plan(&issues, REPO, &v, &org, RULES, &Value::Null);
    let mut refused = Refused::default();
    refused.refused(8, 2, fields::seen(&issues[2], &issues[0], REPO), NOW);
    let held = fields::held_back(plan, &issues, REPO, &refused, NOW);
    let w = held
        .iter()
        .find(|w| w.issue == 8)
        .expect("#8 still written");
    assert_eq!(w.changes.issue_type.as_deref(), Some("Bug"));
    assert_eq!(w.changes.add_blocked_by, [5]);
    assert_eq!(w.blocking, ["I_5"]);
}

fn field_node(n: u64, updated: &str, kind: Option<&str>, blockers: &[u64]) -> Value {
    json!({
        "number": n,
        "id": format!("I_{n}"),
        "title": format!("Issue {n}"),
        "updatedAt": updated,
        "issueType": kind.map(|k| json!({"name": k})),
        "blockedBy": {"totalCount": blockers.len(), "nodes": blockers.iter()
            .map(|b| json!({"number": b, "state": "OPEN", "repository": {"nameWithOwner": "acme/acme-web"}}))
            .collect::<Vec<_>>()},
        "timelineItems": {"nodes": []},
    })
}

#[test]
fn a_fields_read_holds_while_the_queue_s_later_read_shows_the_same_issues() {
    let t = "2027-01-15T08:00:00Z";
    let kept = json!([
        field_node(1, t, Some("Task"), &[]),
        field_node(2, t, None, &[1])
    ]);
    let synced = fields::digest(&[
        field_node(1, t, Some("Task"), &[]),
        field_node(2, t, None, &[1]),
    ]);
    assert!(fields::still(&kept, &synced, true));
    // The queue's read must be the later one.
    assert!(!fields::still(&kept, &synced, false));
    // A person changed an issue: its update time moved.
    let moved = fields::digest(&[
        field_node(1, "2027-01-15T08:01:00Z", Some("Task"), &[]),
        field_node(2, t, None, &[1]),
    ]);
    assert!(!fields::still(&kept, &moved, true));
    // A type or a link that differs, whatever the time says.
    let typed = fields::digest(&[
        field_node(1, t, Some("Bug"), &[]),
        field_node(2, t, None, &[1]),
    ]);
    assert!(!fields::still(&kept, &typed, true));
    let linked = fields::digest(&[
        field_node(1, t, Some("Task"), &[]),
        field_node(2, t, None, &[]),
    ]);
    assert!(!fields::still(&kept, &linked, true));
    // An issue opened or closed since.
    let more = fields::digest(&[
        field_node(1, t, Some("Task"), &[]),
        field_node(2, t, None, &[1]),
        field_node(3, t, None, &[]),
    ]);
    assert!(!fields::still(&kept, &more, true));
    let fewer = fields::digest(&[field_node(1, t, Some("Task"), &[])]);
    assert!(!fields::still(&kept, &fewer, true));
    // Without update times nothing vouches for the read.
    let mut bare = field_node(1, t, None, &[]);
    bare["updatedAt"] = Value::Null;
    let kept = json!([bare.clone()]);
    assert!(!fields::still(&kept, &fields::digest(&[bare]), true));
    assert!(!fields::still(&json!({}), &json!({}), true));
}

// --- only real dependencies are links ---

/// Epic 1 with parts 2 and 3, neither waiting on anything.
fn parallel() -> View {
    let mut v = view();
    v.epics.get_mut(&1).unwrap().parts = vec![item(2, State::CanStart), item(3, State::CanStart)];
    v
}

#[test]
fn no_chain_link_is_written_between_an_epic_s_parts() {
    let issues = vec![typed(1), typed(2), typed(3)];
    let plan = fields::plan(
        &issues,
        REPO,
        &parallel(),
        &Org::default(),
        RULES,
        &Value::Null,
    );
    assert!(
        plan.iter().all(|w| w.changes.add_blocked_by.is_empty()),
        "{plan:?}"
    );
}

/// #3 linked as blocked by #2, the link added by `actor` (none: no event).
fn linked_by(actor: Option<Value>) -> Value {
    let mut i = typed(3);
    i["blockedBy"] = json!({"totalCount": 1, "nodes": [link(2, "OPEN", REPO)]});
    if let Some(a) = actor {
        i["linkEvents"] = json!({"nodes": [
            {"__typename": "BlockedByAddedEvent", "actor": a,
             "blockingIssue": {"number": 2, "repository": {"nameWithOwner": REPO}}}]});
    }
    i
}

fn retracted(issue: Value, rules: fields::Rules<'_>, named: &Value) -> Vec<u64> {
    let plan = fields::plan(
        &[typed(2), issue],
        REPO,
        &view(),
        &Org::default(),
        rules,
        named,
    );
    plan.iter()
        .flat_map(|w| w.changes.remove_blocked_by.clone())
        .collect()
}

#[test]
fn an_app_link_no_marker_names_is_retracted() {
    let named = json!({"3": []});
    let plan = fields::plan(
        &[typed(2), linked_by(Some(actor("bot")))],
        REPO,
        &view(),
        &Org::default(),
        RULES,
        &named,
    );
    assert_eq!(plan.len(), 1, "{plan:?}");
    assert_eq!(plan[0].changes.remove_blocked_by, [2]);
    assert_eq!(plan[0].unblocking, ["I_2"]);
    assert!(plan[0].changes.add_blocked_by.is_empty(), "not added back");
    // The App's login as REST gives it is the same account.
    let rest = fields::Rules {
        login: "acme-app[bot]",
        ..RULES
    };
    assert_eq!(retracted(linked_by(Some(actor("bot"))), rest, &named), [2]);
}

#[test]
fn only_app_links_are_ever_removed() {
    let named = json!({"3": []});
    // A person's link, a link whose author the read did not see, and one
    // another bot added all stand.
    let other_bot = json!({"__typename": "Bot", "login": "renovate"});
    for issue in [
        linked_by(Some(actor("person"))),
        linked_by(None),
        linked_by(Some(other_bot)),
    ] {
        assert!(
            retracted(issue.clone(), RULES, &named).is_empty(),
            "{issue}"
        );
    }
    // A person who removed the App's link and added it again owns it.
    let mut again = linked_by(Some(actor("bot")));
    again["linkEvents"]["nodes"].as_array_mut().unwrap().push(
        json!({"__typename": "BlockedByAddedEvent", "actor": actor("person"),
            "blockingIssue": {"number": 2, "repository": {"nameWithOwner": REPO}}}),
    );
    assert!(retracted(again, RULES, &named).is_empty());
}

#[test]
fn an_app_link_stands_while_anything_names_it_or_nothing_is_known() {
    let app = || linked_by(Some(actor("bot")));
    // A marker still names it.
    assert!(retracted(app(), RULES, &json!({"3": [2]})).is_empty());
    // Its markers do not read, or the queue's read said nothing of it.
    assert!(retracted(app(), RULES, &json!({"3": null})).is_empty());
    assert!(retracted(app(), RULES, &json!({})).is_empty());
    assert!(retracted(app(), RULES, &Value::Null).is_empty());
    // The setting is off.
    let off = fields::Rules {
        retract: false,
        ..RULES
    };
    assert!(retracted(app(), off, &json!({"3": []})).is_empty());
}

#[test]
fn a_cycle_closing_add_is_refused_and_kept_to_be_said() {
    // #2 is linked as blocked by #3; #3 waits on #2 as the queue reads it.
    let mut two = typed(2);
    two["blockedBy"] = json!({"totalCount": 1, "nodes": [link(3, "OPEN", REPO)]});
    let plan = fields::plan(
        &[two, typed(3)],
        REPO,
        &view(),
        &Org::default(),
        RULES,
        &Value::Null,
    );
    let w = plan
        .iter()
        .find(|w| w.issue == 3)
        .expect("#3 says its cycle");
    assert!(w.changes.add_blocked_by.is_empty(), "{w:?}");
    assert_eq!(w.changes.cycles, [vec![3, 2, 3]]);
    assert_eq!(fields::cost(w, &Org::default()), 0);
    assert!(fields::cycle_line(&w.changes.cycles[0]).contains("#3 waits on #2 waits on #3"));
}

#[tokio::test]
async fn a_cycle_closing_add_is_never_sent_and_said_once() {
    let mut two = typed(2);
    two["blockedBy"] = json!({"totalCount": 1, "nodes": [link(3, "OPEN", REPO)]});
    let fake = fake_github::start(fake_github::Script {
        options: options_data(false),
        fields: vec![page(vec![two, typed(3)])],
        ..Default::default()
    });
    let mut refused = Refused::default();
    let r = fields::keep(&gh(&fake), REPO, &view(), RULES, &mut refused, NOW)
        .await
        .unwrap();
    assert_eq!(r.refused.len(), 1, "{r:?}");
    assert!(r.refused[0].contains("cycle"), "{r:?}");
    let r = fields::keep(&gh(&fake), REPO, &view(), RULES, &mut refused, NOW + 120)
        .await
        .unwrap();
    assert!(r.refused.is_empty(), "said again: {r:?}");
    assert!(fake.mutations().is_empty(), "{:?}", fake.mutations());
}

/// A page of the queue's read: `nodes` as its issues.
fn issues_page(nodes: Vec<Value>) -> Value {
    json!({"data": {"repository": {"issues": {
        "pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": nodes}}}})
}

#[tokio::test]
async fn keep_retracts_the_app_s_link_after_a_sync_says_no_marker_names_it() {
    let queue_node = |n: u64, comments: Vec<Value>| {
        json!({"__typename": "Issue", "id": format!("I_{n}"), "number": n, "title": "chore: x",
            "state": "OPEN", "body": "", "labels": {"nodes": []},
            "comments": {"nodes": comments}})
    };
    let fake = fake_github::start(fake_github::Script {
        options: options_data(false),
        pages: vec![issues_page(vec![
            queue_node(2, vec![]),
            queue_node(3, vec![json!({"body": "Waits on nothing now."})]),
        ])],
        fields: vec![page(vec![typed(2), linked_by(Some(actor("bot")))])],
        ..Default::default()
    });
    let gh = gh(&fake);
    // Without the queue's read, nothing says what the markers name.
    let mut refused = Refused::default();
    fields::keep(&gh, REPO, &view(), RULES, &mut refused, NOW)
        .await
        .unwrap();
    assert!(fake.mutations().is_empty(), "{:?}", fake.mutations());
    gh.issues(REPO).await.expect("the queue's read");
    let r = fields::keep(&gh, REPO, &view(), RULES, &mut refused, NOW + 120)
        .await
        .unwrap();
    assert_eq!(r.written, [3]);
    assert_eq!(
        fake.mutations(),
        vec![(
            "removeBlockedBy".to_owned(),
            json!({"issue": "I_3", "blocking": "I_2"})
        )]
    );
}

#[test]
fn what_the_markers_name_is_kept_by_number() {
    let i = |n: u64, body: &str| json!({"number": n, "body": body, "comments": {"nodes": []}});
    let named = fields::named(&[
        i(3, "tehas:blocked by=2"),
        i(4, "<!-- tehas:blocked by=0 -->"),
        i(5, ""),
    ]);
    assert_eq!(named, json!({"3": [2], "4": null, "5": []}));
    assert_eq!(fields::named_of(&named, 3), Some(vec![2]));
    assert_eq!(fields::named_of(&named, 4), None);
    assert_eq!(fields::named_of(&named, 6), None);
}

#[test]
fn an_issue_whose_comments_the_read_did_not_all_see_names_nothing_known() {
    let comments: Vec<Value> = (0..workshop_sync::github::COMMENTS_READ)
        .map(|_| json!({"body": "A run."}))
        .collect();
    let named = fields::named(&[json!({"number": 3, "body": "", "comments": {"nodes": comments}})]);
    assert_eq!(named, json!({"3": null}));
}

#[test]
fn a_person_whose_login_is_the_app_s_slug_keeps_their_link() {
    let named = json!({"3": []});
    let namesake = json!({"__typename": "User", "login": "acme-app"});
    assert!(retracted(linked_by(Some(namesake)), RULES, &named).is_empty());
}
