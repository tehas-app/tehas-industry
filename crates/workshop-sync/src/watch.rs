//! What runs beside the sessions: the factory's events handed to its
//! session, its queue kept in step with GitHub, and industry's status and
//! token use for the landing page. The token keeper is a loop over the
//! credential port, for the settings pull's files token over the settings
//! alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{self, AtomicBool};
use std::time::Duration;

use factory_api::mcp::Event;
use mcp::McpError;
use queue::{Notice, View};
use serde_json::Value;
use tehas_ports::{At, Site};
use tokio::sync::Notify;
use wire::View as Status;

use crate::activity;
use crate::board::{Board, read_live};
use crate::factory_words;
use crate::failure::{Failure, FailureKind, ReadError};
use crate::fields;
use crate::news::News;
use crate::open_work;
use crate::ports::{AnswerFault, Answering, Floor, Orders};
use crate::standing::{self, Seen};
use crate::store::Store;
use crate::ticket_chat::Fut;
use crate::tickets;
use gate_client::Place;
use redact::Known;
use workshop_sessions::{AppLogin, Input, Reading, Sink};

/// How often the factory's events are read.
pub const WATCH_EVERY: Duration = Duration::from_secs(30);
/// How often the queue is synced when nothing asks for it sooner.
pub const SYNC_EVERY: Duration = Duration::from_secs(120);
/// How long the queue uses a read of the factory's features before it asks
/// again: the answer changes only when the factory's tehas is upgraded.
pub const FEATURES_EVERY: Duration = Duration::from_secs(600);
/// How often a managed factory's milestones are kept: a merged release is
/// tagged within this, and a closed bug joins the current milestone.
pub const MILESTONES_EVERY: Duration = Duration::from_secs(300);
/// How often industry's status is read for the landing page.
pub const STATUS_EVERY: Duration = Duration::from_secs(30);
/// How often a token keeper checks the directory it keeps: what a keeper
/// sleeps between checks. The time of the next ask is never this, only the
/// mint's answered end.
pub const TOKEN_EVERY: Duration = Duration::from_secs(60);
/// How often `/tmp` and the sessions' scratch are measured. Under the time
/// a session takes to write a gigabyte of clones, and a walk of both is
/// cheap next to it.
pub const SCRATCH_EVERY: Duration = Duration::from_secs(300);
const STATUS_TIMEOUT: Duration = Duration::from_secs(20);

/// What the watch and the queue need of one factory.
pub struct Watched {
    pub name: String,
    pub repo: String,
    /// The project as the gate's `factory` requests name it: the name of
    /// its directory under `factories/`, which is `name` today and is kept
    /// apart so a gate request never names the wrong factory.
    pub project: String,
    /// Its size's `concurrency`.
    pub lanes: u32,
    /// `MW_RESERVED`, expanded.
    pub reserved: BTreeSet<u64>,
    /// The accounts whose blocked marker tehas counts beside `login`: its
    /// allowed labellers.
    pub markers: BTreeSet<String>,
    /// How its tickets are kept: by labels alone, or managed in the store.
    pub tickets: settings::Tickets,
    /// Who keeps its milestones, which the queue ranks by.
    pub milestones: settings::Milestones,
    /// The workshop's App login, `<slug>[bot]`: a label it set is the queue's.
    pub login: AppLogin,
    /// The factory's reads, by the road that its record names at each.
    pub factory: factory_read::Factory,
    /// The site its tickets are read and written through (tehas's ports).
    pub queue: open_work::QueueSite,
    /// How the queue hands the factory its start order.
    pub ordering: Ordering,
}

/// The factory's start order as the queue reaches it, and the last read of
/// its features.
pub struct Ordering {
    orders: Arc<dyn Orders>,
    known: std::sync::Mutex<Option<(Features, std::time::Instant)>>,
}

/// What the sync reads of a factory's `tehas api --json` features: whether
/// it has every one industry needs (`factory_api::NEEDED`), or the first it
/// lacks. Among them are `start-order`, by which the queue hands it its
/// start order, and `answer` and `question`, by which it takes an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Features {
    Manageable,
    Lacks(&'static str),
}

impl Ordering {
    pub fn new(orders: Arc<dyn Orders>) -> Self {
        Self {
            orders,
            known: std::sync::Mutex::new(None),
        }
    }

    /// The factory's features, from its `tehas api --json` read at most once
    /// a [`FEATURES_EVERY`]. A read that fails keeps the last answer. With
    /// none yet the sync fails and changes nothing: a guess could start an
    /// issue industry holds.
    pub async fn features(&self) -> Result<Features, String> {
        let last = *self.known.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((has, at)) = last
            && at.elapsed() < FEATURES_EVERY
        {
            return Ok(has);
        }
        match self.orders.api().await {
            Ok(api) => {
                let has = match api.check_manageable() {
                    Ok(()) => Features::Manageable,
                    Err(factory_api::Error::Missing(feature)) => Features::Lacks(feature),
                    Err(e) => return Err(format!("the factory's features could not be read: {e}")),
                };
                *self.known.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((has, std::time::Instant::now()));
                Ok(has)
            }
            Err(e) => match last {
                Some((has, _)) => Ok(has),
                None => Err(format!("the factory's features could not be read: {e}")),
            },
        }
    }

    pub fn orders(&self) -> &dyn Orders {
        &*self.orders
    }
}

/// The App as the passes reach it: what each pass keeps for the pages and
/// the streams, and the notes it says in a factory's chat. The workshop's
/// App implements it, so the passes name no route or page. At I11 its
/// writes become Board's events.
pub trait Hub: Send + Sync {
    /// The kept state the passes write that needs nothing else of the App.
    fn board(&self) -> &Board;
    /// A quiet note in `factory`'s chat.
    fn note(&self, factory: &str, text: &str);
    /// A sync of `factory` went through: the order is put in step with
    /// `view`, read at `read_at` (the read's time, not the sync's).
    fn synced<'a>(
        &'a self,
        factory: &'a str,
        view: View,
        next: Vec<u64>,
        read_at: i64,
    ) -> Fut<'a, ()>;
    /// What `industry status --json` printed last.
    fn set_status(&self, status: Status);
    /// What the gate's `usage --json` printed, read at `at`.
    fn set_usage(&self, answer: wire::Answer, at: i64) -> Result<(), String>;
    /// What wakes `factory`'s milestones pass, when it has one.
    fn milestones_wanted(&self, factory: &str) -> Option<Arc<Notify>>;
    /// What `factory`'s milestones pass read last.
    fn milestones_read(&self, factory: &str, read: Result<crate::milestones::View, String>);
    /// What the milestones pass of `f` makes Obeya's board from.
    fn lineup(&self, f: &str) -> Option<crate::milestones::Lineup>;
    /// The milestones pass filled `f`'s next release from the backlog.
    fn refilled(&self, f: &str, r: crate::milestones::Refilled);
    /// A sync of `f` read the millwright acts or the logbook of each of
    /// `issues` changed: each is forgotten from any kept read of it, then
    /// its streams hear `Change::Ticket`, so the re-read the hint asks for
    /// is fresh (IND-B82).
    fn tickets_changed(&self, f: &str, issues: &[u64]);
}

/// The note for a factory whose tehas has no events tool yet.
pub const NO_WATCH: &str =
    "The live watch is not available until the factory's tehas has factory_events";

/// The note when the factory did not go on from the last events that were read,
/// at most once in a [`crate::news::REPEAT_WINDOW`].
pub const MISSED: &str = "The factory did not go on where its events were last read, \
so some of them may be missing here. The next pass looks at the factory itself.";

/// Reads `f`'s events from the stored cursor every `WATCH_EVERY` and hands
/// those that are news to its session, a `done` as `Input::Done` so it is
/// acted on as a turn of its own. With no cursor kept yet, the first read
/// only takes the cursor: what happened before the chat ran is not news to
/// it. The same is done in place of a cursor that the factory does not take, in
/// the same round and once in it, and the chat is told ([`MISSED`]).
pub async fn watch(app: Arc<impl Hub>, store: Arc<Store>, f: Arc<Watched>, sink: Arc<dyn Sink>) {
    let mut said = false;
    let mut news = News::default();
    let mut missed: Option<i64> = None;
    let mut every = tokio::time::interval(WATCH_EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let mut cursor = match store.cursor(&f.name) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", f.name);
                continue;
            }
        };
        let read = async |after: Option<&str>| f.factory.reads()?.events(after).await;
        let mut got = read(cursor.as_deref()).await;
        let mut gone = false;
        if matches!(got, Err(factory_read::ReadError::Marker)) {
            cursor = None;
            gone = true;
            got = read(None).await;
        }
        let page = match got {
            Ok(p) => {
                gone |= cursor.is_some() && !p.gaps.is_empty();
                p.events
            }
            Err(factory_read::ReadError::Mcp(McpError::Unavailable(_))) => {
                if !said {
                    app.note(&f.name, NO_WATCH);
                    said = true;
                }
                continue;
            }
            Err(e) => {
                eprintln!(
                    "industry-workshop: {}: the factory's events could not be read: {}",
                    f.name,
                    factory_words::unread(&f.factory, &e)
                );
                continue;
            }
        };
        let events = &page.events;
        let at = net::now();
        if gone && missed.is_none_or(|last| at - last >= crate::news::REPEAT_WINDOW) {
            app.note(&f.name, MISSED);
            missed = Some(at);
        }
        // Even a read that hands nothing over, so its lines are known.
        let fresh: Vec<&Value> = events.iter().filter(|e| news.is_news(e, at)).collect();
        if cursor.is_some() {
            for e in fresh {
                sink.input(if Event::of(e).is_done() {
                    Input::Done(e.to_string())
                } else {
                    Input::Event(e.to_string())
                });
            }
        }
        if let Some(next) = page.cursor()
            && let Err(e) = store.set_cursor(&f.name, &next)
        {
            eprintln!("industry-workshop: {}: {e}", f.name);
        }
        if !events.is_empty()
            && let Some(seen) = app.board().events_seen(&f.name)
        {
            seen.notify_one();
        }
    }
}

/// Hands the queue rule's ranking for `f` to the factory: now, at once after
/// every person's move, and after events and every `SYNC_EVERY` no sooner
/// than `queue::sync_wait` lets: the events and the timer share a
/// floor of `queue::SYNC_FLOOR_SECS` between syncs, since each sync
/// reads every open issue from GitHub's shared budget. A sync that fails
/// changes nothing, and the tab says the queue is paused and why. The start
/// order (`tehas order set`) is the one signal of order the factory gets
/// (#822, #1001, #1029). For a managed factory, a sync that worked is followed by a pass over GitHub's own
/// fields, at most once in `queue::FIELDS_EVERY_SECS`; one that fails is logged and leaves the queue as it is, since the
/// order is what tehas reads. While GitHub's rate limit holds the App's
/// requests, or GitHub cannot be reached, the log says so when it starts
/// and when it ends, not on every sync; the loop keeps syncing.
///
/// Each sync leaves its report on the queue ([`crate::standing::report`]) on the
/// board and in `state`, one that failed too: it was not read, and why.
pub async fn keep_queue(app: Arc<impl Hub>, store: Arc<Store>, f: Arc<Watched>, state: PathBuf) {
    let (Some(wanted), Some(events)) = (
        app.board().sync_wanted(&f.name),
        app.board().events_seen(&f.name),
    ) else {
        return;
    };
    let mut queue = Notice::default();
    let mut issue_fields = Notice::default();
    let mut held_said = BTreeMap::new();
    let mut unsure_said = BTreeMap::new();
    let mut decisions_said: Option<String> = None;
    let mut fields_at: Option<i64> = None;
    let mut refused = queue::Refused::default();
    let managed = f.tickets == settings::Tickets::Managed;
    // Whether the next fields pass takes links back: the last one did not fail.
    let mut takes_back = managed;
    let mut unkept_said: Option<String> = None;
    loop {
        let began = net::now();
        let report = match queue_pass(&*app, &store, &f).await {
            Ok(Pass {
                view,
                held,
                decisions_unread,
                unsure,
                work,
                counted,
                paused,
                hold,
                overlaps,
                read_at,
            }) => {
                if let Some(said) = queue.worked() {
                    eprintln!("industry-workshop: {}: queue: {said}", f.name);
                }
                // Said once while it stands: a factory that does not serve
                // its decisions to this key would say it on every sync.
                if decisions_unread != decisions_said {
                    if let Some(why) = &decisions_unread {
                        eprintln!(
                            "industry-workshop: {}: queue: {why}; nothing is stalled",
                            f.name
                        );
                    }
                    decisions_said = decisions_unread;
                }
                for line in held_lines(&f.name, &mut held_said, &held) {
                    eprintln!("industry-workshop: {line}");
                }
                for line in unsure_lines(&f.name, &mut unsure_said, &unsure) {
                    eprintln!("industry-workshop: {line}");
                }
                // The sync runs on every event and move; the fields are
                // written at most once a window, so the App's shared rate
                // limit is spent at the pace `queue::budget` sets. A try that
                // failed counts too, so a refusal is not retried at once.
                let now = net::now();
                let mut taken = BTreeSet::new();
                if managed && queue::may_write(fields_at, now) {
                    fields_at = Some(now);
                    let did =
                        fields::keep(&f.queue, &work, &f.repo, &view, &mut refused, now).await;
                    let (lines, ended);
                    (lines, taken, ended) = match did {
                        Ok(report) => (report.refused, report.taken, None),
                        Err(stopped) => (stopped.refused, stopped.taken, Some(stopped.why)),
                    };
                    // A write GitHub refused for good, or a link that would
                    // close a cycle, is said once, not on every pass.
                    for said in &lines {
                        eprintln!("industry-workshop: {}: issue fields: {said}", f.name);
                    }
                    takes_back = ended.is_none();
                    let said = match ended {
                        None => issue_fields.worked().map(str::to_owned),
                        Some(why) => issue_fields.failed(&why),
                    };
                    if let Some(said) = said {
                        eprintln!("industry-workshop: {}: issue fields: {said}", f.name);
                    }
                }
                let (items, _) = open_work::split_work(&work);
                let seen = Seen {
                    work: &items,
                    repo: &f.repo,
                    view: &view,
                    takes_back,
                    taken: &taken,
                    counted: &counted,
                    stays: &refused.stays(now),
                    paused,
                    hold: hold.as_ref(),
                    overlaps: &overlaps,
                };
                standing::report(&f.name, read_at, &seen)
            }
            Err(why) => {
                if let Some(said) = queue.failed(&why) {
                    eprintln!("industry-workshop: {}: queue paused: {said}", f.name);
                }
                let why_not = format!("the last sync failed: {why}");
                app.board().paused(&f.name, why);
                queue::report(&f.name, net::now(), &BTreeSet::new(), Err(why_not))
            }
        };
        let unkept = standing::keep(&state, &report).err().map(|e| e.to_string());
        if unkept != unkept_said {
            if let Some(why) = &unkept {
                eprintln!("industry-workshop: {}: queue report: {why}", f.name);
            }
            unkept_said = unkept;
        }
        app.board().report_read(&f.name, report);
        next_sync(&wanted, &events, began).await;
    }
}

/// Waits until the next sync is due: at once on a press, and on events no
/// sooner than the floor after `began`, when the last sync began. The timer
/// runs `SYNC_EVERY` from now.
async fn next_sync(wanted: &tokio::sync::Notify, events: &tokio::sync::Notify, began: i64) {
    let timer = tokio::time::sleep(SYNC_EVERY);
    tokio::pin!(timer);
    let mut evented = false;
    loop {
        let floor = u64::try_from(queue::sync_wait(
            Some(began),
            net::now(),
            queue::Asked::Event,
        ))
        .unwrap_or(0);
        tokio::select! {
            () = wanted.notified() => return,
            () = &mut timer => return,
            () = events.notified(), if !evented => evented = true,
            () = tokio::time::sleep(Duration::from_secs(floor)), if evented => return,
        }
    }
}

/// The most characters that a page shows of why a read failed.
const WHY_MAX: usize = 120;

/// `why`, cut to [`WHY_MAX`].
fn why_short(why: &str) -> String {
    match why.char_indices().nth(WHY_MAX) {
        Some((end, _)) => format!("{}…", &why[..end]),
        None => why.to_owned(),
    }
}

#[cfg(test)]
#[test]
fn a_long_why_is_cut_between_two_letters() {
    assert_eq!(why_short("it is locked"), "it is locked");
    let long = why_short(&"ä".repeat(500));
    assert_eq!(
        (long.chars().count(), long.ends_with("ä…")),
        (WHY_MAX + 1, true)
    );
}

/// Keeps a managed factory's milestones, and its view on the page, once a
/// [`MILESTONES_EVERY`] and after each press, through the factory's
/// `sites` (tehas's ports, I4 slice 19). Why a pass failed goes to the page
/// and the log without the secrets `scrub` knows, and short.
pub async fn keep_milestones(
    app: Arc<impl Hub>,
    store: Arc<Store>,
    sites: crate::milestones::Sites,
    setup: crate::milestones::Setup,
    state: std::path::PathBuf,
    scrub: Known,
) {
    let Some(wanted) = app.milestones_wanted(&setup.factory) else {
        return;
    };
    let mut notice = Notice::default();
    loop {
        let at = net::now();
        let lineup = (setup.mode == settings::Milestones::Industry)
            .then(|| app.lineup(&setup.factory))
            .flatten();
        let read = crate::milestones::keep_with(&sites, &setup, &store, at, lineup.as_ref())
            .await
            .map(|(view, refilled)| {
                for r in refilled {
                    app.refilled(&setup.factory, r);
                }
                if let Some(why) = &view.dropped {
                    app.note(&setup.factory, why);
                }
                if let Err(e) = crate::milestones::write_extra(&state, &setup, &view) {
                    eprintln!("industry-workshop: {}: milestones: {e}", setup.factory);
                }
                view
            })
            .map_err(|why| why_short(&scrub.clean_and_mask(&why)));
        let said = match &read {
            Ok(_) => notice.worked().map(str::to_owned),
            Err(why) => notice.failed(why),
        };
        if let Some(said) = said {
            eprintln!("industry-workshop: {}: milestones: {said}", setup.factory);
        }
        app.milestones_read(&setup.factory, read);
        tokio::select! {
            () = wanted.notified() => {}
            () = tokio::time::sleep(MILESTONES_EVERY) => {}
        }
    }
}

/// One sync of `f`'s queue: the rule's ranking handed to the factory by
/// `tehas order set`, and, for a factory whose tickets are managed, each
/// ticket's state, hold and history kept in the store. It gives back the
/// view and what the overlap hold and the stall rule (`queue::stall`) kept
/// out of the order, and why. A refresh
/// industry asked for holds an issue as a running one does
/// ([`refreshes_asked`]). A store that cannot keep the
/// tickets is logged and does not pause the queue: the order was already
/// sent, and the next sync records what this one missed.
pub async fn queue_pass(app: &dyn Hub, store: &Store, f: &Watched) -> Result<Pass, String> {
    let order = store.order(&f.name)?;
    // A factory that lacks a feature industry needs is older than industry
    // manages (`factory_api::LOWEST`): its queue waits, it takes no answer,
    // and nothing is written.
    let features = f.ordering.features().await?;
    app.board().features_read(&f.name, features);
    if let Features::Lacks(feature) = features {
        return Err(format!(
            "the factory lacks {feature:?}: industry needs tehas {} or later",
            factory_api::LOWEST
        ));
    }
    app.board().sync_started(&f.name, net::now());
    let refreshes = refreshes_asked(app.board().status().as_ref(), &f.name, net::now());
    let stalls = app.board().stalls(&f.name);
    // Asked first, so this sync reads the App's login as it stands now.
    if let Some(said) = open_work::ask_me(&f.queue).await {
        eprintln!("industry-workshop: {}: {said}", f.name);
    }
    let mut markers = f.markers.clone();
    markers.extend((!f.login.is_empty()).then(|| f.login.to_string()));
    let managed = (f.tickets == settings::Tickets::Managed).then_some(&*f.login);
    let rules = open_work::Rules {
        lanes: f.lanes,
        known_running: app.board().running(&f.name),
        reserved: &f.reserved,
        markers: &markers,
        managed,
        orders: f.ordering.orders(),
        refreshes: &refreshes,
        milestones: f.milestones,
        stalls: &stalls,
        holds: &store.holds(&f.name)?,
    };
    let r = open_work::sync(&f.queue, &f.factory, &f.repo, &order, &rules).await?;
    let (counted, read_at) = (standing::counted(&r.open, &markers), r.read_at);
    app.board().stalls_read(&f.name, r.stalls.clone());
    for why in r.unlabelled.iter().chain(&r.files_unread) {
        eprintln!("industry-workshop: {}: {why}", f.name);
    }
    let mut unknown = Vec::new();
    if managed.is_some() {
        let at = net::now();
        let unread: BTreeSet<u64> = r.unread.keys().copied().collect();
        match tickets::record(store, &f.name, &r.tickets, &unread, at) {
            Ok(u) => unknown = u,
            Err(e) => eprintln!("industry-workshop: {}: tickets: {e}", f.name),
        }
    }
    let unsure = tickets::unsure(&r.unread, &unknown);
    let kept = r.view.clone();
    let held = held_says(&r.held, &r.skipped);
    let left_out = r
        .unread
        .iter()
        .map(|(n, o)| (*n, open_work::outcome_clause(o, open_work::Speaker::Plain)))
        .collect();
    app.board().judged_read(&f.name, r.judged);
    for said in app.board().epics_settled(&f.name, r.epics) {
        eprintln!("industry-workshop: {}: {said}", f.name);
    }
    let changed = app.board().open_read(&f.name, r.open, left_out);
    app.tickets_changed(&f.name, &changed);
    app.board().held_read(&f.name, held.clone());
    // Before the queue is told as read: who is told reads the count with its doubt.
    app.board()
        .line_read(&f.name, r.created, (r.running, r.runs_whole));
    app.synced(&f.name, r.view, r.next, r.read_at).await?;
    Ok(Pass {
        view: kept,
        held,
        decisions_unread: r.decisions_unread,
        unsure,
        work: r.work,
        counted,
        paused: r.paused,
        hold: r.hold,
        overlaps: r.held,
        read_at,
    })
}

/// What one [`queue_pass`] gives back.
#[derive(Debug)]
pub struct Pass {
    pub view: queue::View,
    /// Each issue left out of the start order, with why ([`held_says`]).
    pub held: BTreeMap<u64, String>,
    /// Why the factory's decisions were not read, when they were not.
    pub decisions_unread: Option<String>,
    /// The open tickets the sync could not read whole, with why
    /// (`tickets::unsure`).
    pub unsure: BTreeMap<u64, String>,
    /// The sync's answer, which the fields pass reads too.
    pub work: Arc<tehas_ports::OpenWork>,
    /// What each ticket's marker names ([`standing::counted`]).
    pub counted: BTreeMap<u64, Vec<u64>>,
    /// Whether the factory is paused, by its status; none where that does not say.
    pub paused: Option<bool>,
    /// What the factory says holds its starts.
    pub hold: Option<queue::Hold>,
    /// The issues that the overlap hold keeps out of the start order.
    pub overlaps: BTreeMap<u64, queue::Overlap>,
    /// When it was read, in seconds since the epoch.
    pub read_at: i64,
}

/// Why each issue a sync left out of the start order is out, in a clause
/// for the chat: the overlap hold's issues and the stalled ones.
pub fn held_says(
    held: &BTreeMap<u64, queue::Overlap>,
    skipped: &BTreeMap<u64, String>,
) -> BTreeMap<u64, String> {
    let mut out: BTreeMap<u64, String> = skipped
        .iter()
        .map(|(&n, why)| (n, open_work::stalled_says(why)))
        .collect();
    out.extend(held.iter().map(|(&n, o)| (n, open_work::overlap_says(o))));
    out
}

/// The pull requests of `factory` whose refresh industry asked for and the
/// factory took, as `status` (the loop's last snapshot) says at `now`
/// (`wire::refreshes::Ask::pending`). None without a snapshot: then only a
/// pull request's `tehas:refreshing` holds an issue.
pub fn refreshes_asked(status: Option<&wire::View>, factory: &str, now: i64) -> BTreeSet<u64> {
    status
        .into_iter()
        .flat_map(|s| &s.pools)
        .flat_map(|p| &p.factories)
        .filter(|f| f.name == factory)
        .flat_map(|f| &f.refreshes.asks)
        .filter(|a| a.pending(now))
        .map(|a| a.pr)
        .collect()
}

/// The lines to log for the issues `held` holds that `said` has not said
/// yet, each once while its reason stands; `said` becomes `held`'s. `held`
/// is [`held_says`]'s.
pub fn held_lines(
    factory: &str,
    said: &mut BTreeMap<u64, String>,
    held: &BTreeMap<u64, String>,
) -> Vec<String> {
    let now = held.clone();
    let lines = now
        .iter()
        .filter(|(n, why)| said.get(n) != Some(why))
        .map(|(n, why)| format!("{factory}: #{n} held out of the start order: {why}"))
        .collect();
    *said = now;
    lines
}

/// The lines to log for the tickets a sync could not read whole
/// ([`Pass::unsure`]) that `said` has not said yet, each once while its
/// reason stands; `said` becomes `unsure`.
pub fn unsure_lines(
    factory: &str,
    said: &mut BTreeMap<u64, String>,
    unsure: &BTreeMap<u64, String>,
) -> Vec<String> {
    let lines = unsure
        .iter()
        .filter(|(n, why)| said.get(n) != Some(why))
        .map(|(n, why)| format!("{factory}: queue: #{n}: {why}"))
        .collect();
    *said = unsure.clone();
    lines
}

/// The site of a repository (`owner/name`) on tehas's ports, as the program
/// builds it on its one `Program` (I4 slice 20a). Each keeper reads the row
/// of the repository it keeps through it and asks the credential port
/// beside it ([`open_work::pull_pass`]).
pub type SiteOf = Arc<dyn Fn(&str) -> Result<Arc<dyn Site>, String> + Send + Sync>;

/// Keeps the settings pull's own folder `dir` on a fresh files token over
/// `settings_repo` alone: each check reads that repository's row through
/// `sites` and asks the credential port for it, opened at the rows of the
/// run, `rows` ([`open_work::keeper_port`], None being the shipped road). A
/// held token is renewed by its TRUE end, from the mint's answer, while a good part of its life is left; the renewed answer reaches
/// git's credential helper, which reads the folder at each question, on this
/// pass or the next. A check that holds no token takes the written pair away
/// and says why the pull stands, one line through the queue's `Notice` said
/// once while it stands ([`open_work::Stood`]); `scrub` is told each token
/// before the files go, and no token stands in any line.
pub async fn keep_pull_token(
    sites: SiteOf,
    rows: Option<PathBuf>,
    dir: PathBuf,
    scrub: Known,
    settings_repo: String,
    every: Duration,
) {
    let repo = match pull_want(&settings_repo) {
        Ok(repo) => repo,
        Err(e) => {
            eprintln!("industry-workshop: the settings repository: {e}");
            return;
        }
    };
    let keeper = PullKeeper {
        open: open_work::keeper_port(rows),
        sites,
        dir,
        scrub,
        repo,
    };
    keep(keeper, every).await;
}

/// The keeper's loop: the step outside the sleep, the held state carried
/// from check to check, and the second read at the check itself, so the step stays the only writer of an ask time. A line the step
/// hands back is said once through the keeper's `Stood`.
async fn keep(keeper: PullKeeper, every: Duration) {
    let mut stood = open_work::Stood::default();
    let mut held: Option<(String, At, i64)> = None;
    loop {
        let now = net::now();
        let (next, line) = pull_keeper_step(&keeper, held, now, &mut stood).await;
        held = next;
        if let Some(line) = line {
            eprintln!("industry-workshop: {line}");
        }
        tokio::time::sleep(every).await;
    }
}

/// The keeper's world, fixed for the life of its loop: the port that answers
/// its asks, the site builder, the folder it keeps, the scrubber each
/// token is told to before the files go, and the settings repository, whose
/// files the token reads. The step takes this beside the held state and the
/// second it runs at.
#[derive(Clone)]
pub struct PullKeeper {
    pub open: open_work::PortOf,
    pub sites: SiteOf,
    pub dir: PathBuf,
    pub scrub: Known,
    pub repo: String,
}

/// One check of the keeper's loop, outside the sleep: the step takes
/// the keeper, the held state and the second it runs at and gives the next
/// held state and the line to say out. It is the only writer of an ask time:
/// the pass carries it, so the loop stores what the step hands back and can
/// never write a `now` it did not witness. The check itself is
/// [`open_work::pull_pass`].
pub async fn pull_keeper_step(
    keeper: &PullKeeper,
    held: Option<(String, At, i64)>,
    now: i64,
    stood: &mut open_work::Stood,
) -> (Option<(String, At, i64)>, Option<String>) {
    let (open, sites, dir, scrub, repo, last) = (
        keeper.open.clone(),
        keeper.sites.clone(),
        keeper.dir.clone(),
        keeper.scrub.clone(),
        keeper.repo.clone(),
        held.clone(),
    );
    let pass = tokio::task::spawn_blocking(move || {
        let last = last.as_ref().map(|(t, u, a)| (t.as_str(), *u, *a));
        open_work::pull_pass(&sites, &open, &dir, &scrub, &repo, last, now)
    })
    .await
    .unwrap_or_else(|e| open_work::PullPass::Stands(format!("the keeper died: {e}")));
    match pass {
        open_work::PullPass::Holds(token, until, asked) => {
            (Some((token, until, asked)), stood.pass(None))
        }
        open_work::PullPass::Passes(why) => (held, stood.pass(Some(&why))),
        open_work::PullPass::Stands(why) => (None, stood.pass(Some(&why))),
    }
}

/// The repository whose files the pull's token reads: `settings_repo`, when
/// it is an `owner/name`.
pub fn pull_want(settings_repo: &str) -> Result<String, String> {
    queue::split_repo(settings_repo)?;
    Ok(settings_repo.to_owned())
}

use factory_api::factory::AnswerAsk;
pub use gate_client::Gate;

/// The gate as the progress line reads it: each factory of the ticket pages
/// by the project name the gate takes for it (`Watched::project`), so a
/// request never names another.
pub struct GateFloor {
    pub gate: Gate,
    pub projects: std::collections::BTreeMap<String, String>,
}

impl GateFloor {
    fn project(&self, factory: &str) -> Result<&str, String> {
        self.projects
            .get(factory)
            .map(String::as_str)
            .ok_or_else(|| format!("{factory} is not a factory of the gate"))
    }
}

impl Floor for GateFloor {
    fn status<'a>(
        &'a self,
        factory: &'a str,
        place: Place,
    ) -> crate::ticket_chat::Fut<'a, factory_api::Status> {
        Box::pin(async move {
            // A failing or stale factory still answers, which is when the
            // progress line matters most.
            gate_client::factory_status(&self.gate, self.project(factory)?, place).await
        })
    }

    fn history<'a>(
        &'a self,
        factory: &'a str,
        n: u64,
        place: Place,
    ) -> crate::ticket_chat::Fut<'a, factory_api::History> {
        Box::pin(async move {
            gate_client::factory_history_issue(&self.gate, self.project(factory)?, n, place).await
        })
    }

    fn skills<'a>(
        &'a self,
        factory: &'a str,
        chat: factory_api::ChatHost,
        place: Place,
    ) -> crate::ticket_chat::Fut<'a, factory_api::PluginSkills> {
        Box::pin(async move {
            gate_client::plugin_skills(&self.gate, self.project(factory)?, chat, place).await
        })
    }

    fn question<'a>(
        &'a self,
        factory: &'a str,
        n: u64,
        place: Place,
    ) -> crate::ticket_chat::Fut<'a, factory_api::factory::QuestionOutcome> {
        Box::pin(async move {
            gate_client::factory_question(&self.gate, self.project(factory)?, n, place).await
        })
    }

    fn answer<'a>(&'a self, factory: &'a str, ask: &'a AnswerAsk, place: Place) -> Answering<'a> {
        Box::pin(async move {
            let project = self.project(factory).map_err(AnswerFault::Failed)?;
            gate_client::factory_answer(&self.gate, project, ask, place).await
        })
    }
}

/// One factory's start order through the gate: `factory api <p>`,
/// `factory order <p> --issues <list> --only` and `factory order <p> clear`,
/// by the project name the gate takes for it. An empty list goes as the empty
/// word.
pub struct GateOrders {
    pub gate: Gate,
    pub project: String,
    /// The factory's own name, by which its places are counted.
    pub factory: String,
}

impl GateOrders {
    async fn turn(&self) -> Place {
        self.gate.places().turn(Some(&self.factory)).await
    }
}

impl Orders for GateOrders {
    fn api(&self) -> crate::ticket_chat::Fut<'_, factory_api::Api> {
        Box::pin(async move {
            gate_client::factory_api(&self.gate, &self.project, self.turn().await).await
        })
    }

    fn set<'a>(&'a self, issues: &'a [u64]) -> crate::ticket_chat::Fut<'a, factory_api::OrderShow> {
        Box::pin(async move {
            let place = self.turn().await;
            gate_client::factory_order_set(&self.gate, &self.project, issues, place).await
        })
    }

    fn clear(&self) -> crate::ticket_chat::Fut<'_, factory_api::OrderShow> {
        Box::pin(async move {
            gate_client::factory_order_clear(&self.gate, &self.project, self.turn().await).await
        })
    }
}

/// The file in the workshop's state that holds the time of the last change put
/// in the chat, so a restart of the workshop does not say it again.
pub const NOTED: &str = "liveness-noted";

/// Where the mark is kept under the workshop's `state`.
pub fn noted_path(state: &Path) -> PathBuf {
    state.join(NOTED)
}

/// The mark kept in `path`; `now` when there is none, so a first start puts
/// no old change in the chat.
pub fn read_mark(path: &Path, now: i64) -> i64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(now)
}

/// Keeps `mark` in `path`, moved into place whole.
pub fn write_mark(path: &Path, mark: i64) -> std::io::Result<()> {
    settings::write_atomic(path, format!("{mark}\n").as_bytes(), 0o644)
}

/// Reads industry's status every `STATUS_EVERY` for the landing page. A
/// failed read keeps the last one.
///
/// Each change the loop's liveness check reports goes into the chat of
/// `factories` it is about as it is read, once: the time of the last one
/// put there is kept in `state`, so a restart does not say it again.
pub async fn keep_status(app: Arc<impl Hub>, gate: Gate, state: PathBuf, factories: Vec<String>) {
    let noted = noted_path(&state);
    let mut mark = read_mark(&noted, net::now());
    loop {
        match gate_client::industry_status(&gate).await {
            Ok(v) => {
                let (notes, latest) = crate::liveness::due(&v, mark, &factories);
                for (factory, text) in notes {
                    app.note(&factory, &text);
                }
                if latest != mark {
                    mark = latest;
                    if let Err(e) = write_mark(&noted, mark) {
                        eprintln!("industry-workshop: {}: {e}", noted.display());
                    }
                }
                app.set_status(v);
            }
            Err(e) => eprintln!("industry-workshop: industry status: {e}"),
        }
        tokio::time::sleep(STATUS_EVERY).await;
    }
}

/// Reads the token use every `STATUS_EVERY` for the landing page, apart from
/// the status so neither can touch the other. A failed read keeps the last
/// one, and its age shows it. The gate answers for one factory's settings
/// only, so `factory` names the one the page is drawn from.
pub async fn keep_usage(app: Arc<impl Hub>, gate: Gate, factory: String) {
    loop {
        let at = net::now();
        let read = gate_client::industry_usage(&gate, &factory).await;
        let kept = read.map_err(ReadError::from).and_then(|v| {
            let unreadable = |why| ReadError::new(FailureKind::Unreadable, why);
            app.set_usage(v, at).map_err(unreadable)
        });
        if let Err(e) = kept {
            eprintln!("industry-workshop: token use: {e}");
            app.board().usage_failed(Failure { kind: e.kind, at });
        }
        tokio::time::sleep(STATUS_EVERY).await;
    }
}

/// How long to wait before opening the live stream again after it ends.
const LIVE_AGAIN: Duration = Duration::from_secs(5);
/// How long to wait after a gate refused the stream: an older gate, which
/// only an upgrade changes.
const LIVE_REFUSED_AGAIN: Duration = Duration::from_secs(600);
/// The gate's exit code for a request it will never allow.
const REFUSED: i32 = 77;

/// Keeps the gate's `live --json` open and hands each line to the page. The
/// gate ends it after an hour, and an older gate refuses it; either way it is
/// opened again after `LIVE_AGAIN`, so one stream at a time, never a storm.
pub async fn keep_live(app: Arc<impl Hub>, gate: Gate) {
    loop {
        let wait = match live_once(&*app, &gate).await {
            Ok(Some(REFUSED)) => {
                eprintln!("industry-workshop: live tokens: the gate refuses live --json");
                LIVE_REFUSED_AGAIN
            }
            Ok(Some(code)) => {
                eprintln!("industry-workshop: live tokens: the gate's live --json exited {code}");
                LIVE_AGAIN
            }
            Ok(None) => LIVE_AGAIN,
            Err(e) => {
                eprintln!("industry-workshop: live tokens: {e}");
                LIVE_AGAIN
            }
        };
        tokio::time::sleep(wait).await;
    }
}

/// One `live --json` stream, read to its end: `None` when it ended well,
/// else the gate's exit code.
async fn live_once(app: &dyn Hub, gate: &Gate) -> Result<Option<i32>, String> {
    use tokio::io::AsyncBufReadExt;
    let mut child = gate_client::live(gate)
        .await
        .map_err(|e| format!("the gate's live stream: {e}"))?;
    let out = child.stdout.take().ok_or("the gate has no output")?;
    let mut lines = tokio::io::BufReader::new(out).lines();
    // A line a second is promised; none for this long is a stream that hangs.
    while let Some(line) = tokio::time::timeout(STATUS_TIMEOUT, lines.next_line())
        .await
        .map_err(|_| "the gate's live stream went quiet".to_owned())?
        .map_err(|e| format!("the gate's live stream: {e}"))?
    {
        let at = net::now();
        app.board().set_live(read_live(&line)?, at);
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    Ok((!status.success()).then(|| status.code().unwrap_or(-1)))
}

/// Reads millwright's actions on each factory from the memory that
/// `memory_of` names for it, every `STATUS_EVERY` for the landing page, off
/// the async threads: SQLite blocks. Of a memory only the rows of its own
/// factory count. One that does not read keeps its factory's last ones and
/// takes nothing from the others: the page says of which kind the failure is,
/// and the log has its text.
pub async fn keep_activity(
    app: Arc<impl Hub>,
    memory_of: impl Fn(&str) -> PathBuf + Send + 'static,
) {
    let mut last: BTreeMap<String, Vec<activity::Act>> = BTreeMap::new();
    loop {
        let factories = app.board().known_factories();
        last.retain(|f, _| factories.contains(f));
        let at = net::now();
        let mut failed = None;
        for factory in factories {
            let (path, own) = (memory_of(&factory), BTreeSet::from([factory.clone()]));
            let read = tokio::task::spawn_blocking(move || activity::read(&path, &own))
                .await
                .unwrap_or_else(|e| Err(ReadError::new(FailureKind::Other, format!("read: {e}"))));
            match read {
                Ok(acts) => {
                    last.insert(factory, acts);
                }
                Err(e) => {
                    eprintln!("industry-workshop: millwright activity: {e}");
                    failed = Some(Failure { kind: e.kind, at });
                }
            }
        }
        // With nothing read, the board keeps what it had and since when.
        if failed.is_none() || !last.is_empty() {
            let acts = last.values().flatten().cloned().collect();
            app.board().set_activity(acts, at);
        }
        if let Some(failed) = failed {
            app.board().activity_failed(failed);
        }
        tokio::time::sleep(STATUS_EVERY).await;
    }
}

/// Sets its flag when it is dropped: held by a task whose blocking work looks
/// at the flag, it tells that work that the task is gone, as every task is
/// when the program ends.
#[derive(Default)]
struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, atomic::Ordering::Relaxed);
    }
}

/// `measure` off the async threads, given the flag it must look at as it
/// goes. The runtime waits at its end for blocking work already begun, so
/// without the flag a stop of the workshop waited for a whole reading (#3176).
/// None: the reading was told to stop, or died.
async fn measured<T, F>(measure: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce(&AtomicBool) -> Option<T> + Send + 'static,
{
    let gone = StopOnDrop::default();
    let stop = Arc::clone(&gone.0);
    let read = tokio::task::spawn_blocking(move || measure(&stop)).await;
    read.ok().flatten()
}

/// Measures `tmp`, the container's memory-backed `/tmp`, and the scratch
/// under `root` every `SCRATCH_EVERY`, off the async threads. When `/tmp`
/// passes `workshop_sessions::TMP_WARN`, and when it is back under, the log and every
/// factory's chat hear it once: any session may have filled it.
pub async fn keep_scratch(app: Arc<impl Hub>, tmp: PathBuf, root: PathBuf) {
    let mut watch = workshop_sessions::Watch::default();
    loop {
        let (t, r) = (tmp.clone(), root.clone());
        if let Some(reading) = measured(move |stop| Reading::take(&t, &r, stop)).await
            && let Some(said) = watch.on(reading)
        {
            eprintln!("industry-workshop: {said}");
            for f in app.board().known_factories() {
                app.note(&f, &said);
            }
        }
        tokio::time::sleep(SCRATCH_EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// The runtime's end waits for a reading already begun, so the reading
    /// hears that its task is gone and ends: one that heard nothing goes on
    /// here until it gives up, and says so.
    #[test]
    fn a_reading_under_way_ends_with_the_runtime() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (began, begun) = mpsc::channel();
        let (says, said) = mpsc::channel();
        rt.spawn(super::measured(move |stop| {
            began.send(()).unwrap();
            let from = Instant::now();
            while !stop.load(Ordering::Relaxed) && from.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(1));
            }
            says.send(stop.load(Ordering::Relaxed)).unwrap();
            None::<()>
        }));
        begun.recv().unwrap();
        drop(rt);
        assert_eq!(said.recv(), Ok(true), "the reading was not told to stop");
    }

    /// A reading nobody stops gives what it read.
    #[tokio::test]
    async fn a_reading_nobody_stops_gives_its_figure() {
        let got = super::measured(|stop| (!stop.load(Ordering::Relaxed)).then_some(7)).await;
        assert_eq!(got, Some(7));
    }
}
