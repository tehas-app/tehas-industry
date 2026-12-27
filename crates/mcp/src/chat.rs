//! A sender's client of the chat (the workshop): post a message to one factory's
//! session and read the answer to it (spec `docs/specs/2026-11-01-chat-messages.md`,
//! "The route" and "The answer"). The key is the sender's own, sent as a
//! bearer header and never printed.

use std::fmt;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request, Uri};
use hyper_util::client::legacy::Client as HttpClient;
use serde_json::{Value, json};

use super::{Bounded, TIMEOUT, connect_of, http_client, system_lookup};

/// The longest text the chat takes from a sender (the workshop's `MESSAGE_MAX`).
pub const TEXT_MAX: usize = 8 << 10;
/// How the chat refuses a message with no text, in every release since 2.1.
const NO_TEXT: &str = "the message has no text";
/// An answer is a reply of one turn; far past this it is not one.
const ANSWER_MAX: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatError {
    /// 401 or 403: the key is not one the chat knows, or it may not message
    /// this factory. Asking again does not change that.
    Refused(u16),
    /// 404 on the answer: no message of this sender has that id, or the chat
    /// has no such factory.
    NotFound,
    /// No connection to the chat was made, so it did not take the request.
    NoConnection(String),
    /// The chat did not take the request, and that is certain: it refused in
    /// its own words.
    NotTaken(String),
    /// The chat is of a release that reads no keys, and it did not take the
    /// message.
    NoKeys,
    /// The chat did not answer, or answered something else. A message that
    /// was posted may have been taken. The words say what came.
    Failed(String),
}

impl fmt::Display for ChatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChatError::Refused(status) => write!(f, "the chat refused the key: {status}"),
            ChatError::NotFound => f.write_str("the chat has no such message of this sender"),
            ChatError::NoKeys => f.write_str("the chat reads no keys of messages"),
            ChatError::NoConnection(why) | ChatError::NotTaken(why) | ChatError::Failed(why) => {
                f.write_str(why)
            }
        }
    }
}

impl std::error::Error for ChatError {}

/// What `GET /api/<factory>/messages/<id>` said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Waiting,
    Answered(String),
    /// No answer comes any more, and why, as the chat said it.
    NotAnswered(String),
}

pub struct Chat {
    http: HttpClient<Bounded, Full<Bytes>>,
    /// The chat's address with no trailing `/`.
    base: String,
    auth: HeaderValue,
}

// The key is left out, so a log line of a client never holds it (rule 5).
impl fmt::Debug for Chat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Chat")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl Chat {
    /// A client of the chat at `url` (https, or plain http to a local
    /// address; no query) with the sender's key `key`.
    pub fn new(url: &str, key: String) -> Result<Chat, String> {
        let uri: Uri = url
            .parse()
            .map_err(|_| format!("the chat URL is not a URL: {url}"))?;
        match uri.scheme_str() {
            Some("http" | "https") => {}
            _ => return Err(format!("the chat URL is not http or https: {url}")),
        }
        if uri.host().is_none_or(str::is_empty) {
            return Err(format!("the chat URL has no host: {url}"));
        }
        if uri.query().is_some() {
            return Err(format!("the chat URL has a query: {url}"));
        }
        if let Some(p) = net::safe_hosts::problem(url, net::safe_hosts::Names::AtConnect) {
            return Err(format!("the chat URL: {p}"));
        }
        if key.is_empty() {
            return Err("the chat key is empty".into());
        }
        let mut auth = HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| "the chat key is not a header value".to_owned())?;
        auth.set_sensitive(true);
        Ok(Chat {
            http: http_client(system_lookup()),
            base: url.trim_end_matches('/').to_owned(),
            auth,
        })
    }

    /// Posts `text` to the session of `factory`. Gives the message's id. After
    /// [`ChatError::Failed`] nobody can tell whether the message arrived.
    pub async fn send(&self, factory: &str, text: &str) -> Result<u64, ChatError> {
        self.post(factory, json!({"text": text}).to_string()).await
    }

    /// [`Chat::send`] under `key`: posted again, the message is in the chat
    /// once, and its id is the first one's. A chat that reads no keys takes
    /// nothing: [`ChatError::NoKeys`].
    pub async fn send_once(&self, factory: &str, key: &str, text: &str) -> Result<u64, ChatError> {
        let body = json!({"key": key, "message": text}).to_string();
        self.post(factory, body).await
    }

    async fn post(&self, factory: &str, body: String) -> Result<u64, ChatError> {
        let path = format!("/api/{factory}/messages");
        let (status, answer) = self.request(Method::POST, &path, Some(body)).await?;
        if status != 202 {
            return Err(self.failure("posting the message", status, &answer));
        }
        id_of(&answer)
            .ok_or_else(|| ChatError::Failed("posting the message: the answer has no id".into()))
    }

    /// The state of the message `id` to `factory`.
    pub async fn answer(&self, factory: &str, id: u64) -> Result<Answer, ChatError> {
        let path = format!("/api/{factory}/messages/{id}");
        let (status, answer) = self.request(Method::GET, &path, None).await?;
        match status {
            200 => answer_of(&answer)
                .map_err(|why| ChatError::Failed(format!("reading the answer: {why}"))),
            404 => Err(ChatError::NotFound),
            _ => Err(self.failure("reading the answer", status, &answer)),
        }
    }

    fn failure(&self, what: &str, status: u16, answer: &Value) -> ChatError {
        if matches!(status, 401 | 403) {
            return ChatError::Refused(status);
        }
        // What a chat that knows `text` alone says of a message with a key.
        if status == 400 && answer["title"] == NO_TEXT {
            return ChatError::NoKeys;
        }
        // A refusal's sentence is its `title` (#2093), said there alone
        // (#2187).
        match answer["title"].as_str() {
            Some(why) => {
                let said = format!("{what}: the chat answered {status}: {why}");
                // Below 500 the chat refused. Above, it failed or a proxy
                // answers for it, which says nothing of the message.
                if (400..500).contains(&status) {
                    ChatError::NotTaken(said)
                } else {
                    ChatError::Failed(said)
                }
            }
            None => ChatError::Failed(format!("{what}: the chat answered {status}")),
        }
    }

    /// One request under `TIMEOUT`, its answer read as JSON. An answer that
    /// is not JSON reads as `null`, so the status still says what happened.
    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<String>,
    ) -> Result<(u16, Value), ChatError> {
        let uri: Uri = format!("{}{path}", self.base)
            .parse()
            .map_err(|_| ChatError::NotTaken(format!("not a URL: {}{path}", self.base)))?;
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::ACCEPT, "application/json")
            .header(header::AUTHORIZATION, self.auth.clone());
        if body.is_some() {
            req = req.header(header::CONTENT_TYPE, "application/json");
        }
        let req = req
            .body(Full::new(Bytes::from(body.unwrap_or_default())))
            .map_err(|e| ChatError::NotTaken(e.to_string()))?;
        let (status, bytes) = tokio::time::timeout(TIMEOUT, async {
            let res = self.http.request(req).await.map_err(|e| {
                if e.is_connect() {
                    ChatError::NoConnection(connect_of(&e))
                } else {
                    ChatError::Failed(format!("the chat: {e}"))
                }
            })?;
            let status = res.status().as_u16();
            let bytes = Limited::new(res.into_body(), ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| ChatError::Failed("the answer is too long or broke off".into()))?
                .to_bytes();
            Ok::<_, ChatError>((status, bytes))
        })
        .await
        .map_err(|_| {
            ChatError::Failed(format!(
                "the chat gave no answer in {} seconds",
                TIMEOUT.as_secs()
            ))
        })??;
        Ok((
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        ))
    }
}

/// A key for one message that no other message has: 128 random bits.
pub fn new_key() -> Result<String, String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bits = [0u8; 16];
    SystemRandom::new()
        .fill(&mut bits)
        .map_err(|_| "the system gives no random numbers".to_owned())?;
    Ok(bits.iter().map(|b| format!("{b:02x}")).collect())
}

/// The id of a posted message, `{"id": 412}`.
pub fn id_of(answer: &Value) -> Option<u64> {
    answer["id"].as_u64()
}

/// The most characters read of why a message was not answered.
const WHY_MAX: usize = 200;

/// `why` as one short line for a terminal.
fn short(why: &str) -> String {
    let shown = why.chars().filter(|c| !c.is_control());
    shown.take(WHY_MAX).collect()
}

/// The state of a message, `{"state": "waiting"}`,
/// `{"state": "answered", "answer": "..."}` or `{"state": "not-answered",
/// "why": "..."}`. Any other state is one with no answer too. An answered state with no text
/// is not taken as an empty answer: `NOTHING_NEW` is `""`, said so.
pub fn answer_of(answer: &Value) -> Result<Answer, String> {
    match answer["state"].as_str() {
        Some("waiting") => Ok(Answer::Waiting),
        Some("answered") => answer["answer"]
            .as_str()
            .map(|a| Answer::Answered(a.to_owned()))
            .ok_or_else(|| "answered, but with no answer".to_owned()),
        Some("not-answered") => answer["why"]
            .as_str()
            .map(|why| Answer::NotAnswered(short(why)))
            .ok_or_else(|| "not answered, but with no word why".to_owned()),
        Some(other) => Ok(Answer::NotAnswered(short(other))),
        None => Err("the answer has no state".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_is_read_as_the_chat_writes_it() {
        assert_eq!(answer_of(&json!({"state": "waiting"})), Ok(Answer::Waiting));
        assert_eq!(
            answer_of(&json!({"state": "answered", "answer": ""})),
            Ok(Answer::Answered(String::new()))
        );
        assert!(answer_of(&json!({"state": "answered"})).is_err());
        assert_eq!(
            answer_of(&json!({"state": "not-answered", "why": "it stopped\u{1b}[2J"})),
            Ok(Answer::NotAnswered("it stopped[2J".into()))
        );
        assert!(answer_of(&json!({"state": "not-answered"})).is_err());
        // A state of a later release is no answer, and is not waited on.
        assert_eq!(
            answer_of(&json!({"state": "lost"})),
            Ok(Answer::NotAnswered("lost".into()))
        );
        assert!(answer_of(&Value::Null).is_err());
    }

    #[test]
    fn a_chat_url_is_checked_before_a_request() {
        assert!(Chat::new("ftp://chat.example", "k".into()).is_err());
        assert!(Chat::new("http://chat.example/?a=b", "k".into()).is_err());
        assert!(Chat::new("http://chat.example", String::new()).is_err());
        assert!(Chat::new("http://chat.example/", "k".into()).is_ok());
    }

    #[test]
    fn a_refusal_is_said_in_its_title() {
        let chat = Chat::new("http://chat.example", "k".into()).unwrap();
        let said = |body: Value| chat.failure("posting the message", 409, &body).to_string();
        assert_eq!(
            said(json!({"title": "Wait.", "status": 409})),
            "posting the message: the chat answered 409: Wait."
        );
        assert_eq!(
            said(json!({"title": "Wait.", "error": "Older."})),
            "posting the message: the chat answered 409: Wait."
        );
        // An `error` is never read: a refusal says its sentence in its
        // title alone (#2187).
        assert_eq!(
            said(json!({"error": "Older."})),
            "posting the message: the chat answered 409"
        );
        assert_eq!(
            said(Value::Null),
            "posting the message: the chat answered 409"
        );
    }

    #[test]
    fn the_key_is_not_in_a_debug_line() {
        let chat = Chat::new("http://chat.example", "secret-key".into()).unwrap();
        assert!(!format!("{chat:?}").contains("secret-key"));
    }
}
