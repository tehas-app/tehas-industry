//! The record of one factory: the one road its reads go, and for HTTPS all
//! that a reader needs of it. The host writes it and every program of
//! industry's reads it. It holds no secret: the keys stand in files of their
//! own, and the record names them.
//!
//! The reader is strict, and nothing stands in for a record that it does not
//! take: reading stops.

use std::fmt;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read};
use std::net::SocketAddr;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::commands::{CertPin, KeyId};
use crate::pin::Pinned;
use crate::road::{Choice, Features, LastRead, Recorded, choose};
use crate::writing::{Writing, trusted};
use crate::{shape, time};

/// The version of the record's form.
const VERSION: u32 = 1;
/// More than any record has.
const MOST: u64 = 16 << 10;
/// Every program reads it, the host's own user alone writes it.
const MODE: u32 = 0o644;
/// The bits of a mode that let another user write.
pub(crate) const OTHERS_WRITE: u32 = 0o022;
/// What follows the factory's name in the name of its record.
const ENDING: &str = ".json";
/// What follows the factory's name in the name its host has on the bridge.
const HOST: &str = ".incus";
/// How long a good comparison of the pins with the factory's own is good.
const COMPARED_WITHIN: TimeDelta = TimeDelta::days(3);
/// How far ahead of this program's clock a comparison can lie.
const AHEAD: TimeDelta = TimeDelta::minutes(5);

/// Why a record is not taken. Its text is safe to print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordError {
    /// There is none, or no folder of the records.
    Missing,
    /// One is written for a first time, and there is something in its place.
    Stands,
    /// It is there and could not be read, or is no plain file.
    Unreadable,
    /// Users other than its owner may write it.
    Open,
    /// It, or the folder of the records, belongs to another user than the
    /// host's own.
    NotOurs,
    /// Another writer has it.
    Busy,
    /// It needed no change, and none was made.
    Unchanged,
    /// It is not as the host writes it. The word says what is wrong.
    Damaged(&'static str),
    /// It has what is another factory's. The word says what.
    Mixed(&'static str),
    /// It could not be written.
    NotWritten,
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the record of the factory's reads ")?;
        match self {
            RecordError::Missing => f.write_str("was lost or never written"),
            RecordError::Stands => f.write_str("is there already"),
            RecordError::Unreadable => f.write_str("cannot be read"),
            RecordError::Open => f.write_str("can be written by other users"),
            RecordError::NotOurs => f.write_str("belongs to another user"),
            RecordError::Busy => f.write_str("is being changed by another command"),
            RecordError::Unchanged => f.write_str("needs no change"),
            RecordError::Damaged(what) => write!(f, "is damaged: {what}"),
            RecordError::Mixed(what) => write!(f, "is mixed with another factory's: {what}"),
            RecordError::NotWritten => f.write_str("could not be written"),
        }
    }
}

impl std::error::Error for RecordError {}

/// One factory's record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    factory: String,
    road: Road,
}

/// The one road a factory's reads go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Road {
    /// Its MCP server, as the settings name it.
    Mcp,
    /// Its read interface.
    Https(HttpsRoad),
}

/// What a reader over HTTPS needs of one factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpsRoad {
    /// Where to connect. It can be the same for several factories, when one
    /// forwarder stands before them.
    pub at: SocketAddr,
    /// The certificates that are trusted: one, or two during a change.
    pub pins: Vec<Pinned>,
    pub keys: Keys,
    /// When the pins were last compared with the factory's own and found good.
    pub compared: DateTime<Utc>,
}

/// The keys of a factory's readers, by their ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub watch: KeyId,
    pub console: KeyId,
    pub session: KeyId,
}

/// Which of industry's readers of a factory reads. Each has a key of its own,
/// with the rights it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reader {
    /// The workshop's watch: the status and the events.
    Watch,
    /// The workshop's console of a ticket: the status, the runs, the logs.
    Console,
    /// The session of the factory's own: the status, the events, the runs.
    Session,
}

impl Reader {
    pub const ALL: [Reader; 3] = [Reader::Watch, Reader::Console, Reader::Session];

    pub(crate) fn word(self) -> &'static str {
        match self {
            Reader::Watch => "watch",
            Reader::Console => "console",
            Reader::Session => "session",
        }
    }

    /// The name of the file with this reader's key `id` of `factory`. The id
    /// in it lets a new key be placed beside the old one, and lets the reader
    /// see that the file holds the key the record means.
    pub fn key_file(self, factory: &str, id: &KeyId) -> String {
        format!("{factory}.{}.{}", self.word(), id.as_str())
    }
}

impl Keys {
    pub fn of(&self, reader: Reader) -> &KeyId {
        match reader {
            Reader::Watch => &self.watch,
            Reader::Console => &self.console,
            Reader::Session => &self.session,
        }
    }

    pub(crate) fn set(&mut self, reader: Reader, id: KeyId) {
        match reader {
            Reader::Watch => self.watch = id,
            Reader::Console => self.console = id,
            Reader::Session => self.session = id,
        }
    }

    pub(crate) fn ids(&self) -> [&KeyId; 3] {
        [&self.watch, &self.console, &self.session]
    }
}

impl HttpsRoad {
    /// Whether the last good comparison is less than three days old at `now`.
    /// One that lies ahead is none: it would be good for too long.
    pub fn is_compared(&self, now: DateTime<Utc>) -> bool {
        compared_within(self.compared, now)
    }
}

pub(crate) fn compared_within(compared: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    let age = now - compared;
    age < COMPARED_WITHIN && age >= -AHEAD
}

/// The record's file, as it is written.
#[derive(Serialize, Deserialize)]
struct Form {
    record: u32,
    factory: String,
    road: Word,
    #[serde(
        default,
        deserialize_with = "shape::given",
        skip_serializing_if = "Option::is_none"
    )]
    https: Option<HttpsForm>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Word {
    Mcp,
    Https,
}

#[derive(Serialize, Deserialize)]
struct HttpsForm {
    at: String,
    name: String,
    pins: Vec<PinForm>,
    keys: KeysForm,
    compared: String,
}

#[derive(Serialize, Deserialize)]
struct PinForm {
    pin: String,
    ends: String,
}

/// The names of the keys' files.
#[derive(Serialize, Deserialize)]
struct KeysForm {
    watch: String,
    console: String,
    session: String,
}

/// The name said in the hello, by which a forwarder finds the factory.
pub(crate) fn host_name(factory: &str) -> String {
    format!("{factory}{HOST}")
}

/// Whether `name` can be a factory's: a DNS label, so it goes into a file's
/// name and into the hello as it is.
pub(crate) fn is_factory(name: &str) -> bool {
    let sign = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    (1..=63).contains(&name.len())
        && name.bytes().all(sign)
        && !name.starts_with('-')
        && !name.ends_with('-')
}

impl Record {
    /// Writes the first record of a factory that is being created or taken
    /// over, which says that its reads go by MCP. It is refused where anything
    /// stands in the record's place, sound or not, and where the folder of the
    /// records is not there. So a record that was lost is never made anew by a
    /// pass: a person says that this factory has none yet.
    pub fn first_mcp(held: &Writing, now: DateTime<Utc>) -> Result<(), RecordError> {
        let (folder, factory) = (held.folder(), held.factory());
        let text = Record::mcp(factory).text(now)?;
        // The place is taken by a link, which another file there refuses. A
        // rename would take it from one.
        let whole = folder.join(format!(".{factory}.first.{}", std::process::id()));
        files::write_atomic(&whole, &text, MODE).map_err(|e| match e.kind() {
            ErrorKind::NotFound => RecordError::Missing,
            _ => RecordError::NotWritten,
        })?;
        let taken = std::fs::hard_link(&whole, folder.join(file_name(factory)));
        let _ = std::fs::remove_file(&whole);
        taken.map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => RecordError::Stands,
            _ => RecordError::NotWritten,
        })
    }

    /// Writes that the reads go by MCP again. Only a sound record of HTTPS is
    /// led back, and only by features that were read and lack the word. A sound
    /// record that is not to be led back is [`RecordError::Unchanged`].
    ///
    /// The features are the factory's own answer. So a factory can lead its own
    /// reads back to MCP, and no other's: the specification means it so, for a
    /// factory that went back to a release without the interface.
    pub fn back_to_mcp(
        held: &Writing,
        features: Features,
        now: DateTime<Utc>,
    ) -> Result<(), RecordError> {
        let record = held.record(now);
        if choose(features, Recorded::of(&record), LastRead::Nothing) != Choice::BackToMcp {
            return Err(record.err().unwrap_or(RecordError::Unchanged));
        }
        Record::mcp(held.factory()).put(held, now)
    }

    fn mcp(factory: &str) -> Record {
        Record {
            factory: factory.to_owned(),
            road: Road::Mcp,
        }
    }

    /// The record that `factory`'s reads go over HTTPS, as `road` has it.
    pub fn https(factory: &str, road: HttpsRoad) -> Record {
        Record {
            factory: factory.to_owned(),
            road: Road::Https(road),
        }
    }

    pub fn factory(&self) -> &str {
        &self.factory
    }

    pub fn road(&self) -> &Road {
        &self.road
    }

    /// The record of `factory` in the folder of the records, at `now`, for a
    /// program that reads the factory. In a container the owner of the file is
    /// not known by its number, so it is not looked at.
    pub fn read(folder: &Path, factory: &str, now: DateTime<Utc>) -> Result<Record, RecordError> {
        let record = Record::alone(folder, factory, now, |_| Ok(()))?;
        record.shares_nothing(folder, now)?;
        Ok(record)
    }

    /// The same on the host, where the record must be `owner`'s.
    pub(crate) fn read_of(
        folder: &Path,
        factory: &str,
        now: DateTime<Utc>,
        owner: Option<u32>,
    ) -> Result<Record, RecordError> {
        let record = Record::alone(folder, factory, now, |about| trusted(about, owner))?;
        record.shares_nothing(folder, now)?;
        Ok(record)
    }

    /// Writes a record of HTTPS, whole or not at all. One that
    /// [`Record::read`] would not take is not written. MCP has ways of its own:
    /// [`Record::first_mcp`] and [`Record::back_to_mcp`].
    pub fn write(&self, held: &Writing, now: DateTime<Utc>) -> Result<(), RecordError> {
        match self.road {
            Road::Https(_) => self.put(held, now),
            Road::Mcp => Err(RecordError::NotWritten),
        }
    }

    /// The record as it is written, once it reads.
    fn text(&self, now: DateTime<Utc>) -> Result<Vec<u8>, RecordError> {
        let mut text = serde_json::to_vec_pretty(&self.form()).map_err(|_| NOT_JSON)?;
        text.push(b'\n');
        if Record::parse(&text, &self.factory, now)? != *self {
            return Err(RecordError::Damaged("a time in parts of a second"));
        }
        Ok(text)
    }

    fn put(&self, held: &Writing, now: DateTime<Utc>) -> Result<(), RecordError> {
        if self.factory != held.factory() {
            return Err(RecordError::Mixed("the factory's name"));
        }
        let text = self.text(now)?;
        self.shares_nothing(held.folder(), now)?;
        files::write_atomic(&held.folder().join(file_name(&self.factory)), &text, MODE)
            .map_err(|_| RecordError::NotWritten)
    }

    /// The record of `factory`, not held against the others. `ours` judges its
    /// file.
    fn alone(
        folder: &Path,
        factory: &str,
        now: DateTime<Utc>,
        ours: impl FnOnce(&Metadata) -> Result<(), RecordError>,
    ) -> Result<Record, RecordError> {
        if !is_factory(factory) {
            return Err(RecordError::Damaged("the factory's name"));
        }
        let file = open(&folder.join(file_name(factory)))?;
        let about = file.metadata().map_err(|_| RecordError::Unreadable)?;
        if !about.is_file() {
            return Err(RecordError::Unreadable);
        }
        if about.mode() & OTHERS_WRITE != 0 {
            return Err(RecordError::Open);
        }
        ours(&about)?;
        let mut text = Vec::new();
        file.take(MOST + 1)
            .read_to_end(&mut text)
            .map_err(|_| RecordError::Unreadable)?;
        Record::parse(&text, factory, now)
    }

    fn parse(text: &[u8], factory: &str, now: DateTime<Utc>) -> Result<Record, RecordError> {
        if text.len() as u64 > MOST {
            return Err(RecordError::Damaged("it is too long"));
        }
        let form: Form = serde_json::from_slice(text).map_err(|_| NOT_JSON)?;
        if form.record != VERSION {
            return Err(RecordError::Damaged("its version is not known"));
        }
        if !is_factory(factory) {
            return Err(RecordError::Damaged("the factory's name"));
        }
        if form.factory != factory {
            return Err(RecordError::Mixed("the factory's name"));
        }
        let road = match (form.road, form.https) {
            (Word::Mcp, None) => Road::Mcp,
            (Word::Https, Some(https)) => Road::Https(https.read(factory, now)?),
            (Word::Mcp, Some(_)) => return Err(RecordError::Damaged("it names two roads")),
            (Word::Https, None) => return Err(RecordError::Damaged("its road has no address")),
        };
        let record = Record {
            factory: form.factory,
            road,
        };
        // What reads and is not in the form that the host writes, such as a
        // list in the place of an object or a field with no meaning here, is
        // damage too.
        let given: Value = serde_json::from_slice(text).map_err(|_| NOT_JSON)?;
        match serde_json::to_value(record.form()) {
            Ok(own) if own == given => Ok(record),
            _ => Err(RecordError::Damaged(
                "it is not in the form it is written in",
            )),
        }
    }

    fn form(&self) -> Form {
        let https = match &self.road {
            Road::Mcp => None,
            Road::Https(https) => Some(HttpsForm::of(https, &self.factory)),
        };
        Form {
            record: VERSION,
            factory: self.factory.clone(),
            road: https.as_ref().map_or(Word::Mcp, |_| Word::Https),
            https,
        }
    }

    /// Holds the record against those of the other factories: no two have a
    /// certificate or a key in common. One of theirs that does not read stops
    /// its own factory's reads and not these.
    fn shares_nothing(&self, folder: &Path, now: DateTime<Utc>) -> Result<(), RecordError> {
        let Road::Https(own) = &self.road else {
            return Ok(());
        };
        let entries = std::fs::read_dir(folder).map_err(|_| RecordError::Unreadable)?;
        for entry in entries {
            let name = entry.map_err(|_| RecordError::Unreadable)?.file_name();
            let other = name.to_str().and_then(|n| n.strip_suffix(ENDING));
            let Some(other) = other.filter(|n| *n != self.factory) else {
                continue;
            };
            let Ok(Record {
                road: Road::Https(other),
                ..
            }) = Record::alone(folder, other, now, |_| Ok(()))
            else {
                continue;
            };
            let pins = |road: &HttpsRoad| -> Vec<CertPin> {
                road.pins.iter().map(|p| p.pin().clone()).collect()
            };
            if pins(own).iter().any(|pin| pins(&other).contains(pin)) {
                return Err(RecordError::Mixed("a pin"));
            }
            if own
                .keys
                .ids()
                .iter()
                .any(|id| other.keys.ids().contains(id))
            {
                return Err(RecordError::Mixed("a key"));
            }
        }
        Ok(())
    }
}

const NOT_JSON: RecordError = RecordError::Damaged("it does not read");

fn file_name(factory: &str) -> String {
    format!("{factory}{ENDING}")
}

/// The file at `path` itself: no link is followed, and a pipe holds nobody up.
pub(crate) fn open(path: &Path) -> Result<File, RecordError> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| match e.kind() {
            ErrorKind::NotFound => RecordError::Missing,
            _ => RecordError::Unreadable,
        })
}

impl HttpsForm {
    fn of(road: &HttpsRoad, factory: &str) -> HttpsForm {
        let key = |reader: Reader| reader.key_file(factory, road.keys.of(reader));
        HttpsForm {
            at: road.at.to_string(),
            name: host_name(factory),
            pins: road
                .pins
                .iter()
                .map(|p| PinForm {
                    pin: p.pin().as_str().to_owned(),
                    ends: time::text(p.ends()),
                })
                .collect(),
            keys: KeysForm {
                watch: key(Reader::Watch),
                console: key(Reader::Console),
                session: key(Reader::Session),
            },
            compared: time::text(road.compared),
        }
    }

    fn read(self, factory: &str, now: DateTime<Utc>) -> Result<HttpsRoad, RecordError> {
        let at: SocketAddr = self
            .at
            .parse()
            .map_err(|_| RecordError::Damaged("the address"))?;
        if at.port() == 0 || at.ip().is_unspecified() || at.ip().is_multicast() {
            return Err(RecordError::Damaged("the address"));
        }
        if self.name != host_name(factory) {
            return Err(RecordError::Mixed("the name for the hello"));
        }
        let pins = self
            .pins
            .iter()
            .map(|p| p.read(now))
            .collect::<Result<Vec<_>, _>>()?;
        match pins.as_slice() {
            [one, two] if one.pin() == two.pin() => {
                return Err(RecordError::Damaged("it has one pin twice"));
            }
            [_] | [_, _] => {}
            [] => return Err(RecordError::Damaged("it has no pin")),
            _ => return Err(RecordError::Damaged("it has too many pins")),
        }
        let key = |reader: Reader, name: &str| {
            let (_, id) = name.rsplit_once('.').unwrap_or_default();
            KeyId::new(id)
                .filter(|id| reader.key_file(factory, id) == name)
                .ok_or(RecordError::Mixed("the name of a key's file"))
        };
        let keys = Keys {
            watch: key(Reader::Watch, &self.keys.watch)?,
            console: key(Reader::Console, &self.keys.console)?,
            session: key(Reader::Session, &self.keys.session)?,
        };
        let [watch, console, session] = keys.ids();
        if watch == console || console == session || watch == session {
            return Err(RecordError::Damaged("two readers have one key"));
        }
        let compared =
            time::read(&self.compared).ok_or(RecordError::Damaged("the time of the comparison"))?;
        Ok(HttpsRoad {
            at,
            pins,
            keys,
            compared,
        })
    }
}

impl PinForm {
    fn read(&self, now: DateTime<Utc>) -> Result<Pinned, RecordError> {
        let pin = CertPin::new(&self.pin).ok_or(RecordError::Damaged("a pin"))?;
        let ends = time::read(&self.ends).ok_or(RecordError::Damaged("a pin's end"))?;
        Pinned::kept(pin, ends, now).ok_or(RecordError::Damaged("a pin ends too late"))
    }
}
