//! The Achievements panel: what the factories finished in the last 7 days,
//! drawn as the landing page's panel and as each factory's own
//! (`docs/specs/2026-11-03-achievements.md`, "The panel").
//!
//! This is the drawing beside the rule. `cards` is the whole rule of "What
//! counts" and "The card" and is pure: it takes the nodes of the closed-issues
//! query, the lines of `tehas history` and the gate's `by_issue` rows as plain
//! values, with the moment the panel is drawn as `now`. No network, clock or
//! files. The reads are the epic's other issues; the panel is drawn per
//! request, as `activity::section` is.
//!
//! Every value the panel shows goes through `pages::escape`: an issue's title
//! and body are text from GitHub, and must not become markup.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde_json::Value;

use crate::github;
use crate::pages::{self, escape};
use crate::usage::{self, ago};

/// The window: work closed in the `DAYS` before `now`, in seconds since the
/// epoch. `cards` filters on this; the read that feeds it must be wider, see
/// [`READ_DAYS`].
pub const DAYS: i64 = 7;
/// How far back the closed-issues query must reach: one day wider than
/// [`DAYS`], as the spec's read of "issues closed since 8 days ago" says. A
/// read of exactly `DAYS` would drop the card at the window's edge depending
/// on the moment the panel is drawn, because the query and the filter are two
/// reads of the clock. The reader that is meant to build its query from this —
/// and `github::ISSUES_QUERY` widened to `states: CLOSED` — is the loop of
/// issue #376/#385; no query in the tree selects `READ_DAYS` yet, so until that
/// reader lands `cards` runs only from the tests and the shipped page draws
/// `Panel::Unread` (see the App setters in `web`).
pub const READ_DAYS: i64 = DAYS + 1;
/// Below this much active time a card shows no throughput: a few lines in a
/// few seconds is not a rate. Seconds.
pub const MIN_ACTIVE_SECONDS: i64 = 6 * 60;
/// The most cards one group draws, then a line naming the rest.
pub const GROUP_MAX: usize = 24;
/// The longest a card's description may run, in characters.
pub const MAX_DESCRIPTION: usize = 140;
/// A rate at or above this reads whole, and below it with one decimal. The
/// cards and the panel break at the same number.
pub const RATE_WHOLE: f64 = 10.0;
/// The label `github::view` calls an epic, copied here because `github`'s is
/// private. The copy is pinned by `the_panel_and_the_queue_call_the_same_node
/// _an_epic` in `tests/achievements.rs`, which puts both readings on one node:
/// a drift would draw an epic as two unrelated tickets, and fails that test
/// instead of passing unnoticed.
const EPIC: &str = "epic";
/// A day's seconds, for an epic's parts per day.
const DAY_SECONDS: i64 = 24 * 60 * 60;
/// The seconds of an hour, for hours.
const HOUR_SECONDS: i64 = 3_600;
/// The longest a run's own `seconds` may claim, and the most hours one factory
/// contributes to a head. A run is believed only up to a window, and so is the
/// sum of them: the panel's numbers are divided by both, so an unbounded total
/// of fabricated lines is the one place the fail-closed rule (AGENTS.md 2)
/// would not apply to them. What is refused is counted as unreadable.
const MAX_RUN_SECONDS: i64 = DAYS * DAY_SECONDS;
const MAX_HEAD_SECONDS: i64 = DAYS * MAX_RUN_SECONDS;
/// The most one pull request may add to a card's changed lines, the two sides
/// of a diff together. Past it the number is not a diff, and a card that reads
/// 18 billion lines is worse than one that shows none.
const MAX_CHANGED_LINES: u64 = 100_000;
/// The park reasons that still count as a cycle that went through: waiting on
/// a person to merge. The list is positive, as [`THROUGH`] is: `parkReason` is
/// a word the factory chooses, and a word the panel cannot name is a wait it
/// cannot vouch for, so it never reads as a try that went through. A park that
/// names no reason at all is not in the list either.
const PARK_ON_MERGE: &[&str] = &["merge"];
/// The `outcome`s of `tehas history` that say a cycle went through: the ways a
/// try lands. This list is positive on purpose, as AGENTS.md' rule 2 asks:
/// `outcome` is a word the factory chooses, and a word the panel cannot name
/// is a try it cannot vouch for, so it counts as one that did not go through,
/// never as a success that would move the percent and the medal. `parked` is
/// not among them: [`park_reason`] reads it as the park it is and asks its
/// reason, and a park on a merge went through.
const THROUGH: &[&str] = &["closed", "merged", "finished"];
/// The `outcome`s that say the try did not go through by itself, whatever else
/// the line says: `interrupted` is what a run cut short by a reboot or a
/// deploy reads as, and `failed` needs no guess.
const NOT_THROUGH: &[&str] = &["interrupted", "failed"];
/// The kinds of history line that are a planning turn, not a cycle: a plan or
/// a refine is part of the work, and no try at the ticket.
const PLANNING: &[&str] = &["plan", "planning", "refine", "brainstorm"];
/// The kinds of history line that are a cycle. A kind that is neither this nor
/// [`PLANNING`] is a flow the panel cannot name, and it counts nothing: hours
/// and success are not guessed at, and the head says how many lines it could
/// not read. These are the `kind`s `tehas` writes; a flow added there and not
/// here reads as a line the panel cannot name, which is the safe way to be
/// wrong, and `tests/achievements.rs` keeps the two lists in step.
const CYCLE: &[&str] = &["work", "cycle", "build", "implement"];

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
    /// The word beside the medal, so the mark does not rest on colour alone.
    /// `None` has none.
    pub fn word(self) -> Option<&'static str> {
        match self {
            Mark::Gold => Some("Gold"),
            Mark::Silver => Some("Silver"),
            Mark::Bronze => Some("Bronze"),
            Mark::None => None,
        }
    }

    /// The class the medal is drawn with: a colour of its own in both themes,
    /// never the only thing that says which mark it is.
    pub fn class(self) -> &'static str {
        match self {
            Mark::Gold => "ach-gold",
            Mark::Silver => "ach-silver",
            Mark::Bronze => "ach-bronze",
            Mark::None => "ach-none-mark",
        }
    }
}

/// The tokens of one issue, from the gate's `by_issue`. Absent when they are
/// not recorded: a card then shows no tokens line, never a 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
}

impl Tokens {
    /// Whether anything was recorded. A row of two 0s is no tokens.
    fn recorded(&self) -> bool {
        self.input > 0 || self.output > 0
    }

    /// The sum of two rows that does not wrap: a row that cannot be added
    /// saturates rather than turning a week's spend into a smaller one.
    fn add(self, other: Self) -> Self {
        Tokens {
            input: self.input.saturating_add(other.input),
            output: self.output.saturating_add(other.output),
        }
    }
}

/// The head of one tab: what finished, in the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    /// `None` for the All tab.
    pub factory: Option<String>,
    /// The epics and tickets closed as completed in the window: every one of
    /// them, whether or not it became a card, since a head counts the window
    /// and not the cards. So these are not the length of `Cards::epics` and
    /// `Cards::tickets`, which hold only the issues the factory worked on.
    pub epics: usize,
    pub tickets: usize,
    /// The active hours of every ended run of the window. `None` when the
    /// factory has no history, which is not 0.
    ///
    /// The three history fields move together, and only the constructors
    /// ([`Head::blank`], [`head_of`], [`sum_heads`]) make a `Head`: when
    /// `no_history` is true, `hours` and `unreadable` are `None`; when it is
    /// false, both are `Some`. A `Head` read straight from a JSON document is
    /// never made here, so that coupling holds without a runtime check.
    pub hours: Option<f64>,
    /// The tokens of the 7 days, when any are recorded.
    pub tokens: Option<Tokens>,
    /// A share of cycles: how many went through, of how many. Kept as the two
    /// counts rather than a percent, because a percent alone cannot be added:
    /// the All tab adds the counts of the tabs it is made of and rounds once.
    share: Share,
    /// How many history lines of the window the panel could not turn into
    /// hours: a `kind` outside the panel's two lists, or a run of a named flow
    /// whose time did not read. `None` when the history did not answer at all,
    /// which is not a count of 0.
    unreadable: Option<usize>,
    /// Whether the factory has no history at all. The head then says so in
    /// place of hours, throughput and success: a factory that answered "I have
    /// no history" is not one that worked no hours.
    no_history: bool,
}

impl Head {
    /// The head of no factory yet: the starting point of [`sum_heads`].
    fn blank() -> Head {
        Head {
            factory: None,
            epics: 0,
            tickets: 0,
            hours: None,
            tokens: None,
            share: Share::default(),
            unreadable: Some(0),
            no_history: false,
        }
    }

    /// Whether the gate said this factory has no history at all, which the head
    /// says in place of hours, throughput and success.
    pub fn no_history(&self) -> bool {
        self.no_history
    }

    /// How many history lines of the window the panel could not turn into
    /// hours. `None` when the history did not answer at all, which is not 0.
    pub fn unreadable(&self) -> Option<usize> {
        self.unreadable
    }
}

/// The two counts a success percent is made of. They are what the panel keeps,
/// because a percent alone cannot be averaged: the All tab adds the counts of
/// the tabs it is made of and rounds once. `went` never exceeds `cycles` —
/// [`went`] only counts members of `cycles` — which is what lets [`percent`]
/// state 0..=100 rather than produce it by saturating.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Share {
    went: usize,
    cycles: usize,
}

impl Share {
    /// The percent, or `None` with no cycle at all.
    pub fn percent(&self) -> Option<u8> {
        (self.cycles > 0).then(|| percent(self.went, self.cycles))
    }
}

/// The share of cycles that went through, whole percent, rounded. A share is
/// 0..=100 because `part` never exceeds `whole` (see [`Share`]), and both are
/// counts of history lines, so the total of `part * 100` stays in a `u64`
/// however many cycles are added. `u8::try_from` is the belt: a share that
/// could not be one is refused as 100 rather than wrapping.
fn percent(part: usize, whole: usize) -> u8 {
    let whole = u64::try_from(whole).unwrap_or(u64::MAX).max(1);
    let part = u64::try_from(part.min(usize::try_from(whole).unwrap_or(usize::MAX))).unwrap_or(0);
    u8::try_from((part * 100 + whole / 2) / whole).unwrap_or(100)
}

/// The longest reason the page prints for a read that broke. The reason comes
/// from the gate's own words, and a page is not where a whole stack trace
/// belongs; the operator's log keeps the whole of it.
const MAX_FAILURE_REASON: usize = 120;

/// A failure reason as the page may print it: the first `MAX_FAILURE_REASON`
/// characters, so one verb's error text cannot set the size of the landing page.
fn reason(why: &str) -> String {
    let cut: String = why.chars().take(MAX_FAILURE_REASON).collect();
    if cut.chars().count() < why.chars().count() {
        return format!("{cut}…");
    }
    cut
}

impl Head {
    /// The share of the factory's cycles that went through, of every cycle of
    /// the window, not only the cards'. `None` with no cycle.
    pub fn success(&self) -> Option<u8> {
        self.share.percent()
    }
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
    /// Whether the description was cut: only then does the card carry the whole
    /// body in its title attribute.
    pub cut: bool,
    /// When it was closed, in seconds since the epoch.
    pub closed_at: i64,
    pub epic: bool,
    /// For an epic, its parts, as `github::parts` reads them.
    pub parts: Vec<u64>,
    /// For an epic, how many of those parts are closed as completed.
    pub parts_done: usize,
    /// The active hours, `3.4` for three hours twenty-four minutes; `None`
    /// with no history for the factory, which the panel says in words.
    pub hours: Option<f64>,
    /// The seconds behind `hours`: the number the panel divides by, and the one
    /// a reader may check.
    pub seconds: Option<i64>,
    /// The card's rates, one gate for all three: `None` with no history, below
    /// [`MIN_ACTIVE_SECONDS`], or with nothing to divide. The drawing reads
    /// this block and cannot fall out of step with the rule that made it.
    pub rate: Option<Rate>,
    /// The share of cycles that went through; `None` with no cycle at all.
    pub success: Option<u8>,
    pub mark: Mark,
    /// `None` when they are not recorded.
    pub tokens: Option<Tokens>,
    /// How many of an epic's parts the gate recorded no tokens for, when the
    /// epic's sum was refused for want of one. So a card that shows no tokens
    /// can say it refused a guess rather than look like a factory that spent
    /// none. A ticket, and an epic whose sum was not refused, has none.
    pub tokens_missing: usize,
}

/// What a card's rate line is made of: the rate itself, and what stands under
/// it. The three rates of a card come from one predicate, so the two lines of
/// a card that must agree cannot be gated apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rate {
    /// An epic's parts closed per active day, `2.1`; only an epic with a part
    /// closed has one, and it is the rate the card draws in place of the lines.
    pub parts_per_day: Option<f64>,
    /// Changed lines per active hour, `420.0`; `None` with no changed lines.
    pub throughput: Option<f64>,
    /// The changed lines under the throughput; `None` when there are none, or
    /// when the read did not answer the fields.
    pub lines: Option<u64>,
    /// The seconds the rate is divided by: what the line under it names.
    pub seconds: i64,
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

/// The history of one factory: its lines, as the caller owns them. The reader
/// hands the pure function a list to borrow; nothing needs a `'static`
/// lifetime to call [`cards`].
///
/// `None` when the factory has no history: the gate answered
/// `{"api":1,"lines":null}`, or exited non-zero, which is not an empty list.
/// The caller folds both into `None` rather than let a failed read draw a card
/// of 0 hours.
pub type History<'a> = Option<&'a [Value]>;

/// The gate's `by_issue` for one factory: tokens by issue, read from the
/// gate's rows by [`read_tokens`], not by hand, so the wire shape of a row has
/// one owner. The gate's whole `by_issue` is keyed by factory above these rows.
pub type IssueTokens = BTreeMap<u64, Tokens>;

/// The gate's `by_issue` for one factory as tokens by issue: `{"101":
/// {"input": 1200, "output": 300}}`. The gate's `by_issue` is by factory and
/// issue (the design's section "Tokens"), so the caller indexes the outer
/// object by factory and hands this the inner one: a factory's page never sees
/// another's rows, as `usage::narrow` is for the rows the token panel draws.
///
/// A row that does not read, or a key that is not a number, is refused with
/// why, as `usage::Usage::read` refuses an answer that half reads: a row
/// cannot show as no tokens.
pub fn read_tokens(v: &Value) -> Result<IssueTokens, String> {
    let rows = v
        .as_object()
        .ok_or_else(|| "the gate's by_issue is not an object".to_owned())?;
    let mut out = IssueTokens::new();
    for (key, row) in rows {
        let issue = key
            .parse::<u64>()
            .map_err(|_| format!("the gate's by_issue: {key:?} is not an issue number"))?;
        let input = row["input"]
            .as_u64()
            .ok_or_else(|| format!("the gate's by_issue: {issue} has no input count"))?;
        let output = row["output"]
            .as_u64()
            .ok_or_else(|| format!("the gate's by_issue: {issue} has no output count"))?;
        out.insert(issue, Tokens { input, output });
    }
    Ok(out)
}

/// One factory's read, gathered in one pass over its nodes and one over its
/// history, so a card is a lookup and not a scan.
struct Read<'a> {
    /// Closed as completed in the window, by issue: the cards, and their
    /// order.
    closed: BTreeMap<u64, i64>,
    /// Every issue the read holds, so an epic's parts can be named before the
    /// window cuts them.
    known: BTreeMap<u64, &'a Value>,
    /// The epics and their parts: sub-issues or the `epic` label, as
    /// [`is_epic`] decides, which is the rule the queue uses too.
    epics: BTreeMap<u64, Vec<u64>>,
    /// Closed as completed in the window, whether or not it is a card: an epic
    /// counts its parts done among these.
    done: BTreeSet<u64>,
    /// What the factory worked on: the issues its named runs are about, which a
    /// factory with no history cannot say, so all its closed issues are drawn.
    /// The whole history, not the window's: an issue closed today may have been
    /// worked on last week, and the card is still its.
    worked: BTreeSet<Option<u64>>,
    /// Its ended runs of a named flow, by issue: what a card and the head are
    /// made of, from the one pass.
    runs: Runs<'a>,
    /// Whether the factory answered its history at all: `None` in the pure
    /// interface is not an empty list, and a head says "no history" for one.
    history: History<'a>,
    /// Lines of the window the panel could not read: a `kind` it has no list
    /// for, or a run of a named flow whose time did not read. Either is a line
    /// whose hours are not known, and the head says how many.
    unreadable: usize,
}

impl<'a> Read<'a> {
    /// The one pass over `nodes` and `history` that gathers what the cards and
    /// the head of one factory need.
    fn of(nodes: &'a [Value], history: Option<&'a [Value]>, window: Window) -> Read<'a> {
        let known: BTreeMap<u64, &Value> = nodes
            .iter()
            .filter_map(|node| number(node).map(|n| (n, node)))
            .collect();
        let mut closed = BTreeMap::new();
        let mut epics: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        let mut done = BTreeSet::new();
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
        // The history, once: what the factory worked on, its runs by issue, and
        // the lines it cannot name.
        let mut worked = BTreeSet::new();
        let mut runs = Runs::default();
        let mut unreadable = 0;
        for line in history.unwrap_or_default() {
            if is_cycle(line) || is_planning(line) {
                worked.insert(line["issue"].as_u64());
                // The runs a card is made of, and the head's hours, are the
                // window's ended ones: one filter, so a card and its head
                // cannot count different runs.
                if window.ended(line) {
                    // A run of a named flow whose time will not read is counted
                    // with the lines the panel could not read, so a gate that
                    // stops printing `started` shows up as "N lines did not
                    // read" rather than as free cycles.
                    if read_seconds(line).is_none() {
                        unreadable += 1;
                    }
                    if let Some(issue) = line["issue"].as_u64() {
                        runs.push(issue, line);
                    }
                }
            } else if named(line) && window.ended(line) {
                // A line that names itself with a word the panel has no list
                // for. A line with no `kind` at all says nothing about itself
                // and is not counted here.
                unreadable += 1;
            }
        }
        Read {
            closed,
            known,
            epics,
            done,
            runs,
            worked,
            history,
            unreadable,
        }
    }

    /// Whether the factory worked on the closed issue `issue`: a run of its
    /// own, or one of the epic whose parts name it. An epic that was only
    /// planned is the factory's work too, and so is the part it planned.
    fn worked_on(&self, issue: u64) -> bool {
        self.worked.contains(&Some(issue))
            || self
                .epics
                .iter()
                .any(|(epic, parts)| parts.contains(&issue) && self.worked.contains(&Some(*epic)))
    }
}

/// A factory's history runs by issue, built in the one pass that reads the
/// lines. The hours of an epic are its own runs and its parts' put together,
/// which for a scan of every line a card would cost (cards x history), and for
/// a map is a lookup per issue.
#[derive(Default)]
struct Runs<'a>(BTreeMap<u64, Vec<&'a Value>>);

impl<'a> Runs<'a> {
    fn push(&mut self, issue: u64, run: &'a Value) {
        self.0.entry(issue).or_default().push(run);
    }

    /// The runs of one card: its own, and for an epic its parts' too.
    fn of(&self, own: u64, parts: &[u64]) -> Vec<&'a Value> {
        let mut runs = self.0.get(&own).cloned().unwrap_or_default();
        for part in parts {
            if let Some(mine) = self.0.get(part) {
                runs.extend(mine.iter().copied());
            }
        }
        runs
    }
}

/// The cards of `issues` and `lines`, closed as completed in the [`DAYS`]
/// before `now` (seconds since the epoch).
///
/// `issues` are the nodes of each factory's closed-issues query, by factory;
/// `lines` the lines of that factory's `factory history`, by factory; `tokens`
/// the rows of `by_issue`, by factory and issue. The caller reads the closed
/// issues no closer than [`READ_DAYS`] before `now`.
///
/// An issue is a card when the factory's history shows work on it: a cycle or a
/// planning turn of its own, or one of the epic whose parts name it. An issue
/// closed by hand with no factory time is not the factory's achievement. A
/// factory that gave no history cannot say, so its closed issues are all drawn,
/// with no hours, and its head says there is none. A part of an epic is a card
/// of its own as well as one of its sums.
///
/// Every closed issue of every factory is built, not the [`GROUP_MAX`] a group
/// draws: the head's counts are the whole window's, and a caller that reads
/// every 10 minutes can build once and draw from the same `Cards`.
pub fn cards(
    issues: &BTreeMap<String, Vec<Value>>,
    lines: &BTreeMap<String, History>,
    tokens: &BTreeMap<String, IssueTokens>,
    now: i64,
) -> Cards {
    let window = Window {
        since: now.saturating_sub(DAYS * DAY_SECONDS),
        now,
    };
    // Each factory's read once, and its head from it: the All tab adds the
    // per-factory numbers instead of reading the whole dataset again.
    let mut all: Vec<Card> = Vec::new();
    let mut heads: Vec<Head> = Vec::new();
    for (factory, nodes) in issues {
        let history = lines.get(factory).copied().flatten();
        let read = Read::of(nodes, history, window);
        let given = tokens.get(factory);
        for (&issue, &at) in &read.closed {
            if history.is_some() && !read.worked_on(issue) {
                continue;
            }
            // A card the read cannot back is dropped rather than indexed for:
            // `closed` and `known` come of the same nodes today, and a reader
            // that fills one from a wider source must not take the page down.
            let Some(node) = read.known.get(&issue) else {
                continue;
            };
            let ctx = Ctx {
                factory,
                given,
                read: &read,
            };
            all.push(build(issue, node, at, &ctx));
        }
        heads.push(head_of(factory.clone(), &read, given));
    }
    let all_head = sum_heads(&heads);
    heads.insert(0, all_head);
    // Epics first, then tickets, each newest close first: the order the panel
    // draws, and a stable one that does not rest on the read's order. The
    // comparator is the card's whole identity (factory and issue break every
    // tie), so no two cards can be left in the order the read gave them.
    all.sort_by(|a, b| {
        b.epic
            .cmp(&a.epic)
            .then(b.closed_at.cmp(&a.closed_at))
            .then(b.factory.cmp(&a.factory))
            .then(a.issue.cmp(&b.issue))
    });
    // Epics sort first, so the split is one walk of the sorted cards.
    let epics = all.iter().take_while(|c| c.epic).cloned().collect();
    let tickets = all.iter().rev().take_while(|c| !c.epic).cloned().collect();
    Cards {
        epics,
        tickets,
        heads,
    }
}

/// What a card is built from: the factory it belongs to, its gate's token rows,
/// and the one pass over its nodes and lines. `build` takes these as one borrow
/// so a card's line reads one source of truth, and whether the factory answered
/// its history at all is asked of the read rather than passed beside it as a
/// second fact that can disagree.
struct Ctx<'a> {
    factory: &'a str,
    given: Option<&'a IssueTokens>,
    read: &'a Read<'a>,
}

/// One card: the issue's own numbers, and, for an epic, its parts' too.
fn build(number: u64, issue: &Value, closed_at: i64, ctx: &Ctx) -> Card {
    let epic = ctx.read.epics.contains_key(&number);
    // One binding for the parts: the runs, `parts_done` and the card's own
    // field all read the same list.
    let parts = ctx.read.epics.get(&number).cloned().unwrap_or_default();
    let runs = ctx.read.history.map(|_| ctx.read.runs.of(number, &parts));
    let cycles: Vec<&Value> = runs
        .as_ref()
        .map(|runs| runs.iter().copied().filter(|r| is_cycle(r)).collect())
        .unwrap_or_default();
    // The seconds of untrusted lines added so far, saturating: a run that
    // claims more than the window cannot turn the card's hours into a negative
    // number or a medal it did not earn.
    let seconds = runs
        .as_ref()
        .map(|runs| {
            runs.iter()
                .fold(0i64, |sum, r| sum.saturating_add(seconds_of(r)))
        })
        .unwrap_or_default();
    let changed = changed_lines(issue);
    let (description, cut) = description(issue["body"].as_str().unwrap_or(""));
    let parts_done = parts.iter().filter(|p| ctx.read.done.contains(p)).count();
    let (tokens, tokens_missing) = tokens_of(epic, number, &parts, ctx.given);
    Card {
        factory: ctx.factory.to_owned(),
        issue: number,
        title: issue["title"].as_str().unwrap_or("").to_owned(),
        description,
        cut,
        closed_at,
        epic,
        parts_done,
        hours: ctx.read.history.map(|_| round1(hours_of(seconds))),
        seconds: ctx.read.history.map(|_| seconds),
        rate: rate(
            ctx.read.history.is_some(),
            seconds,
            changed,
            epic,
            parts_done,
        ),
        success: share(&cycles),
        mark: mark(&cycles),
        tokens,
        tokens_missing,
        // Moved last: the runs, `parts_done` and the tokens above all read the
        // one list of parts.
        parts,
    }
}

/// The card's rate block: the three figures and the seconds they are divided
/// by, from one predicate. Without history, below [`MIN_ACTIVE_SECONDS`], or
/// with nothing to show, the card has no rate at all and `None` says so; an
/// epic's rate is its parts per active day and a ticket's its changed lines per
/// active hour (the design's table), and an epic whose parts are all open has
/// no such rate.
fn rate(
    has_history: bool,
    seconds: i64,
    changed: u64,
    epic: bool,
    parts_done: usize,
) -> Option<Rate> {
    if !has_history || seconds < MIN_ACTIVE_SECONDS {
        return None;
    }
    let parts_per_day = (epic && parts_done > 0)
        .then(|| rate_or_none(parts_done as f64 / days_of(seconds)))
        .flatten();
    let throughput = (changed > 0)
        .then(|| rate_or_none(changed as f64 / hours_of(seconds)))
        .flatten();
    Some(Rate {
        parts_per_day,
        throughput,
        lines: (changed > 0).then_some(changed),
        seconds,
    })
}

/// A rate the page may print: a figure no division can produce is refused
/// rather than drawn as `inf` or `NaN`.
fn rate_or_none(value: f64) -> Option<f64> {
    value.is_finite().then_some(value)
}

/// The tokens a card shows, and how many parts the panel refused for. `by_issue`
/// records one row per issue: a ticket shows its own row, once, however many
/// cycles ran on it, and an epic shows the sum over its parts, only when every
/// part has a row, since a part with none would make the sum a guess. Never 0.
/// The second number is how many parts had none when that sum was refused, so
/// the card can say it refused rather than look like a factory that spent none.
fn tokens_of(
    epic: bool,
    own: u64,
    parts: &[u64],
    given: Option<&IssueTokens>,
) -> (Option<Tokens>, usize) {
    let Some(given) = given else {
        return (None, 0);
    };
    let recorded = |n: u64| given.get(&n).copied().filter(Tokens::recorded);
    if !epic {
        return (recorded(own), 0);
    }
    if parts.is_empty() {
        return (None, 0);
    }
    let mut sum = Tokens::default();
    let mut missing = 0;
    for part in parts {
        match recorded(*part) {
            Some(t) => sum = sum.add(t),
            None => missing += 1,
        }
    }
    if missing > 0 {
        return (None, missing);
    }
    (Some(sum), 0)
}

/// The head of one tab from the one pass over its factory: the numbers a head
/// is made of, counted from the read and its runs, never re-derived from the
/// nodes. Hours and success are the whole window's, not only the cards': the
/// head counts every cycle of the window, on a card or not.
fn head_of(factory: String, read: &Read, tokens: Option<&IssueTokens>) -> Head {
    let has_history = read.history.is_some();
    let mut went = 0usize;
    let mut cycles = 0usize;
    let mut seconds = 0i64;
    // Every ended run of a flow the panel can name: the hours are a cycle's and
    // a planning turn's, the percent only the cycles'.
    for run in read.runs.0.values().flatten() {
        // A ceiling on the total, not only on one line: 1e5 fabricated lines of
        // the largest run still read would otherwise be the head's hours, and
        // every rate the panel divides by. What is refused is a line the panel
        // could not read, and says so.
        seconds = seconds
            .saturating_add(seconds_of(run))
            .min(MAX_HEAD_SECONDS);
        if is_cycle(run) {
            cycles += 1;
            went += usize::from(went_through(run));
        }
    }
    let mut sum = Tokens::default();
    if let Some(rows) = tokens {
        for t in rows.values().filter(|t| t.recorded()) {
            sum = sum.add(*t);
        }
    }
    Head {
        factory: Some(factory),
        epics: read.epics.len(),
        tickets: read.closed.len() - read.epics.len(),
        // No history is no hours, not 0; a history the panel could not read
        // says so in `unreadable`, and is not silently 0 either.
        hours: has_history.then_some(round1(hours_of(seconds))),
        tokens: Some(sum).filter(Tokens::recorded),
        share: Share { went, cycles },
        unreadable: has_history.then_some(read.unreadable),
        no_history: !has_history,
    }
}

/// The All tab: the per-factory heads added, so the whole dataset is read once
/// and not once per tab.
fn sum_heads(heads: &[Head]) -> Head {
    let mut out = Head::blank();
    let mut sum = Tokens::default();
    for h in heads {
        out.epics += h.epics;
        out.tickets += h.tickets;
        // A factory whose history did not answer contributes nothing to the All
        // tab's hours, as it never did: but one that did is enough for the tab
        // to have a number at all.
        if let Some(at) = h.hours {
            out.hours = Some(out.hours.unwrap_or(0.0) + at);
        }
        if let Some(n) = h.unreadable {
            out.unreadable = Some(out.unreadable.unwrap_or(0) + n);
        }
        out.share.went += h.share.went;
        out.share.cycles += h.share.cycles;
        if let Some(t) = h.tokens {
            sum = sum.add(t);
        }
    }
    out.tokens = Some(sum).filter(Tokens::recorded);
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
    /// issue reopened since GitHub says `state` OPEN again, so it is out by the
    /// first test. Each gate reads its key and fails closed: a node that does
    /// not say it is a closed completed issue is not one.
    fn closed(&self, issue: &Value) -> Option<i64> {
        let reads = |key: &str, want: &str| issue[key].as_str() == Some(want);
        if !reads("__typename", "Issue")
            || !reads("state", "CLOSED")
            || !reads("stateReason", "COMPLETED")
        {
            return None;
        }
        let at = time(issue["closedAt"].as_str()?)?;
        (at >= self.since && at <= self.now).then_some(at)
    }

    /// Whether a run ended in the window. "Has ended" is `mcp::verbs::ended`,
    /// the one predicate the adapter's history uses, so a card and its head
    /// cannot count different runs; the moment is this panel's own.
    fn ended(&self, run: &Value) -> bool {
        mcp::verbs::ended(run)
            && match run["ended"].as_str().and_then(time) {
                Some(at) => at >= self.since && at <= self.now,
                None => false,
            }
    }
}

/// Whether a line names a flow the panel can read at all: a `kind` that is a
/// string. A line with no `kind` to read is not a flow the panel could not
/// name, it is a line that does not name itself.
fn named(run: &Value) -> bool {
    run["kind"].is_string()
}

/// Whether the read names `n` as an epic. An epic that names another epic is
/// not its parent: only a ticket is a part.
fn named_epic(known: &BTreeMap<u64, &Value>, n: u64) -> bool {
    known.get(&n).is_some_and(|i| is_epic(i))
}

/// Whether a node is an epic: sub-issues in the read, or the `epic` label. The
/// same two shapes `github::view` treats as epics in the queue, so the same
/// ticket cannot read as an epic there and as two loose items here.
fn is_epic(issue: &Value) -> bool {
    issue["subIssues"]["nodes"]
        .as_array()
        .is_some_and(|n| !n.is_empty())
        || labels_of(issue).contains(EPIC)
}

/// The labels of a node of the issues queries, as `github` reads them.
fn labels_of(issue: &Value) -> BTreeSet<&str> {
    issue["labels"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| l["name"].as_str())
        .collect()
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

/// Whether a line is a cycle. A line of a flow the panel cannot name is neither
/// a cycle nor a planning turn, and counts nothing.
fn is_cycle(run: &Value) -> bool {
    run["kind"]
        .as_str()
        .is_some_and(|kind| CYCLE.contains(&kind))
}

/// Whether a cycle went through: it landed by a word the panel knows, no
/// failure, and parked only on a person to merge. The rule of the design's
/// "Success and the marks": any other park, a failure or an interrupted cycle
/// is a try that did not go through. A line that says none of these — no
/// `outcome`, and no park — is not a try the panel vouches for either: the
/// module's rule is that a word it cannot name is never a success, and the
/// absence of the word is the same gap, so it counts as not gone through and
/// the head already says the line could not be read (see [`Read::of`]).
fn went_through(run: &Value) -> bool {
    if run["failureKind"]
        .as_str()
        .is_some_and(|kind| !kind.is_empty())
    {
        return false;
    }
    // Parked, or not: a park names its reason in either of the two ways tehas
    // has used, and only a wait on a merge went through.
    if let Some(reason) = park_reason(run) {
        return reason.is_some_and(|why| PARK_ON_MERGE.contains(&why));
    }
    match run["outcome"].as_str() {
        Some(outcome) => THROUGH.contains(&outcome) && !NOT_THROUGH.contains(&outcome),
        // A run that says nothing about how it ended, and is not parked: the
        // panel cannot tell a try that landed from one whose line was cut
        // short, and a guess is not a percent and not a medal.
        None => false,
    }
}

/// How a run ended waiting, as the three shapes the adapter has used for it
/// say. `None` when it did not end parked; `Some(None)` when it says it parked
/// and names no reason, which is a park the panel cannot call a wait on a
/// merge, and is not silently one.
fn park_reason(run: &Value) -> Option<Option<&str>> {
    // A park is said three ways by the adapter: a `parked` flag, a word for the
    // reason in that flag, or the `outcome` its history prints for a run that
    // ended waiting. `Value::Null` cannot tell a null from an absent key, so the
    // flag is asked for by name and a null falls through to the outcome: a run
    // whose only park is `parked: null` is no more parked than one that carries
    // no flag at all.
    let flag = run.get("parked").filter(|v| !v.is_null());
    let parked = match flag {
        Some(v) => says_parked(v),
        None => run["outcome"].as_str() == Some("parked"),
    };
    parked.then(|| {
        run["parkReason"]
            .as_str()
            .or_else(|| flag.and_then(Value::as_str))
            .filter(|why| !why.is_empty())
    })
}

/// Whether a `parked` value says the run is parked. The values are named rather
/// than caught, so the reading is decided and not accidental: `false`, the
/// number 0, an empty list and the words tehas has used for "no park" say not
/// parked, and anything else — a word for a reason, a non-empty list, an object
/// — is the reason the adapter puts in the flag. A shape the panel has no
/// reading for reads as parked, the safe way to be wrong: a park that is not a
/// wait on a merge never counts as a try that went through.
fn says_parked(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => !matches!(s.as_str(), "" | "false" | "none" | "null"),
        Value::Number(n) => n.as_u64() != Some(0),
        Value::Array(a) => !a.is_empty(),
        Value::Null => false,
        other => !other.is_null(),
    }
}

/// Seconds a run worked, or `None` when the line cannot say: a run of a flow the
/// panel cannot name, one that has not ended, or one whose own `seconds` or
/// times do not read. `None` is not 0: the head sums what reads, and
/// `Head::unreadable` says how many lines did not, so an unreadable run is "not
/// recorded" and not a cycle of no hours.
fn read_seconds(run: &Value) -> Option<i64> {
    if !(is_cycle(run) || is_planning(run)) || !mcp::verbs::ended(run) {
        return None;
    }
    // A run's own `seconds` are believed, clamped: a cycle is not longer than
    // the window the read keeps, and an unbounded claim would move every rate
    // the card divides by.
    if let Some(s) = run["seconds"].as_i64() {
        return Some(s.clamp(0, MAX_RUN_SECONDS));
    }
    match (
        run["started"].as_str().and_then(time),
        run["ended"].as_str().and_then(time),
    ) {
        // A span longer than the window is not a cycle: the panel cannot tell it
        // from a clock that read the wrong year, so it reads no hours rather
        // than thousands.
        (Some(started), Some(ended)) => ended
            .checked_sub(started)
            .filter(|span| (0..=MAX_RUN_SECONDS).contains(span)),
        _ => None,
    }
}

/// Seconds a run worked: no time for a line the panel cannot read, as the head's
/// counts are sums of what reads.
fn seconds_of(run: &Value) -> i64 {
    read_seconds(run).unwrap_or(0)
}

/// The changed lines of the issue's pull requests that were merged. This is the
/// one owner of the closed-pull-request shape the card draws, the way
/// [`read_tokens`] owns a `by_issue` row: the four keys are named by
/// `the_changed_lines_keys_are_the_four_the_reader_names`. No production reader
/// selects them yet — the closed-issues query of #375/#376 owns `merged`,
/// `mergedAt`, `additions` and `deletions` — so through the shipped binary every
/// card reads no changed lines until that query lands; only the tests hand the
/// four keys to `changed_lines`.
fn changed_lines(issue: &Value) -> u64 {
    issue["closedByPullRequestsReferences"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|pr| {
            // Only a pull request the read says was merged, with the moment it
            // was merged: a closed PR reaches the read, and a response may leave
            // the null keys out altogether.
            pr["merged"].as_bool() == Some(true)
                && pr["mergedAt"].as_str().is_some_and(|t| !t.is_empty())
        })
        // A side of a diff is a count or it is nothing: a value that does not
        // read as a number counts nothing toward the card, rather than zeroing a
        // real diff silently beside one that reads. Each side is clamped before
        // it is added, so a number that is not a diff cannot wrap the card's
        // lines into 18 billion of them.
        .map(|pr| {
            let part = |key: &str| pr[key].as_u64().unwrap_or(0).min(MAX_CHANGED_LINES / 2);
            part("additions")
                .saturating_add(part("deletions"))
                .min(MAX_CHANGED_LINES)
        })
        .sum::<u64>()
        .min(MAX_CHANGED_LINES)
}

/// `body` as a card's description: the first paragraph of prose, with markdown
/// stripped, cut at [`MAX_DESCRIPTION`] characters on a word. The second is true
/// when something was left out, which is when the card carries the whole in its
/// title attribute. A body that is only a heading, a fence or a list of parts
/// holds no prose and gives "".
fn description(body: &str) -> (String, bool) {
    let prose = strip_markdown(&first_paragraph(body));
    let words: Vec<&str> = prose.split_whitespace().filter(|w| !w.is_empty()).collect();
    // The same cut the activity rows make, at the card's own length and with no
    // ellipsis: the card carries the whole in its title attribute instead.
    let (out, _) = pages::cut_to_words(&words, MAX_DESCRIPTION, false);
    let cut = prose.trim() != out;
    (out, cut)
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
/// their text and images as their alt text. A link spans the spaces between its
/// brackets and its target, so this reads the whole paragraph, not one word.
/// The words hold printable characters only: a control codepoint or a bidi
/// override in an issue body would otherwise reach the card's text, where the
/// page's escaping leaves it alone, and a terminal or a plain-text line would
/// act on it.
fn strip_markdown(phrase: &str) -> String {
    let chars: Vec<char> = phrase.chars().filter(|c| printable(*c)).collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        // A link, or an image with its alt text: the words in the brackets, the
        // target gone. A phrase may hold more than one.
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

/// Whether a character of a body may stand on a card: printable, so the card's
/// words cannot carry terminal control codes or reorder themselves visually.
/// Tabs are kept as a space would be; `is_control` covers the C0 and C1 ranges
/// and DEL, and the directional overrides, isolates, marks and zero-width
/// joiners are dropped by name, since a reader cannot tell what they hide.
fn printable(c: char) -> bool {
    const HIDDEN: &[char] = &[
        '\u{200b}', '\u{200c}', '\u{200d}', '\u{200e}', '\u{200f}', '\u{202a}', '\u{202b}',
        '\u{202c}', '\u{202d}', '\u{202e}', '\u{2060}', '\u{2061}', '\u{2062}', '\u{2063}',
        '\u{2064}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}', '\u{feff}',
    ];
    c == '\t' || !(c.is_control() || HIDDEN.contains(&c))
}

/// A whole link in `chars`, beginning at the `[` at `start`: its text is written
/// and its target skipped. A link is a `[` at `start` and a `]` to close it; a
/// `(url)` or `[ref]` after that goes with it. A bracket that never closes is
/// prose and keeps its characters. Returns the index to carry on from.
fn link(chars: &[char], start: usize, out: &mut String) -> Option<usize> {
    if chars.get(start) != Some(&'[') {
        return None;
    }
    let depth = chars.get(start + 1..)?.iter().position(|c| *c == ']')?;
    let close = start + 1 + depth;
    // The text is written either way: what follows the `]` only decides whether
    // its target is dropped with it, so `[text]` alone gives text.
    out.extend(chars[start + 1..close].iter());
    let open = *chars.get(close + 1)?;
    if open != '(' && open != '[' {
        return Some(close + 1);
    }
    let last = if open == '(' { ')' } else { ']' };
    let end = chars.get(close + 2..)?.iter().position(|c| *c == last)?;
    Some(close + 2 + end + 1)
}

/// `n` as a card's hours.
fn hours_of(seconds: i64) -> f64 {
    seconds as f64 / HOUR_SECONDS as f64
}

/// `n` as a card's days, for an epic's parts per day.
fn days_of(seconds: i64) -> f64 {
    seconds as f64 / DAY_SECONDS as f64
}

/// One decimal, the rounding both the head's hours and a rate share, so the
/// panel and the cards cannot round the same number two ways.
fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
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
fn mark(cycles: &[&Value]) -> Mark {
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

// --- the drawing ---------------------------------------------------------------

/// What the page keeps of every factory's two reads: the closed issues of the
/// last read of GitHub that worked, and the lines of the last read of the
/// factory's history that worked, each with the failure of its own. A failed
/// read keeps what the last good one gave, so the panel never reads a broken
/// read as a factory that finished nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    /// By factory, as the settings name it. A factory with no entry has never
    /// been read, which the panel says in words.
    pub factories: BTreeMap<String, Factory>,
}

/// What the page keeps of one factory. The two reads are kept apart so a
/// factory whose GitHub read failed still shows the hours its history gave, and
/// the other way round.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Factory {
    /// The issues of the last closed-issue read that worked, each as GitHub
    /// gave it. At most [`Kept::KEEP_MAX`] of them: the panel builds a card per
    /// request for every one, so the set it keeps bounds what one verb's output
    /// can cost a page. What was left out is counted in `refused_closed`.
    pub issues: Vec<Value>,
    /// Closed issues of the last good read that were too many to keep, see
    /// [`Kept::KEEP_MAX`]. The panel says how many it dropped.
    pub refused_closed: usize,
    /// Why the closed-issue read failed and when, once it has. The issues above
    /// are then those of the last read that worked.
    pub closed_failed: Option<(String, i64)>,
    /// The moment of the last closed-issue read, by the server's clock.
    pub closed_at: Option<i64>,
    /// The lines of the last history read that worked, as the gate printed
    /// them, oldest first. At most [`Kept::KEEP_MAX`] of them, the newest.
    pub lines: Vec<Value>,
    /// History lines of the last good read that were too many to keep, see
    /// [`Kept::KEEP_MAX`].
    pub refused_lines: usize,
    /// The gate said the factory has no history at all (no `history` feature,
    /// or its history did not answer). The panel says so in place of hours and
    /// success, never 0 hours.
    pub no_history: bool,
    /// Why the history read failed and when, once it has.
    pub history_failed: Option<(String, i64)>,
    /// The moment of the last history read.
    pub history_at: Option<i64>,
    /// Why the gate's `by_issue` rows for this factory would not read, and when
    /// it was tried, once they have. A row that half reads is refused whole
    /// (see [`read_tokens`]), and the panel must say so rather than let the
    /// factory's tokens vanish and look like a factory that spent none. `None`
    /// when the rows read, or were never offered.
    pub tokens_failed: Option<(String, i64)>,
}

impl Kept {
    /// The most closed issues and the most history lines one factory may keep.
    /// A card is built per request for every one of them, so a set the size of
    /// a factory's whole history would let one verb set the cost of every page.
    /// What is refused is counted, and the panel says so.
    pub const KEEP_MAX: usize = 500;

    /// `factory`'s closed issues, read at `at`: the last good read, replacing
    /// the failure of an earlier one. The last `KEEP_MAX` of them are kept, the
    /// rest counted as refused.
    pub fn set_closed(&mut self, factory: &str, issues: Vec<Value>, at: i64) {
        let (refused, issues) = bounded(issues);
        let f = self.factories.entry(factory.to_owned()).or_default();
        f.issues = issues;
        f.refused_closed = refused;
        f.closed_failed = None;
        f.closed_at = Some(at);
    }

    /// The closed-issue read of `factory` failed: the issues it last gave stay,
    /// with why and when.
    pub fn closed_failed(&mut self, factory: &str, why: String, at: i64) {
        let f = self.factories.entry(factory.to_owned()).or_default();
        f.closed_failed = Some((why, at));
        if f.closed_at.is_none() {
            f.closed_at = Some(at);
        }
    }

    /// `factory`'s history lines, as the gate printed them at `at`.
    /// `no_history` is the gate's answer that the factory has none at all. The
    /// last `KEEP_MAX` lines are kept, as for [`Kept::set_closed`].
    pub fn set_history(&mut self, factory: &str, lines: Vec<Value>, no_history: bool, at: i64) {
        let (refused, lines) = bounded(lines);
        let f = self.factories.entry(factory.to_owned()).or_default();
        f.lines = lines;
        f.refused_lines = refused;
        f.no_history = no_history;
        f.history_failed = None;
        f.history_at = Some(at);
    }

    /// The history read of `factory` failed: the lines it last gave stay, with
    /// why and when. Whether the factory has no history is what the last good
    /// read said, so a read that broke never says "no history".
    pub fn history_failed(&mut self, factory: &str, why: String, at: i64) {
        let f = self.factories.entry(factory.to_owned()).or_default();
        f.history_failed = Some((why, at));
        if f.history_at.is_none() {
            f.history_at = Some(at);
        }
    }

    /// The gate's `by_issue` rows for `factory` would not read at `at`: the
    /// tokens the panel draws come from the usage read rather than a kept set,
    /// so there is nothing to keep here — only the reason to say, so a factory
    /// whose rows are malformed is not read as one that spent no tokens.
    pub fn tokens_failed(&mut self, factory: &str, why: String, at: i64) {
        let f = self.factories.entry(factory.to_owned()).or_default();
        f.tokens_failed = Some((why, at));
    }

    /// The gate's `by_issue` rows for `factory` read: any earlier failure to
    /// say is cleared, so a factory whose rows were fixed stops carrying the
    /// note. A factory never seen keeps no entry, which is what `known` checks.
    pub fn tokens_read(&mut self, factory: &str) {
        if let Some(f) = self.factories.get_mut(factory) {
            f.tokens_failed = None;
        }
    }

    /// Whether the page has read `factory` at all.
    pub fn known(&self, factory: &str) -> bool {
        self.factories.contains_key(factory)
    }
}

impl Factory {
    /// The history the cards are built from: `None` for a factory the gate says
    /// has none, which is not an empty list, and `None` before the first read.
    pub fn history(&self) -> History<'_> {
        if self.no_history || self.history_at.is_none() {
            return None;
        }
        Some(&self.lines[..])
    }

    /// The oldest of the two reads, for "read N ago": neither number is newer
    /// than this says. `None` before the factory's first pass.
    pub fn read_at(&self) -> Option<i64> {
        match (self.closed_at, self.history_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}

/// The last [`Kept::KEEP_MAX`] of `v`, with how many were left out. A list no
/// longer than the cap is kept whole and refuses none. The order the reader
/// gave is preserved: newest first for the closed issues, oldest first for the
/// history, either way of which keeps the window's own end.
fn bounded(v: Vec<Value>) -> (usize, Vec<Value>) {
    let refused = v.len().saturating_sub(Kept::KEEP_MAX);
    if refused == 0 {
        return (0, v);
    }
    (
        refused,
        v.into_iter().rev().take(Kept::KEEP_MAX).rev().collect(),
    )
}

/// What the panel has to draw.
pub enum Panel<'a> {
    /// No factory of the page has been read yet.
    Unread,
    Read {
        /// The cards of every factory the page shows, from [`cards`].
        cards: &'a Cards,
        /// The same set as it was read, for "read N ago" and the failures.
        kept: &'a Kept,
        /// Each factory's `owner/name`, so a card's title links to its issue.
        repos: &'a BTreeMap<String, String>,
        /// The page's factories, in order. The landing page passes all of
        /// them; a factory's page passes that one.
        factories: &'a [String],
        /// Whether the tabs are drawn: the landing page has them, a factory's
        /// page has none.
        tabs: bool,
        /// When the panel is drawn, in seconds since the epoch.
        now: i64,
    },
}

/// The panel as the landing page and a factory's page hold it. The id and the
/// heading are what `pages::tabs` puts in the menu.
pub fn section(v: &Panel<'_>) -> String {
    format!(
        "<section class=\"panel achievements\" id=\"achievements\"><div class=\"panel-head\">\
         <h2>Achievements</h2><span>What the factories finished in the last 7 days</span>\
         </div>\n{}</section>\n",
        body(v)
    )
}

/// What goes inside the panel's section.
pub fn body(v: &Panel<'_>) -> String {
    let Panel::Read {
        cards,
        kept,
        repos,
        factories,
        tabs,
        now,
    } = v
    else {
        return "<p class=\"lede pad\">The achievements have not been read yet. Each \
                factory's closed issues and history are read every 10 minutes.</p>\n"
            .to_owned();
    };
    let mut out = String::new();
    if let Some(note) = notes(kept, factories, *now) {
        let _ = writeln!(out, "<p class=\"usage-note\">{note}</p>");
    }
    out.push_str("<div class=\"ach-body\">\n");
    if *tabs && factories.len() > 1 {
        out.push_str(&switch(factories));
    }
    for tab in tabs_of(*tabs, factories) {
        out.push_str(&one(&tab, cards, kept, *now, *tabs, repos));
    }
    out.push_str("</div>\n");
    out
}

/// One tab of the panel: its key ("" is All), its name, and the cards of its
/// factory.
struct Tab {
    key: String,
    name: String,
}

/// The tabs to draw: All and one per factory on the landing page, the factory
/// alone on its own page. With no factory to draw there is no tab: an unnamed
/// one would resolve to the All head and print the whole industry's numbers
/// under a blank name.
fn tabs_of(tabs: bool, factories: &[String]) -> Vec<Tab> {
    if !tabs {
        return factories
            .first()
            .cloned()
            .map(|only| {
                vec![Tab {
                    key: only.clone(),
                    name: only,
                }]
            })
            .unwrap_or_default();
    }
    let mut out = vec![Tab {
        key: String::new(),
        name: "All".to_owned(),
    }];
    out.extend(factories.iter().map(|f| Tab {
        key: f.clone(),
        name: f.clone(),
    }));
    out
}

/// The radio inputs: All checked, then each factory in its order. With no
/// script every tab's content is in the page and the radios switch it with CSS,
/// as the activity panel does.
fn switch(factories: &[String]) -> String {
    let mut out = String::from(
        "<fieldset class=\"usage-switch ach-switch\"><legend>Factory</legend>\
         <label><input type=\"radio\" name=\"achievements\" value=\"\" checked>All</label>",
    );
    for f in factories {
        let e = escape(f);
        let _ = write!(
            out,
            "<label><input type=\"radio\" name=\"achievements\" value=\"{e}\">{e}</label>"
        );
    }
    out.push_str("</fieldset>\n");
    out
}

/// One tab: its head line, then Epics and then Tickets. `repos` names the
/// repository of each factory, so a card's title links to its issue.
fn one(
    tab: &Tab,
    cards: &Cards,
    kept: &Kept,
    now: i64,
    tabs: bool,
    repos: &BTreeMap<String, String>,
) -> String {
    let mine = |c: &Card| tab.key.is_empty() || c.factory == tab.key;
    let epics: Vec<&Card> = cards.epics.iter().filter(|c| mine(c)).collect();
    let tickets: Vec<&Card> = cards.tickets.iter().filter(|c| mine(c)).collect();
    let head = cards
        .heads
        .iter()
        .find(|h| h.factory.as_deref().unwrap_or_default() == tab.key);
    format!(
        "<div class=\"ach-tab\" data-tab=\"{}\">{}{}{}</div>\n",
        escape(&tab.key),
        heading(&tab.name, tabs),
        head_line(head, &tab.name),
        groups(&epics, &tickets, kept, &tab.key, now, repos),
    )
}

/// A tab's own heading, which the script hides when it drew the tabs.
fn heading(name: &str, tabs: bool) -> String {
    if tabs {
        format!("<h3>{}</h3>\n", escape(name))
    } else {
        String::new()
    }
}

/// The head line of a tab: epics, tickets, active hours, tokens of the 7 days
/// and the share of cycles that went through. A factory with no history says so
/// in place of hours and success.
fn head_line(head: Option<&Head>, name: &str) -> String {
    let who = escape(name);
    let Some(head) = head else {
        return format!(
            "<p class=\"ach-head\">{who} has not been read yet: its closed issues and its \
             history are read every 10 minutes.</p>\n",
        );
    };
    let done = format!(
        "<b>{}</b> epics and <b>{}</b> {} finished",
        head.epics,
        head.tickets,
        if head.tickets == 1 {
            "ticket"
        } else {
            "tickets"
        }
    );
    if head.no_history {
        // No history at all, which is not a factory that did nothing: the
        // hours, the throughput and the success are not known, and are not 0.
        return format!(
            "<p class=\"ach-head\">{done}. {who} has no history, so its hours, its \
             throughput and its success are not known, and are not 0.</p>\n",
        );
    }
    let mut said = done;
    match head.hours {
        Some(h) => {
            let _ = write!(said, ", <b>{h:.1}</b> active hours");
        }
        None => {
            let _ = write!(said, ", no hours: the history did not answer");
        }
    }
    if let Some(t) = head.tokens {
        let _ = write!(
            said,
            ", <b>{}</b> tokens for the 7 days ({} output, {} input)",
            full(t.output.saturating_add(t.input)),
            full(t.output),
            full(t.input)
        );
    }
    if let Some(p) = head.success() {
        let _ = write!(said, ", <b>{p}%</b> of cycles went through");
    }
    if head.unreadable.is_some_and(|n| n > 0) {
        let _ = write!(
            said,
            ", and the panel could not read <b>{}</b> of its history lines",
            head.unreadable.unwrap_or(0)
        );
    }
    let _ = writeln!(said, ".");
    format!("<p class=\"ach-head\">{said}</p>\n")
}
/// The two groups of one tab, Epics then Tickets.
fn groups(
    epics: &[&Card],
    tickets: &[&Card],
    kept: &Kept,
    tab: &str,
    now: i64,
    repos: &BTreeMap<String, String>,
) -> String {
    format!(
        "{}{}",
        group("Epic", "Epics", epics, kept, tab, now, repos),
        group("Ticket", "Tickets", tickets, kept, tab, now, repos)
    )
}

/// One group: its heading and count, its cards four on a row, and at most
/// [`GROUP_MAX`] of them, then a line naming the rest. A group with none says
/// so. `kept` says which factory's read failed, so a card's line can say when.
fn group(
    one: &str,
    name: &str,
    cards: &[&Card],
    kept: &Kept,
    tab: &str,
    now: i64,
    repos: &BTreeMap<String, String>,
) -> String {
    // "one" is given and not derived: "epic" does not make "epics" by adding s.
    let many = format!("{}s", one.to_lowercase());
    let head = format!(
        "<h4 class=\"ach-group\">{name} <span class=\"ach-count\">{}</span></h4>\n",
        cards.len()
    );
    if cards.is_empty() {
        return format!(
            "<div class=\"ach-group-wrap\"><h4 class=\"ach-group\">{name}</h4>\
             <p class=\"ach-none\">No {many} finished in the last 7 days.</p></div>\n"
        );
    }
    let mut grid = String::new();
    for c in cards.iter().copied().take(GROUP_MAX) {
        grid.push_str(&card(
            c,
            kept,
            tab,
            now,
            repos.get(&c.factory).map(String::as_str),
        ));
    }
    // The rest, named only when there is one: a group that filled its 24 says
    // nothing, rather than "and 0 more tickets".
    let more = cards
        .len()
        .checked_sub(GROUP_MAX)
        .filter(|n| *n > 0)
        .map(|n| format!("<p class=\"ach-more\">and {n} more {many}</p>\n"))
        .unwrap_or_default();
    format!(
        "<div class=\"ach-group-wrap\">{head}<ul class=\"ach-grid\">\n{grid}</ul>{more}</div>\n"
    )
}

/// One card: its linked title, its description, and its numbers. `repo` is the
/// factory's `owner/name`, when the settings know one: the title links to the
/// issue only then, and never by a name made out of what GitHub printed.
fn card(c: &Card, kept: &Kept, tab: &str, now: i64, repo: Option<&str>) -> String {
    let title = c.title.trim();
    let title = if title.is_empty() {
        format!("#{}", c.issue)
    } else {
        title.to_owned()
    };
    let mut out = format!(
        "<li class=\"ach-card{}\"><p class=\"ach-title\">{}<b class=\"ach-name\">{}</b>",
        if c.epic { " is-epic" } else { "" },
        link_to(repo, c.issue),
        escape(&title),
    );
    if c.epic {
        let _ = write!(
            out,
            "<span class=\"ach-epic\">epic, {} of {} parts</span>",
            c.parts_done,
            c.parts.len()
        );
    }
    if tab.is_empty() {
        // The All tab names the factory; a factory's own tab never does.
        let _ = write!(
            out,
            "<span class=\"ach-factory\">{}</span>",
            escape(&c.factory)
        );
    }
    out.push_str("</p>\n");
    if !c.description.is_empty() {
        let _ = writeln!(
            out,
            "<p class=\"ach-desc\"{}>{}</p>",
            if c.cut {
                format!(" title=\"{}\"", escape(&c.description))
            } else {
                String::new()
            },
            escape(&c.description)
        );
    }
    out.push_str(&figures(c, kept, now));
    out.push_str("</li>\n");
    out
}

/// A card's numbers, in the design's order: active hours, throughput with the
/// lines and hours under it, success with its medal, tokens when they are
/// recorded, and how long ago it was closed. A number the factory's history
/// cannot give is left out, never drawn as 0.
fn figures(c: &Card, kept: &Kept, now: i64) -> String {
    let mut out = String::from("<dl class=\"ach-num\">");
    if let Some(h) = c.hours {
        let _ = write!(out, "<dt>Active</dt><dd><b>{h:.1} h</b></dd>");
    }
    // An epic's rate is its parts per active day, a ticket's its changed lines
    // per active hour. Both come of one gate (`Card::rate`), and both carry
    // what they are made of underneath, so a reader can check the rate.
    if let Some(rate) = &c.rate {
        if let Some(p) = rate.parts_per_day {
            let _ = write!(
                out,
                "<dt>Throughput</dt><dd><b>{}</b> parts/day <span class=\"quiet\">{}</span></dd>",
                written(p),
                under(c, rate)
            );
        } else if let Some(t) = rate.throughput {
            let _ = write!(
                out,
                "<dt>Throughput</dt><dd><b>{}</b> lines/h <span class=\"quiet\">{}</span></dd>",
                written(t),
                under(c, rate)
            );
        }
    }
    if let Some(p) = c.success {
        let _ = write!(
            out,
            "<dt>Success</dt><dd><b>{p}%</b><span class=\"ach-mark {}\"><i aria-hidden=\"true\"></i>{}</span></dd>",
            c.mark.class(),
            c.mark.word().unwrap_or("")
        );
    }
    if let Some(t) = c.tokens {
        let _ = write!(
            out,
            "<dt>Tokens</dt><dd>{} output, {} input</dd>",
            full(t.output),
            full(t.input)
        );
    } else if c.tokens_missing > 0 {
        // The sum the panel refused, named: a card with no tokens line and no
        // word about it reads as a factory that spent nothing.
        let _ = write!(
            out,
            "<dt>Tokens</dt><dd>not shown: {} of {} parts {} none</dd>",
            c.tokens_missing,
            c.parts.len(),
            if c.tokens_missing == 1 { "has" } else { "have" }
        );
    }
    let _ = write!(
        out,
        "<dt>Closed</dt><dd>{}{}</dd>",
        when(c.closed_at, now),
        failed(kept, c, now)
    );
    out.push_str("</dl>\n");
    out
}

/// The lines and hours under a throughput: what the rate is made of. An epic
/// names the parts it closed in the hours it was worked on; a ticket names its
/// changed lines. `Rate::seconds` is the sum the rate is divided by, so the
/// figure under a rate is always the one beside it.
///
/// The `None` arms are defensive and, as `Rate` is built, not reachable: the
/// drawing calls this only under a throughput, and both throughputs require a
/// positive count (`throughput` is `Some` only when `changed > 0`, which is the
/// same gate as `lines: Some(changed)`; a card reaches `Rate` only with parts or
/// time). So a ticket drawn here always has lines and an epic always a part.
/// The arms stay because `Rate`'s fields are `Option` and a later reader must
/// not have to prove the gate holds to print a card.
fn under(c: &Card, rate: &Rate) -> String {
    let span = format!("{:.1} h", hours_of(rate.seconds));
    if c.epic {
        format!("{} of {} parts in {span}", c.parts_done, c.parts.len())
    } else {
        let lines = rate.lines.map_or_else(
            || "no merged pull request".to_owned(),
            |l| plural(l, "line"),
        );
        format!("{lines} in {span}")
    }
}

/// When a card's read failed, beside the close time it was drawn from: the
/// panel keeps its last cards, so it must say which of them are not new. Only
/// when the card is older than the failure, since a card drawn after it is
/// already the newest the page has.
fn failed(kept: &Kept, c: &Card, now: i64) -> String {
    let Some(at) = kept
        .factories
        .get(&c.factory)
        .and_then(|f| f.closed_failed.as_ref())
        .map(|(_, at)| *at)
    else {
        return String::new();
    };
    if c.closed_at > at {
        return String::new();
    }
    format!(
        "<span class=\"ach-stale\">read failed {}</span>",
        ago(now.saturating_sub(at).max(0))
    )
}

/// A rate as the panel writes it: whole at or above [`RATE_WHOLE`], one decimal
/// below. The rule the token panel's own headline uses, at the cards' scale.
fn written(n: f64) -> String {
    if n >= RATE_WHOLE {
        usage::full(n.round() as u64)
    } else {
        format!("{n:.1}")
    }
}

/// `1,234,567`, as the token panel writes a count: [`usage::full`], so the two
/// panels of one page cannot print the same number two ways.
fn full(n: u64) -> String {
    usage::full(n)
}

/// As the token panel pluralises a count: [`usage::plural`].
fn plural(n: u64, one: &str) -> String {
    usage::plural(n, one)
}

/// A moment as a `<time>`, with how long ago it was: the activity panel's rows
/// and this panel's cards print one moment the same way, through
/// [`pages::when`].
fn when(at: i64, now: i64) -> String {
    pages::when(at, now)
}

/// The line at the head of the panel: how long ago the reads were made, and
/// which factory's read failed and when. `None` when there is nothing to say:
/// the page has read every factory it shows and none of the reads failed.
fn notes(kept: &Kept, factories: &[String], now: i64) -> Option<String> {
    // The factories of the page that the page has read, in the order it shows
    // them. With no list given, every factory the page has read at all.
    let names: Vec<&str> = match factories.is_empty() {
        true => kept.factories.keys().map(String::as_str).collect(),
        false => factories.iter().map(String::as_str).collect(),
    };
    let read: Vec<(&str, &Factory)> = names
        .into_iter()
        .filter_map(|n| kept.factories.get(n).map(|f| (n, f)))
        .collect();
    if read.is_empty() {
        return None;
    }
    let mut out = String::new();
    // The oldest read of any factory shown: no number on the page is newer than
    // this says.
    if let Some(at) = read.iter().filter_map(|(_, f)| f.read_at()).min() {
        // The period belongs to this sentence: `ago` carries none, and the
        // fragments below borrow the word without one, since each opens with
        // the space that follows "ago". So the period is added here, and no
        // space: this sentence must end clean against the fragment after it,
        // and must read as a sentence when it stands alone.
        let _ = write!(out, "Read {}.", ago(now.saturating_sub(at).max(0)));
    }
    for (name, f) in read {
        // Whose read broke is said once per factory, and in brackets: the note
        // is one line, and on a factory's own page the name above it already
        // says whose panel this is.
        let who = escape(name);
        if let Some((why, at)) = &f.closed_failed {
            let _ = write!(
                out,
                " {who}'s closed issues did not read ({}): {} — its cards are the last they gave.",
                ago(now.saturating_sub(*at).max(0)),
                escape(&reason(why))
            );
        }
        if let Some((why, at)) = &f.history_failed {
            let _ = write!(
                out,
                " {who}'s history did not read ({}): {}.",
                ago(now.saturating_sub(*at).max(0)),
                escape(&reason(why))
            );
        }
        // The tokens come of the usage read, not a kept set, so a row that
        // would not read leaves the factory's tokens line out. Say it, so the
        // omission is not read as a factory that spent nothing.
        if let Some((why, at)) = &f.tokens_failed {
            let _ = write!(
                out,
                " {who}'s tokens did not read ({}): {}.",
                ago(now.saturating_sub(*at).max(0)),
                escape(&reason(why))
            );
        }
        // What a read gave that the page cannot keep: the panel builds a card
        // per request for everything it holds, so it keeps the last KEEP_MAX of
        // each and says what it left out.
        if f.refused_closed > 0 {
            let _ = write!(
                out,
                " {who}'s read kept only its newest {max} closed issues: {n} were left out of the cards.",
                n = plural(f.refused_closed as u64, "issue"),
                max = Kept::KEEP_MAX
            );
        }
        if f.refused_lines > 0 {
            let _ = write!(
                out,
                " {who}'s history kept only its newest {max} lines: {n} were left out of the hours.",
                n = plural(f.refused_lines as u64, "line"),
                max = Kept::KEEP_MAX
            );
        }
    }
    (!out.is_empty()).then_some(out)
}

/// A card's issue, linked where the settings know the factory's repository and
/// that repository is a plain `owner/name` the URL can carry. With neither
/// there is no link: the number stands alone, and the drawing never makes a URL
/// out of text that came out of GitHub. `settings::is_repo` alone is not enough
/// — `.` and `..` are legal in a segment, and a dot-leading host-shaped owner
/// is legal too — so the two segments are checked on their own.
fn link_to(repo: Option<&str>, issue: u64) -> String {
    pages::issue_link(
        "ach-issue",
        repo.and_then(|r| linkable(r).then_some(r)),
        issue,
    )
}

/// Whether `repo` may stand in a GitHub URL: `owner/name` as the settings check
/// it, and neither segment carrying a dot at all or reading as a path step.
/// `settings::is_repo` lets a dot into a segment, so it accepts a host-shaped
/// owner such as `evil.com/x` and a `..` segment such as `acme/../../etc`; both
/// pass the settings' net and still walk a card's link off a GitHub repository,
/// so the drawing checks what a URL cannot carry on its own. A real `owner/name`
/// has no dot in either segment.
fn linkable(repo: &str) -> bool {
    settings::is_repo(repo)
        && repo
            .split('/')
            .all(|part| !part.contains('.') && part != "..")
}

// touch 1793747241514615183
