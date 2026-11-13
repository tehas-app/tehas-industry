//! The JSON industry prints for its own readers: `industry status --json`,
//! `usage --json` and `live --json`, which the gate passes to the workshop.
//! Industry writes these types and the workshop reads them, so the shape is
//! said once. What a factory prints is `factory-api`'s.

pub mod alerts;
pub mod disk;
pub mod hold;
pub mod line;
pub mod liveness;
pub mod refreshes;
pub mod status;
pub mod usage;

/// Seconds since the epoch, or a span of them, as `decision::Seconds` is.
pub type Seconds = i64;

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
