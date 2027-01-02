//! The people signed in through the Interface's program
//! (tehas-app/tehas-interface, `docs/plans/2026-12-15-interface-program.md`,
//! 3.2). Industry holds each person's token, and the program a random handle
//! that names one sign-in.
//!
//! Everything of a sign-in is here, in memory alone, under one lock: a restart
//! ends them all, and what hangs on a sign-in goes with its entry.
//!
//! What hangs on a sign-in are the frames of the annexes the person opened with
//! it (`people/frames.rs`).
//!
//! A handle ends when the program gives it back, when the code host refuses
//! its token or another one of the same person, at the token's own end,
//! [`AGE_MAX`] after it was made, and when its account opens one more than
//! [`ACCOUNT_MAX`] and it is the oldest. The program alone counts how long a
//! person was idle, since it sees every request of theirs and industry does not.
//!
//! The handle is another word than [`Person::key`], which goes to the adapter
//! hosts with each call made as the person.

use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use redact::Secret;
use settings::secrets::random_id;
use sha2::{Digest, Sha256};
use workshop_auth::{Ends, Person};

mod frames;

pub use frames::NoCode;
use frames::{Code, Frame};

/// How long a handle lives at the most. The program ends its sessions 24 hours
/// after the sign-in, and the ten minutes more let it come first. The clock
/// stands still while the host is suspended, and a handle lives as much longer,
/// if its token does.
const AGE_MAX: Duration = Duration::from_secs(24 * 3600 + 600);
/// How long a token must still be good for, in seconds, to begin with.
const TOKEN_MIN: i64 = 60;
/// The most sign-ins of one account. One more ends the oldest of them.
const ACCOUNT_MAX: usize = 32;
/// The most sign-ins in all. One more is refused.
const HANDLES_MAX: usize = 8192;

/// A moment by both clocks: a token's end is told by the wall's, and an age by
/// the one that nobody sets.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Seconds since 1970.
    pub wall: i64,
    pub steady: Instant,
}

impl Moment {
    pub fn now() -> Moment {
        Moment {
            wall: net::now(),
            steady: Instant::now(),
        }
    }
}

/// Why no handle was made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoHandle {
    /// There are [`HANDLES_MAX`].
    Full,
    /// The token ends within [`TOKEN_MIN`].
    Ending,
    /// The system gave no random word.
    NoWord,
}

/// What a handle, a code or a frame session is kept by, so that the word
/// itself is kept nowhere.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Hashed([u8; 32]);

impl Hashed {
    fn of(handle: &str) -> Hashed {
        Hashed(Sha256::digest(handle.as_bytes()).into())
    }
}

/// One sign-in.
struct SignIn {
    person: Person,
    made: Instant,
}

impl SignIn {
    fn is_over(&self, now: Moment) -> bool {
        let age = now.steady.saturating_duration_since(self.made);
        self.person.ended(now.wall) || age >= AGE_MAX
    }
}

/// Everything held: the sign-ins by their handles, and the codes and sessions
/// of the frames, each with the sign-in it is of.
#[derive(Default)]
struct Held {
    sign_ins: HashMap<Hashed, SignIn>,
    codes: HashMap<Hashed, Code>,
    frames: HashMap<Hashed, Frame>,
    /// The sign-ins that ended lately.
    ended: Ends,
}

impl Held {
    /// Ends every sign-in that `over` names, with its codes and its frame
    /// sessions, and keeps that they are over. The only place where a sign-in
    /// goes.
    fn end(&mut self, now: Moment, over: impl Fn(&Hashed, &SignIn) -> bool) {
        let gone: Vec<_> = self
            .sign_ins
            .extract_if(|h, s| over(h, s))
            .map(|(_, s)| s.person.key().to_owned())
            .collect();
        if !gone.is_empty() {
            self.ended.note(gone, now.wall);
            let live = &self.sign_ins;
            self.codes.retain(|_, c| live.contains_key(&c.of));
            self.frames.retain(|_, f| live.contains_key(&f.of));
        }
    }
}

/// The people signed in, and what they opened.
#[derive(Default)]
pub struct People {
    held: Mutex<Held>,
}

impl fmt::Debug for People {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (held, codes, frames) = self.counts();
        f.debug_struct("People")
            .field("held", &held)
            .field("codes", &codes)
            .field("frames", &frames)
            .finish()
    }
}

impl People {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether one more sign-in could be held at `now`, for one account at the
    /// least: one that has [`ACCOUNT_MAX`] changes its oldest for it, so with
    /// such a one the table is not shut.
    pub fn has_room(&self, now: Moment) -> bool {
        let mut held = self.held();
        held.end(now, |_, s| s.is_over(now));
        if held.sign_ins.len() < HANDLES_MAX {
            return true;
        }
        let mut each: HashMap<&str, usize> = HashMap::new();
        held.sign_ins.values().any(|s| {
            let count = each.entry(s.person.account()).or_default();
            *count += 1;
            *count >= ACCOUNT_MAX
        })
    }

    /// A new handle for `person`, who has just signed in: 64 lower-case hex
    /// digits.
    pub fn open(&self, person: Person, now: Moment) -> Result<Secret, NoHandle> {
        if person.ends().saturating_sub(now.wall) < TOKEN_MIN {
            return Err(NoHandle::Ending);
        }
        let handle = random_id().map_err(|_| NoHandle::NoWord)?;
        let mut held = self.held();
        held.end(now, |_, s| s.is_over(now));
        let its = |s: &SignIn| s.person.account() == person.account();
        if held.sign_ins.values().filter(|s| its(s)).count() >= ACCOUNT_MAX {
            let oldest = held.sign_ins.iter().filter(|(_, s)| its(s));
            let oldest = oldest.min_by_key(|(_, s)| s.made).map(|(h, _)| *h);
            held.end(now, |h, _| Some(*h) == oldest);
        }
        if held.sign_ins.len() >= HANDLES_MAX {
            return Err(NoHandle::Full);
        }
        let sign_in = SignIn {
            person: person.opened(),
            made: now.steady,
        };
        held.sign_ins.insert(Hashed::of(&handle), sign_in);
        Ok(Secret::new(handle))
    }

    /// The person a call names by `handle`, and None for one that names nobody,
    /// or nobody any more.
    pub fn person(&self, handle: &str, now: Moment) -> Option<Person> {
        let hashed = Hashed::of(handle);
        let mut held = self.held();
        let sign_in = held.sign_ins.get(&hashed)?;
        if sign_in.is_over(now) {
            held.end(now, |h, _| *h == hashed);
            return None;
        }
        Some(sign_in.person.looked_up())
    }

    /// The person whose [`Person::key`] is `key`, for the lender. Where the
    /// sign-in is over, its question is lent no token, and that is kept for
    /// [`People::end_refused`].
    pub fn person_by_key(&self, key: &str, now: Moment) -> Option<Person> {
        let mut held = self.held();
        let mut sign_ins = held.sign_ins.values();
        let sign_in = sign_ins.find(|s| s.person.key() == key);
        match sign_in {
            Some(s) if !s.is_over(now) => return Some(s.person.looked_up()),
            Some(_) => held.end(now, |_, s| s.person.key() == key),
            None => {}
        }
        held.ended.lent_nothing(key);
        None
    }

    /// Whether the sign-in with `key` has not ended. It lends nothing, so it
    /// counts as no question of the code host.
    pub fn is_there(&self, key: &str, now: Moment) -> bool {
        let held = self.held();
        let mut sign_ins = held.sign_ins.values();
        sign_ins.any(|s| s.person.key() == key && !s.is_over(now))
    }

    /// Ends `handle`. One that names nobody is as good as ended.
    pub fn end(&self, handle: &str) {
        let hashed = Hashed::of(handle);
        self.held().end(Moment::now(), |h, _| *h == hashed);
    }

    /// The code host refused the token of `asked`, as a call looked them up
    /// before it asked: every sign-in of that person up to the question ends,
    /// in whichever browser it was made. One made since has a newer token, and
    /// stays. One already past its time, or whose token is about to end
    /// ([`Person::runs_out`]), says nothing of the others, and ends alone. It is
    /// the same where the sign-in ended since the question began, and
    /// where it was over before, or was lent no token for the question, nothing
    /// was refused. Each answer is told here once. Whether a sign-in ended by it.
    pub fn end_refused(&self, asked: &Person, now: Moment) -> bool {
        let key = asked.key();
        let mut held = self.held();
        let mut sign_ins = held.sign_ins.values();
        let its = sign_ins.find(|s| s.person.key() == key);
        let alone = its.map(|s| s.is_over(now) || s.person.runs_out(now.wall));
        let alone = match alone {
            Some(alone) => alone,
            None if asked.runs_out(now.wall) => return false,
            None if !held.ended.refused_since(asked, now.wall) => return false,
            None => false,
        };
        let before = held.sign_ins.len();
        held.end(now, |_, s| match alone {
            true => s.person.key() == key,
            false => s.person.account() == asked.account() && s.person.was_there_for(asked),
        });
        held.sign_ins.len() < before
    }

    /// Drops everything past its time. Each look goes by the time itself, so
    /// this only frees what nobody asks for.
    pub fn sweep(&self, now: Moment) {
        let mut held = self.held();
        held.end(now, |_, s| s.is_over(now));
        held.sweep_frames(now);
    }

    /// How many sign-ins are held.
    pub fn count(&self) -> usize {
        self.held().sign_ins.len()
    }

    /// How many sign-ins, codes and frame sessions are held.
    fn counts(&self) -> (usize, usize, usize) {
        let held = self.held();
        (held.sign_ins.len(), held.codes.len(), held.frames.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: i64 = 1_800_000_000;
    const FAR: i64 = 4_000_000_000;

    fn person(account: &str, ends: i64) -> Person {
        let login = format!("person-{account}");
        Person::signed_in(login, account.to_owned(), "hush-token".to_owned(), ends)
    }

    fn start() -> Moment {
        Moment {
            wall: START,
            steady: Instant::now(),
        }
    }

    fn at(start: Moment, seconds: u64) -> Moment {
        Moment {
            wall: start.wall + seconds as i64,
            steady: start.steady + Duration::from_secs(seconds),
        }
    }

    #[test]
    fn each_sign_in_has_a_handle_of_its_own() {
        let (people, now) = (People::default(), start());
        let one = people.open(person("1", FAR), now).unwrap();
        let two = people.open(person("1", FAR), now).unwrap();
        for handle in [&one, &two] {
            let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
            assert!(handle.expose().len() == 64 && handle.expose().bytes().all(hex));
            let person = people.person(handle.expose(), now).unwrap();
            assert_ne!(person.key(), handle.expose(), "the lender's key is another");
        }
        assert_ne!(one.expose(), two.expose());
        people.end(one.expose());
        people.end(one.expose());
        assert!(people.person(one.expose(), now).is_none());
        assert!(people.person(two.expose(), now).is_some());
    }

    #[test]
    fn what_is_no_handle_names_nobody() {
        let (people, now) = (People::default(), start());
        let handle = people.open(person("1", FAR), now).unwrap();
        let key = people
            .person(handle.expose(), now)
            .unwrap()
            .key()
            .to_owned();
        let upper = handle.expose().to_uppercase();
        for odd in ["", "person-1", &handle.expose()[..63], &upper, &key] {
            assert!(people.person(odd, now).is_none());
            people.end(odd);
        }
        assert!(people.person(handle.expose(), now).is_some());
        // A restart begins with none.
        assert!(People::default().person(handle.expose(), now).is_none());
    }

    /// The last second a handle lives, and the first it does not.
    #[test]
    fn a_handle_ends_at_the_first_of_its_ends() {
        let start = start();
        let age = AGE_MAX.as_secs();
        assert_eq!(age, 24 * 3600 + 600, "24 hours and ten minutes");
        for (what, ends, last) in [
            ("the token's end", START + 3600, 3599),
            ("its age", FAR, age - 1),
        ] {
            for (seconds, lives) in [(last, true), (last + 1, false)] {
                let people = People::default();
                let who = person("1", ends);
                let key = who.key().to_owned();
                people.open(who, start).unwrap();
                let then = at(start, seconds);
                assert_eq!(people.person_by_key(&key, then).is_some(), lives, "{what}");
                people.sweep(then);
                assert_eq!(people.count(), usize::from(lives), "{what}, swept");

                // The uses in between make it no younger.
                let handle = people.open(person("1", ends), start).unwrap();
                for used in [0, seconds / 2, last] {
                    let named = people.person(handle.expose(), at(start, used));
                    assert!(named.is_some(), "{what}, at {used}");
                }
                let named = people.person(handle.expose(), then);
                assert_eq!(named.is_some(), lives, "{what}, named");
            }
        }
    }

    #[test]
    fn a_token_about_to_end_opens_nothing() {
        let (people, now) = (People::default(), start());
        for ends in [i64::MIN, 0, START, START + TOKEN_MIN - 1] {
            assert_eq!(
                people.open(person("1", ends), now).unwrap_err(),
                NoHandle::Ending
            );
        }
        assert!(people.open(person("1", START + TOKEN_MIN), now).is_ok());
    }

    /// The wall's clock set back makes no handle younger.
    #[test]
    fn an_age_goes_by_the_clock_that_nobody_sets() {
        let (people, start) = (People::default(), start());
        let handle = people.open(person("1", FAR), start).unwrap();
        people.person(handle.expose(), start).unwrap();
        let mut then = at(start, AGE_MAX.as_secs());
        then.wall = START - 3600;
        assert!(people.person(handle.expose(), then).is_none());
    }

    /// A refused token ends its person's sign-ins, all of them, and nobody
    /// else's.
    #[test]
    fn a_refused_token_ends_every_sign_in_of_its_person() {
        let (people, now) = (People::default(), start());
        let one = people.open(person("1", FAR), now).unwrap();
        let two = people.open(person("1", FAR), now).unwrap();
        let other = people.open(person("2", FAR), now).unwrap();
        let asked = people.person(one.expose(), now).unwrap();
        assert!(people.end_refused(&asked, now));
        assert!(!people.end_refused(&asked, now), "it is over already");
        for ended in [&one, &two] {
            assert!(people.person(ended.expose(), now).is_none());
        }
        assert!(people.person(other.expose(), now).is_some());
    }

    /// Whoever asks without a look-up first cannot say what was there at the
    /// question. So the refusal ends every sign-in of the account, also one that
    /// opened later, and no other account's.
    #[test]
    fn a_refusal_of_a_person_never_looked_up_ends_every_sign_in_of_the_account() {
        let (people, now) = (People::default(), start());
        let raw = person("1", FAR);
        let its = people.open(raw.clone(), now).unwrap();
        let later = people.open(person("1", FAR), at(now, 1)).unwrap();
        let other = people.open(person("2", FAR), now).unwrap();
        let then = at(now, 2);
        assert!(people.end_refused(&raw, then));
        let lives = |handle: &Secret| people.person(handle.expose(), then).is_some();
        assert!(!lives(&its) && !lives(&later) && lives(&other));
    }

    /// A person is their account. A login can be changed, and then be another's.
    #[test]
    fn a_refused_token_ends_the_sign_ins_of_an_account_and_not_of_a_login() {
        let (people, now) = (People::default(), start());
        let open = |login: &str, account: &str| {
            let (login, account) = (login.to_owned(), account.to_owned());
            let person = Person::signed_in(login, account, "hush-token".to_owned(), FAR);
            people.open(person, now).unwrap()
        };
        let refused = open("person-1", "1");
        let renamed = open("person-2", "1");
        let other = open("person-1", "2");
        let lives = |handle: &Secret| people.person(handle.expose(), now);
        let asked = lives(&refused).unwrap();
        assert!(people.end_refused(&asked, now));
        assert!(lives(&refused).is_none() && lives(&renamed).is_none());
        assert!(lives(&other).is_some());
    }

    /// A refusal counts from its question also where the sign-in it was asked
    /// for ended meanwhile: it ends the others of the account that were there,
    /// none that opened since and nobody else's.
    #[test]
    fn a_refusal_counts_where_its_sign_in_ended_meanwhile() {
        type End = fn(&People, &str, Moment);
        let ends: [(&str, End); 2] = [
            ("given back", |people, handle, _| people.end(handle)),
            ("one too many", |people, _, now| {
                let more = 2..=ACCOUNT_MAX as u64;
                more.for_each(|n| drop(people.open(person("1", FAR), at(now, n)).unwrap()));
            }),
        ];
        for (what, end) in ends {
            let (people, now) = (People::default(), Moment::now());
            let one = people.open(person("1", FAR), now).unwrap();
            let there = people.open(person("1", FAR), at(now, 1)).unwrap();
            let other = people.open(person("2", FAR), now).unwrap();
            let asked = people.person(one.expose(), now).unwrap();
            end(&people, one.expose(), now);
            let lives = |handle: &Secret| people.person(handle.expose(), now).is_some();
            assert!(!lives(&one) && lives(&there), "{what}");
            let newer = people.count();
            assert!(people.end_refused(&asked, now), "{what}");
            assert!(!lives(&there) && lives(&other), "{what}");
            assert_eq!(people.count(), newer - 1, "{what}: a newer one went");
        }
    }

    /// Two questions under way with a sign-in that opened between them, both
    /// refused: whichever answer comes first, those that were there when the later
    /// one began end, and one that opened since stays.
    #[test]
    fn two_refusals_end_the_same_sign_ins_in_either_order() {
        for later_first in [true, false] {
            for of_the_same in [true, false] {
                let (people, now) = (People::default(), start());
                let open = |account| people.open(person(account, FAR), now).unwrap();
                let named = |handle: &Secret| people.person(handle.expose(), now);
                let (older, own, other) = (open("1"), open("1"), open("2"));
                let first = named(&own).unwrap();
                let between = open("1");
                let second = named(if of_the_same { &own } else { &older }).unwrap();
                let newer = open("1");
                let mut answers = [&first, &second];
                if later_first {
                    answers.reverse();
                }
                for refused in answers {
                    people.end_refused(refused, now);
                }
                let case = format!("later first: {later_first}, of the same: {of_the_same}");
                for ended in [&older, &own, &between] {
                    assert!(named(ended).is_none(), "{case}");
                }
                assert!(named(&newer).is_some() && named(&other).is_some(), "{case}");
            }
        }
    }

    /// Where the sign-in was over before the question, or the lender had no
    /// token for it any more, nothing was refused. Each such answer counts
    /// once.
    #[test]
    fn a_question_that_was_lent_no_token_ends_no_other_sign_in() {
        let (people, now) = (People::default(), Moment::now());
        let other = people.open(person("1", FAR), now).unwrap();
        let one = people.open(person("1", FAR), now).unwrap();
        let asked = people.person(one.expose(), now).unwrap();
        let lives = || people.person(other.expose(), now).is_some();
        people.end(one.expose());
        assert!(people.person_by_key(asked.key(), now).is_none());
        assert!(!people.end_refused(&asked, now) && lives());
        // The next answer is of a question that had its token.
        assert!(people.end_refused(&asked, now) && !lives());

        // One as old as a handle gets is lent nothing either.
        let (people, start) = (People::default(), Moment::now());
        let one = people.open(person("1", FAR), start).unwrap();
        let asked = people.person(one.expose(), start).unwrap();
        let then = at(start, AGE_MAX.as_secs());
        let other = people.open(person("1", FAR), at(start, 60)).unwrap();
        assert!(people.person_by_key(asked.key(), then).is_none());
        assert!(!people.end_refused(&asked, then));
        assert!(people.person(other.expose(), then).is_some());
    }

    /// A token that ran out was not refused: the person's later one is good.
    #[test]
    fn a_token_past_its_end_ends_its_own_sign_in_alone() {
        let (people, start) = (People::default(), start());
        let short = person("1", START + 3600);
        let one = people.open(short, start).unwrap();
        let asked = people.person(one.expose(), start).unwrap();
        let two = people.open(person("1", FAR), start).unwrap();
        people.person(two.expose(), start).unwrap();
        let then = at(start, 3600);
        assert!(people.end_refused(&asked, then));
        assert_eq!(people.count(), 1);
        assert!(people.person(two.expose(), then).is_some());
    }

    /// The same where the sign-in was given back while the code host was asked,
    /// lately enough that its end is still known.
    #[test]
    fn a_token_that_ran_out_after_its_sign_in_ends_no_other() {
        for (after, lives) in [(400, true), (100, false)] {
            let (people, start) = (People::default(), Moment::now());
            let one = people.open(person("1", start.wall + 600), start).unwrap();
            let two = people.open(person("1", FAR), start).unwrap();
            let asked = people.person(one.expose(), start).unwrap();
            people.end(one.expose());
            let then = at(start, after);
            assert_eq!(people.end_refused(&asked, then), !lives, "{after}");
            let named = people.person(two.expose(), then);
            assert_eq!(named.is_some(), lives, "{after}");
        }
    }

    /// A token refused just before its end is one that ran out, on a clock that
    /// is a little ahead of ours.
    #[test]
    fn a_token_about_to_end_ends_its_own_sign_in_alone() {
        let (people, start) = (People::default(), start());
        let one = people.open(person("1", START + 3600), start).unwrap();
        let two = people.open(person("1", FAR), start).unwrap();
        let asked = people.person(one.expose(), start).unwrap();
        let then = at(start, 3599);
        assert!(people.end_refused(&asked, then));
        assert!(people.person(one.expose(), then).is_none());
        assert!(people.person(two.expose(), then).is_some());
    }

    #[test]
    fn an_account_and_all_of_them_have_a_limit() {
        let (people, start) = (People::default(), start());
        let open = |account: &str, seconds| people.open(person(account, FAR), at(start, seconds));
        let first = open("1", 0).unwrap();
        // Another account that had the same login before.
        let other = Person::signed_in("person-1".into(), "2".into(), "hush".into(), FAR);
        let other = people.open(other, start).unwrap();
        let second = open("1", 1).unwrap();
        for n in 2..=ACCOUNT_MAX as u64 {
            // The account may have another login by now.
            let renamed = Person::signed_in(format!("New-{n}"), "1".into(), "hush".into(), FAR);
            people.open(renamed, at(start, n)).unwrap();
        }
        assert!(people.person(first.expose(), start).is_none(), "the oldest");
        for stays in [&second, &other] {
            assert!(people.person(stays.expose(), start).is_some());
        }
        for n in people.count()..HANDLES_MAX {
            open(&format!("a{n}"), 0).unwrap();
        }
        assert_eq!(open("3", 0).unwrap_err(), NoHandle::Full);
        // An account at its own limit changes its oldest for the new one.
        let newest = open("1", 100).unwrap();
        for (handle, lives) in [(&second, false), (&other, true), (&newest, true)] {
            assert_eq!(people.person(handle.expose(), start).is_some(), lives);
        }
        assert_eq!(people.count(), HANDLES_MAX);
        // Those past their time make room.
        assert!(open("3", AGE_MAX.as_secs()).is_ok());
    }

    #[test]
    fn nothing_of_a_sign_in_is_printed() {
        let (people, now) = (People::default(), start());
        let handle = people.open(person("1", FAR), now).unwrap();
        let person = people.person(handle.expose(), now).unwrap();
        let printed = format!("{people:?} {handle:?} {:?}", NoHandle::Full);
        for hidden in [handle.expose(), person.key(), "hush", "person-1"] {
            assert!(!printed.contains(hidden), "{printed}");
        }
    }

    /// An end stands against looks at the same time.
    #[test]
    fn no_look_beside_an_end_brings_a_handle_back() {
        for _ in 0..1000 {
            let (people, now) = (People::default(), start());
            let handle = people.open(person("1", FAR), now).unwrap();
            std::thread::scope(|s| {
                s.spawn(|| people.person(handle.expose(), now));
                s.spawn(|| people.end(handle.expose()));
            });
            assert!(people.person(handle.expose(), now).is_none());
        }
    }
}
