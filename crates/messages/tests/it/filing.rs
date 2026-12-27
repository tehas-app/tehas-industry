//! A write goes out once, whatever is lost.

use messages::{
    CALL, Came, Do, GIVE_UP, Hit, LOST_MAX, Look, Made, SETTLE, Start, Stop, Write, came, kept_out,
    next,
};
use tehas_ports::{At, CommentId, Lost, Outcome, Passing, Pool, Refusal, Sent, Unread};

use crate::support::number;

fn issue(n: u64) -> Made {
    Made::Issue(number(n))
}

/// When the write was first sent, by the host's clock and by the site's: the
/// two have nothing to do with each other.
const FIRST: i64 = 1_000;
const START: Start = Start {
    at: FIRST,
    site: Some(70_000),
};
/// How long a write is waited for until a look proves something.
const LATE: i64 = CALL + SETTLE + 1;

fn begun(lost: u8) -> Write {
    Write::Begun {
        first: START,
        tries: 1 + u32::from(lost),
        lost,
        since: None,
    }
}

fn hit(n: u64, token: bool) -> Hit {
    Hit {
        made: issue(n),
        token,
        title: true,
    }
}

fn look(waited: i64, found: Vec<Hit>) -> Look {
    Look {
        waited,
        found: Some(found),
    }
}

fn record(n: u64, twice: bool) -> Do {
    Do::Record {
        made: issue(n),
        twice,
    }
}

#[test]
fn every_outcome_has_its_end() {
    let err = |o: Outcome| came(&Err(o));
    assert_eq!(came(&Ok(issue(5))), Came::Made(issue(5)));
    let comment = Made::Comment(CommentId::new("c1"));
    assert_eq!(came(&Ok(comment.clone())), Came::Made(comment));
    for why in [
        Passing::Timeout,
        Passing::Unreachable,
        Passing::Server,
        Passing::Broken,
    ] {
        let of = |sent| err(Outcome::Unavailable { why, sent });
        assert_eq!(of(Sent::No), Came::NotSent);
        assert_eq!(of(Sent::Maybe), Came::MayBe);
    }
    let spent = Outcome::Spent {
        pool: Pool::Writes,
        until: At::new(9),
    };
    for passes in [spent, Outcome::SignedOut] {
        assert_eq!(err(passes), Came::NotSent);
    }
    for why in [
        Unread::Cut,
        Unread::Inconsistent,
        Unread::TooLarge,
        Unread::Malformed,
        Unread::Unknown,
    ] {
        assert_eq!(err(Outcome::Unread(why)), Came::MayBe);
    }
    for lost in [Lost::Changed, Lost::Gone, Lost::HeadMoved, Lost::Elsewhere] {
        assert_eq!(err(Outcome::Conflict(lost)), Came::Refused);
    }
    for refusal in [
        Refusal::Invalid,
        Refusal::Cycle,
        Refusal::NotMergeable,
        Refusal::Exists,
        Refusal::Unsupported,
        Refusal::ReadOnly,
        Refusal::Unknown,
    ] {
        assert_eq!(err(Outcome::Refused(refusal)), Came::Refused);
    }
    for never in [Outcome::NotFound, Outcome::Forbidden] {
        assert_eq!(err(never), Came::Refused);
    }
}

#[test]
fn a_new_write_is_sent_and_a_begun_one_looked_for() {
    assert_eq!(next(0, &Write::NEW, None), Do::Send);
    for now in [0, FIRST, FIRST + 2 * GIVE_UP] {
        assert_eq!(next(now, &begun(0), None), Do::Look);
    }
    for over in [Write::Made(issue(5)), Write::Stopped(Stop::Refused)] {
        assert_eq!(next(FIRST, &over, None), Do::Wait);
        assert_eq!(next(FIRST, &over, Some(&look(LATE, vec![]))), Do::Wait);
    }
}

#[test]
fn its_word_is_found_at_any_time() {
    for waited in [0, LATE] {
        for lost in [0, 1] {
            for now in [0, FIRST, FIRST + GIVE_UP] {
                let look = look(waited, vec![hit(4, false), hit(5, true)]);
                assert_eq!(next(now, &begun(lost), Some(&look)), record(5, false));
            }
        }
    }
}

#[test]
fn of_two_with_its_word_the_older_counts() {
    let look = look(LATE, vec![hit(5, true), hit(6, true)]);
    assert_eq!(next(FIRST, &begun(1), Some(&look)), record(5, true));
}

#[test]
fn its_title_without_its_word_asks_a_person() {
    for waited in [0, LATE] {
        let look = look(waited, vec![hit(5, false)]);
        assert_eq!(next(FIRST, &begun(0), Some(&look)), Do::AskPerson);
    }
    // Another thing of our account is nothing to it.
    let other = Hit {
        title: false,
        ..hit(5, false)
    };
    let look = look(LATE, vec![other]);
    assert_eq!(next(FIRST, &begun(0), Some(&look)), Do::Send);
}

#[test]
fn nothing_found_early_proves_nothing() {
    assert_eq!((CALL, SETTLE, GIVE_UP), (60, 900, 86_400));
    // It was found the moment its call was sent, which may take all of CALL.
    for (waited, want) in [(0, Do::Wait), (LATE - 1, Do::Wait), (LATE, Do::Send)] {
        let look = look(waited, vec![]);
        for now in [FIRST, FIRST + LATE, FIRST + GIVE_UP - 1] {
            assert_eq!(next(now, &begun(0), Some(&look)), want, "{waited} {now}");
        }
    }
}

const CUT: Look = Look {
    waited: LATE,
    found: None,
};

#[test]
fn a_cut_look_waits() {
    for now in [FIRST, FIRST + GIVE_UP - 1] {
        assert_eq!(next(now, &begun(0), Some(&CUT)), Do::Wait);
    }
}

/// Also for a program that is started again so often that it never waits for
/// long enough.
#[test]
fn a_look_in_vain_ends_with_a_person() {
    let now = FIRST + GIVE_UP;
    for look in [CUT, look(0, vec![]), look(LATE - 1, vec![])] {
        assert_eq!(next(now, &begun(0), Some(&look)), Do::AskPerson);
    }
}

/// The clock was ahead when the write began, and was put right.
#[test]
fn a_start_in_the_future_is_told_to_a_person() {
    for found in [None, Some(vec![])] {
        for waited in [0, LATE] {
            let look = Look {
                waited,
                found: found.clone(),
            };
            let got = next(FIRST - 1, &begun(0), Some(&look));
            assert_eq!(got, Do::AskPerson, "{look:?}");
        }
    }
}

fn waiting(since: Option<i64>) -> Write {
    Write::Waiting {
        first: None,
        tries: 0,
        lost: 0,
        since,
    }
}

#[test]
fn a_write_that_cannot_be_sent_is_told_to_a_person() {
    let not_sent = Some(Write::Stopped(Stop::NotSent));
    let since = Some(FIRST);
    for (before, now, want) in [
        (None, FIRST, Some(waiting(since))),
        (since, FIRST + GIVE_UP - 1, None),
        (since, FIRST + GIVE_UP, not_sent.clone()),
        // The clock was put back: from here on it is counted anew.
        (since, FIRST - 1, Some(waiting(Some(FIRST - 1)))),
    ] {
        assert_eq!(waiting(before).unsent(now), want, "{before:?} {now}");
    }
    // It is tried again each time until then.
    assert_eq!(next(FIRST + GIVE_UP, &waiting(since), None), Do::Send);
    for other in [Write::Made(issue(5)), Write::Stopped(Stop::Refused)] {
        assert_eq!(other.unsent(FIRST + GIVE_UP), None);
    }
}

/// It was looked for in vain and was to go again, and now it cannot.
#[test]
fn a_lost_write_that_cannot_go_again_waits_as_any_other() {
    let waits = Write::Waiting {
        first: Some(START),
        tries: 1,
        lost: 1,
        since: Some(9_000),
    };
    assert_eq!(begun(0).unsent(9_000), Some(waits.clone()));
    let not_sent = Write::Stopped(Stop::NotSent);
    assert_eq!(waits.unsent(9_000 + GIVE_UP), Some(not_sent));
}

/// Reading the site before it works, and the call itself fails each time.
#[test]
fn a_call_that_never_goes_out_is_told_to_a_person() {
    let mut write = Write::NEW;
    let mut now = FIRST;
    for call in 1.. {
        write = write
            .begun(Start {
                at: now,
                site: None,
            })
            .unwrap();
        write = write.after(call, &Came::NotSent, now).unwrap();
        if write == Write::Stopped(Stop::NotSent) {
            break;
        }
        now += 3_600;
        assert!(now <= FIRST + GIVE_UP, "{write:?}");
    }
    assert_eq!(now, FIRST + GIVE_UP);
}

#[test]
fn a_lock_that_is_kept_is_told_to_a_person() {
    assert!(!kept_out(GIVE_UP - 1));
    assert!(kept_out(GIVE_UP));
}

#[test]
fn a_write_is_looked_for_by_the_sites_clock() {
    // A minute less, as the site has more than one machine.
    assert_eq!(begun(0).looked_from(FIRST), Some(69_940));
    assert_eq!(begun(0).looked_from(FIRST + GIVE_UP), Some(69_940));
    assert_eq!(begun(0).looked_from(FIRST - 1), None);
    let unknown = Start {
        site: None,
        ..START
    };
    let write = Write::NEW.begun(unknown).unwrap();
    assert_eq!(write.looked_from(FIRST), None);
}

#[test]
fn the_second_lost_answer_asks_a_person() {
    assert_eq!(LOST_MAX, 2);
    let look = look(LATE, vec![]);
    assert_eq!(next(FIRST, &begun(0), Some(&look)), Do::Send);
    assert_eq!(next(FIRST, &begun(1), Some(&look)), Do::AskPerson);
}

#[test]
fn a_write_sent_again_keeps_its_first_time() {
    let later = Start {
        at: 9_000,
        site: Some(80_000),
    };
    let one = Write::NEW.begun(START).unwrap();
    assert_eq!(one, begun(0));
    let two = one.begun(later).unwrap();
    assert_eq!(two, begun(1));
    // It did not go out this time: the first one is still looked for.
    let waits = two.after(2, &Came::NotSent, 9_000).unwrap();
    let three = Write::Begun {
        first: START,
        tries: 3,
        lost: 1,
        since: Some(9_000),
    };
    assert_eq!(waits.begun(later).unwrap(), three);
    // With no answer lost there is nothing to look back for.
    let waits = one.after(1, &Came::NotSent, 9_000).unwrap();
    let again = Write::Begun {
        first: later,
        tries: 2,
        lost: 0,
        since: Some(9_000),
    };
    assert_eq!(waits.begun(later).unwrap(), again);
}

#[test]
fn an_answer_counts_for_its_own_call_alone() {
    let two = begun(1);
    for answer in [Came::Made(issue(5)), Came::NotSent, Came::Refused] {
        assert_eq!(two.after(1, &answer, 9_000), None);
        assert!(two.after(2, &answer, 9_000).is_some());
        assert_eq!(Write::Made(issue(4)).after(2, &answer, 9_000), None);
    }
    assert_eq!(two.after(2, &Came::MayBe, 9_000), None);
}

/// Numbers that are the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[usize::try_from(self.below(all.len() as u64)).unwrap()]
    }
}

const YEAR: i64 = 365 * GIVE_UP;
const CLOCKS: [i64; 6] = [0, 0, 120, -120, YEAR, -YEAR];

/// Where a process is. Between any two of these it can stall for any time,
/// or be killed.
#[derive(Clone, Debug, PartialEq)]
enum Stage {
    Idle,
    /// The write is saved as begun, and its call was not made yet.
    Calling(u32),
    /// Another process makes the call until this time, with or without the
    /// one that asked. How it ends is not saved yet.
    Called(u32, Came, i64),
}

#[derive(Clone, Debug)]
struct Process {
    /// What its clock is ahead of the time that passes.
    host: i64,
    at: Stage,
    /// Since when it knows this try as begun.
    knows: Option<(u32, i64)>,
    /// Since when it has not got the lock.
    kept: Option<i64>,
}

/// Whether the site can be used.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Site {
    /// Now and then not.
    Mostly,
    /// We lost the right to it, or it is away for good.
    Never,
    /// It can be read, and nothing may be sent any more: a rule refuses it.
    OnlyRead,
}

/// One write, a site, and two processes on one store. The time as it passes
/// is read by none of them, nor is there a clock that they share.
#[derive(Clone, Debug)]
struct World {
    now: i64,
    /// What the site's clock is ahead.
    site: i64,
    write: Write,
    /// When each thing the write made shows on the site, and the time that
    /// the site gives it.
    made: Vec<(i64, i64)>,
    holder: Option<usize>,
    /// Whether the store has a lock at all.
    locks: bool,
    processes: [Process; 2],
}

impl World {
    fn new(dice: &mut Dice, locks: bool) -> World {
        let process = |host| Process {
            host,
            at: Stage::Idle,
            knows: None,
            kept: None,
        };
        World {
            now: FIRST,
            site: dice.of(&CLOCKS),
            write: Write::NEW,
            made: vec![],
            holder: None,
            locks,
            processes: [process(dice.of(&CLOCKS)), process(dice.of(&CLOCKS))],
        }
    }

    fn clock(&self, p: usize) -> i64 {
        self.now + self.processes[p].host
    }

    fn save(&mut self, write: Option<Write>) {
        if let Some(write) = write {
            self.write = write;
        }
    }

    fn release(&mut self, p: usize) {
        self.processes[p].at = Stage::Idle;
        if self.holder == Some(p) {
            self.holder = None;
        }
    }

    fn kill(&mut self, p: usize) {
        self.release(p);
        self.processes[p].knows = None;
        self.processes[p].kept = None;
    }

    /// The process `p` goes on by one step.
    fn go(&mut self, p: usize, site: Site, dice: &mut Dice) {
        match self.processes[p].at.clone() {
            Stage::Idle => self.begin(p, site, dice),
            Stage::Calling(call) => {
                let ends = self.now + dice.of(&[0, 1, CALL]);
                let came = self.call(site, ends, dice);
                self.processes[p].at = Stage::Called(call, came, ends);
            }
            Stage::Called(_, _, ends) if self.now < ends => {}
            Stage::Called(call, came, _) => {
                self.save(self.write.after(call, &came, self.clock(p)));
                self.release(p);
            }
        }
    }

    fn begin(&mut self, p: usize, site: Site, dice: &mut Dice) {
        if self.locks && self.holder.is_some() {
            self.processes[p].kept.get_or_insert(self.now);
            return;
        }
        self.holder = Some(p);
        self.processes[p].kept = None;
        let works = match site {
            Site::Mostly => dice.below(4) > 0,
            Site::Never => false,
            Site::OnlyRead => true,
        };
        let mut what = next(self.clock(p), &self.write, None);
        if what == Do::Look {
            let look = self.look(p, works);
            what = next(self.clock(p), &self.write, Some(&look));
        }
        if what != Do::Send {
            self.save(self.write.settled(&what));
            return self.release(p);
        }
        // The account and the site's time are read before anything is sent.
        if !(site == Site::Mostly && dice.below(4) > 0) {
            self.save(self.write.unsent(self.clock(p)));
            return self.release(p);
        }
        let start = Start {
            at: self.clock(p),
            site: Some(self.now + self.site),
        };
        self.save(self.write.begun(start));
        let Write::Begun { tries, .. } = self.write else {
            panic!("not begun: {self:?}");
        };
        self.processes[p].at = Stage::Calling(tries);
    }

    fn look(&mut self, p: usize, works: bool) -> Look {
        let Write::Begun { tries, .. } = self.write else {
            panic!("nothing to look for: {self:?}");
        };
        let since = match self.processes[p].knows {
            Some((known, since)) if known == tries => since,
            _ => self.now,
        };
        self.processes[p].knows = Some((tries, since));
        let from = self.write.looked_from(self.clock(p));
        let shows = (1..)
            .zip(&self.made)
            .filter(|(_, (at, _))| *at <= self.now)
            .filter(|(_, (_, created))| from.is_none_or(|from| *created >= from));
        Look {
            waited: self.now - since,
            found: works.then(|| shows.map(|(n, _)| hit(n, true)).collect()),
        }
    }

    /// The call as the site has it, which writes as late as the call ends. It
    /// keeps its word: what was made shows by the settle time after that.
    fn call(&mut self, site: Site, ends: i64, dice: &mut Dice) -> Came {
        if site != Site::Mostly {
            return Came::NotSent;
        }
        match dice.below(8) {
            0 => Came::Refused,
            1 => Came::NotSent,
            2 => Came::MayBe,
            answered => {
                let shows = ends + dice.of(&[0, 60, SETTLE]);
                // Another of the site's machines may be a little behind.
                let created = ends + self.site - dice.of(&[0, 60]);
                self.made.push((shows, created));
                if answered < 6 {
                    Came::MayBe
                } else {
                    Came::Made(issue(self.made.len() as u64))
                }
            }
        }
    }

    /// Any one thing that can happen.
    fn anything(&mut self, dice: &mut Dice) {
        let p = usize::try_from(dice.below(2)).unwrap();
        match dice.below(12) {
            0..=6 => self.go(p, Site::Mostly, dice),
            7..=9 => self.now += dice.of(&[1, CALL, SETTLE, SETTLE + 1, LATE, GIVE_UP]),
            10 => self.processes[p].host = dice.of(&CLOCKS),
            _ => self.kill(p),
        }
    }

    fn ended(&self) -> bool {
        matches!(self.write, Write::Made(_) | Write::Stopped(_))
    }

    /// The process `p` goes on alone, every ten minutes. The other one was
    /// killed, or has stalled for good. How long it takes until the write has
    /// its end or a person is told.
    fn ends(&mut self, p: usize, site: Site, dice: &mut Dice) -> i64 {
        let from = self.now;
        loop {
            // Whatever it began in one pass it ends in that pass.
            for _ in 0..3 {
                self.go(p, site, dice);
            }
            let told = self.processes[p]
                .kept
                .is_some_and(|k| kept_out(self.now - k));
            if self.ended() || told {
                return self.now - from;
            }
            assert!(self.now - from < 10 * GIVE_UP, "nobody is told: {self:?}");
            self.now += 600;
        }
    }

    fn holds(&self) {
        assert!(self.made.len() <= 1, "made twice: {self:?}");
        if let Write::Made(made) = &self.write {
            assert_eq!((made, self.made.len()), (&issue(1), 1), "{self:?}");
        }
        if self.write == Write::Stopped(Stop::NotSent) {
            assert!(self.made.is_empty(), "{self:?}");
        }
    }
}

const RUNS: u64 = 40_000;

/// Two processes with a clock each, any step stalled for any time or killed,
/// answers lost or late, and a site that is away or shows an issue late:
/// there are never two, and what is recorded is there. From wherever that
/// comes to, a process that goes on ends it or tells a person within a day,
/// and the time of two looks.
#[test]
fn a_write_is_made_once_whatever_is_lost() {
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    let (mut made, mut told) = (0, 0);
    for _ in 0..RUNS {
        let mut world = World::new(&mut dice, true);
        for _ in 0..30 {
            world.anything(&mut dice);
            world.holds();
        }
        let p = usize::try_from(dice.below(2)).unwrap();
        if dice.below(4) > 0 {
            world.kill(1 - p);
        }
        let site = dice.of(&[Site::Mostly, Site::Never, Site::OnlyRead]);
        let took = world.ends(p, site, &mut dice);
        assert!(took <= GIVE_UP + 3 * LATE, "{took}: {world:?}");
        world.holds();
        match world.write {
            Write::Made(_) => made += 1,
            _ => told += 1,
        }
    }
    assert!(made > 100 && told > 100, "{made} {told}");
}

/// The same without the store's lock: a stalled process wakes and sends what
/// another one sent for it. So the model sees what the lock is for.
#[test]
fn without_the_lock_there_would_be_two() {
    let mut dice = Dice(0x2545_f491_4f6c_dd1d);
    let twice = (0..RUNS).any(|_| {
        let mut world = World::new(&mut dice, false);
        (0..30).any(|_| {
            world.anything(&mut dice);
            world.made.len() > 1
        })
    });
    assert!(twice);
}

/// A person has it now, so no time runs against it.
#[test]
fn what_waits_for_a_person_is_not_counted_as_unsent() {
    let waits = |since, first, lost| Write::Waiting {
        first,
        tries: 1,
        lost,
        since,
    };
    let counted = waits(Some(5_000), None, 0);
    assert_eq!(counted.held(), Some(waits(None, None, 0)));
    assert_eq!(waits(None, None, 0).held(), None);
    // One that was looked for in vain keeps when it was first sent.
    assert_eq!(begun(0).held(), Some(waits(None, Some(START), 1)));
    for over in [Write::Made(issue(5)), Write::Stopped(Stop::Refused)] {
        assert_eq!(over.held(), None);
    }
}
