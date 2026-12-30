//! The first step of a factory's reads to HTTPS, by a person's yes. Its record
//! says MCP until the last step, so one that is cut off leaves the reads as
//! they were, and the next try clears what it left.

use std::net::SocketAddr;

use chrono::{DateTime, Utc};
use factory_api::factory::Backend;
use tokio::time::timeout;

use super::notes::{self, KeyEnds};
use super::pass::{NotMade, TIME};
use super::{Asked, Did, Fault, Host, KeyPlace, Passed};
use crate::commands::{Cert, CertPin, KeyId, KeyList, PortWord};
use crate::pin::Pinned;
use crate::record::{HttpsRoad, Keys, Reader, Record, Road};
use crate::writing::Writing;

/// What a person is shown before a factory is read over HTTPS for the first
/// time: the certificate that it serves by its own word. Only
/// [`Host::first_offer`] makes one, for one factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct First {
    factory: String,
    pin: CertPin,
    made: DateTime<Utc>,
    ends: DateTime<Utc>,
}

impl First {
    pub fn factory(&self) -> &str {
        &self.factory
    }

    pub fn pin(&self) -> &CertPin {
        &self.pin
    }

    pub fn made(&self) -> DateTime<Utc> {
        self.made
    }

    pub fn ends(&self) -> DateTime<Utc> {
        self.ends
    }

    /// An end that came nearer is no more than the person said yes to.
    fn is_still(&self, now: &Cert) -> bool {
        (&now.pin, now.made) == (&self.pin, self.made) && now.ends <= self.ends
    }
}

impl<B: Backend + Sync, P: KeyPlace + Sync> Host<'_, B, P> {
    /// What a person is asked about before [`Host::begin_https`]. Nothing is
    /// changed. The record must say MCP: a lost one is no such record.
    pub async fn first_offer(&self, factory: &str) -> Result<First, Fault> {
        is_mcp(&self.record(factory)?)?;
        let (current, _) = self.serves(factory).await?;
        Ok(First {
            factory: factory.to_owned(),
            pin: current.pin,
            made: current.made,
            ends: current.ends,
        })
    }

    /// Leads the reads of `asked` to HTTPS, where its readers connect to `at`,
    /// after a person's yes to `yes`. Each reader gets a key and reads once
    /// with it, where the port must show the certificate. Only then is there a
    /// record that trusts it: the factory's word alone gives it no pin.
    pub async fn begin_https(&self, asked: &Asked<'_>, yes: &First, at: SocketAddr) -> Passed {
        let mut passed = Passed::default();
        let mut left = None;
        let begun = timeout(TIME, self.begun(asked, yes, at, &mut left)).await;
        match begun.unwrap_or(Err(Fault::TooLong)) {
            Ok(()) => passed.did = vec![Did::PinLearned(yes.pin.clone()), Did::Compared],
            Err(fault) => {
                // The key that stays can be the whole cause.
                let left = left.filter(|left| *left != fault);
                passed.faults.push(fault);
                passed.faults.extend(left);
            }
        }
        passed
    }

    /// Gives in `left` why a key that it made may be good at the factory after a fault.
    async fn begun(
        &self,
        asked: &Asked<'_>,
        yes: &First,
        at: SocketAddr,
        left: &mut Option<Fault>,
    ) -> Result<(), Fault> {
        let factory = asked.name;
        if yes.factory != factory {
            return Err(Fault::Changed);
        }
        let held = self.hold(factory).await?;
        is_mcp(&held.record(self.now())?)?;
        // The record names no key, so all of this host's are left over.
        let (current, list) = self.serves(factory).await?;
        if !yes.is_still(&current) {
            return Err(Fault::Changed);
        }
        let served = Pinned::take(&current, self.now()).map_err(Fault::CertNotTaken)?;
        self.is_nobodys(factory, served.pin())?;
        // Of keys from before nothing else may tell: the record names none.
        self.names_left(&held, &list, &[])?;
        self.clear_all(factory, &list).await?;
        // The key of a try just before this one may still land.
        let may_land = Record::may_land(&self.records, factory, self.now());
        let written = self.keys_and_record(&held, asked, at, &served).await;
        // By the record as it is now: one that was written, and is not sure to be on the
        // disk, names these keys.
        let is_https = held.record(self.now()).is_ok_and(|r| is_mcp(&r).is_err());
        let (written, stays) = match written {
            Ok(()) => (Ok(()), None),
            Err(not) => (Err(not.why), not.left.map(|left| *left)),
        };
        let is_clear = match written {
            Ok(()) => true,
            Err(_) if is_https => {
                *left = stays;
                false
            }
            // What stays behind when this fails too goes with the next try.
            Err(_) => {
                let cleared = match self.open_store(factory).await {
                    Ok(list) => self.clear_all(factory, &list).await,
                    Err(why) => Err(stays.unwrap_or(why)),
                };
                let is_clear = cleared.is_ok();
                *left = cleared.err();
                is_clear
            }
        };
        // A key that is made without an answer may land after the clearing: the word
        // stays, and the hourly pass looks once more.
        let is_unheard = written.as_ref().is_err_and(Fault::is_unheard);
        if is_clear && !may_land && !is_unheard {
            Record::first_step_ended(&held);
        }
        written
    }

    async fn keys_and_record(
        &self,
        held: &Writing,
        asked: &Asked<'_>,
        at: SocketAddr,
        served: &Pinned,
    ) -> Result<(), NotMade> {
        let mut ends = KeyEnds::default();
        let mut keys: Vec<KeyId> = Vec::with_capacity(Reader::ALL.len());
        for reader in Reader::ALL {
            // Before each key: from here on a cut may leave one behind.
            Record::first_step(held)?;
            let known: Vec<&KeyId> = keys.iter().collect();
            // What may stand there still is cleared, or the word stays with it.
            let made = self.key_made(asked, reader, at, served, &known).await?;
            ends.set(reader, made.1);
            keys.push(made.0);
        }
        let Ok([watch, console, session]) = <[KeyId; 3]>::try_from(keys) else {
            return Err(Fault::Contradicts.into());
        };
        let keys = Keys {
            watch,
            console,
            session,
        };
        let now = self.now();
        let road = HttpsRoad {
            at,
            pin: Some(served.clone()),
            waiting: None,
            keys: keys.clone(),
            compared: now,
        };
        Record::https(asked.name, road).write(held, now)?;
        notes::write(held, now, &[], &keys, ends);
        Ok(())
    }

    /// The certificate that `factory` serves by its own word, where its clock
    /// agrees with the host's and nothing keeps its port shut, and the keys that it has.
    async fn serves(&self, factory: &str) -> Result<(Cert, KeyList), Fault> {
        let (show, clocks) = self.show(factory).await?;
        clocks?;
        if show.state.word == PortWord::Clock {
            return Err(Fault::PortShut(PortWord::Clock));
        }
        // First of all that a person mends: a server ends for its keys, whatever its
        // time and its certificate are.
        let list = self.open_store(factory).await?;
        if show.state.word.is_shut() {
            return Err(Fault::PortShut(show.state.word));
        }
        // Its server makes a first one only where none waits.
        let none = || match show.next {
            Some(next) => Fault::CertWaits(next.pin),
            None => Fault::NoCertificate,
        };
        Ok((show.current.ok_or_else(none)?, list))
    }

    /// Removes each key of this host's in `list` at the factory, and each file
    /// with a key of its readers.
    async fn clear_all(&self, factory: &str, list: &KeyList) -> Result<(), Fault> {
        self.channel(factory).remove_own(list).await?;
        for reader in Reader::ALL {
            let files = self.placed(reader, self.place.list(reader, factory));
            for file in files.await? {
                let is_own = |(f, of, _): (&str, Reader, KeyId)| f == factory && of == reader;
                if Reader::of_key_file(&file).is_some_and(is_own) {
                    self.placed(reader, self.place.remove(reader, &file))
                        .await?;
                }
            }
        }
        Ok(())
    }
}

fn is_mcp(record: &Record) -> Result<(), Fault> {
    match record.road() {
        Road::Mcp => Ok(()),
        Road::Https(_) => Err(Fault::NotMcp),
    }
}
