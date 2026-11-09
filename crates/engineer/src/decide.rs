//! The decision of what to score (spec, "The trigger"): which merged pull
//! requests are a factory's cycles, which cycle opened each, which wait,
//! which are too old, and which queued cycle is scored next under the day's
//! token limit. Pure, like the priority decision (AGENTS.md rule 4): the
//! network, the clock and the files stay outside. Times are seconds since
//! the epoch, given by the caller.

use serde_json::Value;

/// How long after its merge a cycle may still be scored. Sessions are kept
/// 30 days, so one that waits longer than this is recorded as too old
/// rather than read as its sessions go.
pub const TOO_OLD: i64 = 25 * 86_400;

/// The reason of a cycle that waited past [`TOO_OLD`].
pub const TOO_OLD_REASON: &str = "too old";
/// The reason of a pull request no cycle of the factory opened.
pub const NO_CYCLE: &str = "no cycle opened it: merged by hand, or its sessions are gone";

/// A merged pull request, as the finder reads it from GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pull {
    pub number: u64,
    /// Its page, `https://github.com/<owner>/<name>/pull/<n>`.
    pub url: String,
    /// The head branch.
    pub head: String,
    /// Who opened it, as REST names the account.
    pub author: String,
    pub merged_at: i64,
}

impl Pull {
    /// A pull request of GitHub's REST list, or None when it is not merged
    /// or a field is missing.
    pub fn from_rest(v: &Value) -> Option<Pull> {
        Some(Pull {
            number: v["number"].as_u64()?,
            url: v["html_url"].as_str()?.to_owned(),
            head: v["head"]["ref"].as_str()?.to_owned(),
            author: v["user"]["login"].as_str()?.to_owned(),
            merged_at: epoch(v["merged_at"].as_str()?)?,
        })
    }
}

/// One work run of a factory, from `factory_sessions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// The factory's session id.
    pub id: String,
    pub issue: Option<u64>,
    /// The pull request it opened or worked on.
    pub pr_url: Option<String>,
    /// When it ended; None while it runs.
    pub ended: Option<i64>,
}

impl Run {
    /// A run of a `factory_sessions` answer, or None for one that is not a
    /// work run or has no id.
    pub fn from_session(v: &Value) -> Option<Run> {
        if v["kind"].as_str().is_some_and(|k| k != "work") {
            return None;
        }
        Some(Run {
            id: v["id"].as_str().filter(|s| !s.is_empty())?.to_owned(),
            issue: v["issue"].as_u64(),
            pr_url: v["prUrl"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            ended: v["ended"].as_str().and_then(epoch),
        })
    }
}

/// Seconds since the epoch of an RFC 3339 time.
pub fn epoch(t: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(t)
        .ok()
        .map(|t| t.timestamp())
}

/// Whether a merged pull request is one of the factory's cycles, and if so
/// for which issue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Keep {
    /// A cycle's branch: look for the cycle that opened it.
    Cycle { issue: u64 },
    /// Not a cycle's: left alone, and not recorded.
    Skip(&'static str),
}

/// Whether `pull` is a cycle of the factory whose own account is `login`
/// (`TEHAS_BOT_LOGIN`, when the factory acts as an App). A cycle's branch
/// names its issue. A factory that acts with a token has no login in the
/// settings, so its pull requests are kept on the branch alone, and one a
/// person opened on such a branch finds no cycle and is recorded unscored.
pub fn keep(pull: &Pull, login: Option<&str>) -> Keep {
    let Some(issue) = queue::pull::issue_of(&pull.head) else {
        return Keep::Skip("not a cycle's branch");
    };
    if login.is_some_and(|l| !settings::same_login(l, &pull.author)) {
        return Keep::Skip("not opened by the factory's account");
    }
    Keep::Cycle { issue }
}

/// What the factory's runs say of a merged pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Match {
    /// The cycle that opened it, by session id: queued for scoring.
    Cycle(String),
    /// A run of it has not ended: asked again on the next pass.
    Wait(&'static str),
    /// No cycle can be found: recorded unscored with the reason.
    Unscored(&'static str),
}

/// The cycle that opened the pull request at `url`, among the factory's work
/// runs of its issue. Several runs may have worked on one pull request (a
/// retry continues it): the newest that ended is the one that finished it.
/// Earlier stopped attempts are input as stopped runs, not scored again.
pub fn match_cycle(url: &str, runs: &[Run]) -> Match {
    let mine: Vec<&Run> = runs
        .iter()
        .filter(|r| r.pr_url.as_deref().is_some_and(|u| same_pull(u, url)))
        .collect();
    if mine.iter().any(|r| r.ended.is_none()) {
        return Match::Wait("a run of the pull request has not ended");
    }
    match mine
        .iter()
        .max_by(|a, b| a.ended.cmp(&b.ended).then(a.id.cmp(&b.id)))
    {
        Some(r) => Match::Cycle(r.id.clone()),
        None => Match::Unscored(NO_CYCLE),
    }
}

/// Whether two pull request URLs name one pull request: GitHub's owner and
/// name are not case sensitive, and a trailing slash says nothing.
pub fn same_pull(a: &str, b: &str) -> bool {
    a.trim_end_matches('/')
        .eq_ignore_ascii_case(b.trim_end_matches('/'))
}

/// Whether a cycle merged at `merged_at` is past scoring at `now`.
pub fn too_old(merged_at: i64, now: i64) -> bool {
    now - merged_at > TOO_OLD
}

/// Where the first read of a factory starts: when the engineer first reads
/// it. A cycle merged before then is not scored; a backlog of a month is not
/// worth a month of tokens.
pub fn first_since(now: i64) -> i64 {
    now
}

/// The cursor after a read from `since` that gave `merged`: the newest
/// merge seen, never earlier than `since`. The next read starts at it, the
/// second included, so two merges in one second are both seen and the
/// store keeps each pull request once.
pub fn cursor_after(since: i64, merged: &[Pull]) -> i64 {
    merged.iter().map(|p| p.merged_at).fold(since, i64::max)
}

/// The UTC day of `now`, as days since the epoch: what the token limit
/// counts in.
pub fn utc_day(now: i64) -> i64 {
    now.div_euclid(86_400)
}

/// A cycle in the queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Queued {
    pub factory: String,
    pub pr: u64,
    pub merged_at: i64,
}

/// What to do with the queue now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pick {
    /// Queued cycles past [`TOO_OLD`]: recorded unscored, too old.
    pub too_old: Vec<(String, u64)>,
    /// The cycle to score next: the one merged first, so none waits behind
    /// newer ones. None when the queue is empty or the day's tokens are spent.
    pub next: Option<(String, u64)>,
    /// Why nothing is scored though cycles are queued.
    pub held: Option<&'static str>,
}

/// The queue at `now`, with `spent` tokens used this UTC day of `limit`. At
/// the limit nothing is scored until the next UTC day, and the cycles stay
/// queued: none is skipped for good.
pub fn pick(queue: &[Queued], now: i64, spent: u64, limit: u64) -> Pick {
    let mut out = Pick::default();
    let mut live: Vec<&Queued> = Vec::new();
    for q in queue {
        if too_old(q.merged_at, now) {
            out.too_old.push((q.factory.clone(), q.pr));
        } else {
            live.push(q);
        }
    }
    live.sort_by(|a, b| (a.merged_at, &a.factory, a.pr).cmp(&(b.merged_at, &b.factory, b.pr)));
    if let Some(first) = live.first() {
        if spent >= limit {
            out.held = Some("the day's token limit is spent");
        } else {
            out.next = Some((first.factory.clone(), first.pr));
        }
    }
    out
}
