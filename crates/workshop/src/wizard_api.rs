//! What the ticket wizard's service asks the workshop to do on a person's behalf
//! (spec `2026-11-06-ticket-wizard.md`, "Walking back", "Nothing reaches
//! GitHub before the press" and "Private repositories"): who they are to a
//! repository, file an issue, withdraw it, change it. And, for the service
//! itself, [`token`]: a short-lived token that reads one factory's
//! repository, asked with a person's session, so the wizard never holds the
//! App's key.
//!
//! Every call to GitHub is made with the person's own token, so GitHub shows
//! the work as theirs. The workshop keeps no ticket state yet, so the state is
//! read from the issue's labels, its comments and its timeline each time it
//! matters. No token is put in a URL, a log line or a reply.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Mutex;

use github_client::legacy;
use hyper::Method;
use queue::ticket::{self, Ticket, label};
use serde_json::{Value, json};
use tehas_ports::{Happened, MarkName, WorkItem};
use workshop_sync::ticket_chat;

use workshop_auth::{Person, Served};
use workshop_sync::github::{Gh, split_repo};
use workshop_sync::store::{Filed, Store};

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
/// Timeline pages read for one issue, a hundred events each.
const TIMELINE_PAGES: usize = 10;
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
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub body: Value,
    pub signed_out: bool,
}

fn ok(body: Value) -> Reply {
    Reply {
        status: 200,
        body,
        signed_out: false,
    }
}

fn fail(status: u16, why: &str) -> Reply {
    Reply {
        status,
        body: json!({ "error": why }),
        signed_out: false,
    }
}

/// What a person may do with a repository, as GitHub told it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Standing {
    can_read: bool,
    can_file: bool,
    private: bool,
    /// Triage permission or above: may close issues that are not theirs.
    triage: bool,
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
    pub gh: &'a Gh,
    pub store: &'a Store,
    /// Each factory's repository, `owner/name`.
    pub repos: &'a BTreeMap<String, String>,
    /// Each factory's site on tehas's ports, which the wizard's read token
    /// is minted through (`Identity::token`, I4 slice 20a). None: no token
    /// is minted.
    pub sites: Option<&'a BTreeMap<String, std::sync::Arc<dyn tehas_ports::Site>>>,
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

/// The query's value of `name`, plain: a factory name or a number.
fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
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
    let repo = match repo_of(env, factory) {
        Ok(r) => r,
        Err(r) => return r,
    };
    match standing(env, person, factory, repo).await {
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
async fn read_token(site: &std::sync::Arc<dyn tehas_ports::Site>) -> Option<(String, String, u64)> {
    use tehas_ports::{Actor, Scope};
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

/// What GitHub's answer `status` means to the person, in a plain sentence.
fn refused(status: u16, what: &str) -> Reply {
    match status {
        401 => Reply {
            signed_out: true,
            ..fail(401, "GitHub does not accept your sign-in. Sign in again.")
        },
        403 => fail(403, &format!("GitHub does not let you {what}")),
        404 => fail(404, &format!("GitHub cannot find what you asked to {what}")),
        410 => fail(409, "issues are turned off on the repository"),
        422 => fail(422, &format!("GitHub would not {what}")),
        _ => fail(
            502,
            &format!("GitHub answered {status} when asked to {what}"),
        ),
    }
}

/// What GitHub says the person may do with the repository, kept five minutes.
async fn standing(
    env: &Env<'_>,
    person: &Person,
    factory: &str,
    repo: &str,
) -> Result<Standing, Reply> {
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
    let (status, v) = env
        .gh
        .as_person(Method::GET, &format!("/repos/{repo}"), person.token(), None)
        .await
        .map_err(|e| fail(502, &e))?;
    let s = match status {
        200 => {
            let can = |p: &str| v["permissions"][p].as_bool() == Some(true);
            let can_read = true;
            Standing {
                can_read,
                can_file: v["has_issues"].as_bool() != Some(false)
                    && v["archived"].as_bool() != Some(true),
                private: v["private"].as_bool() != Some(false),
                triage: can("triage") || can("push") || can("maintain") || can("admin"),
            }
        }
        // GitHub hides a repository from a person who may not read it, so a
        // repository they cannot see is a private one.
        404 => Standing {
            can_read: false,
            can_file: false,
            private: true,
            triage: false,
        },
        s => return Err(refused(s, "read the repository")),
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
    body: String,
    /// The issue's address, as the tracker gives it.
    url: String,
    ticket: Ticket,
    has_pr: bool,
    cycle_started: bool,
    /// Each comment's author and body, oldest first.
    comments: Vec<(String, String)>,
}

/// Reads the issue and its timeline, and builds the ticket's state.
async fn seen(env: &Env<'_>, person: &Person, repo: &str, n: u64) -> Result<Seen, Reply> {
    let (status, issue) = env
        .gh
        .as_person(
            Method::GET,
            &format!("/repos/{repo}/issues/{n}"),
            person.token(),
            None,
        )
        .await
        .map_err(|e| fail(502, &e))?;
    if status != 200 {
        return Err(refused(status, "read the issue"));
    }
    if issue.get("pull_request").is_some() {
        return Err(fail(404, "that is a pull request, not an issue"));
    }
    let mut events: Vec<Value> = Vec::new();
    for page in 1..=TIMELINE_PAGES {
        let (status, v) = env
            .gh
            .as_person(
                Method::GET,
                &format!("/repos/{repo}/issues/{n}/timeline?per_page=100&page={page}"),
                person.token(),
                None,
            )
            .await
            .map_err(|e| fail(502, &e))?;
        if status != 200 {
            return Err(refused(status, "read the issue's history"));
        }
        let Some(items) = v.as_array() else {
            return Err(fail(502, "GitHub's history of the issue could not be read"));
        };
        let last = items.len() < 100;
        events.extend(items.iter().cloned());
        if last {
            break;
        }
        if page == TIMELINE_PAGES {
            // Fail closed: a history that long is not read to its end, so
            // nothing is said of it.
            return Err(fail(502, "the issue's history is too long to read"));
        }
    }
    let mut comments: Vec<(u64, String, String)> = Vec::new();
    let mut ready_at = None;
    let mut cycle_started = false;
    let mut has_pr = false;
    for (i, e) in events.iter().enumerate() {
        let at = i as u64;
        match e["event"].as_str() {
            Some("commented") => {
                let by = e["user"]["login"]
                    .as_str()
                    .or_else(|| e["actor"]["login"].as_str())
                    .unwrap_or("");
                comments.push((
                    at,
                    by.to_owned(),
                    e["body"].as_str().unwrap_or("").to_owned(),
                ));
            }
            Some("labeled") => {
                let name = e["label"]["name"].as_str().unwrap_or("");
                if name == label::READY {
                    ready_at = Some(at);
                }
                if label::CYCLE.contains(&legacy::mark_of(name)) {
                    cycle_started = true;
                }
            }
            Some("cross-referenced") if e["source"]["issue"]["pull_request"].is_object() => {
                has_pr = true;
            }
            Some("connected") => has_pr = true,
            _ => {}
        }
    }
    // The labels as marks and each comment's hold marker, through the
    // adapter's words until the wizard reads through the ports (I4, slice
    // 20b).
    let marks = legacy::marks(
        issue["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| l["name"].as_str()),
    );
    let hold_name =
        MarkName::new(ticket::HOLD).map_err(|_| fail(500, "the hold marker has no name"))?;
    let read: Vec<(u64, &str, Vec<_>, String)> = comments
        .iter()
        .map(|(at, by, body)| {
            let (markers, text) = legacy::read(body, &[&hold_name]);
            (*at, by.as_str(), markers, text)
        })
        .collect();
    let refs: Vec<ticket::Said<'_>> = read
        .iter()
        .map(|(at, author, markers, body)| ticket::Said {
            at: *at,
            author,
            markers,
            body,
        })
        .collect();
    let hold = ticket::hold_live(&refs, ready_at);
    let now = ticket::read(&marks, &[], false, hold.as_ref());
    // A cycle label on the issue now counts, whatever the timeline held.
    let cycle_started = cycle_started || label::CYCLE.iter().any(|l| marks.contains(l));
    Ok(Seen {
        open: issue["state"].as_str() == Some("open"),
        author: issue["user"]["login"].as_str().unwrap_or("").to_owned(),
        title: issue["title"].as_str().unwrap_or("").to_owned(),
        body: issue["body"].as_str().unwrap_or("").to_owned(),
        url: issue["html_url"].as_str().unwrap_or("").to_owned(),
        ticket: now,
        has_pr,
        cycle_started,
        comments: comments.into_iter().map(|(_, by, b)| (by, b)).collect(),
    })
}

/// Whether `login` may withdraw the issue and change it, as the ticket page
/// shows it: from the board's read of the ticket and the state the page
/// derived from it, so the page reads the ticket once. `triage` is what
/// GitHub said of the person and the repository. Pure, so the rule has its
/// own test. A press reads the issue again with the person's token before
/// it acts.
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
    // A pull request that closes it, in any state, or one that names it.
    let has_pr = !item.changes.items.is_empty() || !item.ticket.mentioned_by.is_empty();
    let cycle_started = label::CYCLE
        .iter()
        .any(|l| item.ticket.digest.marks.contains(l))
        || item
            .ticket
            .history
            .items
            .iter()
            .any(|e| matches!(&e.what, Happened::Marked(m) if label::CYCLE.contains(m)));
    (
        ticket::may_withdraw(now, has_pr, cycle_started),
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
/// there; Obeya's `/obeya/who` answers with it too.
pub async fn who(env: &Env<'_>, query: &str, person: &Person) -> Reply {
    let Some(factory) = param(query, "factory").filter(|f| !f.is_empty()) else {
        return ok(json!({ "login": person.login }));
    };
    let repo = match repo_of(env, factory) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let s = match standing(env, person, factory, repo).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let mut out = json!({
        "login": person.login,
        "can_read": s.can_read,
        "can_file": s.can_file,
        "visibility": if s.private { "private" } else { "public" },
    });
    if let Some(n) = param(query, "number") {
        let Some(n) = n.parse::<u64>().ok().filter(|n| *n > 0) else {
            return fail(400, "the number is not an issue's number");
        };
        let (w, c) = match may_walk_back(env, person, repo, &s, n).await {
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
    let repo = repo_of(env, factory)?;
    let s = standing(env, person, factory, repo).await?;
    Ok(s.can_read.then_some(s.triage))
}

async fn may_walk_back(
    env: &Env<'_>,
    person: &Person,
    repo: &str,
    s: &Standing,
    n: u64,
) -> Result<(bool, bool), Reply> {
    if !s.can_read {
        return Ok((false, false));
    }
    let t = seen(env, person, repo, n).await?;
    Ok((t.may_withdraw(person, s), t.may_change(person, s)))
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
    let repo = match repo_of(env, factory) {
        Ok(r) => r,
        Err(r) => return r,
    };
    let s = match standing(env, person, factory, repo).await {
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
            match found(env, person, repo, title, &body, at).await {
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
    let issue = json!({ "title": title, "body": body });
    let (status, made) = match env
        .gh
        .as_person(
            Method::POST,
            &format!("/repos/{repo}/issues"),
            person.token(),
            Some(issue),
        )
        .await
    {
        Ok(a) => a,
        // The answer is unknown: the row stays pending.
        Err(e) => return fail(502, &e),
    };
    if status >= 500 {
        // A server or proxy failure can follow the issue's creation: the row
        // stays pending and a retry looks first.
        return refused(status, "open the issue");
    }
    if status != 201 {
        // GitHub refused and made nothing.
        if let Err(e) = env.store.forget_filed(factory, login, draft) {
            return fail(500, &e);
        }
        return refused(status, "open the issue");
    }
    let (Some(number), Some(url)) = (made["number"].as_u64(), made["html_url"].as_str()) else {
        return fail(502, "GitHub's answer to the new issue could not be read");
    };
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

/// The issue the person's earlier press made, if GitHub has it: their latest
/// issues made at or after the press (less a minute for clocks), matched on
/// the title and the wizard's first line. A row with no time matches nothing.
async fn found(
    env: &Env<'_>,
    person: &Person,
    repo: &str,
    title: &str,
    body: &str,
    since: Option<i64>,
) -> Result<Option<(u64, String)>, Reply> {
    let path = format!(
        "/repos/{repo}/issues?creator={}&state=all&sort=created&direction=desc&per_page=30",
        person.login
    );
    let (status, v) = env
        .gh
        .as_person(Method::GET, &path, person.token(), None)
        .await
        .map_err(|e| fail(502, &e))?;
    if status != 200 {
        return Err(refused(status, "look for the issue"));
    }
    let first = body.lines().next().unwrap_or("");
    let Some(since) = since else { return Ok(None) };
    let late = |i: &Value| {
        i["created_at"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            .is_some_and(|t| t.timestamp() >= since - 60)
    };
    Ok(v.as_array().into_iter().flatten().find_map(|i| {
        let same = i.get("pull_request").is_none()
            && late(i)
            && i["title"].as_str() == Some(title)
            && i["body"]
                .as_str()
                .is_some_and(|b| b.lines().next() == Some(first));
        match (same, i["number"].as_u64(), i["html_url"].as_str()) {
            (true, Some(number), Some(url)) => Some((number, url.to_owned())),
            _ => None,
        }
    }))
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
    let s = standing(env, person, factory, &repo).await?;
    if !s.can_read {
        return Err(fail(403, &format!("you cannot read {repo}")));
    }
    let t = seen(env, person, &repo, n).await?;
    Ok((repo, n, t, s))
}

async fn withdraw(env: &Env<'_>, v: &Value, person: &Person) -> Reply {
    let reason = match reason_of(text(v, "reason").unwrap_or("")) {
        Ok(r) => r,
        Err(e) => return fail(400, &e),
    };
    let (repo, n, t, s) = match target(env, v, person).await {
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
    let comment = json!({ "body": format!("{mine} {reason}") });
    if !commented {
        match env
            .gh
            .as_person(
                Method::POST,
                &format!("/repos/{repo}/issues/{n}/comments"),
                person.token(),
                Some(comment),
            )
            .await
        {
            Ok((201, _)) => {}
            Ok((status, _)) => return refused(status, "comment on the issue"),
            Err(e) => return fail(502, &e),
        }
    }
    match env
        .gh
        .as_person(
            Method::PATCH,
            &format!("/repos/{repo}/issues/{n}"),
            person.token(),
            Some(json!({ "state": "closed", "state_reason": "not_planned" })),
        )
        .await
    {
        Ok((200, _)) => ok(json!({ "number": n, "closed": true })),
        Ok((status, _)) => refused(status, "close the issue"),
        Err(e) => fail(502, &e),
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
    let (repo, n, t, s) = match target(env, v, person).await {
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
    let factory = text(v, "factory").unwrap_or("");
    match save(env, &repo, n, &t, title, body, person, factory).await {
        Ok(saved) => ok(json!({ "number": n, "changed": saved.is_some() })),
        Err(r) => r,
    }
}

/// Writes `title` and `body` to issue `n` as the person, once the caller
/// checked they may: Some with the issue's address when it changed, None
/// when the text was the same and nothing was written.
#[allow(clippy::too_many_arguments)]
async fn save(
    env: &Env<'_>,
    repo: &str,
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
    let url = match env
        .gh
        .as_person(
            Method::PATCH,
            &format!("/repos/{repo}/issues/{n}"),
            person.token(),
            Some(json!({ "title": title, "body": body })),
        )
        .await
    {
        Ok((200, v)) => v["html_url"].as_str().unwrap_or(&t.url).to_owned(),
        Ok((status, _)) => return Err(refused(status, "change the issue")),
        Err(e) => return Err(fail(502, &e)),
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
/// point of this workshop's in between. The tracker takes no condition on
/// a write, so only an edit made on the tracker itself between that read
/// and the write could be lost.
/// The answer is `{"ok": true, "url"}`.
pub async fn append(env: &Env<'_>, factory: &str, n: u64, point: &str, person: &Person) -> Reply {
    let v = json!({ "factory": factory, "number": n });
    let _adding = env.kept.adding.lock().await;
    let (repo, n, t, s) = match target(env, &v, person).await {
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
    match save(env, &repo, n, &t, &t.title, &body, person, factory).await {
        Ok(url) => ok(json!({ "ok": true, "url": url.unwrap_or(t.url) })),
        Err(r) => r,
    }
}
