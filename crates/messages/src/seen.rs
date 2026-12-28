//! What the ports answered for one request, as the reading that `step` takes.

use tehas_ports::{
    ChangeDigest, ChangeState, Closer, CommitId, Facts, Got, Happened, Outcome, TicketEvent,
    TicketState, Took, WithCloser,
};

use crate::{Asked, Issue, Landed, Read, Reading, Seconds, Unclear};

/// The answers that were read for one request.
#[derive(Clone, Copy, Debug)]
pub struct Reads<'a> {
    pub at: Seconds,
    /// The asking ticket. None: its factory is not in the settings any more.
    pub asking: Option<&'a Got<WithCloser>>,
    /// Whether that is the ticket that asked ([`crate::Item::is`]).
    pub asking_is: Read<bool>,
    /// The asked factory. None: it is not in the settings any more. One that
    /// is stopped or drained is.
    pub asked: Option<AskedReads<'a>>,
}

/// What was read of the asked factory.
#[derive(Clone, Copy, Debug)]
pub struct AskedReads<'a> {
    /// Read before `reopened`: what happens in between then shows.
    pub issue: &'a Got<WithCloser>,
    /// Whether that is the issue that was filed, and still in the same
    /// project ([`crate::Item::is`]). Another one is no answer.
    pub is: Read<bool>,
    /// The openings again in the issue's history, the oldest first, and the
    /// newest one among them.
    pub reopened: &'a Got<Took<TicketEvent>>,
    pub facts: &'a Got<Facts>,
    /// What the queue says of the issue while it is open.
    pub approved: Read<bool>,
    pub running: Read<bool>,
    pub in_review: Read<bool>,
}

impl Reads<'_> {
    /// The reading. What failed is not read, and never read as nothing.
    pub fn reading(&self) -> Reading {
        let open = |t: &WithCloser| t.digest.state == TicketState::Open;
        Reading {
            at: self.at,
            waits: match self.asking {
                None => Some(false),
                // Another one stands there: the one that asked is gone.
                Some(_) if self.asking_is == Some(false) => Some(false),
                Some(ticket) => self.asking_is.and(ticket.as_ref().ok()).map(open),
            },
            asked: match &self.asked {
                None => Some(Asked::Gone),
                Some(asked) => asked.read(),
            },
            // Nothing reads rooms yet. Not read would hold every open issue
            // where it is.
            room: Some(None),
            unclear: self
                .asked
                .as_ref()
                .and_then(AskedReads::unclear)
                .or_else(|| {
                    let asking = self.asking?.as_ref().err()?;
                    stays(asking).then_some(Unclear::AskingNotShown)
                }),
        }
    }
}

impl AskedReads<'_> {
    fn read(&self) -> Read<Asked> {
        if !self.is? {
            return Some(Asked::Gone);
        }
        let facts = self.facts.as_ref().ok();
        let archived = facts.is_some_and(|f| f.archived);
        match self.issue {
            // Nothing is built any more. What was closed before that counts.
            Ok(issue) if archived && issue.digest.state == TicketState::Open => Some(Asked::Gone),
            Ok(issue) => self.issue(issue).map(Asked::Issue),
            Err(Outcome::NotFound) => {
                let gone = archived || facts.is_some_and(|f| !f.tracker_on);
                gone.then_some(Asked::Gone)
            }
            Err(_) => None,
        }
    }

    /// Why the issue is not read whole though the site answered.
    fn unclear(&self) -> Option<Unclear> {
        let read = self.read();
        if read == Some(Asked::Gone) || (self.is.is_none() && self.issue.is_ok()) {
            return None;
        }
        match (self.issue, self.reopened) {
            (Err(failed), _) => stays(failed).then_some(Unclear::IssueNotShown),
            (_, Err(failed)) => stays(failed).then_some(Unclear::NoOpening),
            _ => match read {
                Some(Asked::Issue(issue)) if issue.opened.is_some() => {
                    issue.landed.is_none().then_some(Unclear::NoCommit)
                }
                _ => Some(Unclear::NoOpening),
            },
        }
    }

    fn issue(&self, issue: &WithCloser) -> Read<Issue> {
        let opened = self.opened(issue);
        let again = opened.is_some_and(|at| at >= issue.digest.updated.secs());
        if again && issue.digest.state != TicketState::Open {
            // It was opened again after it was read as closed. In the same
            // second nobody can tell.
            return None;
        }
        Some(Issue {
            key: issue.digest.key.clone(),
            state: issue.digest.state.clone(),
            opened,
            approved: self.approved,
            running: self.running,
            in_review: self.in_review,
            landed: landed(issue, opened)
                .map(|commit| commit.map(|commit| Landed { commit, tag: None })),
        })
    }

    /// When the issue was last opened.
    fn opened(&self, issue: &WithCloser) -> Read<Seconds> {
        let took = self.reopened.as_ref().ok()?;
        match took.items.last() {
            Some(event) if event.what == Happened::Reopened => Some(event.at?.secs()),
            Some(_) => None,
            None => (!took.more).then(|| issue.digest.created.secs()),
        }
    }
}

/// Whether the site answered, and will most likely answer the same again.
/// The others say that it could not be asked.
fn stays(failed: &Outcome) -> bool {
    !matches!(
        failed,
        Outcome::Unavailable { .. } | Outcome::Spent { .. } | Outcome::SignedOut
    )
}

/// The commit that landed for the issue since it was last opened: of the one
/// that closed it, or else of the last change that merged. An open issue has
/// none, since a change counts once the issue closes.
fn landed(issue: &WithCloser, opened: Read<Seconds>) -> Read<Option<CommitId>> {
    if issue.digest.state == TicketState::Open {
        return Some(None);
    }
    let closed_by = match &issue.closer {
        Some(Closer::Commit(commit)) => return Some(Some(commit.clone())),
        Some(Closer::Change { no, merged: true }) => {
            // The site names it, so one that is not listed is not read.
            Some(issue.merged.iter().find(|change| change.no == *no)?)
        }
        _ => None,
    };
    if issue.merged.is_empty() {
        return Some(None);
    }
    let opened = opened?;
    let since = |change: &ChangeDigest| match &change.state {
        ChangeState::Merged { at, commit, .. } if at.secs() > opened => {
            Some((at.secs(), commit.clone()))
        }
        _ => None,
    };
    let last = || {
        issue
            .merged
            .iter()
            .filter_map(since)
            .max_by_key(|(at, _)| *at)
    };
    match closed_by.and_then(since).or_else(last) {
        // The site has no commit for it: not read, and not "nothing landed".
        Some((_, commit)) => commit.map(Some),
        None => Some(None),
    }
}
