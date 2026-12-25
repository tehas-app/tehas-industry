//! What a person may read of the pages that show every factory: the landing
//! page, its usage file and the chat's list. Each draws from a copy that
//! holds the factories the person may read and no other, made here before
//! anything is drawn.
//!
//! A public repository is read by the word [`public_word`] keeps, any other
//! by the person's right as [`App::reads`] says it, and a factory without a
//! chat by its labellers. A right that is not known yet is asked in a task
//! of its own, which goes on when the page has waited [`WAIT`] for it. What
//! could not be found out is kept for [`UNSURE`], apart from every yes and
//! no.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use serde::Serialize;
use tokio::time::Instant;

use super::*;
use workshop_sync::ActivityKept;

/// How long a page waits for the rights it asks for, all of them together.
const WAIT: Duration = Duration::from_secs(2);
/// How long "not found out" is kept before it is asked again.
const UNSURE: Duration = Duration::from_secs(30);

/// What a page that waited beside a question without an end is told.
const NO_ANSWER: &str = "The code host gave no answer in time. Try again in a moment.";

/// What the landing page says while a right is not known. It never says of
/// which factory, or of how many.
pub(super) const ASKING: &str = "Industry is still finding out which factories you may read. \
                                 Load the page again in a moment to see what is missing.";

/// What the landing page says of the factories it is drawn for: whether
/// something of the person's rights is not known yet, or else whether there
/// are factories and the person may read none of them.
pub(super) fn said(asking: bool, none: bool) -> String {
    match (asking, none) {
        (true, _) => {
            format!("<p class=\"lede\" id=\"asking\" role=\"status\">{ASKING}</p>\n")
        }
        (_, true) => "<p class=\"lede\">No factory here that you may read.</p>\n".to_owned(),
        _ => String::new(),
    }
}

/// A factory and the key of a sign-in.
type Key = (String, String);

/// A question that gave no yes and no no: when it ended, and its answer.
struct Unsure {
    at: Instant,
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

    /// Keeps how a question ended: a yes or a no ends what was not known.
    pub(super) fn ended(
        &self,
        f: &str,
        person: &auth::Person,
        got: Result<(), &ticket_acts::Reply>,
    ) {
        let mut kept = lock(&self.unsure);
        kept.retain(|_, u| u.at.elapsed() < UNSURE);
        match got {
            Err(r) if !r.signed_out => {
                let u = Unsure {
                    at: Instant::now(),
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
    /// its time.
    pub(super) fn ran_out(&self, f: &str, person: &auth::Person) {
        let late = ticket_acts::Reply {
            status: StatusCode::GATEWAY_TIMEOUT.as_u16(),
            body: json!(problem_body(StatusCode::GATEWAY_TIMEOUT, NO_ANSWER, &())),
            signed_out: false,
        };
        self.ended(f, person, Err(&late));
    }
}

fn key(f: &str, person: &auth::Person) -> Key {
    (f.to_owned(), person.key().to_owned())
}

/// What `/usage.json` answers.
#[derive(Serialize)]
pub(super) struct UsagePage {
    #[serde(flatten)]
    pub(super) read: Option<UsageAnswer>,
    pub(super) age_seconds: Option<i64>,
    pub(super) panel: String,
}

/// What it says of the gate's answer, once there is one.
#[derive(Serialize)]
pub(super) struct UsageAnswer {
    pub(super) at: String,
    pub(super) live_at: Option<String>,
    pub(super) behind_bytes: u64,
    pub(super) unreadable: u64,
}

/// The answer to one question.
enum Word {
    Yes,
    No,
    /// Not found out: it is asked again later.
    Open,
}

/// The word a question stands for that gave no yes and no no. The code host
/// lets the person read nothing, the repository has no name, or nothing
/// reaches it: asking again tells no more. Anything else is not found out.
fn word_of(kept: Option<ticket_acts::Reply>) -> Word {
    match kept.map(|r| r.status) {
        Some(403 | 404 | 503) => Word::No,
        _ => Word::Open,
    }
}

/// The factories a person may read, as far as it is known now.
pub(crate) struct Readable {
    /// None: every factory, in a workshop without a sign-in.
    only: Option<BTreeSet<String>>,
    /// Whether something is not settled for the person yet. Never which
    /// factory, nor how many.
    pub(super) asking: bool,
}

impl Readable {
    pub(crate) fn all() -> Readable {
        Readable {
            only: None,
            asking: false,
        }
    }

    /// Whether nothing is left out for anybody.
    pub(super) fn whole(&self) -> bool {
        self.only.is_none()
    }

    pub(super) fn has(&self, f: &str) -> bool {
        self.only.as_ref().is_none_or(|only| only.contains(f))
    }

    /// `known` with the factories the person may read alone. The endpoints
    /// are of no factory.
    pub(super) fn known(&self, mut known: Known) -> Known {
        known.factories.retain(|f| self.has(f));
        known.repos.retain(|f, _| self.has(f));
        known
    }

    /// `status` with what is of a factory the person may read, or of none.
    /// A pool or an annex that is left with no factory goes; so does an
    /// empty pool once anything is left out, since it would tell the two
    /// apart.
    pub(super) fn status(&self, mut status: Status) -> Status {
        if self.only.is_none() {
            return status;
        }
        let mut whole = true;
        for p in &mut status.pools {
            let all = p.factories.len();
            p.factories.retain(|f| self.has(&f.name));
            whole &= p.factories.len() == all;
        }
        for a in &mut status.annexes {
            let all = a.factories.len();
            a.factories.retain(|f| self.has(f));
            whole &= a.factories.len() == all;
        }
        if !whole {
            status.pools.retain(|p| !p.factories.is_empty());
            status.annexes.retain(|a| !a.factories.is_empty());
        }
        let of = |f: &Option<String>| f.as_ref().is_none_or(|f| self.has(f));
        status.liveness.retain(|p| of(&p.factory));
        status.alerts.retain(|a| of(&a.factory));
        status.lines.retain(|l| self.has(&l.factory));
        status.events.clear();
        status
    }

    /// The acts of the factories the person may read, before the newest are
    /// picked.
    pub(super) fn activity(&self, kept: &ActivityKept) -> ActivityKept {
        let mut kept = kept.clone();
        if let Some((acts, _)) = &mut kept.last {
            acts.retain(|a| self.has(&a.factory));
        }
        kept
    }
}

impl App {
    /// The factories `person` may read. It waits [`WAIT`] at the most for
    /// the rights that are not known, and answers with what it has then.
    pub(crate) async fn readable(self: &Arc<Self>, person: Option<auth::Person>) -> Readable {
        if self.auth.get().is_none() {
            return Readable::all();
        }
        let known = lock(&self.board.known).clone();
        let mut only = BTreeSet::new();
        let mut asked = Vec::new();
        for f in known.factories {
            if !known.repos.contains_key(&f) {
                if person
                    .as_ref()
                    .is_some_and(|p| self.shows_labeller(&f, &p.login))
                {
                    only.insert(f);
                }
            } else if self.open_to_anyone(&f) {
                only.insert(f);
            } else if let Some(p) = &person {
                let (app, p, of) = (Arc::clone(self), p.clone(), f.clone());
                asked.push((f, tokio::spawn(async move { app.word(&of, &p).await })));
            }
        }
        let until = Instant::now() + WAIT;
        let mut asking = false;
        for (f, word) in asked {
            match tokio::time::timeout_at(until, word).await {
                Ok(Ok(Word::Yes)) => {
                    only.insert(f);
                }
                Ok(Ok(Word::No)) => {}
                Ok(Ok(Word::Open) | Err(_)) | Err(_) => asking = true,
            }
        }
        Readable {
            only: Some(only),
            asking,
        }
    }

    /// Whether `person` may read `f`, from what is kept or by asking.
    async fn word(self: &Arc<Self>, f: &str, person: &auth::Person) -> Word {
        if let Some(kept) = self.rights.unsure(f, person, UNSURE) {
            return word_of(Some(kept));
        }
        match self.reads(Some(person), f, None).await {
            Reads::Yes => Word::Yes,
            Reads::No => Word::No,
            Reads::SignedOut => Word::Open,
            Reads::Unsure => word_of(self.rights.unsure(f, person, UNSURE)),
        }
    }
}
