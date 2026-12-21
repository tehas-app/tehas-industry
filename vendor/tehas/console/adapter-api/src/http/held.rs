//! The stamps the gate formed (spec 5.4, 10.4): the request id of every
//! upstream-path call the gate began, held to the instance that formed
//! it. A stamp answers that instance alone: a call whose stamp carries
//! an id the gate never formed, formed for another instance, formed past
//! its lifetime or past the bound is refused as unformed before the wire
//! (the gate's own words, [`crate::http`]'s upstream checks). The id of a
//! stamp is held for the life of the call that first carried it, its
//! deadline, and the set holds at most [`Held::BOUND`] ids: past the bound
//! the oldest leaves, is remembered as let go, and answers nothing more.
//! One host keeps one set, shared by its gates; a law keeps its own.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A formed id: the instance that formed it, and until when it answers.
struct Entry {
    instance: String,
    until: Instant,
}

/// The ids one host formed: those it holds, the order they were formed
/// in, and those it let go. A let-go id answers nothing, whatever
/// instance brings it, until the bound takes that memory too.
struct Table {
    held: HashMap<[u8; 16], Entry>,
    /// The held ids in the order they were formed: the oldest leaves
    /// first.
    order: VecDeque<[u8; 16]>,
    gone: std::collections::HashSet<[u8; 16]>,
    /// The let-go ids in the order they left: past the bound the oldest
    /// of these is forgotten first.
    gone_order: VecDeque<[u8; 16]>,
}

/// The request ids one host has formed, shared by the gates of its
/// instance.
pub struct Held {
    bound: usize,
    table: Mutex<Table>,
}

impl Held {
    /// The most ids the set holds at once: well past the port calls one
    /// host can have in flight, so an id of a genuine call leaves the set
    /// when its own lifetime ends and not before.
    pub const BOUND: usize = 4096;

    /// The set of a host, at [`Held::BOUND`].
    pub fn new() -> Held {
        Held::bound(Self::BOUND)
    }

    /// A set whose bound is `bound`: for a law that runs the bound out.
    pub fn bound(bound: usize) -> Held {
        Held {
            bound,
            table: Mutex::new(Table {
                held: HashMap::new(),
                order: VecDeque::new(),
                gone: std::collections::HashSet::new(),
                gone_order: VecDeque::new(),
            }),
        }
    }

    /// The one set the gates of this process share.
    pub fn shared() -> Arc<Held> {
        static SHARED: OnceLock<Arc<Held>> = OnceLock::new();
        SHARED.get_or_init(|| Arc::new(Held::new())).clone()
    }

    /// The stamp of a call that begins is formed here: the id is held to
    /// `instance` until `until`, the call's deadline. An id already
    /// formed answers the instance that formed it alone: no other
    /// instance takes it, one past its lifetime is not taken up again,
    /// and one the set let go stays let go. The first instance to bring
    /// an id is the instance that formed it.
    pub fn form(&self, instance: &str, id: [u8; 16], until: Instant) {
        let now = Instant::now();
        let mut table = lock(&self.table);
        if table.gone.contains(&id) {
            return;
        }
        if let Some(entry) = table.held.get_mut(&id) {
            if entry.instance == instance && entry.until > now && until > entry.until {
                entry.until = until;
            }
            return;
        }
        while table.held.len() >= self.bound {
            let Some(oldest) = table.order.pop_front() else {
                break;
            };
            if table.held.remove(&oldest).is_some() {
                while table.gone.len() >= self.bound {
                    match table.gone_order.pop_front() {
                        Some(forgotten) => {
                            table.gone.remove(&forgotten);
                        }
                        None => break,
                    }
                }
                table.gone.insert(oldest);
                table.gone_order.push_back(oldest);
            }
        }
        table.held.insert(
            id,
            Entry {
                instance: instance.to_string(),
                until,
            },
        );
        table.order.push_back(id);
    }

    /// Whether `instance` holds `id`: this instance formed it, its
    /// lifetime has not passed, and the set has not let it go.
    pub fn holds(&self, instance: &str, id: [u8; 16]) -> bool {
        let now = Instant::now();
        let table = lock(&self.table);
        table
            .held
            .get(&id)
            .is_some_and(|entry| entry.instance == instance && entry.until > now)
    }
}

impl Default for Held {
    fn default() -> Held {
        Held::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// An id of `n`: the number in its first two bytes, zero beyond.
    fn id(n: usize) -> [u8; 16] {
        let mut id = [0u8; 16];
        id[0] = (n & 0xff) as u8;
        id[1] = ((n >> 8) & 0xff) as u8;
        id
    }

    /// An id answers the instance that formed it alone: another instance
    /// holds nothing under it and cannot form one there, and a further
    /// call of the forming instance lengthens the hold.
    #[test]
    fn a_formed_id_answers_its_instance_alone() {
        let held = Held::new();
        let now = Instant::now();
        assert!(!held.holds("a", id(1)), "never formed is held by none");
        held.form("a", id(1), now + Duration::from_secs(60));
        assert!(held.holds("a", id(1)));
        assert!(!held.holds("b", id(1)), "the other instance holds nothing");
        held.form("b", id(1), now + Duration::from_secs(600));
        assert!(
            !held.holds("b", id(1)),
            "the other instance forms nothing under it"
        );
        assert!(held.holds("a", id(1)), "the first instance still holds it");
        held.form("a", id(1), now + Duration::from_secs(120));
        assert!(
            held.holds("a", id(1)),
            "and a further call lengthens the hold"
        );
    }

    /// An id is held for the lifetime it was given and no longer: past
    /// it the set holds nothing, and a later claim does not take it up.
    #[test]
    fn an_id_past_its_lifetime_answers_nothing() {
        let held = Held::new();
        let now = Instant::now();
        held.form("a", id(2), now + Duration::from_millis(20));
        std::thread::sleep(Duration::from_millis(40));
        assert!(
            !held.holds("a", id(2)),
            "past its lifetime the set holds nothing"
        );
        held.form("a", id(2), now + Duration::from_secs(60));
        assert!(
            !held.holds("a", id(2)),
            "a later claim does not take the id up again"
        );
    }

    /// The set is bounded at [`Held::BOUND`]: past it the oldest id
    /// leaves and answers nothing more, even to the instance that formed
    /// it, and the rest of the bound stays held.
    #[test]
    fn the_bound_lets_the_oldest_id_go_and_keeps_the_rest() {
        let held = Held::new();
        let until = Instant::now() + Duration::from_secs(600);
        for n in 0..Held::BOUND {
            held.form("a", id(n), until);
            assert!(held.holds("a", id(n)));
        }
        held.form("a", id(Held::BOUND), until);
        assert!(
            !held.holds("a", id(0)),
            "the oldest of the bound left the set"
        );
        held.form("a", id(0), until);
        assert!(
            !held.holds("a", id(0)),
            "an id the set let go answers nothing, even to the instance that formed it"
        );
        assert!(held.holds("a", id(1)), "the rest of the bound stands");
        assert!(held.holds("a", id(Held::BOUND)), "the newest is held");
    }
}
