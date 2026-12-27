//! What the factory's commands print that set a reader up: `tehas
//! read-cert show|make|switch --json` and `tehas read-key make --json`,
//! asked over the command channel.
//!
//! NOT SETTLED: these forms are what the factory's side has said of them.
//! They were not read in its code, and no sample of its own exists. Every
//! field name of these answers stands in this file alone. The name
//! `certificate` for the text and the meaning of `new` are assumed. `list`
//! and `remove` have no type here until their forms are known.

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

/// `read-cert make`: what `show` gives, and beside it which certificate the
/// command gave.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct CertMade {
    #[serde(flatten)]
    pub show: CertShow,
    pub pin: Pin,
    /// Whether the command made it. A waiting one is given again.
    pub new: bool,
}

/// `read-cert switch`: what `show` gives, and whether it changed anything.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct CertSwitched {
    #[serde(flatten)]
    pub show: CertShow,
    pub switched: bool,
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
    pub ends: DateTime<Utc>,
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
}
