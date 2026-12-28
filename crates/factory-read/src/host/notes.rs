//! What the doctor may ask of a factory's reads, and the notes that the pass
//! leaves for it. Nothing here asks a factory, and nothing is decided by the
//! notes: they are what the last pass saw.

use std::io::Read;
use std::path::Path;

use chrono::{DateTime, Utc};
use factory_api::factory::Backend;
use serde::{Deserialize, Serialize, Serializer};

use super::{Fault, Host, KeyPlace};
use crate::commands::KeyId;
use crate::pin::Pinned;
use crate::record::{self, Keys, Reader, Record, RecordError, Road};
use crate::time;
use crate::writing::{Writing, own_user, trusted};

/// The version of the notes' form.
const VERSION: u32 = 1;
/// More than any notes have.
const MOST: u64 = 16 << 10;
/// The host's own user alone reads them.
const MODE: u32 = 0o600;

/// What is known of one factory's reads without asking it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// The road its record names, or why there is none.
    pub road: Result<Road, RecordError>,
    /// The time by which the rest is judged.
    pub now: DateTime<Utc>,
    /// Whether the last good comparison still lets the readers read. None when
    /// the road is not HTTPS.
    pub is_compared: Option<bool>,
    /// The readers' keys that the record names.
    pub keys: Vec<KeyFacts>,
    /// The last pass or person's command. None when there was none, or its
    /// notes cannot be read.
    pub last: Option<LastPass>,
}

impl Facts {
    /// When the record last agreed with the factory.
    pub fn compared(&self) -> Option<DateTime<Utc>> {
        match &self.road {
            Ok(Road::Https(road)) => Some(road.compared),
            _ => None,
        }
    }

    /// The pins of the record with their ends, the trusted one before the
    /// waiting one. None on a road of HTTPS says that the factory disowned the
    /// one there was: nothing is read until a person says yes to another. With
    /// [`HttpsRoad::pin`](record::HttpsRoad::pin) none and one that waits, it is
    /// read once a pass has read with that one.
    pub fn pins(&self) -> Vec<&Pinned> {
        match &self.road {
            Ok(Road::Https(road)) => road.pins().collect(),
            _ => Vec::new(),
        }
    }
}

/// One reader's key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyFacts {
    pub reader: Reader,
    pub id: KeyId,
    /// When it ends, by the last pass that heard it.
    pub ends: Option<DateTime<Utc>>,
}

/// How the last pass or person's command ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LastPass {
    pub at: DateTime<Utc>,
    /// None is a pass in which all was good.
    pub faults: Vec<Fault>,
}

/// The ends of the readers' keys that one pass heard.
#[derive(Clone, Copy, Default)]
pub(super) struct KeyEnds([Option<DateTime<Utc>>; Reader::ALL.len()]);

impl KeyEnds {
    pub(super) fn set(&mut self, reader: Reader, ends: DateTime<Utc>) {
        self.0[reader as usize] = Some(ends);
    }
}

/// The notes' file.
#[derive(Serialize, Deserialize)]
struct Form {
    notes: u32,
    #[serde(serialize_with = "written", deserialize_with = "time::needed")]
    at: DateTime<Utc>,
    faults: Vec<Fault>,
    keys: Vec<KeyForm>,
}

#[derive(Clone, Serialize, Deserialize)]
struct KeyForm {
    id: KeyId,
    #[serde(serialize_with = "written", deserialize_with = "time::needed")]
    ends: DateTime<Utc>,
}

fn written<S: Serializer>(at: &DateTime<Utc>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&time::text(*at))
}

/// Notes what a pass over the factory of `held` saw at `at`. The ends that it
/// did not hear stay as they were. Notes that cannot be written are none: the
/// pass is as good without them.
pub(super) fn write(
    held: &Writing,
    at: DateTime<Utc>,
    faults: &[Fault],
    keys: &Keys,
    ends: KeyEnds,
) {
    let before = read(held).map(|form| form.keys).unwrap_or_default();
    let keys = Reader::ALL.into_iter().filter_map(|reader| {
        let id = keys.of(reader);
        let old = || before.iter().find(|k| k.id == *id).map(|k| k.ends);
        let ends = ends.0[reader as usize].or_else(old)?;
        Some(KeyForm {
            id: id.clone(),
            ends,
        })
    });
    let kept = |f: &&Fault| !matches!(f, Fault::Record(_) | Fault::NotHttps | Fault::NotMcp);
    let form = Form {
        notes: VERSION,
        at,
        faults: faults.iter().filter(kept).cloned().collect(),
        keys: keys.collect(),
    };
    if let Ok(text) = serde_json::to_vec_pretty(&form) {
        let file = held.folder().join(record::notes_name(held.factory()));
        let _ = files::write_atomic(&file, &text, MODE);
    }
}

fn read(held: &Writing) -> Option<Form> {
    read_at(held.folder(), held.factory(), held.owner())
}

fn read_at(folder: &Path, factory: &str, owner: Option<u32>) -> Option<Form> {
    let file = record::open(&folder.join(record::notes_name(factory))).ok()?;
    let about = file.metadata().ok()?;
    if !about.is_file() || trusted(&about, owner).is_err() {
        return None;
    }
    let mut text = Vec::new();
    file.take(MOST).read_to_end(&mut text).ok()?;
    let form: Form = serde_json::from_slice(&text).ok()?;
    (form.notes == VERSION).then_some(form)
}

impl<B: Backend + Sync, P: KeyPlace + Sync> Host<'_, B, P> {
    /// [`facts`], by this host's clock.
    pub fn facts(&self, factory: &str) -> Facts {
        facts_at(&self.records, factory, self.now(), self.owner)
    }
}

/// What is known of the reads of `factory`, from the host's own files: its record
/// in the folder `records`, and the notes beside it. No factory is asked and
/// nothing is waited for.
pub fn facts(records: &Path, factory: &str) -> Facts {
    facts_at(records, factory, Utc::now(), own_user())
}

fn facts_at(records: &Path, factory: &str, now: DateTime<Utc>, owner: Option<u32>) -> Facts {
    let record = Record::read_of(records, factory, now, owner);
    let road = record.map(|r| r.road().clone());
    // A name that is no factory's goes into no path.
    let notes = record::is_factory(factory)
        .then(|| read_at(records, factory, owner))
        .flatten();
    let (is_compared, keys) = match &road {
        Ok(Road::Https(road)) => (Some(road.is_compared(now)), Some(road.keys.clone())),
        _ => (None, None),
    };
    let ends = |id: &KeyId| {
        let mut keys = notes.iter().flat_map(|form| &form.keys);
        keys.find(|k| k.id == *id).map(|k| k.ends)
    };
    let keys = Reader::ALL.into_iter().filter_map(|reader| {
        let id = keys.as_ref()?.of(reader).clone();
        let ends = ends(&id);
        Some(KeyFacts { reader, id, ends })
    });
    Facts {
        keys: keys.collect(),
        now,
        is_compared,
        last: notes.map(|form| LastPass {
            at: form.at,
            faults: form.faults,
        }),
        road,
    }
}
