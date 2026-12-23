//! What an answer of the host may take: the longest `end` of the call in
//! flight, and how many long answers the host builds at once. The host
//! serves its connections side by side under one memory bound, and a typed
//! answer becomes an item before it becomes a frame, so it is held more than
//! once for a moment. Its texts are counted before any of that: an answer
//! that cannot fit is cut there, and one longer than [`MAX_FRAME`] waits for
//! its place, no longer than [`WAIT`] and never past the time its call has,
//! and is cut where it stays taken. There are two: the dispatcher's, so that no other
//! caller keeps a poll from its queue, and one that all others share. A place
//! is free again once the frame's bytes stand, so a caller that is slow to
//! read them holds no other back.
//!
//! One thread serves one connection and one call at a time, so what is known
//! of the call in flight is the thread's.

use std::cell::{Cell, RefCell};
use std::io;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::caller::SERVED_CALL_CAP;
use crate::frame::MAX_FRAME;
use crate::sockets::{Serve, Socket};

/// The longest an answer waits for its place.
const WAIT: Duration = Duration::from_secs(5);

/// The one place of some callers' long answers.
struct Place {
    taken: Mutex<bool>,
    freed: Condvar,
}

/// The dispatcher's place, and the one of every other caller.
static POLL: Place = Place::new();
static OTHERS: Place = Place::new();

impl Place {
    const fn new() -> Place {
        Place {
            taken: Mutex::new(false),
            freed: Condvar::new(),
        }
    }

    /// The place, waited for until `by`; none where it is still taken then.
    fn take(&'static self, by: Instant) -> Option<Held> {
        let taken = self.taken.lock().unwrap_or_else(PoisonError::into_inner);
        let left = by.saturating_duration_since(Instant::now());
        let (mut taken, _) = self
            .freed
            .wait_timeout_while(taken, left, |taken| *taken)
            .unwrap_or_else(PoisonError::into_inner);
        if std::mem::replace(&mut *taken, true) {
            return None;
        }
        Some(Held(self))
    }
}

/// A place that is taken; free again when this drops.
struct Held(&'static Place);

impl Drop for Held {
    fn drop(&mut self) {
        *self.0.taken.lock().unwrap_or_else(PoisonError::into_inner) = false;
        self.0.freed.notify_one();
    }
}

/// The call in flight on this thread.
struct Room {
    most: usize,
    /// The end of the call's time. A call that names none has the most the
    /// host works on one, so its caller still waits for the answer.
    by: Option<Instant>,
    /// The bytes of the answer that was longer than `most`.
    over: Option<usize>,
    place: &'static Place,
    held: Option<Held>,
}

impl Room {
    const fn new() -> Room {
        Room {
            most: MAX_FRAME,
            by: None,
            over: None,
            place: &OTHERS,
            held: None,
        }
    }
}

thread_local! {
    static ROOM: RefCell<Room> = const { RefCell::new(Room::new()) };
}

/// The room of one call, from its frame to its `end`: what the call before
/// it named is forgotten as it opens and as it ends.
pub(crate) struct Open(());

impl Open {
    /// The room of a call on `socket`.
    pub(crate) fn on(socket: Serve) -> Open {
        Open::since(socket, Instant::now())
    }

    /// [`Open::on`] of a call that came at `came`.
    fn since(socket: Serve, came: Instant) -> Open {
        let mut room = Room::new();
        room.by = came.checked_add(SERVED_CALL_CAP);
        if socket == Serve::Caller(Socket::Dispatch) {
            room.place = &POLL;
        }
        ROOM.set(room);
        Open(())
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        ROOM.set(Room::new());
    }
}

/// The call's `end` may be `most` bytes long.
pub(crate) fn set_most(most: usize) {
    ROOM.with_borrow_mut(|room| room.most = most);
}

/// The call names an end of its own, `left` from now: its time is no longer
/// than that.
pub(crate) fn set_left(left: Duration) {
    ROOM.with_borrow_mut(|room| {
        let end = Instant::now().checked_add(left);
        room.by = [room.by, end].into_iter().flatten().min();
    });
}

/// Whether the `end` of the call may be `bytes` long.
pub(crate) fn fits(bytes: usize) -> bool {
    ROOM.with_borrow_mut(|room| {
        let fits = bytes <= room.most;
        room.over = (!fits).then_some(bytes);
        fits
    })
}

/// The bytes of the answer that did not fit, at the least; none where the
/// call was cut for anything else.
pub(crate) fn over() -> Option<usize> {
    ROOM.with_borrow(|room| room.over)
}

/// Whether the host may build this answer: its texts fit the call's `end`,
/// and a long one has its place.
pub(crate) fn admits<T: Serialize>(answer: &T) -> bool {
    let long = at_least(answer);
    if !fits(long) {
        return false;
    }
    ROOM.with_borrow_mut(|room| {
        if long > MAX_FRAME && room.held.is_none() {
            let by = Instant::now() + WAIT;
            room.held = room.place.take(room.by.map_or(by, |end| end.min(by)));
            if room.held.is_none() {
                eprintln!("adapter: an answer of {long} bytes is cut: another long one is built");
                return false;
            }
        }
        true
    })
}

/// The frame's bytes stand: the next long answer may be built.
pub(crate) fn built() {
    ROOM.with_borrow_mut(|room| room.held = None);
}

/// The bytes of every text of `value`, its fields' names among them: never
/// more than its frame has, and near it.
/// Nothing is held to count them. A value the profile cannot carry counts
/// what came before that; its own encoding says so after.
fn at_least<T: Serialize>(value: &T) -> usize {
    let count = Cell::new(0);
    let mut json = serde_json::Serializer::with_formatter(io::sink(), Texts(&count));
    let _ = value.serialize(&mut json);
    count.get()
}

/// Counts the texts a value writes, each escape as the one byte it stands
/// for.
struct Texts<'a>(&'a Cell<usize>);

impl serde_json::ser::Formatter for Texts<'_> {
    fn write_string_fragment<W: ?Sized + io::Write>(
        &mut self,
        _: &mut W,
        fragment: &str,
    ) -> io::Result<()> {
        self.0.set(self.0.get() + fragment.len());
        Ok(())
    }

    fn write_char_escape<W: ?Sized + io::Write>(
        &mut self,
        _: &mut W,
        _: serde_json::ser::CharEscape,
    ) -> io::Result<()> {
        self.0.set(self.0.get() + 1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Body;
    use crate::typed::encode;

    fn long() -> String {
        "x".repeat(MAX_FRAME + 1)
    }

    #[test]
    fn the_texts_are_counted_as_their_frame_carries_them() {
        for text in ["", "plain", "a \"quote\"\n\t\u{1}\\", "\u{1f980}é", &long()] {
            let value = vec![(text, 7), ("name", -1)];
            let frame = Body::item(encode(&value).unwrap()).encoded().len();
            let counted = at_least(&value);
            assert_eq!(counted, text.len() + 4);
            assert!(counted <= frame && frame <= counted + 16, "{text:.20}");
        }
    }

    #[test]
    fn a_long_answer_waits_for_its_place_and_has_none_where_it_stays_taken() {
        static OWN: Place = Place::new();
        let now = Instant::now;
        let held = OWN.take(now()).expect("a free place");
        assert!(OWN.take(now()).is_none(), "it is taken");
        let short = now() + Duration::from_millis(50);
        assert!(OWN.take(short).is_none());
        assert!(now() >= short, "it waited to its end");
        let waits = std::thread::spawn(|| OWN.take(Instant::now() + Duration::from_secs(60)));
        drop(held);
        assert!(waits.join().unwrap().is_some(), "the freed place is taken");
        assert!(OWN.take(now()).is_some(), "and is free again");
    }

    /// The laws that take the host's own places run one after the other.
    static HOST: Mutex<()> = Mutex::new(());

    /// Over the socket: the time a call names ends the wait for its place,
    /// so its caller reads what the host says and not its own time's end.
    #[test]
    fn a_call_on_the_socket_waits_no_longer_than_the_time_it_names() {
        use tehas_ports::fake::{FakeSite, World};
        use tehas_ports::{Actor, At, Outcome, Scope, Site, Unread, ALL_MAX};
        let _one = HOST.lock().unwrap_or_else(PoisonError::into_inner);
        let w = World::same_item().ticket(7, |t| t.title("seven"));
        let note = w.add_comment(7, "alice", "first").unwrap();
        for _ in 0..7 {
            w.edit_comment_elsewhere(&note, &"x".repeat(200_000), "alice");
        }
        let served = crate::serve::Served::temp(std::sync::Arc::new(FakeSite::new(&w))).unwrap();
        let _taken = OTHERS.take(Instant::now()).expect("a free place");
        let site = served.site(Socket::Console);
        // The call names whole seconds, so a busy machine can use up a try.
        let cut = (0..5).any(|_| {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap();
            let site = site.until(At::new(i64::try_from(now.as_secs()).unwrap() + 2));
            let by = Actor::Ours(Scope::Full);
            let tickets = site.tickets(&by, tehas_ports::Caller::new("test.room"));
            let got = tickets.and_then(|mut h| h.note_edits(&note, ALL_MAX));
            got == Err(Outcome::Unread(Unread::Cut))
        });
        assert!(cut, "its caller never read what the host says");
    }

    #[test]
    fn a_call_is_held_to_its_own_room_alone() {
        let _one = HOST.lock().unwrap_or_else(PoisonError::into_inner);
        let answer = long();
        let held = || ROOM.with_borrow(|room| room.held.is_some());
        for socket in [Socket::Dispatch, Socket::Cycle, Socket::Console] {
            let call = Open::on(Serve::Caller(socket));
            assert!(!admits(&answer), "a call that names nothing has one frame");
            set_most(2 * MAX_FRAME);
            assert!(admits(&answer));
            assert!(held(), "a long answer holds its place");
            let free = |place: &'static Place| place.take(Instant::now()).is_some();
            let poll = socket == Socket::Dispatch;
            assert_eq!((free(&POLL), free(&OTHERS)), (!poll, poll), "{socket:?}");
            built();
            assert!(!held(), "and gives it back");
            assert!(admits(&answer));
            drop(call);
            assert!(!held(), "a call that ends gives it back too");
            assert!(!fits(MAX_FRAME + 1), "the next call names its own");
            assert_eq!(over(), Some(MAX_FRAME + 1));
            assert!(admits(&"short"));
            assert!(!held(), "a short answer needs none");
        }
    }

    /// Whether a long answer of a call that came `ago` waited for its taken
    /// place: with the time the call names, or none.
    fn waited(own: &'static Place, ago: Duration, left: Option<Duration>) -> bool {
        let _taken = own.take(Instant::now()).expect("a free place");
        let from = Instant::now();
        let came = from.checked_sub(ago).expect("a clock that ran so long");
        let _call = Open::since(Serve::Agent, came);
        ROOM.with_borrow_mut(|room| room.place = own);
        set_most(2 * MAX_FRAME);
        if let Some(left) = left {
            set_left(left);
        }
        assert!(!admits(&long()), "the place stays taken");
        assert_eq!(over(), None, "it was not its length");
        from.elapsed() >= Duration::from_secs(1)
    }

    #[test]
    fn an_answer_never_waits_past_the_time_of_its_call() {
        static OWN: Place = Place::new();
        let long_ago = SERVED_CALL_CAP;
        assert!(!waited(&OWN, long_ago, None), "a call that names no time");
        assert!(!waited(&OWN, Duration::ZERO, Some(Duration::ZERO)));
        // A later end than the host's own gives a call no more time.
        assert!(!waited(&OWN, long_ago, Some(Duration::from_secs(3600))));
        let nearly = long_ago - Duration::from_secs(2);
        assert!(waited(&OWN, nearly, None), "what is left is waited for");
    }
}
