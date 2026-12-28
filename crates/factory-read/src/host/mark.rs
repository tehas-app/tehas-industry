//! The mark of this host in the names of the keys that it makes.

use std::fs;

use ring::digest::{SHA256, digest};

/// Where the system keeps the id of its installation.
const MACHINE_ID: &str = "/etc/machine-id";
/// What the id is hashed with, so that the mark is good for nothing else.
const FOR: &str = "tehas-industry read keys\n";
/// How many bytes of the hash the mark has.
const BYTES: usize = 4;

/// Eight hexadecimal digits that tell one host from another. They come from the
/// system's own id, which must not be shown and cannot be found from them, and
/// not from the records: a second host with a copy of those has another mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark(String);

impl Mark {
    /// This host's, or none when the system has no id. No key is made then.
    pub fn of_this_host() -> Option<Mark> {
        Mark::of(&fs::read_to_string(MACHINE_ID).ok()?)
    }

    /// The mark for the system's id `id`: 32 hexadecimal digits.
    pub(super) fn of(id: &str) -> Option<Mark> {
        let id = id.trim_end();
        if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let hash = digest(&SHA256, format!("{FOR}{id}").as_bytes());
        let mark = hash.as_ref().iter().take(BYTES);
        Some(Mark(mark.map(|b| format!("{b:02x}")).collect()))
    }

    /// What the names of all keys begin with that this host has at a factory. A
    /// second host's begin otherwise.
    pub fn names(&self) -> String {
        format!("industry-{}-", self.0)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
