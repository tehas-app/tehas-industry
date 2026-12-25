//! The ticket page (spec `docs/specs/2026-11-05-ticket-state.md`, "The
//! ticket page"): one person's chat about one ticket, the ticket's logbook,
//! and what may be pressed on it.
//!
//! It is drawn on the factory's host site, `<factory>-host.<suffix>/ticket/<n>`
//! (spec `docs/specs/2026-11-08-host-bridge.md`), and in the shell on the
//! landing site, `/f/<factory>/t/<n>` (#2098), where industry's own pages
//! link a ticket and where `/host/ticket/<n>` on the factory's own site
//! leads; the chat site keeps it at `/<factory>/ticket/<n>`.
//!
//! What the page shows is worked out here from what was read, with no
//! network, clock or store (AGENTS.md rule 4): the ticket as the board
//! gave it (`tehas_ports::Board::work_item`, I4 slice 17), the person's own
//! chat rows, everyone's presses and the ticket's history. The server
//! reads those and applies a press through the tickets port
//! (`TicketWrites::apply`), as the person who pressed.

use std::collections::BTreeSet;
use std::future::Future;
use std::num::NonZeroU64;
use std::pin::Pin;

use queue::ticket::{self, Action, Hold, Said, Ticket, mark_of};
use queue::{State, View};
use serde_json::{Value, json};
use site::markdown::{self, Refs};
use tehas_ports::{
    Account, ChangeDigest, ChangeState, CloseReason, Comment, Happened, Mark, Marker,
    Step as PortStep, StepPart, TicketKey, TicketState, WorkItem,
};

use factory_api::ISSUE_MAX;
use factory_api::factory::{Offered, QuestionKind, QuestionOutcome};

use crate::store::{ChatKind, ChatRow, HistoryRow};

/// The longest message a person may send in the chat, in characters.
pub const SAY_MAX: usize = 4000;
/// The longest text one logbook entry shows, in characters.
const LOGBOOK_TEXT_MAX: usize = 2000;
/// How long after a press a history row that says the same is the same
/// change, read back from GitHub, and not shown twice.
const ECHO: i64 = 600;

/// What a press says when the person's account is not one the factory
/// takes work from: tehas would not count it, so it is not written.
pub const NOT_ALLOWED: &str = "Your account is not one this factory takes work from, so the \
     factory would not count this. Ask someone who may assign work here.";
/// What an answer that is not one of the question's choices says.
pub const NOT_A_CHOICE: &str = "That is not one of the question's choices.";
/// What the view says of a question the labels show and the factory no
/// longer asks: it is answered, and the labels catch up at its next look.
pub const ANSWERED: &str = "The question is answered already.";
/// What the view says of a question of a kind industry does not know
/// (tehas may add one in 2.x): its text is in the logbook, and industry
/// offers no answer to it.
pub const UNKNOWN_KIND: &str = "The factory asks a kind of question this workshop does not know, \
     so it offers no answer here. The question is in the logbook.";
/// What the view says when the factory's question could not be read, so no
/// choice is offered.
pub const QUESTION_UNREAD: &str =
    "The factory's question could not be read just now. Look again in a minute.";
/// What the view says of a question it did not ask the factory about: the
/// first view asks no factory, and the full one brings the answers.
pub const QUESTION_NOT_ASKED: &str = "The factory's question has not been asked yet.";
/// What a proposed answer says on a ticket where no question or stop waits.
pub const NO_QUESTION: &str = "No question waits on this ticket.";
/// What a reply says when the person's own sign-in is not held: tehas
/// counts only the person's own words.
pub const NO_OWN_SIGN_IN: &str = "Your own sign-in is needed to answer as yourself. Sign in again.";
/// What a press says that is sent already and not acted on yet.
pub const SENT: &str = "That is sent already. The factory acts on it at its next look.";
/// What a reply says once it is posted.
pub const REPLY_SAID: &str = "Your reply is sent to the planner. It reads it on its next turn.";
/// How long a press waits as pending before it is said to be stale, in
/// seconds.
pub const PENDING_STALE: i64 = 30 * 60;
/// What a press on a ticket of a factory kept by labels alone says.
pub const LABELS_ONLY: &str =
    "This factory's tickets are not changed here. Change it on the issue's own page.";

/// An issue number as a page names it: digits, no leading zero, from 1 to
/// [`ISSUE_MAX`].
pub fn issue_number(s: &str) -> Option<u64> {
    let digits = !s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits || s.starts_with('0') {
        return None;
    }
    s.parse().ok().filter(|n| (1..=ISSUE_MAX).contains(n))
}

/// A boxed future, so the stand-ins of `crate::ports` can be held as trait
/// objects.
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// Ticket `n` of a project whose tickets and blueprints are one item, as
/// the ports name it.
pub fn key(n: u64) -> Option<TicketKey> {
    NonZeroU64::new(n).map(TicketKey::Number)
}

/// The number of `item`'s ticket; 0 for a ticket of another tracker.
pub fn number_of(item: &WorkItem) -> u64 {
    match item.ticket.digest.key {
        TicketKey::Number(n) => n.get(),
        _ => 0,
    }
}

/// A press's step as the tickets port applies it: its note with its
/// markers, the labels it takes off and puts on as marks, and its close. A
/// duplicate closes as a duplicate of `of`; GitHub, which may not take the
/// reason, closes it as not planned, and the note before it names the
/// ticket it duplicates. None when a label is no mark the adapter knows,
/// or a duplicate names no ticket.
pub fn port_step(step: &ticket::Step, of: Option<u64>) -> Option<PortStep> {
    let marks = |labels: &[&str]| -> Option<Vec<Mark>> {
        labels
            .iter()
            .map(|l| Some(mark_of(l)).filter(|m| *m != Mark::Unknown))
            .collect()
    };
    let close = match step.close {
        None => None,
        Some(ticket::Reason::Completed) => Some(CloseReason::Done),
        Some(ticket::Reason::NotPlanned) => Some(CloseReason::NotPlanned),
        Some(ticket::Reason::Duplicate) => Some(CloseReason::Duplicate(key(of?)?)),
    };
    Some(PortStep {
        note: Some(step.comment.clone()).filter(|c| !c.is_empty()),
        markers: step.markers.clone(),
        unmark: marks(&step.remove)?,
        mark: marks(&step.add)?,
        close,
    })
}

/// What the ticket pages need of one factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub factory: String,
    pub repo: String,
    pub tickets: settings::Tickets,
    /// The accounts tehas takes work from beside the App's: its allowed
    /// labellers.
    pub markers: BTreeSet<String>,
    /// The millwright's login and the factory's, whose marked comments are
    /// the machine's: whose ask is open, and whose park ends it.
    pub machine: crate::obeya::Machine,
}

impl Setup {
    pub fn managed(&self) -> bool {
        self.tickets == settings::Tickets::Managed
    }

    /// Whether tehas takes work from `login`: one of `markers` or the App's
    /// own, in any case. A person's login is the identity port's, folded to lower
    /// case, while `TEHAS_ALLOWED_LABELERS` keeps the spelling it was
    /// written in, as GitHub's own labels are matched to it.
    pub fn takes_from(&self, login: &str) -> bool {
        let app = &*self.machine.millwright;
        let mut takes = self.markers.iter().map(String::as_str).chain([app]);
        !login.is_empty() && takes.any(|m| m.eq_ignore_ascii_case(login))
    }
}

/// Where `n` sits in an epic of `view`: the epic, and its place among the
/// parts, from 1.
pub fn epic_of(view: &View, n: u64) -> Option<(u64, usize)> {
    view.epics.values().find_map(|e| {
        e.parts
            .iter()
            .position(|p| p.issue == n)
            .map(|i| (e.epic, i + 1))
    })
}

/// What `n` waits on, as the page holds it: the open tickets its blocked
/// marker names and its links hold it on, as the queue reads them. The
/// parts before it in its epic are not among them: an epic's order only
/// ranks (spec `2026-11-05-ticket-state.md`, "A part of an epic waits only
/// on what it needs").
pub fn waits_of(view: &View, n: u64) -> Vec<u64> {
    let mut on: Vec<u64> = match view.state(n) {
        Some(State::Waits(b)) => b.clone(),
        _ => Vec::new(),
    };
    on.sort_unstable();
    on
}

/// Whether the factory holds `n` on a blocker the queue cannot name: a
/// link to another repository, or a marker or link list that does not read.
pub fn unnamed_of(view: &View, n: u64) -> bool {
    matches!(view.state(n), Some(State::Unnamed(_) | State::Unreadable))
}

/// How far GitHub's clock and ours may be apart when a cut's note is looked
/// for by its time, in seconds.
const CLOCKS_APART: i64 = 120;

/// A press GitHub took part of (I4 slice 17): its note was posted, or may
/// have been, and the parts after it were not applied. Kept for the person
/// who pressed, so their next press of the same action finishes it, settled
/// by a read, never sent twice: the note found on the ticket, the parts
/// left alone are applied; not found, the press is posted again whole.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Cut {
    /// What was pressed.
    pub action: Action,
    /// The note's text and markers, to find it by when its id is not known.
    pub note: Option<String>,
    pub markers: Vec<Marker>,
    /// The parts not applied: the marks to take off and put on, the close.
    pub undone: PortStep,
    /// The note's id, when GitHub answered it.
    pub posted: Option<String>,
    /// When the press began, in Unix seconds.
    pub at: i64,
}

impl Cut {
    /// What is left of `step` once the parts `done` were applied.
    pub fn of(
        action: &Action,
        step: &PortStep,
        done: &[StepPart],
        posted: Option<String>,
        at: i64,
    ) -> Cut {
        let mut undone = PortStep {
            note: None,
            markers: Vec::new(),
            unmark: step.unmark.clone(),
            mark: step.mark.clone(),
            close: step.close.clone(),
        };
        for part in done {
            match part {
                StepPart::Unmark(m) => undone.unmark.retain(|x| x != m),
                StepPart::Mark(m) => undone.mark.retain(|x| x != m),
                StepPart::Close => undone.close = None,
                _ => {}
            }
        }
        Cut {
            action: action.clone(),
            note: step.note.clone(),
            markers: step.markers.clone(),
            undone,
            posted,
            at,
        }
    }

    /// Whether the cut's note is on `item`: by its id when GitHub gave one,
    /// or a comment by `login`, posted since the press began (give or take
    /// [`CLOCKS_APART`]), with the same text and markers: all a note whose
    /// answer was lost leaves.
    pub fn noted(&self, item: &WorkItem, login: &str) -> bool {
        item.ticket_comments().items.iter().any(|c| {
            self.posted.as_deref() == Some(c.id.as_str())
                || (c
                    .author
                    .as_ref()
                    .is_some_and(|a| a.login.as_str().eq_ignore_ascii_case(login))
                    && c.created.secs() >= self.at - CLOCKS_APART
                    && c.body.trim() == self.note.as_deref().unwrap_or("").trim()
                    && (c.markers == self.markers || c.markers == ticket::uncounted(&self.markers)))
        })
    }

    /// The step that finishes the press, its note found: the parts left.
    pub fn finish(&self) -> PortStep {
        self.undone.clone()
    }

    /// The step that posts the press again, its note not found.
    pub fn again(&self) -> PortStep {
        let mut step = self.undone.clone();
        step.note.clone_from(&self.note);
        step.markers.clone_from(&self.markers);
        step
    }

    /// Whether the cut is too old to finish: past [`PENDING_STALE`], the
    /// ticket may have moved on, and a press is decided afresh.
    pub fn stale(&self, now: i64) -> bool {
        now - self.at >= PENDING_STALE
    }
}

/// The ticket's state as the page shows it, from the ticket as the board
/// read it, what it waits on, and whether it is held on a blocker nobody
/// can name ([`unnamed_of`]). A factory kept by labels has no holds.
pub fn item_state(item: &WorkItem, managed: bool, waits: &[u64], unnamed: bool) -> Ticket {
    if !is_open(item) {
        return Ticket::Done;
    }
    let hold = if managed { hold_of(item) } else { None };
    ticket::read(&item.ticket.digest.marks, waits, unnamed, hold.as_ref())
}

/// Whether the ticket is open.
pub fn is_open(item: &WorkItem) -> bool {
    item.ticket.digest.state == TicketState::Open
}

fn login(a: Option<&Account>) -> Option<&str> {
    a.map(|a| a.login.as_str())
}

/// The ticket's live hold, as the queue reads it (`open_work::hold_of`): its
/// hold comments against the newest approval mark put on in its history.
pub fn hold_of(item: &WorkItem) -> Option<Hold> {
    crate::open_work::hold_of(item).map(|(h, _)| h)
}

/// Whether an action needs an account the factory takes work from: each
/// one tehas reads as a person's say on the work, and a move in its order.
pub fn needs_allowed(a: &Action) -> bool {
    matches!(
        a,
        Action::Start
            | Action::Retry
            | Action::Plan
            | Action::Refine
            | Action::Release
            | Action::Top
            | Action::Answer { .. }
            | Action::Reply { .. }
    )
}

/// What a press did, in plain words, as every chat about the ticket shows
/// it. The same words as the history's, where the history says it too.
pub fn pressed(a: &Action, by: &str) -> String {
    match a {
        Action::Start => format!("{by} assigned this to be worked on"),
        Action::Hold { reason } => format!("{by} held this: {}", reason.trim()),
        Action::Release => format!("{by} released the hold"),
        Action::Top => format!("{by} moved this to the top of the queue"),
        Action::Retry => format!("{by} asked the factory to try again"),
        Action::Plan => format!("{by} asked for a blueprint"),
        Action::Refine => format!("{by} asked to refine this"),
        Action::Answer { choice } => format!("{by} answered: {}", choice.trim()),
        Action::Reply { .. } => format!("{by} replied to the planner"),
        Action::Log { .. } => format!("{by} added a message to the logbook"),
        Action::Close { reason, of, .. } => match (reason, of) {
            (ticket::Reason::Duplicate, Some(m)) => {
                format!("{by} closed this as a duplicate of #{m}")
            }
            (ticket::Reason::NotPlanned, _) => format!("{by} closed this as not planned"),
            _ => format!("{by} closed this as completed"),
        },
    }
}

/// Whether the assistant may propose `a`: any press but "Add to logbook",
/// which only the person makes, on a message of their own, a close, which
/// the person chooses on their own with its reason, and a reply, which is
/// the person's own words.
pub fn proposable(a: &Action) -> bool {
    !matches!(
        a,
        Action::Log { .. } | Action::Close { .. } | Action::Reply { .. }
    )
}

/// A proposed press as its button says it.
pub fn proposal(a: &Action) -> String {
    match a {
        Action::Start => "Start".to_owned(),
        Action::Hold { reason } => format!("Hold: {}", reason.trim()),
        Action::Release => RELEASE.to_owned(),
        Action::Top => "To the top".to_owned(),
        Action::Retry => "Retry".to_owned(),
        Action::Plan => "Ask for a blueprint".to_owned(),
        Action::Refine => "Refine".to_owned(),
        Action::Answer { choice } => format!("Answer: {}", choice.trim()),
        Action::Reply { text } => format!("Reply to the planner: {}", text.trim()),
        Action::Log { .. } => "Add to logbook".to_owned(),
        Action::Close { .. } => "Close".to_owned(),
    }
}

/// The press that ends a hold, by what it does: `act` puts `tehas:ready` on
/// with it, whatever the ticket waited on.
const RELEASE: &str = "Release and start";

/// The quick actions above the message box, in the page's order.
const QUICK: [(&str, &str); 6] = [
    ("start", "Start"),
    ("hold", "Hold"),
    ("release", RELEASE),
    ("top", "To the top"),
    ("retry", "Retry"),
    ("plan", "Blueprint"),
];

fn probe(kind: &str) -> Action {
    match kind {
        "start" => Action::Start,
        // Any reason: the page asks for one before it sends the press.
        "hold" => Action::Hold {
            reason: "a reason".to_owned(),
        },
        "release" => Action::Release,
        "top" => Action::Top,
        "retry" => Action::Retry,
        _ => Action::Plan,
    }
}

/// Why `action` by `by` may not be pressed now, or None. The server asks
/// this again when a press arrives, so a page drawn from an old state
/// cannot write.
pub fn refused(now: &Ticket, action: &Action, by: &str, allowed: bool) -> Option<String> {
    if let Err(why) = ticket::act(now, action, by) {
        return Some(why);
    }
    (needs_allowed(action) && !allowed).then(|| NOT_ALLOWED.to_owned())
}

/// The quick actions of a managed ticket, each with why it is greyed out.
/// A factory kept by labels has none.
pub fn actions(now: &Ticket, managed: bool, allowed: bool, by: &str) -> Vec<Value> {
    if !managed {
        return Vec::new();
    }
    let held = matches!(now, Ticket::Held(_));
    QUICK
        .iter()
        // Release is offered only on a held ticket, Hold only on one that
        // is not: one of the two is the button.
        .filter(|(kind, _)| match *kind {
            "hold" => !held,
            "release" => held,
            _ => true,
        })
        .map(|(kind, text)| {
            let why = refused(now, &probe(kind), by, allowed);
            json!({ "kind": kind, "text": text, "enabled": why.is_none(), "why": why })
        })
        .chain((*now == Ticket::Question).then(|| {
            let probe = Action::Reply {
                text: "words".to_owned(),
            };
            let why = refused(now, &probe, by, allowed);
            json!({
                "kind": "reply",
                "text": "Reply to the planner",
                "enabled": why.is_none(),
                "why": why,
            })
        }))
        .collect()
}

/// What the answer press says when the factory records it.
pub const ANSWER_SAID: &str = "Your answer is sent to the factory. It acts on it at its next look.";
/// What the answer press says when it names another account than the one
/// signed in: tehas trusts `--by` as the host's caller, so the workshop
/// answers only as the person who pressed.
pub const ANSWER_NOT_YOURS: &str = "An answer is given as the account signed in, not as another.";
/// What the answer press says when it names another ticket than its route.
pub const ANSWER_OTHER_TICKET: &str = "The answer names another ticket than this one.";
/// What the answer press says when tehas takes no answer under the person's
/// login (`AnswerAsk::new`).
pub const ANSWER_LOGIN: &str = "The factory's release takes no answer under this login. \
                                Another person of the factory's list can answer.";
/// What the answer press says when no question of that kind waits, or the
/// question does not offer the option (tehas answer's exit 3).
pub const NOTHING_WAITS: &str =
    "No question waits on this ticket for that answer, or it does not offer that choice.";
/// What the answer press says of words that are empty or longer than tehas
/// reads (`factory_api::factory::TEXT_MAX`).
pub const WORDS_BOUND: &str = "An answer in words holds some words, and at most 1 MiB of them.";
/// The choice word an answer in words is pressed with, and waits as.
pub const TEXT: &str = "text";
/// What the answer press says when the gate gave no answer in time: the
/// answer may have been recorded, and the ticket shows it on its next look.
pub const ANSWER_UNKNOWN: &str = "The factory did not say in time whether it has the answer. \
     The ticket shows it on its next look.";
/// What an answer press says before the sync has read the factory's
/// features and found every one industry needs, `answer` and `question`
/// among them.
pub const ANSWERS_UNREAD: &str =
    "The factory's features have not been read yet. Try again in a minute.";
/// What the answer press says when the factory did not keep the answer.
pub const NOT_KEPT: &str = "The factory could not keep the answer. Try again.";

/// The answer press of industry 2.0 (tehas-obeya#61): `{"issue", "choice",
/// "text"?, "by"}`, with a `kind` of `answer` allowed beside them. A route
/// tells it from the other presses by its `by`. A body with another field,
/// or a field of another type, is no press.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnswerBody {
    #[serde(default)]
    kind: Option<String>,
    issue: u64,
    /// A word of [`factory_api::factory::Choice`]: `retry`, `retry-text` or
    /// `park` for a stop, `option:<k>`, `update` or `end` for a planning
    /// question, or `text`, with `text`, for an answer in words.
    choice: String,
    #[serde(default)]
    text: Option<String>,
    by: String,
}

/// The answer `body` asks of ticket `n`'s factory, or the sentence of why it
/// cannot be sent. Pure: the route checks who `by` is.
pub fn answer_press(
    body: &AnswerBody,
    n: u64,
) -> Result<factory_api::factory::AnswerAsk, &'static str> {
    const NOT_A_PRESS: &str = "the body is not a press";
    if body.kind.as_deref().is_some_and(|k| k != "answer") {
        return Err(NOT_A_PRESS);
    }
    if body.issue != n {
        return Err(ANSWER_OTHER_TICKET);
    }
    use factory_api::factory::{AnswerAsk, Choice};
    let no_ask = || match queue::login::is_login(&body.by) {
        true => ANSWER_LOGIN,
        false => NOT_A_PRESS,
    };
    // Words are an answer of their own, never beside another choice.
    match (body.choice.as_str(), &body.text) {
        (TEXT, Some(words)) => {
            if words.is_empty() || words.len() > factory_api::factory::TEXT_MAX {
                return Err(WORDS_BOUND);
            }
            AnswerAsk::new(n, Choice::Text(words.clone()), &body.by).ok_or_else(no_ask)
        }
        (TEXT, None) | (_, Some(_)) => Err(NOT_A_PRESS),
        (word, None) => {
            let choice = Choice::from_word(word).ok_or(NOT_A_CHOICE)?;
            AnswerAsk::new(n, choice, &body.by).ok_or_else(no_ask)
        }
    }
}

/// Whether an answer may go to the question `asked` says waits, or why
/// not: one of a kind industry does not know takes no answer from here,
/// however it was pressed (a page drawn before the kind changed, Obeya's
/// words, a direct press or a proposal). A question that was not read, or
/// none, leaves it to `tehas answer`, which refuses an answer no question
/// takes. Pure: the route asks the factory first.
pub fn answer_asked(asked: &Asked) -> Result<(), &'static str> {
    match asked {
        Asked::Read(QuestionOutcome::Waits { question })
            if question.kind() == QuestionKind::Unknown =>
        {
            Err(UNKNOWN_KIND)
        }
        _ => Ok(()),
    }
}

/// Why an answer press goes nowhere, before anything runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerRefused {
    /// The sync has not read the factory's features yet.
    Unread,
    /// The sync read them, and they lack this one industry needs, so
    /// industry does not manage the factory.
    Lacks(&'static str),
}

impl AnswerRefused {
    pub fn says(self) -> String {
        match self {
            AnswerRefused::Unread => ANSWERS_UNREAD.to_owned(),
            AnswerRefused::Lacks(feature) => lacks(feature),
        }
    }
}

/// What an answer press says of a factory whose features lack `feature`,
/// one industry needs.
pub fn lacks(feature: &str) -> String {
    format!("This factory's tehas lacks \"{feature}\", so industry does not manage it.")
}

/// Whether an answer goes to `tehas answer`, given what the sync read of
/// the factory's features (None before the first read), or why it goes
/// nowhere. Industry 2.0 answers through `tehas answer` and `tehas
/// question` alone, which every factory it manages has. Pure: the one
/// decision of an answer press, whichever route took it, and of the view's
/// answers.
pub fn answer_route(features: Option<crate::watch::Features>) -> Result<(), AnswerRefused> {
    use crate::watch::Features;
    match features {
        None => Err(AnswerRefused::Unread),
        Some(Features::Lacks(feature)) => Err(AnswerRefused::Lacks(feature)),
        Some(Features::Manageable) => Ok(()),
    }
}

/// A press sent and not acted on yet: its kind, its choice for an answer,
/// who pressed and when, in Unix seconds. Kept until the sync sees the
/// ticket move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    pub kind: String,
    pub choice: Option<String>,
    pub by: String,
    pub at: i64,
}

/// The pending record `a` by `by` at `at` leaves: the presses the factory
/// acts on at its next look. A move in the work order, a logbook entry and
/// a close are done once written, and leave none.
pub fn pending_of(a: &Action, by: &str, at: i64) -> Option<Pending> {
    let (kind, choice) = match a {
        Action::Start => ("start", None),
        Action::Retry => ("retry", None),
        Action::Plan => ("plan", None),
        Action::Refine => ("refine", None),
        Action::Hold { .. } => ("hold", None),
        Action::Release => ("release", None),
        Action::Answer { choice } => ("answer", Some(choice.clone())),
        // tehas reads the newest reply alone, so a second one before its
        // look would hide the first: it waits as the same press.
        Action::Reply { .. } => ("reply", None),
        Action::Top | Action::Log { .. } | Action::Close { .. } => return None,
    };
    Some(Pending {
        kind: kind.to_owned(),
        choice,
        by: by.to_owned(),
        at,
    })
}

/// Whether `p` is past [`PENDING_STALE`] at `now`: it no longer holds a
/// press back, and the view says it is stale.
pub fn stale(p: &Pending, now: i64) -> bool {
    now - p.at >= PENDING_STALE
}

/// Whether `a` is the press `p` waits on, so it is refused with [`SENT`]: the
/// same kind and choice, while `p` is not stale.
pub fn repeats(p: &Pending, a: &Action, now: i64) -> bool {
    !stale(p, now)
        && pending_of(a, &p.by, now).is_some_and(|q| q.kind == p.kind && q.choice == p.choice)
}

/// Whether the sync's new history `rows` of the ticket say it moved since
/// `p` was pressed: a change at or after the press that someone other than
/// the presser made. The press's own label change is not the factory acting.
pub fn moved(p: &Pending, rows: &[HistoryRow]) -> bool {
    rows.iter()
        .any(|r| r.at >= p.at && !matches!(&r.source, ticket::Source::Person(who) if queue::login::same_login(who, &p.by)))
}

/// The view's `pending`.
pub fn pending_json(p: Option<&Pending>, now: i64) -> Value {
    match p {
        None => Value::Null,
        Some(p) => json!({
            "kind": p.kind,
            "choice": p.choice,
            "by": p.by,
            "at": p.at,
            "stale": stale(p, now),
        }),
    }
}

/// `text` without HTML comments, the hidden markers a comment carries.
fn without_markers(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start..].find("-->") {
            Some(end) => rest = &rest[start + end + 3..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out.trim().to_owned()
}

/// `text` cut to `max` characters, and how many were left out. A cut text
/// ends in an ellipsis.
fn cut(text: &str, max: usize) -> (String, usize) {
    match text.char_indices().nth(max) {
        Some((i, _)) => (format!("{}…", &text[..i]), text[i..].chars().count()),
        None => (text.to_owned(), 0),
    }
}

/// The ticket's logbook with every text whole, as [`logbook`] lists it.
/// The texts come without our markers, as the adapter read them, and
/// without any other hidden comment.
pub fn whole(item: &WorkItem) -> Vec<Value> {
    let d = &item.ticket.digest;
    let why = crate::whose_text::says(item).map(|s| format!("{s}\n\n"));
    let why = why.unwrap_or_default();
    let mut out = vec![json!({
        "id": "opened",
        "at": d.created.secs(),
        "who": login(d.author.as_ref()).unwrap_or("someone"),
        "kind": "opened",
        "text": why + &without_markers(&item.ticket.text),
        "url": d.link.as_str(),
    })];
    // A recalled hold is the state's: when it was said is not known here.
    let said = item.ticket_comments().items.iter();
    out.extend(
        said.filter(|c| c.id.as_str() != crate::open_work::RECALLED)
            .map(logbook_entry),
    );
    out
}

/// What the logbook says above a hold that does not count, where no cut of
/// a long text reaches it.
fn not_held(who: &str) -> String {
    format!(
        "(This does not hold the ticket: {who} is not a person this factory takes work from and may not set labels in the repository.)"
    )
}

fn logbook_entry(c: &Comment) -> Value {
    let who = login(c.author.as_ref()).unwrap_or("someone");
    let said = Said {
        at: 0,
        author: who,
        markers: &c.markers,
        body: &c.body,
    };
    let (kind, text) = match ticket::hold_live(&[said], None) {
        Some(h) => ("hold", format!("{} held this: {}", h.by, h.reason)),
        None if ticket::is_uncounted(&c.markers) => (
            "",
            format!("{}\n\n{}", not_held(who), without_markers(&c.body)),
        ),
        None => ("", without_markers(&c.body)),
    };
    json!({
        // The comment's id, as the site names it (GitHub's adapter: its
        // number, which `tehas question` names it by too): it stays the
        // same as comments come and go, where a place would not.
        "id": c.id.as_str(),
        "at": c.created.secs(),
        "who": who,
        "kind": kind,
        "text": text,
        "url": c.link.as_str(),
    })
}

/// One entry of the ticket's logbook by its id, its text whole.
pub fn entry(item: &WorkItem, id: &str) -> Option<Value> {
    whole(item).into_iter().find(|e| e["id"] == id)
}

/// The ticket's logbook: the issue's own text and its comments on GitHub,
/// oldest first, with who and when. A hold comment is said in plain words,
/// as the page says every hold, without the label that releases it. A long
/// text is cut, and `more` says how many characters were left out, so a
/// reader never takes a cut text for a whole one.
pub fn logbook(item: &WorkItem) -> Vec<Value> {
    whole(item)
        .into_iter()
        .map(|mut e| {
            let (text, more) = cut(e["text"].as_str().unwrap_or(""), LOGBOOK_TEXT_MAX);
            e["text"] = json!(text);
            e["more"] = json!(more);
            e
        })
        .collect()
}

/// One person's chat as the page draws it, oldest first: their own
/// messages and presses as bubbles, everyone else's presses and the
/// ticket's history as lines between them. A history row that only says
/// again what a press just did is left out.
pub fn thread(own: &[ChatRow], presses: &[ChatRow], history: &[HistoryRow]) -> Vec<Value> {
    let mut out: Vec<(i64, i64, Value)> = Vec::new();
    for r in own {
        let row = match r.kind {
            ChatKind::Say | ChatKind::Press => json!({
                "id": r.id,
                "at": r.at,
                "kind": if r.kind == ChatKind::Say { "say" } else { "press" },
                "who": r.login,
                "text": r.text,
                "logged": r.logged,
            }),
            // An answer may go to the logbook as the person's, once they
            // have read and edited it; a turn that failed may not.
            ChatKind::Assistant => json!({
                "id": r.id,
                "at": r.at,
                "kind": "assistant",
                "text": r.text,
                "logged": r.logged,
                "may_log": r.text != crate::assistant::NO_ANSWER,
                "shaped": r.shaped,
            }),
            // A file the person attached: its chip on the page, its text for
            // the assistant. A row that does not read is left out.
            ChatKind::File => match serde_json::from_str::<Value>(&r.text) {
                Ok(f) if f["name"].is_string() => json!({
                    "id": r.id,
                    "at": r.at,
                    "kind": "file",
                    "who": r.login,
                    "name": f["name"],
                    "file_kind": f["kind"],
                    "size": f["size"],
                    "how": f["how"],
                    // Every item carries its text in plain words; a file
                    // read to none is said by its name.
                    "text": f["text"].as_str().or(f["name"].as_str()),
                }),
                _ => continue,
            },
            // A row that does not read as a press or a change is no button.
            ChatKind::Propose => match serde_json::from_str::<Action>(&r.text) {
                Ok(a) if proposable(&a) => json!({
                    "id": r.id,
                    "at": r.at,
                    "kind": "propose",
                    "press": a,
                    "text": proposal(&a),
                }),
                Ok(_) => continue,
                Err(_) => match serde_json::from_str::<crate::assistant::KeptEdit>(&r.text) {
                    // A new title and text, shown whole, saved only by the
                    // person's own press.
                    Ok(k) => json!({
                        "id": r.id,
                        "at": r.at,
                        "kind": "edit",
                        "text": "A new title and text",
                        "title": k.edit.title,
                        "body": k.edit.body,
                        "shaped_with": k.shaped_with,
                        "saved": r.logged.is_some(),
                    }),
                    Err(_) => continue,
                },
            },
        };
        out.push((r.at, r.id, row));
    }
    // One of their own is in `own` already, by its id: a login may have been
    // another account's, whose presses are lines like anyone's.
    let others = presses.iter().filter(|r| own.iter().all(|o| o.id != r.id));
    for r in others.clone() {
        out.push((
            r.at,
            r.id,
            json!({ "at": r.at, "kind": "line", "text": r.text, "logged": r.logged }),
        ));
    }
    let all_presses: Vec<&ChatRow> = own
        .iter()
        .filter(|r| r.kind == ChatKind::Press)
        .chain(others)
        .collect();
    for h in history {
        let echo = all_presses.iter().any(|p| {
            (p.at..=p.at + ECHO).contains(&h.at)
                && (p.text == h.what || p.text.starts_with(&format!("{}:", h.what)))
        });
        if !echo {
            out.push((
                h.at,
                0,
                json!({ "at": h.at, "kind": "line", "text": h.what }),
            ));
        }
    }
    out.sort_by_key(|(at, id, _)| (*at, *id));
    out.into_iter().map(|(_, _, v)| v).collect()
}

fn numbers(on: &[u64]) -> String {
    let names: Vec<String> = on.iter().map(|n| format!("#{n}")).collect();
    match names.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The line at the top of the chat for a ticket that waits.
pub fn waits_line(on: &[u64], epic: Option<(u64, usize)>) -> String {
    let head = match epic {
        Some((e, part)) => format!("Part {part} of epic #{e}. "),
        None => String::new(),
    };
    format!(
        "{head}It waits on {}, and can be assigned to be worked on once {}.",
        numbers(on),
        if on.len() == 1 {
            "it closes"
        } else {
            "they close"
        }
    )
}

/// The state's colour on the page.
pub fn tone(now: &Ticket) -> &'static str {
    match now {
        Ticket::Running | Ticket::Planning | Ticket::Refreshing | Ticket::Phase(_) => "run",
        Ticket::Question | Ticket::NeedsPerson => "ask",
        Ticket::Held(_) | Ticket::Waits(_) | Ticket::Blocked | Ticket::InReview => "wait",
        Ticket::Queued => "go",
        Ticket::Done | Ticket::NotReady => "idle",
    }
}

/// What one person's ticket page is drawn from.
pub struct Page<'a> {
    pub factory: &'a str,
    pub number: u64,
    pub issue: &'a WorkItem,
    pub managed: bool,
    pub now: &'a Ticket,
    pub epic: Option<(u64, usize)>,
    pub allowed: bool,
    pub login: &'a str,
    pub own: &'a [ChatRow],
    pub presses: &'a [ChatRow],
    pub history: &'a [HistoryRow],
    /// Whether this workshop has the assistant, and whether it is answering
    /// this person about this ticket now.
    pub assistant: bool,
    pub thinking: bool,
    /// What the sync read of the factory's features: every one industry
    /// needs, `answer` and `question` among them, or the first it lacks;
    /// None before the first read. The answers and proposals are decided by
    /// [`answer_route`] from it, as the route decides the press.
    pub has_answer: Option<crate::watch::Features>,
    /// Whether the factory's `tehas question` was asked of the ticket, and
    /// what it said. The answers offered are its choices, and no other.
    pub asked: &'a Asked,
}

/// What the view knows of the question a ticket waits on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The factory was not asked: the first view, which asks no factory, a
    /// ticket that shows no question or stop, or a factory whose features
    /// the sync has not found whole.
    NotAsked,
    /// It was asked and did not answer in time, or what it said did not
    /// read.
    Unread,
    /// What it said.
    Read(QuestionOutcome),
}

/// The view's `question` or `stop`: the answers of the question of one
/// kind that waits, each `{label, choice}` with the word the press sends,
/// as `tehas question` gave them, and why none may be pressed now, if none
/// may.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Answers {
    pub answers: Vec<Offered>,
    pub why: Option<String>,
}

/// The [`Answers`] of the question of `kind`. A question of another kind,
/// or none, offers nothing. One of a kind industry does not know offers
/// nothing either, whatever the labels show, and says so: it is drawn by
/// its text alone, in the logbook.
fn answers(p: &Page<'_>, kind: QuestionKind) -> Answers {
    let offered: Vec<Offered> = match p.asked {
        Asked::Read(QuestionOutcome::Waits { question }) if question.kind() == kind => {
            question.choices().to_vec()
        }
        _ => Vec::new(),
    };
    let unoffered = match p.asked {
        Asked::NotAsked => QUESTION_NOT_ASKED,
        Asked::Unread => QUESTION_UNREAD,
        Asked::Read(_) => ANSWERED,
    };
    // An unknown kind is said before who may answer: no one may, here.
    let why = answer_route(p.has_answer)
        .err()
        .map(AnswerRefused::says)
        .or(answer_asked(p.asked).err().map(str::to_owned))
        .or((!p.allowed).then(|| NOT_ALLOWED.to_owned()))
        .or(offered.is_empty().then(|| unoffered.to_owned()));
    Answers {
        answers: offered,
        why,
    }
}

/// The kind of question the ticket's view offers answers to: a planning
/// question's or a stop's, or none.
fn asks(p: &Page<'_>) -> Option<QuestionKind> {
    match p.now {
        Ticket::Question if p.managed && ticket::locked(p.now).is_none() => {
            Some(QuestionKind::Plan)
        }
        Ticket::NeedsPerson if p.managed => Some(QuestionKind::Park),
        _ => None,
    }
}

/// The page's JSON: everything the script draws. It holds this person's
/// chat and no one else's, and names no label.
pub fn view(p: &Page<'_>) -> Value {
    let lock = ticket::locked(p.now);
    let waits = match p.now {
        Ticket::Waits(on) => Some(json!({
            "on": on,
            "epic": p.epic.map(|(e, _)| e),
            "text": waits_line(on, p.epic),
        })),
        _ => None,
    };
    let kind = asks(p);
    let question = (kind == Some(QuestionKind::Plan)).then(|| answers(p, QuestionKind::Plan));
    let stop = (kind == Some(QuestionKind::Park)).then(|| answers(p, QuestionKind::Park));
    json!({
        "factory": p.factory,
        "issue": p.number,
        "title": p.issue.ticket.digest.title,
        "url": p.issue.ticket.digest.link.as_str(),
        "you": p.login,
        "managed": p.managed,
        "state": { "says": ticket::says(p.now), "tone": tone(p.now) },
        "lock": lock,
        "waits": waits,
        "question": question,
        "stop": stop,
        "actions": actions(p.now, p.managed, p.allowed, p.login),
        "chat": as_markdown(proposals(thread(p.own, p.presses, p.history), p), |r| r["kind"] == "assistant"),
        "assistant": { "on": p.assistant, "thinking": p.thinking },
        "logbook": as_markdown(with_question(logbook(p.issue), p.asked), |e| e["text"] != ""),
        // The changes that close it were too many to read (more open ones
        // than the page reads): no pull request is drawn, and this says so.
        "changes_unread": p.issue.changes.more && p.issue.changes.items.is_empty(),
    })
}

/// The logbook with the comment of the question that waits as a `question`
/// entry: `tehas question` names that comment by its id (`comment`), which
/// is the entry's. A comment it does not name is no question, whatever it
/// says, and a question the store keeps no comment for marks none.
/// The ticket view is the one owner of the kind, since only it asks the
/// factory: [`whole`], [`entry`] and [`logbook`] mark no question, nor do
/// the assistant's `read_ticket` and `read_entry` or Obeya's entry route.
fn with_question(mut entries: Vec<Value>, asked: &Asked) -> Vec<Value> {
    if let Asked::Read(QuestionOutcome::Waits { question }) = asked
        && let Some(comment) = question.comment()
    {
        let id = comment.to_string();
        for e in entries
            .iter_mut()
            .filter(|e| e["id"] == id.as_str() && e["kind"] == "")
        {
            e["kind"] = json!("question");
        }
    }
    entries
}

/// `rows` with the text of each that `shown` picks also as `html`, from the
/// one Markdown renderer: the logbook as GitHub writes it, and the
/// assistant's answers. `text` stays, since "Add to logbook" edits it. An
/// answer plugin skills shaped has no live link: the skill's text, not the
/// factory's rules, may have put it there.
fn as_markdown(mut rows: Vec<Value>, shown: impl Fn(&Value) -> bool) -> Vec<Value> {
    for row in rows.iter_mut().filter(|r| shown(r)) {
        let refs = if row["shaped"] == true {
            Refs::Unlinked
        } else {
            Refs::Tickets
        };
        let html = markdown::render(row["text"].as_str().unwrap_or(""), refs);
        row["html"] = json!(html);
    }
    rows
}

/// The chat with each proposed press greyed out, and why, as the quick
/// action of the same press would be. A proposed answer is the answer press
/// of the choice it names, offered while the question that waits offers
/// that choice, and said by the choice's label. The server asks again on
/// the press.
fn proposals(mut chat: Vec<Value>, p: &Page<'_>) -> Vec<Value> {
    let block = asks(p).map(|kind| answers(p, kind));
    for row in chat.iter_mut().filter(|r| r["kind"] == "propose") {
        let why = match serde_json::from_value::<Action>(row["press"].clone()) {
            Ok(_) if !p.managed => Some(LABELS_ONLY.to_owned()),
            Ok(Action::Answer { choice }) => {
                row["press"] = json!({"issue": p.number, "choice": choice, "by": p.login});
                let Some(block) = &block else {
                    row["enabled"] = json!(false);
                    row["why"] = json!(NO_QUESTION);
                    continue;
                };
                let typed = factory_api::factory::Choice::from_word(&choice);
                let found = block
                    .answers
                    .iter()
                    .find(|o| typed.as_ref() == Some(o.choice()));
                match found {
                    Some(o) => {
                        row["text"] = json!(format!("Answer: {}", o.label()));
                        block.why.clone()
                    }
                    // Nothing offered: why, as the ticket's own block says
                    // it. Something else offered: not one of them.
                    None if block.answers.is_empty() => block.why.clone(),
                    None => Some(NOT_A_CHOICE.to_owned()),
                }
            }
            Ok(a) => refused(p.now, &a, p.login, p.allowed),
            Err(_) => Some("This is not a press.".to_owned()),
        };
        row["enabled"] = json!(why.is_none());
        row["why"] = json!(why);
    }
    chat
}

/// The pull request of the ticket for its progress line, as the board
/// gives the changes that close it: the one merged, else one still open.
/// None when it gives neither.
pub fn pull_request(item: &WorkItem) -> Option<&ChangeDigest> {
    let prs = &item.changes.items;
    let merged = prs
        .iter()
        .find(|p| matches!(p.state, ChangeState::Merged { .. }));
    let open = prs.iter().find(|p| p.state == ChangeState::Open);
    merged.or(open)
}

/// Who closed the ticket last, as its history says; None while it is
/// open, or when the history does not name them.
pub fn closed_by(item: &WorkItem) -> Option<String> {
    if is_open(item) {
        return None;
    }
    item.ticket
        .history
        .items
        .iter()
        .rfind(|e| matches!(e.what, Happened::Closed { .. }))
        .and_then(|e| login(e.by.as_ref()))
        .map(str::to_owned)
}

/// When the ticket was closed, in Unix seconds.
pub fn closed_at(item: &WorkItem) -> Option<i64> {
    item.ticket.closed.map(|at| at.secs())
}

/// The title of the ticket's target, when it has one.
pub fn milestone(item: &WorkItem) -> Option<String> {
    item.ticket
        .digest
        .target
        .as_ref()
        .map(|t| t.title.clone())
        .filter(|t| !t.is_empty())
}

/// Whether a done ticket shipped: the factory said so with its shipped
/// mark, or a merged pull request closed it.
pub fn shipped(item: &WorkItem, pr: Option<&ChangeDigest>) -> bool {
    item.ticket
        .digest
        .marks
        .contains(&Mark::State(tehas_ports::State::Shipped))
        || pr.is_some_and(|p| matches!(p.state, ChangeState::Merged { .. }))
}

/// Whether a planning flow's mark is on the ticket.
pub fn planning_labels(item: &WorkItem) -> bool {
    let marks = &item.ticket.digest.marks;
    marks.contains(&Mark::Act(tehas_ports::Act::Plan))
        || marks.contains(&Mark::Act(tehas_ports::Act::Refine))
}
