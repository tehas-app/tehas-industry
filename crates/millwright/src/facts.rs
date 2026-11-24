//! What millwright knows of one parked issue before the model reads, worked
//! out from GitHub alone (spec, "Attach mode"). A pure function: the issue as
//! GitHub gave it and the factory's settings in, the facts or why the issue
//! is not millwright's out.
//!
//! Times are GitHub's, `YYYY-MM-DDTHH:MM:SSZ`, which compare as text.

use std::collections::BTreeSet;

use queue::login::same_login;
use serde::Serialize;

use crate::comment;
use crate::hold;
use crate::marker::{self, Action, Park};

/// A person's ask for a refining session: an approval too, of the request as
/// it reads then (owner decision of 2026-11-01).
pub use queue::ticket::label::REFINE;
pub use queue::ticket::label::{ESCALATED, NEEDS_PERSON as PARKED, READY};
use queue::ticket::label::{PLAN, PLANNING, RUNNING};
/// A cycle or a planning session owns the issue, or a start is asked for.
pub const BUSY: [&str; 5] = [RUNNING, READY, PLAN, PLANNING, REFINE];

/// The factory, as millwright deals with it.
#[derive(Clone, Debug)]
pub struct Factory {
    pub project: String,
    pub repo: String,
    /// The account every agent and the dispatcher post as. It is the app,
    /// and so is `me`: comments are told apart by marker.
    pub bot: String,
    /// Millwright's account: the industry's app.
    pub me: String,
    /// `TEHAS_ALLOWED_LABELERS`.
    pub allowed: Vec<String>,
    pub control: u64,
}

/// How many cycles millwright starts on an issue after a person approved
/// it. tehas's grant set this with `TEHAS_MILLWRIGHT_MAX_RETRIES`; tehas
/// 2.0 dropped the grant and reads that setting no more, so the limit is
/// millwright's own.
pub const MAX_STARTS: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventKind {
    Labeled(String),
    Unlabeled(String),
    Renamed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    pub actor: String,
    pub at: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Comment {
    pub id: u64,
    pub author: String,
    pub at: String,
    pub edited_at: Option<String>,
    pub editor: Option<String>,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub number: u64,
    pub open: bool,
    pub title: String,
    pub body: String,
    pub labels: Vec<String>,
    /// When the body was last edited, if ever.
    pub edited_at: Option<String>,
    /// Oldest first.
    pub events: Vec<Event>,
    /// Oldest first.
    pub comments: Vec<Comment>,
}

/// Why an issue is not for millwright now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    Control,
    NotParked,
    Busy(String),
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
    /// A finding about another repository of the stack: industry's
    /// cross-project hold keeps it from starting, so millwright grants it
    /// nothing.
    CrossProject,
}

impl Skip {
    pub fn word(&self) -> &'static str {
        match self {
            Skip::Control => "control",
            Skip::NotParked => "not-parked",
            Skip::Busy(_) => "busy",
            Skip::NotApproved => "not-approved",
            Skip::Changed => "changed",
            Skip::Waiting => "waiting",
            Skip::Decided => "decided",
            Skip::Held => "held",
            Skip::CrossProject => "held-cross-project",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ParkAt {
    pub at: String,
    pub comment: u64,
    #[serde(flatten)]
    pub park: Park,
}

/// A person's reply to millwright's question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub question: String,
    pub by: String,
    pub at: String,
    pub comment: u64,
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

/// Asked instead when a person's `tehas:refine` is the approval: the stop
/// was a planning session's, and millwright's `tehas start` starts none.
pub const NO_PARK_REFINE_QUESTION: &str = queue::fill!(
    "A person's `{label::REFINE}` asked for a refining session on this issue, and the factory's last comment carries no park marker, so millwright cannot tell how the session stopped. Millwright's `tehas start` starts no planning session. Should a person apply `{label::REFINE}` again as it is, or change the request first?"
);

/// The key of either question above, in the comment's
/// [`marker::asked_line`]: millwright knows it asked by that line.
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

struct Mine {
    at: String,
    action: Action,
    body: String,
}

impl Factory {
    /// `login` is an allowed labeller (`TEHAS_ALLOWED_LABELERS`).
    pub fn allows(&self, login: &str) -> bool {
        self.allowed.iter().any(|a| same_login(a, login))
    }

    /// `login` is the factory's bot or millwright, by the one rule for
    /// logins: an App is `<slug>[bot]` in REST and `<slug>` in GraphQL, and
    /// case does not count (tehas-industry#1298).
    pub fn is_own(&self, login: &str) -> bool {
        same_login(login, &self.bot) || same_login(login, &self.me)
    }
}

/// The comment authors whose answer may count: allowed labellers, not the
/// bot, not millwright, after millwright's last question on the issue. The
/// caller asks GitHub which of them can write to the repository. An answer
/// steers work as an approval does, so it takes the approval's list: write
/// access alone does not let an account start or steer work
/// (tehas-industry#1299).
pub fn answer_candidates(issue: &Issue, f: &Factory) -> BTreeSet<String> {
    let last_ask = issue
        .comments
        .iter()
        .filter(|c| {
            same_login(&c.author, &f.me)
                && marker::is_millwrights(&c.body)
                && marker::decision(&c.body, issue.number) == Some(Action::Ask)
        })
        .map(|c| c.at.clone())
        .next_back();
    let Some(at) = last_ask else {
        return BTreeSet::new();
    };
    issue
        .comments
        .iter()
        .filter(|c| c.at > at && !f.is_own(&c.author) && f.allows(&c.author))
        .map(|c| c.author.clone())
        .collect()
}

/// The facts of `issue`, or why it is not millwright's now. `writers` are the
/// accounts with write access among [`answer_candidates`]; an answer counts
/// only from one that is also an allowed labeller.
pub fn read(issue: &Issue, f: &Factory, writers: &BTreeSet<String>) -> Read {
    if issue.number == f.control {
        return Read::Skip(Skip::Control);
    }
    if !issue.open || !issue.labels.iter().any(|l| l == PARKED) {
        return Read::Skip(Skip::NotParked);
    }
    if let Some(l) = issue.labels.iter().find(|l| BUSY.contains(&l.as_str())) {
        return Read::Skip(Skip::Busy(l.clone()));
    }
    // The labels as marks through the adapter's words, until facts.rs
    // takes WorkItem (I4, slice 14).
    let marks = github_client::legacy::marks(issue.labels.iter().map(String::as_str));
    if queue::ticket::industry::held(|m| marks.contains(m)) {
        return Read::Skip(Skip::CrossProject);
    }
    // A hold whose time does not read counts as held (rule 2).
    if !matches!(hold::live(issue), Ok(None)) {
        return Read::Skip(Skip::Held);
    }

    // The person's approval a start rests on: the newest tehas:ready or
    // tehas:refine from an allowed labeller. Without one, nothing starts.
    let approved = issue.events.iter().rev().find_map(|e| match &e.kind {
        EventKind::Labeled(l) if (l == READY || l == REFINE) && f.allows(&e.actor) => {
            Some((e, l.as_str()))
        }
        _ => None,
    });
    let Some((approved, approval)) = approved else {
        return Read::Skip(Skip::NotApproved);
    };
    let refine = approval == REFINE;
    // The start needs the body the person approved: any edit since breaks it.
    // A rename counts only from outside the allowed list, as in tehas.
    let edited = issue.edited_at.as_ref().is_some_and(|t| *t > approved.at);
    let renamed = issue
        .events
        .iter()
        .any(|e| e.kind == EventKind::Renamed && e.at > approved.at && !f.allows(&e.actor));
    if edited || renamed {
        return Read::Skip(Skip::Changed);
    }
    // Every tehas:ready of the app's counts, also one the factory refused:
    // counting high only leaves more to a person. Millwright and the factory
    // are one login, and the dispatcher's plan wind-up also applies
    // tehas:ready, so a label by the app is read as millwright's. That is
    // safe: the wind-up only follows a millwright-started plan, both writers
    // are host code, and nothing untrusted can add labels (cycles have no
    // Issues write and the cycle relay refuses label changes).
    let labelled = issue
        .events
        .iter()
        .filter(|e| {
            e.kind == EventKind::Labeled(READY.into())
                && same_login(&e.actor, &f.me)
                && e.at > approved.at
        })
        .count();

    let parks: Vec<ParkAt> = issue
        .comments
        .iter()
        .filter(|c| same_login(&c.author, &f.bot) && !marker::is_millwrights(&c.body))
        .filter_map(|c| {
            marker::park(&c.body, issue.number).map(|park| ParkAt {
                at: c.at.clone(),
                comment: c.id,
                park,
            })
        })
        .collect();
    let since = parks
        .last()
        .map_or_else(|| approved.at.clone(), |p| p.at.clone());

    let mine: Vec<Mine> = issue
        .comments
        .iter()
        .filter(|c| same_login(&c.author, &f.me) && marker::is_millwrights(&c.body))
        .filter_map(|c| {
            marker::decision(&c.body, issue.number).map(|action| Mine {
                at: c.at.clone(),
                action,
                body: c.body.clone(),
            })
        })
        .collect();
    // A start from the host leaves no label event, so millwright's own
    // decisions to start count too, the higher of the two: a decision whose
    // start failed counts, which only leaves more to a person.
    let decided = mine
        .iter()
        .filter(|m| m.action == Action::Retry && m.at > approved.at)
        .count();
    let starts = labelled.max(decided) as u32;
    let escalated = issue.labels.iter().any(|l| l == ESCALATED);
    let last = mine.iter().rev().find(|m| m.at > since);

    let mut answer = None;
    if let Some(m) = last {
        match m.action {
            // A start should follow; one that did not is a person's to see.
            Action::Retry => return Read::Skip(Skip::Decided),
            Action::Person if escalated => return Read::Skip(Skip::Waiting),
            Action::Ask => {
                answer = issue
                    .comments
                    .iter()
                    .find(|c| {
                        c.at > m.at
                            && writers.contains(&c.author)
                            && f.allows(&c.author)
                            && !f.is_own(&c.author)
                    })
                    .map(|c| Answer {
                        question: comment::question_of(&m.body).unwrap_or_default(),
                        by: c.author.clone(),
                        at: c.at.clone(),
                        comment: c.id,
                        text: c.body.clone(),
                    });
                if answer.is_none() && escalated {
                    return Read::Skip(Skip::Waiting);
                }
            }
            // Escalated, then a person took the label off: handed back.
            Action::Person => {}
        }
    } else if escalated {
        // Escalated by a person or by an earlier park: a person decides.
        return Read::Skip(Skip::Waiting);
    }
    let last_park = parks.last();
    let outage = last_park.is_some_and(|p| p.park.provider);
    let same = parks.len() >= 2 && {
        let (a, b) = (&parks[parks.len() - 2].park, &parks[parks.len() - 1].park);
        !a.provider && !b.provider && a.sig == b.sig
    };
    let only_person = if starts >= MAX_STARTS {
        Some(format!(
            "millwright has started {starts} cycles on it since a person approved it, the limit"
        ))
    } else if same {
        Some("its last two cycles parked the same way".to_owned())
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
    if only_person.is_none() && answer.is_none() {
        actions.push(Action::Ask);
    }

    let asked: Vec<String> = mine
        .iter()
        .filter(|m| m.action == Action::Ask)
        .filter_map(|m| comment::question_of(&m.body))
        .collect();
    let no_park = if refine {
        NO_PARK_REFINE_QUESTION
    } else {
        NO_PARK_QUESTION
    };
    // Known by the asked line; a comment from before that line by the
    // words it was asked in.
    let asked_no_park = mine
        .iter()
        .any(|m| m.action == Action::Ask && marker::asked(&m.body) == Some(NO_PARK_KEY))
        || asked.iter().any(|q| {
            [NO_PARK_QUESTION, NO_PARK_REFINE_QUESTION_BEFORE]
                .iter()
                .any(|old| comment::norm(q) == comment::norm(old))
        });
    let script_question =
        (parks.is_empty() && answer.is_none() && !asked_no_park).then(|| no_park.to_owned());

    Read::Decide(Box::new(Facts {
        number: issue.number,
        approval: approval.to_owned(),
        approved_by: approved.actor.clone(),
        actions,
        starts,
        max: MAX_STARTS,
        outage,
        parks,
        only_person,
        asked,
        answer,
        since,
        script_question,
    }))
}
