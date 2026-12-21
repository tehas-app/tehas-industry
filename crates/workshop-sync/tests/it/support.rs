//! What the passes' tests share: [`Hubbed`], a `Hub` with a real board and
//! store and nothing of the App's pages, so a pass runs without a route;
//! and [`work_item`], a ticket as the board reads it for its page, from
//! tehas's fake World.

use std::sync::Arc;

use queue::View;
use tokio::sync::broadcast;
use wire::View as Status;
use workshop_sessions::Sink;
use workshop_sync::AchievementsLines as Lines;
use workshop_sync::Hub;
use workshop_sync::Store;
use workshop_sync::milestones;
use workshop_sync::ticket_chat::Fut;
use workshop_sync::{Board, BoardChange as Change, Usage};

/// The App as a pass's test needs it: its notes and syncs are the board's
/// and the store's, as the App's are. What is the App's own is kept
/// plainly: the status as read (the App also notes its alerts) and the usage
/// answer (the App also keeps the panel's colours). The tests of what the
/// App adds run on the App, in the workshop.
pub struct Hubbed {
    store: Arc<Store>,
    board: Board,
}

impl Hubbed {
    /// A hub of `tabs`, each with its session's sink, keeping its lines in
    /// `store` and telling `notify` of each.
    pub fn new(
        store: Arc<Store>,
        notify: broadcast::Sender<(String, i64)>,
        tabs: Vec<(String, Arc<dyn Sink>)>,
    ) -> Arc<Hubbed> {
        Arc::new(Hubbed {
            store,
            board: Board::new(notify, tabs, Default::default()),
        })
    }
}

impl Hub for Hubbed {
    fn board(&self) -> &Board {
        &self.board
    }

    fn note(&self, factory: &str, text: &str) {
        self.board.note(&self.store, factory, text);
    }

    fn synced<'a>(
        &'a self,
        factory: &'a str,
        view: View,
        next: Vec<u64>,
        read_at: i64,
    ) -> Fut<'a, ()> {
        Box::pin(self.board.synced(&self.store, factory, view, next, read_at))
    }

    fn set_status(&self, status: Status) {
        *self.board.status.lock().unwrap() = Some(status);
    }

    fn set_usage(&self, answer: wire::Answer, at: i64) -> Result<(), String> {
        let read = Usage::read(answer)?;
        let mut k = self.board.usage.lock().unwrap();
        k.last = Some((read, at));
        k.failed = false;
        drop(k);
        let _ = self.board.changes.send(Change::Usage);
        Ok(())
    }

    // Nothing here presses for a milestones pass: the loop's own start runs
    // the one a test reads.
    fn milestones_wanted(&self, _factory: &str) -> Option<Arc<tokio::sync::Notify>> {
        Some(Arc::default())
    }

    fn milestones_read(&self, _factory: &str, _read: Result<milestones::View, String>) {}

    fn lineup(&self, _f: &str) -> Option<milestones::Lineup> {
        None
    }

    fn refilled(&self, _f: &str, _r: milestones::Refilled) {}

    // No read of an issue is kept here: the streams alone hear.
    fn tickets_changed(&self, f: &str, issues: &[u64]) {
        for n in issues {
            let _ = self.board.changes.send(Change::Ticket(f.to_owned(), *n));
        }
    }
}

/// The gate's history of `lines`, lines of tehas history as the gate prints
/// them, kept as a pass keeps it (`Lines::of`). A line that does not read as
/// a cycle is counted, as gate-client counts it.
pub(crate) fn history_lines(lines: Vec<serde_json::Value>, none: bool) -> Lines {
    let all = lines.len();
    let cycles: Vec<factory_api::Cycle> = lines
        .into_iter()
        .filter_map(|l| serde_json::from_value(l).ok())
        .collect();
    Lines::of(gate_client::GateHistory {
        unreadable: all - cycles.len(),
        cycles,
        none,
    })
}

/// Ticket `n` of `world` as the board reads it for the ticket page: its
/// newest notes, its approvals and closes, and the changes that close it.
pub fn work_item(world: &tehas_ports::fake::World, n: u64) -> tehas_ports::WorkItem {
    use std::num::NonZeroU32;
    use tehas_ports::{
        Actor, BoardAsk, Caller, ChangeStates, Depth, HappenedKind, Scope, Site, Window,
    };
    let last = NonZeroU32::new(100).unwrap();
    let mut ask = BoardAsk::new(Depth::Last { notes: last });
    ask.history_by_kind = vec![
        (HappenedKind::Marked, Window::Last(last)),
        (HappenedKind::Closed, Window::Last(last)),
    ];
    ask.changes = Some((ChangeStates::All, Window::Last(NonZeroU32::new(5).unwrap())));
    let site = tehas_ports::fake::FakeSite::new(world);
    let mut board = site
        .board(&Actor::Ours(Scope::Read), Caller::new("workshop-sync.test"))
        .unwrap();
    board.work_item(&world.key(n), &ask).unwrap()
}

/// The factory the queue tests read.
pub const REPO: &str = "acme/acme-web";

/// The time of a 1.x read's `createdAt` and the like.
pub fn at_of(v: &serde_json::Value) -> Option<tehas_ports::At> {
    v.as_str()
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .map(|t| tehas_ports::At::new(t.timestamp()))
}

/// The account `login` names in `world`: an App's (`[bot]`) is a
/// program's.
fn account_of(world: &tehas_ports::fake::World, login: &str) -> tehas_ports::Account {
    let mut a = world.account(login, tehas_ports::Realm::Tickets);
    if login.ends_with("[bot]") {
        a.kind = tehas_ports::AccountKind::Bot;
    }
    a
}

/// What a 1.x timeline node says happened, by whom and when.
fn happened(
    e: &serde_json::Value,
) -> Option<(
    tehas_ports::Happened,
    Option<String>,
    Option<tehas_ports::At>,
)> {
    use queue::ticket::mark_of;
    use tehas_ports::{Happened, Item, Kind, Ref};
    let what = match e["__typename"].as_str()? {
        "LabeledEvent" => Happened::Marked(mark_of(e["label"]["name"].as_str()?)),
        "UnlabeledEvent" => Happened::Unmarked(mark_of(e["label"]["name"].as_str()?)),
        "IssueTypeAddedEvent" | "IssueTypeChangedEvent" => Happened::Kind(Some(Kind::named(
            e["issueType"]["name"].as_str().unwrap_or("Task"),
        ))),
        "IssueTypeRemovedEvent" => Happened::Kind(None),
        "BlockedByAddedEvent" => {
            let b = &e["blockingIssue"];
            let n = b["number"].as_u64()?;
            let elsewhere = b["repository"]["nameWithOwner"]
                .as_str()
                .is_some_and(|r| !r.eq_ignore_ascii_case(REPO));
            if elsewhere {
                return None;
            }
            Happened::BlockerAdded(Ref::Here(Item::Ticket(tehas_ports::TicketKey::Number(
                std::num::NonZeroU64::new(n)?,
            ))))
        }
        "ClosedEvent" => Happened::Closed {
            reason: tehas_ports::CloseReason::Done,
            closer: None,
        },
        _ => return None,
    };
    let by = e["actor"]["login"].as_str().map(|l| {
        // GraphQL names an App by its bare slug, with its type beside it.
        if e["actor"]["__typename"] == "Bot" && !l.ends_with("[bot]") {
            format!("{l}[bot]")
        } else {
            l.to_owned()
        }
    });
    Some((what, by, at_of(&e["createdAt"])))
}

/// Files `v`, an issue as the 1.x queue read gave it, into `world`: its
/// title, state, body as given, author, labels as marks, type,
/// milestone as a target, sub-issues as parts, links as blockers, label,
/// type and link events, comments as given, and the pull
/// requests that close it as changes with their labels as marks.
pub fn put(world: &tehas_ports::fake::World, v: &serde_json::Value) {
    use queue::ticket::mark_of;
    use tehas_ports::{ChangeState, CloseReason, Item, Kind, TicketKey};
    let nodes = |v: &serde_json::Value| v["nodes"].as_array().cloned().unwrap_or_default();
    let n = v["number"].as_u64().unwrap();
    let key = |n: u64| TicketKey::Number(std::num::NonZeroU64::new(n.max(1)).unwrap());
    for e in nodes(&v["timelineItems"])
        .iter()
        .chain(&nodes(&v["linkEvents"]))
    {
        if let Some(l) = e["actor"]["login"].as_str()
            && e["actor"]["__typename"] == "Bot"
        {
            let l = if l.ends_with("[bot]") {
                l.to_owned()
            } else {
                format!("{l}[bot]")
            };
            // The fixture names the factory's own account (`"ours": true`):
            // the site tells it by its type and id, never by its login.
            let kind = if e["actor"]["ours"] == true {
                tehas_ports::AccountKind::Ours
            } else {
                tehas_ports::AccountKind::Bot
            };
            world
                .clone()
                .with_account(&l, kind, tehas_ports::Standing::None);
        }
    }
    if let Some(title) = v["milestone"]["title"].as_str() {
        let id = v["milestone"]["number"].as_u64().unwrap_or(1).to_string();
        world
            .clone()
            .target(&id, title, at_of(&v["milestone"]["dueOn"]));
    }
    for p in nodes(&v["closedByPullRequestsReferences"]) {
        let no = p["number"].as_u64().unwrap();
        let state = match (p["state"].as_str(), at_of(&p["mergedAt"])) {
            (_, Some(at)) => ChangeState::Merged {
                at,
                by: None,
                commit: None,
            },
            (Some("CLOSED"), None) => ChangeState::Closed { at: world.now() },
            _ if p["merged"] == true => ChangeState::Merged {
                at: world.now(),
                by: None,
                commit: None,
            },
            _ => ChangeState::Open,
        };
        let head = p["headRefName"]
            .as_str()
            .map_or_else(|| format!("work-{no}"), str::to_owned);
        let labels: Vec<String> = nodes(&p["labels"])
            .iter()
            .filter_map(|l| l["name"].as_str().map(str::to_owned))
            .collect();
        let (added, deleted) = (p["additions"].as_u64(), p["deletions"].as_u64());
        world.clone().change(no, &head, |c| {
            let mut c = c.closes(n).state(state);
            for l in &labels {
                c = c.mark(mark_of(l));
            }
            if added.is_some() || deleted.is_some() {
                let a = u32::try_from(added.unwrap_or(0)).unwrap_or(u32::MAX);
                let d = u32::try_from(deleted.unwrap_or(0)).unwrap_or(u32::MAX);
                c = c.file("changed.rs", a, d);
            }
            c
        });
    }
    let labels: Vec<String> = nodes(&v["labels"])
        .iter()
        .filter_map(|l| l["name"].as_str().map(str::to_owned))
        .collect();
    let events: Vec<_> = nodes(&v["timelineItems"])
        .iter()
        .chain(&nodes(&v["linkEvents"]))
        .filter_map(happened)
        .collect();
    let body = v["body"].as_str().unwrap_or("").to_owned();
    let open = v["state"].as_str().is_none_or(|s| s == "OPEN");
    let reason = match v["stateReason"].as_str() {
        Some("NOT_PLANNED") => CloseReason::NotPlanned,
        _ => CloseReason::Done,
    };
    world.clone().ticket(n, |t| {
        let mut t = t.title(v["title"].as_str().unwrap_or("")).text(&body);
        for m in markers_of(&v["markers"]) {
            t = t.marker(m);
        }
        if let Some(a) = v["author"]["login"].as_str() {
            t = t.author(a);
        }
        for l in &labels {
            t = t.mark(mark_of(l));
        }
        if let Some(k) = v["issueType"]["name"].as_str() {
            t = t.kind(Kind::named(k));
        }
        if v["milestone"]["title"].is_string() {
            t = t.target(&v["milestone"]["number"].as_u64().unwrap_or(1).to_string());
        }
        for s in nodes(&v["subIssues"]) {
            if let Some(p) = s["number"].as_u64() {
                t = t.part(key(p));
            }
        }
        for b in nodes(&v["blockedBy"]) {
            t = t.blocker(Item::Ticket(key(b["number"].as_u64().unwrap_or(1))));
        }
        for (what, by, when) in events {
            t = t.event(what, by.as_deref(), when);
        }
        if !open {
            t = t.closed(reason);
        }
        t
    });
    let then = world.now();
    for c in nodes(&v["comments"]) {
        if let Some(when) = at_of(&c["createdAt"]) {
            world.set_now(when);
        }
        let who = c["author"]["login"]
            .as_str()
            .unwrap_or("someone")
            .to_owned();
        let body = c["body"].as_str().unwrap_or("");
        let markers = markers_of(&c["markers"]);
        world.clone().ticket(n, |t| {
            if markers.is_empty() {
                t.comment(&who, body)
            } else {
                t.comment_marked(&who, body, markers)
            }
        });
    }
    world.set_now(then);
}

/// The markers a fixture node names beside its words, each one a value of
/// the port's own type, never read out of a text:
/// `{"blocked": [2, 3]}`, `{"unreadable": "blocked"}`, `{"bare": [2]}`,
/// `{"hold": {"by": "jules", "waited_on": [4]}}`,
/// `{"millwright": {"issue": 431, "action": "ask"}}`,
/// `{"park": {"issue": 7, "step": "build", "kind": "stop", "sig": "0123...ef"}}`.
/// A millwright action outside the port's set gives the unreadable marker of
/// its kind, as the adapter's read did.
pub fn markers_of(v: &serde_json::Value) -> Vec<tehas_ports::Marker> {
    use tehas_ports::{
        BlueprintNo, Marker, MarkerKind, MarkerWord, MillwrightAction, MillwrightMarker,
        ParkMarker, Ref, Sha256, TicketKey,
    };
    let nums = |v: &serde_json::Value| -> Vec<u64> {
        v.as_array()
            .map(|a| a.iter().filter_map(|x| x.as_u64()).collect())
            .unwrap_or_default()
    };
    let here = |n: u64| {
        Ref::Here(TicketKey::Number(
            std::num::NonZeroU64::new(n.max(1)).unwrap(),
        ))
    };
    v.as_array()
        .into_iter()
        .flatten()
        .map(|m| {
            if let Some(by) = m.get("blocked") {
                return Marker::Blocked {
                    by: nums(by).into_iter().map(here).collect(),
                };
            }
            if let Some(read) = m.get("bare") {
                let by = nums(read).into_iter().map(here).collect();
                return Marker::Bare {
                    kind: MarkerKind::Blocked,
                    read: Some(Box::new(Marker::Blocked { by })),
                };
            }
            if let Some(h) = m.get("hold") {
                return queue::ticket::hold_marker(
                    h["by"].as_str().unwrap_or(""),
                    &nums(&h["waited_on"]),
                );
            }
            if let Some(w) = m.get("millwright") {
                let no = BlueprintNo::new(w["issue"].as_u64().unwrap_or(1)).unwrap();
                let action = match w["action"].as_str().unwrap_or("") {
                    "retry" => MillwrightAction::Retry,
                    "change" => MillwrightAction::Change,
                    "answer" => MillwrightAction::Answer,
                    "finish" => MillwrightAction::Finish,
                    "person" => MillwrightAction::Person,
                    "ask" => MillwrightAction::Ask,
                    _ => {
                        return Marker::Unreadable {
                            kind: MarkerKind::Millwright,
                        };
                    }
                };
                return Marker::Millwright(MillwrightMarker::new(no, action));
            }
            if let Some(p) = m.get("park") {
                let mut park = ParkMarker::new(
                    BlueprintNo::new(p["issue"].as_u64().unwrap_or(1)).unwrap(),
                    Sha256::new(p["sig"].as_str().unwrap_or("")).unwrap(),
                );
                park.step = MarkerWord::new(p["step"].as_str().unwrap_or("")).unwrap();
                park.kind = MarkerWord::new(p["kind"].as_str().unwrap_or("")).unwrap();
                return Marker::Park(park);
            }
            match m["unreadable"].as_str() {
                Some("millwright") => Marker::Unreadable {
                    kind: MarkerKind::Millwright,
                },
                _ => Marker::Unreadable {
                    kind: MarkerKind::Blocked,
                },
            }
        })
        .collect()
}

/// `item` with what the World cannot hold put back from `v`, its 1.x read:
/// each comment's editor, each link's state and repository, the
/// milestone's state, the times, and the address.
pub fn patched(
    world: &tehas_ports::fake::World,
    mut item: tehas_ports::WorkItem,
    v: &serde_json::Value,
) -> tehas_ports::WorkItem {
    use tehas_ports::{BlockerState, Item, ItemName, ProjectName, Ref, TicketKey};
    let nodes = |v: &serde_json::Value| v["nodes"].as_array().cloned().unwrap_or_default();
    let comments = nodes(&v["comments"]);
    let notes = if item.ticket.digest.key.same_item().is_some() && !item.blueprints.is_empty() {
        &mut item.blueprints[0].comments.items
    } else {
        &mut item.notes.items
    };
    for (c, v) in notes.iter_mut().zip(&comments) {
        if let Some(e) = v["editor"]["login"].as_str() {
            c.editor = Some(account_of(world, e));
        }
        if let Some(a) = v["author"]["login"].as_str() {
            c.author = Some(account_of(world, a));
        }
    }
    for (b, v) in item.ticket.blockers.iter_mut().zip(nodes(&v["blockedBy"])) {
        b.state = match v["state"].as_str() {
            Some("OPEN") => BlockerState::Open,
            _ => BlockerState::Closed,
        };
        let n = v["number"].as_u64().unwrap_or(0);
        let repo = v["repository"]["nameWithOwner"].as_str().unwrap_or(REPO);
        b.on = if repo.eq_ignore_ascii_case(REPO) {
            Ref::Here(Item::Ticket(TicketKey::Number(
                std::num::NonZeroU64::new(n.max(1)).unwrap(),
            )))
        } else {
            Ref::Elsewhere {
                project: ProjectName::new(repo),
                item: ItemName::new(n.to_string()),
            }
        };
    }
    if let Some(t) = item.ticket.digest.target.as_mut() {
        t.open = Some(v["milestone"]["state"].as_str().is_none_or(|s| s == "OPEN"));
        t.due = at_of(&v["milestone"]["dueOn"]);
    }
    if let Some(at) = at_of(&v["createdAt"]) {
        item.ticket.digest.created = at;
    }
    if let Some(at) = at_of(&v["updatedAt"]) {
        item.ticket.digest.updated = at;
    }
    if let Some(at) = at_of(&v["closedAt"]) {
        item.ticket.closed = Some(at);
    }
    if let Some(url) = v["url"].as_str() {
        item.ticket.digest.link = tehas_ports::WebLink::new(url).unwrap();
    }
    item
}

/// Ticket `n` of `world` as a sync reads it.
pub fn queue_item(
    world: &tehas_ports::fake::World,
    n: u64,
) -> tehas_ports::Got<tehas_ports::WorkItem> {
    use tehas_ports::Site;
    let site = tehas_ports::fake::FakeSite::new(world);
    let mut board = site
        .board(
            &workshop_sync::open_work::QUEUE_ACTOR,
            port_site::callers::WORKSHOP_SYNC,
        )
        .unwrap();
    board.work_item(&world.key(n), &workshop_sync::open_work::queue_ask())
}

/// `issues`, 1.x reads, as a sync reads them through the board, each from
/// a World that holds them all.
pub fn items(issues: &[serde_json::Value]) -> Vec<tehas_ports::WorkItem> {
    let world = tehas_ports::fake::World::new();
    for v in issues {
        put(&world, v);
    }
    issues
        .iter()
        .map(|v| {
            let n = v["number"].as_u64().unwrap();
            let got = queue_item(&world, n).unwrap_or_else(|o| panic!("#{n}: {o:?}"));
            patched(&world, got, v)
        })
        .collect()
}

/// One issue, a 1.x read, as a sync reads it.
pub fn item(v: &serde_json::Value) -> tehas_ports::WorkItem {
    let mut v = v.clone();
    if v["number"].as_u64().is_none() {
        v["number"] = serde_json::json!(1);
    }
    items(std::slice::from_ref(&v)).remove(0)
}

/// The issues of 1.x queue read pages (`data.repository.issues.nodes`).
pub fn issues_of_pages(pages: &[serde_json::Value]) -> Vec<serde_json::Value> {
    pages
        .iter()
        .flat_map(|p| {
            p["data"]["repository"]["issues"]["nodes"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect()
}

/// A World holding `issues`, 1.x reads, and the queue site over it, as the
/// sync reads a factory: tehas's fake site, which keeps nothing.
pub fn queue_of(
    issues: &[serde_json::Value],
) -> (
    workshop_sync::open_work::QueueSite,
    tehas_ports::fake::World,
) {
    let world = tehas_ports::fake::World::new();
    for v in issues {
        put(&world, v);
    }
    let site: std::sync::Arc<dyn tehas_ports::Site> =
        std::sync::Arc::new(tehas_ports::fake::FakeSite::new(&world));
    (workshop_sync::open_work::QueueSite::new(site), world)
}

/// The nodes of a 1.x closed-issues read, as the achievements read gives
/// them through the board (`Board::closed_work` with
/// `achievements::closed_ask`), each read from a World that holds them all.
/// A node GitHub would not list as a closed issue (a pull request) is left
/// out. A close the node does not say was completed is not planned; a
/// close time that does not read is none. The pull requests that close
/// each are numbered apart from the issues, as GitHub numbers them, since
/// the World's tickets and changes share one number space.
pub fn closed_items(nodes: &[serde_json::Value]) -> Vec<tehas_ports::WorkItem> {
    use tehas_ports::Site;
    let world = tehas_ports::fake::World::new();
    let mut kept = Vec::new();
    for v in nodes {
        if v["__typename"].as_str().is_some_and(|t| t != "Issue") {
            continue;
        }
        let Some(n) = v["number"].as_u64() else {
            continue;
        };
        let mut v = v.clone();
        if v["state"] == "CLOSED" && v["stateReason"] != "COMPLETED" {
            v["stateReason"] = serde_json::json!("NOT_PLANNED");
        }
        if let Some(prs) = v
            .pointer_mut("/closedByPullRequestsReferences/nodes")
            .and_then(serde_json::Value::as_array_mut)
        {
            for p in prs {
                let no = p["number"].as_u64().unwrap_or(0);
                p["number"] = serde_json::json!(900_000 + no);
            }
        }
        put(&world, &v);
        kept.push((n, v));
    }
    let site = tehas_ports::fake::FakeSite::new(&world);
    let mut board = site
        .board(
            &workshop_sync::open_work::QUEUE_ACTOR,
            port_site::callers::WORKSHOP_ACHIEVEMENTS,
        )
        .unwrap();
    kept.into_iter()
        .map(|(n, v)| {
            let mut item = board
                .work_item(&world.key(n), &workshop_sync::closed_ask())
                .unwrap_or_else(|o| panic!("#{n}: {o:?}"));
            item.ticket.closed = at_of(&v["closedAt"]);
            item
        })
        .collect()
}

/// [`closed_items`] of each factory's nodes.
pub fn closed_by_factory(
    issues: &std::collections::BTreeMap<String, Vec<serde_json::Value>>,
) -> std::collections::BTreeMap<String, Vec<tehas_ports::WorkItem>> {
    issues
        .iter()
        .map(|(f, nodes)| (f.clone(), closed_items(nodes)))
        .collect()
}
