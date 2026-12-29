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
//! - The words of the workshop's `who` answer, [`Visibility`] above, with
//!   one owner here.
//! - The settings pull's refusal, in `pull`: the pull writes it and the
//!   host's status shows it.
//! - The parts' view lists, in `view_list`: the typed shape and the
//!   poll's file name, which the workshop's list poll (which writes the
//!   file) and the industry binary (whose status command reads it) share.
//!
//! What a factory prints is `factory-api`'s.

pub mod alerts;
mod annex_doors;
pub mod disk;
pub mod events;
mod hold;
mod line;
mod liveness;
mod pull;
pub mod refreshes;
mod status;
mod usage;
pub mod view_list;
mod who;

/// The served APIs and the version of each, `(api, "major.minor")`, read
/// from `api/versions.toml` at build time: the one table of what industry
/// serves (docs/specs/2026-12-01-ui-layer.md, section 11). Industry says
/// it in `industry status --json` under `apis` and in the `x-industry-apis`
/// header of each `/annex/<name>/*` answer. Within a major an API only adds;
/// `cargo xtask api-versions` keeps a record per version under
/// `api/versions/`, and the xtask's tests hold the code to them.
pub const SERVED_APIS: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/served_apis.rs"));

pub use annex_doors::{SHUT_DOORS_FILE, ShutDoors, shut_doors};
pub use hold::Hold;
pub use line::Line;
pub use liveness::{Alert, Beat, Part};
pub use pull::{PullRefused, REFUSED as PULL_REFUSED};
pub use status::{
    API, AdapterRead, AdapterRow, AdapterState, Annex, AnnexPlugin, Disk, EVENTS_KEPT, Factory,
    Pool, SkillRepo, Snapshot, View,
};
// The usage rows keep their declared name in usage.rs. The root names the
// struct UsageSeconds, because the root has long held the Seconds alias of
// seconds; consumers keep the name they use through their own re-export.
pub use usage::{
    Answer, Flight, Flow, Group, IssueTokens, LIVE_SECONDS, LiveLine, NO_PERSON,
    Seconds as UsageSeconds, SecondsRow,
};
pub use who::Visibility;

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
