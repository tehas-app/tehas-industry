//! What industry says to its own readers, said once.
//!
//! - The JSON industry prints: `industry status --json`, `usage --json` and
//!   `live --json`, which the gate passes to the workshop. Industry writes
//!   these types and the workshop reads them.
//! - Industry's events, in `events`: the envelope, which is JSON too, and
//!   with it the payloads, the dispatcher and the witness that builds the
//!   events from the loop's reads. They sit here so that the three crates
//!   that name them, industry-loop (which raises), the industry binary
//!   (which wires the dispatcher) and the workshop (whose `/annex/obeya` stream
//!   relays the envelopes the status view carries), share one copy below
//!   them all.
//! - The words the workshop's wizard routes and the wizard's client of
//!   them share: the pair is industry answering industry, so its
//!   vocabulary has one owner here, below both, [`Visibility`] above.
//! - The parts' view lists, in `view_list`: the typed shape and the
//!   poll's file name, which the workshop's list poll (which writes the
//!   file) and the industry binary (whose status command reads it) share.
//!
//! What a factory prints is `factory-api`'s.

pub mod alerts;
pub mod disk;
pub mod events;
mod hold;
mod line;
mod liveness;
pub mod refreshes;
mod status;
mod usage;
pub mod view_list;
mod wizard;

pub use hold::Hold;
pub use line::Line;
pub use liveness::{Alert, Beat, Part};
pub use status::{API, Annex, Disk, EVENTS_KEPT, Factory, Pool, SkillRepo, Snapshot, View};
// The usage rows keep their declared name in usage.rs. The root names the
// struct UsageSeconds, because the root has long held the Seconds alias of
// seconds; consumers keep the name they use through their own re-export.
pub use usage::{
    Answer, Flight, Flow, Group, IssueTokens, LIVE_SECONDS, LiveLine, NO_PERSON,
    Seconds as UsageSeconds, SecondsRow,
};
pub use wizard::Visibility;

/// Seconds since the epoch, or a span of them, as `decision::Seconds` is.
pub type Seconds = i64;

/// A moment as the journal says it: RFC 3339 in UTC, to the second, the way
/// tehas stamps its own `status --json`. An alert's time, a disk line's and
/// the status view's are written this way.
pub fn stamp(at: Seconds) -> String {
    chrono::DateTime::from_timestamp(at, 0)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

/// A field that must be there, null where its writer did not know it: serde
/// reads a missing `Option` as none, which would make a field left out read
/// as one not known.
fn present<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    serde::Deserialize::deserialize(d)
}
