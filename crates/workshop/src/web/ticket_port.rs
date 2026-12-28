//! What the ticket pages reach through tehas's ports (I4 slice 17): a
//! ticket as the board reads it (`Board::work_item`), whether a number is
//! a ticket (`Tickets::what_is`), and a person's press. The press acts as
//! the person, whose token the workshop's lender lends to the adapter host
//! for the pass alone: a key of no session answers signed out with nothing
//! sent. The reads run as one pass of the seam's `blocking`, their handles
//! made in it and dropped with it, so a task never shares one. What comes
//! back is the ports' outcomes, never GitHub's words.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use port_site::{callers, pass};
use tehas_ports::{
    Actor, Applied, BoardAsk, Caller, ChangeStates, CommentId, Depth, HappenedKind, Item, Outcome,
    PersonKey, Posted, Refusal, Scope, Sent, Site, Step, StepPart, Unread, Window, WorkItem,
};

use workshop_sync::ticket_chat;

/// How many of a ticket's newest notes, and of each kind of its history,
/// a page reads: as many as the 1.x read of the issue took.
const NOTES: NonZeroU32 = NonZeroU32::new(100).unwrap();
/// How many of the changes that close a ticket a page reads: as many as
/// the 1.x read took. More open ones than this fail the read closed
/// (`Unread(Cut)`), never a short list.
const CHANGES: NonZeroU32 = NonZeroU32::new(5).unwrap();

/// How many notes a ticket too large to read whole is read with, each cut
/// to the adapter's bound.
const NOTES_CUT: u8 = 100;

/// Who the pages read as: the factory's account, for reading.
const APP: Actor = Actor::Ours(Scope::Read);

/// What a page asks of the board for one ticket: its newest notes, its
/// approvals and closes, each kind in a window of its own so a busy one
/// cannot cut the other out, and the changes that close it, in any state.
pub fn page_ask() -> BoardAsk {
    let mut ask = BoardAsk::new(Depth::Last { notes: NOTES });
    ask.history_by_kind = vec![
        (HappenedKind::Marked, Window::Last(NOTES)),
        (HappenedKind::Closed, Window::Last(NOTES)),
    ];
    ask.changes = Some((ChangeStates::All, Window::Last(CHANGES)));
    ask
}

/// Ticket `n` as the board reads it, as the App; None when there is no
/// such ticket (a change's number is none). The board is refused to a
/// person's own handle on the real host, so this road has no person's
/// spelling: whoever asks, the read is the App's.
///
/// A ticket the page's ask cannot read whole is read again with less, so
/// it is never blank: more open changes closing it than [`CHANGES`] (a
/// fork's pull requests can add them) reads it with no changes, its list
/// empty with `more`, so no pull request is drawn; a note too large to give
/// whole reads its notes cut (`Depth::Cut`), with `more`. Its history and
/// marks are read as asked either way, so its state and presses stand.
pub async fn work_item(site: &Arc<dyn Site>, n: u64) -> Result<Option<WorkItem>, Outcome> {
    let Some(key) = ticket_chat::key(n) else {
        return Ok(None);
    };
    let got = pass::blocking(site, callers::WORKSHOP_PAGE, move |h| {
        let mut board = h.board(&APP)?;
        let mut ask = page_ask();
        let (mut no_changes, mut cut_notes) = (false, false);
        loop {
            match board.work_item(&key, &ask) {
                Err(Outcome::Unread(Unread::Cut)) if !no_changes => {
                    no_changes = true;
                    ask.changes = None;
                }
                Err(Outcome::Unread(Unread::TooLarge)) if !cut_notes => {
                    cut_notes = true;
                    ask.depth = Depth::Cut { notes: NOTES_CUT };
                }
                Ok(mut item) => {
                    if no_changes {
                        item.changes.items.clear();
                        item.changes.more = true;
                    }
                    if cut_notes {
                        item.notes.more = true;
                        for b in &mut item.blueprints {
                            b.comments.more = true;
                        }
                    }
                    return Ok(item);
                }
                Err(o) => return Err(o),
            }
        }
    })
    .await;
    match got {
        Ok(item) => Ok(Some(item)),
        Err(Outcome::NotFound) => Ok(None),
        Err(o) => Err(o),
    }
}

/// Whether `n` names a ticket, as the App reads it: false for a change's
/// number and for none.
pub async fn is_ticket(site: &Arc<dyn Site>, n: u64) -> Result<bool, Outcome> {
    let Some(number) = NonZeroU64::new(n) else {
        return Ok(false);
    };
    let got = pass::blocking(site, callers::WORKSHOP_PAGE, move |h| {
        h.tickets(&APP)?.what_is(number)
    })
    .await;
    match got {
        Ok(Item::Ticket(_)) => Ok(true),
        Ok(_) | Err(Outcome::NotFound) => Ok(false),
        Err(o) => Err(o),
    }
}

/// What a press came to. A press acts as the person, whose token the
/// workshop's lender lends to the adapter host for the pass alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// Every part was applied; the note's address, when it posted one.
    Done(Option<String>),
    /// Some parts were applied, `done`, and the next stopped for `why`: the
    /// note's address and id, when it posted one.
    Cut {
        link: Option<String>,
        posted: Option<String>,
        done: Vec<StepPart>,
        why: Outcome,
    },
    /// The note may have been posted: GitHub did not answer whether it was
    /// (`Unavailable` once it may have been sent), or its answer did not
    /// read (`Unread`). Nothing after it was.
    Unsure(Outcome),
    /// Nothing was applied, for this outcome.
    Failed(Outcome),
}

/// Applies `step` to ticket `n` as the person whose session key is `person`.
pub async fn press(site: &Arc<dyn Site>, person: PersonKey, n: u64, step: Step) -> Pressed {
    press_as(site, callers::WORKSHOP_PAGE, person, n, step).await
}

/// [`press`], under `caller`. A press acts as the person through
/// `TicketWrites::apply`; the adapter host asks this workshop's lender for
/// the person's token on each call, and a key of no session answers signed
/// out with nothing sent.
pub async fn press_as(
    site: &Arc<dyn Site>,
    caller: Caller,
    person: PersonKey,
    n: u64,
    step: Step,
) -> Pressed {
    let Some(key) = ticket_chat::key(n) else {
        return Pressed::Failed(Outcome::NotFound);
    };
    let noted = step.note.is_some();
    let got = pass::blocking(site, caller, move |h| {
        Ok(h.ticket_writes(&Actor::Person(person))?.apply(&key, &step))
    })
    .await;
    match got {
        Ok(applied) => of_applied(applied),
        // A pass that was dropped may have sent its note.
        Err(o @ Outcome::Unavailable { sent, .. }) if noted && sent != Sent::No => {
            Pressed::Unsure(o)
        }
        Err(o) => Pressed::Failed(o),
    }
}

fn of_applied((applied, posted): (Applied<StepPart>, Option<Posted<CommentId>>)) -> Pressed {
    let link = posted.as_ref().map(|p| p.link.as_str().to_owned());
    match applied.stopped {
        None => Pressed::Done(link),
        Some((StepPart::Note, why @ Outcome::Unavailable { sent, .. }))
            if applied.done.is_empty() && sent != Sent::No =>
        {
            Pressed::Unsure(why)
        }
        // An answer that does not read may be the answer to a note that was
        // taken.
        Some((StepPart::Note, why @ Outcome::Unread(_))) if applied.done.is_empty() => {
            Pressed::Unsure(why)
        }
        Some((_, why)) if applied.done.is_empty() => Pressed::Failed(why),
        Some((_, why)) => Pressed::Cut {
            link,
            posted: posted.map(|p| p.id.as_str().to_owned()),
            done: applied.done,
            why,
        },
    }
}

/// What a page says of `o`, in a plain sentence.
pub fn says(o: &Outcome) -> String {
    says_as(port_site::entry::label(), o)
}

/// [`says`] of a read made as the App: whose sign-in is refused is the
/// factory's, never the person's.
pub fn app_says(o: &Outcome) -> String {
    let adapter = port_site::entry::label();
    match o {
        Outcome::SignedOut => {
            format!("{adapter} does not take the factory's own sign-in. Look again in a minute.")
        }
        o => says_as(adapter, o),
    }
}

/// [`says`], with the adapter's name given.
fn says_as(adapter: &str, o: &Outcome) -> String {
    match o {
        Outcome::SignedOut => format!("{adapter} no longer takes your sign-in. Sign in again."),
        Outcome::Forbidden => format!("{adapter} does not allow this here."),
        Outcome::NotFound => format!("{adapter} has no such ticket."),
        Outcome::Spent { until, .. } => format!(
            "{adapter}'s budget for this is spent until {}. Try again then.",
            chrono::DateTime::from_timestamp(until.secs(), 0)
                .map_or_else(|| "later".to_owned(), |t| t.format("%H:%M UTC").to_string())
        ),
        Outcome::Unavailable { .. } => {
            format!("{adapter} could not be reached just now. Look again in a minute.")
        }
        Outcome::Conflict(_) => "The ticket changed meanwhile. Look again.".to_owned(),
        // The adapter answers these by itself, before anything is sent.
        Outcome::Refused(Refusal::Unsupported | Refusal::ReadOnly) => format!(
            "This cannot be done from here, and {adapter} was not asked. Do it on {adapter}."
        ),
        Outcome::Refused(_) => format!("{adapter} refused it."),
        Outcome::Unread(_) => format!("{adapter}'s answer could not be read."),
    }
}

#[cfg(test)]
mod tests {
    use tehas_ports::{At, Lost, Outcome, Passing, Pool, Refusal, Sent, Unread};

    use super::{app_says, says_as};

    /// A read of the App that is refused tells nobody to sign in again.
    #[test]
    fn a_refusal_of_the_app_is_said_as_the_factorys() {
        let said = app_says(&Outcome::SignedOut);
        assert!(said.contains("the factory's own sign-in"), "{said}");
        assert!(!said.contains("Sign in"), "{said}");
    }

    /// What the adapter does not do is refused before anything is sent, so it is
    /// not said to be refused by the code host.
    #[test]
    fn what_was_never_sent_is_not_said_to_be_refused() {
        for why in [Refusal::Unsupported, Refusal::ReadOnly] {
            let said = says_as("Forge", &Outcome::Refused(why));
            assert_eq!(
                said,
                "This cannot be done from here, and Forge was not asked. Do it on Forge."
            );
        }
    }

    /// Every refusal names the adapter by the label given, and a ticket
    /// that changed meanwhile names nobody.
    #[test]
    fn a_refusal_is_said_with_the_label_given() {
        for o in [
            Outcome::SignedOut,
            Outcome::Forbidden,
            Outcome::NotFound,
            Outcome::Spent {
                pool: Pool::Writes,
                until: At::new(1_793_280_030),
            },
            Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::No,
            },
            Outcome::Refused(Refusal::Invalid),
            Outcome::Unread(Unread::Malformed),
        ] {
            let said = says_as("Forge", &o);
            assert!(said.starts_with("Forge"), "{o:?}: {said}");
        }
        let said = says_as("Forge", &Outcome::Conflict(Lost::Changed));
        assert_eq!(said, "The ticket changed meanwhile. Look again.");
    }
}
