//! The pass: it settles what was begun, and then sends what is to be sent.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use messages::{
    CALL, Came, Do, FactoryName, Id, Look, Made, Policy, Seconds, TicketRef, Visibility, Write,
    came, kept_out, next,
};
use messages_store::{Errand, Error, Lock, Store, WriteNo, Writing};
use tehas_ports::{Actor, At, Caller, Got, Outcome, Scope, Site, TicketKey, TicketWrites, Tickets};

use crate::{Clock, Factory, World};

/// The industry's own account, which writes all that a pass writes.
pub(crate) const US: Actor = Actor::Ours(Scope::Full);

/// What a program remembers from pass to pass, and forgets when it ends.
#[derive(Debug, Default)]
pub struct Waits {
    /// Since when this program knows each try as begun, by the steady clock.
    begun: HashMap<WriteNo, (u32, Duration)>,
    /// Since when another process has the lock, and whether that was said.
    kept_out: Option<(Duration, bool)>,
    /// Until when a factory's site is asked nothing.
    spent: HashMap<FactoryName, Seconds>,
    /// When each request was last read, by the steady clock.
    pub(crate) read: HashMap<Id, Duration>,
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
        report: Report::default(),
    };
    let again = pass.settle()?;
    pass.follow()?;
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
    pub report: Report,
}

/// What became of a write that was to be sent.
pub(crate) enum Went {
    /// It was sent, or it is over.
    On,
    /// It is not its turn, or a person has it. Nothing is counted.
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
        let steady = self.clock.steady();
        let mut again = HashSet::new();
        let mut begun = HashMap::new();
        for w in writes.read {
            let Write::Begun { tries, .. } = w.write else {
                continue;
            };
            let since = match self.waits.begun.get(&w.no) {
                Some((of, since)) if *of == tries => *since,
                _ => steady,
            };
            begun.insert(w.no, (tries, since));
            let look = Look {
                waited: seconds(steady.saturating_sub(since)),
                // What does not read proves nothing.
                found: self
                    .reads(Unread::Write(w.no.0), |pass| pass.look(&w))?
                    .flatten(),
            };
            let now = self.clock.now();
            let what = next(now, &w.write, Some(&look));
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

    /// Sends what waits, and what was looked for in vain.
    fn send(&mut self, again: &HashSet<WriteNo>) -> Result<(), Error> {
        for w in self.store.writes()?.read {
            let waits = matches!(w.write, Write::Waiting { .. });
            if !waits && !again.contains(&w.no) {
                continue;
            }
            let went = self.reads(Unread::Write(w.no.0), |pass| match w.errand {
                Errand::Issue => pass.file(&w),
                _ => pass.comment(&w),
            })?;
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
        me: &tehas_ports::AccountId,
        site_now: Option<At>,
        call: impl FnOnce(&mut dyn TicketWrites) -> Got<Made>,
    ) -> Result<Went, Error> {
        let start = messages::Start {
            at: self.clock.now(),
            site: site_now.map(At::secs),
        };
        let begun = match self.store.begin(self.lock, w, start, me) {
            Ok(begun) => begun,
            Err(Error::Changed) => return Ok(Went::Later),
            Err(Error::OtherAccount) => return Ok(Went::Not),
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

    /// A read of a factory's tickets.
    pub fn tickets<T>(
        &mut self,
        at: &Factory,
        read: impl FnOnce(&mut dyn Tickets) -> Got<T>,
    ) -> Got<T> {
        let caller = self.caller;
        self.ask(at, |site| read(site.tickets(&US, caller)?.as_mut()))
    }

    /// Any read of a factory's site. One whose budget is spent is not asked
    /// again before the time it named.
    pub fn ask<T>(&mut self, at: &Factory, read: impl FnOnce(&dyn Site) -> Got<T>) -> Got<T> {
        if let Some(until) = self.waits.spent.get(&at.name) {
            if self.clock.now() < *until {
                return Err(Outcome::Unavailable {
                    why: tehas_ports::Passing::Timeout,
                    sent: tehas_ports::Sent::No,
                });
            }
            self.waits.spent.remove(&at.name);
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

    /// Who can read a factory's repository. None: the site does not say. Err:
    /// it could not be asked, which passes.
    pub fn visibility(&mut self, of: &Factory) -> Result<Option<Visibility>, Blocked> {
        let caller = self.caller;
        let facts = self.ask(of, |site| site.code_host(&US, caller)?.facts());
        match facts {
            Ok(facts) if facts.public => Ok(Some(Visibility::Public)),
            Ok(_) => Ok(Some(Visibility::Private)),
            Err(why) if passes(&why) => Err(Blocked),
            Err(_) => Ok(None),
        }
    }

    /// The account that a pass writes as at this factory.
    pub fn me(&mut self, at: &Factory) -> Result<tehas_ports::AccountId, Blocked> {
        let caller = self.caller;
        let me = self.ask(at, |site| site.identity(&US, caller)?.me());
        me.ok().and_then(|me| me.id).ok_or(Blocked)
    }
}

/// Whether the site could not be asked. The other outcomes are its answer.
pub(crate) fn passes(why: &Outcome) -> bool {
    matches!(
        why,
        Outcome::Unavailable { .. } | Outcome::Spent { .. } | Outcome::SignedOut
    )
}

fn seconds(of: Duration) -> Seconds {
    Seconds::try_from(of.as_secs()).unwrap_or(Seconds::MAX)
}
