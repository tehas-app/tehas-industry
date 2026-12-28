//! Filing the issue of a request: all that is read for it, right before, and
//! then the one call.

use std::num::NonZeroU32;

use messages::{
    Asker, FactoryName, Inbox, Item, Made, Policy, Press, Put, Read, Receiver, Refusal, Seconds,
    Sending, Sides, Token, Verdict, Visibility, Way, request_text, way,
};
use messages_store::{Error, Message, Pressed, Writing};
use tehas_ports::{
    AccountKind, Body, Filter, NewTicket, Outcome, Priority, ProjectName, TicketDigest, TicketKey,
    TicketState,
};

use crate::Factory;
use crate::pass::{Blocked, Pass, US, Went};

/// How long a draft that waits for a person is left alone when nothing here
/// changed. The site does not tell that its ticket was closed, and its
/// request counts against the limits until that is seen.
pub(crate) const LOOK_AGAIN: Seconds = 24 * 60 * 60;

/// All that a verdict hangs on and that is known without a call.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Basis {
    pressed: Option<Pressed>,
    inbox: Option<Inbox>,
    policy: Policy,
    projects: Vec<(FactoryName, ProjectName)>,
}

impl Pass<'_> {
    pub fn file(&mut self, w: &Writing) -> Result<Went, Error> {
        let world = self.world;
        let Some(m) = self.store.message(w.message)? else {
            return Ok(Went::Later);
        };
        let (Receiver::Factory(to), Some(asking)) = (&m.put.to, &m.put.about) else {
            return self.refused(w, Refusal::NotTaken);
        };
        let Some(asker) = world.factory(&asking.factory) else {
            // Its factory is gone, and nobody waits any more.
            return self.dropped(w);
        };
        let Some(asked) = world.factory(to) else {
            return self.refused(w, Refusal::NotTaken);
        };
        let pressed = self.store.pressed(w.message)?;
        let basis = Basis {
            pressed: pressed.clone(),
            inbox: asked.inbox.clone(),
            policy: *self.policy,
            projects: (world.factories.iter())
                .map(|f| (f.name.clone(), f.project.clone()))
                .collect(),
        };
        if self.rests(w.message, &m.fate, &basis) {
            return Ok(Went::Later);
        }
        if self.filed_to.contains(to) {
            return Ok(Went::Turn);
        }
        // The factory may work on another repository now than when this was
        // put, and another ticket may have the number. That one did not ask.
        let put_from = m.put_in.from.project.as_ref();
        if self.same_project(asker, put_from) == Some(false) {
            return self.elsewhere(w);
        }
        let Ok(ticket) = self.ticket(asker, &asking.ticket) else {
            return Ok(Went::Not);
        };
        if self.facts(asker).is_err() {
            return Ok(Went::Not);
        }
        match self.asks(&m, None, asker, &ticket)? {
            Some(false) => return self.elsewhere(w),
            _ if ticket.state != TicketState::Open => return self.dropped(w),
            // None: nobody knows yet which repository it was put in, and the
            // person who presses says it.
            _ => {}
        }
        let Ok(press) = self.persons(asker, pressed) else {
            return Ok(Went::Not);
        };
        let Ok(me) = self.me(asked) else {
            return Ok(Went::Not);
        };
        // The newest time this site gave. The new issue cannot be older.
        let one = NonZeroU32::MIN;
        let Ok(newest) = self.tickets(asked, |t| t.recent(&Filter::default(), one)) else {
            return Ok(Went::Not);
        };
        let site_now = newest.items.first().map(|t| t.updated);
        let mut read_last = false;
        let filing = loop {
            let (Ok(from), Ok(to)) = (self.side(asker), self.side(asked)) else {
                return Ok(Went::Not);
            };
            let now = Sides { from, to };
            let filing = match self.text(&m.put, w.token, &ticket, asked, &now) {
                Ok(filing) => filing,
                Err(Some(why)) => return self.refused(w, why),
                Err(None) => return Ok(Went::Not),
            };
            let verdict = way(
                &Sending {
                    put: &m.put,
                    inbox: asked.inbox.as_ref(),
                    request: None,
                    put_in: &m.put_in,
                    now: &now,
                    same_repository: same(&asker.project, &asked.project),
                    chain: &m.through,
                    press: press.as_ref(),
                    sum: &filing.sum(),
                },
                self.policy,
            );
            match verdict {
                // The last thing that is read for one that goes: who can read
                // it now. What was read before may be as old as this pass.
                Verdict::Take if !read_last => {
                    if !self.read_again(&[asker, asked]) {
                        return Ok(Went::Not);
                    }
                    read_last = true;
                }
                Verdict::Take => {
                    if self.asks(&m, press.as_ref(), asker, &ticket)? != Some(true) {
                        return Ok(Went::Not);
                    }
                    self.store.decided(w.message, &verdict, self.clock.now())?;
                    break filing;
                }
                Verdict::AskPerson(_) => {
                    self.store.decided(w.message, &verdict, self.clock.now())?;
                    self.with_a_person(w)?;
                    let judged = (basis, self.clock.steady());
                    self.waits.drafts.insert(w.message, judged);
                    return Ok(Went::Later);
                }
                Verdict::Refuse(Refusal::SideNotRead) => return Ok(Went::Not),
                Verdict::Refuse(why) => return self.refused(w, why),
            }
        };
        let new = NewTicket {
            title: filing.title,
            text: Body::Text(filing.body),
            // It carries nothing that starts work, and is a part of nothing:
            // it waits for approval as any other.
            markers: Vec::new(),
            marks: Vec::new(),
            kind: None,
            priority: Priority::Normal,
            target: None,
            parent: None,
        };
        self.filed_to.insert(to.clone());
        self.call(w, asked, &me, site_now, |writes| {
            writes.file(&new).map(|posted| Made::Issue(posted.id))
        })
    }

    /// Whether `ticket` is the one that asked for `m`. When it is read for it
    /// for the first time, it is kept as that one: in the repository that the
    /// message was put in or, where that was not known, in the one that a
    /// person pressed for. None: that cannot be told.
    pub fn asks(
        &mut self,
        m: &Message,
        press: Option<&Press>,
        at: &Factory,
        ticket: &TicketDigest,
    ) -> Result<Read<bool>, Error> {
        let facts = self.facts(at);
        if let Some(was) = &m.asker {
            return Ok(was.item.is(&facts, Some(ticket)));
        }
        // By its name alone it could not be told from another one later.
        let Ok(facts) = facts else {
            return Ok(None);
        };
        let own = Item::project(&facts);
        let put_in = m.put_in.from.project.as_ref();
        let shown = press.and_then(|press| press.from.project.as_ref());
        match (put_in, shown) {
            (Some(put_in), _) if !put_in.is_in(&own) => return Ok(Some(false)),
            (Some(_), _) => {}
            (None, Some(shown)) if shown.is_in(&own) => {}
            (None, _) => return Ok(None),
        }
        let item = Item {
            id: ticket.stable_id.clone(),
            ..own
        };
        let seen = ticket.updated.secs();
        self.store.asked_by(m.id, &Asker { item, seen })?;
        Ok(Some(true))
    }

    /// The text as it is sent now. None: not everything was read for it.
    fn text(
        &mut self,
        put: &Put,
        token: Token,
        ticket: &TicketDigest,
        asked: &Factory,
        now: &Sides,
    ) -> Result<messages::Filing, Option<Refusal>> {
        let world = self.world;
        let (mut private, mut unread) = (Vec::new(), Vec::new());
        if now.to.seen != Some(Visibility::Private) {
            for f in &world.factories {
                match self.visibility(f) {
                    Ok(Some(Visibility::Public)) => {}
                    Ok(Some(Visibility::Private)) => private.push(f.project.clone()),
                    Ok(None) | Err(Blocked) => unread.push(f.project.clone()),
                }
            }
        }
        let text = |private: &[ProjectName]| {
            let way = Way {
                from: now.from.seen,
                to: now.to.seen,
                asking: Some(&ticket.link),
                home: asked.home(),
                private,
            };
            request_text(put, token, &way)
        };
        let filing = text(&private).map_err(|why| match why {
            // It may turn out that nobody else reads it.
            Refusal::NamesPrivate if now.to.seen.is_none() => None,
            why => Some(why),
        })?;
        let named = text(&unread).is_err();
        let site = &asked.site;
        let marked = site.holds_marker(&filing.title) || site.holds_marker(&filing.body);
        if named || marked {
            Err(None)
        } else {
            Ok(filing)
        }
    }

    /// The press, if the account behind it is the person's own today: an app
    /// can have the name of one, and a name can change hands.
    fn persons(
        &mut self,
        at: &Factory,
        pressed: Option<Pressed>,
    ) -> Result<Option<Press>, Blocked> {
        let Some(Pressed { press, account }) = pressed else {
            return Ok(None);
        };
        let caller = self.caller;
        let login = tehas_ports::Login::new(press.by.as_str());
        let who = self.ask(at, |site| {
            site.identity(&US, caller)?.account_by_login(&login)
        });
        match who {
            Ok(who) => {
                let theirs = who.kind == AccountKind::Person && who.id == Some(account);
                Ok(theirs.then_some(press))
            }
            Err(Outcome::NotFound) => Ok(None),
            Err(_) => Err(Blocked),
        }
    }

    /// One ticket as it is now.
    pub fn ticket(&mut self, at: &Factory, key: &TicketKey) -> tehas_ports::Got<TicketDigest> {
        let keys = std::slice::from_ref(key);
        self.tickets(at, |t| {
            let got = t.several(keys).into_iter().find(|(of, _)| of == key);
            got.map_or(Err(Outcome::NotFound), |(_, got)| got)
        })
    }

    /// A write that was looked for in vain is one that waits, before its
    /// message is dropped or refused: one that is begun is looked for.
    fn with_a_person(&mut self, w: &Writing) -> Result<(), Error> {
        match w.write.held() {
            Some(new) => self.save(w, &new, false),
            None => Ok(()),
        }
    }

    fn dropped(&mut self, w: &Writing) -> Result<Went, Error> {
        self.with_a_person(w)?;
        self.store.dropped(w.message, self.clock.now())?;
        Ok(Went::On)
    }

    /// The ticket that asked is not behind its name any more.
    fn elsewhere(&mut self, w: &Writing) -> Result<Went, Error> {
        self.with_a_person(w)?;
        self.store.elsewhere(w.message, self.clock.now())?;
        Ok(Went::On)
    }

    fn refused(&mut self, w: &Writing, why: Refusal) -> Result<Went, Error> {
        self.with_a_person(w)?;
        let now = self.clock.now();
        self.store.decided(w.message, &Verdict::Refuse(why), now)?;
        Ok(Went::On)
    }
}

/// Whether two names are of one repository. A site folds the case.
fn same(a: &ProjectName, b: &ProjectName) -> bool {
    a.as_str().eq_ignore_ascii_case(b.as_str())
}
