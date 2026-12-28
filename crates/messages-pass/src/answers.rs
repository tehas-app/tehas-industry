//! What became of the filed requests, and the comments that tell it.

use std::collections::{HashMap, HashSet};
use std::num::NonZeroU32;

use messages::{
    AskedReads, FactoryName, Hit, Id, Item, Made, News, QUIET, Read, Reads, Request, Seconds,
    State, TicketRef, Token, answer_text, circle, stands, step,
};
use messages_store::{Errand, Error, Writing};
use tehas_ports::{
    AccountId, Act, At, BoardAsk, Depth, Got, Happened, HappenedKind, Mark, Marker, Outcome,
    TicketDigest, TicketKey, TicketState, Window, WithCloser,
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

/// The most tickets that one question names.
const KEYS: usize = 50;
/// The most events of its marks that are read of a ticket.
const MARKS: NonZeroU32 = NonZeroU32::new(100).unwrap();

type Issues = HashMap<(FactoryName, TicketKey), Got<WithCloser>>;

impl<'a> Pass<'a> {
    /// Reads the filed requests, and keeps what that changes.
    pub fn follow(&mut self) -> Result<(), Error> {
        let requests = self.store.requests()?;
        for of in requests.unread {
            self.unread(Unread::Request(of));
        }
        let writes = self.store.writes()?.read;
        let telling: HashSet<Id> = writes.iter().map(|w| w.message).collect();
        let there: HashSet<Id> = requests.read.iter().map(|r| r.id).collect();
        self.waits.read.retain(|id, _| there.contains(id));
        let turn = self.turn(&requests.read, &telling);
        let mut issues = Issues::new();
        for r in &turn {
            let row = Unread::Request(r.id.0.cast_signed());
            self.reads(row, |pass| pass.one(r, &turn, &mut issues))?;
            if self.full {
                break;
            }
        }
        self.circles()
    }

    /// Reads one request, and keeps the step that this reading makes.
    fn one(&mut self, r: &Request, turn: &[Request], issues: &mut Issues) -> Result<(), Error> {
        let world = self.world;
        let (asked, asker) = (world.factory(&r.to), world.factory(&r.asking.factory));
        // The issue is read before its history: what happens in between
        // shows in the history then.
        let issue = asked.map(|at| self.issue(at, &r.issue, turn, issues));
        let reopened = match (asked, &issue) {
            (Some(at), Some(Ok(_))) => self.tickets(at, |t| {
                let last = Window::Last(NonZeroU32::MIN);
                t.history(&r.issue, last, Some(&[HappenedKind::Reopened]))
            }),
            (_, Some(Err(why))) => Err(why.clone()),
            _ => Err(Outcome::NotFound),
        };
        let asking = asker.map(|at| self.issue(at, &r.asking.ticket, turn, issues));
        let digest = |got: &Got<WithCloser>| got.as_ref().ok().map(|t| t.digest.clone());
        let facts = asked.map(|at| self.facts(at));
        let is = facts.as_ref().zip(issue.as_ref());
        let is = is.and_then(|(facts, issue)| r.item.is(facts, digest(issue).as_ref()));
        let asking_is = asker.zip(asking.as_ref()).and_then(|(at, ticket)| {
            let facts = self.facts(at);
            r.asker.item.is(&facts, digest(ticket).as_ref())
        });
        if self.full {
            return Ok(());
        }
        let on = asked.map(|at| at.queue.on(&r.issue)).unwrap_or_default();
        let reads = Reads {
            at: self.clock.now(),
            asking: asking.as_ref(),
            asking_is,
            asked: issue
                .as_ref()
                .zip(facts.as_ref())
                .map(|(issue, facts)| AskedReads {
                    issue,
                    is,
                    reopened: &reopened,
                    facts,
                    approved: on.approved,
                    running: on.running,
                    in_review: on.in_review,
                }),
        };
        let read = reads.reading();
        self.waits.read.insert(r.id, self.clock.steady());
        let mut now = r.clone();
        let id = issue.as_ref().and_then(digest).and_then(|d| d.stable_id);
        if let (Some(true), None, Some(id)) = (is, &r.item.id, id) {
            now = match self.store.found(&now, &id) {
                Err(Error::Changed) => return Ok(()),
                found => found?,
            };
        }
        if let Some(step) = step(&now, &read) {
            now = match self.store.moved(&now, &step, &read) {
                Err(Error::Changed) => return Ok(()),
                moved => moved?,
            };
        }
        // One that was opened and closed again since makes another step in
        // the next pass, and until then nothing is told.
        self.stand.insert(now.id, stands(&now, &read));
        if read.waits == Some(true) {
            self.store.hold(now.id)?;
        }
        Ok(())
    }

    /// The requests that are read in this pass: for each asked factory the
    /// open ones and those with something to tell first, and of these the
    /// ones that were not read for the longest time.
    fn turn(&self, all: &[Request], telling: &HashSet<Id>) -> Vec<Request> {
        let now = self.clock.now();
        let over = |r: &Request| r.state.ended() && !telling.contains(&r.id);
        let mut turn: Vec<&Request> = all
            .iter()
            .filter(|r| !over(r) || now.saturating_sub(r.since) < AFTER)
            .collect();
        turn.sort_by_key(|r| (over(r), self.waits.read.get(&r.id).copied()));
        let mut of: HashMap<&FactoryName, usize> = HashMap::new();
        turn.retain(|r| {
            let taken = of.entry(&r.to).or_default();
            *taken += 1;
            *taken <= READ
        });
        turn.into_iter().cloned().collect()
    }

    /// A ticket with what closed it. The first question to a factory names
    /// the other tickets of this pass there too.
    fn issue(
        &mut self,
        at: &Factory,
        key: &TicketKey,
        turn: &[Request],
        issues: &mut Issues,
    ) -> Got<WithCloser> {
        let of = |key: &TicketKey| (at.name.clone(), key.clone());
        if let Some(got) = issues.get(&of(key)) {
            return got.clone();
        }
        let mut keys = vec![key.clone()];
        for r in turn {
            let own = [(&r.to, &r.issue), (&r.asking.factory, &r.asking.ticket)];
            for (factory, other) in own {
                let new = *factory == at.name
                    && !keys.contains(other)
                    && !issues.contains_key(&of(other));
                if new && keys.len() < KEYS {
                    keys.push(other.clone());
                }
            }
        }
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
            issues.insert(of(&key), one);
        }
        issues
            .get(&of(key))
            .cloned()
            .unwrap_or(Err(Outcome::NotFound))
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

    /// Sends a comment, if what it says is true now.
    pub fn comment(&mut self, w: &Writing) -> Result<Went, Error> {
        if let Errand::NotFiled(why) = &w.errand {
            return self.told(w, News::NotFiled(why.as_ref()), None);
        }
        let Some(r) = self.request(w.message)? else {
            return Ok(Went::Later);
        };
        if !still(w, &r) {
            return self.past(w);
        }
        let hold = w.errand == Errand::Hold;
        match self.stand.get(&r.id) {
            Some(Some(true)) => {}
            // It was not read, and what is kept of it may be old.
            None => return Ok(Went::Turn),
            // The request itself is told when it cannot be read for long.
            _ if hold => return Ok(Went::Later),
            _ => return Ok(Went::Not),
        }
        match &w.errand {
            Errand::Came(state) => self.told(w, News::Came(state), Some(&r)),
            Errand::Follows => self.told(w, News::Follows, Some(&r)),
            Errand::NotNeeded => self.told(w, News::NotNeeded, Some(&r)),
            Errand::Hold => self.held(w, &r),
            Errand::Issue | Errand::NotFiled(_) => Ok(Went::Later),
        }
    }

    /// Tells `news` where `w` stands.
    fn told(&mut self, w: &Writing, news: News, r: Option<&Request>) -> Result<Went, Error> {
        let world = self.world;
        let Some(place) = self.place(w)? else {
            return Ok(Went::Not);
        };
        let Some((me, ticket)) = self.there(w, &place)? else {
            return Ok(Went::Not);
        };
        let asked = r.and_then(|r| Some((world.factory(&r.to)?, r)));
        let mut link = None;
        if let Some((at, r)) = asked
            && r.state != State::Unreachable
        {
            match self.ticket(at, &r.issue) {
                Ok(issue) => {
                    let is = r.item.is(&self.facts(at), Some(&issue));
                    link = (is == Some(true)).then_some(issue.link);
                }
                // It is not shown to us, and goes without the link.
                Err(Outcome::NotFound | Outcome::Forbidden) => {}
                Err(_) => return Ok(Went::Not),
            }
        }
        // Who can read what is sent now.
        let asker = self.asker(w)?.and_then(|of| world.factory(&of));
        let sides = [asker, asked.map(|(at, _)| at)];
        let sides: Vec<&Factory> = sides.into_iter().flatten().collect();
        if !self.read_again(&sides) {
            return Ok(Went::Not);
        }
        let mut side = |at: Option<&Factory>| match at {
            Some(at) => self.visibility(at),
            None => Ok(None),
        };
        let (Ok(from), Ok(to)) = (side(asker), side(asked.map(|(at, _)| at))) else {
            return Ok(Went::Not);
        };
        let Some(text) = answer_text(news, w.token, from, to, link.as_ref()) else {
            return self.past(w);
        };
        self.post(w, &place, &me, &ticket, &text, &[])
    }

    /// Holds the asking ticket, unless a person released it since it asked.
    fn held(&mut self, w: &Writing, r: &Request) -> Result<Went, Error> {
        let Some(place) = self.place(w)? else {
            return Ok(Went::Not);
        };
        match place.at.queue.on(&place.key).running {
            Some(false) => {}
            // A cycle that runs is never stopped.
            Some(true) => return Ok(Went::Later),
            None => return Ok(Went::Not),
        }
        let Some((me, ticket)) = self.there(w, &place)? else {
            return Ok(Went::Not);
        };
        if ticket.state != TicketState::Open {
            return Ok(Went::Later);
        }
        match self.released(&place, r.asker.seen) {
            Some(false) => {}
            Some(true) => return self.past(w),
            None => return Ok(Went::Not),
        }
        let (text, marker) = queue::ticket::hold(HOLDER, &hold_reason(w.token), &[]);
        self.post(w, &place, &me, &ticket, &text, &[marker])
    }

    /// Whether a person gave the ticket free after `since`, by the site's
    /// clock. None: that was not read, or not far enough back.
    fn released(&mut self, place: &Place, since: Seconds) -> Read<bool> {
        let took = self.tickets(place.at, |t| {
            let last = Window::Last(MARKS);
            t.history(&place.key, last, Some(&[HappenedKind::Marked]))
        });
        let took = took.ok()?;
        let later = |at: Option<At>| at.is_none_or(|at| at.secs() > since);
        let free = took.items.iter().any(|e| {
            e.what == Happened::Marked(Mark::Act(Act::Approve))
                && queue::ticket::releases(e.by.as_ref())
                && later(e.at)
        });
        let cut = took.more && took.items.first().is_none_or(|e| later(e.at));
        if free {
            Some(true)
        } else {
            (!cut).then_some(false)
        }
    }

    fn post(
        &mut self,
        w: &Writing,
        place: &Place,
        me: &AccountId,
        ticket: &TicketDigest,
        text: &str,
        markers: &[Marker],
    ) -> Result<Went, Error> {
        self.call(w, place.at, me, Some(ticket.updated), |writes| {
            let posted = writes.note(&place.key, text, markers)?;
            Ok(Made::Comment(posted.id))
        })
    }

    /// Who we are there, and the ticket as it is now. None: it was not read,
    /// or another ticket stands there.
    fn there(
        &mut self,
        w: &Writing,
        place: &Place,
    ) -> Result<Option<(AccountId, TicketDigest)>, Error> {
        let (Ok(me), Ok(ticket)) = (self.me(place.at), self.ticket(place.at, &place.key)) else {
            return Ok(None);
        };
        let is = match &place.item {
            Some(item) => item.is(&self.facts(place.at), Some(&ticket)),
            None => match self.store.message(w.message)? {
                Some(m) => self.asks(&m, None, place.at, &ticket)?,
                None => None,
            },
        };
        Ok((is == Some(true)).then_some((me, ticket)))
    }

    /// Our own comments on the ticket of `w` since `since`.
    pub fn comments(
        &mut self,
        w: &Writing,
        by: &AccountId,
        since: Option<Seconds>,
    ) -> Result<Read<Vec<Hit>>, Error> {
        let Some(Place { at, key, item }) = self.place(w)? else {
            return Ok(None);
        };
        // A list of another ticket says nothing of it.
        if self.same_project(at, item.as_ref()) != Some(true) {
            return Ok(None);
        }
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

    /// The factory whose ticket asked.
    fn asker(&self, w: &Writing) -> Result<Option<FactoryName>, Error> {
        let m = self.store.message(w.message)?;
        Ok(m.and_then(|m| m.put.about).map(|asking| asking.factory))
    }

    /// Where the comment stands. None: that factory is not in the settings.
    fn place(&self, w: &Writing) -> Result<Option<Place<'a>>, Error> {
        let world = self.world;
        let (of, item) = if w.errand == Errand::NotNeeded {
            let Some(r) = self.request(w.message)? else {
                return Ok(None);
            };
            (r.filed(), Some(r.item))
        } else {
            let m = self.store.message(w.message)?;
            let asking = m.and_then(|m| Some((m.put.about?, m.asker)));
            let Some((asking, asker)) = asking else {
                return Ok(None);
            };
            (asking, asker.map(|asker| asker.item))
        };
        Ok(world.factory(&of.factory).map(|at| Place {
            at,
            key: of.ticket,
            item,
        }))
    }
}

/// The ticket that a comment stands on.
struct Place<'a> {
    at: &'a Factory,
    key: TicketKey,
    /// None: the ticket was never read for its request.
    item: Option<Item>,
}

/// Whether what `w` says is true of the request as it is kept.
fn still(w: &Writing, r: &Request) -> bool {
    let open = !r.state.ended() && r.state != State::Unreachable;
    w.last
        && match &w.errand {
            Errand::Hold => !r.state.ended(),
            Errand::Came(State::Sent) | Errand::Follows => open,
            Errand::Came(state) => r.state == *state,
            Errand::NotNeeded => r.state == State::Withdrawn,
            Errand::Issue | Errand::NotFiled(_) => true,
        }
}

/// It names nobody: others may read the ticket.
fn hold_reason(token: Token) -> String {
    format!(
        "{}. This ticket asked another factory for a change, and waits for it.",
        token.line()
    )
}
