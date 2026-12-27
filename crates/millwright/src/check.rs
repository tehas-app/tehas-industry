//! The model's answer, checked against what the script knows (spec,
//! "Millwright"): the script holds the rules, not the model. A pure function.
//!
//! A decision of the wrong shape, for an issue that is not waiting, or after
//! the first for its issue is dropped. One the script may not carry out
//! becomes one for a person, with the model's reason kept.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::comment::{defuse, norm};
use crate::facts::{
    Facts, NO_PARK_KEY, NO_PARK_OPTIONS, NO_PARK_REFINE_OPTIONS, NO_PARK_UNCOUNTED_OPTIONS, REFINE,
};
use crate::marker::Action;

pub const WHY_MAX: usize = 1500;
pub const TEXT_MAX: usize = 3000;
pub const QUESTION_MAX: usize = 1500;
pub const OPTION_MAX: usize = 300;
pub const OPTIONS: std::ops::RangeInclusive<usize> = 2..=5;
pub const PRECEDENT_MAX: usize = 10;
/// The most changes one run makes on GitHub.
pub const APPLY_MAX: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Precedent {
    pub issue: u64,
    /// A comment of it, by the id the input gave: the site's, opaque. The
    /// model may write a number it was given as one.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "comment_id"
    )]
    pub comment: Option<String>,
}

/// A comment's id as the model writes it back: the text it was given, or
/// that text written as a number.
fn comment_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        Text(String),
        Number(u64),
    }
    Ok(Option::<Id>::deserialize(d)?.map(|id| match id {
        Id::Text(t) => t,
        Id::Number(n) => n.to_string(),
    }))
}

/// A decision the script will carry out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Decision {
    pub issue: u64,
    pub action: Action,
    pub why: String,
    pub note: Option<String>,
    pub question: String,
    pub options: Vec<String>,
    pub precedent: Vec<Precedent>,
    /// Why the script turned the model's choice into `person`.
    pub demoted: Option<String>,
    /// The key of a question the script asks itself, carried in the
    /// comment's [`marker::asked_marker`](crate::marker::asked_marker).
    pub asked: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub read: usize,
    pub given: usize,
    pub invalid: usize,
    pub demoted: usize,
    pub over: usize,
    pub apply: Vec<Decision>,
}

#[derive(Deserialize)]
struct Answer {
    decisions: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    issue: u64,
    action: String,
    why: String,
    note: Option<String>,
    question: Option<String>,
    options: Option<Vec<String>>,
    precedent: Option<Vec<Precedent>>,
}

/// Printable text, tabs and line ends allowed, of 1 to `max` characters.
fn text(s: &str, max: usize) -> bool {
    let n = s.chars().count();
    (1..=max).contains(&n)
        && s.chars()
            .all(|c| !c.is_control() || c == '\t' || c == '\n' || c == '\r')
}

fn valid(g: &Given) -> Option<Action> {
    let action = Action::from_word(&g.action)?;
    let ok = text(&g.why, WHY_MAX)
        && match action {
            Action::Person => g.note.as_deref().is_none_or(|n| text(n, TEXT_MAX)),
            Action::Ask => {
                g.question.as_deref().is_some_and(|q| text(q, QUESTION_MAX))
                    && g.options.as_ref().is_some_and(|o| {
                        OPTIONS.contains(&o.len()) && o.iter().all(|x| text(x, OPTION_MAX))
                    })
            }
            Action::Retry => true,
        }
        && g.precedent
            .as_ref()
            .is_none_or(|p| p.len() <= PRECEDENT_MAX);
    ok.then_some(action)
}

fn to_person(mut d: Decision, why: String) -> Decision {
    d.note = Some(format!(
        "Millwright would have chosen {}, but {why}. Its reason: {}",
        d.action.word(),
        d.why
    ));
    d.action = Action::Person;
    d.question.clear();
    d.options.clear();
    d.demoted = Some(why);
    d
}

/// The question the script asks itself, without the model.
pub fn script_ask(f: &Facts) -> Option<Decision> {
    let q = f.script_question.clone()?;
    let options = if f.approval == REFINE {
        &NO_PARK_REFINE_OPTIONS
    } else if f.uncounted {
        &NO_PARK_UNCOUNTED_OPTIONS
    } else {
        &NO_PARK_OPTIONS
    };
    Some(Decision {
        issue: f.number,
        action: Action::Ask,
        why: "The facts millwright reads are incomplete, so it asks rather than guess.".into(),
        note: None,
        question: q,
        options: options.iter().map(|s| (*s).to_owned()).collect(),
        precedent: Vec::new(),
        demoted: None,
        asked: Some(NO_PARK_KEY),
    })
}

/// Check the model's `answer` for the issues in `facts`. `found` says
/// whether a precedent names a ticket of this project the index holds, and
/// for a comment, that comment of it.
pub fn check(
    answer: &str,
    facts: &[Facts],
    found: impl Fn(&Precedent) -> bool,
) -> Result<Plan, String> {
    let answer: Answer = serde_json::from_str(answer).map_err(|_| "not the shape asked for")?;
    let by: BTreeMap<u64, &Facts> = facts.iter().map(|f| (f.number, f)).collect();
    let mut plan = Plan {
        read: facts.len(),
        given: answer.decisions.len(),
        ..Plan::default()
    };
    let mut seen = Vec::new();
    let mut kept = Vec::new();
    for v in answer.decisions {
        let Ok(g) = serde_json::from_value::<Given>(v) else {
            plan.invalid += 1;
            continue;
        };
        let (Some(action), Some(f)) = (valid(&g), by.get(&g.issue)) else {
            plan.invalid += 1;
            continue;
        };
        if seen.contains(&g.issue) {
            continue;
        }
        seen.push(g.issue);
        let answered = f.answer.as_ref();
        let precedent: Vec<Precedent> = g
            .precedent
            .unwrap_or_default()
            .into_iter()
            .filter(|p| {
                // The person's answer on this issue is precedent for it.
                answered.is_some_and(|a| {
                    p.issue == f.number && p.comment.as_deref() == Some(a.comment.as_str())
                }) || (p.issue != f.number && found(p))
            })
            .collect();
        let d = Decision {
            issue: g.issue,
            action,
            why: g.why,
            note: g.note,
            question: g.question.unwrap_or_default(),
            options: g.options.unwrap_or_default(),
            precedent,
            demoted: None,
            asked: None,
        };
        kept.push(judge(d, f));
    }
    plan.over = kept.len().saturating_sub(APPLY_MAX);
    kept.truncate(APPLY_MAX);
    plan.demoted = kept.iter().filter(|d| d.demoted.is_some()).count();
    plan.apply = kept;
    Ok(plan)
}

fn judge(d: Decision, f: &Facts) -> Decision {
    if !f.actions.contains(&d.action) {
        let why = if let Some(w) = &f.only_person {
            w.clone()
        } else if f.approval == REFINE && d.action == Action::Retry {
            format!(
                "a person's `{REFINE}` approved it, and millwright's `tehas start` starts no planning session"
            )
        } else {
            match d.action {
                Action::Retry => {
                    "it already started a cycle on this issue, and a second is a person's to start"
                        .into()
                }
                Action::Ask => "a person answered its question already".into(),
                Action::Person => unreachable!("person is always allowed"),
            }
        };
        return to_person(d, why);
    }
    let rests = !d.precedent.is_empty();
    if d.action == Action::Retry && !rests && !f.outage {
        return to_person(d, "it named no past ticket the factory could find".into());
    }
    // An earlier question is read back as its comment shows it, masked.
    let asking = norm(&defuse(&d.question));
    if d.action == Action::Ask && f.asked.iter().any(|q| norm(q) == asking) {
        return to_person(d, "it asked this before".into());
    }
    d
}
