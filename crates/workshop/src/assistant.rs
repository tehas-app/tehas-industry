//! The assistant in a person's chat about a ticket (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "The ticket page").
//!
//! One message from the person is one turn. The model is told the ticket as
//! the page shows it to that person (its state, the lock or waits line, the
//! decisions made, the logbook and their own chat), and it may call three
//! tools: two read and one proposes. None of them writes. The tools reach
//! GitHub and the factory only through [`Reads`], which has no way to write,
//! and a proposal is a button in this person's chat that goes through the
//! page's own press, where the server checks it as it checks every press.
//!
//! No tool takes a repository, a factory or a person: those come from the
//! page that asked. The one number a tool takes is a ticket to read, and a
//! proposal is always about the ticket the chat is about.
//!
//! The model is reached through the relay, as pi reaches it, so the workshop holds
//! no gateway key. What the model writes is data: it is shown as text, or
//! read for a tool's name in a `match`.

use queue::ticket::{self, Action};
use serde_json::{Map, Value, json};

pub use concierge::model::{Answer, Call};
use concierge::model::{Failure, Gateway, Model};

use crate::ticket_chat::{self, Fut, ISSUE_MAX, proposable};

/// The rules and the voice the model is given.
pub const SYSTEM: &str = include_str!("assistant.md");

pub const READ_TICKET: &str = "read_ticket";
pub const RUN_PROGRESS: &str = "run_progress";
pub const PROPOSE: &str = "propose";

/// How many times one turn asks the model. The last time it is given no
/// tools, so it answers from what it has.
pub const ROUNDS: usize = 4;
/// Of the calls in one answer, how many run. The rest get an error result.
pub const CALLS_PER_ROUND: usize = 3;
/// How many presses one turn may propose.
pub const PROPOSALS_MAX: usize = 3;
/// How many rows of the person's chat the model is told, newest kept.
pub const DIALOG_MAX: usize = 24;
/// The longest answer kept, in characters.
pub const REPLY_MAX: usize = 4000;
/// The longest text of one logbook entry the model is told, in characters.
const ENTRY_MAX: usize = 1200;
/// How many logbook entries the model is told, newest kept.
const ENTRIES_MAX: usize = 16;
/// The longest reason or choice a proposal takes, in characters.
const WORDS_MAX: usize = 300;
/// A running cycle that has not reported for this long, in seconds, may be
/// stuck.
pub const QUIET: i64 = 20 * 60;

/// What the chat shows when the model gave no answer.
pub const NO_ANSWER: &str =
    "The assistant could not answer just now. Send your message again in a minute.";

const NO_TOOL: &str = "there is no such tool";
const BAD_NUMBER: &str = "number must be a whole number from 1 to 999999999";
const NO_TICKET: &str = "there is no such ticket in this project";
const UNREAD: &str = "that could not be read just now";
const PAST_THE_ROUND: &str = "this call was not run: at most three run at a time";
const THIS_ONLY: &str = "a proposal is about this ticket only, and takes no number: \
     nothing can be done to another ticket from this chat";
const BAD_PROPOSAL: &str = "kind must be one of start, hold, release, top, retry, plan, \
     refine or answer; hold needs a reason and answer a choice, each of 1 to 300 characters";
const NO_MORE: &str = "this turn has proposed all it may";
const SHOWN: &str = "shown to the person as a button in their chat; nothing is done \
     until they press it, and the page checks it again then";

/// The model, as the assistant asks it. A trait, so tests can stand in.
pub trait Ask: Send + Sync {
    fn ask<'a>(&'a self, messages: &'a [Value], tools: &'a [Value]) -> Fut<'a, Answer>;
}

impl Ask for Gateway {
    fn ask<'a>(&'a self, messages: &'a [Value], tools: &'a [Value]) -> Fut<'a, Answer> {
        Box::pin(async move {
            Model::ask(self, messages, tools)
                .await
                .map_err(|f| match f {
                    Failure::Busy => "the models are busy".to_owned(),
                    Failure::Other => "the model did not answer".to_owned(),
                })
        })
    }
}

/// The model through the relay at `relay`, in `pool`. The relay puts the
/// gateway's key on the request, so the one sent here is a word.
pub fn through_relay(relay: &str, pool: &str, model: &str) -> Gateway {
    Gateway::new(relay, pool, "relay".to_owned(), model)
}

/// A factory's status, as its MCP server gives it.
pub trait Runs: Send + Sync {
    /// `factory_status`.
    fn status(&self) -> Fut<'_, Value>;
}

impl Runs for mcp::Client {
    fn status(&self) -> Fut<'_, Value> {
        Box::pin(async move {
            self.call("factory_status", json!({}))
                .await
                .map_err(|e| e.to_string())
        })
    }
}

/// All the tools can reach. Reads only: there is nothing here to write with.
pub trait Reads: Send + Sync {
    /// Ticket `n` of the page's project, in the shape of
    /// `github::ISSUE_QUERY`; None when there is no such ticket.
    fn ticket(&self, n: u64) -> Fut<'_, Option<Value>>;
    /// The factory's `factory_status`.
    fn status(&self) -> Fut<'_, Value>;
    /// The tokens the gateway counted for ticket `n`, input and output, when
    /// the gate's usage has a row for it.
    fn tokens(&self, n: u64) -> Option<(u64, u64)>;
}

/// Who a turn is for, filled by the server and never by the model.
pub struct Scope {
    /// The ticket the chat is about.
    pub number: u64,
    /// When the turn started, in seconds.
    pub now: i64,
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

/// The three tools, as the model is told of them.
pub fn schemas() -> Vec<Value> {
    let words = json!({"type": "string", "minLength": 1, "maxLength": WORDS_MAX});
    vec![
        tool(
            READ_TICKET,
            "Read one ticket of this project: this one or another. Its title, whether it is \
             open, its state in plain words, and its logbook (the text it was opened with and \
             its comments). Another ticket is a reference only.",
            json!({"number": {"type": "integer", "minimum": 1, "maximum": ISSUE_MAX}}),
            &["number"],
        ),
        tool(
            RUN_PROGRESS,
            "How the factory's work on this ticket is going: whether a cycle runs on it, its \
             step, how long it has run, when it last reported, the tokens used, and whether \
             it looks stuck. Reads only; it cannot change the run.",
            json!({}),
            &[],
        ),
        tool(
            PROPOSE,
            "Propose a press on this ticket. The person sees it as a button and decides. \
             It is about this ticket only.",
            json!({
                "kind": {"type": "string", "enum": [
                    "start", "hold", "release", "top", "retry", "plan", "refine", "answer"
                ]},
                "reason": words.clone(),
                "choice": words,
            }),
            &["kind"],
        ),
    ]
}

fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}\u{2026}", &text[..i]),
        None => text.to_owned(),
    }
}

/// The newest `max` entries of a logbook, each cut to [`ENTRY_MAX`].
fn entries(logbook: &[Value], max: usize) -> Vec<Value> {
    let skip = logbook.len().saturating_sub(max);
    logbook
        .iter()
        .skip(skip)
        .map(|e| {
            json!({
                "who": e["who"],
                "at": e["at"],
                "kind": e["kind"],
                "text": cut(e["text"].as_str().unwrap_or(""), ENTRY_MAX),
            })
        })
        .collect()
}

/// A ticket as [`READ_TICKET`] gives it. Its state is read from its labels
/// alone, in the page's words, never a label's name.
pub fn ticket_summary(issue: &Value, this: u64) -> Value {
    let n = issue["number"].as_u64().unwrap_or(0);
    let now = ticket_chat::state(issue, false, &[]);
    let note = if n == this {
        "this is the ticket the chat is about"
    } else {
        "another ticket, as a reference: nothing can be done to it from this chat"
    };
    json!({
        "number": n,
        "title": issue["title"].as_str().unwrap_or(""),
        "open": issue["state"].as_str() == Some("OPEN"),
        "says": ticket::says(&now),
        "logbook": entries(&ticket_chat::logbook(issue), ENTRIES_MAX),
        "note": note,
    })
}

fn seconds_of(at: &Value) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(at.as_str()?)
        .ok()
        .map(|d| d.timestamp())
}

fn minutes(seconds: i64) -> i64 {
    seconds.max(0) / 60
}

/// How the work on ticket `n` is going, as [`RUN_PROGRESS`] gives it, from
/// the factory's status as read, the tokens counted, and the time. What it
/// cannot tell, it says so.
pub fn progress(
    n: u64,
    status: Result<&Value, &str>,
    tokens: Option<(u64, u64)>,
    now: i64,
) -> Value {
    let tokens = match tokens {
        Some((input, output)) => json!({"input": input, "output": output}),
        None => json!("not known: the gateway's count has no row for this ticket yet"),
    };
    let Ok(status) = status else {
        return json!({
            "known": false,
            "why": "the factory's status could not be read just now",
            "tokens": tokens,
        });
    };
    let cycle = status["cycles"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["issue"].as_u64() == Some(n));
    let Some(c) = cycle else {
        return json!({
            "known": true,
            "cycle": false,
            "says": "the factory reports no cycle on this ticket now. A planning turn is not \
                     in this report, so one may still run",
            "tokens": tokens,
        });
    };
    let mut out = Map::new();
    out.insert("known".into(), json!(true));
    out.insert("cycle".into(), json!(true));
    out.insert("running".into(), json!(c["running"].as_bool()));
    for key in ["status", "step"] {
        if let Some(v) = c[key].as_str() {
            out.insert(key.into(), json!(v));
        }
    }
    let started = seconds_of(&c["startedAt"]);
    let reported = seconds_of(&c["time"]);
    out.insert(
        "minutes_running".into(),
        started.map_or(json!("not known"), |s| json!(minutes(now - s))),
    );
    out.insert(
        "minutes_since_last_report".into(),
        reported.map_or(json!("not known"), |r| json!(minutes(now - r))),
    );
    let stuck = match reported {
        Some(r) if now - r > QUIET => format!(
            "it may be: the cycle has not reported for {} minutes",
            minutes(now - r)
        ),
        Some(_) => format!("no: it reported in the last {} minutes", minutes(QUIET)),
        None => "cannot tell: the factory gives no time of its last report".to_owned(),
    };
    out.insert("looks_stuck".into(), json!(stuck));
    out.insert("tokens".into(), tokens);
    Value::Object(out)
}

/// A proposal as the model asked for it, or why it is refused. It takes
/// no number, so it cannot be about another ticket.
pub fn proposal_of(args: &Value) -> Result<Action, &'static str> {
    let Some(o) = args.as_object() else {
        return Err(BAD_PROPOSAL);
    };
    if o.keys()
        .any(|k| !matches!(k.as_str(), "kind" | "reason" | "choice"))
    {
        return Err(THIS_ONLY);
    }
    let words = |k: &str| {
        o.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|w| !w.is_empty() && w.chars().count() <= WORDS_MAX)
            .map(str::to_owned)
    };
    let a = match o.get("kind").and_then(Value::as_str) {
        Some("start") => Action::Start,
        Some("hold") => Action::Hold {
            reason: words("reason").ok_or(BAD_PROPOSAL)?,
        },
        Some("release") => Action::Release,
        Some("top") => Action::Top,
        Some("retry") => Action::Retry,
        Some("plan") => Action::Plan,
        Some("refine") => Action::Refine,
        Some("answer") => Action::Answer {
            choice: words("choice").ok_or(BAD_PROPOSAL)?,
        },
        _ => return Err(BAD_PROPOSAL),
    };
    debug_assert!(proposable(&a));
    Ok(a)
}

fn error(why: &str) -> Value {
    json!({"error": why})
}

/// One call, run. A proposal comes back beside its result, for the turn to
/// keep; nothing else comes out of a call.
pub async fn run(
    call: &Call,
    scope: &Scope,
    reads: &dyn Reads,
    proposed: usize,
) -> (Value, Option<Action>) {
    match call.name.as_str() {
        READ_TICKET => {
            let n = call.args["number"]
                .as_u64()
                .filter(|n| (1..=ISSUE_MAX).contains(n));
            let Some(n) = n else {
                return (error(BAD_NUMBER), None);
            };
            match reads.ticket(n).await {
                Ok(Some(issue)) => (ticket_summary(&issue, scope.number), None),
                Ok(None) => (error(NO_TICKET), None),
                Err(_) => (error(UNREAD), None),
            }
        }
        RUN_PROGRESS => {
            let status = reads.status().await;
            let status = status.as_ref().map_err(String::as_str);
            let n = scope.number;
            (progress(n, status, reads.tokens(n), scope.now), None)
        }
        PROPOSE if proposed >= PROPOSALS_MAX => (error(NO_MORE), None),
        PROPOSE => match proposal_of(&call.args) {
            Ok(a) => (
                json!({"proposed": ticket_chat::proposal(&a), "on": scope.number, "shown": SHOWN}),
                Some(a),
            ),
            Err(why) => (error(why), None),
        },
        _ => (error(NO_TOOL), None),
    }
}

/// What the model is told before the person's chat: the ticket as the page
/// shows this person now. `view` is the page's own JSON
/// (`ticket_chat::view`), so the model sees what the person sees.
fn ticket_context(view: &Value) -> Value {
    let decisions: Vec<&Value> = view["chat"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| matches!(r["kind"].as_str(), Some("line" | "press")))
        .map(|r| &r["text"])
        .collect();
    let presses: Vec<Value> = view["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| json!({"press": a["text"], "can": a["enabled"], "why_not": a["why"]}))
        .collect();
    let logbook: Vec<Value> = view["logbook"].as_array().cloned().unwrap_or_default();
    json!({
        "ticket": view["issue"],
        "title": view["title"],
        "state": view["state"]["says"],
        "lock": view["lock"],
        "waits": view["waits"]["text"],
        "question": view["question"]["choices"],
        "presses": presses,
        "decisions": decisions,
        "logbook": entries(&logbook, ENTRIES_MAX),
        "person": view["you"],
    })
}

/// The messages of a turn: the rules, the ticket as the page shows it, and
/// the newest rows of this person's chat, theirs as the user's and the
/// assistant's as its own.
pub fn messages(view: &Value) -> Vec<Value> {
    let mut out = vec![
        json!({"role": "system", "content": SYSTEM}),
        json!({
            "role": "system",
            "content": format!(
                "The ticket, as the page shows it to this person now:\n{}",
                ticket_context(view)
            ),
        }),
    ];
    let rows: Vec<&Value> = view["chat"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| matches!(r["kind"].as_str(), Some("say" | "assistant" | "propose")))
        .collect();
    let skip = rows.len().saturating_sub(DIALOG_MAX);
    for r in rows.into_iter().skip(skip) {
        let text = r["text"].as_str().unwrap_or("");
        out.push(match r["kind"].as_str() {
            Some("say") => json!({"role": "user", "content": text}),
            Some("propose") => {
                json!({"role": "assistant", "content": format!("(proposed: {text})")})
            }
            _ => json!({"role": "assistant", "content": text}),
        });
    }
    out
}

/// What a turn gives: the answer, and the presses it proposed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub proposals: Vec<Action>,
}

/// One turn: the model asked, its calls run, until it answers or the
/// rounds are spent. A failure carries no words of the model's server.
pub async fn turn(
    ask: &dyn Ask,
    reads: &dyn Reads,
    scope: &Scope,
    view: &Value,
) -> Result<Reply, String> {
    let mut messages = messages(view);
    let tools = schemas();
    let mut proposals: Vec<Action> = Vec::new();
    for round in 0..ROUNDS {
        let last = round + 1 == ROUNDS;
        let answer = ask.ask(&messages, if last { &[] } else { &tools }).await?;
        if answer.calls.is_empty() || last {
            let text = answer.text.unwrap_or_default();
            let text = text.trim();
            if text.is_empty() && proposals.is_empty() {
                return Err("the model gave no answer".to_owned());
            }
            return Ok(Reply {
                text: cut(text, REPLY_MAX),
                proposals,
            });
        }
        let calls: Vec<Value> = answer
            .calls
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "type": "function",
                    "function": {"name": c.name, "arguments": c.args.to_string()},
                })
            })
            .collect();
        messages.push(json!({
            "role": "assistant",
            "content": answer.text,
            "tool_calls": calls,
        }));
        for (i, call) in answer.calls.iter().enumerate() {
            let result = if i < CALLS_PER_ROUND {
                let (result, proposed) = run(call, scope, reads, proposals.len()).await;
                if let Some(a) = proposed
                    && !proposals.contains(&a)
                {
                    proposals.push(a);
                }
                result
            } else {
                error(PAST_THE_ROUND)
            };
            messages.push(json!({
                "role": "tool",
                "tool_call_id": call.id,
                "content": result.to_string(),
            }));
        }
    }
    Err("the turn ran out of rounds".to_owned())
}
