//! What a person decides: a certificate that the record does not know, and
//! whether a factory that stood was only off. The words are the command's that
//! asks. Here is what it can show, and what an answer does, for one factory at
//! a time.

use chrono::{DateTime, TimeDelta, Utc};
use factory_api::factory::Backend;

use super::notes::{self, KeyEnds};
use super::{Asked, Did, Fault, Host, KeyPlace, Passed};
use crate::commands::{CertPin, CertShow, Place, PortWord};
use crate::pin::Pinned;
use crate::record::{HttpsRoad, Reader, Record, Road};

/// What a person is shown before they say yes to a certificate: what the
/// factory serves by its own word, and what the record holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub held: Vec<Pinned>,
    /// When the record last agreed with the factory.
    pub compared: DateTime<Utc>,
    pub pin: CertPin,
    pub made: DateTime<Utc>,
    pub ends: DateTime<Utc>,
}

impl Offer {
    /// Whether the record holds the certificate already, and no other.
    pub fn is_held(&self) -> bool {
        matches!(self.held.as_slice(), [one] if *one.pin() == self.pin)
    }
}

/// How a factory's read port stands, by its own word.
#[derive(Debug, PartialEq, Eq)]
pub enum Port {
    /// Nothing keeps it shut. That it answers is not said.
    Open,
    /// It is shut until the factory's clock is known to be right. No answer of
    /// a person opens it.
    WaitsForClock,
    /// It is shut for a reason that this release does not know.
    Unknown,
    /// It is shut until a person has said what became of the factory.
    Stood(Stood),
}

/// A factory whose port waits for a person's word. It is for this factory
/// alone and good for one answer: [`Host::confirm`] takes it away.
#[derive(Debug, PartialEq, Eq)]
pub struct Stood {
    factory: String,
    word: PortWord,
    written: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
}

impl Stood {
    pub fn factory(&self) -> &str {
        &self.factory
    }

    /// [`PortWord::Old`], [`PortWord::Ahead`] or [`PortWord::Missing`].
    pub fn word(&self) -> PortWord {
        self.word
    }

    /// Since when it stands: its server ran until then. None when it does not
    /// say.
    pub fn since(&self) -> Option<DateTime<Utc>> {
        self.written
    }

    /// For how long, by the factory's own clock. None when it does not say,
    /// and when the time lies ahead.
    pub fn stood_for(&self) -> Option<TimeDelta> {
        let stood = self.now - self.written?;
        (stood >= TimeDelta::zero()).then_some(stood)
    }
}

/// A person's answer for one factory that stood.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// The machine was only off, and its state is the last one it had.
    OnlyOff,
    /// It was restored, copied or brought back from an older release: its keys
    /// and its certificate go first, by the factory's own steps, and nothing is
    /// confirmed here.
    BroughtBack,
    /// No answer.
    NotNow,
}

fn port(factory: &str, show: &CertShow) -> Port {
    match show.state.word {
        PortWord::Good | PortWord::New => Port::Open,
        PortWord::Clock => Port::WaitsForClock,
        PortWord::Unknown => Port::Unknown,
        word @ (PortWord::Old | PortWord::Ahead | PortWord::Missing) => Port::Stood(Stood {
            factory: factory.to_owned(),
            word,
            written: show.state.written,
            now: show.now,
        }),
    }
}

impl<B: Backend + Sync, P: KeyPlace + Sync> Host<'_, B, P> {
    /// What a person is asked about before [`Host::learn`]. Nothing is changed.
    pub async fn offer(&self, factory: &str) -> Result<Offer, Fault> {
        let road = match self.record(factory)?.road().clone() {
            Road::Https(road) => road,
            Road::Mcp => return Err(Fault::NotHttps),
        };
        let (show, clocks) = self.show(factory).await?;
        clocks?;
        let current = show.current.ok_or(Fault::NoCertificate)?;
        Ok(Offer {
            held: road.pins,
            compared: road.compared,
            pin: current.pin,
            made: current.made,
            ends: current.ends,
        })
    }

    /// Takes the certificate with the pin `yes`, which a person said yes to,
    /// for the only one of `asked`. It must be the one that the factory serves
    /// now, by its own word. Then the status is read once, and only a good read
    /// counts as a comparison. The keys stay as they are: after they were
    /// removed at the factory [`Host::renew_keys`] follows.
    pub async fn learn(&self, asked: &Asked<'_>, yes: &CertPin) -> Passed {
        let mut passed = Passed::default();
        if let Err(fault) = self.learned(asked, yes, &mut passed).await {
            passed.faults.push(fault);
        }
        passed
    }

    async fn learned(
        &self,
        asked: &Asked<'_>,
        yes: &CertPin,
        passed: &mut Passed,
    ) -> Result<(), Fault> {
        let held = self.hold(asked.name).await?;
        let Road::Https(road) = held.record(self.now())?.road().clone() else {
            return Err(Fault::NotHttps);
        };
        let (show, clocks) = self.show(asked.name).await?;
        clocks?;
        let current = show.current.ok_or(Fault::NoCertificate)?;
        if current.pin != *yes {
            passed.faults.push(Fault::StrangePin {
                pin: current.pin,
                place: Place::Current,
            });
            return Err(Fault::Changed);
        }
        let pin = Pinned::take(&current, self.now()).map_err(Fault::CertNotTaken)?;
        let road = HttpsRoad {
            pins: vec![pin],
            ..road
        };
        Record::https(asked.name, road.clone()).write(&held, self.now())?;
        passed.did.push(Did::PinLearned(yes.clone()));

        let read = async {
            let key = self.key_of(asked.name, Reader::Watch, &road.keys.watch);
            let key = key.await?;
            self.probe(asked, road.at, &road.pins, &key).await?;
            let compared = self.now();
            let road = HttpsRoad {
                compared,
                ..road.clone()
            };
            Ok(Record::https(asked.name, road).write(&held, compared)?)
        };
        let read: Result<(), Fault> = read.await;
        if read.is_ok() {
            passed.did.push(Did::Compared);
        }
        let faults: Vec<Fault> = read.err().into_iter().collect();
        notes::write(&held, self.now(), &faults, &road.keys, KeyEnds::default());
        passed.faults.extend(faults);
        Ok(())
    }

    /// How the read port of `factory` stands. Its record is not looked at.
    pub async fn port(&self, factory: &str) -> Result<Port, Fault> {
        let show = self.channel(factory).show().await?;
        Ok(port(factory, &show))
    }

    /// [`Host::port`] of each of `factories`, one after the other. One that
    /// gives no answer is in the list with its fault.
    pub async fn ports<'f>(&self, factories: &[&'f str]) -> Vec<(&'f str, Result<Port, Fault>)> {
        let mut all = Vec::with_capacity(factories.len());
        for factory in factories {
            all.push((*factory, self.port(factory).await));
        }
        all
    }

    /// Carries a person's answer to the one factory of `stood`. Whether its
    /// port was confirmed: only by [`Answer::OnlyOff`]. The factory must stand
    /// as the person was told, and must say afterwards that the port may open.
    /// Its unit ended when it found the port shut, so it is still to be started.
    pub async fn confirm(&self, stood: Stood, answer: Answer) -> Result<bool, Fault> {
        match answer {
            Answer::OnlyOff => {}
            Answer::BroughtBack | Answer::NotNow => return Ok(false),
        }
        match self.port(&stood.factory).await? {
            Port::Stood(now) if (now.word, now.written) == (stood.word, stood.written) => {}
            _ => return Err(Fault::Changed),
        }
        self.channel(&stood.factory).confirm().await?;
        let show = self.channel(&stood.factory).show().await?;
        match show.state.word {
            word if word.is_shut() => Err(Fault::PortShut(word)),
            _ => Ok(true),
        }
    }
}
