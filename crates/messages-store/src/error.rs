//! Why the store did not do something. It changed nothing then.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    Sql(rusqlite::Error),
    /// The lock beside the file.
    Lock(std::io::Error),
    /// The file is of a later release, by its version.
    Newer(i64),
    /// The file is of another program: it has tables, and no version of ours.
    NotOurs,
    /// The file has no such message or write.
    Unknown(&'static str),
    /// Another one changed it since it was read: read it again.
    Changed,
    /// A write that may be made was begun as another account, and only that
    /// one can look for it.
    OtherAccount,
    /// The same of another project: it is looked for where it went.
    OtherProject,
    /// What [`messages::reaches`] said was of another message, or of other
    /// sides: the caller is at fault, and no sender is told.
    NotAsked,
    /// A column that does not read.
    Unreadable(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Sql(e) => write!(f, "the messages' file: {e}"),
            Error::Lock(e) => write!(f, "the lock of the messages' file: {e}"),
            Error::Newer(version) => {
                write!(
                    f,
                    "the messages' file is of a later release (version {version})"
                )
            }
            Error::NotOurs => f.write_str("the file is of another program"),
            Error::Unknown(what) => write!(f, "there is no such {what}"),
            Error::Changed => f.write_str("it was changed since it was read"),
            Error::OtherAccount => f.write_str("another account began this write"),
            Error::OtherProject => f.write_str("this write was begun in another project"),
            Error::NotAsked => f.write_str("it was not asked whether this message reaches"),
            Error::Unreadable(what) => write!(f, "the messages' file does not read: {what}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Sql(e)
    }
}
