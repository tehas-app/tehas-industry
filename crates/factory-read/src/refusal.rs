//! A refusal of the read interface (`application/problem+json`, RFC 9457).
//! A reader decides by the status and the kind. The factory's own sentence
//! is not kept: what is printed of a refusal is written here.

use std::fmt;

use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::time;

/// The parts that stand before the kind in a refusal's `type`, a URN:
/// `urn:tehas:factory:<kind>`.
const TYPE: [&str; 3] = ["urn", "tehas", "factory"];

/// The kind's word in a refusal's `type`, or none for another URN.
fn word(of_type: &str) -> Option<&str> {
    let mut parts = of_type.splitn(TYPE.len() + 1, ':');
    TYPE.iter()
        .all(|t| parts.next() == Some(*t))
        .then_some(())?;
    parts.next()
}

macro_rules! kinds {
    ($($kind:ident $status:literal $word:literal $says:literal;)*) => {
        /// Why the factory refused a read.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Kind {
            $($kind,)*
            /// A kind this release does not know, a known one under another
            /// status, or an answer that is no refusal of the interface.
            Unknown,
        }

        impl Kind {
            /// The kinds the interface names.
            pub const KNOWN: &[Kind] = &[$(Kind::$kind),*];

            /// The kind that `word` names under the HTTP status `status`.
            fn of(status: u16, word: &str) -> Kind {
                match (status, word) {
                    $(($status, $word) => Kind::$kind,)*
                    _ => Kind::Unknown,
                }
            }

            /// Its word in a refusal's `type`.
            pub fn word(self) -> &'static str {
                match self {
                    $(Kind::$kind => $word,)*
                    Kind::Unknown => "unknown",
                }
            }

            fn says(self) -> &'static str {
                match self {
                    $(Kind::$kind => $says,)*
                    Kind::Unknown => "the reason is not one this release knows",
                }
            }
        }
    };
}

kinds! {
    BadRequest 400 "bad-request" "it could not read the request";
    BadParameter 400 "bad-parameter" "a parameter is unknown, given twice or out of range";
    OldMarker 400 "old-marker" "the run the list was to go on from is no longer kept";
    PastEnd 400 "past-end" "the offset is past the end of the log";
    NoKey 401 "no-key" "it does not know the key";
    KeyEnded 401 "key-ended" "the key has passed its end date";
    NoRight 403 "no-right" "the key has not the right to read this";
    Browser 403 "browser" "it took the reader for a web page";
    NoRoute 404 "no-route" "it has nothing at this address";
    NoRun 404 "no-run" "it keeps no run with this id";
    NoLog 404 "no-log" "the run has no such log";
    NoStop 404 "no-stop" "it keeps no stopped run of this issue";
    Method 405 "method" "it only answers GET";
    Slow 408 "slow" "the request took too long";
    LogTooLarge 413 "log-too-large" "the log is too large to serve";
    TooMany 429 "too-many" "the key has too many requests open";
    HeadTooLarge 431 "head-too-large" "the request's headers are too large";
    NoSource 503 "no-source" "its file with this answer is missing or cannot be read";
    Busy 503 "busy" "it is busy";
}

/// The rights a key can have.
const RIGHTS: &[&str] = &["status", "events", "runs", "logs"];

/// The words for the factory's files with the answers.
const SOURCES: &[&str] = &["live", "runs", "logs", "keys", "read-log"];

/// The words for a run's logs.
const LOGS: &[&str] = &[
    "transcript",
    "err",
    "preflight",
    "console",
    "result",
    "dispatch",
    "progress",
];

/// The parameters of the routes, those in an address among them.
const PARAMETERS: &[&str] = &[
    "id",
    "n",
    "file",
    "stage",
    "after",
    "limit",
    "issue",
    "kind",
    "outcome",
    "failureKind",
    "how",
    "image",
    "tehasVersion",
    "rukasVersion",
    "before",
    "offset",
    "bytes",
];

/// One refusal. A member is none when it is left out, does not read, or is
/// a word the interface does not name, so none of the factory's own text is
/// in it. Its `Display` is safe to print.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// The HTTP status it came with.
    pub status: u16,
    pub kind: Kind,
    /// The parameter that was refused.
    pub parameter: Option<&'static str>,
    /// How many days of runs are kept.
    pub days: Option<u64>,
    /// The size of the whole masked log, in bytes.
    pub size: Option<u64>,
    /// When the key ended.
    pub ended: Option<DateTime<Utc>>,
    /// The right the key has not.
    pub right: Option<&'static str>,
    /// The logs the run has.
    pub logs: Vec<&'static str>,
    /// Which of its files the factory could not read.
    pub source: Option<&'static str>,
}

/// NOT SETTLED: whether a refusal carries `"api": 1`. The specification
/// lists `type`, `title` and `status` alone, so it is not asked for.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Members {
    #[serde(rename = "type", deserialize_with = "soft")]
    of_type: Option<String>,
    #[serde(deserialize_with = "soft")]
    status: Option<u16>,
    #[serde(deserialize_with = "soft")]
    parameter: Option<String>,
    #[serde(deserialize_with = "soft")]
    days: Option<u64>,
    #[serde(deserialize_with = "soft")]
    size: Option<u64>,
    #[serde(deserialize_with = "soft")]
    ended: Option<String>,
    #[serde(deserialize_with = "soft")]
    right: Option<String>,
    #[serde(deserialize_with = "soft")]
    logs: Option<Vec<String>>,
    #[serde(deserialize_with = "soft")]
    source: Option<String>,
}

/// A value that reads as `T`, or none.
fn soft<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(d)?).ok())
}

/// The interface's own word that `text` is, or none.
fn known(words: &[&'static str], text: Option<String>) -> Option<&'static str> {
    words.iter().find(|w| Some(**w) == text.as_deref()).copied()
}

impl Refusal {
    /// The refusal that came with the HTTP status `status`, of whose body
    /// the caller takes `most` bytes. It always reads: a body that is too
    /// large or no refusal of the interface is one of an unknown kind.
    pub fn read(status: u16, bytes: &[u8], most: usize) -> Self {
        let object = bytes.len() <= most && bytes.trim_ascii_start().first() == Some(&b'{');
        let m: Members = object
            .then(|| serde_json::from_slice(bytes).ok())
            .flatten()
            .unwrap_or_default();
        let kind = match m.of_type.as_deref().and_then(word) {
            Some(w) if m.status == Some(status) => Kind::of(status, w),
            _ => Kind::Unknown,
        };
        Refusal {
            status,
            kind,
            parameter: known(PARAMETERS, m.parameter),
            days: m.days,
            size: m.size,
            ended: m.ended.as_deref().and_then(time::read),
            right: known(RIGHTS, m.right),
            logs: m
                .logs
                .into_iter()
                .flatten()
                .filter_map(|l| known(LOGS, Some(l)))
                .collect(),
            source: known(SOURCES, m.source),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the factory refused the read: {}", self.kind.says())?;
        let word = self.parameter.or(self.right).or(self.source);
        if let Some(word) = word {
            write!(f, " ({word})")?;
        }
        if let Some(ended) = self.ended {
            write!(f, " ({})", ended.format("%Y-%m-%dT%H:%M:%SZ"))?;
        }
        write!(f, " [{} {}]", self.status, self.kind.word())
    }
}

impl std::error::Error for Refusal {}
