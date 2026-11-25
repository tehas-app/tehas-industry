//! tehas's fake site as the ticket pages reach it (I4 slice 17): a World
//! the tests fill, and [`Counted`], the site over it that counts each
//! ticket's reads, and can slow them or hold them until a test lets go.
//!
//! The tests write their tickets as the 1.x read of an issue looked
//! ([`put`]): number, title, state, body, author, labels, comments with
//! their markers in the text, the label events and the closing pull
//! requests. [`put`] files that into the World as tehas's ports name it:
//! labels as marks, the markers read out of each comment, events in the
//! history, pull requests as changes that close the ticket. A comment's id
//! is its number, as GitHub's adapter gives it.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use github_client::legacy;
use serde_json::Value;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{
    At, Blocker, BlueprintNo, BlueprintWrites, Blueprints, Board, BoardAsk, Bound, Caller,
    ChangeAsk, ChangeItem, ChangeState, CloseReason, CodeHost, CodeHostWrites, CommentId, Got,
    Happened, Identity, Mark, MarkName, Marker, MeterRow, MillwrightAction, MillwrightMarker,
    OpenWork, QuestionKind, Realm, Report, Reports, Site, TargetId, TicketKey, TicketWrites,
    Tickets, Whole, WorkItem,
};

/// What runs before each read of a ticket, with its number: a test's
/// way to bring the World up to what another fake of it wrote.
type Before = Box<dyn Fn(&World, u64) + Send + Sync>;

/// What a [`Counted`] site and its boards share.
#[derive(Default)]
struct Shared {
    reads: Mutex<BTreeMap<u64, u32>>,
    slow: Mutex<Duration>,
    held: Mutex<bool>,
    before: Mutex<Option<Before>>,
    /// The id a test gave a comment, by the World's id of it.
    names: Mutex<BTreeMap<String, String>>,
}

/// A site over a World whose board counts each ticket's reads, and makes
/// each read wait `slow`, and while `held` is set, until it is cleared.
#[derive(Clone)]
pub struct Counted {
    world: World,
    inner: Arc<dyn Site>,
    shared: Arc<Shared>,
}

impl Counted {
    pub fn new(world: &World) -> Counted {
        Counted {
            world: world.clone(),
            inner: Arc::new(FakeSite::new(world)),
            shared: Arc::default(),
        }
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// This site as the workshop holds it.
    pub fn site(&self) -> Arc<dyn Site> {
        Arc::new(self.clone())
    }

    /// How many times ticket `n` was read.
    pub fn reads(&self, n: u64) -> u32 {
        self.shared
            .reads
            .lock()
            .unwrap()
            .get(&n)
            .copied()
            .unwrap_or(0)
    }

    /// Waits until ticket `n` was read `count` times.
    pub async fn read_times(&self, n: u64, count: u32) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while self.reads(n) < count {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("#{n} read {} times, not {count}", self.reads(n)));
    }

    pub fn set_slow(&self, d: Duration) {
        *self.shared.slow.lock().unwrap() = d;
    }

    pub fn hold(&self, held: bool) {
        *self.shared.held.lock().unwrap() = held;
    }

    /// Reads comment `world_id` as `id`, the number a test gave it.
    pub fn name(&self, named: &[(CommentId, String)]) {
        let mut names = self.shared.names.lock().unwrap();
        for (w, id) in named {
            names.insert(w.as_str().to_owned(), id.clone());
        }
    }

    /// Runs `f` before each read of a ticket.
    pub fn before_read(&self, f: impl Fn(&World, u64) + Send + Sync + 'static) {
        *self.shared.before.lock().unwrap() = Some(Box::new(f));
    }
}

impl Site for Counted {
    fn realms(&self) -> &[Realm] {
        self.inner.realms()
    }
    fn tickets(&self, by: &tehas_ports::Actor, c: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.inner.tickets(by, c)
    }
    fn ticket_writes(
        &self,
        by: &tehas_ports::Actor,
        c: Caller,
    ) -> Got<Box<dyn TicketWrites + Send>> {
        self.inner.ticket_writes(by, c)
    }
    fn blueprints(&self, by: &tehas_ports::Actor, c: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.inner.blueprints(by, c)
    }
    fn blueprint_writes(
        &self,
        by: &tehas_ports::Actor,
        c: Caller,
    ) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.inner.blueprint_writes(by, c)
    }
    fn code_host(&self, by: &tehas_ports::Actor, c: Caller) -> Got<Box<dyn CodeHost + Send>> {
        self.inner.code_host(by, c)
    }
    fn code_host_writes(
        &self,
        by: &tehas_ports::Actor,
        c: Caller,
    ) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.inner.code_host_writes(by, c)
    }
    fn identity(&self, by: &tehas_ports::Actor, c: Caller) -> Got<Box<dyn Identity + Send>> {
        self.inner.identity(by, c)
    }
    fn board(&self, by: &tehas_ports::Actor, c: Caller) -> Got<Box<dyn Board + Send>> {
        Ok(Box::new(CountedBoard {
            world: self.world.clone(),
            inner: self.inner.board(by, c)?,
            shared: Arc::clone(&self.shared),
        }))
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.inner.meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.inner.mark_name(mark)
    }
    fn marker_text(&self, marker: &Marker) -> String {
        self.inner.marker_text(marker)
    }
    fn until(&self, until: At) -> Arc<dyn Site> {
        self.inner.until(until)
    }
}

struct CountedBoard {
    world: World,
    inner: Box<dyn Board + Send>,
    shared: Arc<Shared>,
}

impl Reports for CountedBoard {
    fn take_reports(&mut self) -> Vec<Report> {
        self.inner.take_reports()
    }
}

impl Board for CountedBoard {
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork> {
        self.inner.open_work(ask, bound)
    }

    fn work_item(&mut self, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem> {
        if let TicketKey::Number(n) = key {
            *self
                .shared
                .reads
                .lock()
                .unwrap()
                .entry(n.get())
                .or_default() += 1;
            if let Some(f) = &*self.shared.before.lock().unwrap() {
                f(&self.world, n.get());
            }
        }
        let slow = *self.shared.slow.lock().unwrap();
        std::thread::sleep(slow);
        while *self.shared.held.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut item = self.inner.work_item(key, ask)?;
        numbered(&mut item, &self.shared.names.lock().unwrap());
        Ok(item)
    }

    fn closed_work(
        &mut self,
        ask: &BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.inner.closed_work(ask, since, bound)
    }

    fn target_work(
        &mut self,
        ask: &BoardAsk,
        target: &TargetId,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.inner.target_work(ask, target, bound)
    }

    fn open_changes(&mut self, ask: &ChangeAsk, bound: Bound) -> Got<Whole<ChangeItem>> {
        self.inner.open_changes(ask, bound)
    }

    fn as_blockers(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Blocker>)> {
        self.inner.as_blockers(numbers)
    }
}

/// The World names a comment `comment-<n>`; GitHub's adapter names it by
/// its number, which `tehas question` names it by too: the one the test
/// gave it, else `<n>`. Its links are GitHub's, as that adapter gives
/// them, since a page links out to GitHub alone.
fn numbered(item: &mut WorkItem, names: &BTreeMap<String, String>) {
    let n = match item.ticket.digest.key {
        TicketKey::Number(n) => n.get(),
        _ => 0,
    };
    let issue = format!("https://github.com/acme/acme-web/issues/{n}");
    item.ticket.digest.link = tehas_ports::WebLink::new(issue.clone()).unwrap();
    let fix = |c: &mut tehas_ports::Comment| {
        if let Some(id) = names.get(c.id.as_str()) {
            c.id = CommentId::new(id.clone());
        } else if let Some(n) = c.id.as_str().strip_prefix("comment-") {
            c.id = CommentId::new(n.to_owned());
        }
        c.link =
            tehas_ports::WebLink::new(format!("{issue}#issuecomment-{}", c.id.as_str())).unwrap();
    };
    item.notes.items.iter_mut().for_each(fix);
    for b in &mut item.blueprints {
        b.comments.items.iter_mut().for_each(fix);
    }
}

/// The time of a 1.x read's `createdAt`.
fn at(v: &Value) -> Option<At> {
    v.as_str()
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .map(|t| At::new(t.timestamp()))
}

/// The markers a test wrote into a comment's text, read out of it as
/// GitHub's adapter reads them, and the text left: the hold of industry's
/// first line, the millwright's decision and the factory's question.
pub fn read_markers(body: &str) -> (Vec<Marker>, String) {
    let hold = MarkName::new(queue::ticket::HOLD).unwrap();
    let (mut markers, rest) = legacy::read(body, &[&hold]);
    // The blocked markers are the queue's, read from the queue's copy.
    markers.retain(|m| matches!(m, Marker::Project { .. }));
    let mut kept = Vec::new();
    for line in rest.lines() {
        let t = line.trim();
        let Some(inner) = t
            .strip_prefix("<!-- tehas:")
            .and_then(|r| r.strip_suffix(" -->"))
        else {
            kept.push(line);
            continue;
        };
        let (kind, fields) = inner.split_once(' ').unwrap_or((inner, ""));
        let field = |k: &str| {
            fields
                .split(' ')
                .find_map(|f| f.strip_prefix(&format!("{k}=")))
        };
        let number = |k: &str| field(k).and_then(|v| v.parse::<u64>().ok());
        let read = match kind {
            "millwright" => number("issue")
                .and_then(BlueprintNo::new)
                .zip(field("action").and_then(action))
                .map(|(b, a)| Marker::Millwright(MillwrightMarker::new(b, a))),
            "question" => number("issue")
                .and_then(BlueprintNo::new)
                .zip(number("turn").and_then(|t| NonZeroU32::new(u32::try_from(t).ok()?)))
                .map(|(blueprint, turn)| Marker::Question {
                    kind: match field("kind") {
                        Some("park") => QuestionKind::Park,
                        Some("plan") => QuestionKind::Plan,
                        _ => QuestionKind::Unknown,
                    },
                    blueprint,
                    turn,
                }),
            _ => None,
        };
        match read {
            Some(m) => markers.push(m),
            None => kept.push(line),
        }
    }
    (markers, kept.join("\n"))
}

fn action(word: &str) -> Option<MillwrightAction> {
    Some(match word {
        "retry" => MillwrightAction::Retry,
        "change" => MillwrightAction::Change,
        "answer" => MillwrightAction::Answer,
        "finish" => MillwrightAction::Finish,
        "person" => MillwrightAction::Person,
        "ask" => MillwrightAction::Ask,
        _ => return None,
    })
}

/// Files `v`, an issue as the 1.x read gave it, into `world`: its number,
/// title, state, body, author and labels, each comment at its time with its
/// markers read out, its label and close events in its history, its
/// milestone as its target, and its closing pull requests as changes that
/// close it. A ticket the World holds already gets what `v` adds. The
/// answer pairs the World's id of each comment whose `url` named its
/// number with that number.
pub fn put(world: &World, v: &Value) -> Vec<(CommentId, String)> {
    let n = v["number"].as_u64().unwrap();
    if let Some(title) = v["milestone"]["title"].as_str() {
        world.clone().target(&format!("m-{title}"), title, None);
    }
    for p in v["closedByPullRequestsReferences"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let no = p["number"].as_u64().unwrap();
        let state = match (p["state"].as_str(), at(&p["mergedAt"])) {
            (_, Some(at)) => ChangeState::Merged {
                at,
                by: p["mergedBy"]["login"]
                    .as_str()
                    .map(|l| world.account(l, Realm::CodeHost)),
                commit: None,
            },
            (Some("CLOSED"), None) => ChangeState::Closed { at: world.now() },
            _ => ChangeState::Open,
        };
        let size = (p["additions"].as_u64(), p["deletions"].as_u64());
        let head = p["headRefName"]
            .as_str()
            .map_or_else(|| format!("work-{no}"), str::to_owned);
        world.clone().change(no, &head, |c| {
            let c = c.closes(n).state(state);
            match size {
                (None, None) => c,
                (a, d) => c.file(
                    "changed.rs",
                    u32::try_from(a.unwrap_or(0)).unwrap_or(u32::MAX),
                    u32::try_from(d.unwrap_or(0)).unwrap_or(u32::MAX),
                ),
            }
        });
    }
    let open = v["state"].as_str().is_none_or(|s| s == "OPEN");
    let labels: Vec<String> = v["labels"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| l["name"].as_str().map(str::to_owned))
        .collect();
    let events: Vec<(Happened, Option<String>, Option<At>)> = v["timelineItems"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|e| {
            let by = e["actor"]["login"].as_str().map(str::to_owned);
            let what = match e["__typename"].as_str()? {
                "LabeledEvent" => Happened::Marked(legacy::mark_of(e["label"]["name"].as_str()?)),
                "UnlabeledEvent" => {
                    Happened::Unmarked(legacy::mark_of(e["label"]["name"].as_str()?))
                }
                "ClosedEvent" => Happened::Closed {
                    reason: CloseReason::Done,
                    closer: None,
                },
                _ => return None,
            };
            Some((what, by, at(&e["createdAt"])))
        })
        .collect();
    let milestone = v["milestone"]["title"].as_str().map(|t| format!("m-{t}"));
    let parts: Vec<u64> = v["subIssues"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["number"].as_u64())
        .collect();
    let reason = match v["stateReason"].as_str() {
        Some("NOT_PLANNED") => CloseReason::NotPlanned,
        _ => CloseReason::Done,
    };
    world.clone().ticket(n, |t| {
        let mut t = t
            .title(v["title"].as_str().unwrap_or(""))
            .text(v["body"].as_str().unwrap_or(""));
        if let Some(a) = v["author"]["login"].as_str() {
            t = t.author(a);
        }
        for l in &labels {
            t = t.mark(legacy::mark_of(l));
        }
        if let Some(m) = &milestone {
            t = t.target(m);
        }
        for (what, by, when) in events {
            t = t.event(what, by.as_deref(), when);
        }
        for p in &parts {
            t = t.part(world.key(*p));
        }
        if !open {
            t = t.closed(reason);
        }
        t
    });
    let then = world.now();
    let mut named = Vec::new();
    for c in v["comments"]["nodes"].as_array().into_iter().flatten() {
        if let Some(when) = at(&c["createdAt"]) {
            world.set_now(when);
        }
        let who = c["author"]["login"]
            .as_str()
            .unwrap_or("someone")
            .to_owned();
        let (markers, body) = read_markers(c["body"].as_str().unwrap_or(""));
        world
            .clone()
            .ticket(n, |t| t.comment_marked(&who, &body, markers));
        let id = c["url"]
            .as_str()
            .and_then(|u| u.rsplit_once("#issuecomment-"))
            .map(|(_, id)| id.to_owned());
        if let (Some(id), Some(last)) = (id, comments_of(world, n).pop()) {
            named.push((last, id));
        }
    }
    world.set_now(then);
    named
}

/// The World's ids of ticket `n`'s comments, oldest first.
fn comments_of(world: &World, n: u64) -> Vec<CommentId> {
    use tehas_ports::{Actor, Depth, Scope};
    FakeSite::new(world)
        .board(&Actor::Ours(Scope::Full), Caller::new("workshop.test"))
        .and_then(|mut b| b.work_item(&world.key(n), &BoardAsk::new(Depth::All)))
        .map(|i| {
            i.ticket_comments()
                .items
                .iter()
                .map(|c| c.id.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// Makes ticket `n` of `world` carry `labels` and no other mark, as the
/// factory's account sets them, filing it first when the World has none.
pub fn set_labels(world: &World, n: u64, labels: &[String]) {
    use tehas_ports::{Actor, Scope};
    let key = world.key(n);
    let site = FakeSite::new(world);
    let caller = Caller::new("workshop.test");
    let held = site
        .tickets(&Actor::Ours(Scope::Full), caller)
        .and_then(|mut t| t.several(std::slice::from_ref(&key)).remove(0).1);
    let now: Vec<Mark> = match held {
        Ok(d) => d.marks,
        Err(_) => {
            world.clone().ticket(n, |t| t);
            Vec::new()
        }
    };
    let want: Vec<Mark> = labels.iter().map(|l| legacy::mark_of(l)).collect();
    let mut w = site
        .ticket_writes(&Actor::Ours(Scope::Full), caller)
        .unwrap();
    for m in now.iter().filter(|m| !want.contains(m)) {
        w.unmark(&key, m).unwrap();
    }
    for m in want.iter().filter(|m| !now.contains(m)) {
        w.mark(&key, m).unwrap();
    }
}

/// Files `v` into `world` in place of what it holds of that ticket: its
/// comments are those of `v` alone, and its marks `v`'s labels alone.
pub fn replace(world: &World, v: &Value) -> Vec<(CommentId, String)> {
    let n = v["number"].as_u64().unwrap();
    for id in comments_of(world, n) {
        world.delete_comment(&id);
    }
    let named = put(world, v);
    let labels: Vec<String> = v["labels"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| l["name"].as_str().map(str::to_owned))
        .collect();
    set_labels(world, n, &labels);
    named
}

/// Ticket `n` of `site`'s World as a page reads it, its comments numbered.
pub fn item(site: &Counted, n: u64) -> WorkItem {
    use tehas_ports::{Actor, Scope};
    let world = site.world();
    let mut board = site
        .board(&Actor::Ours(Scope::Read), Caller::new("workshop.test"))
        .unwrap();
    board
        .work_item(&world.key(n), &workshop::web::page_ask())
        .unwrap()
}

/// `issues`, as the 1.x queue read gave them, as the sync reads them
/// through the board (I4 slice 18): filed into one World by [`put`], each
/// read with the sync's ask.
pub fn queue_items(issues: &[Value]) -> Vec<WorkItem> {
    use tehas_ports::Site;
    let world = World::new();
    put_parts(&world, issues);
    for v in issues {
        put(&world, v);
    }
    let site = FakeSite::new(&world);
    let mut board = site
        .board(
            &workshop_sync::github::QUEUE_ACTOR,
            github_client::ports::WORKSHOP_SYNC,
        )
        .unwrap();
    issues
        .iter()
        .map(|v| {
            let n = v["number"].as_u64().unwrap();
            let mut item = board
                .work_item(&world.key(n), &workshop_sync::github::queue_ask())
                .unwrap_or_else(|o| panic!("#{n}: {o:?}"));
            numbered(&mut item, &BTreeMap::new());
            // The World files a ticket at its clock; the 1.x read named when.
            if let Some(created) = at(&v["createdAt"]) {
                item.ticket.digest.created = created;
            }
            item
        })
        .collect()
}

/// The open tickets by number, as the sync keeps them for the pages
/// (`Board::open_read`), from their 1.x reads.
pub fn open_items(issues: BTreeMap<u64, Value>) -> BTreeMap<u64, WorkItem> {
    let values: Vec<Value> = issues.into_values().collect();
    queue_items(&values)
        .into_iter()
        .map(|i| (crate::ports_fake::number_of(&i), i))
        .collect()
}

/// The number of a ticket the board read.
pub fn number_of(item: &WorkItem) -> u64 {
    match item.ticket.digest.key {
        TicketKey::Number(n) => n.get(),
        _ => 0,
    }
}

/// `issues`, as the 1.x closed-issues read gave them, as the achievements
/// read takes them through the board (I4 slice 18): each filed into one
/// World at its `closedAt`, so it closes then, and read with
/// `achievements::closed_ask`.
pub fn closed_items(issues: &[Value]) -> Vec<WorkItem> {
    use tehas_ports::Site;
    let world = World::new();
    put_parts(&world, issues);
    let then = world.now();
    for v in issues {
        if let Some(when) = at(&v["closedAt"]) {
            world.set_now(when);
        }
        put(&world, v);
    }
    world.set_now(then);
    let site = FakeSite::new(&world);
    let mut board = site
        .board(
            &workshop_sync::github::QUEUE_ACTOR,
            github_client::ports::WORKSHOP_ACHIEVEMENTS,
        )
        .unwrap();
    issues
        .iter()
        .map(|v| {
            let n = v["number"].as_u64().unwrap();
            board
                .work_item(&world.key(n), &workshop_sync::achievements::closed_ask())
                .unwrap_or_else(|o| panic!("#{n}: {o:?}"))
        })
        .collect()
}

/// `issues` by factory, read as [`closed_items`] reads them.
pub fn closed_by(
    issues: &std::collections::BTreeMap<String, Vec<Value>>,
) -> std::collections::BTreeMap<String, Vec<WorkItem>> {
    issues
        .iter()
        .map(|(f, v)| (f.clone(), closed_items(v)))
        .collect()
}

/// Files a bare open ticket for each part `issues` name that they do not
/// hold themselves, so a part reads with its state.
fn put_parts(world: &World, issues: &[Value]) {
    let held: Vec<u64> = issues.iter().filter_map(|v| v["number"].as_u64()).collect();
    for v in issues {
        for p in v["subIssues"]["nodes"].as_array().into_iter().flatten() {
            if let Some(n) = p["number"].as_u64()
                && !held.contains(&n)
            {
                world.clone().ticket(n, |t| t.title("part"));
            }
        }
    }
}

/// A site over another, for the wizard's calls as a person (I4 slice
/// 20b): what GitHub says a person's standing is can be set apart from the
/// World's account, since the World lets an account below `Write` close
/// and mark nothing, where GitHub lets an author close their own issue and
/// a triager close anyone's; a repository can be hidden from a person, as
/// GitHub hides a private one; and the factory's tokens can come from
/// another site, a real adapter's against a stand-in.
#[derive(Clone)]
pub struct PersonSite {
    inner: Arc<dyn Site>,
    tokens: Option<Arc<dyn Site>>,
    standing: Arc<Mutex<Option<tehas_ports::Standing>>>,
    standing_fails: Arc<Mutex<Option<tehas_ports::Outcome>>>,
    facts: Arc<Mutex<Option<tehas_ports::Outcome>>>,
    after: Arc<Mutex<Option<After>>>,
    logins: Arc<std::sync::atomic::AtomicU32>,
}

/// What runs once after the next read of a ticket: a test's way to change
/// the World between a press's read and its write.
type After = Box<dyn FnOnce() + Send>;

impl PersonSite {
    pub fn new(inner: Arc<dyn Site>) -> PersonSite {
        PersonSite {
            inner,
            tokens: None,
            standing: Arc::default(),
            standing_fails: Arc::default(),
            facts: Arc::default(),
            after: Arc::default(),
            logins: Arc::default(),
        }
    }

    /// Runs `f` once, right after the next read of a ticket.
    pub fn after_read(&self, f: impl FnOnce() + Send + 'static) {
        *self.after.lock().unwrap() = Some(Box::new(f));
    }

    /// The factory's tokens minted through `site`.
    pub fn with_tokens(mut self, site: Arc<dyn Site>) -> PersonSite {
        self.tokens = Some(site);
        self
    }

    /// Every account's standing, as GitHub would say it; None: the World's.
    pub fn set_standing(&self, s: Option<tehas_ports::Standing>) {
        *self.standing.lock().unwrap() = s;
    }

    /// The repository hidden from every person, as GitHub hides a private
    /// one from who may not read it.
    pub fn hide(&self, hidden: bool) {
        self.facts_fail(hidden.then_some(tehas_ports::Outcome::NotFound));
    }

    /// Every person's read of the repository answered with `o`.
    pub fn facts_fail(&self, o: Option<tehas_ports::Outcome>) {
        *self.facts.lock().unwrap() = o;
    }

    /// Every standing read answered with `o`.
    pub fn standing_fails(&self, o: Option<tehas_ports::Outcome>) {
        *self.standing_fails.lock().unwrap() = o;
    }

    /// How many accounts were asked for by login.
    pub fn logins_asked(&self) -> u32 {
        self.logins.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn site(&self) -> Arc<dyn Site> {
        Arc::new(self.clone())
    }
}

struct PersonIdentity {
    inner: Box<dyn Identity + Send>,
    tokens: Option<Box<dyn Identity + Send>>,
    standing: Option<tehas_ports::Standing>,
    fails: Option<tehas_ports::Outcome>,
    logins: Arc<std::sync::atomic::AtomicU32>,
}

impl Reports for PersonIdentity {
    fn take_reports(&mut self) -> Vec<Report> {
        self.inner.take_reports()
    }
}

impl Identity for PersonIdentity {
    fn me(&mut self) -> Got<tehas_ports::Account> {
        self.inner.me()
    }
    fn standing(&mut self, who: &tehas_ports::AccountId) -> Got<tehas_ports::Standing> {
        if let Some(o) = &self.fails {
            return Err(o.clone());
        }
        let s = self.inner.standing(who)?;
        Ok(self.standing.unwrap_or(s))
    }
    fn account(&mut self, who: &tehas_ports::AccountId) -> Got<tehas_ports::Account> {
        self.inner.account(who)
    }
    fn account_by_login(&mut self, login: &tehas_ports::Login) -> Got<tehas_ports::Account> {
        self.logins
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.account_by_login(login)
    }
    fn is_organisation(&mut self, name: &tehas_ports::Login) -> Got<bool> {
        self.inner.is_organisation(name)
    }
    fn assignable(&mut self, who: &tehas_ports::AccountId) -> Got<bool> {
        self.inner.assignable(who)
    }
    fn token(&mut self, scope: tehas_ports::Scope) -> Got<tehas_ports::Token> {
        match &mut self.tokens {
            Some(t) => t.token(scope),
            None => self.inner.token(scope),
        }
    }
    fn token_over(
        &mut self,
        scope: tehas_ports::Scope,
        projects: &[tehas_ports::ProjectName],
    ) -> Got<tehas_ports::Token> {
        match &mut self.tokens {
            Some(t) => t.token_over(scope, projects),
            None => self.inner.token_over(scope, projects),
        }
    }
    fn sign_in_link(&self, state: &tehas_ports::SignInState) -> Got<tehas_ports::WebLink> {
        self.inner.sign_in_link(state)
    }
    fn signed_in(
        &mut self,
        code: &tehas_ports::SignInCode,
    ) -> Got<(tehas_ports::Account, tehas_ports::Secret)> {
        self.inner.signed_in(code)
    }
}

impl Site for PersonSite {
    fn realms(&self) -> &[Realm] {
        self.inner.realms()
    }
    fn tickets(&self, by: &tehas_ports::Actor, c: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.inner.tickets(by, c)
    }
    fn ticket_writes(
        &self,
        by: &tehas_ports::Actor,
        c: Caller,
    ) -> Got<Box<dyn TicketWrites + Send>> {
        self.inner.ticket_writes(by, c)
    }
    fn blueprints(&self, by: &tehas_ports::Actor, c: Caller) -> Got<Box<dyn Blueprints + Send>> {
        self.inner.blueprints(by, c)
    }
    fn blueprint_writes(
        &self,
        by: &tehas_ports::Actor,
        c: Caller,
    ) -> Got<Box<dyn BlueprintWrites + Send>> {
        self.inner.blueprint_writes(by, c)
    }
    fn code_host(&self, by: &tehas_ports::Actor, c: Caller) -> Got<Box<dyn CodeHost + Send>> {
        if let Some(o) = self.facts.lock().unwrap().clone()
            && matches!(by, tehas_ports::Actor::Person(_))
        {
            return Err(o);
        }
        self.inner.code_host(by, c)
    }
    fn code_host_writes(
        &self,
        by: &tehas_ports::Actor,
        c: Caller,
    ) -> Got<Box<dyn CodeHostWrites + Send>> {
        self.inner.code_host_writes(by, c)
    }
    fn identity(&self, by: &tehas_ports::Actor, c: Caller) -> Got<Box<dyn Identity + Send>> {
        let tokens = match &self.tokens {
            Some(t) if matches!(by, tehas_ports::Actor::Ours(_)) => Some(t.identity(by, c)?),
            _ => None,
        };
        Ok(Box::new(PersonIdentity {
            inner: self.inner.identity(by, c)?,
            tokens,
            standing: *self.standing.lock().unwrap(),
            fails: self.standing_fails.lock().unwrap().clone(),
            logins: Arc::clone(&self.logins),
        }))
    }
    fn board(&self, by: &tehas_ports::Actor, c: Caller) -> Got<Box<dyn Board + Send>> {
        Ok(Box::new(AfterBoard {
            inner: self.inner.board(by, c)?,
            after: Arc::clone(&self.after),
        }))
    }
    fn meter(&self) -> Vec<MeterRow> {
        self.inner.meter()
    }
    fn mark_name(&self, mark: &Mark) -> String {
        self.inner.mark_name(mark)
    }
    fn marker_text(&self, marker: &Marker) -> String {
        self.inner.marker_text(marker)
    }
    fn until(&self, _until: At) -> Arc<dyn Site> {
        Arc::new(self.clone())
    }
}

struct AfterBoard {
    inner: Box<dyn Board + Send>,
    after: Arc<Mutex<Option<After>>>,
}

impl Reports for AfterBoard {
    fn take_reports(&mut self) -> Vec<Report> {
        self.inner.take_reports()
    }
}

impl Board for AfterBoard {
    fn open_work(&mut self, ask: &BoardAsk, bound: Bound) -> Got<OpenWork> {
        self.inner.open_work(ask, bound)
    }
    fn work_item(&mut self, key: &TicketKey, ask: &BoardAsk) -> Got<WorkItem> {
        let item = self.inner.work_item(key, ask);
        let after = self.after.lock().unwrap().take();
        if let Some(f) = after {
            f();
        }
        item
    }
    fn closed_work(
        &mut self,
        ask: &BoardAsk,
        since: At,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.inner.closed_work(ask, since, bound)
    }
    fn target_work(
        &mut self,
        ask: &BoardAsk,
        target: &TargetId,
        bound: Bound,
    ) -> Got<Whole<(TicketKey, Got<WorkItem>)>> {
        self.inner.target_work(ask, target, bound)
    }
    fn open_changes(&mut self, ask: &ChangeAsk, bound: Bound) -> Got<Whole<ChangeItem>> {
        self.inner.open_changes(ask, bound)
    }
    fn as_blockers(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Blocker>)> {
        self.inner.as_blockers(numbers)
    }
}
