//! GitHub as the chat reads and writes it, as the chat's own App: its
//! installation token, the factory's open issues shaped into the queue's
//! view, and `tehas:next` kept on what the queue rule picks. The only label
//! written here is `tehas:next` (the queue only sorts). No token is put in a
//! URL, a log line or an error.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use queue::pull::{self, Mark};
use queue::{Epic, Item, Order, Pin, State, View};
use serde_json::{Value, json};

use crate::line::{Kind, Line};

/// The one label the queue sets and clears.
pub const NEXT: &str = "tehas:next";
const READY: &str = "tehas:ready";
const RUNNING: &str = "tehas:running";
const PLANNING: &str = "tehas:planning";
const BLOCKED: &str = "tehas:blocked";
const EPIC: &str = "epic";
const MARKER: &str = "tehas:blocked by=";
/// The marker as the dispatcher reads it: only inside an HTML comment.
const HOLD: &str = "<!-- tehas:blocked by=";
const HOLD_END: &str = " -->";
/// tehas reads up to 20 numbers from a marker.
const MARKER_MAX: usize = 20;
/// Labels of the flows the dispatcher keeps a tehas:blocked issue out of
/// its ready list for.
const FLOWS: [&str; 7] = [
    RUNNING,
    "tehas:awaiting-merge",
    "tehas:question",
    PLANNING,
    "tehas:refreshing",
    "tehas:plan",
    "tehas:refine",
];

const API: &str = "https://api.github.com";
const AGENT: &str = "tehas-industry-foreman";
const TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_MAX: usize = 16 << 20;
/// A token is minted again this long before GitHub says it expires, so none
/// runs out in the middle of a pass.
const RENEW_BEFORE: u64 = 5 * 60;
/// The dispatcher reads the newest marker among an issue's last 100
/// comments, so the same 100 are read here. With them, 50 issues a page
/// keeps a page well under GitHub's node limit.
const ISSUES_QUERY: &str = "query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 50, after: $after, states: OPEN, orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage endCursor }
      nodes { __typename number title state body
        labels(first: 50) { nodes { name } }
        subIssues(first: 50) { nodes { number } }
        comments(last: 100) { nodes { author { login } editor { login } body } }
        closedByPullRequestsReferences(first: 5, includeClosedPrs: false) { nodes { number headRefName
          labels(first: 50) { nodes { name } } } }
      } } } }";

/// The achievements read: the issues closed since `$since`, with what a card
/// needs and the merged pull requests that closed each. One query a factory,
/// paged, as `issues` is. 25 issues a page keeps a page under GitHub's node
/// limit with two pull requests and 50 labels apiece.
const CLOSED_QUERY: &str = "query($owner: String!, $name: String!, $since: GitTimestamp!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 25, after: $after, states: CLOSED, orderBy: {field: CLOSED_AT, direction: DESC}, filter: {closedSince: $since}) {
      pageInfo { hasNextPage endCursor }
      nodes { __typename number title state body closedAt stateReason
        labels(first: 50) { nodes { name } }
        subIssues(first: 50) { nodes { number } }
        closedByPullRequestsReferences(first: 2, includeClosedPrs: true) { nodes { number mergedAt additions deletions } }
      } } } }";

/// How many pages the closed issues query may be answered before the read
/// gives up. `hasNextPage` and `endCursor` come from the answer, so without a
/// ceiling an answer that repeats - a proxy replaying one page, a GitHub edge
/// holding a stale payload, a caller's own bug - keeps this loop asking, and
/// the task that runs it asks forever. 40 pages of 25 is 1000 closes, past
/// any eight-day window a factory has.
const CLOSED_PAGES_MAX: usize = 40;

/// The nodes of a GraphQL connection, none when it is missing.
fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

fn labels_of(issue: &Value) -> BTreeSet<&str> {
    nodes(&issue["labels"])
        .filter_map(|l| l["name"].as_str())
        .collect()
}

/// A login in one form. GraphQL names an app `<slug>` and the settings
/// `<slug>[bot]`.
fn bare(login: &str) -> &str {
    login.strip_suffix("[bot]").unwrap_or(login)
}

/// The numbers of the first marker in `body`, none when it has none that
/// reads. This is the adapter's looser reading, for an epic's parts.
fn marker(body: &str) -> Option<Vec<u64>> {
    let at = body.find(MARKER)? + MARKER.len();
    let rest = &body[at..];
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == ','))
        .unwrap_or(rest.len());
    let numbers: Vec<u64> = rest[..end]
        .split(',')
        .filter_map(|n| n.parse().ok())
        .filter(|n| *n > 0)
        .take(MARKER_MAX)
        .collect();
    (!numbers.is_empty()).then_some(numbers)
}

/// The numbers of the newest comment with a marker that `counts`.
fn last_marker(issue: &Value, counts: impl Fn(&Value) -> bool) -> Option<Vec<u64>> {
    nodes(&issue["comments"])
        .filter(|c| counts(c))
        .filter_map(|c| marker(c["body"].as_str().unwrap_or("")))
        .last()
}

/// The numbers of the first marker in `body` that reads as tehas's
/// `blockers` reads one: `<!-- tehas:blocked by=12,34 -->`, each number 1
/// to 9 digits with no leading zero, at most 20. Prose that names the
/// marker is not one.
fn hold(body: &str) -> Option<Vec<u64>> {
    let mut from = 0;
    while let Some(i) = body[from..].find(HOLD) {
        from += i + HOLD.len();
        let rest = &body[from..];
        let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b',')
            .count();
        if !rest[len..].starts_with(HOLD_END) {
            continue;
        }
        let parts: Vec<&str> = rest[..len].split(',').collect();
        let ok = parts.len() <= MARKER_MAX
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.len() <= 9 && !p.starts_with('0'));
        if ok {
            return Some(parts.iter().filter_map(|p| p.parse().ok()).collect());
        }
    }
    None
}

/// What holds a blocked issue, as the dispatcher's `blocked_ok` reads it.
/// It takes the newest comment by one of `markers` that carries a marker,
/// and holds on nothing it can name when there is none, when someone else
/// edited it, or when it does not read.
fn held_by(issue: &Value, markers: &BTreeSet<String>) -> Option<Vec<u64>> {
    fn login(v: &Value) -> Option<&str> {
        v["login"].as_str().map(bare)
    }
    let newest = nodes(&issue["comments"])
        .filter(|c| {
            c["body"]
                .as_str()
                .is_some_and(|b| b.contains("<!-- tehas:blocked"))
                && login(&c["author"]).is_some_and(|a| markers.iter().any(|m| bare(m) == a))
        })
        .last()?;
    if !newest["editor"].is_null() && login(&newest["editor"]) != login(&newest["author"]) {
        return None;
    }
    hold(newest["body"].as_str().unwrap_or(""))
}

/// The `#N` of a body's list items, in order.
fn list_items(body: &str) -> Vec<u64> {
    body.lines()
        .filter(|line| {
            let t = line.trim_start();
            if t.starts_with("- ") || t.starts_with("* ") {
                return true;
            }
            let digits = t.bytes().take_while(u8::is_ascii_digit).count();
            digits > 0 && t[digits..].starts_with(". ")
        })
        .flat_map(|line| {
            line.split('#').skip(1).filter_map(|s| {
                let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
                s[..end].parse::<u64>().ok().filter(|n| *n > 0)
            })
        })
        .collect()
}

fn unique(numbers: Vec<u64>) -> Vec<u64> {
    let mut seen = BTreeSet::new();
    numbers.into_iter().filter(|n| seen.insert(*n)).collect()
}

/// An epic's parts in order, by the rule the adapter's `chain` uses: its
/// sub-issues, else the numbers of its last blocked marker, else the `#N`
/// of its body's list items. As in `chain`, a marker by any account gives
/// the parts: this is the epic's shape, not a hold.
pub fn parts(epic: &Value) -> Vec<u64> {
    let sub: Vec<u64> = nodes(&epic["subIssues"])
        .filter_map(|n| n["number"].as_u64())
        .collect();
    if !sub.is_empty() {
        return unique(sub);
    }
    if let Some(mark) = last_marker(epic, |_| true) {
        return unique(mark);
    }
    unique(list_items(epic["body"].as_str().unwrap_or("")))
}

/// The pull request of the issue's own cycle, when it is stuck by the title
/// rule. The labels decide, not the title, which lags until the next pass or
/// poll has written it.
fn stuck_pull(issue: &Value) -> Option<u64> {
    let number = issue["number"].as_u64()?;
    let labels = labels_of(issue);
    nodes(&issue["closedByPullRequestsReferences"])
        .filter(|p| pull::issue_of(p["headRefName"].as_str().unwrap_or("")) == Some(number))
        .find(|p| pull::mark(&labels, &labels_of(p)) == Mark::Halt)
        .and_then(|p| p["number"].as_u64())
}

/// Where one open issue stands for the queue. `reserved` is `MW_RESERVED`;
/// `open` the open issues, which a blocker must be among to hold; `markers`
/// the accounts whose blocked marker tehas counts (its allowed labellers
/// and the millwright).
pub fn state(
    issue: &Value,
    reserved: &BTreeSet<u64>,
    open: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
) -> State {
    let number = issue["number"].as_u64().unwrap_or(0);
    let labels = labels_of(issue);
    let in_review = nodes(&issue["closedByPullRequestsReferences"])
        .next()
        .is_some();
    if let Some(pull) = stuck_pull(issue) {
        return State::Stuck(pull);
    }
    if reserved.contains(&number) || in_review {
        return State::Reserved;
    }
    if labels.contains(RUNNING) {
        return State::Running;
    }
    if labels.contains(PLANNING) {
        return State::Planning;
    }
    // As the dispatcher reads it: the label holds, and only a marker it
    // counts says on what. Without one, tehas holds the issue all the same.
    if labels.contains(BLOCKED) {
        match held_by(issue, markers) {
            None => return State::Waits(Vec::new()),
            Some(on) => {
                let on: Vec<u64> = on.into_iter().filter(|b| open.contains(b)).collect();
                if !on.is_empty() {
                    return State::Waits(on);
                }
            }
        }
    }
    // The dispatcher starts an issue labelled tehas:blocked in no other flow
    // once its blockers are closed, as if it carried tehas:ready.
    let blocked_alone = labels.contains(BLOCKED) && !FLOWS.iter().any(|f| labels.contains(f));
    if labels.contains(READY) || blocked_alone {
        State::CanStart
    } else {
        State::NeedsApproval
    }
}

fn title(issue: &Value) -> String {
    issue["title"].as_str().unwrap_or("").to_owned()
}

/// The queue's view of a factory's open issues. An epic is an open issue
/// with sub-issues or the label `epic`; a part of an open epic is in that
/// epic (the lowest numbered, when two name it); every other open issue is
/// loose. Pull requests are left out.
pub fn view(issues: &[Value], reserved: &BTreeSet<u64>, markers: &BTreeSet<String>) -> View {
    let mut by_number: BTreeMap<u64, &Value> = BTreeMap::new();
    for i in issues {
        let is_issue = i["__typename"].as_str().is_none_or(|t| t == "Issue");
        let is_open = i["state"].as_str().is_none_or(|s| s == "OPEN");
        if let Some(n) = i["number"].as_u64()
            && is_issue
            && is_open
        {
            by_number.insert(n, i);
        }
    }
    let open: BTreeSet<u64> = by_number.keys().copied().collect();
    let epic_numbers: BTreeSet<u64> = by_number
        .iter()
        .filter(|(_, i)| nodes(&i["subIssues"]).next().is_some() || labels_of(i).contains(EPIC))
        .map(|(n, _)| *n)
        .collect();

    let item = |n: u64| Item {
        issue: n,
        title: title(by_number[&n]),
        state: state(by_number[&n], reserved, &open, markers),
    };
    let mut placed = BTreeSet::new();
    let mut epics = BTreeMap::new();
    for &e in &epic_numbers {
        let parts = parts(by_number[&e])
            .into_iter()
            .filter(|p| open.contains(p) && !epic_numbers.contains(p) && placed.insert(*p))
            .map(item)
            .collect();
        epics.insert(
            e,
            Epic {
                epic: e,
                title: title(by_number[&e]),
                parts,
            },
        );
    }
    let loose = open
        .iter()
        .filter(|n| !epic_numbers.contains(n) && !placed.contains(n))
        .map(|&n| (n, item(n)))
        .collect();
    View { epics, loose }
}

/// `owner/name`, checked before it goes into a URL or a query.
fn split_repo(repo: &str) -> Result<(&str, &str), String> {
    let ok = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    match repo.split_once('/') {
        Some((owner, name)) if ok(owner) && ok(name) => Ok((owner, name)),
        _ => Err(format!("{repo:?} is not owner/name")),
    }
}

/// A GitHub time, `YYYY-MM-DDTHH:MM:SSZ`, of seconds since the epoch: the
/// form `closedSince` takes, and the form [`epoch_of`] reads back. None for a
/// second no UTC date names.
fn github_stamp(seconds: u64) -> Option<String> {
    chrono::DateTime::from_timestamp(i64::try_from(seconds).ok()?, 0)
        .map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// Seconds since the epoch of a GitHub time, `YYYY-MM-DDTHH:MM:SSZ`.
fn epoch_of(t: &str) -> Option<u64> {
    let b = t.as_bytes();
    if b.len() != 20 || b[4] != b'-' || b[7] != b'-' || b[10] != b'T' || b[19] != b'Z' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| t.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || hh > 23 || mm > 59 || ss > 60 {
        return None;
    }
    // Days from the civil date, by Howard Hinnant's algorithm.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss).ok()
}

/// A token in hand and when GitHub says it expires.
struct Token {
    value: String,
    expires: u64,
}

/// GitHub as the chat's App, through one of its installations.
pub struct Gh {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    api: String,
    app_id: u64,
    installation: u64,
    pem: String,
    token: Mutex<Option<Token>>,
}

// The key and the token are left out, so a log line of a Gh holds neither
// (rule 5).
impl fmt::Debug for Gh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gh")
            .field("api", &self.api)
            .field("app_id", &self.app_id)
            .field("installation", &self.installation)
            .finish_non_exhaustive()
    }
}

impl Gh {
    pub fn new(app_id: u64, installation: u64, pem: String) -> Gh {
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .build();
        Gh {
            client: Client::builder(TokioExecutor::new()).build(https),
            api: API.to_owned(),
            app_id,
            installation,
            pem,
            token: Mutex::new(None),
        }
    }

    /// The same App against another API root, such as a test's fake.
    pub fn with_api(mut self, api: &str) -> Gh {
        api.trim_end_matches('/').clone_into(&mut self.api);
        self
    }

    /// The installation token, minted with the App's JWT and kept until five
    /// minutes before it expires.
    pub async fn token(&self) -> Result<String, String> {
        let now = github_app::now();
        if let Some(t) = &*self
            .token
            .lock()
            .map_err(|_| "the token lock is poisoned")?
            && now + RENEW_BEFORE < t.expires
        {
            return Ok(t.value.clone());
        }
        let jwt = github_app::jwt(self.app_id, &self.pem, now)?;
        let url = format!(
            "{}/app/installations/{}/access_tokens",
            self.api, self.installation
        );
        let (status, body) = self.ask(Method::POST, &url, &jwt, None).await?;
        if status != 201 {
            return Err(format!(
                "GitHub did not give the App's installation token ({status})"
            ));
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| "GitHub's answer with the token could not be read".to_owned())?;
        let value = v["token"]
            .as_str()
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or("GitHub's answer has no token")?
            .to_owned();
        let expires = v["expires_at"]
            .as_str()
            .and_then(epoch_of)
            .ok_or("GitHub's answer does not say when the token expires")?;
        *self
            .token
            .lock()
            .map_err(|_| "the token lock is poisoned")? = Some(Token {
            value: value.clone(),
            expires,
        });
        Ok(value)
    }

    async fn ask(
        &self,
        method: Method,
        url: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<(u16, Bytes), String> {
        // The URL holds no token, so an error may name it.
        let what = format!("{method} {}", url.strip_prefix(&self.api).unwrap_or(url));
        let mut auth = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| format!("{what}: the token is not a header value"))?;
        auth.set_sensitive(true);
        let mut req = Request::builder()
            .method(method)
            .uri(url)
            .header(header::USER_AGENT, AGENT)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28")
            .header(header::AUTHORIZATION, auth);
        if body.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/json");
        }
        let req = req
            .body(Full::new(Bytes::from(
                body.map(|b| b.to_string()).unwrap_or_default(),
            )))
            .map_err(|_| format!("{what}: the request could not be made"))?;
        let answer = async {
            let resp = self
                .client
                .request(req)
                .await
                .map_err(|_| format!("{what}: GitHub could not be reached"))?;
            let status = resp.status().as_u16();
            let body = Limited::new(resp.into_body(), ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| format!("{what}: GitHub's answer could not be read"))?
                .to_bytes();
            Ok((status, body))
        };
        tokio::time::timeout(TIMEOUT, answer)
            .await
            .map_err(|_| format!("{what}: GitHub did not answer in time"))?
    }

    /// The repository's open issues, every page: number, title, state,
    /// body, labels, sub-issues, the last 100 comments with their authors,
    /// and the open pull requests that close each.
    pub async fn issues(&self, repo: &str) -> Result<Vec<Value>, String> {
        let (owner, name) = split_repo(repo)?;
        let token = self.token().await?;
        let url = format!("{}/graphql", self.api);
        let mut out = Vec::new();
        let mut after = Value::Null;
        loop {
            let query = json!({
                "query": ISSUES_QUERY,
                "variables": {"owner": owner, "name": name, "after": after},
            });
            let (status, body) = self.ask(Method::POST, &url, &token, Some(query)).await?;
            if status != 200 {
                return Err(format!("GitHub answered {status} to the issues query"));
            }
            let v: Value = serde_json::from_slice(&body)
                .map_err(|_| "GitHub's answer to the issues query could not be read".to_owned())?;
            if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
                let why = e["message"].as_str().unwrap_or("no message");
                return Err(format!("the issues query failed: {why}"));
            }
            let issues = &v["data"]["repository"]["issues"];
            let page = issues["nodes"]
                .as_array()
                .ok_or("the issues query gave no issues")?;
            out.extend(page.iter().cloned());
            let more = issues["pageInfo"]["hasNextPage"].as_bool() == Some(true);
            match issues["pageInfo"]["endCursor"].as_str() {
                Some(c) if more => after = Value::from(c),
                _ if more => return Err("the issues query gave no next page".into()),
                _ => return Ok(out),
            }
        }
    }

    /// The repository's issues closed since `since` (seconds since the
    /// epoch), every page: number, title, state, body, `closedAt`,
    /// `stateReason`, labels, sub-issues, and the merged pull requests that
    /// closed each with their additions and deletions. The achievements
    /// read, once a factory every `ACHIEVEMENTS_EVERY`.
    pub async fn closed_issues(&self, repo: &str, since: u64) -> Result<Vec<Value>, String> {
        let (owner, name) = split_repo(repo)?;
        // Checked before the token is minted: a window no date names asks
        // nothing of GitHub at all.
        let since = github_stamp(since).ok_or("the window's start is not a GitHub time")?;
        let token = self.token().await?;
        let url = format!("{}/graphql", self.api);
        let mut out = Vec::new();
        let mut after = Value::Null;
        // The cursors already asked for: `endCursor` comes from the answer, so
        // it is checked against those. The page count is this side's own.
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for pages in 1..=CLOSED_PAGES_MAX {
            let query = json!({
                "query": CLOSED_QUERY,
                "variables": {"owner": owner, "name": name, "since": since, "after": after},
            });
            let (status, body) = self.ask(Method::POST, &url, &token, Some(query)).await?;
            if status != 200 {
                return Err(format!(
                    "GitHub answered {status} to the closed issues query"
                ));
            }
            let v: Value = serde_json::from_slice(&body).map_err(|_| {
                "GitHub's answer to the closed issues query could not be read".to_owned()
            })?;
            if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
                let why = e["message"].as_str().unwrap_or("no message");
                return Err(format!("the closed issues query failed: {why}"));
            }
            let closed = &v["data"]["repository"]["issues"];
            let page = closed["nodes"]
                .as_array()
                .ok_or("the closed issues query gave no issues")?;
            out.extend(page.iter().cloned());
            let more = closed["pageInfo"]["hasNextPage"].as_bool() == Some(true);
            if !more {
                return Ok(out);
            }
            // A page that says there is another must name a cursor this read
            // has not asked with yet: the same cursor twice asks the same page
            // again, which is the loop that never ends. The cursor is asked
            // for before the page bound is reported, so a reason never says
            // "too many pages" of a read that was really stuck on one page.
            let cursor = closed["pageInfo"]["endCursor"].as_str();
            let next = match cursor {
                Some(c) if seen.insert(c.to_owned()) => c.to_owned(),
                Some(_) => return Err("the closed issues query repeated its page".into()),
                None => return Err("the closed issues query gave no next page".into()),
            };
            after = Value::from(next);
            if pages == CLOSED_PAGES_MAX {
                return Err(format!(
                    "the closed issues query gave more than {CLOSED_PAGES_MAX} pages"
                ));
            }
        }
        unreachable!("the page bound returns")
    }

    /// The open issues that carry `tehas:next`.
    pub async fn next_labels(&self, repo: &str) -> Result<BTreeSet<u64>, String> {
        split_repo(repo)?;
        let token = self.token().await?;
        let mut out = BTreeSet::new();
        for page in 1.. {
            let url = format!(
                "{}/repos/{repo}/issues?state=open&labels=tehas%3Anext&per_page=100&page={page}",
                self.api
            );
            let (status, body) = self.ask(Method::GET, &url, &token, None).await?;
            if status != 200 {
                return Err(format!(
                    "GitHub answered {status} to the list of {NEXT} issues"
                ));
            }
            let v: Value = serde_json::from_slice(&body)
                .map_err(|_| format!("the list of {NEXT} issues could not be read"))?;
            let items = v
                .as_array()
                .ok_or_else(|| format!("the list of {NEXT} issues is not a list"))?;
            out.extend(
                items
                    .iter()
                    .filter(|i| i.get("pull_request").is_none_or(Value::is_null))
                    .filter_map(|i| i["number"].as_u64()),
            );
            if items.len() < 100 {
                break;
            }
        }
        Ok(out)
    }

    pub async fn add_next(&self, repo: &str, n: u64) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.token().await?;
        let url = format!("{}/repos/{repo}/issues/{n}/labels", self.api);
        let (status, _) = self
            .ask(Method::POST, &url, &token, Some(json!({"labels": [NEXT]})))
            .await?;
        match status {
            200 | 201 => Ok(()),
            s => Err(format!("GitHub answered {s} to {NEXT} on #{n}")),
        }
    }

    pub async fn remove_next(&self, repo: &str, n: u64) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.token().await?;
        let url = format!("{}/repos/{repo}/issues/{n}/labels/tehas%3Anext", self.api);
        let (status, _) = self.ask(Method::DELETE, &url, &token, None).await?;
        match status {
            // 404: the issue no longer has the label, which is the aim.
            200 | 204 | 404 => Ok(()),
            s => Err(format!("GitHub answered {s} to taking {NEXT} off #{n}")),
        }
    }
}

/// What one sync saw and changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncReport {
    pub view: View,
    /// What the rule picked: the issues that carry `tehas:next` now.
    pub next: Vec<u64>,
    pub added: Vec<u64>,
    pub removed: Vec<u64>,
    /// One note per `tehas:next` taken off, for the factory's chat.
    pub notes: Vec<Line>,
}

/// How many cycles the factory says are running, from `factory_status`.
/// An answer without a status, or of another repository, is refused, and
/// the labels are left as they are.
fn running(status: &Value, repo: &str) -> Result<u32, String> {
    status["status"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("factory_status: the answer has no status")?;
    if let Some(r) = status["repo"].as_str()
        && !r.is_empty()
        && !r.eq_ignore_ascii_case(repo)
    {
        return Err(format!(
            "factory_status is of {r}, not {repo}: the MCP setting names another factory"
        ));
    }
    let cycles = status["cycles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["running"].as_bool() == Some(true))
        .count();
    let building = match &status["queue"]["building"] {
        Value::Number(n) => usize::try_from(n.as_u64().unwrap_or(0)).unwrap_or(usize::MAX),
        Value::Array(a) => a.len(),
        _ => 0,
    };
    Ok(u32::try_from(cycles.max(building)).unwrap_or(u32::MAX))
}

fn names(ns: &[u64]) -> String {
    ns.iter()
        .map(|n| format!("#{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Why `tehas:next` came off `n`, for the chat, or `None` when that is no
/// news. tehas leaves the label on an issue it starts, so a running issue
/// loses it on the next sync, and a reserved one never had a turn.
fn why_off(n: u64, view: &View, want: &[u64]) -> Option<String> {
    match view.state(n) {
        Some(State::Running | State::Planning | State::Reserved | State::Stuck(_)) => None,
        Some(State::CanStart) if want.is_empty() => Some("no slot is free for it now".to_owned()),
        Some(State::CanStart) => Some(format!("the queue puts {} first", names(want))),
        None if view.epics.contains_key(&n) => {
            Some("it is an epic, and only its parts start".to_owned())
        }
        _ => queue::held_back(&Pin::Issue(n), view),
    }
}

/// Puts `tehas:next` on what the queue rule picks for `order` and takes it
/// off every other open issue. `factory_status` is read first: when it
/// cannot be read, no label changes. `markers` are the accounts whose
/// blocked marker tehas counts.
pub async fn sync(
    gh: &Gh,
    mcp: &mcp::Client,
    repo: &str,
    order: &Order,
    lanes: u32,
    reserved: &BTreeSet<u64>,
    markers: &BTreeSet<String>,
) -> Result<SyncReport, String> {
    let status = mcp
        .call("factory_status", json!({}))
        .await
        .map_err(|e| format!("the factory's status could not be read: {e}"))?;
    let running = running(&status, repo)?;
    let issues = gh.issues(repo).await?;
    let view = view(&issues, reserved, markers);
    let marked = gh.next_labels(repo).await?;
    // An issue the stored order has not met yet still gets a place in it.
    let order = queue::reconcile(order, &view);
    let want = queue::pick(&order, &view, lanes, running);
    let changes = queue::labels(&want, &marked);

    for &n in &changes.add {
        gh.add_next(repo, n).await?;
    }
    let at = i64::try_from(github_app::now()).unwrap_or(i64::MAX);
    let mut notes = Vec::new();
    for &n in &changes.remove {
        gh.remove_next(repo, n).await?;
        if let Some(why) = why_off(n, &view, &want) {
            notes.push(Line {
                kind: Kind::Note,
                text: format!("I took {NEXT} off #{n}: {why}"),
                links: Vec::new(),
                at,
            });
        }
    }
    Ok(SyncReport {
        view,
        next: want,
        added: changes.add,
        removed: changes.remove,
        notes,
    })
}

/// `gh`'s configuration in `dir` (its `GH_CONFIG_DIR`) with `token`. The
/// pi process's `gh` reads it on each call, so a renewed token reaches it
/// without a restart. The files are mode 600 and replaced atomically, so
/// `gh` never reads half of one.
pub fn write_gh_config(dir: &Path, token: &str) -> io::Result<()> {
    // A token is one word; anything else could add lines to the file.
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the token is empty or not one word",
        ));
    }
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    // Version 1 tells gh the hosts file is in its current form. Without it
    // gh migrates the file, which needs the account's name, and an App's
    // installation token cannot give it.
    replace(&dir.join("config.yml"), "version: \"1\"\n")?;
    replace(
        &dir.join("hosts.yml"),
        &format!("github.com:\n    oauth_token: {token}\n    git_protocol: https\n"),
    )
}

fn replace(path: &Path, text: &str) -> io::Result<()> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let tmp = path.with_file_name(format!(".{name}.tmp"));
    let _ = fs::remove_file(&tmp);
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_times_are_read() {
        assert_eq!(epoch_of("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch_of("2026-10-29T12:30:05Z"), Some(1_793_277_005));
        assert_eq!(epoch_of("2000-02-29T00:00:00Z"), Some(951_782_400));
        assert_eq!(epoch_of("2026-10-29 12:30:05"), None);
        assert_eq!(epoch_of("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn markers_read_as_tehas_writes_them() {
        assert_eq!(
            marker("<!-- tehas:blocked by=12,34 -->"),
            Some(vec![12, 34])
        );
        assert_eq!(marker("tehas:blocked by=,"), None);
        assert_eq!(marker("no marker"), None);
    }

    /// The window's start as `closedSince` takes it, and the reading back of
    /// GitHub's own times: the two must be the same shape.
    #[test]
    fn github_times_are_written_as_they_are_read() {
        assert_eq!(github_stamp(0).unwrap(), "1970-01-01T00:00:00Z");
        assert_eq!(github_stamp(1_793_277_005).unwrap(), "2026-10-29T12:30:05Z");
        let t = 1_793_277_005;
        assert_eq!(epoch_of(&github_stamp(t).unwrap()), Some(t));
        // Past the last year chrono's clock can name a date of this shape.
        assert_eq!(github_stamp(u64::MAX), None);
    }
}
