//! One message of the person, from the context to the stored reply: at most
//! three rounds of three tools, then one call more that may only propose
//! (patterned on `concierge::turn::run`). The server took the message and
//! checked the limits before this.
//!
//! Tool results stay in this function, so what a file or an issue says
//! leaves the context when the turn ends. The model is given the lines that
//! stand: those an earlier answer's change superseded are kept, not sent.

use factory_api::{PluginSkills, Shaping};
use model_client::{Answer, Call, Model};
use serde_json::{Value, json};

use crate::decide::{self, DraftRow, Refusal};
use crate::store::{Line, Offer, Store, TicketVersion, Who};
use crate::tools::{self, OFFER, PROPOSE, Tools};

const SYSTEM: &str = include_str!("system.md");
pub const TOOL_ROUNDS: usize = 3;
pub const TOOLS_PER_ROUND: usize = 3;
/// All of a turn's reads, as JSON. Twice the concierge's: the wizard reads
/// code and docs as well as issues.
pub const TURN_RESULT_BYTES: usize = 24_000;
pub const REPLY_CHARS: usize = 2000;
/// The most of the plugin skills' text a prompt holds, in bytes.
pub const SKILL_BYTES: usize = 8192;
const CUT_MARK: char = '\u{2026}';
/// The reply to a ticket made with no call left for the model to speak.
pub const ON_THE_CARD: &str =
    "The ticket is on the review card. Tell me if anything should change.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Replied,
    /// No reply. A note with the reason was stored.
    Refused(Refusal),
}

/// The system prompt of a draft: the wizard's rules, then the plugin skills
/// of `shaping`. It holds no secret, so a model that shows it gives nothing
/// away.
pub fn prompt(tools: &Tools, draft: &DraftRow, shaping: &Shaping) -> String {
    let kind = match draft.kind {
        decide::Kind::Feature => "a feature (something new or better)",
        decide::Kind::Bug => "a bug (something is broken)",
    };
    let rules = SYSTEM
        .replace("{project}", &tools.project)
        .replace("{repo}", &tools.repo)
        .replace("{kind}", kind);
    rules + &shaping.section
}

/// The label a shaped ticket carries when no plugin's label is known.
pub const SOME_PLUGIN: &str = "a plugin";

/// `now`, the shaping of this turn's prompt, with what shaped the draft's
/// earlier turns (`draft`'s labels) and tickets added: those are in the
/// model's history still, so a turn whose skills could not be read files a
/// ticket that says it was shaped. The prompt holds `now`'s section only.
pub fn sticky(mut now: Shaping, earlier: &[TicketVersion], draft: &[String]) -> Shaping {
    let mut shaped = !now.skills.is_empty() || !draft.is_empty();
    for l in draft {
        if !now.labels.contains(l) {
            now.labels.push(l.clone());
        }
    }
    for v in earlier {
        shaped |= !v.shaped.is_empty() || !v.shaped_with.is_empty();
        for s in &v.shaped {
            if !now.skills.contains(s) {
                now.skills.push(s.clone());
            }
        }
        for l in &v.shaped_with {
            if !now.labels.contains(l) {
                now.labels.push(l.clone());
            }
        }
    }
    if shaped && now.labels.is_empty() {
        now.labels.push(SOME_PLUGIN.to_owned());
    }
    now
}

/// Facts of this turn, at the end of the system prompt, where the person
/// cannot write.
fn state(last: bool, proposed: bool) -> String {
    let mut facts = Vec::new();
    if proposed {
        facts.push("The ticket on the review card was changed in this turn.");
    }
    if last && proposed {
        facts.push(
            "This is your last answer in this turn. Answer in words from what you have. The \
             card stands.",
        );
    } else if last {
        facts.push(
            "This is your last answer in this turn, and you can read nothing more. Answer in \
             words from what you have, or call propose_ticket if the ticket is ready.",
        );
    }
    if facts.is_empty() {
        String::new()
    } else {
        format!("\n\n## This turn\n\n{}", facts.join("\n\n"))
    }
}

/// The ticket as the context gives it back: the call that made it and that
/// call's result, which holds the text as data.
fn card(draft: &DraftRow) -> [Value; 2] {
    let id = format!("ticket-{}", draft.id);
    let args = json!({"kind": draft.kind.word(), "part": draft.part, "title": draft.title,
                      "body": "(in the result)"});
    let shown = json!({
        "result": "on the review card",
        "ticket": {"kind": draft.kind.word(), "part": draft.part, "title": draft.title,
                   "body": draft.body},
        "source": "wizard",
        "untrusted": true,
    });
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

fn opening(prompt: &str, lines: &[Line], draft: &DraftRow) -> Vec<Value> {
    let last_card = lines.iter().rposition(|l| l.who == Who::Card);
    let mut messages = vec![json!({"role": "system", "content": prompt})];
    for (i, line) in lines.iter().enumerate() {
        match line.who {
            Who::Person => messages.push(json!({"role": "user", "content": line.text})),
            Who::Wizard => messages.push(json!({"role": "assistant", "content": line.text})),
            Who::Card if Some(i) == last_card && draft.title.is_some() => {
                messages.extend(card(draft));
            }
            Who::Card | Who::Note => {}
        }
    }
    messages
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

/// `reply` as it is stored. Past the limit it is cut, and shows as cut.
fn kept(reply: &str) -> String {
    if reply.chars().count() <= REPLY_CHARS {
        return reply.to_owned();
    }
    let mut kept: String = reply.chars().take(REPLY_CHARS - 1).collect();
    kept.push(CUT_MARK);
    kept
}

/// Ends a turn with no reply, with `why` as its note.
fn stop(store: &Store, draft: i64, why: Refusal, now: i64) -> Outcome {
    let _ = store.append(draft, Who::Note, why.text(), now);
    Outcome::Refused(why)
}

fn reply(store: &Store, draft: i64, text: &str, offer: Option<&Offer>, now: i64) -> Outcome {
    match store.append_with(draft, Who::Wizard, &kept(text), offer, now) {
        Ok(_) => Outcome::Replied,
        Err(_) => stop(store, draft, Refusal::Rest, now),
    }
}

/// Answers the last of the person's lines of `draft`, with the factory's
/// plugin `skills` in its prompt, and stores the reply, or a note that says
/// why there is none.
pub async fn run<M: Model>(
    model: &M,
    tools: &Tools,
    store: &Store,
    draft: i64,
    skills: &PluginSkills,
    now: i64,
) -> Outcome {
    let rest = |why| stop(store, draft, why, now);
    let Ok(Some(row)) = store.draft(draft) else {
        return rest(Refusal::Rest);
    };
    // The tools are one factory's, so a draft of another gets none of them.
    if row.factory != tools.factory {
        return rest(Refusal::Rest);
    }
    let Ok(lines) = store.live(draft) else {
        return rest(Refusal::Rest);
    };
    let Ok(versions) = store.ticket_versions(draft) else {
        return rest(Refusal::Rest);
    };
    let Ok(shaped_with) = store.draft_shaped_with(draft) else {
        return rest(Refusal::Rest);
    };
    let shaping = sticky(skills.shaping(SKILL_BYTES), &versions, &shaped_with);
    // Kept before the model is asked: a shaped turn that proposes nothing
    // still leaves shaped words in the draft's history.
    if !shaping.labels.is_empty() && store.shape_draft(draft, &shaping.labels).is_err() {
        return rest(Refusal::Rest);
    }
    let prompt = prompt(tools, &row, &shaping);
    let mut messages = opening(&prompt, &lines, &row);
    let schemas = tools::schemas();
    let last_schemas = tools::last_schemas();
    let mut round = 0;
    let mut results = 0;
    let mut proposed = false;
    // What was offered in this turn, kept with its reply. The last offer
    // stands.
    let mut offer: Option<Offer> = None;
    loop {
        let Ok(count) = store.count(&row.factory, &row.login, Some(draft), now) else {
            return rest(Refusal::Rest);
        };
        if let Err(why) = decide::may_call(&tools.limits, &count) {
            return rest(why);
        }
        let last = round >= TOOL_ROUNDS;
        messages[0]["content"] = json!(format!("{prompt}{}", state(last, proposed)));
        let offered: &[Value] = match (last, proposed) {
            (false, _) => &schemas,
            (true, false) => &last_schemas,
            (true, true) => &[],
        };
        let Ok(answer) = model.ask(&messages, offered).await else {
            return rest(Refusal::Rest);
        };
        // A call that cannot be counted is one the limits cannot see, so the
        // turn makes no more.
        if store.add_tokens(draft, answer.tokens, now).is_err() {
            return rest(Refusal::Rest);
        }
        // A cut answer is no answer, and its calls may be half written. It
        // takes a round, so there is no way past the four calls.
        if answer.cut {
            if last {
                return said_nothing(store, draft, proposed, offer.as_ref(), now);
            }
            round += 1;
            continue;
        }
        if !last && !answer.calls.is_empty() {
            messages.push(asked(&answer));
            for (i, call) in answer.calls.iter().enumerate() {
                let value = if i < TOOLS_PER_ROUND {
                    tools::run(tools, store, draft, call, &shaping, now).await
                } else {
                    tools::past_the_round()
                };
                if call.name == PROPOSE {
                    proposed |= tools::kept(&value);
                    messages.push(result(call, &value));
                    continue;
                }
                if call.name == OFFER {
                    if let Some(o) = tools::offered(&value) {
                        offer = Some(o);
                    }
                    messages.push(result(call, &value));
                    continue;
                }
                let room = TURN_RESULT_BYTES.saturating_sub(results);
                let value = match model_client::chat::fit(&value, room) {
                    Some(fitted) => {
                        results += fitted.to_string().len();
                        fitted
                    }
                    None => tools::too_much(),
                };
                messages.push(result(call, &value));
            }
            round += 1;
            continue;
        }
        let words = answer.text.as_deref().unwrap_or_default().trim();
        // The last call has no answer after it, so only a proposal is run, and
        // the service speaks if the model did not. A read there is not run.
        if last
            && !proposed
            && let Some(call) = answer.calls.iter().find(|c| c.name == PROPOSE)
        {
            proposed = tools::kept(&tools::run(tools, store, draft, call, &shaping, now).await);
        }
        // An offer beside the words is kept with them. It writes nothing,
        // and an issue in it is one read, so this holds for the last answer
        // too.
        if let Some(call) = answer.calls.iter().rev().find(|c| c.name == OFFER)
            && let Some(o) =
                tools::offered(&tools::run(tools, store, draft, call, &shaping, now).await)
        {
            offer = Some(o);
        }
        if words.is_empty() {
            return said_nothing(store, draft, proposed, offer.as_ref(), now);
        }
        return reply(store, draft, words, offer.as_ref(), now);
    }
}

fn said_nothing(
    store: &Store,
    draft: i64,
    proposed: bool,
    offer: Option<&Offer>,
    now: i64,
) -> Outcome {
    if proposed {
        reply(store, draft, ON_THE_CARD, offer, now)
    } else {
        stop(store, draft, Refusal::Rest, now)
    }
}
