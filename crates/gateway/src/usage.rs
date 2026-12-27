//! Reading token counts: from a request on its way out, a JSON answer and a
//! stream of server-sent events. Pure; the proxy feeds it bytes.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Tokens as the model server reported them in `usage`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    /// Cached input tokens, when the server says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached: Option<u64>,
}

/// The `usage` of an answer or a chunk, when it has one that reads.
pub fn usage_of(v: &Value) -> Option<Usage> {
    let u = v.get("usage")?;
    Some(Usage {
        input: u.get("prompt_tokens")?.as_u64()?,
        output: u.get("completion_tokens")?.as_u64()?,
        cached: u
            .pointer("/prompt_tokens_details/cached_tokens")
            .and_then(Value::as_u64),
    })
}

/// A request body as the gateway forwards it.
#[derive(Debug, PartialEq, Eq)]
pub struct Prepared {
    pub model: Option<String>,
    pub stream: bool,
    /// The body to send instead, when the gateway asked for usage.
    pub body: Option<Vec<u8>>,
    /// The gateway asked for usage, so the usage chunk is its own and is
    /// not passed to the caller.
    pub strip_usage: bool,
    /// A JSON object that asks for no stream: its answer comes whole.
    pub(crate) whole: bool,
}

/// Read a request body. A stream that does not ask for usage is made to,
/// keeping the order of the fields it has. Anything that is not a JSON
/// object goes as it is.
pub fn prepare(body: &[u8]) -> Prepared {
    let Ok(Value::Object(mut obj)) = serde_json::from_slice::<Value>(body) else {
        return Prepared {
            model: None,
            stream: false,
            body: None,
            strip_usage: false,
            whole: false,
        };
    };
    let model = obj.get("model").and_then(Value::as_str).map(str::to_owned);
    let stream = obj.get("stream") == Some(&Value::Bool(true));
    let asked = obj
        .get("stream_options")
        .and_then(|o| o.get("include_usage"))
        == Some(&Value::Bool(true));
    if !stream || asked {
        return Prepared {
            model,
            stream,
            body: None,
            strip_usage: false,
            whole: !stream,
        };
    }
    let options = obj
        .entry("stream_options")
        .or_insert_with(|| Value::Object(Map::new()));
    if !options.is_object() {
        *options = Value::Object(Map::new());
    }
    options
        .as_object_mut()
        .expect("an object")
        .insert("include_usage".into(), Value::Bool(true));
    Prepared {
        model,
        stream,
        body: Some(serde_json::to_vec(&Value::Object(obj)).expect("JSON serializes")),
        strip_usage: true,
        whole: false,
    }
}

/// How much an unfinished event may hold the buffer before the answer
/// stops being metered: one event of a model stream is a small JSON
/// chunk, so this is well past any honest one and the gateway's memory is
/// shared by all pools. The JSON answer path is capped by `USAGE_READ_MAX`.
pub const EVENT_READ_MAX: usize = 1 << 20;

/// Splits a stream of server-sent events into pieces: whole events, each
/// with the blank line that ends it, byte for byte. An unfinished event
/// past `EVENT_READ_MAX` ends the metering: it is flushed out as the one
/// `Piece::Flushed` of that call, and every later byte passes through
/// untouched.
#[derive(Debug, Default)]
pub struct Events {
    buf: Vec<u8>,
    /// Where the next scan for a boundary starts: the bytes before it were
    /// searched once and hold no boundary, bar the up-to-three bytes a
    /// boundary can straddle across the last scan and the new bytes.
    scan: usize,
    /// The unfinished event passed `EVENT_READ_MAX`.
    too_big: bool,
}

/// What `Events::push_pieces` returns: a whole event with the blank line
/// that ends it, or the bytes flushed out when the unfinished event passed
/// `EVENT_READ_MAX`. Only the flush escapes the reading and the strip.
pub(crate) enum Piece {
    Whole(Vec<u8>),
    Flushed(Vec<u8>),
}

impl Events {
    /// The pieces a chunk makes, each saying whether it is a whole event
    /// or the flush of the unfinished event. The flush is the last piece
    /// of the call that crosses the bound.
    pub(crate) fn push_pieces(&mut self, chunk: &[u8]) -> Vec<Piece> {
        if self.too_big {
            return if chunk.is_empty() {
                Vec::new()
            } else {
                vec![Piece::Flushed(chunk.to_vec())]
            };
        }
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(end) = event_end(&self.buf, self.scan) {
            let rest = self.buf.split_off(end);
            out.push(Piece::Whole(std::mem::replace(&mut self.buf, rest)));
            self.scan = 0;
        }
        if self.buf.len() > EVENT_READ_MAX {
            self.too_big = true;
            self.scan = 0;
            out.push(Piece::Flushed(std::mem::take(&mut self.buf)));
            return out;
        }
        self.scan = self.buf.len().saturating_sub(3);
        out
    }

    /// `push_pieces`, with each piece as its bytes.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        self.push_pieces(chunk)
            .into_iter()
            .map(|p| match p {
                Piece::Whole(b) | Piece::Flushed(b) => b,
            })
            .collect()
    }

    /// Whether an unfinished event passed `EVENT_READ_MAX`: nothing after
    /// it is read for usage.
    pub(crate) fn too_big(&self) -> bool {
        self.too_big
    }

    /// What is left: an event the stream did not finish.
    pub fn rest(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buf)
    }
}

/// Where the first event ends after `from`: after "\n\n" or "\r\n\r\n".
fn event_end(buf: &[u8], from: usize) -> Option<usize> {
    let from = from.min(buf.len());
    let tail = &buf[from..];
    let lf = tail
        .windows(2)
        .position(|w| w == b"\n\n")
        .map(|i| from + i + 2);
    let crlf = tail
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| from + i + 4);
    match (lf, crlf) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The JSON in an event's `data:` lines, or none (`[DONE]`, a comment).
pub fn event_json(event: &[u8]) -> Option<Value> {
    let text = std::str::from_utf8(event).ok()?;
    let data: Vec<&str> = text
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .map(|d| d.strip_prefix(' ').unwrap_or(d))
        .collect();
    if data.is_empty() {
        return None;
    }
    serde_json::from_str(&data.join("\n")).ok()
}

/// A chunk that carries only usage: no choices left in it.
pub fn is_usage_only(v: &Value) -> bool {
    usage_of(v).is_some()
        && v.get("choices")
            .is_none_or(|c| c.as_array().is_some_and(Vec::is_empty))
}
