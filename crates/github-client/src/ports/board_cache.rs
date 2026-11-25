//! What the board keeps between reads (I4 slice 9): workshop-sync's rules
//! for its queue read, moved behind the port. They lived in
//! github-client's 1.x `Client` cache, which workshop-sync's `Gh` held one of
//! per process, until I4 slice 23. This cache is one per site (`Shared::board_cache`), made by
//! each `GitHub::new`. A process that holds two sites of one repository
//! sees a write through one in the other only once the other's kept answer
//! is older than its `max_age`, as with a write from another process.
//! Nothing here is written to disk.
//!
//! The rules, each as workshop-sync keeps it:
//! - A kept answer is never given as a fresh one. `Board::open_work`
//!   always asks GitHub and keeps what it answered; only `Served::Kept`
//!   gives a kept answer back, and says so, with when it was read and the
//!   generation it was read under.
//! - Each write this site makes to a repository moves its generation on
//!   (`wrote`), and an answer kept under an older generation is never
//!   served again, so a person never sees their own write missing. The
//!   generation is read before a read begins, so a read that began while
//!   a write was out is kept under the older one.
//! - An answer is served while it is younger than the age its caller takes
//!   (`EPICS_REUSE`, 180 seconds, for the milestones' background pass, as
//!   workshop-sync's `open_epics`): 179 seconds old is served, 180 is not.
//! - An entry is keyed by everything its answer depends on: the
//!   repository, who read it (the credential's kind, scope and person) and
//!   the ask, bound included. An answer read with one credential is never
//!   served to another.
//! - A failure keeps nothing: it never overwrites a good entry, and never
//!   moves an entry's time on.
//! - The digest-vouched fields: the queue's read keeps, per open ticket,
//!   its title, update time, kind and blockers (`Vouch`, workshop-sync's
//!   `fields::digest`). A later read of those fields is still good while
//!   the queue's read, made after it and younger than `SYNC_MAX_AGE`, shows
//!   every open ticket as it was (`still`).
//! - A REST read asked again sends the ETag of its last answer; a 304 says
//!   the answer is as it was, and the kept body is served (and counted as
//!   served). A 304 with nothing kept is no answer: `Unread(Inconsistent)`.
//!
//! Bounds: at most `KEPT_MAX` (16) answers and `TAGGED_MAX` (256) tagged
//! REST answers, the one kept longest ago dropped first; an answer older
//! than `KEPT_AGE_MAX` (600 s) or a tagged one older than `TAGGED_AGE_MAX`
//! (3600 s) is dropped when the cache is next touched.
//!
//! Time: an age is decided on a monotonic clock (`Clock::now`, `Steady` on
//! the site, workshop-sync's `Instant`), so a wall clock stepped back never
//! makes an entry young again; an entry whose start is after now is past
//! its life. The wall time a read began (`Clock::wall`) is shown to the
//! caller beside a kept answer and decides nothing. A test sets both.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use tehas_ports::{BoardAsk, Bound, Kind, OpenWork, TicketKey};

use super::site::Cred;

/// How old the queue's last read may be for the milestones' background
/// pass to take the epics from it rather than ask GitHub again (a person's
/// press always reads them fresh): workshop-sync's `EPICS_REUSE`, the floor
/// between syncs and a minute more.
pub(crate) const EPICS_REUSE: i64 = 180;

/// How old the queue's read may be to vouch for a later read of the
/// fields: workshop-sync's `SYNC_MAX_AGE`.
pub(crate) const SYNC_MAX_AGE: i64 = 180;

/// How many board answers are kept at most. An answer of the open work
/// holds every open ticket with its notes, so far fewer than the client's
/// 256 small reads.
pub(crate) const KEPT_MAX: usize = 16;

/// How old a kept answer may grow before it is dropped: past every age a
/// caller takes (the fields' own 600 seconds included).
pub(crate) const KEPT_AGE_MAX: i64 = 600;

/// How many REST answers are kept with their ETags at most, as the client.
pub(crate) const TAGGED_MAX: usize = 256;

/// How old a tagged answer may grow before it is dropped and read whole
/// again.
pub(crate) const TAGGED_AGE_MAX: i64 = 3600;

/// The cache's time, in seconds: `now` monotonic, for every age; `wall`
/// since the epoch, for what a caller is shown. A test sets both.
pub(crate) trait Clock: Send + Sync {
    fn now(&self) -> i64;
    fn wall(&self) -> i64;
}

/// The site's clock: seconds since it was made, by `Instant`, and the
/// wall clock for display.
pub(crate) struct Steady(std::time::Instant);

impl Steady {
    pub(crate) fn new() -> Steady {
        Steady(std::time::Instant::now())
    }
}

impl Clock for Steady {
    fn now(&self) -> i64 {
        i64::try_from(self.0.elapsed().as_secs()).unwrap_or(i64::MAX)
    }

    fn wall(&self) -> i64 {
        net::now()
    }
}

/// When a read began: on the monotonic clock, for its age, and on the
/// wall clock, to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub(crate) mono: i64,
    pub(crate) wall: i64,
}

/// Whether something begun at `at` is younger than `max` at `now`. One
/// begun after now (a clock that went back) is past its life.
pub(crate) fn young(now: i64, at: i64, max: i64) -> bool {
    now >= at && now - at < max
}

/// An answer, fresh from GitHub or kept, and plain about which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Served<T> {
    /// GitHub answered it now.
    Fresh(T),
    /// Kept from a read that began at the wall time `at` (shown, not
    /// decided on) under `generation`.
    Kept {
        answer: Arc<T>,
        at: i64,
        generation: u64,
    },
}

/// What one open ticket's fields were in a read: what vouches for a later
/// read of them (workshop-sync's `fields::digest`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Vouch {
    pub(crate) key: TicketKey,
    pub(crate) title: String,
    pub(crate) updated: i64,
    pub(crate) kind: Option<Kind>,
    pub(crate) blockers: Vec<String>,
}

/// What `open` vouches for: each ticket's fields, or None when a ticket
/// failed, since a ticket not read vouches for nothing.
pub(crate) fn vouch(open: &OpenWork) -> Option<Vec<Vouch>> {
    open.items
        .items()
        .iter()
        .map(|(key, got)| {
            let item = got.as_ref().ok()?;
            let t = &item.ticket;
            Some(Vouch {
                key: key.clone(),
                title: t.digest.title.clone(),
                updated: t.digest.updated.secs(),
                kind: t.digest.kind.clone(),
                blockers: t.blockers.iter().map(|b| format!("{b:?}")).collect(),
            })
        })
        .collect()
}

/// Whether a read whose tickets were `kept` still holds, given what the
/// queue's read `synced` vouches for and whether that read began no
/// earlier than it (`older`): the same open tickets, each with the same
/// title, update time, kind and blockers. Pure.
pub(crate) fn still(kept: &[Vouch], synced: &[Vouch], older: bool) -> bool {
    older && kept == synced
}

/// Who read an answer, as far as what they may read goes: the factory's
/// account by its scope, a person by their key and the login the keyring
/// holds for it (so a key reused for another login is another reader), a
/// given token by its key, login and scope, or nobody.
pub(crate) fn who(cred: &Cred, login: Option<&str>) -> String {
    let login = login.unwrap_or("");
    match cred {
        Cred::Ours(scope) => format!("ours {scope:?}"),
        Cred::Person(key, _) => format!("person {key:?} {login}"),
        // Never reached: `Work::who` keeps nothing of the operator's, whose
        // login the site does not know. The arm stays because `Cred` is
        // matched whole here, so a credential added later must be named.
        Cred::Operator(_) => "operator".to_owned(),
        Cred::Given(key, _, scope) => format!("given {key:?} {login} {scope:?}"),
        Cred::Deploy(_) => "deploy".to_owned(),
        Cred::Anonymous => "anonymous".to_owned(),
    }
}

/// An answer kept: when its read began, under which generation.
struct Entry {
    answer: Arc<OpenWork>,
    at: Stamp,
    generation: u64,
}

/// The fields a read vouches for, kept with when it began.
struct Vouched {
    vouch: Vec<Vouch>,
    at: Stamp,
    generation: u64,
}

/// A REST answer kept with its ETag, and when it was kept.
struct Tagged {
    tag: String,
    body: bytes::Bytes,
    at: i64,
    order: u64,
}

/// (repository, who, ask)
type Key = (String, String, String);

#[derive(Default)]
struct Inner {
    generations: BTreeMap<String, u64>,
    kept: BTreeMap<Key, Entry>,
    vouched: BTreeMap<(String, String), Vouched>,
    tagged: BTreeMap<(String, String), Tagged>,
    next: u64,
    served: u64,
}

/// The board's cache: one per site.
pub(crate) struct BoardCache {
    inner: Mutex<Inner>,
    clock: Arc<dyn Clock>,
}

fn lower(repo: &str) -> String {
    repo.to_ascii_lowercase()
}

/// The ask and its bound as one key: every field of the ask, so two asks
/// that differ anywhere are kept apart.
pub(crate) fn ask_key(ask: &BoardAsk, bound: Bound) -> String {
    format!("{ask:?} {}", bound.get())
}

impl BoardCache {
    pub(crate) fn new(clock: Arc<dyn Clock>) -> BoardCache {
        BoardCache {
            inner: Mutex::default(),
            clock,
        }
    }

    /// When a read begins now.
    pub(crate) fn stamp(&self) -> Stamp {
        Stamp {
            mono: self.clock.now(),
            wall: self.clock.wall(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = self.clock.now();
        inner
            .kept
            .retain(|_, e| young(now, e.at.mono, KEPT_AGE_MAX));
        inner
            .vouched
            .retain(|_, v| young(now, v.at.mono, KEPT_AGE_MAX));
        inner.tagged.retain(|_, t| young(now, t.at, TAGGED_AGE_MAX));
        inner
    }

    /// `repo`'s generation: how many writes this process has made to it.
    pub(crate) fn generation(&self, repo: &str) -> u64 {
        self.lock()
            .generations
            .get(&lower(repo))
            .copied()
            .unwrap_or(0)
    }

    /// A write to `repo`: nothing read of it before is served again.
    ///
    /// Every write handle the site makes calls it before its send and
    /// again after the answer (`Items::send_write`), as workshop-sync's
    /// 1.x's `Client` moved its generation.
    pub(crate) fn wrote(&self, repo: &str) {
        let mut inner = self.lock();
        *inner.generations.entry(lower(repo)).or_insert(0) += 1;
    }

    /// The answer kept for `key`, when it was read under `repo`'s current
    /// generation and is younger than `max_age` seconds. Counted as served.
    pub(crate) fn kept(&self, key: &Key, max_age: i64) -> Option<Served<OpenWork>> {
        let mut inner = self.lock();
        let now = self.clock.now();
        let current = inner.generations.get(&key.0).copied().unwrap_or(0);
        let e = inner.kept.get(key)?;
        if e.generation != current || !young(now, e.at.mono, max_age) {
            return None;
        }
        let served = Served::Kept {
            answer: Arc::clone(&e.answer),
            at: e.at.wall,
            generation: e.generation,
        };
        inner.served += 1;
        Some(served)
    }

    /// Keeps `answer`, read for `key` from `at` under `generation`, unless
    /// the repository was written since the read began, or what is kept
    /// began later: of two reads that overlap, the one that
    /// began last is kept, whichever ends last. Past `KEPT_MAX`, the entry
    /// read longest ago goes.
    pub(crate) fn keep(&self, key: Key, at: Stamp, generation: u64, answer: OpenWork) {
        let mut inner = self.lock();
        // A write since the read began (`wrote` is called before a write
        // goes and again when its answer is back) means the read may have
        // seen the repository either side of it: it is not kept.
        let current = inner.generations.get(&key.0).copied().unwrap_or(0);
        if generation != current || inner.kept.get(&key).is_some_and(|e| e.at.mono > at.mono) {
            return;
        }
        if inner.kept.len() >= KEPT_MAX
            && !inner.kept.contains_key(&key)
            && let Some(oldest) = inner
                .kept
                .iter()
                .min_by_key(|(_, e)| e.at.mono)
                .map(|(k, _)| k.clone())
        {
            inner.kept.remove(&oldest);
        }
        inner.kept.insert(
            key,
            Entry {
                answer: Arc::new(answer),
                at,
                generation,
            },
        );
    }

    /// Keeps what a read of every open ticket of `repo` by `who` vouches
    /// for, read from `at` under `generation`.
    pub(crate) fn keep_vouch(
        &self,
        repo: &str,
        who: &str,
        at: Stamp,
        generation: u64,
        vouch: Vec<Vouch>,
    ) {
        let mut inner = self.lock();
        let key = (lower(repo), who.to_owned());
        let current = inner.generations.get(&key.0).copied().unwrap_or(0);
        if generation != current || inner.vouched.get(&key).is_some_and(|v| v.at.mono > at.mono) {
            return;
        }
        inner.vouched.insert(
            key,
            Vouched {
                vouch,
                at,
                generation,
            },
        );
    }

    /// What the last read of every open ticket of `repo` by `who` vouches
    /// for, and the wall time it began: when younger than `SYNC_MAX_AGE`
    /// and read under the current generation.
    pub(crate) fn vouching(&self, repo: &str, who: &str) -> Option<(Vec<Vouch>, i64)> {
        let inner = self.lock();
        let now = self.clock.now();
        let current = inner.generations.get(&lower(repo)).copied().unwrap_or(0);
        let v = inner.vouched.get(&(lower(repo), who.to_owned()))?;
        (v.generation == current && young(now, v.at.mono, SYNC_MAX_AGE))
            .then(|| (v.vouch.clone(), v.at.wall))
    }

    /// The ETag and the body last answered to `path` read by `who`.
    pub(crate) fn tag(&self, who: &str, path: &str) -> Option<(String, bytes::Bytes)> {
        let inner = self.lock();
        inner
            .tagged
            .get(&(who.to_owned(), path.to_owned()))
            .map(|t| (t.tag.clone(), t.body.clone()))
    }

    /// Keeps `body`, answered to `path` read by `who` with the ETag `tag`.
    /// Past `TAGGED_MAX`, the one kept longest ago goes.
    pub(crate) fn put_tag(&self, who: &str, path: &str, tag: &str, body: bytes::Bytes) {
        let mut inner = self.lock();
        let key = (who.to_owned(), path.to_owned());
        if inner.tagged.len() >= TAGGED_MAX
            && !inner.tagged.contains_key(&key)
            && let Some(oldest) = inner
                .tagged
                .iter()
                .min_by_key(|(_, t)| t.order)
                .map(|(k, _)| k.clone())
        {
            inner.tagged.remove(&oldest);
        }
        let order = inner.next;
        inner.next += 1;
        let at = self.clock.now();
        inner.tagged.insert(
            key,
            Tagged {
                tag: tag.to_owned(),
                body,
                at,
                order,
            },
        );
    }

    /// Drops what was kept for `path` read by `who`: GitHub answered it
    /// anew with no ETag, so the old one names no answer it would give.
    pub(crate) fn drop_tag(&self, who: &str, path: &str) {
        self.lock()
            .tagged
            .remove(&(who.to_owned(), path.to_owned()));
    }

    /// Counts a kept answer served on a 304.
    pub(crate) fn served_tag(&self) {
        self.lock().served += 1;
    }

    /// How many kept answers were served, kept board answers and tagged
    /// REST answers both.
    pub(crate) fn served(&self) -> u64 {
        self.lock().served
    }

    /// How many board answers and tagged answers are kept.
    pub(crate) fn sizes(&self) -> (usize, usize) {
        let inner = self.lock();
        (inner.kept.len(), inner.tagged.len())
    }
}

/// `send`, one write to `repo`, with `cache` told of it before and again
/// after, whatever it answered (`BoardCache::wrote`): the one way every
/// write handle of the site sends, the tickets and blueprints ports'
/// (`Items::send_write`) and the code host's (`code_host_writes`). Told
/// before, a read that begins while the write is out keeps nothing; told
/// after, nothing read before the write's answer is served. A handle with
/// no cache sends alone.
pub(crate) fn around<T>(cache: Option<&BoardCache>, repo: &str, send: impl FnOnce() -> T) -> T {
    if let Some(cache) = cache {
        cache.wrote(repo);
    }
    let answer = send();
    if let Some(cache) = cache {
        cache.wrote(repo);
    }
    answer
}

/// The key of an answer of `repo` read by `who` for `ask` and `bound`.
pub(crate) fn key_of(repo: &str, who: &str, ask: &BoardAsk, bound: Bound) -> Key {
    (lower(repo), who.to_owned(), ask_key(ask, bound))
}
