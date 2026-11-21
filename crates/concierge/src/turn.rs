//! One visitor message, from the context to the stored reply: at most three
//! rounds of tools and four model calls (spec, "The loop"). The steps before
//! this one, the limits and the place in line, are the server's.
//!
//! Tokens are read again before each call here, as all of a turn's results are
//! sent again on each one, so a turn passes a limit by at most its last call.
//! Tool results stay in this function, so a hostile issue body leaves the
//! context when the turn ends.

use serde_json::{Value, json};

use crate::limits::{self, REPLY_CHARS, Refusal, TOOL_ROUNDS, TOOLS_PER_ROUND, TURN_RESULT_BYTES};
use crate::reach::Facts;
use crate::store::{self, Kind, Store};
use crate::tools::{self, OFFER, Scope};
use model_client::{Answer, Call, Model};

const SYSTEM: &str = queue::fill!(include_str!("system.md"));

const CUT_MARK: char = '\u{2026}';
/// What only tool syntax holds, in the forms models write it.
const WRITTEN_CALL: [&str; 7] = [
    "<tool_call",
    "</tool_call",
    "<function=",
    "</function",
    "<parameter=",
    "<|tool",
    "[TOOL_CALLS]",
];
/// The reply to a card shown with no call left for the model to speak.
pub const ON_THE_CARD: &str =
    "The ticket wizard is on the card. Open it to shape your request and file it.";
/// The reply to a last card the service could not show.
pub const NOT_SHOWN: &str = "I could not show the ticket wizard just now. Please ask me again.";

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
    WroteCall,
}

/// Facts of this turn, at the end of the system prompt: a visitor cannot write
/// there, and no role but the first takes a system message on every model.
/// `wizard` is whether the factory has a ticket wizard, `cards` this turn's.
fn state(last: bool, wizard: bool, cards: usize, trouble: Option<Trouble>) -> String {
    let mut facts = vec![if !wizard {
        "This project has no ticket wizard. You cannot shape or file a request here: say \
         that people on the project decide what is built, and that you can say where an \
         issue stands."
    } else if cards > 0 {
        "The ticket wizard's card was shown in this turn."
    } else {
        "No card has been shown in this turn. A card exists only when offer_wizard says it \
         was shown. Saying so shows nothing."
    }];
    match trouble {
        None => {}
        Some(Trouble::Cut) => facts.push(
            "Your last answer ran out of room and was thrown away. Think less and say it in \
             fewer words.",
        ),
        Some(Trouble::WroteCall) => facts.push(
            "Your last answer wrote a tool call as text, which does nothing, and it was thrown \
             away. Make a real call, or answer in words.",
        ),
    }
    if last && (cards > 0 || !wizard) {
        facts.push(
            "This is your last answer in this turn, and you can read nothing more. Answer in \
             words from what you have.",
        );
    } else if last {
        facts.push(
            "This is your last answer in this turn, and you can read nothing more. Answer in \
             words from what you have. If the visitor wants to ask for something, call \
             offer_wizard now.",
        );
    }
    format!("\n\n## This turn\n\n{}", facts.join("\n\n"))
}

/// The words of `text` before any tool syntax, and that syntax if there was
/// some. A model with no way to call can write the call out, and that is not a
/// reply.
fn spoken(text: &str) -> (&str, Option<&str>) {
    let found = WRITTEN_CALL.iter().filter_map(|mark| text.find(mark)).min();
    match found {
        Some(at) => (text[..at].trim(), Some(&text[at..])),
        None => (text.trim(), None),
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
    let lines = store.lines(scope.conversation, 0, u32::MAX)?;
    let mut messages = vec![json!({"role": "system", "content": prompt})];
    for line in &lines {
        match line.kind {
            Kind::Visitor => {
                messages.push(json!({"role": "user", "content": line.text}));
            }
            Kind::Concierge => {
                messages.push(json!({"role": "assistant", "content": line.text}));
            }
            Kind::Wizard => messages.extend(tools::offered(line.seq)),
            // A draft is from before the wizard took filing over.
            Kind::Note | Kind::Draft => {}
        }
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

fn reply(store: &Store, scope: &Scope<'_>, text: &str) -> Outcome {
    match store.append(scope.conversation, Kind::Concierge, &kept(text), scope.now) {
        Ok(_) => Outcome::Replied,
        Err(_) => rest(store, scope),
    }
}

/// Ends a turn whose last answer can be used for nothing. A card it made
/// stands, and the visitor is told of it.
fn nothing_to_say(store: &Store, scope: &Scope<'_>, cards: usize) -> Outcome {
    if cards > 0 {
        reply(store, scope, ON_THE_CARD)
    } else {
        rest(store, scope)
    }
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
    let wizard = scope.wizard.is_some();
    let schemas = tools::schemas(wizard);
    let last_schemas = tools::last_schemas(wizard);
    let mut round = 0;
    let mut trouble = None;
    let mut results = 0;
    let mut cards = 0;
    loop {
        // The address is not read here, so it does not matter which is given.
        let Ok(count) = store.count(scope.factory, Some(scope.conversation), "", scope.now) else {
            return rest(store, scope);
        };
        if let Err(why) = limits::may_call(scope.limits, &count) {
            return stop(store, scope, why);
        }
        let last = round >= TOOL_ROUNDS;
        messages[0]["content"] = json!(format!("{prompt}{}", state(last, wizard, cards, trouble)));
        trouble = None;
        // A card on the last call is for a turn with none: one is enough.
        let offered: &[Value] = match (last, cards) {
            (false, _) => &schemas,
            (true, 0) => &last_schemas,
            (true, _) => &[],
        };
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
            if last {
                return nothing_to_say(store, scope, cards);
            }
            trouble = Some(Trouble::Cut);
            round += 1;
            continue;
        }
        if !last && !answer.calls.is_empty() {
            messages.push(asked(&answer));
            for (i, call) in answer.calls.iter().enumerate() {
                // The total is for reads. A card's result is a few words.
                if call.name == OFFER && i < TOOLS_PER_ROUND {
                    let value = if cards > 0 {
                        tools::shown_once()
                    } else {
                        tools::run(facts, store, scope, call).await
                    };
                    cards += usize::from(cards == 0 && tools::shown(&value));
                    messages.push(result(call, &value));
                    continue;
                }
                let value = if i < TOOLS_PER_ROUND {
                    tools::run(facts, store, scope, call).await
                } else {
                    tools::past_the_round()
                };
                let room = TURN_RESULT_BYTES.saturating_sub(results);
                let value = match model_client::chat::fit(&value, room) {
                    Some(kept) => {
                        results += kept.to_string().len();
                        kept
                    }
                    None => tools::too_much(),
                };
                messages.push(result(call, &value));
            }
            round += 1;
            continue;
        }
        let (words, written) = spoken(answer.text.as_deref().unwrap_or_default());
        // The last call has no answer after it, so the service speaks if the
        // model did not. Any other call in that answer is the model's mistake
        // and is not run, whatever it wrote.
        let last_card = answer.calls.iter().find(|c| c.name == OFFER);
        if last
            && cards == 0
            && let Some(call) = last_card
        {
            if !tools::shown(&tools::run(facts, store, scope, call).await) {
                return reply(store, scope, NOT_SHOWN);
            }
            return reply(
                store,
                scope,
                if words.is_empty() { ON_THE_CARD } else { words },
            );
        }
        if written.is_some() && !last {
            trouble = Some(Trouble::WroteCall);
            round += 1;
            continue;
        }
        if words.is_empty() {
            return nothing_to_say(store, scope, cards);
        }
        return reply(store, scope, words);
    }
}
