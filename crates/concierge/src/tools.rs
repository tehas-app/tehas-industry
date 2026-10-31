//! The four things the model can ask for, and all it can reach. No tool takes
//! a repository, a URL, a path or a conversation: those come from the
//! [`Scope`], which the service fills from the conversation the visitor's
//! secret opened. A tool that does not exist is the last arm of a `match`.
//!
//! None of them writes anywhere but the service's own store. An error is a
//! result, in this file's own words: what a server said goes no further.

use serde_json::{Value, json};
use settings::Limits;

use crate::draft::{self, BODY_CHARS, TITLE_CHARS};
use crate::github::clean_words;
use crate::limits::READ_MIN_BYTES;
use crate::model::Call;
use crate::reach::Facts;
use crate::store::{Draft, Store};

const ISSUE_MAX: u64 = 999_999_999;
pub const PROPOSE: &str = "propose_issue";
const SOURCE: &str = "concierge";
const SHOWN: &str = "shown to the visitor";
const BODY_IN_RESULT: &str = "(in the result)";
const UNREAD: &str = "that could not be read just now";
const UNKEPT: &str = "the draft could not be kept just now";
const NO_TOOL: &str = "there is no such tool";
const BAD_NUMBER: &str = "number must be a whole number from 1 to 999999999";
const BAD_WORDS: &str = "words must be 2 to 80 letters, digits and spaces";
const BAD_DRAFT: &str = "a draft needs a title of up to 120 characters and a body of up to 2,000";
const NO_MORE_DRAFTS: &str = "this chat has all the drafts it may have";
const PAST_THE_ROUND: &str = "this call was not run: at most three run at a time";
const TOO_MUCH: &str = "this was not kept: the turn has read all it may. Answer from what you have";
const CUT_WORDS: &str = "this was cut to fit: a long text that ends in \u{2026} goes on past that. Say so if it matters";
const CUT_MARK: char = '\u{2026}';

/// Who a call is for, filled by the service and never by the model.
pub struct Scope<'a> {
    pub factory: &'a str,
    pub repo: &'a str,
    pub conversation: i64,
    /// When the turn started. Its day is the day the turn counts under.
    pub now: i64,
    pub limits: &'a Limits,
}

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            },
        },
    })
}

/// The four tools, as the model is told of them.
pub fn schemas() -> Vec<Value> {
    vec![
        tool(
            "factory_overview",
            "How this project's factory stands: paused or not, and how many issues are in line, \
             being built, in review or stopped.",
            json!({}),
            &[],
        ),
        tool(
            "issue",
            "One issue or pull request of this project: its stage, title, state, labels, body \
             and last comments.",
            json!({"number": {"type": "integer", "minimum": 1, "maximum": ISSUE_MAX}}),
            &["number"],
        ),
        tool(
            "search_issues",
            "Find issues of this project by words. At most five, with number, title and state.",
            json!({"words": {"type": "string", "minLength": 2, "maxLength": 80}}),
            &["words"],
        ),
        tool(
            PROPOSE,
            "Show the visitor a draft issue on a card. It files nothing: only the visitor can do \
             that.",
            json!({
                "title": {"type": "string", "maxLength": TITLE_CHARS},
                "body": {"type": "string", "maxLength": BODY_CHARS},
            }),
            &["title", "body"],
        ),
    ]
}

/// The tools of a turn's last call. It reads nothing, as there is no call left
/// to read the result, but a draft needs no answer after it.
pub fn last_schemas() -> Vec<Value> {
    let mut all = schemas();
    all.retain(|t| t["function"]["name"] == PROPOSE);
    all
}

/// A draft of an earlier turn as the context gives it back: the call that made
/// it and that call's result, so the model sees what it did and not only what
/// it said about it. The text is what was stored, after the neutral pass, and
/// only the result holds it: there it is data, as everything a tool gives is.
/// A draft replaced by a later one needs no more than its title.
pub fn card(draft: &Draft, latest: bool) -> [Value; 2] {
    let id = format!("draft-{}", draft.id);
    let args = json!({"title": draft.title, "body": BODY_IN_RESULT});
    let mut shown = said("result", SHOWN);
    shown["filed"] = json!(draft.filed.is_some());
    if latest {
        shown["draft"] = json!({"title": draft.title, "body": draft.body});
    } else {
        shown["replaced"] = json!(true);
    }
    [
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{
                "id": id,
                "type": "function",
                "function": {"name": PROPOSE, "arguments": args.to_string()},
            }],
        }),
        json!({"role": "tool", "tool_call_id": id, "content": shown.to_string()}),
    ]
}

/// Whether a result of `propose_issue` means a card now exists.
pub fn shown(value: &Value) -> bool {
    value.get("error").is_none()
}

/// Words of the service, marked as every result is.
fn said(key: &str, words: &str) -> Value {
    json!({key: words, "source": SOURCE, "untrusted": true})
}

fn error(words: &str) -> Value {
    said("error", words)
}

/// The result of a call past the round's limit, which is not run.
pub fn past_the_round() -> Value {
    error(PAST_THE_ROUND)
}

/// The result of a read with no room left in the turn's total.
pub fn too_much() -> Value {
    error(TOO_MUCH)
}

/// `value` with every text past `chars` characters cut there. `source` stays
/// whole, as it says what the result is.
fn shortened(value: &Value, chars: usize) -> Value {
    match value {
        Value::String(text) => match text.char_indices().nth(chars) {
            Some((at, _)) => json!(format!("{}{CUT_MARK}", &text[..at])),
            None => value.clone(),
        },
        Value::Array(items) => items.iter().map(|v| shortened(v, chars)).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(key, v)| {
                let kept = if key == "source" {
                    v.clone()
                } else {
                    shortened(v, chars)
                };
                (key.clone(), kept)
            })
            .collect(),
        other => other.clone(),
    }
}

/// `value` in at most `room` bytes of JSON, or `None` when it cannot be. Past
/// `room` its long texts are all cut to one length, so short fields stay and
/// a long body does not eat the last comments. The limits on a read are in
/// characters and this total is in bytes, so wide text or text full of escapes
/// passes it alone, and to refuse such a read would leave it unreadable.
pub fn fit(value: &Value, room: usize) -> Option<Value> {
    if value.to_string().len() <= room {
        return Some(value.clone());
    }
    if room < READ_MIN_BYTES || !value.is_object() {
        return None;
    }
    let cut_to = |chars| {
        let mut cut = shortened(value, chars);
        cut["cut"] = json!(CUT_WORDS);
        Some(cut).filter(|c| c.to_string().len() <= room)
    };
    // The size is not strictly rising, as the mark can outweigh the character
    // it replaces, so only a length that was measured is ever given back.
    let (mut best, mut fits, mut over) = (cut_to(0)?, 0, room);
    while over - fits > 1 {
        let middle = usize::midpoint(fits, over);
        match cut_to(middle) {
            Some(cut) => (best, fits) = (cut, middle),
            None => over = middle,
        }
    }
    Some(best)
}

fn read(got: Result<Value, String>) -> Value {
    got.unwrap_or_else(|_| error(UNREAD))
}

fn propose(store: &Store, scope: &Scope<'_>, args: &Value) -> Value {
    let (Some(title), Some(body)) = (args["title"].as_str(), args["body"].as_str()) else {
        return error(BAD_DRAFT);
    };
    let (title, body) = (title.trim(), body.trim());
    // Before the pass too, which also takes text out, so what is over the
    // limits costs nothing and cannot come out under them.
    if title.chars().count() > TITLE_CHARS || body.chars().count() > BODY_CHARS {
        return error(BAD_DRAFT);
    }
    let title = draft::neutral(title, scope.repo);
    let body = draft::neutral(body, scope.repo);
    // Counted after the pass, which adds to the text: the limits hold for what
    // the visitor sees. Too long is an error and not a cut, so the model
    // shortens it and no draft ends in the middle of a sentence.
    let fits = (1..=TITLE_CHARS).contains(&title.chars().count())
        && (1..=BODY_CHARS).contains(&body.chars().count());
    if !fits {
        return error(BAD_DRAFT);
    }
    match store.add_draft(scope.conversation, &title, &body, scope.now) {
        Ok(Some(_)) => said("result", SHOWN),
        Ok(None) => error(NO_MORE_DRAFTS),
        Err(_) => error(UNKEPT),
    }
}

/// Runs `call`. Never an error: what goes wrong is a result the model reads,
/// so a tool cannot end a turn.
pub async fn run<F: Facts>(facts: &F, store: &Store, scope: &Scope<'_>, call: &Call) -> Value {
    let args = &call.args;
    match call.name.as_str() {
        "factory_overview" => read(facts.overview(scope.factory).await),
        "issue" => match args["number"]
            .as_u64()
            .filter(|n| (1..=ISSUE_MAX).contains(n))
        {
            Some(number) => read(facts.issue(scope.factory, number).await),
            None => error(BAD_NUMBER),
        },
        "search_issues" => match args["words"].as_str().and_then(clean_words) {
            Some(words) => read(facts.search(scope.factory, &words).await),
            None => error(BAD_WORDS),
        },
        PROPOSE => propose(store, scope, args),
        _ => error(NO_TOOL),
    }
}
