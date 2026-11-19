//! What the App's requests cost, as [`crate::Client`] counts them. The
//! workshop, industry's loop and the factories share one installation on an
//! owner, and GitHub gives that installation one budget an hour on each of
//! REST, GraphQL and search. This process's requests are counted here per
//! owner, budget and caller's name, with GitHub's own word on what is left,
//! so a log line can say who spends the budget and how much of it others
//! spent.
//!
//! A GraphQL query is sent with `rateLimit { cost }` ([`with_cost`]), and its
//! answer's cost ([`cost_of`]) is what it counts; a mutation counts 1, as
//! GitHub counts one. A REST request counts 1, and one answered 304, which
//! GitHub does not count, counts 0 and a hit. A read served from what this
//! process keeps is a hit and no call.
//!
//! [`Meter`] is pure: it is handed the time and the headers, and gives back
//! the lines to log. The client keeps one for the whole process.

use std::collections::BTreeMap;

use crate::HeaderMap;
use crate::limit::Budget;

/// Below this share of its limit, in percent, a window's low line is said.
pub const LOW_PERCENT: i64 = 10;
/// A summary is said at least this often, in seconds, while requests go out,
/// even when GitHub names no new window.
pub const SUMMARY_EVERY_SECS: i64 = 3600;
/// How many callers a line names.
const TOP: usize = 5;

/// What one caller spent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Use {
    /// Requests sent.
    pub calls: u64,
    /// GitHub's points.
    pub points: u64,
    /// Reads served without a cost: from what this process keeps, or a 304.
    pub hits: u64,
}

impl Use {
    fn add(&mut self, other: Use) {
        self.calls += other.calls;
        self.points += other.points;
        self.hits += other.hits;
    }
}

/// GitHub's `x-ratelimit-*` headers on one answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Headers {
    pub used: i64,
    pub remaining: i64,
    pub limit: i64,
    /// When the window ends, in seconds since the epoch.
    pub reset: i64,
}

impl Headers {
    /// The four headers, when the answer has every one.
    pub fn of(headers: &HeaderMap) -> Option<Headers> {
        let n = |name: &str| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse::<i64>().ok())
        };
        Some(Headers {
            used: n("x-ratelimit-used")?,
            remaining: n("x-ratelimit-remaining")?,
            limit: n("x-ratelimit-limit")?,
            reset: n("x-ratelimit-reset")?,
        })
    }
}

/// One owner's one budget, for one kind of token, in its current window.
#[derive(Debug, Default)]
struct Window {
    /// Whose budget it is, as the lines say it: "the app" or "a person".
    who: &'static str,
    /// The window's reset, as GitHub last said it.
    reset: Option<i64>,
    /// When this process began to count it.
    since: i64,
    by: BTreeMap<String, Use>,
    last: Option<Headers>,
    low_said: bool,
}

impl Window {
    fn total(&self) -> Use {
        let mut t = Use::default();
        for u in self.by.values() {
            t.add(*u);
        }
        t
    }

    /// The top callers by points, then calls, then hits.
    fn top(&self) -> String {
        let mut by: Vec<(&String, &Use)> = self.by.iter().collect();
        by.sort_by(|a, b| {
            (b.1.points, b.1.calls, b.1.hits)
                .cmp(&(a.1.points, a.1.calls, a.1.hits))
                .then(a.0.cmp(b.0))
        });
        let named: Vec<String> = by
            .iter()
            .take(TOP)
            .map(|(name, u)| {
                format!(
                    "{name} {} points ({} calls, {} hits)",
                    u.points, u.calls, u.hits
                )
            })
            .collect();
        if named.is_empty() {
            "none".to_owned()
        } else {
            named.join(", ")
        }
    }
}

/// The counts of this process, by owner, budget and token. An app's
/// installation token and a person's token each have a budget of their own
/// with its own reset, so they are never counted in one window: mixed, every
/// answer from the other would look like a new window.
///
/// Several tokens of one kind can spend budgets of their own on one owner too
/// (installations of two apps on one organisation, each with its reset), so
/// a window is also told apart by GitHub's reset: one window for each reset
/// an answer names, summed up once that reset has passed.
#[derive(Debug, Default)]
pub struct Meter {
    windows: BTreeMap<(String, Budget, String, Option<i64>), Window>,
    /// The reset the last answer named, by owner, budget and token: where a
    /// count with no answer of its own (a kept read) goes.
    last: BTreeMap<(String, Budget, String), Option<i64>>,
}

/// GitHub's reset, to the minute: one window for answers that name the same
/// reset within a few seconds of each other.
fn reset_key(reset: i64) -> i64 {
    reset.div_euclid(60)
}

/// Whose budget `token` spends, as a key that tells tokens apart and the
/// words a line says. An installation token (`ghs_`) spends the app's
/// budget; any other token spends a person's. The key holds a hash of the
/// token, never the token, and no line holds the key.
pub fn who(token: &str) -> (String, &'static str) {
    use std::hash::{Hash, Hasher};
    if token.starts_with("ghs_") {
        return ("app".to_owned(), "the app");
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    token.hash(&mut h);
    (format!("person {:016x}", h.finish()), "a person")
}

impl Meter {
    pub const fn new() -> Meter {
        Meter {
            windows: BTreeMap::new(),
            last: BTreeMap::new(),
        }
    }

    /// Counts `spent` by the caller `name` on `owner`'s `budget` at `now`,
    /// with the headers of the answer when there was one, and gives back the
    /// lines to log: the summary of a window that has ended (GitHub's reset
    /// moved on, or [`SUMMARY_EVERY_SECS`] went by), and the low line the
    /// first time in a window that less than [`LOW_PERCENT`] is left.
    pub fn record(
        &mut self,
        owner: &str,
        budget: Budget,
        name: &str,
        spent: Use,
        headers: Option<Headers>,
        now: i64,
    ) -> Vec<String> {
        self.record_as(owner, budget, ("app", "the app"), name, spent, headers, now)
    }

    /// [`Meter::record`] for the token `who` names ([`who`]).
    #[allow(clippy::too_many_arguments)]
    pub fn record_as(
        &mut self,
        owner: &str,
        budget: Budget,
        who: (&str, &'static str),
        name: &str,
        spent: Use,
        headers: Option<Headers>,
        now: i64,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        let group = (owner.to_owned(), budget, who.0.to_owned());
        // Windows of this owner, budget and token whose reset has passed, or
        // that have gone on for SUMMARY_EVERY_SECS, are summed up and ended.
        let ended: Vec<_> = self
            .windows
            .iter()
            .filter(|((o, b, t, _), w)| {
                (o, b, t) == (&group.0, &group.1, &group.2)
                    && (w.reset.is_some_and(|r| now >= r)
                        || now.saturating_sub(w.since) >= SUMMARY_EVERY_SECS)
            })
            .map(|(k, _)| k.clone())
            .collect();
        for k in ended {
            if let Some(w) = self.windows.remove(&k)
                && !w.by.is_empty()
            {
                lines.push(summary(owner, budget, &w));
            }
        }
        let key = match headers {
            Some(h) => Some(reset_key(h.reset)),
            None => self.last.get(&group).copied().flatten(),
        };
        if headers.is_some() {
            self.last.insert(group.clone(), key);
        }
        let w = self
            .windows
            .entry((group.0, group.1, group.2, key))
            .or_insert_with(|| Window {
                who: who.1,
                since: now,
                ..Window::default()
            });
        if let Some(h) = headers {
            w.reset = Some(h.reset);
            w.last = Some(h);
        }
        w.by.entry(name.to_owned()).or_default().add(spent);
        if let Some(h) = headers
            && !w.low_said
            && h.limit > 0
            && h.remaining.saturating_mul(100) < h.limit.saturating_mul(LOW_PERCENT)
        {
            w.low_said = true;
            lines.push(low(owner, budget, w, h));
        }
        lines
    }

    /// What each caller spent on `owner`'s `budget` in the current window.
    /// Every token's counts together.
    pub fn usage(&self, owner: &str, budget: Budget) -> BTreeMap<String, Use> {
        let mut all: BTreeMap<String, Use> = BTreeMap::new();
        for ((o, b, _, _), w) in &self.windows {
            if o == owner && *b == budget {
                for (name, u) in &w.by {
                    all.entry(name.clone()).or_default().add(*u);
                }
            }
        }
        all
    }
}

fn budget_name(budget: Budget) -> &'static str {
    match budget {
        Budget::Rest => "rest",
        Budget::Graphql => "graphql",
        Budget::Search => "search",
    }
}

/// `t`, seconds since the epoch, as `HH:MM UTC`.
fn clock(t: i64) -> String {
    let day = t.rem_euclid(86_400);
    format!("{:02}:{:02} UTC", day / 3600, (day % 3600) / 60)
}

/// The points GitHub counted in the window and not this process, from the
/// last headers: its `used` less what this process spent since it began to
/// count. A window this process joined late counts its earlier requests as
/// others'.
pub fn others(used: i64, own: u64) -> u64 {
    u64::try_from(used).unwrap_or(0).saturating_sub(own)
}

fn who_of(w: &Window) -> &'static str {
    if w.who.is_empty() { "the app" } else { w.who }
}

fn summary(owner: &str, budget: Budget, w: &Window) -> String {
    let t = w.total();
    let github = match w.last {
        Some(h) => format!(
            "GitHub counted {} of {} with {} left, {} by others",
            h.used,
            h.limit,
            h.remaining,
            others(h.used, t.points)
        ),
        None => "GitHub said nothing of the budget".to_owned(),
    };
    let to = w
        .reset
        .map(|r| format!(" to {}", clock(r)))
        .unwrap_or_default();
    format!(
        "github budget: {owner} {} as {}, window{to}: this process spent {} points in {} calls, {} hits; {github}; top: {}",
        budget_name(budget),
        who_of(w),
        t.points,
        t.calls,
        t.hits,
        w.top()
    )
}

fn low(owner: &str, budget: Budget, w: &Window, h: Headers) -> String {
    let t = w.total();
    format!(
        "github budget low: {owner} {} as {}: {} of {} left until {}; this process spent {} points of the {} counted, {} by others; top: {}",
        budget_name(budget),
        who_of(w),
        h.remaining,
        h.limit,
        clock(h.reset),
        t.points,
        h.used,
        others(h.used, t.points),
        w.top()
    )
}

/// `query` with `rateLimit { cost remaining resetAt }` asked beside what it
/// asks, so the answer says what it cost. None for a mutation or a
/// subscription, for a query that asks for `rateLimit` itself, and for one
/// whose selection this cannot place it in (a fragment first, say). Pure.
pub fn with_cost(query: &str) -> Option<String> {
    let t = query.trim_start();
    if !(t.starts_with("query") || t.starts_with('{')) || query.contains("rateLimit") {
        return None;
    }
    let mut depth = 0i32;
    let mut in_text = false;
    let mut escaped = false;
    for (i, c) in query.char_indices() {
        if in_text {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_text = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_text = true,
            '(' => depth += 1,
            ')' => depth -= 1,
            '{' if depth == 0 => {
                return Some(format!(
                    "{} rateLimit {{ cost remaining resetAt }}{}",
                    &query[..=i],
                    &query[i + 1..]
                ));
            }
            _ => {}
        }
    }
    None
}

/// The cost GitHub gave in an answer to a query sent [`with_cost`], read
/// without reading the whole answer. A JSON text can hold `"rateLimit":`
/// only as a key: inside a string its quotes would be escaped. Pure.
pub fn cost_of(body: &[u8]) -> Option<u64> {
    const KEY: &[u8] = b"\"rateLimit\"";
    let at = body.windows(KEY.len()).position(|w| w == KEY)? + KEY.len();
    let rest = &body[at..];
    let colon = rest.iter().position(|b| !b.is_ascii_whitespace())?;
    if rest[colon] != b':' {
        return None;
    }
    let mut values =
        serde_json::Deserializer::from_slice(&rest[colon + 1..]).into_iter::<serde_json::Value>();
    values.next()?.ok()?["cost"].as_u64()
}

/// A caller's name as it is counted: each run of digits made `N`, so the
/// type of #12 and of #13 count as one caller. Pure.
pub fn counted_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut digits = false;
    for c in name.chars() {
        if c.is_ascii_digit() {
            if !digits {
                out.push('N');
            }
            digits = true;
        } else {
            digits = false;
            out.push(c);
        }
    }
    out
}

/// The words of a REST path that name a kind of thing, kept as they are in
/// a request's name. Any other part names one thing (an owner, a branch, a
/// login) and is left out.
const KINDS: &[&str] = &[
    "access_tokens",
    "app",
    "assets",
    "blocked_by",
    "collaborators",
    "comments",
    "commits",
    "compare",
    "contents",
    "dependencies",
    "files",
    "git",
    "heads",
    "installation",
    "installations",
    "issues",
    "labels",
    "merge",
    "milestones",
    "permission",
    "pulls",
    "ref",
    "refs",
    "releases",
    "repos",
    "repositories",
    "reviews",
    "sub_issues",
    "tags",
    "tarball",
    "trees",
    "user",
    "zipball",
];

/// A name for a request sent with none: its method and the kinds its path
/// names, so every issue's comments count as one caller and no owner,
/// repository or branch is in a log line. `GET /repos/o/r/issues/12/comments`
/// is `GET /repos/:repo/issues/:n/comments`. Pure.
pub fn rest_name(method: &str, path: &str) -> String {
    let path = path.split(['?', '#']).next().unwrap_or("");
    if path == "/graphql" {
        return "graphql request".to_owned();
    }
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    let mut out = String::new();
    let mut repo = false;
    while let Some(p) = parts.next() {
        if p == "repos" && !repo {
            repo = true;
            parts.next();
            parts.next();
            out.push_str("/repos/:repo");
            continue;
        }
        if p.bytes().all(|b| b.is_ascii_digit()) {
            out.push_str("/:n");
        } else if KINDS.contains(&p) {
            out.push('/');
            out.push_str(p);
            // What follows names a file, which is no kind.
            if p == "contents" || p == "compare" {
                break;
            }
        } else {
            out.push_str("/:x");
        }
    }
    format!("{method} {out}")
}
