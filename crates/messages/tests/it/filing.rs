//! A write goes out once, whatever is lost.

use std::collections::HashSet;

use messages::{Came, Do, GIVE_UP, Hit, LOST_MAX, Look, Made, SETTLE, Stop, Write, came, next};
use tehas_ports::{At, CommentId, Lost, Outcome, Passing, Pool, Refusal, Sent, Unread};

use crate::support::number;

fn issue(n: u64) -> Made {
    Made::Issue(number(n))
}

const FIRST: i64 = 1_000;
const UNTIL: i64 = 1_060;

fn begun(lost: u8) -> Write {
    Write::Begun {
        first: FIRST,
        until: UNTIL,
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

/// A look that proves something, and found this.
fn late(found: Vec<Hit>) -> Look {
    Look {
        began: UNTIL + SETTLE + 1,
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
    for now in [FIRST, UNTIL, FIRST + 2 * GIVE_UP] {
        assert_eq!(next(now, &begun(0), None), Do::Look);
    }
    for over in [Write::Made(issue(5)), Write::Stopped(Stop::Refused)] {
        assert_eq!(next(FIRST, &over, None), Do::Wait);
        assert_eq!(next(FIRST, &over, Some(&late(vec![]))), Do::Wait);
    }
}

#[test]
fn its_word_is_found_at_any_time() {
    for began in [FIRST, UNTIL, UNTIL + SETTLE + 1] {
        for lost in [0, 1] {
            let look = Look {
                began,
                found: Some(vec![hit(4, false), hit(5, true)]),
            };
            assert_eq!(next(began, &begun(lost), Some(&look)), record(5, false));
        }
    }
}

#[test]
fn of_two_with_its_word_the_older_counts() {
    let look = late(vec![hit(5, true), hit(6, true)]);
    assert_eq!(next(look.began, &begun(1), Some(&look)), record(5, true));
}

#[test]
fn its_title_without_its_word_asks_a_person() {
    for began in [FIRST, UNTIL + SETTLE + 1] {
        let look = Look {
            began,
            found: Some(vec![hit(5, false)]),
        };
        assert_eq!(next(began, &begun(0), Some(&look)), Do::AskPerson);
    }
    // Another thing of our account is nothing to it.
    let other = Hit {
        title: false,
        ..hit(5, false)
    };
    let look = late(vec![other]);
    assert_eq!(next(look.began, &begun(0), Some(&look)), Do::Send);
}

#[test]
fn nothing_found_early_proves_nothing() {
    assert_eq!((SETTLE, GIVE_UP), (900, 86_400));
    for (began, want) in [
        (FIRST, Do::Wait),
        (UNTIL, Do::Wait),
        (UNTIL + SETTLE, Do::Wait),
        (UNTIL + SETTLE + 1, Do::Send),
    ] {
        let look = Look {
            began,
            found: Some(vec![]),
        };
        // However late it is looked at.
        for now in [began, began + SETTLE, began + GIVE_UP] {
            assert_eq!(next(now, &begun(0), Some(&look)), want, "{began} {now}");
        }
    }
}

#[test]
fn a_cut_look_waits() {
    let look = Look {
        began: UNTIL + SETTLE + 1,
        found: None,
    };
    for now in [UNTIL + SETTLE + 1, FIRST + GIVE_UP - 1] {
        assert_eq!(next(now, &begun(0), Some(&look)), Do::Wait);
    }
}

#[test]
fn a_look_in_vain_ends_with_a_person() {
    let look = Look {
        began: FIRST + GIVE_UP,
        found: None,
    };
    assert_eq!(next(look.began, &begun(0), Some(&look)), Do::AskPerson);
}

#[test]
fn the_second_lost_answer_asks_a_person() {
    assert_eq!(LOST_MAX, 2);
    let look = late(vec![]);
    assert_eq!(next(look.began, &begun(0), Some(&look)), Do::Send);
    assert_eq!(next(look.began, &begun(1), Some(&look)), Do::AskPerson);
}

#[test]
fn a_write_sent_again_keeps_its_first_time() {
    let one = Write::NEW.begun(FIRST, UNTIL).unwrap();
    assert_eq!(one, begun(0));
    let two = one.begun(5_000, 5_060).unwrap();
    let want = |lost| Write::Begun {
        first: FIRST,
        until: 5_060,
        tries: 2,
        lost,
    };
    assert_eq!(two, want(1));
    // It did not go out this time: the first one is still looked for.
    let waits = two.after(2, &Came::NotSent).unwrap();
    let three = waits.begun(9_000, 9_060).unwrap();
    assert_eq!(
        three,
        Write::Begun {
            first: FIRST,
            until: 9_060,
            tries: 3,
            lost: 1
        }
    );
    // With no answer lost there is nothing to look back for.
    let waits = one.after(1, &Came::NotSent).unwrap();
    let again = waits.begun(9_000, 9_060).unwrap();
    assert!(matches!(
        again,
        Write::Begun {
            first: 9_000,
            tries: 2,
            lost: 0,
            ..
        }
    ));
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

/// A site, one write, and a program that can be killed, be slow, or run
/// twice at once. What it decides comes from a row it read before, and is
/// kept only if the row is still the same.
#[derive(Clone, Debug)]
struct Model {
    now: i64,
    write: Write,
    /// When each thing the write made shows on the site.
    made: Vec<i64>,
    /// Answers on their way: the call, and how it came back.
    answers: Vec<(u32, Came)>,
    /// A look that is made and not used yet, with the row it was for.
    looked: Option<(Write, Look)>,
}

const CALL: i64 = 60;

impl Model {
    fn look(&self, whole: bool) -> Look {
        let shows = (1..).zip(&self.made).filter(|(_, at)| **at <= self.now);
        Look {
            began: self.now,
            found: whole.then(|| shows.map(|(n, _)| hit(n, true)).collect()),
        }
    }

    /// Every way a call can go from here. The site keeps its word: what was
    /// sent shows by the settle time, or never.
    fn sent(&self) -> Vec<Model> {
        let until = self.now + CALL;
        let Some(write) = self.write.begun(self.now, until) else {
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
        for shows in [self.now, until, until + SETTLE] {
            let mut lost = next.clone();
            lost.made.push(shows);
            if shows == self.now {
                let mut answered = lost.clone();
                let n = answered.made.len() as u64;
                answered.answers.push((tries, Came::Made(issue(n))));
                ways.push(answered);
            }
            ways.push(lost);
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
        let what = next(self.now, of, Some(look));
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
        for wait in [CALL, SETTLE, GIVE_UP] {
            all.push(Model {
                now: self.now + wait,
                ..self.clone()
            });
        }
        all.push(Model {
            now: self.now + 1,
            ..self.clone()
        });
        if next(self.now, &self.write, None) == Do::Send {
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
        if next(self.now, &self.write, None) == Do::Look {
            for whole in [true, false] {
                let look = self.look(whole);
                all.extend(self.act(&self.write, &look));
                let mut slow = self.clone();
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

/// Over every order of sending, losing, killing, looking late and waiting, to
/// a depth: the site never has two, what is recorded is there, and a program
/// that goes on alone comes to an end.
#[test]
fn a_write_is_made_once_whatever_is_lost() {
    let mut level = vec![Model {
        now: FIRST,
        write: Write::NEW,
        made: vec![],
        answers: vec![],
        looked: None,
    }];
    let mut seen = HashSet::new();
    let mut lost_and_found = 0;
    for _ in 0..6 {
        let mut following = Vec::new();
        for m in level.iter().flat_map(Model::steps) {
            if !seen.insert(format!("{m:?}")) {
                continue;
            }
            assert!(m.made.len() <= 1, "{m:?}");
            if let Write::Made(made) = &m.write {
                assert_eq!((made, m.made.len()), (&issue(1), 1), "{m:?}");
                lost_and_found += usize::from(m.answers.is_empty());
            }
            following.push(m);
        }
        level = following;
    }
    assert!(lost_and_found > 0);
    for mut m in level {
        // From here every look is whole and every answer comes.
        for _ in 0..4 {
            match next(m.now, &m.write, None) {
                Do::Send => m = m.sent().swap_remove(0),
                Do::Look => {
                    m.now += SETTLE + CALL + 1;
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
