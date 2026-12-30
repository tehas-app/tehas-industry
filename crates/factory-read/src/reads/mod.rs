//! A factory's reads, by the one road its record names.
//!
//! [`Factory`] looks at the record and makes the [`Reads`]; a program asks it
//! for them before each read. [`Reads`] has one client in it, so a read that
//! failed over HTTPS has nothing else to ask: neither the MCP server nor the
//! health page.
//!
//! Each read is one method with one type for its answer. Where the two roads
//! differ by the factory's own word, the method says how.

mod https;
#[cfg(test)]
mod tests;
mod tool;

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Utc};
use factory_api::mcp::{Decisions, SessionLines, Sessions};
use mcp::{McpError, SessionsAsk, ToolArgs};
use redact::Secret;

use crate::answers::{Unread, damaged, plain};
use crate::client::Failure;
use crate::pages::{EventsPage, FactoryStatus, LogPart, RunFound, RunsPage};
use crate::record::{Reader, Record, RecordError, Road};
use crate::refusal::Refusal;
use crate::ticket::{Doubt, NoneNamed, TicketRuns};
use crate::time;

/// Why a read gave no answer. Its text is one short line in plain signs and
/// has no key in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// The record names no road, so nothing was asked.
    Record(RecordError),
    /// The pins were last compared with the factory's own at this time, which
    /// is three days ago or more, or lies ahead. Nothing was asked.
    NotCompared(DateTime<Utc>),
    /// The factory disowned the certificate that was trusted, and no person has
    /// said yes to another, or the host has not read with that one yet. Nothing
    /// was asked.
    NoPin,
    /// The file with this reader's key cannot be used. Nothing was asked.
    Key(&'static str),
    /// The road is MCP and this program has no address and key for it.
    NoMcp,
    /// The road is HTTPS, which does not have this.
    OnlyOverMcp(&'static str),
    /// The factory gave no answer over HTTPS.
    Failed(Failure),
    /// It refused the read over HTTPS.
    Refused(Refusal),
    /// It answered, and the answer does not read.
    Unread(Unread),
    /// The marker of an earlier read is not one that the factory takes. The
    /// events are asked for without it.
    Marker,
    /// It answered of another run or of another log than was asked for.
    NotAsked(&'static str),
    /// What it said leaves the last run of the ticket in doubt.
    NotKnown(Doubt),
    /// The read over MCP failed. Its texts are in plain signs, with what looks
    /// like a secret taken out.
    Mcp(McpError),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::Record(e) => write!(f, "{e}"),
            ReadError::NotCompared(at) => write!(
                f,
                "reading stopped: the factory's certificate was last compared at {}, \
                 and that is good for 3 days",
                time::text(*at)
            ),
            ReadError::NoPin => f.write_str(
                "reading stopped: the factory has another certificate than the one that was \
                 trusted. One that the host renewed is read again after the host's next good \
                 pass; to any other a person has to say yes first",
            ),
            ReadError::Key(why) => write!(f, "the key for the factory's reads {why}"),
            ReadError::NoMcp => {
                f.write_str("the factory is read over MCP, and no key for it is here")
            }
            ReadError::OnlyOverMcp(what) => {
                write!(f, "the factory is read over HTTPS, which has no {what}")
            }
            ReadError::Failed(e) => write!(f, "{e}"),
            ReadError::Refused(e) => write!(f, "{e}"),
            ReadError::Unread(e) => write!(f, "{e}"),
            ReadError::Marker => {
                f.write_str("the marker of the last events is not one the factory takes")
            }
            ReadError::NotAsked(what) => write!(f, "the factory answered of another {what}"),
            ReadError::NotKnown(doubt) => {
                write!(f, "the ticket's last run is not known: {doubt}")
            }
            ReadError::Mcp(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for ReadError {}

impl From<RecordError> for ReadError {
    fn from(e: RecordError) -> Self {
        ReadError::Record(e)
    }
}

impl From<Unread> for ReadError {
    fn from(e: Unread) -> Self {
        ReadError::Unread(e)
    }
}

impl From<McpError> for ReadError {
    fn from(e: McpError) -> Self {
        let clean = |text: String| plain(&text);
        ReadError::Mcp(match e {
            McpError::Unavailable(tool) => McpError::Unavailable(clean(tool)),
            McpError::Refused(status) => McpError::Refused(status),
            McpError::Failed(why) => McpError::Failed(clean(why)),
            McpError::Unreadable(why) => McpError::Unreadable(clean(why)),
        })
    }
}

/// One factory as one of industry's readers reads it.
pub struct Factory {
    /// The folder of the records.
    records: PathBuf,
    name: String,
    reader: Reader,
    /// The folder of this program's key files.
    keys: PathBuf,
    /// The MCP server's address and key, where this program has them.
    mcp: Option<(String, Secret)>,
    kept: Mutex<Option<(Record, Arc<Reads>)>>,
}

impl fmt::Debug for Factory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Factory({}, {:?})", self.name, self.reader)
    }
}

impl Factory {
    /// The factory `name`, whose record is in the folder `records`, read as
    /// `reader` with a key from the folder `keys`. `mcp` is the address and the
    /// key of its MCP server, used while the record names that road alone.
    pub fn new(
        records: PathBuf,
        name: &str,
        reader: Reader,
        keys: PathBuf,
        mcp: Option<(String, Secret)>,
    ) -> Factory {
        Factory {
            records,
            name: name.to_owned(),
            reader,
            keys,
            mcp,
            kept: Mutex::new(None),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// The reads by the road that the record names now. They are to be asked
    /// for before each read: a record that changed gives a new client, and one
    /// that cannot be used gives none.
    pub fn reads(&self) -> Result<Arc<Reads>, ReadError> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let before = kept.take();
        let record = Record::read(&self.records, &self.name, Utc::now())?;
        let reads = match (record.road(), before) {
            (_, Some((old, reads))) if old == record => reads,
            (Road::Mcp, _) => {
                let (url, key) = self.mcp.as_ref().ok_or(ReadError::NoMcp)?;
                Arc::new(Reads::over_mcp(url, key)?)
            }
            (Road::Https(road), before) => {
                let before = before.as_ref().map(|(_, reads)| &**reads);
                let before = match before {
                    Some(Reads::Https(https)) => Some(&**https),
                    _ => None,
                };
                let whose = https::Whose {
                    records: self.records.clone(),
                    factory: self.name.clone(),
                    reader: self.reader,
                    keys: self.keys.clone(),
                };
                Arc::new(Reads::Https(Box::new(https::Https::new(
                    whose, road, before,
                )?)))
            }
        };
        *kept = Some((record, Arc::clone(&reads)));
        Ok(reads)
    }
}

/// The events asked for in one page over HTTPS.
const EVENTS: usize = 100;
/// The most that the tool gives in one answer. It is asked for no number, as
/// before, and then gives fewer.
const EVENTS_OF_TOOL: usize = 500;
/// The longest marker that a factory takes.
const MARKER_MOST: usize = 128;

/// Whether `text` can be a marker of the events: letters, digits and dots.
fn is_marker(text: &str) -> bool {
    (1..=MARKER_MOST).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
}

/// The reads of one factory by one road.
#[derive(Debug)]
pub enum Reads {
    /// Its read interface, and nothing else of it.
    Https(Box<https::Https>),
    /// Its MCP server.
    Mcp(Box<tool::Tool>),
}

impl Reads {
    /// The reads of the MCP server at `url` with the key `key`, for a program that has no
    /// record of the factory: a person's own, away from industry's host.
    pub fn over_mcp(url: &str, key: &Secret) -> Result<Reads, ReadError> {
        Ok(Reads::Mcp(Box::new(tool::Tool::new(url, key)?)))
    }

    /// The factory's status.
    ///
    /// - Cycles that the factory could not read are none over HTTPS, and an
    ///   empty list over MCP, which passes for no cycle.
    /// - A fact that is left out is not known on either road, so it is no idle
    ///   factory and no free start. With one of its times missing the answer is
    ///   `stale`, though the tool judges it by the others, and without a
    ///   `stale` it does not read over HTTPS and is stale over MCP.
    /// - Over MCP [`FactoryStatus::answer`] is always there, as today's readers
    ///   have it, who take a fact that is left out for something.
    pub async fn status(&self) -> Result<FactoryStatus, ReadError> {
        match self {
            Reads::Https(https) => https.status().await,
            Reads::Mcp(tool) => tool.status().await,
        }
    }

    /// The events after the marker `after`, or the newest when none. A marker
    /// of one road is good on the other.
    ///
    /// With no dispatcher's log yet the list is empty over HTTPS, and over MCP
    /// it is what the tool makes of it.
    ///
    /// An `after` that cannot be a marker is not sent, and is
    /// [`ReadError::Marker`] as one is that the factory refuses. A page with
    /// more events than were asked for does not read, and neither does one whose
    /// own marker cannot be one: whoever kept that would never read on.
    pub async fn events(&self, after: Option<&str>) -> Result<EventsPage, ReadError> {
        if after.is_some_and(|marker| !is_marker(marker)) {
            return Err(ReadError::Marker);
        }
        let (page, most) = match self {
            Reads::Https(https) => (https.events(after).await?, EVENTS),
            Reads::Mcp(tool) => (tool.events(after).await?, EVENTS_OF_TOOL),
        };
        if page.events.events.len() > most {
            return Err(damaged("events", "there are more than were asked for").into());
        }
        if page.events.cursor().is_some_and(|next| !is_marker(&next)) {
            return Err(damaged("events", "the marker of the next read is not one").into());
        }
        Ok(page)
    }

    /// The dispatcher's last `limit` decisions.
    ///
    /// With no dispatcher's log yet the list is empty over HTTPS, and the
    /// answer is an error over MCP. An answer with more than `limit` does not
    /// read.
    pub async fn decisions(&self, limit: u32) -> Result<Decisions, ReadError> {
        match self {
            Reads::Https(https) => https.decisions(limit).await,
            Reads::Mcp(tool) => tool.decisions(limit).await,
        }
    }

    /// The same whole, as JSON on one line, for a reader that prints it.
    pub async fn decisions_line(&self, limit: u32) -> Result<String, ReadError> {
        match self {
            Reads::Https(https) => https.decisions_line(limit).await,
            Reads::Mcp(tool) => tool.decisions_line(limit).await,
        }
    }

    /// A page of runs, newest first.
    ///
    /// Over HTTPS a run without an `ended` is one with no end on record. It
    /// never says that the run goes on: a running cycle is in the status and
    /// is no run yet.
    pub async fn runs(&self, ask: &SessionsAsk) -> Result<RunsPage<Sessions>, ReadError> {
        match self {
            Reads::Https(https) => https.runs(ask).await,
            Reads::Mcp(tool) => tool.runs(ask).await,
        }
    }

    /// The same, each run kept as the factory gave it. What is said there of
    /// a run without an `ended` holds here.
    pub async fn run_lines(&self, ask: &SessionsAsk) -> Result<RunsPage<SessionLines>, ReadError> {
        match self {
            Reads::Https(https) => https.run_lines(ask).await,
            Reads::Mcp(tool) => tool.run_lines(ask).await,
        }
    }

    /// The newest `limit` runs of `issue` and the cycle at work, with what is known of the
    /// last one. The status is asked first, so a cycle that ends between the two reads is
    /// not missed.
    pub async fn ticket_runs(&self, issue: u64, limit: u32) -> Result<TicketRuns, ReadError> {
        let says = match self {
            Reads::Https(_) => NoneNamed::NoneRuns,
            Reads::Mcp(_) => NoneNamed::OrUnread,
        };
        let status = self.status().await?;
        let ask = SessionsAsk {
            issue: Some(issue),
            limit: Some(limit),
            ..SessionsAsk::default()
        };
        let page = self.run_lines(&ask).await?;
        Ok(TicketRuns::of(issue, &status, says, page, Utc::now())?)
    }

    /// The run `id` in full. An answer of another run is an error.
    pub async fn run(&self, id: &str) -> Result<RunFound, ReadError> {
        match self {
            Reads::Https(https) => https.run(id).await,
            Reads::Mcp(tool) => tool.run(id).await,
        }
    }

    /// `bytes` of the run `id`'s log `file` from `offset`, or from the start
    /// when none. An answer of another log is an error.
    ///
    /// Over HTTPS each part has the size of the whole log and is at most 1 MiB,
    /// and the log is one of seven words. Over MCP the size can be left out
    /// before the log's end, and any word is asked for. A part from another
    /// place than `offset` is an error over HTTPS, but for the few bytes to the
    /// next character that the factory goes on when `offset` is inside one. The
    /// first part starts at 0.
    pub async fn log(
        &self,
        id: &str,
        file: &str,
        offset: Option<u64>,
        bytes: usize,
    ) -> Result<LogPart, ReadError> {
        match self {
            Reads::Https(https) => https.log(id, file, offset, bytes).await,
            Reads::Mcp(tool) => tool.log(id, file, offset, bytes).await,
        }
    }

    /// The size in bytes of the run `id`'s whole log `file`. Over MCP the log
    /// comes with it.
    pub async fn log_size(&self, id: &str, file: &str) -> Result<u64, ReadError> {
        match self {
            Reads::Https(https) => https.log_size(id, file).await,
            Reads::Mcp(tool) => tool.log_size(id, file).await,
        }
    }

    /// Why the last run of `issue` stopped, as JSON on one line, for a reader
    /// that prints it. An answer of another issue is an error over HTTPS.
    pub async fn stop_line(&self, issue: u64) -> Result<String, ReadError> {
        match self {
            Reads::Https(https) => https.stop_line(issue).await,
            Reads::Mcp(tool) => tool.stop_line(issue).await,
        }
    }

    /// The factory's health page, over MCP alone. It is plain HTTP, and it
    /// stands for no read over HTTPS that failed. It is JSON on one line.
    pub async fn health_line(&self) -> Result<String, ReadError> {
        match self {
            Reads::Https(_) => Err(ReadError::OnlyOverMcp("health page")),
            Reads::Mcp(tool) => tool.health_line().await,
        }
    }

    /// A tool called by its name for a person, over MCP alone: its answer as
    /// JSON on one line.
    pub async fn call(&self, tool: &str, args: &ToolArgs) -> Result<String, ReadError> {
        match self {
            Reads::Https(_) => Err(ReadError::OnlyOverMcp("tools to call by name")),
            Reads::Mcp(mcp) => mcp.call(tool, args).await,
        }
    }
}
