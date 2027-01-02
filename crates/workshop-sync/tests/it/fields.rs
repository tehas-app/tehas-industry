use std::collections::BTreeMap;
use std::sync::Arc;

use queue::{Epic, Item, State, Unnamed, View};
use queue::{FieldsPart as Part, Refused};
use serde_json::{Value, json};
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, TicketsOp, World};
use tehas_ports::{Item as PortItem, Kind, Refusal, Site, TicketKey, WorkItem, Write};
use workshop_sync::Org;
use workshop_sync::open_work::{self, QueueSite};

use crate::support;

const REPO: &str = "acme/acme-web";

/// The project's kinds: Task, Bug and Feature, as the options query
/// gave them.
fn kinds() -> Vec<Kind> {
    vec![Kind::Task, Kind::Bug, Kind::Feature]
}

fn actor(kind: &str) -> Value {
    match kind {
        // The App: the factory's own account, as the site tells it.
        "bot" => json!({"__typename": "Bot", "login": "acme-app", "ours": true}),
        _ => json!({"__typename": "User", "login": "acme-owner"}),
    }
}

/// An open issue as the 1.x queue read gave it, with no links.
fn node(n: u64, title: &str) -> Value {
    json!({"__typename": "Issue", "number": n, "title": title, "state": "OPEN",
        "issueType": null, "blockedBy": {"totalCount": 0, "nodes": []}, "timelineItems": {"nodes": []}})
}

/// `issues`, 1.x reads, as the sync reads them through the board.
fn items(issues: &[Value]) -> Vec<WorkItem> {
    support::items(issues)
}

fn one(issue: &Value) -> WorkItem {
    support::item(issue)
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
        unread: Default::default(),
    }
}

// --- org ---

#[test]
fn the_org_s_types_are_read() {
    let org = workshop_sync::org(&kinds());
    assert_eq!(org.options.types, ["Bug", "Feature", "Task"]);
    assert_eq!(org.types["Bug"], Kind::Bug);
}

#[test]
fn a_personal_repo_has_no_types() {
    assert_eq!(workshop_sync::org(&[]), Org::default());
}

// --- now ---

#[test]
fn a_type_a_person_set_is_theirs_and_the_app_s_is_not() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Task"});
    i["timelineItems"] = json!({"nodes": [
        {"__typename": "IssueTypeAddedEvent", "actor": actor("bot"), "createdAt": "2026-11-19T08:00:00Z"},
        {"__typename": "IssueTypeChangedEvent", "actor": actor("person"), "createdAt": "2026-11-19T08:01:00Z"}]});
    let f = workshop_sync::now(&one(&i), REPO);
    assert_eq!(f.issue_type.as_deref(), Some("Task"));
    assert!(f.type_by_person);

    i["timelineItems"] = json!({"nodes": [
        {"__typename": "IssueTypeAddedEvent", "actor": actor("person"), "createdAt": "2026-11-19T08:00:00Z"},
        {"__typename": "IssueTypeChangedEvent", "actor": actor("bot"), "createdAt": "2026-11-19T08:01:00Z"}]});
    assert!(!workshop_sync::now(&one(&i), REPO).type_by_person);
}

#[test]
fn a_value_with_no_event_seen_counts_as_a_person_s() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Task"});
    assert!(
        workshop_sync::now(&one(&i), REPO).type_by_person,
        "kept, not overwritten"
    );
    assert!(
        !workshop_sync::now(&one(&node(5, "fix: x")), REPO).type_by_person,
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
    let numbers: Vec<u64> = workshop_sync::now(&one(&i), REPO)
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
    let issues = items(&[node(2, "x"), node(5, "x"), i]);
    let plan = workshop_sync::plan(&issues, REPO, &v, &Org::default());
    let w = plan.iter().find(|w| w.issue == 8).expect("a write for #8");
    assert_eq!(w.changes.add_blocked_by, [5]);
}

#[test]
fn a_person_who_clears_the_app_s_type_is_not_overruled() {
    let org = workshop_sync::org(&kinds());
    let mut i = node(5, "fix: header");
    i["timelineItems"] = json!({"nodes": [
        {"__typename": "IssueTypeAddedEvent", "actor": actor("bot"), "createdAt": "2026-11-19T08:00:00Z"},
        {"__typename": "IssueTypeRemovedEvent", "actor": actor("person"), "createdAt": "2026-11-19T08:01:00Z"}]});
    let i = one(&i);
    let f = workshop_sync::now(&i, REPO);
    assert_eq!(f.issue_type, None);
    assert!(f.type_by_person, "{f:?}");
    let plan = workshop_sync::plan(&[i], REPO, &view(), &org);
    assert!(
        plan.is_empty(),
        "the App wrote back a person's removal: {plan:?}"
    );
}

// --- place ---

#[test]
fn a_part_waits_only_on_what_holds_it_not_on_the_part_before_it() {
    // #3 waits on #2 as the queue reads it: a marker or a link names it.
    let p = workshop_sync::place(3, &view(), None);
    assert_eq!(p.waits_on, [2]);
    assert!(!p.is_epic);
    // A part after another that nothing names waits on nothing.
    let mut v = view();
    v.epics.get_mut(&1).unwrap().parts[1].state = State::CanStart;
    assert!(workshop_sync::place(3, &v, None).waits_on.is_empty());
}

#[test]
fn an_epic_waits_on_nothing() {
    let epic = workshop_sync::place(1, &view(), None);
    assert!(epic.is_epic && epic.waits_on.is_empty());
}

#[test]
fn a_hold_on_no_named_blocker_writes_what_an_empty_wait_writes() {
    // A marker that does not read changes no field: it stands as a wait on
    // nothing named does.
    let org = workshop_sync::org(&kinds());
    let seven = items(&[node(7, "feat: held")]);
    let plan_of = |state: State| {
        let mut v = view();
        v.loose.insert(7, item(7, state));
        workshop_sync::plan(&seven, REPO, &v, &org)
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
    assert!(workshop_sync::place(7, &v, None).waits_on.is_empty());
}

// --- plan ---

#[test]
fn the_plan_types_and_links_what_the_queue_knows() {
    let org = workshop_sync::org(&kinds());
    let mut part = node(3, "feat: payment step");
    part["blockedBy"] = json!({"totalCount": 1, "nodes": [link(2, "OPEN", REPO)]});
    let mut by_hand = node(6, "fix: footer");
    by_hand["issueType"] = json!({"name": "Feature"});
    let issues = items(&[
        node(1, "Checkout"),
        node(2, "feat: cart"),
        part,
        node(5, "fix: header"),
        by_hand,
        node(99, "not in the queue"),
    ]);
    let plan = workshop_sync::plan(&issues, REPO, &view(), &org);
    let got: BTreeMap<u64, _> = plan.iter().map(|w| (w.issue, w)).collect();
    assert!(!got.contains_key(&99), "{plan:?}");
    assert!(!got.contains_key(&6), "a person's type stands");
    // No Epic type in the organisation: an epic is a Feature.
    assert_eq!(got[&1].changes.issue_type.as_deref(), Some("Feature"));
    assert_eq!(got[&2].changes.issue_type.as_deref(), Some("Feature"));
    assert_eq!(got[&3].changes.issue_type.as_deref(), Some("Feature"));
    assert_eq!(got[&3].changes.add_blocked_by, Vec::<u64>::new());
    assert_eq!(got[&5].changes.issue_type.as_deref(), Some("Bug"));
}

#[test]
fn a_link_names_the_blocking_ticket() {
    let org = Org::default();
    let issues = items(&[node(2, "x"), node(3, "x")]);
    let plan = workshop_sync::plan(&issues, REPO, &view(), &org);
    assert_eq!(plan.len(), 1, "{plan:?}");
    assert_eq!(plan[0].issue, 3);
    assert_eq!(plan[0].changes.add_blocked_by, [2]);
}

#[test]
fn a_blocker_this_read_did_not_see_is_not_linked() {
    let plan = workshop_sync::plan(&items(&[node(3, "x")]), REPO, &view(), &Org::default());
    assert!(plan.is_empty(), "{plan:?}");
}

// --- keep, on tehas's fake World ---

const NOW: i64 = 1_800_000_000;

/// A World holding `issues` and the project's kinds, the sync's read
/// of it, and a site over it that answers as `faulty` says.
struct Pass {
    world: World,
    faulty: Arc<Faulty<FakeSite>>,
}

impl Pass {
    fn new(issues: &[Value], faulty: impl FnOnce(Faulty<FakeSite>) -> Faulty<FakeSite>) -> Pass {
        let (_, world) = support::queue_of(issues);
        for k in kinds() {
            world.clone().kind(k);
        }
        let faulty = Arc::new(faulty(Faulty::new(FakeSite::new(&world))));
        Pass { world, faulty }
    }

    /// The fields pass over the sync's read now, the read taken through a
    /// site of its own so `faulty` counts the pass's calls alone.
    async fn keep(
        &self,
        refused: &mut Refused,
        now: i64,
    ) -> Result<workshop_sync::Report, workshop_sync::Stopped> {
        self.keep_of(&view(), refused, now).await
    }

    /// [`Self::keep`] with the queue's view given.
    async fn keep_of(
        &self,
        view: &View,
        refused: &mut Refused,
        now: i64,
    ) -> Result<workshop_sync::Report, workshop_sync::Stopped> {
        let read = QueueSite {
            site: Arc::new(FakeSite::new(&self.world)),
            me: workshop_sync::open_work::Me::known(),
            holders: Default::default(),
        };
        let (work, _) = open_work::open_work(&read, 0).await.unwrap();
        let site: Arc<dyn Site> = self.faulty.clone();
        let q = QueueSite::new(site);
        workshop_sync::keep(&q, &work, REPO, view, refused, now).await
    }

    /// The fields writes the World holds, in order.
    fn writes(&self) -> Vec<String> {
        let n = |k: &TicketKey| open_work::number_of(k).unwrap_or(0);
        let on = |i: &PortItem| match i {
            PortItem::Ticket(k) => n(k),
            PortItem::Change(c) => c.get(),
        };
        self.world
            .wrote()
            .into_iter()
            .filter_map(|w| match w.what {
                Write::SetKind { ticket, kind } => Some(format!(
                    "kind #{} {}",
                    n(&ticket),
                    kind.as_ref()
                        .and_then(workshop_sync::kind_name)
                        .unwrap_or_default()
                )),
                Write::WaitOn { ticket, on: o } => {
                    Some(format!("wait #{} on #{}", n(&ticket), on(&o)))
                }
                Write::StopWaiting { ticket, on: o } => {
                    Some(format!("stop #{} on #{}", n(&ticket), on(&o)))
                }
                _ => None,
            })
            .collect()
    }
}

#[tokio::test]
async fn keep_writes_the_changes_as_the_app() {
    let p = Pass::new(&[node(2, "feat: cart"), node(3, "chore: y")], |f| f);
    let r = p.keep(&mut Refused::default(), NOW).await.unwrap();
    assert_eq!(r.written, [2, 3]);
    assert_eq!(
        p.writes(),
        ["kind #2 Feature", "kind #3 Task", "wait #3 on #2"]
    );
}

/// The start order is the one signal of order the factory gets (#822): the
/// pass writes a ticket's kind and links. A priority write left the ports'
/// write interface with the eleventh alpha, so none can stand at all: the
/// law holds the writes the pass does make, which are kinds and links
/// alone.
#[tokio::test]
async fn keep_writes_no_priority() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Bug"});
    let p = Pass::new(&[i, node(6, "fix: y")], |f| f);
    let r = p.keep(&mut Refused::default(), NOW).await.unwrap();
    assert_eq!(r.written, [6]);
    assert_eq!(p.writes(), ["kind #6 Bug"]);
}

#[tokio::test]
async fn a_ticket_in_step_writes_nothing() {
    let mut i = node(5, "fix: x");
    i["issueType"] = json!({"name": "Bug"});
    let p = Pass::new(&[i], |f| f);
    let r = p.keep(&mut Refused::default(), NOW).await.unwrap();
    assert!(r.written.is_empty(), "{r:?}");
    assert!(p.writes().is_empty());
}

#[tokio::test]
async fn a_failure_that_is_not_one_ticket_s_ends_the_pass() {
    let spent = Fault::Spent {
        pool: tehas_ports::Pool::Writes,
        until: tehas_ports::At::new(NOW + 600),
    };
    for (fault, says) in [
        (spent, "is spent until"),
        (Fault::SignedOut, "no longer takes"),
        (Fault::Unreachable, "reach"),
        (Fault::Malformed, "could not be read"),
    ] {
        // The first ticket's type alone fails: the pass ends all the same.
        let p = Pass::new(&[node(5, "fix: x"), node(6, "fix: y")], |f| {
            f.on(Op::Tickets(TicketsOp::SetKind), fault).times(1)
        });
        let mut refused = Refused::default();
        let err = p.keep(&mut refused, NOW).await.unwrap_err().why;
        assert!(err.contains("the fields of #5"), "{err}");
        assert!(err.contains(says), "{err}");
        assert!(p.writes().is_empty(), "{:?}", p.writes());
        assert!(refused.is_empty(), "{refused:?}");
    }
}

/// A type refused for one ticket, as a 422 or as a denial, is that ticket's
/// alone: its links and the tickets after it are written, and it is said
/// once and not tried again until the ticket changes.
#[tokio::test]
async fn a_type_refused_for_one_ticket_leaves_the_rest_of_the_pass() {
    for fault in [Fault::Refused(Refusal::Invalid), Fault::Forbidden] {
        let mut three = node(3, "chore: y");
        three["markers"] = json!([{"blocked": [2]}]);
        let p = Pass::new(&[typed(2), three, node(5, "fix: x")], |f| {
            f.on(Op::Tickets(TicketsOp::SetKind), fault)
                .only(PortItem::Ticket(TicketKey::Number(
                    std::num::NonZeroU64::new(3).unwrap(),
                )))
        });
        let mut refused = Refused::default();
        let r = p
            .keep(&mut refused, NOW)
            .await
            .expect("one ticket's refusal does not end the pass");
        assert_eq!(p.writes(), ["wait #3 on #2", "kind #5 Bug"]);
        assert_eq!(r.written, [3, 5]);
        assert_eq!(
            r.refused,
            ["The code host refused the type of #3; tried again when #3 changes, or within a day"]
        );
        // The link changed #3, so its type is tried once more, and then not.
        p.keep(&mut refused, NOW + 120).await.unwrap();
        let before = p.faulty.requests();
        let r = p.keep(&mut refused, NOW + 240).await.unwrap();
        assert!(r.refused.is_empty(), "said again: {r:?}");
        assert_eq!(tried(&p, before), 0, "tried again");
        p.world.advance(60);
        p.world
            .edit_elsewhere(&p.world.key(3), "Another text.", "acme-owner");
        let before = p.faulty.requests();
        p.keep(&mut refused, NOW + 360).await.unwrap();
        assert_eq!(tried(&p, before), 1);
    }
}

/// A denial is held for an hour, a refusal for a day: a right the app is
/// given shows on no ticket.
#[tokio::test]
async fn a_denied_write_is_tried_again_after_an_hour() {
    for (fault, hold) in [
        (Fault::Forbidden, 3600),
        (Fault::Refused(Refusal::Invalid), 24 * 3600),
    ] {
        let p = Pass::new(&[node(5, "fix: x")], |f| {
            f.on(Op::Tickets(TicketsOp::SetKind), fault)
        });
        let mut refused = Refused::default();
        p.keep(&mut refused, NOW).await.unwrap();
        let before = p.faulty.requests();
        p.keep(&mut refused, NOW + hold - 1).await.unwrap();
        assert_eq!(tried(&p, before), 0, "within {hold} s");
        let before = p.faulty.requests();
        p.keep(&mut refused, NOW + hold).await.unwrap();
        assert_eq!(tried(&p, before), 1, "after {hold} s");
    }
}

/// A refusal held in a pass that an outage ends is said with the outage: it
/// is held then, and no later pass says it.
#[tokio::test]
async fn a_refusal_before_an_outage_is_said() {
    let p = Pass::new(&[node(5, "fix: x"), node(6, "fix: y")], |f| {
        f.on(
            Op::Tickets(TicketsOp::SetKind),
            Fault::Refused(Refusal::Invalid),
        )
        .times(1)
        .on(Op::Tickets(TicketsOp::SetKind), Fault::Unreachable)
    });
    let ended = p.keep(&mut Refused::default(), NOW).await.unwrap_err();
    assert!(ended.why.contains("the fields of #6"), "{ended:?}");
    assert_eq!(
        ended.refused,
        ["The code host refused the type of #5; tried again when #5 changes, or within a day"]
    );
}

/// Retractions the code host refuses for good are said once and not tried
/// again, so a pass's worth of them on the first tickets leaves the budget
/// to the ticket after them.
#[tokio::test]
async fn refused_retractions_leave_the_budget_to_the_tickets_after_them() {
    let last = 3 + queue::WRITES_PER_PASS as u64;
    let mut v = view();
    let mut issues = vec![typed(2)];
    for n in 3..last {
        let mut i = linked_by(Some(actor("bot")), "");
        i["number"] = json!(n);
        issues.push(i);
        v.loose.insert(n, item(n, State::CanStart));
    }
    issues.push(node(last, "fix: x"));
    v.loose.insert(last, item(last, State::CanStart));
    let p = Pass::new(&issues, |f| {
        f.on(
            Op::Tickets(TicketsOp::StopWaiting),
            Fault::Refused(Refusal::Invalid),
        )
    });
    let mut refused = Refused::default();
    let r = p.keep_of(&v, &mut refused, NOW).await.unwrap();
    assert!(r.written.is_empty(), "{r:?}");
    assert_eq!(r.refused.len(), queue::WRITES_PER_PASS, "{r:?}");
    assert_eq!(
        r.refused[0],
        "The code host refused to take back industry's link that says #3 waits on #2; a person can remove it on #3, and it is tried again when #3 or #2 changes, or within a day"
    );
    let r = p.keep_of(&v, &mut refused, NOW + 120).await.unwrap();
    assert!(r.refused.is_empty(), "said again: {r:?}");
    assert_eq!(p.writes(), [format!("kind #{last} Bug")]);
}

#[test]
fn a_write_costs_a_request_for_its_type_and_one_for_each_link() {
    let org = Org {
        types: BTreeMap::from([("Bug".to_owned(), Kind::Bug)]),
        ..Org::default()
    };
    let w = |t: Option<&str>, links: usize| workshop_sync::Write {
        issue: 1,
        changes: queue::Changes {
            issue_type: t.map(str::to_owned),
            add_blocked_by: (0..links as u64).collect(),
            ..Default::default()
        },
    };
    assert_eq!(workshop_sync::cost(&w(Some("Bug"), 2), &org), 3);
    // A type the organisation lacks is not written, so it costs nothing.
    assert_eq!(workshop_sync::cost(&w(Some("Task"), 0), &org), 0);
    assert_eq!(workshop_sync::cost(&w(None, 1), &org), 1);
}

// --- a link GitHub refuses for good ---

/// A node already of the type its title gives, so only links are written.
fn typed(n: u64) -> Value {
    let mut i = node(n, "chore: x");
    i["issueType"] = json!({"name": "Task"});
    i["updatedAt"] = json!("2026-11-19T08:00:00Z");
    i
}

/// #3 waits on #2, and GitHub refuses the link: it would make a cycle.
fn cycle() -> Pass {
    Pass::new(&[typed(2), typed(3)], |f| {
        f.on(
            Op::Tickets(TicketsOp::WaitOn),
            Fault::Refused(Refusal::Cycle),
        )
    })
}

/// The calls the pass sent since `before`, less its read of the kinds:
/// the links it tried.
fn tried(p: &Pass, before: u32) -> u32 {
    p.faulty.requests() - before - 1
}

#[tokio::test]
async fn a_refused_link_is_said_once_and_not_tried_again() {
    let p = cycle();
    let mut refused = Refused::default();
    let r = p
        .keep(&mut refused, NOW)
        .await
        .expect("a refusal for good does not fail the pass");
    assert_eq!(tried(&p, 0), 1);
    assert!(r.written.is_empty(), "{r:?}");
    assert_eq!(r.refused.len(), 1, "{r:?}");
    assert!(r.refused[0].contains("#3"), "{r:?}");
    // The ports' refusal, in our words: GitHub's own are never read.
    assert_eq!(
        r.refused[0],
        "The code host refused the link of #3 to #2; tried again when #3 or #2 changes, or within a day"
    );
    for later in [120, 3600, 12 * 3600] {
        let before = p.faulty.requests();
        let r = p.keep(&mut refused, NOW + later).await.unwrap();
        assert!(r.refused.is_empty(), "said again: {r:?}");
        assert_eq!(tried(&p, before), 0, "tried again");
    }
    // After the hold it is tried once more.
    let after = NOW + queue::REFUSED_HOLD_SECS;
    let before = p.faulty.requests();
    let r = p.keep(&mut refused, after).await.unwrap();
    assert_eq!(tried(&p, before), 1);
    assert_eq!(r.refused.len(), 1, "a refusal after the hold is news");
}

#[tokio::test]
async fn a_refused_link_is_tried_again_once_either_issue_changes() {
    let p = cycle();
    let mut refused = Refused::default();
    p.keep(&mut refused, NOW).await.unwrap();
    // The blocker's text changes, and with it when it last changed.
    p.world.advance(60);
    p.world
        .edit_elsewhere(&p.world.key(2), "Waits on #9 now.", "acme-owner");
    let before = p.faulty.requests();
    p.keep(&mut refused, NOW + 120).await.unwrap();
    assert_eq!(tried(&p, before), 1);
    // The issue's text changes.
    p.world.advance(60);
    p.world
        .edit_elsewhere(&p.world.key(3), "Another text.", "acme-owner");
    let before = p.faulty.requests();
    p.keep(&mut refused, NOW + 240).await.unwrap();
    assert_eq!(tried(&p, before), 1);
}

#[tokio::test]
async fn a_failure_that_is_not_a_refusal_is_tried_again() {
    let p = Pass::new(&[typed(2), typed(3)], |f| {
        f.on(
            Op::Tickets(TicketsOp::WaitOn),
            Fault::Server { applied: false },
        )
    });
    let mut refused = Refused::default();
    for at in [NOW, NOW + 120] {
        let err = p.keep(&mut refused, at).await.unwrap_err().why;
        assert!(err.contains("the fields of #3"), "{err}");
    }
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn a_held_link_costs_no_write_and_a_write_left_empty_goes() {
    let issues = items(&[typed(2), typed(3)]);
    let plan = workshop_sync::plan(&issues, REPO, &view(), &Org::default());
    assert_eq!(plan.len(), 1, "{plan:?}");
    let mut refused = Refused::default();
    let seen = workshop_sync::seen(&issues[1], Some(&issues[0]), REPO);
    refused.refused(3, Part::Add(2), seen, NOW, queue::REFUSED_HOLD_SECS);
    let held = workshop_sync::held_back(plan.clone(), &issues, REPO, &refused, NOW + 60);
    assert!(held.is_empty(), "{held:?}");
    // Another factory's memory, or none, holds nothing back.
    let none = workshop_sync::held_back(plan.clone(), &issues, REPO, &Refused::default(), NOW);
    assert_eq!(none, plan);
}

#[test]
fn a_held_link_leaves_the_type_and_the_other_links() {
    let mut v = view();
    v.loose.insert(8, item(8, State::Waits(vec![2, 5])));
    let mut eight = node(8, "fix: y");
    eight["updatedAt"] = json!("2026-11-19T08:00:00Z");
    let issues = items(&[typed(2), typed(5), eight]);
    let org = workshop_sync::org(&[Kind::Task, Kind::Bug, Kind::Feature]);
    let plan = workshop_sync::plan(&issues, REPO, &v, &org);
    let mut refused = Refused::default();
    refused.refused(
        8,
        Part::Add(2),
        workshop_sync::seen(&issues[2], Some(&issues[0]), REPO),
        NOW,
        queue::REFUSED_HOLD_SECS,
    );
    let held = workshop_sync::held_back(plan, &issues, REPO, &refused, NOW);
    let w = held
        .iter()
        .find(|w| w.issue == 8)
        .expect("#8 still written");
    assert_eq!(w.changes.issue_type.as_deref(), Some("Bug"));
    assert_eq!(w.changes.add_blocked_by, [5]);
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
    let issues = items(&[typed(1), typed(2), typed(3)]);
    let plan = workshop_sync::plan(&issues, REPO, &parallel(), &Org::default());
    assert!(
        plan.iter().all(|w| w.changes.add_blocked_by.is_empty()),
        "{plan:?}"
    );
}

/// #3 linked as blocked by #2, the link added by `actor` (none: no event),
/// and `body` its text, whose blocked markers name what it waits on.
fn linked_by(actor: Option<Value>, body: &str) -> Value {
    let mut i = typed(3);
    i["body"] = json!(body);
    i["blockedBy"] = json!({"totalCount": 1, "nodes": [link(2, "OPEN", REPO)]});
    if let Some(a) = actor {
        i["linkEvents"] = json!({"nodes": [
            {"__typename": "BlockedByAddedEvent", "actor": a, "createdAt": "2026-11-19T07:00:00Z",
             "blockingIssue": {"number": 2, "repository": {"nameWithOwner": REPO}}}]});
    }
    i
}

/// What the plan retracts of `issue`'s links.
fn retracted(issue: Value) -> Vec<u64> {
    let plan = workshop_sync::plan(&items(&[typed(2), issue]), REPO, &view(), &Org::default());
    plan.iter()
        .flat_map(|w| w.changes.remove_blocked_by.clone())
        .collect()
}

#[test]
fn an_app_link_no_marker_names_is_retracted() {
    let plan = workshop_sync::plan(
        &items(&[typed(2), linked_by(Some(actor("bot")), "")]),
        REPO,
        &view(),
        &Org::default(),
    );
    assert_eq!(plan.len(), 1, "{plan:?}");
    assert_eq!(plan[0].changes.remove_blocked_by, [2]);
    assert!(plan[0].changes.add_blocked_by.is_empty(), "not added back");
}

/// The login decides nothing (the lead's ruling on #1736): a bot under the
/// App's own login that the site does not name as the factory's account
/// (another id) is not the App, so its link stands.
#[test]
fn a_bot_with_the_app_s_login_but_another_id_is_not_ours() {
    let namesake = json!({"__typename": "Bot", "login": "acme-app"});
    assert!(retracted(linked_by(Some(namesake), "")).is_empty());
    assert_eq!(retracted(linked_by(Some(actor("bot")), "")), [2]);
}

/// The App's link of #3 to #2, which nothing names any more, and GitHub
/// refuses to take back.
fn link_that_stays() -> Pass {
    Pass::new(&[typed(2), linked_by(Some(actor("bot")), "")], |f| {
        f.on(
            Op::Tickets(TicketsOp::StopWaiting),
            Fault::Refused(Refusal::Invalid),
        )
    })
}

#[tokio::test]
async fn a_refused_removal_is_said_once_and_not_tried_again() {
    let p = link_that_stays();
    let mut refused = Refused::default();
    let r = p.keep(&mut refused, NOW).await.unwrap();
    assert_eq!(tried(&p, 0), 1);
    assert!(r.written.is_empty(), "{r:?}");
    let line = "The code host refused to take back industry's link that says #3 waits on #2; \
                a person can remove it on #3, and it is tried again when #3 or #2 changes, \
                or within a day";
    assert_eq!(r.refused, [line]);
    for later in [120, 3600, 12 * 3600] {
        let before = p.faulty.requests();
        let r = p.keep(&mut refused, NOW + later).await.unwrap();
        assert!(r.refused.is_empty(), "said again: {r:?}");
        assert_eq!(tried(&p, before), 0, "tried again");
    }
    // After a day it is tried once more, and said once more.
    let after = NOW + queue::REFUSED_HOLD_SECS;
    let before = p.faulty.requests();
    let r = p.keep(&mut refused, after).await.unwrap();
    assert_eq!((tried(&p, before), r.refused.len()), (1, 1), "{r:?}");
    let r = p.keep(&mut refused, after + 120).await.unwrap();
    assert!(r.refused.is_empty(), "{r:?}");
}

#[tokio::test]
async fn a_refused_removal_is_tried_again_once_either_issue_changes() {
    let p = link_that_stays();
    let mut refused = Refused::default();
    p.keep(&mut refused, NOW).await.unwrap();
    for (n, at) in [(2, 120), (3, 240)] {
        p.world.advance(60);
        p.world
            .edit_elsewhere(&p.world.key(n), "Another text.", "acme-owner");
        for tries in [1, 0] {
            let before = p.faulty.requests();
            p.keep(&mut refused, NOW + at).await.unwrap();
            assert_eq!(tried(&p, before), tries, "#{n}");
        }
    }
}

/// The site says another reason than a refusal: the next pass tries again.
#[tokio::test]
async fn a_removal_that_failed_is_tried_again() {
    let issues = [typed(2), linked_by(Some(actor("bot")), "")];
    let p = Pass::new(&issues, |f| {
        f.on(
            Op::Tickets(TicketsOp::StopWaiting),
            Fault::Server { applied: false },
        )
    });
    let mut refused = Refused::default();
    for at in [NOW, NOW + 120] {
        let err = p.keep(&mut refused, at).await.unwrap_err().why;
        assert!(err.contains("the fields of #3"), "{err}");
    }
    assert!(refused.is_empty(), "{refused:?}");
}

/// A person removed the link, or a later try did: nothing is remembered.
#[tokio::test]
async fn a_removal_that_nothing_asks_for_any_more_is_forgotten() {
    let mut refused = Refused::default();
    link_that_stays().keep(&mut refused, NOW).await.unwrap();
    assert!(!refused.is_empty());
    let gone = Pass::new(&[typed(2), typed(3)], |f| {
        f.on(
            Op::Tickets(TicketsOp::WaitOn),
            Fault::Server { applied: false },
        )
    });
    gone.keep(&mut refused, NOW + 120).await.unwrap_err();
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn only_app_links_are_ever_removed() {
    // A person's link, a link whose author the read did not see, and one
    // another bot added all stand.
    let other_bot = json!({"__typename": "Bot", "login": "renovate"});
    for issue in [
        linked_by(Some(actor("person")), ""),
        linked_by(None, ""),
        linked_by(Some(other_bot), ""),
    ] {
        assert!(retracted(issue.clone()).is_empty(), "{issue}");
    }
    // A person who removed the App's link and added it again owns it.
    let mut again = linked_by(Some(actor("bot")), "");
    again["linkEvents"]["nodes"].as_array_mut().unwrap().push(
        json!({"__typename": "BlockedByAddedEvent", "actor": actor("person"), "createdAt": "2026-11-19T07:30:00Z",
            "blockingIssue": {"number": 2, "repository": {"nameWithOwner": REPO}}}),
    );
    assert!(retracted(again).is_empty());
}

#[test]
fn an_app_link_stands_while_anything_names_it_or_nothing_is_known() {
    let app = |markers: Option<Value>| {
        let mut i = linked_by(Some(actor("bot")), "");
        if let Some(m) = markers {
            i["markers"] = m;
        }
        i
    };
    // A marker still names it.
    assert!(retracted(app(Some(json!([{"blocked": [2]}])))).is_empty());
    // Its markers do not read.
    assert!(retracted(app(Some(json!([{"unreadable": "blocked"}])))).is_empty());
    // The read did not see all its comments: an older one may name it.
    let mut full = app(None);
    full["comments"] = json!({"nodes": (0..workshop_sync::open_work::COMMENTS_READ)
        .map(|_| json!({"body": "A run.", "author": {"login": "acme-owner"}}))
        .collect::<Vec<_>>()});
    assert!(retracted(full).is_empty());
}

#[test]
fn a_cycle_closing_add_is_refused_and_kept_to_be_said() {
    // #2 is linked as blocked by #3; #3 waits on #2 as the queue reads it.
    let mut two = typed(2);
    two["blockedBy"] = json!({"totalCount": 1, "nodes": [link(3, "OPEN", REPO)]});
    let plan = workshop_sync::plan(&items(&[two, typed(3)]), REPO, &view(), &Org::default());
    let w = plan
        .iter()
        .find(|w| w.issue == 3)
        .expect("#3 says its cycle");
    assert!(w.changes.add_blocked_by.is_empty(), "{w:?}");
    assert_eq!(w.changes.cycles, [vec![3, 2, 3]]);
    assert_eq!(workshop_sync::cost(w, &Org::default()), 0);
    assert!(workshop_sync::cycle_line(&w.changes.cycles[0]).contains("#3 waits on #2 waits on #3"));
}

#[tokio::test]
async fn a_cycle_closing_add_is_never_sent_and_said_once() {
    let mut two = typed(2);
    two["blockedBy"] = json!({"totalCount": 1, "nodes": [link(3, "OPEN", REPO)]});
    let p = Pass::new(&[two, typed(3)], |f| f);
    let mut refused = Refused::default();
    let r = p.keep(&mut refused, NOW).await.unwrap();
    assert_eq!(r.refused.len(), 1, "{r:?}");
    assert!(r.refused[0].contains("cycle"), "{r:?}");
    let r = p.keep(&mut refused, NOW + 120).await.unwrap();
    assert!(r.refused.is_empty(), "said again: {r:?}");
    assert!(p.writes().is_empty(), "{:?}", p.writes());
}

/// The fields pass reads what the markers name from the sync's own answer
/// (I4 slice 18): 1.x read them from a queue read kept beside its own, and
/// retracted nothing until a sync had read the queue.
#[tokio::test]
async fn keep_retracts_the_app_s_link_no_marker_names() {
    let mut three = linked_by(Some(actor("bot")), "");
    three["comments"] = json!({"nodes": [
        {"body": "Waits on nothing now.", "author": {"login": "acme-owner"}}]});
    let p = Pass::new(&[typed(2), three], |f| f);
    let r = p.keep(&mut Refused::default(), NOW).await.unwrap();
    assert_eq!(r.written, [3]);
    assert_eq!(p.writes(), ["stop #3 on #2"]);
}

#[test]
fn what_the_markers_name_is_read_from_each_ticket() {
    let i = |n: u64, markers: Value| {
        one(&json!({"number": n, "body": "", "markers": markers, "comments": {"nodes": []}}))
    };
    assert_eq!(
        workshop_sync::named(&i(3, json!([{"blocked": [2]}]))),
        Some(vec![2])
    );
    assert_eq!(
        workshop_sync::named(&i(4, json!([{"unreadable": "blocked"}]))),
        None
    );
    assert_eq!(workshop_sync::named(&i(5, json!([]))), Some(vec![]));
}

#[test]
fn an_issue_whose_comments_the_read_did_not_all_see_names_nothing_known() {
    let comments: Vec<Value> = (0..workshop_sync::open_work::COMMENTS_READ)
        .map(|_| json!({"body": "A run.", "author": {"login": "acme-owner"}}))
        .collect();
    let i = one(&json!({"number": 3, "body": "", "comments": {"nodes": comments}}));
    assert_eq!(workshop_sync::named(&i), None);
}

#[test]
fn a_person_whose_login_is_the_app_s_slug_keeps_their_link() {
    let namesake = json!({"__typename": "User", "login": "acme-app"});
    assert!(retracted(linked_by(Some(namesake), "")).is_empty());
}
