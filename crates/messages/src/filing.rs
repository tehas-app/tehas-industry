//! Writing to the code host once: the issue of a request, and every comment.
//! A write is kept as begun before it is sent. One whose answer was lost is
//! looked for by a word that only this write has, and goes again only once
//! that look proves that it was not made.

use tehas_ports::{CommentId, Got, Outcome, Sent, TicketKey};

use crate::{Read, Seconds};

/// How long after the end of its call's time a write may still show up. The
/// ports name no such time: this is a guess, three times what the workshop
/// gives a lost press.
pub const SETTLE: Seconds = 15 * 60;
/// How many answers are lost before a person is asked.
pub const LOST_MAX: u8 = 2;
/// How long a write is looked for in vain, from its first sending, when no
/// look can be read whole.
pub const GIVE_UP: Seconds = 24 * 60 * 60;

/// How far one write is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Write {
    /// It is to be sent.
    Waiting {
        /// When it was first sent, once an answer was lost.
        first: Option<Seconds>,
        tries: u32,
        lost: u8,
    },
    /// It was sent, or is about to be. It stays so until it is known what
    /// became of it.
    Begun {
        /// When it was first sent. It does not move when it is sent again, so
        /// a later look still finds the first one.
        first: Seconds,
        /// The end of its call's time.
        until: Seconds,
        /// How often it was begun. It never falls.
        tries: u32,
        /// How many of those were looked for and not found.
        lost: u8,
    },
    Made(Made),
    /// It goes on only by a person's hand.
    Stopped(Stop),
}

/// What a write made.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Made {
    Issue(TicketKey),
    Comment(CommentId),
}

/// Why a write stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stop {
    /// Nobody can tell whether it was made.
    NeedsPerson,
    /// The site does not take it. Nothing was made.
    Refused,
}

/// How a call ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Came {
    Made(Made),
    /// Nothing was made, and it can go again.
    NotSent,
    /// Nothing was made, and going again does not help.
    Refused,
    /// It may be made, or may still be.
    MayBe,
}

/// A look for a write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Look {
    /// When the reading began.
    pub began: Seconds,
    /// What our own account made since the write was first sent, the oldest
    /// first. None when it was not read whole.
    pub found: Read<Vec<Hit>>,
}

/// Something that a look found, by our own account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub made: Made,
    /// Its first line has the word of this write.
    pub token: bool,
    /// It has the title of this write, and no other write is known to have
    /// made it. Never for a comment.
    pub title: bool,
}

/// What to do with a write now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    Send,
    /// Look for it first.
    Look,
    /// Nothing, until later.
    Wait,
    /// It was made: this is it.
    Record {
        made: Made,
        /// A second one has its word too. The operator is told.
        twice: bool,
    },
    AskPerson,
}

/// How a call ended, by its answer.
pub fn came(got: &Got<Made>) -> Came {
    match got {
        Ok(made) => Came::Made(made.clone()),
        Err(Outcome::Unavailable { sent: Sent::No, .. })
        | Err(Outcome::Spent { .. } | Outcome::SignedOut) => Came::NotSent,
        Err(Outcome::Unavailable { .. } | Outcome::Unread(_)) => Came::MayBe,
        Err(
            Outcome::NotFound | Outcome::Conflict(_) | Outcome::Refused(_) | Outcome::Forbidden,
        ) => Came::Refused,
    }
}

/// What to do with the write at `now`, with the look that was made for it.
pub fn next(now: Seconds, write: &Write, look: Option<&Look>) -> Do {
    let (first, until, lost) = match *write {
        Write::Waiting { .. } => return Do::Send,
        Write::Made(_) | Write::Stopped(_) => return Do::Wait,
        Write::Begun {
            first, until, lost, ..
        } => (first, until, lost),
    };
    let Some(look) = look else {
        return Do::Look;
    };
    let Some(found) = &look.found else {
        return if now.saturating_sub(first) >= GIVE_UP {
            Do::AskPerson
        } else {
            Do::Wait
        };
    };
    let mut own = found.iter().filter(|hit| hit.token);
    if let Some(oldest) = own.next() {
        return Do::Record {
            made: oldest.made.clone(),
            twice: own.next().is_some(),
        };
    }
    if found.iter().any(|hit| hit.title) {
        return Do::AskPerson;
    }
    // Only a look that began after the write must have shown up proves that
    // it was not made.
    if look.began <= until.saturating_add(SETTLE) {
        return Do::Wait;
    }
    if lost.saturating_add(1) >= LOST_MAX {
        Do::AskPerson
    } else {
        Do::Send
    }
}

impl Write {
    /// A write nobody has sent.
    pub const NEW: Write = Write::Waiting {
        first: None,
        tries: 0,
        lost: 0,
    };

    /// The write once it is about to be sent at `now`, by a call that ends at
    /// `until`. One that was begun before was looked for in vain. None when
    /// it is over.
    pub fn begun(&self, now: Seconds, until: Seconds) -> Option<Write> {
        let (first, tries, lost) = match *self {
            Write::Waiting { first, tries, lost } => (first.unwrap_or(now), tries, lost),
            Write::Begun {
                first, tries, lost, ..
            } => (first, tries, lost.saturating_add(1)),
            Write::Made(_) | Write::Stopped(_) => return None,
        };
        Some(Write::Begun {
            first,
            until,
            tries: tries.saturating_add(1),
            lost,
        })
    }

    /// The write after the call that was begun as its `call`th try came back.
    /// None when nothing changes: the answer was lost, or it is of a call
    /// that is over.
    pub fn after(&self, call: u32, came: &Came) -> Option<Write> {
        match *self {
            Write::Begun {
                first, tries, lost, ..
            } if tries == call => match came {
                Came::Made(made) => Some(Write::Made(made.clone())),
                Came::NotSent => Some(Write::Waiting {
                    first: (lost > 0).then_some(first),
                    tries,
                    lost,
                }),
                Came::Refused => Some(Write::Stopped(Stop::Refused)),
                Came::MayBe => None,
            },
            _ => None,
        }
    }

    /// The write after a look: made, or a person's. None when what is to be
    /// done is no end.
    pub fn settled(&self, what: &Do) -> Option<Write> {
        match (self, what) {
            (Write::Begun { .. }, Do::Record { made, .. }) => Some(Write::Made(made.clone())),
            (Write::Begun { .. }, Do::AskPerson) => Some(Write::Stopped(Stop::NeedsPerson)),
            _ => None,
        }
    }
}
