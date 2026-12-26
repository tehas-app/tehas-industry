//! What a person may read of the pages and the calls that show every
//! factory: `seen.rs` draws from a copy that holds the factories they may
//! read and no other.
//!
//! A public repository is read by the word [`public_word`] keeps, any other by
//! the person's right as [`App::reads`] keeps it for their sign-in, and a
//! factory without a chat by its labellers. A right that is not known yet is asked in a task of
//! its own, which goes on when the page has waited [`WAIT`] for it. What could
//! not be found out is kept for [`UNSURE`], apart from every yes and no.
//!
//! [`public_word`]: super::public_word

use std::collections::{BTreeSet, HashMap};

use sha2::{Digest, Sha256};
use tokio::sync::watch;
use tokio::time::Instant;

#[cfg(not(test))]
use net::now;

#[cfg(test)]
use super::reader::tests::now;
use super::reader::{READS_ASKING, Reads};
use super::{
    App, Arc, Duration, Mutex, OnceLock, StatusCode, Value, auth, json, lock, problem_body,
};
use crate::ticket_acts::{self, KEEP};

/// How long a page waits for the words that are still missing, together.
const WAIT: Duration = Duration::from_secs(2);
/// How old a word is, in seconds, when it is asked for again beside, so that
/// nothing goes from a page while it is asked.
const AGAIN: i64 = 4 * 60;
/// How long "not found out" is kept before it is asked again.
pub(super) const UNSURE: Duration = Duration::from_secs(30);

/// What a page that waited beside a question without an end is told.
pub(super) const NO_ANSWER: &str = "The code host gave no answer in time. Try again in a moment.";

/// A factory and the key of a sign-in.
type Key = (String, String);

/// A question that gave no yes and no no: when it ended, how long it took, and
/// its answer.
struct Unsure {
    at: Instant,
    took: Duration,
    status: u16,
    body: Value,
}

/// What the questions about rights keep.
#[derive(Default)]
pub(super) struct Kept {
    /// Held while a question is under way: one at a time for each sign-in
    /// and factory. Those with nobody in line go with the next question.
    turns: Mutex<HashMap<Key, Arc<tokio::sync::Mutex<()>>>>,
    unsure: Mutex<HashMap<Key, Unsure>>,
    /// How long the last of all took that gave no yes and no no.
    last: Mutex<Duration>,
}

impl Kept {
    /// The place in line for the question whether `person` may read `f`.
    pub(super) async fn turn(
        &self,
        f: &str,
        person: &auth::Person,
    ) -> tokio::sync::OwnedMutexGuard<()> {
        let turn = {
            let mut turns = lock(&self.turns);
            // One that nobody holds or waits for is over.
            turns.retain(|_, turn| Arc::strong_count(turn) > 1);
            Arc::clone(turns.entry(key(f, person)).or_default())
        };
        turn.lock_owned().await
    }

    /// The turns of the questions about `person` that are under way.
    pub(super) fn under_way(&self, person: &auth::Person) -> Vec<Arc<tokio::sync::Mutex<()>>> {
        let turns = lock(&self.turns);
        let own = turns.iter().filter(|((_, key), _)| key == person.key());
        own.filter(|(_, turn)| turn.try_lock().is_err())
            .map(|(_, turn)| Arc::clone(turn))
            .collect()
    }

    /// How long the last question about `person` took that gave no yes and no
    /// no, or where none of theirs is kept the last about anybody.
    pub(super) fn took(&self, person: &auth::Person) -> Duration {
        let kept = lock(&self.unsure);
        let own = kept.iter().filter(|((_, key), _)| key == person.key());
        let own = own.max_by_key(|(_, u)| u.at).map(|(_, u)| u.took);
        own.unwrap_or_else(|| *lock(&self.last))
    }

    /// The answer of the last question, when it gave no yes and no no and
    /// ended no longer than `within` ago.
    pub(super) fn unsure(
        &self,
        f: &str,
        person: &auth::Person,
        within: Duration,
    ) -> Option<ticket_acts::Reply> {
        let kept = lock(&self.unsure);
        let u = kept
            .get(&key(f, person))
            .filter(|u| u.at.elapsed() <= within)?;
        Some(ticket_acts::Reply {
            status: u.status,
            body: u.body.clone(),
            signed_out: false,
        })
    }

    /// Keeps how a question ended that took so long: a yes or a no ends what was
    /// not known.
    pub(super) fn ended(
        &self,
        f: &str,
        person: &auth::Person,
        took: Duration,
        got: Result<(), &ticket_acts::Reply>,
    ) {
        let mut kept = lock(&self.unsure);
        kept.retain(|_, u| u.at.elapsed() < UNSURE);
        match got {
            Err(r) if !r.signed_out => {
                *lock(&self.last) = took;
                let u = Unsure {
                    at: Instant::now(),
                    took,
                    status: r.status,
                    body: r.body.clone(),
                };
                kept.insert(key(f, person), u);
            }
            _ => {
                kept.remove(&key(f, person));
            }
        }
    }

    /// Keeps that the question whether `person` may read `f` had no answer in
    /// its time, and returns that as its answer.
    pub(super) fn ran_out(&self, f: &str, person: &auth::Person) -> ticket_acts::Reply {
        let late = ticket_acts::Reply {
            status: StatusCode::GATEWAY_TIMEOUT.as_u16(),
            body: json!(problem_body(StatusCode::GATEWAY_TIMEOUT, NO_ANSWER, &())),
            signed_out: false,
        };
        self.ended(f, person, READS_ASKING, Err(&late));
        late
    }
}

fn key(f: &str, person: &auth::Person) -> Key {
    (f.to_owned(), person.key().to_owned())
}

/// The factories somebody may read, as far as it is known now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Readable {
    /// None: every factory, in a workshop without a sign-in.
    only: Option<BTreeSet<String>>,
    /// Those of them that are here since anybody may read them: the code host has not
    /// said that this person may.
    anybodys: BTreeSet<String>,
    /// Whether something is not settled for them yet. Never which factory,
    /// nor how many.
    pub(crate) asking: bool,
}

impl Default for Readable {
    /// None of them, and nothing to find out.
    fn default() -> Readable {
        Readable {
            only: Some(BTreeSet::new()),
            anybodys: BTreeSet::new(),
            asking: false,
        }
    }
}

/// The code host takes the person's token no more, and their sign-in has
/// ended.
#[derive(Debug)]
pub(crate) struct SignedOut;

impl Readable {
    pub(crate) fn all() -> Readable {
        Readable {
            only: None,
            anybodys: BTreeSet::new(),
            asking: false,
        }
    }

    /// Whether nothing is left out for anybody.
    pub(crate) fn whole(&self) -> bool {
        self.only.is_none()
    }

    pub(crate) fn has(&self, f: &str) -> bool {
        self.only.as_ref().is_none_or(|only| only.contains(f))
    }

    /// Whether `f` is there for them as for anybody alone.
    pub(crate) fn as_anybody(&self, f: &str) -> bool {
        self.anybodys.contains(f)
    }

    /// Whether they have some, and each as anybody does.
    pub(crate) fn all_as_anybody(&self) -> bool {
        let only = self.only.as_ref();
        only.is_some_and(|only| !only.is_empty() && *only == self.anybodys)
    }

    /// The code host says that they may read `f`.
    fn has_a_right(&mut self, f: String) {
        self.anybodys.remove(&f);
        self.add(f);
    }

    fn add(&mut self, f: String) {
        if let Some(only) = &mut self.only {
            only.insert(f);
        }
    }

    /// The set in one word and a mark, which change when it does. The mark is
    /// made of the names it holds and of the word, with a key of this run, so
    /// it says nothing of a factory that is not in it.
    pub(crate) fn mark(&self) -> String {
        static KEY: OnceLock<String> = OnceLock::new();
        let key = KEY.get_or_init(|| {
            settings::secrets::random_id().expect("the system hands out random words")
        });
        let word = if self.asking { "waiting" } else { "whole" };
        let mut hash = Sha256::new();
        // No name has a line's end in it.
        for part in [key.as_str(), word]
            .into_iter()
            .chain(self.only.iter().flatten().map(String::as_str))
        {
            hash.update(part);
            hash.update(b"\n");
        }
        for name in &self.anybodys {
            hash.update(b"anybody's ");
            hash.update(name);
            hash.update(b"\n");
        }
        let digits: String = hash.finalize()[..8]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("{word} {digits}")
    }
}

#[cfg(test)]
impl Readable {
    pub(crate) fn of(names: &[&str], asking: bool) -> Readable {
        Readable {
            only: Some(names.iter().map(|n| (*n).to_owned()).collect()),
            anybodys: BTreeSet::new(),
            asking,
        }
    }
}

/// Whom a page is drawn for: their login and the number of their account, or
/// None for nobody signed in, and
/// what they may read.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reader {
    pub(crate) login: Option<String>,
    /// The number of their account, where it is known.
    pub(crate) account: Option<String>,
    pub(crate) may: Readable,
}

impl Reader {
    /// `person`, or anybody where it is None, who may read `may`.
    pub(super) fn of(person: Option<&auth::Person>, may: Readable) -> Reader {
        let account = person.map(|p| p.account().to_owned());
        Reader {
            login: person.map(|p| p.login.clone()),
            account: account.filter(|number| !number.is_empty()),
            may,
        }
    }
}

type Asked = Vec<(String, watch::Receiver<Option<Reads>>)>;

impl App {
    /// What `person`, or anybody where it is None, may read. The factories are
    /// asked about side by side, and what is not known after [`WAIT`] is left
    /// out and said to be missing.
    pub(crate) async fn readable(
        self: &Arc<Self>,
        person: Option<&auth::Person>,
    ) -> Result<Readable, SignedOut> {
        let (mut may, asked) = self.look(person);
        let until = Instant::now() + WAIT;
        for (f, mut answer) in asked {
            let said = tokio::time::timeout_at(until, answer.wait_for(Option::is_some)).await;
            match said.ok().and_then(Result::ok).and_then(|said| *said) {
                Some(Reads::Yes) => may.has_a_right(f),
                Some(Reads::SignedOut) => return Err(SignedOut),
                // What anybody reads waits for no word.
                _ if may.as_anybody(&f) => {}
                Some(Reads::No | Reads::NoFactory | Reads::Shut) => {}
                Some(Reads::Unsure) | None => may.asking = true,
            }
        }
        Ok(may)
    }

    /// The same as it is known now, for a stream that looks each second.
    pub(crate) fn readable_now(self: &Arc<Self>, person: Option<&auth::Person>) -> Readable {
        let (mut may, asked) = self.look(person);
        for (f, answer) in asked {
            match *answer.borrow() {
                Some(Reads::Yes) => may.has_a_right(f),
                Some(Reads::SignedOut) => may.asking = true,
                _ if may.as_anybody(&f) => {}
                Some(Reads::No | Reads::NoFactory | Reads::Shut) => {}
                Some(Reads::Unsure) | None => may.asking = true,
            }
        }
        may
    }

    /// What is known now, and the questions about the rest.
    fn look(self: &Arc<Self>, person: Option<&auth::Person>) -> (Readable, Asked) {
        let mut may = Readable::default();
        let mut asked = Vec::new();
        let known = lock(&self.board.known).clone();
        for f in known.factories {
            if !known.repos.contains_key(&f) {
                // One without a chat follows its own list of people.
                if person.is_some_and(|p| self.shows_labeller(&f, &p.login)) {
                    may.add(f);
                }
                continue;
            }
            let open = self.open_to_anyone(&f);
            if open {
                may.add(f.clone());
            }
            let Some(person) = person else {
                if open {
                    continue;
                }
                may.asking |= self.public_word_to_come(&f);
                continue;
            };
            let word = self.word(person, &f);
            if open && !word.is_some_and(|(_, may)| may) {
                may.anybodys.insert(f.clone());
            }
            if word.is_none_or(|(at, _)| now() - at >= AGAIN) {
                let answer = self.asking_of(person, &f, AGAIN);
                if word.is_none() {
                    asked.push((f, answer));
                    continue;
                }
            }
            if word.is_some_and(|(_, may)| may) {
                may.add(f);
            }
        }
        (may, asked)
    }

    /// The word kept on the sign-in of `person` and `f`, and when it was asked
    /// for: this is what a set is made of.
    pub(super) fn word(&self, person: &auth::Person, f: &str) -> Option<(i64, bool)> {
        let word = self.obeya_kept.may_read(f, person.key());
        word.filter(|(at, _)| ticket_acts::within(*at, now(), KEEP))
    }

    /// Whether there is no sign-in: the workshop's own pages show everything
    /// to whoever reaches them. The program's socket goes by [`App::readable`]
    /// alone.
    pub(super) fn open_to_all(&self) -> bool {
        self.auth.get().is_none()
    }

    /// `person` as the pages are drawn for them. One whose token is refused is
    /// nobody from here on.
    pub(super) async fn reader(self: &Arc<Self>, person: Option<auth::Person>) -> Reader {
        if self.open_to_all() {
            let may = Readable::all();
            return Reader::of(None, may);
        }
        // Nobody's bar names no factory.
        let Some(person) = person else {
            return Reader::default();
        };
        match self.readable(Some(&person)).await {
            Ok(may) => Reader::of(Some(&person), may),
            Err(SignedOut) => Reader::default(),
        }
    }
}
