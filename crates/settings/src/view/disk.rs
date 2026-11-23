//! What the disk guard reads of the settings: `[disk]`, the lines
//! `industry disk guard` reads the host's disk against. Provision's disk
//! guard is its one reader. `[disk]` itself is documented with
//! industry.toml, at the crate's root.

/// `[disk]` in industry.toml, as loaded, with [`Section::default`] for
/// what it leaves out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// The Incus storage pool whose file system is watched.
    pub pool: String,
    /// Prune what the host can make again.
    pub prune: Line,
    /// Start no new cycle.
    pub hold: Line,
}

/// One step's lines: percent of the file system in use, and free bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// The step fires above this percent in use.
    pub above: u8,
    /// Once on, the step stays on until the disk is at or under this.
    pub undo: u8,
    /// The step fires when fewer bytes than this are free.
    pub free_bytes: u64,
}

const GIB: u64 = 1024 * 1024 * 1024;

impl Default for Section {
    fn default() -> Section {
        Section {
            pool: "default".to_owned(),
            prune: Line {
                above: 75,
                undo: 70,
                free_bytes: 32 * GIB,
            },
            hold: Line {
                above: 85,
                undo: 80,
                free_bytes: 16 * GIB,
            },
        }
    }
}
