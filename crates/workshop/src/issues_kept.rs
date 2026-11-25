//! The tickets the ticket pages read lately, as the board read them
//! (`tehas_ports::WorkItem`), kept so a page is served the last read at
//! once while a newer one is read behind it.
//!
//! Each read takes a number when it starts. A read that lands after a newer
//! one started and landed is dropped, so a slow read behind a page never
//! puts back what a press read after it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

use tehas_ports::WorkItem;

/// A factory and an issue number.
pub type Key = (String, u64);

struct One {
    started: u64,
    at: i64,
    /// None once a press made the kept read wrong: the next page reads it
    /// before it is served.
    issue: Option<WorkItem>,
}

#[derive(Default)]
struct Inner {
    next: u64,
    kept: BTreeMap<Key, One>,
    refreshing: BTreeSet<Key>,
}

/// At most `cap` issues, each with when its read started.
pub struct IssuesKept {
    cap: usize,
    inner: Mutex<Inner>,
}

impl IssuesKept {
    pub fn new(cap: usize) -> Self {
        IssuesKept {
            cap,
            inner: Mutex::new(Inner::default()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The number of a read that starts now, to give [`IssuesKept::keep`].
    pub fn start(&self) -> u64 {
        let mut i = self.lock();
        i.next += 1;
        i.next
    }

    /// The issue as last read and when that read started, unless a press
    /// made it wrong.
    pub fn get(&self, key: &Key) -> Option<(i64, WorkItem)> {
        let i = self.lock();
        let one = i.kept.get(key)?;
        Some((one.at, one.issue.clone()?))
    }

    /// Keeps what read `started` at `at` got, None for no such issue, unless
    /// a read that started later was kept first. True when what a page shows
    /// may differ for it.
    pub fn keep(&self, started: u64, at: i64, key: Key, got: Option<WorkItem>) -> bool {
        let mut i = self.lock();
        if i.kept.get(&key).is_some_and(|o| o.started > started) {
            return false;
        }
        let Some(v) = got else {
            return i.kept.remove(&key).is_some_and(|o| o.issue.is_some());
        };
        self.room_for(&mut i, &key);
        let changed = i.kept.get(&key).and_then(|o| o.issue.as_ref()) != Some(&v);
        i.kept.insert(
            key,
            One {
                started,
                at,
                issue: Some(v),
            },
        );
        changed
    }

    /// The kept read is wrong now: the next page reads before it is served,
    /// and a read that started before this is not kept.
    pub fn forget(&self, key: &Key) {
        let mut i = self.lock();
        i.next += 1;
        let started = i.next;
        let at = i.kept.get(key).map_or(i64::MIN, |o| o.at);
        self.room_for(&mut i, key);
        i.kept.insert(
            key.clone(),
            One {
                started,
                at,
                issue: None,
            },
        );
    }

    /// Drops the oldest read when `key` would be one too many.
    fn room_for(&self, i: &mut Inner, key: &Key) {
        if i.kept.len() >= self.cap
            && !i.kept.contains_key(key)
            && let Some(oldest) = i
                .kept
                .iter()
                .min_by_key(|(_, o)| o.at)
                .map(|(k, _)| k.clone())
        {
            i.kept.remove(&oldest);
        }
    }

    /// Marks `key` as being read behind a page. False when it already is,
    /// and then no second read starts.
    pub fn begin_refresh(&self, key: &Key) -> bool {
        self.lock().refreshing.insert(key.clone())
    }

    /// The read behind a page of `key` is over.
    pub fn end_refresh(&self, key: &Key) {
        self.lock().refreshing.remove(key);
    }
}
