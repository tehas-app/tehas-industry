//! What the workshop keeps between requests and passes, and the channels
//! its streams hear changes on: each factory's tab and its last sync, the
//! status, the landing page's reads (usage, activity, achievements) and the
//! factories' own reads for the progress line. The App holds one [`Board`];
//! the passes write it and the routes read it. It is the one place the
//! events of I11 will be raised from.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Utc};
use queue::View;
use tokio::sync::{Notify, broadcast};
use wire::View as Status;
use wire::{Answer, LIVE_SECONDS, LiveLine};

use crate::achievements::{self, Kept as Achievements};
use crate::activity;
use crate::holders::Judged;
use crate::store::Store;
use crate::whose_text::{self, Epics};
use net::now;
use workshop_auth::presence::Presence;
use workshop_sessions::{Keep as _, Kind, Line, Sink};

/// The App's kept state and its channels.
pub struct Board {
    /// The sessions' own: each new line's sequence number, which the
    /// streams follow.
    pub notify: broadcast::Sender<(String, i64)>,
    /// What every open stream hears of.
    pub changes: broadcast::Sender<Change>,
    /// Each new line of seconds, for the pages' live streams.
    pub live: broadcast::Sender<()>,
    /// The factories of `[workshop]`, each with its session.
    pub tabs: BTreeMap<String, Tab>,
    pub status: Mutex<Option<Status>>,
    pub known: Mutex<Known>,
    pub usage: Mutex<KeptUsage>,
    pub activity: Mutex<activity::Kept>,
    /// The achievements reads: the closed issues and the history lines of each
    /// factory, each with the failure of its own.
    pub achievements: Mutex<Achievements>,
    pub floor_read: Mutex<FloorRead>,
}

impl Board {
    /// The board of `tabs`, with `notify` the sessions' channel and
    /// `book` the token panel's kept colours.
    pub fn new(
        notify: broadcast::Sender<(String, i64)>,
        tabs: Vec<(String, Arc<dyn Sink>)>,
        book: Book,
    ) -> Board {
        let tabs = tabs
            .into_iter()
            .map(|(name, sink)| {
                (
                    name,
                    Tab {
                        sink,
                        presence: Mutex::new(Presence::new()),
                        synced: Mutex::new(Synced::default()),
                        moves: tokio::sync::Mutex::new(()),
                        sync: Arc::new(Notify::new()),
                        events: Arc::new(Notify::new()),
                    },
                )
            })
            .collect();
        Board {
            notify,
            changes: broadcast::channel(256).0,
            live: broadcast::channel(16).0,
            tabs,
            status: Mutex::new(None),
            known: Mutex::new(Known::default()),
            usage: Mutex::new(KeptUsage {
                book,
                ..KeptUsage::default()
            }),
            activity: Mutex::new(activity::Kept::default()),
            achievements: Mutex::new(Achievements::default()),
            floor_read: Mutex::new(FloorRead::default()),
        }
    }
}

/// What the passes write and the routes read: each call touches the kept
/// state alone.
impl Board {
    /// What the queue's keeper waits on: a move asks for a sync through it.
    pub fn sync_wanted(&self, factory: &str) -> Option<Arc<Notify>> {
        self.tabs.get(factory).map(|t| Arc::clone(&t.sync))
    }

    /// What the queue's keeper waits on for the factory's events, which ask
    /// for a sync no sooner than `queue::sync_wait` lets.
    pub fn events_seen(&self, factory: &str) -> Option<Arc<Notify>> {
        self.tabs.get(factory).map(|t| Arc::clone(&t.events))
    }

    /// A sync of `factory` begins its read of GitHub at `at`.
    pub fn sync_started(&self, factory: &str, at: i64) {
        if let Some(tab) = self.tabs.get(factory) {
            lock(&tab.synced).started = Some(at);
        }
    }

    /// What the sync read of `factory`'s features
    /// (`watch::Ordering::features`): every one industry needs, `answer`
    /// and `question` among them, or the first it lacks.
    pub fn features_read(&self, factory: &str, features: crate::watch::Features) {
        if let Some(tab) = self.tabs.get(factory) {
            lock(&tab.synced).features = Some(features);
        }
    }

    /// Whether `factory`'s features list every one industry needs, as
    /// [`Board::features_read`] with `Manageable`; false forgets the read.
    pub fn answer_read(&self, factory: &str, has: bool) {
        if let Some(tab) = self.tabs.get(factory) {
            lock(&tab.synced).features = has.then_some(crate::watch::Features::Manageable);
        }
    }

    /// The open issues the last sync of `factory` read, by number, for the
    /// first view of a ticket page, and those it could not read
    /// (`left_out`), each with why in a person's words, which Obeya's
    /// tickets and releases answers list as `left_out`. Both are set under
    /// one lock, so no answer sees a ticket gone from `open` and not yet
    /// left out.
    ///
    /// It gives back each issue whose millwright acts or logbook read other
    /// than the kept read's, by their content, for the pass to tell
    /// ([`crate::watch::Hub::tickets_changed`], IND-B82). An issue with no
    /// kept read (the first sync after a start, a new issue, one that was
    /// left out) is not among them: a page that never saw it reads it whole
    /// when opened, and a hint for every open ticket at a start would flood
    /// the streams.
    pub fn open_read(
        &self,
        factory: &str,
        open: BTreeMap<u64, tehas_ports::WorkItem>,
        left_out: BTreeMap<u64, String>,
    ) -> Vec<u64> {
        let Some(tab) = self.tabs.get(factory) else {
            return Vec::new();
        };
        let mut s = lock(&tab.synced);
        let told = open
            .iter()
            .filter(|(n, new)| s.open.get(n).is_some_and(|old| !tells_alike(old, new, **n)))
            .map(|(n, _)| *n)
            .collect();
        s.open = open;
        s.left_out = left_out;
        told
    }

    /// Whose hold counts, as the last sync of `factory` read it.
    pub fn judged_read(&self, factory: &str, judged: Judged) {
        if let Some(tab) = self.tabs.get(factory) {
            lock(&tab.synced).judged = judged;
        }
    }

    /// Whose hold counts for `factory` at `now`: nothing is known once no
    /// sync has read it for a while ([`Judged::at`]).
    pub fn judged(&self, factory: &str, now: i64) -> Judged {
        let read = self.tabs.get(factory).map(|t| lock(&t.synced));
        read.and_then(|s| s.judged.at(now).cloned())
            .unwrap_or_default()
    }

    /// Which epics' texts do not count, as the last sync of `factory` read
    /// them. Gives the sentences that were not said yet.
    pub fn epics_settled(&self, factory: &str, epics: Epics) -> Vec<String> {
        let Some(tab) = self.tabs.get(factory) else {
            return Vec::new();
        };
        let before = std::mem::replace(&mut lock(&tab.synced).epics, epics.clone());
        let new = epics.said.iter().filter(|s| !before.said.contains_key(s.0));
        new.map(|(n, why)| format!("#{n}: {why}")).collect()
    }

    /// `item` of `factory` with the holds that count alone, and why its text
    /// makes no epic.
    pub fn settle(&self, factory: &str, item: &mut tehas_ports::WorkItem, now: i64) {
        queue::ticket::settle(item, &self.judged(factory, now).strangers);
        let synced = self.tabs.get(factory).map(|t| lock(&t.synced));
        let said = synced.as_ref().zip(crate::open_work::number(item));
        whose_text::say(item, said.and_then(|(s, n)| s.epics.said.get(&n)));
    }

    /// What the overlap hold kept out of `factory`'s start order on its
    /// last sync, each issue with why, for the queue's page. The next
    /// [`crate::watch::Hub::synced`] sends it.
    pub fn held_read(&self, factory: &str, held: BTreeMap<u64, String>) {
        if let Some(tab) = self.tabs.get(factory) {
            lock(&tab.synced).held = held;
        }
    }

    /// What the last sync of `factory` learnt of the issues the factory
    /// keeps refusing, for the next.
    pub fn stalls(&self, factory: &str) -> queue::Stalls {
        self.tabs
            .get(factory)
            .map(|tab| lock(&tab.synced).stalls.clone())
            .unwrap_or_default()
    }

    /// Keeps what a sync of `factory` learnt of the issues the factory
    /// keeps refusing ([`Board::stalls`]).
    pub fn stalls_read(&self, factory: &str, stalls: queue::Stalls) {
        if let Some(tab) = self.tabs.get(factory) {
            lock(&tab.synced).stalls = stalls;
        }
    }

    /// What the last sync of `factory` read beside its view, for the line's
    /// record.
    pub fn line_read(&self, factory: &str, created: BTreeMap<u64, i64>, running: u32) {
        if let Some(tab) = self.tabs.get(factory) {
            let mut s = lock(&tab.synced);
            s.created = created;
            s.running = running;
        }
    }

    /// A sync of `factory` failed, so no label changed: the tab says why.
    pub fn paused(&self, factory: &str, why: String) {
        let Some(tab) = self.tabs.get(factory) else {
            return;
        };
        lock(&tab.synced).paused = Some(why);
        let _ = self.changes.send(Change::Queue(factory.to_owned()));
    }

    /// What `industry status --json` printed last, if it has been read.
    pub fn status(&self) -> Option<Status> {
        lock(&self.status).clone()
    }

    /// The factories the settings name, whose activity the page shows.
    pub fn known_factories(&self) -> BTreeSet<String> {
        lock(&self.known).factories.clone()
    }

    /// What millwright's memory held of its actions, read just now.
    pub fn set_activity(&self, acts: Vec<activity::Act>) {
        *lock(&self.activity) = activity::Kept {
            acts: Some(acts),
            failed: None,
        };
    }

    /// The memory did not read this time: the last read stays, with why.
    pub fn activity_failed(&self, why: String) {
        lock(&self.activity).failed = Some(why);
    }

    /// The closed issues `factory` has now, read at `at`: the last good read
    /// of the achievements panel, replacing the failure of an earlier one.
    pub fn closed_read(&self, factory: &str, closed: achievements::Closed, at: i64) {
        lock(&self.achievements).set_closed(factory, closed, at);
    }

    /// The closed-issue read of `factory` failed: the cards it last gave stay,
    /// with the failure and its time.
    pub fn closed_failed(&self, factory: &str, why: String, at: i64) {
        lock(&self.achievements).closed_failed(factory, why, at);
    }

    /// The history lines `factory` gave at `at`.
    pub fn history_read(&self, factory: &str, lines: achievements::Lines, at: i64) {
        lock(&self.achievements).set_history(factory, lines, at);
    }

    /// The history read of `factory` failed: the lines it last gave stay, with
    /// the failure and its time.
    pub fn history_failed(&self, factory: &str, why: String, at: i64) {
        lock(&self.achievements).history_failed(factory, why, at);
    }

    /// The gate gave no answer this time: the last one stays.
    pub fn usage_failed(&self) {
        lock(&self.usage).failed = true;
    }

    /// A sync of `factory` went through, kept in `store`: the order is put in step with
    /// `view` and Priority loses what it no longer holds back, under the
    /// lock a move takes, so a move made while GitHub was read is kept.
    /// `read_at` is when the read that gave `view` began (a kept read's own
    /// time), which the queue's age is counted from.
    pub async fn synced(
        &self,
        store: &Store,
        factory: &str,
        view: View,
        next: Vec<u64>,
        read_at: i64,
    ) -> Result<(), String> {
        let tab = self
            .tabs
            .get(factory)
            .ok_or_else(|| format!("{factory} is not a factory of [workshop]"))?;
        {
            let _moves = tab.moves.lock().await;
            let order = store.order(factory)?;
            let order = queue::settle(&queue::keep(&order, &view), &view);
            store.set_order(factory, &order)?;
            let mut s = lock(&tab.synced);
            s.view = Some(view);
            s.read_at = Some(read_at);
            // A kept read began before this sync did.
            s.read_from = s.started.take().map(|at| at.min(read_at));
            s.next = next;
            s.paused = None;
        }
        let _ = self.changes.send(Change::Queue(factory.to_owned()));
        Ok(())
    }

    /// A quiet note in `factory`'s chat, kept in `store`.
    pub fn note(&self, store: &Store, factory: &str, text: &str) {
        self.append(
            store,
            factory,
            &Line {
                kind: Kind::Note,
                text: text.to_owned(),
                links: Vec::new(),
                at: now(),
                from: None,
            },
        );
    }

    /// Keeps `line` in `store` and tells the windows. Its sequence number, unless the
    /// store refused it.
    pub fn append(&self, store: &Store, factory: &str, line: &Line) -> Option<i64> {
        match store.append(factory, line) {
            Ok(seq) => {
                // No window listening is not an error.
                let _ = self.notify.send((factory.to_owned(), seq));
                Some(seq)
            }
            Err(e) => {
                eprintln!("industry-workshop: {factory}: {e}");
                None
            }
        }
    }

    /// What the page keeps of `factory`'s achievements: its closed issues and
    /// history lines, each with its own failure, and when they were read.
    /// None before the factory's first pass. This is the surface the page
    /// draws from: one factory per tab, with no clone of the other factories.
    pub fn achievements_view(&self, factory: &str) -> Option<achievements::Factory> {
        lock(&self.achievements).factories.get(factory).cloned()
    }

    /// The achievements reads of every factory, for a view that walks them
    /// all: the panel's All tab. The per-factory [`Self::achievements_view`]
    /// is the surface a factory's own tab draws from, so a page that names
    /// one factory does not copy the store of every other.
    pub fn achievements_kept(&self) -> Achievements {
        lock(&self.achievements).clone()
    }

    /// A line of the gate's `live --json`, read at `at` ([`read_live`]):
    /// the streams hear of it.
    pub fn set_live(&self, live: LiveLine, at: i64) {
        lock(&self.usage).live = Some((live, at));
        let _ = self.live.send(());
    }
}

/// Whether two reads of ticket `n` give the same millwright acts and the
/// same logbook, as Obeya's ticket view shows them.
fn tells_alike(old: &tehas_ports::WorkItem, new: &tehas_ports::WorkItem, n: u64) -> bool {
    crate::obeya::item_millwright_acts(old, n) == crate::obeya::item_millwright_acts(new, n)
        && crate::ticket_chat::logbook(old) == crate::ticket_chat::logbook(new)
}

/// A std mutex's guard, poison or not: every value behind one here is whole
/// between statements.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A line of the gate's `live --json`, or why it is not one: a line that
/// does not read, or a row of the wrong length.
pub fn read_live(line: &str) -> Result<LiveLine, String> {
    let live: LiveLine = serde_json::from_str(line)
        .map_err(|_| "a line of the gate's live stream does not read".to_owned())?;
    if let Some(s) = &live.seconds {
        if DateTime::parse_from_rfc3339(&s.end).is_err() {
            return Err("the gate's live line: its end is not a time".to_owned());
        }
        if s.rows.iter().any(|r| r.tokens.len() != LIVE_SECONDS) {
            return Err(format!(
                "the gate's live line: a row is not {LIVE_SECONDS} seconds"
            ));
        }
    }
    Ok(live)
}

/// What the last sync of a factory's queue saw.
#[derive(Default)]
pub struct Synced {
    /// None until GitHub was first read.
    pub view: Option<View>,
    /// When `view` was read, in Unix seconds: a failed sync leaves it, so
    /// the queue's age says how old what it shows is.
    pub read_at: Option<i64>,
    pub next: Vec<u64>,
    /// Each issue the overlap hold kept out of the start order on the last
    /// sync, with why (`open_work::overlap_says`), for the page (#824).
    pub held: BTreeMap<u64, String>,
    /// Why the labels are left as they are, when the last sync failed.
    pub paused: Option<String>,
    /// What the line's record takes from the last sync: each open issue's
    /// creation, and the cycles the factory said were running.
    pub created: BTreeMap<u64, i64>,
    pub running: u32,
    /// Each open issue as the last sync read it: a ticket page's first view
    /// is built from it with no call to GitHub.
    pub open: BTreeMap<u64, tehas_ports::WorkItem>,
    /// Each open issue the last sync could not read, with why in a
    /// person's words (`open_work::outcome_clause`, `Speaker::Plain`): in no
    /// view and not in `open`. Obeya's answers list them as `left_out`.
    pub left_out: BTreeMap<u64, String>,
    /// Whose hold counts (`holders::judge`).
    pub judged: Judged,
    /// Which epics' texts do not count (`whose_text`).
    pub epics: Epics,
    /// When the sync under way began its read, and when the one that gave
    /// `view` began: what the milestones pass changed after it is not in
    /// `view`.
    pub started: Option<i64>,
    pub read_from: Option<i64>,
    /// What the queue rule learnt of the issues the factory keeps refusing
    /// (`queue::stall`), for the next sync. A restart forgets it, which
    /// stalls nothing.
    pub stalls: queue::Stalls,
    /// What the sync last read of the factory's features: every one
    /// industry needs, `answer` and `question` among them, or the first it
    /// lacks. None until read: an answer press then waits for the read.
    pub features: Option<crate::watch::Features>,
}

pub struct Tab {
    pub sink: Arc<dyn Sink>,
    pub presence: Mutex<Presence>,
    pub synced: Mutex<Synced>,
    /// Held from reading the stored order to writing it, so two moves, or
    /// a move and a sync, do not write over each other.
    pub moves: tokio::sync::Mutex<()>,
    /// A press asks for a sync through it, which runs at once.
    pub sync: Arc<Notify>,
    /// The factory's events ask for a sync through it, which waits for
    /// `queue::sync_wait`.
    pub events: Arc<Notify>,
}

/// A change every open stream of the factory hears of.
#[derive(Clone, Debug)]
pub enum Change {
    Queue(String),
    Presence(String),
    Waits(String),
    /// A press on a ticket of a factory, a newer read of it behind a page,
    /// or a sync that read its millwright acts or logbook changed: every
    /// chat about it hears.
    Ticket(String, u64),
    /// A message in one person's chat about a ticket: only theirs hears.
    Chat(String, u64, String),
    /// A new answer of the gate's `usage --json`, which holds every
    /// factory's tokens: every stream hears.
    Usage,
    /// A factory's milestones pass read a view other than the one kept:
    /// its releases, and the basis a release move is checked against, may
    /// have changed, while its queue and tickets did not.
    Releases(String),
    /// The milestones pass filled a factory's next release from the
    /// backlog: the release's title and the tickets moved into it.
    Refill(String, String, Vec<u64>),
    /// An event the loop raised, new in the status just read, with its
    /// factory as `source`: the `/annex/obeya` stream of that factory relays it.
    Event(Box<wire::events::Envelope>),
}

/// How long a factory's plugin skills are used again, in seconds: they
/// change only when a plugin is built or its grants change.
pub const FLOOR_SKILLS_FRESH: i64 = 60;

/// What the gate last said of each factory and each ticket's history, and
/// when, for the progress line. A failed read is kept as none for as long,
/// so a gate that does not answer is not asked on every page.
#[derive(Default)]
pub struct FloorRead {
    pub status: BTreeMap<String, (i64, Option<factory_api::Status>)>,
    pub history: BTreeMap<(String, u64), (i64, Option<Lines>)>,
    pub skills: SkillsRead,
}

/// Each factory's plugin skills for each chat host, and when they were read.
/// Only a read that answered is kept: a host shown no skills because the
/// gate failed would be told the factory has none.
#[derive(Default)]
pub struct SkillsRead(BTreeMap<(String, factory_api::ChatHost), (i64, factory_api::PluginSkills)>);

impl SkillsRead {
    /// The skills read for `f` and `chat` less than `FLOOR_SKILLS_FRESH`
    /// before `at`.
    pub fn fresh(
        &self,
        f: &str,
        chat: factory_api::ChatHost,
        at: i64,
    ) -> Option<factory_api::PluginSkills> {
        self.0
            .get(&(f.to_owned(), chat))
            .filter(|(when, _)| (0..FLOOR_SKILLS_FRESH).contains(&(at - when)))
            .map(|(_, s)| s.clone())
    }

    pub fn keep(
        &mut self,
        f: &str,
        chat: factory_api::ChatHost,
        at: i64,
        s: factory_api::PluginSkills,
    ) {
        self.0.insert((f.to_owned(), chat), (at, s));
    }
}

/// One ticket's lines of `tehas history`, oldest first.
pub type Lines = Vec<factory_api::Cycle>;

/// What the settings say of the factories, for the pages: which names are
/// factories, the repository of each factory with a chat, for its GitHub
/// links. A factory's tag is not here: it comes from
/// `industry status --json`, which the loop refreshes every 30 seconds and
/// which holds what factory.toml says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    pub factories: BTreeSet<String>,
    pub repos: BTreeMap<String, String>,
    /// The gateway's pools as a person on the tailnet calls them.
    pub endpoints: Vec<settings::view::Endpoint>,
}

/// How many models hold a colour. The theme's stage colours carry no more
/// that can be told apart; see the note on `.m1` in `chat.css`.
pub const SLOTS: usize = 6;

/// The days the token panel draws, counted back from an answer's moment.
pub const USAGE_DAYS: i64 = 30;

/// Who a person's local work is told of to somebody who may not read its
/// factory.
pub const OTHERS: &str = "others";

/// Which model holds which colour. Kept between reads and restarts: a
/// colour follows its model, not its rank.
pub type Book = [Option<String>; SLOTS];

/// An answer of the gate's `usage --json` that reads, with its moment
/// parsed: the slots are counted back from it.
#[derive(Clone, Debug)]
pub struct Usage {
    pub at: DateTime<Utc>,
    answer: Answer,
}

impl std::ops::Deref for Usage {
    type Target = Answer;

    fn deref(&self) -> &Answer {
        &self.answer
    }
}

impl Usage {
    /// `answer` as the panel draws it, or why it is not one. An answer whose
    /// times do not read is refused, so a part of it cannot show as nothing.
    pub fn read(answer: Answer) -> Result<Usage, String> {
        let at = DateTime::parse_from_rfc3339(&answer.at)
            .map_err(|_| format!("the gate's usage: {:?} is not a time", answer.at))?
            .with_timezone(&Utc);
        // The slots are counted back from `at`, and that must not panic.
        if at.checked_sub_signed(Duration::days(USAGE_DAYS)).is_none() {
            return Err("the gate's usage has a time out of range".to_owned());
        }
        for r in &answer.hours {
            NaiveDateTime::parse_from_str(&format!("{}:00", r.at), "%Y-%m-%dT%H:%M")
                .map_err(|_| format!("the gate's usage: {:?} is not an hour", r.at))?;
        }
        for r in &answer.minutes {
            NaiveDateTime::parse_from_str(&r.at, "%Y-%m-%dT%H:%M")
                .map_err(|_| format!("the gate's usage: {:?} is not a minute", r.at))?;
        }
        for r in &answer.days {
            NaiveDate::parse_from_str(&r.at, "%Y-%m-%d")
                .map_err(|_| format!("the gate's usage: {:?} is not a day", r.at))?;
        }
        Ok(Usage { at, answer })
    }

    /// The answer as the gate printed it.
    pub fn answer(&self) -> &Answer {
        &self.answer
    }

    /// The answer for somebody who may read the factories `may` takes: the
    /// local work of a person on another factory is [`OTHERS`]'. Every total
    /// stays, as a total names nobody.
    pub fn naming(&self, may: impl Fn(&str) -> bool) -> Usage {
        let mut a = self.answer.clone();
        let hide = |factory: &str, person: &mut String| {
            if !may(factory) && !person.is_empty() && person != wire::NO_PERSON {
                OTHERS.clone_into(person);
            }
        };
        for r in a.in_flight.iter_mut().flatten() {
            hide(&r.factory, &mut r.person);
        }
        for r in a.last_5m.iter_mut().chain(&mut a.last_60m) {
            hide(&r.factory, &mut r.person);
        }
        for r in a.minutes.iter_mut().chain(&mut a.hours).chain(&mut a.days) {
            hide(&r.factory, &mut r.person);
        }
        Usage {
            at: self.at,
            answer: a,
        }
    }

    /// The answer as one factory may see it: the rows of `factory` only, and
    /// no `first_error`, whose text can come from any line of the records.
    /// The count in `unreadable` stays, and a missing `in_flight` stays
    /// missing, since "not known" is not "none". Done before drawing, so a
    /// mistake there cannot leak a row.
    ///
    /// `by_issue` is narrowed too, down to the one row of `factory`: leaving
    /// the whole map in would keep every other factory's tokens in what a
    /// factory's page is drawn from.
    pub fn narrow(&self, factory: &str) -> Usage {
        let mut a = self.answer.clone();
        if let Some(f) = a.in_flight.as_mut() {
            f.retain(|r| r.factory == factory);
        }
        a.last_5m.retain(|r| r.factory == factory);
        a.last_60m.retain(|r| r.factory == factory);
        for rows in [&mut a.minutes, &mut a.hours, &mut a.days] {
            rows.retain(|r| r.factory == factory);
        }
        a.by_issue.retain(|f, _| f == factory);
        a.first_error = None;
        Usage {
            at: self.at,
            answer: a,
        }
    }
}

/// The token use the landing page shows.
#[derive(Default)]
pub struct KeptUsage {
    /// The gate's answer as read, and when, by the server's clock.
    pub last: Option<(Usage, i64)>,
    /// Whether the last time the gate was asked it gave no answer.
    pub failed: bool,
    pub book: Book,
    /// The last line of the gate's `live --json`, and when it was read.
    pub live: Option<(LiveLine, i64)>,
}

/// The oldest line of seconds still drawn, by the server's clock. The gate
/// sends one a second, so this is a stream that has stopped, not a slow one.
pub const LIVE_MAX_AGE: i64 = 30;

impl KeptUsage {
    pub fn live(&self) -> Option<&LiveLine> {
        self.live
            .as_ref()
            .filter(|(_, at)| (now() - at).abs() <= LIVE_MAX_AGE)
            .map(|(l, _)| l)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skills_read_are_used_again_for_a_minute_per_factory_and_host() {
        use factory_api::{ChatHost, PluginSkills};
        let mut read = SkillsRead::default();
        assert_eq!(read.fresh("acme-web", ChatHost::Wizard, 1000), None);
        read.keep(
            "acme-web",
            ChatHost::Wizard,
            1000,
            PluginSkills::none(ChatHost::Wizard),
        );
        let kept = read.fresh("acme-web", ChatHost::Wizard, 1000 + FLOOR_SKILLS_FRESH - 1);
        assert_eq!(kept, Some(PluginSkills::none(ChatHost::Wizard)));
        assert_eq!(FLOOR_SKILLS_FRESH, 60);
        assert_eq!(read.fresh("acme-web", ChatHost::Wizard, 1060), None);
        assert_eq!(read.fresh("acme-web", ChatHost::Wizard, 999), None, "ahead");
        assert_eq!(read.fresh("acme-web", ChatHost::Assistant, 1001), None);
        assert_eq!(read.fresh("acme-api", ChatHost::Wizard, 1001), None);
    }
}
