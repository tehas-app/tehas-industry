use std::collections::{BTreeMap, BTreeSet};

use queue::{By, Epic, Hard, Item, Pair, State, Verdict, View, Why};
use serde_json::{Value, json};
use tehas_ports::{AccountKind, WorkItem};
use workshop_sync::open_work::view_live;
use workshop_sync::{Org, Seen};

use crate::support::{REPO, items};

const APP: &str = "ours";
const PERSON: &str = "person";

/// An open chore linked as blocked by each of `on`, the link added by that
/// account.
fn issue(n: u64, on: &[(u64, &str)]) -> Value {
    let repo = json!({"nameWithOwner": REPO});
    let links: Vec<Value> = on
        .iter()
        .map(|(b, _)| json!({"number": b, "state": "OPEN", "repository": repo}))
        .collect();
    let events: Vec<Value> = on
        .iter()
        .map(|(b, by)| {
            let actor = match *by {
                APP => json!({"__typename": "Bot", "login": "acme-app", "ours": true}),
                _ => json!({"__typename": "User", "login": "acme-owner"}),
            };
            json!({"__typename": "BlockedByAddedEvent", "actor": actor,
                "createdAt": "2026-11-19T07:00:00Z",
                "blockingIssue": {"number": b, "repository": repo}})
        })
        .collect();
    json!({"__typename": "Issue", "number": n, "title": "chore: x", "state": "OPEN",
        "issueType": {"name": "Task"}, "timelineItems": {"nodes": []},
        "blockedBy": {"totalCount": links.len(), "nodes": links},
        "linkEvents": {"nodes": events}})
}

fn at(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: String::new(),
        state,
    }
}

fn waits(issue: u64, on: &[u64]) -> Item {
    at(issue, State::Waits(on.to_vec()))
}

/// A view of loose issues.
fn loose(items: Vec<Item>) -> View {
    View {
        loose: items.into_iter().map(|i| (i.issue, i)).collect(),
        ..View::default()
    }
}

fn epic(epic: u64, parts: Vec<Item>) -> (u64, Epic) {
    let title = String::new();
    (epic, Epic { epic, title, parts })
}

/// What a sync read, with what the passes before it left.
struct Sync {
    work: Vec<WorkItem>,
    view: View,
    takes_back: bool,
    counted: BTreeMap<u64, Vec<u64>>,
    stays: BTreeSet<(u64, u64)>,
    taken: BTreeSet<(u64, u64)>,
    overlaps: BTreeMap<u64, queue::Overlap>,
}

impl Sync {
    fn new(issues: &[Value], view: View) -> Sync {
        Sync {
            work: items(issues),
            view,
            takes_back: true,
            counted: BTreeMap::new(),
            stays: BTreeSet::new(),
            taken: BTreeSet::new(),
            overlaps: BTreeMap::new(),
        }
    }

    fn seen(&self) -> Seen<'_> {
        Seen {
            work: &self.work,
            repo: REPO,
            view: &self.view,
            takes_back: self.takes_back,
            taken: &self.taken,
            counted: &self.counted,
            stays: &self.stays,
            paused: None,
            hold: None,
            overlaps: &self.overlaps,
        }
    }

    fn edges(&self) -> Vec<(u64, u64, By)> {
        let edges = workshop_sync::edges(&self.seen());
        edges
            .into_iter()
            .map(|Hard { from, on, by }| (from, on, by))
            .collect()
    }

    fn report(&self) -> queue::Report {
        workshop_sync::report("shop", 1_800_000_000, &self.seen())
    }
}

fn pairs(of: &[Pair]) -> Vec<(u64, u64)> {
    of.iter().map(|p| (p.from, p.on)).collect()
}

#[test]
fn an_issue_waits_when_either_of_its_copies_does() {
    for (one, two) in [
        (at(3, State::CanStart), waits(3, &[7])),
        (waits(3, &[7]), at(3, State::CanStart)),
    ] {
        let mut view = loose(vec![at(7, State::NeedsApproval)]);
        view.epics = [epic(1, vec![one]), epic(2, vec![two])].into();
        let issues = [1, 2, 3, 7].map(|n| issue(n, &[]));
        let s = Sync::new(&issues, view);
        assert_eq!(s.edges(), [(3, 7, By::Marker)]);
        let r = s.report();
        assert_eq!(r.verdict, Verdict::DeadEnds, "{r:?}");
        assert_eq!((r.roots[0].issue, &r.roots[0].holds[..]), (7, &[3][..]));
    }
}

/// The order gives one place to one number.
#[test]
fn a_part_that_two_epics_name_is_read_once() {
    let named = |n: u64| {
        let mut e = issue(n, &[]);
        e["subIssues"] = json!({"nodes": [{"number": 3}]});
        e
    };
    let read = items(&[named(1), named(2), issue(3, &[])]);
    let none = BTreeSet::new();
    let v = view_live(&read, REPO, &none, &BTreeSet::new(), None, &none);
    let parts = |e: u64| v.epics[&e].parts.len();
    assert_eq!((parts(1), parts(2), v.loose.len()), (1, 0, 0));
}

/// #5 waits on #6, which is in review and still linked to #7. Its pull
/// request can merge, so nothing stands still unless a person holds it.
#[test]
fn an_issue_at_work_waits_on_nothing() {
    let issues = [
        issue(5, &[(6, PERSON)]),
        issue(6, &[(7, PERSON)]),
        issue(7, &[]),
    ];
    let report = |six: State| {
        let view = loose(vec![
            waits(5, &[6]),
            at(6, six),
            at(7, State::NeedsApproval),
        ]);
        Sync::new(&issues, view).report()
    };
    let r = report(State::InReview);
    assert_eq!(
        (r.verdict, r.roots.len()),
        (Verdict::NoDeadEnds, 0),
        "{r:?}"
    );
    let r = report(State::Held);
    assert_eq!(r.verdict, Verdict::DeadEnds, "{r:?}");
    assert!(r.roots.iter().any(|r| r.issue == 6 && r.why == Why::Person));
}

/// An epic, a waiting issue and one in review, each with a link by the App
/// that no marker names; one that a marker names, and one by a person.
#[test]
fn what_the_report_takes_back_is_what_the_fields_pass_takes_back() {
    let mut named = issue(8, &[(2, APP)]);
    named["markers"] = json!([{"blocked": [2]}]);
    let issues = [
        issue(1, &[(2, APP)]),
        issue(2, &[]),
        issue(5, &[(2, APP)]),
        issue(6, &[(2, APP)]),
        issue(7, &[(2, PERSON)]),
        named,
    ];
    let mut view = loose(vec![
        waits(5, &[2]),
        at(6, State::InReview),
        waits(7, &[2]),
        waits(8, &[2]),
    ]);
    view.epics = [epic(1, vec![at(2, State::CanStart)])].into();
    let s = Sync::new(&issues, view);
    let plan = workshop_sync::plan(&s.work, REPO, &s.view, &Org::default());
    let pass: Vec<(u64, u64)> = plan
        .iter()
        .flat_map(|w| w.changes.remove_blocked_by.iter().map(|b| (w.issue, *b)))
        .collect();
    assert_eq!(pass, [(1, 2), (5, 2), (6, 2)]);
    assert_eq!(pairs(&s.report().take_back), pass);
}

/// What the pass after the read has taken back holds nothing, whether the pass
/// went on or stopped. The epic #1, #3 by the App and #4 by a person wait on #2.
#[test]
fn a_link_that_is_gone_already_is_not_said() {
    let mut view = loose(vec![
        at(2, State::NeedsApproval),
        waits(3, &[2]),
        waits(4, &[2]),
    ]);
    view.epics = [epic(1, vec![])].into();
    let issues = [
        issue(1, &[(2, APP)]),
        issue(2, &[]),
        issue(3, &[(2, APP)]),
        issue(4, &[(2, PERSON)]),
    ];
    let mut s = Sync::new(&issues, view);
    s.taken = [(1, 2), (3, 2), (4, 2)].into();
    for goes_on in [true, false] {
        s.takes_back = goes_on;
        assert_eq!(s.edges(), [(4, 2, By::PersonLink)], "{goes_on}");
        let r = s.report();
        assert_eq!((r.take_back.len(), r.stays.len()), (0, 0), "{r:?}");
        assert_eq!(r.roots[0].holds, [4]);
    }
}

/// #3 has the App's link to #2, which needs approval, and so has the epic #1.
#[test]
fn the_app_s_link_stays_when_the_next_pass_leaves_it() {
    let make = |three: State| {
        let mut view = loose(vec![at(2, State::NeedsApproval), at(3, three)]);
        view.epics = [epic(1, vec![])].into();
        let issues = [issue(1, &[(2, APP)]), issue(2, &[]), issue(3, &[(2, APP)])];
        Sync::new(&issues, view)
    };
    let on_two = || State::Waits(vec![2]);
    let goes = make(on_two());
    assert_eq!(goes.edges(), [(1, 2, By::AppLink), (3, 2, By::AppLink)]);
    let r = goes.report();
    assert_eq!(pairs(&r.take_back), [(1, 2), (3, 2)]);
    assert_eq!((r.verdict, r.stays.len()), (Verdict::NoDeadEnds, 0));

    // Tickets that industry does not manage, or a pass that failed.
    let not_ours = |mut s: Sync| {
        s.takes_back = false;
        s
    };
    // Its blocker did not read.
    let unread = |mut s: Sync| {
        s.work
            .retain(|i| workshop_sync::open_work::number_of(&i.ticket.digest.key) != Some(2));
        s.view.loose.remove(&2);
        s.view.unread.insert(2, None);
        s
    };
    // The code host refused both.
    let refused = |mut s: Sync| {
        s.stays = [(1, 2), (3, 2)].into();
        s
    };
    type Case<'a> = (&'a dyn Fn(Sync) -> Sync, Verdict, &'a [(u64, u64)]);
    let cases: [Case; 3] = [
        (&not_ours, Verdict::DeadEnds, &[]),
        (&unread, Verdict::NotRead, &[]),
        (&refused, Verdict::DeadEnds, &[(1, 2), (3, 2)]),
    ];
    for (change, verdict, stays) in cases {
        let s = change(make(on_two()));
        assert_eq!(s.edges(), [(3, 2, By::AppLinkStays)]);
        let r = s.report();
        assert_eq!(r.verdict, verdict, "{r:?}");
        assert!(r.take_back.is_empty(), "{r:?}");
        assert_eq!(pairs(&r.stays), stays);
        // One in review waits on nothing.
        let r = change(make(State::InReview)).report();
        assert!(r.take_back.is_empty() && r.roots.is_empty(), "{r:?}");
    }
}

/// A refused link that a person removed, or that a marker names now.
#[test]
fn a_refused_link_that_is_gone_is_not_said() {
    let mut named = issue(4, &[(2, APP)]);
    named["markers"] = json!([{"blocked": [2]}]);
    let view = loose(vec![
        at(2, State::CanStart),
        at(3, State::CanStart),
        waits(4, &[2]),
    ]);
    let mut s = Sync::new(&[issue(2, &[]), issue(3, &[]), named], view);
    s.stays = [(3, 2), (4, 2)].into();
    assert!(s.report().stays.is_empty());
}

#[test]
fn only_an_account_known_as_a_person_makes_a_person_s_link() {
    let view = || loose(vec![at(2, State::CanStart), waits(3, &[2])]);
    let by = |kind: Option<AccountKind>| {
        let mut s = Sync::new(&[issue(2, &[]), issue(3, &[(2, PERSON)])], view());
        for i in &mut s.work {
            let events = &mut i.ticket.history.items;
            match kind {
                Some(kind) => {
                    for e in events {
                        e.by.as_mut().unwrap().kind = kind;
                    }
                }
                None => events.clear(),
            }
        }
        s.edges()
    };
    for (kind, want) in [
        (Some(AccountKind::Person), By::PersonLink),
        (Some(AccountKind::Bot), By::UnknownLink),
        (Some(AccountKind::Unknown), By::UnknownLink),
        (Some(AccountKind::Ours), By::AppLink),
        (None, By::UnknownLink),
    ] {
        assert_eq!(by(kind), [(3, 2, want)], "{kind:?}");
    }
}

/// The marker that tehas counts names #2, and another does not read.
#[test]
fn the_counted_marker_is_read_beside_one_that_does_not_read() {
    let mut three = issue(3, &[(2, APP)]);
    three["comments"] = json!({"nodes": [
        {"author": {"login": "acme-owner"}, "editor": null, "body": "Hold.",
            "markers": [{"blocked": [2]}]}]});
    three["markers"] = json!([{"unreadable": "blocked"}]);
    let markers = BTreeSet::from(["acme-owner".to_owned()]);
    let counted = |v: &Value| {
        let open = items(std::slice::from_ref(v)).into_iter().map(|i| (3, i));
        workshop_sync::counted(&open.collect(), &markers)
    };
    assert!(counted(&three).is_empty(), "it is not marked as blocked");
    three["labels"] = json!({"nodes": [{"name": "tehas:blocked"}]});
    assert_eq!(counted(&three), [(3, vec![2])].into());
    let mut s = Sync::new(
        &[issue(2, &[]), three.clone()],
        loose(vec![at(2, State::CanStart), waits(3, &[2])]),
    );
    s.counted = counted(&three);
    assert_eq!(s.edges(), [(3, 2, By::UnknownLink), (3, 2, By::Marker)]);
    // Nobody whose marker counts wrote it.
    three["comments"]["nodes"][0]["author"]["login"] = json!("someone");
    assert!(counted(&three).is_empty());
}

#[test]
fn a_question_is_told_from_an_approval() {
    let mut two = issue(2, &[]);
    two["labels"] = json!({"nodes": [{"name": "tehas:question"}]});
    let issues = [two, issue(3, &[(2, PERSON)]), issue(4, &[])];
    let view = loose(vec![
        at(2, State::NeedsApproval),
        waits(3, &[2]),
        at(4, State::NeedsApproval),
    ]);
    let r = Sync::new(&issues, view).report();
    let roots: Vec<_> = r.roots.iter().map(|r| (r.issue, r.why)).collect();
    assert_eq!(roots, [(2, Why::Question)]);
    assert_eq!((r.factory.as_str(), r.read_at), ("shop", 1_800_000_000));
}

/// Every issue but the first waits on it, with a person's link.
#[test]
fn a_graph_over_its_limit_is_said_and_not_read_as_moving() {
    let n = queue::MOST as u64 + 1;
    let issues: Vec<Value> = std::iter::once(issue(1, &[]))
        .chain((2..=n).map(|i| issue(i, &[(1, PERSON)])))
        .collect();
    let mut all = vec![at(1, State::NeedsApproval)];
    all.extend((2..=n).map(|i| waits(i, &[1])));
    let r = Sync::new(&issues, loose(all)).report();
    let found = |m: Option<queue::TooMany>| m.map(|m| m.found);
    let want = Some(queue::MOST + 1);
    assert_eq!((found(r.limit.plan), found(r.limit.places)), (want, want));
    assert_eq!(r.verdict, Verdict::NotRead);
    assert!(r.not_read.is_some());
}
