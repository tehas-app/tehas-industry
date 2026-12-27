//! An answer's bytes, read into the type its reader asks for.

use std::fmt;

use factory_api::mcp::{
    Decisions, Events, LogChunk, Session, SessionDetail, SessionLines, Sessions, StatusAnswer,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// The version of the interface this crate reads: `/v1/` in an address and
/// `"api": 1` in an answer.
const API: u64 = 1;

/// The most characters of a reader's own words in an error.
const DETAIL_MAX: usize = 200;

/// An answer that does not read. Its text is safe to print.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    /// The answer has more bytes than its caller takes.
    TooLarge { bytes: usize, most: usize },
    /// It is not a JSON object with `"api": 1`.
    NotOurs,
    /// It is one, and a field that is needed is missing or damaged. The
    /// detail names it.
    Damaged {
        answer: &'static str,
        detail: String,
    },
}

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unread::TooLarge { bytes, most } => {
                write!(
                    f,
                    "the answer has {bytes} bytes, and at most {most} are read"
                )
            }
            Unread::NotOurs => write!(f, "the answer is not a JSON object of api {API}"),
            Unread::Damaged { answer, detail } => write!(f, "{answer}: {detail}"),
        }
    }
}

impl std::error::Error for Unread {}

/// The bytes of one answer, known to be a JSON object with `"api": 1` and
/// no larger than the caller takes. Each method reads them as the answer of
/// one route or command. Fields that a type does not know are ignored.
#[derive(Clone, Copy)]
pub struct Body<'a>(&'a [u8]);

/// What every answer carries.
#[derive(Deserialize)]
struct Envelope {
    api: u64,
}

/// `/v1/runs`, with each run read as `T`. A run that does not read fails
/// the page: left out, it would be a run the factory never made.
#[derive(Deserialize)]
struct Runs<T> {
    runs: Vec<T>,
    /// Missing is the end of the list, so a damaged one is an error.
    next: Option<String>,
}

/// `/v1/runs/{id}`.
#[derive(Deserialize)]
struct Run {
    run: SessionDetail,
}

/// `/v1/runs/{id}/logs/{file}`. A reader goes on by these numbers, so each
/// must be there and read.
#[derive(Deserialize)]
struct Log {
    size: u64,
    offset: u64,
    next: Option<u64>,
    text: String,
}

impl<'a> Body<'a> {
    /// The answer in `bytes`, of which the caller takes `most`.
    pub fn new(bytes: &'a [u8], most: usize) -> Result<Self, Unread> {
        if bytes.len() > most {
            return Err(Unread::TooLarge {
                bytes: bytes.len(),
                most,
            });
        }
        // A list would pass for an object: serde reads a struct from both.
        let object = bytes.trim_ascii_start().first() == Some(&b'{');
        match serde_json::from_slice::<Envelope>(bytes) {
            Ok(Envelope { api: API }) if object => Ok(Body(bytes)),
            _ => Err(Unread::NotOurs),
        }
    }

    /// `/v1/status`.
    pub fn status(&self) -> Result<StatusAnswer, Unread> {
        self.read("status")
    }

    /// `/v1/events`.
    pub fn events(&self) -> Result<Events, Unread> {
        self.read("events")
    }

    /// `/v1/decisions`.
    pub fn decisions(&self) -> Result<Decisions, Unread> {
        self.read("decisions")
    }

    /// `/v1/runs`.
    pub fn runs(&self) -> Result<Sessions, Unread> {
        let page: Runs<Session> = self.read("runs")?;
        Ok(Sessions {
            sessions: Some(page.runs),
            next: page.next,
        })
    }

    /// `/v1/runs`, with each run kept as the factory gave it.
    pub fn run_lines(&self) -> Result<SessionLines, Unread> {
        let page: Runs<Value> = self.read("runs")?;
        Ok(SessionLines {
            sessions: page.runs,
            next: page.next,
        })
    }

    /// `/v1/runs/{id}`.
    pub fn run(&self) -> Result<SessionDetail, Unread> {
        self.read::<Run>("run").map(|a| a.run)
    }

    /// `/v1/runs/{id}/logs/{file}`. A part whose `next` does not lie ahead
    /// of it does not read: its reader would go round in a circle.
    pub fn log(&self) -> Result<LogChunk, Unread> {
        let part: Log = self.read("log")?;
        if part.next.is_some_and(|n| n <= part.offset) {
            return Err(damaged("log", "its next part does not lie ahead"));
        }
        Ok(LogChunk {
            size: Some(part.size),
            offset: Some(part.offset),
            next: part.next,
            text: Some(part.text),
        })
    }

    /// The answer whole, as JSON on one line, for a reader that prints it:
    /// the decisions and `/v1/issues/{n}/stop`.
    pub fn line(&self) -> Result<String, Unread> {
        let whole: Map<String, Value> = self.read("answer")?;
        Ok(Value::Object(whole).to_string())
    }

    fn read<T: DeserializeOwned>(&self, answer: &'static str) -> Result<T, Unread> {
        serde_json::from_slice(self.0).map_err(|e| damaged(answer, &e.to_string()))
    }

    /// What a command printed. Its error quotes nothing, as a command's
    /// answer may hold a key.
    pub(crate) fn command<T: DeserializeOwned>(&self, answer: &'static str) -> Result<T, Unread> {
        serde_json::from_slice(self.0)
            .map_err(|_| damaged(answer, "a field is missing or does not read"))
    }
}

/// Without the bytes, which may hold a key.
impl fmt::Debug for Body<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Body({} bytes)", self.0.len())
    }
}

/// The error may quote the factory's own text, so only plain signs are kept
/// of it.
fn damaged(answer: &'static str, detail: &str) -> Unread {
    let plain = |c: char| if matches!(c, ' '..='~') { c } else { '?' };
    Unread::Damaged {
        answer,
        detail: detail.chars().take(DETAIL_MAX).map(plain).collect(),
    }
}
