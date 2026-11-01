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
use crate::model::{Answer, Call, Model};
use crate::reach::Facts;
use crate::store::{self, Kind, Store};
use crate::tools::{self, PROPOSE, Scope};

const SYSTEM: &str = include_str!("system.md");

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
/// The reply to a draft made with no call left for the model to speak.
pub const ON_THE_CARD: &str = "The draft is on the card. Tell me if anything should change.";
/// The reply to a last draft the service would not take.
pub const NOT_SHOWN: &str = "I could not show that draft. Please ask me again, more briefly.";

/// Phrases that say a card is there, in the words this model has used.
const CLAIMS: [&str; 20] = [
    "draft shown",
    "draft ready",
    "draft is ready",
    "draft is shown",
    "draft is up",
    "draft is on",
    "draft is above",
    "draft is below",
    "here is the draft",
    "here is a draft",
    "here's the draft",
    "here's a draft",
    "new draft",
    "on the card",
    "on a card",
    "the card shows",
    "have drafted",
    "i drafted",
    "kortilla",
    "luonnos on valmis",
];
/// The note after a reply that says a card exists when none was made.
pub const NO_CARD: &str = "No draft was made in that reply.";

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
    Claimed,
}

/// Facts of this turn, at the end of the system prompt: a visitor cannot write
/// there, and no role but the first takes a system message on every model.
/// `chat` is the cards of the chat before this turn, and `cards` this turn's.
fn state(last: bool, chat: usize, cards: usize, trouble: Option<Trouble>) -> String {
    let shown = if cards > 0 {
        "A card was shown in this turn."
    } else {
        "No card has been shown in this turn."
    };
    let shown = format!(
        "{shown} Cards in this chat so far: {}. A card exists only when propose_issue says it \
         was shown. Saying so shows nothing.",
        chat + cards,
    );
    let mut facts = vec![shown.as_str()];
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
        Some(Trouble::Claimed) => facts.push(
            "Your last answer said a draft was there, but no card was shown, and that answer \
             was thrown away. If the visitor wants a draft or a change, call propose_issue now. \
             If not, answer without saying one is there.",
        ),
    }
    if last && cards > 0 {
        facts.push(
            "This is your last answer in this turn. Answer in words from what you have. The \
             card stands, and a change to it waits for the visitor's next message.",
        );
    } else if last {
        facts.push(
            "This is your last answer in this turn, and you can read nothing more. Answer in \
             words from what you have. If the visitor asked for a draft, call propose_issue now.",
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

/// Whether `text` says a card is there. The cost of a word missed is the note
/// not shown, and the model has been told the truth anyway. It reads a few
/// phrases of a few languages, as a reply may be in any. A phrase of a reply
/// that is no claim costs one more call and a note that is true.
pub fn claims_card(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let plain = words.join(" ").to_lowercase().replace('\u{2019}', "'");
    CLAIMS.iter().any(|claim| plain.contains(claim))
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
    let latest = lines.iter().rev().find_map(|l| l.draft.as_ref());
    let latest = latest.map(|d| d.id);
    let mut messages = vec![json!({"role": "system", "content": prompt})];
    for line in &lines {
        match (line.kind, &line.draft) {
            (Kind::Visitor, _) => {
                messages.push(json!({"role": "user", "content": line.text}));
            }
            (Kind::Concierge, _) => {
                messages.push(json!({"role": "assistant", "content": line.text}));
            }
            (Kind::Draft, Some(draft)) => {
                messages.extend(tools::card(draft, Some(draft.id) == latest));
            }
            (Kind::Note | Kind::Draft, _) => {}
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
    let schemas = tools::schemas();
    let last_schemas = tools::last_schemas();
    let mut round = 0;
    let mut trouble = None;
    let mut results = 0;
    let chat = messages.iter().filter(|m| m["role"] == "tool").count();
    let mut cards = 0;
    let mut claimed = false;
    loop {
        // The address is not read here, so it does not matter which is given.
        let Ok(count) = store.count(scope.factory, Some(scope.conversation), "", scope.now) else {
            return rest(store, scope);
        };
        if let Err(why) = limits::may_call(scope.limits, &count) {
            return stop(store, scope, why);
        }
        let last = round >= TOOL_ROUNDS;
        messages[0]["content"] = json!(format!("{prompt}{}", state(last, chat, cards, trouble)));
        trouble = None;
        // A draft on the last call is for a turn with no card. A second would
        // spend one of the chat's drafts, and if refused would be reported as
        // the turn's outcome while a good card stands.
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
                let value = if i < TOOLS_PER_ROUND {
                    tools::run(facts, store, scope, call).await
                } else {
                    tools::past_the_round()
                };
                // The total is for reads. A draft's result is a few words, and
                // a model told it was not kept would make the card again.
                if call.name == PROPOSE {
                    cards += usize::from(tools::shown(&value));
                    messages.push(result(call, &value));
                    continue;
                }
                let room = TURN_RESULT_BYTES.saturating_sub(results);
                let value = match tools::fit(&value, room) {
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
        let last_draft = answer.calls.iter().find(|c| c.name == PROPOSE);
        if last
            && cards == 0
            && let Some(call) = last_draft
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
        // What the reply says can be false, so it never stands for a card. A
        // card is a line of the store, which only the tool writes.
        // With a card in the chat, "the draft is on the card" can be true, so
        // only the count at the end of the prompt speaks to that.
        let false_claim = chat + cards == 0 && claims_card(words);
        // A draft written out made no card, so words before it that speak of
        // one are false in any phrase, and with a card in the chat as well.
        let wrote_a_draft = cards == 0 && written.is_some_and(|w| w.contains(PROPOSE));
        if false_claim && !last && !claimed {
            claimed = true;
            trouble = Some(Trouble::Claimed);
            round += 1;
            continue;
        }
        let outcome = reply(store, scope, words);
        if (false_claim || wrote_a_draft) && outcome == Outcome::Replied {
            let _ = store.append(scope.conversation, Kind::Note, NO_CARD, scope.now);
        }
        return outcome;
    }
}
