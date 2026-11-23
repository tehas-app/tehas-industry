//! What the archive job reads of the settings: `[archive]`, where a
//! factory's export is copied, and `[warehouse]`, where the analytics
//! copies are posted from there. Provision's archive and analytics jobs
//! read them, and industry's archive command and its status. Both sections
//! are documented with industry.toml, at the crate's root.

use std::path::PathBuf;

/// `[archive]` in industry.toml, as loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Where the export is written. Absolute, or [`load`](crate::load)
    /// refused the file; nothing else is checked, so a reader canonicalises
    /// it and checks the directory.
    pub dir: PathBuf,
}

/// `[warehouse]` in industry.toml, as loaded. It needs `[archive]`, where
/// the copies wait.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warehouse {
    /// The warehouse's base URL, `http://` or `https://`, with no trailing
    /// slash: the job adds `/v1/analytics/<project>`.
    pub url: String,
}

/// The variable in industry's secrets holding the warehouse's archive key,
/// which `[warehouse]` posts with.
pub const WAREHOUSE_ARCHIVE_KEY: &str = "INDUSTRY_WAREHOUSE_ARCHIVE_KEY";
