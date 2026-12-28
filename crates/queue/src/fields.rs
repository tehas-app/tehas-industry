//! GitHub's own fields on a managed factory's tickets (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "GitHub's own fields"): the
//! issue type and "blocked by" links.
//!
//! No Priority field: the order reaches the factory by one signal, `tehas
//! order set` (spec `docs/specs/2026-10-29-millwright-chat.md`, "How the
//! factory follows it").
//! A second one would let the factory order the queue again (#822, #1001).
//!
//! Not the assignee: GitHub takes no App's bot account as one (its
//! assignable check answers 404 for `tehas-app-bot[bot]`), and the owner
//! chose to assign nobody (#430).
//!
//! Pure (AGENTS.md rule 4): the caller (the workshop's `fields`) reads the issue,
//! the organisation's issue types, and writes the changes as the App. Labels stay tehas's; nothing here changes
//! one.

use crate::graph::{self, Graph};

/// Where the ticket stands: what the queue and the epic say of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub is_epic: bool,
    /// The open tickets it waits on, as the queue reads them: those the
    /// blocked marker tehas counts names, and those it is linked as blocked
    /// by. An epic's order is not among them: it only ranks.
    pub waits_on: Vec<u64>,
    /// Every issue a blocked marker on the ticket names, in a comment by any
    /// account or in its body, open or closed. None when one of its markers
    /// does not read, or nothing said: then none of its links is retracted
    /// (AGENTS.md rule 2).
    pub named: Option<Vec<u64>>,
}

/// One "blocked by" link of the ticket, to an issue of its own repository.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Link {
    pub number: u64,
    /// The blocker is open: only then does the link hold.
    pub open: bool,
    /// The newest "blocked by" event of this link that the read saw was the
    /// App's. A link with no event seen is counted as a person's, so it is
    /// never retracted.
    pub by_app: bool,
}

/// The ticket's fields as GitHub has them now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    pub issue_type: Option<String>,
    /// The type was last set by a person, not by the App.
    pub type_by_person: bool,
    /// Every issue it is linked as blocked by, open or closed, as
    /// `queue::link_numbers` reads them, with who added each.
    pub blocked_by: Vec<Link>,
}

impl Fields {
    fn links_to(&self, n: u64) -> bool {
        self.blocked_by.iter().any(|l| l.number == n)
    }
}

/// The issue types the organisation defines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// The issue types the organisation defines.
    pub types: Vec<String>,
}

/// What to write. Empty when the ticket is as it should be.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub issue_type: Option<String>,
    pub add_blocked_by: Vec<u64>,
    /// Open blockers of links the App wrote that no marker names any more.
    pub remove_blocked_by: Vec<u64>,
    /// The links not added because each would close a cycle: each the cycle
    /// it would close, from this ticket back to it (`graph::would_cycle`).
    /// Nothing is written for them; they are said.
    pub cycles: Vec<Vec<u64>>,
}

impl Changes {
    /// Nothing to write. A link refused for a cycle writes nothing.
    pub fn is_empty(&self) -> bool {
        self.issue_type.is_none()
            && self.add_blocked_by.is_empty()
            && self.remove_blocked_by.is_empty()
    }
}

/// The App's links of `now` that `place` says no marker names any more: the
/// open ones only, since a closed blocker holds nothing. A person's link, a
/// link of no seen author, and every link of a ticket whose markers do not
/// all read stand.
pub fn retract(place: &Place, now: &Fields) -> Vec<u64> {
    let Some(named) = place.named.as_ref() else {
        return Vec::new();
    };
    now.blocked_by
        .iter()
        .filter(|l| l.by_app && l.open && !named.contains(&l.number))
        .map(|l| l.number)
        .collect()
}

/// The changes that put `now` in step with ticket `n`. A person's own
/// choices stand: a type they set, the "blocked by" links they made. A type
/// the organisation lacks is left alone, not guessed (AGENTS.md rule 2).
///
/// `g` is the repository's hard edges as they will stand: the links read,
/// without those being retracted. A link that would close a cycle in it is
/// not added and goes in `cycles`; each link added goes into `g`, so the
/// caller's next ticket is checked against it too.
pub fn fields(
    n: u64,
    title: &str,
    place: &Place,
    now: &Fields,
    o: &Options,
    g: &mut Graph,
) -> Changes {
    let mut c = Changes::default();
    if !now.type_by_person
        && let Some(want) = option(&o.types, type_of(title, place.is_epic, &o.types))
        && now.issue_type.as_deref() != Some(want.as_str())
    {
        c.issue_type = Some(want);
    }
    c.remove_blocked_by = retract(place, now);
    for &b in &place.waits_on {
        if now.links_to(b) {
            continue;
        }
        match graph::would_cycle(g, n, b) {
            Some(cycle) => c.cycles.push(cycle),
            None => {
                g.add(n, b);
                c.add_blocked_by.push(b);
            }
        }
    }
    c
}

/// The type a title's conventional-commit prefix names: `feat` is Feature,
/// `fix` is Bug, the rest Task. An epic is Epic when the organisation has
/// that type, else Feature.
pub fn type_of(title: &str, is_epic: bool, types: &[String]) -> &'static str {
    if is_epic {
        return if option(types, "Epic").is_some() {
            "Epic"
        } else {
            "Feature"
        };
    }
    match prefix(title).as_deref() {
        Some("feat") => "Feature",
        Some("fix") => "Bug",
        _ => "Task",
    }
}

/// The conventional-commit type of a title: `feat` of "feat(x)!: y".
fn prefix(title: &str) -> Option<String> {
    let head = title.trim().split_once(':')?.0;
    let head = head.strip_suffix('!').unwrap_or(head);
    let kind = head.split_once('(').map_or(head, |(k, _)| k);
    (!kind.is_empty() && kind.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| kind.to_ascii_lowercase())
}

/// `want` as one of `options` spells it, matched without case.
fn option(options: &[String], want: &str) -> Option<String> {
    options
        .iter()
        .find(|o| o.eq_ignore_ascii_case(want))
        .cloned()
}

/// How long a refused "blocked by" link is left alone when nothing about it
/// changes: a day, so a refusal GitHub has since lifted is tried again.
pub const REFUSED_HOLD_SECS: i64 = 24 * 3600;

/// One refused link: what the two issues were when it was refused, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Refusal {
    seen: String,
    at: i64,
}

/// The "blocked by" links GitHub refused for good, one factory's, by issue
/// and blocker (GitHub answers a link that would make a cycle with a
/// validation refusal). A refused link is not tried again while both issues
/// are as they were when it was refused, for [`REFUSED_HOLD_SECS`] at most,
/// so it is logged once and spends one write, not one each pass. `seen` is
/// what the caller read of the two issues: their text and their links.
///
/// Pure: the caller gives the time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refused {
    by: std::collections::BTreeMap<(u64, u64), Refusal>,
    /// The links not added because each would close a cycle, by issue and
    /// blocker, with the cycle last said. Nothing is written for them, so
    /// nothing is held back: the link is added once the cycle is gone.
    cycles: std::collections::BTreeMap<(u64, u64), Vec<u64>>,
    /// The App's links GitHub refused to take back, by issue and blocker.
    removals: std::collections::BTreeMap<(u64, u64), Refusal>,
}

impl Refusal {
    /// Whether it still holds at `now`, the issues seen as `seen`.
    fn holds(&self, seen: &str, now: i64) -> bool {
        self.seen == seen && now < self.at.saturating_add(REFUSED_HOLD_SECS)
    }
}

impl Refused {
    /// Whether the link of `issue` to `blocker` is left alone at `now`:
    /// refused before, with the issues seen as `seen` then, within the hold.
    /// A clock that went back counts as within it.
    pub fn holds(&self, issue: u64, blocker: u64, seen: &str, now: i64) -> bool {
        self.by
            .get(&(issue, blocker))
            .is_some_and(|r| r.holds(seen, now))
    }

    /// Remembers that GitHub refused the link of `issue` to `blocker` at
    /// `now`, the issues seen as `seen`. True when this is news: no refusal
    /// of that link was held, so the caller logs it.
    pub fn refused(&mut self, issue: u64, blocker: u64, seen: String, now: i64) -> bool {
        let news = !self.holds(issue, blocker, &seen, now);
        self.by.insert((issue, blocker), Refusal { seen, at: now });
        news
    }

    /// Forgets every refusal no longer held at `now` and every link the
    /// caller no longer wants, so what is kept stays as small as what is
    /// refused.
    pub fn forget(&mut self, wanted: impl Fn(u64, u64) -> bool, now: i64) {
        self.by.retain(|(issue, blocker), r| {
            wanted(*issue, *blocker) && now < r.at.saturating_add(REFUSED_HOLD_SECS)
        });
    }

    /// The same as [`Refused::holds`], for taking the link back.
    pub fn removal_holds(&self, issue: u64, blocker: u64, seen: &str, now: i64) -> bool {
        self.removals
            .get(&(issue, blocker))
            .is_some_and(|r| r.holds(seen, now))
    }

    /// The same as [`Refused::refused`], for taking the link back.
    pub fn removal_refused(&mut self, issue: u64, blocker: u64, seen: String, now: i64) -> bool {
        let news = !self.removal_holds(issue, blocker, &seen, now);
        self.removals
            .insert((issue, blocker), Refusal { seen, at: now });
        news
    }

    /// Forgets the removals that the caller no longer wants. One it wants
    /// stays also past the hold: the link is there until a try succeeds.
    pub fn forget_removals(&mut self, wanted: impl Fn(u64, u64) -> bool) {
        self.removals
            .retain(|(issue, blocker), _| wanted(*issue, *blocker));
    }

    /// The links that stay since GitHub refused to take them back, by issue
    /// and blocker.
    pub fn removals(&self) -> std::collections::BTreeSet<(u64, u64)> {
        self.removals.keys().copied().collect()
    }

    /// Remembers the cycles this pass found, each the cycle a link of
    /// `cycle[0]` to `cycle[1]` would close, and forgets the rest. Gives the
    /// ones that are news: not found by the last pass, or a different cycle
    /// now, so the caller says each once while it stands.
    pub fn cycles(&mut self, found: &[Vec<u64>]) -> Vec<Vec<u64>> {
        let mut now = std::collections::BTreeMap::new();
        let mut news = Vec::new();
        for c in found {
            let (Some(&issue), Some(&blocker)) = (c.first(), c.get(1)) else {
                continue;
            };
            if self.cycles.get(&(issue, blocker)) != Some(c) {
                news.push(c.clone());
            }
            now.insert((issue, blocker), c.clone());
        }
        self.cycles = now;
        news
    }

    /// How many refusals and cycles are held.
    pub fn len(&self) -> usize {
        self.by.len() + self.cycles.len() + self.removals.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}
