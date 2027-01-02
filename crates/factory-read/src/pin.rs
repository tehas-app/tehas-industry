//! A pin of a factory's certificate as industry keeps it: the text and the
//! date that a command of the factory's printed, and the one way from there
//! to the pin that the client holds.

use std::fmt;

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};

use crate::client::Pin;
use crate::commands::{Cert, CertPin};

/// How long after it is taken a pin can be good: the longest certificate the
/// factory makes, and a day for two clocks that differ.
const LONGEST: TimeDelta = TimeDelta::days(365 + 1);
/// A certificate with no more than this left is not taken any more.
pub(crate) const LEAST: TimeDelta = TimeDelta::days(7);

/// A pin and its certificate's end. It is made by [`Pinned::take`] or read
/// from the factory's record, so its end is never beyond [`LONGEST`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinned {
    pin: CertPin,
    ends: DateTime<Utc>,
}

/// Why a certificate's pin is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NotTaken {
    /// It would be good for longer than any certificate of a factory is.
    TooLong,
    /// It has ended, or ends within seven days by this machine's clock.
    EndsSoon,
}

impl fmt::Display for NotTaken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NotTaken::TooLong => "it ends more than 366 days from now",
            NotTaken::EndsSoon => "it ends within 7 days from now",
        })
    }
}

impl std::error::Error for NotTaken {}

impl Pinned {
    /// The pin of `cert`, which a command of the factory's gave at `now`.
    pub fn take(cert: &Cert, now: DateTime<Utc>) -> Result<Pinned, NotTaken> {
        lasts(cert.ends, now)?;
        Pinned::kept(cert.pin.clone(), cert.ends, now).ok_or(NotTaken::TooLong)
    }

    /// The pin of a record read at `now`, or none when it is good for too
    /// long. One that has ended is a pin too: the client says that it ended.
    /// With no `now` that is not judged.
    pub(crate) fn kept(
        pin: CertPin,
        ends: DateTime<Utc>,
        now: impl Into<Option<DateTime<Utc>>>,
    ) -> Option<Pinned> {
        let good = |now| ends - now <= LONGEST;
        now.into().is_none_or(good).then_some(Pinned { pin, ends })
    }

    /// The same pin with the end `ends`, when that is the earlier one: the end
    /// of a pin is never put off.
    pub(crate) fn ending(&self, ends: DateTime<Utc>) -> Pinned {
        Pinned {
            pin: self.pin.clone(),
            ends: self.ends.min(ends),
        }
    }

    pub fn pin(&self) -> &CertPin {
        &self.pin
    }

    /// The last second it is good.
    pub fn ends(&self) -> DateTime<Utc> {
        self.ends
    }

    /// The pin as the client holds it. No other place turns one into the
    /// other.
    pub(crate) fn held(&self) -> Pin {
        Pin {
            spki: self.pin.bytes(),
            ends: self.ends.timestamp(),
        }
    }
}

/// Whether what ends at `ends` is worth taking at `now`: a certificate, or a
/// key, which has the same longest life.
pub(crate) fn lasts(ends: DateTime<Utc>, now: DateTime<Utc>) -> Result<(), NotTaken> {
    match ends - now {
        left if left <= LEAST => Err(NotTaken::EndsSoon),
        left if left > LONGEST => Err(NotTaken::TooLong),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The client's pin has the text's own bytes and the last second.
    #[test]
    fn a_pin_becomes_the_clients_own() {
        let text = "00ff10a9".repeat(8);
        let ends = DateTime::from_timestamp(1_798_600_001, 0).unwrap();
        let pin = CertPin::new(&text).unwrap();
        let held = Pinned::kept(pin, ends, ends).unwrap().held();
        assert_eq!(held.spki, [0x00, 0xff, 0x10, 0xa9].repeat(8)[..]);
        assert_eq!(held.ends, 1_798_600_001);
    }
}
