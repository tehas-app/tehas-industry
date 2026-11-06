//! What a person may do, as pure functions: no store, no clock and no
//! network in here (AGENTS rule 4). The server reads the counts and the
//! time, and these say yes or which limit it is.

use serde::Serialize;
use settings::WizardLimits;

/// The longest message a person may send.
pub const MESSAGE_CHARS: usize = 2000;
/// The window of `messages_per_10_minutes`, in seconds.
pub const WINDOW_SECS: i64 = 600;
const DAY_SECS: i64 = 86_400;
/// A draft untouched this long is discarded (spec, "Drafts").
pub const KEEP_DAYS: i64 = 30;
/// The list says a draft will go in its last days.
const SOON_DAYS: i64 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Feature,
    Bug,
}

impl Kind {
    pub fn word(self) -> &'static str {
        match self {
            Kind::Feature => "feature",
            Kind::Bug => "bug",
        }
    }

    pub fn of(word: &str) -> Option<Kind> {
        match word {
            "feature" => Some(Kind::Feature),
            "bug" => Some(Kind::Bug),
            _ => None,
        }
    }
}

/// Who can see the repository on GitHub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Private,
}

/// Who will see the ticket, as the review step says it.
pub fn audience(visibility: Visibility, repo: &str) -> String {
    match visibility {
        Visibility::Public => "This will be public on GitHub.".to_owned(),
        Visibility::Private => format!("This will be visible to everyone with access to {repo}."),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase", tag = "state")]
pub enum Expiry {
    Fresh,
    Soon { days_left: u32 },
    Gone,
}

/// Where a draft last touched at `touched` stands at `now`: gone after 30
/// days, and soon in the last 3, counted in whole days left, rounded up.
pub fn expiry(touched: i64, now: i64) -> Expiry {
    let left = touched.saturating_add(KEEP_DAYS * DAY_SECS) - now;
    if left <= 0 {
        return Expiry::Gone;
    }
    let days = (left + DAY_SECS - 1) / DAY_SECS;
    if days <= SOON_DAYS {
        Expiry::Soon {
            days_left: u32::try_from(days).unwrap_or(u32::MAX),
        }
    } else {
        Expiry::Fresh
    }
}

/// A draft as the store keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DraftRow {
    pub id: i64,
    pub factory: String,
    pub login: String,
    pub kind: Kind,
    /// The part of the project it touches, by the name people see.
    pub part: Option<String>,
    pub title: Option<String>,
    pub body: Option<String>,
    pub touched: i64,
    pub kept: bool,
    pub filed_number: Option<u64>,
    pub version: u32,
    pub tokens: u64,
}

/// Newest touched first; at the same time, the later draft first.
pub fn drafts_order(drafts: &mut [DraftRow]) {
    drafts.sort_by(|a, b| b.touched.cmp(&a.touched).then(b.id.cmp(&a.id)));
}

/// What has been used, as the store counted it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    /// The person's messages in the last ten minutes, on every factory.
    pub person_window: u32,
    /// The person's unfiled drafts on this factory.
    pub person_drafts: u32,
    /// Tickets the person filed today, on every factory.
    pub person_filed: u32,
    /// Tokens this factory's drafts used today.
    pub factory_tokens: u64,
    /// The person's messages in this draft, those changed since included.
    pub draft_messages: u32,
    pub draft_tokens: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    TooLong,
    Rate,
    DraftFull,
    FactoryDay,
    Drafts,
    Filed,
    Rest,
}

impl Refusal {
    /// The limit in plain words. The draft is kept whichever it is.
    pub fn text(self) -> &'static str {
        match self {
            Refusal::Empty => "Write something first.",
            Refusal::TooLong => "That message is too long. Please keep it under 2,000 characters.",
            Refusal::Rate => {
                "That is a lot of messages. Please wait a few minutes. Your draft is kept."
            }
            Refusal::DraftFull => {
                "This draft has reached its length. Review it and file it, or start a new one. \
                 Your draft is kept."
            }
            Refusal::FactoryDay => {
                "The wizard has done all it can for this project today. Please come back \
                 tomorrow. Your draft is kept."
            }
            Refusal::Drafts => {
                "You have kept as many drafts as you may. Carry on with one, or discard one \
                 to start another."
            }
            Refusal::Filed => {
                "You have filed as many tickets as you may today. Please come back tomorrow. \
                 Your draft is kept."
            }
            Refusal::Rest => "I cannot answer just now. Please try again in a few minutes.",
        }
    }
}

/// Whether a message of `chars` characters may be taken. The first refusal
/// wins.
pub fn may_send(l: &WizardLimits, c: &Count, chars: usize) -> Result<(), Refusal> {
    if chars == 0 {
        return Err(Refusal::Empty);
    }
    if chars > MESSAGE_CHARS {
        return Err(Refusal::TooLong);
    }
    if c.person_window >= l.messages_per_10_minutes {
        return Err(Refusal::Rate);
    }
    if c.draft_messages >= l.messages_per_draft || c.draft_tokens >= l.tokens_per_draft {
        return Err(Refusal::DraftFull);
    }
    if c.factory_tokens >= l.tokens_per_factory_per_day {
        return Err(Refusal::FactoryDay);
    }
    Ok(())
}

/// Whether a turn already taken may make one more model call. Only tokens
/// grow during a turn.
pub fn may_call(l: &WizardLimits, c: &Count) -> Result<(), Refusal> {
    if c.draft_tokens >= l.tokens_per_draft {
        return Err(Refusal::DraftFull);
    }
    if c.factory_tokens >= l.tokens_per_factory_per_day {
        return Err(Refusal::FactoryDay);
    }
    Ok(())
}

/// Whether the person may start one more draft on this factory.
pub fn may_start(l: &WizardLimits, c: &Count) -> Result<(), Refusal> {
    if c.person_drafts >= l.drafts_per_person {
        return Err(Refusal::Drafts);
    }
    Ok(())
}

/// Whether the person may file one more ticket today.
pub fn may_file(l: &WizardLimits, c: &Count) -> Result<(), Refusal> {
    if c.person_filed >= l.filed_per_person_per_day {
        return Err(Refusal::Filed);
    }
    Ok(())
}

/// The UTC day of `now`.
pub fn day(now: i64) -> i64 {
    now.div_euclid(DAY_SECS)
}
