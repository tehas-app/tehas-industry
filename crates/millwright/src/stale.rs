//! Abandoned work (spec 2026-11-02, "Finding abandoned work"): a stopped
//! issue or a factory's pull request that nobody has touched for some hours.
//! The millwright's own activity does not count, so it cannot keep a ticket
//! looking fresh by touching it. What GitHub answers is read by [`items`],
//! and industry's refresh asks by [`asks`]; [`stale`] decides, with no
//! network, clock or files.

use chrono::DateTime;
use queue::pull;
use serde_json::Value;
pub use wire::refreshes::Ask;

use crate::pulls::{STOP_LABEL, ago};

/// The label a handoff puts on an issue beside [`STOP_LABEL`].
pub use queue::ticket::label::QUESTION;
/// A refresh is queued or running.
pub use queue::ticket::label::REFRESHING;
/// A run owns the issue.
pub use queue::ticket::label::RUNNING;

/// The most hours a setting may give: a month.
pub const HOURS_MAX: u64 = 720;

/// How many timeline items are read per ticket. When every one is the
/// millwright's own, the last other activity is older than all of them.
pub const EVENTS: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Issue,
    Pull,
}

/// One touch of a ticket: who and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Touch {
    pub who: String,
    pub at: String,
}

/// An open issue or pull request, as far as staleness goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    pub number: u64,
    pub title: String,
    /// When it was opened, and by whom: the floor of its activity.
    pub opened: Touch,
    /// Its touches, in any order.
    pub touches: Vec<Touch>,
    /// The timeline was cut at [`EVENTS`].
    pub cut: bool,
    /// Its own labels, and for a pull request its issue's too.
    pub labels: Vec<String>,
    /// For a pull request: the issue its branch names.
    pub issue: Option<u64>,
    /// For a pull request: its head commit.
    pub head: String,
    pub draft: bool,
    pub conflicting: bool,
    /// For a pull request: the other open pull requests that close its issue.
    pub others: Vec<u64>,
}

fn seconds(at: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(at).ok().map(|t| t.timestamp())
}

impl Item {
    fn has(&self, label: &str) -> bool {
        self.labels.iter().any(|l| l == label)
    }

    /// The newest touch by anyone not ignored, or None when none can be
    /// known: every touch read is ignored and the timeline was cut.
    pub fn last(&self, ignore: &[String]) -> Option<&Touch> {
        let counted = |t: &&Touch| !ignore.iter().any(|i| settings::same_login(i, &t.who));
        let newest = self
            .touches
            .iter()
            .chain(std::iter::once(&self.opened))
            .filter(counted)
            .filter_map(|t| seconds(&t.at).map(|s| (s, t)))
            .max_by_key(|(s, _)| *s)
            .map(|(_, t)| t);
        let all_ignored = !self.touches.is_empty() && self.touches.iter().all(|t| !counted(&t));
        if self.cut && all_ignored {
            return None;
        }
        newest
    }

    /// The millwright's newest touch, when it is newer than `last`: it has
    /// acted since anyone else did, and the ticket waits on someone else.
    pub fn acted(&self, ignore: &[String], last: &Touch) -> Option<&Touch> {
        let after = seconds(&last.at)?;
        self.touches
            .iter()
            .filter(|t| ignore.iter().any(|i| settings::same_login(i, &t.who)))
            .filter_map(|t| seconds(&t.at).map(|s| (s, t)))
            .filter(|(s, _)| *s > after)
            .max_by_key(|(s, _)| *s)
            .map(|(_, t)| t)
    }

    /// A conflict that is the millwright's to resolve. Industry asks the
    /// factory to refresh a conflicting pull request (tehas-industry#821),
    /// and `asks` are its asks from `industry status --json`. One the
    /// factory took or declined at this head at least `hours` before `now`,
    /// and that still conflicts, is one the refresh did not resolve, for a
    /// reason GitHub does not show: a refresh that parked, its cap, a changed
    /// body. Not while a refresh is queued, and not when another open pull
    /// request closes the issue: that one carries the work, a takeover's or
    /// a person's. With no ask at this head it is never a takeover: industry
    /// has not had its turn.
    pub fn takeover(&self, asks: &[Ask], hours: u64, now: i64) -> bool {
        let bound = i64::try_from(hours.saturating_mul(3600)).unwrap_or(i64::MAX);
        self.kind == Kind::Pull
            && self.conflicting
            && !self.has(REFRESHING)
            && self.others.is_empty()
            && !self.head.is_empty()
            && asks.iter().any(|a| {
                a.pr == self.number
                    && a.head_sha == self.head
                    && a.answered()
                    && now.saturating_sub(a.since) >= bound
            })
    }
}

/// The items stale at `now`, one line each, oldest first:
///
/// ```text
/// stale issue #<n> last=<ISO> by=<login> for=<age> mw=<ISO|-> <title>
/// stale pull #<n> issue=<n> last=<ISO> by=<login> for=<age> mw=<ISO|-> draft=<yes|no> conflict=<yes|no> also=<n,...|-> takeover=<yes|no> <title>
/// ```
///
/// An issue a run owns is not stale. `mw=` is the millwright's touch since
/// the last one by anyone else: it has acted, and acting again only repeats
/// it. `also=` the other open pull requests that close the issue.
/// `takeover=yes` is [`Item::takeover`] with `asks`. An item whose last
/// touch cannot be known is left out: a wrong `stale` would act on it.
pub fn stale(items: &[Item], asks: &[Ask], ignore: &[String], hours: u64, now: i64) -> Vec<String> {
    let bound = i64::try_from(hours.saturating_mul(3600)).unwrap_or(i64::MAX);
    let mut found: Vec<(i64, String)> = Vec::new();
    for it in items {
        if it.has(RUNNING) {
            continue;
        }
        let Some(last) = it.last(ignore) else {
            continue;
        };
        let Some(at) = seconds(&last.at) else {
            continue;
        };
        if now.saturating_sub(at) < bound {
            continue;
        }
        let age = ago(&last.at, now).unwrap_or_else(|| "-".to_owned());
        let mw = it.acted(ignore, last).map_or("-", |t| t.at.as_str());
        let yes = |b: bool| if b { "yes" } else { "no" };
        let line = match it.kind {
            Kind::Issue => format!(
                "stale issue #{} last={} by={} for={age} mw={mw} {}",
                it.number, last.at, last.who, it.title
            ),
            Kind::Pull => format!(
                "stale pull #{} issue={} last={} by={} for={age} mw={mw} draft={} conflict={} also={} takeover={} {}",
                it.number,
                it.issue.map_or("-".to_owned(), |n| n.to_string()),
                last.at,
                last.who,
                yes(it.draft),
                yes(it.conflicting),
                if it.others.is_empty() {
                    "-".to_owned()
                } else {
                    it.others
                        .iter()
                        .map(u64::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                },
                yes(it.takeover(asks, hours, now)),
                it.title
            ),
        };
        found.push((at, line));
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, l)| l).collect()
}

/// A count of hours from a setting: whole, 1 to [`HOURS_MAX`].
pub fn hours(text: &str) -> Result<u64, String> {
    match text.parse::<u64>() {
        Ok(h) if (1..=HOURS_MAX).contains(&h) && !text.starts_with('0') => Ok(h),
        _ => Err(format!(
            "the hours are whole, 1 to {HOURS_MAX}, not {text:?}"
        )),
    }
}

/// The query [`items`] reads: the stopped and questioned issues, and the open
/// pull requests, each with its last touches.
pub fn query() -> String {
    let touches = |extra: &str| {
        format!(
            "timelineItems(last: {EVENTS}, itemTypes: [ISSUE_COMMENT, LABELED_EVENT, UNLABELED_EVENT, \
             REOPENED_EVENT, ASSIGNED_EVENT, CROSS_REFERENCED_EVENT{extra}]) {{ totalCount nodes {{ __typename
        ... on IssueComment {{ createdAt author {{ login }} }}
        ... on LabeledEvent {{ createdAt actor {{ login }} }}
        ... on UnlabeledEvent {{ createdAt actor {{ login }} }}
        ... on ReopenedEvent {{ createdAt actor {{ login }} }}
        ... on AssignedEvent {{ createdAt actor {{ login }} }}
        ... on CrossReferencedEvent {{ createdAt actor {{ login }} }}"
        )
    };
    let issue = touches("");
    let pull = touches(
        ", PULL_REQUEST_COMMIT, PULL_REQUEST_REVIEW, READY_FOR_REVIEW_EVENT, \
         CONVERT_TO_DRAFT_EVENT, HEAD_REF_FORCE_PUSHED_EVENT",
    );
    format!(
        "query($owner: String!, $name: String!) {{
  repository(owner: $owner, name: $name) {{
    stopped: issues(states: OPEN, labels: [\"{STOP_LABEL}\"], first: 100) {{ totalCount nodes {{ ...I }} }}
    asked: issues(states: OPEN, labels: [\"{QUESTION}\"], first: 100) {{ totalCount nodes {{ ...I }} }}
    pullRequests(states: OPEN, first: 100) {{ totalCount nodes {{
      number title isDraft mergeable headRefName headRefOid createdAt lastEditedAt
      author {{ login }} editor {{ login }}
      labels(first: 50) {{ nodes {{ name }} }}
      closingIssuesReferences(first: 5) {{ nodes {{ number labels(first: 50) {{ nodes {{ name }} }}
        closedByPullRequestsReferences(first: 10, includeClosedPrs: false) {{ nodes {{ number }} }} }} }}
      {pull}
        ... on PullRequestCommit {{ commit {{ committedDate author {{ user {{ login }} }} }} }}
        ... on PullRequestReview {{ createdAt author {{ login }} }}
        ... on ReadyForReviewEvent {{ createdAt actor {{ login }} }}
        ... on ConvertToDraftEvent {{ createdAt actor {{ login }} }}
        ... on HeadRefForcePushedEvent {{ createdAt actor {{ login }} }} }} }}
    }} }}
  }}
}}
fragment I on Issue {{
  number title createdAt lastEditedAt author {{ login }} editor {{ login }}
  labels(first: 50) {{ nodes {{ name }} }}
  closedByPullRequestsReferences(first: 1, includeClosedPrs: false) {{ totalCount }}
  {issue} }} }}
}}"
    )
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

fn nodes(v: &Value) -> &[Value] {
    v["nodes"].as_array().map_or(&[], Vec::as_slice)
}

fn names(v: &Value) -> Vec<String> {
    nodes(&v["labels"])
        .iter()
        .filter_map(|l| l["name"].as_str().map(str::to_owned))
        .collect()
}

fn touch(who: &Value, at: &Value) -> Option<Touch> {
    Some(Touch {
        who: who["login"].as_str().unwrap_or("-").to_owned(),
        at: at.as_str()?.to_owned(),
    })
}

/// Who touched it and when, from the timeline and the last edit of its text.
fn touches(v: &Value) -> (Vec<Touch>, bool) {
    let line = &v["timelineItems"];
    let mut found: Vec<Touch> = nodes(line)
        .iter()
        .filter_map(|e| {
            if let Some(c) = e.get("commit") {
                return touch(&c["author"]["user"], &c["committedDate"]);
            }
            let who = if e.get("actor").is_some() {
                &e["actor"]
            } else {
                &e["author"]
            };
            touch(who, &e["createdAt"])
        })
        .collect();
    found.extend(touch(&v["editor"], &v["lastEditedAt"]));
    let read = nodes(line).len() as u64;
    let cut = line["totalCount"].as_u64().is_some_and(|n| n > read);
    (found, cut)
}

fn base(v: &Value, kind: Kind) -> Option<Item> {
    let (touches, cut) = touches(v);
    Some(Item {
        kind,
        number: v["number"].as_u64()?,
        title: text(v, "title"),
        opened: touch(&v["author"], &v["createdAt"])?,
        touches,
        cut,
        labels: names(v),
        issue: None,
        head: String::new(),
        draft: false,
        conflicting: false,
        others: Vec::new(),
    })
}

/// The items in GitHub's answer to [`query`]: the stopped or questioned
/// issues with no open pull request, and the pull requests `login` opened
/// from a cycle's branch. Any list past one page is an error: a half-read
/// answer would hide what is stale.
pub fn items(answer: &Value, login: &str) -> Result<Vec<Item>, String> {
    let repo = &answer["data"]["repository"];
    if repo.is_null() {
        return Err("GitHub did not answer for the repository".into());
    }
    let mut found: Vec<Item> = Vec::new();
    for list in ["stopped", "asked", "pullRequests"] {
        let total = repo[list]["totalCount"]
            .as_u64()
            .ok_or_else(|| format!("{list}: no count"))?;
        if total > 100 {
            return Err(format!("{list}: {total} open, more than one page of 100"));
        }
    }
    for i in nodes(&repo["stopped"]).iter().chain(nodes(&repo["asked"])) {
        let in_review = i["closedByPullRequestsReferences"]["totalCount"]
            .as_u64()
            .unwrap_or(0)
            > 0;
        if in_review {
            continue;
        }
        let Some(it) = base(i, Kind::Issue) else {
            continue;
        };
        if !found
            .iter()
            .any(|f| f.kind == Kind::Issue && f.number == it.number)
        {
            found.push(it);
        }
    }
    for p in nodes(&repo["pullRequests"]) {
        let head = text(p, "headRefName");
        let Some(number) = pull::issue_of(&head) else {
            continue;
        };
        if !settings::same_login(p["author"]["login"].as_str().unwrap_or_default(), login) {
            continue;
        }
        let Some(mut it) = base(p, Kind::Pull) else {
            continue;
        };
        if let Some(issue) = nodes(&p["closingIssuesReferences"])
            .iter()
            .find(|i| i["number"].as_u64() == Some(number))
        {
            it.labels.extend(names(issue));
            it.others = nodes(&issue["closedByPullRequestsReferences"])
                .iter()
                .filter_map(|o| o["number"].as_u64())
                .filter(|o| *o != it.number)
                .collect();
        }
        it.issue = Some(number);
        it.head = text(p, "headRefOid");
        it.draft = p["isDraft"].as_bool().unwrap_or(false);
        it.conflicting = p["mergeable"].as_str() == Some("CONFLICTING");
        found.push(it);
    }
    Ok(found)
}

/// The refresh asks of `factory` in `snapshot`, what `industry status
/// --json` prints. A snapshot that does not read, or does not name the
/// factory, is an error: no ask read is no takeover, never a guess.
pub fn asks(snapshot: &str, factory: &str) -> Result<Vec<Ask>, String> {
    let s: wire::status::Snapshot =
        serde_json::from_str(snapshot).map_err(|e| format!("industry status --json: {e}"))?;
    s.pools
        .into_iter()
        .flat_map(|p| p.factories)
        .find(|f| f.name == factory)
        .map(|f| f.refreshes.asks)
        .ok_or_else(|| format!("industry status --json names no factory {factory:?}"))
}
