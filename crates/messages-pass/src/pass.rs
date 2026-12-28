//! The pass: it settles what was begun, reads what became of the requests,
//! and then sends what is to be sent.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use messages::{
    CALL, Came, Do, FactoryName, Id, Item, Look, Made, Policy, Read, Seconds, Side, TicketRef,
    Visibility, Write, came, kept_out, next,
};
use messages_store::{Errand, Error, Fate, Lock, Store, WriteNo, Writing};
use tehas_ports::{
    AccountId, Actor, At, Caller, Facts, Got, Outcome, Passing, Scope, Sent, Site, TicketKey,
    TicketWrites, Tickets,
};

use crate::file::Basis;
use crate::{Clock, Factory, World};

/// The industry's own account, which writes all that a pass writes.
pub(crate) const US: Actor = Actor::Ours(Scope::Full);

/// The most calls that one pass makes, over all sites. What did not fit goes
/// first in the next one. A guess: a pass comes every two minutes, and one
/// account shares its budget with all that reads the same sites.
pub const CALLS: u32 = 200;
/// What of these the looks may use, and the reads of the requests after them.
/// So neither keeps what is new from going.
const LOOKS: u32 = CALLS / 4;
const READS: u32 = CALLS * 3 / 4;

/// What a program remembers from pass to pass, and forgets when it ends.
#[derive(Debug, Default)]
pub struct Waits {
    /// Since when this program knows each try as begun, by the steady clock.
    begun: HashMap<WriteNo, (u32, Duration)>,
    /// Since when another process has the lock, and whether that was said.
    kept_out: Option<(Duration, bool)>,
    /// Until when a factory's site is asked nothing.
    spent: HashMap<FactoryName, Seconds>,
    /// When each write was last looked for, by the steady clock, and when it
    /// was last to go.
    looked: HashMap<WriteNo, Duration>,
    tried: HashMap<WriteNo, Duration>,
    /// When each request was last read, by the same clock.
    pub(crate) read: HashMap<Id, Duration>,
    /// What each draft that waits for a person was last judged by, and when.
    pub(crate) drafts: HashMap<Id, (Basis, Duration)>,
    /// The circle that was told last.
    pub(crate) circle: Option<Vec<TicketRef>>,
}

/// What a pass did, for the log. What a person is to be told is among the
/// store's notices, and only the lock is not: nothing can be kept without it.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Another process has had the lock for very long. Said once.
    pub kept_out: bool,
    pub filed: Vec<(Id, TicketKey)>,
    /// What nothing was done with, as its row or another one of its message
    /// does not read.
    pub unread: Vec<Unread>,
    /// Tickets that wait on each other in a circle. Said once.
    pub circle: Option<Vec<TicketRef>>,
    /// How many calls it made, [`CALLS`] at the most.
    pub calls: u32,
}

/// A row that does not read, by its number in the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unread {
    Write(i64),
    Request(i64),
}

/// One pass. An error is the store's, and ends it: what was begun stays so,
/// and the next pass looks for it.
pub fn once(
    world: &World,
    store: &mut Store,
    policy: &Policy,
    caller: Caller,
    clock: &dyn Clock,
    waits: &mut Waits,
) -> Result<Report, Error> {
    let Some(lock) = store.lock()? else {
        let (since, said) = waits.kept_out.get_or_insert((clock.steady(), false));
        let long = kept_out(seconds(clock.steady().saturating_sub(*since)));
        let tell = long && !*said;
        *said |= tell;
        return Ok(Report {
            kept_out: tell,
            ..Report::default()
        });
    };
    waits.kept_out = None;
    let mut pass = Pass {
        world,
        store,
        lock: &lock,
        policy,
        caller,
        clock,
        waits,
        filed_to: HashSet::new(),
        facts: HashMap::new(),
        mes: HashMap::new(),
        stand: HashMap::new(),
        most: LOOKS,
        full: false,
        report: Report::default(),
    };
    let again = pass.settle()?;
    pass.may_use(READS);
    pass.follow()?;
    pass.may_use(CALLS);
    pass.send(&again)?;
    Ok(pass.report)
}

pub(crate) struct Pass<'a> {
    pub world: &'a World,
    pub store: &'a mut Store,
    pub lock: &'a Lock,
    pub policy: &'a Policy,
    pub caller: Caller,
    pub clock: &'a dyn Clock,
    pub waits: &'a mut Waits,
    /// Whom an issue was sent to in this pass.
    pub filed_to: HashSet<FactoryName>,
    /// What was read of each factory in this pass.
    facts: HashMap<FactoryName, Got<Facts>>,
    mes: HashMap<FactoryName, Got<AccountId>>,
    /// The requests that were read in this pass, and whether what is kept of
    /// each is so now. None: that cannot be told.
    pub stand: HashMap<Id, Read<bool>>,
    /// How many calls may be made by now, and whether one was not made for it.
    most: u32,
    pub full: bool,
    pub report: Report,
}

/// What became of a write that was to be sent.
pub(crate) enum Went {
    /// It was sent, or it is over.
    On,
    /// It is not its turn, and it keeps its place.
    Turn,
    /// It cannot go yet, or a person has it. Nothing is counted.
    Later,
    /// Something that passes stood in the way.
    Not,
}

/// Something that passes stood in the way of a read.
pub(crate) struct Blocked;

impl Pass<'_> {
    /// Looks for each write that was begun. Gives those that are known as not
    /// made, and may go again.
    fn settle(&mut self) -> Result<HashSet<WriteNo>, Error> {
        let writes = self.store.writes()?;
        for no in writes.unread {
            self.unread(Unread::Write(no));
        }
        let mut writes = writes.read;
        let there: HashSet<WriteNo> = writes.iter().map(|w| w.no).collect();
        let of: HashSet<Id> = writes.iter().map(|w| w.message).collect();
        self.waits.drafts.retain(|id, _| of.contains(id));
        self.waits.looked.retain(|no, _| there.contains(no));
        self.waits.tried.retain(|no, _| there.contains(no));
        writes.sort_by_key(|w| self.waits.looked.get(&w.no).copied());
        let steady = self.clock.steady();
        let mut again = HashSet::new();
        let mut begun = HashMap::new();
        for w in writes {
            let Write::Begun { tries, .. } = w.write else {
                continue;
            };
            let since = match self.waits.begun.get(&w.no) {
                Some((of, since)) if *of == tries => *since,
                _ => steady,
            };
            begun.insert(w.no, (tries, since));
            if self.full {
                continue;
            }
            // What does not read proves nothing.
            let found = self
                .reads(Unread::Write(w.no.0), |pass| pass.look(&w))?
                .flatten();
            if self.full && found.is_none() {
                continue;
            }
            self.waits.looked.insert(w.no, steady);
            let look = Look {
                waited: seconds(steady.saturating_sub(since)),
                found,
            };
            let what = next(self.clock.now(), &w.write, Some(&look));
            if what == Do::Send {
                again.insert(w.no);
            }
            if let Some(new) = w.write.settled(&what) {
                let twice = matches!(what, Do::Record { twice: true, .. });
                self.save(&w, &new, twice)?;
            }
        }
        self.waits.begun = begun;
        Ok(again)
    }

    pub fn unread(&mut self, row: Unread) {
        if !self.report.unread.contains(&row) {
            self.report.unread.push(row);
        }
    }

    /// What was done for `row`, or None when a row of its message does not
    /// read. That is not taken for a row that is not there, and it does not
    /// end the pass for the others.
    pub fn reads<T>(
        &mut self,
        row: Unread,
        what: impl FnOnce(&mut Self) -> Result<T, Error>,
    ) -> Result<Option<T>, Error> {
        match what(self) {
            Ok(got) => Ok(Some(got)),
            Err(Error::Unreadable(_)) => {
                self.unread(row);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Sends what waits, and what was looked for in vain, the one that was
    /// not tried for the longest time first.
    fn send(&mut self, again: &HashSet<WriteNo>) -> Result<(), Error> {
        let mut writes = self.store.writes()?.read;
        writes.sort_by_key(|w| self.waits.tried.get(&w.no).copied());
        let steady = self.clock.steady();
        for w in writes {
            if self.full {
                break;
            }
            let waits = matches!(w.write, Write::Waiting { .. });
            if !waits && !again.contains(&w.no) {
                continue;
            }
            let went = self.reads(Unread::Write(w.no.0), |pass| match w.errand {
                Errand::Issue => pass.file(&w),
                _ => pass.comment(&w),
            })?;
            let on = matches!(went, Some(Went::On));
            if matches!(went, Some(Went::Turn)) || (self.full && !on) {
                continue;
            }
            self.waits.tried.insert(w.no, steady);
            if matches!(went, Some(Went::Not))
                && let Some(new) = w.write.unsent(self.clock.now())
            {
                self.save(&w, &new, false)?;
            }
        }
        Ok(())
    }

    /// Keeps `w` as begun, makes the call and keeps its answer.
    pub fn call(
        &mut self,
        w: &Writing,
        at: &Factory,
        me: &AccountId,
        site_now: Option<At>,
        call: impl FnOnce(&mut dyn TicketWrites) -> Got<Made>,
    ) -> Result<Went, Error> {
        // What is kept of it says where to look for it.
        let Ok(project) = self.facts(at).as_ref().map(Item::project) else {
            return Ok(Went::Not);
        };
        if !self.counted() {
            return Ok(Went::Turn);
        }
        let start = messages::Start {
            at: self.clock.now(),
            site: site_now.map(At::secs),
        };
        let begun = match self.store.begin(self.lock, w, start, me, &project) {
            Ok(begun) => begun,
            Err(Error::Changed) => return Ok(Went::Later),
            Err(Error::OtherAccount | Error::OtherProject) => return Ok(Went::Not),
            Err(e) => return Err(e),
        };
        let until = At::new(self.clock.now().saturating_add(CALL));
        let site = at.site.until(until);
        let got = site
            .ticket_writes(&US, self.caller)
            .and_then(|mut writes| call(writes.as_mut()));
        let came = came(&got);
        self.heard(at, &got);
        let Write::Begun { tries, .. } = begun.write else {
            return Ok(Went::On);
        };
        if let Some(new) = begun.write.after(tries, &came, self.clock.now()) {
            self.save(&begun, &new, false)?;
        }
        if let (Errand::Issue, Came::Made(Made::Issue(issue))) = (&w.errand, came) {
            self.report.filed.push((w.message, issue));
        }
        Ok(Went::On)
    }

    pub fn save(&mut self, was: &Writing, new: &Write, twice: bool) -> Result<(), Error> {
        let now = self.clock.now();
        self.store.save(self.lock, was, new, twice, now)
    }

    /// Ends a write whose words are not true any more.
    pub fn past(&mut self, w: &Writing) -> Result<Went, Error> {
        if let Some(over) = w.write.past() {
            self.save(w, &over, false)?;
        }
        Ok(Went::On)
    }

    /// From now on this many calls may be made in all.
    fn may_use(&mut self, most: u32) {
        self.most = most;
        self.full = false;
    }

    /// Counts one call more, if there is room for it.
    fn counted(&mut self) -> bool {
        self.full |= self.report.calls >= self.most;
        if !self.full {
            self.report.calls += 1;
        }
        !self.full
    }

    /// A read of a factory's tickets.
    pub fn tickets<T>(
        &mut self,
        at: &Factory,
        read: impl FnOnce(&mut dyn Tickets) -> Got<T>,
    ) -> Got<T> {
        let caller = self.caller;
        self.ask(at, |site| read(site.tickets(&US, caller)?.as_mut()))
    }

    /// Any read of a factory's site, one call each. One whose budget is spent
    /// is not asked again before the time it named.
    pub fn ask<T>(&mut self, at: &Factory, read: impl FnOnce(&dyn Site) -> Got<T>) -> Got<T> {
        let not_asked = Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No,
        });
        if let Some(until) = self.waits.spent.get(&at.name) {
            if self.clock.now() < *until {
                return not_asked;
            }
            self.waits.spent.remove(&at.name);
        }
        if !self.counted() {
            return not_asked;
        }
        let got = read(at.site.as_ref());
        self.heard(at, &got);
        got
    }

    /// Remembers until when a site has no budget left.
    pub fn heard<T>(&mut self, at: &Factory, got: &Got<T>) {
        if let Err(Outcome::Spent { until, .. }) = got {
            self.waits.spent.insert(at.name.clone(), until.secs());
        }
    }

    /// What the site says of a factory's repository, read once in a pass, and
    /// again only for what goes ([`Pass::read_again`]).
    pub fn facts(&mut self, of: &Factory) -> Got<Facts> {
        if let Some(facts) = self.facts.get(&of.name) {
            return facts.clone();
        }
        let caller = self.caller;
        let facts = self.ask(of, |site| site.code_host(&US, caller)?.facts());
        if !self.full {
            self.facts.insert(of.name.clone(), facts.clone());
        }
        facts
    }

    /// Reads the facts of these once more, right before something goes to
    /// one of them. False: that could not be asked, or one of them has another
    /// project now than earlier in this pass.
    pub fn read_again(&mut self, of: &[&Factory]) -> bool {
        of.iter().all(|at| {
            let was = self.facts.remove(&at.name);
            match (was, self.facts(at)) {
                (_, Err(why)) => !passes(&why),
                (Some(Ok(was)), Ok(now)) => Item::project(&was).is_in(&Item::project(&now)),
                (_, Ok(_)) => true,
            }
        })
    }

    /// Who can read a factory's repository. None: the site does not say. Err:
    /// it could not be asked, which passes.
    pub fn visibility(&mut self, of: &Factory) -> Result<Option<Visibility>, Blocked> {
        match self.facts(of) {
            Ok(facts) if facts.public => Ok(Some(Visibility::Public)),
            Ok(_) => Ok(Some(Visibility::Private)),
            Err(why) if passes(&why) => Err(Blocked),
            Err(_) => Ok(None),
        }
    }

    /// One side of a message as it is now. Err: it could not be asked.
    pub fn side(&mut self, of: &Factory) -> Result<Side, Blocked> {
        match self.facts(of) {
            Err(why) if passes(&why) => Err(Blocked),
            facts => Ok(Side::read(&facts)),
        }
    }

    /// The account that a pass writes as at this factory, read once in it.
    pub fn me(&mut self, at: &Factory) -> Result<AccountId, Blocked> {
        if let Some(me) = self.mes.get(&at.name) {
            return me.clone().map_err(|_| Blocked);
        }
        let caller = self.caller;
        let me = self.ask(at, |site| {
            let me = site.identity(&US, caller)?.me()?;
            me.id.ok_or(Outcome::NotFound)
        });
        if !self.full {
            self.mes.insert(at.name.clone(), me.clone());
        }
        me.map_err(|_| Blocked)
    }

    /// Whether `kept` is of the project that this factory has now, or None.
    pub fn same_project(&mut self, at: &Factory, kept: Option<&Item>) -> Option<bool> {
        kept?.is(&self.facts(at), None)
    }

    /// Whether a draft waits for a person, and nothing changed since it was
    /// last judged.
    pub fn rests(&mut self, of: Id, fate: &Fate, by: &Basis) -> bool {
        let steady = self.clock.steady();
        matches!(fate, Fate::Asks(_))
            && self.waits.drafts.get(&of).is_some_and(|(was, at)| {
                was == by && seconds(steady.saturating_sub(*at)) < crate::file::LOOK_AGAIN
            })
    }
}

/// Whether the site could not be asked. The other outcomes are its answer.
pub(crate) fn passes(why: &Outcome) -> bool {
    matches!(
        why,
        Outcome::Unavailable { .. } | Outcome::Spent { .. } | Outcome::SignedOut
    )
}

pub(crate) fn seconds(of: Duration) -> Seconds {
    Seconds::try_from(of.as_secs()).unwrap_or(Seconds::MAX)
}
