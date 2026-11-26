//! The disk guard's hold, as the snapshot carries it.

use serde::{Deserialize, Serialize};

/// The file system that holds the pool, as `df` read it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fs {
    /// The pool's source path, the one `df` was asked about.
    pub source: String,
    /// Where that file system is mounted.
    pub mount: String,
    pub total: u64,
    pub free: u64,
}

impl Fs {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    /// Percent in use, rounded up: a disk at 75.2% is above a 75% line. A
    /// file system that says it has no size reads as full.
    pub fn percent(&self) -> u8 {
        if self.total == 0 {
            return 100;
        }
        let p = (u128::from(self.used()) * 100).div_ceil(u128::from(self.total));
        u8::try_from(p.min(100)).unwrap_or(100)
    }
}

/// Where a step stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    On,
    Off,
    /// The disk could not be read, so nobody knows. Never taken as off.
    Unknown,
}

/// Whether the disk guard holds every factory, as the loop read it this
/// turn, and why. It goes to `status.json`, where `industry status` and the
/// workshop show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hold {
    /// Every factory gets a limit of 0. Running cycles go on.
    pub holding: bool,
    /// Why, in one line.
    pub why: String,
    /// When the finding read was made, or None when there was none to read.
    pub at: Option<i64>,
    /// The finding is older than industry's `disk::STALE_AFTER`: the guard may have stopped,
    /// so what it says is the disk as it last was, not as it is.
    pub stale: bool,
    /// The pool's file system as the finding read it, or None when it could
    /// not be read or there was no finding.
    #[serde(deserialize_with = "crate::present")]
    pub fs: Option<Fs>,
}

/// Bytes as a person reads them, in binary units.
pub fn human(b: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut n = b as f64;
    let mut unit = 0;
    while n >= 1024.0 && unit < UNITS.len() - 1 {
        n /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{b} B")
    } else {
        format!("{n:.1} {}", UNITS[unit])
    }
}
