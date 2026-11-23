//! Industry's events (docs/specs/2026-11-23-industry-events.md): the facts
//! industry learns from its polls of the factory API, named in the ports'
//! words, typed, and raised through a small in-process dispatcher.
//!
//! The design is tehas's (its `docs/specs/2026-11-22-events.md`), copied, not
//! depended on: the seam with tehas stays the factory API and the vendored
//! files. The words are the spec's:
//!
//! - **event**: a fact, recorded once, named and typed;
//! - **notify event**: the `after` side, raised after the fact, nothing waits;
//! - **gate**: the `before` side, where the act waits for an answer. Industry
//!   raises none;
//! - **payload**: the event's typed data, one type per name;
//! - **envelope**: `api`, `event`, `when`, `key`, `at`, the payload as `data`,
//!   and `source`, the factory's name, which industry sets;
//! - **key**: the event's identity within its name, made from the fact, its
//!   parts joined with `@`;
//! - **witness**: the read that shows the fact after it happened;
//! - **listener**: a function registered for one name, or for every name,
//!   with a priority;
//! - **stop**: a listener's answer that the later listeners are not called;
//! - **cycle id**: `<blueprint>-<attempt>`, such as `12-3`;
//! - **end**: the closed word a cycle ended with.
//!
//! Each event's name is written as a string here and nowhere else
//! (`event-names` in architecture.toml). Code names [`Name::CycleEnded`].

mod dispatch;
mod payloads;
pub mod witness;

pub use dispatch::{Builder, Dispatcher, Fault, Heard, LOG, Raised};
pub use payloads::{
    CycleEnded, CycleId, CycleParked, CycleStarted, End, How, LimitChanged, QuestionAsked,
    QuestionChoice, QuestionKind, Stop,
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The events' contract version, the envelope's `api`.
pub const API: u32 = 1;

/// A moment, written at the JSON edge as an RFC 3339 string in whole seconds
/// and UTC ([`rfc3339`]).
pub type At = DateTime<Utc>;

/// An event's name, `<subject>.<what-happened>`. A name this copy does not
/// know reads as [`Name::Unknown`], is never raised and never written.
#[non_exhaustive]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Name {
    CycleStarted,
    CycleParked,
    QuestionAsked,
    CycleEnded,
    LimitChanged,
    Unknown,
}

impl Name {
    /// Every name industry knows, in the order of the spec's list.
    pub const ALL: [Name; 5] = [
        Name::CycleStarted,
        Name::CycleParked,
        Name::QuestionAsked,
        Name::CycleEnded,
        Name::LimitChanged,
    ];

    /// "cycle.started" and so on: the one place each string is written.
    pub fn as_str(self) -> &'static str {
        match self {
            Name::CycleStarted => "cycle.started",
            Name::CycleParked => "cycle.parked",
            Name::QuestionAsked => "question.asked",
            Name::CycleEnded => "cycle.ended",
            Name::LimitChanged => "factory.limit-changed",
            Name::Unknown => "unknown",
        }
    }

    /// The name `word` spells, or [`Name::Unknown`].
    pub fn from_word(word: &str) -> Name {
        Name::ALL
            .into_iter()
            .find(|n| n.as_str() == word)
            .unwrap_or(Name::Unknown)
    }

    /// Whether the point has a `before` side. None has in 2.0.
    pub fn gate(self) -> bool {
        false
    }
}

impl Serialize for Name {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Name::Unknown => Err(serde::ser::Error::custom(
                "an unknown event is never written",
            )),
            n => s.serialize_str(n.as_str()),
        }
    }
}

impl<'de> Deserialize<'de> for Name {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Name::from_word(&String::deserialize(d)?))
    }
}

/// The side of a point: after the fact (a notify event) or before the act
/// (a gate). Exhaustive.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    After,
    Before,
}

/// The longest key, in characters.
const KEY_MAX: usize = 200;

/// An event's identity within its name: no white space, at most 200
/// characters. The payload makes it from the fact, so industry and a reader
/// that builds the event from a witness make the same key.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize)]
#[serde(transparent)]
pub struct Key(String);

impl Key {
    /// `text` as a key, or none when it is empty, too long or holds white
    /// space.
    pub fn new(text: &str) -> Option<Key> {
        (!text.is_empty()
            && text.chars().count() <= KEY_MAX
            && !text.chars().any(char::is_whitespace))
        .then(|| Key(text.to_owned()))
    }

    /// The parts joined with `@`, which no part can hold.
    pub fn join(parts: &[&str]) -> Option<Key> {
        if parts.iter().any(|p| p.contains('@')) {
            return None;
        }
        Key::new(&parts.join("@"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Key::new(&text).ok_or_else(|| serde::de::Error::custom("not an event key"))
    }
}

/// The longest factory name a source takes.
const SOURCE_MAX: usize = 64;

/// The name of the factory an event is from: lower-case letters, digits and
/// `-`, at most 64 characters. Industry sets it on every envelope it raises,
/// since it raises the events of many factories.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize)]
#[serde(transparent)]
pub struct Source(String);

impl Source {
    pub fn new(name: &str) -> Option<Source> {
        (!name.is_empty()
            && name.len() <= SOURCE_MAX
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        .then(|| Source(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Source {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Source::new(&text).ok_or_else(|| serde::de::Error::custom("not a factory name"))
    }
}

/// A typed payload. The key is the payload's to make, from the fact.
pub trait Payload: Serialize + Clone + Into<Event> + 'static {
    const NAME: Name;
    fn key(&self) -> Key;
    fn at(&self) -> At;
    /// The payload `e` holds, when it is this name's.
    fn peek(e: &Event) -> Option<&Self>;
}

/// One variant per name, the payload as `data`.
#[non_exhaustive]
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Event {
    CycleStarted(CycleStarted),
    CycleParked(CycleParked),
    QuestionAsked(QuestionAsked),
    CycleEnded(CycleEnded),
    LimitChanged(LimitChanged),
    /// A name this copy does not know. Read, never raised, never written.
    Unknown,
}

// Written as `event` and `data`, the name from `Name::as_str`.
impl Serialize for Event {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Event", 2)?;
        st.serialize_field("event", &self.name())?;
        match self {
            Event::CycleStarted(p) => st.serialize_field("data", p)?,
            Event::CycleParked(p) => st.serialize_field("data", p)?,
            Event::QuestionAsked(p) => st.serialize_field("data", p)?,
            Event::CycleEnded(p) => st.serialize_field("data", p)?,
            Event::LimitChanged(p) => st.serialize_field("data", p)?,
            Event::Unknown => {}
        }
        st.end()
    }
}

// A known name reads its payload, and a payload that does not read is
// refused; a name this copy does not know reads as `Unknown`, whatever its
// data.
impl<'de> Deserialize<'de> for Event {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // The names again, as serde reads them; the envelope tests read one
        // of each back, so the two lists cannot part.
        #[derive(Deserialize)]
        #[serde(tag = "event", content = "data")]
        enum Known {
            #[serde(rename = "cycle.started")]
            CycleStarted(CycleStarted),
            #[serde(rename = "cycle.parked")]
            CycleParked(CycleParked),
            #[serde(rename = "question.asked")]
            QuestionAsked(QuestionAsked),
            #[serde(rename = "cycle.ended")]
            CycleEnded(CycleEnded),
            #[serde(rename = "factory.limit-changed")]
            LimitChanged(LimitChanged),
        }
        #[derive(Deserialize)]
        struct Other {
            event: Name,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Read {
            Known(Known),
            Other(Other),
        }
        match Read::deserialize(d)? {
            Read::Known(Known::CycleStarted(p)) => Ok(Event::CycleStarted(p)),
            Read::Known(Known::CycleParked(p)) => Ok(Event::CycleParked(p)),
            Read::Known(Known::QuestionAsked(p)) => Ok(Event::QuestionAsked(p)),
            Read::Known(Known::CycleEnded(p)) => Ok(Event::CycleEnded(p)),
            Read::Known(Known::LimitChanged(p)) => Ok(Event::LimitChanged(p)),
            Read::Other(Other {
                event: Name::Unknown,
            }) => Ok(Event::Unknown),
            Read::Other(Other { event }) => Err(serde::de::Error::custom(format!(
                "the data of {} does not read",
                event.as_str()
            ))),
        }
    }
}

impl Event {
    pub fn name(&self) -> Name {
        match self {
            Event::CycleStarted(_) => Name::CycleStarted,
            Event::CycleParked(_) => Name::CycleParked,
            Event::QuestionAsked(_) => Name::QuestionAsked,
            Event::CycleEnded(_) => Name::CycleEnded,
            Event::LimitChanged(_) => Name::LimitChanged,
            Event::Unknown => Name::Unknown,
        }
    }

    /// The key and the time of the fact; none for an unknown event.
    fn key_at(&self) -> Option<(Key, At)> {
        fn of<P: Payload>(p: &P) -> Option<(Key, At)> {
            Some((p.key(), p.at()))
        }
        match self {
            Event::CycleStarted(p) => of(p),
            Event::CycleParked(p) => of(p),
            Event::QuestionAsked(p) => of(p),
            Event::CycleEnded(p) => of(p),
            Event::LimitChanged(p) => of(p),
            Event::Unknown => None,
        }
    }
}

/// The JSON form of an event, as a listener, the log and a page read it.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Envelope {
    pub api: u32,
    /// The factory the event is from. Industry sets it; a reader that relays
    /// the envelope keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub when: When,
    pub key: Key,
    /// When the fact happened, never when it was raised.
    #[serde(with = "rfc3339")]
    pub at: At,
    #[serde(flatten)]
    pub event: Event,
}

impl Envelope {
    /// The notify envelope of `p`, its key and time from the payload, with no
    /// source.
    pub fn new<P: Payload>(p: P) -> Self {
        Envelope {
            api: API,
            source: None,
            when: When::After,
            key: p.key(),
            at: p.at(),
            event: p.into(),
        }
    }

    /// The notify envelope of `event`; none for an unknown one.
    pub fn of(event: Event) -> Option<Self> {
        let (key, at) = event.key_at()?;
        Some(Envelope {
            api: API,
            source: None,
            when: When::After,
            key,
            at,
            event,
        })
    }

    /// The same envelope from `source`.
    #[must_use]
    pub fn from(self, source: Source) -> Self {
        Envelope {
            source: Some(source),
            ..self
        }
    }

    /// The event's identity as a stream of many factories writes it,
    /// `<source> <name> <key>` (tehas's events spec, "The front end"): a key
    /// is unique only within its name and its factory. None without a
    /// source, and for an unknown event.
    pub fn id(&self) -> Option<String> {
        let source = self.source.as_ref()?;
        let name = self.event.name();
        (name != Name::Unknown).then(|| {
            format!(
                "{} {} {}",
                source.as_str(),
                name.as_str(),
                self.key.as_str()
            )
        })
    }

    /// One line for the log: the factory, the name, the key and the time of
    /// the fact.
    pub fn line(&self) -> String {
        let name = self.event.name().as_str();
        let at = rfc3339::text(&self.at);
        match &self.source {
            Some(s) => format!("{}: event {name} {} at {at}", s.as_str(), self.key.as_str()),
            None => format!("event {name} {} at {at}", self.key.as_str()),
        }
    }
}

/// A time as the factory API and the events write it: RFC 3339, whole
/// seconds, UTC, `2026-11-22T13:20:00Z`. No clock.
pub mod rfc3339 {
    use super::At;
    use serde::{Deserialize, Deserializer, Serializer};

    /// `at` as the string the events write.
    pub fn text(at: &At) -> String {
        at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }

    /// `text` as a time, only when it is written as [`text`] writes one: a
    /// fraction or an offset is refused.
    pub fn parse(text: &str) -> Option<At> {
        let at = chrono::DateTime::parse_from_rfc3339(text)
            .ok()?
            .with_timezone(&chrono::Utc);
        (self::text(&at) == text).then_some(at)
    }

    pub fn serialize<S: Serializer>(at: &At, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&text(at))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<At, D::Error> {
        let t = String::deserialize(d)?;
        parse(&t).ok_or_else(|| serde::de::Error::custom("not a whole-second UTC time"))
    }

    /// The same for a time that may be left out.
    pub(crate) mod option {
        use super::At;
        use serde::{Deserialize, Deserializer, Serializer};

        // serde's `with` hands an `Option` field to these by reference.
        #[allow(clippy::ref_option)]
        pub fn serialize<S: Serializer>(at: &Option<At>, s: S) -> Result<S::Ok, S::Error> {
            match at {
                Some(at) => super::serialize(at, s),
                None => s.serialize_none(),
            }
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<At>, D::Error> {
            match Option::<String>::deserialize(d)? {
                Some(t) => super::parse(&t)
                    .map(Some)
                    .ok_or_else(|| serde::de::Error::custom("not a whole-second UTC time")),
                None => Ok(None),
            }
        }
    }
}
