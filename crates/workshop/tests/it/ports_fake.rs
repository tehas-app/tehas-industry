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
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::{
    AccountKind, Actor, At, BlueprintNo, Board, BoardAsk, Caller, ChangeState, CloseReason,
    CommentId, Got, Happened, Identity, Mark, MarkName, Marker, MillwrightAction, MillwrightMarker,
    Outcome, Passing, QuestionKind, Realm, Report, Reports, Sent, Site, Standing, TicketKey,
    WorkItem,
};

use workshop::web::App;
use workshop_auth::Person;
use workshop_sync::ticket_chat::Setup;

/// The user token string the laws give a person when they sign a session.
/// The value is its own: the port hands each sign in its own credential,
/// so only its being set and distinct matters to the rig.
pub const USER_TOKEN: &str = "gho_fakeuser";

/// The code host for `repos`, each a factory and its repository, all of them
/// public: anybody reads them, and so do `people`, whom their factories take
/// work from. The workshop is told of the factories beside it.
pub async fn all_public(app: &App, repos: &[(&str, &str)], people: &[&Person]) {
    let world = people.iter().fold(World::new(), |world, p| {
        let world = world.with_account(&p.login, AccountKind::Person, Standing::Read);
        world.person(p.key(), p.login.as_str())
    });
    let setup = |(f, repo): &(&str, &str)| Setup {
        factory: (*f).to_owned(),
        repo: (*repo).to_owned(),
        tickets: settings::Tickets::Labels,
        markers: people.iter().map(|p| p.login.clone()).collect(),
        machine: Default::default(),
    };
    let site = |(f, _): &(&str, &str)| -> (String, Arc<dyn Site>) {
        ((*f).to_owned(), Arc::new(FakeSite::new(&world)))
    };
    let sites: BTreeMap<String, Arc<dyn Site>> = repos.iter().map(site).collect();
    app.keep_tickets(repos.iter().map(setup).collect(), sites.clone());
    app.read_public_words(&sites).await;
}

/// What a [`Counted`] site and its boards share.
#[derive(Default)]
struct Shared {
    reads: Mutex<BTreeMap<u64, u32>>,
    slow: Mutex<Duration>,
    held: Mutex<bool>,
    /// The ticket whose next read waits, and what lets it go on.
    next: Mutex<Option<(u64, std::sync::mpsc::Receiver<()>)>>,
    /// The id a test gave a comment, by the World's id of it.
    names: Mutex<BTreeMap<String, String>>,
    /// What the code host answers each person here, by login, when they ask
    /// for the repository; a person not here is answered by the World.
    told: Mutex<BTreeMap<String, tehas_ports::Outcome>>,
    /// Where the writes of a step end.
    stops: crate::ports_forward::Stops,
}

/// A site over a World whose board counts each ticket's reads, and makes
/// each read wait `slow`, and while `held` is set, until it is cleared.
#[derive(Clone)]
pub struct Counted {
    world: World,
    pass: Arc<crate::ports_forward::PassSite>,
    shared: Arc<Shared>,
}

impl Counted {
    pub fn new(world: &World) -> Counted {
        let shared: Arc<Shared> = Arc::default();
        let mut hooks = crate::ports_forward::Hooks::default();
        let s = Arc::clone(&shared);
        hooks.board = Some(Arc::new(
            move |site: &dyn Site, by: &tehas_ports::Actor, c| {
                let inner = site.board(by, c)?;
                Ok(Box::new(crate::ports_forward::PassBoard::new(
                    inner,
                    counted(Arc::clone(&s)),
                )))
            },
        ));
        let s = Arc::clone(&shared);
        hooks.code_host = Some(Arc::new(move |site: &dyn Site, by, c| {
            if matches!(by, Actor::Person(_)) && !s.told.lock().unwrap().is_empty() {
                let login = site.identity(by, c)?.me()?.login;
                if let Some(o) = s.told.lock().unwrap().get(login.as_str()) {
                    return Err(o.clone());
                }
            }
            site.code_host(by, c)
        }));
        // A note's id is the same on writing as on reading.
        let s = Arc::clone(&shared);
        hooks.ticket_writes = Some(Arc::new(move |site: &dyn Site, by, c| {
            let s = Arc::clone(&s);
            Ok(Box::new(crate::ports_forward::PassWrites::naming(
                site.ticket_writes(by, c)?,
                Box::new({
                    let s = Arc::clone(&s);
                    move |id| read_as(&id, &s.names.lock().unwrap())
                }),
                Arc::clone(&s.stops),
            )))
        }));
        // The view with a deadline is told the same.
        hooks.until = Some(Arc::new(|pass, until| {
            Arc::new(pass.rebase(pass.inner().until(until)))
        }));
        Counted {
            world: world.clone(),
            pass: Arc::new(crate::ports_forward::PassSite::with(
                Arc::new(FakeSite::new(world)),
                hooks,
            )),
            shared,
        }
    }

    pub fn world(&self) -> &World {
        &self.world
    }

    /// This site as the workshop holds it.
    pub fn site(&self) -> Arc<dyn Site> {
        self.pass.clone()
    }

    /// From now on the code host answers `login` with `o` when they ask for
    /// the repository; None: as the World does.
    pub fn tell(&self, login: &str, o: Option<tehas_ports::Outcome>) {
        let mut told = self.shared.told.lock().unwrap();
        match o {
            Some(o) => told.insert(login.to_owned(), o),
            None => told.remove(login),
        };
    }

    /// Ends the writes of steps where `stop` says, once.
    pub(crate) fn stop(&self, stop: crate::ports_forward::Stop) {
        *self.shared.stops.lock().unwrap() = Some(stop);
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

    /// Holds the next read of ticket `n` alone, until the answer is sent to.
    /// Dropped, that read has no answer in time.
    pub fn hold_next(&self, n: u64) -> std::sync::mpsc::Sender<()> {
        let (go, wait) = std::sync::mpsc::channel();
        *self.shared.next.lock().unwrap() = Some((n, wait));
        go
    }

    /// Reads comment `world_id` as `id`, the number a test gave it.
    pub fn name(&self, named: &[(CommentId, String)]) {
        let mut names = self.shared.names.lock().unwrap();
        for (w, id) in named {
            names.insert(w.as_str().to_owned(), id.clone());
        }
    }
}

/// The counting, slowing and holding read of one ticket, for [`Counted`]'s
/// board: its hook on [`crate::ports_forward::PassBoard`].
fn counted(
    shared: Arc<Shared>,
) -> impl FnMut(&mut (dyn Board + Send), &TicketKey, &BoardAsk) -> Got<WorkItem> + Send {
    move |inner, key, ask| {
        if let TicketKey::Number(n) = key {
            let next = shared.next.lock().unwrap().take_if(|(m, _)| *m == n.get());
            *shared.reads.lock().unwrap().entry(n.get()).or_default() += 1;
            if let Some((_, go)) = next {
                go.recv().map_err(|_| Outcome::Unavailable {
                    why: Passing::Timeout,
                    sent: Sent::Maybe,
                })?;
            }
        }
        let slow = *shared.slow.lock().unwrap();
        std::thread::sleep(slow);
        while *shared.held.lock().unwrap() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut item = inner.work_item(key, ask)?;
        numbered(&mut item, &shared.names.lock().unwrap());
        Ok(item)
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
        c.id = read_as(&c.id, names);
        c.link =
            tehas_ports::WebLink::new(format!("{issue}#issuecomment-{}", c.id.as_str())).unwrap();
    };
    item.notes.items.iter_mut().for_each(fix);
    for b in &mut item.blueprints {
        b.comments.items.iter_mut().for_each(fix);
    }
}

/// The id a comment of the World is read by: see [`numbered`].
fn read_as(id: &CommentId, names: &BTreeMap<String, String>) -> CommentId {
    let own = id.as_str();
    let number = own.strip_prefix("comment-").unwrap_or(own);
    CommentId::new(names.get(own).map_or(number, String::as_str))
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
    let (mut markers, rest) = project_first(body, &hold);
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

/// The comment's own project marker and the text after it, by 1.0's
/// first-line rule, carried into this file from the deleted client's
/// adapter reader: the comment's first line, quote marks and white space
/// about it aside, opens `<!-- ` with the marker's name and closes the
/// line with ` -->`, its fields `k=v` apart. A hold quoted in a block
/// quote reads as held, the safe way. The queue's blocked markers stay in
/// the text for the reader above, as they did under 1.0's read, which
/// answered them apart and the queue read them from its own copy.
fn project_first(text: &str, name: &MarkName) -> (Vec<Marker>, String) {
    let (first, rest) = match text.find('\n') {
        Some(nl) => (&text[..nl], &text[nl + 1..]),
        None => (text, ""),
    };
    let none = || (Vec::new(), text.to_owned());
    let core = first.trim_start_matches([' ', '\t', '>']).trim_end();
    let Some(inner) = core
        .strip_prefix("<!-- ")
        .and_then(|c| c.strip_suffix(" -->"))
    else {
        return none();
    };
    let mut tokens = inner.split_whitespace();
    if tokens.next() != Some(name.as_str()) {
        return none();
    }
    let mut fields = Vec::new();
    for token in tokens {
        let Some((key, value)) = token.split_once('=') else {
            return none();
        };
        if key.is_empty() || key.contains('=') {
            return none();
        }
        fields.push((key.to_owned(), value.to_owned()));
    }
    (
        vec![Marker::Project {
            name: name.clone(),
            key: None,
            fields,
        }],
        rest.to_owned(),
    )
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
                "LabeledEvent" => {
                    Happened::Marked(queue::ticket::mark_of(e["label"]["name"].as_str()?))
                }
                "UnlabeledEvent" => {
                    Happened::Unmarked(queue::ticket::mark_of(e["label"]["name"].as_str()?))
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
            t = t.mark(queue::ticket::mark_of(l));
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
    let want: Vec<Mark> = labels.iter().map(|l| queue::ticket::mark_of(l)).collect();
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
    world.clear_comments(n);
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

/// Files `v` as the open ticket of its number, in place of one that is closed: the
/// World opens no ticket again, so the closed one, with its comments, moves to
/// the number `aside`.
pub fn open_again(world: &World, v: &Value, aside: u64) {
    let n = v["number"].as_u64().unwrap();
    assert!(world.move_ticket(&world.key(n), world.key(aside)));
    put(world, v);
}

/// Ticket `n` of `site`'s World as a page reads it, its comments numbered.
pub fn item(site: &Counted, n: u64) -> WorkItem {
    use tehas_ports::{Actor, Scope};
    let world = site.world();
    let mut board = site
        .pass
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
            &workshop_sync::open_work::QUEUE_ACTOR,
            port_site::callers::WORKSHOP_SYNC,
        )
        .unwrap();
    issues
        .iter()
        .map(|v| {
            let n = v["number"].as_u64().unwrap();
            let mut item = board
                .work_item(&world.key(n), &workshop_sync::open_work::queue_ask())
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

/// A site over another, for the reads behind a page (I4 slice
/// 20b): what GitHub says a person's standing is can be set apart from the
/// World's account, since the World lets an account below `Write` close
/// and mark nothing, where GitHub lets an author close their own issue and
/// a triager close anyone's; and a repository can be hidden, as GitHub
/// hides a private one from who may not read it.
#[derive(Clone)]
pub struct PersonSite {
    pass: Arc<crate::ports_forward::PassSite>,
    standing: Arc<Mutex<Option<tehas_ports::Standing>>>,
    standing_fails: Arc<Mutex<Option<tehas_ports::Outcome>>>,
    me_fails: Arc<Mutex<Option<tehas_ports::Outcome>>>,
    facts: Arc<Mutex<Option<tehas_ports::Outcome>>>,
    after: Arc<Mutex<Option<After>>>,
    asked: Arc<Mutex<Option<Asked>>>,
    knows: Arc<Mutex<Option<(World, &'static str)>>>,
    logins: Arc<std::sync::atomic::AtomicU32>,
    /// Whether the facts wait, and how often they were asked.
    held: Arc<(Mutex<(bool, u32)>, std::sync::Condvar)>,
    /// How long each read of the repository takes.
    takes: Arc<Mutex<std::time::Duration>>,
    standings: Arc<std::sync::atomic::AtomicU32>,
}

/// What runs once after the next read of a ticket: a test's way to change
/// the World between a press's read and its write.
type After = Box<dyn FnOnce() + Send>;
/// The same before the answer to a person's question, and what that one alone is
/// refused with.
type Asked = Box<dyn FnOnce() -> Option<tehas_ports::Outcome> + Send>;

impl PersonSite {
    pub fn new(inner: Arc<dyn Site>) -> PersonSite {
        let standing: Arc<Mutex<Option<tehas_ports::Standing>>> = Arc::default();
        let standing_fails: Arc<Mutex<Option<tehas_ports::Outcome>>> = Arc::default();
        let me_fails: Arc<Mutex<Option<tehas_ports::Outcome>>> = Arc::default();
        let facts: Arc<Mutex<Option<tehas_ports::Outcome>>> = Arc::default();
        let after: Arc<Mutex<Option<After>>> = Arc::default();
        let asked: Arc<Mutex<Option<Asked>>> = Arc::default();
        let knows: Arc<Mutex<Option<(World, &'static str)>>> = Arc::default();
        let logins: Arc<std::sync::atomic::AtomicU32> = Arc::default();
        let standings: Arc<std::sync::atomic::AtomicU32> = Arc::default();
        let mut hooks = crate::ports_forward::Hooks::default();
        let held: Arc<(Mutex<(bool, u32)>, std::sync::Condvar)> = Arc::default();
        let takes: Arc<Mutex<std::time::Duration>> = Arc::default();
        {
            let takes = Arc::clone(&takes);
            let facts = Arc::clone(&facts);
            let held = Arc::clone(&held);
            let asked = Arc::clone(&asked);
            let knows = Arc::clone(&knows);
            hooks.code_host = Some(Arc::new(move |site: &dyn Site, by, c| {
                let known = knows.lock().unwrap().clone();
                if let (Actor::Person(key), Some((world, login))) = (by, known) {
                    let _ = world.person(key.as_str(), login);
                }
                if matches!(by, Actor::Person(_)) {
                    let once = asked.lock().unwrap().take();
                    if let Some(refused) = once.and_then(|f| f()) {
                        return Err(refused);
                    }
                }
                let mut now = held.0.lock().unwrap();
                now.1 += 1;
                drop(held.1.wait_while(now, |(waits, _)| *waits).unwrap());
                let takes = *takes.lock().unwrap();
                std::thread::sleep(takes);
                if let Some(o) = facts.lock().unwrap().clone() {
                    return Err(o);
                }
                site.code_host(by, c)
            }));
        }
        {
            let standing = Arc::clone(&standing);
            let fails = Arc::clone(&standing_fails);
            let me_fails = Arc::clone(&me_fails);
            let logins = Arc::clone(&logins);
            let standings = Arc::clone(&standings);
            hooks.identity = Some(Arc::new(move |site: &dyn Site, by, c| {
                Ok(Box::new(PersonIdentity {
                    inner: site.identity(by, c)?,
                    standing: *standing.lock().unwrap(),
                    fails: fails.lock().unwrap().clone(),
                    me_fails: me_fails.lock().unwrap().clone(),
                    logins: Arc::clone(&logins),
                    standings: Arc::clone(&standings),
                }))
            }));
        }
        {
            // The World's `set_target` asks no right, so the standing set
            // here holds the person's writes to it.
            let standing = Arc::clone(&standing);
            hooks.ticket_writes = Some(Arc::new(move |site: &dyn Site, by, c| {
                let inner = site.ticket_writes(by, c)?;
                let below = standing
                    .lock()
                    .unwrap()
                    .is_some_and(|s| s < tehas_ports::Standing::Triage);
                if below && matches!(by, Actor::Person(_)) {
                    return Ok(Box::new(crate::ports_forward::PassWrites::below_triage(
                        inner,
                    )));
                }
                Ok(inner)
            }));
        }
        {
            let after = Arc::clone(&after);
            hooks.board = Some(Arc::new(move |site: &dyn Site, by, c| {
                let inner = site.board(by, c)?;
                Ok(Box::new(crate::ports_forward::PassBoard::new(
                    inner,
                    once_after(Arc::clone(&after)),
                )))
            }));
        }
        hooks.until = Some(Arc::new(|pass, _until| Arc::new(pass.clone())));
        PersonSite {
            pass: Arc::new(crate::ports_forward::PassSite::with(inner, hooks)),
            standing,
            standing_fails,
            me_fails,
            facts,
            after,
            asked,
            knows,
            logins,
            held,
            takes,
            standings,
        }
    }

    /// Lets each read of the repository take `each`.
    pub fn takes(&self, each: std::time::Duration) {
        *self.takes.lock().unwrap() = each;
    }

    /// Lets the reads of the repository wait until what this gives is dropped.
    #[must_use]
    pub fn hold(&self) -> Hold {
        self.held.0.lock().unwrap().0 = true;
        Hold(Arc::clone(&self.held))
    }

    /// How often the repository was asked for, those that wait among them.
    pub fn facts_asked(&self) -> u32 {
        self.held.0.lock().unwrap().1
    }

    /// Runs `f` once, right after the next read of a ticket.
    pub fn after_read(&self, f: impl FnOnce() + Send + 'static) {
        *self.after.lock().unwrap() = Some(Box::new(f));
    }

    /// Runs `f` once, when a person next asks for the repository, before the
    /// answer.
    pub fn when_asked(&self, f: impl FnOnce() + Send + 'static) {
        *self.asked.lock().unwrap() = Some(Box::new(|| {
            f();
            None
        }));
    }

    /// The same, and that one question is refused with `o`. Those after it are
    /// answered.
    pub fn refuses_once(&self, o: tehas_ports::Outcome, f: impl FnOnce() + Send + 'static) {
        *self.asked.lock().unwrap() = Some(Box::new(|| {
            f();
            Some(o)
        }));
    }

    /// Each sign-in that asks from now on is one of `login`: its key is made up
    /// when it begins, so a test cannot name it before.
    pub fn knows(&self, world: &World, login: &'static str) {
        *self.knows.lock().unwrap() = Some((world.clone(), login));
    }

    /// Every account's standing, as GitHub would say it; None: the World's.
    /// Below triage no mark and no target goes on as a person.
    pub fn set_standing(&self, s: Option<tehas_ports::Standing>) {
        *self.standing.lock().unwrap() = s;
    }

    /// The repository hidden from every person, as GitHub hides a private
    /// one from who may not read it.
    pub fn hide(&self, hidden: bool) {
        self.facts_fail(hidden.then_some(tehas_ports::Outcome::NotFound));
    }

    /// Every read of the repository answered with `o`.
    pub fn facts_fail(&self, o: Option<tehas_ports::Outcome>) {
        *self.facts.lock().unwrap() = o;
    }

    /// Every standing read answered with `o`.
    pub fn standing_fails(&self, o: Option<tehas_ports::Outcome>) {
        *self.standing_fails.lock().unwrap() = o;
    }

    /// Every question of whose sign-in it is answered with `o`.
    pub fn me_fails(&self, o: Option<tehas_ports::Outcome>) {
        *self.me_fails.lock().unwrap() = o;
    }

    /// How many accounts were asked for by login.
    pub fn logins_asked(&self) -> u32 {
        self.logins.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// How many standings were asked for.
    pub fn standings_asked(&self) -> u32 {
        self.standings.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn site(&self) -> Arc<dyn Site> {
        self.pass.clone()
    }
}

/// Holds the reads of a [`PersonSite`], also when a test fails meanwhile: a
/// read that waits would keep its thread, and the test, for ever.
pub struct Hold(Arc<(Mutex<(bool, u32)>, std::sync::Condvar)>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().0 = false;
        self.0.1.notify_all();
    }
}

struct PersonIdentity {
    inner: Box<dyn Identity + Send>,
    standing: Option<tehas_ports::Standing>,
    fails: Option<tehas_ports::Outcome>,
    me_fails: Option<tehas_ports::Outcome>,
    logins: Arc<std::sync::atomic::AtomicU32>,
    standings: Arc<std::sync::atomic::AtomicU32>,
}

impl Reports for PersonIdentity {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.inner.take_reports()
    }
}

impl Identity for PersonIdentity {
    fn me(&mut self) -> Got<tehas_ports::Account> {
        if let Some(o) = &self.me_fails {
            return Err(o.clone());
        }
        self.inner.me()
    }
    fn standing(&mut self, who: &tehas_ports::AccountId) -> Got<tehas_ports::Standing> {
        self.standings
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(o) = &self.fails {
            return Err(o.clone());
        }
        let s = self.inner.standing(who)?;
        Ok(self.standing.unwrap_or(s))
    }
    fn account_by_login(&mut self, login: &tehas_ports::Login) -> Got<tehas_ports::Account> {
        self.logins
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.account_by_login(login)
    }
    fn assignable(&mut self, who: &tehas_ports::AccountId) -> Got<bool> {
        self.inner.assignable(who)
    }
}

/// The once-after read of one ticket, for [`PersonSite`]'s board: its hook
/// on [`crate::ports_forward::PassBoard`].
fn once_after(
    after: Arc<Mutex<Option<After>>>,
) -> impl FnMut(&mut (dyn Board + Send), &TicketKey, &BoardAsk) -> Got<WorkItem> + Send {
    move |inner, key, ask| {
        let item = inner.work_item(key, ask);
        let after = after.lock().unwrap().take();
        if let Some(f) = after {
            f();
        }
        item
    }
}

/// `inner` over `world`, which signs in any person whose session key it
/// has not seen under `login`: the serve laws hold one person, and the
/// key of their session is the random word of their own session, which no
/// test names ahead of time. The key arrives on the pass from the
/// workshop's own lender, so the World learns it as the pass opens
/// (I-P15b).
pub(crate) fn person_keep(world: &World, login: &str, inner: Arc<dyn Site>) -> Arc<dyn Site> {
    let mut hooks = crate::ports_forward::Hooks::default();
    {
        let (w, l) = (world.clone(), login.to_owned());
        hooks.tickets = Some(Arc::new(move |site, by, c| {
            keep(&w, &l, by);
            site.tickets(by, c)
        }));
    }
    {
        let (w, l) = (world.clone(), login.to_owned());
        hooks.ticket_writes = Some(Arc::new(move |site, by, c| {
            keep(&w, &l, by);
            site.ticket_writes(by, c)
        }));
    }
    {
        let (w, l) = (world.clone(), login.to_owned());
        hooks.code_host = Some(Arc::new(move |site, by, c| {
            keep(&w, &l, by);
            site.code_host(by, c)
        }));
    }
    {
        let (w, l) = (world.clone(), login.to_owned());
        hooks.code_host_writes = Some(Arc::new(move |site, by, c| {
            keep(&w, &l, by);
            site.code_host_writes(by, c)
        }));
    }
    {
        let (w, l) = (world.clone(), login.to_owned());
        hooks.identity = Some(Arc::new(move |site, by, c| {
            keep(&w, &l, by);
            site.identity(by, c)
        }));
    }
    {
        let (w, l) = (world.clone(), login.to_owned());
        hooks.board = Some(Arc::new(move |site, by, c| {
            keep(&w, &l, by);
            site.board(by, c)
        }));
    }
    // A call that carries its deadline is answered on `inner.until(until)`:
    // the keep hooks must ride on that derived site too, or the person's
    // open meets the World before this rig has learned their key.
    hooks.until = Some(Arc::new(|pass, until| {
        Arc::new(pass.rebase(pass.inner().until(until)))
    }));
    Arc::new(crate::ports_forward::PassSite::with(inner, hooks))
}

/// The World learns a person's session key as their pass opens, paired
/// with the one login these laws sign in under.
fn keep(world: &World, login: &str, by: &Actor) {
    if let Actor::Person(k) = by
        && world.person_account(k, Realm::CodeHost).is_none()
    {
        world.clone().person(k.as_str(), login);
    }
}
