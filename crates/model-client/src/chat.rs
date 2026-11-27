//! A chat with tools: one chat completion, not streaming. The wizard and the
//! workshop's assistant ask this way.
//!
//! A caller gives [`Message`]s and [`Tool`]s in industry's terms: the words
//! of the chat-completions wire, the roles and the call fields, are written
//! here and in the gateway, the relay of the same wire, and nowhere else.
//!
//! What comes back is data. It is read for its text, the names and arguments
//! of its tool calls and a count, each kept to a small size, and nothing in it
//! decides anything here. A failure carries no words, so a server's text has
//! no way to a visitor or to the model.
//!
//! A tool's result goes back to the model within the turn's room, cut by
//! [`fit`] when it is longer.

use std::future::Future;

use serde_json::{Value, json};

use crate::{Error, Gateway};

/// What an answer without a usage figure counts as: a count that cannot be
/// read is never zero.
pub const USAGE_MISSING: u64 = 4000;
/// Room for the longest draft and the thinking before it. This model spends
/// up to 1.3 tokens of its answer per character of a body, thinking included
/// (spec, "What abuse costs").
const MAX_TOKENS: u32 = 3000;
const TEMPERATURE: f64 = 0.2;
/// Of the calls in one answer, how many are looked at. Each one kept is sent
/// back with a result, so this holds the next request small. Those past it
/// are as if never written. It leaves room above `TOOLS_PER_ROUND` for the
/// short error a call past that limit gets.
pub const CALLS_KEPT: usize = 16;
/// A title and a body at their limits, written out as JSON escapes. Longer
/// arguments cannot be good ones, so they are not sent back to the model.
const ARGUMENT_BYTES: usize = 32 << 10;
const NAME_BYTES: usize = 64;
const ID_BYTES: usize = 64;
/// The least room a tool's result is cut to. Less than this holds no words
/// worth their tokens.
pub const READ_MIN_BYTES: usize = 1_000;
const CUT_WORDS: &str = "this was cut to fit: a long text that ends in \u{2026} goes on past that. Say so if it matters";
const CUT_MARK: char = '\u{2026}';

/// One call the model asked for. `args` is still an untyped document: the
/// turn's `match` on `name` reads it by hand. Typing it is the next slice's
/// debt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub args: Value,
}

/// One part of a person's message. Only one image shape exists: a data URL,
/// as the gateway's upstreams take it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    ImageUrl(String),
}

/// One message of a chat, in industry's terms. Only this module's [`wire`]
/// writes it onto the chat-completions wire; a caller builds none of that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    System(String),
    User(String),
    /// A person's message of parts, for a model that reads images.
    UserContent(Vec<Part>),
    /// The model's own words and its calls. `text` is `None` when the answer
    /// was only calls.
    Assistant {
        text: Option<String>,
        calls: Vec<Call>,
    },
    /// The result of the call with this `id`, given back to the model.
    ToolResult {
        id: String,
        content: String,
    },
}

/// One tool the model may call, in industry's terms. `parameters` is the
/// JSON Schema of its arguments; the adapter alone writes it onto the wire,
/// beside the name and description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    pub name: String,
    pub description: String,
    parameters: Value,
}

impl Tool {
    pub fn new(name: &str, description: &str, parameters: Value) -> Tool {
        Tool {
            name: name.to_owned(),
            description: description.to_owned(),
            parameters,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub text: Option<String>,
    pub calls: Vec<Call>,
    pub tokens: u64,
    /// The model did not finish. Its text can be its reasoning, stopped in
    /// the middle, and its last call can be half written.
    pub cut: bool,
}

/// Why there is no answer. Only that: never a server's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Busy,
    Other,
}

pub trait Model: Send + Sync {
    fn ask(
        &self,
        messages: &[Message],
        tools: &[Tool],
    ) -> impl Future<Output = Result<Answer, Failure>> + Send;
}

/// `message` on the chat-completions wire. This and [`wire_tool`] are the
/// only places in industry that name the roles and the call fields of that
/// wire: the gateway relays it and reads its usage, and no caller builds it.
fn wire(message: &Message) -> Value {
    match message {
        Message::System(text) => json!({"role": "system", "content": text}),
        Message::User(text) => json!({"role": "user", "content": text}),
        Message::UserContent(parts) => json!({
            "role": "user",
            "content": parts
                .iter()
                .map(|p| match p {
                    Part::Text(text) => json!({"type": "text", "text": text}),
                    Part::ImageUrl(url) => {
                        json!({"type": "image_url", "image_url": {"url": url}})
                    }
                })
                .collect::<Vec<Value>>(),
        }),
        Message::Assistant { text, calls } => {
            let mut message = json!({"role": "assistant", "content": text});
            if !calls.is_empty() {
                message["tool_calls"] = json!(
                    calls
                        .iter()
                        .map(|c| {
                            json!({
                                "id": c.id,
                                "type": "function",
                                "function": {
                                    "name": c.name,
                                    "arguments": c.args.to_string(),
                                },
                            })
                        })
                        .collect::<Vec<Value>>()
                );
            }
            message
        }
        Message::ToolResult { id, content } => {
            json!({"role": "tool", "tool_call_id": id, "content": content})
        }
    }
}

/// `tool` on the chat-completions wire, with its JSON Schema given as the
/// caller wrote it.
fn wire_tool(tool: &Tool) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.parameters,
        },
    })
}

impl Model for Gateway {
    async fn ask(&self, messages: &[Message], tools: &[Tool]) -> Result<Answer, Failure> {
        let mut body = json!({
            "model": self.model(),
            "stream": false,
            "max_tokens": MAX_TOKENS,
            "temperature": TEMPERATURE,
            "messages": messages.iter().map(wire).collect::<Vec<Value>>(),
        });
        if !tools.is_empty() {
            body["tools"] = json!(tools.iter().map(wire_tool).collect::<Vec<Value>>());
        }
        let bytes = match self.post(&body).await {
            Ok(bytes) => bytes,
            Err(Error::Status(429 | 503)) => return Err(Failure::Busy),
            Err(_) => return Err(Failure::Other),
        };
        // A 200 means the model ran, so an answer that cannot be read is an
        // answer with nothing in it, and it still costs what a missing count
        // costs. Reading it as a failure would make it free.
        Ok(read(&bytes.unwrap_or_default()))
    }
}

fn read(bytes: &[u8]) -> Answer {
    let v: Value = serde_json::from_slice(bytes).unwrap_or(Value::Null);
    let choice = &v["choices"][0];
    let message = &choice["message"];
    let calls: Vec<Call> = message["tool_calls"]
        .as_array()
        .into_iter()
        .flatten()
        .take(CALLS_KEPT)
        .enumerate()
        .map(|(i, c)| call(i, c))
        .collect();
    let text = message["content"].as_str().map(str::to_owned);
    let whole = matches!(
        choice["finish_reason"].as_str(),
        Some("stop" | "tool_calls")
    );
    Answer {
        cut: !whole && (text.is_some() || !calls.is_empty()),
        text,
        calls,
        tokens: tokens(&v["usage"]),
    }
}

/// A count that cannot be read is never zero, and neither is one that says
/// zero: nothing is free.
fn tokens(usage: &Value) -> u64 {
    usage["total_tokens"]
        .as_u64()
        .filter(|t| *t > 0)
        .unwrap_or(USAGE_MISSING)
}

/// A call as far as it can be read. One that cannot be read at all stays, with
/// no name: it gets an error result, and the model can try again.
fn call(i: usize, c: &Value) -> Call {
    let f = &c["function"];
    let name = f["name"].as_str().filter(|n| n.len() <= NAME_BYTES);
    let id = c["id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= ID_BYTES);
    Call {
        id: id.map_or_else(|| format!("call-{i}"), str::to_owned),
        name: name.unwrap_or_default().to_owned(),
        args: arguments(&f["arguments"]),
    }
}

/// The arguments as an object. The API gives a string of JSON. Anything that
/// is not an object, or is too long to be good, is no arguments, which a tool
/// that needs some answers with an error.
fn arguments(raw: &Value) -> Value {
    let parsed = match raw {
        Value::String(s) if s.len() <= ARGUMENT_BYTES => {
            serde_json::from_str(s).unwrap_or(Value::Null)
        }
        Value::Object(_) if raw.to_string().len() <= ARGUMENT_BYTES => raw.clone(),
        _ => Value::Null,
    };
    if parsed.is_object() {
        parsed
    } else {
        json!({})
    }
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
