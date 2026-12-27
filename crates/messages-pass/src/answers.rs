//! What became of the filed requests, and the comments that tell it.

use std::collections::HashMap;
use std::num::NonZeroU32;

use messages::{
    AskedReads, FactoryName, Hit, Id, Made, News, QUIET, Read, Reads, Request, Seconds, TicketRef,
    Token, answer_text, circle, step,
};
use messages_store::{Errand, Error, Writing};
use tehas_ports::{
    AccountId, BoardAsk, Depth, Got, HappenedKind, Marker, Outcome, TicketKey, TicketState, Window,
    WithCloser,
};

use crate::Factory;
use crate::pass::{Pass, US, Unread, Went};

/// How many requests to one factory are read in a pass.
const READ: usize = 20;
/// How long a request that is over is read on, in case its issue is opened
/// again. A guess.
const AFTER: Seconds = QUIET;
/// The most comments a look reads.
const COMMENTS: NonZeroU32 = NonZeroU32::new(100).unwrap();
/// The name a hold is asked for in.
const HOLDER: &str = "industry";

type Issues = HashMap<(FactoryName, TicketKey), Got<WithCloser>>;

impl<'a> Pass<'a> {
    /// Reads the filed requests, and keeps what that changes.
    pub fn follow(&mut self) -> Result<(), Error> {
        let world = self.world;
        let requests = self.store.requests()?;
        for of in requests.unread {
            self.unread(Unread::Request(of));
        }
        let steady = self.clock.steady();
        let turn = self.turn(&requests.read);
        // Each issue is read before its history: what happens in between
        // shows in the history then.
        let of = turn.iter().map(|r| (&r.to, &r.issue));
        let issues = self.issues(of);
        let asking = turn.iter().map(|r| (&r.asking.factory, &r.asking.ticket));
        let asking = self.issues(asking);
        let mut facts = HashMap::new();
        for r in &turn {
            self.waits.read.insert(r.id, steady);
            let asked = world.factory(&r.to);
            let issue = issues.get(&(r.to.clone(), r.issue.clone()));
            let reopened = match (asked, issue) {
                (Some(at), Some(Ok(_))) => self.tickets(at, |t| {
                    let last = Window::Last(NonZeroU32::MIN);
                    t.history(&r.issue, last, Some(&[HappenedKind::Reopened]))
                }),
                (_, Some(Err(why))) => Err(why.clone()),
                _ => Err(Outcome::NotFound),
            };
            if let Some(at) = asked
                && !facts.contains_key(&at.name)
            {
                let caller = self.caller;
                let got = self.ask(at, |site| site.code_host(&US, caller)?.facts());
                facts.insert(at.name.clone(), got);
            }
            let on = asked.map(|at| at.queue.on(&r.issue)).unwrap_or_default();
            let reads = Reads {
                at: self.clock.now(),
                asking: asking.get(&(r.asking.factory.clone(), r.asking.ticket.clone())),
                asked: issue
                    .zip(facts.get(&r.to))
                    .map(|(issue, facts)| AskedReads {
                        issue,
                        reopened: &reopened,
                        facts,
                        approved: on.approved,
                        running: on.running,
                        in_review: on.in_review,
                    }),
            };
            let read = reads.reading();
            if let Some(step) = step(r, &read) {
                let row = Unread::Request(r.id.0.cast_signed());
                match self.reads(row, |pass| pass.store.moved(r, &step, &read)) {
                    Ok(Some(_)) => {}
                    Ok(None) | Err(Error::Changed) => continue,
                    Err(e) => return Err(e),
                }
            }
            if read.waits == Some(true) {
                let row = Unread::Request(r.id.0.cast_signed());
                self.reads(row, |pass| pass.store.hold(r.id))?;
            }
        }
        self.circles()
    }

    /// The requests that are read in this pass: for each asked factory the
    /// open ones first, and those that were not read for the longest time.
    fn turn(&self, all: &[Request]) -> Vec<Request> {
        let now = self.clock.now();
        let mut turn: Vec<&Request> = all
            .iter()
            .filter(|r| !r.state.ended() || now.saturating_sub(r.since) < AFTER)
            .collect();
        turn.sort_by_key(|r| (r.state.ended(), self.waits.read.get(&r.id).copied()));
        let mut of: HashMap<&FactoryName, usize> = HashMap::new();
        turn.retain(|r| {
            let taken = of.entry(&r.to).or_default();
            *taken += 1;
            *taken <= READ
        });
        turn.into_iter().cloned().collect()
    }

    /// Each ticket, with what closed it, in one question to each factory. One
    /// of a factory that is not in the settings is not there.
    fn issues<'r>(&mut self, of: impl Iterator<Item = (&'r FactoryName, &'r TicketKey)>) -> Issues {
        let world = self.world;
        let mut keys: HashMap<&FactoryName, Vec<TicketKey>> = HashMap::new();
        for (factory, key) in of {
            let keys = keys.entry(factory).or_default();
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        let mut issues = Issues::new();
        for (name, keys) in keys {
            let Some(at) = world.factory(name) else {
                continue;
            };
            let got = self.tickets(at, |t| Ok(t.several_with_closers(&keys)));
            for key in keys {
                let one = match &got {
                    Ok(all) => {
                        let one = all.iter().find(|(of, _)| *of == key);
                        one.map_or(Err(Outcome::NotFound), |(_, got)| got.clone())
                    }
                    Err(why) => Err(why.clone()),
                };
                // One question for them all: its budget is told by each.
                self.heard(at, &one);
                issues.insert((name.clone(), key), one);
            }
        }
        issues
    }

    /// Tickets that wait on each other, told once for each circle.
    fn circles(&mut self) -> Result<(), Error> {
        let requests = self.store.requests()?;
        let open = requests.read.iter().filter(|r| !r.state.ended());
        let mut waits: Vec<(TicketRef, TicketRef)> =
            open.map(|r| (r.asking.clone(), r.filed())).collect();
        waits.extend(self.world.blocked.iter().cloned());
        let found = circle(&waits);
        // With a request that does not read, none found is not none there.
        let known = found.is_some() || requests.unread.is_empty();
        if known && found != self.waits.circle {
            self.report.circle.clone_from(&found);
            self.waits.circle = found;
        }
        Ok(())
    }

    /// Sends the comment of a filed request.
    pub fn comment(&mut self, w: &Writing) -> Result<Went, Error> {
        let world = self.world;
        let Some(r) = self.request(w.message)? else {
            return Ok(Went::Later);
        };
        let Some((at, key)) = self.place(w, &r) else {
            return Ok(Went::Not);
        };
        let Ok(me) = self.me(at) else {
            return Ok(Went::Not);
        };
        let Ok(ticket) = self.ticket(at, &key) else {
            return Ok(Went::Not);
        };
        let (text, markers) = if w.errand == Errand::Hold {
            if ticket.state != TicketState::Open {
                return Ok(Went::Later);
            }
            match at.queue.on(&key).running {
                Some(false) => {}
                // A cycle that runs is never stopped.
                Some(true) => return Ok(Went::Later),
                None => return Ok(Went::Not),
            }
            let (text, marker) = queue::ticket::hold(HOLDER, &hold_reason(w.token), &[]);
            (text, vec![marker])
        } else {
            let asked = world.factory(&r.to);
            let issue = match asked.map(|at| self.ticket(at, &r.issue)) {
                Some(Ok(issue)) => Some(issue.link),
                // It is not shown to us, and goes without the link.
                Some(Err(Outcome::NotFound | Outcome::Forbidden)) | None => None,
                Some(Err(_)) => return Ok(Went::Not),
            };
            // The last thing that is read: who can read what is sent now.
            let mut side = |name| match world.factory(name) {
                Some(at) => self.visibility(at),
                None => Ok(None),
            };
            let (Ok(from), Ok(to)) = (side(&r.asking.factory), side(&r.to)) else {
                return Ok(Went::Not);
            };
            let news = match &w.errand {
                Errand::Came(state) => News::Came(state),
                Errand::Follows => News::Follows,
                Errand::NotNeeded => News::NotNeeded,
                Errand::Issue | Errand::Hold => return Ok(Went::Later),
            };
            let Some(text) = answer_text(news, w.token, from, to, issue.as_ref()) else {
                return Ok(Went::Later);
            };
            (text, Vec::<Marker>::new())
        };
        self.call(w, at, &me, Some(ticket.updated), |writes| {
            let posted = writes.note(&key, &text, &markers)?;
            Ok(Made::Comment(posted.id))
        })
    }

    /// Our own comments on the ticket of `w` since `since`.
    pub fn comments(
        &mut self,
        w: &Writing,
        by: &AccountId,
        since: Option<Seconds>,
    ) -> Result<Read<Vec<Hit>>, Error> {
        let Some(r) = self.request(w.message)? else {
            return Ok(None);
        };
        let Some((at, key)) = self.place(w, &r) else {
            return Ok(None);
        };
        let caller = self.caller;
        let ask = BoardAsk::new(Depth::Last { notes: COMMENTS });
        let Ok(item) = self.ask(at, |site| site.board(&US, caller)?.work_item(&key, &ask)) else {
            return Ok(None);
        };
        let took = item.ticket_comments();
        let line = w.token.line();
        let own = took.items.iter().filter(|c| {
            let author = c.author.as_ref().and_then(|a| a.id.as_ref());
            author == Some(by)
        });
        let hits: Vec<Hit> = own
            .map(|c| Hit {
                made: Made::Comment(c.id.clone()),
                // A hold's first line has words of the queue around it.
                token: c.body.lines().next().is_some_and(|l| l.contains(&line)),
                title: false,
            })
            .collect();
        let oldest = took.items.first().map(|c| c.created.secs());
        let whole = !took.more || oldest.zip(since).is_some_and(|(at, since)| at < since);
        // One that is found is found, whatever was not read.
        Ok((whole || hits.iter().any(|h| h.token)).then_some(hits))
    }

    /// One that is there and does not read is an error, and not none.
    fn request(&self, of: Id) -> Result<Option<Request>, Error> {
        let all = self.store.requests()?;
        if all.unread.contains(&of.0.cast_signed()) {
            return Err(Error::Unreadable(format!("request {}", of.0)));
        }
        Ok(all.read.into_iter().find(|r| r.id == of))
    }

    /// Where the comment stands. None: that factory is not in the settings.
    fn place(&self, w: &Writing, r: &Request) -> Option<(&'a Factory, TicketKey)> {
        let world = self.world;
        if w.errand == Errand::NotNeeded {
            Some((world.factory(&r.to)?, r.issue.clone()))
        } else {
            let asking = &r.asking;
            Some((world.factory(&asking.factory)?, asking.ticket.clone()))
        }
    }
}

/// It names nobody: others may read the ticket.
fn hold_reason(token: Token) -> String {
    format!(
        "{}. This ticket asked another factory for a change, and waits for it.",
        token.line()
    )
}
