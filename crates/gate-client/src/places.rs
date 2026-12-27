//! The places of what is asked through the gate. Each request runs a program
//! here, one on the host and one in the factory, so no more run at once than
//! there are places: a share for the pages, one for the annexes and one for
//! what the workshop asks by itself, with a smaller part of it for one person
//! and one for one factory. Every request of this crate takes a [`Place`], and
//! only [`Places`] gives one.
//!
//! A place comes back when its program has ended, also where nobody waits for
//! the answer any more: the program on the host goes on until it is done,
//! whether or not the connection to it is still there.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::{Notify, Semaphore};
use tokio::time::Instant;

/// The programs that may run at once for the people at the pages.
pub const PEOPLE: usize = 16;
/// For the annexes, all of them together.
pub const ANNEXES: usize = 12;
/// For what the workshop asks for nobody in particular: its loops, which are
/// one for each factory and a few beside, and what a page has read behind it.
pub const OWN: usize = 8;
/// For one person, at the pages, and again through an annex. A ticket needs
/// three.
pub const ONE: usize = 6;
/// For one factory within a share, so that one that hangs leaves room for the
/// others. The workshop itself asks one thing of a factory at a time.
pub const FACTORY: usize = 4;
/// For one person at one factory, so that nobody has all of [`FACTORY`]. It is
/// what a ticket needs.
pub const THERE: usize = 3;
/// How many requests of one person may wait for a place at once, whatever for.
pub const WAITING: usize = 24;

/// How long a caller waits for a place, where its own bound is not shorter.
pub const PLACE_WAIT: Duration = Duration::from_secs(2);

/// The connections to the host that may begin within [`START`]. sshd turns
/// some away from the tenth that has not signed in yet (`MaxStartups`).
const STARTS: usize = 8;
/// Longer than a connection to the same host takes to sign in.
const START: Duration = Duration::from_millis(250);

/// How long the log keeps quiet of one share after it said that it is full.
const SAID_AGAIN: i64 = 60;

/// Whose places a request takes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum By {
    /// The person of a page, by what their caller counts one person as.
    Person(String),
    /// An annex, for the person of its session where the call has one.
    Annex(Option<String>),
    /// The workshop, for nobody in particular.
    Own,
}

impl By {
    /// `whom` is one text for one person, compared as it is.
    pub fn person(whom: String) -> By {
        By::Person(whom)
    }

    /// The same for the person of an annex's session, where there is one.
    pub fn annex(whom: Option<String>) -> By {
        By::Annex(whom)
    }

    fn share(&self) -> Share {
        match self {
            By::Person(_) => Share::People,
            By::Annex(_) => Share::Annexes,
            By::Own => Share::Own,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Share {
    People,
    Annexes,
    Own,
}

impl Share {
    fn most(self) -> usize {
        match self {
            Share::People => PEOPLE,
            Share::Annexes => ANNEXES,
            Share::Own => OWN,
        }
    }

    /// What one factory has of it.
    fn at_a_factory(self) -> usize {
        match self {
            Share::People | Share::Annexes => FACTORY,
            Share::Own => 1,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Share::People => "the people's",
            Share::Annexes => "the annexes'",
            Share::Own => "the workshop's own",
        }
    }
}

/// Why there is no place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPlace {
    /// The share is full, or the caller's part of it, or its turn is later.
    Full,
    /// The same of what the factory has of the share: the others are free.
    Factory,
}

/// Where a request waits: for its share, or for this factory's part of it.
type Line = Option<String>;

#[derive(Default)]
struct Held {
    taken: BTreeMap<By, usize>,
    at: BTreeMap<(By, String), usize>,
    /// Who waits where, and with how many requests.
    waiting: BTreeMap<(By, Line), usize>,
}

impl Held {
    /// The places of `who`, all of them or those at one factory.
    fn has(&self, who: &By, line: &Line) -> usize {
        let n = match line {
            None => self.taken.get(who),
            Some(f) => self.at.get(&(who.clone(), f.clone())),
        };
        n.copied().unwrap_or(0)
    }

    /// Whether `by` stands back in `line` for one who waits there with fewer
    /// places than it has.
    fn is_later(&self, by: &By, line: &Line) -> bool {
        let (share, mine) = (by.share(), self.has(by, line));
        let mut waiting = self.waiting.keys();
        waiting.any(|(who, at)| who.share() == share && at == line && self.has(who, line) < mine)
    }
}

/// The places, and who has them. One for each workshop: a [`crate::Gate`]
/// has it, and its clones share it.
pub struct Places {
    held: Mutex<Held>,
    /// Told of each place given back and of each caller that stops waiting.
    moved: Notify,
    starts: Arc<Semaphore>,
    /// When the log last said of each share that it is full.
    said: [AtomicI64; 3],
}

impl Default for Places {
    fn default() -> Places {
        Places {
            held: Mutex::default(),
            moved: Notify::new(),
            starts: Arc::new(Semaphore::new(STARTS)),
            said: Default::default(),
        }
    }
}

/// One place, given back as it is dropped. Whoever runs a program holds it
/// until that program has ended.
pub struct Place {
    places: Arc<Places>,
    by: By,
    factory: Option<String>,
}

impl Places {
    /// A place for `by` to ask `factory`, now or not at all.
    pub fn take(self: &Arc<Self>, by: &By, factory: Option<&str>) -> Result<Place, NoPlace> {
        let mut held = lock(&self.held);
        let share = by.share();
        let own = share == Share::Own;
        let of_share = held.taken.iter().filter(|(who, _)| who.share() == share);
        let all: usize = of_share.map(|(_, n)| n).sum();
        let part = !own && held.has(by, &None) >= ONE;
        if all >= share.most() || part || held.is_later(by, &None) {
            return Err(NoPlace::Full);
        }
        if let Some(f) = factory {
            let line = Some(f.to_owned());
            let there = held.at.iter();
            let there = there.filter(|((who, at), _)| who.share() == share && at == f);
            let all: usize = there.map(|(_, n)| n).sum();
            let part = !own && held.has(by, &line) >= THERE;
            if all >= share.at_a_factory() || part || held.is_later(by, &line) {
                return Err(NoPlace::Factory);
            }
            *held.at.entry((by.clone(), f.to_owned())).or_default() += 1;
        }
        *held.taken.entry(by.clone()).or_default() += 1;
        Ok(Place {
            places: Arc::clone(self),
            by: by.clone(),
            factory: factory.map(str::to_owned),
        })
    }

    /// The same, waited for: [`PLACE_WAIT`] at most, and less where `bound` is
    /// short, so that a caller hears that it was busy and not that the factory
    /// was late.
    pub async fn wait(
        self: &Arc<Self>,
        by: &By,
        factory: &str,
        bound: Duration,
    ) -> Result<Place, NoPlace> {
        self.wait_for(by, factory, bound, || self.take(by, Some(factory)))
            .await
    }

    /// A place for a loop of the workshop, to ask `factory` or all of them,
    /// however long it takes: each loop asks one thing at a time.
    pub async fn turn(self: &Arc<Self>, factory: Option<&str>) -> Place {
        loop {
            let moved = self.moved.notified();
            tokio::pin!(moved);
            moved.as_mut().enable();
            if let Ok(place) = self.take(&By::Own, factory) {
                return place;
            }
            moved.await;
        }
    }

    /// What `get` gives, which asks `factory` for `by`, asked again whenever
    /// something moved, as long as [`Places::wait`] waits.
    pub async fn wait_for<T>(
        self: &Arc<Self>,
        by: &By,
        factory: &str,
        bound: Duration,
        mut get: impl FnMut() -> Result<T, NoPlace>,
    ) -> Result<T, NoPlace> {
        let until = Instant::now() + PLACE_WAIT.min(bound * 3 / 4);
        let mut waits = Waits {
            places: self,
            by,
            line: None,
        };
        loop {
            let moved = self.moved.notified();
            tokio::pin!(moved);
            // Listening before the look, so nothing between the two is missed.
            moved.as_mut().enable();
            let why = match get() {
                Ok(got) => return Ok(got),
                Err(why) => why,
            };
            let room = waits.stand(match why {
                NoPlace::Full => None,
                NoPlace::Factory => Some(factory.to_owned()),
            });
            if !room || tokio::time::timeout_at(until, moved).await.is_err() {
                if why == NoPlace::Full {
                    self.full(by);
                }
                return Err(why);
            }
        }
    }

    /// Tells whoever waits to look again.
    pub fn look_again(&self) {
        self.moved.notify_waiters();
    }

    /// Waits until a connection may begin, so that no more than [`STARTS`] do
    /// within [`START`].
    pub(crate) async fn start(&self) {
        // Never closed, so there is always one in the end.
        if let Ok(start) = Arc::clone(&self.starts).acquire_owned().await {
            tokio::spawn(async move {
                tokio::time::sleep(START).await;
                drop(start);
            });
        }
    }

    /// Says in the log, once in a while, that `by` found no place. It names
    /// nobody.
    fn full(&self, by: &By) {
        let share = by.share();
        let Some(said) = self.said.get(share as usize) else {
            return;
        };
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        let last = said.load(Ordering::Relaxed);
        if now - last >= SAID_AGAIN
            && said
                .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                .is_ok()
        {
            eprintln!(
                "industry-workshop: a read of a factory found no place among {} {}, {ONE} for one person",
                share.name(),
                share.most()
            );
        }
    }
}

/// One request that waits, counted among those of its caller.
struct Waits<'a> {
    places: &'a Arc<Places>,
    by: &'a By,
    /// Where it stands, once it does.
    line: Option<Line>,
}

impl Waits<'_> {
    /// Has it stand in `line`, and whether it may wait at all.
    fn stand(&mut self, line: Line) -> bool {
        if self.line.as_ref() == Some(&line) {
            return true;
        }
        let mut held = lock(&self.places.held);
        if self.line.is_none() {
            let mine = held.waiting.iter().filter(|((who, _), _)| who == self.by);
            if mine.map(|(_, n)| n).sum::<usize>() >= WAITING {
                return false;
            }
        }
        let key = (self.by.clone(), line.clone());
        *held.waiting.entry(key).or_default() += 1;
        let before = self.line.replace(line);
        self.leave(held, before);
        true
    }

    /// Takes it out of the line `before`.
    fn leave(&self, mut held: MutexGuard<'_, Held>, before: Option<Line>) {
        let Some(line) = before else {
            return;
        };
        less(&mut held.waiting, &(self.by.clone(), line));
        drop(held);
        // Others may have stood back for it.
        self.places.look_again();
    }
}

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        let before = self.line.take();
        self.leave(lock(&self.places.held), before);
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut held = lock(&self.places.held);
        less(&mut held.taken, &self.by);
        if let Some(f) = self.factory.take() {
            less(&mut held.at, &(self.by.clone(), f));
        }
        drop(held);
        self.places.look_again();
    }
}

/// One less of `key`, which goes with its last.
fn less<K: Ord>(counts: &mut BTreeMap<K, usize>, key: &K) {
    if let Some(n) = counts.get_mut(key) {
        *n = n.saturating_sub(1);
        if *n == 0 {
            counts.remove(key);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
