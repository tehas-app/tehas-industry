//! The four things the model can ask for, and all it can reach. No tool takes
//! a repository, a URL, a path or a conversation: those come from the
//! [`Scope`], which the service fills from the conversation the visitor's
//! secret opened. A tool that does not exist is the last arm of a `match`.
//!
//! None of them drafts or files: the ticket wizard does that, for a person who
//! signed in (spec `2026-11-06-ticket-wizard.md`, "The concierge"). The one
//! that writes, [`OFFER`], writes only a line of the service's own store. An
//! error is a result, in this file's own words: what a server said goes no
//! further.

use serde_json::{Value, json};
use settings::Limits;

use crate::reach::Facts;
use crate::store::{Kind, Store};
use github_client::anonymous::clean_words;
use model_client::Call;

const ISSUE_MAX: u64 = 999_999_999;
/// Shows the visitor a card that opens the ticket wizard for this factory.
pub const OFFER: &str = "offer_wizard";
/// What the card says. Its link is the service's, from the config.
pub const WIZARD_CARD: &str = "Open the ticket wizard";
const SOURCE: &str = "concierge";
const SHOWN: &str = "shown to the visitor";
const UNREAD: &str = "that could not be read just now";
const UNKEPT: &str = "the card could not be shown just now";
const NO_TOOL: &str = "there is no such tool";
const NO_WIZARD: &str = "this project has no ticket wizard";
const BAD_NUMBER: &str = "number must be a whole number from 1 to 999999999";
const BAD_WORDS: &str = "words must be 2 to 80 letters, digits and spaces";
const PAST_THE_ROUND: &str = "this call was not run: at most three run at a time";
const TOO_MUCH: &str = "this was not kept: the turn has read all it may. Answer from what you have";

/// Who a call is for, filled by the service and never by the model.
pub struct Scope<'a> {
    pub factory: &'a str,
    pub repo: &'a str,
    pub conversation: i64,
    /// When the turn started. Its day is the day the turn counts under.
    pub now: i64,
    pub limits: &'a Limits,
    /// The ticket wizard's page for this factory, when it has one.
    pub wizard: Option<&'a str>,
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

/// The tools, as the model is told of them: the three reads, and
/// [`OFFER`] when the factory has a ticket wizard.
pub fn schemas(wizard: bool) -> Vec<Value> {
    let mut all = vec![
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
    ];
    if wizard {
        all.push(tool(
            OFFER,
            "Show the visitor a card that opens this project's ticket wizard, where a person \
             who signs in shapes a request and files it.",
            json!({}),
            &[],
        ));
    }
    all
}

/// The tools of a turn's last call. It reads nothing, as there is no call left
/// to read the result, but a card needs no answer after it.
pub fn last_schemas(wizard: bool) -> Vec<Value> {
    let mut all = schemas(wizard);
    all.retain(|t| t["function"]["name"] == OFFER);
    all
}

/// A card of an earlier turn as the context gives it back: the call that made
/// it and its result, so the model sees what it did and not only what it
/// said about it.
pub fn offered(seq: i64) -> [Value; 2] {
    let id = format!("wizard-{seq}");
    [
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{
                "id": id,
                "type": "function",
                "function": {"name": OFFER, "arguments": "{}"},
            }],
        }),
        json!({"role": "tool", "tool_call_id": id, "content": said("result", SHOWN).to_string()}),
    ]
}

/// Whether a result of [`OFFER`] means a card now exists.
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

/// The result of a second card in one turn, which is not shown again.
pub fn shown_once() -> Value {
    said("result", "the card is already shown in this turn")
}

/// The result of a call past the round's limit, which is not run.
pub fn past_the_round() -> Value {
    error(PAST_THE_ROUND)
}

/// The result of a read with no room left in the turn's total.
pub fn too_much() -> Value {
    error(TOO_MUCH)
}

fn read(got: Result<Value, String>) -> Value {
    got.unwrap_or_else(|_| error(UNREAD))
}

/// The card, as a line of the store. Nothing of the call is read: the link
/// comes from the factory's config when the line is shown.
fn offer(store: &Store, scope: &Scope<'_>) -> Value {
    if scope.wizard.is_none() {
        return error(NO_WIZARD);
    }
    match store.append(scope.conversation, Kind::Wizard, WIZARD_CARD, scope.now) {
        Ok(_) => said("result", SHOWN),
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
        OFFER => offer(store, scope),
        _ => error(NO_TOOL),
    }
}
