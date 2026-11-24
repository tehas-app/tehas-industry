//! `usage --json` and the lines of `live --json`: see
//! `docs/specs/2026-11-01-token-dashboard.md` and
//! `docs/specs/2026-11-03-live-token-line.md`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

// The fields marked `#[serde(default)]` are ones an older gate leaves out.
// Right after an upgrade the workshop can still read such an answer, and it
// reads it as it did before they existed.

/// The `person` of a row that is a factory's own, or millwright's, or the
/// concierge's.
pub const NO_PERSON: &str = "-";

/// The requests and tokens of one factory, pool and model in one span: a
/// projection of the gateway's `Key` and `Total`, which do not derive
/// `Serialize`, so a counter the gateway adds has to be added here too.
/// The names come from the records file and are kept as the file has them:
/// `render` is what makes them safe to print.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// The minute, the hour or the day, UTC.
    pub at: String,
    pub factory: String,
    /// The person whose local work it was, or [`NO_PERSON`] for the
    /// factory's own (spec `2026-11-02-developer-callers.md`, "Totals").
    #[serde(default)]
    pub person: String,
    /// The issue the request worked on, from `X-Tehas-Issue` (spec
    /// `2026-11-03-achievements.md`, "Tokens"). `None` for a person's work,
    /// which names no ticket, and for a record with no header, which is
    /// every line an older gateway wrote.
    pub issue: Option<u64>,
    pub pool: String,
    /// The model, or "-" when the record has none.
    pub model: String,
    pub requests: u64,
    /// Requests whose usage could not be read, kept apart from zero.
    pub unknown: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    /// Requests whose speed is known: streamed and counted.
    #[serde(default)]
    pub timed: u64,
    /// Those requests' output tokens per second added up, in thousandths,
    /// so a reader can take the mean per request.
    #[serde(default)]
    pub rate_sum: u64,
}

/// Requests open at one moment, as `live.json` said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flight {
    pub factory: String,
    #[serde(default)]
    pub person: String,
    pub pool: String,
    pub model: String,
    pub requests: u64,
}

/// The last minutes of one factory, pool and model, added up.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flow {
    pub factory: String,
    #[serde(default)]
    pub person: String,
    pub pool: String,
    pub model: String,
    pub requests: u64,
    pub unknown: u64,
    pub input: u64,
    pub output: u64,
    pub cached: u64,
    #[serde(default)]
    pub timed: u64,
    #[serde(default)]
    pub rate_sum: u64,
}

/// What one issue's requests spent: the input and output tokens of the
/// factory's own work on it, cached tokens left out because they are input
/// the server did not do again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueTokens {
    pub input: u64,
    pub output: u64,
}

/// What `usage --json` prints. The workshop is built from this shape on its own:
/// see `docs/specs/2026-11-01-token-dashboard.md`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub at: String,
    /// When the gateway last said what was in flight, if that read.
    pub live_at: Option<String>,
    /// Bytes of the records file not yet in the totals.
    pub behind_bytes: u64,
    /// `None` when it is not known, which is not the same as nothing.
    pub in_flight: Option<Vec<Flight>>,
    pub last_5m: Vec<Flow>,
    /// The last 60 whole minutes added up, leaving out the one in progress,
    /// so the total moves once a minute.
    #[serde(default)]
    pub last_60m: Vec<Flow>,
    /// The same minutes as `last_5m` one by one.
    #[serde(default)]
    pub minutes: Vec<Group>,
    pub hours: Vec<Group>,
    pub days: Vec<Group>,
    /// What the one factory the request named spent on each issue it worked
    /// on, over the last eight days (spec `2026-11-03-achievements.md`,
    /// "Tokens"), keyed by that factory's name: `{"acme-web": {"101":
    /// {"input": 1200, "output": 300}}}`. There is one key at the top because
    /// `usage_db::answer_at` answers for one factory only (`gate::parse`), and
    /// the key names it: a reader that kept the whole answer has to say which
    /// factory's rows it is taking, so a factory's card cannot be drawn from
    /// another's. `workshop`'s `usage::narrow` drops that outer key when it
    /// narrows an answer to one factory, and what is left — the object of
    /// issue numbers, `{"101": {"input": 1200, "output": 300}}` — is exactly
    /// what `achievements::read_tokens` reads, so a card is built from the
    /// narrowed answer and never from the mesh's. An issue with nothing
    /// recorded is no key, which an Achievements card shows as no tokens line
    /// rather than a 0. A person's work is never in it: their tokens count
    /// toward their project and no ticket.
    #[serde(default)]
    pub by_issue: BTreeMap<String, BTreeMap<u64, IssueTokens>>,
    pub unreadable: u64,
    pub first_error: Option<String>,
}

/// How many seconds a line of `live --json` holds, the last for `end`.
pub const LIVE_SECONDS: usize = 300;

/// One factory, person, pool and model's tokens a second.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondsRow {
    pub factory: String,
    pub person: String,
    pub pool: String,
    pub model: String,
    pub tokens: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seconds {
    pub end: String,
    pub rows: Vec<SecondsRow>,
}

/// One line of `live --json`: see `docs/specs/2026-11-03-live-token-line.md`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveLine {
    pub at: String,
    pub live_at: Option<String>,
    /// What is in flight, as in `usage --json`, so the page's count and
    /// rate move every second.
    pub in_flight: Option<Vec<Flight>>,
    /// `None` when it is not known, as for `in_flight`. Always written, so a
    /// line without it is not one.
    #[serde(deserialize_with = "crate::present")]
    pub seconds: Option<Seconds>,
}
