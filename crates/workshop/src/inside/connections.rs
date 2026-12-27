//! The connections open on the port for the annexes and the senders
//! ([`super::door`]).
//!
//! One on which no call with a good key has come is a new one. There are few
//! places for those, and when all are taken the oldest is closed to let the
//! next in. With its first good key a connection becomes that annex's or that
//! sender's and counts in its share. It carries one call at a time. A call with
//! another's good key makes it theirs.
//!
//! It has its place until it ends: while a body or an answer goes on, and while
//! it rests. The port closes a sender's after its answer ([`super::door`]), so
//! a sender's places are its open calls: it has few, and none may go to
//! connections that rest.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::Notify;

use crate::web::{Asks, lock};

/// How long a connection that is to close has left, so that a call that came
/// on it already is still read.
const LAST_LOOK: Duration = Duration::from_millis(2);

/// How many connections are open at the most.
#[derive(Clone, Copy)]
pub(super) struct Most {
    /// With no good key yet.
    pub(super) new: usize,
    /// Of one annex.
    pub(super) one_annex: usize,
    /// Of one annex, those of its share that carry an event stream.
    pub(super) streams: usize,
    /// Of all the annexes together.
    pub(super) annexes: usize,
    /// Of one sender.
    pub(super) one_sender: usize,
    /// Of all the senders together.
    pub(super) senders: usize,
}

impl Most {
    /// Of all of them.
    pub(super) const fn all(&self) -> usize {
        self.new + self.annexes + self.senders
    }
}

/// All of them, by age.
pub(super) struct Connections {
    most: Most,
    open: Mutex<Open>,
    /// Told when a new one ends or has its first good key.
    left: Notify,
}

#[derive(Default)]
struct Open {
    next: u64,
    /// The new ones, each with what tells it to close.
    new: BTreeMap<u64, Arc<Notify>>,
    /// The others, each with whose it is.
    known: BTreeMap<u64, Of>,
}

/// Whose a connection is, by its last call with a good key.
enum Of {
    Annex { name: String, stream: bool },
    Sender { name: String },
}

/// Why a call has no place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Full {
    /// All that are its own, all annexes' or all senders' are taken.
    Share,
    /// All that the annex's event streams may take are taken.
    Streams,
}

/// One connection. Its place is free when this is dropped.
pub(super) struct Connection {
    all: Arc<Connections>,
    age: u64,
    close: Arc<Notify>,
}

impl Connections {
    pub(super) fn new(most: Most) -> Arc<Connections> {
        Arc::new(Connections {
            most,
            open: Mutex::default(),
            left: Notify::new(),
        })
    }

    /// A new connection. Where there are too many, the oldest is told to close
    /// and this waits until one of them has left. One at a time waits here.
    pub(super) async fn enter(self: &Arc<Self>) -> Connection {
        loop {
            {
                let mut open = lock(&self.open);
                if open.new.len() < self.most.new {
                    let (age, close) = (open.next, Arc::new(Notify::new()));
                    open.next += 1;
                    open.new.insert(age, Arc::clone(&close));
                    let all = Arc::clone(self);
                    return Connection { all, age, close };
                }
                if let Some((_, oldest)) = open.new.first_key_value() {
                    oldest.notify_one();
                }
            }
            self.left.notified().await;
        }
    }
}

impl Connection {
    /// A call with the good key of `who` came: the connection is theirs. An
    /// error when their share is taken by others; then it stays what it was,
    /// and in the count.
    pub(super) fn is_of(&self, who: Asks<'_>) -> Result<(), Full> {
        let most = &self.all.most;
        let mut open = lock(&self.all.open);
        let (mut annexes, mut own, mut streams, mut senders) = (0, 0, 0, 0);
        for of in open.known.iter().filter(|(age, _)| **age != self.age) {
            match (of.1, who) {
                (Of::Sender { name }, Asks::Sender { name: asks }) if name == asks => {
                    senders += 1;
                    own += 1;
                }
                (Of::Sender { .. }, _) => senders += 1,
                (Of::Annex { name, stream }, Asks::Annex { name: asks, .. }) if name == asks => {
                    annexes += 1;
                    own += 1;
                    streams += usize::from(*stream);
                }
                (Of::Annex { .. }, _) => annexes += 1,
            }
        }
        let of = match who {
            Asks::Annex { .. } if annexes >= most.annexes || own >= most.one_annex => {
                return Err(Full::Share);
            }
            Asks::Annex { stream: true, .. } if streams >= most.streams => {
                return Err(Full::Streams);
            }
            Asks::Sender { .. } if senders >= most.senders || own >= most.one_sender => {
                return Err(Full::Share);
            }
            Asks::Annex { name, stream } => Of::Annex {
                name: name.to_owned(),
                stream,
            },
            Asks::Sender { name } => Of::Sender {
                name: name.to_owned(),
            },
        };
        open.known.insert(self.age, of);
        if open.new.remove(&self.age).is_some() {
            self.all.left.notify_one();
        }
        Ok(())
    }

    /// Whether no call with a good key came on it.
    fn is_new(&self) -> bool {
        lock(&self.all.open).new.contains_key(&self.age)
    }

    /// Ready once it has to make room for a newer one. Never for one that has
    /// its first good key by then.
    pub(super) async fn is_to_close(&self) {
        self.close.notified().await;
        tokio::time::sleep(LAST_LOOK).await;
        if !self.is_new() {
            std::future::pending::<()>().await;
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let mut open = lock(&self.all.open);
        open.known.remove(&self.age);
        if open.new.remove(&self.age).is_some() {
            self.all.left.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOST: Most = Most {
        new: 2,
        one_annex: 2,
        streams: 1,
        annexes: 3,
        one_sender: 1,
        senders: 2,
    };

    /// One that comes in, and is not waited for for ever.
    async fn enter(all: &Arc<Connections>) -> Connection {
        let entered = tokio::time::timeout(Duration::from_secs(99), all.enter()).await;
        entered.expect("no place came free")
    }

    fn annex(name: &str) -> Asks<'_> {
        let stream = false;
        Asks::Annex { name, stream }
    }

    fn from_sender(name: &str) -> Asks<'_> {
        Asks::Sender { name }
    }

    fn events(name: &str) -> Asks<'_> {
        let stream = true;
        Asks::Annex { name, stream }
    }

    async fn is_told(one: &Connection) -> bool {
        let told = tokio::time::timeout(Duration::from_millis(1), one.close.notified());
        told.await.is_ok()
    }

    /// The oldest new one goes, never one that had a good key, and the next
    /// waits until its place is free.
    #[tokio::test(start_paused = true)]
    async fn the_oldest_new_one_makes_room() {
        let all = Connections::new(MOST);
        let known = enter(&all).await;
        assert!(known.is_new());
        assert!(known.is_of(annex("one")).is_ok() && !known.is_new());
        let (first, second) = (enter(&all).await, enter(&all).await);

        let mut third = Box::pin(enter(&all));
        let waits = tokio::time::timeout(Duration::from_secs(1), &mut third).await;
        assert!(waits.is_err(), "there are three new ones");
        assert!(is_told(&first).await);
        assert!(!is_told(&second).await && !is_told(&known).await);
        drop(first);
        let third = third.await;

        // One told to close that has its first good key just then stays, and
        // its place is free as well.
        let (fourth, ()) = tokio::join!(enter(&all), async {
            assert!(is_told(&second).await, "the oldest now");
            assert!(second.is_of(from_sender("one")).is_ok());
        });
        assert!(!second.is_new());
        assert!(!is_told(&third).await && !is_told(&fourth).await);
    }

    /// One that is to close is still heard for a moment. With a good key in
    /// that time it stays, also when it is told twice.
    #[tokio::test(start_paused = true)]
    async fn one_with_its_first_good_key_just_then_stays() {
        let all = Connections::new(MOST);
        let one = enter(&all).await;
        one.close.notify_one();
        let from = tokio::time::Instant::now();
        let closes = tokio::time::timeout(Duration::from_secs(99), one.is_to_close());
        closes.await.expect("it stays");
        assert!(from.elapsed() >= LAST_LOOK);

        one.close.notify_one();
        let key = async {
            tokio::time::sleep(LAST_LOOK / 2).await;
            assert!(one.is_of(from_sender("one")).is_ok());
            one.close.notify_one();
        };
        let closes = tokio::time::timeout(Duration::from_secs(99), one.is_to_close());
        let (closes, ()) = tokio::join!(closes, key);
        assert!(closes.is_err(), "it is closed");
    }

    /// One that ended leaves nothing.
    #[tokio::test(start_paused = true)]
    async fn one_that_ended_leaves_its_place() {
        let all = Connections::new(MOST);
        for _ in 0..9 {
            drop(enter(&all).await);
            let one = enter(&all).await;
            assert!(one.is_of(from_sender("one")).is_ok());
        }
        let open = lock(&all.open);
        assert!(open.new.is_empty() && open.known.is_empty());
    }

    /// An annex has its own number, all annexes theirs, the senders theirs.
    #[tokio::test(start_paused = true)]
    async fn each_has_its_share_and_gives_it_back() {
        let all = Connections::new(MOST);
        let of = async |who| {
            let one = enter(&all).await;
            one.is_of(who).is_ok().then_some(one)
        };
        let one = of(annex("one")).await.expect("its first");
        let two = of(annex("one")).await.expect("its second");
        assert!(of(annex("one")).await.is_none(), "a third");
        assert!(
            one.is_of(annex("one")).is_ok(),
            "the next call on the first"
        );
        let other = of(annex("two")).await.expect("another annex");
        assert!(of(annex("two")).await.is_none(), "a fourth annex's");
        let sender = of(from_sender("one")).await.expect("no annex has taken it");
        assert!(of(from_sender("one")).await.is_none(), "a second sender's");
        assert!(sender.is_of(from_sender("one")).is_ok());

        let second = of(from_sender("two")).await.expect("another sender");
        assert!(of(from_sender("three")).await.is_none(), "all senders'");
        drop(second);

        // One whose call is refused stays whose it was.
        assert!(!sender.is_of(annex("two")).is_ok());
        assert!(
            of(from_sender("one")).await.is_none(),
            "it is the sender's still"
        );

        // A call of another makes it theirs, and frees the place it had.
        assert!(two.is_of(annex("two")).is_ok());
        assert!(of(annex("one")).await.is_none(), "three annexes'");
        drop(other);
        assert!(of(annex("one")).await.is_some());
        drop(sender);
        assert!(of(from_sender("one")).await.is_some());
    }

    /// An annex's streams take no more than their part of its share, and its
    /// other calls find the rest. What a connection carries now counts.
    #[tokio::test(start_paused = true)]
    async fn streams_leave_places_for_calls() {
        let all = Connections::new(MOST);
        let (one, two) = (enter(&all).await, enter(&all).await);
        assert_eq!(one.is_of(events("one")), Ok(()));
        assert_eq!(two.is_of(events("one")), Err(Full::Streams));
        assert_eq!(two.is_of(annex("one")), Ok(()), "a call has its place");
        assert_eq!(two.is_of(events("one")), Err(Full::Streams));
        assert_eq!(one.is_of(events("one")), Ok(()), "its next stream");
        let other = enter(&all).await;
        assert_eq!(other.is_of(events("one")), Err(Full::Share));
        assert_eq!(other.is_of(events("two")), Ok(()), "another annex's");

        assert_eq!(one.is_of(annex("one")), Ok(()), "its stream is over");
        assert_eq!(two.is_of(events("one")), Ok(()));
    }

    /// One whose call finds no place is counted as before: among the new ones,
    /// where it is closed in its turn.
    #[tokio::test(start_paused = true)]
    async fn one_that_is_refused_stays_in_the_count() {
        let all = Connections::new(MOST);
        let sender = enter(&all).await;
        assert_eq!(sender.is_of(from_sender("one")), Ok(()));
        let (first, second) = (enter(&all).await, enter(&all).await);
        for one in [&first, &second] {
            assert_eq!(one.is_of(from_sender("one")), Err(Full::Share));
            assert!(one.is_new());
        }
        let third = tokio::time::timeout(Duration::from_secs(1), all.enter()).await;
        assert!(third.is_err(), "there are three new ones");
        assert!(is_told(&first).await && !is_told(&second).await);
    }
}
