//! The adapter's recorded replays: a `Recorder` that keeps each request a
//! site sends and GitHub's answer, scrubbed of every credential, and a
//! `Player` that answers the same requests from the recording with nothing
//! sent. The laws run over replays of the fixture project, so every answer
//! is fixed (tehas-ports' `laws`).
//!
//! A recording is made live, once per question, against the fixture
//! project, and committed scrubbed: hand-made GitHub answers hide the
//! errors of a query (tehas's adapter lane). No test calls GitHub.
//!
//! A hook is what a fixture does that no port does: `Push`, a push to the
//! project, and `Leave`, putting the fixture back as it was. A recording
//! marks where each ran, and a played-back request past a mark not reached
//! yet is no request the recording holds, so a test that skips its push
//! fails instead of reading the world after it.
//!
//! No credential is kept (AGENTS.md rule 5): no `Authorization` header, no
//! header but a few that hold none (a `Location` with no query and no
//! user, scrubbed; a `Link` whose URLs take the same cuts and scrub,
//! their pagination queries kept for the reason at `link`), and in a
//! body every secret the site
//! sent or was handed, every token-shaped word, the value of every key
//! that names a credential, and every shape `redact` finds become
//! `<scrubbed>`.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::wire::{Ask, Fault};
use crate::{Answer, Bytes, HeaderMap, HeaderValue};

/// What a scrubbed credential reads as.
pub(crate) const SCRUBBED: &str = "<scrubbed>";

/// The headers kept: none holds a credential. `location` is kept with no
/// query, since a redirect to a download can carry a signed one; `link`
/// is kept with its URLs' queries, the reason at `link`. The gate guard
/// of the committed recordings reads these names (`recorded`).
pub(crate) const KEPT_HEADERS: &[&str] = &[
    "content-type",
    "etag",
    "link",
    "location",
    "retry-after",
    "x-ratelimit-limit",
    "x-ratelimit-remaining",
    "x-ratelimit-reset",
    "x-ratelimit-resource",
    "x-ratelimit-used",
];

/// The JSON keys whose string value is a credential.
const SECRET_KEYS: &[&str] = &[
    "token",
    "access_token",
    "refresh_token",
    "device_code",
    "client_secret",
    "password",
];

/// A fixture's hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Hook {
    /// A push to the fixture project.
    Push,
    /// The fixture put back as it was.
    Leave,
}

/// One step of a recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Step {
    /// A request and its answer.
    Asked(Exchange),
    /// A hook ran here.
    Hook(Hook),
}

/// One request and GitHub's answer, scrubbed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Exchange {
    pub(crate) method: String,
    pub(crate) path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) tag: Option<String>,
    /// Whether a credential went with it, never the credential. A step
    /// that does not say matches either: recordings made before it was
    /// kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) bearer: Option<bool>,
    pub(crate) answer: Heard,
}

/// What came back: an answer, or the fault that stopped it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Heard {
    Answer {
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
    },
    Fault(Fault),
}

/// A recording: the fixture it was made on, and its steps in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Recording {
    /// The fixture project and what it held, in words.
    pub(crate) fixture: String,
    pub(crate) steps: Vec<Step>,
}

/// Records what a live site sends and hears.
#[derive(Debug)]
pub(crate) struct Recorder {
    inner: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    steps: Vec<Step>,
    /// Every credential the site sent or was handed, unscrubbed: never
    /// printed (AGENTS.md rule 5).
    secrets: Vec<String>,
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept")
            .field("steps", &self.steps.len())
            .field("secrets", &self.secrets.len())
            .finish()
    }
}

impl Recorder {
    pub(crate) fn new() -> Recorder {
        Recorder {
            inner: Mutex::new(Kept::default()),
        }
    }

    /// A secret to scrub wherever it shows, such as a token the site was
    /// handed rather than one it saw minted.
    pub(crate) fn secret(&self, secret: &str) {
        let mut kept = lock(&self.inner);
        if !secret.is_empty() && !kept.secrets.iter().any(|s| s == secret) {
            kept.secrets.push(secret.to_owned());
        }
    }

    pub(crate) fn record(&self, ask: &Ask, answer: &Result<Answer, Fault>) {
        if let Some(token) = &ask.token {
            self.secret(token.expose());
        }
        let mut kept = lock(&self.inner);
        let secrets = kept.secrets.clone();
        let heard = match answer {
            Ok(a) => match kept_body(ask, &a.body, &secrets) {
                Some(body) => Heard::Answer {
                    status: a.status,
                    headers: kept_headers(&a.headers, &secrets),
                    body,
                },
                None => Heard::Fault(Fault::Unrecorded),
            },
            Err(f) => Heard::Fault(*f),
        };
        kept.steps.push(Step::Asked(Exchange {
            method: ask.method.to_string(),
            path: kept_path(ask, &secrets),
            body: ask.body.as_deref().map(|b| scrub(b, &secrets)),
            tag: ask.tag.clone(),
            bearer: Some(ask.token.is_some()),
            answer: heard,
        }));
    }

    pub(crate) fn hook(&self, hook: Hook) {
        lock(&self.inner).steps.push(Step::Hook(hook));
    }

    /// The recording so far, of `fixture`.
    pub(crate) fn recording(&self, fixture: &str) -> Recording {
        Recording {
            fixture: fixture.to_owned(),
            steps: lock(&self.inner).steps.clone(),
        }
    }
}

/// Answers a site's requests from a recording, in its order.
#[derive(Debug)]
pub(crate) struct Player {
    inner: Mutex<Playing>,
}

#[derive(Debug)]
struct Playing {
    steps: VecDeque<Step>,
    misses: Vec<String>,
    /// The secrets the playing site was handed, scrubbed from a request
    /// before it is matched, as the recorder scrubbed the recorded one's.
    secrets: Vec<String>,
}

impl Player {
    pub(crate) fn new(recording: Recording) -> Player {
        Player {
            inner: Mutex::new(Playing {
                steps: recording.steps.into(),
                misses: Vec::new(),
                secrets: Vec::new(),
            }),
        }
    }

    /// A secret the playing site was handed, such as a sign-in's code:
    /// scrubbed from each request before it is matched.
    pub(crate) fn secret(&self, secret: &str) {
        let mut playing = lock(&self.inner);
        if !secret.is_empty() && !playing.secrets.iter().any(|s| s == secret) {
            playing.secrets.push(secret.to_owned());
        }
    }

    /// The recording's answer to `ask`, if it is the request it holds next.
    /// The request is matched as it was recorded, scrubbed, so a played
    /// site may hold other secrets than the recorded one did.
    pub(crate) fn answer(&self, ask: &Ask) -> Result<Answer, Fault> {
        let mut playing = lock(&self.inner);
        let method = ask.method.to_string();
        let path = kept_path(ask, &[]);
        let body = ask.body.as_deref().map(|b| scrub(b, &playing.secrets));
        let bearer = ask.token.is_some();
        let next = playing.steps.front().cloned();
        let matched = match &next {
            Some(Step::Asked(ex)) => {
                ex.method == method
                    && ex.path == path
                    && ex.body == body
                    && ex.tag == ask.tag
                    && ex.bearer.is_none_or(|b| b == bearer)
            }
            _ => false,
        };
        let Some(Step::Asked(ex)) = next.filter(|_| matched) else {
            let at = match playing.steps.front() {
                Some(Step::Asked(ex)) => format!("{} {}", ex.method, ex.path),
                Some(Step::Hook(h)) => format!("the {h:?} hook"),
                None => "the end".to_owned(),
            };
            playing.misses.push(format!(
                "{method} {path} asked where the recording holds {at}"
            ));
            return Err(Fault::Unrecorded);
        };
        playing.steps.pop_front();
        match ex.answer {
            Heard::Fault(f) => Err(f),
            Heard::Answer {
                status,
                headers,
                body,
            } => {
                let mut map = HeaderMap::new();
                for (k, v) in headers {
                    if let (Ok(k), Ok(v)) = (
                        crate::header::HeaderName::from_bytes(k.as_bytes()),
                        HeaderValue::from_str(&v),
                    ) {
                        map.append(k, v);
                    }
                }
                Ok(Answer {
                    status,
                    headers: map,
                    body: Bytes::from(body),
                })
            }
        }
    }

    /// The fixture's `hook` is reached: the recording must hold it next.
    pub(crate) fn hook(&self, hook: Hook) -> Result<(), String> {
        let mut playing = lock(&self.inner);
        if playing.steps.front() == Some(&Step::Hook(hook)) {
            playing.steps.pop_front();
            Ok(())
        } else {
            let why = format!("the {hook:?} hook ran where the recording holds another step");
            playing.misses.push(why.clone());
            Err(why)
        }
    }

    /// What was asked that the recording did not hold, in order.
    pub(crate) fn misses(&self) -> Vec<String> {
        lock(&self.inner).misses.clone()
    }

    /// How many steps were not played.
    pub(crate) fn left(&self) -> usize {
        lock(&self.inner).steps.len()
    }
}

/// An answer's body as a recording keeps it, scrubbed, or None when the
/// recording could not give back the bytes heard: a body that is not
/// UTF-8, or a download's that scrubbing would change. Such a step is kept
/// as `Fault::Unrecorded`, so playing it is `Unread(Inconsistent)`, never
/// other bytes than the live answer's.
fn kept_body(ask: &Ask, body: &[u8], secrets: &[String]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    let kept = scrub(text, secrets);
    if ask.limit.is_some() && kept != text {
        return None;
    }
    Some(kept)
}

/// A request's path as a recording keeps it. A whole URL asked with no
/// credential is a download's hop to storage, whose query is signed: it
/// is kept as a redirect's target is, its query cut.
fn kept_path(ask: &Ask, secrets: &[String]) -> String {
    if ask.token.is_none() && !ask.path.starts_with('/') {
        location(&ask.path, secrets)
    } else {
        scrub(&ask.path, secrets)
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A redirect's target as kept: its query and any user and password cut,
/// and the rest scrubbed as a body is, since a signed path can hold a
/// credential too.
fn location(v: &str, secrets: &[String]) -> String {
    trim_url(v, secrets, false)
}

/// A `Link` header as kept: every URL of the comma list takes the same
/// cuts and the same scrub as a location answer, with one written
/// difference: the query is kept. `next_page` hands the `rel="next"`
/// URL's path and query, uncut, to the follow-up request that `kept_path`
/// matches, so cutting a kept link's query would make every paginated
/// replay ask a path the recording does not hold. A credential-shaped
/// value inside a kept query still goes: the scrub below runs the whole
/// URL, query included, so the key rules, the token-shaped words and
/// the redact shapes catch it as they catch a body. The residual class,
/// named where the rule lives: a fully signed non-GitHub Link query
/// whose signature sits outside [`SECRET_KEYS`] would keep its query;
/// GitHub answers no such Link on these routes, and the guard of the
/// committed recordings keeps every fixture's text in scrub shape.
fn link(v: &str, secrets: &[String]) -> String {
    let mut out = String::with_capacity(v.len());
    for (n, part) in v.split(',').enumerate() {
        if n > 0 {
            out.push(',');
        }
        match part.split_once(';') {
            Some((url, params)) => {
                let url = url.trim().trim_start_matches('<').trim_end_matches('>');
                out.push_str(&format!("<{}>;{}", trim_url(url, secrets, true), params));
            }
            // A part with no `;` holds no rel for `next_page` to read,
            // so no request ever comes from it: scrub it whole, that a
            // weird part cannot smuggle a credential either.
            None => out.push_str(&scrub(part, secrets)),
        }
    }
    out
}

/// The cuts one URL of a kept answer shares: the user and password of
/// the host cut, the scrub tail, and the query kept or cut to the
/// sentinel as `keep_query` says. A location cuts (a redirect to a
/// download can carry a signed one); a link keeps (the reason at
/// [`link`]). One core for both, so the two channels move together and
/// never drift.
fn trim_url(v: &str, secrets: &[String], keep_query: bool) -> String {
    let cut_user = |v: &str| match v.split_once("://") {
        Some((scheme, rest)) => {
            let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
            let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
            format!("{scheme}://{host}{path}")
        }
        None => v.to_owned(),
    };
    match v.split_once('?') {
        Some((before, after)) => {
            let head = cut_user(before);
            if keep_query {
                scrub(&format!("{head}?{after}"), secrets)
            } else {
                format!("{}?{SCRUBBED}", scrub(&head, secrets))
            }
        }
        None => scrub(&cut_user(v), secrets),
    }
}

fn kept_headers(headers: &HeaderMap, secrets: &[String]) -> Vec<(String, String)> {
    let mut kept: Vec<(String, String)> = headers
        .iter()
        .filter(|(k, _)| KEPT_HEADERS.contains(&k.as_str()))
        .filter_map(|(k, v)| {
            let v = v.to_str().ok()?;
            // The two URL headers share their cuts through `trim_url`;
            // every other kept header holds numbers and fixed words and
            // goes as it came.
            let v = match k.as_str() {
                "location" => location(v, secrets),
                "link" => link(v, secrets),
                _ => v.to_owned(),
            };
            Some((k.as_str().to_owned(), v))
        })
        .collect();
    kept.sort();
    kept
}

/// `text` with every credential in it `<scrubbed>`: each of `secrets`,
/// each token-shaped word, the string value of each key of
/// [`SECRET_KEYS`], and after those, what [`redact::find`] finds (G10
/// A4, #2012).
pub(crate) fn scrub(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_owned();
    for s in secrets.iter().filter(|s| !s.is_empty()) {
        out = out.replace(s.as_str(), SCRUBBED);
    }
    out = scrub_dotted(&out);
    for prefix in redact::GITHUB_PREFIXES {
        out = scrub_words(&out, prefix);
    }
    for key in SECRET_KEYS {
        out = scrub_key(&out, key);
    }
    scrub_shapes(&out)
}

/// Each span [`redact::find`] names in `text`, replaced by the sentinel:
/// what a mask hides becomes what a recording keeps. Replay's own rules
/// run first and stay stricter where they always were; this pass is what
/// lets no other shape of redact's pass into a committed fixture (G10
/// A4, #2012).
pub(crate) fn scrub_shapes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (shape, r) in redact::find(text) {
        out.push_str(&text[at..r.start]);
        // A fixture keeps what GitHub answers: the value of a named key
        // that is no value at all (`null`, `true`, `false`) is kept, so
        // a recording still reads as the answer it records.
        let span = &text[r.start..r.end];
        let kept = shape == redact::Shape::NamedValue && matches!(span, "null" | "true" | "false");
        out.push_str(if kept { span } else { SCRUBBED });
        at = r.end;
    }
    out.push_str(&text[at..]);
    out
}

/// Each GitHub token with a dot in it, as [`redact::inside_words`] spans it:
/// an App's token that holds a JWT. It goes before [`scrub_words`], whose
/// word ends at a dot and would take the prefix off the rest of it.
fn scrub_dotted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (_, r) in redact::inside_words(text) {
        if r.start >= at && text[r.clone()].contains('.') {
            out.push_str(&text[at..r.start]);
            out.push_str(SCRUBBED);
            at = r.end;
        }
    }
    out.push_str(&text[at..]);
    out
}

/// Every word that starts with `prefix` and runs on in letters, digits and
/// `_`, as a token does. The prefixes are redact's, but not its finder: a
/// recording scrubs more than a mask hides. Any length after the prefix
/// goes, where `redact::find` takes 16 or more, and a word ends at `-`,
/// where redact's runs on, so the committed recordings scrub as they did.
fn scrub_words(text: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(prefix) {
        let starts_word = rest[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        out.push_str(&rest[..at]);
        let after = &rest[at + prefix.len()..];
        let len = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(after.len());
        if starts_word && len > 0 {
            out.push_str(SCRUBBED);
        } else {
            out.push_str(&rest[at..at + prefix.len() + len]);
        }
        rest = &after[len..];
    }
    out.push_str(rest);
    out
}

/// The string value of every `"key": "..."` in JSON text, and of every
/// `key=...` in a query or a form.
fn scrub_key(text: &str, key: &str) -> String {
    let quoted = format!("\"{key}\"");
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(&quoted) {
        let end = at + quoted.len();
        out.push_str(&rest[..end]);
        let after = &rest[end..];
        let colon = after.trim_start();
        let Some(value) = colon.strip_prefix(':').map(str::trim_start) else {
            rest = after;
            continue;
        };
        let Some(inner) = value.strip_prefix('"') else {
            rest = after;
            continue;
        };
        // The value runs to the first quote that no backslash escapes.
        let mut close = None;
        let mut escaped = false;
        for (i, c) in inner.char_indices() {
            match c {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => {
                    close = Some(i);
                    break;
                }
                _ => escaped = false,
            }
        }
        let Some(close) = close else {
            rest = after;
            continue;
        };
        let lead = after.len() - value.len();
        out.push_str(&after[..lead]);
        out.push('"');
        out.push_str(SCRUBBED);
        out.push('"');
        rest = &inner[close + 1..];
    }
    out.push_str(rest);
    scrub_query(&out, key)
}

fn scrub_query(text: &str, key: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let pat = format!("{key}=");
    while let Some(at) = rest.find(&pat) {
        let starts = rest[..at]
            .chars()
            .next_back()
            .is_none_or(|c| c == '?' || c == '&');
        let end = at + pat.len();
        out.push_str(&rest[..end]);
        let after = &rest[end..];
        if !starts {
            rest = after;
            continue;
        }
        let len = after
            .find(|c: char| c == '&' || c == '#' || c == '"' || c.is_whitespace())
            .unwrap_or(after.len());
        if len > 0 {
            out.push_str(SCRUBBED);
        }
        rest = &after[len..];
    }
    out.push_str(rest);
    out
}
