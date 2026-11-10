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
use github_app::{App, Scope};
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request};
use hyper_rustls::HttpsConnector;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use queue::pull::{self, Mark};
use queue::ticket::{self, Hold};
use queue::{Epic, Item, Order, Pin, State, Unnamed, View};
use serde_json::{Value, json};

use crate::line::{Kind, Line};
use crate::tickets::{self, LabelEvent, Read};

/// The one label the queue sets and clears.
pub const NEXT: &str = "tehas:next";
const READY: &str = "tehas:ready";
const RUNNING: &str = "tehas:running";
const PLANNING: &str = "tehas:planning";
const BLOCKED: &str = "tehas:blocked";
const EPIC: &str = "epic";
/// What follows `tehas:blocked` in a marker, before its list.
const BY: &str = " by=";
/// The HTML comment a marker may be written in. It is not required.
const WRAP: &str = "<!-- ";
const WRAP_END: &str = " -->";
/// What the dispatcher's `blocked_ok` looks for to count a comment as a
/// hold: a wrapped marker.
const COUNTED: &str = "<!-- tehas:blocked";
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
/// The most pages of 100 closed pull requests [`Gh::merged_pulls`] reads at
/// once: far more than a factory merges between two reads.
const MERGED_PAGES_MAX: u32 = 20;
const AGENT: &str = "tehas-industry-workshop";
const TIMEOUT: Duration = Duration::from_secs(20);
const ANSWER_MAX: usize = 16 << 20;
/// A token is minted again this long before GitHub says it expires, so none
/// runs out in the middle of a pass.
const RENEW_BEFORE: u64 = 5 * 60;
/// The dispatcher reads the newest marker among an issue's last 100
/// comments, so the same 100 are read here, with when each was made for the
/// hold comments. The last 100 label events say who set each label and when.
/// With them, 50 issues a page keeps a page well under GitHub's node limit.
const ISSUES_QUERY: &str = "query($owner: String!, $name: String!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 50, after: $after, states: OPEN, orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage endCursor }
      nodes { __typename number title state body createdAt
        milestone { number }
        labels(first: 50) { nodes { name } }
        subIssues(first: 50) { nodes { number } }
        comments(last: 100) { nodes { createdAt author { login } editor { login } body } }
        timelineItems(last: 100, itemTypes: [LABELED_EVENT, UNLABELED_EVENT]) { nodes { __typename
          ... on LabeledEvent { createdAt actor { login } label { name } }
          ... on UnlabeledEvent { createdAt actor { login } label { name } } } }
        closedByPullRequestsReferences(first: 5, includeClosedPrs: false) { nodes { number headRefName
          labels(first: 50) { nodes { name } } } }
      } } } }";

/// One issue for its ticket page: what the queue's read asks of each issue,
/// in the same shape so the same readers take it, with the issue's own text,
/// author and time, and each comment's address, for the logbook; and its
/// milestone, its pull requests and who closed it, for the progress line.
const ISSUE_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    issue(number: $number) { __typename number title state url createdAt closedAt body author { login }
      milestone { title }
      labels(first: 50) { nodes { name } }
      comments(last: 100) { nodes { createdAt url author { login } editor { login } body } }
      closedByPullRequestsReferences(first: 5, includeClosedPrs: true) { nodes { number url state mergedAt mergedBy { login } } }
      timelineItems(last: 100, itemTypes: [LABELED_EVENT, UNLABELED_EVENT, CLOSED_EVENT]) { nodes { __typename
        ... on LabeledEvent { createdAt actor { login } label { name } }
        ... on UnlabeledEvent { createdAt actor { login } label { name } }
        ... on ClosedEvent { createdAt actor { login } } } }
    } } }";

/// The achievements read: the issues closed since `$since`, with what a card
/// needs and the merged pull requests that closed each. One query a factory,
/// paged, as `issues` is. GitHub can neither order issues by their close nor
/// filter on it: this asks for the closed issues updated since `$since`, the
/// newest update first. A close is an update, so every close in the window is
/// in the answer, and [`Github::closed_issues`] drops the issues updated in it
/// but closed before it. 25 issues a page is the node budget of this read:
/// 25 issues with 50 labels, 50 sub-issues and 2 pull requests apiece is
/// around 2600 nodes, where the queue's read asks 50 of a selection that
/// carries none of those three. A page is also capped by `ANSWER_MAX`, and a
/// repository whose bodies fill it is a failed read, not a partial one.
const CLOSED_QUERY: &str = "query($owner: String!, $name: String!, $since: DateTime!, $after: String) {
  repository(owner: $owner, name: $name) {
    issues(first: 25, after: $after, states: CLOSED, orderBy: {field: UPDATED_AT, direction: DESC}, filterBy: {since: $since}) {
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
/// The same ceiling on the queue's read, whose pages are smaller (50 issues,
/// none of them closed and none with a body this writes back): the window of
/// an open queue has no natural end, so only this side's count bounds it.
const ISSUES_PAGES_MAX: usize = 40;

/// One page of a connection, as the answer gave it: its nodes, whether it
/// says there is another, and the cursor of that page.
struct Page {
    nodes: Vec<Value>,
    more: bool,
    cursor: Option<String>,
}

/// The nodes of a GraphQL connection, none when it is missing.
fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

/// The labels of an issue or pull request node, by name.
pub fn labels_of(issue: &Value) -> BTreeSet<&str> {
    nodes(&issue["labels"])
        .filter_map(|l| l["name"].as_str())
        .collect()
}

/// What a text says with its blocked marker.
#[derive(Debug, PartialEq, Eq)]
enum Marker {
    /// It carries no marker.
    None,
    /// The numbers of its marker.
    On(Vec<u64>),
    /// It carries a marker whose list does not read. This is not the same
    /// as no marker: someone meant to name blockers, and nobody can see them.
    Unreadable,
}

/// Which markers a reader takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reads {
    /// Only wrapped ones, as the dispatcher's `blockers` does for a hold.
    Wrapped,
    /// Bare ones too, for an epic's parts.
    Any,
}

/// The one reading of a blocked marker, for an epic's parts and for a
/// hold alike. The rules:
///
/// - The marker is `tehas:blocked by=` and a list of numbers and commas
///   right after it. A bare mention followed by no number or comma is prose
///   naming the marker, not one.
/// - When the marker opens with `<!-- `, ` -->` must follow the list. A
///   bare list must end the text or be followed by white space. A hold reads
///   only wrapped markers, as the dispatcher does (`Reads::Wrapped`); an
///   epic's parts read bare ones too (`Reads::Any`).
/// - A wrapped `<!-- tehas:blocked` is always a marker, even with no
///   ` by=` or no list after it: the dispatcher counts it as one.
/// - Each number is 1 to 9 digits with no leading zero, and no part is
///   empty. `012` is refused rather than read as 12: it is how a
///   hand-edited marker looks when it has gone wrong.
/// - A list longer than `MARKER_MAX` is refused as a whole, never cut:
///   cutting it hides a blocker.
/// - A marker that breaks a rule is skipped, as the dispatcher skips it.
///   The first wrapped marker that reads counts, else the first bare one
///   that reads. When there are markers and none of them reads, the text is
///   `Unreadable`.
fn marker(body: &str, reads: Reads) -> Marker {
    let mut seen = false;
    let mut bare = None;
    let mut from = 0;
    while let Some(i) = body[from..].find(BLOCKED) {
        let at = from + i;
        from = at + BLOCKED.len();
        let wrapped = body[..at].ends_with(WRAP);
        if !wrapped && reads == Reads::Wrapped {
            continue;
        }
        let rest = body[from..].strip_prefix(BY).unwrap_or("");
        let len = rest
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b',')
            .count();
        if len == 0 && !wrapped {
            continue;
        }
        seen = true;
        let after = &rest[len..];
        let ends = if wrapped {
            after.starts_with(WRAP_END)
        } else {
            after.chars().next().is_none_or(char::is_whitespace)
        };
        let parts: Vec<&str> = rest[..len].split(',').collect();
        let ok = len > 0
            && ends
            && parts.len() <= MARKER_MAX
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.len() <= 9 && !p.starts_with('0'));
        if !ok {
            continue;
        }
        let numbers: Vec<u64> = parts.iter().filter_map(|p| p.parse().ok()).collect();
        if wrapped {
            return Marker::On(numbers);
        }
        bare.get_or_insert(numbers);
    }
    match bare {
        Some(numbers) => Marker::On(numbers),
        None if seen => Marker::Unreadable,
        None => Marker::None,
    }
}

/// What the newest comment with a marker that `counts` says.
fn last_marker(issue: &Value, counts: impl Fn(&Value) -> bool) -> Marker {
    nodes(&issue["comments"])
        .filter(|c| counts(c))
        .map(|c| marker(c["body"].as_str().unwrap_or(""), Reads::Any))
        .filter(|m| *m != Marker::None)
        .last()
        .unwrap_or(Marker::None)
}

/// What a hold reads of a blocked issue.
#[derive(Debug, PartialEq, Eq)]
enum Held {
    /// The blockers its counted marker names.
    On(Vec<u64>),
    /// Its counted marker does not read.
    Unreadable,
    /// It has no counted marker, for this reason.
    Unnamed(Unnamed),
}

/// What holds a blocked issue, as the dispatcher's `blocked_ok` reads it.
/// It takes the newest comment by one of `markers` that contains
/// `<!-- tehas:blocked`, as the dispatcher picks it, so a comment with only
/// a bare marker never holds and a newer wrapped marker that does not read
/// never falls back to an older one. In that comment it reads only wrapped
/// markers and takes the first that reads, as the dispatcher's `blockers`
/// does. When someone else edited that comment it counts for nothing
/// (`Edited`); a comment none of whose wrapped markers reads is
/// `Unreadable`. The dispatcher does not read the body: it is looked at only
/// to say where a marker went (`InBody`), never to hold.
fn held_by(issue: &Value, markers: &BTreeSet<String>) -> Held {
    fn login(v: &Value) -> Option<&str> {
        v["login"].as_str()
    }
    let Some(newest) = nodes(&issue["comments"])
        .filter(|c| {
            c["body"].as_str().is_some_and(|b| b.contains(COUNTED))
                && login(&c["author"])
                    .is_some_and(|a| markers.iter().any(|m| settings::same_login(m, a)))
        })
        .last()
    else {
        return Held::Unnamed(
            match marker(issue["body"].as_str().unwrap_or(""), Reads::Wrapped) {
                Marker::None => Unnamed::NoMarker,
                Marker::On(_) | Marker::Unreadable => Unnamed::InBody,
            },
        );
    };
    let by_author = match (login(&newest["editor"]), login(&newest["author"])) {
        (Some(e), Some(a)) => settings::same_login(e, a),
        (e, a) => e == a,
    };
    if !newest["editor"].is_null() && !by_author {
        return Held::Unnamed(Unnamed::Edited);
    }
    // The comment carries `<!-- tehas:blocked`, which is always a marker, so
    // no reading here is `None`; were it, nothing would read all the same.
    match marker(newest["body"].as_str().unwrap_or(""), Reads::Wrapped) {
        Marker::On(on) => Held::On(on),
        Marker::None | Marker::Unreadable => Held::Unreadable,
    }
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
    // A marker that does not read gives no parts, as none does: the list is
    // never cut to what reads.
    if let Marker::On(mark) = last_marker(epic, |_| true) {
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
            Held::Unnamed(why) => return State::Unnamed(why),
            // tehas holds it, and it waits on a person to mend the marker,
            // not on other issues.
            Held::Unreadable => return State::Unreadable,
            Held::On(on) => {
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

/// Whether a node has sub-issues in the read: one shape of an epic, the one
/// the chain reads its parts from. `is_epic` asks it beside the label.
pub fn has_sub_issues(issue: &Value) -> bool {
    nodes(&issue["subIssues"]).next().is_some()
}

/// Whether an issue is an epic: sub-issues or the label `epic`. The one rule
/// behind the chain: the queue's `view` and the achievements panel both ask
/// it, so the same ticket cannot read as an epic to one and as two loose
/// items to the other.
pub fn is_epic(issue: &Value) -> bool {
    has_sub_issues(issue) || labels_of(issue).contains(EPIC)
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
        .filter(|(_, i)| is_epic(i))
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

/// A GitHub time of a node's `createdAt`, in seconds since the epoch.
pub fn created(v: &Value) -> Option<i64> {
    v["createdAt"]
        .as_str()
        .and_then(epoch_of)
        .and_then(|t| i64::try_from(t).ok())
}

/// An issue's label events, as its timeline gives them. An event that does
/// not read (no time, no label) is left out.
pub fn label_events(issue: &Value) -> Vec<LabelEvent> {
    nodes(&issue["timelineItems"])
        .filter_map(|e| {
            let added = match e["__typename"].as_str()? {
                "LabeledEvent" => true,
                "UnlabeledEvent" => false,
                _ => return None,
            };
            Some(LabelEvent {
                at: created(e)?,
                label: e["label"]["name"].as_str()?.to_owned(),
                added,
                actor: e["actor"]["login"].as_str().map(str::to_owned),
            })
        })
        .collect()
}

/// An issue's live hold and when its comment was posted: its hold comments,
/// as `queue::ticket::hold_live` reads them, against the newest
/// `tehas:ready` added in `events`. A hold comment someone other than its
/// author edited holds nothing, as a blocked marker edited by another
/// account does not.
pub fn hold_of(issue: &Value, events: &[LabelEvent]) -> Option<(Hold, i64)> {
    let comments: Vec<(u64, &str, &str)> = nodes(&issue["comments"])
        .filter(|c| c["editor"].is_null() || c["editor"]["login"] == c["author"]["login"])
        .filter_map(|c| {
            let at = u64::try_from(created(c)?).ok()?;
            Some((at, c["author"]["login"].as_str()?, c["body"].as_str()?))
        })
        .collect();
    let ready_at = events
        .iter()
        .filter(|e| e.added && e.label == READY)
        .map(|e| e.at)
        .max()
        .and_then(|t| u64::try_from(t).ok());
    let hold = ticket::hold_live(&comments, ready_at)?;
    let posted = comments
        .iter()
        .filter(|(_, author, body)| *author == hold.by && body.starts_with(ticket::HOLD_MARKER))
        .map(|(at, _, _)| *at)
        .max()
        .and_then(|t| i64::try_from(t).ok())?;
    Some((hold, posted))
}

/// What a sync reads of each open issue for a managed factory's ticket
/// state: its labels, label events, live hold, and what it waits on as
/// `view` says.
pub fn ticket_reads(issues: &[Value], view: &View) -> Vec<Read> {
    issues
        .iter()
        .filter(|i| i["__typename"].as_str().is_none_or(|t| t == "Issue"))
        .filter(|i| i["state"].as_str().is_none_or(|s| s == "OPEN"))
        .filter_map(|i| {
            let n = i["number"].as_u64()?;
            let events = label_events(i);
            let hold = hold_of(i, &events);
            let waits = match view.state(n) {
                Some(State::Waits(on)) => on.clone(),
                _ => Vec::new(),
            };
            let labels = labels_of(i).into_iter().map(str::to_owned).collect();
            Some(Read::new(n, labels, events, waits, hold))
        })
        .collect()
}

/// `owner/name`, checked before it goes into a URL or a query.
pub fn split_repo(repo: &str) -> Result<(&str, &str), String> {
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

/// The `owner/name` of a GitHub remote, as `git remote get-url` prints it:
/// `https://github.com/owner/name(.git)` or `git@github.com:owner/name(.git)`.
/// None for any other remote.
pub fn repo_of_remote(url: &str) -> Option<String> {
    let url = url.trim();
    let path = url
        .strip_prefix("https://github.com/")
        .or_else(|| url.strip_prefix("git@github.com:"))?;
    let path = path.strip_suffix(".git").unwrap_or(path);
    split_repo(path).ok().map(|_| path.to_owned())
}

/// A GitHub time, `YYYY-MM-DDTHH:MM:SSZ`, of seconds since the epoch: the
/// form `since` takes, and the form [`epoch_of`] reads back. The two are
/// each other's inverse, so a change to the shape is made in both. None for a
/// second no UTC date names - a negative window, or a clock past the last
/// year chrono can stamp.
fn github_stamp(seconds: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(seconds, 0).map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// Seconds since the epoch of a GitHub time, `YYYY-MM-DDTHH:MM:SSZ`.
fn epoch_of(t: &str) -> Option<u64> {
    github_app::epoch_of(t)
}

/// What a token for the wizard may do: read the code, the issues and the
/// repository's metadata, and nothing else.
pub fn wizard_permissions() -> BTreeMap<String, String> {
    [
        ("contents", "read"),
        ("issues", "read"),
        ("metadata", "read"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect()
}

/// What a host LLM agent's token may do: [`Scope::agents`] over the names of
/// those of `repos` (`owner/name`) that `owner` has, which are the
/// repositories of the installation the token is of.
pub fn agent_scope(repos: &[String], owner: &str) -> Scope {
    let mut names: Vec<String> = repos
        .iter()
        .filter_map(|r| split_repo(r).ok())
        .filter(|(o, _)| *o == owner)
        .map(|(_, n)| n.to_owned())
        .collect();
    names.sort();
    names.dedup();
    Scope::agents(&names)
}

/// A token in hand, when GitHub says it expires (its own text, and in
/// seconds).
#[derive(Clone)]
struct Token {
    value: String,
    at: String,
    expires: u64,
}

/// GitHub as the one App of the industry.
pub struct Gh {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
    api: String,
    app: App,
    /// The installation of each owner, looked up once.
    installations: Mutex<BTreeMap<String, u64>>,
    /// The tokens of [`Gh::token_for`], by owner and scope.
    scoped: Mutex<BTreeMap<(String, String), Token>>,
    /// The repositories (`owner/name`) a host LLM agent may work over, when
    /// this `Gh` is an agent's: every token it uses is then narrowed to
    /// [`agent_scope`] and no call can write more than an agent may.
    agent_repos: Option<Vec<String>>,
}

// The key and the tokens are left out, so a log line of a Gh holds none
// (rule 5).
impl fmt::Debug for Gh {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gh")
            .field("api", &self.api)
            .field("app", &self.app)
            .finish_non_exhaustive()
    }
}

impl Gh {
    pub fn new(app: App) -> Gh {
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_webpki_roots()
            .https_or_http()
            .enable_http1()
            .build();
        Gh {
            client: Client::builder(TokioExecutor::new()).build(https),
            api: API.to_owned(),
            app,
            installations: Mutex::default(),
            scoped: Mutex::default(),
            agent_repos: None,
        }
    }

    /// The same App for a host LLM agent over `repos` (`owner/name`): its own
    /// reads and writes use the tokens of [`agent_scope`], never a wider one.
    pub fn as_agent(mut self, repos: &[String]) -> Gh {
        self.agent_repos = Some(repos.to_vec());
        self
    }

    /// The token of this `Gh`'s own work on `repo`: scoped when it is an
    /// agent's, else the installation's whole.
    async fn act_token(&self, repo: &str) -> Result<String, String> {
        let scope = match (&self.agent_repos, split_repo(repo)) {
            (Some(repos), Ok((owner, _))) => Some(agent_scope(repos, owner)),
            _ => None,
        };
        self.token_for(repo, scope.as_ref()).await
    }

    /// The same App against another API root, such as a test's fake.
    pub fn with_api(mut self, api: &str) -> Gh {
        api.trim_end_matches('/').clone_into(&mut self.api);
        self
    }

    /// A token of the App's installation on `repo`'s owner (`owner/name`),
    /// narrowed to `scope` when given. Kept per owner and scope until five
    /// minutes before it expires.
    pub async fn token_for(&self, repo: &str, scope: Option<&Scope>) -> Result<String, String> {
        self.scoped_token(repo, scope).await.map(|t| t.value)
    }

    async fn scoped_token(&self, repo: &str, scope: Option<&Scope>) -> Result<Token, String> {
        let (owner, _) = split_repo(repo)?;
        let key = (
            owner.to_owned(),
            scope.map(|s| s.json().to_string()).unwrap_or_default(),
        );
        let now = github_app::now();
        if let Some(t) = self
            .scoped
            .lock()
            .map_err(|_| "the token lock is poisoned")?
            .get(&key)
            && now + RENEW_BEFORE < t.expires
        {
            return Ok(t.clone());
        }
        let installation = self.installation_of(repo).await?;
        let t = self.mint(installation, scope).await?;
        self.scoped
            .lock()
            .map_err(|_| "the token lock is poisoned")?
            .insert(key, t.clone());
        Ok(t)
    }

    /// The installation of the App on `repo`'s owner, looked up once.
    async fn installation_of(&self, repo: &str) -> Result<u64, String> {
        let path = github_app::installation_path(repo)?;
        let (owner, _) = split_repo(repo)?;
        if let Some(n) = self
            .installations
            .lock()
            .map_err(|_| "the installations lock is poisoned")?
            .get(owner)
        {
            return Ok(*n);
        }
        let jwt = github_app::jwt(self.app.id, &self.app.pem, github_app::now())?;
        let url = format!("{}{path}", self.api);
        let (status, body) = self.ask(Method::GET, &url, &jwt, None).await?;
        if status != 200 {
            return Err(format!(
                "GitHub did not give the App's installation on {owner} ({status})"
            ));
        }
        let n = github_app::installation_answer(&body)?;
        self.installations
            .lock()
            .map_err(|_| "the installations lock is poisoned")?
            .insert(owner.to_owned(), n);
        Ok(n)
    }

    async fn mint(&self, installation: u64, scope: Option<&Scope>) -> Result<Token, String> {
        let jwt = github_app::jwt(self.app.id, &self.app.pem, github_app::now())?;
        let (path, body) = github_app::token_request(installation, scope);
        let url = format!("{}{path}", self.api);
        let (status, answer) = self.ask(Method::POST, &url, &jwt, body).await?;
        if status == 422
            && let Some(s) = scope
        {
            return Err(format!(
                "GitHub refused the repositories {}; the App is probably not installed on all of them",
                s.repositories.join(", ")
            ));
        }
        if status != 201 {
            return Err(format!(
                "GitHub did not give the App's installation token ({status})"
            ));
        }
        let (value, expires) = github_app::token_answer(&answer)?;
        let at = serde_json::from_slice::<Value>(&answer)
            .ok()
            .and_then(|v| v["expires_at"].as_str().map(str::to_owned))
            .unwrap_or_default();
        Ok(Token { value, at, expires })
    }

    /// The login the App acts under, `<slug>[bot]`.
    pub async fn login(&self) -> Result<String, String> {
        let jwt = github_app::jwt(self.app.id, &self.app.pem, github_app::now())?;
        let url = format!("{}/app", self.api);
        let (status, body) = self.ask(Method::GET, &url, &jwt, None).await?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to who the App is"));
        }
        github_app::login_answer(&body)
    }

    /// A token for the ticket wizard (spec `2026-11-06-ticket-wizard.md`,
    /// "Private repositories"): for `repo` alone, and able only to read. The
    /// App may write, so the token is narrowed here, where the key is: the
    /// wizard never holds the key. Gives the token, GitHub's `expires_at` and
    /// that time in seconds.
    pub async fn read_token(&self, repo: &str) -> Result<(String, String, u64), String> {
        let (_, name) = split_repo(repo)?;
        let scope = Scope {
            repositories: vec![name.to_owned()],
            permissions: wizard_permissions(),
        };
        let t = self.scoped_token(repo, Some(&scope)).await?;
        Ok((t.value, t.at, t.expires))
    }

    /// A person's user token for the `code` GitHub's sign-in gave, through
    /// the App's web flow at `web` (`https://github.com`). The secret goes in
    /// the body only, and no error names it or the code.
    pub async fn user_token(
        &self,
        web: &str,
        client_id: &str,
        client_secret: &str,
        code: &str,
    ) -> Result<String, String> {
        let url = format!("{}/login/oauth/access_token", web.trim_end_matches('/'));
        let body = json!({"client_id": client_id, "client_secret": client_secret, "code": code});
        let req = Request::builder()
            .method(Method::POST)
            .uri(&url)
            .header(header::USER_AGENT, AGENT)
            .header(header::ACCEPT, "application/json")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(body.to_string())))
            .map_err(|_| "the sign-in request could not be made".to_owned())?;
        let (status, answer) = self.send(req, "the sign-in").await?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to the sign-in"));
        }
        let v: Value = serde_json::from_slice(&answer)
            .map_err(|_| "GitHub's answer to the sign-in could not be read".to_owned())?;
        if let Some(e) = v["error"].as_str() {
            // GitHub's error is a code such as bad_verification_code.
            let e: String = e
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(64)
                .collect();
            return Err(format!("GitHub refused the sign-in: {e}"));
        }
        v["access_token"]
            .as_str()
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_graphic()))
            .map(str::to_owned)
            .ok_or_else(|| "GitHub's answer to the sign-in has no token".to_owned())
    }

    /// The login of the person whose user token `token` is.
    pub async fn user_login(&self, token: &str) -> Result<String, String> {
        let url = format!("{}/user", self.api);
        let (status, body) = self.ask(Method::GET, &url, token, None).await?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to who signed in"));
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| "GitHub's answer of who signed in could not be read".to_owned())?;
        v["login"]
            .as_str()
            .filter(|l| settings::is_login(l))
            .map(str::to_owned)
            .ok_or_else(|| "GitHub's answer of who signed in has no login".to_owned())
    }

    /// One REST call as the person whose user token `token` is: the status
    /// and the JSON of the answer, `null` when it has none. `path` starts at
    /// `/repos/`, so the token is never in it. For the wizard's reads and
    /// writes, which GitHub shows as the person's own.
    pub async fn as_person(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Option<Value>,
    ) -> Result<(u16, Value), String> {
        if !path.starts_with("/repos/") {
            return Err(format!("{path:?} is not a repository path"));
        }
        let url = format!("{}{path}", self.api);
        let (status, bytes) = self.ask(method, &url, token, body).await?;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }

    /// Sends `req` with the bounds every request here has.
    async fn send(&self, req: Request<Full<Bytes>>, what: &str) -> Result<(u16, Bytes), String> {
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

    /// One page of a GraphQL connection: the ask, its status, its JSON, the
    /// `nodes` of `repository`'s connection and its `pageInfo`. Every
    /// connection read of this module asks through here, so a page that is
    /// refused says so the same way whatever asked for it, and the ceiling on
    /// pages is a property of the reader rather than of the one call site that
    /// remembered to ask. `name` names the query in a reason; a reason never
    /// holds the request, so none of them can carry a token.
    async fn graphql_page(&self, token: &str, query: Value, name: &str) -> Result<Page, String> {
        let url = format!("{}/graphql", self.api);
        let (status, body) = self
            .ask(Method::POST, &url, token, Some(query))
            .await
            .map_err(|e| format!("the {name}: {e}"))?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to the {name}"));
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| format!("GitHub's answer to the {name} could not be read"))?;
        if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
            let why = e["message"].as_str().unwrap_or("no message");
            return Err(format!("the {name} failed: {why}"));
        }
        let issues = &v["data"]["repository"]["issues"];
        Ok(Page {
            // Moved out of the answer, not cloned out of a page kept alive
            // beside it: a page's bodies are the biggest thing the achievements
            // read holds, and a pass keeps them once.
            nodes: issues["nodes"]
                .as_array()
                .cloned()
                .ok_or_else(|| format!("the {name} gave no issues"))?,
            more: issues["pageInfo"]["hasNextPage"].as_bool() == Some(true),
            // `endCursor` must be a string to be asked with again: a page that
            // says there is another and hands back `null`, or a number, names
            // no page this read can go to.
            cursor: match &issues["pageInfo"]["endCursor"] {
                Value::String(c) => Some(c.clone()),
                Value::Null => None,
                _ => return Err(format!("the {name} gave a cursor that is not text")),
            },
        })
    }

    /// The nodes of one connection, every page of it, bounded by `pages_max`;
    /// `unique` says whether an issue already read is asked for again. Both
    /// reads page from `hasNextPage`/`endCursor`, which the answer supplies,
    /// so without this an answer that repeats - a proxy replaying one page, a
    /// GitHub edge holding a stale payload, a caller's own bug - keeps the
    /// task that runs it asking forever. `pages_max` is this side's own count
    /// of pages, so the ceiling is a property of paging a connection here and
    /// not of whichever reader remembered to ask for it.
    pub(crate) async fn connection(
        &self,
        token: &str,
        query: impl Fn(Value) -> Value,
        name: &str,
        pages_max: usize,
        unique: bool,
    ) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        // The cursors already asked for, and the numbers already kept: an edge
        // can serve the same node twice, which a cursor guard does not catch.
        // Only the achievements read dedupes: it reads a bounded window and a
        // repeat there is a fault, while the queue's read is told to take what
        // it is given.
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut kept: BTreeSet<u64> = BTreeSet::new();
        let mut after = Value::Null;
        for pages in 1..=pages_max {
            let page = self.graphql_page(token, query(after), name).await?;
            out.extend(page.nodes.into_iter().filter(|n| {
                if !unique {
                    return true;
                }
                match n["number"].as_u64() {
                    // A node with no number is not one this read can name, so
                    // it is kept as it came rather than dropped for a field a
                    // card does not read.
                    None => true,
                    Some(number) => kept.insert(number),
                }
            }));
            if !page.more {
                return Ok(out);
            }
            // The cursor is asked for before the page bound is reported, so a
            // reason never says "too many pages" of a read stuck on one page.
            let next = match page.cursor {
                Some(c) if seen.insert(c.clone()) => c,
                Some(_) => return Err(format!("the {name} repeated its page")),
                None => return Err(format!("the {name} gave no next page")),
            };
            if pages == pages_max {
                return Err(format!("the {name} gave more than {pages_max} pages"));
            }
            after = Value::from(next);
        }
        unreachable!("the page bound returns")
    }

    /// One GraphQL request, its `data` as GitHub answered it: a read that is
    /// not one answer, or a mutation, which has no connection to page. `name`
    /// names it in a reason, which never holds the request.
    pub(crate) async fn graphql(
        &self,
        repo: &str,
        query: Value,
        name: &str,
    ) -> Result<Value, String> {
        let token = self.act_token(repo).await?;
        let url = format!("{}/graphql", self.api);
        let (status, body) = self
            .ask(Method::POST, &url, &token, Some(query))
            .await
            .map_err(|e| format!("the {name}: {e}"))?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to the {name}"));
        }
        let mut v: Value = serde_json::from_slice(&body)
            .map_err(|_| format!("GitHub's answer to the {name} could not be read"))?;
        if let Some(e) = v["errors"].as_array().and_then(|e| e.first()) {
            let why = e["message"].as_str().unwrap_or("no message");
            return Err(format!("the {name} failed: {why}"));
        }
        match v.get_mut("data").map(Value::take) {
            Some(d) if d.is_object() => Ok(d),
            _ => Err(format!("the {name} gave no data")),
        }
    }

    /// The repository's open issues, every page: number, title, state,
    /// body, labels, sub-issues, the last 100 comments with their authors,
    /// and the open pull requests that close each.
    pub async fn issues(&self, repo: &str) -> Result<Vec<Value>, String> {
        let (owner, name) = split_repo(repo)?;
        let token = self.act_token(repo).await?;
        self.connection(
            &token,
            |after| {
                json!({
                    "query": ISSUES_QUERY,
                    "variables": {"owner": owner, "name": name, "after": after},
                })
            },
            "issues query",
            ISSUES_PAGES_MAX,
            false,
        )
        .await
    }

    /// The repository's issues closed since `since` (seconds since the
    /// epoch), every page: number, title, state, body, `closedAt`,
    /// `stateReason`, labels, sub-issues, and the merged pull requests that
    /// closed each with their additions and deletions. The achievements
    /// read, once a factory every `ACHIEVEMENTS_EVERY`. `since` is a signed
    /// second because that is the domain the window is worked out in; a second
    /// no UTC date names - a clock far past the epoch - is a failed read, not
    /// the widest query GitHub offers.
    pub async fn closed_issues(&self, repo: &str, since: i64) -> Result<Vec<Value>, String> {
        let (owner, name) = split_repo(repo)?;
        // Checked before the token is minted: a window no date names asks
        // nothing of GitHub at all.
        let start = since;
        let since = github_stamp(since).ok_or("the window's start is not a GitHub time")?;
        let token = self.act_token(repo).await?;
        let updated = self
            .connection(
                &token,
                |after| {
                    json!({
                        "query": CLOSED_QUERY,
                        "variables": {"owner": owner, "name": name, "since": since, "after": after},
                    })
                },
                "closed issues query",
                CLOSED_PAGES_MAX,
                true,
            )
            .await?;
        // The query reads updates, not closes: keep the issues closed in the
        // window. One with no close time it can read is dropped too, as one
        // closed before the window is.
        Ok(updated
            .into_iter()
            .filter(|i| {
                i["closedAt"]
                    .as_str()
                    .and_then(epoch_of)
                    .and_then(|t| i64::try_from(t).ok())
                    .is_some_and(|t| t >= start)
            })
            .collect())
    }

    /// The open issues that carry `tehas:next`.
    pub async fn next_labels(&self, repo: &str) -> Result<BTreeSet<u64>, String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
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

    /// The pull requests of `repo` merged at or after `since` (seconds since
    /// the epoch), as REST lists them, newest update first: the industrial
    /// engineer's read (spec `2026-11-09-cycle-scoring.md`, "The trigger").
    /// It only reads. The list is of closed pull requests by their last
    /// update, and a merge updates one, so the pages stop at the first one
    /// updated before `since`. A list longer than `MERGED_PAGES_MAX` pages is
    /// a failed read, not a part of one.
    pub async fn merged_pulls(&self, repo: &str, since: i64) -> Result<Vec<Value>, String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let since_u = u64::try_from(since).unwrap_or(0);
        let mut out = Vec::new();
        for page in 1..=MERGED_PAGES_MAX {
            let url = format!(
                "{}/repos/{repo}/pulls?state=closed&sort=updated&direction=desc&per_page=100&page={page}",
                self.api
            );
            let (status, body) = self.ask(Method::GET, &url, &token, None).await?;
            if status != 200 {
                return Err(format!(
                    "GitHub answered {status} to the list of closed pull requests"
                ));
            }
            let v: Value = serde_json::from_slice(&body)
                .map_err(|_| "the list of closed pull requests could not be read".to_owned())?;
            let items = v
                .as_array()
                .ok_or("the list of closed pull requests is not a list")?;
            let mut older = false;
            for p in items {
                let updated = p["updated_at"].as_str().and_then(epoch_of);
                if updated.is_some_and(|u| u < since_u) {
                    older = true;
                    break;
                }
                if p["merged_at"]
                    .as_str()
                    .and_then(epoch_of)
                    .is_some_and(|m| m >= since_u)
                {
                    out.push(p.clone());
                }
            }
            if older || items.len() < 100 {
                return Ok(out);
            }
        }
        Err(format!(
            "the list of closed pull requests runs past {MERGED_PAGES_MAX} pages"
        ))
    }

    /// Issue `n` of `repo` as the App reads it, in the shape of
    /// [`ISSUE_QUERY`]; None when the repository has no such issue (a pull
    /// request's number is none).
    pub async fn issue(&self, repo: &str, n: u64) -> Result<Option<Value>, String> {
        let (owner, name) = split_repo(repo)?;
        let number = i32::try_from(n).map_err(|_| format!("#{n} is out of range"))?;
        let token = self.act_token(repo).await?;
        let url = format!("{}/graphql", self.api);
        let query = json!({
            "query": ISSUE_QUERY,
            "variables": {"owner": owner, "name": name, "number": number},
        });
        let (status, body) = self
            .ask(Method::POST, &url, &token, Some(query))
            .await
            .map_err(|e| format!("the issue query: {e}"))?;
        if status != 200 {
            return Err(format!("GitHub answered {status} to the issue query"));
        }
        let v: Value = serde_json::from_slice(&body)
            .map_err(|_| "GitHub's answer to the issue query could not be read".to_owned())?;
        let issue = &v["data"]["repository"]["issue"];
        if issue.is_object() {
            return Ok(Some(issue.clone()));
        }
        // GitHub answers an issue it cannot find with a NOT_FOUND error and
        // a null issue; any other error is a failed read, not "no issue".
        let errors = v["errors"].as_array().cloned().unwrap_or_default();
        if errors.iter().all(|e| e["type"] == "NOT_FOUND") && v["data"]["repository"].is_object() {
            return Ok(None);
        }
        let why = errors
            .first()
            .and_then(|e| e["message"].as_str())
            .unwrap_or("no issue in the answer");
        Err(format!("the issue query failed: {why}"))
    }

    /// What one press on a ticket page writes to issue `n` of `repo`, as
    /// the person whose `token` it is: the comment first, then the labels.
    /// Returns the comment's address.
    pub async fn write_step(
        &self,
        repo: &str,
        n: u64,
        step: &ticket::Step,
        token: &str,
    ) -> Result<String, String> {
        split_repo(repo)?;
        let url = format!("{}/repos/{repo}/issues/{n}/comments", self.api);
        let (status, body) = self
            .ask(
                Method::POST,
                &url,
                token,
                Some(json!({"body": step.comment})),
            )
            .await?;
        if status != 201 {
            return Err(format!("GitHub answered {status} to the comment on #{n}"));
        }
        let comment = serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|v| v["html_url"].as_str().map(str::to_owned))
            .ok_or_else(|| format!("GitHub's answer to the comment on #{n} has no address"))?;
        for label in &step.remove {
            let url = format!(
                "{}/repos/{repo}/issues/{n}/labels/{}",
                self.api,
                label.replace(':', "%3A")
            );
            let (status, _) = self.ask(Method::DELETE, &url, token, None).await?;
            // 404: the issue no longer has the label, which is the aim.
            if !matches!(status, 200 | 204 | 404) {
                return Err(format!(
                    "GitHub answered {status} to taking a label off #{n}"
                ));
            }
        }
        if !step.add.is_empty() {
            let url = format!("{}/repos/{repo}/issues/{n}/labels", self.api);
            let (status, _) = self
                .ask(Method::POST, &url, token, Some(json!({"labels": step.add})))
                .await?;
            if !matches!(status, 200 | 201) {
                return Err(format!("GitHub answered {status} to a label on #{n}"));
            }
        }
        Ok(comment)
    }

    pub async fn add_next(&self, repo: &str, n: u64) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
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
        let token = self.act_token(repo).await?;
        let url = format!("{}/repos/{repo}/issues/{n}/labels/tehas%3Anext", self.api);
        let (status, _) = self.ask(Method::DELETE, &url, &token, None).await?;
        match status {
            // 404: the issue no longer has the label, which is the aim.
            200 | 204 | 404 => Ok(()),
            s => Err(format!("GitHub answered {s} to taking {NEXT} off #{n}")),
        }
    }
}

/// How many pages of a REST list the milestones read before giving up: 10
/// pages of 100 is more milestones, tags or closes than one pass needs.
const REST_PAGES_MAX: usize = 10;

/// `s` as one part of a URL path: anything but a letter, a digit or `-._~/`
/// is percent-encoded.
fn path_part(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

impl Gh {
    /// Whether the branch `branch` (already a path part) holds a bump
    /// industry made: its head is one commit titled as the bump, on a parent
    /// the default branch holds. Anything else is a person's branch.
    async fn is_bump(
        &self,
        token: &str,
        repo: &str,
        default: &str,
        branch: &str,
        bump: &crate::milestones::Bump,
    ) -> Result<bool, String> {
        let head = self
            .call(
                token,
                Method::GET,
                &format!("/repos/{repo}/git/ref/heads/{branch}"),
                None,
                &[200],
                "the bump branch",
            )
            .await?;
        let sha = parse(&head, "branch", |v| {
            v["object"]["sha"].as_str().map(str::to_owned)
        })?;
        let commit = self
            .call(
                token,
                Method::GET,
                &format!("/repos/{repo}/git/commits/{sha}"),
                None,
                &[200],
                "the bump branch's commit",
            )
            .await?;
        let (message, parents) = parse(&commit, "commit", |v| {
            let message = v["message"].as_str()?.to_owned();
            let parents: Vec<String> = v["parents"]
                .as_array()?
                .iter()
                .filter_map(|p| p["sha"].as_str().map(str::to_owned))
                .collect();
            Some((message, parents))
        })?;
        let [parent] = parents.as_slice() else {
            return Ok(false);
        };
        if message.trim_end() != bump.title {
            return Ok(false);
        }
        let compared = self
            .call(
                token,
                Method::GET,
                &format!(
                    "/repos/{repo}/compare/{}...{}",
                    path_part(default),
                    path_part(parent)
                ),
                None,
                &[200],
                "the bump branch's parent",
            )
            .await?;
        let status = parse(&compared, "comparison", |v| {
            v["status"].as_str().map(str::to_owned)
        })?;
        // "identical" or "behind": the parent is the default branch's head or
        // one of its ancestors.
        Ok(matches!(status.as_str(), "identical" | "behind"))
    }
}

fn parse<T>(body: &Bytes, what: &str, f: impl FnOnce(&Value) -> Option<T>) -> Result<T, String> {
    let v: Value =
        serde_json::from_slice(body).map_err(|_| format!("GitHub's {what} could not be read"))?;
    f(&v).ok_or_else(|| format!("GitHub's {what} is not as expected"))
}

impl Gh {
    async fn as_token(&self, repo: &str, who: crate::milestones::As<'_>) -> Result<String, String> {
        match who {
            crate::milestones::As::App => self.act_token(repo).await,
            crate::milestones::As::Person(t) => Ok(t.to_owned()),
        }
    }

    /// Every item of a REST list whose first page is `first` (with its own
    /// `?`), as the App.
    async fn list(&self, repo: &str, first: &str, what: &str) -> Result<Vec<Value>, String> {
        let token = self.act_token(repo).await?;
        let mut out = Vec::new();
        for page in 1..=REST_PAGES_MAX {
            let url = format!("{}{first}&per_page=100&page={page}", self.api);
            let (status, body) = self.ask(Method::GET, &url, &token, None).await?;
            if status != 200 {
                return Err(format!("GitHub answered {status} to the {what}"));
            }
            let items = parse(&body, what, |v| v.as_array().cloned())?;
            let last = items.len() < 100;
            out.extend(items);
            if last {
                return Ok(out);
            }
        }
        Err(format!("the {what} gave more than {REST_PAGES_MAX} pages"))
    }

    /// One request that must answer one of `ok`, with its body.
    async fn call(
        &self,
        token: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
        ok: &[u16],
        what: &str,
    ) -> Result<Bytes, String> {
        let url = format!("{}{path}", self.api);
        let (status, answer) = self.ask(method, &url, token, body).await?;
        if ok.contains(&status) {
            Ok(answer)
        } else {
            Err(format!("GitHub answered {status} to {what}"))
        }
    }
}

impl crate::milestones::Forge for Gh {
    async fn milestones(&self, repo: &str) -> Result<Vec<crate::milestones::Milestone>, String> {
        split_repo(repo)?;
        let items = self
            .list(
                repo,
                &format!("/repos/{repo}/milestones?state=all"),
                "list of milestones",
            )
            .await?;
        Ok(items
            .iter()
            .filter_map(|m| {
                Some(crate::milestones::Milestone {
                    number: m["number"].as_u64()?,
                    title: m["title"].as_str()?.to_owned(),
                    open: m["state"].as_str()? == "open",
                    open_issues: m["open_issues"].as_u64().unwrap_or(0),
                    closed_issues: m["closed_issues"].as_u64().unwrap_or(0),
                })
            })
            .collect())
    }

    async fn tags(&self, repo: &str) -> Result<Vec<String>, String> {
        split_repo(repo)?;
        let items = self
            .list(repo, &format!("/repos/{repo}/tags?"), "list of tags")
            .await?;
        Ok(items
            .iter()
            .filter_map(|t| t["name"].as_str().map(str::to_owned))
            .collect())
    }

    async fn epics(&self, repo: &str) -> Result<Vec<crate::milestones::Epic>, String> {
        let issues = self.issues(repo).await?;
        Ok(issues
            .iter()
            .filter(|i| is_epic(i))
            .filter_map(|i| {
                Some(crate::milestones::Epic {
                    number: i["number"].as_u64()?,
                    title: title(i),
                    milestone: i["milestone"]["number"].as_u64(),
                    parts: parts(i),
                })
            })
            .collect())
    }

    async fn closed(
        &self,
        repo: &str,
        since: i64,
    ) -> Result<Vec<queue::milestone::Closed>, String> {
        split_repo(repo)?;
        let stamp = github_stamp(since).ok_or("the milestones' start is not a GitHub time")?;
        let items = self
            .list(
                repo,
                &format!("/repos/{repo}/issues?state=closed&since={stamp}"),
                "list of closed issues",
            )
            .await?;
        Ok(items
            .iter()
            .filter(|i| i.get("pull_request").is_none_or(Value::is_null))
            .filter_map(|i| {
                let labels: BTreeSet<&str> = i["labels"]
                    .as_array()
                    .map(|l| l.iter().filter_map(|l| l["name"].as_str()).collect())
                    .unwrap_or_default();
                Some(queue::milestone::Closed {
                    number: i["number"].as_u64()?,
                    title: i["title"].as_str().unwrap_or("").to_owned(),
                    issue_type: i["type"]["name"].as_str().map(str::to_owned),
                    completed: i["state_reason"].as_str() == Some("completed"),
                    is_epic: labels.contains(EPIC)
                        || i["sub_issues_summary"]["total"].as_u64().unwrap_or(0) > 0,
                    in_milestone: !i["milestone"].is_null(),
                    closed_at: i["closed_at"]
                        .as_str()
                        .and_then(epoch_of)
                        .and_then(|t| i64::try_from(t).ok())?,
                })
            })
            .collect())
    }

    async fn closed_in(&self, repo: &str, milestone: u64) -> Result<Vec<(u64, String)>, String> {
        split_repo(repo)?;
        let items = self
            .list(
                repo,
                &format!("/repos/{repo}/issues?state=closed&milestone={milestone}"),
                "list of a milestone's closed issues",
            )
            .await?;
        Ok(items
            .iter()
            .filter(|i| i.get("pull_request").is_none_or(Value::is_null))
            .filter(|i| i["state_reason"].as_str() == Some("completed"))
            .filter_map(|i| Some((i["number"].as_u64()?, i["title"].as_str()?.to_owned())))
            .collect())
    }

    async fn make_milestone(&self, repo: &str, title: &str) -> Result<u64, String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let body = self
            .call(
                &token,
                Method::POST,
                &format!("/repos/{repo}/milestones"),
                Some(json!({"title": title})),
                &[201],
                "a new milestone",
            )
            .await?;
        parse(&body, "new milestone", |v| v["number"].as_u64())
    }

    async fn edit_milestone(
        &self,
        who: crate::milestones::As<'_>,
        repo: &str,
        number: u64,
        title: Option<&str>,
        open: Option<bool>,
    ) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.as_token(repo, who).await?;
        let mut change = serde_json::Map::new();
        if let Some(t) = title {
            change.insert("title".into(), json!(t));
        }
        if let Some(o) = open {
            change.insert("state".into(), json!(if o { "open" } else { "closed" }));
        }
        self.call(
            &token,
            Method::PATCH,
            &format!("/repos/{repo}/milestones/{number}"),
            Some(Value::Object(change)),
            &[200],
            &format!("a change of milestone {number}"),
        )
        .await
        .map(|_| ())
    }

    async fn set_milestone(
        &self,
        who: crate::milestones::As<'_>,
        repo: &str,
        issue: u64,
        milestone: u64,
    ) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.as_token(repo, who).await?;
        self.call(
            &token,
            Method::PATCH,
            &format!("/repos/{repo}/issues/{issue}"),
            Some(json!({"milestone": milestone})),
            &[200],
            &format!("the milestone of #{issue}"),
        )
        .await
        .map(|_| ())
    }

    async fn base(&self, repo: &str, paths: &[String]) -> Result<crate::milestones::Base, String> {
        use base64::Engine as _;
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let r = self
            .call(
                &token,
                Method::GET,
                &format!("/repos/{repo}"),
                None,
                &[200],
                "the repository",
            )
            .await?;
        let branch = parse(&r, "repository", |v| {
            v["default_branch"].as_str().map(str::to_owned)
        })?;
        let head = self
            .call(
                &token,
                Method::GET,
                &format!("/repos/{repo}/git/ref/heads/{}", path_part(&branch)),
                None,
                &[200],
                "the default branch",
            )
            .await?;
        let sha = parse(&head, "default branch", |v| {
            v["object"]["sha"].as_str().map(str::to_owned)
        })?;
        let mut files = Vec::new();
        for p in paths {
            let answer = self
                .call(
                    &token,
                    Method::GET,
                    &format!("/repos/{repo}/contents/{}?ref={sha}", path_part(p)),
                    None,
                    &[200],
                    &format!("the file {p}"),
                )
                .await?;
            let b64 = parse(&answer, "file", |v| {
                v["content"].as_str().map(str::to_owned)
            })?;
            let raw = base64::engine::general_purpose::STANDARD
                .decode(b64.replace(['\n', '\r'], ""))
                .map_err(|_| format!("{p}: GitHub's content is not base64"))?;
            let text = String::from_utf8(raw).map_err(|_| format!("{p}: not UTF-8 text"))?;
            files.push((p.clone(), text));
        }
        Ok(crate::milestones::Base { branch, sha, files })
    }

    async fn open_bump(
        &self,
        token: &str,
        repo: &str,
        base: &crate::milestones::Base,
        bump: &crate::milestones::Bump,
    ) -> Result<u64, String> {
        split_repo(repo)?;
        let commit = self
            .call(
                token,
                Method::GET,
                &format!("/repos/{repo}/git/commits/{}", base.sha),
                None,
                &[200],
                "the default branch's commit",
            )
            .await?;
        let tree = parse(&commit, "commit", |v| {
            v["tree"]["sha"].as_str().map(str::to_owned)
        })?;
        let entries: Vec<Value> = bump
            .files
            .iter()
            .map(|(path, text)| json!({"path": path, "mode": "100644", "type": "blob", "content": text}))
            .collect();
        let made = self
            .call(
                token,
                Method::POST,
                &format!("/repos/{repo}/git/trees"),
                Some(json!({"base_tree": tree, "tree": entries})),
                &[201],
                "the bump's tree",
            )
            .await?;
        let new_tree = parse(&made, "tree", |v| v["sha"].as_str().map(str::to_owned))?;
        let made = self
            .call(
                token,
                Method::POST,
                &format!("/repos/{repo}/git/commits"),
                Some(json!({"message": bump.title, "tree": new_tree, "parents": [base.sha]})),
                &[201],
                "the bump's commit",
            )
            .await?;
        let new_commit = parse(&made, "commit", |v| v["sha"].as_str().map(str::to_owned))?;
        let url = format!("{}/repos/{repo}/git/refs", self.api);
        let made = json!({"ref": format!("refs/heads/{}", bump.branch), "sha": new_commit});
        match self.ask(Method::POST, &url, token, Some(made)).await?.0 {
            201 => {}
            // The branch is there: GitHub keeps the branch of a pull request
            // closed unmerged, so a press of the same version again finds it.
            // It is moved to the bump unless an open pull request uses it.
            422 => {
                let (owner, _) = split_repo(repo)?;
                let branch = path_part(&bump.branch);
                let open = self
                    .call(
                        token,
                        Method::GET,
                        &format!("/repos/{repo}/pulls?state=open&head={owner}:{branch}"),
                        None,
                        &[200],
                        "the bump branch's pull requests",
                    )
                    .await?;
                let using = parse(&open, "list of pull requests", |v| {
                    v.as_array().map(|a| {
                        a.iter()
                            .filter_map(|p| p["number"].as_u64())
                            .collect::<Vec<_>>()
                    })
                })?;
                if let Some(n) = using.first() {
                    return Err(format!(
                        "the branch {} is in open pull request #{n}: merge or close it first",
                        bump.branch
                    ));
                }
                // Only a bump industry made is moved: a person's branch of
                // the same name is theirs, and moving it would lose their
                // work (AGENTS.md rule 2, fail closed).
                if !self
                    .is_bump(token, repo, &base.branch, &branch, bump)
                    .await?
                {
                    return Err(format!(
                        "the branch {} is there and is not a version bump industry made: \
                         rename or delete it first",
                        bump.branch
                    ));
                }
                self.call(
                    token,
                    Method::PATCH,
                    &format!("/repos/{repo}/git/refs/heads/{branch}"),
                    Some(json!({"sha": new_commit, "force": true})),
                    &[200],
                    "the move of the bump's branch",
                )
                .await?;
            }
            s => return Err(format!("GitHub answered {s} to the bump's branch")),
        }
        let pr = self
            .call(
                token,
                Method::POST,
                &format!("/repos/{repo}/pulls"),
                Some(json!({"title": bump.title, "head": bump.branch, "base": base.branch, "body": bump.body})),
                &[201],
                "the bump's pull request",
            )
            .await?;
        parse(&pr, "pull request", |v| v["number"].as_u64())
    }

    async fn pull(&self, repo: &str, number: u64) -> Result<crate::milestones::Pull, String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let body = self
            .call(
                &token,
                Method::GET,
                &format!("/repos/{repo}/pulls/{number}"),
                None,
                &[200],
                &format!("pull request #{number}"),
            )
            .await?;
        parse(&body, "pull request", |v| {
            Some(crate::milestones::Pull {
                open: v["state"].as_str()? == "open",
                merged: v["merged"].as_bool().unwrap_or(false),
                merge_sha: v["merge_commit_sha"].as_str().map(str::to_owned),
                merged_by: v["merged_by"]["login"].as_str().map(str::to_owned),
            })
        })
    }

    async fn tag(&self, repo: &str, tag: &str, sha: &str) -> Result<(), String> {
        split_repo(repo)?;
        let token = self.act_token(repo).await?;
        let url = format!("{}/repos/{repo}/git/refs", self.api);
        let body = json!({"ref": format!("refs/tags/{tag}"), "sha": sha});
        let (status, _) = self.ask(Method::POST, &url, &token, Some(body)).await?;
        match status {
            201 => Ok(()),
            // There already: fine when it is on the same commit, as after a
            // restart between the tag and the store's write.
            422 => {
                let there = self
                    .call(
                        &token,
                        Method::GET,
                        &format!("/repos/{repo}/git/ref/tags/{}", path_part(tag)),
                        None,
                        &[200],
                        &format!("the tag {tag}"),
                    )
                    .await?;
                let on = parse(&there, "tag", |v| {
                    v["object"]["sha"].as_str().map(str::to_owned)
                })?;
                if on == sha {
                    Ok(())
                } else {
                    Err(format!("the tag {tag} is already on another commit"))
                }
            }
            s => Err(format!("GitHub answered {s} to the tag {tag}")),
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
    /// What was read of each open ticket, for a managed factory's state.
    /// Empty for a factory whose tickets are kept by labels alone.
    pub tickets: Vec<Read>,
    /// The cycles the factory's status says are running.
    pub running: u32,
    /// Each open issue's creation, in seconds since the epoch.
    pub created: BTreeMap<u64, i64>,
}

/// What the queue of one factory is kept by.
#[derive(Debug, Clone, Copy)]
pub struct Rules<'a> {
    /// Its size's `concurrency`.
    pub lanes: u32,
    /// `MW_RESERVED`, expanded.
    pub reserved: &'a BTreeSet<u64>,
    /// The accounts whose blocked marker tehas counts.
    pub markers: &'a BTreeSet<String>,
    /// The workshop's App login when the factory's tickets are managed, none when
    /// they are kept by labels alone. Under managed tickets a `tehas:next` a
    /// person set is a pin to the top, and the queue leaves it alone.
    pub managed: Option<&'a str>,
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
    let building = mcp::verbs::count(&status["queue"]["building"], "queue.building")?.unwrap_or(0);
    Ok(u32::try_from((cycles as u64).max(building)).unwrap_or(u32::MAX))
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
/// cannot be read, no label changes. Under managed tickets a `tehas:next` a
/// person set stays, pinned to the top of the order.
pub async fn sync(
    gh: &Gh,
    mcp: &mcp::Client,
    repo: &str,
    order: &Order,
    rules: &Rules<'_>,
) -> Result<SyncReport, String> {
    let status = mcp
        .call("factory_status", json!({}))
        .await
        .map_err(|e| format!("the factory's status could not be read: {e}"))?;
    let running = running(&status, repo)?;
    let issues = gh.issues(repo).await?;
    let view = view(&issues, rules.reserved, rules.markers);
    let marked = gh.next_labels(repo).await?;
    // An issue the stored order has not met yet still gets a place in it.
    let mut order = queue::reconcile(order, &view);
    let by_hand: BTreeSet<u64> = match rules.managed {
        Some(app) => issues
            .iter()
            .filter_map(|i| i["number"].as_u64().map(|n| (n, i)))
            .filter(|(n, i)| marked.contains(n) && tickets::next_by_hand(&label_events(i), app))
            .map(|(n, _)| n)
            .collect(),
        None => BTreeSet::new(),
    };
    if !by_hand.is_empty() {
        let pins: Vec<Pin> = by_hand.iter().map(|&n| Pin::Issue(n)).collect();
        order.priority.retain(|p| !pins.contains(p));
        order.priority.splice(0..0, pins);
    }
    let want = queue::pick(&order, &view, rules.lanes, running);
    let mut changes = queue::labels(&want, &marked);
    changes.remove.retain(|n| !by_hand.contains(n));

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
                from: None,
            });
        }
    }
    // A person's own `tehas:next` beyond the free lanes still carries it.
    let mut next = want.clone();
    next.extend(by_hand.iter().filter(|n| !want.contains(n)));
    let tickets = match rules.managed {
        Some(_) => ticket_reads(&issues, &view),
        None => Vec::new(),
    };
    let created = issues
        .iter()
        .filter_map(|i| Some((i["number"].as_u64()?, created(i)?)))
        .collect();
    Ok(SyncReport {
        view,
        next,
        added: changes.add,
        removed: changes.remove,
        notes,
        tickets,
        running,
        created,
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
    fn markers_read_by_one_rule_set() {
        let on = Marker::On(vec![12, 34]);
        assert_eq!(marker("<!-- tehas:blocked by=12,34 -->", Reads::Any), on);
        assert_eq!(marker("tehas:blocked by=12,34", Reads::Any), on);
        assert_eq!(
            marker("Waits. tehas:blocked by=12,34\nmore", Reads::Any),
            on
        );
        assert_eq!(
            marker(
                "the `tehas:blocked by=` marker, then tehas:blocked by=12,34",
                Reads::Any
            ),
            on
        );
        assert_eq!(marker("no marker", Reads::Any), Marker::None);
        assert_eq!(
            marker("the `tehas:blocked by=` marker", Reads::Any),
            Marker::None
        );
        let twenty: Vec<String> = (1..=20).map(|n| n.to_string()).collect();
        assert_eq!(
            marker(
                &format!("tehas:blocked by={}", twenty.join(",")),
                Reads::Any
            ),
            Marker::On((1..=20).collect())
        );
        assert_eq!(
            marker("tehas:blocked by=999999999", Reads::Any),
            Marker::On(vec![999_999_999])
        );
        for bad in [
            "tehas:blocked by=,",
            "tehas:blocked by=012",
            "tehas:blocked by=1,02",
            "tehas:blocked by=1,,2",
            "tehas:blocked by=1,",
            "tehas:blocked by=1234567890",
            "tehas:blocked by=12.",
            "tehas:blocked by=12abc",
            "<!-- tehas:blocked by=2 and 3 -->",
            "<!-- tehas:blocked by=2",
            "<!-- tehas:blocked by=#12 -->",
            "<!-- tehas:blocked by= 12 -->",
            "<!-- tehas:blocked -->",
            "the `<!-- tehas:blocked by=` marker",
            "tehas:blocked by=1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21",
        ] {
            assert_eq!(marker(bad, Reads::Any), Marker::Unreadable, "{bad}");
        }
        // A hold reads only wrapped markers, and skips one that does not read.
        assert_eq!(
            marker("tehas:blocked by=12,34", Reads::Wrapped),
            Marker::None
        );
        assert_eq!(
            marker(
                "tehas:blocked by=5 <!-- tehas:blocked by=05 --> <!-- tehas:blocked by=6 -->",
                Reads::Wrapped
            ),
            Marker::On(vec![6])
        );
        assert_eq!(
            marker(
                "tehas:blocked by=5 <!-- tehas:blocked by=05 -->",
                Reads::Wrapped
            ),
            Marker::Unreadable
        );
        // For an epic, the first wrapped marker that reads comes before a
        // bare one, and a bare one that reads before none.
        assert_eq!(
            marker("tehas:blocked by=5 <!-- tehas:blocked by=6 -->", Reads::Any),
            Marker::On(vec![6])
        );
        assert_eq!(
            marker(
                "tehas:blocked by=5 <!-- tehas:blocked by=06 -->",
                Reads::Any
            ),
            Marker::On(vec![5])
        );
    }

    /// The window's start as `since` takes it, and the reading back of
    /// GitHub's own times: the two must be the same shape, and each is the
    /// inverse of the other. The strings themselves are fixed once by
    /// `epoch_of` above, so this test only asks that writing reads back and
    /// that a second no date names is refused.
    #[test]
    fn github_times_are_written_as_they_are_read() {
        for t in [0i64, 1_793_277_005, 1_793_683_200] {
            assert_eq!(
                epoch_of(&github_stamp(t).unwrap()),
                Some(u64::try_from(t).unwrap()),
                "{t}"
            );
        }
        // A clock past the last year chrono can name a date of this shape. A
        // window before the epoch is not refused here - it stamps a date, as
        // any second does - and is not what the reader is ever given: the pass
        // takes the clock as a `u64` of seconds since the epoch, so its window
        // is a signed second no earlier than the epoch minus the window.
        assert_eq!(github_stamp(i64::MAX), None);
    }
}
