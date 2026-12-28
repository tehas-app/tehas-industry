//! The port to the place where a reader finds its key: a folder in the
//! workshop's container. The host keeps no key.

use std::fmt;
use std::future::Future;

use redact::Secret;
use serde::{Deserialize, Serialize};

use crate::commands::KeyId;
use crate::record::Reader;

/// What the name of a file begins with that a [`KeyPlace::put`] has not given its
/// own name yet. It may hold a whole key. No key's file is named so.
pub const STAGED: &str = ".new-";

/// Why a key's file could not be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PlaceFault {
    /// The file is not there.
    Missing,
    /// It is not its reader's own file with the mode 0600.
    Open,
    /// It does not hold the key that its name says.
    Damaged,
    /// The place was not reached, or the step failed in it.
    Failed,
    Slow,
}

impl PlaceFault {
    /// Those that a program in the place tells, by its exit status.
    const TOLD: [(PlaceFault, u8); 4] = [
        (PlaceFault::Damaged, 65),
        (PlaceFault::Missing, 66),
        (PlaceFault::Failed, 74),
        (PlaceFault::Open, 77),
    ];

    /// What a program in the place ends with to tell this.
    pub fn exit(self) -> u8 {
        let told = Self::TOLD.iter().find(|(fault, _)| *fault == self);
        told.map_or(74, |(_, status)| *status)
    }

    /// What such a program told by ending with `status`, which is not 0.
    pub fn of_exit(status: i32) -> PlaceFault {
        let told = Self::TOLD.iter().find(|(_, s)| i32::from(*s) == status);
        told.map_or(PlaceFault::Failed, |(fault, _)| *fault)
    }
}

impl fmt::Display for PlaceFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PlaceFault::Missing => "is not there",
            PlaceFault::Open => "is not its reader's own file with the mode 0600",
            PlaceFault::Damaged => "does not hold the key that its name says",
            PlaceFault::Failed => "could not be used",
            PlaceFault::Slow => "was not done with in time",
        })
    }
}

impl std::error::Error for PlaceFault {}

/// The folders with the readers' keys. `file` is a plain name as
/// [`Reader::key_file`] gives it. Each step can be cut off at any point and be
/// done again.
///
/// Programs of the container can write in these folders, so whoever does the
/// steps trusts nothing there:
///
/// - Each step runs as the reader's own user, never as root.
/// - No link is followed: neither at a file nor at the folder.
/// - What comes out is bounded: a key's file at 1 KiB, the names at 64 KiB.
/// - A key goes in by standard input and comes out by standard output: it is in
///   no argument, no environment, no log and no error, and in no file but its
///   own.
pub trait KeyPlace {
    /// The names of the key files in the folder of `reader` that begin with
    /// `factory` and a dot. Before it answers it removes the staged files that
    /// a [`KeyPlace::put`] left when it was cut off.
    fn list(
        &self,
        reader: Reader,
        factory: &str,
    ) -> impl Future<Output = Result<Vec<String>, PlaceFault>> + Send;

    /// The key of [`Reader::Watch`] in `file`, for the host's own read of the
    /// status. It must be a plain file of the reader's own user with the mode
    /// 0600: anything else is [`PlaceFault::Open`]. No other reader's key ever
    /// leaves its place.
    fn watch_key(&self, file: &str) -> impl Future<Output = Result<Secret, PlaceFault>> + Send;

    /// Whether `file` is as [`KeyPlace::watch_key`] wants it and holds the key
    /// with the id `id`, looked at inside the place. Nothing of the key comes
    /// out: it is the fault that says no.
    fn holds(
        &self,
        reader: Reader,
        file: &str,
        id: &KeyId,
    ) -> impl Future<Output = Result<(), PlaceFault>> + Send;

    /// Puts `key` in `file`, whole or not at all: the reader's own, mode 0600
    /// from its first byte. The file and then its folder are written to the
    /// disk before it answers, since the old key is removed after that.
    fn put(
        &self,
        reader: Reader,
        file: &str,
        key: &Secret,
    ) -> impl Future<Output = Result<(), PlaceFault>> + Send;

    /// Removes `file`. One that is not there is removed.
    fn remove(
        &self,
        reader: Reader,
        file: &str,
    ) -> impl Future<Output = Result<(), PlaceFault>> + Send;
}
