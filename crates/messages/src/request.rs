//! A request that was filed: one ticket waits for a change in another
//! factory's repository.

use tehas_ports::{CommitId, TagName, TicketKey, WebLink};

use crate::{Asker, DoneWhen, FactoryName, Id, Item, Seconds, TicketRef};

/// How far a request has come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// The issue is filed and waits for its turn.
    Sent,
    /// Nobody has approved the issue yet.
    WaitingApproval,
    /// A cycle works on it.
    Building,
    /// Its change waits for review.
    InReview,
    /// Its change landed, and the request waits for a release that holds it.
    Merged(CommitId),
    /// What it asked for is there.
    Done(Landed),
    /// The asked factory said no.
    Declined,
    /// It ended with no change of its own: a person looks at the answer.
    Answered {
        /// The room it was answered in.
        room: Option<WebLink>,
    },
    /// The asking ticket needs it no longer.
    Withdrawn,
    /// The asked factory is gone, or takes no tickets any more. It can come
    /// back, so this is no end.
    Unreachable,
}

impl State {
    /// Whether the request is over. One that is over moves again only when
    /// its issue is opened again.
    pub fn ended(&self) -> bool {
        match self {
            State::Done(_) | State::Declined | State::Answered { .. } | State::Withdrawn => true,
            State::Sent
            | State::WaitingApproval
            | State::Building
            | State::InReview
            | State::Merged(_)
            | State::Unreachable => false,
        }
    }
}

/// A change that landed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Landed {
    pub commit: CommitId,
    /// The first release that holds the commit.
    pub tag: Option<TagName>,
}

/// A request whose issue stands in the asked factory's repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// The message that asked.
    pub id: Id,
    /// The ticket that waits.
    pub asking: TicketRef,
    pub asker: Asker,
    /// The asked factory.
    pub to: FactoryName,
    /// The issue filed there.
    pub issue: TicketKey,
    pub item: Item,
    pub done: DoneWhen,
    /// The factories it came through, the first one first and the asking one
    /// last, as [`crate::chain`] gave them when it was put.
    pub through: Vec<FactoryName>,
    pub state: State,
    /// When it came to that state.
    pub since: Seconds,
    /// When its issue was last opened, by the site's clock, as the last step
    /// read it, or when it was filed. A later time is an opening again.
    pub opened: Seconds,
    /// Whether it follows another issue already, the one its first was
    /// closed as a duplicate of.
    pub followed: bool,
    /// Whether the operator was told that nothing changes.
    pub told: bool,
    /// How many readings in a row were answered and still decided nothing.
    pub unclear: u32,
}

impl Request {
    /// The issue filed for it, as a ticket of the asked factory.
    pub fn filed(&self) -> TicketRef {
        TicketRef {
            factory: self.to.clone(),
            ticket: self.issue.clone(),
        }
    }
}
