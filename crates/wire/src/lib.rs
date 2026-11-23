//! The JSON industry prints for its own readers: `industry status --json`,
//! `usage --json` and `live --json`, which the gate passes to the workshop.
//! Industry writes these types and the workshop reads them, so the shape is
//! said once. What a factory prints is `factory-api`'s. The events industry
//! raises from its polls, and the dispatcher that raises them, are in
//! `events`.

pub mod alerts;
pub mod disk;
pub mod events;
pub mod hold;
pub mod line;
pub mod liveness;
pub mod refreshes;
pub mod status;
pub mod usage;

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
