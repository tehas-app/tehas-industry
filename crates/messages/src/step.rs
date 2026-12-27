//! How a request moves on: from what was read of the two factories to the
//! next state. The tickets are the truth, and a request only follows them.

use tehas_ports::{CloseReason, TicketKey, TicketState, WebLink};

use crate::{DoneWhen, Landed, Request, Seconds, State};

/// How long nothing changes before the operator is told: 14 days.
pub const QUIET: Seconds = 14 * 24 * 60 * 60;

/// A part of a reading: None when it could not be read. That is never the
/// same as having read that there is nothing, and it changes nothing.
pub type Read<T> = Option<T>;

/// What was read for a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// When it was read.
    pub at: Seconds,
    /// Whether the asking ticket still waits: false when it is closed, or
    /// its factory is gone.
    pub waits: Read<bool>,
    pub asked: Read<Asked>,
    /// The room the request was answered in since its issue was last opened,
    /// if one was.
    pub room: Read<Option<WebLink>>,
}

/// What was read of the asked factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// It is not in the settings any more, or its repository is archived or
    /// takes no tickets. A factory that is stopped or drained is not gone.
    Gone,
    Issue(Issue),
}

/// What was read of the issue filed for a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    /// Which issue it is: a reading of another one changes nothing.
    pub key: TicketKey,
    pub state: TicketState,
    /// When it was last opened: when it was filed, or opened again.
    pub opened: Read<Seconds>,
    /// Whether it is approved to start.
    pub approved: Read<bool>,
    /// Whether a cycle runs on it.
    pub running: Read<bool>,
    /// Whether a change for it is open.
    pub in_review: Read<bool>,
    /// The change that landed for it since it was last opened, by whichever
    /// pull request brought it. Not read when its release could not be.
    pub landed: Read<Option<Landed>>,
}

/// What a reading changes of a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// It comes to this state.
    To(State),
    /// Its issue is a duplicate: read this one of the same factory from now
    /// on. It starts at [`State::Sent`]: what is known is of the first one.
    Follow(TicketKey),
    /// Nothing changed for [`QUIET`]: tell the operator, this once. A
    /// request is never cancelled for it.
    Tell,
}

/// What `read` changes of the request `now`, or None. A part that was not
/// read stops it as soon as the answer hangs on that part. The same reading
/// of the request as [`Request::after`] leaves it changes nothing more, but
/// for one opened again: that is [`State::Sent`] first, and then where the
/// reading puts it.
pub fn step(now: &Request, read: &Reading) -> Option<Step> {
    let issue = match read.asked.as_ref()? {
        Asked::Gone => None,
        Asked::Issue(issue) if issue.key == now.issue => Some(issue),
        Asked::Issue(_) => return None,
    };
    // Every step keeps the opening, so none is made without it.
    let opened = match issue {
        Some(issue) => issue.opened?,
        None => now.opened,
    };
    if now.state.ended() {
        return (opened > now.opened && read.waits?).then_some(Step::To(State::Sent));
    }
    let done = match issue {
        Some(issue) => arrived(now.done, issue)?,
        None => None,
    };
    let to = if let Some(landed) = done {
        State::Done(landed.clone())
    } else if !read.waits? {
        State::Withdrawn
    } else if let Some(issue) = issue {
        match &issue.state {
            TicketState::Closed(CloseReason::Duplicate(other))
                if !now.followed && *other != now.issue =>
            {
                return Some(Step::Follow(other.clone()));
            }
            _ => state_of(issue, &read.room)?,
        }
    } else {
        State::Unreachable
    };
    if to != now.state {
        Some(Step::To(to))
    } else {
        let quiet = read.at.saturating_sub(now.since) >= QUIET;
        (quiet && !now.told).then_some(Step::Tell)
    }
}

/// The change that brought what was asked for, if one did. An issue closed
/// as not planned, or as a duplicate, says otherwise, whatever landed.
fn arrived(done: DoneWhen, issue: &Issue) -> Read<Option<&Landed>> {
    match issue.state {
        TicketState::Open | TicketState::Closed(CloseReason::Done) => {
            let landed = issue.landed.as_ref()?.as_ref();
            Some(landed.filter(|l| done == DoneWhen::Merged || l.tag.is_some()))
        }
        TicketState::Closed(CloseReason::NotPlanned | CloseReason::Duplicate(_)) => Some(None),
    }
}

/// Where its issue puts a request that has not what it asked for. It asks
/// nothing of the state before, so none can hold the request back.
fn state_of(issue: &Issue, room: &Read<Option<WebLink>>) -> Read<State> {
    let open = match issue.state {
        TicketState::Closed(CloseReason::NotPlanned) => return Some(State::Declined),
        // Followed once already, or a duplicate of itself.
        TicketState::Closed(CloseReason::Duplicate(_)) => {
            return Some(State::Answered {
                room: room.clone()?,
            });
        }
        TicketState::Closed(CloseReason::Done) => false,
        TicketState::Open => true,
    };
    if let Some(landed) = issue.landed.as_ref()? {
        return Some(State::Merged(landed.commit.clone()));
    }
    let room = room.clone()?;
    Some(if !open || room.is_some() {
        State::Answered { room }
    } else if issue.in_review? {
        State::InReview
    } else if issue.running? {
        State::Building
    } else if issue.approved? {
        State::Sent
    } else {
        State::WaitingApproval
    })
}

impl Request {
    /// The request after the step that `read` made.
    pub fn after(self, step: Step, read: &Reading) -> Request {
        let opened = match &read.asked {
            Some(Asked::Issue(issue)) if issue.key == self.issue => issue.opened,
            _ => None,
        };
        let moved = Request {
            since: read.at,
            opened: opened.unwrap_or(self.opened),
            told: false,
            ..self
        };
        match step {
            Step::To(state) => Request { state, ..moved },
            Step::Follow(issue) => Request {
                issue,
                followed: true,
                state: State::Sent,
                ..moved
            },
            Step::Tell => Request {
                since: self.since,
                told: true,
                ..moved
            },
        }
    }
}
