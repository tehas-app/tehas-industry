//! What Obeya asks the workshop to do on a person's behalf: who they are to
//! a repository, file an issue, withdraw it, change it, add a point to it.
//!
//! Every read is made through tehas's ports on the factory's site as the
//! factory's App, which may read any collaborator's. A press as the person
//! (`Actor::Person`) is not served yet: the workshop holds no way to take a
//! person's token, so every such press is refused, fail closed, with one
//! plain sentence, until a host can take a lent person's token. The
//! workshop keeps no ticket state yet, so the state is read from the
//! ticket's marks, its comments and its history each time it matters. No
//! token is put in a URL, a log line or a reply.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use port_site::{callers, pass};
use queue::ticket::{self, Ticket};
use serde_json::{Value, json};
use site::param;
use tehas_ports::{Actor, Item, Outcome, Scope, Site, Standing as Rank, Unread, WorkItem};
use workshop_sync::ticket_chat;

use crate::web::ticket_port;
use workshop_auth::{Person, Served};
use workshop_sync::github::{Speaker, outcome_clause, split_repo};

/// The line a filed issue's body starts with. Obeya's filings carry the
/// line 2.0's ticket wizard wrote, unchanged, so the issues filed before
/// and after 2.1 read alike.
pub const SHAPED: &str = "Shaped with the ticket wizard.";
/// A filing pressed again while GitHub may still be making the first one.
pub const PRESS_WAITS: &str = "Wait a few minutes, then press File again.";
/// How long what GitHub said of a person and a repository is kept, in seconds.
pub(crate) const KEEP: i64 = 5 * 60;
const TITLE_MAX: usize = 256;
const BODY_MAX: usize = 60_000;
/// Who the workshop reads as: the factory's App, for reading. A person's
/// standing is read through it too, which may read any collaborator's; a
/// person's own token is not served yet.
const READER: Actor = Actor::Ours(Scope::Read);

/// An answer: a status and a JSON body, and whether GitHub no longer took
/// the person's sign-in, which ends their sessions. The routes read that
/// from here, never from the status.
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
}

/// What the workshop keeps between requests.
#[derive(Default)]
pub struct Kept {
    who: Mutex<HashMap<(String, String), (i64, Standing)>>,
    /// Whether GitHub said each factory's repository is public, kept
    /// [`KEEP`]: the read gate's one word on answering a page without a
    /// sign-in (tehas-app/tehas-industry#2943). Only a read that reached
    /// GitHub is kept: no answer is no page, never a guess.
    pub(crate) public: Mutex<HashMap<String, (i64, bool)>>,
}

/// What a request is served with.
pub struct Env<'a> {
    pub kept: &'a Kept,
    /// Each factory's repository, `owner/name`.
    pub repos: &'a BTreeMap<String, String>,
    /// Each factory's site on tehas's ports: every read goes through it,
    /// as the App. None, or a factory without one: nothing reaches GitHub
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
/// checks of the body. Both are presses as the person, which are not served
/// yet, so each answers the refusal once its shape is checked.
pub async fn walk(env: &Env<'_>, which: Walk, body: &[u8], _person: &Person) -> Reply {
    match (which, parse(body)) {
        (_, Err(r)) => r,
        (Walk::Withdraw, Ok(v)) => withdraw(env, &v).await,
        (Walk::Change, Ok(v)) => change(env, &v).await,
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
        .ok_or_else(|| fail(503, "the workshop does not reach GitHub for this factory"))
}

/// The answer of a press the person would have made: refused fail closed,
/// with nothing asked of GitHub and nothing written to the store, until a
/// host can take a lent person's token. The sentence is the one every such
/// path says, the pages included.
fn not_served() -> Reply {
    fail(503, ticket_port::PERSON_NOT_SERVED)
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
/// minutes, all as the App: the repository's facts, the person's account by
/// their login, and their standing. A repository GitHub has no answer for,
/// or no account of the person, is one they may not read.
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
    let login = tehas_ports::Login::new(person.login.as_str());
    let got = pass::blocking(&site, callers::WORKSHOP_PERSON, move |h| {
        let facts = match h.code_host(&READER).and_then(|mut c| c.facts()) {
            Ok(f) => f,
            Err(Outcome::NotFound) => return Ok(None),
            Err(o) => return Err(o),
        };
        let id = match h.identity(&READER)?.account_by_login(&login) {
            Ok(a) => a.id.ok_or(Outcome::Unread(Unread::Malformed))?,
            Err(Outcome::NotFound) => return Ok(None),
            Err(o) => return Err(o),
        };
        let rank = match h.identity(&READER)?.standing(&id) {
            Ok(r) => r,
            Err(Outcome::NotFound) => Rank::None,
            Err(o) => return Err(o),
        };
        Ok(Some((facts, id, rank)))
    })
    .await;
    let s = match got {
        Ok(Some((facts, _, rank))) => Standing {
            can_read: true,
            can_file: facts.tracker_on && !facts.archived,
            private: !facts.public,
            triage: rank >= Rank::Triage,
        },
        Ok(None) => Standing {
            can_read: false,
            can_file: false,
            private: true,
            triage: false,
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

/// What a walk back needs of an issue to decide. The press's own parts of
/// the issue, its text and comments, went with the press: what is left
/// decides whether the page may show the person a walk back.
struct Seen {
    open: bool,
    author: String,
    ticket: Ticket,
    has_pr: bool,
    cycle_started: bool,
}

/// Reads the ticket as the App, as the board reads it, and builds its
/// state as 1.x did from the issue and its timeline: its marks, and the
/// live hold of its comments against the newest `tehas:ready`.
async fn seen(env: &Env<'_>, factory: &str, n: u64) -> Result<Seen, Reply> {
    let site = site_of(env, factory)?;
    let item = match ticket_port::work_item(&site, n).await {
        Ok(Some(item)) => item,
        Ok(None) | Err(Outcome::NotFound) => {
            let number = std::num::NonZeroU64::new(n).ok_or_else(|| fail(404, "no such issue"))?;
            let what = pass::blocking(&site, callers::WORKSHOP_PERSON, move |h| {
                h.tickets(&READER)?.what_is(number)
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
        ticket: now,
        has_pr: has_pr(item),
        cycle_started: cycle_started(item),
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

/// `GET /annex/obeya/who`: the person's login, and with `factory` what
/// they may do there.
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

/// Each issue of an Obeya filing: one issue as the person. A press as the
/// person is not served yet: the shape of the body is checked as before,
/// and then the press is refused, so nothing of a filing is asked of GitHub
/// and nothing is written to the store.
pub async fn file(env: &Env<'_>, v: &Value) -> Reply {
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
    if let Err(r) = repo_of(env, factory) {
        return r;
    }
    not_served()
}

/// A withdraw: the reason's shape is checked as before, and the press as
/// the person is refused.
async fn withdraw(env: &Env<'_>, v: &Value) -> Reply {
    if let Err(e) = reason_of(text(v, "reason").unwrap_or("")) {
        return fail(400, &e);
    }
    let Some(factory) = text(v, "factory") else {
        return fail(400, "the body needs a factory");
    };
    if let Err(r) = number_of(v) {
        return r;
    }
    if let Err(r) = repo_of(env, factory) {
        return r;
    }
    not_served()
}

/// A change: the title and the body are checked as before, and the press as
/// the person is refused.
async fn change(env: &Env<'_>, v: &Value) -> Reply {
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
    if let Err(r) = number_of(v) {
        return r;
    }
    if let Err(r) = repo_of(env, factory) {
        return r;
    }
    not_served()
}

/// Obeya's "Add to the ticket": `point` added to issue `n`'s text as the
/// person. A press as the person is not served yet: the press is refused
/// with the one sentence, so the ticket's text is neither read nor written.
/// The answer would be `{"ok": true, "url"}`.
pub async fn append(env: &Env<'_>, factory: &str, n: u64, _point: &str) -> Reply {
    if n == 0 {
        return fail(400, "the body needs the issue's number");
    }
    if let Err(r) = repo_of(env, factory) {
        return r;
    }
    not_served()
}
