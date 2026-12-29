//! An answer's bytes, read into the type its reader asks for.

use std::fmt;

use factory_api::mcp::{
    Decisions, Events, LogChunk, Session, SessionDetail, SessionLines, Sessions, StatusAnswer,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::pages::{
    DecisionsShape, EventsPage, EventsShape, FactoryStatus, FoundShape, LogPart, LogShape,
    RunFound, RunsPage, RunsShape, StatusShape, StopShape,
};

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

/// The list of `/v1/runs`, each run read as `T`.
#[derive(Deserialize)]
struct Runs<T> {
    runs: Vec<T>,
}

/// The run of `/v1/runs/{id}`.
#[derive(Deserialize)]
struct Run {
    run: SessionDetail,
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
    pub fn status(&self) -> Result<FactoryStatus, Unread> {
        const ANSWER: &str = "status";
        let shape: StatusShape = self.read(ANSWER)?;
        let answer: StatusAnswer = match shape.planning {
            Some(_) => self.read(ANSWER)?,
            // The view that prints takes a count left out for no planning,
            // and a null for one that was not read.
            None => {
                let mut fields: Map<String, Value> = self.read(ANSWER)?;
                fields.insert("planning".to_owned(), Value::Null);
                serde_json::from_value(Value::Object(fields))
                    .map_err(|e| damaged(ANSWER, &e.to_string()))?
            }
        };
        // Both views are read here, so no reader meets an error of theirs.
        let status = answer.status().map_err(|e| damaged(ANSWER, &e))?;
        answer.lines().map_err(|e| damaged(ANSWER, &e))?;
        let mut read = FactoryStatus {
            health: shape.status.map(|s| s.0),
            time: shape.time,
            stale: shape.stale,
            paused: shape.paused,
            hold: shape.hold.map(|h| h.0),
            limit: shape.limit.and_then(|l| l.0.state).map(|_| status.limit),
            repo: shape.repo,
            planning: shape.planning,
            cycles: shape.cycles.map(|_| status.cycles),
            queue: shape.queue.map(|_| status.queue),
            answer: None,
        };
        read.answer = read.is_whole().then_some(answer);
        Ok(read)
    }

    /// `/v1/events`.
    pub fn events(&self) -> Result<EventsPage, Unread> {
        let shape: EventsShape = self.read("events")?;
        let events: Events = self.read("events")?;
        Ok(EventsPage {
            events,
            more: shape.more,
            gaps: shape.gaps,
        })
    }

    /// `/v1/decisions`.
    pub fn decisions(&self) -> Result<Decisions, Unread> {
        self.read::<DecisionsShape>("decisions")?;
        self.read("decisions")
    }

    /// The same, of which `most` were asked for. One with more does not read.
    pub(crate) fn decisions_within(&self, most: u32) -> Result<Decisions, Unread> {
        let shape: DecisionsShape = self.read("decisions")?;
        no_more(shape.decisions.len(), most)?;
        self.decisions()
    }

    /// `/v1/runs`. A run that does not read fails the page: left out, it
    /// would be a run the factory never made.
    pub fn runs(&self) -> Result<RunsPage<Sessions>, Unread> {
        self.runs_as(|runs: Vec<Session>, next| Sessions {
            sessions: Some(runs),
            next,
        })
    }

    /// `/v1/runs`, with each run kept as the factory gave it.
    pub fn run_lines(&self) -> Result<RunsPage<SessionLines>, Unread> {
        self.runs_as(|sessions, next| SessionLines { sessions, next })
    }

    fn runs_as<T: DeserializeOwned, P>(
        &self,
        page: impl FnOnce(Vec<T>, Option<String>) -> P,
    ) -> Result<RunsPage<P>, Unread> {
        let shape: RunsShape = self.read("runs")?;
        let list: Runs<T> = self.read("runs")?;
        Ok(RunsPage {
            runs: page(list.runs, shape.next.map(|n| n.0)),
            stale: shape.stale,
            left_out: shape.left_out,
        })
    }

    /// `/v1/runs/{id}`.
    pub fn run(&self) -> Result<RunFound, Unread> {
        let shape: FoundShape = self.read("run")?;
        let found: Run = self.read("run")?;
        Ok(RunFound {
            id: shape.run.0.id.0,
            run: found.run,
            stale: shape.stale,
        })
    }

    /// `/v1/runs/{id}/logs/{file}`. A part whose `next` does not lie ahead
    /// of it does not read: its reader would go round in a circle. Nor does
    /// one whose text does not end where the next part starts, or at the log's
    /// end when there is none: what lies between would be lost without a word.
    pub fn log(&self) -> Result<LogPart, Unread> {
        let part: LogShape = self.read("log")?;
        let wrong = |detail| Err(damaged("log", detail));
        if part.offset > part.size || part.next.is_some_and(|n| n > part.size) {
            return wrong("it goes past its own size");
        }
        if part.next.is_some_and(|n| n <= part.offset) {
            return wrong("its next part does not lie ahead");
        }
        let end = part.offset.saturating_add(part.text.len() as u64);
        if part.next.is_some_and(|n| n != end) {
            return wrong("its text does not end where the next part starts");
        }
        if part.next.is_none() && !part.text.is_empty() && end != part.size {
            return wrong("it does not end with the log and names no next part");
        }
        Ok(LogPart {
            id: part.id.0,
            file: part.file.0,
            part: LogChunk {
                size: Some(part.size),
                offset: Some(part.offset),
                next: part.next,
                text: Some(part.text),
            },
        })
    }

    /// `/v1/issues/{n}/stop`: the issue it is of, and the answer whole as
    /// [`Body::line`] has it.
    pub(crate) fn stop(&self) -> Result<(u64, String), Unread> {
        let of: StopShape = self.read("stop")?;
        Ok((of.issue, self.line()?))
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

/// Refuses `count` decisions where `most` were asked for.
pub(crate) fn no_more(count: usize, most: u32) -> Result<(), Unread> {
    match count > most as usize {
        true => Err(damaged("decisions", "there are more than were asked for")),
        false => Ok(()),
    }
}

/// The error may quote the factory's own text, so what looks like a secret is hidden
/// in it, and only plain signs are kept.
pub(crate) fn damaged(answer: &'static str, detail: &str) -> Unread {
    Unread::Damaged {
        answer,
        detail: plain(detail),
    }
}

/// The start of a text of another program's, in plain signs and with no secret in it.
/// It is masked whole and then cut, so a key at the cut is hidden too.
pub(crate) fn plain(text: &str) -> String {
    let sign = |c: char| if matches!(c, ' '..='~') { c } else { '?' };
    let masked = redact::mask(text);
    masked.chars().take(DETAIL_MAX).map(sign).collect()
}
