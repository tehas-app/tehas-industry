//! What runs beside the sessions: the factory's events handed to its
//! session, its queue kept in step with GitHub, the App's token kept fresh
//! for pi's `gh`, and industry's status and token use for the landing page.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use factory_api::mcp::{Event, Events};
use github_client::limit::Notice;
use mcp::McpError;
use queue::View;
use serde_json::{Value, json};
use tokio::sync::Notify;
use wire::status::View as Status;

use crate::achievements;
use crate::activity;
use crate::fields;
use crate::github::{self, Gh};
use crate::news::News;
use crate::ports::{Answering, Floor, Orders};
use crate::store::Store;
use crate::ticket_chat::Fut;
use crate::tickets;
use workshop_sessions::pacer::Input;
use workshop_sessions::scratch::{self, Reading};
use workshop_sessions::scrub::Scrub;
use workshop_sessions::session::Sink;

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
/// How often the App's token is checked; it is renewed five minutes before
/// it expires, so this must be shorter than that.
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
    /// The project as the gate's `factory history <p>` names it: the name of
    /// its directory under `factories/`, which is `name` today and is kept
    /// apart so a gate request never names the wrong factory.
    pub project: String,
    /// Its size's `concurrency`.
    pub lanes: u32,
    /// `MW_RESERVED`, expanded.
    pub reserved: BTreeSet<u64>,
    /// The accounts whose blocked marker tehas counts: its allowed
    /// labellers and the chat's login.
    pub markers: BTreeSet<String>,
    /// How its tickets are kept: by labels alone, or managed in the store.
    pub tickets: settings::Tickets,
    /// Who keeps its milestones, which the queue ranks by.
    pub milestones: settings::Milestones,
    /// The workshop's App login, `<slug>[bot]`: a label it set is the queue's.
    pub login: String,
    pub mcp: Arc<mcp::Client>,
    /// How the queue hands the factory its start order.
    pub ordering: Ordering,
    /// Whether the fields pass retracts a "blocked by" link the App wrote
    /// that no marker names any more (`[workshop] retract_links`).
    pub retract_links: bool,
    /// Where this factory sits in the workshop's list, and how many are read: the
    /// achievements passes of the factories are spread over their interval by
    /// these, so none of them asks its gate at the instant its neighbour does.
    pub index: usize,
    pub of: usize,
}

/// The factory's start order as the queue reaches it, and the last read of
/// its features.
pub struct Ordering {
    orders: Arc<dyn Orders>,
    known: std::sync::Mutex<Option<(Features, std::time::Instant)>>,
}

/// What the sync reads of a factory's `tehas api --json` features.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Features {
    /// `start-order`: the queue hands it its start order.
    pub start_order: bool,
    /// `answer`: it takes an answer press by `tehas answer`, and reads no
    /// tick box.
    pub answer: bool,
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
                let has = Features {
                    start_order: api.has(factory_api::START_ORDER),
                    answer: api.has(factory_api::ANSWER),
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
    /// A quiet note in `factory`'s chat.
    fn note(&self, factory: &str, text: &str);
    /// What the queue's keeper waits on: a move asks for a sync through it.
    fn sync_wanted(&self, factory: &str) -> Option<Arc<Notify>>;
    /// What the queue's keeper waits on for the factory's events.
    fn events_seen(&self, factory: &str) -> Option<Arc<Notify>>;
    /// A sync of `factory` went through: the order is put in step with
    /// `view`.
    fn synced<'a>(&'a self, factory: &'a str, view: View, next: Vec<u64>) -> Fut<'a, ()>;
    /// A sync of `factory` begins its read of GitHub at `at`.
    fn sync_started(&self, factory: &str, at: i64);
    /// Whether `factory`'s features list `answer`, as the sync read them.
    fn answer_read(&self, factory: &str, has: bool);
    /// The open issues the last sync of `factory` read, by number.
    fn open_read(&self, factory: &str, open: BTreeMap<u64, Value>);
    /// What the overlap hold kept out of `factory`'s start order, with why.
    fn held_read(&self, factory: &str, held: BTreeMap<u64, String>);
    /// What the last sync of `factory` learnt of the issues the factory
    /// keeps refusing, for the next.
    fn stalls(&self, factory: &str) -> queue::stall::Stalls;
    fn stalls_read(&self, factory: &str, stalls: queue::stall::Stalls);
    /// What the last sync of `factory` read beside its view, for the line's
    /// record.
    fn line_read(&self, factory: &str, created: BTreeMap<u64, i64>, running: u32);
    /// A sync of `factory` failed, so no label changed.
    fn paused(&self, factory: &str, why: String);
    /// What `industry status --json` printed last.
    fn set_status(&self, status: Status);
    fn status(&self) -> Option<Status>;
    /// The factories the settings name, whose activity the page shows.
    fn known_factories(&self) -> BTreeSet<String>;
    /// What millwright's memory held of its actions, read just now.
    fn set_activity(&self, acts: Vec<activity::Act>);
    fn activity_failed(&self, why: String);
    /// The closed issues `factory` has now, read at `at`.
    fn closed_read(&self, factory: &str, closed: achievements::Closed, at: i64);
    fn closed_failed(&self, factory: &str, why: String, at: i64);
    /// The history lines `factory` gave at `at`.
    fn history_read(&self, factory: &str, lines: achievements::Lines, at: i64);
    fn history_failed(&self, factory: &str, why: String, at: i64);
    /// What the gate's `usage --json` printed, read at `at`.
    fn set_usage(&self, answer: wire::usage::Answer, at: i64) -> Result<(), String>;
    /// A line of the gate's `live --json`, read at `at`.
    fn set_live(&self, line: &str, at: i64) -> Result<(), String>;
    /// The gate gave no answer this time: the last one stays.
    fn usage_failed(&self);
    /// What wakes `factory`'s milestones pass, when it has one.
    fn milestones_wanted(&self, factory: &str) -> Option<Arc<Notify>>;
    /// What `factory`'s milestones pass read last.
    fn milestones_read(&self, factory: &str, read: Result<crate::milestones::View, String>);
    /// What the milestones pass of `f` makes Obeya's board from.
    fn lineup(&self, f: &str) -> Option<crate::milestones::Lineup>;
    /// The milestones pass filled `f`'s next release from the backlog.
    fn refilled(&self, f: &str, r: crate::milestones::Refilled);
}

/// The note for a factory whose tehas has no events tool yet.
pub const NO_WATCH: &str =
    "The live watch is not available until the factory's tehas has factory_events";

/// Reads `f`'s events from the stored cursor every `WATCH_EVERY` and hands
/// those that are news to its session, a `done` as `Input::Done` so it is
/// acted on as a turn of its own. With no cursor kept yet, the first read
/// only takes the cursor: what happened before the chat ran is not news to
/// it.
pub async fn watch(app: Arc<impl Hub>, store: Arc<Store>, f: Arc<Watched>, sink: Arc<dyn Sink>) {
    let mut said = false;
    let mut news = News::default();
    let mut every = tokio::time::interval(WATCH_EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        every.tick().await;
        let cursor = match store.cursor(&f.name) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", f.name);
                continue;
            }
        };
        let args = match &cursor {
            Some(c) => json!({"after": c}),
            None => json!({}),
        };
        let answer = match f.mcp.call("factory_events", args).await {
            Ok(a) => a,
            Err(McpError::Unavailable(_)) => {
                if !said {
                    app.note(&f.name, NO_WATCH);
                    said = true;
                }
                continue;
            }
            Err(e) => {
                eprintln!("industry-workshop: {}: factory_events: {e}", f.name);
                continue;
            }
        };
        let page = match Events::read(&answer) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("industry-workshop: {}: {e}", f.name);
                continue;
            }
        };
        let events = &page.events;
        let at = net::now();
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
            && let Some(seen) = app.events_seen(&f.name)
        {
            seen.notify_one();
        }
    }
}

/// Hands the queue rule's ranking for `f` to the factory: now, at once after
/// every person's move, and after events and every `SYNC_EVERY` no sooner
/// than `queue::budget::sync_wait` lets: the events and the timer share a
/// floor of `queue::budget::SYNC_FLOOR_SECS` between syncs, since each sync
/// reads every open issue from GitHub's shared budget. A sync that fails
/// changes nothing, and the tab says the queue is paused and why. The start
/// order (`tehas order set`) is the one signal of order the factory gets
/// (#822, #1001, #1029). For a managed factory, a sync that worked is followed by a pass over GitHub's own
/// fields, at most once in `queue::budget::FIELDS_EVERY_SECS`; one that fails is logged and leaves the queue as it is, since the
/// order is what tehas reads. While GitHub's rate limit holds the App's
/// requests, the log says so when the hold starts and when it ends, not on
/// every sync.
pub async fn keep_queue(app: Arc<impl Hub>, store: Arc<Store>, gh: Arc<Gh>, f: Arc<Watched>) {
    let (Some(wanted), Some(events)) = (app.sync_wanted(&f.name), app.events_seen(&f.name)) else {
        return;
    };
    let mut queue = Notice::default();
    let mut issue_fields = Notice::default();
    let mut held_said = BTreeMap::new();
    let mut decisions_said: Option<String> = None;
    let mut fields_at: Option<i64> = None;
    let mut refused = queue::fields::Refused::default();
    loop {
        let began = net::now();
        match queue_pass(&*app, &store, &gh, &f).await {
            Ok(Pass {
                view,
                held,
                decisions_unread,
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
                // The sync runs on every event and move; the fields are
                // written at most once a window, so the App's shared rate
                // limit is spent at the pace `queue::budget` sets. A try that
                // failed counts too, so a refusal is not retried at once.
                let now = net::now();
                if f.tickets == settings::Tickets::Managed
                    && queue::budget::may_write(fields_at, now)
                {
                    fields_at = Some(now);
                    let rules = fields::Rules {
                        login: &f.login,
                        retract: f.retract_links,
                    };
                    match fields::keep(&gh, &f.repo, &view, rules, &mut refused, now).await {
                        Ok(report) => {
                            // A link GitHub refused for good, or one that
                            // would close a cycle, is said once, not on
                            // every pass.
                            for said in &report.refused {
                                eprintln!("industry-workshop: {}: issue fields: {said}", f.name);
                            }
                            if let Some(said) = issue_fields.worked() {
                                eprintln!("industry-workshop: {}: issue fields: {said}", f.name);
                            }
                        }
                        Err(why) => {
                            if let Some(said) = issue_fields.failed(&why) {
                                eprintln!("industry-workshop: {}: issue fields: {said}", f.name);
                            }
                        }
                    }
                }
            }
            Err(why) => {
                if let Some(said) = queue.failed(&why) {
                    eprintln!("industry-workshop: {}: queue paused: {said}", f.name);
                }
                app.paused(&f.name, why);
            }
        }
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
        let floor = u64::try_from(queue::budget::sync_wait(
            Some(began),
            net::now(),
            queue::budget::Asked::Event,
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

/// Keeps a managed factory's milestones, and its view on the page, once a
/// [`MILESTONES_EVERY`] and after each press.
pub async fn keep_milestones(
    app: Arc<impl Hub>,
    store: Arc<Store>,
    gh: Arc<Gh>,
    setup: crate::milestones::Setup,
    state: std::path::PathBuf,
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
        let read = crate::milestones::keep_with(&*gh, &setup, &store, at, lineup.as_ref())
            .await
            .map(|(view, refilled)| {
                if let Some(r) = refilled {
                    app.refilled(&setup.factory, r);
                }
                if let Err(e) = crate::milestones::write_extra(&state, &setup, &view) {
                    eprintln!("industry-workshop: {}: milestones: {e}", setup.factory);
                }
                view
            });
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
pub async fn queue_pass(
    app: &dyn Hub,
    store: &Store,
    gh: &Gh,
    f: &Watched,
) -> Result<Pass, String> {
    let order = store.order(&f.name)?;
    let managed = (f.tickets == settings::Tickets::Managed).then_some(f.login.as_str());
    // A factory without `start-order` is older than industry manages
    // (`factory_api::LOWEST`): its queue waits, and nothing is written.
    let features = f.ordering.features().await?;
    app.answer_read(&f.name, features.answer);
    if !features.start_order {
        return Err(format!(
            "the factory lacks {:?}: industry needs tehas {} or later",
            factory_api::START_ORDER,
            factory_api::LOWEST
        ));
    }
    app.sync_started(&f.name, net::now());
    let refreshes = refreshes_asked(app.status().as_ref(), &f.name, net::now());
    let stalls = app.stalls(&f.name);
    let rules = github::Rules {
        lanes: f.lanes,
        reserved: &f.reserved,
        markers: &f.markers,
        managed,
        orders: f.ordering.orders(),
        refreshes: &refreshes,
        milestones: f.milestones,
        stalls: &stalls,
    };
    let r = github::sync(gh, &f.mcp, &f.repo, &order, &rules).await?;
    app.stalls_read(&f.name, r.stalls.clone());
    for why in r.unlabelled.iter().chain(&r.files_unread) {
        eprintln!("industry-workshop: {}: {why}", f.name);
    }
    if let Some(login) = managed {
        let at = net::now();
        if let Err(e) = tickets::record(store, &f.name, &r.tickets, login, at) {
            eprintln!("industry-workshop: {}: tickets: {e}", f.name);
        }
    }
    let kept = r.view.clone();
    let held = held_says(&r.held, &r.skipped);
    app.open_read(&f.name, r.open);
    app.held_read(&f.name, held.clone());
    app.synced(&f.name, r.view, r.next).await?;
    app.line_read(&f.name, r.created, r.running);
    Ok(Pass {
        view: kept,
        held,
        decisions_unread: r.decisions_unread,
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
}

/// Why each issue a sync left out of the start order is out, in a clause
/// for the chat: the overlap hold's issues and the stalled ones.
pub fn held_says(
    held: &BTreeMap<u64, queue::Overlap>,
    skipped: &BTreeMap<u64, String>,
) -> BTreeMap<u64, String> {
    let mut out: BTreeMap<u64, String> = skipped
        .iter()
        .map(|(&n, why)| (n, github::stalled_says(why)))
        .collect();
    out.extend(held.iter().map(|(&n, o)| (n, github::overlap_says(o))));
    out
}

/// The pull requests of `factory` whose refresh industry asked for and the
/// factory took, as `status` (the loop's last snapshot) says at `now`
/// (`wire::refreshes::Ask::pending`). None without a snapshot: then only a
/// pull request's `tehas:refreshing` holds an issue.
pub fn refreshes_asked(
    status: Option<&wire::status::View>,
    factory: &str,
    now: i64,
) -> BTreeSet<u64> {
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

/// Keeps pi's `gh` configuration in `dir` on a fresh installation token,
/// scoped to what an agent may do over `repos` (`owner/name`), and tells
/// `scrub` each one before pi can read it. The token is checked every
/// `every`; [`Gh::token_for`] renews the scoped one, never a wider one.
pub async fn keep_token(
    gh: Arc<Gh>,
    dir: PathBuf,
    scrub: Scrub,
    repos: Vec<String>,
    every: Duration,
) {
    match pi_scope(&repos) {
        Ok((home, scope)) => keep(&gh, &dir, &scrub, &home, &scope, every).await,
        Err(e) => eprintln!("industry-workshop: {e}"),
    }
}

/// Keeps the settings pull's own `gh` configuration in `dir` on a fresh
/// token that only reads `settings_repo` (`owner/name`). The pull timer
/// uses this directory, never pi's, whose token covers the factories only.
/// pi runs as the same user, so `scrub` is told each token too.
pub async fn keep_pull_token(
    gh: Arc<Gh>,
    dir: PathBuf,
    scrub: Scrub,
    settings_repo: String,
    every: Duration,
) {
    match pull_scope(&settings_repo) {
        Ok((home, scope)) => keep(&gh, &dir, &scrub, &home, &scope, every).await,
        Err(e) => eprintln!("industry-workshop: the settings repository: {e}"),
    }
}

/// The repository pi's token is minted on and its scope: what an agent may
/// do over `repos` of the first one's owner, whose installation it is.
pub fn pi_scope(repos: &[String]) -> Result<(String, github_client::app::Scope), String> {
    let home = repos
        .first()
        .cloned()
        .ok_or_else(|| "no factory repository to scope pi's token to".to_owned())?;
    let (owner, _) = github::split_repo(&home)?;
    let scope = github::agent_scope(repos, owner);
    Ok((home, scope))
}

/// The patrol's: code read over those of `targets` (`owner/name`) whose owner
/// is `home`'s, minted on `home`'s installation, the one pi's token is of.
/// A target need not be a factory, so pi's token, which covers the
/// factories alone, cannot clone a private one. A target of another owner
/// is left out: the patrol clones it without this token, which reads only a
/// public repository.
pub fn patrol_scope(
    home: &str,
    targets: &[String],
) -> Result<(String, github_client::app::Scope), String> {
    let (owner, _) = github::split_repo(home)?;
    let mut names: Vec<String> = targets
        .iter()
        .filter_map(|t| github::split_repo(t).ok())
        .filter(|(o, _)| *o == owner)
        .map(|(_, n)| n.to_owned())
        .collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        return Err(format!("no patrol target belongs to {owner}"));
    }
    Ok((home.to_owned(), github_client::app::Scope::read(&names)))
}

/// Keeps the patrol's own `gh` configuration in `dir` on a fresh token of
/// [`patrol_scope`]. A session clones its targets with it (`MW_PATROL_GH`);
/// pi's own token keeps covering the factories alone. pi runs as the same
/// user, so `scrub` is told each token too.
pub async fn keep_patrol_token(
    gh: Arc<Gh>,
    dir: PathBuf,
    scrub: Scrub,
    home: String,
    targets: Vec<String>,
    every: Duration,
) {
    match patrol_scope(&home, &targets) {
        Ok((home, scope)) => keep(&gh, &dir, &scrub, &home, &scope, every).await,
        Err(e) => eprintln!("industry-workshop: the patrol gets no token: {e}"),
    }
}

/// The settings pull's: code read over `settings_repo` alone.
pub fn pull_scope(settings_repo: &str) -> Result<(String, github_client::app::Scope), String> {
    let (_, name) = github::split_repo(settings_repo)?;
    Ok((
        settings_repo.to_owned(),
        github_client::app::Scope::read(&[name.to_owned()]),
    ))
}

/// One check of the token in `dir`: a token of `scope` on `home`'s
/// installation, written when it is not `written` (the one written last),
/// and told to `scrub` first. Returns the token the directory holds now.
pub async fn token_once(
    gh: &Gh,
    dir: &Path,
    scrub: &Scrub,
    home: &str,
    scope: &github_client::app::Scope,
    written: &str,
) -> Result<String, String> {
    let t = gh
        .token_for(home, Some(scope))
        .await
        .map_err(|e| format!("the App's token: {e}"))?;
    if t != written {
        scrub.rotate(&t);
        github::write_gh_config(dir, &t).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    Ok(t)
}

async fn keep(
    gh: &Gh,
    dir: &Path,
    scrub: &Scrub,
    home: &str,
    scope: &github_client::app::Scope,
    every: Duration,
) {
    let mut written = String::new();
    loop {
        match token_once(gh, dir, scrub, home, scope, &written).await {
            Ok(t) => written = t,
            Err(e) => eprintln!("industry-workshop: {e}"),
        }
        tokio::time::sleep(every).await;
    }
}

use factory_api::factory::AnswerAsk;
pub use gate_client::{AnswerFault, Gate};

use gate_client::{OK as GATE_OK, ask, ask_ok};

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
    fn status<'a>(&'a self, factory: &'a str) -> crate::ticket_chat::Fut<'a, factory_api::Status> {
        Box::pin(async move {
            // A failing or stale factory still answers, which is when the
            // progress line matters most.
            gate_client::factory_status(&self.gate, self.project(factory)?).await
        })
    }

    fn history<'a>(
        &'a self,
        factory: &'a str,
        n: u64,
    ) -> crate::ticket_chat::Fut<'a, factory_api::History> {
        Box::pin(async move {
            gate_client::factory_history_issue(&self.gate, self.project(factory)?, n).await
        })
    }

    fn skills<'a>(
        &'a self,
        factory: &'a str,
        chat: factory_api::ChatHost,
    ) -> crate::ticket_chat::Fut<'a, factory_api::PluginSkills> {
        Box::pin(async move {
            gate_client::plugin_skills(&self.gate, self.project(factory)?, chat).await
        })
    }

    fn answer<'a>(&'a self, factory: &'a str, ask: &'a AnswerAsk) -> Answering<'a> {
        Box::pin(async move {
            let project = self.project(factory).map_err(AnswerFault::Failed)?;
            gate_client::factory_answer(&self.gate, project, ask).await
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
}

impl Orders for GateOrders {
    fn api(&self) -> crate::ticket_chat::Fut<'_, factory_api::Api> {
        Box::pin(gate_client::factory_api(&self.gate, &self.project))
    }

    fn set<'a>(&'a self, issues: &'a [u64]) -> crate::ticket_chat::Fut<'a, factory_api::OrderShow> {
        Box::pin(gate_client::factory_order_set(
            &self.gate,
            &self.project,
            issues,
        ))
    }

    fn clear(&self) -> crate::ticket_chat::Fut<'_, factory_api::OrderShow> {
        Box::pin(gate_client::factory_order_clear(&self.gate, &self.project))
    }
}

/// Industry's status once, as the gate prints it.
pub async fn status_once(gate: &Gate) -> Result<wire::status::View, String> {
    let v = ask(gate, &["status", "--json"]).await?;
    v.read()
        .map_err(|_| "the gate's status is not a status the workshop reads".to_owned())
}

/// The token use of one factory, as the gate prints it: `usage --json
/// <project>`, which is what the gate allows. The factory is named because
/// the verb answers for one factory's settings only, so the gate cannot print
/// a factory the caller was not asking about. An older gate refuses the form,
/// which is a failed read like any other.
pub async fn usage_once(gate: &Gate, factory: &str) -> Result<wire::usage::Answer, String> {
    let v = ask(gate, &["usage", "--json", factory]).await?;
    v.read()
        .map_err(|_| "the gate's usage is not an answer the workshop reads".to_owned())
}

/// The exit codes of the gate's `factory history <p>`: 1 when the factory
/// gave no lines, 75 when another read of the project holds its lock.
const HISTORY_NO_LINES: i32 = 1;
const HISTORY_BUSY: i32 = 75;
/// What the page keeps of a history read the gate refused because another
/// read of the same project holds its lock. The only verb that answers 75,
/// and the only read of the workshop's that holds a lock.
const HISTORY_BUSY_WHY: &str = "another history read of this factory is running";

/// One factory's history, as the gate's `factory history <p>` prints it, read
/// by [`achievements::gate_history`] - which is what says what an answer must
/// be, and the only reader of the gate's body. An answer the workshop does not
/// speak, and any other exit, is a failed read; the reason names the read and
/// never what the gate printed.
pub async fn history_once(gate: &Gate, project: &str) -> Result<achievements::Lines, String> {
    let answer = ask_ok(
        gate,
        &["factory", "history", project],
        &[GATE_OK, HISTORY_NO_LINES],
        &[(HISTORY_BUSY, HISTORY_BUSY_WHY)],
    )
    .await?;
    // A body that is not the gate's answer, and one that is but does not
    // read, are the same failed read.
    let unread = || "the gate's factory history is not an answer the workshop reads".to_owned();
    let answer = answer
        .read::<achievements::GateAnswer>()
        .map_err(|_| unread())?;
    achievements::gate_history(answer).ok_or_else(unread)
}

/// Reads industry's status every `STATUS_EVERY` for the landing page. A
/// failed read keeps the last one.
///
/// Each change the loop's liveness check reports goes into the chat of
/// `factories` it is about as it is read, once: the time of the last one
/// put there is kept in `state`, so a restart does not say it again.
pub async fn keep_status(app: Arc<impl Hub>, gate: Gate, state: PathBuf, factories: Vec<String>) {
    let noted = crate::liveness::noted_path(&state);
    let mut mark = crate::liveness::read_mark(&noted, net::now());
    loop {
        match status_once(&gate).await {
            Ok(v) => {
                let (notes, latest) = crate::liveness::due(&v, mark, &factories);
                for (factory, text) in notes {
                    app.note(&factory, &text);
                }
                if latest != mark {
                    mark = latest;
                    if let Err(e) = crate::liveness::write_mark(&noted, mark) {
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
        let read = usage_once(&gate, &factory).await;
        if let Err(e) = read.and_then(|v| app.set_usage(v, at)) {
            eprintln!("industry-workshop: token use: {e}");
            app.usage_failed();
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
    let mut child = tokio::process::Command::new(&gate.program)
        .args(&gate.args)
        .args(["live", "--json"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{}: {e}", gate.program.display()))?;
    let out = child.stdout.take().ok_or("the gate has no output")?;
    let mut lines = tokio::io::BufReader::new(out).lines();
    // A line a second is promised; none for this long is a stream that hangs.
    while let Some(line) = tokio::time::timeout(STATUS_TIMEOUT, lines.next_line())
        .await
        .map_err(|_| "the gate's live stream went quiet".to_owned())?
        .map_err(|e| format!("the gate's live stream: {e}"))?
    {
        let at = net::now();
        app.set_live(&line, at)?;
    }
    let status = child.wait().await.map_err(|e| e.to_string())?;
    Ok((!status.success()).then(|| status.code().unwrap_or(-1)))
}

/// Reads the closed issues of `f` from GitHub and its history from the gate
/// every `ACHIEVEMENTS_EVERY`, for the achievements panel. The two are read
/// apart: one failing keeps the cards the other gave. A failed read keeps the
/// last good one and records the failure and its time, so the panel says the
/// read failed and when rather than showing a factory that did nothing.
///
/// `history` is None when industry.toml has no `[archive]`: the gate refuses
/// `factory history <p>` without one, so the history is not asked for at all.
pub async fn keep_achievements(
    app: Arc<impl Hub>,
    gh: Arc<Gh>,
    history: Option<Gate>,
    f: Arc<Watched>,
    scrub: Scrub,
) {
    let mut every = tokio::time::interval(achievements::ACHIEVEMENTS_EVERY);
    every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The factories the workshop reads are spread over the interval by where each
    // sits in its list, so N factories do not ask their gate and GitHub at the
    // same instant on boot and every pass after it.
    let of = u32::try_from(f.of).unwrap_or(1).max(1);
    let index = u32::try_from(f.index).unwrap_or(0).min(of - 1);
    let spread = achievements::ACHIEVEMENTS_EVERY.mul_f64(f64::from(index) / f64::from(of));
    tokio::time::sleep(spread).await;
    let mut notice = Notice::default();
    loop {
        every.tick().await;
        achievements_pass(&*app, &gh, history.as_ref(), &f, &scrub, &mut notice).await;
    }
}

/// One pass of the achievements reads for one factory: the closed issues from
/// GitHub and the history from the gate, each kept as it comes, both stamped
/// with one moment so the two reads of a pass age together. Its own function
/// so a test can take two passes in a row and see a read fail against what the
/// pass before it kept.
///
/// A reason is run through `scrub` before it is logged or kept: the readers
/// name a verb or a status and never a request, and this is the second layer
/// for that promise, the one the chat's lines are given.
///
/// `history` is the gate to read the history through, or None when the
/// history reads are off (no `[archive]`): the pass then reads the closed
/// issues alone and keeps no history, read or failed.
///
/// `notice` keeps a hold on GitHub's rate limit to one line when it starts
/// and one when it ends, across passes.
pub async fn achievements_pass(
    app: &dyn Hub,
    gh: &Gh,
    history: Option<&Gate>,
    f: &Watched,
    scrub: &Scrub,
    notice: &mut Notice,
) {
    // The clock once, and the window read with it: the window arithmetic is
    // the achievements module's, not this reader's.
    let at = net::now();
    let since = achievements::since(at);
    let closed = gh.closed_issues(&f.repo, since);
    let history = async {
        match history {
            Some(gate) => Some(history_once(gate, &f.project).await),
            None => None,
        }
    };
    // The two reads share nothing and are kept apart, so a GitHub endpoint
    // that stalls cannot hold up the history card of the same pass.
    let (closed, history) = tokio::join!(closed, history);
    match closed {
        Ok(issues) => {
            if let Some(said) = notice.worked() {
                eprintln!("industry-workshop: {}: closed issues: {said}", f.name);
            }
            app.closed_read(&f.name, achievements::Closed::read(issues, since), at);
        }
        Err(e) => {
            let why = scrub.clean(&e);
            if let Some(said) = notice.failed(&why) {
                eprintln!("industry-workshop: {}: closed issues: {said}", f.name);
            }
            app.closed_failed(&f.name, why, at);
        }
    }
    match history {
        None => {}
        Some(Ok(lines)) => app.history_read(&f.name, lines, at),
        Some(Err(e)) => {
            let why = scrub.clean(&e);
            eprintln!("industry-workshop: {}: history: {why}", f.name);
            app.history_failed(&f.name, why, at);
        }
    }
}

/// Reads millwright's actions from its memory at `memory` every
/// `STATUS_EVERY` for the landing page, off the async threads: SQLite
/// blocks. A failed read keeps the last one, and the page says why.
pub async fn keep_activity(app: Arc<impl Hub>, memory: PathBuf) {
    let memory: Arc<Path> = memory.into();
    loop {
        let factories = app.known_factories();
        let path = Arc::clone(&memory);
        let read = tokio::task::spawn_blocking(move || activity::read(&path, &factories))
            .await
            .unwrap_or_else(|e| Err(format!("read: {e}")));
        match read {
            Ok(acts) => app.set_activity(acts),
            Err(e) => {
                eprintln!("industry-workshop: millwright activity: {e}");
                app.activity_failed(e);
            }
        }
        tokio::time::sleep(STATUS_EVERY).await;
    }
}

/// Measures `tmp`, the container's memory-backed `/tmp`, and the scratch
/// under `root` every `SCRATCH_EVERY`, off the async threads. When `/tmp`
/// passes `scratch::TMP_WARN`, and when it is back under, the log and every
/// factory's chat hear it once: any session may have filled it.
pub async fn keep_scratch(app: Arc<impl Hub>, tmp: PathBuf, root: PathBuf) {
    let mut watch = scratch::Watch::default();
    loop {
        let (t, r) = (tmp.clone(), root.clone());
        if let Ok(reading) = tokio::task::spawn_blocking(move || Reading::take(&t, &r)).await
            && let Some(said) = watch.on(reading)
        {
            eprintln!("industry-workshop: {said}");
            for f in app.known_factories() {
                app.note(&f, &said);
            }
        }
        tokio::time::sleep(SCRATCH_EVERY).await;
    }
}
