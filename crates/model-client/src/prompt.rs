//! One question, no tools: the model reads what it is given and answers with
//! text, so it has no token, repository or network. Millwright asks this
//! way. A schema, when given, constrains the answer.

use std::fmt;
use std::future::Future;
use std::time::Duration;

use serde_json::{Value, json};

use crate::Gateway;

/// A model's answer, and the tokens the question cost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub tokens: u64,
}

/// Why a question got no reply. The words name neither the key nor what the
/// server said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoReply {
    /// The key cannot be a header value, so nothing was sent.
    Key,
    /// The question could not be made or sent, or the answer did not begin.
    /// The words are hyper's.
    Unreached(String),
    /// The gateway answered with this status in the model's place.
    Refused { status: u16, model: String },
    /// No answer within the bound: the model may still be at it.
    TimedOut { model: String, after: Duration },
    /// An answer came and holds no reply that reads.
    Unread(&'static str),
}

impl fmt::Display for NoReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoReply::Key => f.write_str("the gateway key is not a header value"),
            NoReply::Unreached(why) => write!(f, "the gateway: {why}"),
            NoReply::Refused { status, model } => {
                write!(f, "the gateway answered {status} for {model}")
            }
            NoReply::TimedOut { model, after } => {
                write!(f, "{model} gave no answer in {} s", after.as_secs())
            }
            NoReply::Unread(why) => f.write_str(why),
        }
    }
}

/// A model asked one question. The tests give a fake.
pub trait Prompt {
    /// The model's name, as the settings and the gateway name it.
    fn name(&self) -> &str;
    /// The model's answer to `ask`, constrained to `schema` when there is
    /// one. The schema-less question lives in [`Prompt::ask_text`]. An
    /// error is the gateway or the model not answering.
    fn ask(
        &self,
        ask: &str,
        schema: Option<&Value>,
    ) -> impl Future<Output = Result<Reply, NoReply>>;
    /// The model's answer to `ask` as free text, with no schema. It is a
    /// method of its own so a question that takes no schema does not ride
    /// the schema-typed seam. The default is `ask` with none, and the
    /// gateway's request for it never carries a `response_format` key.
    fn ask_text(&self, ask: &str) -> impl Future<Output = Result<Reply, NoReply>> {
        self.ask(ask, None)
    }
}

impl Prompt for Gateway {
    fn name(&self) -> &str {
        self.model()
    }

    async fn ask(&self, ask: &str, schema: Option<&Value>) -> Result<Reply, NoReply> {
        let model = self.model();
        let mut body = json!({
            "model": model,
            "temperature": 0,
            "messages": [{"role": "user", "content": ask}],
        });
        if let Some(schema) = schema {
            body["response_format"] = json!({
                "type": "json_schema",
                "json_schema": {"name": "answer", "strict": true, "schema": schema},
            });
        }
        let bytes = self.post(&body).await?;
        let bytes = bytes.ok_or(NoReply::Unread(
            "the gateway's answer is too long or broke off",
        ))?;
        let v: Value = serde_json::from_slice(&bytes)
            .map_err(|_| NoReply::Unread("the gateway's answer is not JSON"))?;
        let text = v["choices"][0]["message"]["content"]
            .as_str()
            .ok_or(NoReply::Unread("the gateway's answer has no message"))?
            .to_owned();
        // A server that reports no usage is counted at about four bytes a
        // token, so a day's limit still holds.
        let tokens = v["usage"]["total_tokens"]
            .as_u64()
            .unwrap_or(((ask.len() + text.len()) / 4) as u64);
        Ok(Reply { text, tokens })
    }
}
