//! The record of one factory: the one road its reads go, and for HTTPS all
//! that a reader needs of it. The host writes it and every program of
//! industry's reads it. It holds no secret: the keys stand in files of their
//! own, and the record names them.
//!
//! The reader is strict, and nothing stands in for a record that it does not
//! take: reading stops.

use std::ffi::OsStr;
use std::fmt;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read};
use std::net::SocketAddr;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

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
/// The record in the folder of its factory ([`Record::folder`]).
const RECORD: &str = "record.json";
/// What the last pass over the factory saw, beside its record.
pub(crate) const NOTES: &str = "notes.json";
/// Says that a way back of industry led the reads from HTTPS to MCP. It goes
/// once they go over HTTPS again.
const LED_BACK: &str = "led-back";
/// Says that a step began to make keys and has not ended, or that one of its keys
/// may still land. It is a first step to HTTPS, whose record says MCP all that time,
/// or a renewal.
const FIRST_STEP: &str = "first-step";
/// How long after the make of a key began the key may still land, though nobody waits
/// for it any more: a minute for the make, and time for a machine that is slow.
const LANDS_WITHIN: TimeDelta = TimeDelta::minutes(10);
/// The longest that a key is good, and a day for clocks that differ.
const KEY_LIFE: TimeDelta = TimeDelta::days(91);
/// The lock under which all of it is written.
pub(crate) const LOCK: &str = "lock";
/// What follows the factory's name in the name its host has on the bridge.
const HOST: &str = ".incus";
/// How long a good comparison of the pins with the factory's own is good.
const COMPARED_WITHIN: TimeDelta = TimeDelta::days(3);
/// How far ahead of this program's clock a comparison can lie.
const AHEAD: TimeDelta = TimeDelta::minutes(5);

/// Why a record is not taken. Its text is safe to print.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// The record of `factory` has, or was to have, a pin or a key that the
    /// record of `other` has. The word says which.
    Shared {
        what: &'static str,
        factory: String,
        other: String,
    },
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
            RecordError::Shared {
                what,
                factory,
                other,
            } => write!(f, "of {factory} has {what} in common with that of {other}"),
            RecordError::NotWritten => f.write_str("could not be written"),
        }
    }
}

impl std::error::Error for RecordError {}

/// What the writer of a factory's first record knows of its keys. The place is empty for a
/// new factory and for one whose record was lost, and only the writer can tell them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Before {
    /// This host never had a key made there.
    NoKey,
    /// The record that was here may have named keys.
    MayHaveKeys,
}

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
    /// The certificate that is trusted: a good read at the factory's port showed
    /// it with its private key. None when the factory disowned the one there
    /// was. Then nothing is read, whatever waits, until a person said yes to
    /// another and the host has read with it.
    pub pin: Option<Pinned>,
    /// The one that was not shown yet: a renewal of the factory's made it, or a
    /// person said yes to it. A reader takes it beside the trusted one, so that
    /// no read fails when the factory switches to it, and never alone. It is the factory's word alone: it holds the pin for
    /// nobody, and any other factory can be given the same one.
    pub waiting: Option<Pinned>,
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

    /// The factory, the reader and the key's id in a name that
    /// [`Reader::key_file`] gives, or none for any other name.
    pub fn of_key_file(file: &str) -> Option<(&str, Reader, KeyId)> {
        let (factory, rest) = file.split_once('.')?;
        let (word, id) = rest.split_once('.')?;
        let reader = Reader::ALL.into_iter().find(|r| r.word() == word)?;
        is_factory(factory).then_some((factory, reader, KeyId::new(id)?))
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
    /// The certificates of the record: none, one, or two during a change. With
    /// no trusted one among them a reader takes none.
    pub fn pins(&self) -> impl Iterator<Item = &Pinned> {
        self.pin.iter().chain(&self.waiting)
    }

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
    #[serde(
        default,
        deserialize_with = "shape::given",
        skip_serializing_if = "Option::is_none"
    )]
    pin: Option<PinForm>,
    #[serde(
        default,
        deserialize_with = "shape::given",
        skip_serializing_if = "Option::is_none"
    )]
    waiting: Option<PinForm>,
    /// Said when there is neither, so that a record which lost its pins is not
    /// taken for one whose factory disowned them.
    #[serde(
        default,
        deserialize_with = "shape::given",
        skip_serializing_if = "Option::is_none"
    )]
    stopped: Option<Stopped>,
    keys: KeysForm,
    compared: String,
}

/// Why nothing is read by a sound record.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Stopped {
    #[serde(rename = "no pin")]
    NoPin,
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
    /// pass: a person says that this factory has none yet, and `before` what may be left
    /// at it.
    pub fn first_mcp(
        held: &Writing,
        before: Before,
        now: DateTime<Utc>,
    ) -> Result<(), RecordError> {
        let folder = held.own();
        let record = Record::mcp(held.factory());
        let text = record.text(now)?;
        // Nobody else writes one while `held` lasts.
        if std::fs::symlink_metadata(folder.join(RECORD)).is_ok() {
            return Err(RecordError::Stands);
        }
        if before == Before::MayHaveKeys {
            record.names_what_goes(held, &Err(RecordError::Missing))?;
        }
        // The place is taken by a link, which another file there refuses. A
        // rename would take it from one.
        let whole = folder.join(format!(".first.{}", std::process::id()));
        files::write_atomic(&whole, &text, MODE).map_err(|e| match e.kind() {
            ErrorKind::NotFound => RecordError::Missing,
            _ => RecordError::NotWritten,
        })?;
        let taken = std::fs::hard_link(&whole, folder.join(RECORD));
        let _ = std::fs::remove_file(&whole);
        taken.map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => RecordError::Stands,
            _ => RecordError::NotWritten,
        })?;
        sync(folder)
    }

    /// The folder of `factory` in `records`: its record, the notes and the
    /// lock. A program that is to see one factory alone is shown this folder,
    /// and not the record: that is replaced by a rename, so a mount of the file
    /// would show the old one for ever.
    pub fn folder(records: &Path, factory: &str) -> PathBuf {
        records.join(factory)
    }

    /// The record's own file, for a person who is told to move it away.
    pub fn file(records: &Path, factory: &str) -> PathBuf {
        Record::folder(records, factory).join(RECORD)
    }

    /// The factories that have a record in `records`, sound or not.
    pub fn all(records: &Path) -> std::io::Result<Vec<String>> {
        let entries = match std::fs::read_dir(records) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut names = Vec::new();
        for entry in entries {
            let name = entry?.file_name();
            let Some(name) = name.to_str().filter(|name| is_factory(name)) else {
                continue;
            };
            let record = Record::folder(records, name).join(RECORD);
            match std::fs::symlink_metadata(record) {
                Ok(_) => names.push(name.to_owned()),
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        names.sort();
        Ok(names)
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

    /// Leads the reads back to MCP because industry itself goes back to a release
    /// that knows no record, by a person's command: whatever the features say.
    /// Two records that have something in common are led back too. A damaged
    /// record is not touched. Whether it was one of HTTPS. That it was stays
    /// known after it ([`Record::was_led_back`]), and is written first: a run
    /// that was cut off names the factory too.
    pub fn leave(held: &Writing, now: DateTime<Utc>) -> Result<bool, RecordError> {
        match held.unshared(now)?.road() {
            Road::Mcp => Ok(false),
            Road::Https(_) => {
                files::write_atomic(&held.own().join(LED_BACK), b"", MODE)
                    .map_err(|_| RecordError::NotWritten)?;
                Record::mcp(held.factory()).put(held, now).map(|()| true)
            }
        }
    }

    /// Whether [`Record::leave`] led the reads of `factory` to MCP and nobody
    /// has said yes to HTTPS since.
    pub fn was_led_back(records: &Path, factory: &str, now: DateTime<Utc>) -> bool {
        let is_mcp = |record: Record| record.road == Road::Mcp;
        Record::folder(records, factory).join(LED_BACK).exists()
            && Record::read(records, factory, now).is_ok_and(is_mcp)
    }

    /// Writes the word that a first step to HTTPS or a renewal is about to make a key,
    /// on the disk before it returns, with the time of now. So whoever takes the interface out knows of keys
    /// that a cut step left at the factory, which nothing else names.
    pub fn first_step(held: &Writing) -> Result<(), RecordError> {
        files::write_atomic(&held.own().join(FIRST_STEP), b"", MODE)
            .map_err(|_| RecordError::NotWritten)?;
        sync(held.own())
    }

    /// Writes the word for a key that is at the factory already and was not removed: no
    /// more of them can land, so it is as old as that takes.
    pub fn key_left(held: &Writing) -> Result<(), RecordError> {
        Record::first_step(held)?;
        let word = OpenOptions::new()
            .write(true)
            .open(held.own().join(FIRST_STEP))
            .map_err(|_| RecordError::NotWritten)?;
        // And a minute: who asks for its age has the time in whole seconds.
        let lands = LANDS_WITHIN + TimeDelta::minutes(1);
        let lands = std::time::Duration::from_secs(lands.num_seconds().unsigned_abs());
        // One that stays young costs a wait, and names the key all the same.
        let _ = word.set_modified(std::time::SystemTime::now() - lands);
        Ok(())
    }

    /// The word away again: the step ended with a record, or cleared all that it
    /// had made, and no key can land after that. One that stays costs a question at
    /// the factory later.
    pub fn first_step_ended(held: &Writing) {
        let _ = std::fs::remove_file(held.own().join(FIRST_STEP));
    }

    /// Whether a first step to HTTPS or a renewal was cut off, or is at work now, by
    /// that word.
    pub fn has_first_step(records: &Path, factory: &str) -> bool {
        Record::folder(records, factory).join(FIRST_STEP).exists()
    }

    /// Whether a key of such a step may still land at the factory, whatever was removed
    /// there: the word is that young. One of a time that lies ahead is young too.
    pub fn may_land(records: &Path, factory: &str, now: DateTime<Utc>) -> bool {
        let word = Record::folder(records, factory).join(FIRST_STEP);
        let written = std::fs::metadata(word).and_then(|about| about.modified());
        written.is_ok_and(|at| now - DateTime::<Utc>::from(at) < LANDS_WITHIN)
    }

    /// Whether every key of such a step has ended by itself: the word is older than the
    /// longest life of a key.
    pub fn has_outlived_keys(records: &Path, factory: &str, now: DateTime<Utc>) -> bool {
        let word = Record::folder(records, factory).join(FIRST_STEP);
        let written = std::fs::metadata(word).and_then(|about| about.modified());
        written.is_ok_and(|at| now - DateTime::<Utc>::from(at) > KEY_LIFE)
    }

    /// Whether `factory` may have a key of this host's by what the host kept of
    /// it: its record is not a sound one of MCP, or a pass, a way back or a first
    /// step that was cut off left its word.
    pub fn may_have_keys(records: &Path, factory: &str, now: DateTime<Utc>) -> bool {
        let folder = Record::folder(records, factory);
        let is_mcp = Record::read(records, factory, now).is_ok_and(|r| r.road == Road::Mcp);
        !is_mcp
            || [NOTES, LED_BACK, FIRST_STEP]
                .iter()
                .any(|name| folder.join(name).exists())
    }

    /// Removes what is kept of a factory that is no more: its record first, then
    /// all else in its folder, what a cut write staged too, and the lock last.
    /// Whoever takes a new lock there from then on has the folder. What is not
    /// there is removed.
    pub fn remove(held: Writing) -> Result<(), RecordError> {
        let folder = held.own();
        let gone = |name: &OsStr| match std::fs::remove_file(folder.join(name)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(RecordError::NotWritten),
            _ => Ok(()),
        };
        gone(RECORD.as_ref())?;
        for entry in std::fs::read_dir(folder).map_err(|_| RecordError::NotWritten)? {
            let name = entry.map_err(|_| RecordError::NotWritten)?.file_name();
            if name != LOCK {
                gone(&name)?;
            }
        }
        gone(LOCK.as_ref())?;
        match std::fs::remove_dir(folder) {
            Err(e) if e.kind() != ErrorKind::DirectoryNotEmpty => {
                return Err(RecordError::NotWritten);
            }
            _ => {}
        }
        sync(held.folder())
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
        let record = Record::alone(folder, factory, Some(now), |_| Ok(()))?;
        record.shares_nothing(folder, None)?;
        Ok(record)
    }

    /// The same on the host, where the record must be `owner`'s.
    pub(crate) fn read_of(
        folder: &Path,
        factory: &str,
        now: DateTime<Utc>,
        owner: Option<u32>,
    ) -> Result<Record, RecordError> {
        let record = Record::unshared(folder, factory, now, owner)?;
        record.shares_nothing(folder, None)?;
        Ok(record)
    }

    /// The same, not held against the other records: for a person's command
    /// that puts something else in the place of what two of them have.
    pub(crate) fn unshared(
        folder: &Path,
        factory: &str,
        now: DateTime<Utc>,
        owner: Option<u32>,
    ) -> Result<Record, RecordError> {
        Record::alone(folder, factory, Some(now), |about| trusted(about, owner))
    }

    /// Writes a record of HTTPS, whole or not at all. One that
    /// [`Record::read`] would not take is not written, but what this factory's
    /// record had in common with another before may stay in it. MCP has ways of
    /// its own: [`Record::first_mcp`] and [`Record::back_to_mcp`].
    pub fn write(&self, held: &Writing, now: DateTime<Utc>) -> Result<(), RecordError> {
        match self.road {
            Road::Https(_) => self.put(held, now)?,
            Road::Mcp => return Err(RecordError::NotWritten),
        }
        // Left behind it says nothing: the record is one of HTTPS.
        let _ = std::fs::remove_file(held.own().join(LED_BACK));
        Ok(())
    }

    /// The record as it is written, once it reads.
    fn text(&self, now: DateTime<Utc>) -> Result<Vec<u8>, RecordError> {
        let mut text = serde_json::to_vec_pretty(&self.form()).map_err(|_| NOT_JSON)?;
        text.push(b'\n');
        if Record::parse(&text, &self.factory, Some(now))? != *self {
            return Err(RecordError::Damaged("a time in parts of a second"));
        }
        Ok(text)
    }

    fn put(&self, held: &Writing, now: DateTime<Utc>) -> Result<(), RecordError> {
        if self.factory != held.factory() {
            return Err(RecordError::Mixed("the factory's name"));
        }
        let text = self.text(now)?;
        let folder = held.folder();
        let before = Record::alone(folder, &self.factory, None, |_| Ok(()));
        self.shares_nothing(folder, before.as_ref().ok())?;
        self.names_what_goes(held, &before)?;
        files::write_atomic(&held.own().join(RECORD), &text, MODE)
            .map_err(|_| RecordError::NotWritten)?;
        sync(held.own())
    }

    /// Writes the word for the keys that `before`, the record in whose place this one
    /// comes, named and this one does not. One that was lost or does not read may have
    /// named any. Each record is written after this, so nobody has to remember the word
    /// beside it. One that is there already stays as old as it is.
    fn names_what_goes(
        &self,
        held: &Writing,
        before: &Result<Record, RecordError>,
    ) -> Result<(), RecordError> {
        let ids = |road: &Road| match road {
            Road::Mcp => Vec::new(),
            Road::Https(road) => road.keys.ids().map(KeyId::clone).to_vec(),
        };
        let own = ids(&self.road);
        let goes = match before {
            Ok(before) => ids(&before.road).iter().any(|id| !own.contains(id)),
            Err(_) => true,
        };
        match goes && !Record::has_first_step(held.folder(), held.factory()) {
            true => Record::key_left(held),
            false => Ok(()),
        }
    }

    /// The record of `factory`, not held against the others. `ours` judges its
    /// file. With no `now` its dates are not judged.
    fn alone(
        folder: &Path,
        factory: &str,
        now: Option<DateTime<Utc>>,
        ours: impl FnOnce(&Metadata) -> Result<(), RecordError>,
    ) -> Result<Record, RecordError> {
        if !is_factory(factory) {
            return Err(RecordError::Damaged("the factory's name"));
        }
        let file = open(&Record::folder(folder, factory).join(RECORD))?;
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

    fn parse(
        text: &[u8],
        factory: &str,
        now: Option<DateTime<Utc>>,
    ) -> Result<Record, RecordError> {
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
    /// trusted certificate or a key in common. What `before` had already is let
    /// be, so that a record which is not sound can be made so step by step.
    ///
    /// A waiting certificate counts on neither side. A damaged record stops its
    /// own factory's reads and not these. The dates of the others are not
    /// judged, so no clock hides what they have.
    fn shares_nothing(&self, folder: &Path, before: Option<&Record>) -> Result<(), RecordError> {
        let Road::Https(own) = &self.road else {
            return Ok(());
        };
        let before = before.and_then(|b| match &b.road {
            Road::Https(road) => Some(road),
            Road::Mcp => None,
        });
        let shared = |what, other: &str| {
            Err(RecordError::Shared {
                what,
                factory: self.factory.clone(),
                other: other.to_owned(),
            })
        };
        let trusts = |road: &HttpsRoad, pin: &CertPin| {
            let trusted = road.pin.as_ref();
            trusted.is_some_and(|p| p.pin() == pin)
        };
        others(folder, &self.factory, |name, other| {
            let pin = own.pin.as_ref().map(Pinned::pin);
            let pin = pin.filter(|pin| !before.is_some_and(|b| trusts(b, pin)));
            if pin.is_some_and(|pin| trusts(other, pin)) {
                return shared("a pin", name);
            }
            let had = |id: &KeyId| before.is_some_and(|b| b.keys.ids().contains(&id));
            let mut new = own.keys.ids().into_iter().filter(|id| !had(id));
            if new.any(|id| other.keys.ids().contains(&id)) {
                return shared("a key", name);
            }
            Ok(())
        })
    }
}

/// Shows `look` the road of each other factory's sound record of HTTPS in
/// `folder`, its dates not judged.
fn others(
    folder: &Path,
    factory: &str,
    mut look: impl FnMut(&str, &HttpsRoad) -> Result<(), RecordError>,
) -> Result<(), RecordError> {
    let entries = std::fs::read_dir(folder).map_err(|_| RecordError::Unreadable)?;
    for entry in entries {
        let name = entry.map_err(|_| RecordError::Unreadable)?.file_name();
        let Some(name) = name.to_str().filter(|n| *n != factory) else {
            continue;
        };
        if let Ok(record) = Record::alone(folder, name, None, |_| Ok(()))
            && let Road::Https(road) = record.road()
        {
            look(name, road)?;
        }
    }
    Ok(())
}

/// The other factory in whose record `pin` is the trusted one.
pub(crate) fn trusted_elsewhere(
    folder: &Path,
    factory: &str,
    pin: &CertPin,
) -> Result<Option<String>, RecordError> {
    let mut found = None;
    others(folder, factory, |name, road| {
        if road.pin.as_ref().is_some_and(|p| p.pin() == pin) {
            found = Some(name.to_owned());
        }
        Ok(())
    })?;
    Ok(found)
}

/// Writes the names in `folder` to the disk. Only then does a file that was
/// renamed into it stay there when the power goes, and what the record does not
/// name any more can be removed at the factory.
pub(crate) fn sync(folder: &Path) -> Result<(), RecordError> {
    let folder = File::open(folder).map_err(|_| RecordError::NotWritten)?;
    folder.sync_all().map_err(|_| RecordError::NotWritten)
}

const NOT_JSON: RecordError = RecordError::Damaged("it does not read");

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
            pin: road.pin.as_ref().map(PinForm::of),
            waiting: road.waiting.as_ref().map(PinForm::of),
            stopped: road.pins().next().is_none().then_some(Stopped::NoPin),
            keys: KeysForm {
                watch: key(Reader::Watch),
                console: key(Reader::Console),
                session: key(Reader::Session),
            },
            compared: time::text(road.compared),
        }
    }

    fn read(self, factory: &str, now: Option<DateTime<Utc>>) -> Result<HttpsRoad, RecordError> {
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
        let read = |pin: Option<PinForm>| pin.map(|p| p.read(now)).transpose();
        let (pin, waiting) = (read(self.pin)?, read(self.waiting)?);
        match (&pin, &waiting, self.stopped) {
            (Some(one), Some(two), None) if one.pin() == two.pin() => {
                return Err(RecordError::Damaged("it has one pin twice"));
            }
            (None, None, Some(Stopped::NoPin)) => {}
            (None, None, None) => return Err(RecordError::Damaged("it has no pin")),
            (_, _, None) => {}
            (_, _, Some(_)) => return Err(RecordError::Damaged("it has a pin and none")),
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
            pin,
            waiting,
            keys,
            compared,
        })
    }
}

impl PinForm {
    fn of(pin: &Pinned) -> PinForm {
        PinForm {
            pin: pin.pin().as_str().to_owned(),
            ends: time::text(pin.ends()),
        }
    }

    fn read(&self, now: Option<DateTime<Utc>>) -> Result<Pinned, RecordError> {
        let pin = CertPin::new(&self.pin).ok_or(RecordError::Damaged("a pin"))?;
        let ends = time::read(&self.ends).ok_or(RecordError::Damaged("a pin's end"))?;
        Pinned::kept(pin, ends, now).ok_or(RecordError::Damaged("a pin ends too late"))
    }
}
