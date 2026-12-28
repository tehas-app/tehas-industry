//! The first step of a factory's reads to HTTPS, by a person's yes. Its record
//! says MCP until the last step, so one that is cut off leaves the reads as
//! they were, and the next try clears what it left.

use std::net::SocketAddr;

use chrono::{DateTime, Utc};
use factory_api::factory::Backend;
use tokio::time::timeout;

use super::channel::key_name;
use super::notes::{self, KeyEnds};
use super::pass::TIME;
use super::{Asked, Did, Fault, Host, KeyPlace, Passed};
use crate::commands::{Cert, CertPin, KeyId, KeyList, KeyName};
use crate::pin::Pinned;
use crate::record::{HttpsRoad, Keys, Reader, Record, Road, trusted_elsewhere};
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
        let current = self.serves(factory).await?;
        self.open_store(factory).await?;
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
        let begun = timeout(TIME, self.begun(asked, yes, at)).await;
        match begun.unwrap_or(Err(Fault::TooLong)) {
            Ok(()) => passed.did = vec![Did::PinLearned(yes.pin.clone()), Did::Compared],
            Err(fault) => passed.faults.push(fault),
        }
        passed
    }

    async fn begun(&self, asked: &Asked<'_>, yes: &First, at: SocketAddr) -> Result<(), Fault> {
        let factory = asked.name;
        if yes.factory != factory {
            return Err(Fault::Changed);
        }
        let held = self.hold(factory).await?;
        is_mcp(&held.record(self.now())?)?;
        let current = self.serves(factory).await?;
        if !yes.is_still(&current) {
            return Err(Fault::Changed);
        }
        let served = Pinned::take(&current, self.now()).map_err(Fault::CertNotTaken)?;
        if let Some(other) = trusted_elsewhere(held.folder(), factory, served.pin())? {
            return Err(Fault::OthersPin {
                pin: current.pin,
                factory: factory.to_owned(),
                other,
            });
        }
        // The record names no key, so all of this host's are left over.
        let list = self.open_store(factory).await?;
        self.clear_all(factory, &list).await?;
        let written = self.keys_and_record(&held, asked, at, &served).await;
        if written.is_err() {
            // What stays behind when this fails too goes with the next try.
            if let Ok(list) = self.open_store(factory).await {
                let _ = self.clear_all(factory, &list).await;
            }
        }
        written
    }

    async fn keys_and_record(
        &self,
        held: &Writing,
        asked: &Asked<'_>,
        at: SocketAddr,
        served: &Pinned,
    ) -> Result<(), Fault> {
        let mut ends = KeyEnds::default();
        let mut keys: Vec<KeyId> = Vec::with_capacity(Reader::ALL.len());
        for reader in Reader::ALL {
            let known: Vec<&KeyId> = keys.iter().collect();
            let made = self.key_made(asked, reader, at, served, &known).await?;
            ends.set(reader, made.1);
            keys.push(made.0);
        }
        let Ok([watch, console, session]) = <[KeyId; 3]>::try_from(keys) else {
            return Err(Fault::Contradicts);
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
    /// agrees with the host's and nothing keeps its port shut.
    async fn serves(&self, factory: &str) -> Result<Cert, Fault> {
        let (show, clocks) = self.show(factory).await?;
        clocks?;
        if show.state.word.is_shut() {
            return Err(Fault::PortShut(show.state.word));
        }
        show.current.ok_or(Fault::NoCertificate)
    }

    /// Removes each key of this host's in `list` at the factory, and each file
    /// with a key of its readers.
    async fn clear_all(&self, factory: &str, list: &KeyList) -> Result<(), Fault> {
        for reader in Reader::ALL {
            let name = KeyName::new(&key_name(&self.mark, reader));
            let own = list.keys.iter().filter(|k| k.name == name);
            for id in own.filter_map(|k| k.id.as_ref()) {
                let gone = self.channel(factory).remove_key(id).await?;
                if !gone.removed.iter().any(|k| k.id.as_ref() == Some(id)) {
                    return Err(Fault::KeyNotRemoved(reader));
                }
            }
            let files = self.placed(reader, self.place.list(reader, factory));
            for file in files.await? {
                let id = file.rsplit_once('.').and_then(|(_, id)| KeyId::new(id));
                if id.is_some_and(|id| reader.key_file(factory, &id) == file) {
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
