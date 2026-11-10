//! Whether the line is blocked on merges (issue #354): the factory's own pull
//! requests waiting for a person, and its own pull requests GitHub says were
//! merged within some hours. "Feed the line" reads the two counts before it
//! queues more, so a ready label stops becoming another parked pull request.
//! [`changes`] reads GitHub; [`line`] decides, with no network, clock or files.

use std::collections::BTreeSet;

use chrono::DateTime;
use queue::pull::{self, Mark};
use serde_json::Value;

/// The label for work done whose review and merge wait on a person. The
/// factory's refresh clears [`NEEDS`] hourly on its pull requests whose issue
/// carries this one, so a pull request can wait on a person with only this.
pub use queue::ticket::label::AWAITING_MERGE as AWAITING;
/// The label a handoff puts on an issue when no cycle runs and a person is
/// needed.
pub use queue::ticket::label::NEEDS_PERSON as NEEDS;
/// A refresh is queued or running for the pull request.
pub use queue::ticket::label::REFRESHING;
/// A run owns the issue: nothing waits on a person yet.
pub use queue::ticket::label::RUNNING;

/// The most hours a window may span: a month.
pub const HOURS_MAX: u64 = 720;

/// The most pull requests [`changes`] reads, each list one page. Past it
/// nothing is read at all: a half-read answer would hide a merge.
pub const PAGE_MAX: u64 = 100;

/// Where a pull request of the factory stands between the line and a merge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// A person has to act: review it, or merge what is ok to merge.
    Waiting,
    /// GitHub says it was merged at or after the window.
    Merged,
    /// Neither: closed unmerged, or open and waiting on the factory.
    Other,
}

/// One pull request of the factory, open or closed, as far as a merge goes.
///
/// `labels` holds its own labels and those of the issue its branch names:
/// tehas parks work on the issue, and a pull request the factory has proven
/// fine to merge keeps only [`AWAITING`] of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub number: u64,
    /// The issue its branch names. None when the read did not answer for it:
    /// its state is not known, so it counts neither way.
    pub issue: Option<u64>,
    pub labels: Vec<String>,
    /// Whether GitHub says it is a draft. A draft is not a merge, whatever its
    /// `mergeable` says.
    pub draft: bool,
    /// GitHub's `mergeable`: `MERGEABLE`, `CONFLICTING`, `UNKNOWN` while it
    /// has not been computed, or None when the read did not carry it.
    pub mergeable: Option<String>,
    /// When GitHub says it was merged, as the read carried it: absent, empty
    /// or unreadable when it has not said so in a way that compares. Where it
    /// does not compare, [`Change::merged`] is what answers whether the pull
    /// request is closed.
    pub merged_at: Option<ChangeTime>,
    /// Whether the read answered for it among the repository's merged pull
    /// requests. A merged pull request keeps `tehas:awaiting-merge` until a
    /// refresh clears it and a merged one gets none, so GitHub's list is the
    /// only word that it is closed: [`state_of`] needs it where its
    /// [`Change::merged_at`] does not compare.
    pub merged: bool,
    /// Its own text and address, for the owner's list.
    pub title: String,
    pub url: String,
}

/// The time GitHub gives for a merge, kept as it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeTime(pub String);

impl ChangeTime {
    /// Whether it is at or after `window`. None when it names no time the rule
    /// can compare: an empty one, one that does not read, or one that has not
    /// come. Such a `mergedAt` is no answer, so the labels and the list the
    /// read found the pull request in speak instead of a state invented from a
    /// clock that disagrees with GitHub's. `now` is the caller's, the same
    /// reading the window was struck from: a rule with a clock inside it cannot
    /// be tested against a day it names.
    pub fn at_or_after(&self, window: i64, now: i64) -> Option<bool> {
        if self.0.is_empty() {
            return None;
        }
        let at = seconds(&self.0)?;
        if at > now {
            return None;
        }
        Some(at >= window)
    }
}

impl Change {
    fn has(&self, label: &str) -> bool {
        self.labels.iter().any(|l| l == label)
    }

    /// Whether a person has to act on it: by the labels, never the title. A
    /// `HALT: ` title follows the labels only as often as `factory titles`
    /// runs, so counting titles would count a stale one. Where the rule of
    /// [`queue::pull`] speaks, its answer is used; the one case it does not
    /// cover is the factory's own call, which its mark never reads.
    fn waiting(&self) -> bool {
        let on: BTreeSet<&str> = self.labels.iter().map(String::as_str).collect();
        if pull::mark(&on, &on) == Mark::Halt {
            return true;
        }
        if self.has(RUNNING) || self.has(REFRESHING) {
            return false;
        }
        self.has(AWAITING)
    }
}

/// Where `change` stands at `window`, a bound the caller struck from `now`:
/// merged at or after it, waiting on a person, or neither.
///
/// A merge is GitHub's `mergedAt` alone: no cycle outcome is read, because no
/// outcome string of this repository says "merged". A pull request GitHub has
/// not said was merged has not merged whatever its labels are, so a `mergedAt`
/// that does not compare leaves the labels to speak for an open pull request.
/// A closed one is the case the labels cannot speak for: it keeps the label
/// that names a waiting person and gets no refresh to clear it, so where the
/// read answered for the pull request among the merged and its `mergedAt` does
/// not compare, it is GitHub's closed one, not a merge to do.
pub fn state_of(change: &Change, window: i64, now: i64) -> State {
    // Where the read answered for it among the merged, GitHub's word decides
    // and the labels never do: a closed pull request keeps the label that names
    // a waiting person and gets no refresh to clear it, so the labels would
    // hand the owner a merge that is already done. It counts as this window's
    // merge only on a `mergedAt` that compares; one GitHub did not give is no
    // merge to count, and no waiting row either.
    if change.merged {
        return match change
            .merged_at
            .as_ref()
            .and_then(|at| at.at_or_after(window, now))
        {
            Some(true) => State::Merged,
            _ => State::Other,
        };
    }
    // An open pull request: a `mergedAt` should not be there at all, so a
    // present one is read as a hiccup and the labels speak.
    match change
        .merged_at
        .as_ref()
        .and_then(|at| at.at_or_after(window, now))
    {
        Some(true) => State::Merged,
        // GitHub says it merged, and outside the window. Read as a hiccup on an
        // open pull request: no person waits on what a merge closed, so the
        // labels stay out of it.
        Some(false) => State::Other,
        None => waiting_or_other(change),
    }
}

fn waiting_or_other(change: &Change) -> State {
    if change.waiting() {
        State::Waiting
    } else {
        State::Other
    }
}

/// What [`line`] counted, in the order it counted it. The numbers leave in
/// that function's own lines, so there is no reader of this but `line`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Count {
    /// The factory's open pull requests a person has to act on.
    waiting: Vec<u64>,
    /// Its own pull requests GitHub says it merged within the window.
    merged: Vec<u64>,
    /// The pull requests whose state was not read: counted nowhere.
    left: Vec<u64>,
}

fn list(v: &[u64]) -> String {
    if v.is_empty() {
        return "-".to_owned();
    }
    v.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
}

/// The counts and the owner's merge list, one line each:
///
/// ```text
/// waiting <n> <pr,...|->
/// merged <n> <pr,...|->
/// left <n> <pr,...|->
/// merge #<pr> issue=<n|-> mergeable=<yes|no|unknown> draft=<yes|no> url=<url> <title>
/// ```
///
/// `waiting` is what "Feed the line" compares with the sweep's `queued`, and
/// only when that queue holds something to start: an empty queue waits on no
/// pull request, so the wait on merges is no reason to hold;
/// `merged` counts what GitHub says was merged at or after `window`, a bound
/// and a `now` the caller passes in: a clock read here could not be tested.
/// The `merge` rows are the pull requests `waiting` counts, in the order the
/// owner should take them: what GitHub says merges, then a state it has not
/// computed or a draft, then a conflict, and the numbers break ties. A pull
/// request whose state was not read is a `left` line and counts nowhere, which
/// is why the rule is to hold and say so, not to label. A draft is named as
/// one: the owner is not sent to a pull request nobody has asked to review.
/// Only the factory's own pull requests are in `changes`: a person's and a
/// takeover branch are not the line's.
pub fn line(changes: &[Change], window: i64, now: i64) -> Vec<String> {
    let mut counted = Count::default();
    let mut rows: Vec<(u8, u64, String)> = Vec::new();
    for change in changes {
        if change.issue.is_none() {
            counted.left.push(change.number);
            continue;
        }
        match state_of(change, window, now) {
            State::Waiting => {
                counted.waiting.push(change.number);
                // `unknown` sorts last: the owner is not sent to a merge that
                // may not be one, and a conflict waits behind what is clean.
                // Only GitHub's own word counts as a merge: `UNKNOWN` is a
                // state it has not computed, and a draft is not mergeable at
                // all, so both sort with the states the owner cannot trust.
                let (rank, mergeable) = match change.mergeable.as_deref() {
                    Some("CONFLICTING") => (2u8, "no"),
                    Some("MERGEABLE") if !change.draft => (0, "yes"),
                    Some("UNKNOWN") | None => (1, "unknown"),
                    Some(_) => (1, "no"),
                };
                rows.push((
                    rank,
                    change.number,
                    format!(
                        "merge #{} issue={} mergeable={} draft={} url={} {}",
                        change.number,
                        change
                            .issue
                            .map_or_else(|| "-".to_owned(), |n| n.to_string()),
                        mergeable,
                        if change.draft { "yes" } else { "no" },
                        change.url,
                        change.title,
                    ),
                ));
            }
            State::Merged => counted.merged.push(change.number),
            State::Other => {}
        }
    }
    let mut lines = vec![
        format!(
            "waiting {} {}",
            counted.waiting.len(),
            list(&counted.waiting)
        ),
        format!("merged {} {}", counted.merged.len(), list(&counted.merged)),
        format!("left {} {}", counted.left.len(), list(&counted.left)),
    ];
    rows.sort_by_key(|(rank, number, _)| (*rank, *number));
    lines.extend(rows.into_iter().map(|(_, _, line)| line));
    lines
}

/// A count of hours from a setting: whole, 1 to [`HOURS_MAX`]. The characters
/// are checked first, because a Rust integer accepts a leading `+` and a
/// surrounding space, and `mw-env.sh` rejects both: the two validators say the
/// same thing about a setting a person writes.
pub fn hours(text: &str) -> Result<u64, String> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    match (digits, text.parse::<u64>()) {
        (true, Ok(h)) if (1..=HOURS_MAX).contains(&h) && !text.starts_with('0') => Ok(h),
        _ => Err(format!(
            "the hours are whole, 1 to {HOURS_MAX}, not {text:?}"
        )),
    }
}

/// The seconds of an RFC 3339 time, or None when it does not read or has not
/// come.
fn seconds(at: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(at)
        .ok()
        .map(|t| t.timestamp())
        .filter(|s| *s >= 0)
}

/// The fields of one pull request, shared by the two lists so they cannot
/// drift apart. Only the labels decide a waiting pull request; `isDraft` goes
/// to the owner's line alone, which says what a pull request is and never
/// counts one. The issue's labels come along because tehas parks a stopped
/// cycle on its issue, and `factory titles` is what moves the word to the pull
/// request, once a pass.
const PULL_FIELDS: &str = "number title url isDraft mergeable headRefName \
     author { __typename login } labels(first: 50) { nodes { name } } \
     closingIssuesReferences(first: 5) { nodes { number \
       labels(first: 50) { nodes { name } } } }";

/// The query [`changes`] sends: every open pull request, and the merged ones
/// most recently updated first, one page of each.
///
/// Closed unmerged pull requests are not read: one cannot answer a count of
/// merges, and a repository's whole closed history would never finish. The
/// window is [`line`]'s alone, on GitHub's `mergedAt`. GitHub cannot order
/// pull requests by `mergedAt` (its order fields are `CREATED_AT` and
/// `UPDATED_AT`), so the merged list is ordered by `updatedAt`, newest first.
/// A merge updates the pull request, so its `updatedAt` is never before its
/// `mergedAt`: once a page reaches an `updatedAt` before the window, nothing
/// past the page merged inside it. [`changes`] checks that reach, so a
/// repository with a long history reads in one page, and one whose newest
/// [`PAGE_MAX`] updates all fall inside the window is an error, not a count
/// of what the page happened to see.
pub fn query() -> String {
    format!(
        "query($owner: String!, $name: String!) {{
  repository(owner: $owner, name: $name) {{
    open: pullRequests(states: OPEN, first: {PAGE_MAX}) {{
      totalCount nodes {{ {PULL_FIELDS} }} }}
    merged: pullRequests(states: MERGED, first: {PAGE_MAX},
                         orderBy: {{field: UPDATED_AT, direction: DESC}}) {{
      totalCount nodes {{ {PULL_FIELDS} mergedAt updatedAt }} }}
  }}
}}
"
    )
}

/// Whether a page of merged pull requests, newest update first, reaches back
/// before `window`: its last one was updated before it. An `updatedAt` that
/// does not read is no reach.
fn reaches(list: &Value, window: i64) -> bool {
    nodes(list)
        .last()
        .and_then(|p| p["updatedAt"].as_str())
        .and_then(seconds)
        .is_some_and(|at| at < window)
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

/// The pull requests `login` opened from a cycle's branch, in GitHub's answer
/// to [`query`]. A list past one page is an error: a half-read answer would
/// hide a waiting pull request or a merge. A pull request that does not close
/// the issue its branch names keeps [`Change::issue`] empty, and [`line`]
/// leaves it a `left` line.
///
/// The merged list may be longer than its page: a repository's merges only
/// grow. It is whole for `window` when the page's last pull request was last
/// updated before `window`, because a merge inside the window would have
/// updated its pull request inside it too (see [`query`]).
pub fn changes(answer: &Value, login: &str, window: i64) -> Result<Vec<Change>, String> {
    let repo = &answer["data"]["repository"];
    if repo.is_null() {
        return Err("GitHub did not answer for the repository".into());
    }
    for list in ["open", "merged"] {
        let total = repo[list]["totalCount"]
            .as_u64()
            .ok_or_else(|| format!("{list}: no count"))?;
        if total > PAGE_MAX && !(list == "merged" && reaches(&repo[list], window)) {
            return Err(format!("{list}: {total}, more than one page of {PAGE_MAX}"));
        }
    }
    let mut found = Vec::new();
    for list in ["open", "merged"] {
        for p in nodes(&repo[list]) {
            let Some(issue) = pull::issue_of(&text(p, "headRefName")) else {
                continue;
            };
            if !settings::same_login(p["author"]["login"].as_str().unwrap_or_default(), login) {
                continue;
            }
            let Some(number) = p["number"].as_u64() else {
                continue;
            };
            let mut labels = names(p);
            // The issue's labels only where the branch names it, so the two
            // never mix with another issue's.
            let linked = nodes(&p["closingIssuesReferences"])
                .iter()
                .find(|i| i["number"].as_u64() == Some(issue));
            if let Some(i) = linked {
                labels.extend(names(i));
            }
            found.push(Change {
                number,
                issue: linked.map(|_| issue),
                labels,
                draft: p["isDraft"].as_bool().unwrap_or(false),
                mergeable: p["mergeable"].as_str().map(str::to_owned),
                merged_at: p["mergedAt"].as_str().map(|t| ChangeTime(t.to_owned())),
                merged: list == "merged",
                title: text(p, "title"),
                url: text(p, "url"),
            });
        }
    }
    Ok(found)
}

/// Why a merge read gave no lines: a setting (78) or GitHub not read (2).
#[derive(Debug)]
pub struct Unread {
    pub code: u8,
    pub why: String,
}

/// The merge read whole, as `industry-millwright merges` prints it: the
/// settings checked first (rule 2), then GitHub's answer through `gh`.
pub fn read(
    gh: &crate::github::Gh,
    repo: &str,
    login: &str,
    hours_text: &str,
    now: i64,
) -> Result<Vec<String>, Unread> {
    let setting = |why: String| Unread { code: 78, why };
    let hours = hours(hours_text).map_err(setting)?;
    if !crate::pulls::is_login(login) {
        return Err(setting(format!(
            "the factory's login is <name> or <slug>[bot], not {login:?}"
        )));
    }
    let seconds = i64::try_from(hours.saturating_mul(3600)).unwrap_or(i64::MAX);
    let window = now.saturating_sub(seconds);
    gh.merge_answer(repo)
        .and_then(|a| changes(&a, login, window))
        .map(|c| line(&c, window, now))
        .map_err(|why| Unread {
            code: 2,
            why: format!("{repo}: merges: GitHub not read: {why}"),
        })
}
