//! What the archive job reads of the settings: `[archive]`, where a
//! factory's export and its analytics copies are kept. Provision's archive
//! job reads it, and industry's archive command and its status. The section
//! is documented with industry.toml, at the crate's root.

use std::path::PathBuf;

/// `[archive]` in industry.toml, as loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// Where the export is written. Absolute, or [`load`](crate::load)
    /// refused the file; nothing else is checked, so a reader canonicalises
    /// it and checks the directory.
    pub dir: PathBuf,
}
