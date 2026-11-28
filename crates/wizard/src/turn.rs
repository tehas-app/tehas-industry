//! One message of the person, from the context to the stored reply: at most
//! three rounds of three tools, then one call more that may only propose.
//! The server took the message and
//! checked the limits before this.
//!
//! A round is planned purely, then applied: [`plan`] says what the ask
//! holds and what the model may call, reading nothing but what is handed
//! in, and [`apply`] makes that answer's writes, in order, and nothing
//! else. The tool results stay in this function, so what a file or an
//! issue says leaves the context when the turn ends. The model is given
//! the lines that stand: those an earlier answer's change superseded are
//! kept, not sent.

use factory_api::{PluginSkills, Shaping};
use model_client::{Answer, Call, Message, Model, Tool};
use serde_json::{Value, json};
use settings::WizardLimits;

use crate::decide::{self, Count, DraftRow, Refusal};
use crate::store::{Line, Offer, Store, TicketVersion, Who};
use crate::tools::{self, OFFER, PROPOSE, Tools};

const SYSTEM: &str = include_str!("system.md");
pub const TOOL_ROUNDS: usize = 3;
pub const TOOLS_PER_ROUND: usize = 3;
/// All of a turn's reads, as JSON: the wizard reads code and docs as well as
/// issues.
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
fn card(draft: &DraftRow) -> [Message; 2] {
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
        Message::Assistant {
            text: None,
            calls: vec![Call {
                id: id.clone(),
                name: PROPOSE.to_owned(),
                args,
            }],
        },
        Message::ToolResult {
            id,
            content: shown.to_string(),
        },
    ]
}

fn opening(prompt: &str, lines: &[Line], draft: &DraftRow) -> Vec<Message> {
    let last_card = lines.iter().rposition(|l| l.who == Who::Card);
    let mut messages = vec![Message::System(prompt.to_owned())];
    for (i, line) in lines.iter().enumerate() {
        match line.who {
            Who::Person => messages.push(Message::User(line.text.clone())),
            Who::Wizard => messages.push(Message::Assistant {
                text: Some(line.text.clone()),
                calls: Vec::new(),
            }),
            Who::Card if Some(i) == last_card && draft.title.is_some() => {
                messages.extend(card(draft));
            }
            Who::Card | Who::Note => {}
        }
    }
    messages
}

/// The assistant message that holds an answer's calls, given back as the
/// model's own turn.
fn asked(answer: &Answer) -> Message {
    Message::Assistant {
        text: answer.text.clone(),
        calls: answer.calls.clone(),
    }
}

fn result(call: &Call, value: &Value) -> Message {
    Message::ToolResult {
        id: call.id.clone(),
        content: value.to_string(),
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

/// What a turn carries between its rounds, in this file's own terms. The
/// round counts the model calls; `kept` holds what every answer so far
/// added to the ledger, and the fold reads it as the ledger read would.
#[derive(Default)]
struct Turn {
    /// The model calls made: the last round is the one at `TOOL_ROUNDS`.
    round: usize,
    /// Bytes of read results kept in the turn's total.
    results: usize,
    /// Whether the card holds a ticket this turn proposed.
    proposed: bool,
    /// What was offered in this turn, kept with its reply. The last offer
    /// stands.
    offer: Option<Offer>,
    /// The tokens each answer of the turn added to the draft and to the
    /// factory's day, in the order they came.
    kept: Vec<u64>,
}

/// The ledger as the head of a round reads it, with the turn's own answers
/// folded in: only tokens grow during a turn, and only by what each
/// answer's `add_tokens` kept, on the draft and on the factory's day. The
/// fold stands for the store read at the head of a round (R3): the
/// numbers come in, no store is opened.
fn folded(base: &Count, kept: &[u64]) -> Count {
    let mut c = *base;
    for t in kept {
        c.draft_tokens = c.draft_tokens.saturating_add(*t);
        c.factory_tokens = c.factory_tokens.saturating_add(*t);
    }
    c
}

/// What the round's ask holds: the system prompt with the turn's facts,
/// the calls the model may make, and whether the round is the last. Built
/// by [`plan`] alone.
struct Plan<'a> {
    system: String,
    offered: &'a [Tool],
    last: bool,
}

/// The round planned, purely: no store, no clock, no network (R3).
/// `count` is the ledger as the fold says it stands; the round that may
/// not ask again is the limit's `Err`, named before the model is asked.
fn plan<'a>(
    limits: &WizardLimits,
    count: &Count,
    prompt: &str,
    turn: &Turn,
    schemas: &'a [Tool],
    last_schemas: &'a [Tool],
) -> Result<Plan<'a>, Refusal> {
    decide::may_call(limits, count)?;
    let last = turn.round >= TOOL_ROUNDS;
    let system = format!("{prompt}{}", state(last, turn.proposed));
    let offered: &[Tool] = match (last, turn.proposed) {
        (false, _) => schemas,
        (true, false) => last_schemas,
        (true, true) => &[],
    };
    Ok(Plan {
        system,
        offered,
        last,
    })
}

/// What an apply step left for the turn: the round is over and the turn
/// asks again, or the turn is over with its outcome.
enum Step {
    Again,
    Done(Outcome),
}

/// What an apply step writes through: the edge of this turn, as the turn
/// read it once at its head.
#[derive(Clone, Copy)]
struct Edge<'a> {
    tools: &'a Tools,
    store: &'a Store,
    draft: i64,
    now: i64,
    shaping: &'a Shaping,
}

/// The writes one answer brings, in the order the turn makes them: its
/// tokens, then its tool results, then the stop or the reply. Nothing is
/// decided here: [`plan`] said what the ask held and whether the round is
/// the last; this only does it, once, in this order.
async fn apply(
    edge: &Edge<'_>,
    last: bool,
    answer: &Answer,
    messages: &mut Vec<Message>,
    turn: &mut Turn,
) -> Step {
    let Edge {
        tools,
        store,
        draft,
        now,
        shaping,
    } = *edge;
    let rest = |why| Step::Done(stop(store, draft, why, now));
    // A call that cannot be counted is one the limits cannot see, so the
    // turn makes no more.
    if store.add_tokens(draft, answer.tokens, now).is_err() {
        return rest(Refusal::Rest);
    }
    turn.kept.push(answer.tokens);
    // A cut answer is no answer, and its calls may be half written. It
    // takes a round, so there is no way past the four calls.
    if answer.cut {
        if last {
            return Step::Done(said_nothing(
                store,
                draft,
                turn.proposed,
                turn.offer.as_ref(),
                now,
            ));
        }
        turn.round += 1;
        return Step::Again;
    }
    if !last && !answer.calls.is_empty() {
        messages.push(asked(answer));
        for (i, call) in answer.calls.iter().enumerate() {
            let value = if i < TOOLS_PER_ROUND {
                tools::run(tools, store, draft, call, shaping, now).await
            } else {
                tools::past_the_round()
            };
            if call.name == PROPOSE {
                turn.proposed |= tools::kept(&value);
                messages.push(result(call, &value));
                continue;
            }
            if call.name == OFFER {
                if let Some(o) = tools::offered(&value) {
                    turn.offer = Some(o);
                }
                messages.push(result(call, &value));
                continue;
            }
            let room = TURN_RESULT_BYTES.saturating_sub(turn.results);
            let value = match model_client::chat::fit(&value, room) {
                Some(fitted) => {
                    turn.results += fitted.to_string().len();
                    fitted
                }
                None => tools::too_much(),
            };
            messages.push(result(call, &value));
        }
        turn.round += 1;
        return Step::Again;
    }
    let words = answer.text.as_deref().unwrap_or_default().trim();
    // The last call has no answer after it, so only a proposal is run, and
    // the service speaks if the model did not. A read there is not run.
    if last
        && !turn.proposed
        && let Some(call) = answer.calls.iter().find(|c| c.name == PROPOSE)
    {
        turn.proposed = tools::kept(&tools::run(tools, store, draft, call, shaping, now).await);
    }
    // An offer beside the words is kept with them. It writes nothing,
    // and an issue in it is one read, so this holds for the last answer
    // too.
    if let Some(call) = answer.calls.iter().rev().find(|c| c.name == OFFER)
        && let Some(o) = tools::offered(&tools::run(tools, store, draft, call, shaping, now).await)
    {
        turn.offer = Some(o);
    }
    if words.is_empty() {
        return Step::Done(said_nothing(
            store,
            draft,
            turn.proposed,
            turn.offer.as_ref(),
            now,
        ));
    }
    Step::Done(reply(store, draft, words, turn.offer.as_ref(), now))
}

/// Answers the last of the person's lines of `draft`, with the factory's
/// plugin `skills` in its prompt, and stores the reply, or a note that says
/// why there is none. Each round is planned purely, then applied: the
/// reads are this function's, at the edge; the ledger is read once, and
/// every round after reads the fold of what the turn itself kept.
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
    // The ledger read, at the edge and once: only tokens grow during a
    // turn, and only by what the turn's own `add_tokens` kept, so each
    // round reads the fold of these figures and of `turn.kept`.
    let Ok(count) = store.count(&row.factory, &row.login, Some(draft), now) else {
        return rest(Refusal::Rest);
    };
    let edge = Edge {
        tools,
        store,
        draft,
        now,
        shaping: &shaping,
    };
    let mut turn = Turn::default();
    loop {
        let planned = plan(
            &tools.limits,
            &folded(&count, &turn.kept),
            &prompt,
            &turn,
            &schemas,
            &last_schemas,
        );
        let Plan {
            system,
            offered,
            last,
        } = match planned {
            Ok(plan) => plan,
            Err(why) => return rest(why),
        };
        messages[0] = Message::System(system);
        let Ok(answer) = model.ask(&messages, offered).await else {
            return rest(Refusal::Rest);
        };
        match apply(&edge, last, &answer, &mut messages, &mut turn).await {
            Step::Again => {}
            Step::Done(out) => return out,
        }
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
