//! What the factory's commands print that set a reader up: `tehas
//! read-cert show|make|switch --json` and `tehas read-key make --json`,
//! asked over the command channel. The factory's `api/read-cert-*` and
//! `api/read-key-*` schemas give their forms.

use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer};

use crate::answers::{Body, Unread};
use crate::time;

/// `read-cert show`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct CertShow {
    /// The factory's own time, to compare the reader's with.
    #[serde(deserialize_with = "time::needed")]
    pub now: DateTime<Utc>,
    /// The certificate that is served. None before the first is made.
    pub current: Option<Cert>,
    /// The one a renewal has made and not switched to yet.
    pub next: Option<Cert>,
}

/// `read-cert make`: the certificate it made, or the one that waits already.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct CertMade {
    /// Whether it is served or waits for the switch.
    #[serde(rename = "as")]
    pub place: Place,
    /// Whether the command made it. A waiting one is given again.
    pub new: bool,
    #[serde(flatten)]
    pub cert: Cert,
}

/// Where a certificate stands at the factory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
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
    pub pin: Pin,
}

/// One certificate of the factory's.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Cert {
    pub pin: Pin,
    #[serde(deserialize_with = "time::needed")]
    pub made: DateTime<Utc>,
    /// A reader refuses the certificate from here on.
    #[serde(deserialize_with = "time::needed")]
    pub ends: DateTime<Utc>,
    /// The public certificate, as PEM.
    pub certificate: String,
}

/// The SHA-256 of a certificate's public key, as 64 lower-case hexadecimal
/// digits.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Pin(String);

impl Pin {
    pub fn new(text: &str) -> Option<Self> {
        (text.len() == 64 && hex(text)).then(|| Pin(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Pin {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Pin::new(&String::deserialize(d)?).ok_or_else(|| serde::de::Error::custom("not a pin"))
    }
}

/// `read-key make`. The factory prints the key this once.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct KeyMade {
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
    pub keys: Vec<KeyRow>,
}

/// One key of the list. What the factory cannot read of a key it does not
/// know is none.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct KeyRow {
    pub state: KeyState,
    pub id: Option<String>,
    pub name: Option<String>,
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
    /// The factory refuses it: it has a field or a right the factory does
    /// not know.
    #[serde(other)]
    Unknown,
}

/// `read-key remove`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct KeysRemoved {
    /// The keys taken out: none when the id was not there.
    pub removed: Vec<KeyGone>,
    /// The list could not be read and was put away whole.
    #[serde(default)]
    pub unreadable: bool,
}

/// A key that was taken out. One that could not be read has no id.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct KeyGone {
    pub id: Option<String>,
    pub name: Option<String>,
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

    /// `tehas read-key make --json`.
    pub fn key_made(&self) -> Result<KeyMade, Unread> {
        self.command("read-key make")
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
