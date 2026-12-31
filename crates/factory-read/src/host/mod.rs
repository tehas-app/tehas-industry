//! What the host does for the reads of its factories over HTTPS: it compares
//! the record of each with the factory's own word, renews the certificate and
//! the readers' keys, and carries a person's answers to the factory.
//!
//! A factory is asked in two ways, and both must agree with its record: by its
//! commands over the command channel, and by one read of its status at its
//! port. No failure here leads a reader to another road, and a certificate
//! that the record does not know is taken in two ways alone: a renewal that
//! was due made it, or a person said yes to it by its pin.
//!
//! What a factory says holds for itself alone. A new pin, of a renewal or by a
//! person's yes, waits in its record until its port has shown the certificate
//! with its private key, and until then it keeps nobody else from having that
//! pin. Beside a trusted pin the readers take the one of a renewal too, and with
//! no trusted one they stop. A certificate that
//! the factory has no more leaves the record at once, and when none is left the
//! readers stop. No list is kept of those that left: a factory under somebody's
//! control can bring an old one back by a renewal, as it could give away the
//! private key of each new one. That lasts as long as the control does.
//!
//! Each change of a record is made under the one lock of that factory
//! ([`Writing`]) and in an order that can be cut off anywhere: at each point
//! the readers have a pin and a key that work, and the next pass clears what
//! was left. After a person's yes they have none until the first good read,
//! which the next pass makes when the command was cut off.

mod channel;
mod first;
mod mark;
mod notes;
mod pass;
mod person;
mod place;
mod probe;
#[cfg(test)]
mod tests;

use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, TimeDelta, Utc};
use factory_api::factory::Backend;
use redact::Secret;
use serde::{Deserialize, Serialize};

use crate::commands::{CertPin, CertShow, ClosedWord, KeyId, Place, PortWord, UnlistedWord};
use crate::pin::{NotTaken, Pinned};
use crate::record::{Reader, Record, RecordError};
use crate::writing::{Writing, own_user};
use channel::Channel;

pub use channel::{Command, REMOVAL, REMOVALS, TIME as COMMAND_TIME, Unasked, remove_keys};
pub use first::First;
pub use mark::Mark;
pub use notes::{Facts, KeyFacts, LastPass, facts};
pub use pass::TIME as PASS_TIME;
pub use person::{Answer, Offer, Opening, Port, Stood};
pub use place::{KeyPlace, PlaceFault, STAGED};
pub use probe::{ProbeFault, takes};

/// How far a factory's clock and the host's may be apart.
const CLOCKS_APART: TimeDelta = TimeDelta::minutes(5);

/// A factory of the settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asked<'a> {
    pub name: &'a str,
    /// Its repository, `owner/name`, which its status must name.
    pub repo: &'a str,
    /// Where the host itself reaches the factory's read port, when that is
    /// not the address in the record: what forwards the workshop's connections
    /// takes none of the host's.
    pub at: Option<SocketAddr>,
}

/// What was wrong with one factory. It holds pins, ids and times, and no word
/// that a factory wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Fault {
    /// Its record cannot be used or was not written. It is in no notes: whoever
    /// asks reads the record itself.
    #[serde(skip)]
    Record(RecordError),
    /// The record says MCP, and this was asked of one over HTTPS.
    #[serde(skip)]
    NotHttps,
    /// The record says HTTPS already, and this is the first step to it.
    #[serde(skip)]
    NotMcp,
    /// Its command gave no answer. Nothing was changed.
    Unasked(Unasked),
    /// Its clock and the host's are more than five minutes apart, by this many
    /// seconds: more than none when the factory's is ahead.
    ClocksApart(i64),
    /// It has no certificate.
    NoCertificate,
    /// It names a certificate that the record does not know, as the one that
    /// is served or as the one that waits. It was not taken.
    StrangePin { pin: CertPin, place: Place },
    /// `factory` gave the pin for its own that the record of `other` trusts. It
    /// was not taken, by a person's yes either, or left the record of `factory`.
    OthersPin {
        pin: CertPin,
        factory: String,
        other: String,
    },
    /// It keeps its port shut, and this is why.
    PortShut(PortWord),
    /// The read of its status failed.
    Probe(ProbeFault),
    /// A certificate that it made for a renewal is not fit to be taken.
    CertNotTaken(NotTaken),
    /// A key that it made is not fit to be taken.
    KeyNotTaken(Reader, NotTaken),
    /// It does not have the reader's key any more. Somebody removed it, and
    /// only a person's command gives the reader another.
    KeyGone(Reader),
    /// It has the key and does not know all of it, so it refuses it.
    KeyUnknown(Reader),
    /// It says of the reader's key that it ends later than any key does. That
    /// is not believed.
    KeyEnd(Reader),
    /// It was to remove a key of the reader's that it had listed, and says that
    /// it removed none.
    KeyNotRemoved(Reader),
    /// The command that removes a key of the reader's gave no answer, so the key may
    /// be good there still. It is named until the factory's list shows it gone.
    KeyMayStay(Reader, Unasked),
    /// It closed its store of keys. None was made or removed, and no
    /// certificate either.
    StoreClosed(ClosedWord),
    /// Its log has a key that its store of keys does not hold, and that nobody took
    /// out. It confirms no state until that is.
    Unlisted(UnlistedWord),
    /// This certificate waits there and is to be served before its port may open: there
    /// is no other, or no key to renew it for.
    CertWaits(CertPin),
    /// It serves none, and something keeps it from making a first one: by its contract that
    /// is one that waits there and is broken.
    CertBroken,
    /// The file with the reader's key cannot be used.
    KeyFile(Reader, PlaceFault),
    /// One of its answers does not fit the others.
    Contradicts,
    /// The certificate that a person said yes to is not the one it serves, or
    /// its port stands otherwise than the person was told.
    Changed,
    /// All of it together took too long and was cut off.
    TooLong,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Record(e) => write!(f, "{e}"),
            Fault::NotHttps => f.write_str("the factory is not read over HTTPS"),
            Fault::NotMcp => f.write_str("the factory is read over HTTPS already"),
            Fault::Unasked(why) => write!(f, "the factory's command {why}"),
            Fault::ClocksApart(seconds) => write!(
                f,
                "the factory's clock is {} seconds {} this host's",
                seconds.unsigned_abs(),
                if *seconds < 0 { "behind" } else { "ahead of" }
            ),
            Fault::NoCertificate => f.write_str("the factory has no certificate"),
            Fault::StrangePin { pin, place } => write!(
                f,
                "the factory's {} certificate is not one of its record and was not taken: \
                 its pin is {}",
                match place {
                    Place::Current => "served",
                    Place::Next => "waiting",
                },
                pin.as_str()
            ),
            Fault::OthersPin {
                pin,
                factory,
                other,
            } => write!(
                f,
                "{factory} gave the certificate of {other} for its own, and it was not taken: \
                 its pin is {}",
                pin.as_str()
            ),
            Fault::PortShut(word) => write!(
                f,
                "the factory keeps its read port shut: {}",
                match word {
                    PortWord::Old => "it stood for more than an hour",
                    PortWord::Ahead => "the time it wrote last lies ahead",
                    PortWord::Missing => "the time it wrote last is missing",
                    PortWord::Clock => "its clock is not known to be right",
                    PortWord::Good | PortWord::New | PortWord::Unknown => {
                        "for a reason that is not known here"
                    }
                }
            ),
            Fault::Probe(why) => write!(f, "the factory was not read: {why}"),
            Fault::CertNotTaken(why) => write!(f, "the new certificate was not taken: {why}"),
            Fault::KeyNotTaken(reader, why) => {
                write!(f, "the new key {} was not taken: {why}", reader.word())
            }
            Fault::KeyGone(reader) => write!(
                f,
                "the factory does not have the key {} any more",
                reader.word()
            ),
            Fault::KeyUnknown(reader) => write!(
                f,
                "the factory does not know all of the key {} and refuses it",
                reader.word()
            ),
            Fault::KeyEnd(reader) => write!(
                f,
                "the factory says that the key {} ends later than any key does",
                reader.word()
            ),
            Fault::KeyNotRemoved(reader) => write!(
                f,
                "the factory did not remove a key {} that it has",
                reader.word()
            ),
            Fault::KeyMayStay(reader, why) => write!(
                f,
                "a key {} that was to be removed at the factory may be good there still: the \
                 factory's command {why}",
                reader.word()
            ),
            Fault::StoreClosed(word) => write!(
                f,
                "the factory's store of the readers' keys is closed, {}: no key was made or removed",
                match word {
                    ClosedWord::LogLost => "because its log of who read what is lost",
                    ClosedWord::Unknown => "for a reason that is not known here",
                }
            ),
            Fault::Unlisted(UnlistedWord::ListLost) => f.write_str(
                "the factory's store of the readers' keys is lost, and an older one that is put \
                 back would open keys that nobody took out",
            ),
            Fault::Unlisted(_) => f.write_str(
                "the factory's store of the readers' keys lacks a key that nobody took out, and \
                 an older store that is put back would open it",
            ),
            Fault::CertWaits(pin) => write!(
                f,
                "a certificate waits at the factory and is not served yet: its pin is {}",
                pin.as_str()
            ),
            Fault::CertBroken => f.write_str(
                "the factory has no certificate to serve, and makes none, as one that waits there \
                 may be broken",
            ),
            Fault::KeyFile(reader, why) => {
                write!(f, "the file with the key {} {why}", reader.word())
            }
            Fault::Contradicts => f.write_str("the factory's answers do not fit each other"),
            Fault::Changed => f.write_str("the factory changed since it was looked at"),
            Fault::TooLong => f.write_str("the factory took too long and was left"),
        }
    }
}

impl std::error::Error for Fault {}

impl Fault {
    /// Whether a command gave no answer of its own, so that what it was to make may
    /// still be made after this. How it ended says nothing: the host ends its own side
    /// of a command, and a machine that is off or a store that is busy ends one with a
    /// status too.
    fn is_unheard(&self) -> bool {
        matches!(self, Fault::Unasked(_))
    }

    /// Whether it tells of a key that was to be removed at the factory and may be good
    /// there still.
    pub fn is_of_a_key_left(&self) -> bool {
        matches!(self, Fault::KeyMayStay(..) | Fault::KeyNotRemoved(_))
    }

    /// Whether the factory's store of keys is closed, lost or broken, so that no key is
    /// good there and its read server ends.
    pub fn is_of_the_store(&self) -> bool {
        matches!(
            self,
            Fault::StoreClosed(_)
                | Fault::Unlisted(UnlistedWord::ListLost)
                | Fault::Unasked(Unasked::Refused(Command::KeyList))
        )
    }
}

impl From<RecordError> for Fault {
    fn from(e: RecordError) -> Self {
        Fault::Record(e)
    }
}

impl From<Unasked> for Fault {
    fn from(e: Unasked) -> Self {
        Fault::Unasked(e)
    }
}

impl From<ProbeFault> for Fault {
    fn from(e: ProbeFault) -> Self {
        Fault::Probe(e)
    }
}

/// What was changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    /// The record, the factory's word and its port agree, and the record says
    /// so with a new time.
    Compared,
    /// A pin that the factory has no more left the record.
    PinDropped(CertPin),
    /// The factory's certificate was renewed, and this is its pin.
    CertRenewed(CertPin),
    /// A person's yes put this pin in the record, in the place of all others. It
    /// is the trusted one once [`Did::Compared`] follows, here or in a later
    /// pass.
    PinLearned(CertPin),
    /// The reader has a new key with this id, and the old one is removed.
    KeyRenewed(Reader, KeyId),
}

impl fmt::Display for Did {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Did::Compared => f.write_str("its record, its own word and its read port agree"),
            Did::PinDropped(pin) => write!(
                f,
                "a certificate that it has no more left its record: the pin was {}",
                pin.as_str()
            ),
            Did::CertRenewed(pin) => {
                write!(
                    f,
                    "its certificate was renewed: the pin is {}",
                    pin.as_str()
                )
            }
            Did::PinLearned(pin) => write!(
                f,
                "its record has one certificate now: the pin is {}",
                pin.as_str()
            ),
            Did::KeyRenewed(reader, id) => {
                write!(
                    f,
                    "the key {} is new: its id is {}",
                    reader.word(),
                    id.as_str()
                )
            }
        }
    }
}

/// What a pass or a person's command did to one factory, and what was wrong.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Passed {
    pub did: Vec<Did>,
    pub faults: Vec<Fault>,
    /// Whether the factory's list of keys was read and held against the record. Without
    /// it nobody knows whether the factory has a key of this host's that no record names.
    pub is_list_read: bool,
}

/// The host's clock.
type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// The host, with the ways it has to its factories and to the readers' keys.
pub struct Host<'a, B, P> {
    records: PathBuf,
    backend: &'a B,
    place: &'a P,
    mark: Mark,
    clock: Clock,
    /// Whose the records must be.
    owner: Option<u32>,
}

impl<'a, B: Backend + Sync, P: KeyPlace + Sync> Host<'a, B, P> {
    /// The host with the mark `mark`, whose records are in the folder
    /// `records`. `backend` runs a factory's commands, and `place` holds the
    /// readers' keys.
    pub fn new(records: &Path, backend: &'a B, place: &'a P, mark: Mark) -> Host<'a, B, P> {
        Host {
            records: records.to_owned(),
            backend,
            place,
            mark,
            clock: Arc::new(Utc::now),
            owner: own_user(),
        }
    }

    /// One read of the status of `asked` at `at` with `key`, where one of
    /// `pins` must be shown. It writes nothing.
    pub async fn probe(
        &self,
        asked: &Asked<'_>,
        at: SocketAddr,
        pins: &[Pinned],
        key: &Secret,
    ) -> Result<(), ProbeFault> {
        let who = (asked.name, asked.repo);
        probe::probe(who, asked.at.unwrap_or(at), pins, key, self.now()).await
    }

    /// The time in whole seconds, as a record has it.
    fn now(&self) -> DateTime<Utc> {
        let now = (self.clock)();
        DateTime::from_timestamp(now.timestamp(), 0).unwrap_or(now)
    }

    fn channel<'b>(&'b self, factory: &'b str) -> Channel<'b, B> {
        Channel::new(self.backend, factory, &self.mark)
    }

    /// The factory's word on its certificates, and whether its clock agrees
    /// with the host's. Where it does not, nothing that the word says is taken:
    /// no new pin, no end and no comparison. What it does not name counts all
    /// the same: such a pin leaves the record.
    async fn show(&self, factory: &str) -> Result<(CertShow, Result<(), Fault>), Unasked> {
        let before = self.now();
        let show = self.channel(factory).show().await?;
        // It was said between the two times.
        let apart = if show.now < before {
            show.now - before
        } else {
            (show.now - self.now()).max(TimeDelta::zero())
        };
        let clocks = match apart.abs() > CLOCKS_APART {
            true => Err(Fault::ClocksApart(apart.num_seconds())),
            false => Ok(()),
        };
        Ok((show, clocks))
    }

    async fn hold(&self, factory: &str) -> Result<Writing, Fault> {
        Ok(Writing::take_for(&self.records, factory, self.owner).await?)
    }

    fn record(&self, factory: &str) -> Result<Record, RecordError> {
        Record::read_of(&self.records, factory, self.now(), self.owner)
    }
}
