//! Looking for a write whose answer was lost, among what our own account
//! made.

use messages::{Hit, Made, Read, Receiver, request_title};
use messages_store::{Errand, Error, Writing};
use tehas_ports::{AccountId, At, Bound, Filed, TicketKey};

use crate::Factory;
use crate::pass::Pass;

/// The most issues a look reads. More than these are not read whole.
const ISSUES: u32 = 1000;

impl Pass<'_> {
    /// What our account made since the write was first sent, the oldest
    /// first. None when it was not read whole.
    pub fn look(&mut self, w: &Writing) -> Result<Read<Vec<Hit>>, Error> {
        let (Some(by), Some(m)) = (&w.account, self.store.message(w.message)?) else {
            return Ok(None);
        };
        let since = w.write.looked_from(self.clock.now());
        let world = self.world;
        match &w.errand {
            Errand::Issue => {
                let Receiver::Factory(to) = &m.put.to else {
                    return Ok(None);
                };
                let Some(at) = world.factory(to) else {
                    return Ok(None);
                };
                // A list of another project says nothing of it.
                if self.same_project(at, w.project.as_ref()) != Some(true) {
                    return Ok(None);
                }
                let Ok(filed) = self.filed(at, by, since) else {
                    return Ok(None);
                };
                // One that does not read leaves its issue with the title
                // alone, and a person is asked.
                let requests = self.store.requests()?.read;
                let known =
                    |key: &TicketKey| requests.iter().any(|r| r.to == *to && r.issue == *key);
                let title = request_title(&m.put, &at.home());
                Ok(Some(hits(w, filed, title.as_deref(), known)))
            }
            _ => self.comments(w, by, since),
        }
    }

    fn filed(
        &mut self,
        at: &Factory,
        by: &AccountId,
        since: Option<i64>,
    ) -> tehas_ports::Got<Vec<Filed>> {
        let bound = Bound::new(ISSUES).expect("not 0");
        let since = At::new(since.unwrap_or(0));
        let filed = self.tickets(at, |t| t.filed_by(by, since, bound))?;
        Ok(filed.into_items())
    }
}

fn hits(
    w: &Writing,
    mut filed: Vec<Filed>,
    title: Option<&str>,
    known: impl Fn(&TicketKey) -> bool,
) -> Vec<Hit> {
    filed.sort_by_key(|f| match &f.key {
        TicketKey::Number(n) => n.get(),
        // In the order the site gave them.
        TicketKey::Key(_) => 0,
    });
    let line = w.token.line();
    filed
        .into_iter()
        .map(|f| Hit {
            token: f.first_line.trim_end() == line,
            title: Some(f.title.as_str()) == title && !known(&f.key),
            made: Made::Issue(f.key),
        })
        .collect()
}
