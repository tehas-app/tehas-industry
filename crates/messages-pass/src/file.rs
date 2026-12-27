//! Filing the issue of a request: all that is read for it, right before, and
//! then the one call.

use std::num::NonZeroU32;

use messages::{
    Made, Press, Put, Receiver, Refusal, Sending, Token, Verdict, Visibility, Way, request_text,
    way,
};
use messages_store::{Error, Pressed, Writing};
use tehas_ports::{
    AccountKind, Body, Filter, NewTicket, Outcome, Priority, ProjectName, TicketDigest, TicketKey,
    TicketState,
};

use crate::Factory;
use crate::pass::{Blocked, Pass, US, Went};

/// The two sides of a request as they are now.
struct Sides<'a> {
    asked: &'a Factory,
    from: Option<Visibility>,
    to: Option<Visibility>,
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
        if self.filed_to.contains(to) {
            return Ok(Went::Later);
        }
        let Ok(ticket) = self.ticket(asker, &asking.ticket) else {
            return Ok(Went::Not);
        };
        if ticket.state != TicketState::Open {
            return self.dropped(w);
        }
        let pressed = self.store.pressed(w.message)?;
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
        // The last thing that is read: who can read what is sent now.
        let (Ok(from), Ok(to_is)) = (self.visibility(asker), self.visibility(asked)) else {
            return Ok(Went::Not);
        };
        let sides = Sides {
            asked,
            from,
            to: to_is,
        };
        let filing = match self.text(&m.put, w.token, &ticket, &sides) {
            Ok(filing) => filing,
            Err(Some(why)) => return self.refused(w, why),
            Err(None) => return Ok(Went::Not),
        };
        let verdict = way(
            &Sending {
                put: &m.put,
                inbox: asked.inbox.as_ref(),
                request: None,
                from,
                to: to_is,
                same_repository: same(&asker.project, &asked.project),
                chain: &m.through,
                press: press.as_ref(),
                sum: &filing.sum(),
            },
            self.policy,
        );
        match verdict {
            Verdict::Take => self.store.decided(w.message, &verdict)?,
            Verdict::AskPerson(_) => {
                self.store.decided(w.message, &verdict)?;
                self.with_a_person(w)?;
                return Ok(Went::Later);
            }
            Verdict::Refuse(Refusal::SideNotRead) => return Ok(Went::Not),
            Verdict::Refuse(why) => return self.refused(w, why),
        }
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

    /// The text as it is sent now. None: not everything was read for it.
    fn text(
        &mut self,
        put: &Put,
        token: Token,
        ticket: &TicketDigest,
        sides: &Sides,
    ) -> Result<messages::Filing, Option<Refusal>> {
        let world = self.world;
        let (mut private, mut unread) = (Vec::new(), Vec::new());
        if sides.to != Some(Visibility::Private) {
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
                from: sides.from,
                to: sides.to,
                asking: Some(&ticket.link),
                home: sides.asked.home(),
                private,
            };
            request_text(put, token, &way)
        };
        let filing = text(&private).map_err(|why| match why {
            // It may turn out that nobody else reads it.
            Refusal::NamesPrivate if sides.to.is_none() => None,
            why => Some(why),
        })?;
        let named = text(&unread).is_err();
        let site = &sides.asked.site;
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
        self.store.dropped(w.message)?;
        Ok(Went::On)
    }

    fn refused(&mut self, w: &Writing, why: Refusal) -> Result<Went, Error> {
        self.with_a_person(w)?;
        self.store.decided(w.message, &Verdict::Refuse(why))?;
        Ok(Went::On)
    }
}

/// Whether two names are of one repository. A site folds the case.
fn same(a: &ProjectName, b: &ProjectName) -> bool {
    a.as_str().eq_ignore_ascii_case(b.as_str())
}
