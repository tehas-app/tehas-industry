//! What the factory's commands print that set a reader up: `tehas
//! read-cert show|make|switch --json` and `tehas read-key make --json`,
//! asked over the command channel. The factory's `api/read-cert-*` and
//! `api/read-key-*` schemas give their forms.

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};

use crate::answers::{Body, Unread, damaged};
use crate::{shape, time};

/// `read-cert show`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct CertShow {
    /// The factory's own time, to compare the reader's with.
    #[serde(deserialize_with = "time::needed")]
    pub now: DateTime<Utc>,
    /// Whether the time that the factory's server wrote last lets it open
    /// its port.
    #[serde(deserialize_with = "shape::object")]
    pub state: PortState,
    /// The certificate that is served. None before the first is made.
    #[serde(default, deserialize_with = "shape::given_object")]
    pub current: Option<Cert>,
    /// The one a renewal has made and not switched to yet.
    #[serde(default, deserialize_with = "shape::given_object")]
    pub next: Option<Cert>,
}

/// The `state` of `read-cert show`, judged by the factory at the call. It
/// does not say that the server runs.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct PortState {
    #[serde(deserialize_with = "shape::word")]
    pub word: PortWord,
    /// The time that was written last: the server ran until then. None when
    /// there is none or the factory cannot read it.
    #[serde(default, deserialize_with = "time::perhaps")]
    pub written: Option<DateTime<Utc>>,
}

/// What the factory found when it held the written time against its clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortWord {
    Good,
    /// Nothing was written yet, and there is no key and no certificate.
    New,
    /// The written time is more than an hour ago.
    Old,
    /// It is more than five minutes in the future.
    Ahead,
    /// There are keys or a certificate, and no written time that reads.
    Missing,
    /// The factory's clock is not known to be right, so nothing was
    /// compared.
    Clock,
    /// A word of a later release.
    #[serde(other)]
    Unknown,
}

impl PortWord {
    /// Whether the factory keeps the port shut: under every word but the
    /// two that are known to open it.
    pub fn is_shut(self) -> bool {
        !matches!(self, PortWord::Good | PortWord::New)
    }
}

/// `read-cert make`: the certificate it made, or the one that waits already.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct CertMade {
    /// Whether it is served or waits for the switch.
    #[serde(rename = "as", deserialize_with = "shape::word")]
    pub place: Place,
    /// Whether the command made it. A waiting one is given again.
    pub new: bool,
    #[serde(flatten)]
    pub cert: Cert,
}

/// Where a certificate stands at the factory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    Current,
    Next,
}

/// `read-cert switch`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct CertSwitched {
    /// Whether it changed anything: not when the certificate was served
    /// already.
    pub switched: bool,
    /// The certificate that is served now.
    pub pin: CertPin,
}

/// One certificate of the factory's.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Cert {
    pub pin: CertPin,
    #[serde(deserialize_with = "time::needed")]
    pub made: DateTime<Utc>,
    /// The last second it is good: a reader refuses it after.
    #[serde(deserialize_with = "time::needed")]
    pub ends: DateTime<Utc>,
    /// The public certificate, as PEM.
    pub certificate: String,
}

/// The SHA-256 of a certificate's public key, as 64 lower-case hexadecimal
/// digits.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct CertPin(String);

impl CertPin {
    pub fn new(text: &str) -> Option<Self> {
        (text.len() == 64 && hex(text)).then(|| CertPin(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The pin whose hash is `hash`.
    pub(crate) fn of(hash: &[u8; 32]) -> Self {
        CertPin(hash.iter().map(|b| format!("{b:02x}")).collect())
    }

    /// The hash itself.
    pub(crate) fn bytes(&self) -> [u8; 32] {
        let digit = |b: u8| if b > b'9' { b - b'a' + 10 } else { b - b'0' };
        let mut hash = [0; 32];
        for (byte, two) in hash.iter_mut().zip(self.0.as_bytes().as_chunks::<2>().0) {
            *byte = digit(two[0]) << 4 | digit(two[1]);
        }
        hash
    }
}

impl<'de> Deserialize<'de> for CertPin {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        CertPin::new(&String::deserialize(d)?).ok_or_else(|| serde::de::Error::custom("not a pin"))
    }
}

/// `read-key make`. The factory prints the key this once.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct KeyMade {
    /// The id it is listed and removed by: the key's own.
    pub id: KeyId,
    pub key: Key,
    #[serde(deserialize_with = "time::needed")]
    pub made: DateTime<Utc>,
    #[serde(deserialize_with = "time::needed")]
    pub ends: DateTime<Utc>,
}

/// `read-key list`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct KeyList {
    /// In the order they were made, ended ones among them.
    #[serde(deserialize_with = "shape::objects")]
    pub keys: Vec<KeyRow>,
    /// There only when the store of the keys is closed: then no key is made
    /// or removed, whatever the list says.
    #[serde(default, deserialize_with = "shape::given_object")]
    pub closed: Option<Closed>,
    /// There only while the factory's log has a key that was never taken out and that
    /// the store does not hold. It says nothing against the keys that are listed.
    #[serde(default, deserialize_with = "shape::given_object")]
    pub unlisted: Option<Unlisted>,
}

impl KeyList {
    /// The keys that stand in the store: each but those that were taken out before.
    pub fn standing(&self) -> impl Iterator<Item = &KeyRow> {
        self.keys.iter().filter(|k| k.state != KeyState::Removed)
    }
}

/// Why a factory closed its store of keys. It says a step for a person too,
/// which is not read: no text of a factory's is printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Closed {
    #[serde(deserialize_with = "shape::word")]
    pub word: ClosedWord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClosedWord {
    /// The log of who read what is lost.
    LogLost,
    /// A word of a later release. The store is closed under it too.
    #[serde(other)]
    Unknown,
}

/// That an older store of keys, put back, would open a key that is not listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Unlisted {
    #[serde(deserialize_with = "shape::word")]
    pub word: UnlistedWord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UnlistedWord {
    /// There is no store any more.
    ListLost,
    /// The store lacks a key of the log.
    ListShort,
    /// A word of a later release.
    #[serde(other)]
    Unknown,
}

/// One key of the list. What the factory cannot read of a key it does not
/// know is none.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct KeyRow {
    #[serde(deserialize_with = "shape::word")]
    pub state: KeyState,
    #[serde(default, deserialize_with = "shape::given")]
    pub id: Option<KeyId>,
    #[serde(default, deserialize_with = "shape::given")]
    pub name: Option<KeyName>,
    #[serde(default, deserialize_with = "time::perhaps")]
    pub made: Option<DateTime<Utc>>,
    #[serde(default, deserialize_with = "time::perhaps")]
    pub ends: Option<DateTime<Utc>>,
}

/// Whether a key works. A word of a later release reads as
/// [`KeyState::Unknown`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeyState {
    Good,
    Ended,
    /// It was taken out before, and goes from the list with this look at it: there is
    /// nothing left to remove.
    Removed,
    /// Refused while the whole store is closed.
    Closed,
    /// The factory refuses it: it has a field or a right the factory does
    /// not know.
    #[serde(other)]
    Unknown,
}

/// `read-key remove`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct KeysRemoved {
    /// The keys taken out: none when the id was not there.
    #[serde(deserialize_with = "shape::objects")]
    pub removed: Vec<KeyGone>,
    /// The list could not be read and was put away whole.
    #[serde(default)]
    pub unreadable: bool,
}

/// A key that was taken out. One that could not be read has no id.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct KeyGone {
    #[serde(default, deserialize_with = "shape::given")]
    pub id: Option<KeyId>,
    #[serde(default, deserialize_with = "shape::given")]
    pub name: Option<KeyName>,
}

/// The part of a key that is no secret, 8 lower-case hexadecimal digits:
/// what `read-key remove` takes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub struct KeyId(String);

impl KeyId {
    pub fn new(text: &str) -> Option<Self> {
        (text.len() == Key::ID && hex(text)).then(|| KeyId(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for KeyId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        KeyId::new(&String::deserialize(d)?).ok_or_else(|| serde::de::Error::custom("not a key id"))
    }
}

/// The name a key was made under: 1 to 64 lower-case letters, digits, dots,
/// underscores and hyphens.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyName(String);

impl KeyName {
    pub fn new(text: &str) -> Option<Self> {
        let sign = |b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'.' | b'_' | b'-');
        ((1..=64).contains(&text.len()) && text.bytes().all(sign)).then(|| KeyName(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for KeyName {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        KeyName::new(&String::deserialize(d)?)
            .ok_or_else(|| serde::de::Error::custom("not a key name"))
    }
}

/// A key of the read interface, `tehasr_<id>_<secret>`. Its `Debug` shows
/// the id alone.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    const PREFIX: &str = "tehasr_";
    const ID: usize = 8;
    /// 32 bytes in base64url.
    const SECRET: usize = 43;

    pub fn new(text: &str) -> Option<Self> {
        let (id, secret) = text.strip_prefix(Self::PREFIX)?.split_once('_')?;
        let url = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
        (id.len() == Self::ID && hex(id) && secret.len() == Self::SECRET && secret.bytes().all(url))
            .then(|| Key(text.to_owned()))
    }

    /// The part that is no secret: the factory's lists and logs name the
    /// key by it.
    pub fn id(&self) -> &str {
        &self.0[Self::PREFIX.len()..][..Self::ID]
    }

    /// The key whole, to send or to put in its file, never to print.
    pub fn secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Key({})", self.id())
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Key::new(&String::deserialize(d)?).ok_or_else(|| serde::de::Error::custom("not a key"))
    }
}

fn hex(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Body<'_> {
    /// `tehas read-cert show --json`.
    pub fn cert_show(&self) -> Result<CertShow, Unread> {
        self.command("read-cert show")
    }

    /// `tehas read-cert make --json`.
    pub fn cert_made(&self) -> Result<CertMade, Unread> {
        self.command("read-cert make")
    }

    /// `tehas read-cert switch --json`.
    pub fn cert_switched(&self) -> Result<CertSwitched, Unread> {
        self.command("read-cert switch")
    }

    /// `tehas read-key make --json`. One whose id is not the key's own does
    /// not read: the key could not be removed by it.
    pub fn key_made(&self) -> Result<KeyMade, Unread> {
        const ANSWER: &str = "read-key make";
        let made: KeyMade = self.command(ANSWER)?;
        if made.id.as_str() != made.key.id() {
            return Err(damaged(ANSWER, "its id is not the key's own"));
        }
        Ok(made)
    }

    /// `tehas read-key list --json`.
    pub fn key_list(&self) -> Result<KeyList, Unread> {
        self.command("read-key list")
    }

    /// `tehas read-key remove --json`.
    pub fn keys_removed(&self) -> Result<KeysRemoved, Unread> {
        self.command("read-key remove")
    }
}
