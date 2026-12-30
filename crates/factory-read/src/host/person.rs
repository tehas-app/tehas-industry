//! What a person decides: a certificate that the record does not know, and
//! whether a factory that stood was only off. The words are the command's that
//! asks. Here is what it can show, and what an answer does, for one factory at
//! a time.

use chrono::{DateTime, TimeDelta, Utc};
use factory_api::factory::Backend;

use super::notes::{self, KeyEnds};
use super::{Asked, Command, Did, Fault, Host, KeyPlace, Passed, Unasked};
use crate::commands::{Cert, CertPin, CertShow, PortWord, UnlistedWord};
use crate::pin::Pinned;
use crate::record::{HttpsRoad, Record, Road};

/// What a person is shown before they say yes to a certificate: what the
/// factory serves by its own word, and what the record holds. Only
/// [`Host::offer`] makes one, and [`Host::learn`] takes it whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    factory: String,
    held: Vec<Pinned>,
    compared: DateTime<Utc>,
    pin: CertPin,
    made: DateTime<Utc>,
    ends: DateTime<Utc>,
    is_held: bool,
}

impl Offer {
    pub fn factory(&self) -> &str {
        &self.factory
    }

    /// The pins of the record. None is left when the factory disowned them.
    pub fn held(&self) -> &[Pinned] {
        &self.held
    }

    /// When the record last agreed with the factory.
    pub fn compared(&self) -> DateTime<Utc> {
        self.compared
    }

    /// The pin that the factory serves now.
    pub fn pin(&self) -> &CertPin {
        &self.pin
    }

    pub fn made(&self) -> DateTime<Utc> {
        self.made
    }

    pub fn ends(&self) -> DateTime<Utc> {
        self.ends
    }

    /// Whether the record trusts the certificate already, and holds no other.
    /// One that only waits for a good read is not held yet.
    pub fn is_held(&self) -> bool {
        self.is_held
    }

    /// Whether `now` is still what the person was shown. An end that came
    /// nearer is no more than they said yes to.
    fn is_still(&self, now: &Cert) -> bool {
        (&now.pin, now.made) == (&self.pin, self.made) && now.ends <= self.ends
    }
}

/// What a person is about to have a factory do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// Take its state for the last one it had: `tehas read confirm`.
    Confirm,
    /// Start its read server.
    Start,
    /// Nothing more: its read server was started and ended.
    Ended,
    /// Nothing more: it refused `tehas read confirm`.
    Refused,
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
        let record = Record::unshared(&self.records, factory, self.now(), self.owner)?;
        let road = match record.road().clone() {
            Road::Https(road) => road,
            Road::Mcp => return Err(Fault::NotHttps),
        };
        let (show, clocks) = self.show(factory).await?;
        clocks?;
        let current = show.current.ok_or(Fault::NoCertificate)?;
        let trusted = road.pin.as_ref().map(Pinned::pin);
        Ok(Offer {
            is_held: trusted == Some(&current.pin) && road.waiting.is_none(),
            factory: factory.to_owned(),
            held: road.pins().cloned().collect(),
            compared: road.compared,
            pin: current.pin,
            made: current.made,
            ends: current.ends,
        })
    }

    /// Takes the certificate of `yes`, which a person was shown and said yes to,
    /// for the only one of `asked`. The factory must still serve it by its own
    /// word, and with the dates that were shown. Then the status is read once.
    /// Only a good read shows that the factory has the private key, so until
    /// then the pin waits, no reader reads, and nothing counts as a comparison.
    /// When this read is not good, that of the next pass or `learn` will do. The
    /// keys stay as they are: after they were removed at the factory
    /// [`Host::renew_keys`] follows, whose reads do as well.
    ///
    /// That the same pin waits in another factory's record does not stand in
    /// the way. That another's record trusts it does.
    pub async fn learn(&self, asked: &Asked<'_>, yes: &Offer) -> Passed {
        let mut passed = Passed::default();
        if let Err(fault) = self.learned(asked, yes, &mut passed).await {
            passed.faults.push(fault);
        }
        passed
    }

    async fn learned(
        &self,
        asked: &Asked<'_>,
        yes: &Offer,
        passed: &mut Passed,
    ) -> Result<(), Fault> {
        if yes.factory != asked.name {
            return Err(Fault::Changed);
        }
        let held = self.hold(asked.name).await?;
        let Road::Https(road) = held.unshared(self.now())?.road().clone() else {
            return Err(Fault::NotHttps);
        };
        let (show, clocks) = self.show(asked.name).await?;
        clocks?;
        let current = show.current.ok_or(Fault::NoCertificate)?;
        if !yes.is_still(&current) {
            return Err(Fault::Changed);
        }
        let new = Pinned::take(&current, self.now()).map_err(Fault::CertNotTaken)?;
        // The end of a pin that is held is not put off by a yes either.
        let known = road.pins().find(|p| p.pin() == new.pin());
        let new = known.map_or(new.clone(), |known| known.ending(new.ends()));
        self.is_nobodys(asked.name, new.pin())?;
        // The pin that the record trusts was shown by a good read before.
        let was_shown = road.pin.as_ref().is_some_and(|p| p.pin() == new.pin());
        let (pin, waiting) = match was_shown {
            true => (Some(new.clone()), None),
            false => (None, Some(new.clone())),
        };
        let road = HttpsRoad {
            pin,
            waiting,
            ..road
        };
        Record::https(asked.name, road.clone()).write(&held, self.now())?;
        passed.did.push(Did::PinLearned(yes.pin.clone()));

        let read = async {
            let key = self.watch_key(asked.name, &road.keys.watch).await?;
            let served = std::slice::from_ref(&new);
            self.probe(asked, road.at, served, &key).await?;
            let compared = self.now();
            let road = HttpsRoad {
                pin: Some(new.clone()),
                waiting: None,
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

    /// How the read port of `factory` stands. Its record is not looked at. A
    /// factory whose clock and the host's do not agree is a fault, as the time
    /// for which it stood would be wrong; but one that says itself that its
    /// clock is not known to be right is told as that.
    pub async fn port(&self, factory: &str) -> Result<Port, Fault> {
        let (show, clocks) = self.show(factory).await?;
        match port(factory, &show) {
            port @ Port::WaitsForClock => Ok(port),
            port => clocks.map(|()| port),
        }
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

    /// Err with what `factory` would refuse to do `what` for, and that no yes of a
    /// person mends: the word on its port is judged by the time alone.
    pub async fn hinders(&self, factory: &str, what: Opening) -> Result<(), Fault> {
        let (show, _) = self.show(factory).await?;
        if show.state.word == PortWord::Clock {
            return Err(Fault::PortShut(PortWord::Clock));
        }
        let list = self.open_store(factory).await?;
        let is_confirm = matches!(what, Opening::Confirm | Opening::Refused);
        // A list that is short stops a confirm alone. What another word of a later
        // release stops is seen once the server has ended.
        let is_hindered = |word| match what {
            Opening::Confirm | Opening::Refused => true,
            Opening::Start => false,
            Opening::Ended => word != UnlistedWord::ListShort,
        };
        if let Some(unlisted) = list.unlisted.filter(|u| is_hindered(u.word)) {
            return Err(Fault::Unlisted(unlisted.word));
        }
        if what == Opening::Ended && show.state.word.is_shut() {
            return Err(Fault::PortShut(show.state.word));
        }
        let is_first = show.current.is_none() || is_confirm && list.standing().next().is_none();
        match show.next {
            Some(next) if is_first => Err(Fault::CertWaits(next.pin)),
            // A start makes the first one, and a confirm does not ask for one: what stops
            // either is one that waits and does not read, which the factory names nowhere.
            None if show.current.is_none()
                && show.state.word != PortWord::New
                && matches!(what, Opening::Ended | Opening::Refused) =>
            {
                Err(Fault::CertBroken)
            }
            _ => Ok(()),
        }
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
        match self.channel(&stood.factory).confirm().await {
            // It says why in words alone, which are not read.
            Err(why @ Unasked::Refused(Command::Confirm)) => {
                self.hinders(&stood.factory, Opening::Refused).await?;
                return Err(why.into());
            }
            done => done?,
        }
        let show = self.channel(&stood.factory).show().await?;
        match show.state.word {
            word if word.is_shut() => Err(Fault::PortShut(word)),
            _ => Ok(true),
        }
    }
}
