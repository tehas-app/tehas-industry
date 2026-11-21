//! The assistant in a person's chat about a ticket (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "The ticket page").
//!
//! One message from the person is one turn. The model is told the ticket as
//! the page shows it to that person (its state, the lock or waits line, the
//! decisions made, the logbook and their own chat), and it may call five
//! tools: three read and two propose. None of them writes. The tools reach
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

pub use model_client::{Answer, Call};
use model_client::{Failure, Gateway, Model};

use crate::store::{ChatKind, ChatRow};
use crate::ticket_chat::{self, Fut, ISSUE_MAX, proposable};

/// The rules and the voice the model is given.
pub const SYSTEM: &str = queue::fill!(include_str!("assistant.md"));

pub const READ_TICKET: &str = "read_ticket";
pub const READ_ENTRY: &str = "read_entry";
pub const RUN_PROGRESS: &str = "run_progress";
pub const PROPOSE: &str = "propose";
pub const PROPOSE_CHANGE: &str = "propose_change";
/// Why a hold is not proposed in a turn plugin skills shaped: its reason
/// would post with one press, with no view of the whole text first.
pub const SHAPED_HOLD: &str = "a hold is not proposed in a chat a plugin shapes: its reason would \
     post with one press. Tell the person they can hold the ticket from the page";

/// How many times one turn asks the model. The last time it is given no
/// tools, so it answers from what it has.
pub const ROUNDS: usize = 4;
/// Of the calls in one answer, how many run. The rest get an error result.
pub const CALLS_PER_ROUND: usize = 3;
/// How many presses one turn may propose.
pub const PROPOSALS_MAX: usize = 3;
/// The longest title a proposed change takes, in characters, as GitHub and
/// the wizard take it.
pub const EDIT_TITLE_MAX: usize = 256;
/// The longest text a proposed change takes, in bytes.
pub const EDIT_BODY_MAX: usize = 60_000;
/// The most of the plugin skills' text the system message holds, in bytes.
pub const SKILL_BYTES: usize = 8192;
/// The longest text of the ticket the model is told, in characters.
const TEXT_MAX: usize = 8000;
/// How many rows of the person's chat the model is told, newest kept.
pub const DIALOG_MAX: usize = 24;
/// The longest answer kept, in characters.
pub const REPLY_MAX: usize = 4000;
/// The longest text of one entry [`READ_ENTRY`] gives, in characters. GitHub
/// takes a comment of up to 65536; past this the rest is on GitHub, and the
/// result says so.
const WHOLE_MAX: usize = 20_000;
/// The longest id of a logbook entry a call takes.
const ID_MAX: usize = 32;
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
const BAD_ENTRY: &str = "entry must be the id of a logbook entry, as read_ticket or the \
     ticket's logbook gives it";
const NO_ENTRY: &str = "that ticket's logbook has no entry with that id";
const UNREAD: &str = "that could not be read just now";
const PAST_THE_ROUND: &str = "this call was not run: at most three run at a time";
const THIS_ONLY: &str = "a proposal is about this ticket only, and takes no number: \
     nothing can be done to another ticket from this chat";
const BAD_PROPOSAL: &str = "kind must be one of start, hold, release, top, retry, plan, \
     refine or answer; hold needs a reason and answer a choice, each of 1 to 300 characters";
const NO_MORE: &str = "this turn has proposed all it may";
const BAD_EDIT: &str = "a change takes a title, one line of 1 to 256 characters, and the \
     whole new text of at most 60000 bytes, and nothing else";
const ONE_EDIT: &str = "this turn has proposed a change already";
const EDIT_SHOWN: &str = "shown to the person as a card with the whole new title and text; \
     nothing is saved until they press Save to GitHub, and a yes in the chat does not save it";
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

/// How many times one question goes to the model before the chat gives up,
/// and the wait between them. A busy or slow model is the usual reason a
/// question fails, and it often answers a few seconds later. The person's
/// chat shows the assistant at work all the while.
pub const TRIES: usize = 10;
pub const TRY_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// A model asked again when it fails, up to `tries` times with `wait`
/// between. An answer, even an empty one, is not asked again: it was paid for.
pub struct Patient<A> {
    pub ask: A,
    pub tries: usize,
    pub wait: std::time::Duration,
}

impl<A: Ask> Patient<A> {
    pub fn new(ask: A) -> Patient<A> {
        Patient {
            ask,
            tries: TRIES,
            wait: TRY_WAIT,
        }
    }
}

impl<A: Ask> Ask for Patient<A> {
    fn ask<'a>(&'a self, messages: &'a [Value], tools: &'a [Value]) -> Fut<'a, Answer> {
        Box::pin(async move {
            let mut tried = 1;
            loop {
                match self.ask.ask(messages, tools).await {
                    Err(why) if tried < self.tries => {
                        eprintln!(
                            "industry-workshop: assistant: {why}, try {tried} of {}",
                            self.tries
                        );
                        tried += 1;
                        tokio::time::sleep(self.wait).await;
                    }
                    other => return other,
                }
            }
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

/// The five tools, as the model is told of them.
pub fn schemas() -> Vec<Value> {
    let words = json!({"type": "string", "minLength": 1, "maxLength": WORDS_MAX});
    let number = json!({"type": "integer", "minimum": 1, "maximum": ISSUE_MAX});
    vec![
        tool(
            READ_TICKET,
            "Read one ticket of this project: this one or another. Its title, whether it is \
             open, its state in plain words, and its logbook (the text it was opened with and \
             its comments). A long entry is clipped and says so. Another ticket is a \
             reference only.",
            json!({"number": number.clone()}),
            &["number"],
        ),
        tool(
            READ_ENTRY,
            "Read one logbook entry whole, by the ticket's number and the entry's id. Use it \
             when an entry says it was clipped, before you answer from it.",
            json!({
                "number": number,
                "entry": {"type": "string", "minLength": 1, "maxLength": ID_MAX},
            }),
            &["number", "entry"],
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
        tool(
            PROPOSE_CHANGE,
            "Propose a new title and text for this ticket on GitHub, when the person asks to \
             change it. Give the whole new title and the whole new text, not only what \
             changes. The person sees it as a card and saves it with a press of their own.",
            json!({
                "title": {"type": "string", "minLength": 1, "maxLength": EDIT_TITLE_MAX},
                "body": {"type": "string", "maxLength": EDIT_BODY_MAX},
            }),
            &["title", "body"],
        ),
    ]
}

/// A new title and text for the ticket, as the assistant proposed them. It
/// is kept in the person's chat and saved only by their press.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub title: String,
    pub body: String,
}

/// How a proposed change is kept in a chat row: `{"edit": {...}}`, which no
/// press reads as, and the labels of the plugins whose skills were in the
/// turn's system message.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeptEdit {
    pub edit: Edit,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shaped_with: Vec<String>,
}

/// A change as the model asked for it, or why it is refused.
pub fn edit_of(args: &Value) -> Result<Edit, &'static str> {
    let Some(o) = args.as_object() else {
        return Err(BAD_EDIT);
    };
    if o.keys().any(|k| !matches!(k.as_str(), "title" | "body")) {
        return Err(BAD_EDIT);
    }
    let title = o.get("title").and_then(Value::as_str).map(str::trim);
    let body = o.get("body").and_then(Value::as_str);
    match (title, body) {
        (Some(t), Some(b))
            if !t.is_empty()
                && t.chars().count() <= EDIT_TITLE_MAX
                && !t.chars().any(char::is_control)
                && b.len() <= EDIT_BODY_MAX =>
        {
            Ok(Edit {
                title: t.to_owned(),
                body: b.to_owned(),
            })
        }
        _ => Err(BAD_EDIT),
    }
}

/// What one call proposed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proposed {
    Press(Action),
    Edit(Edit),
}

fn cut(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((i, _)) => format!("{}\u{2026}", &text[..i]),
        None => text.to_owned(),
    }
}

/// The newest `max` entries of a logbook as the page shows them. An entry
/// the page clipped says so in its text and in `clipped`, with how much was
/// left out and how to read it whole: a model takes a text that just stops
/// for a whole one.
fn entries(logbook: &[Value], max: usize) -> Vec<Value> {
    let skip = logbook.len().saturating_sub(max);
    logbook
        .iter()
        .skip(skip)
        .map(|e| {
            let text = e["text"].as_str().unwrap_or("");
            let more = e["more"].as_u64().unwrap_or(0);
            let mut out = json!({
                "id": e["id"],
                "who": e["who"],
                "at": e["at"],
                "kind": e["kind"],
                "text": text,
            });
            if more > 0 {
                let shown = text.trim_end_matches('\u{2026}').chars().count() as u64;
                let id = e["id"].as_str().unwrap_or("");
                out["text"] = json!(format!(
                    "{text}\n[clipped: {shown} of {} characters shown; read_entry with entry \"{id}\" gives it whole]",
                    shown + more
                ));
                out["clipped"] = json!({"shown": shown, "of": shown + more});
            }
            out
        })
        .collect()
}

/// One logbook entry of `issue` whole, as [`READ_ENTRY`] gives it: up to
/// [`WHOLE_MAX`] characters, and past that it says how much is left out and
/// where the rest is.
pub fn entry_whole(issue: &Value, id: &str) -> Option<Value> {
    let e = ticket_chat::entry(issue, id)?;
    let text = e["text"].as_str().unwrap_or("");
    let of = text.chars().count();
    let mut out = json!({
        "number": issue["number"],
        "entry": e["id"],
        "who": e["who"],
        "at": e["at"],
        "kind": e["kind"],
        "text": text,
    });
    if of > WHOLE_MAX {
        let url = e["url"].as_str().unwrap_or("GitHub");
        out["text"] = json!(format!(
            "{}\n[clipped: {WHOLE_MAX} of {of} characters shown; the rest is at {url}]",
            cut(text, WHOLE_MAX)
        ));
        out["clipped"] = json!({"shown": WHOLE_MAX, "of": of});
    }
    Some(out)
}

/// A ticket as [`READ_TICKET`] gives it. Its state is read from its labels
/// alone, in the page's words, never a label's name.
pub fn ticket_summary(issue: &Value, this: u64) -> Value {
    let n = issue["number"].as_u64().unwrap_or(0);
    let now = ticket_chat::state(issue, false, &[], false);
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

fn seconds_of(at: Option<&str>) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(at?)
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
    let Ok(status) = factory_api::mcp::Status::read(status) else {
        return json!({
            "known": false,
            "why": "the factory's status did not read",
            "tokens": tokens,
        });
    };
    let cycle = status.cycles.iter().find(|c| c.issue == Some(n));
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
    out.insert("running".into(), json!(c.running));
    if let Some(v) = &c.status {
        out.insert("status".into(), json!(v));
    }
    if let Some(v) = &c.step {
        out.insert("step".into(), json!(v));
    }
    let started = seconds_of(c.started_at.as_deref());
    let reported = seconds_of(c.time.as_deref());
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
/// keep; nothing else comes out of a call. `proposed` is how many presses
/// the turn has proposed, `edited` whether it proposed a change.
pub async fn run(
    call: &Call,
    scope: &Scope,
    reads: &dyn Reads,
    proposed: usize,
    edited: bool,
    shaped: bool,
) -> (Value, Option<Proposed>) {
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
        READ_ENTRY => {
            let n = call.args["number"]
                .as_u64()
                .filter(|n| (1..=ISSUE_MAX).contains(n));
            let Some(n) = n else {
                return (error(BAD_NUMBER), None);
            };
            let id = call.args["entry"]
                .as_str()
                .map(str::trim)
                .filter(|id| !id.is_empty() && id.len() <= ID_MAX);
            let Some(id) = id else {
                return (error(BAD_ENTRY), None);
            };
            match reads.ticket(n).await {
                Ok(Some(issue)) => match entry_whole(&issue, id) {
                    Some(e) => (e, None),
                    None => (error(NO_ENTRY), None),
                },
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
            Ok(Action::Hold { .. }) if shaped => (error(SHAPED_HOLD), None),
            Ok(a) => (
                json!({"proposed": ticket_chat::proposal(&a), "on": scope.number, "shown": SHOWN}),
                Some(Proposed::Press(a)),
            ),
            Err(why) => (error(why), None),
        },
        PROPOSE_CHANGE if edited => (error(ONE_EDIT), None),
        PROPOSE_CHANGE => match edit_of(&call.args) {
            Ok(e) => (
                json!({"proposed": "a new title and text", "on": scope.number, "shown": EDIT_SHOWN}),
                Some(Proposed::Edit(e)),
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
        "text": cut(view["text"].as_str().unwrap_or(""), TEXT_MAX),
        "person": view["you"],
    })
}

/// The messages of a turn: the rules, the plugin skills' `section`, and the
/// ticket as the page shows it, then the newest rows of this person's chat,
/// theirs as the user's and the assistant's as its own. The rules and the
/// ticket are one system message: a model's chat template may refuse a
/// system message anywhere but first (Qwen's answers 400, "System message
/// must be at the beginning.").
pub fn messages(view: &Value, section: &str) -> Vec<Value> {
    let mut out = vec![json!({
        "role": "system",
        "content": format!(
            "{SYSTEM}{section}\n\nThe ticket, as the page shows it to this person now:\n{}",
            ticket_context(view)
        ),
    })];
    let rows: Vec<&Value> = view["chat"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| {
            matches!(
                r["kind"].as_str(),
                Some("say" | "file" | "assistant" | "propose" | "edit")
            )
        })
        // A turn that failed is kept in the chat as NO_ANSWER for the person
        // to read. It is not the assistant's own words: sent back as such,
        // the model learns from it to answer that it cannot answer.
        .filter(|r| !(r["kind"] == "assistant" && r["text"] == NO_ANSWER))
        .collect();
    let skip = rows.len().saturating_sub(DIALOG_MAX);
    // Whether the row before was a file: the message sent with it, and
    // the files after it, join its turn.
    let mut with_file = false;
    for r in rows.into_iter().skip(skip) {
        let text = r["text"].as_str().unwrap_or("");
        let next = match r["kind"].as_str() {
            Some("say") => json!({"role": "user", "content": text}),
            Some("file") => json!({"role": "user", "content": file_content(r)}),
            Some("propose") => {
                json!({"role": "assistant", "content": format!("(proposed: {text})")})
            }
            Some("edit") => json!({
                "role": "assistant",
                "content": format!(
                    "(proposed a change: the title {:?} and the text {:?})",
                    r["title"].as_str().unwrap_or(""),
                    r["body"].as_str().unwrap_or("")
                ),
            }),
            _ => json!({"role": "assistant", "content": text}),
        };
        // A message and the files sent with it are one turn of the
        // person's: some chat templates refuse two user turns in a row.
        let file = r["kind"] == "file";
        let join = (file || with_file) && next["role"] == "user";
        with_file = file;
        if let Some(last) = out.last_mut()
            && join
            && last["role"] == "user"
        {
            let joined = format!(
                "{}\n\n{}",
                last["content"].as_str().unwrap_or(""),
                next["content"].as_str().unwrap_or("")
            );
            last["content"] = json!(joined);
        } else {
            out.push(next);
        }
    }
    out
}

/// A file the person attached, as the assistant reads it: its name, its
/// kind, how an image was read, and its text.
fn file_content(r: &Value) -> String {
    let how = match r["how"].as_str() {
        Some("vision") => ", described by a vision model",
        Some("ocr") => ", its text read by OCR",
        _ => "",
    };
    format!(
        "(The person attached {:?}, {} file{how}. Its text:)\n{}",
        r["name"].as_str().unwrap_or("a file"),
        r["file_kind"].as_str().unwrap_or("text"),
        r["text"].as_str().unwrap_or("")
    )
}

/// What a turn gives: the answer, the presses it proposed, and the change
/// of the ticket's title and text it proposed, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub proposals: Vec<Action>,
    pub edit: Option<Edit>,
}

/// The label a shaped turn's change carries when no plugin's label is known.
pub const SOME_PLUGIN: &str = "a plugin";

/// Whether a turn of a chat is shaped, and the labels its change carries.
/// It is when `now`'s skills are in its system message, and when any
/// `earlier` row of the chat was shaped: those rows are in the model's
/// history still, so a turn whose skills could not be read is shaped too.
pub fn shaped(now: &factory_api::Shaping, earlier: &[ChatRow]) -> (bool, Vec<String>) {
    let mut shaped = !now.section.is_empty() || !now.skills.is_empty();
    let mut labels = now.labels.clone();
    for r in earlier {
        shaped |= r.shaped;
        if r.kind == ChatKind::Propose
            && let Ok(k) = serde_json::from_str::<KeptEdit>(&r.text)
        {
            shaped |= !k.shaped_with.is_empty();
            for l in k.shaped_with {
                if !labels.contains(&l) {
                    labels.push(l);
                }
            }
        }
    }
    if shaped && labels.is_empty() {
        labels.push(SOME_PLUGIN.to_owned());
    }
    (shaped, labels)
}

/// One turn, with the plugin skills' `section` in its system message: the
/// model asked, its calls run, until it answers or the rounds are spent. A
/// failure carries no words of the model's server. A `shaped` turn proposes
/// no hold.
pub async fn turn(
    ask: &dyn Ask,
    reads: &dyn Reads,
    scope: &Scope,
    view: &Value,
    section: &str,
    shaped: bool,
) -> Result<Reply, String> {
    let mut messages = messages(view, section);
    let tools = schemas();
    let mut proposals: Vec<Action> = Vec::new();
    let mut edit: Option<Edit> = None;
    for round in 0..ROUNDS {
        let last = round + 1 == ROUNDS;
        let answer = ask.ask(&messages, if last { &[] } else { &tools }).await?;
        if answer.calls.is_empty() || last {
            let text = answer.text.unwrap_or_default();
            let text = text.trim();
            if text.is_empty() && proposals.is_empty() && edit.is_none() {
                return Err("the model gave no answer".to_owned());
            }
            return Ok(Reply {
                text: cut(text, REPLY_MAX),
                proposals,
                edit,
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
                let (result, proposed) =
                    run(call, scope, reads, proposals.len(), edit.is_some(), shaped).await;
                match proposed {
                    Some(Proposed::Press(a)) if !proposals.contains(&a) => proposals.push(a),
                    Some(Proposed::Edit(e)) => edit = Some(e),
                    _ => {}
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
