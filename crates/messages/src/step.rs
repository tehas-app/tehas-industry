//! How a request moves on: from what was read of the two factories to the
//! next state. The tickets are the truth, and a request only follows them.

use tehas_ports::{CloseReason, TicketKey, TicketState, WebLink};

use crate::{DoneWhen, Landed, Request, Seconds, State};

/// How long nothing changes before the operator is told: 14 days.
pub const QUIET: Seconds = 14 * 24 * 60 * 60;

/// What was read for a request. What could not be read is None, and changes
/// nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    /// When it was read.
    pub at: Seconds,
    /// Whether the asking ticket still waits: false when it is closed, or
    /// its factory is gone.
    pub waits: Option<bool>,
    pub asked: Option<Asked>,
    /// The room the request was answered in, if one was.
    pub room: Option<WebLink>,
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
    /// Whether it is approved to start.
    pub approved: bool,
    /// Whether a cycle runs on it.
    pub running: bool,
    /// Whether a change for it is open.
    pub in_review: bool,
    /// The change that landed for it since it was last opened, by whichever
    /// pull request brought it.
    pub landed: Option<Landed>,
}

/// What a reading changes of a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// It comes to this state.
    To(State),
    /// Its issue is a duplicate: read this one of the same factory from now
    /// on. The state stays.
    Follow(TicketKey),
    /// Nothing changed for [`QUIET`]: tell the operator, this once. A
    /// request is never cancelled for it.
    Tell,
}

/// What `read` changes of the request `now`, or None. The same reading of
/// the request as [`Request::after`] leaves it changes nothing more, but for
/// one opened again: that is [`State::Sent`] first, and then where the
/// reading puts it.
pub fn step(now: &Request, read: &Reading) -> Option<Step> {
    let over = read.waits == Some(false);
    if now.state.ended() {
        return (!over && opened_again(now, read)).then_some(Step::To(State::Sent));
    }
    let done = own_issue(now, read).and_then(|issue| arrived(now.done, issue));
    let to = if let Some(landed) = done {
        State::Done(landed.clone())
    } else if over {
        State::Withdrawn
    } else {
        match read.asked.as_ref()? {
            Asked::Gone => State::Unreachable,
            Asked::Issue(issue) if issue.key != now.issue => return None,
            Asked::Issue(issue) => match &issue.state {
                TicketState::Closed(CloseReason::Duplicate(other))
                    if !now.followed && *other != now.issue =>
                {
                    return Some(Step::Follow(other.clone()));
                }
                _ => state_of(now, issue, read.room.as_ref()),
            },
        }
    };
    if to != now.state {
        Some(Step::To(to))
    } else {
        let quiet = read.at.saturating_sub(now.since) >= QUIET;
        (quiet && !now.told).then_some(Step::Tell)
    }
}

/// The reading of the request's own issue, if it is one.
fn own_issue<'a>(now: &Request, read: &'a Reading) -> Option<&'a Issue> {
    match &read.asked {
        Some(Asked::Issue(issue)) if issue.key == now.issue => Some(issue),
        _ => None,
    }
}

/// Whether the issue of a request that ended was opened again. An issue can
/// stay open though its request ended: after a change that landed, an answer
/// in a room, or a withdrawal. That is no opening.
fn opened_again(now: &Request, read: &Reading) -> bool {
    own_issue(now, read).is_some_and(|issue| {
        issue.state == TicketState::Open
            && match &now.state {
                State::Declined | State::Answered { room: None } => true,
                State::Done(_) => issue.landed.is_none(),
                _ => false,
            }
    })
}

/// The change that brought what was asked for. An issue closed as not
/// planned, or as a duplicate, says otherwise, whatever landed.
fn arrived(done: DoneWhen, issue: &Issue) -> Option<&Landed> {
    let stands = matches!(
        issue.state,
        TicketState::Open | TicketState::Closed(CloseReason::Done)
    );
    let landed = issue.landed.as_ref().filter(|_| stands)?;
    match done {
        DoneWhen::Merged => Some(landed),
        DoneWhen::Released => landed.tag.is_some().then_some(landed),
    }
}

/// Where its own issue puts a request that is not there yet.
fn state_of(now: &Request, issue: &Issue, room: Option<&WebLink>) -> State {
    let answered = || State::Answered {
        room: room.cloned(),
    };
    match &issue.state {
        TicketState::Closed(CloseReason::NotPlanned) => State::Declined,
        // Followed once already, or a duplicate of itself.
        TicketState::Closed(CloseReason::Duplicate(_)) => answered(),
        TicketState::Open | TicketState::Closed(CloseReason::Done) => {
            if let Some(landed) = &issue.landed {
                State::Merged(landed.commit.clone())
            } else if issue.state != TicketState::Open {
                match &now.state {
                    // What landed stays landed, though this reading missed it.
                    State::Merged(commit) => State::Merged(commit.clone()),
                    _ => answered(),
                }
            } else if room.is_some() {
                answered()
            } else if issue.in_review {
                State::InReview
            } else if issue.running {
                State::Building
            } else if issue.approved {
                State::Sent
            } else {
                State::WaitingApproval
            }
        }
    }
}

impl Request {
    /// The request after a step that was read `at`.
    pub fn after(self, step: Step, at: Seconds) -> Request {
        match step {
            Step::To(state) => Request {
                state,
                since: at,
                told: false,
                ..self
            },
            Step::Follow(issue) => Request {
                issue,
                followed: true,
                since: at,
                told: false,
                ..self
            },
            Step::Tell => Request { told: true, ..self },
        }
    }
}
