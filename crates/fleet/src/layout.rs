//! Where industry keeps its state on a host, as far as the fleet needs it.
//! Rooted, so a test puts the host in a directory. A copy of the shape of
//! `industry::layout::Layout`, which this crate does not depend on.

use std::path::{Path, PathBuf};

/// The account industry's units run as, and the owner of its state.
pub const USER: &str = "industry";
/// The file under the fleet state directory that holds the plan a person
/// is asked about.
pub const PLAN_FILE: &str = "plan.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    /// The host itself.
    pub fn system() -> Layout {
        Layout {
            root: PathBuf::from("/"),
        }
    }

    /// A host under `root`, for the tests.
    pub fn under(root: &Path) -> Layout {
        Layout {
            root: root.to_owned(),
        }
    }

    /// The programs.
    pub fn bin(&self) -> PathBuf {
        self.root.join("usr/local/bin")
    }

    /// The state of one part, as industry keeps it.
    pub fn state(&self, part: &str) -> PathBuf {
        self.root.join("var/lib/industry/state").join(part)
    }

    /// The fleet's state directory on the host.
    pub fn fleet(&self) -> PathBuf {
        self.state("fleet")
    }

    /// The plan file, written before the ask.
    pub fn plan_file(&self) -> PathBuf {
        self.fleet().join(PLAN_FILE)
    }
}
