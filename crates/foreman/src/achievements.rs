//! What the factories finished: the cards of the Achievements panel, as
//! `docs/specs/2026-11-03-achievements.md` describes them in "What counts"
//! and "The card".
//!
//! `cards` is the whole rule and is pure: it takes the issues of the
//! closed-issues query and the lines of `factory history` as plain values,
//! and the moment the panel is drawn as `now`. No network, clock or files:
//! the reads are #376 and the drawing #377.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use crate::github;

/// The window: work closed in the `DAYS` before `now`.
pub const DAYS: i64 = 7;
/// Below this much active time a card shows no throughput: a few lines in a
/// few seconds is not a rate.
pub const MIN_ACTIVE_SECONDS: i64 = 6 * 60;
/// The longest a description may run, in characters.
pub const DESCRIPTION: usize = 140;
/// A day's seconds, for an epic's parts per day.
const DAY_SECONDS: i64 = 24 * 60 * 60;
/// The seconds of an hour, for hours.
const HOUR_SECONDS: i64 = 3600;
/// The label that makes an issue an epic.
const EPIC: &str = "epic";
/// The park reason that still counts as a cycle that went through: waiting
/// on a person to merge.
const MERGE: &str = "merge";
/// The `outcome`s of `tehas history` that say the try did not go through.
/// The adapter prints a word for how the run ended, and these two are the
/// ways a cycle ends without landing: `interrupted` is what a run cut short
/// by a reboot or a deploy reads as (`docs/specs/2026-10-17-industry.md`),
/// and `failed` needs no guess. A park is not among them: `park_reason`
/// reads `outcome` `parked` as the park it is and asks its reason.
const NOT_THROUGH: [&str; 2] = ["interrupted", "failed"];
/// The kinds of history line that are a planning turn, not a cycle: work,
/// and no try at the ticket.
const PLANNING: [&str; 4] = ["plan", "planning", "refine", "brainstorm"];
/// The kinds of history line that are a cycle. A kind that is neither this
/// nor one of those is a flow the panel cannot name, and it counts nothing:
/// hours and success are not guessed at.
const CYCLE: [&str; 4] = ["work", "cycle", "build", "implement"];
/// A rate at or above this is shown whole; below it, with one decimal.
const RATE_WHOLE: f64 = 10.0;

/// The mark beside a card's success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// Every cycle went through: done on the first try.
    Gold,
    /// At least 2 in 3 went through.
    Silver,
    /// At least 1 in 3 went through.
    Bronze,
    /// Fewer, or no cycle at all: the percent shows alone.
    None,
}

impl Mark {
    /// The word beside the medal, so the mark does not rest on colour
    /// alone. `None` has none.
    pub fn word(self) -> Option<&'static str> {
        match self {
            Mark::Gold => Some("Gold"),
            Mark::Silver => Some("Silver"),
            Mark::Bronze => Some("Bronze"),
            Mark::None => None,
        }
    }
}

/// The tokens of one issue, from the gate's `by_issue`. Absent when they
/// are not recorded: a card then shows no tokens line, never a 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
}

impl Tokens {
    /// Whether anything was recorded. A row of two 0s is no tokens.
    fn recorded(&self) -> bool {
        self.input > 0 || self.output > 0
    }
}

/// The head of one tab: what finished, in the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    /// `None` for the All tab.
    pub factory: Option<String>,
    pub epics: usize,
    pub tickets: usize,
    /// The active hours of every ended run of the window. `None` when the
    /// factory has no history, which is not 0.
    pub hours: Option<f64>,
    /// The tokens of the 7 days, when any are recorded.
    pub tokens: Option<Tokens>,
    /// The share of the factory's cycles that went through, of every cycle
    /// of the window, not only the cards'. `None` with no history.
    pub success: Option<u8>,
}

/// One card.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub factory: String,
    pub issue: u64,
    pub title: String,
    /// The first paragraph of the body, markdown stripped, cut at a word.
    /// Empty when the body holds no prose.
    pub description: String,
    /// When it was closed, in seconds since the epoch.
    pub closed_at: i64,
    pub epic: bool,
    /// For an epic, its parts, as `github::parts` reads them.
    pub parts: Vec<u64>,
    /// For an epic, how many of those parts are closed as completed.
    pub parts_done: usize,
    /// Hours with one decimal, `3.4 h`; `None` with no history for the
    /// factory, which the panel says in words.
    pub hours: Option<String>,
    /// The seconds behind `hours`, for the line under the throughput.
    pub seconds: Option<i64>,
    /// `420 lines/h`; `None` below `MIN_ACTIVE_SECONDS` or with no history.
    pub throughput: Option<String>,
    /// The changed lines under the throughput; `None` when there are none.
    pub lines: Option<u64>,
    /// An epic's `2.1 parts/day`; a ticket never has one.
    pub parts_per_day: Option<String>,
    /// The share of cycles that went through; `None` with no cycle at all.
    pub success: Option<u8>,
    pub mark: Mark,
    /// `None` when they are not recorded.
    pub tokens: Option<Tokens>,
}

/// The cards, in the order the panel draws them: epics, then tickets, each
/// newest close first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cards {
    pub epics: Vec<Card>,
    pub tickets: Vec<Card>,
    /// The All tab first, then one per factory, in the order given.
    pub heads: Vec<Head>,
}

/// The history of one factory: `None` when it has none (the gate answered
/// `{"api":1,"lines":null}`), which is not an empty list.
pub type History<'a> = Option<&'a [Value]>;

/// The gate's `by_issue` for one factory: tokens by issue.
pub type IssueTokens = BTreeMap<u64, Tokens>;

/// The cards of `issues` and `lines`, closed as completed in the `DAYS`
/// before `now` (seconds since the epoch).
///
/// `issues` are the nodes of each factory's closed-issues query, by
/// factory; `lines` the lines of that factory's `factory history`, by
/// factory; `tokens` the rows of `by_issue`, by factory and issue.
///
/// An issue is a card when the factory's history shows work on it: a cycle
/// or a planning turn of its own, or one of the epic whose parts name it. An
/// issue closed by hand with no factory time is not the factory's
/// achievement. A factory that gave no history cannot say, so its closed
/// issues are all drawn, with no hours, and its head says there is none. A
/// part of an epic is a card of its own as well as one of its sums.
pub fn cards(
    issues: &BTreeMap<String, Vec<Value>>,
    lines: &BTreeMap<String, History>,
    tokens: &BTreeMap<String, IssueTokens>,
    now: i64,
) -> Cards {
    let window = Window {
        since: now - DAYS * DAY_SECONDS,
        now,
    };
    let mut all: Vec<Card> = Vec::new();
    let mut heads = vec![head(None, issues, lines, tokens, window)];
    for (factory, nodes) in issues {
        let history = lines.get(factory).copied().flatten();
        let given = tokens.get(factory);
        // Every issue the read holds, so an epic's parts can be named before
        // the window cuts them.
        let known: BTreeMap<u64, &Value> = nodes
            .iter()
            .filter_map(|node| number(node).map(|n| (n, node)))
            .collect();
        let mut closed: BTreeMap<u64, i64> = BTreeMap::new();
        let mut epics: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        // Closed as completed in the window, whether or not it is a card: an
        // epic counts its parts done among these.
        let mut done: BTreeSet<u64> = BTreeSet::new();
        // What the factory worked on, which a factory with no history cannot
        // say, so all its closed issues are drawn.
        let worked: BTreeSet<u64> = history
            .map(|lines| {
                lines
                    .iter()
                    .filter(|r| is_cycle(r) || is_planning(r))
                    .filter_map(|r| r["issue"].as_u64())
                    .collect()
            })
            .unwrap_or_default();
        for node in nodes {
            let (Some(issue), Some(at)) = (number(node), window.closed(node)) else {
                continue;
            };
            closed.insert(issue, at);
            done.insert(issue);
            if is_epic(node) {
                // Its own parts only: an epic that names another epic is not
                // its parent, and a part is never its own.
                let parts = github::parts(node)
                    .into_iter()
                    .filter(|p| *p != issue && !named_epic(&known, *p))
                    .collect();
                epics.insert(issue, parts);
            }
        }
        for node in nodes {
            let Some(issue) = number(node).filter(|n| closed.contains_key(n)) else {
                continue;
            };
            if history.is_some() && !worked_on(&worked, issue, &epics) {
                continue;
            }
            all.push(build(
                node,
                factory,
                closed[&issue],
                history,
                given,
                &done,
                &epics,
            ));
        }
        heads.push(head(Some(factory), issues, lines, tokens, window));
    }
    // Epics first, then tickets, each newest close first: the order the
    // panel draws, and a stable one that does not rest on the read's order.
    all.sort_by(|a, b| {
        b.epic
            .cmp(&a.epic)
            .then(b.closed_at.cmp(&a.closed_at))
            .then(b.factory.cmp(&a.factory))
            .then(a.issue.cmp(&b.issue))
    });
    let of = |epic: bool| {
        all.iter()
            .filter(|c| c.epic == epic)
            .cloned()
            .collect::<Vec<Card>>()
    };
    Cards {
        epics: of(true),
        tickets: of(false),
        heads,
    }
}

/// One card: the issue's own numbers, and, for an epic, its parts' too.
fn build(
    issue: &Value,
    factory: &str,
    closed_at: i64,
    history: Option<&[Value]>,
    given: Option<&IssueTokens>,
    done: &BTreeSet<u64>,
    epics: &BTreeMap<u64, Vec<u64>>,
) -> Card {
    let number = number(issue).unwrap_or(0);
    let epic = epics.contains_key(&number);
    let parts = epics.get(&number).cloned().unwrap_or_default();
    // The runs a card is made of are its own, plus, for an epic, its parts'
    // runs: the design gives a ticket only its own cycles and planning turns,
    // and an epic its own planning turns over every part's hours.
    let others: Vec<u64> = epics.get(&number).cloned().unwrap_or_default();
    let runs = history.map(|lines| runs_for(lines, number, &others));
    let cycles: Vec<&Value> = runs
        .as_ref()
        .map(|runs| runs.iter().copied().filter(|r| is_cycle(r)).collect())
        .unwrap_or_default();
    let seconds = runs
        .as_ref()
        .map(|runs| runs.iter().fold(0i64, |sum, r| sum + seconds_of(r)))
        .unwrap_or_default();
    let active = seconds >= MIN_ACTIVE_SECONDS;
    let changed = changed_lines(issue);
    let parts_done = parts.iter().filter(|p| done.contains(p)).count();
    Card {
        factory: factory.to_owned(),
        issue: number,
        title: issue["title"].as_str().unwrap_or("").to_owned(),
        description: description(issue["body"].as_str().unwrap_or("")),
        closed_at,
        epic,
        parts: parts.clone(),
        parts_done,
        hours: history.map(|_| hours(seconds)),
        seconds: history.map(|_| seconds),
        throughput: active
            .then(|| rate(changed as f64 / hours_of(seconds), "lines/h"))
            .flatten(),
        // The design's table divides an epic's parts by its active day: the
        // hours it was worked on, as a day of 24 hours.
        parts_per_day: (epic && active)
            .then(|| {
                rate(
                    parts_done as f64 / (seconds as f64 / DAY_SECONDS as f64),
                    "parts/day",
                )
            })
            .flatten(),
        lines: active.then_some(changed).filter(|n| *n > 0),
        success: share(&cycles),
        mark: mark(&cycles),
        tokens: tokens_of(epic, number, &parts, given),
    }
}

/// Whether the factory worked on the closed issue `issue`: a run of its own,
/// or one of the epic whose parts name it. An epic that was only planned is
/// the factory's work too, and so is the part it planned.
fn worked_on(worked: &BTreeSet<u64>, issue: u64, epics: &BTreeMap<u64, Vec<u64>>) -> bool {
    worked.contains(&issue) || parents(epics, issue).iter().any(|e| worked.contains(e))
}

/// The epics of `epics` whose parts name `issue`.
fn parents(epics: &BTreeMap<u64, Vec<u64>>, issue: u64) -> Vec<u64> {
    epics
        .iter()
        .filter(|(_, parts)| parts.contains(&issue))
        .map(|(epic, _)| *epic)
        .collect()
}

/// The runs of history that belong to one card: a cycle or a planning turn
/// that has ended and names the card's issue (`own`), or any run of the
/// issues in `numbers`.
fn runs_for<'a>(lines: &'a [Value], own: u64, numbers: &[u64]) -> Vec<&'a Value> {
    lines
        .iter()
        .filter(|run| {
            (is_cycle(run) || is_planning(run))
                && run["ended"].as_str().is_some_and(|s| !s.is_empty())
                && run["issue"]
                    .as_u64()
                    .is_some_and(|n| n == own || numbers.contains(&n))
        })
        .collect()
}

/// The tokens a card shows. `by_issue` records one row per issue: a ticket
/// shows its own row, once, however many cycles ran on it, and an epic shows
/// the sum over its parts, only when every part has a row, since a part with
/// none would make the sum a guess. A card is drawn only when a run named it,
/// and a run spends tokens, so a card with a row always shows it. Never 0.
fn tokens_of(epic: bool, own: u64, parts: &[u64], given: Option<&IssueTokens>) -> Option<Tokens> {
    let given = given?;
    let recorded = |n: u64| given.get(&n).copied().filter(Tokens::recorded);
    if !epic {
        return recorded(own);
    }
    if parts.is_empty() {
        return None;
    }
    let mut sum = Tokens::default();
    for part in parts {
        let t = recorded(*part)?;
        sum.input += t.input;
        sum.output += t.output;
    }
    Some(sum)
}

/// The head of one tab: the factory's own numbers, or every factory's when
/// `factory` is `None`. Hours and success are the whole history's, not only
/// the cards': the head counts every cycle of the window, on a card or not.
fn head(
    factory: Option<&str>,
    issues: &BTreeMap<String, Vec<Value>>,
    lines: &BTreeMap<String, History>,
    tokens: &BTreeMap<String, IssueTokens>,
    window: Window,
) -> Head {
    let mut out = Head {
        factory: factory.map(str::to_owned),
        epics: 0,
        tickets: 0,
        hours: None,
        tokens: None,
        success: None,
    };
    let mut hours = 0.0;
    let mut went = 0usize;
    let mut cycles = 0usize;
    let mut read = false;
    let mut sum = Tokens::default();
    let mut any = false;
    for (name, nodes) in issues {
        if factory.is_some_and(|f| f != name) {
            continue;
        }
        for node in nodes {
            if window.closed(node).is_some() {
                if is_epic(node) {
                    out.epics += 1;
                } else {
                    out.tickets += 1;
                }
            }
        }
        if let Some(runs) = lines.get(name).copied().flatten() {
            read = true;
            for run in runs {
                if !window.ended(run) || !(is_cycle(run) || is_planning(run)) {
                    continue;
                }
                hours += hours_of(seconds_of(run));
                if is_cycle(run) {
                    cycles += 1;
                    went += usize::from(went_through(run));
                }
            }
        }
        for t in tokens.get(name).into_iter().flat_map(|g| g.values()) {
            if t.recorded() {
                sum.input += t.input;
                sum.output += t.output;
                any = true;
            }
        }
    }
    out.hours = read.then_some(round1(hours));
    out.tokens = any.then_some(sum).filter(Tokens::recorded);
    out.success = (cycles > 0).then(|| percent(went, cycles));
    out
}

/// The window, in seconds since the epoch.
#[derive(Clone, Copy, Debug)]
struct Window {
    since: i64,
    now: i64,
}

impl Window {
    /// When `issue` was closed as completed in the window: `None` when it is
    /// open, was closed as not planned, or was closed outside the window. An
    /// issue reopened since GitHub says `state` OPEN again, so it is out by
    /// the first test.
    fn closed(&self, issue: &Value) -> Option<i64> {
        if issue["__typename"].as_str().is_some_and(|t| t != "Issue") {
            return None;
        }
        if issue["state"].as_str().is_some_and(|s| s != "CLOSED") {
            return None;
        }
        if issue["stateReason"]
            .as_str()
            .is_some_and(|r| r != "COMPLETED")
        {
            return None;
        }
        let at = time(issue["closedAt"].as_str()?)?;
        (at >= self.since && at <= self.now).then_some(at)
    }

    /// Whether a run ended in the window.
    fn ended(&self, run: &Value) -> bool {
        match run["ended"].as_str().and_then(time) {
            Some(at) => at >= self.since && at <= self.now,
            None => false,
        }
    }
}

/// Whether the read names `n` as an epic. An epic that names another epic is
/// not its parent: only a ticket is a part.
fn named_epic(known: &BTreeMap<u64, &Value>, n: u64) -> bool {
    known.get(&n).is_some_and(|i| is_epic(i))
}

/// The `epic` label. Sub-issues alone do not make an epic here: the panel
/// counts what the label says, as the design's "What counts" does.
fn is_epic(issue: &Value) -> bool {
    issue["labels"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|l| l["name"].as_str().is_some_and(|n| n == EPIC))
}

fn number(issue: &Value) -> Option<u64> {
    issue["number"].as_u64()
}

/// Whether a line names a planning turn.
fn is_planning(run: &Value) -> bool {
    run["kind"]
        .as_str()
        .is_some_and(|kind| PLANNING.contains(&kind))
}

/// Whether a line is a cycle. A line of a flow the panel cannot name is
/// neither a cycle nor a planning turn, and counts nothing.
fn is_cycle(run: &Value) -> bool {
    run["kind"]
        .as_str()
        .is_some_and(|kind| CYCLE.contains(&kind))
}

/// Whether a cycle went through: no failure, and parked only on a person to
/// merge. The rule of the design's "Success and the marks": any other park,
/// a failure or an interrupted cycle is a try that did not go through.
pub fn went_through(run: &Value) -> bool {
    if run["failureKind"]
        .as_str()
        .is_some_and(|kind| !kind.is_empty())
    {
        return false;
    }
    // The `outcome` the history prints says how the run ended. One of these
    // is a try that never landed, whatever the other keys say.
    if run["outcome"]
        .as_str()
        .is_some_and(|outcome| NOT_THROUGH.contains(&outcome))
    {
        return false;
    }
    // Parked, or not: a park names its reason in either of the two ways
    // `tehas` has used, and only a wait on a merge went through.
    match park_reason(run) {
        None => true,
        Some(reason) => reason == MERGE,
    }
}

/// The reason a run ended parked, `None` when it did not end parked. The
/// adapter has named this with a `parked` flag, with a word for the reason,
/// and with the `outcome` its history prints for a run that ended waiting.
fn park_reason(run: &Value) -> Option<&str> {
    let named = |v: &Value| match v {
        Value::Bool(true) => Some(true),
        Value::String(s) => Some(!matches!(s.as_str(), "" | "false" | "none" | "null")),
        Value::Null => Some(false),
        other => Some(!other.is_null()),
    };
    let parked = named(&run["parked"]).or_else(|| run["outcome"].as_str().map(|o| o == "parked"))
        == Some(true);
    parked.then(|| {
        run["parkReason"]
            .as_str()
            .or_else(|| run["parked"].as_str())
            .unwrap_or("")
    })
}

/// Seconds a run worked. A run of a flow the panel cannot name worked no
/// time; one that gives its own `seconds` is believed, else `ended` minus
/// `started`. A run whose times do not read, or that has not ended, worked no
/// time.
pub fn seconds_of(run: &Value) -> i64 {
    if !(is_cycle(run) || is_planning(run)) {
        return 0;
    }
    if let Some(s) = run["seconds"].as_i64() {
        return s.max(0);
    }
    match (
        run["started"].as_str().and_then(time),
        run["ended"].as_str().and_then(time),
    ) {
        (Some(started), Some(ended)) => ended.saturating_sub(started).max(0),
        _ => 0,
    }
}

/// The changed lines of the issue's pull requests that were merged.
fn changed_lines(issue: &Value) -> u64 {
    issue["closedByPullRequestsReferences"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|pr| {
            // Only a pull request the read says was merged, with the moment
            // it was merged: a closed PR reaches the read, and a response may
            // leave the null keys out altogether.
            pr["merged"].as_bool() == Some(true)
                && pr["mergedAt"].as_str().is_some_and(|t| !t.is_empty())
        })
        .map(|pr| pr["additions"].as_u64().unwrap_or(0) + pr["deletions"].as_u64().unwrap_or(0))
        .sum()
}

/// `body` as a card's description: the first paragraph of prose, with
/// markdown stripped, cut at `DESCRIPTION` characters on a word. A body that
/// is only a heading, a fence or a list of parts holds no prose and gives "".
pub fn description(body: &str) -> String {
    let mut out = String::new();
    for word in strip_markdown(&first_paragraph(body))
        .split_whitespace()
        .filter(|w| !w.is_empty())
    {
        let n = out.chars().count() + usize::from(!out.is_empty()) + word.chars().count();
        if n > DESCRIPTION {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// The first paragraph of prose: blank lines, headings, list items, quotes,
/// rules and fenced code hold none, and the paragraph ends at the first blank
/// line after it began.
fn first_paragraph(body: &str) -> String {
    let mut paragraph: Vec<String> = Vec::new();
    let mut fence = false;
    for line in body.lines() {
        let t = line.trim();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            paragraph.clear();
            continue;
        }
        if fence || is_rule(t) || t.starts_with('#') || is_list_item(t) {
            paragraph.clear();
            continue;
        }
        if t.is_empty() {
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        paragraph.push(t.to_owned());
    }
    paragraph.join(" ")
}

fn is_rule(line: &str) -> bool {
    let no_space: String = line.chars().filter(|c| *c != ' ').collect();
    no_space.len() >= 3
        && no_space
            .bytes()
            .all(|b| b == b'-' || b == b'*' || b == b'_')
}

fn is_list_item(line: &str) -> bool {
    let t = line.trim_start();
    if ["- ", "* ", "+ ", "> "].iter().any(|m| t.starts_with(m)) {
        return true;
    }
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(".\t"))
}

/// The phrase's markdown marks gone: emphasis and code ticks, links left as
/// their text and images as their alt text. A link spans the spaces between
/// its brackets and its target, so this reads the whole paragraph, not one
/// word, and gives back the words that remain.
fn strip_markdown(phrase: &str) -> String {
    let chars: Vec<char> = phrase.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        // A link, or an image with its alt text: the words in the brackets,
        // the target gone. A phrase may hold more than one.
        if matches!(chars[i], '[' | '!') {
            let start = i + usize::from(chars[i] == '!');
            if let Some(next) = link(&chars, start, &mut out) {
                i = next;
                continue;
            }
        }
        // An emphasis or code mark: the word it wraps is written, it is not.
        if !matches!(chars[i], '`' | '*' | '_') {
            out.push(chars[i]);
        }
        i += 1;
    }
    out
}

/// A whole link in `chars`, beginning at the `[` at `start`: its text is
/// written and its target skipped. A link is a `[` at `start` and a `]` to
/// close it; a `(url)` or `[ref]` after that goes with it. A bracket that
/// never closes is prose and keeps its characters. Returns the index to carry
/// on from.
fn link(chars: &[char], start: usize, out: &mut String) -> Option<usize> {
    if chars.get(start) != Some(&'[') {
        return None;
    }
    let depth = chars.get(start + 1..)?.iter().position(|c| *c == ']')?;
    let close = start + 1 + depth;
    // The text is written either way: what follows the `]` only decides
    // whether its target is dropped with it, so `[text]` alone gives text.
    out.extend(chars[start + 1..close].iter());
    let open = *chars.get(close + 1)?;
    if open != '(' && open != '[' {
        return Some(close + 1);
    }
    let last = if open == '(' { ')' } else { ']' };
    let end = chars.get(close + 2..)?.iter().position(|c| *c == last)?;
    Some(close + 2 + end + 1)
}

/// A rate as the card writes it: whole at 10 or more, one decimal below.
/// Nothing to divide by is no rate. A rate that would round up to the whole
/// band is shown in that band, so a card never reads `10.0 lines/h`.
fn rate(value: f64, unit: &str) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    let shown = if round1(value) >= RATE_WHOLE {
        format!("{:.0}", round1(value))
    } else {
        format!("{:.1}", round1(value))
    };
    Some(format!("{shown} {unit}"))
}

/// Hours with one decimal, as the card's line: `3.4 h`, and never `3 h`.
fn hours(seconds: i64) -> String {
    format!("{:.1} h", round1(seconds as f64 / HOUR_SECONDS as f64))
}

fn hours_of(seconds: i64) -> f64 {
    seconds as f64 / HOUR_SECONDS as f64
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

/// A share as whole percent, rounded.
fn percent(part: usize, whole: usize) -> u8 {
    u8::try_from((part * 100 + whole / 2) / whole).unwrap_or(100)
}

/// The percent of `cycles` that went through, `None` when there is none.
fn share(cycles: &[&Value]) -> Option<u8> {
    (!cycles.is_empty()).then(|| percent(went(cycles), cycles.len()))
}

fn went(cycles: &[&Value]) -> usize {
    cycles.iter().filter(|c| went_through(c)).count()
}

/// The mark of `cycles`: gold when every one went through, silver at 2 in 3,
/// bronze at 1 in 3, none below that or with no cycle at all.
pub fn mark(cycles: &[&Value]) -> Mark {
    if cycles.is_empty() {
        return Mark::None;
    }
    let (went, tries) = (went(cycles), cycles.len());
    if went == tries {
        Mark::Gold
    } else if went * 3 >= tries * 2 {
        Mark::Silver
    } else if went * 3 >= tries {
        Mark::Bronze
    } else {
        Mark::None
    }
}

/// An RFC 3339 time as seconds since the epoch, `None` when it does not read.
/// GitHub gives UTC with a `Z`, and so does the factory's history.
pub fn time(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|t| t.timestamp())
}
