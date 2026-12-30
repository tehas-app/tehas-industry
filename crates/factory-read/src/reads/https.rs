//! The reads over HTTPS: a path for each, asked with this reader's key, and
//! the answer's bytes read by [`Body`].

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::Arc;

use bytes::Bytes;
use chrono::Utc;
use factory_api::mcp::{Decisions, SessionLines, Sessions};
use mcp::SessionsAsk;
use redact::Secret;

use super::ReadError;
use crate::answers::{Body, Unread};
use crate::client::{ANSWER_MOST, Ask, Client, Failure, REFUSAL_MOST};
use crate::commands::Key;
use crate::pages::{EventsPage, FactoryStatus, LogPart, RunFound, RunsPage};
use crate::record::{self, HttpsRoad, Reader, Record, Road};
use crate::refusal::{Kind, Refusal};
use crate::writing::{is_private, own_user};

/// The most of a log that the factory gives in one answer.
const PART_MOST: usize = 1 << 20;
/// The factory begins a part at the start of a character, so an offset inside
/// one is moved on by what is left of it: 3 bytes at most.
const CHARACTER_REST: u64 = 3;
/// The status by which a factory says that it does not take the key.
const KEY_REFUSED: u16 = 401;
/// More than a key's file has.
const KEY_MOST: u64 = 1 << 10;

/// Whose reads they are, and where the host writes how they go.
#[derive(Clone, Debug)]
pub(super) struct Whose {
    /// The folder of the records.
    pub(super) records: PathBuf,
    pub(super) factory: String,
    pub(super) reader: Reader,
    /// The folder of this program's key files.
    pub(super) keys: PathBuf,
}

/// One factory's read interface with one reader's key.
#[derive(Debug)]
pub struct Https {
    client: Arc<Client>,
    whose: Whose,
    /// As the record had it when these reads were made.
    road: HttpsRoad,
}

impl Https {
    /// The interface of a factory as `road` has it. `before` are its reads until now:
    /// their client stays where the address and the pins are the same.
    pub(super) fn new(
        whose: Whose,
        road: &HttpsRoad,
        before: Option<&Https>,
    ) -> Result<Https, ReadError> {
        // A new comparison or a new key alone leaves the client: its bound on the log
        // reads under way goes on.
        let is_same = |old: &HttpsRoad| {
            (old.at, &old.pin, &old.waiting) == (road.at, &road.pin, &road.waiting)
        };
        let client = match before.filter(|before| is_same(&before.road)) {
            Some(before) => Arc::clone(&before.client),
            None => {
                // One that waits is not enough: nothing has shown that the
                // factory has its private key.
                if road.pin.is_none() {
                    return Err(ReadError::NoPin);
                }
                let pins = road.pins().map(|p| p.held()).collect();
                let client = Client::new(road.at, &record::host_name(&whose.factory), pins);
                Arc::new(client.map_err(ReadError::Failed)?)
            }
        };
        Ok(Https {
            client,
            whose,
            road: road.clone(),
        })
    }

    #[cfg(test)]
    pub(super) fn client(&self) -> Arc<Client> {
        Arc::clone(&self.client)
    }

    pub(super) async fn status(&self) -> Result<FactoryStatus, ReadError> {
        self.read("/v1/status", Ask::Facts, |b| b.status()).await
    }

    pub(super) async fn events(&self, after: Option<&str>) -> Result<EventsPage, ReadError> {
        let parameters = [
            ("after", after.map(str::to_owned)),
            ("limit", Some(super::EVENTS.to_string())),
        ];
        let path = with("/v1/events", &parameters);
        let read = self.read(&path, Ask::Facts, |b| b.events()).await;
        read.map_err(|e| match e {
            ReadError::Refused(Refusal {
                kind: Kind::BadParameter,
                parameter: Some("after"),
                ..
            }) => ReadError::Marker,
            e => e,
        })
    }

    pub(super) async fn decisions(&self, limit: u32) -> Result<Decisions, ReadError> {
        let within = |b: Body<'_>| b.decisions_within(limit);
        self.read(&decisions(limit), Ask::Facts, within).await
    }

    pub(super) async fn decisions_line(&self, limit: u32) -> Result<String, ReadError> {
        let line = |b: Body<'_>| b.decisions().and_then(|_| b.line());
        self.read(&decisions(limit), Ask::Facts, line).await
    }

    pub(super) async fn runs(&self, ask: &SessionsAsk) -> Result<RunsPage<Sessions>, ReadError> {
        self.read(&runs(ask), Ask::Facts, |b| b.runs()).await
    }

    pub(super) async fn run_lines(
        &self,
        ask: &SessionsAsk,
    ) -> Result<RunsPage<SessionLines>, ReadError> {
        self.read(&runs(ask), Ask::Facts, |b| b.run_lines()).await
    }

    pub(super) async fn run(&self, id: &str) -> Result<RunFound, ReadError> {
        let path = format!("/v1/runs/{}", segment(id)?);
        let found = self.read(&path, Ask::Facts, |b| b.run()).await?;
        if found.id != id {
            return Err(ReadError::NotAsked("run"));
        }
        Ok(found)
    }

    pub(super) async fn log(
        &self,
        id: &str,
        file: &str,
        offset: Option<u64>,
        bytes: usize,
    ) -> Result<LogPart, ReadError> {
        let path = format!("/v1/runs/{}/logs/{}", segment(id)?, segment(file)?);
        let path = with(
            &path,
            &[
                ("offset", offset.map(|o| o.to_string())),
                ("bytes", Some(bytes.min(PART_MOST).to_string())),
            ],
        );
        let part = self.read(&path, Ask::Log, |b| b.log()).await?;
        let asked = offset.unwrap_or(0);
        // The log's start is always the start of a character.
        let rest = if asked == 0 { 0 } else { CHARACTER_REST };
        let there = |at: u64| (asked..=asked.saturating_add(rest)).contains(&at);
        if part.id != id || part.file != file || !part.part.offset.is_some_and(there) {
            return Err(ReadError::NotAsked("log"));
        }
        Ok(part)
    }

    pub(super) async fn log_size(&self, id: &str, file: &str) -> Result<u64, ReadError> {
        let part = self.log(id, file, None, 0).await?.part;
        part.size.ok_or(ReadError::NotAsked("log"))
    }

    pub(super) async fn stop_line(&self, issue: u64) -> Result<String, ReadError> {
        let path = format!("/v1/issues/{issue}/stop");
        let (of, line) = self.read(&path, Ask::Facts, |b| b.stop()).await?;
        if of != issue {
            return Err(ReadError::NotAsked("issue"));
        }
        Ok(line)
    }

    /// The answer at `path`, read by `parse`.
    async fn read<T>(
        &self,
        path: &str,
        ask: Ask,
        parse: impl FnOnce(Body<'_>) -> Result<T, Unread>,
    ) -> Result<T, ReadError> {
        let bytes = match self.asked(path, ask).await {
            // The host may have given the reader another key since its record was looked
            // at: a read keeps its key over its tries, and the old one's file goes too.
            // The other one is asked with once, whatever comes of that.
            Err(e) if is_of_the_key(&e) => match self.with_another_key() {
                Some(now) => now.asked(path, ask).await?,
                None => return Err(e),
            },
            done => done?,
        };
        Ok(parse(Body::new(&bytes, ANSWER_MOST)?)?)
    }

    /// The answer's bytes, asked for with the one key of [`Https::road`].
    async fn asked(&self, path: &str, ask: Ask) -> Result<Bytes, ReadError> {
        if !self.road.is_compared(Utc::now()) {
            return Err(ReadError::NotCompared(self.road.compared));
        }
        let key = self.key()?;
        self.client.read(&key, path, ask).await.map_err(failed)
    }

    /// The reads by the record as it is now, where it is a sound one of HTTPS that names
    /// another key of this reader's than the one that stopped the read. The address and the
    /// pins are of that record too, and none of the old one's.
    fn with_another_key(&self) -> Option<Https> {
        let Whose {
            records,
            factory,
            reader,
            ..
        } = &self.whose;
        let record = Record::read(records, factory, Utc::now()).ok()?;
        match record.road() {
            Road::Https(road) if road.keys.of(*reader) != self.road.keys.of(*reader) => {
                Https::new(self.whose.clone(), road, Some(self)).ok()
            }
            _ => None,
        }
    }

    /// The key, read from its file for each request. One with another id than
    /// the record names is not sent: it is another reader's, or another
    /// factory's.
    fn key(&self) -> Result<Secret, ReadError> {
        let id = self.road.keys.of(self.whose.reader);
        let file = self.whose.reader.key_file(&self.whose.factory, id);
        let file = record::open(&self.whose.keys.join(file))
            .map_err(|_| ReadError::Key("cannot be read"))?;
        let about = file
            .metadata()
            .map_err(|_| ReadError::Key("cannot be read"))?;
        if !is_private(&about, own_user()) {
            return Err(ReadError::Key("is not this program's own, mode 0600"));
        }
        let mut text = String::new();
        file.take(KEY_MOST)
            .read_to_string(&mut text)
            .map_err(|_| ReadError::Key("cannot be read"))?;
        let key = Key::new(text.trim_end()).ok_or(ReadError::Key("is damaged"))?;
        if key.id() != id.as_str() {
            return Err(ReadError::Key("is not the one its record names"));
        }
        Ok(Secret::new(key.secret()))
    }
}

/// Whether the key is what stopped a read: the factory does not take it, or it is not
/// here any more, and then nothing was asked.
fn is_of_the_key(e: &ReadError) -> bool {
    match e {
        ReadError::Refused(refused) => refused.status == KEY_REFUSED,
        ReadError::Key(_) => true,
        _ => false,
    }
}

/// A failure of the client, with what the factory refused read as such.
fn failed(e: Failure) -> ReadError {
    match e {
        Failure::Refused(said) | Failure::Declined(said) => {
            ReadError::Refused(Refusal::read(said.status, &said.body, REFUSAL_MOST))
        }
        e => ReadError::Failed(e),
    }
}

/// `text` as one part of an address: a run's id or a log's word.
fn segment(text: &str) -> Result<&str, ReadError> {
    let sign = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
    if text.is_empty() || !text.bytes().all(sign) {
        let what = Failure::Unusable("the id of the run or the word of the log");
        return Err(ReadError::Failed(what));
    }
    Ok(text)
}

fn decisions(limit: u32) -> String {
    with("/v1/decisions", &[("limit", Some(limit.to_string()))])
}

fn runs(ask: &SessionsAsk) -> String {
    let SessionsAsk {
        issue,
        work_only,
        outcome,
        limit,
        before,
    } = ask;
    with(
        "/v1/runs",
        &[
            ("issue", issue.map(|n| n.to_string())),
            ("kind", work_only.then(|| "work".to_owned())),
            ("outcome", outcome.clone()),
            ("limit", limit.map(|n| n.to_string())),
            ("before", before.clone()),
        ],
    )
}

/// `path` with the parameters that have a value, each sign of theirs that
/// means something in an address written as its number.
fn with(path: &str, parameters: &[(&str, Option<String>)]) -> String {
    let mut whole = path.to_owned();
    for (name, value) in parameters {
        let Some(value) = value else { continue };
        whole.push(if whole.contains('?') { '&' } else { '?' });
        whole.push_str(name);
        whole.push('=');
        for b in value.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
                whole.push(char::from(b));
            } else {
                let _ = write!(whole, "%{b:02X}");
            }
        }
    }
    whole
}
