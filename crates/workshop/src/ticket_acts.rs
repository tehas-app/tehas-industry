//! What Obeya asks the workshop to do on a person's behalf: who they are to
//! a repository, file an issue, withdraw it, change it, add a point to it.
//!
//! A person's writes go through tehas's ports on the factory's site as the
//! person (`Actor::Person`), with their own token, so GitHub shows the work
//! as theirs (I4 slice 20b). The reads go as the factory's App, which may
//! read any collaborator's: what a person is to the repository, their
//! standing, the ticket as the board reads it, and a person's own filings.
//! The host refuses those reads to a person's handle, so they never go the
//! person's way; each runs only after `standing` has said, as the person,
//! that they may read the repository. The workshop keeps no ticket state
//! yet, so the state is read from the ticket's marks, its comments and its
//! history each time it matters. No token is put in a URL, a log line or a
//! reply.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use port_site::{callers, entry, pass};
use queue::ticket::{self, Ticket};
use serde_json::{Value, json};
use site::param;
use tehas_ports::{
    ALL_MAX, Account, AccountId, AccountKind, Actor, At, Body, Bound, CloseReason, Comment,
    Happened, Item, MarkerEdit, NewTicket, Outcome, PersonKey, Priority, Realm, Revision, Scope,
    Sent, Site, Standing as Rank, Step, Unread, WorkItem,
};
use workshop_sync::ticket_chat;

use crate::web::ticket_port::{self, Pressed};
use crate::web::whose;
use workshop_auth::{Person, Served};
use workshop_sync::open_work::{Speaker, outcome_clause, split_repo};
use workshop_sync::{Filed, Store};

/// The line a filed issue's body starts with. Obeya's filings carry the
/// line 2.0's ticket wizard wrote, unchanged, so the issues filed before
/// and after 2.1 read alike.
pub const SHAPED: &str = "Shaped with the ticket wizard.";
/// A filing pressed again while GitHub may still be making the first one.
pub const PRESS_WAITS: &str = "Wait a few minutes, then press File again.";
/// How long what GitHub said of a person and a repository is kept, in seconds.
pub(crate) const KEEP: i64 = 5 * 60;
/// How long the last answer about a person counts for an open stream while
/// it cannot be read again, in seconds. No answer is kept longer.
pub(crate) const CANNOT_TELL: i64 = 15 * 60;
/// Whether what was asked at `at` is less than `secs` old. A time ahead of
/// `now` counts as too old: the clock was set back, and nobody knows its age.
pub(crate) fn within(at: i64, now: i64, secs: i64) -> bool {
    (0..secs).contains(&(now - at))
}
/// The deadline of a read that a page or its stream waits for, in seconds.
pub(crate) const LIMIT: i64 = 28;
/// How long a press with no answer is taken to be still under way, in
/// seconds. Past it, a press GitHub shows no issue for is taken as lost.
const PRESS_LOST: i64 = 300;
const TITLE_MAX: usize = 256;
const BODY_MAX: usize = 60_000;
/// How far back a press whose time is not known is looked for, in seconds: a
/// page holds a draft no longer than some days.
const PRESS_LOOK_BACK: i64 = 7 * 24 * 60 * 60;
/// The most issues of one person since a lost press that are looked
/// through for it. More is a failure to read, never a short list.
const FILED_MAX: u32 = 100;
/// A filing whose last press cannot be looked for: the person filed more than
/// [`FILED_MAX`] since.
const TOO_MANY_TO_LOOK: &str = "This draft may be filed already, and you filed too many tickets \
     since to look for it here. Look for it in your tickets. If it is not there, file it from a \
     new draft.";
/// Who a person's standing on a repository is read as: the factory's App,
/// for reading. GitHub tells a collaborator's permission only to one who
/// may push, so the person's own token would not do for a reader.
const READER: Actor = Actor::Ours(Scope::Read);

/// An answer: a status and a JSON body, and whether GitHub no longer took
/// the person's sign-in, which ends their sessions. The routes read that
/// from here, never from the status.
#[derive(Clone)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
    pub signed_out: bool,
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Reply")
            .field("status", &self.status)
            .field("body", &self.body)
            .field("signed_out", &self.signed_out)
            .finish()
    }
}

/// What a `who` route with a `factory` answers of a person and a
/// repository, typed (IND-G4a, tehas-obeya#329): the fields [`who`]
/// writes, as plain Rust types. The loose [`Reply::body`] stays the
/// answer: the route still writes these bytes with `json!`, and
/// [`Reply::who`] reads beside it. A field an answer gains later, as
/// the Obeya route's `allowed`, is no field here: a reader that does not
/// know one ignores it (contract, "Readers").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Who {
    /// The person's account. Never empty, as [`who`] answers it.
    pub login: String,
    pub can_read: bool,
    pub can_file: bool,
    /// One of the two words of [`wire::Visibility`].
    pub visibility: wire::Visibility,
    /// The issue the route was asked about. [`who`] writes it with the
    /// two below it, for a `number`, and never one alone.
    pub number: Option<u64>,
    pub may_withdraw: Option<bool>,
    pub may_change: Option<bool>,
}

/// The issue [`file`] opened: its number and its address, as [`filed`]
/// answers them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub number: u64,
    pub url: String,
}

/// The answer of a [`withdraw`] that closed an issue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Withdrawn {
    pub number: u64,
    pub closed: bool,
}

/// The answer of a [`change`]: whether anything changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub number: u64,
    pub changed: bool,
}

/// The answer of an [`append`] that added a point: the route answers `ok`
/// true, and never otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Appended {
    pub ok: bool,
    pub url: String,
}

impl Reply {
    /// The person's account, which both `who` answers carry. [`None`] for
    /// a body that carries none. The four fields of the standing read
    /// beside it with [`Reply::who`].
    pub fn login(&self) -> Option<String> {
        Some(
            self.body["login"]
                .as_str()
                .filter(|l| !l.is_empty())?
                .to_owned(),
        )
    }

    /// The standing the `who` route answered, typed. [`None`] for a body
    /// that is not one [`who`] answers with a `factory`: a standing field
    /// missing or of another shape than the route writes, or the three of
    /// a `number` not written together. The loose `body` is what the route
    /// answered, byte for byte.
    pub fn who(&self) -> Option<Who> {
        let b = &self.body;
        let opt_bool = |k: &str| match &b[k] {
            Value::Null => Some(None),
            Value::Bool(x) => Some(Some(*x)),
            _ => None,
        };
        let (number, may_withdraw, may_change) = (
            match &b["number"] {
                Value::Null => None,
                Value::Number(n) => Some(n.as_u64()?),
                _ => return None,
            },
            opt_bool("may_withdraw")?,
            opt_bool("may_change")?,
        );
        // [`who`] writes the three together, or none.
        if number.is_some() != (may_withdraw.is_some() && may_change.is_some()) {
            return None;
        }
        Some(Who {
            login: b["login"].as_str().filter(|l| !l.is_empty())?.to_owned(),
            can_read: b["can_read"].as_bool()?,
            can_file: b["can_file"].as_bool()?,
            visibility: wire::Visibility::of(b["visibility"].as_str()?)?,
            number,
            may_withdraw,
            may_change,
        })
    }

    /// The answer of a press that filed an issue, typed. [`None`] when a
    /// field is missing or of another shape than [`filed`] writes, as the
    /// press's own reads refuse such an answer too.
    pub fn filed(&self) -> Option<Opened> {
        let b = &self.body;
        Some(Opened {
            number: b["number"].as_u64().filter(|n| *n > 0)?,
            url: b["url"].as_str()?.to_owned(),
        })
    }

    /// The answer of a press that withdrew an issue, typed.
    pub fn withdrawn(&self) -> Option<Withdrawn> {
        let b = &self.body;
        Some(Withdrawn {
            number: b["number"].as_u64().filter(|n| *n > 0)?,
            closed: b["closed"].as_bool()?,
        })
    }

    /// The answer of a press that changed an issue, typed.
    pub fn changed(&self) -> Option<Changed> {
        let b = &self.body;
        Some(Changed {
            number: b["number"].as_u64().filter(|n| *n > 0)?,
            changed: b["changed"].as_bool()?,
        })
    }

    /// The answer of an append that added the point, typed: `ok` true and
    /// the issue's address, as [`append`] answers them.
    pub fn appended(&self) -> Option<Appended> {
        let b = &self.body;
        if b["ok"].as_bool() != Some(true) {
            return None;
        }
        Some(Appended {
            ok: true,
            url: b["url"].as_str()?.to_owned(),
        })
    }

    /// The sentence a refusal carries, its problem's title as [`fail`]
    /// writes it (#2093).
    pub fn error(&self) -> Option<&str> {
        self.body["title"].as_str()
    }
}

fn ok(body: Value) -> Reply {
    Reply {
        status: 200,
        body,
        signed_out: false,
    }
}

/// A refusal of `status` that says `why`, in the one error shape (#2093).
fn fail(status: u16, why: &str) -> Reply {
    let code = hyper::StatusCode::from_u16(status).unwrap_or(hyper::StatusCode::BAD_GATEWAY);
    Reply {
        status,
        body: json!(crate::web::problem_body(code, why, &())),
        signed_out: false,
    }
}

/// What a person may do with a repository, as GitHub told the App.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Standing {
    can_read: bool,
    can_file: bool,
    private: bool,
    /// Triage standing or above: may close issues that are not theirs.
    triage: bool,
    /// The person's account, where they may read the repository.
    id: Option<AccountId>,
}

/// The question about a person and a repository that began last among those the
/// code host has answered. A question without an answer is none of them.
struct Answered {
    began: u64,
    at: i64,
    /// What it was refused with, where no word on the person came of it.
    refused: Option<Reply>,
}

/// What the workshop keeps between requests.
#[derive(Default)]
pub struct Kept {
    /// By factory and the key of the person's sign-in.
    who: Mutex<HashMap<(String, String), (i64, Standing)>>,
    /// How many questions about a person were begun: the place of the next.
    begun: AtomicU64,
    /// Of each of those, the one that began last among the answered. Locked
    /// while `who` is.
    answered: Mutex<HashMap<(String, String), Answered>>,
    /// Held from reading the filed draft to writing it, so two calls with
    /// one draft file one issue.
    filing: tokio::sync::Mutex<()>,
    /// Held from reading a ticket's text to writing it back with a point
    /// added, so two points pressed at once do not both start from the
    /// same text and the second write drop the first.
    adding: tokio::sync::Mutex<()>,
}

impl Kept {
    /// When the code host said last whether the person of the sign-in `key`
    /// may read the repository of `factory`, in seconds since the epoch, and
    /// what it said. It may be older than [`KEEP`].
    pub(crate) fn may_read(&self, factory: &str, key: &str) -> Option<(i64, bool)> {
        let key = (factory.to_owned(), key.to_owned());
        let who = self.who.lock().unwrap_or_else(|e| e.into_inner());
        who.get(&key).map(|(at, s)| (*at, s.can_read))
    }

    /// The code host has just said that the person of `key` may read.
    #[cfg(test)]
    pub(crate) fn let_in(&self, factory: &str, key: &str) {
        let may = Standing {
            can_read: true,
            can_file: false,
            private: true,
            triage: false,
            id: None,
        };
        let of = (factory.to_owned(), key.to_owned());
        self.who.lock().unwrap().insert(of, (net::now(), may));
    }

    /// Everything the code host said is `secs` older.
    pub(crate) fn age(&self, secs: i64) {
        let mut who = self.who.lock().unwrap_or_else(|e| e.into_inner());
        who.values_mut().for_each(|(at, _)| *at -= secs);
    }

    /// The code host has just said of everybody whether they may read.
    #[cfg(test)]
    pub(crate) fn answered(&self, may: bool) {
        for (at, s) in self.who.lock().unwrap().values_mut() {
            (*at, s.can_read) = (net::now(), may);
        }
    }
}

/// What a request is served with.
pub struct Env<'a> {
    pub kept: &'a Kept,
    pub store: &'a Store,
    pub board: &'a workshop_sync::Board,
    /// Each factory's repository, `owner/name`.
    pub repos: &'a BTreeMap<String, String>,
    /// Each factory's site on tehas's ports: every call for a person goes
    /// through it. None, or a factory without one: nothing reaches GitHub
    /// for it.
    pub sites: Option<&'a BTreeMap<String, Arc<dyn Site>>>,
    pub access: &'a dyn Served,
    pub now: i64,
}

/// Whether the person may close the issue: they filed it, or GitHub lets
/// them triage. Pure, so the rule has its own test.
pub fn may_close(is_author: bool, triage: bool) -> bool {
    is_author || triage
}

/// Whether `person` filed the ticket of `author`: the same account of the code
/// host by its number, which stays when its login changes. An author whose
/// number is not known is nobody, as a deleted account is, and an App is no
/// person.
fn filed_by(author: Option<&Account>, person: &Person) -> bool {
    let number = author
        .filter(|a| a.realm == Realm::CodeHost)
        .filter(|a| !matches!(a.kind, AccountKind::Ours | AccountKind::Bot))
        .and_then(|a| a.id.as_ref());
    number.is_some_and(|n| !n.as_str().is_empty() && n.as_str() == person.account())
}

/// A reason in one line, or the plain sentence that says why not.
pub fn reason_of(raw: &str) -> Result<String, String> {
    let one: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > ticket::REASON_MAX {
        return Err(format!(
            "the reason is longer than {} characters",
            ticket::REASON_MAX
        ));
    }
    Ok(if one.is_empty() {
        "no reason given".to_owned()
    } else {
        one
    })
}

/// A title is one line of 1 to [`TITLE_MAX`] characters with no control
/// characters, `\r` and tabs included.
fn title_ok(title: &str) -> bool {
    !title.is_empty() && title.chars().count() <= TITLE_MAX && !title.chars().any(char::is_control)
}

/// A draft id is a name: letters, digits, `-` and `_`.
fn is_draft(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What a person walks back on a ticket of theirs: withdraw it, or change
/// its title and text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Walk {
    Withdraw,
    Change,
}

/// A withdraw or a change, the factory and the number in `body`, with the
/// checks of the body. Both are presses as the person, each with the
/// session's own key.
pub async fn walk(env: &Env<'_>, which: Walk, body: &[u8], person: &Person) -> Reply {
    match (which, parse(body)) {
        (_, Err(r)) => r,
        (Walk::Withdraw, Ok(v)) => withdraw(env, &v, person).await,
        (Walk::Change, Ok(v)) => change(env, &v, person).await,
    }
}

fn parse(body: &[u8]) -> Result<Value, Reply> {
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| fail(400, "the body is not a JSON object"))
}

/// The repository of a factory the program is on for. The workshop's read
/// gate asks it too (#2943), so the rule of a nameable repository stays
/// here alone.
pub(crate) fn repo_of<'a>(env: &'a Env<'_>, factory: &str) -> Result<&'a str, Reply> {
    if !env.access.serves(factory) {
        return Err(fail(404, env.access.not_on()));
    }
    env.repos
        .get(factory)
        .map(String::as_str)
        .filter(|r| split_repo(r).is_ok())
        .ok_or_else(|| fail(404, env.access.not_on()))
}

/// The factory's site, through which every call for it goes. The read
/// gate asks it for the same reason as [`repo_of`].
pub(crate) fn site_of(env: &Env<'_>, factory: &str) -> Result<Arc<dyn Site>, Reply> {
    env.sites
        .and_then(|s| s.get(factory))
        .cloned()
        .ok_or_else(|| {
            fail(
                503,
                &format!(
                    "the workshop does not reach {} for this factory",
                    entry::label()
                ),
            )
        })
}

/// What a person is told whose account the code host does not find.
fn no_account() -> String {
    let adapter = entry::label();
    format!("{adapter} finds no account for your sign-in")
}

/// The key of the person's session, which the sites act for them by. The
/// workshop's lender knows the session by it and lends its token for the
/// pass alone; a key of no session answers signed out with nothing sent.
fn hold(person: &Person) -> PersonKey {
    PersonKey::new(person.key().to_owned())
}

/// The person as the sites act for them.
fn person_actor(person: &Person) -> Actor {
    Actor::Person(hold(person))
}

/// The answer of a call for a person whose sign-in the code host takes no more.
pub(crate) fn signed_out() -> Reply {
    refused(&Outcome::SignedOut, "")
}

/// What an outcome of a call `what` means to the person, in a plain
/// sentence and never GitHub's words. A sign-in GitHub no longer takes ends
/// their sessions.
fn refused(o: &Outcome, what: &str) -> Reply {
    let adapter = entry::label();
    match o {
        Outcome::SignedOut => Reply {
            signed_out: true,
            ..fail(
                401,
                &format!("{adapter} does not accept your sign-in. Sign in again."),
            )
        },
        Outcome::Forbidden => fail(403, &format!("{adapter} does not let you {what}")),
        Outcome::NotFound => fail(
            404,
            &format!("{adapter} cannot find what you asked to {what}"),
        ),
        Outcome::Conflict(_) => fail(
            409,
            &format!("the issue changed meanwhile, so it was not asked to {what}. Look again."),
        ),
        Outcome::Refused(_) => fail(422, &format!("{adapter} would not {what}")),
        o => not_known(o, what),
    }
}

/// [`refused`] of a call with the App's own credential. A credential that is
/// refused says nothing of the person: the answer is not known, and their
/// sign-in stays.
fn unread(o: &Outcome, what: &str) -> Reply {
    match o {
        Outcome::SignedOut | Outcome::Forbidden => not_known(o, what),
        o => not_read(o, what),
    }
}

/// [`refused`] of a read. Nothing was to change, so a conflict tells nothing: a
/// page takes a 409 at a read as somebody else's sign-in and loads anew.
fn not_read(o: &Outcome, what: &str) -> Reply {
    match o {
        Outcome::Conflict(_) => not_known(o, what),
        o => refused(o, what),
    }
}

fn not_known(o: &Outcome, what: &str) -> Reply {
    fail(
        502,
        &format!(
            "{} was asked to {what}: {}",
            entry::label(),
            outcome_clause(o, Speaker::Operator)
        ),
    )
}

/// What GitHub says the person may do with the repository, kept five
/// minutes for this sign-in alone: the repository's facts and the person's
/// account as the person, then their standing as the App. A repository
/// GitHub hides from them is one they may not read, and private. When it refuses the person, what it
/// said before of them is forgotten. The read ends within [`LIMIT`].
async fn standing(env: &Env<'_>, person: &Person, factory: &str) -> Result<Standing, Reply> {
    standing_within(env, person, factory, KEEP).await
}

/// The word on the person and `factory` while it is not `old` seconds old yet.
fn kept_standing(env: &Env<'_>, person: &Person, factory: &str, old: i64) -> Option<Standing> {
    let key = (factory.to_owned(), person.key().to_owned());
    let who = env.kept.who.lock().unwrap_or_else(|e| e.into_inner());
    let (at, s) = who.get(&key)?;
    within(*at, net::now(), old).then(|| s.clone())
}

/// [`standing`], by a word that is not `old` seconds old yet or else as the
/// code host says it now.
async fn standing_within(
    env: &Env<'_>,
    person: &Person,
    factory: &str,
    old: i64,
) -> Result<Standing, Reply> {
    let key = (factory.to_owned(), person.key().to_owned());
    if let Some(s) = kept_standing(env, person, factory, old) {
        return Ok(s);
    }
    let site = site_of(env, factory)?;
    let me = person_actor(person);
    let (view, until) = (Arc::clone(&site), At::new(env.now + LIMIT));
    let began = env.kept.begun.fetch_add(1, Ordering::Relaxed);
    let got = pass::blocking(&site, callers::WORKSHOP_PERSON, move |h| {
        // Made in here: the view may wait for a place at the adapter.
        let site = view.until(until);
        let facts = site.code_host(&me, h.caller()).and_then(|mut c| c.facts());
        let facts = match facts {
            Ok(f) => f,
            Err(Outcome::NotFound) => return Ok(Ok(None)),
            Err(Outcome::Forbidden) => return Ok(Err(Outcome::Forbidden)),
            Err(o) => return Err(o),
        };
        let account = match site.identity(&me, h.caller()).and_then(|mut i| i.me()) {
            Err(Outcome::Forbidden) => return Ok(Err(Outcome::Forbidden)),
            a => a?,
        };
        let id = account.id.ok_or(Outcome::Unread(Unread::Malformed))?;
        let reader = site.identity(&READER, h.caller());
        let rank = reader.and_then(|mut i| i.standing(&id));
        Ok(Ok(Some((facts, id, rank))))
    })
    .await;
    let mut who = env.kept.who.lock().unwrap_or_else(|e| e.into_inner());
    let mut answered = env.kept.answered.lock().unwrap_or_else(|e| e.into_inner());
    // An answer that comes late no longer replaces a newer one.
    if got.is_ok()
        && let Some(newer) = answered.get(&key).filter(|newer| newer.began > began)
    {
        if let Some(refused) = &newer.refused {
            return Err(refused.clone());
        }
        if let Some((_, s)) = who.get(&key) {
            return Ok(s.clone());
        }
    }
    // The clock is read under the lock: others were answered during the wait.
    let swept = net::now();
    let mut answers = |refused| {
        answered.retain(|_, a| within(a.at, swept, CANNOT_TELL));
        let at = swept;
        answered.insert(key.clone(), Answered { began, at, refused });
    };
    if let Ok(Err(o)) = &got {
        who.remove(&key);
        let refused = not_read(o, "read the repository");
        answers(Some(refused.clone()));
        return Err(refused);
    }
    let got = got.and_then(|own| own);
    let s = match got {
        Ok(Some((facts, id, rank))) => Standing {
            can_read: true,
            can_file: facts.tracker_on && !facts.archived,
            private: !facts.public,
            triage: match rank {
                Ok(rank) => rank >= Rank::Triage,
                Err(Outcome::NotFound) => false,
                Err(o) => return Err(unread(&o, "read the repository")),
            },
            id: Some(id),
        },
        Ok(None) => Standing {
            can_read: false,
            can_file: false,
            private: true,
            triage: false,
            id: None,
        },
        // The repository is there: it is the account that is not.
        Err(Outcome::NotFound) => return Err(fail(404, &no_account())),
        Err(o) => return Err(not_read(&o, "read the repository")),
    };
    answers(None);
    who.retain(|_, (at, _)| within(*at, swept, CANNOT_TELL));
    who.insert(key, (env.now, s.clone()));
    Ok(s)
}

/// What a walk back needs of an issue to decide.
struct Seen {
    open: bool,
    author: Option<Account>,
    title: String,
    /// The issue's text, without our markers: an edit keeps them.
    body: String,
    /// The issue's address, as the tracker gives it.
    url: String,
    /// What the text was when read: an edit writes only if it still is.
    revision: Revision,
    ticket: Ticket,
    has_pr: bool,
    cycle_started: bool,
    /// The author and body of each comment made since the last close.
    comments: Vec<(Option<Account>, String)>,
}

/// Reads the ticket as the App, as the board reads it, once `standing`
/// has said the person may read the repository: the host refuses the
/// board, the what-is and the filings to a person's own handle, so these
/// reads never go that way. Builds the state as 1.x did from the issue
/// and its timeline: its marks, and the live hold of its comments against
/// the newest `tehas:ready`.
async fn seen(env: &Env<'_>, factory: &str, n: u64) -> Result<Seen, Reply> {
    let site = site_of(env, factory)?;
    let item = match ticket_port::work_item(&site, n).await {
        Ok(Some(mut item)) => {
            env.board.settle(factory, &mut item, env.now);
            let kept = env.store.recall(factory, &mut item);
            kept.map_err(|e| fail(500, &e))?;
            item
        }
        Ok(None) | Err(Outcome::NotFound) => {
            let number = std::num::NonZeroU64::new(n).ok_or_else(|| fail(404, "no such issue"))?;
            let what = pass::blocking(&site, callers::WORKSHOP_PAGE, move |h| {
                h.tickets(&READER)?.what_is(number)
            })
            .await;
            return Err(match what {
                Ok(Item::Change(_)) => fail(404, "that is a pull request, not an issue"),
                Ok(_) | Err(Outcome::NotFound) => refused(&Outcome::NotFound, "read the issue"),
                Err(o) => unread(&o, "read the issue"),
            });
        }
        Err(o) => return Err(unread(&o, "read the issue")),
    };
    Ok(seen_of(&item))
}

/// [`Seen`] of a ticket as the board read it.
fn seen_of(item: &WorkItem) -> Seen {
    let d = &item.ticket.digest;
    let hold = workshop_sync::open_work::hold_of(item).map(|(h, _)| h);
    let now = ticket::read(&d.marks, &[], false, hold.as_ref());
    // Only an open ticket can be withdrawn, so each close in its history was
    // followed by an opening. A comment of the second of a close, or one beside
    // a close of no known time, is not known to be later.
    let closes = item.ticket.history.items.iter();
    let closes = closes.filter(|e| matches!(e.what, Happened::Closed { .. }));
    let closes: Vec<Option<At>> = closes.map(|e| e.at).collect();
    let since = |c: &Comment| closes.iter().all(|at| at.is_some_and(|at| c.created > at));
    Seen {
        open: ticket_chat::is_open(item),
        author: d.author.clone(),
        title: d.title.clone(),
        body: item.ticket.text.clone(),
        url: d.link.as_str().to_owned(),
        revision: d.revision.clone(),
        ticket: now,
        has_pr: has_pr(item),
        cycle_started: cycle_started(item),
        comments: item
            .ticket_comments()
            .items
            .iter()
            .filter(|c| since(c))
            .map(|c| (c.author.clone(), c.body.clone()))
            .collect(),
    }
}

/// A pull request closes it, in any state, or names it. More open ones
/// than the read takes count too: there is one.
fn has_pr(item: &WorkItem) -> bool {
    !item.changes.items.is_empty() || item.changes.more || !item.ticket.mentioned_by.is_empty()
}

/// A cycle's mark is on it now, or was put on it in the history read.
fn cycle_started(item: &WorkItem) -> bool {
    ticket::CYCLE
        .iter()
        .any(|l| item.ticket.digest.marks.contains(l))
        || item
            .ticket
            .history
            .items
            .iter()
            .any(|e| matches!(&e.what, Happened::Marked(m) if ticket::CYCLE.contains(m)))
}

/// Whether `person` may withdraw the issue and change it, as the ticket page
/// shows it: from the board's read of the ticket and the state the page
/// derived from it, so the page reads the ticket once. `triage` is what
/// GitHub said of the person and the repository. Pure, so the rule has its
/// own test. A press reads the issue again as the person before it acts.
pub fn walk_back(item: &WorkItem, now: &Ticket, person: &Person, triage: bool) -> (bool, bool) {
    let filed = filed_by(item.ticket.digest.author.as_ref(), person);
    if !ticket_chat::is_open(item) || !may_close(filed, triage) {
        return (false, false);
    }
    (
        ticket::may_withdraw(now, has_pr(item), cycle_started(item)),
        ticket::may_change(now),
    )
}

impl Seen {
    fn closable_by(&self, person: &Person, s: &Standing) -> bool {
        may_close(filed_by(self.author.as_ref(), person), s.triage)
    }

    fn may_withdraw(&self, person: &Person, s: &Standing) -> bool {
        self.open
            && self.closable_by(person, s)
            && ticket::may_withdraw(&self.ticket, self.has_pr, self.cycle_started)
    }

    fn may_change(&self, person: &Person, s: &Standing) -> bool {
        self.open && self.closable_by(person, s) && ticket::may_change(&self.ticket)
    }
}

fn number_of(v: &Value) -> Result<u64, Reply> {
    v["number"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or_else(|| fail(400, "the body needs the issue's number"))
}

fn text<'a>(v: &'a Value, name: &str) -> Option<&'a str> {
    v[name].as_str()
}

/// The account of `person` as `who` gives it: its id at the code host, as text,
/// and which code host that is, by the host of its web pages. The host is the
/// shipped adapter's, which no setting changes. None where one of them is not
/// known: nobody's account is empty or 0.
fn account_of(person: &Person) -> Option<(&str, &'static str)> {
    let (id, host) = (person.account(), port_site::entry::web_host());
    let known = !id.is_empty() && id != "0" && !host.is_empty();
    known.then_some((id, host))
}

/// The factory whose repository [`who`] asks the code host about for `person`:
/// None where it answers without a question.
pub(crate) fn who_asks<'a>(env: &Env<'_>, query: &'a str, person: &Person) -> Option<&'a str> {
    account_of(person)?;
    let factory = param(query, "factory").filter(|f| !f.is_empty())?;
    repo_of(env, factory).is_ok().then_some(factory)
}

/// `GET /annex/<name>/who`: the person's login and account, and with `factory`
/// what they may do there. A person whose account is not known is told to sign
/// in, with `factory` or without.
pub async fn who(env: &Env<'_>, query: &str, person: &Person) -> Reply {
    let Some((account, code_host)) = account_of(person) else {
        return fail(401, "sign in first");
    };
    let Some(factory) = param(query, "factory").filter(|f| !f.is_empty()) else {
        return ok(json!({
            "account": account,
            "code_host": code_host,
            "login": person.login,
        }));
    };
    if let Err(r) = repo_of(env, factory) {
        return r;
    }
    let s = match standing(env, person, factory).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let visibility = if s.private {
        wire::Visibility::Private
    } else {
        wire::Visibility::Public
    };
    let mut out = json!({
        "account": account,
        "code_host": code_host,
        "login": person.login,
        "can_read": s.can_read,
        "can_file": s.can_file,
        "visibility": visibility.as_str(),
    });
    if let Some(n) = param(query, "number") {
        let Some(n) = n.parse::<u64>().ok().filter(|n| *n > 0) else {
            return fail(400, "the number is not an issue's number");
        };
        let (w, c) = match may_walk_back(env, person, factory, &s, n).await {
            Ok(x) => x,
            Err(r) => return r,
        };
        out["number"] = json!(n);
        out["may_withdraw"] = json!(w);
        out["may_change"] = json!(c);
    }
    ok(out)
}

/// Whether the person may triage `factory`'s repository, for [`walk_back`]
/// on the ticket page: None when they may not read it. What GitHub says of
/// the person is kept for [`KEEP`]. It needs no read of the issue, so the
/// page reads it alongside the issue.
pub async fn triage(env: &Env<'_>, person: &Person, factory: &str) -> Result<Option<bool>, Reply> {
    triage_within(env, person, factory, KEEP).await
}

/// What [`triage`] says by the kept word alone, without a question.
pub(crate) fn kept_triage(env: &Env<'_>, person: &Person, factory: &str) -> Option<Option<bool>> {
    repo_of(env, factory).ok()?;
    let s = kept_standing(env, person, factory, KEEP)?;
    Some(s.can_read.then_some(s.triage))
}

/// [`triage`], by a word that is not `old` seconds old yet or else as the code
/// host says it now, for who asks again before the kept word ends.
pub(crate) async fn triage_within(
    env: &Env<'_>,
    person: &Person,
    factory: &str,
    old: i64,
) -> Result<Option<bool>, Reply> {
    repo_of(env, factory)?;
    let s = standing_within(env, person, factory, old).await?;
    Ok(s.can_read.then_some(s.triage))
}

async fn may_walk_back(
    env: &Env<'_>,
    person: &Person,
    factory: &str,
    s: &Standing,
    n: u64,
) -> Result<(bool, bool), Reply> {
    if !s.can_read {
        return Ok((false, false));
    }
    let t = seen(env, factory, n).await?;
    Ok((t.may_withdraw(person, s), t.may_change(person, s)))
}

/// A 422 for a title or body that holds what looks like a secret, naming
/// its shape and never its value. A stranger's and a model's words, bound
/// for an issue that may be public, are refused before anything is asked,
/// so the person takes the value out.
pub(crate) fn secret_refused(title: &str, body: &str) -> Option<Reply> {
    refused_for_secret(&[("title", title), ("body", body)], "file again")
}

/// The same for Obeya's "Add to the ticket": the point as it was sent and
/// as it is added, since making it one line joins what a check reads apart.
pub(crate) fn point_refused(sent: &str, point: &str) -> Option<Reply> {
    refused_for_secret(&[("point", sent), ("point", point)], "add it again")
}

/// The 422 for the first of `parts` that holds what looks like a secret,
/// which ends by telling the person to take it out and `again`.
fn refused_for_secret(parts: &[(&str, &str)], again: &str) -> Option<Reply> {
    parts.iter().find_map(|(part, text)| {
        redact::holds_secret(text).map(|shape| {
            fail(
                422,
                &format!(
                    "the {part} holds what looks like a secret ({shape:?}): take it out and {again}"
                ),
            )
        })
    })
}

/// Whether a filing answered with `o` may have made the issue all the same:
/// no answer came once the request may have gone out, or one came that does
/// not read.
pub(crate) fn may_have_filed(o: &Outcome) -> bool {
    matches!(
        o,
        Outcome::Unavailable {
            sent: Sent::Maybe,
            ..
        } | Outcome::Unread(_)
    )
}

/// Each issue of an Obeya filing: one issue as the person, once per draft.
/// The answer to a draft whose issue an earlier press made has `found`.
pub async fn file(env: &Env<'_>, v: &Value, person: &Person) -> Reply {
    let (Some(factory), Some(draft), Some(title), Some(body)) = (
        text(v, "factory"),
        text(v, "draft"),
        text(v, "title"),
        text(v, "body"),
    ) else {
        return fail(400, "the body needs a factory, a draft, a title and a body");
    };
    if !is_draft(draft) {
        return fail(400, "the draft is not a draft id");
    }
    let title = title.trim();
    if !title_ok(title) {
        return fail(400, "the title must be one line of 1 to 256 characters");
    }
    if body.len() > BODY_MAX {
        return fail(400, "the body is too long");
    }
    if let Some(r) = secret_refused(title, body) {
        return r;
    }
    let repo = match repo_of(env, factory) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let s = match standing(env, person, factory).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    if !s.can_file {
        return fail(403, &format!("you cannot open issues on {repo}"));
    }
    let _filing = env.kept.filing.lock().await;
    let who = workshop_sync::Whose {
        login: person.login.as_str(),
        account: person.account(),
    };
    let body = format!("{SHAPED}\n\n{}", body.trim_start());
    match env.store.filed(factory, who, draft) {
        Ok(Some(Filed::Issue { number, url })) => return found_again(number, &url),
        Ok(Some(Filed::Pending { at })) => {
            // A press began and nothing was recorded: GitHub may have made
            // the issue. Look before filing again.
            match found(env, factory, &s, title, &body, at).await {
                Ok(Some((number, url))) => {
                    let row = Filed::Issue {
                        number,
                        url: url.clone(),
                    };
                    return match env.store.set_filed(factory, who, draft, &row) {
                        Ok(()) => found_again(number, &url),
                        Err(e) => fail(500, &e),
                    };
                }
                // GitHub may not list a new issue yet: a young press waits.
                Ok(None) if at.is_some_and(|at| env.now - at <= PRESS_LOST) => {
                    return fail(409, PRESS_WAITS);
                }
                // Long enough that GitHub would list it: the press was lost,
                // so it files as new.
                Ok(None) => {}
                Err(r) => return r,
            }
        }
        Ok(None) => {}
        Err(e) => return fail(500, &e),
    }
    // Written before the call, so no failure after it can lose the press.
    if let Err(e) = env
        .store
        .set_filed(factory, who, draft, &Filed::Pending { at: Some(env.now) })
    {
        return fail(500, &e);
    }
    // No label: how a ticket gets one is the ticket page's business.
    let new = NewTicket {
        title: title.to_owned(),
        text: Body::Text(body),
        markers: Vec::new(),
        marks: Vec::new(),
        kind: None,
        priority: Priority::Normal,
        target: None,
        parent: None,
    };
    let site = match site_of(env, factory) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let me = person_actor(person);
    let made = pass::blocking(&site, callers::WORKSHOP_PERSON, move |h| {
        h.ticket_writes(&me)?.file(&new)
    })
    .await;
    let posted = match made {
        Ok(p) => p,
        // GitHub may have made the issue, where no answer came and where one
        // came that does not read: the row stays pending and a retry looks
        // first.
        Err(o) if may_have_filed(&o) => return refused(&o, "open the issue"),
        // GitHub made nothing.
        Err(o) => {
            if let Err(e) = env.store.forget_filed(factory, who, draft) {
                return fail(500, &e);
            }
            return refused(&o, "open the issue");
        }
    };
    let Some(number) = workshop_sync::open_work::number_of(&posted.id) else {
        return fail(
            502,
            &format!(
                "{}'s answer to the new issue could not be read",
                entry::label()
            ),
        );
    };
    let url = posted.link.as_str();
    let first = Filed::Issue {
        number,
        url: url.to_owned(),
    };
    if let Err(e) = env.store.set_filed(factory, who, draft, &first) {
        return fail(
            500,
            &format!("issue #{number} was filed but the workshop could not record it: {e}"),
        );
    }
    filed(number, url)
}

/// The answer to a press that filed issue `number` at `url`.
fn filed(number: u64, url: &str) -> Reply {
    ok(json!({ "number": number, "url": url }))
}

/// The answer to a press whose issue `number` an earlier one made.
fn found_again(number: u64, url: &str) -> Reply {
    ok(json!({ "number": number, "url": url, "found": true }))
}

/// The issue a press that never answered did make: the newest of the person's
/// since `since`, or in the last [`PRESS_LOOK_BACK`] where that is not known,
/// with this title and this first line that no draft has
/// recorded as its own, if GitHub lists one. Every filing's first line is the
/// same, so another draft's issue of the title would match. The reading is the
/// App's, once `standing` has said the person may read the repository: the
/// host refuses a person's own filings to that person.
async fn found(
    env: &Env<'_>,
    factory: &str,
    s: &Standing,
    title: &str,
    body: &str,
    since: Option<i64>,
) -> Result<Option<(u64, String)>, Reply> {
    let Some(id) = s.id.clone() else {
        return Ok(None);
    };
    let since = since.unwrap_or(env.now - PRESS_LOOK_BACK);
    let site = site_of(env, factory)?;
    let filed = pass::blocking(&site, callers::WORKSHOP_PAGE, move |h| {
        h.tickets(&READER)?.filed_by(
            &id,
            At::new(since - 60),
            Bound::new(FILED_MAX).unwrap_or(ALL_MAX),
        )
    })
    .await
    .map_err(|o| match o {
        // Of a press whose time is known a later look reads no less. Of one
        // with no time the seven days move on, and a later look may do.
        Outcome::Unread(Unread::Cut) => fail(502, TOO_MANY_TO_LOOK),
        o => unread(&o, "look for the issue"),
    })?;
    let first = body.lines().next().unwrap_or("");
    let others = env
        .store
        .filed_numbers(factory)
        .map_err(|e| fail(500, &e))?;
    Ok(filed
        .into_items()
        .into_iter()
        .filter(|f| f.title == title && f.first_line == first)
        .filter_map(|f| {
            Some((
                workshop_sync::open_work::number_of(&f.key)?,
                f.link.as_str().to_owned(),
            ))
        })
        .filter(|(n, _)| !others.contains(n))
        .max_by_key(|(n, _)| *n))
}

/// The issue named in `v`, its state and what the person may do with it.
async fn target(
    env: &Env<'_>,
    factory: &str,
    n: u64,
    person: &Person,
) -> Result<(String, u64, Seen, Standing), Reply> {
    let repo = repo_of(env, factory)?.to_owned();
    let s = standing(env, person, factory).await?;
    if !s.can_read {
        return Err(fail(403, &format!("you cannot read {repo}")));
    }
    let t = seen(env, factory, n).await?;
    Ok((factory.to_owned(), n, t, s))
}

/// Whether `note` begins as the note of a withdrawal does, whoever's it is.
fn is_withdrawal(note: &str) -> bool {
    let named = note.strip_prefix("Withdrawn by ");
    let login = named
        .and_then(|n| n.split_once(':'))
        .map(|(login, _)| login);
    login.is_some_and(|l| !l.is_empty() && !l.contains(char::is_whitespace))
}

async fn withdraw(env: &Env<'_>, v: &Value, person: &Person) -> Reply {
    let reason = match reason_of(text(v, "reason").unwrap_or("")) {
        Ok(r) => r,
        Err(e) => return fail(400, &e),
    };
    let Some(factory) = text(v, "factory") else {
        return fail(400, "the body needs a factory");
    };
    let n = match number_of(v) {
        Ok(n) => n,
        Err(r) => return r,
    };
    let (factory, n, t, s) = match target(env, factory, n, person).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    if !t.closable_by(person, &s) {
        return fail(
            403,
            "only the person who filed it, or someone who may close issues, can withdraw it",
        );
    }
    if !t.open {
        return fail(409, "the issue is already closed");
    }
    if !ticket::may_withdraw(&t.ticket, t.has_pr, t.cycle_started) {
        return fail(
            409,
            "it is being worked on, so it cannot be withdrawn. Hold it instead.",
        );
    }
    // A retry after a close that failed finds its comment already there, under
    // the login the person had then.
    let mine = format!("Withdrawn by {}:", person.login);
    let who = whose(person);
    let commented =
        t.comments
            .iter()
            .any(|(by, b)| match ticket_chat::by_number(by.as_ref(), who) {
                Some(theirs) => theirs && is_withdrawal(b),
                None => ticket_chat::by_login(by.as_ref(), who) && b.starts_with(&mine),
            });
    let mut step = Step::default();
    if !commented {
        step.note = Some(format!("{mine} {reason}"));
    }
    step.close = Some(CloseReason::NotPlanned);
    let site = match site_of(env, &factory) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let key = hold(person);
    match ticket_port::press_as(&site, callers::WORKSHOP_PERSON, key, n, step).await {
        Pressed::Done(_) => ok(json!({ "number": n, "closed": true })),
        Pressed::Failed(o) | Pressed::Unsure(o) => refused(&o, "withdraw the issue"),
        Pressed::Cut { why, .. } => refused(&why, "close the issue"),
    }
}

async fn change(env: &Env<'_>, v: &Value, person: &Person) -> Reply {
    let (Some(title), Some(body)) = (text(v, "title"), text(v, "body")) else {
        return fail(400, "the body needs a title and a body");
    };
    let title = title.trim();
    if !title_ok(title) {
        return fail(400, "the title must be one line of 1 to 256 characters");
    }
    if body.len() > BODY_MAX {
        return fail(400, "the body is too long");
    }
    let Some(factory) = text(v, "factory") else {
        return fail(400, "the body needs a factory");
    };
    let n = match number_of(v) {
        Ok(n) => n,
        Err(r) => return r,
    };
    let (factory, n, t, s) = match target(env, factory, n, person).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    if !t.closable_by(person, &s) {
        return fail(
            403,
            "only the person who filed it, or someone who may close issues, can change it",
        );
    }
    if !t.open {
        return fail(409, "the issue is closed");
    }
    if !ticket::may_change(&t.ticket) {
        return fail(
            409,
            "a cycle, a blueprint turn or a refresh runs on it. Change it when that stops.",
        );
    }
    match save(env, n, &t, title, body, person, &factory).await {
        Ok(saved) => ok(json!({ "number": n, "changed": saved.is_some() })),
        Err(r) => r,
    }
}

/// Writes `title` and `body` to issue `n` as the person, once the caller
/// checked they may: Some with the issue's address when it changed, None
/// when the text was the same and nothing was written. It writes only if
/// the issue's title and text are still as read (`edit` since its
/// revision), so an edit made meanwhile is never lost: the press is then
/// refused and the person looks again.
async fn save(
    env: &Env<'_>,
    n: u64,
    t: &Seen,
    title: &str,
    body: &str,
    person: &Person,
    factory: &str,
) -> Result<Option<String>, Reply> {
    // An issue filed with [`SHAPED`] keeps saying so.
    let body = if t.body.starts_with(SHAPED) && !body.starts_with(SHAPED) {
        format!("{SHAPED}\n\n{}", body.trim_start())
    } else {
        body.to_owned()
    };
    // The same text writes nothing, here or on GitHub.
    if t.title == title && t.body == body {
        return Ok(None);
    }
    let site = site_of(env, factory)?;
    let me = person_actor(person);
    let key = ticket_chat::key(n).ok_or_else(|| fail(404, "no such issue"))?;
    let (title, since) = (title.to_owned(), t.revision.clone());
    let edited = pass::blocking(&site, callers::WORKSHOP_PERSON, move |h| {
        h.ticket_writes(&me)?.edit(
            &key,
            Some(&title),
            Some(&body),
            &MarkerEdit::default(),
            &since,
        )
    })
    .await;
    let url = match edited {
        Ok(link) => link.as_str().to_owned(),
        Err(o) => return Err(refused(&o, "change the issue")),
    };
    // No comment: on a ticket that waits on a planning question a comment
    // reads as the answer. The change is noted in the workshop's store.
    match env.store.note_change(factory, n, &person.login, env.now) {
        Ok(()) => Ok(Some(url)),
        Err(e) => Err(fail(
            500,
            &format!("the change is saved, but the workshop could not note it: {e}"),
        )),
    }
}

/// Obeya's "Add to the ticket": `point`, which [`workshop_sync::obeya::point_of`]
/// made one line, added to issue `n`'s text under the heading of points
/// agreed in the chat, as the person, with the checks of a change. The
/// title stays. The caller checked the ticket is not frozen; the issue's
/// labels are read again here, so a cycle that began since refuses too.
/// The text is read afresh at the press and written back with no other
/// point of this workshop's in between, and only if the tracker still holds
/// the text read: an edit made on the tracker meanwhile refuses the point
/// (409), never lost.
/// The answer is `{"ok": true, "url"}`.
pub async fn append(env: &Env<'_>, factory: &str, n: u64, point: &str, person: &Person) -> Reply {
    let _adding = env.kept.adding.lock().await;
    let (_, n, t, s) = match target(env, factory, n, person).await {
        Ok(x) => x,
        Err(r) => return r,
    };
    if !t.closable_by(person, &s) {
        return fail(
            403,
            "Only the person who filed this ticket, or someone who may triage it, can add to its text.",
        );
    }
    if !t.open {
        return fail(409, "This ticket is closed.");
    }
    if !ticket::may_change(&t.ticket) {
        return fail(409, &workshop_sync::obeya::being_built(n));
    }
    let body = workshop_sync::obeya::append_agreed(&t.body, point);
    if body.len() > BODY_MAX {
        return fail(400, "The ticket's text would be too long with this point.");
    }
    match save(env, n, &t, &t.title, &body, person, factory).await {
        Ok(url) => ok(json!({ "ok": true, "url": url.unwrap_or(t.url) })),
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(realm: Realm, login: &str, kind: AccountKind, id: Option<&str>) -> Account {
        let mut a = Account::new(realm, tehas_ports::Login::new(login), kind);
        a.id = id.map(tehas_ports::AccountId::new);
        a
    }

    /// A ticket is its author's by their number and by nothing else.
    #[test]
    fn a_ticket_is_filed_by_an_account_and_not_by_a_login() {
        use AccountKind::{Bot, Ours, Person as Human, Unknown};
        use Realm::{CodeHost, Issues, Tickets};
        let person = |number: &str| {
            Person::signed_in("person-1".into(), number.into(), "made-up".into(), i64::MAX)
        };
        let seven = person("7");
        let rows = [
            ("their own", CodeHost, "person-1", Human, Some("7"), true),
            (
                "another login",
                CodeHost,
                "person-2",
                Human,
                Some("7"),
                true,
            ),
            ("no kind", CodeHost, "person-1", Unknown, Some("7"), true),
            (
                "the login's next",
                CodeHost,
                "person-1",
                Human,
                Some("8"),
                false,
            ),
            ("no number", CodeHost, "person-1", Human, None, false),
            (
                "an empty number",
                CodeHost,
                "person-1",
                Human,
                Some(""),
                false,
            ),
            ("an App", CodeHost, "person-1", Bot, Some("7"), false),
            ("our App", CodeHost, "person-1", Ours, Some("7"), false),
            ("another site", Issues, "person-1", Human, Some("7"), false),
            ("a third site", Tickets, "person-1", Human, Some("7"), false),
        ];
        for (what, realm, login, kind, id, theirs) in rows {
            let author = account(realm, login, kind, id);
            assert_eq!(filed_by(Some(&author), &seven), theirs, "{what}");
            let unknown = filed_by(Some(&author), &person(""));
            assert!(!unknown, "{what}, for somebody whose number is not known");
        }
        assert!(!filed_by(None, &seven), "a deleted account");
        assert!(!filed_by(None, &person("")), "neither is known");
    }

    /// The latest close is the one with the latest time, wherever the history
    /// has it.
    #[test]
    fn a_comment_counts_after_the_latest_close_in_any_order() {
        use tehas_ports::fake::{FakeSite, World};
        let closed = || Happened::Closed {
            reason: CloseReason::NotPlanned,
            closer: None,
        };
        let world = World::new().ticket(9, |t| {
            t.event(closed(), None, Some(At::new(10)))
                .event(closed(), None, Some(At::new(30)))
                .note(1, "person-1", At::new(20), "Between.")
                .note(2, "person-1", At::new(31), "After.")
        });
        let mut item = FakeSite::new(&world)
            .board(&Actor::Ours(Scope::Read), callers::WORKSHOP_PAGE)
            .unwrap()
            .work_item(&world.key(9), &crate::web::page_ask())
            .unwrap();
        for _ in 0..2 {
            assert_eq!(item.ticket.history.items.len(), 2);
            let counted = seen_of(&item).comments;
            let counted: Vec<_> = counted.iter().map(|(_, body)| body.as_str()).collect();
            assert_eq!(counted, ["After."], "{:?}", item.ticket.history);
            item.ticket.history.items.reverse();
        }
    }

    /// The factory of the presses below.
    const WEB: &str = "acme-web";

    /// Each press that this module makes, as `person` on a public repository whose
    /// facts are answered or, where `refused`, not told to them: the answers, and what was
    /// written there.
    async fn pressed(refused: bool) -> (Vec<(&'static str, Reply)>, String) {
        use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World};
        let dir = testing::TestDir::new("workshop-second-gate");
        let store = Store::open(&dir.path().join("s.db")).unwrap();
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let board = workshop_sync::Board::new(notify, Vec::new(), Default::default());
        let person = Person::signed_in(
            "person-1".into(),
            "id-person-1".into(),
            "made-up".into(),
            i64::MAX,
        );
        let world = World::new()
            .with_account("person-1", AccountKind::Person, Rank::Write)
            .person(person.key(), "person-1")
            .ticket(9, |t| {
                t.title("Issue 9").text("What it asks.").author("person-1")
            });
        let site: Arc<dyn Site> = match refused {
            true => {
                let facts = Op::CodeHost(CodeHostOp::Facts);
                Arc::new(Faulty::new(FakeSite::new(&world)).on(facts, Fault::Forbidden))
            }
            false => Arc::new(FakeSite::new(&world)),
        };
        let access = workshop_sync::obeya::ObeyaAccess::new(String::new(), "key".into());
        let env = Env {
            kept: &Kept::default(),
            store: &store,
            board: &board,
            repos: &[(WEB.to_owned(), "acme/acme-web".to_owned())].into(),
            sites: Some(&[(WEB.to_owned(), site)].into()),
            access: &access.with_factories([WEB.to_owned()]),
            now: net::now(),
        };
        let new = json!({"factory": WEB, "draft": "d1", "title": "Export", "body": "The list."});
        let text = json!({"factory": WEB, "number": 9, "title": "T", "body": "B"});
        let text = text.to_string();
        let ends = json!({"factory": WEB, "number": 9, "reason": "filed twice"}).to_string();
        let got = vec![
            ("file", file(&env, &new, &person).await),
            (
                "change",
                walk(&env, Walk::Change, text.as_bytes(), &person).await,
            ),
            (
                "append",
                append(&env, WEB, 9, "Round to cents.", &person).await,
            ),
            (
                "withdraw",
                walk(&env, Walk::Withdraw, ends.as_bytes(), &person).await,
            ),
        ];
        (got, format!("{:?}", world.wrote()))
    }

    /// Each of these presses asks by itself what the person may do, whoever let it
    /// come this far: whom the code host refuses gets none of them, and the same
    /// person whom it answers gets each.
    #[tokio::test]
    async fn whom_the_code_host_refuses_presses_nothing_behind_the_door_either() {
        let nothing = format!("{:?}", tehas_ports::fake::World::new().wrote());
        let (refused, done) = (403, 200);
        let (got, wrote) = pressed(true).await;
        let through: Vec<_> = got.iter().filter(|(_, r)| r.status != refused).collect();
        assert!(through.is_empty(), "{through:?}\n{wrote}");
        let why = format!("{} does not let you read the repository", entry::label());
        for (what, r) in &got {
            assert_eq!(r.error(), Some(&*why), "{what}");
        }
        assert_eq!(wrote, nothing);
        let (got, wrote) = pressed(false).await;
        let not: Vec<_> = got.iter().filter(|(_, r)| r.status != done).collect();
        assert!(not.is_empty(), "{not:?}");
        assert_ne!(wrote, nothing);
    }
}
