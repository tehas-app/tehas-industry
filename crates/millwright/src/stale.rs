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
    /// For a pull request: GitHub has not worked out whether it conflicts
    /// (`UNKNOWN`, or a word this reader does not know). It is then not
    /// [`Item::conflicting`] either, and never a takeover.
    pub mergeable_unknown: bool,
    /// For a pull request: whether the issue its branch names is open, or
    /// `None` when the pull request does not close it, so its state was not
    /// read. Work whose issue is closed has landed or is not wanted, and is
    /// never a takeover (tehas-industry#1114).
    pub issue_open: Option<bool>,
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
        let counted = |t: &&Touch| !ignore.iter().any(|i| queue::login::same_login(i, &t.who));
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
            .filter(|t| ignore.iter().any(|i| queue::login::same_login(i, &t.who)))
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
    /// has not had its turn. Nor when the issue is closed: its work landed
    /// another way, or is not wanted, and the pull request is a person's to
    /// close (tehas-industry#1114).
    ///
    /// Industry asks only for a pull request whose issue carries
    /// `tehas:awaiting-merge` or `needs-human-attention` (and none of
    /// `tehas:running`, `tehas:millwright-escalated` or `tehas:plan`), so one
    /// whose issue carries neither, a `tehas:question` alone among them, is
    /// never a takeover: no ask is ever made for it.
    pub fn takeover(&self, asks: &[Ask], hours: u64, now: i64) -> bool {
        let bound = i64::try_from(hours.saturating_mul(3600)).unwrap_or(i64::MAX);
        self.kind == Kind::Pull
            && self.conflicting
            && self.issue_open == Some(true)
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
/// stale pull #<n> issue=<n> last=<ISO> by=<login> for=<age> mw=<ISO|-> draft=<yes|no> conflict=<yes|no|unknown> also=<n,...|-> closed=<yes|no|-> takeover=<yes|no> <title>
/// ```
///
/// An issue a run owns is not stale. `mw=` is the millwright's touch since
/// the last one by anyone else: it has acted, and acting again only repeats
/// it. `conflict=unknown`: GitHub has not worked it out. `also=` the other
/// open pull requests that close the issue. `closed=` whether that issue is
/// closed, `-` when the pull request does not close it.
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
                "stale pull #{} issue={} last={} by={} for={age} mw={mw} draft={} conflict={} also={} closed={} takeover={} {}",
                it.number,
                it.issue.map_or("-".to_owned(), |n| n.to_string()),
                last.at,
                last.who,
                yes(it.draft),
                if it.mergeable_unknown {
                    "unknown"
                } else {
                    yes(it.conflicting)
                },
                if it.others.is_empty() {
                    "-".to_owned()
                } else {
                    it.others
                        .iter()
                        .map(u64::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                },
                it.issue_open.map_or("-", |open| yes(!open)),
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
      closingIssuesReferences(first: 5) {{ nodes {{ number state labels(first: 50) {{ nodes {{ name }} }}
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

/// The nodes of the list `v`, which the query asks for. One the answer does
/// not carry is a broken read, never an empty list: no rows would read as
/// nothing to take over (tehas-industry#1189).
fn nodes<'a>(v: &'a Value, what: &str) -> Result<&'a [Value], String> {
    v["nodes"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("{what}: no list of nodes"))
}

fn names(v: &Value, what: &str) -> Result<Vec<String>, String> {
    nodes(&v["labels"], &format!("{what}: labels"))?
        .iter()
        .map(|l| {
            l["name"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{what}: a label with no name"))
        })
        .collect()
}

fn flag(v: &Value, key: &str, what: &str) -> Result<bool, String> {
    v[key].as_bool().ok_or_else(|| format!("{what}: no {key}"))
}

fn touch(who: &Value, at: &Value) -> Option<Touch> {
    Some(Touch {
        who: who["login"].as_str().unwrap_or("-").to_owned(),
        at: at.as_str()?.to_owned(),
    })
}

/// Who touched it and when, from the timeline and the last edit of its text,
/// and whether the timeline was cut. A touch with no time, or a timeline
/// with no count, is an error: the last touch decides what is stale.
fn touches(v: &Value, what: &str) -> Result<(Vec<Touch>, bool), String> {
    let line = &v["timelineItems"];
    let what = format!("{what}: timelineItems");
    let read = nodes(line, &what)?;
    let mut found: Vec<Touch> = read
        .iter()
        .map(|e| {
            let t = if let Some(c) = e.get("commit") {
                touch(&c["author"]["user"], &c["committedDate"])
            } else {
                let who = if e.get("actor").is_some() {
                    &e["actor"]
                } else {
                    &e["author"]
                };
                touch(who, &e["createdAt"])
            };
            t.ok_or_else(|| format!("{what}: an item with no time"))
        })
        .collect::<Result<_, _>>()?;
    found.extend(touch(&v["editor"], &v["lastEditedAt"]));
    let total = line["totalCount"]
        .as_u64()
        .ok_or_else(|| format!("{what}: no count"))?;
    Ok((found, total > read.len() as u64))
}

fn base(v: &Value, kind: Kind, list: &str) -> Result<Item, String> {
    let number = v["number"]
        .as_u64()
        .ok_or_else(|| format!("{list}: an item with no number"))?;
    let what = format!("{list} #{number}");
    let (touches, cut) = touches(v, &what)?;
    Ok(Item {
        kind,
        number,
        title: text(v, "title"),
        opened: touch(&v["author"], &v["createdAt"])
            .ok_or_else(|| format!("{what}: no createdAt"))?,
        touches,
        cut,
        labels: names(v, &what)?,
        issue: None,
        head: String::new(),
        draft: false,
        conflicting: false,
        mergeable_unknown: false,
        issue_open: None,
        others: Vec::new(),
    })
}

/// The items in GitHub's answer to [`query`]: the stopped or questioned
/// issues with no open pull request, and the pull requests `login` opened
/// from a cycle's branch. Any list past one page is an error: a half-read
/// answer would hide what is stale. So is a list or a field the query asks
/// for that the answer does not carry, since it would leave an item out or
/// read it as not conflicting (tehas-industry#1189).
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
    for list in ["stopped", "asked"] {
        for i in nodes(&repo[list], list)? {
            let it = base(i, Kind::Issue, list)?;
            let in_review = i["closedByPullRequestsReferences"]["totalCount"]
                .as_u64()
                .ok_or_else(|| {
                    format!(
                        "{list} #{}: closedByPullRequestsReferences: no count",
                        it.number
                    )
                })?
                > 0;
            if in_review {
                continue;
            }
            if !found
                .iter()
                .any(|f| f.kind == Kind::Issue && f.number == it.number)
            {
                found.push(it);
            }
        }
    }
    for p in nodes(&repo["pullRequests"], "pullRequests")? {
        let mut it = base(p, Kind::Pull, "pullRequests")?;
        let what = format!("pullRequests #{}", it.number);
        let head = p["headRefName"]
            .as_str()
            .ok_or_else(|| format!("{what}: no headRefName"))?;
        let Some(number) = pull::issue_of(head) else {
            continue;
        };
        if !queue::login::same_login(p["author"]["login"].as_str().unwrap_or_default(), login) {
            continue;
        }
        let closes = nodes(
            &p["closingIssuesReferences"],
            &format!("{what}: closingIssuesReferences"),
        )?;
        if let Some(issue) = closes.iter().find(|i| i["number"].as_u64() == Some(number)) {
            let of = format!("{what}: issue #{number}");
            it.labels.extend(names(issue, &of)?);
            it.others = nodes(
                &issue["closedByPullRequestsReferences"],
                &format!("{of}: closedByPullRequestsReferences"),
            )?
            .iter()
            .filter_map(|o| o["number"].as_u64())
            .filter(|o| *o != it.number)
            .collect();
            it.issue_open = match issue["state"].as_str() {
                Some("OPEN") => Some(true),
                Some(_) => Some(false),
                None => return Err(format!("{of}: no state")),
            };
        }
        it.issue = Some(number);
        it.head = text(p, "headRefOid");
        it.draft = flag(p, "isDraft", &what)?;
        match p["mergeable"].as_str() {
            Some("CONFLICTING") => it.conflicting = true,
            Some("MERGEABLE") => {}
            // GitHub works it out lazily, and may name a state this reader
            // does not know: neither is read as a conflict or as none.
            Some(_) => it.mergeable_unknown = true,
            None => return Err(format!("{what}: no mergeable")),
        }
        found.push(it);
    }
    Ok(found)
}

/// The refresh asks of `factory` in `snapshot`, what `industry status
/// --json` prints. A snapshot that does not read, or does not name the
/// factory, is an error: no ask read is no takeover, never a guess.
pub fn asks(snapshot: &str, factory: &str) -> Result<Vec<Ask>, String> {
    let s: wire::status::View =
        serde_json::from_str(snapshot).map_err(|e| format!("industry status --json: {e}"))?;
    s.pools
        .into_iter()
        .flat_map(|p| p.factories)
        .find(|f| f.name == factory)
        .map(|f| f.refreshes.asks)
        .ok_or_else(|| format!("industry status --json names no factory {factory:?}"))
}
