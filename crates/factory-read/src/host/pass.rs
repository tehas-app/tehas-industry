//! The pass over one factory: the comparison, and the renewals of the
//! certificate and of the readers' keys.
//!
//! The order of the steps is what makes each safe to cut off. A new pin is in
//! the record before the factory shows its certificate, and the old one leaves
//! it after. A new key is at the factory and in its file before the record
//! names it, and the old one is removed after. So the next pass finds what was
//! left by what the record does not name, and clears it. The record is on the
//! disk before anything is removed at the factory, so that the order holds when
//! the host loses its power too.

use std::net::SocketAddr;
use std::time::Duration;

use chrono::{DateTime, Utc};
use factory_api::factory::Backend;
use redact::Secret;
use tokio::time::timeout;

use super::channel::key_name;
use super::notes::{self, KeyEnds};
use super::{Asked, Did, Fault, Host, KeyPlace, Passed, PlaceFault, ProbeFault};
use crate::commands::{Cert, CertPin, Key, KeyId, KeyList, KeyName, KeyState, Place};
use crate::pin::{LEAST, NotTaken, Pinned, lasts};
use crate::record::{HttpsRoad, Reader, Record, Road, trusted_elsewhere};
use crate::writing::Writing;

/// How long all of a pass over one factory may take. It is cut off then, as
/// it may be anywhere.
pub const TIME: Duration = Duration::from_secs(15 * 60);
/// How long one step at the place of the keys may take.
const PLACE_TIME: Duration = Duration::from_secs(60);
/// The most keys and files of one reader that one pass clears.
const CLEARED_MOST: usize = 8;

/// Which keys are made anew.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Renew {
    /// Those that are due.
    Due,
    /// Each of them, as a person said.
    All,
}

/// Whether what was made at `made` and ends at `ends` is to be renewed: a
/// third of its life is left, or no more than is taken of a new one.
fn is_due(made: DateTime<Utc>, ends: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    let left = ends - now;
    left <= LEAST || left * 3 <= ends - made
}

impl<B: Backend + Sync, P: KeyPlace + Sync> Host<'_, B, P> {
    /// The hourly pass over `asked`. A factory whose record says MCP is left
    /// alone. A factory that cannot be asked changes nothing.
    pub async fn pass(&self, asked: &Asked<'_>) -> Passed {
        self.passed(asked, Renew::Due).await
    }

    /// Gives each reader of `asked` a new key, by a person's command: after
    /// keys were removed at the factory or a key's file was lost. The factory's
    /// certificate must be one of the record's; [`Host::learn`] comes first
    /// where it is not.
    pub async fn renew_keys(&self, asked: &Asked<'_>) -> Passed {
        self.passed(asked, Renew::All).await
    }

    async fn passed(&self, asked: &Asked<'_>, renew: Renew) -> Passed {
        let mut passed = Passed::default();
        let held = match self.hold(asked.name).await {
            Ok(held) => held,
            Err(fault) => {
                passed.faults.push(fault);
                return passed;
            }
        };
        // A person's new keys can take the place of one that two records have.
        let record = match renew {
            Renew::Due => held.record(self.now()),
            Renew::All => held.unshared(self.now()),
        };
        let road = match record.map(|r| r.road().clone()) {
            Ok(Road::Https(road)) => road,
            Ok(Road::Mcp) => {
                if renew == Renew::All {
                    passed.faults.push(Fault::NotHttps);
                }
                return passed;
            }
            Err(e) => {
                passed.faults.push(e.into());
                return passed;
            }
        };
        // The key of a visit just before this one may still land.
        let may_land = Record::may_land(&self.records, asked.name, self.now());
        let mut visit = Visit {
            host: self,
            held: &held,
            asked,
            road,
            passed: &mut passed,
            ends: KeyEnds::default(),
            is_making: false,
            cleared: 0,
        };
        let end = match timeout(TIME, visit.whole(renew)).await {
            Ok(end) => end,
            Err(_) => Err(Fault::TooLong),
        };
        let (ends, keys) = (visit.ends, visit.road.keys.clone());
        let is_clear = visit.cleared == Reader::ALL.len();
        let may_land = may_land || visit.is_making;
        // One cause can stop two steps.
        let last = end.err().filter(|fault| !passed.faults.contains(fault));
        passed.faults.extend(last);
        notes::write(&held, self.now(), &passed.faults, &keys, ends);
        // A key that is made without an answer may land after this, and the next pass
        // removes it. A way back of industry that comes first tells of it by the word. A
        // visit that was refused before it cleared anything settles no key either.
        if is_clear && !may_land {
            Record::first_step_ended(&held);
        }
        passed
    }

    /// Makes a key for `reader` at the factory, puts it in its file and reads
    /// once with it, where the certificate `served` must be shown at `at`. The
    /// record is left as it is. When a step fails, what was made is removed.
    pub async fn new_key(
        &self,
        held: &Writing,
        asked: &Asked<'_>,
        reader: Reader,
        at: SocketAddr,
        served: &Pinned,
    ) -> Result<KeyId, Fault> {
        if held.factory() != asked.name || held.folder() != self.records {
            return Err(Fault::Contradicts);
        }
        self.open_store(asked.name).await?;
        Ok(self.key_made(asked, reader, at, served, &[]).await?.0)
    }

    /// The keys of `factory`, whose store of them is open. It is asked before
    /// any key is made or removed.
    pub(super) async fn open_store(&self, factory: &str) -> Result<KeyList, Fault> {
        let list = self.channel(factory).keys().await?;
        match list.closed {
            Some(closed) => Err(Fault::StoreClosed(closed.word)),
            None => Ok(list),
        }
    }

    /// [`Host::new_key`], with the end of the key. One with an id of `known` is
    /// none that the factory made just now, and is left alone.
    pub(super) async fn key_made(
        &self,
        asked: &Asked<'_>,
        reader: Reader,
        at: SocketAddr,
        served: &Pinned,
        known: &[&KeyId],
    ) -> Result<(KeyId, DateTime<Utc>), Fault> {
        let made = self.channel(asked.name).make_key(reader).await?;
        if known.contains(&&made.id) {
            return Err(Fault::Contradicts);
        }
        let key = Secret::new(made.key.secret());
        let file = reader.key_file(asked.name, &made.id);
        let used = async {
            lasts(made.ends, self.now()).map_err(|e| Fault::KeyNotTaken(reader, e))?;
            self.placed(reader, self.place.put(reader, &file, &key))
                .await?;
            let pins = std::slice::from_ref(served);
            Ok(self.probe(asked, at, pins, &key).await?)
        };
        if let Err(fault) = used.await {
            // What stays behind when this fails too goes with the next pass.
            let _ = self.channel(asked.name).remove_key(&made.id).await;
            let _ = self.placed(reader, self.place.remove(reader, &file)).await;
            return Err(fault);
        }
        Ok((made.id, made.ends))
    }

    /// One step at the place of the keys, bounded in time.
    pub(super) async fn placed<T>(
        &self,
        reader: Reader,
        step: impl Future<Output = Result<T, PlaceFault>>,
    ) -> Result<T, Fault> {
        let done = timeout(PLACE_TIME, step).await;
        done.unwrap_or(Err(PlaceFault::Slow))
            .map_err(|e| Fault::KeyFile(reader, e))
    }

    /// A pin that another factory's record trusts is not `factory`'s.
    pub(super) fn is_nobodys(&self, factory: &str, pin: &CertPin) -> Result<(), Fault> {
        match trusted_elsewhere(&self.records, factory, pin)? {
            Some(other) => Err(Fault::OthersPin {
                pin: pin.clone(),
                factory: factory.to_owned(),
                other,
            }),
            None => Ok(()),
        }
    }

    /// The watch's key with the id `id`, from its file.
    pub(super) async fn watch_key(&self, factory: &str, id: &KeyId) -> Result<Secret, Fault> {
        let file = Reader::Watch.key_file(factory, id);
        let text = self.placed(Reader::Watch, self.place.watch_key(&file));
        match Key::new(text.await?.expose().trim_end()) {
            Some(key) if key.id() == id.as_str() => Ok(Secret::new(key.secret())),
            _ => Err(Fault::KeyFile(Reader::Watch, PlaceFault::Damaged)),
        }
    }
}

/// One factory, with the right to change its record.
struct Visit<'v, 'a, B, P> {
    host: &'v Host<'a, B, P>,
    held: &'v Writing,
    asked: &'v Asked<'v>,
    /// As the record has it now.
    road: HttpsRoad,
    passed: &'v mut Passed,
    ends: KeyEnds,
    /// Whether a key was ordered and nobody heard how that ended.
    is_making: bool,
    /// Of how many readers all is cleared that the record does not name.
    cleared: usize,
}

impl<B: Backend + Sync, P: KeyPlace + Sync> Visit<'_, '_, B, P> {
    /// Writes the record, and only then takes `road` for what it says.
    fn write(&mut self, road: HttpsRoad) -> Result<(), Fault> {
        let record = Record::https(self.asked.name, road.clone());
        record.write(self.held, self.host.now())?;
        self.road = road;
        Ok(())
    }

    async fn whole(&mut self, renew: Renew) -> Result<(), Fault> {
        let (current, next) = self.compared_words().await?;
        let list = self.host.open_store(self.asked.name).await;
        let closed = match &list {
            Err(fault @ Fault::StoreClosed(_)) => Some(fault.clone()),
            _ => None,
        };
        // A person's word gives new keys whatever became of the old ones, so
        // nothing is read with an old one then.
        let (mut good, mut refused) = (false, None);
        // A closed store stops no comparison: nothing is changed by one.
        if renew == Renew::Due {
            match self.probe(&current).await {
                Ok(()) => {
                    self.stamp(&current)?;
                    good = true;
                }
                // That the key ended is one cause, and a new one cures it.
                // Nothing else is done without a good read.
                Err(fault @ Fault::Probe(ProbeFault::KeyRefused(_))) => refused = Some(fault),
                // The renewal was begun while it was good, and the record trusts
                // the certificate that it waits to switch to.
                Err(Fault::Probe(ProbeFault::Ended))
                    if closed.is_none() && self.waits(next.as_ref()).is_some() =>
                {
                    return self.cert(&current, next.as_ref()).await;
                }
                Err(fault) => {
                    self.passed.faults.extend(closed);
                    return Err(fault);
                }
            }
        }
        if let Some(closed) = closed {
            return Err(closed);
        }
        let Some(served) = self.pinned(&current.pin) else {
            return Err(Fault::Contradicts);
        };
        let list = match list {
            Ok(list) => list,
            Err(fault) => return Err(refused.unwrap_or(fault)),
        };
        for reader in Reader::ALL {
            match self.key(reader, &list, renew, &served).await {
                // The new key read the status, as the probe does.
                Ok(true) if reader == Reader::Watch && !good => {
                    self.stamp(&current)?;
                    good = true;
                }
                Ok(_) => continue,
                Err(fault) => self.passed.faults.push(fault),
            }
            // It is told by now why the watch's key was refused, or cured.
            if reader == Reader::Watch {
                refused = None;
            }
        }
        match (good, refused) {
            (true, _) => self.cert(&current, next.as_ref()).await,
            (false, refused) => refused.map_or(Ok(()), Err),
        }
    }

    /// Holds the factory's word against the record. A pin that the factory has
    /// no more leaves it at once, whatever else is wrong: somebody may have its
    /// private key. So does a waiting one that another factory's record trusts.
    /// An end is never put off. Gives the certificate that is served and the
    /// one that waits.
    ///
    /// After a renewal that was cut off behind the switch, the pin that goes is
    /// the trusted one. The one that waited is read first then, so that one
    /// write puts it in that place and no reader is stopped in between.
    async fn compared_words(&mut self) -> Result<(Cert, Option<Cert>), Fault> {
        let (show, clocks) = self.host.show(self.asked.name).await?;
        let mut road = self.road.clone();
        for held in [&mut road.pin, &mut road.waiting] {
            let Some(pin) = held.take() else { continue };
            let mut own = show.current.iter().chain(&show.next);
            match own.find(|cert| cert.pin == *pin.pin()) {
                Some(cert) if clocks.is_ok() => *held = Some(pin.ending(cert.ends)),
                Some(_) => *held = Some(pin),
                None => {}
            }
        }
        if let Some(waiting) = &road.waiting
            && let Err(fault) = self.host.is_nobodys(self.asked.name, waiting.pin())
        {
            self.passed.faults.push(fault);
            road.waiting = None;
        }
        let is_served = |pin: &Pinned| show.current.as_ref().is_some_and(|c| c.pin == *pin.pin());
        let is_open = clocks.is_ok() && !show.state.word.is_shut();
        if let (Some(_), None, Some(waiting)) = (&self.road.pin, &road.pin, &road.waiting)
            && is_open
            && is_served(waiting)
            && self.read(std::slice::from_ref(waiting)).await.is_ok()
        {
            road.pin = road.waiting.take();
        }
        if road != self.road {
            let gone = self.road.pins().filter(|p| {
                let mut left = road.pins();
                !left.any(|l| l.pin() == p.pin())
            });
            let gone: Vec<_> = gone.map(|p| Did::PinDropped(p.pin().clone())).collect();
            self.write(road)?;
            self.passed.did.extend(gone);
        }
        let Some(current) = show.current else {
            return Err(Fault::NoCertificate);
        };
        if self.pinned(&current.pin).is_none() {
            self.passed.faults.extend(clocks.err());
            return Err(Fault::StrangePin {
                pin: current.pin,
                place: Place::Current,
            });
        }
        clocks?;
        if show.state.word.is_shut() {
            return Err(Fault::PortShut(show.state.word));
        }
        // A factory that names one certificate twice has none that waits.
        let next = show.next.filter(|next| next.pin != current.pin);
        Ok((current, next))
    }

    /// The certificate that a renewal made and that is good to switch to.
    fn waits(&self, next: Option<&Cert>) -> Option<Pinned> {
        let waiting = self.road.waiting.as_ref()?;
        let good = lasts(waiting.ends(), self.host.now()) != Err(NotTaken::EndsSoon);
        (good && next?.pin == *waiting.pin()).then(|| waiting.clone())
    }

    /// Reads the status with the watch's key, where the one certificate that
    /// the factory says it serves must be shown.
    async fn probe(&self, cert: &Cert) -> Result<(), Fault> {
        let pins: Vec<Pinned> = self.pinned(&cert.pin).into_iter().collect();
        self.read(&pins).await
    }

    async fn read(&self, pins: &[Pinned]) -> Result<(), Fault> {
        let watch = &self.road.keys.watch;
        let key = self.host.watch_key(self.asked.name, watch).await?;
        let read = self.host.probe(self.asked, self.road.at, pins, &key);
        Ok(read.await?)
    }

    fn pinned(&self, pin: &CertPin) -> Option<Pinned> {
        self.road.pins().find(|p| p.pin() == pin).cloned()
    }

    /// The record, the factory's word and its port agreed just now on the
    /// certificate `shown`. A waiting one is the trusted one from here on.
    fn stamp(&mut self, shown: &Cert) -> Result<(), Fault> {
        let mut road = self.road.clone();
        if road.waiting.as_ref().is_some_and(|w| *w.pin() == shown.pin) {
            road.pin = road.waiting.take();
        }
        road.compared = self.host.now();
        self.write(road)?;
        self.passed.did.push(Did::Compared);
        Ok(())
    }

    /// Clears what the record does not name of `reader`'s keys, and gives the
    /// reader a new one when it is due. Whether it did.
    async fn key(
        &mut self,
        reader: Reader,
        list: &KeyList,
        renew: Renew,
        served: &Pinned,
    ) -> Result<bool, Fault> {
        let factory = self.asked.name;
        let old = self.road.keys.of(reader).clone();
        let row = list.standing().find(|k| k.id.as_ref() == Some(&old));
        let due = match row {
            _ if renew == Renew::All => true,
            // Whoever removes a key at the factory may do so because somebody
            // else has the private key of the certificate. A new key would go
            // to them.
            None => return Err(Fault::KeyGone(reader)),
            Some(row) => match (row.state, row.made, row.ends) {
                (KeyState::Ended, _, _) => true,
                (KeyState::Good, _, Some(ends))
                    if lasts(ends, self.host.now()) == Err(NotTaken::TooLong) =>
                {
                    return Err(Fault::KeyEnd(reader));
                }
                (KeyState::Good, Some(made), Some(ends)) => {
                    self.ends.set(reader, ends);
                    is_due(made, ends, self.host.now())
                }
                _ => return Err(Fault::KeyUnknown(reader)),
            },
        };
        self.clear(reader, list, renew == Renew::Due && !due)
            .await?;
        self.cleared += 1;
        if !due {
            return Ok(false);
        }
        Record::first_step(self.held)?;
        let known = self.road.keys.ids();
        let made = self
            .host
            .key_made(self.asked, reader, self.road.at, served, &known);
        let was_making = std::mem::replace(&mut self.is_making, true);
        let made = made.await;
        self.is_making = was_making || made.as_ref().is_err_and(Fault::is_unheard);
        let (new, ends) = made?;
        let mut road = self.road.clone();
        road.keys.set(reader, new.clone());
        self.write(road)?;
        self.ends.set(reader, ends);
        self.passed.did.push(Did::KeyRenewed(reader, new));
        if row.is_some() {
            let channel = self.host.channel(factory);
            channel.take_out(&[(reader, &old)]).await?;
        }
        let file = reader.key_file(factory, &old);
        let place = self.host.place;
        self.host
            .placed(reader, place.remove(reader, &file))
            .await?;
        Ok(true)
    }

    /// Removes the reader's keys at the factory and its files that the record
    /// does not name: a renewal that was cut off left them. With `needed` the
    /// file with the reader's own key must be good.
    async fn clear(&self, reader: Reader, list: &KeyList, needed: bool) -> Result<(), Fault> {
        let factory = self.asked.name;
        let own = self.road.keys.ids();
        let name = KeyName::new(&key_name(&self.host.mark, reader));
        let left = list.standing().filter(|k| k.name == name);
        let left = left.filter_map(|k| k.id.as_ref());
        let left = left.filter(|id| !own.contains(id)).take(CLEARED_MOST);
        let left: Vec<_> = left.map(|id| (reader, id)).collect();
        let channel = self.host.channel(factory);
        channel.take_out(&left).await?;
        let place = self.host.place;
        let files = self.host.placed(reader, place.list(reader, factory));
        let files = files.await?;
        let mine = reader.key_file(factory, self.road.keys.of(reader));
        let left = files.iter().filter(|file| {
            let id = file.rsplit_once('.').and_then(|(_, id)| KeyId::new(id));
            **file != mine && id.is_some_and(|id| reader.key_file(factory, &id) == **file)
        });
        for file in left.take(CLEARED_MOST) {
            self.host.placed(reader, place.remove(reader, file)).await?;
        }
        if needed {
            let id = self.road.keys.of(reader);
            self.host
                .placed(reader, place.holds(reader, &mine, id))
                .await?;
        }
        Ok(())
    }

    /// Renews the certificate when it is due, or goes on with a renewal that
    /// was cut off.
    async fn cert(&mut self, current: &Cert, next: Option<&Cert>) -> Result<(), Fault> {
        let now = self.host.now();
        let channel = self.host.channel(self.asked.name);
        let Some(served) = self.pinned(&current.pin) else {
            return Err(Fault::Contradicts);
        };
        let new = match self.waits(next) {
            Some(new) => new,
            None if !is_due(current.made, served.ends(), now) => {
                // One that this host did not ask for. It is served by nobody.
                return match next.filter(|next| self.pinned(&next.pin).is_none()) {
                    Some(next) => Err(Fault::StrangePin {
                        pin: next.pin.clone(),
                        place: Place::Next,
                    }),
                    None => Ok(()),
                };
            }
            None => {
                let made = channel.make_cert().await?;
                if made.place != Place::Next || made.cert.pin == current.pin {
                    return Err(Fault::Contradicts);
                }
                let now = self.host.now();
                // One that waits already keeps the end that it has.
                let mut cert = made.cert;
                if let Some(known) = self.pinned(&cert.pin) {
                    cert.ends = cert.ends.min(known.ends());
                }
                let new = Pinned::take(&cert, now).map_err(Fault::CertNotTaken)?;
                self.host.is_nobodys(self.asked.name, new.pin())?;
                self.write(HttpsRoad {
                    waiting: Some(new.clone()),
                    ..self.road.clone()
                })?;
                new
            }
        };
        if channel.switch(new.pin()).await?.pin != *new.pin() {
            return Err(Fault::Contradicts);
        }
        self.read(std::slice::from_ref(&new)).await?;
        self.write(HttpsRoad {
            pin: Some(new.clone()),
            waiting: None,
            compared: self.host.now(),
            ..self.road.clone()
        })?;
        self.passed.did.push(Did::CertRenewed(new.pin().clone()));
        Ok(())
    }
}
