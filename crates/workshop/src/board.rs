//! What the workshop keeps between requests and passes, and the channels
//! its streams hear changes on: each factory's tab and its last sync, the
//! status, the landing page's reads (usage, activity, achievements) and the
//! factories' own reads for the progress line. The App holds one [`Board`];
//! the passes write it and the routes read it. It is the one place the
//! events of I11 will be raised from.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use queue::View;
use serde_json::Value;
use tokio::sync::{Notify, broadcast};
use wire::status::View as Status;
use wire::usage::LiveLine;

use crate::achievements::Kept as Achievements;
use crate::activity;
use crate::pages::Known;
use crate::usage::{Book, Usage};
use net::now;
use workshop_auth::presence::Presence;
use workshop_sessions::session::Sink;

/// The App's kept state and its channels.
pub(crate) struct Board {
    /// The sessions' own: each new line's sequence number, which the
    /// streams follow.
    pub(crate) notify: broadcast::Sender<(String, i64)>,
    /// What every open stream hears of.
    pub(crate) changes: broadcast::Sender<Change>,
    /// Each new line of seconds, for the pages' live streams.
    pub(crate) live: broadcast::Sender<()>,
    /// The factories of `[workshop]`, each with its session.
    pub(crate) tabs: BTreeMap<String, Tab>,
    pub(crate) status: Mutex<Option<Status>>,
    pub(crate) known: Mutex<Known>,
    pub(crate) usage: Mutex<KeptUsage>,
    pub(crate) activity: Mutex<activity::Kept>,
    /// The achievements reads: the closed issues and the history lines of each
    /// factory, each with the failure of its own.
    pub(crate) achievements: Mutex<Achievements>,
    pub(crate) floor_read: Mutex<FloorRead>,
}

impl Board {
    /// The board of `tabs`, with `notify` the sessions' channel and
    /// `book` the token panel's kept colours.
    pub(crate) fn new(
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

/// What the last sync of a factory's queue saw.
#[derive(Default)]
pub(crate) struct Synced {
    /// None until GitHub was first read.
    pub(crate) view: Option<View>,
    /// When `view` was read, in Unix seconds: a failed sync leaves it, so
    /// the queue's age says how old what it shows is.
    pub(crate) read_at: Option<i64>,
    pub(crate) next: Vec<u64>,
    /// Each issue the overlap hold kept out of the start order on the last
    /// sync, with why (`github::overlap_says`), for the page (#824).
    pub(crate) held: BTreeMap<u64, String>,
    /// Why the labels are left as they are, when the last sync failed.
    pub(crate) paused: Option<String>,
    /// What the line's record takes from the last sync: each open issue's
    /// creation, and the cycles the factory said were running.
    pub(crate) created: BTreeMap<u64, i64>,
    pub(crate) running: u32,
    /// Each open issue as the last sync read it: a ticket page's first view
    /// is built from it with no call to GitHub.
    pub(crate) open: BTreeMap<u64, Value>,
    /// When the sync under way began its read, and when the one that gave
    /// `view` began: what the milestones pass changed after it is not in
    /// `view`.
    pub(crate) started: Option<i64>,
    pub(crate) read_from: Option<i64>,
    /// What the queue rule learnt of the issues the factory keeps refusing
    /// (`queue::stall`), for the next sync. A restart forgets it, which
    /// stalls nothing.
    pub(crate) stalls: queue::stall::Stalls,
    /// Whether the factory's features list `answer`, as the sync read them
    /// last. None until read: an answer press then waits for the read.
    pub(crate) answer: Option<bool>,
}

pub(crate) struct Tab {
    pub(crate) sink: Arc<dyn Sink>,
    pub(crate) presence: Mutex<Presence>,
    pub(crate) synced: Mutex<Synced>,
    /// Held from reading the stored order to writing it, so two moves, or
    /// a move and a sync, do not write over each other.
    pub(crate) moves: tokio::sync::Mutex<()>,
    /// A press asks for a sync through it, which runs at once.
    pub(crate) sync: Arc<Notify>,
    /// The factory's events ask for a sync through it, which waits for
    /// `queue::budget::sync_wait`.
    pub(crate) events: Arc<Notify>,
}

/// A change every open stream of the factory hears of.
#[derive(Clone, Debug)]
pub(crate) enum Change {
    Queue(String),
    Presence(String),
    Waits(String),
    /// A press on a ticket of a factory: every chat about it hears.
    Ticket(String, u64),
    /// A message in one person's chat about a ticket: only theirs hears.
    Chat(String, u64, String),
    /// A new answer of the gate's `usage --json`, which holds every
    /// factory's tokens: every stream hears.
    Usage,
    /// The milestones pass filled a factory's next release from the
    /// backlog: the release's title and the tickets moved into it.
    Refill(String, String, Vec<u64>),
}

/// How long a factory's plugin skills are used again, in seconds: they
/// change only when a plugin is built or its grants change.
pub(crate) const FLOOR_SKILLS_FRESH: i64 = 60;

/// What the gate last said of each factory and each ticket's history, and
/// when, for the progress line. A failed read is kept as none for as long,
/// so a gate that does not answer is not asked on every page.
#[derive(Default)]
pub(crate) struct FloorRead {
    pub(crate) status: BTreeMap<String, (i64, Option<factory_api::Status>)>,
    pub(crate) history: BTreeMap<(String, u64), (i64, Option<Lines>)>,
    pub(crate) skills: SkillsRead,
}

/// Each factory's plugin skills for each chat host, and when they were read.
/// Only a read that answered is kept: a host shown no skills because the
/// gate failed would be told the factory has none.
#[derive(Default)]
pub(crate) struct SkillsRead(
    BTreeMap<(String, factory_api::ChatHost), (i64, factory_api::PluginSkills)>,
);

impl SkillsRead {
    /// The skills read for `f` and `chat` less than `FLOOR_SKILLS_FRESH`
    /// before `at`.
    pub(crate) fn fresh(
        &self,
        f: &str,
        chat: factory_api::ChatHost,
        at: i64,
    ) -> Option<factory_api::PluginSkills> {
        self.0
            .get(&(f.to_owned(), chat))
            .filter(|(when, _)| at - when < FLOOR_SKILLS_FRESH)
            .map(|(_, s)| s.clone())
    }

    pub(crate) fn keep(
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
pub(crate) type Lines = Vec<factory_api::Cycle>;

/// The token use the landing page shows.
#[derive(Default)]
pub(crate) struct KeptUsage {
    /// The gate's answer as read, and when, by the server's clock.
    pub(crate) last: Option<(Usage, i64)>,
    /// Whether the last time the gate was asked it gave no answer.
    pub(crate) failed: bool,
    pub(crate) book: Book,
    /// The last line of the gate's `live --json`, and when it was read.
    pub(crate) live: Option<(LiveLine, i64)>,
}

/// The oldest line of seconds still drawn, by the server's clock. The gate
/// sends one a second, so this is a stream that has stopped, not a slow one.
pub(crate) const LIVE_MAX_AGE: i64 = 30;

impl KeptUsage {
    pub(crate) fn live(&self) -> Option<&LiveLine> {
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
        assert_eq!(read.fresh("acme-web", ChatHost::Assistant, 1001), None);
        assert_eq!(read.fresh("acme-api", ChatHost::Wizard, 1001), None);
    }
}
