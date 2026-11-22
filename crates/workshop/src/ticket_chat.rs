//! The ticket page (spec `docs/specs/2026-11-05-ticket-state.md`, "The
//! ticket page"): one person's chat about one ticket, the ticket's logbook,
//! and what may be pressed on it.
//!
//! Its home is the factory's host site, `<factory>-host.<suffix>/ticket/<n>`
//! (spec `docs/specs/2026-11-08-host-bridge.md`), where every link to a
//! ticket leads, through `/host/ticket/<n>` on the factory's own site; the
//! chat site keeps it at `/<factory>/ticket/<n>`, which the wizard's frame
//! shows.
//!
//! What the page shows is worked out here from what was read, with no
//! network, clock or store (AGENTS.md rule 4): the issue as GitHub gave it,
//! the person's own chat rows, everyone's presses and the ticket's history.
//! The server reads those and applies a press through [`Issues`], as the
//! person who pressed.

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;

use queue::ticket::{self, Action, Step, Ticket, label};
use queue::{State, View};
use serde_json::{Value, json};
use site::markdown::{self, Refs};

use crate::github::{self, Gh};
use crate::store::{ChatKind, ChatRow, HistoryRow};

/// The largest issue number a page is asked for: nine digits, which
/// GitHub's GraphQL `Int` holds.
pub const ISSUE_MAX: u64 = 999_999_999;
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
/// What an answer says when the question is gone or a box is ticked.
pub const ANSWERED: &str = "The question is answered already.";
/// What an answer says when the question changed between its read and the
/// tick.
pub const CHANGED: &str = "The question changed while it was being answered. Look at it again.";
/// What an answer or a reply says when the person's own sign-in is not
/// held: tehas counts only the person's own tick or words.
pub const NO_OWN_SIGN_IN: &str = "Your own sign-in is needed to answer as yourself. Sign in again.";
/// What a press says that is sent already and not acted on yet.
pub const SENT: &str = "That is sent already. The factory acts on it at its next look.";
/// What a reply says once it is posted.
pub const REPLY_SAID: &str = "Your reply is sent to the planner. It reads it on its next turn.";
/// How long a press waits as pending before it is said to be stale, in
/// seconds.
pub const PENDING_STALE: i64 = 30 * 60;
/// What a press on a ticket of a factory kept by labels alone says.
pub const LABELS_ONLY: &str = "This factory's tickets are kept on GitHub alone. Change it there.";

/// An issue number as a page names it: digits, no leading zero, from 1 to
/// [`ISSUE_MAX`].
pub fn issue_number(s: &str) -> Option<u64> {
    let digits = !s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits || s.starts_with('0') {
        return None;
    }
    s.parse().ok().filter(|n| (1..=ISSUE_MAX).contains(n))
}

/// A boxed future, so [`Issues`] can be held as a trait object.
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// GitHub as the ticket page reaches it. A trait, so tests can stand in.
pub trait Issues: Send + Sync {
    /// Issue `n` of `repo`, in the shape of `github::ISSUE_QUERY`, as the
    /// App reads it; None when there is no such issue.
    fn issue<'a>(&'a self, repo: &'a str, n: u64) -> Fut<'a, Option<Value>>;
    /// Writes `step` to issue `n` as the person whose `token` it is, and
    /// returns the address of the comment it posted.
    fn write<'a>(
        &'a self,
        repo: &'a str,
        n: u64,
        step: &'a Step,
        token: &'a str,
    ) -> Fut<'a, String>;
    /// Saves `tick` on `repo`'s question comment as the person whose
    /// `token` it is, once a fresh read finds the comment still reads
    /// `tick.before`. The answer is the comment's address, or None when it
    /// changed and nothing was saved.
    fn tick<'a>(
        &'a self,
        repo: &'a str,
        tick: &'a ticket::Tick,
        token: &'a str,
    ) -> Fut<'a, Option<String>> {
        let _ = (repo, tick, token);
        Box::pin(async { Err("this tracker saves no tick".to_owned()) })
    }
}

impl Issues for Gh {
    fn issue<'a>(&'a self, repo: &'a str, n: u64) -> Fut<'a, Option<Value>> {
        Box::pin(Gh::issue(self, repo, n))
    }

    fn write<'a>(
        &'a self,
        repo: &'a str,
        n: u64,
        step: &'a Step,
        token: &'a str,
    ) -> Fut<'a, String> {
        Box::pin(self.write_step(repo, n, step, token))
    }

    fn tick<'a>(
        &'a self,
        repo: &'a str,
        tick: &'a ticket::Tick,
        token: &'a str,
    ) -> Fut<'a, Option<String>> {
        Box::pin(self.save_tick(repo, tick, token))
    }
}

/// What the ticket pages need of one factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub factory: String,
    pub repo: String,
    pub tickets: settings::Tickets,
    /// The accounts tehas takes work from: its allowed labellers and the
    /// chat's login.
    pub markers: BTreeSet<String>,
    /// The millwright's login and the factory's, whose marked comments are
    /// the machine's: whose ask is open, and whose park ends it.
    pub machine: crate::obeya::Machine,
}

impl Setup {
    pub fn managed(&self) -> bool {
        self.tickets == settings::Tickets::Managed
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

/// The ticket's state as the page shows it, from the issue as read, what it
/// waits on, and whether it is held on a blocker nobody can name
/// ([`unnamed_of`]). A factory kept by labels has no holds.
pub fn state(issue: &Value, managed: bool, waits: &[u64], unnamed: bool) -> Ticket {
    if issue["state"].as_str().is_some_and(|s| s != "OPEN") {
        return Ticket::Done;
    }
    let labels = github::labels_of(issue);
    let hold = if managed {
        github::hold_of(issue, &github::label_events(issue)).map(|(h, _)| h)
    } else {
        None
    };
    ticket::read(&labels, waits, unnamed, hold.as_ref())
}

fn nodes(v: &Value) -> impl Iterator<Item = &Value> {
    v["nodes"].as_array().into_iter().flatten()
}

/// A checkbox line's text: `- [ ] text`, `* [x] text`. The logbook marks
/// a comment with one as a question.
fn checkbox(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix(['-', '*'])?.trim_start();
    let rest = rest
        .strip_prefix("[ ]")
        .or_else(|| rest.strip_prefix("[x]"))
        .or_else(|| rest.strip_prefix("[X]"))?;
    let text = rest.trim();
    (!text.is_empty()).then_some(text)
}

/// The choices of the planning question that waits: the unticked boxes of
/// the factory's newest plan question of ticket `n` ([`plan_question`]),
/// each label exactly as tehas reads it, so every choice offered is one an
/// answer ticks. None once a tick that counts is on it ([`answer_tick`]
/// refuses then). `markers` are the accounts tehas takes work from. The
/// millwright's ask is read apart (`obeya::open_ask`).
pub fn choices(
    issue: &Value,
    n: u64,
    machine: &crate::obeya::Machine,
    markers: &BTreeSet<String>,
) -> Vec<String> {
    let Some(q) = plan_question(issue, n, machine) else {
        return Vec::new();
    };
    let boxes = queue::question::boxes(&q.body);
    let answered = q
        .editor
        .as_deref()
        .is_none_or(|e| trusted(machine, markers, e));
    if answered && boxes.iter().any(|b| b.ticked) {
        return Vec::new();
    }
    boxes
        .into_iter()
        .filter(|b| !b.ticked)
        .map(|b| b.label.to_owned())
        .collect()
}

/// Whose tick on a question tehas takes: an account it takes work from,
/// or the machine's own, whose tick it reads or undoes itself.
pub fn trusted(machine: &crate::obeya::Machine, markers: &BTreeSet<String>, login: &str) -> bool {
    markers.iter().any(|m| queue::login::same_login(m, login))
        || queue::login::same_login(login, &machine.factory)
        || queue::login::same_login(login, &machine.millwright)
}

/// Whether an action needs an account the factory takes work from: each
/// one tehas reads as a person's say on the work.
pub fn needs_allowed(a: &Action) -> bool {
    matches!(
        a,
        Action::Start
            | Action::Retry
            | Action::Plan
            | Action::Refine
            | Action::Release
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
        Action::Release => "Release the hold".to_owned(),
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

/// The quick actions above the message box, in the page's order.
const QUICK: [(&str, &str); 6] = [
    ("start", "Start"),
    ("hold", "Hold"),
    ("release", "Release"),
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

/// The factory's planning question on ticket `n` that an answer ticks: the
/// newest comment of the factory's own login carrying the question marker
/// of `n` (tehas reads the newest one of its bot too). A marker in anyone
/// else's comment is no question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanQuestion {
    /// The comment's id, from its address.
    pub id: u64,
    pub body: String,
    /// Who saved it last, when someone edited it.
    pub editor: Option<String>,
}

/// The [`PlanQuestion`] of `n` in `issue`, as read; None when there is none.
pub fn plan_question(
    issue: &Value,
    n: u64,
    machine: &crate::obeya::Machine,
) -> Option<PlanQuestion> {
    let c = nodes(&issue["comments"])
        .filter(|c| machine.factorys(c))
        .filter(|c| queue::question::plan_turn(c["body"].as_str().unwrap_or(""), n).is_some())
        .last()?;
    let id = c["url"]
        .as_str()?
        .rsplit_once("#issuecomment-")?
        .1
        .parse()
        .ok()?;
    Some(PlanQuestion {
        id,
        body: c["body"].as_str()?.to_owned(),
        editor: c["editor"]["login"]
            .as_str()
            .filter(|l| !l.is_empty())
            .map(str::to_owned),
    })
}

/// The tick that answers `q` with `choice`, or the sentence that says why
/// not. A box ticked already counts as an answer unless someone tehas
/// takes no answer from saved the comment last (`trusted` says who it
/// does): that stray tick is taken off with the person's, since tehas
/// reads an answer only where one box is ticked.
pub fn answer_tick(
    q: Option<&PlanQuestion>,
    choice: &str,
    trusted: impl Fn(&str) -> bool,
) -> Result<ticket::Tick, &'static str> {
    let Some(q) = q else {
        return Err(ANSWERED);
    };
    let answered = q.editor.as_deref().is_none_or(&trusted);
    match queue::question::tick(&q.body, choice, answered) {
        Ok(after) => Ok(ticket::Tick {
            comment: q.id,
            before: q.body.clone(),
            after,
        }),
        Err(queue::question::Refused::NotAChoice) => Err(NOT_A_CHOICE),
        Err(queue::question::Refused::Answered) => Err(ANSWERED),
    }
}

/// What the answer press says when the factory records it.
pub const ANSWER_SAID: &str = "Your answer is sent to the factory. It acts on it at its next look.";
/// What the answer press says when it names another account than the one
/// signed in: tehas trusts `--by` as the host's caller, so the workshop
/// answers only as the person who pressed.
pub const ANSWER_NOT_YOURS: &str = "An answer is given as the account signed in, not as another.";
/// What the answer press says when it names another ticket than its route.
pub const ANSWER_OTHER_TICKET: &str = "The answer names another ticket than this one.";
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
/// What an answer press to a factory without `tehas answer` says: industry
/// 2.0 answers through the verb alone, which its features name.
pub const NO_VERB: &str =
    "This factory has no `tehas answer`; industry 2.0 needs tehas 2.0, whose factories do.";
/// What the old answer press, a box's label, says: a tehas 2.0 factory reads
/// no ticked box, and a label is not the choice word `tehas answer` takes.
pub const OLD_PRESS: &str = "This factory reads no ticked box. Answer with the choice's word, \
     as {issue, choice, by}.";
/// What an answer press says before the sync has read the factory's
/// features, which say whether it has `tehas answer`.
pub const ANSWERS_UNREAD: &str =
    "The factory's features have not been read yet. Try again in a minute.";
/// What the answer press says when the factory did not keep the answer.
pub const NOT_KEPT: &str = "The factory could not keep the answer. Try again.";

/// The answer press of industry 2.0 (tehas-obeya#61): `{"issue", "choice",
/// "text"?, "by"}`, with a `kind` of `answer` allowed beside them. A route
/// tells it from the old press, `{"kind": "answer", "choice": "<box>"}`, by
/// its `by`. A body with another field, or a field of another type, is no
/// press.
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
    // Words are an answer of their own, never beside another choice.
    match (body.choice.as_str(), &body.text) {
        (TEXT, Some(words)) => {
            if words.is_empty() || words.len() > factory_api::factory::TEXT_MAX {
                return Err(WORDS_BOUND);
            }
            AnswerAsk::new(n, Choice::Text(words.clone()), &body.by).ok_or(NOT_A_PRESS)
        }
        (TEXT, None) | (_, Some(_)) => Err(NOT_A_PRESS),
        (word, None) => {
            let choice = Choice::from_word(word).ok_or(NOT_A_CHOICE)?;
            AnswerAsk::new(n, choice, &body.by).ok_or(NOT_A_PRESS)
        }
    }
}

/// An answer press as a route takes it: the press of industry 2.0, or the
/// old press, which names the box of the question it would tick.
#[derive(Clone, Copy, Debug)]
pub enum AnswerPress<'a> {
    Ask(&'a factory_api::factory::AnswerAsk),
    Label(&'a str),
}

/// Why an answer press goes nowhere, before anything runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerRefused {
    /// The sync has not read the factory's features yet.
    Unread,
    /// The factory's features do not list `answer`.
    NoVerb,
    /// The old press, a box's label, which no factory of industry 2.0 reads.
    OldPress,
}

impl AnswerRefused {
    pub fn says(self) -> &'static str {
        match self {
            AnswerRefused::Unread => ANSWERS_UNREAD,
            AnswerRefused::NoVerb => NO_VERB,
            AnswerRefused::OldPress => OLD_PRESS,
        }
    }
}

/// The answer `press` sends by `tehas answer`, given whether the factory's
/// features list `answer` (None before the sync has read them), or why it
/// sends none. Industry 2.0 answers through the verb alone: a factory
/// without it is refused, and so is the old press, which would be a tick.
/// Pure: the one decision of an answer press, whichever route took it.
pub fn answer_route<'a>(
    has_answer: Option<bool>,
    press: AnswerPress<'a>,
) -> Result<&'a factory_api::factory::AnswerAsk, AnswerRefused> {
    match (has_answer, press) {
        (None, _) => Err(AnswerRefused::Unread),
        (Some(false), _) => Err(AnswerRefused::NoVerb),
        (Some(true), AnswerPress::Label(_)) => Err(AnswerRefused::OldPress),
        (Some(true), AnswerPress::Ask(ask)) => Ok(ask),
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
        .any(|r| r.at >= p.at && !matches!(&r.source, ticket::Source::Person(who) if *who == p.by))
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

/// The id of a logbook entry: `opened` for the issue's own text, the
/// comment's number on GitHub for a comment, or its place when GitHub gave
/// no address. The number stays the same as comments come and go, where a
/// place among the last 100 would not.
fn entry_id(url: Option<&str>, place: usize) -> String {
    url.and_then(|u| u.rsplit_once("#issuecomment-"))
        .map(|(_, n)| n)
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map_or_else(|| format!("c{place}"), str::to_owned)
}

/// The ticket's logbook with every text whole, as [`logbook`] lists it.
pub fn whole(issue: &Value) -> Vec<Value> {
    let mut out = vec![json!({
        "id": "opened",
        "at": github::created(issue),
        "who": issue["author"]["login"].as_str().unwrap_or("someone"),
        "kind": "opened",
        "text": without_markers(issue["body"].as_str().unwrap_or("")),
        "url": issue["url"].as_str(),
    })];
    for (place, c) in nodes(&issue["comments"]).enumerate() {
        let who = c["author"]["login"].as_str().unwrap_or("someone");
        let body = c["body"].as_str().unwrap_or("");
        let at = github::created(c);
        let hold = ticket::hold_live(&[(0, who, body)], None);
        let (kind, text) = match hold {
            Some(h) => ("hold", format!("{} held this: {}", h.by, h.reason)),
            None if body.lines().any(|l| checkbox(l).is_some()) => {
                ("question", without_markers(body))
            }
            None => ("", without_markers(body)),
        };
        out.push(json!({
            "id": entry_id(c["url"].as_str(), place + 1),
            "at": at,
            "who": who,
            "kind": kind,
            "text": text,
            "url": c["url"].as_str(),
        }));
    }
    out
}

/// One entry of the ticket's logbook by its id, its text whole.
pub fn entry(issue: &Value, id: &str) -> Option<Value> {
    whole(issue).into_iter().find(|e| e["id"] == id)
}

/// The ticket's logbook: the issue's own text and its comments on GitHub,
/// oldest first, with who and when. A hold comment is said in plain words,
/// as the page says every hold, without the label that releases it. A long
/// text is cut, and `more` says how many characters were left out, so a
/// reader never takes a cut text for a whole one.
pub fn logbook(issue: &Value) -> Vec<Value> {
    whole(issue)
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
pub fn thread(
    own: &[ChatRow],
    presses: &[ChatRow],
    history: &[HistoryRow],
    login: &str,
) -> Vec<Value> {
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
                    "text": f["text"],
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
    for r in presses.iter().filter(|r| r.login != login) {
        out.push((
            r.at,
            r.id,
            json!({ "at": r.at, "kind": "line", "text": r.text, "logged": r.logged }),
        ));
    }
    let all_presses: Vec<&ChatRow> = own
        .iter()
        .filter(|r| r.kind == ChatKind::Press)
        .chain(presses.iter().filter(|r| r.login != login))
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
        Ticket::Running | Ticket::Planning | Ticket::Refreshing => "run",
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
    pub issue: &'a Value,
    pub managed: bool,
    /// Whose comments are the factory's and the millwright's.
    pub machine: &'a crate::obeya::Machine,
    /// The accounts tehas takes work from.
    pub markers: &'a BTreeSet<String>,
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
    /// Whether the factory's features list `answer`, as the sync read them;
    /// None before the first read. The answer buttons and proposals are
    /// decided by [`answer_route`] from it, as the route decides the press.
    pub has_answer: Option<bool>,
}

/// Why the page's answer buttons and proposed answers are greyed out: they
/// send the old press, a box's label, which [`answer_route`] refuses on
/// every factory, with the reason it gives for this one. Until `tehas
/// question` (tehas T12.1d) gives each box its choice word, and the buttons
/// move onto the new press.
fn answer_why(has_answer: Option<bool>) -> Option<&'static str> {
    answer_route(has_answer, AnswerPress::Label(""))
        .err()
        .map(AnswerRefused::says)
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
    let question = match p.now {
        Ticket::Question if p.managed && lock.is_none() => {
            let why = answer_why(p.has_answer).or((!p.allowed).then_some(NOT_ALLOWED));
            Some(json!({ "choices": choices(p.issue, p.number, p.machine, p.markers), "why": why }))
        }
        _ => None,
    };
    json!({
        "factory": p.factory,
        "issue": p.number,
        "title": p.issue["title"].as_str().unwrap_or(""),
        "url": p.issue["url"].as_str(),
        "you": p.login,
        "managed": p.managed,
        "state": { "says": ticket::says(p.now), "tone": tone(p.now) },
        "lock": lock,
        "waits": waits,
        "question": question,
        "actions": actions(p.now, p.managed, p.allowed, p.login),
        "chat": as_markdown(proposals(thread(p.own, p.presses, p.history, p.login), p), |r| r["kind"] == "assistant"),
        "assistant": { "on": p.assistant, "thinking": p.thinking },
        "logbook": as_markdown(logbook(p.issue), |e| e["text"] != ""),
    })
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
/// action of the same press would be. The server asks again on the press.
fn proposals(mut chat: Vec<Value>, p: &Page<'_>) -> Vec<Value> {
    for row in chat.iter_mut().filter(|r| r["kind"] == "propose") {
        let why = match serde_json::from_value::<Action>(row["press"].clone()) {
            Ok(_) if !p.managed => Some(LABELS_ONLY.to_owned()),
            Ok(Action::Answer { .. }) if let Some(why) = answer_why(p.has_answer) => {
                Some(why.to_owned())
            }
            Ok(Action::Answer { choice })
                if !choices(p.issue, p.number, p.machine, p.markers).contains(&choice) =>
            {
                Some(NOT_A_CHOICE.to_owned())
            }
            Ok(a) => refused(p.now, &a, p.login, p.allowed),
            Err(_) => Some("This is not a press.".to_owned()),
        };
        row["enabled"] = json!(why.is_none());
        row["why"] = json!(why);
    }
    chat
}

/// The pull request of the ticket for its progress line, as GitHub links it:
/// the one merged that closed it, else one still open. None when GitHub
/// links neither.
pub fn pull_request(issue: &Value) -> Option<crate::progress::Pr> {
    let prs: Vec<&Value> = nodes(&issue["closedByPullRequestsReferences"]).collect();
    let merged = prs.iter().find(|p| p["mergedAt"].is_string());
    let open = prs.iter().find(|p| p["state"] == "OPEN");
    let p = merged.or(open)?;
    Some(crate::progress::Pr {
        number: p["number"].as_u64()?,
        url: p["url"].as_str()?.to_owned(),
        merged_by: p["mergedBy"]["login"].as_str().map(str::to_owned),
        merged_at: p["mergedAt"]
            .as_str()
            .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.timestamp()),
    })
}

/// Who closed the issue last, as its timeline says; None while it is open,
/// or when the timeline does not name them.
pub fn closed_by(issue: &Value) -> Option<String> {
    if issue["state"].as_str() == Some("OPEN") {
        return None;
    }
    nodes(&issue["timelineItems"])
        .filter(|e| e["__typename"] == "ClosedEvent")
        .last()
        .and_then(|e| e["actor"]["login"].as_str())
        .map(str::to_owned)
}

/// When the issue was closed, in Unix seconds.
pub fn closed_at(issue: &Value) -> Option<i64> {
    issue["closedAt"]
        .as_str()
        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok())
        .map(|t| t.timestamp())
}

/// The milestone's title, when it has one.
pub fn milestone(issue: &Value) -> Option<String> {
    issue["milestone"]["title"]
        .as_str()
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// Whether a done ticket shipped: the factory said so with its shipped
/// label, or a merged pull request closed it.
pub fn shipped(issue: &Value, pr: Option<&crate::progress::Pr>) -> bool {
    github::labels_of(issue).contains(label::SHIPPED) || pr.is_some_and(|p| p.merged_at.is_some())
}

/// Whether a planning flow's label is on the ticket.
pub fn planning_labels(issue: &Value) -> bool {
    let labels = github::labels_of(issue);
    labels.contains(label::PLAN) || labels.contains(label::REFINE)
}
