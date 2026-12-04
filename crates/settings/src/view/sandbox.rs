//! What the sandbox reads of the settings: `[sandbox]` in industry.toml,
//! and each factory's own `[sandbox] enabled` (#1844, epic #1843). A
//! sandbox is a person's own session on a factory's line, entered through
//! the front door at `sandbox.<domain>` ([`SANDBOX_NAME`](crate::SANDBOX_NAME)).
//! Nothing reads this view yet: who may enter, the front door, placement
//! and the idle rule come with the epic's later parts, and each reads
//! these settings here. Both sections are documented with industry.toml,
//! at the crate's root.

use std::time::Duration;

use crate::Settings;

/// How long a sandbox may go with no screen activity before it is saved
/// and removed, when `[sandbox] idle` is not written: the spec's eight
/// hours (tehas-docs `outputs/2026-11-26-sandbox-spec.md`, section 6).
pub(crate) const IDLE_DEFAULT: Duration = Duration::from_secs(8 * 3600);

/// `[sandbox]` in industry.toml, as loaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Section {
    /// No screen activity this long: the sandbox is saved and removed.
    pub(crate) idle: Duration,
}

/// What the sandbox's parts read: the idle span, and the factories a
/// sandbox may be had on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sandbox {
    pub idle: Duration,
    /// Every factory of the settings whose own `[sandbox] enabled` is not
    /// false, in name order. A factory the load refused is not here.
    pub factories: Vec<String>,
}

impl Sandbox {
    /// The sandbox's settings, or None when industry.toml has no
    /// `[sandbox]`: then no factory has one, whatever its own says.
    pub fn of(s: &Settings) -> Option<Sandbox> {
        let section = s.sandbox.as_ref()?;
        Some(Sandbox {
            idle: section.idle,
            factories: s
                .factories
                .keys()
                .filter(|f| s.sandbox(f))
                .cloned()
                .collect(),
        })
    }
}
