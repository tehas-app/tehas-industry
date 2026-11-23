//! The payloads, in the shape of tehas's events spec ("Payloads"). Field
//! names are camelCase; a field with no value is left out, never null, and
//! so is a `false` the witness leaves out. `blueprint` is the number the
//! factory API calls `issue`; every other value is the witness's, copied.
//!
//! A field the factory API does not print yet at industry's vendored pin is
//! an `Option` that industry leaves out: `cycle`, `how` and `by` of a start,
//! `end`, `recorded`, `signalled` and `change` of an end, `end` and `change`
//! of a park, `set` of a limit. tehas's T11 build prints them; the industry
//! events spec lists each.

use std::fmt;
use std::num::NonZeroU32;

use factory_api::KnownLimitState;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{At, Event, Key, Name, Payload, rfc3339};

/// `<blueprint>-<attempt>`, the identity of one cycle within one store:
/// `12-3`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct CycleId {
    pub blueprint: u64,
    pub attempt: NonZeroU32,
}

impl fmt::Display for CycleId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.blueprint, self.attempt)
    }
}

impl CycleId {
    /// `12-3` as a cycle id: two whole numbers from 1, joined with `-`.
    pub fn parse(text: &str) -> Option<CycleId> {
        let (b, a) = text.split_once('-')?;
        let digits =
            |s: &str| !s.is_empty() && s.len() <= 9 && s.bytes().all(|c| c.is_ascii_digit());
        if !digits(b) || !digits(a) || b.starts_with('0') || a.starts_with('0') {
            return None;
        }
        Some(CycleId {
            blueprint: b.parse().ok()?,
            attempt: a.parse().ok()?,
        })
    }
}

impl Serialize for CycleId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for CycleId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        CycleId::parse(&text).ok_or_else(|| serde::de::Error::custom("not a cycle id"))
    }
}

/// The closed set of ends. Exhaustive: a new word is a major change.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Offered,
    Merged,
    Handoff,
    Parked,
    Failed,
    Refused,
    Stopped,
}

/// The ends that stop for a person.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stop {
    Handoff,
    Parked,
    Failed,
    Refused,
}

/// What started a cycle, in 2.0's words. May grow: a word this copy does not
/// know is `Unknown`. factory-api reads 1.x's words (`label`, `fixer`) into
/// these; the payload writes only these.
#[non_exhaustive]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum How {
    Approved,
    Refresh,
    RetryTick,
    OutageRetry,
    Millwright,
    Host,
    Reply,
    Answer,
    Hand,
    #[serde(other)]
    Unknown,
}

impl From<factory_api::How> for How {
    fn from(h: factory_api::How) -> How {
        use factory_api::How as F;
        match h {
            F::Approved => How::Approved,
            F::Refresh => How::Refresh,
            F::RetryTick => How::RetryTick,
            F::OutageRetry => How::OutageRetry,
            F::Millwright => How::Millwright,
            F::Host => How::Host,
            F::Reply => How::Reply,
            F::Answer => How::Answer,
            F::Hand => How::Hand,
            _ => How::Unknown,
        }
    }
}

/// What kind of question: a park's or a planning session's.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QuestionKind {
    Park,
    Plan,
}

/// One choice a question offers, in the words `tehas answer` takes.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct QuestionChoice {
    pub choice: String,
    pub label: String,
}

/// The key of a cycle's events. The cycle id once the factory prints one;
/// until then the issue and the start time, as tehas's spec says a reader
/// keys a cycle on an older factory.
fn cycle_key(cycle: Option<CycleId>, blueprint: u64, started: &At) -> Key {
    let text = match cycle {
        Some(c) => c.to_string(),
        None => format!("{blueprint}@{}", rfc3339::text(started)),
    };
    // Digits, `-`, `@` and an RFC 3339 time: never white space, never long.
    Key(text)
}

/// `cycle.started`: a cycle began.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleStarted {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<CycleId>,
    pub blueprint: u64,
    #[serde(with = "rfc3339")]
    pub started: At,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<How>,
    /// Left out for a cycle run by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// `cycle.ended`: a cycle's history line was written.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleEnded {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<CycleId>,
    pub blueprint: u64,
    #[serde(with = "rfc3339")]
    pub started: At,
    #[serde(with = "rfc3339")]
    pub ended: At,
    /// A line written later than `ended`.
    #[serde(
        default,
        with = "rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub recorded: Option<At>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<End>,
    /// History's `outcome`, the store's status word.
    pub outcome: String,
    /// History's `status`, the exit status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u8>,
    pub parked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signalled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<u64>,
}

/// `cycle.parked`: a cycle's history line says it parked.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleParked {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<CycleId>,
    pub blueprint: u64,
    /// The start's time: with the blueprint, the key until the cycle id.
    #[serde(with = "rfc3339")]
    pub started: At,
    /// The end's time.
    #[serde(with = "rfc3339")]
    pub at: At,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<Stop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub park_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_cause: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub provider: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<NonZeroU32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<u64>,
}

/// `question.asked`: a question was recorded. Industry raises none until
/// the factory lists every question by its store's number (tehas T11).
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionAsked {
    /// The store's number, `tehas question`'s `id`.
    pub question: u64,
    pub kind: QuestionKind,
    pub blueprint: u64,
    /// A park's question only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<CycleId>,
    #[serde(with = "rfc3339")]
    pub asked_at: At,
    pub choices: Vec<QuestionChoice>,
}

/// `factory.limit-changed`: the limit a factory holds is another one. The
/// fields are `tehas limit --json`'s without `api`.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LimitChanged {
    /// When the limit was written; left out with no limit, and until the
    /// factory prints it.
    #[serde(
        default,
        with = "rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub set: Option<At>,
    /// factory-api's known states, which write tehas's words.
    pub state: KnownLimitState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycles: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<bool>,
    #[serde(
        default,
        with = "rfc3339::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub until: Option<At>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// When industry learned of the change, the key and `at` while the
    /// factory prints no `set`: the time of the poll that saw it, or of the
    /// `tehas limit set` industry ran. Not part of `data`.
    #[serde(skip)]
    pub seen: Option<At>,
}

impl LimitChanged {
    /// The time the event is keyed on: `set`, or when industry saw it.
    fn when(&self) -> Option<At> {
        self.set.or(self.seen)
    }
}

impl Payload for CycleStarted {
    const NAME: Name = Name::CycleStarted;
    fn key(&self) -> Key {
        cycle_key(self.cycle, self.blueprint, &self.started)
    }
    fn at(&self) -> At {
        self.started
    }
    fn peek(e: &Event) -> Option<&Self> {
        match e {
            Event::CycleStarted(p) => Some(p),
            _ => None,
        }
    }
}

impl Payload for CycleEnded {
    const NAME: Name = Name::CycleEnded;
    fn key(&self) -> Key {
        cycle_key(self.cycle, self.blueprint, &self.started)
    }
    fn at(&self) -> At {
        self.ended
    }
    fn peek(e: &Event) -> Option<&Self> {
        match e {
            Event::CycleEnded(p) => Some(p),
            _ => None,
        }
    }
}

impl Payload for CycleParked {
    const NAME: Name = Name::CycleParked;
    fn key(&self) -> Key {
        cycle_key(self.cycle, self.blueprint, &self.started)
    }
    fn at(&self) -> At {
        self.at
    }
    fn peek(e: &Event) -> Option<&Self> {
        match e {
            Event::CycleParked(p) => Some(p),
            _ => None,
        }
    }
}

impl Payload for QuestionAsked {
    const NAME: Name = Name::QuestionAsked;
    fn key(&self) -> Key {
        Key(self.question.to_string())
    }
    fn at(&self) -> At {
        self.asked_at
    }
    fn peek(e: &Event) -> Option<&Self> {
        match e {
            Event::QuestionAsked(p) => Some(p),
            _ => None,
        }
    }
}

impl Payload for LimitChanged {
    const NAME: Name = Name::LimitChanged;
    fn key(&self) -> Key {
        Key(self.when().map_or_else(String::new, |t| rfc3339::text(&t)))
    }
    fn at(&self) -> At {
        self.when().unwrap_or_default()
    }
    fn peek(e: &Event) -> Option<&Self> {
        match e {
            Event::LimitChanged(p) => Some(p),
            _ => None,
        }
    }
}

macro_rules! into_event {
    ($($t:ident),*) => {$(
        impl From<$t> for Event {
            fn from(p: $t) -> Event {
                Event::$t(p)
            }
        }
    )*};
}

into_event!(
    CycleStarted,
    CycleParked,
    QuestionAsked,
    CycleEnded,
    LimitChanged
);
