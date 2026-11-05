//! GitHub's own fields on a managed factory's tickets (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "GitHub's own fields"): the
//! issue type, the Priority field and "blocked by" links.
//!
//! Not the assignee: GitHub takes no App's bot account as one (its
//! assignable check answers 404 for `tehas-app-bot[bot]`), so the factory's
//! bot cannot be assigned while it works. That waits on the owner (#430).
//!
//! Pure (AGENTS.md rule 4): the caller reads the issue, the organisation's
//! issue types and the Priority field's options, and writes the changes as
//! the App. Labels stay tehas's; nothing here changes one.

/// Where the ticket stands: what the factory, the queue and the epic say of
/// it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub is_epic: bool,
    pub urgent: bool,
    /// It carries `tehas:next`.
    pub next: bool,
    /// It is in the queue's order at all.
    pub in_order: bool,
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
    pub priority: Option<String>,
    /// The Priority was last set by a person, not by the App.
    pub priority_by_person: bool,
    pub blocked_by: Vec<u64>,
}

/// What the organisation and the App have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// The issue types the organisation defines.
    pub types: Vec<String>,
    /// The Priority field's options, or `None` when there is no such field.
    pub priorities: Option<Vec<String>>,
}

/// What to write. Empty when the ticket is as it should be.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub issue_type: Option<String>,
    pub priority: Option<String>,
    pub add_blocked_by: Vec<u64>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        *self == Changes::default()
    }
}

/// The changes that put `now` in step with the ticket. A person's own
/// choices stand: a type or priority they set, the "blocked by" links they
/// made. A type or priority option the organisation
/// lacks is left alone, not guessed (AGENTS.md rule 2).
pub fn fields(title: &str, place: &Place, now: &Fields, o: &Options) -> Changes {
    let mut c = Changes::default();
    if !now.type_by_person
        && let Some(want) = option(&o.types, type_of(title, place.is_epic, &o.types))
        && now.issue_type.as_deref() != Some(want.as_str())
    {
        c.issue_type = Some(want);
    }
    if !now.priority_by_person
        && let Some(options) = &o.priorities
        && let Some(want) = option(options, priority_of(place))
        && now.priority.as_deref() != Some(want.as_str())
    {
        c.priority = Some(want);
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

/// The Priority the queue gives: urgent, next, in the order, or not.
pub fn priority_of(place: &Place) -> &'static str {
    if place.urgent {
        "Urgent"
    } else if place.next {
        "High"
    } else if place.in_order {
        "Medium"
    } else {
        "Low"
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
