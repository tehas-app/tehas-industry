//! The door of the adapter listener: the places of its open connections,
//! and who gives one up when none is free.
//!
//! A connection takes a place when it is accepted and holds it until it is
//! closed, so the places count open connections, those that are served
//! among them. While its handshake lasts nobody knows whose it is, and it
//! only waits here: when the door is full, one that waits gives its place
//! to the new one ([`gives`]). Once its handshake is done it keeps its
//! place, and the rooms of the listener are what bind it.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

use super::{CONNECTIONS_PER_FACTORY_MAX, ROWS_PER_ROW_MAX};

/// How long a new connection may send nothing before it gives its place
/// ahead of the older ones that have begun. A TLS client speaks first and
/// at once; a loaded host may take a second. With a place free nothing is
/// closed for it.
const FIRST_BYTE: Duration = Duration::from_secs(2);
/// The most connections of one address, the new one among them, before it
/// gives a place ahead of the others: as many as one factory or one row has.
const ADDRESS_SHARE: usize = CONNECTIONS_PER_FACTORY_MAX;
const _: () = assert!(ADDRESS_SHARE == ROWS_PER_ROW_MAX);
/// The log says that the door was full at most once in this long.
const SAID_EVERY: Duration = Duration::from_secs(60);

/// The places of one listener.
pub(super) struct Door {
    places: Arc<Semaphore>,
    all: usize,
    first_byte: Duration,
    waiting: Mutex<Waiting>,
}

/// The connections whose handshake is not done, in the order they came.
#[derive(Default)]
struct Waiting {
    next: u64,
    line: Vec<Waiter>,
    given: Said,
    closed: Said,
}

struct Waiter {
    id: u64,
    from: IpAddr,
    since: Instant,
    began: bool,
    asked_back: Arc<Notify>,
}

/// One connection's place, given back when it is dropped. The holder closes
/// its socket first.
pub(super) struct Place {
    door: Arc<Door>,
    id: u64,
    asked_back: Arc<Notify>,
    _permit: OwnedSemaphorePermit,
}

impl Door {
    pub(super) fn new(places: usize) -> Arc<Door> {
        Door::with(places, FIRST_BYTE)
    }

    /// [`Door::new`] with a time of the caller's own for the first byte.
    pub(super) fn with(places: usize, first_byte: Duration) -> Arc<Door> {
        Arc::new(Door {
            places: Arc::new(Semaphore::new(places)),
            all: places,
            first_byte,
            waiting: Mutex::default(),
        })
    }

    /// A place for a new connection from `peer`. When none is free, one
    /// that waits is asked for its own, and this answers once a socket is
    /// closed, so there are never more open than places. None when every
    /// place is held by a connection whose handshake is done.
    pub(super) async fn enter(self: &Arc<Self>, peer: IpAddr) -> Option<Place> {
        // The one place that says who a connection counts for.
        let from = network(peer);
        let permit = match Arc::clone(&self.places).try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                if !self.ask_one_back(from) {
                    return None;
                }
                Arc::clone(&self.places).acquire_owned().await.ok()?
            }
        };
        let asked_back = Arc::new(Notify::new());
        let mut waiting = self.waiting.lock().unwrap();
        let id = waiting.next;
        waiting.next += 1;
        waiting.line.push(Waiter {
            id,
            from,
            since: Instant::now(),
            began: false,
            asked_back: Arc::clone(&asked_back),
        });
        Some(Place {
            door: Arc::clone(self),
            id,
            asked_back,
            _permit: permit,
        })
    }

    /// Ask one that waits for its place, or say that none does.
    fn ask_one_back(&self, new: IpAddr) -> bool {
        let (asked, line) = self.make_room(new);
        if let Some(line) = line {
            eprintln!("{line}");
        }
        asked
    }

    /// Whether one that waits was asked for its place, and the line for the
    /// log when it is time for one. The log is written with nothing locked.
    fn make_room(&self, new: IpAddr) -> (bool, Option<String>) {
        let (now, all) = (Instant::now(), self.all);
        let mut waiting = self.waiting.lock().unwrap();
        let Some(at) = gives(&waiting.line, new, self.first_byte, now) else {
            let n = waiting.closed.one_more(now);
            drop(waiting);
            let line = n.map(|n| {
                let new = named(new);
                format!(
                    "adapter listener: all {all} connections are in use, and a new one from {new} \
                     is closed ({n} since the last line of this)"
                )
            });
            return (false, line);
        };
        let said = waiting.given.one_more(now).map(|n| {
            let (from, most) = most_of(&waiting.line, new);
            (n, from, most, waiting.line.len())
        });
        waiting.line.remove(at).asked_back.notify_one();
        drop(waiting);
        let line = said.map(|(n, from, most, handshakes)| {
            let from = named(from);
            format!(
                "adapter listener: all {all} connections are open, {handshakes} of them in their \
                 handshake, and one of those gave its place to a new one ({n} since the last line \
                 of this); with the new one the most, {most}, are from {from}"
            )
        });
        (true, line)
    }

    /// The places taken now.
    #[cfg(test)]
    pub(super) fn open(&self) -> usize {
        self.all - self.places.available_permits()
    }

    /// The connections that wait now, and how many of them have begun.
    #[cfg(test)]
    pub(super) fn waiting(&self) -> (usize, usize) {
        let line = &self.waiting.lock().unwrap().line;
        (line.len(), line.iter().filter(|w| w.began).count())
    }
}

impl Place {
    /// What `work` gives, with the place this connection's from then on, or
    /// None when the place was asked back before: then it is another's.
    pub(super) async fn kept_after<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let done = tokio::select! {
            biased;
            () = self.asked_back() => return None,
            done = work => done,
        };
        self.keep().then_some(done)
    }

    /// Ends when the place is to be given up.
    async fn asked_back(&self) {
        self.asked_back.notified().await;
    }

    /// The client has sent its first byte.
    pub(super) fn began(&self) {
        let mut waiting = self.door.waiting.lock().unwrap();
        if let Some(own) = waiting.line.iter_mut().find(|w| w.id == self.id) {
            own.began = true;
        }
    }

    /// The handshake is done: the place is no longer to be given. False when
    /// it was asked back before.
    fn keep(&self) -> bool {
        self.leave_the_line()
    }

    fn leave_the_line(&self) -> bool {
        let mut waiting = self.door.waiting.lock().unwrap();
        let at = waiting.line.iter().position(|w| w.id == self.id);
        at.map(|at| waiting.line.remove(at)).is_some()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.leave_the_line();
    }
}

/// Which of `line`, in the order they came, gives its place to one from `new`.
/// Where one address has more than its share, it is one of that address.
/// Of those it is the oldest that has sent nothing in `first_byte`, else
/// the oldest. A younger one that has sent nothing yet is not taken ahead
/// of an older one that has: every client is silent for its first moment.
fn gives(line: &[Waiter], new: IpAddr, first_byte: Duration, now: Instant) -> Option<usize> {
    let over = over_its_share(line, new);
    let pays = |w: &Waiter| over.is_none_or(|from| w.from == from);
    line.iter()
        .position(|w| pays(w) && !w.began && now - w.since >= first_byte)
        .or_else(|| line.iter().position(pays))
}

/// The address with the most of `line` and the one from `new`, when that is
/// more than [`ADDRESS_SHARE`] or more than half of them; the served
/// connections may leave the door too few places for the first of the two.
/// The new one counts, so with two places left an address that has one of
/// them does not get the other's too.
fn over_its_share(line: &[Waiter], new: IpAddr) -> Option<IpAddr> {
    let (from, most) = most_of(line, new);
    (most > ADDRESS_SHARE.min(line.len().div_ceil(2))).then_some(from)
}

/// The address with the most of `line` and the one from `new`, the first to
/// come where two are even, and how many it has.
fn most_of(line: &[Waiter], new: IpAddr) -> (IpAddr, usize) {
    let mut of: HashMap<IpAddr, usize> = HashMap::from([(new, 1)]);
    for w in line {
        *of.entry(w.from).or_default() += 1;
    }
    let most = of.values().copied().max().unwrap_or(1);
    let first = line.iter().map(|w| w.from).find(|from| of[from] == most);
    (first.unwrap_or(new), most)
}

/// The address a connection counts for: its own, or for IPv6 its network of
/// 64 bits, since one host has all of those.
fn network(from: IpAddr) -> IpAddr {
    match from.to_canonical() {
        IpAddr::V6(v6) => {
            let [a, b, c, d, ..] = v6.segments();
            Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0).into()
        }
        v4 => v4,
    }
}

/// What [`network`] gave, as the log says it.
fn named(from: IpAddr) -> String {
    match from {
        IpAddr::V4(v4) => format!("address {v4}"),
        IpAddr::V6(v6) => format!("network {v6}/64"),
    }
}

/// How often one thing happened since the log last said it.
#[derive(Default)]
struct Said {
    at: Option<Instant>,
    since: usize,
}

impl Said {
    /// Count one more, and give the count when it is time to say it.
    fn one_more(&mut self, now: Instant) -> Option<usize> {
        self.since += 1;
        if self.at.is_some_and(|at| now - at < SAID_EVERY) {
            return None;
        }
        self.at = Some(now);
        Some(std::mem::take(&mut self.since))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "192.0.2.1";
    const B: &str = "192.0.2.2";

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    /// Holds a place as a connection in its handshake does, and gives it up
    /// when it is asked to.
    fn hold(place: Place) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move { place.asked_back().await })
    }

    /// A place at `door`. One that is asked back and never given would have
    /// this wait without end.
    async fn enter(door: &Arc<Door>, from: &str) -> Option<Place> {
        let place = tokio::time::timeout(FIRST_BYTE / 2, door.enter(ip(from))).await;
        place.expect("the place asked back is never given")
    }

    /// The one of `line` that gives its place: each is its address, its age
    /// in milliseconds and whether it has begun, the oldest first. The new
    /// one is from `new`.
    fn chosen(line: &[(&str, u64, bool)], new: &str) -> Option<usize> {
        let start = Instant::now();
        let now = start + Duration::from_secs(60);
        let line: Vec<Waiter> = line
            .iter()
            .enumerate()
            .map(|(id, (from, age, began))| Waiter {
                id: id as u64,
                from: ip(from),
                since: now - Duration::from_millis(*age),
                began: *began,
                asked_back: Arc::default(),
            })
            .collect();
        gives(&line, ip(new), FIRST_BYTE, now)
    }

    #[test]
    fn one_that_never_began_goes_first_then_the_oldest() {
        let c = "192.0.2.3";
        assert_eq!(chosen(&[], A), None);
        assert_eq!(chosen(&[(A, 900, false), (B, 800, false)], c), Some(0));
        // Past its time for a first byte it goes before an older one that
        // is half way through, and within that time it does not.
        let half_way = |age| [(A, 5000, true), (B, 4000, true), (c, age, false)];
        assert_eq!(chosen(&half_way(2000), "192.0.2.4"), Some(2));
        assert_eq!(chosen(&half_way(1999), "192.0.2.4"), Some(0));
    }

    #[test]
    fn an_address_past_its_share_gives_its_own_places() {
        // One from A, older than every other, and `n` from B.
        let one_and = |n: usize| {
            let mut line = vec![(A, 1900, true)];
            line.extend(std::iter::repeat_n((B, 100, true), n));
            line
        };
        let c = "192.0.2.3";
        assert_eq!(chosen(&one_and(0), B), Some(0), "the one there is");
        assert_eq!(chosen(&one_and(1), c), Some(0), "one each: the oldest");
        assert_eq!(
            chosen(&one_and(1), B),
            Some(1),
            "two of three, with the new"
        );
        assert_eq!(chosen(&one_and(2), c), Some(0), "two of four");
        assert_eq!(chosen(&one_and(3), c), Some(1), "three of five");
        assert_eq!(chosen(&one_and(111), c), Some(1));
        // Sixteen of B among many addresses are its share, the new one among
        // them; one more is not.
        let crowd: Vec<String> = (10..60).map(|n| format!("192.0.2.{n}")).collect();
        let among = |n: usize| {
            let mut line: Vec<_> = crowd.iter().map(|a| (a.as_str(), 1900, true)).collect();
            line.extend(std::iter::repeat_n((B, 100, true), n));
            line
        };
        assert_eq!(chosen(&among(15), B), Some(0));
        assert_eq!(chosen(&among(16), c), Some(0));
        assert_eq!(chosen(&among(16), B), Some(crowd.len()));
        assert_eq!(chosen(&among(17), c), Some(crowd.len()));
    }

    #[test]
    fn an_address_is_counted_by_its_host() {
        assert_eq!(network(ip("::ffff:192.0.2.1")), ip(A));
        assert_eq!(network(ip("2001:db8::1")), network(ip("2001:db8::2:1")));
        assert_ne!(network(ip("2001:db8::1")), network(ip("2001:db8:0:1::1")));
    }

    #[tokio::test(start_paused = true)]
    async fn one_address_takes_no_place_from_another() {
        for places in [2, 4] {
            let door = Door::new(places);
            let own = enter(&door, A).await.unwrap();
            for n in 0..1000 {
                hold(enter(&door, B).await.unwrap_or_else(|| panic!("{n}")));
                assert!(door.open() <= places);
            }
            assert!(own.keep(), "its place was given away");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn one_ipv6_network_is_one_address_at_the_door() {
        let door = Door::new(4);
        let own = enter(&door, A).await.unwrap();
        for n in 0..12 {
            hold(enter(&door, &format!("2001:db8::{n:x}")).await.unwrap());
        }
        assert!(own.keep(), "its place was given away");
    }

    #[tokio::test(start_paused = true)]
    async fn a_place_asked_back_as_the_work_ends_is_not_kept() {
        let door = Door::new(1);
        let first = enter(&door, A).await.unwrap();
        let mut next = std::pin::pin!(door.enter(ip(B)));
        let done = first.kept_after(std::future::poll_fn(|cx| {
            assert!(next.as_mut().poll(cx).is_pending());
            std::task::Poll::Ready(())
        }));
        assert!(done.await.is_none(), "both have the one place");
        drop(first);
        assert!(next.await.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn a_place_given_away_is_not_kept_and_a_kept_one_is_not_given() {
        let door = Door::new(1);
        let first = enter(&door, A).await.unwrap();
        let (second, ()) = tokio::join!(enter(&door, B), async {
            first.asked_back().await;
            assert!(!first.keep(), "both have the one place");
            drop(first);
        });
        let second = second.unwrap();
        assert!(second.keep());
        assert!(enter(&door, A).await.is_none(), "a kept place was given");
        drop(second);
        assert!(enter(&door, A).await.is_some());
        assert_eq!((door.open(), door.waiting()), (0, (0, 0)));
    }

    #[tokio::test(start_paused = true)]
    async fn the_log_says_it_once_a_minute_with_the_count() {
        let mut said = Said::default();
        assert_eq!(said.one_more(Instant::now()), Some(1));
        for _ in 0..500 {
            assert_eq!(said.one_more(Instant::now()), None);
        }
        tokio::time::advance(SAID_EVERY).await;
        assert_eq!(said.one_more(Instant::now()), Some(501));
    }

    /// Each of the two things has its own line and its own count, and the
    /// line of a place that was given names who has the most, not who came.
    #[tokio::test(start_paused = true)]
    async fn the_log_tells_a_place_given_from_a_connection_closed() {
        let door = Door::new(3);
        let mut held = Vec::new();
        for from in ["2001:db8::1", "2001:db8::2", A] {
            held.push(enter(&door, from).await.unwrap());
        }
        let (asked, line) = door.make_room(ip(B));
        let line = line.unwrap();
        assert!(asked && line.contains("gave its place"), "{line}");
        assert!(line.contains("all 3 "), "{line}");
        assert!(line.contains("3 of them in their handshake"), "{line}");
        assert!(line.contains("(1 since"), "{line}");
        assert!(
            line.ends_with("2, are from network 2001:db8::/64"),
            "{line}"
        );
        assert_eq!(door.make_room(ip(B)), (true, None));
        assert_eq!(door.make_room(ip(B)), (true, None));
        // None waits now, and the other line has not been said yet.
        let (asked, line) = door.make_room(ip(B));
        let line = line.unwrap();
        assert!(
            !asked && line.contains("from address 192.0.2.2 is closed (1 since"),
            "{line}"
        );
        assert_eq!(door.make_room(ip(B)), (false, None));
        tokio::time::advance(SAID_EVERY).await;
        let (_, line) = door.make_room(ip(A));
        assert!(
            line.unwrap()
                .contains("from address 192.0.2.1 is closed (2 since")
        );
    }
}
