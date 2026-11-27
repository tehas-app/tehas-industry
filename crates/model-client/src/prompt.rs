//! One question, no tools: the model reads what it is given and answers with
//! text, so it has no token, repository or network. Millwright asks this
//! way. A schema, when given, constrains the answer.

use std::future::Future;

use serde_json::{Value, json};

use crate::{Error, Gateway};

/// A model's answer, and the tokens the question cost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub tokens: u64,
}

/// A model asked one question. The tests give a fake.
pub trait Prompt {
    /// The model's name, as the settings and the gateway name it.
    fn name(&self) -> &str;
    /// The model's answer to `ask`, constrained to `schema` when there is
    /// one. The schema-less question lives in [`Prompt::ask_text`]. An
    /// error is the gateway or the model not answering, in words that name
    /// neither the key nor what the server said.
    fn ask(&self, ask: &str, schema: Option<&Value>)
    -> impl Future<Output = Result<Reply, String>>;
    /// The model's answer to `ask` as free text, with no schema. It is a
    /// method of its own so a question that takes no schema does not ride
    /// the schema-typed seam. The default is `ask` with none.
    fn ask_text(&self, ask: &str) -> impl Future<Output = Result<Reply, String>> {
        self.ask(ask, None)
    }
}

impl Prompt for Gateway {
    fn name(&self) -> &str {
        self.model()
    }

    async fn ask(&self, ask: &str, schema: Option<&Value>) -> Result<Reply, String> {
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
        let bytes = self.post(&body).await.map_err(|e| match e {
            Error::Key => "the gateway key is not a header value".to_owned(),
            Error::Send(e) => format!("the gateway: {e}"),
            Error::Status(status) => format!("the gateway answered {status} for {model}"),
            Error::Timeout => format!("{model} gave no answer in {} s", self.timeout.as_secs()),
        })?;
        let bytes = bytes.ok_or("the gateway's answer is too long or broke off")?;
        let v: Value =
            serde_json::from_slice(&bytes).map_err(|_| "the gateway's answer is not JSON")?;
        let text = v["choices"][0]["message"]["content"]
            .as_str()
            .ok_or("the gateway's answer has no message")?
            .to_owned();
        // A server that reports no usage is counted at about four bytes a
        // token, so a day's limit still holds.
        let tokens = v["usage"]["total_tokens"]
            .as_u64()
            .unwrap_or(((ask.len() + text.len()) / 4) as u64);
        Ok(Reply { text, tokens })
    }

    /// `ask` with no schema, the one path this file sends: the body never
    /// carries a `response_format` key.
    async fn ask_text(&self, ask: &str) -> Result<Reply, String> {
        self.ask(ask, None).await
    }
}
