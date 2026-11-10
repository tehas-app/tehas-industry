//! A chat with tools: one chat completion, not streaming. The concierge, the
//! wizard and the workshop's assistant ask this way.
//!
//! What comes back is data. It is read for its text, the names and arguments
//! of its tool calls and a count, each kept to a small size, and nothing in it
//! decides anything here. A failure carries no words, so a server's text has
//! no way to a visitor or to the model.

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub args: Value,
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
        messages: &[Value],
        tools: &[Value],
    ) -> impl Future<Output = Result<Answer, Failure>> + Send;
}

impl Model for Gateway {
    async fn ask(&self, messages: &[Value], tools: &[Value]) -> Result<Answer, Failure> {
        let mut body = json!({
            "model": self.model(),
            "stream": false,
            "max_tokens": MAX_TOKENS,
            "temperature": TEMPERATURE,
            "messages": messages,
        });
        if !tools.is_empty() {
            body["tools"] = json!(tools);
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
