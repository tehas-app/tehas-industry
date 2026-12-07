//! What the ticket wizard's service asks the workshop to do on a person's behalf
//! (spec `2026-11-06-ticket-wizard.md`, "Walking back", "Nothing reaches
//! GitHub before the press" and "Private repositories"): who they are to a
//! repository, file an issue, withdraw it, change it. And, for the service
//! itself, [`token`]: a short-lived token that reads one factory's
//! repository, asked with a person's session, so the wizard never holds the
//! App's key.
//!
//! Every call is made through tehas's ports on the factory's site as the
//! person (`Actor::Person`), with their own token, so GitHub shows the work
//! as theirs (I4 slice 20b). Only what a person is to the repository, their
//! standing, is read as the factory's App, which may read any collaborator's.
//! The workshop keeps no ticket state yet, so the state is read from the
//! ticket's marks, its comments and its history each time it matters. No
//! token is put in a URL, a log line or a reply.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use github_client::ports::{self, People, WORKSHOP_WIZARD};
use hyper::Method;
use queue::ticket::{self, Ticket};
use redact::Secret;
use serde_json::{Value, json};
use site::param;
use tehas_ports::{
    ALL_MAX, AccountId, Actor, At, Body, Bound, CloseReason, Item, MarkerEdit, NewTicket, Outcome,
    PersonKey, Priority, Revision, Scope, Sent, Site, Standing as Rank, Step, Unread, WorkItem,
};
use workshop_sync::ticket_chat;

use crate::web::ticket_port::{self, Pressed};
use workshop_auth::{Person, Served};
use workshop_sync::github::{Speaker, outcome_clause, split_repo};
use workshop_sync::{Filed, Store};

/// The line a filed issue's body starts with.
pub const SHAPED: &str = "Shaped with the ticket wizard.";
/// A filing pressed again while GitHub may still be making the first one.
pub const PRESS_WAITS: &str = "Wait a few minutes, then press File again.";
/// How long what GitHub said of a person and a repository is kept, in seconds.
const KEEP: i64 = 5 * 60;
const TITLE_MAX: usize = 256;
/// How long a press with no answer is taken to be still under way, in
/// seconds. Past it, a press GitHub shows no issue for is taken as lost.
const PRESS_LOST: i64 = 300;
const BODY_MAX: usize = 60_000;
/// The most issues of one person since a lost press that are looked
/// through for it. More is a failure to read, never a short list.
const FILED_MAX: u32 = 100;
/// Who a person's standing on a repository is read as: the factory's App,
/// for reading. GitHub tells a collaborator's permission only to one who
/// may push, so the person's own token would not do for a reader.
const READER: Actor = Actor::Ours(Scope::Read);
/// A factory's read token is served again until this many seconds before it
/// expires, then minted anew: more than the wizard's own five minutes, so
/// what it is given outlasts the point where it would ask again.
pub const TOKEN_RENEW: u64 = 10 * 60;
/// The most read tokens minted for one factory in an hour. A held token
/// lasts an hour, so the wizard needs about one: past this the route refuses
/// rather than ask GitHub again.
pub const MINTS_PER_HOUR: usize = 6;
const MINT_WINDOW: i64 = 3600;

/// An answer: a status and a JSON body, and whether GitHub no longer took
/// the person's sign-in, which ends their sessions. The routes read that
/// from here, never from the status.
pub struct Reply {
    pub status: u16,
    pub body: Value,
    pub signed_out: bool,
}

// The `token` route's body holds a factory's read token: its Debug shows
// `Secret(..)` in its place, and the body itself stays the answer.
impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut body = self.body.clone();
        if let Some(t) = body.get_mut("token") {
            *t = Value::String("Secret(..)".to_owned());
        }
        f.debug_struct("Reply")
            .field("status", &self.status)
            .field("body", &body)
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

/// A factory's read token as [`token`] answers it: the minted secret, when
/// it ends as GitHub writes it, and that time in seconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub token: Secret,
    pub expires_at: String,
    pub expires: u64,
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

    /// The token answer's fields, typed: what [`token`] mints and answers.
    /// [`None`] for a body that is not one, and for the refusals, which
    /// carry [`Reply::error`] alone.
    pub fn token(&self) -> Option<Token> {
        let b = &self.body;
        Some(Token {
            token: Secret::new(b["token"].as_str().filter(|t| !t.is_empty())?),
            expires_at: b["expires_at"].as_str()?.to_owned(),
            expires: b["expires"].as_u64()?,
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
    /// writes it (#2093). The wizard reads it the same way its client does.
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
        body: site::problem_body(
            code,
            workshop_sync::obeya::refusal_kind(why).unwrap_or_else(|| site::kind_of(code)),
            why,
            Value::Null,
        ),
        signed_out: false,
    }
}

/// What a person may do with a repository, as GitHub told it.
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

/// What the workshop keeps between requests.
#[derive(Default)]
pub struct Kept {
    who: Mutex<HashMap<(String, String), (i64, Standing)>>,
    /// Held from reading the filed draft to writing it, so two calls with
    /// one draft file one issue.
    filing: tokio::sync::Mutex<()>,
    /// Held from reading a ticket's text to writing it back with a point
    /// added, so two points pressed at once do not both start from the
    /// same text and the second write drop the first.
    adding: tokio::sync::Mutex<()>,
    /// Each factory's read token and when it was minted, by factory. Held
    /// across a mint, so two asks at once mint one.
    minted: tokio::sync::Mutex<HashMap<String, Minted>>,
}

/// A factory's read token as last minted, and when each mint of the last
/// hour was asked, refused ones included.
#[derive(Default)]
struct Minted {
    /// The token, GitHub's `expires_at` and that time in seconds.
    held: Option<(String, String, u64)>,
    asked: VecDeque<i64>,
}

/// What a request is served with.
pub struct Env<'a> {
    pub kept: &'a Kept,
    pub store: &'a Store,
    /// Each factory's repository, `owner/name`.
    pub repos: &'a BTreeMap<String, String>,
    /// Each factory's site on tehas's ports: every call of the wizard goes
    /// through it, and the wizard's read token is minted through it
    /// (`Identity::token`, I4 slice 20a). None, or a factory without one:
    /// nothing reaches GitHub for it.
    pub sites: Option<&'a BTreeMap<String, Arc<dyn Site>>>,
    /// Where a person's user token is held for those sites; None where the
    /// sites hold their people themselves (a test's fake).
    pub people: Option<&'a People>,
    pub access: &'a dyn Served,
    pub now: i64,
}

/// Whether the person may close the issue: they filed it, or GitHub lets
/// them triage. Pure, so the rule has its own test.
pub fn may_close(is_author: bool, triage: bool) -> bool {
    is_author || triage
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

/// The answer to a wizard route past the key and the session, none when the
/// route is not one of these.
pub async fn serve(
    env: &Env<'_>,
    method: &Method,
    path: &str,
    query: &str,
    body: &[u8],
    person: &Person,
) -> Option<Reply> {
    Some(match (method, path) {
        (&Method::GET, "/wizard/who") => who(env, query, person).await,
        (&Method::POST, "/wizard/file") => match parse(body) {
            Ok(v) => file(env, &v, person).await,
            Err(r) => r,
        },
        (&Method::POST, "/wizard/withdraw") => match parse(body) {
            Ok(v) => withdraw(env, &v, person).await,
            Err(r) => r,
        },
        (&Method::POST, "/wizard/change") => match parse(body) {
            Ok(v) => change(env, &v, person).await,
            Err(r) => r,
        },
        _ => return None,
    })
}

/// `POST /wizard/token {"factory"}`: a token for that factory's one
/// repository that can only read, minted with the App's key, which stays
/// here. The repository is the workshop's own, from the factory's settings:
/// nothing in the body but the factory's name is read.
///
/// The person of the session must be able to read that repository, so the
/// token reads nothing they could not. One token per factory is held and
/// served again until [`TOKEN_RENEW`] before it expires, and at most
/// [`MINTS_PER_HOUR`] are minted for a factory in an hour: no caller drives
/// GitHub's minting.
pub async fn token(env: &Env<'_>, body: &[u8], person: &Person) -> Reply {
    let v = match parse(body) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let Some(factory) = v["factory"].as_str() else {
        return fail(400, "the body needs a factory");
    };
    if let Err(r) = repo_of(env, factory) {
        return r;
    }
    match standing(env, person, factory).await {
        Ok(s) if s.can_read => {}
        Ok(_) => return fail(403, "you may not read this factory's repository"),
        Err(r) => return r,
    }
    let answer = |(token, expires_at, expires): &(String, String, u64)| {
        ok(json!({"token": token, "expires_at": expires_at, "expires": expires}))
    };
    let now = u64::try_from(env.now).unwrap_or(0);
    let mut minted = env.kept.minted.lock().await;
    let m = minted.entry(factory.to_owned()).or_default();
    if let Some(held) = &m.held
        && now.saturating_add(TOKEN_RENEW) < held.2
    {
        return answer(held);
    }
    while m.asked.front().is_some_and(|&t| t <= env.now - MINT_WINDOW) {
        m.asked.pop_front();
    }
    if m.asked.len() >= MINTS_PER_HOUR {
        return fail(
            429,
            &format!(
                "{factory}: at most {MINTS_PER_HOUR} read tokens an hour are minted for the wizard"
            ),
        );
    }
    m.asked.push_back(env.now);
    let Some(site) = env.sites.and_then(|s| s.get(factory)).cloned() else {
        return fail(502, "GitHub did not give a token for the wizard");
    };
    match read_token(&site).await {
        Some(t) => {
            let r = answer(&t);
            m.held = Some(t);
            r
        }
        None => fail(502, "GitHub did not give a token for the wizard"),
    }
}

/// A token of the factory's that reads `site`'s repository alone, as the
/// identity port mints it (`Scope::Read`): the token, when it ends as
/// GitHub writes it, and that time in seconds.
async fn read_token(site: &Arc<dyn Site>) -> Option<(String, String, u64)> {
    let t = github_client::ports::blocking(site, github_client::ports::WORKSHOP_TOKENS, |h| {
        h.identity(&Actor::Ours(Scope::Read))?.token(Scope::Read)
    })
    .await
    .ok()?;
    let secs = t.until.secs();
    let at = chrono::DateTime::from_timestamp(secs, 0)?
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    Some((t.secret.expose().to_owned(), at, u64::try_from(secs).ok()?))
}

fn parse(body: &[u8]) -> Result<Value, Reply> {
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| fail(400, "the body is not a JSON object"))
}

/// The repository of a factory the wizard is on for.
fn repo_of<'a>(env: &'a Env<'_>, factory: &str) -> Result<&'a str, Reply> {
    if !env.access.serves(factory) {
        return Err(fail(404, env.access.not_on()));
    }
    env.repos
        .get(factory)
        .map(String::as_str)
        .filter(|r| split_repo(r).is_ok())
        .ok_or_else(|| fail(404, env.access.not_on()))
}

/// The factory's site, through which every call for it goes.
fn site_of(env: &Env<'_>, factory: &str) -> Result<Arc<dyn Site>, Reply> {
    env.sites
        .and_then(|s| s.get(factory))
        .cloned()
        .ok_or_else(|| fail(503, "the workshop does not reach GitHub for this factory"))
}

/// The key the sites act for the person by, their token held under it.
fn hold(env: &Env<'_>, person: &Person) -> PersonKey {
    let key = crate::web::person_key(&person.login);
    if let Some(people) = env.people {
        people.hold(&key, &person.login, person.token());
    }
    key
}

/// The person as the sites act for them.
fn person_actor(env: &Env<'_>, person: &Person) -> Actor {
    Actor::Person(hold(env, person))
}

/// What an outcome of a call `what` means to the person, in a plain
/// sentence and never GitHub's words. A sign-in GitHub no longer takes ends
/// their sessions.
fn refused(o: &Outcome, what: &str) -> Reply {
    match o {
        Outcome::SignedOut => Reply {
            signed_out: true,
            ..fail(401, "GitHub does not accept your sign-in. Sign in again.")
        },
        Outcome::Forbidden => fail(403, &format!("GitHub does not let you {what}")),
        Outcome::NotFound => fail(404, &format!("GitHub cannot find what you asked to {what}")),
        Outcome::Conflict(_) => fail(
            409,
            &format!("the issue changed meanwhile, so it was not asked to {what}. Look again."),
        ),
        Outcome::Refused(_) => fail(422, &format!("GitHub would not {what}")),
        o => fail(
            502,
            &format!(
                "GitHub was asked to {what}: {}",
                outcome_clause(o, Speaker::Operator)
            ),
        ),
    }
}

/// What GitHub says the person may do with the repository, kept five
/// minutes: the repository's facts and the person's account as the person,
/// then their standing as the App. A repository GitHub hides from them is
/// one they may not read, and private.
async fn standing(env: &Env<'_>, person: &Person, factory: &str) -> Result<Standing, Reply> {
    let key = (factory.to_owned(), person.login.to_ascii_lowercase());
    if let Some((at, s)) = env
        .kept
        .who
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        && env.now - at < KEEP
    {
        return Ok(s.clone());
    }
    let site = site_of(env, factory)?;
    let me = person_actor(env, person);
    let got = ports::blocking(&site, WORKSHOP_WIZARD, move |h| {
        let facts = match h.code_host(&me).and_then(|mut c| c.facts()) {
            Ok(f) => f,
            Err(Outcome::NotFound) => return Ok(None),
            Err(o) => return Err(o),
        };
        let id = h
            .identity(&me)?
            .me()?
            .id
            .ok_or(Outcome::Unread(Unread::Malformed))?;
        let rank = match h.identity(&READER)?.standing(&id) {
            Ok(r) => r,
            Err(Outcome::NotFound) => Rank::None,
            Err(o) => return Err(o),
        };
        Ok(Some((facts, id, rank)))
    })
    .await;
    let s = match got {
        Ok(Some((facts, id, rank))) => Standing {
            can_read: true,
            can_file: facts.tracker_on && !facts.archived,
            private: !facts.public,
            triage: rank >= Rank::Triage,
            id: Some(id),
        },
        Ok(None) => Standing {
            can_read: false,
            can_file: false,
            private: true,
            triage: false,
            id: None,
        },
        Err(o) => return Err(refused(&o, "read the repository")),
    };
    env.kept
        .who
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key, (env.now, s.clone()));
    Ok(s)
}

/// What the wizard needs of an issue to decide.
struct Seen {
    open: bool,
    author: String,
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
    /// Each comment's author and body, oldest first.
    comments: Vec<(String, String)>,
}

/// Reads the ticket as the person, as the board reads it, and builds its
/// state as 1.x did from the issue and its timeline: its marks, and the
/// live hold of its comments against the newest `tehas:ready`.
async fn seen(env: &Env<'_>, person: &Person, factory: &str, n: u64) -> Result<Seen, Reply> {
    let site = site_of(env, factory)?;
    let me = person_actor(env, person);
    let item = match ticket_port::work_item_as(&site, me.clone(), WORKSHOP_WIZARD, n).await {
        Ok(Some(item)) => item,
        Ok(None) | Err(Outcome::NotFound) => {
            let number = std::num::NonZeroU64::new(n).ok_or_else(|| fail(404, "no such issue"))?;
            let what = ports::blocking(&site, WORKSHOP_WIZARD, move |h| {
                h.tickets(&me)?.what_is(number)
            })
            .await;
            return Err(match what {
                Ok(Item::Change(_)) => fail(404, "that is a pull request, not an issue"),
                Ok(_) | Err(Outcome::NotFound) => refused(&Outcome::NotFound, "read the issue"),
                Err(o) => refused(&o, "read the issue"),
            });
        }
        Err(o) => return Err(refused(&o, "read the issue")),
    };
    Ok(seen_of(&item))
}

/// [`Seen`] of a ticket as the board read it.
fn seen_of(item: &WorkItem) -> Seen {
    let d = &item.ticket.digest;
    let hold = workshop_sync::github::hold_of(item).map(|(h, _)| h);
    let now = ticket::read(&d.marks, &[], false, hold.as_ref());
    Seen {
        open: ticket_chat::is_open(item),
        author: d
            .author
            .as_ref()
            .map_or("", |a| a.login.as_str())
            .to_owned(),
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
            .map(|c| {
                (
                    c.author
                        .as_ref()
                        .map_or("", |a| a.login.as_str())
                        .to_owned(),
                    c.body.clone(),
                )
            })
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
        || item.ticket.history.items.iter().any(
            |e| matches!(&e.what, tehas_ports::Happened::Marked(m) if ticket::CYCLE.contains(m)),
        )
}

/// Whether `login` may withdraw the issue and change it, as the ticket page
/// shows it: from the board's read of the ticket and the state the page
/// derived from it, so the page reads the ticket once. `triage` is what
/// GitHub said of the person and the repository. Pure, so the rule has its
/// own test. A press reads the issue again as the person before it acts.
pub fn walk_back(item: &WorkItem, now: &Ticket, login: &str, triage: bool) -> (bool, bool) {
    let author = item
        .ticket
        .digest
        .author
        .as_ref()
        .map_or("", |a| a.login.as_str());
    if !ticket_chat::is_open(item) || !may_close(author.eq_ignore_ascii_case(login), triage) {
        return (false, false);
    }
    (
        ticket::may_withdraw(now, has_pr(item), cycle_started(item)),
        ticket::may_change(now),
    )
}

impl Seen {
    fn closable_by(&self, person: &Person, s: &Standing) -> bool {
        may_close(self.author.eq_ignore_ascii_case(&person.login), s.triage)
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

/// `GET .../who`: the person's login, and with `factory` what they may do
/// there; Obeya's `/annex/obeya/who` answers with it too.
pub async fn who(env: &Env<'_>, query: &str, person: &Person) -> Reply {
    let Some(factory) = param(query, "factory").filter(|f| !f.is_empty()) else {
        return ok(json!({ "login": person.login }));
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
    repo_of(env, factory)?;
    let s = standing(env, person, factory).await?;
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
    let t = seen(env, person, factory, n).await?;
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

/// `POST /wizard/file`, and each issue of an Obeya filing: one issue as the
/// person, once per draft.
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
    let login = person.login.as_str();
    let body = format!("{SHAPED}\n\n{}", body.trim_start());
    match env.store.filed(factory, login, draft) {
        Ok(Some(Filed::Issue { number, url })) => return filed(number, &url),
        Ok(Some(Filed::Pending { at })) => {
            // A press began and nothing was recorded: GitHub may have made
            // the issue. Look before filing again.
            match found(env, person, factory, &s, title, &body, at).await {
                Ok(Some((number, url))) => {
                    let row = Filed::Issue {
                        number,
                        url: url.clone(),
                    };
                    return match env.store.set_filed(factory, login, draft, &row) {
                        Ok(()) => filed(number, &url),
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
    if let Err(e) =
        env.store
            .set_filed(factory, login, draft, &Filed::Pending { at: Some(env.now) })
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
    let me = person_actor(env, person);
    let made = ports::blocking(&site, WORKSHOP_WIZARD, move |h| {
        h.ticket_writes(&me)?.file(&new)
    })
    .await;
    let posted = match made {
        Ok(p) => p,
        // GitHub may have made the issue: the row stays pending and a
        // retry looks first.
        Err(o @ Outcome::Unavailable { sent, .. }) if sent != Sent::No => {
            return refused(&o, "open the issue");
        }
        // GitHub made nothing.
        Err(o) => {
            if let Err(e) = env.store.forget_filed(factory, login, draft) {
                return fail(500, &e);
            }
            return refused(&o, "open the issue");
        }
    };
    let Some(number) = workshop_sync::github::number_of(&posted.id) else {
        return fail(502, "GitHub's answer to the new issue could not be read");
    };
    let url = posted.link.as_str();
    let first = Filed::Issue {
        number,
        url: url.to_owned(),
    };
    if let Err(e) = env.store.set_filed(factory, login, draft, &first) {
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

/// The issue the person's earlier press made, if GitHub has it: the
/// issues they filed at or after the press (less a minute for clocks),
/// matched on the title and the wizard's first line; of two alike, the
/// newest by number, which no two filed in one second share. A row with no
/// time matches nothing, and nothing is asked for it.
async fn found(
    env: &Env<'_>,
    person: &Person,
    factory: &str,
    s: &Standing,
    title: &str,
    body: &str,
    since: Option<i64>,
) -> Result<Option<(u64, String)>, Reply> {
    let (Some(since), Some(id)) = (since, s.id.clone()) else {
        return Ok(None);
    };
    let site = site_of(env, factory)?;
    let me = person_actor(env, person);
    let filed = ports::blocking(&site, WORKSHOP_WIZARD, move |h| {
        h.tickets(&me)?.filed_by(
            &id,
            At::new(since - 60),
            Bound::new(FILED_MAX).unwrap_or(ALL_MAX),
        )
    })
    .await
    .map_err(|o| refused(&o, "look for the issue"))?;
    let first = body.lines().next().unwrap_or("");
    Ok(filed
        .into_items()
        .into_iter()
        .filter(|f| f.title == title && f.first_line == first)
        .filter_map(|f| {
            Some((
                workshop_sync::github::number_of(&f.key)?,
                f.link.as_str().to_owned(),
            ))
        })
        .max_by_key(|(n, _)| *n))
}

/// The issue named in `v`, its state and what the person may do with it.
async fn target(
    env: &Env<'_>,
    v: &Value,
    person: &Person,
) -> Result<(String, u64, Seen, Standing), Reply> {
    let Some(factory) = text(v, "factory") else {
        return Err(fail(400, "the body needs a factory"));
    };
    let n = number_of(v)?;
    let repo = repo_of(env, factory)?.to_owned();
    let s = standing(env, person, factory).await?;
    if !s.can_read {
        return Err(fail(403, &format!("you cannot read {repo}")));
    }
    let t = seen(env, person, factory, n).await?;
    Ok((factory.to_owned(), n, t, s))
}

async fn withdraw(env: &Env<'_>, v: &Value, person: &Person) -> Reply {
    let reason = match reason_of(text(v, "reason").unwrap_or("")) {
        Ok(r) => r,
        Err(e) => return fail(400, &e),
    };
    let (factory, n, t, s) = match target(env, v, person).await {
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
            "it is being worked on, so it cannot be withdrawn. Hold it or ask in the chat.",
        );
    }
    // A retry after a close that failed finds its comment already there.
    let mine = format!("Withdrawn by {}:", person.login);
    let commented = t
        .comments
        .iter()
        .any(|(by, b)| by.eq_ignore_ascii_case(&person.login) && b.starts_with(&mine));
    let mut step = Step::default();
    if !commented {
        step.note = Some(format!("{mine} {reason}"));
    }
    step.close = Some(CloseReason::NotPlanned);
    let site = match site_of(env, &factory) {
        Ok(s) => s,
        Err(r) => return r,
    };
    let key = hold(env, person);
    match ticket_port::press_as(&site, WORKSHOP_WIZARD, key, n, step).await {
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
    let (factory, n, t, s) = match target(env, v, person).await {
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
    // An issue the wizard shaped keeps saying so.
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
    let me = person_actor(env, person);
    let key = ticket_chat::key(n).ok_or_else(|| fail(404, "no such issue"))?;
    let (title, since) = (title.to_owned(), t.revision.clone());
    let edited = ports::blocking(&site, WORKSHOP_WIZARD, move |h| {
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
    let v = json!({ "factory": factory, "number": n });
    let _adding = env.kept.adding.lock().await;
    let (_, n, t, s) = match target(env, &v, person).await {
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
