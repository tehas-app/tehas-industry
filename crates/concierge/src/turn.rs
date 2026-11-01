//! One visitor message, from the context to the stored reply: at most three
//! rounds of tools and four model calls (spec, "The loop"). The steps before
//! this one, the limits and the place in line, are the server's.
//!
//! The limits a message passes are the server's. Tokens are read again before
//! each call here, as all of a turn's results are sent again on each one, so a
//! turn passes a limit by at most its last call. Tool results stay in this
//! function, so a hostile issue body leaves the context when the turn ends.

use serde_json::{Value, json};

use crate::limits::{self, REPLY_CHARS, Refusal, TOOL_ROUNDS, TOOLS_PER_ROUND, TURN_RESULT_BYTES};
use crate::model::{Answer, Call, Model};
use crate::reach::Facts;
use crate::store::{self, Kind, Store};
use crate::tools::{self, Scope};

const SYSTEM: &str = include_str!("system.md");

const CUT_MARK: char = '\u{2026}';

/// The system prompt of `project`. It holds no secret, so a model that shows
/// it gives nothing away.
pub fn prompt(project: &str, repo: &str) -> String {
    SYSTEM.replace("{project}", project).replace("{repo}", repo)
}

/// What went wrong with the last answer, which the model is told. Its own
/// text is not sent back: a cut answer can be its reasoning.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Trouble {
    Cut,
}

/// Facts of this turn, at the end of the system prompt: a visitor cannot write
/// there, and no role but the first takes a system message on every model.
fn state(trouble: Option<Trouble>) -> String {
    match trouble {
        None => String::new(),
        Some(Trouble::Cut) => "\n\n## This turn\n\nYour last answer ran out of room and was \
                               thrown away. Think less and say it in fewer words."
            .to_owned(),
    }
}

/// `reply` as it is stored. Past the limit it is cut, and shows as cut.
fn kept(reply: &str) -> String {
    if reply.chars().count() <= REPLY_CHARS {
        return reply.to_owned();
    }
    let mut kept: String = reply.chars().take(REPLY_CHARS - 1).collect();
    kept.push(CUT_MARK);
    kept
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Replied,
    Rest,
}

fn opening(store: &Store, scope: &Scope<'_>, prompt: &str) -> Result<Vec<Value>, String> {
    let mut messages = vec![json!({"role": "system", "content": prompt})];
    for (kind, content) in store.history(scope.conversation)? {
        let role = match kind {
            Kind::Visitor => "user",
            Kind::Concierge => "assistant",
            Kind::Note | Kind::Draft => continue,
        };
        messages.push(json!({"role": role, "content": content}));
    }
    Ok(messages)
}

/// The assistant message that holds an answer's calls, as the API wants it
/// back: `arguments` is a string of JSON.
fn asked(answer: &Answer) -> Value {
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
    json!({"role": "assistant", "content": answer.text, "tool_calls": calls})
}

fn result(call: &Call, value: &Value) -> Value {
    json!({"role": "tool", "tool_call_id": call.id, "content": value.to_string()})
}

/// Ends a turn that has no reply, with `why` as its note. Each step is tried
/// whatever the one before it did: a store that fails one must not cost the
/// visitor the note.
fn stop(store: &Store, scope: &Scope<'_>, why: Refusal) -> Outcome {
    let day = store::day(scope.now);
    let _ = store.uncount(scope.conversation, day);
    let _ = store.note_refusal(scope.factory, day, why.word());
    let _ = store.append(scope.conversation, Kind::Note, why.text(), scope.now);
    Outcome::Rest
}

fn rest(store: &Store, scope: &Scope<'_>) -> Outcome {
    stop(store, scope, Refusal::Rest)
}

/// Answers the last line of `scope.conversation`, which the server stored at
/// `scope.now`, so a message taken back comes off the day it was counted on.
/// Stores the reply, or the Rest note, itself.
pub async fn run<M: Model, F: Facts>(
    model: &M,
    facts: &F,
    store: &Store,
    scope: &Scope<'_>,
    prompt: &str,
) -> Outcome {
    let Ok(mut messages) = opening(store, scope, prompt) else {
        return rest(store, scope);
    };
    let schemas = tools::schemas();
    let mut round = 0;
    let mut trouble = None;
    let mut results = 0;
    loop {
        // The address is not read here, so it does not matter which is given.
        let Ok(count) = store.count(scope.factory, Some(scope.conversation), "", scope.now) else {
            return rest(store, scope);
        };
        if let Err(why) = limits::may_call(scope.limits, &count) {
            return stop(store, scope, why);
        }
        let more_rounds = round < TOOL_ROUNDS;
        messages[0]["content"] = json!(format!("{prompt}{}", state(trouble)));
        trouble = None;
        let offered: &[Value] = if more_rounds { &schemas } else { &[] };
        let Ok(answer) = model.ask(&messages, offered).await else {
            return rest(store, scope);
        };
        // A call that cannot be counted is one the limits cannot see, so the
        // turn makes no more of them.
        let day = store::day(scope.now);
        let counted = store.add_tokens(scope.conversation, scope.factory, day, answer.tokens);
        if counted.is_err() {
            return rest(store, scope);
        }
        // A cut answer is no answer: not a reply, and its calls may be half
        // written. It takes a round, so there is no way round the four calls.
        if answer.cut {
            if !more_rounds {
                return rest(store, scope);
            }
            trouble = Some(Trouble::Cut);
            round += 1;
            continue;
        }
        // With no tools offered, calls in an answer are the model's mistake.
        // They are not run, whatever it wrote.
        if more_rounds && !answer.calls.is_empty() {
            messages.push(asked(&answer));
            for (i, call) in answer.calls.iter().enumerate() {
                let value = if i < TOOLS_PER_ROUND {
                    tools::run(facts, store, scope, call).await
                } else {
                    tools::past_the_round()
                };
                let size = value.to_string().len();
                let value = if results + size <= TURN_RESULT_BYTES {
                    results += size;
                    value
                } else {
                    tools::too_much()
                };
                messages.push(result(call, &value));
            }
            round += 1;
            continue;
        }
        let text = answer.text.as_deref().map_or("", str::trim);
        if text.is_empty() {
            return rest(store, scope);
        }
        return match store.append(scope.conversation, Kind::Concierge, &kept(text), scope.now) {
            Ok(_) => Outcome::Replied,
            Err(_) => rest(store, scope),
        };
    }
}
