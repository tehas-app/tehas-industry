//! A write goes out once, whatever is lost.

use std::collections::HashSet;

use messages::{
    CALL, Came, Do, GIVE_UP, Hit, LOST_MAX, Look, Made, SETTLE, Start, Stop, Write, came, next,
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

/// Not before its own call must have come back, which knows what it made.
#[test]
fn its_title_without_its_word_asks_a_person() {
    for (waited, want) in [(0, Do::Wait), (LATE, Do::AskPerson)] {
        let look = look(waited, vec![hit(5, false)]);
        assert_eq!(next(FIRST, &begun(0), Some(&look)), want);
    }
    // Another thing of our account is nothing to it.
    let other = Hit {
        title: false,
        ..hit(5, false)
    };
    let look = look(LATE, vec![other]);
    assert_eq!(next(FIRST, &begun(0), Some(&look)), Do::Send);
}

/// Whatever the host's clock says.
#[test]
fn nothing_found_early_proves_nothing() {
    assert_eq!((CALL, SETTLE, GIVE_UP), (60, 900, 86_400));
    for (waited, want) in [
        (0, Do::Wait),
        (CALL + SETTLE, Do::Wait),
        (CALL + SETTLE + 1, Do::Send),
    ] {
        let look = look(waited, vec![]);
        for now in [FIRST, FIRST + LATE, FIRST + GIVE_UP, i64::MAX] {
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

#[test]
fn a_look_in_vain_ends_with_a_person() {
    let now = FIRST + GIVE_UP;
    assert_eq!(next(now, &begun(0), Some(&CUT)), Do::AskPerson);
}

/// The clock was ahead when the write began, and was put right.
#[test]
fn a_start_in_the_future_is_told_to_a_person() {
    let now = FIRST - 1;
    for found in [None, Some(vec![])] {
        for (waited, want) in [(0, Do::Wait), (LATE, Do::AskPerson)] {
            let look = Look {
                waited,
                found: found.clone(),
            };
            assert_eq!(next(now, &begun(0), Some(&look)), want, "{look:?}");
        }
    }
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
    let waits = two.after(2, &Came::NotSent).unwrap();
    let three = Write::Begun {
        first: START,
        tries: 3,
        lost: 1,
    };
    assert_eq!(waits.begun(later).unwrap(), three);
    // With no answer lost there is nothing to look back for.
    let waits = one.after(1, &Came::NotSent).unwrap();
    let again = Write::Begun {
        first: later,
        tries: 2,
        lost: 0,
    };
    assert_eq!(waits.begun(later).unwrap(), again);
}

#[test]
fn an_answer_counts_for_its_own_call_alone() {
    let two = begun(1);
    for answer in [Came::Made(issue(5)), Came::NotSent, Came::Refused] {
        assert_eq!(two.after(1, &answer), None);
        assert!(two.after(2, &answer).is_some());
        assert_eq!(Write::Made(issue(4)).after(2, &answer), None);
    }
    assert_eq!(two.after(2, &Came::MayBe), None);
}

const YEAR: i64 = 365 * GIVE_UP;

/// A site, one write, and a program that can be killed, be slow, or run
/// twice at once. What it decides comes from a row it read before, and is
/// kept only if the row is still the same.
#[derive(Clone, Debug)]
struct Model {
    /// The time as it passes. Neither side can read it.
    now: i64,
    /// What the host's clock is ahead of it, and the site's.
    host: i64,
    site: i64,
    write: Write,
    /// When each thing the write made shows on the site, and the time that
    /// the site gives it.
    made: Vec<(i64, i64)>,
    /// Answers on their way: the call, and how it came back.
    answers: Vec<(u32, Came)>,
    /// Since when the program knows this try as begun.
    knows: Option<(u32, i64)>,
    /// A look that is made and not used yet, with the row it was for.
    looked: Option<(Write, Look)>,
}

impl Model {
    fn clock(&self) -> i64 {
        self.now + self.host
    }

    /// The program, once it has read the row.
    fn read(&self) -> Model {
        let mut m = self.clone();
        if let Write::Begun { tries, .. } = m.write
            && m.knows.is_none_or(|(known, _)| known != tries)
        {
            m.knows = Some((tries, m.now));
        }
        m
    }

    fn look(&self, whole: bool) -> Look {
        let from = self.write.looked_from(self.clock());
        let shows = (1..)
            .zip(&self.made)
            .filter(|(_, (at, _))| *at <= self.now)
            .filter(|(_, (_, created))| from.is_none_or(|from| *created >= from));
        Look {
            waited: self.knows.map_or(0, |(_, since)| self.now - since),
            found: whole.then(|| shows.map(|(n, _)| hit(n, true)).collect()),
        }
    }

    /// Every way a call can go from here. The site keeps its word: what was
    /// sent shows by the settle time, or never.
    fn sent(&self) -> Vec<Model> {
        let site = self.now + self.site;
        let start = Start {
            at: self.clock(),
            site: Some(site),
        };
        let Some(write) = self.write.begun(start) else {
            return vec![];
        };
        let Write::Begun { tries, .. } = write else {
            unreachable!()
        };
        let next = Model {
            write,
            ..self.clone()
        };
        let mut ways = Vec::new();
        // Another of the site's machines may be a little behind.
        for created in [site, site - 60] {
            for shows in [self.now, self.now + CALL + SETTLE] {
                let mut lost = next.clone();
                lost.made.push((shows, created));
                if shows == self.now {
                    let mut answered = lost.clone();
                    let n = answered.made.len() as u64;
                    answered.answers.push((tries, Came::Made(issue(n))));
                    ways.push(answered);
                }
                ways.push(lost);
            }
        }
        for answer in [Came::NotSent, Came::Refused, Came::MayBe] {
            let mut nothing = next.clone();
            nothing.answers.push((tries, answer));
            ways.push(nothing);
        }
        ways
    }

    /// What the program does with a look for the row `of`.
    fn act(&self, of: &Write, look: &Look) -> Vec<Model> {
        let what = next(self.clock(), of, Some(look));
        if *of != self.write {
            // Another one was faster: nothing is kept, and nothing is sent.
            return vec![];
        }
        if what == Do::Send {
            return self.sent();
        }
        let settled = self.write.settled(&what);
        let kept = settled.map(|write| Model {
            write,
            ..self.clone()
        });
        kept.into_iter().collect()
    }

    fn steps(&self) -> Vec<Model> {
        let mut all = Vec::new();
        for wait in [CALL, LATE, GIVE_UP] {
            let mut later = self.clone();
            later.now += wait;
            all.push(later);
        }
        // Somebody sets the host's clock.
        for ahead in [-YEAR, -120, 0, YEAR] {
            let mut set = self.clone();
            set.host = ahead;
            all.push(set);
        }
        // The program is killed: it forgets, and what it was about to do.
        all.push(Model {
            knows: None,
            looked: None,
            answers: vec![],
            ..self.clone()
        });
        if next(self.clock(), &self.write, None) == Do::Send {
            all.extend(self.sent());
        }
        for (i, (call, answer)) in self.answers.iter().enumerate() {
            let mut saved = self.clone();
            saved.answers.remove(i);
            if let Some(write) = self.write.after(*call, answer) {
                saved.write = write;
            }
            all.push(saved);
        }
        if next(self.clock(), &self.write, None) == Do::Look {
            let knows = self.read();
            for whole in [true, false] {
                let look = knows.look(whole);
                all.extend(knows.act(&self.write, &look));
                let mut slow = knows.clone();
                slow.looked = Some((self.write.clone(), look));
                all.push(slow);
            }
        }
        if let Some((of, look)) = &self.looked {
            let mut used = self.clone();
            used.looked = None;
            all.extend(used.act(of, look));
        }
        all
    }
}

/// Over every order of sending, losing, killing, looking late, waiting and
/// setting the clock, to a depth, for a site whose clock has nothing to do
/// with the host's: the site never has two, what is recorded is there, and a
/// program that goes on alone comes to an end.
#[test]
fn a_write_is_made_once_whatever_is_lost() {
    let start = |(host, site)| Model {
        now: FIRST,
        host,
        site,
        write: Write::NEW,
        made: vec![],
        answers: vec![],
        knows: None,
        looked: None,
    };
    let mut level: Vec<_> = [(0, 0), (120, 0), (-120, 0), (YEAR, 0), (0, YEAR)]
        .map(start)
        .into();
    let mut seen = HashSet::new();
    let mut found = 0;
    for _ in 0..5 {
        let mut following = Vec::new();
        for m in level.iter().flat_map(Model::steps) {
            if !seen.insert(format!("{m:?}")) {
                continue;
            }
            assert!(m.made.len() <= 1, "{m:?}");
            if let Write::Made(made) = &m.write {
                assert_eq!((made, m.made.len()), (&issue(1), 1), "{m:?}");
                found += 1;
            }
            following.push(m);
        }
        level = following;
    }
    assert!(found > 0);
    for mut m in level {
        // From here every look is whole and every answer comes.
        for _ in 0..4 {
            match next(m.clock(), &m.write, None) {
                Do::Send => m = m.sent().swap_remove(0),
                Do::Look => {
                    m = m.read();
                    m.now += LATE;
                    let look = m.look(true);
                    if let Some(after) = m.act(&m.write.clone(), &look).into_iter().next() {
                        m = after;
                    }
                }
                _ => break,
            }
            if let Some((call, answer)) = m.answers.pop()
                && let Some(write) = m.write.after(call, &answer)
            {
                m.write = write;
            }
        }
        assert!(
            matches!(m.write, Write::Made(_) | Write::Stopped(_)),
            "{m:?}"
        );
        assert!(m.made.len() <= 1, "{m:?}");
    }
}
