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

/// Where the ticket stands: what the queue and the epic say of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub is_epic: bool,
    /// The open tickets it waits on: earlier parts of its epic and those it
    /// is marked blocked on.
    pub waits_on: Vec<u64>,
}

/// The ticket's fields as GitHub has them now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    pub issue_type: Option<String>,
    /// The type was last set by a person, not by the App.
    pub type_by_person: bool,
    /// Every issue it is linked as blocked by, open or closed, as
    /// `queue::blocked::link_numbers` reads them.
    pub blocked_by: Vec<u64>,
}

/// What the organisation and the App have.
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
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        *self == Changes::default()
    }
}

/// The changes that put `now` in step with the ticket. A person's own
/// choices stand: a type they set, the "blocked by" links they made. A type
/// the organisation lacks is left alone, not guessed (AGENTS.md rule 2).
pub fn fields(title: &str, place: &Place, now: &Fields, o: &Options) -> Changes {
    let mut c = Changes::default();
    if !now.type_by_person
        && let Some(want) = option(&o.types, type_of(title, place.is_epic, &o.types))
        && now.issue_type.as_deref() != Some(want.as_str())
    {
        c.issue_type = Some(want);
    }
    c.add_blocked_by = place
        .waits_on
        .iter()
        .copied()
        .filter(|n| !now.blocked_by.contains(n))
        .collect();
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
}

impl Refused {
    /// Whether the link of `issue` to `blocker` is left alone at `now`:
    /// refused before, with the issues seen as `seen` then, within the hold.
    /// A clock that went back counts as within it.
    pub fn holds(&self, issue: u64, blocker: u64, seen: &str, now: i64) -> bool {
        self.by
            .get(&(issue, blocker))
            .is_some_and(|r| r.seen == seen && now < r.at.saturating_add(REFUSED_HOLD_SECS))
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

    /// How many refusals are held.
    pub fn len(&self) -> usize {
        self.by.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by.is_empty()
    }
}
