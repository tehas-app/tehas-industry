//! What the ticket pages reach through tehas's ports (I4 slice 17): a
//! ticket as the board reads it (`Board::work_item`), whether a number is
//! a ticket (`Tickets::what_is`), and a person's press. The press acts as
//! the person, whose credential is not served yet: it is refused here, fail
//! closed, until a host can take a lent person's token. The reads run as
//! one pass of the seam's `blocking`, their handles made in it and dropped
//! with it, so a task never shares one. What comes back is the ports'
//! outcomes, never GitHub's words.

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use port_site::{callers, pass};
use tehas_ports::{
    Actor, BoardAsk, Caller, ChangeStates, Depth, HappenedKind, Item, Outcome, PersonKey, Scope,
    Site, Step, Unread, Window, WorkItem,
};

use workshop_sync::ticket_chat;

/// The sentence every path that would press as a person says instead: a
/// person's credential is not served until a host can take a lent token.
pub const PERSON_NOT_SERVED: &str =
    "a person's credential is not served yet, so the workshop cannot press as you.";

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

/// The key a person's user token is held under: one per login, so every
/// session of theirs presses with the token it was signed in with.
pub fn person_key(login: &str) -> PersonKey {
    PersonKey::new(format!("workshop:{}", login.to_ascii_lowercase()))
}

/// Ticket `n` as the board reads it, as the App; None when there is no
/// such ticket (a change's number is none).
///
/// A ticket the page's ask cannot read whole is read again with less, so
/// it is never blank: more open changes closing it than [`CHANGES`] (a
/// fork's pull requests can add them) reads it with no changes, its list
/// empty with `more`, so no pull request is drawn; a note too large to give
/// whole reads its notes cut (`Depth::Cut`), with `more`. Its history and
/// marks are read as asked either way, so its state and presses stand.
pub async fn work_item(site: &Arc<dyn Site>, n: u64) -> Result<Option<WorkItem>, Outcome> {
    work_item_as(site, APP, callers::WORKSHOP_PAGE, n).await
}

/// [`work_item`], read as `by` under `caller`: Obeya's acts read a ticket
/// as the person who presses (I4 slice 20b).
pub async fn work_item_as(
    site: &Arc<dyn Site>,
    by: Actor,
    caller: Caller,
    n: u64,
) -> Result<Option<WorkItem>, Outcome> {
    let Some(key) = ticket_chat::key(n) else {
        return Ok(None);
    };
    let got = pass::blocking(site, caller, move |h| {
        let mut board = h.board(&by)?;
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

/// What a press came to. A press acts as the person, and a person's
/// credential is not served yet: the only answer is the refusal, fail
/// closed. The other answers return with a host that can take a lent
/// person's token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// The press is refused here, with nothing asked. Say
    /// [`PERSON_NOT_SERVED`].
    Refused,
}

/// Applies `step` to ticket `n` as the person whose key is `person`: not
/// served yet, so refused with [`Pressed::Refused`].
pub async fn press(site: &Arc<dyn Site>, person: PersonKey, n: u64, step: Step) -> Pressed {
    press_as(site, callers::WORKSHOP_PAGE, person, n, step).await
}

/// [`press`], under `caller`. A press acts as the person through
/// `TicketWrites::apply`, and a person's credential is not served yet: the
/// press is refused before anything is asked, fail closed.
pub async fn press_as(
    _site: &Arc<dyn Site>,
    _caller: Caller,
    _person: PersonKey,
    _n: u64,
    _step: Step,
) -> Pressed {
    Pressed::Refused
}

/// What a page says of `o`, in a plain sentence.
pub fn says(o: &Outcome) -> String {
    match o {
        Outcome::SignedOut => "GitHub no longer takes your sign-in. Sign in again.".to_owned(),
        Outcome::Forbidden => "GitHub does not allow this here.".to_owned(),
        Outcome::NotFound => "GitHub has no such ticket.".to_owned(),
        Outcome::Spent { until, .. } => format!(
            "GitHub's budget for this is spent until {}. Try again then.",
            chrono::DateTime::from_timestamp(until.secs(), 0)
                .map_or_else(|| "later".to_owned(), |t| t.format("%H:%M UTC").to_string())
        ),
        Outcome::Unavailable { .. } => {
            "GitHub could not be reached just now. Look again in a minute.".to_owned()
        }
        Outcome::Conflict(_) => "The ticket changed meanwhile. Look again.".to_owned(),
        Outcome::Refused(_) => "GitHub refused it.".to_owned(),
        Outcome::Unread(_) => "GitHub's answer could not be read.".to_owned(),
    }
}
