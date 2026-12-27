//! Why the store did not do something. It changed nothing then.

use std::fmt;

use managers::Refusal;

#[derive(Debug)]
pub enum Error {
    Sql(rusqlite::Error),
    /// The file is of a later release, by its version.
    Newer(i64),
    /// The rules refuse it.
    Refused(Refusal),
    /// The manager may not do this by itself, or not at all: the line of the
    /// charter that says so.
    NotAllowed(String),
    /// Too few reversals, or the action stepped back already.
    NotDue,
    /// The file has no such record, matter or question.
    Unknown(&'static str),
    /// A column that does not read.
    Unreadable(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sql(e) => write!(f, "the managers' file: {e}"),
            Error::Newer(version) => {
                write!(
                    f,
                    "the managers' file is of a later release (version {version})"
                )
            }
            Error::Refused(why) => why.fmt(f),
            Error::NotAllowed(line) => write!(f, "{line} does not allow it"),
            Error::NotDue => f.write_str("the action does not step back now"),
            Error::Unknown(what) => write!(f, "there is no such {what}"),
            Error::Unreadable(what) => write!(f, "the managers' file does not read: {what}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sql(e)
    }
}

impl From<Refusal> for Error {
    fn from(why: Refusal) -> Self {
        Error::Refused(why)
    }
}
