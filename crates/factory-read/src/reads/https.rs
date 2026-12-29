//! The reads over HTTPS: a path for each, asked with this reader's key, and
//! the answer's bytes read by [`Body`].

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use factory_api::mcp::{Decisions, SessionLines, Sessions};
use mcp::SessionsAsk;
use redact::Secret;

use super::ReadError;
use crate::answers::{Body, Unread};
use crate::client::{ANSWER_MOST, Ask, Client, Failure, REFUSAL_MOST};
use crate::commands::{Key, KeyId};
use crate::pages::{EventsPage, FactoryStatus, LogPart, RunFound, RunsPage};
use crate::record::{self, HttpsRoad, Reader};
use crate::refusal::{Kind, Refusal};
use crate::writing::{is_private, own_user};

/// The most of a log that the factory gives in one answer.
const PART_MOST: usize = 1 << 20;
/// The factory begins a part at the start of a character, so an offset inside
/// one is moved on by what is left of it: 3 bytes at most.
const CHARACTER_REST: u64 = 3;
/// More than a key's file has.
const KEY_MOST: u64 = 1 << 10;

/// One factory's read interface with one reader's key.
#[derive(Debug)]
pub struct Https {
    client: Arc<Client>,
    key: PathBuf,
    id: KeyId,
    compared: DateTime<Utc>,
}

impl Https {
    /// The interface of `factory` as `road` has it. `client` is one of the
    /// same address and pins, when there is one.
    pub(super) fn new(
        factory: &str,
        road: &HttpsRoad,
        reader: Reader,
        keys: &Path,
        client: Option<Arc<Client>>,
    ) -> Result<Https, ReadError> {
        let client = match client {
            Some(client) => client,
            None => {
                // One that waits is not enough: nothing has shown that the
                // factory has its private key.
                if road.pin.is_none() {
                    return Err(ReadError::NoPin);
                }
                let pins = road.pins().map(|p| p.held()).collect();
                let client = Client::new(road.at, &record::host_name(factory), pins);
                Arc::new(client.map_err(ReadError::Failed)?)
            }
        };
        let id = road.keys.of(reader).clone();
        Ok(Https {
            client,
            key: keys.join(reader.key_file(factory, &id)),
            id,
            compared: road.compared,
        })
    }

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
        if !record::compared_within(self.compared, Utc::now()) {
            return Err(ReadError::NotCompared(self.compared));
        }
        let key = self.key()?;
        let bytes = self.client.read(&key, path, ask).await.map_err(failed)?;
        Ok(parse(Body::new(&bytes, ANSWER_MOST)?)?)
    }

    /// The key, read from its file for each request. One with another id than
    /// the record names is not sent: it is another reader's, or another
    /// factory's.
    fn key(&self) -> Result<Secret, ReadError> {
        let file = record::open(&self.key).map_err(|_| ReadError::Key("cannot be read"))?;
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
        if key.id() != self.id.as_str() {
            return Err(ReadError::Key("is not the one its record names"));
        }
        Ok(Secret::new(key.secret()))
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
