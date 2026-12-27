//! What millwright knows of one parked issue before the model reads, worked
//! out from the ticket as tehas's ports give it alone (spec, "Attach
//! mode"). A pure function: the `WorkItem` (I4 slice 14) and the factory's
//! settings in, the facts or why the issue is not millwright's out.
//!
//! Whose a comment or an event is comes from its `Account`: millwright's
//! own are `AccountKind::Ours`, the App the site acts as, by tehas's one
//! rule (a Bot of the App's bot id), never by login. A factory with an App
//! of its own posts as that App: a Bot of its login.

use std::collections::BTreeSet;

use queue::login::same_login;
use queue::ticket;
use serde::Serialize;
use tehas_ports::{
    Account, AccountId, AccountKind, Act, At, Comment, Happened, Mark, Marker, State, TicketEvent,
    TicketKey, TicketState, WorkItem,
};

use crate::comment;
use crate::hold;
use crate::marker::{self, Action, Park};

/// A person's ask for a refining session: an approval too, of the request as
/// it reads then (owner decision of 2026-11-01).
pub use queue::ticket::REFINE;
pub use queue::ticket::{ESCALATED, NEEDS_PERSON as PARKED, READY};

/// The mark a person's approval is.
pub const APPROVE: Mark = Mark::Act(Act::Approve);
/// The mark of a person's ask for a refining session.
pub const ASK_REFINE: Mark = Mark::Act(Act::Refine);
/// The mark of a stopped cycle that needs a person.
pub const NEEDS_PERSON: Mark = Mark::State(State::NeedsPerson);
/// The mark millwright leaves an issue to a person with.
pub const LEFT_TO_PERSON: Mark = Mark::State(State::Escalated);

/// A cycle or a planning session owns the issue, or a start is asked for.
pub const BUSY: [Mark; 5] = [
    Mark::State(State::Running),
    APPROVE,
    Mark::Act(Act::Plan),
    Mark::State(State::Planning),
    ASK_REFINE,
];

/// The factory, as millwright deals with it.
#[derive(Clone, Debug)]
pub struct Factory {
    pub project: String,
    pub repo: String,
    /// The account every agent and the dispatcher post as: the industry's
    /// App, as `me`, unless the factory has an App of its own.
    pub bot: String,
    /// Millwright's account: the industry's App.
    pub me: String,
    /// `TEHAS_ALLOWED_LABELERS`.
    pub allowed: Vec<String>,
    /// The site's id of the factory's own App's bot account, where the
    /// factory has one (`bot` is not `me`): read by its login once a run
    /// (`run::run`), so its parks are told by id. None reads none as its.
    pub bot_id: Option<AccountId>,
}

/// How many cycles millwright starts on an issue after a person approved
/// it. tehas's grant set this with `TEHAS_MILLWRIGHT_MAX_RETRIES`; tehas
/// 2.0 dropped the grant and reads that setting no more, so the limit is
/// millwright's own.
pub const MAX_STARTS: u32 = 2;

/// Why an issue is not for millwright now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    NotParked,
    Busy(Mark),
    /// No allowed person applied `tehas:ready` or `tehas:refine` to it:
    /// nobody asked for work.
    NotApproved,
    /// The body or title changed since that approval: the factory would refuse.
    Changed,
    /// It waits for a person: millwright escalated it or asked.
    Waiting,
    /// Millwright decided since the last park, and nothing came of it yet.
    Decided,
    /// A person held it on GitHub: only their `tehas:ready` releases it.
    Held,
    /// Its notes or history came back cut: an approval or a park may be
    /// missing, so nothing is decided on it.
    Cut,
}

impl Skip {
    pub fn word(&self) -> &'static str {
        match self {
            Skip::NotParked => "not-parked",
            Skip::Busy(_) => "busy",
            Skip::NotApproved => "not-approved",
            Skip::Changed => "changed",
            Skip::Waiting => "waiting",
            Skip::Decided => "decided",
            Skip::Held => "held",
            Skip::Cut => "cut",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ParkAt {
    pub at: String,
    /// The park's comment, as the site names it.
    pub comment: String,
    #[serde(flatten)]
    pub park: Park,
}

/// A person's reply to millwright's question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub question: String,
    pub by: String,
    pub at: String,
    /// The reply's comment, as the site names it.
    pub comment: String,
    pub text: String,
}

/// What millwright may decide on one issue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Facts {
    pub number: u64,
    /// The label of the person's approval: `tehas:ready` or `tehas:refine`.
    pub approval: String,
    /// The allowed person who applied it. A start millwright asks for is
    /// this person's act, carried out from the host: authority stays with a
    /// person, and millwright starts nothing no person approved.
    pub approved_by: String,
    pub actions: Vec<Action>,
    /// Millwright's starts since the person's approval, and the limit.
    pub starts: u32,
    pub max: u32,
    /// One of millwright's comments since the approval may have been a start
    /// that `starts` does not count, so only a person starts the issue.
    pub uncounted: bool,
    /// The last park was a provider outage.
    pub outage: bool,
    /// Oldest first.
    pub parks: Vec<ParkAt>,
    /// Why only a person may decide, when that is so.
    pub only_person: Option<String>,
    /// The questions millwright asked on this issue before.
    pub asked: Vec<String>,
    pub answer: Option<Answer>,
    /// The time the facts rest on: the last park, or the approval.
    pub since: String,
    /// A question the script asks without the model, when the facts
    /// themselves are unclear.
    pub script_question: Option<String>,
}

/// Asked when the bot's park comment carries no marker.
pub const NO_PARK_QUESTION: &str = "The factory's park comment for the last cycle carries no park marker, so millwright cannot tell how the cycle stopped, or whether it stopped the same way before. Should it start the issue again as it is, or does a person take it?";
pub const NO_PARK_OPTIONS: [&str; 2] = [
    "Start it again as it is: reply so, and millwright starts it from the host with `tehas start`, on the approval it rests on.",
    "A person takes it: reply so, and millwright leaves it.",
];

/// The options where it is not known how often millwright started the issue:
/// no reply starts it then.
pub const NO_PARK_UNCOUNTED_OPTIONS: [&str; 2] = [
    queue::fill!(
        "Start it again as it is: a person applies `{label::READY}`. How often millwright started it is not known, so a reply here does not start it."
    ),
    NO_PARK_OPTIONS[1],
];

/// Asked instead when a person's `tehas:refine` is the approval: the stop
/// was a planning session's, and millwright's `tehas start` starts none.
pub const NO_PARK_REFINE_QUESTION: &str = queue::fill!(
    "A person's `{label::REFINE}` asked for a refining session on this issue, and the factory's last comment carries no park marker, so millwright cannot tell how the session stopped. Millwright's `tehas start` starts no planning session. Should a person apply `{label::REFINE}` again as it is, or change the request first?"
);

/// Asked in place of either question above where the factory's comment has
/// the marker, and another account may have edited it.
pub const EDITED_PARK_QUESTION: &str = "Another account may have edited the factory's comment on how the last cycle stopped, so millwright cannot tell how it stopped, or whether it stopped the same way before. Should it start the issue again as it is, or does a person take it?";
pub const EDITED_PARK_REFINE_QUESTION: &str = queue::fill!(
    "A person's `{label::REFINE}` asked for a refining session on this issue, and another account may have edited the factory's comment on how it stopped, so millwright cannot tell. Millwright's `tehas start` starts no planning session. Should a person apply `{label::REFINE}` again as it is, or change the request first?"
);

/// The key of any question above, in the comment's
/// [`marker::asked_marker`]: millwright knows it asked by that mark.
pub const NO_PARK_KEY: &str = "no-park";

/// The refining question's words before the asked line existed. A comment
/// written then carries no asked line, so it is known by these words until
/// industry 2.0 ships (I12 removes this).
const NO_PARK_REFINE_QUESTION_BEFORE: &str = queue::fill!(
    "A person's `{label::REFINE}` asked for a refining session on this issue, and the factory's last comment carries no park marker, so millwright cannot tell how the session stopped. Millwright's grant starts no planning session. Should a person apply `{label::REFINE}` again as it is, or change the request first?"
);
pub const NO_PARK_REFINE_OPTIONS: [&str; 2] = [
    queue::fill!(
        "Refine it again as it is: a person takes `{label::REFINE}` off and applies it again."
    ),
    queue::fill!(
        "Change the request first: a person edits the body, then applies `{label::REFINE}`."
    ),
];

pub enum Read {
    Skip(Skip),
    Decide(Box<Facts>),
}

struct Mine<'a> {
    at: At,
    action: Action,
    comment: &'a Comment,
}

/// A time as the facts say it to the model: `YYYY-MM-DDTHH:MM:SSZ`.
pub fn iso(at: At) -> String {
    chrono::DateTime::from_timestamp(at.secs(), 0)
        .map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

/// The issue number of `item`: GitHub's tickets are numbers.
pub fn number_of(item: &WorkItem) -> Option<u64> {
    match &item.ticket.digest.key {
        TicketKey::Number(n) => Some(n.get()),
        _ => None,
    }
}

/// The comments of `item`, oldest first: the blueprint's where ticket and
/// blueprint are one item, as on GitHub.
pub fn comments(item: &WorkItem) -> &[Comment] {
    &item.ticket_comments().items
}

/// The text of `item`: the blueprint's body where they are one item.
pub fn text(item: &WorkItem) -> &str {
    body(item).0
}

/// The text of `item` and when it was last edited: the blueprint's where
/// they are one item, else the ticket's own, never edited as far as the
/// ports say.
fn body(item: &WorkItem) -> (&str, Option<At>) {
    let same = item.ticket.digest.key.same_item();
    match item.blueprints.iter().find(|b| Some(b.no) == same) {
        Some(b) => (&b.body, b.edited),
        None => (&item.ticket.text, None),
    }
}

/// The login of an account as the facts and the index say it, folded.
pub fn login(a: Option<&Account>) -> String {
    a.map(|a| a.login.as_str().to_owned()).unwrap_or_default()
}

impl Factory {
    /// `who` is an allowed labeller (`TEHAS_ALLOWED_LABELERS`), by the one
    /// rule for logins: case and an App's `[bot]` do not count.
    pub fn allows(&self, who: Option<&Account>) -> bool {
        who.is_some_and(|a| self.allowed.iter().any(|l| same_login(l, a.login.as_str())))
    }

    /// `who` is millwright: the App the site acts as.
    pub fn is_me(&self, who: Option<&Account>) -> bool {
        who.is_some_and(|a| a.kind == AccountKind::Ours)
    }

    /// Whether the factory posts as millwright's App, or as one of its own.
    pub fn bot_is_me(&self) -> bool {
        same_login(&self.bot, &self.me)
    }

    /// `who` is the factory's bot: millwright's App, or the factory's own
    /// App by its bot account's id (`bot_id`), never by login.
    pub fn is_bot(&self, who: Option<&Account>) -> bool {
        if self.bot_is_me() {
            return self.is_me(who);
        }
        let Some(id) = &self.bot_id else {
            return false;
        };
        who.is_some_and(|a| a.kind == AccountKind::Bot && a.id.as_ref() == Some(id))
    }

    /// Who the index matches as millwright's and the factory's bot.
    pub fn machine(&self) -> crate::tickets::Machine {
        crate::tickets::Machine {
            me: self.me.clone(),
            bot: self.bot.clone(),
            bot_is_me: self.bot_is_me(),
            bot_id: self.bot_id.as_ref().map(|i| i.as_str().to_owned()),
        }
    }

    /// `who` is the factory's bot or millwright.
    pub fn is_own(&self, who: Option<&Account>) -> bool {
        self.is_me(who) || self.is_bot(who)
    }
}

/// Whether `c` is one of millwright's comments by its markers: a decision,
/// one of millwright's that does not read, or its question's mark. Under
/// one App the author no longer says whose comment it is; this does.
pub fn is_millwrights(c: &Comment) -> bool {
    c.markers.iter().any(marker::is_millwrights)
}

/// The park `c` carries for `issue`.
fn park_of(c: &Comment, issue: u64) -> Option<Park> {
    c.markers.iter().find_map(|m| match m {
        Marker::Park(p) if p.blueprint.get() == issue => Some(Park::of(p)),
        _ => None,
    })
}

/// The park of `issue` in `c`, where `c` is the factory's word of a stop: a
/// comment of its bot that is none of millwright's own.
fn stop_of(c: &Comment, f: &Factory, issue: u64) -> Option<Park> {
    let the_factorys = f.is_bot(c.author.as_ref()) && !is_millwrights(c);
    the_factorys.then(|| park_of(c, issue)).flatten()
}

/// Whether `c`, a comment of the factory's bot or of millwright's account,
/// may have been a stop or a start and no longer reads as one: its words may
/// be another's ([`words_of_another`]), and it is no stop of the bot's, or
/// no start of millwright's.
fn may_have_been_more(c: &Comment, f: &Factory, issue: u64) -> bool {
    let by = c.author.as_ref();
    let no_stop = f.is_bot(by) && stop_of(c, f, issue).is_none();
    let no_start = f.is_me(by) && decision(c, issue) != Some(Action::Retry);
    (no_stop || no_start) && words_of_another(c, f)
}

/// The decision `c` carries on `issue`, as millwright's actions read it.
pub fn decision(c: &Comment, issue: u64) -> Option<Action> {
    marker::decision(&c.markers, issue)
}

/// When an event happened; one the site gives no time for sorts first.
fn at(e: &TicketEvent) -> Option<At> {
    e.at
}

/// Whether `c` was edited and the site names no editor: it gives a time of
/// the edit alone, or its word for nobody. A site may give an unedited
/// comment the time it was written.
fn edited_by_nobody_named(c: &Comment) -> bool {
    match &c.editor {
        Some(e) => e.names_nobody(),
        None => c.edited.is_some_and(|t| t != c.created),
    }
}

/// Whether anyone but the writer of `c`, by the account's id, edited it, or
/// may have: nobody is named for the edit.
pub(crate) fn edited_past_its_writer(c: &Comment) -> bool {
    let its_writer = |e: &Account| {
        let same = |a: &Account| a.realm == e.realm && a.id == e.id;
        e.id.is_some() && c.author.as_ref().is_some_and(same)
    };
    edited_by_nobody_named(c) || c.editor.as_ref().is_some_and(|e| !its_writer(e))
}

/// Whether the words of `c` may be another's than its writer's: nobody is
/// named for its edit, or its last editor is neither its writer nor an
/// allowed labeller.
pub(crate) fn words_of_another(c: &Comment, f: &Factory) -> bool {
    edited_past_its_writer(c) && (edited_by_nobody_named(c) || !f.allows(c.editor.as_ref()))
}

/// Millwright's last question on `issue`, where a reply may answer it. One
/// that another account edited is no question, and no older one stands in its
/// place. An edit may take the marker out of a question too, so a later
/// comment of millwright's account that another edited, with no decision in
/// it, may have been one and leaves none to answer. A park in it says it was
/// none only where it is the factory's word of a stop ([`stop_of`]).
fn open_question<'a>(item: &'a WorkItem, f: &Factory, issue: u64) -> Option<&'a Comment> {
    let all = comments(item);
    let mine = |c: &Comment| f.is_me(c.author.as_ref());
    let last = all
        .iter()
        .rposition(|c| mine(c) && decision(c, issue) == Some(Action::Ask))?;
    let lost = all[last + 1..].iter().any(|c| {
        mine(c)
            && edited_past_its_writer(c)
            && decision(c, issue).is_none()
            && stop_of(c, f, issue).is_none()
    });
    (!lost && !edited_past_its_writer(&all[last])).then_some(&all[last])
}

/// Whether `c` is a press in the workshop: a hold by its marker, or a
/// sentence the workshop writes for its author.
fn is_press(c: &Comment) -> bool {
    ticket::is_hold(&c.markers) || ticket::is_press(&login(c.author.as_ref()), &c.body)
}

/// The replies to a question asked at `asked` that may answer it, oldest
/// first, each with the folded logins of its writer and its last editor. It
/// is an answer when every one of them can write to the repository. Each is
/// an allowed labeller, not the bot, not millwright. A reply of such a writer
/// that nobody named edited may hold anyone's words: it does not count, and
/// no older reply does in its place. One a named account outside the list
/// edited is passed over. A press in the workshop, which writes a comment as
/// the person, is no reply at all.
fn replies<'a>(item: &'a WorkItem, f: &Factory, asked: At) -> Vec<(&'a Comment, Vec<String>)> {
    let may = |a: Option<&Account>| f.allows(a) && !f.is_own(a);
    let after: Vec<&Comment> = comments(item)
        .iter()
        .filter(|c| c.created > asked && may(c.author.as_ref()) && !is_press(c))
        .collect();
    let from = after
        .iter()
        .rposition(|c| edited_by_nobody_named(c))
        .map_or(0, |i| i + 1);
    after[from..]
        .iter()
        .filter(|c| c.editor.is_none() || may(c.editor.as_ref()))
        .map(|c| {
            let whose = [&c.author, &c.editor].into_iter().flatten();
            (*c, whose.map(|a| login(Some(a))).collect())
        })
        .collect()
}

/// The accounts whose answer may count: the writers and the last editors of
/// the replies ([`replies`]) to millwright's question ([`open_question`]).
/// The caller asks the site which of them can write to the repository. An
/// answer steers work as an approval does, so it takes the approval's
/// list: write access alone does not let an account start or steer work
/// (tehas-industry#1299). Each is the account's folded login.
pub fn answer_candidates(item: &WorkItem, f: &Factory) -> BTreeSet<String> {
    let Some(n) = number_of(item) else {
        return BTreeSet::new();
    };
    let Some(question) = open_question(item, f, n) else {
        return BTreeSet::new();
    };
    replies(item, f, question.created)
        .into_iter()
        .flat_map(|(_, whose)| whose)
        .collect()
}

/// The facts of `item`, or why it is not millwright's now. `writers` are
/// the folded logins with write access among [`answer_candidates`]; an
/// answer counts only where its writer and its last editor are among them
/// ([`replies`]).
pub fn read(item: &WorkItem, f: &Factory, writers: &BTreeSet<String>) -> Read {
    let Some(number) = number_of(item) else {
        return Read::Skip(Skip::NotParked);
    };
    let marks = &item.ticket.digest.marks;
    let open = matches!(item.ticket.digest.state, TicketState::Open);
    if !open || !marks.contains(&NEEDS_PERSON) {
        return Read::Skip(Skip::NotParked);
    }
    if let Some(m) = marks.iter().find(|m| BUSY.contains(m)) {
        return Read::Skip(Skip::Busy(m.clone()));
    }
    // A window that held more may have left out an approval or a park.
    if item.ticket.history.more || item.ticket_comments().more {
        return Read::Skip(Skip::Cut);
    }
    if hold::live(item).is_some() {
        return Read::Skip(Skip::Held);
    }
    let events = &item.ticket.history.items;
    let all = comments(item);

    // The person's approval a start rests on: the newest tehas:ready or
    // tehas:refine from an allowed labeller. Without one, or without a
    // time to weigh it by, nothing starts.
    let approved = events.iter().rev().find_map(|e| match &e.what {
        Happened::Marked(m) if (*m == APPROVE || *m == ASK_REFINE) && f.allows(e.by.as_ref()) => {
            Some((e, at(e)?, m))
        }
        _ => None,
    });
    let Some((approved, approved_at, approval)) = approved else {
        return Read::Skip(Skip::NotApproved);
    };
    let refine = *approval == ASK_REFINE;
    // The start needs the body the person approved: any edit since breaks it.
    // A rename counts only from outside the allowed list, as in tehas; one
    // with no time counts.
    let edited = body(item).1.is_some_and(|t| t > approved_at);
    let renamed = events.iter().any(|e| {
        matches!(e.what, Happened::Retitled { .. })
            && at(e).is_none_or(|t| t > approved_at)
            && !f.allows(e.by.as_ref())
    });
    if edited || renamed {
        return Read::Skip(Skip::Changed);
    }
    // Every tehas:ready of the app's counts, also one the factory refused:
    // counting high only leaves more to a person. Millwright and the factory
    // are one App, and the dispatcher's plan wind-up also applies
    // tehas:ready, so a mark by the App is read as millwright's. That is
    // safe: the wind-up only follows a millwright-started plan, both writers
    // are host code, and nothing untrusted can add marks (cycles have no
    // Issues write and the cycle relay refuses label changes). One with no
    // time counts too.
    let labelled = events
        .iter()
        .filter(|e| {
            e.what == Happened::Marked(APPROVE)
                && f.is_me(e.by.as_ref())
                && at(e).is_none_or(|t| t > approved_at)
        })
        .count();

    // The factory's stops, oldest first. That one came, and when, is read
    // from any of them; what it says, only from one no other account edited.
    let stops: Vec<(&Comment, Park)> = all
        .iter()
        .filter_map(|c| stop_of(c, f, number).map(|park| (c, park)))
        .collect();
    let parks: Vec<ParkAt> = stops
        .iter()
        .filter(|(c, _)| !edited_past_its_writer(c))
        .map(|(c, park)| ParkAt {
            at: iso(c.created),
            comment: c.id.as_str().to_owned(),
            park: park.clone(),
        })
        .collect();
    let since_at = stops.last().map_or(approved_at, |(c, _)| c.created);

    let mine: Vec<Mine> = all
        .iter()
        .filter(|c| f.is_me(c.author.as_ref()) && is_millwrights(c))
        .filter_map(|c| {
            decision(c, number).map(|action| Mine {
                at: c.created,
                action,
                comment: c,
            })
        })
        .collect();
    // A start from the host leaves no mark event, so millwright's own
    // decisions to start count too, the higher of the two: a decision whose
    // start failed counts, which only leaves more to a person.
    let decided = mine
        .iter()
        .filter(|m| m.action == Action::Retry && m.at > approved_at)
        .count();
    let starts = labelled.max(decided) as u32;
    let escalated = marks.contains(&LEFT_TO_PERSON);
    let last = mine.iter().rev().find(|m| m.at > since_at);

    let mut answer = None;
    if let Some(m) = last {
        match m.action {
            // A start should follow; one that did not is a person's to see.
            Action::Retry => return Read::Skip(Skip::Decided),
            Action::Person if escalated => return Read::Skip(Skip::Waiting),
            Action::Ask => {
                // `m` is the last question of all, the one asked about here.
                answer = open_question(item, f, number)
                    .map(|q| replies(item, f, q.created))
                    .unwrap_or_default()
                    .into_iter()
                    .find(|(_, whose)| whose.iter().all(|l| writers.contains(l)))
                    .map(|(c, _)| Answer {
                        question: comment::question_of(&m.comment.body).unwrap_or_default(),
                        by: login(c.author.as_ref()),
                        at: iso(c.created),
                        comment: c.id.as_str().to_owned(),
                        text: c.body.clone(),
                    });
                if answer.is_none() && escalated {
                    return Read::Skip(Skip::Waiting);
                }
            }
            // Escalated, then a person took the mark off: handed back.
            Action::Person => {}
        }
    } else if escalated {
        // Escalated by a person or by an earlier park: a person decides.
        return Read::Skip(Skip::Waiting);
    }
    let last_two = &stops[stops.len().saturating_sub(2)..];
    let edited_stop = last_two.iter().any(|(c, _)| edited_past_its_writer(c));
    // Comments that may hide a stop or a start, as far back as the approval
    // and the last two stops reach: all of them where fewer than two read.
    let from = match last_two {
        [(c, _), _] => Some(c.created.min(approved_at)),
        _ => None,
    };
    let hidden: Vec<&Comment> = all
        .iter()
        .filter(|c| from.is_none_or(|t| c.created >= t) && may_have_been_more(c, f, number))
        .collect();
    let doubt = edited_stop || !hidden.is_empty();
    // One of millwright's since the approval may have been a start, so the
    // count of them may be too low.
    let uncounted = hidden.iter().any(|c| {
        c.created > approved_at && f.is_me(c.author.as_ref()) && stop_of(c, f, number).is_none()
    });
    // A person's answer settles a doubt older than the question it answers.
    let settled = answer.is_some()
        && !uncounted
        && last.is_some_and(|m| hidden.iter().all(|c| c.created < m.at));
    let outage = !doubt && last_two.last().is_some_and(|(_, p)| p.provider);
    // An outage counts only as the bot wrote it; equal sigs always.
    let same = match last_two {
        [a, b] => {
            let outage = |(c, p): &(&Comment, Park)| p.provider && !edited_past_its_writer(c);
            !outage(a) && !outage(b) && a.1.sig == b.1.sig
        }
        _ => false,
    };
    let in_doubt = doubt && !settled;
    let only_person = if starts >= MAX_STARTS {
        Some(format!(
            "millwright has started {starts} cycles on it since a person approved it, the limit"
        ))
    } else if same {
        Some("its last two cycles parked the same way".to_owned())
    } else if uncounted {
        let label = if refine { REFINE } else { READY };
        Some(format!(
            "another account may have edited what millwright wrote on it, so how often it was started is not known, and only a person's `{label}` starts it again"
        ))
    } else if in_doubt {
        // How it stopped is not known, so nothing starts by itself.
        Some(
            "another account may have edited what the factory or millwright wrote on it".to_owned(),
        )
    } else {
        None
    };
    let mut actions = Vec::new();
    // A refine's stop was a planning session's. Millwright's `tehas start`
    // would build the unrefined request and starts no planning session, so
    // it picks the issue up with a note or a question.
    if only_person.is_none() && !refine && starts == 0 {
        actions.push(Action::Retry);
    }
    actions.push(Action::Person);
    // A doubt alone leaves millwright free to ask a person about it.
    let may_ask = only_person.is_none() || (in_doubt && !same && starts < MAX_STARTS);
    if may_ask && answer.is_none() {
        actions.push(Action::Ask);
    }

    let asked: Vec<String> = mine
        .iter()
        .filter(|m| m.action == Action::Ask && !edited_past_its_writer(m.comment))
        .filter_map(|m| comment::question_of(&m.comment.body))
        .collect();
    let no_park = match (refine, stops.is_empty()) {
        (true, true) => NO_PARK_REFINE_QUESTION,
        (false, true) => NO_PARK_QUESTION,
        (true, false) => EDITED_PARK_REFINE_QUESTION,
        (false, false) => EDITED_PARK_QUESTION,
    };
    // Known by the question's mark; a comment from before that mark by the
    // words it was asked in. An edited one was asked too: it is not asked
    // again.
    let asked_no_park = mine.iter().filter(|m| m.action == Action::Ask).any(|m| {
        marker::asked(&m.comment.markers).as_deref() == Some(NO_PARK_KEY)
            || comment::question_of(&m.comment.body).is_some_and(|q| {
                [NO_PARK_QUESTION, NO_PARK_REFINE_QUESTION_BEFORE]
                    .iter()
                    .any(|old| comment::norm(&q) == comment::norm(old))
            })
    });
    let unclear = parks.is_empty() && !same;
    let script_question =
        (unclear && answer.is_none() && !asked_no_park).then(|| no_park.to_owned());

    Read::Decide(Box::new(Facts {
        number,
        approval: if refine { REFINE } else { READY }.to_owned(),
        approved_by: login(approved.by.as_ref()),
        actions,
        starts,
        max: MAX_STARTS,
        uncounted,
        outage,
        parks,
        only_person,
        asked,
        answer,
        since: iso(since_at),
        script_question,
    }))
}
