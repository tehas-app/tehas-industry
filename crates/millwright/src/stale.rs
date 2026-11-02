//! Abandoned work (spec 2026-11-02, "Finding abandoned work"): a stopped
//! issue or a factory's pull request that nobody has touched for some hours.
//! The millwright's own activity does not count, so it cannot keep a ticket
//! looking fresh by touching it. What GitHub answers is read by [`items`];
//! [`stale`] decides, with no network, clock or files.

use chrono::DateTime;
use queue::pull;
use serde_json::Value;

use crate::pulls::{STOP_LABEL, ago};

/// The label a handoff puts on an issue; its pull request is then not
/// refreshed (adapter README, "Facts that drive everything").
pub const QUESTION: &str = "tehas:question";
/// A refresh is queued or running.
pub const REFRESHING: &str = "tehas:refreshing";
/// A run owns the issue.
pub const RUNNING: &str = "tehas:running";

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
    pub draft: bool,
    pub conflicting: bool,
}

/// One login, as GraphQL and REST both name it: `<slug>[bot]` and `<slug>`
/// are the same app.
fn same(a: &str, b: &str) -> bool {
    let bare = |l: &str| l.strip_suffix("[bot]").unwrap_or(l).to_ascii_lowercase();
    bare(a) == bare(b)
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
        let counted = |t: &&Touch| !ignore.iter().any(|i| same(i, &t.who));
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

    /// The refresh will not take it, so a conflict is the millwright's to
    /// resolve: a draft, or one whose issue carries [`QUESTION`].
    pub fn refresh_skips(&self) -> bool {
        self.kind == Kind::Pull && (self.draft || self.has(QUESTION)) && !self.has(REFRESHING)
    }
}

/// The items stale at `now`, one line each, oldest first:
///
/// ```text
/// stale issue #<n> last=<ISO> by=<login> for=<age> <title>
/// stale pull #<n> issue=<n> last=<ISO> by=<login> for=<age> draft=<yes|no> conflict=<yes|no> takeover=<yes|no> <title>
/// ```
///
/// An issue a run owns is not stale. `takeover=yes` is a conflicting pull
/// request the refresh skips, whose issue no run owns. An item whose last
/// touch cannot be known is left out: a wrong `stale` would act on it.
pub fn stale(items: &[Item], ignore: &[String], hours: u64, now: i64) -> Vec<String> {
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
        let yes = |b: bool| if b { "yes" } else { "no" };
        let line = match it.kind {
            Kind::Issue => format!(
                "stale issue #{} last={} by={} for={age} {}",
                it.number, last.at, last.who, it.title
            ),
            Kind::Pull => format!(
                "stale pull #{} issue={} last={} by={} for={age} draft={} conflict={} takeover={} {}",
                it.number,
                it.issue.map_or("-".to_owned(), |n| n.to_string()),
                last.at,
                last.who,
                yes(it.draft),
                yes(it.conflicting),
                yes(it.conflicting && it.refresh_skips()),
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
      number title isDraft mergeable headRefName createdAt lastEditedAt
      author {{ login }} editor {{ login }}
      labels(first: 50) {{ nodes {{ name }} }}
      closingIssuesReferences(first: 5) {{ nodes {{ number labels(first: 50) {{ nodes {{ name }} }} }} }}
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
        draft: false,
        conflicting: false,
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
        if !same(p["author"]["login"].as_str().unwrap_or_default(), login) {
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
        }
        it.issue = Some(number);
        it.draft = p["isDraft"].as_bool().unwrap_or(false);
        it.conflicting = p["mergeable"].as_str() == Some("CONFLICTING");
        found.push(it);
    }
    Ok(found)
}
