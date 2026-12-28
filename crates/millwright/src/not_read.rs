//! What a read that brought nothing ended with, as millwright's own ports
//! name it: the sweep's, park-evidence's and the records'. A caller goes by
//! the outcome; the words are for a person.

use std::fmt;

/// Why a read gave nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotRead {
    /// It was not asked: what was to be asked about cannot be.
    NotAsked(String),
    /// What was asked gave no answer, or refused one.
    NoAnswer(String),
    /// An answer came, and it does not read.
    Malformed(String),
}

impl fmt::Display for NotRead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (NotRead::NotAsked(why) | NotRead::NoAnswer(why) | NotRead::Malformed(why)) = self;
        f.write_str(why)
    }
}
