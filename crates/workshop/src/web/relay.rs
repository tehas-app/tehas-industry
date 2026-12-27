//! The shell's relay of a framed annex view (docs/specs/2026-12-01-ui-layer.md,
//! section 7.4): `/relay/<annex>/<path>` on the landing site. The shell
//! page gives each `<tehas-plugin-view>` of an annex's embedded plugin a
//! relay (the Interface's `shell-relay.wire.js`), which sends the view's `request`
//! and `subscribe` here with the person's cookie and its own header,
//! `x-industry-relay: call`. This route checks that the call is the page's
//! own on the landing site ([`own_call`]), that the person is signed in,
//! that the annex is one this workshop serves now, with a release pinned
//! and on for a factory, and that the path decodes once to a plain one.
//! Then it sends the call to the annex's API root, [`API_ROOT`], over the
//! annex's own door, the bridge's, with the annex key and a frame session
//! of the person, as the annex's own calls of the workshop carry them,
//! through the one ask of the door ([`ask::relay_door`]). Nothing of the
//! browser's request goes on but the method, the path and the JSON body:
//! no cookie, no origin, no other header. The framed version is the view
//! site's own word, its `/_v/<version>/`: the route ends a call framed
//! from a version the site no longer serves `reload` itself, and tells
//! the annex the release the view was framed from, the tag the settings
//! pin, which the annex holds to its own version.
//!
//! What the route says itself it says in [`RELAY_HEADER`], as the word the
//! view's call ends with: `refused` (signed out, not the page's own call,
//! an annex not served, a path, method, version or body the relay does
//! not send), `down` (the annex cannot be reached in time), `reload` (the
//! view site or the annex does not serve the framed version) or `failed` (an answer over
//! the view's cap, of a type the relay does not pass on, or a 101). Every
//! other answer is the annex's own, its status and body passed on with JSON or
//! text as the relay spells it, or its event stream as it comes. Every
//! answer is sniff free and sandboxed ([`ANSWER_POLICY`]).

use std::time::Duration;

use super::ask::{self, Raw, Relay, Relayed};
use super::*;

mod program;
pub(crate) use program::{Ended, nobody, read_away};

/// The route's first segment, before the annex's name.
pub(crate) const SEGMENT: &str = "relay";
/// The header the route says its own outcome in, the word a view's call
/// ends with. An answer without it is the annex's.
pub(crate) use settings::view::annex::RELAY_HEADER;
/// The header a write names its method in: the page sends every write as
/// a `POST`, so the route's methods are `GET` and `POST` alone.
pub(crate) const METHOD_HEADER: &str = "x-industry-method";
/// The header a call names the factory in that its view was opened for. To an
/// annex it is industry's to set, after it has checked that the annex is on for
/// that factory and that the person may read it, and it counts only beside the
/// annex's key. It narrows the call and gives no right.
pub(crate) const FACTORY_HEADER: &str = "x-industry-factory";
/// The most bytes of a call's body: the element's `RELAY_MAX`, the relay
/// contract's cap on a whole call.
pub(crate) const CALL_MAX: usize = 16 * 1024 * 1024;
/// The most bytes of an answer passed on: the element's `HOST_MAX`, past
/// which it would end the call `failed` anyway.
pub(crate) const ANSWER_MAX: usize = 1024 * 1024;
/// How long an annex has to answer a call whole.
pub(crate) const CALL_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an annex has to answer the head of its stream; past the head
/// a stream has no time limit, and it ends when the page stops it. The
/// head waits on the same checks of the person as a call, the annex's own
/// asks of industry's door among them, so it has no less time than a call.
pub(crate) const STREAM_TIMEOUT: Duration = Duration::from_secs(30);
/// The annex's API root on its site, under which every relayed path goes:
/// the annex serves its own API there, so a relayed call never reaches
/// another path of the annex's site, the bridge fragment or the view list
/// industry asks with the same key itself.
pub(crate) const API_ROOT: &str = "/api/";
/// The writes the page may name in [`METHOD_HEADER`].
const WRITES: [&str; 4] = ["POST", "PUT", "PATCH", "DELETE"];
/// The longest path, with its query, as the request schema bounds a path.
const PATH_MAX: usize = 2048;

/// The route's own outcome, by the word a view's call ends with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Said {
    Refused,
    Down,
    Reload,
    Failed,
}

impl Said {
    fn word(self) -> &'static str {
        match self {
            Said::Refused => "refused",
            Said::Down => "down",
            Said::Reload => "reload",
            Said::Failed => "failed",
        }
    }
}

/// The route's own answer: a problem of `status` saying `why`, with the
/// outcome's word in [`RELAY_HEADER`].
pub(super) fn said(said: Said, status: StatusCode, why: &str) -> Response<Out> {
    let mut r = error(status, why);
    r.headers_mut()
        .insert(RELAY_HEADER, HeaderValue::from_static(said.word()));
    private(r)
}

/// The answer to a path the door's plain-path rule refuses under the
/// relay: the door's 400, said as the relay's `refused`.
pub(crate) fn refused_path() -> Response<Out> {
    said(
        Said::Refused,
        StatusCode::BAD_REQUEST,
        "the path is not a plain one",
    )
}

/// What the relay keeps: the one client it asks annexes' doors with, and
/// each person's frame session at each annex for the relayed calls, by
/// annex and the key of their sign-in, so its calls of one annex carry one
/// session while it lives, and never another annex's.
#[derive(Default)]
pub(crate) struct Kept {
    client: OnceLock<ask::Asker>,
    frames: Mutex<BTreeMap<(String, String), String>>,
}

/// The path and query a call is sent to under the annex's API root,
/// [`API_ROOT`] and the path as it came, when the relay sends it: `rest`, the raw path
/// after `/relay/<annex>/`, decoded once, holds no dot or dot dot segment
/// (with a `;` parameter too), no empty segment inside it, no backslash,
/// colon, percent or control character, and does not start with `/`; the
/// query decoded once holds no control character; neither is malformed.
/// The raw path is sent as it came, never decoded twice.
pub(crate) fn target(rest: &str, query: Option<&str>) -> Option<String> {
    if rest.is_empty() || rest.len() + query.map_or(0, |q| q.len() + 1) > PATH_MAX {
        return None;
    }
    if !rest.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return None;
    }
    let decoded = decode_once(rest)?;
    let control = |c: char| c.is_control();
    if decoded.contains(['\\', ':', '%']) || decoded.chars().any(control) {
        return None;
    }
    let segments: Vec<&str> = decoded.split('/').collect();
    for (i, seg) in segments.iter().enumerate() {
        let name = seg.split(';').next().unwrap_or("");
        if name == "." || name == ".." || (seg.is_empty() && i + 1 < segments.len()) {
            return None;
        }
    }
    match query {
        Some(q) => {
            if decode_once(q)?.chars().any(control) {
                return None;
            }
            Some(format!("{API_ROOT}{rest}?{q}"))
        }
        None => Some(format!("{API_ROOT}{rest}")),
    }
}

/// `s` with each `%XX` decoded once, as UTF-8, or None for a `%` that is
/// not followed by two hex digits or bytes that are not UTF-8.
pub(super) fn decode_once(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b.get(i + 1..i + 3)?;
            let v = u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?;
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The word the page's relay says in [`RELAY_HEADER`] on every call it
/// sends.
pub(crate) const CALL: &str = "call";

/// Whether a call is the page's own on the landing site `landing`: it
/// carries [`RELAY_HEADER`] `call`, which a page of another site cannot
/// send without a preflight that industry never grants; a
/// `Sec-Fetch-Site` that is there says `same-origin`; an `Origin` that is
/// there is the landing site; and it is no navigation. The session cookie
/// is SameSite=Lax, so a link or a form of another site would carry it.
/// A plain http browser sends neither `Sec-Fetch-Site` nor `Origin` on a
/// same-origin read, so the header is what lets that read in.
pub(crate) fn own_call(headers: &HeaderMap, landing: &str) -> bool {
    let named = headers
        .get(RELAY_HEADER)
        .is_some_and(|v| v.as_bytes() == CALL.as_bytes());
    let fetch_site = headers.get("sec-fetch-site").map(|v| v.to_str().ok());
    let origin = headers.get(header::ORIGIN).map(|v| v.to_str().ok());
    let navigates = headers
        .get("sec-fetch-mode")
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"navigate"));
    named
        && !navigates
        && fetch_site.is_none_or(|v| v == Some("same-origin"))
        && origin.is_none_or(|v| auth::same_origin(v, landing))
}

/// The relay's own headers, each of which a call names at most once.
const ONCE: [&str; 3] = [
    RELAY_HEADER,
    METHOD_HEADER,
    settings::view::annex::FRAMED_HEADER,
];

/// Whether a call names each of the relay's own headers ([`ONCE`]) at most
/// once. The page's relay sends each once; a call with two is no call of
/// it, and the route refuses it as the annex refuses two framed versions,
/// rather than read the first and drop the rest.
fn one_each(headers: &HeaderMap) -> bool {
    ONCE.iter().all(|h| headers.get_all(*h).iter().count() <= 1)
}

/// The media type an annex's answer is passed on with, from its
/// `Content-Type`: one type, JSON, a problem in JSON or plain text, with
/// parameters or none, and never a list. Sent in the relay's own spelling,
/// never the annex's. None for anything else, a missing type among them.
fn passed_type(kind: Option<&HeaderValue>) -> Option<&'static str> {
    let kind = kind?.to_str().ok()?;
    if kind.contains(',') {
        return None;
    }
    let essence = kind.split(';').next()?.trim().to_ascii_lowercase();
    match essence.as_str() {
        "application/json" => Some("application/json"),
        "application/problem+json" => Some("application/problem+json"),
        "text/plain" => Some("text/plain; charset=utf-8"),
        _ => None,
    }
}

/// Whether `v` is a framed version, the element's `/_v/<version>/`.
fn framed_word(v: &str) -> bool {
    (1..=64).contains(&v.len())
        && v.starts_with(|c: char| c.is_ascii_alphanumeric())
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '+' | '-'))
}

/// The answer the page gets for how a relayed call went: the annex's
/// answer with its status, its type when it is JSON or text, and its
/// body; its stream; or the route's own word.
pub(crate) fn answer_of(relayed: Relayed) -> Response<Out> {
    match relayed {
        // No final answer. The client skips each but 101, which it hands on.
        Relayed::Answer { status, .. } if status.is_informational() => said(
            Said::Failed,
            StatusCode::BAD_GATEWAY,
            "the annex's answer is not a final one",
        ),
        Relayed::Answer { status, kind, body } => {
            let passed = passed_type(kind.as_ref());
            if passed.is_none() && !body.is_empty() {
                return said(
                    Said::Failed,
                    StatusCode::BAD_GATEWAY,
                    "the annex answered a type the relay does not pass on",
                );
            }
            let mut r = Response::new(Out::from(body));
            *r.status_mut() = status;
            if let Some(k) = passed {
                r.headers_mut()
                    .insert(header::CONTENT_TYPE, HeaderValue::from_static(k));
            }
            private(r)
        }
        Relayed::Stream(body) => {
            let mut r = Response::new(Out::new(body));
            r.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/event-stream"),
            );
            private(r)
        }
        Relayed::Reload => said(
            Said::Reload,
            StatusCode::CONFLICT,
            "the annex does not serve this version",
        ),
        Relayed::Failed(Raw::Timeout) => said(
            Said::Down,
            StatusCode::GATEWAY_TIMEOUT,
            "the annex did not answer in time",
        ),
        Relayed::Failed(Raw::TooLarge) => said(
            Said::Failed,
            StatusCode::BAD_GATEWAY,
            "the annex's answer is too large",
        ),
        Relayed::NoConnection | Relayed::Failed(_) => said(
            Said::Down,
            StatusCode::BAD_GATEWAY,
            "the annex cannot be reached",
        ),
    }
}

/// The policy of every answer of the relay: nothing in it loads, runs or
/// is drawn as a page of the landing site.
const ANSWER_POLICY: &str = "default-src 'none'; sandbox";

/// `r` as no cache keeps, no browser reads as another type, and no
/// browser runs as a page.
fn private(mut r: Response<Out>) -> Response<Out> {
    let h = r.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(ANSWER_POLICY),
    );
    r
}

/// The write `named`, one of [`WRITES`].
fn write_of(named: &[u8]) -> Option<Method> {
    let known = WRITES.iter().any(|m| m.as_bytes() == named);
    known.then(|| Method::from_bytes(named).ok()).flatten()
}

/// What a call of a framed view asks for, nothing of it checked.
struct Asked<'a> {
    annex: &'a str,
    /// The path under the annex's API root, raw, and the query.
    rest: &'a str,
    query: Option<&'a str>,
    /// None for a method the relay does not send.
    method: Option<Method>,
    framed: Option<&'a HeaderValue>,
    /// Whether a read asks for an event stream.
    events: bool,
}

/// A call the relay may send, all but its body and its person
/// ([`App::relay_checked`]).
struct Checked<'a> {
    plant: super::Door<'a>,
    method: Method,
    target: String,
    /// The release the view was framed from.
    framed: Option<String>,
    stream: bool,
}

impl Checked<'_> {
    /// The JSON a write brings, whole and as it came, or None for a write
    /// without one and for a read, whose body is not looked at.
    async fn body_of(&self, req: AxumRequest) -> Result<Option<Bytes>, Box<Response<Out>>> {
        let refused = |status, why| Err(Box::new(said(Said::Refused, status, why)));
        if self.method == Method::GET {
            return Ok(None);
        }
        let body = match read_body_up_to(req, CALL_MAX).await {
            Ok(b) => b,
            Err(r) if r.status() == StatusCode::PAYLOAD_TOO_LARGE => {
                return refused(StatusCode::PAYLOAD_TOO_LARGE, "the call is too big");
            }
            Err(r) => {
                let mut unread = said(
                    Said::Refused,
                    StatusCode::BAD_REQUEST,
                    "the call did not read",
                );
                // A late body closes its connection.
                if let Some(close) = r.headers().get(header::CONNECTION) {
                    let close = close.clone();
                    unread.headers_mut().insert(header::CONNECTION, close);
                }
                return Err(Box::new(unread));
            }
        };
        if body.is_empty() {
            return Ok(None);
        }
        if serde_json::from_slice::<serde::de::IgnoredAny>(&body).is_err() {
            return refused(StatusCode::BAD_REQUEST, "the call's body is not JSON");
        }
        Ok(Some(body))
    }
}

impl App {
    /// `/relay/<annex>/<rest>` on the landing site: the checks of the
    /// module's doc, then the call to the annex's own door.
    pub(super) async fn relay(
        self: Arc<Self>,
        annex: &str,
        rest: &str,
        req: AxumRequest,
    ) -> Response<Out> {
        let refused = |status, why| said(Said::Refused, status, why);
        let Some(auth) = self.auth.get().map(|a| &a.auth) else {
            return refused(StatusCode::NOT_FOUND, NOTHING_HERE);
        };
        if !own_call(req.headers(), &auth.sites.site(false)) {
            return refused(StatusCode::FORBIDDEN, "call from the site itself");
        }
        if !one_each(req.headers()) {
            return refused(StatusCode::BAD_REQUEST, "a relay header named twice");
        }
        let cookie = cookies(req.headers());
        let signed_in = || auth.person(cookie.as_deref(), now());
        if signed_in().is_none() {
            return refused(StatusCode::UNAUTHORIZED, "sign in first");
        }
        let method = if req.method() == Method::GET {
            Some(Method::GET)
        } else {
            let named = req.headers().get(METHOD_HEADER);
            named.and_then(|v| write_of(v.as_bytes()))
        };
        let accept = req.headers().get(header::ACCEPT);
        let asked = Asked {
            annex,
            rest,
            query: req.uri().query(),
            method,
            framed: req.headers().get(settings::view::annex::FRAMED_HEADER),
            events: accept.is_some_and(|v| v.as_bytes() == b"text/event-stream"),
        };
        let checked = match self.relay_checked(asked) {
            Ok(checked) => checked,
            Err(refusal) => return *refusal,
        };
        let body = match checked.body_of(req).await {
            Ok(body) => body,
            Err(refusal) => return *refusal,
        };
        // Asked again now that the body is whole: whoever signed out while it
        // came calls nothing, and no session is made for them.
        let Some(person) = signed_in() else {
            return refused(StatusCode::UNAUTHORIZED, "sign in first");
        };
        let place = match checked.stream.then(|| self.stream_place(Some(&person))) {
            None => None,
            Some(Ok(place)) => Some(place),
            Some(Err(full)) => {
                return said(Said::Down, StatusCode::SERVICE_UNAVAILABLE, full.why());
            }
        };
        let Some(session) = self.relay_session(auth, checked.plant.seat, &person) else {
            return said(
                Said::Down,
                StatusCode::SERVICE_UNAVAILABLE,
                "no session can be made",
            );
        };
        let answer = answer_of(self.relay_send(checked, &session, None, body).await);
        match place {
            Some(place) => places::placed(answer, place),
            None => answer,
        }
    }

    /// The checks of a call that wait for nothing: the annex, the method, the
    /// path and the framed version, in this order.
    fn relay_checked(&self, asked: Asked<'_>) -> Result<Checked<'_>, Box<Response<Out>>> {
        let refused = |status, why| Err(Box::new(said(Said::Refused, status, why)));
        let Some((plant, pinned)) = self.relay_access(asked.annex) else {
            return refused(StatusCode::NOT_FOUND, NOTHING_HERE);
        };
        let Some(method) = asked.method else {
            return refused(StatusCode::BAD_REQUEST, "not a method the relay sends");
        };
        let Some(target) = target(asked.rest, asked.query) else {
            return refused(StatusCode::BAD_REQUEST, "not a path the relay sends");
        };
        // The framed version is the view site's: a page framed from one no
        // plugin of the annex is served under now was loaded before an
        // apply, and loads again. The annex is told the release instead.
        let framed = match asked.framed.map(|v| v.to_str()) {
            None => None,
            Some(Ok(v)) if framed_word(v) => {
                if !self.serves_framed(asked.annex, &pinned, v) {
                    return Err(Box::new(answer_of(Relayed::Reload)));
                }
                Some(pinned)
            }
            Some(_) => {
                return refused(StatusCode::BAD_REQUEST, "not a version the relay sends");
            }
        };
        let stream = method == Method::GET && asked.events;
        Ok(Checked {
            plant,
            method,
            target,
            framed,
            stream,
        })
    }

    /// Asks the annex, once, with its key and `session`, the person's there,
    /// and tells it `factory`, which is to be checked before.
    async fn relay_send(
        &self,
        checked: Checked<'_>,
        session: &str,
        factory: Option<&str>,
        body: Option<Bytes>,
    ) -> Relayed {
        let client = self.relay.client.get_or_init(asker);
        let Checked { plant, stream, .. } = checked;
        let call = Relay {
            method: checked.method,
            target: &checked.target,
            key: plant.key,
            session,
            framed: checked.framed.as_deref(),
            factory,
            stream,
            body,
        };
        let timeout = if stream { STREAM_TIMEOUT } else { CALL_TIMEOUT };
        ask::relay_door(client, plant.at, plant.authority, call, ANSWER_MAX, timeout).await
    }

    /// The access of `annex` when the relay may call it: an annex whose
    /// view site this workshop serves, on for a factory with a release,
    /// pinned at a tag now, and whose door this run holds
    /// ([`App::door`]), so a call goes to the annex it names with that
    /// annex's own key. A name the view site does not serve picks nothing.
    /// The tag the annex is pinned at comes with it.
    fn relay_access(&self, annex: &str) -> Option<(super::Door<'_>, String)> {
        let (on, pins) = self.view_annexes.get()?;
        if !on.contains(annex) {
            return None;
        }
        let pinned = pins.now(annex)?;
        Some((self.door(annex)?, pinned))
    }

    /// Whether the view site serves a plugin of `annex`, pinned at
    /// `pinned`, under `version` now.
    fn serves_framed(&self, annex: &str, pinned: &str, version: &str) -> bool {
        let dir = self
            .view_dir
            .get()
            .map_or(std::path::Path::new(super::annex_view::FOLDER), |d| {
                d.as_path()
            });
        super::annex_view::serves_version(dir, pinned, annex, version)
    }

    /// A frame session of `person` at the annex of `seat` for the relayed
    /// calls, as the annex's own sign-in hands one: the one kept for their
    /// sign-in while it lives, or a new one, made and taken here in one step,
    /// so no frame holds its code. The person's sign-out ends it with their other
    /// frames.
    fn relay_session(&self, auth: &Auth, seat: Seat<'_>, person: &auth::Person) -> Option<String> {
        let at = now();
        let its = (seat.name().to_owned(), person.key().to_owned());
        let mut frames = lock(&self.relay.frames);
        if let Some(id) = frames.get(&its)
            && auth
                .frame_person(seat, id, at)
                .is_some_and(|p| p.key() == person.key())
        {
            return Some(id.clone());
        }
        // The verifier never leaves this step: any well formed one does.
        let verifier = auth::challenge(&format!("{}:{at}:{}", person.login, frames.len()));
        let code = auth
            .frame_code(seat, person, &auth::challenge(&verifier), at)
            .ok()?;
        let id = auth.frame_take(seat, &code, &verifier, at)?;
        // A session that ended, by sign-out or idle, leaves its entry.
        frames.retain(|(annex, _), f| auth.frame_alive(Seat::Annex(annex), f, at));
        frames.insert(its, id.clone());
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use workshop_sync::obeya::ObeyaAccess;

    const LANDING: &str = "http://industry.tehas";
    const PLANT: &str = "https://plant.example.org";
    const KEY: &str = "annex-key-not-real";
    const PINNED: &str = "v2.0.0";
    /// The version the view site serves the annex's one plugin under.
    const FRAMED: &str = "0123456789abcdef";

    /// What the fake door heard: each request's head and body.
    type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// A door that answers every ask with `answer`, written whole, then
    /// closes; it keeps each request's head and body.
    async fn door(answer: Vec<u8>) -> (std::net::SocketAddr, Heard) {
        let heard: Heard = Arc::default();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let keep = Arc::clone(&heard);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let answer = answer.clone();
                let keep = Arc::clone(&keep);
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        if s.read(&mut byte).await.unwrap_or(0) == 0 {
                            return;
                        }
                        head.push(byte[0]);
                    }
                    let head = String::from_utf8_lossy(&head).to_string();
                    let length = head
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|n| n.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    let mut body = vec![0u8; length];
                    let _ = s.read_exact(&mut body).await;
                    keep.lock().unwrap().push((head, body));
                    let _ = s.write_all(&answer).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        (at, heard)
    }

    fn json_answer(status: u16, body: &str, extra: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{extra}\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    struct Rig {
        app: Arc<App>,
        auth: Arc<Auth>,
        cookie: String,
        heard: Heard,
        /// The rig's folder, which goes when the rig does.
        _dir: testing::TestDir,
    }

    /// The workshop with the sign-in, the annex served at [`PINNED`] and
    /// its door answering `answer`; jules is signed in.
    async fn rig_serving(answer: Vec<u8>, served: &[(&str, &str)]) -> Rig {
        rig_of(answer, ViewListAnnexes::serving(served)).await
    }

    /// [`rig_serving`] of `annexes`, as the start would hand them over.
    async fn rig_of(answer: Vec<u8>, annexes: ViewListAnnexes) -> Rig {
        rig_at(door(answer).await, annexes)
    }

    /// The same with a door of the test's own at `at`, and what it `heard`.
    fn rig_at((at, heard): (std::net::SocketAddr, Heard), annexes: ViewListAnnexes) -> Rig {
        let d = testing::TestDir::new("workshop-relay");
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let views = d.path().join("views");
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        let auth = Arc::new(Auth::new(auth::Sites {
            origin: LANDING.to_owned(),
        }));
        app.sign_in_with(Arc::clone(&auth));
        let access = ObeyaAccess::new(PLANT.to_owned(), KEY.to_owned());
        app.obeya_with(access.with_factories(["acme-web".to_owned()]).with_door(at));
        app.view_list_annexes(annexes);
        // The set beside the annex's copy, as the apply writes it: its one
        // plugin's package digest gives the version it is served under.
        std::fs::create_dir_all(&views).unwrap();
        let set = serde_json::json!({
            "annex": settings::view::annex::NAME,
            "tag": PINNED,
            "plugins": [{"name": "room", "package_sha256": format!("{FRAMED}{}", "0".repeat(48))}],
        });
        std::fs::write(
            views.join(format!("{}.set.json", settings::view::annex::NAME)),
            set.to_string(),
        )
        .unwrap();
        app.annex_views_in(views);
        let id = auth
            .session_for(
                auth::Person::new("jules".into(), "gho_secret".into()),
                now(),
            )
            .unwrap();
        Rig {
            app,
            auth,
            cookie: format!("{}={id}", auth::COOKIE),
            heard,
            _dir: d,
        }
    }

    async fn rig(answer: Vec<u8>) -> Rig {
        rig_serving(answer, &[(settings::view::annex::NAME, PINNED)]).await
    }

    /// A call of the page's relay: from the landing site, with the cookie.
    fn call(r: &Rig, method: Method, path: &str) -> hyper::http::request::Builder {
        Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "industry.tehas")
            .header(header::COOKIE, r.cookie.as_str())
            .header("sec-fetch-site", "same-origin")
            .header(RELAY_HEADER, "call")
    }

    async fn ask(r: &Rig, req: hyper::http::request::Builder, body: Vec<u8>) -> Response<Out> {
        Arc::clone(&r.app)
            .ask_door(req.body(Out::from(body)).unwrap())
            .await
    }

    async fn text(r: Response<Out>) -> String {
        String::from_utf8(r.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap()
    }

    fn word(r: &Response<Out>) -> Option<&str> {
        r.headers().get(RELAY_HEADER).and_then(|v| v.to_str().ok())
    }

    /// The value of header `name` in a request head, in lower case.
    fn header_in(head: &str, name: &str) -> Option<String> {
        head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim().to_owned())
        })
    }

    #[tokio::test]
    async fn a_request_reaches_the_annexs_door_with_the_key_and_a_session_of_the_person() {
        let r = rig(json_answer(
            200,
            r#"{"board":[1]}"#,
            "Set-Cookie: plant=1\r\nX-Other: 1\r\n",
        ))
        .await;
        let a = ask(
            &r,
            call(&r, Method::GET, "/relay/obeya/f/acme-web/board?since=3")
                .header(header::ORIGIN, LANDING)
                .header(settings::view::annex::FRAMED_HEADER, FRAMED)
                .header(header::AUTHORIZATION, "Bearer page"),
            Vec::new(),
        )
        .await;
        assert_eq!(a.status(), StatusCode::OK);
        assert_eq!(word(&a), None);
        assert_eq!(a.headers()[header::CONTENT_TYPE], "application/json");
        assert!(a.headers().get(header::SET_COOKIE).is_none());
        assert!(a.headers().get("x-other").is_none());
        assert_eq!(a.headers()[header::CACHE_CONTROL], "no-store");
        assert_eq!(text(a).await, r#"{"board":[1]}"#);
        let heard = r.heard.lock().unwrap().clone();
        assert_eq!(heard.len(), 1);
        let (head, body) = &heard[0];
        assert!(
            head.starts_with("GET /api/f/acme-web/board?since=3 HTTP/1.1\r\n"),
            "{head}"
        );
        assert_eq!(
            header_in(head, "host").as_deref(),
            Some("plant.example.org")
        );
        assert_eq!(
            header_in(head, settings::view::annex::ANNEX_KEY_HEADER).as_deref(),
            Some(KEY)
        );
        // The annex is told the release the view was framed from, the
        // tag the settings pin, never the view site's own version.
        assert_eq!(
            header_in(head, settings::view::annex::FRAMED_HEADER).as_deref(),
            Some(PINNED)
        );
        // The person is a frame session of their own, never the page's
        // cookie, and nothing else of the browser's request goes on.
        let session = header_in(head, SESSION_HEADER).unwrap();
        let person = r.auth.frame_person(Seat::Obeya, &session, now()).unwrap();
        assert_eq!(person.login, "jules");
        assert!(!r.cookie.contains(&session));
        for gone in ["cookie", "origin", "sec-fetch-site", "authorization"] {
            assert_eq!(header_in(head, gone), None, "{gone}: {head}");
        }
        assert!(body.is_empty());
        // The next call carries the same session while it lives.
        let a = ask(
            &r,
            call(&r, Method::GET, "/relay/obeya/f/acme-web/board"),
            Vec::new(),
        )
        .await;
        assert_eq!(a.status(), StatusCode::OK);
        let heard = r.heard.lock().unwrap().clone();
        assert_eq!(header_in(&heard[1].0, SESSION_HEADER), Some(session));
    }

    /// How the sign-in ends between the parts, or does not.
    const ENDS: [&str; 3] = ["stays", "signs out", "is refused"];

    /// A body in two parts, with something that happens between them: once the
    /// first is read and before the second comes.
    struct TwoParts<F>(std::vec::IntoIter<&'static str>, Option<F>);

    impl<F: FnOnce() + Unpin> Body for TwoParts<F> {
        type Data = Bytes;
        type Error = std::convert::Infallible;

        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<hyper::body::Frame<Bytes>, Self::Error>>> {
            if self.0.len() == 1
                && let Some(between) = self.1.take()
            {
                between();
            }
            let part = self.0.next().map(|p| Bytes::from_static(p.as_bytes()));
            std::task::Poll::Ready(part.map(|p| Ok(hyper::body::Frame::data(p))))
        }
    }

    /// A write whose sign-in ends while its body still comes is nobody's: the
    /// annex hears nothing of it, and no frame session of the person is left,
    /// whether the relay had one for them before or not.
    #[tokio::test]
    async fn a_write_whose_sign_in_ends_between_its_parts_reaches_no_annex() {
        for had_one in [false, true] {
            for ends in ENDS {
                let mut r = rig(json_answer(201, "{}", "")).await;
                let token = "gho_two_parts".to_owned();
                let person = auth::Person::signed_in("jules".into(), "7".into(), token, i64::MAX);
                let id = r.auth.session_for(person.clone(), now()).unwrap();
                r.cookie = format!("{}={id}", auth::COOKIE);
                if had_one {
                    let board = call(&r, Method::GET, "/relay/obeya/f/acme-web/board");
                    let read = ask(&r, board, Vec::new()).await;
                    assert_eq!(read.status(), StatusCode::CREATED);
                }
                let before = r.heard.lock().unwrap().len();
                let (auth, cookie) = (Arc::clone(&r.auth), r.cookie.clone());
                let between = move || match ends {
                    "signs out" => auth.sign_out(Some(&cookie), now()),
                    "is refused" => auth.end_sign_in(&person, now()),
                    _ => {}
                };
                let parts = vec![r#"{"title":"#, r#""A"}"#].into_iter();
                let write = call(&r, Method::POST, "/relay/obeya/f/1/drafts")
                    .header(METHOD_HEADER, "POST")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Out::new(TwoParts(parts, Some(between))))
                    .unwrap();
                let a = Arc::clone(&r.app).ask_door(write).await;
                let heard = r.heard.lock().unwrap().split_off(before);
                let kept = lock(&r.app.relay.frames).clone();
                let alive = |id: &String| r.auth.frame_alive(Seat::Obeya, id, now());
                let left = kept.values().filter(|id| alive(id)).count();
                let case = format!("{ends}, had one: {had_one}");
                if ends == "stays" {
                    assert_eq!((a.status(), left), (StatusCode::CREATED, 1), "{case}");
                    assert_eq!(heard[0].1, br#"{"title":"A"}"#, "{case}");
                    continue;
                }
                assert!(heard.is_empty(), "{case}: {}", heard[0].0);
                assert_eq!(a.status(), StatusCode::UNAUTHORIZED, "{case}");
                assert!(word(&a).is_some(), "{case}: the relay's own answer");
                assert_eq!(left, 0, "{case}: a frame session is left");
            }
        }
    }

    #[tokio::test]
    async fn a_write_goes_with_its_named_method_and_its_json_body() {
        let r = rig(json_answer(201, r#"{"id":7}"#, "")).await;
        for m in WRITES {
            let a = ask(
                &r,
                call(&r, Method::POST, "/relay/obeya/f/1/drafts")
                    .header(METHOD_HEADER, m)
                    .header(header::CONTENT_TYPE, "application/json"),
                br#"{"title":"A"}"#.to_vec(),
            )
            .await;
            assert_eq!(a.status(), StatusCode::CREATED, "{m}");
            assert_eq!(text(a).await, r#"{"id":7}"#);
        }
        let heard = r.heard.lock().unwrap().clone();
        let lines: Vec<String> = heard
            .iter()
            .map(|(h, _)| h.lines().next().unwrap().to_owned())
            .collect();
        assert_eq!(
            lines,
            [
                "POST /api/f/1/drafts HTTP/1.1",
                "PUT /api/f/1/drafts HTTP/1.1",
                "PATCH /api/f/1/drafts HTTP/1.1",
                "DELETE /api/f/1/drafts HTTP/1.1",
            ]
        );
        for (head, body) in &heard {
            assert_eq!(body, br#"{"title":"A"}"#);
            assert_eq!(
                header_in(head, "content-type").as_deref(),
                Some("application/json")
            );
        }
    }

    #[tokio::test]
    async fn the_annexs_refusal_is_its_own_answer() {
        let r = rig(json_answer(403, r#"{"title":"Not yours."}"#, "")).await;
        let a = ask(
            &r,
            call(&r, Method::GET, "/relay/obeya/f/1/board"),
            Vec::new(),
        )
        .await;
        assert_eq!(a.status(), StatusCode::FORBIDDEN);
        assert_eq!(word(&a), None);
        assert_eq!(text(a).await, r#"{"title":"Not yours."}"#);
    }

    #[tokio::test]
    async fn a_subscribe_gets_the_annexs_event_stream_as_it_comes() {
        let stream =
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n\
                       event: board\ndata: {\"n\":1}\n\n"
                .to_vec();
        let r = rig(stream).await;
        let a = ask(
            &r,
            call(&r, Method::GET, "/relay/obeya/f/1/live")
                .header(header::ACCEPT, "text/event-stream"),
            Vec::new(),
        )
        .await;
        assert_eq!(a.status(), StatusCode::OK);
        assert_eq!(word(&a), None);
        assert_eq!(a.headers()[header::CONTENT_TYPE], "text/event-stream");
        assert_eq!(text(a).await, "event: board\ndata: {\"n\":1}\n\n");
        let heard = r.heard.lock().unwrap().clone();
        assert_eq!(
            header_in(&heard[0].0, "accept").as_deref(),
            Some("text/event-stream")
        );
    }

    /// An open stream of the page's relay ends when its person signs out,
    /// though the annex goes on sending, and the annex sees its connection
    /// close.
    #[tokio::test]
    async fn an_open_stream_ends_with_the_sign_out() {
        let soon = Duration::from_secs(20);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let served = ViewListAnnexes::serving(&[(settings::view::annex::NAME, PINNED)]);
        let r = rig_at((at, Heard::default()), served);
        let (pieces, mut sent) = mpsc::channel::<&str>(1);
        let annex = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(s.read_u8().await.unwrap());
            }
            let answer = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                          Connection: close\r\n\r\n";
            s.write_all(answer.as_bytes()).await.unwrap();
            while let Some(piece) = sent.recv().await {
                s.write_all(piece.as_bytes()).await.unwrap();
            }
            // Nothing more comes of a relay that has closed.
            s.read(&mut [0]).await.unwrap_or(0)
        });
        let events = call(&r, Method::GET, "/relay/obeya/f/1/live")
            .header(header::ACCEPT, "text/event-stream");
        let answer = ask(&r, events, Vec::new()).await;
        assert_eq!(answer.status(), StatusCode::OK);
        let mut body = answer.into_body();
        for piece in ["data: 1\n\n", "data: 2\n\n"] {
            pieces.send(piece).await.unwrap();
            let got = tokio::time::timeout(soon, body.frame()).await.unwrap();
            let got = got.expect("it is open").unwrap().into_data().unwrap();
            assert_eq!(got, piece);
        }
        r.auth.sign_out(Some(&r.cookie), now());
        pieces.send("data: 3\n\n").await.unwrap();
        let next = tokio::time::timeout(soon, body.frame()).await.unwrap();
        assert!(next.is_none(), "it went on");
        drop(pieces);
        let more = tokio::time::timeout(soon, annex).await;
        assert_eq!(more.expect("its connection is open").unwrap(), 0);
    }

    /// A view's stream has one of its person's places, from before the annex is
    /// asked until it is over. With none left the call is `down`, and the page may
    /// ask again; a read needs none.
    #[tokio::test]
    async fn a_views_stream_has_a_place_of_its_persons() {
        let stream =
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n: x\n\n"
                .to_vec();
        let r = rig(stream).await;
        let subscribe = async || {
            let path = "/relay/obeya/f/1/live";
            let asked = call(&r, Method::GET, path).header(header::ACCEPT, "text/event-stream");
            ask(&r, asked, Vec::new()).await
        };
        let person = r.auth.person(Some(&r.cookie), now()).unwrap();
        let place = || r.app.stream_place(Some(&person));
        let _others: Vec<_> = (0..23).map(|_| place().ok().unwrap()).collect();
        let last = subscribe().await;
        assert_eq!(last.status(), StatusCode::OK);
        let heard = r.heard.lock().unwrap().len();
        let refused = subscribe().await;
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(word(&refused), Some("down"));
        assert_eq!(
            r.heard.lock().unwrap().len(),
            heard,
            "the annex is not asked"
        );
        ask(
            &r,
            call(&r, Method::GET, "/relay/obeya/f/1/board"),
            Vec::new(),
        )
        .await;
        assert_eq!(r.heard.lock().unwrap().len(), heard + 1, "a read is");
        drop(last);
        // The stream's task sees soon that nobody reads.
        let free = async {
            while place().is_err() {
                tokio::task::yield_now().await
            }
        };
        let free = tokio::time::timeout(Duration::from_secs(5), free).await;
        assert!(free.is_ok(), "a stream that is over left its place");
        assert_eq!(subscribe().await.status(), StatusCode::OK);
    }

    /// A 409 with the word `refused` tells the page that somebody else is
    /// signed in now, and it loads anew: an annex's own 409 never has the word,
    /// whatever the annex says beside it.
    #[tokio::test]
    async fn an_annexs_own_409_is_never_the_relays_refusal() {
        let other = crate::web::OTHER_PERSON_HEADER;
        let words_of_its_own = format!("{RELAY_HEADER}: refused\r\n{other}: true\r\n");
        for status in [200, 409] {
            let r = rig(json_answer(status, "{}", &words_of_its_own)).await;
            let a = read(&r, "/relay/obeya/a").await;
            assert_eq!((a.status().as_u16(), word(&a)), (status, None));
            assert_eq!(a.headers().get(other), None);
        }
    }

    #[tokio::test]
    async fn an_annex_that_does_not_serve_the_framed_version_ends_the_call_reload() {
        let r = rig(json_answer(
            409,
            "{}",
            &format!("{RELAY_HEADER}: reload\r\n"),
        ))
        .await;
        for accept in ["application/json", "text/event-stream"] {
            let a = ask(
                &r,
                call(&r, Method::GET, "/relay/obeya/f/1/live")
                    .header(header::ACCEPT, accept)
                    .header(settings::view::annex::FRAMED_HEADER, FRAMED),
                Vec::new(),
            )
            .await;
            assert_eq!(a.status(), StatusCode::CONFLICT);
            assert_eq!(word(&a), Some("reload"));
            assert_eq!(a.headers().get(crate::web::OTHER_PERSON_HEADER), None);
        }
    }

    /// A view framed from a version the view site no longer serves, a
    /// page loaded before an apply, ends `reload` at the relay, and the
    /// annex is never asked (#2586).
    #[tokio::test]
    async fn a_view_framed_from_a_version_not_served_now_ends_reload_unasked() {
        let r = rig(json_answer(200, "{}", "")).await;
        for (method, accept) in [
            (Method::GET, "application/json"),
            (Method::GET, "text/event-stream"),
            (Method::POST, "application/json"),
        ] {
            let mut req = call(&r, method.clone(), "/relay/obeya/f/1/live")
                .header(header::ACCEPT, accept)
                .header(settings::view::annex::FRAMED_HEADER, "fedcba9876543210");
            if method == Method::POST {
                req = req.header(METHOD_HEADER, "POST");
            }
            let a = ask(&r, req, b"{}".to_vec()).await;
            assert_eq!(a.status(), StatusCode::CONFLICT);
            assert_eq!(word(&a), Some("reload"));
        }
        assert!(r.heard.lock().unwrap().is_empty());
        // The release's tag is no version the site serves either.
        let a = ask(
            &r,
            call(&r, Method::GET, "/relay/obeya/f/1/board")
                .header(settings::view::annex::FRAMED_HEADER, PINNED),
            Vec::new(),
        )
        .await;
        assert_eq!(a.status(), StatusCode::CONFLICT);
        assert!(r.heard.lock().unwrap().is_empty());
    }

    /// Each refusal says `refused` and reaches no door.
    async fn refused(
        r: &Rig,
        req: hyper::http::request::Builder,
        body: Vec<u8>,
        status: StatusCode,
    ) {
        let a = ask(r, req, body).await;
        assert_eq!(a.status(), status);
        assert_eq!(word(&a), Some("refused"));
        assert!(r.heard.lock().unwrap().is_empty());
    }

    /// The page's relay sends its own header, `x-industry-relay: call`, on
    /// every call, which a page of another site cannot send without a
    /// preflight industry never grants. A plain http browser sends neither
    /// `Sec-Fetch-Site` nor `Origin` on a same-origin read, so the header
    /// alone lets it in; a call without it is refused, and so is one whose
    /// `Sec-Fetch-Site` or `Origin` names another site, and a navigation.
    #[tokio::test]
    async fn a_call_is_the_pages_own_by_its_header_and_never_another_sites() {
        let r = rig(json_answer(200, "{}", "")).await;
        let bare = |path: &str| {
            Request::builder()
                .uri(path)
                .header(header::HOST, "industry.tehas")
                .header(header::COOKIE, r.cookie.as_str())
        };
        let path = "/relay/obeya/f/1/board";
        // Without the header, or with another word in it, nothing goes,
        // whatever else the call says.
        for req in [
            bare(path),
            bare(path).header("sec-fetch-site", "same-origin"),
            bare(path).header(header::ORIGIN, LANDING),
            bare(path)
                .header("sec-fetch-site", "same-origin")
                .header(RELAY_HEADER, "reload"),
        ] {
            refused(&r, req, Vec::new(), StatusCode::FORBIDDEN).await;
        }
        // Another site's call with the header, and a navigation.
        for req in [
            bare(path)
                .header(RELAY_HEADER, "call")
                .header("sec-fetch-site", "cross-site"),
            bare(path)
                .header(RELAY_HEADER, "call")
                .header("sec-fetch-site", "same-site"),
            bare(path)
                .header(RELAY_HEADER, "call")
                .header(header::ORIGIN, "http://chat.tehas"),
            bare(path)
                .header(RELAY_HEADER, "call")
                .header("sec-fetch-site", "same-origin")
                .header(header::ORIGIN, "https://evil.example"),
            bare(path)
                .header(RELAY_HEADER, "call")
                .header("sec-fetch-site", "same-origin")
                .header("sec-fetch-mode", "navigate"),
            bare(path)
                .header(RELAY_HEADER, "call")
                .header("sec-fetch-mode", "navigate"),
        ] {
            refused(&r, req, Vec::new(), StatusCode::FORBIDDEN).await;
        }
        // The plain http browser's same-origin read: the header alone.
        let a = ask(&r, bare(path).header(RELAY_HEADER, "call"), Vec::new()).await;
        assert_eq!(a.status(), StatusCode::OK);
        assert_eq!(word(&a), None);
        // The landing site's Origin with the header is the site itself.
        let a = ask(
            &r,
            bare(path)
                .header(RELAY_HEADER, "call")
                .header(header::ORIGIN, LANDING),
            Vec::new(),
        )
        .await;
        assert_eq!(a.status(), StatusCode::OK);
    }

    /// The relay reaches the annex's API root alone, `/api/`: never a path
    /// of the annex's site that industry asks with the same key itself,
    /// its bridge fragment or its view list.
    #[tokio::test]
    async fn the_relay_reaches_the_annexs_api_root_alone() {
        let r = rig(json_answer(200, "{}", "")).await;
        for path in [
            "/relay/obeya/bridge/acme-web.json",
            "/relay/obeya/view-list",
            "/relay/obeya/f/acme/chats",
        ] {
            let a = ask(&r, call(&r, Method::GET, path), Vec::new()).await;
            assert_eq!(a.status(), StatusCode::OK, "{path}");
        }
        let heard: Vec<String> = r
            .heard
            .lock()
            .unwrap()
            .iter()
            .map(|(h, _)| h.lines().next().unwrap().to_owned())
            .collect();
        assert_eq!(
            heard,
            [
                "GET /api/bridge/acme-web.json HTTP/1.1",
                "GET /api/view-list HTTP/1.1",
                "GET /api/f/acme/chats HTTP/1.1",
            ]
        );
    }

    /// An answer's type passes only as one media type, JSON or text, with
    /// parameters; a list, HTML or a look-alike ends the call `failed`, so
    /// no annex can have the landing site draw its markup.
    #[tokio::test]
    async fn an_answer_of_another_type_ends_the_call_failed() {
        for kind in [
            "application/json, text/html",
            "text/plain,text/html",
            "text/html",
            "application/jsonfoo",
            "application/javascript",
            "image/svg+xml",
        ] {
            let answer = format!(
                "HTTP/1.1 200 X\r\nContent-Type: {kind}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            );
            let r = rig(answer.into_bytes()).await;
            let a = ask(
                &r,
                call(&r, Method::GET, "/relay/obeya/f/1/board"),
                Vec::new(),
            )
            .await;
            assert_eq!(a.status(), StatusCode::BAD_GATEWAY, "{kind}");
            assert_eq!(word(&a), Some("failed"), "{kind}");
        }
        for (kind, sent) in [
            ("application/json; charset=utf-8", "application/json"),
            ("Application/JSON", "application/json"),
            ("text/plain; charset=utf-8", "text/plain; charset=utf-8"),
            ("application/problem+json", "application/problem+json"),
        ] {
            let answer = format!(
                "HTTP/1.1 200 X\r\nContent-Type: {kind}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
            );
            let r = rig(answer.into_bytes()).await;
            let a = ask(
                &r,
                call(&r, Method::GET, "/relay/obeya/f/1/board"),
                Vec::new(),
            )
            .await;
            assert_eq!(a.status(), StatusCode::OK, "{kind}");
            assert_eq!(a.headers()[header::CONTENT_TYPE], sent, "{kind}");
        }
    }

    /// A 101, a change of protocol nobody asked for, is no final answer, so
    /// the call ends `failed` and the browser never hears it. The client
    /// skips each other 1xx; `answer_of` would refuse one too.
    #[tokio::test]
    async fn an_answer_that_is_not_final_ends_the_call_failed() {
        let r = rig(b"HTTP/1.1 101 X\r\nConnection: upgrade\r\nUpgrade: x\r\n\r\n".to_vec()).await;
        for stream in [false, true] {
            let mut asked = call(&r, Method::GET, "/relay/obeya/f/1/board");
            if stream {
                asked = asked.header(header::ACCEPT, "text/event-stream");
            }
            let a = ask(&r, asked, Vec::new()).await;
            assert_eq!(a.status(), StatusCode::BAD_GATEWAY, "{stream}");
            assert_eq!(word(&a), Some("failed"), "{stream}");
        }
        for status in [100, 103, 199] {
            let a = answer_of(Relayed::Answer {
                status: StatusCode::from_u16(status).unwrap(),
                kind: None,
                body: Bytes::new(),
            });
            assert_eq!(a.status(), StatusCode::BAD_GATEWAY, "{status}");
            assert_eq!(word(&a), Some("failed"), "{status}");
        }
    }

    /// Every answer of the relay, the annex's, its stream and the route's
    /// own, is sniff free and sandboxed: no browser draws it as a page of
    /// the landing site.
    #[tokio::test]
    async fn every_relayed_answer_is_sniff_free_and_sandboxed() {
        let stream = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\ndata: 1\n\n".to_vec();
        let r = rig(stream).await;
        let streamed = ask(
            &r,
            call(&r, Method::GET, "/relay/obeya/f/1/live")
                .header(header::ACCEPT, "text/event-stream"),
            Vec::new(),
        )
        .await;
        let r = rig(json_answer(200, "{}", "")).await;
        let answered = ask(
            &r,
            call(&r, Method::GET, "/relay/obeya/f/1/board"),
            Vec::new(),
        )
        .await;
        let refusal = ask(
            &r,
            call(&r, Method::GET, "/relay/other/f/1/board"),
            Vec::new(),
        )
        .await;
        for (what, a) in [
            ("stream", streamed),
            ("answer", answered),
            ("refusal", refusal),
        ] {
            assert_eq!(
                a.headers()[header::X_CONTENT_TYPE_OPTIONS],
                "nosniff",
                "{what}"
            );
            assert_eq!(
                a.headers()[header::CONTENT_SECURITY_POLICY],
                "default-src 'none'; sandbox",
                "{what}"
            );
        }
    }

    #[tokio::test]
    async fn a_person_not_signed_in_is_refused() {
        let r = rig(json_answer(200, "{}", "")).await;
        let req = Request::builder()
            .uri("/relay/obeya/f/1/board")
            .header(header::HOST, "industry.tehas")
            .header("sec-fetch-site", "same-origin")
            .header(RELAY_HEADER, "call");
        refused(&r, req, Vec::new(), StatusCode::UNAUTHORIZED).await;
        let req = Request::builder()
            .uri("/relay/obeya/f/1/board")
            .header(header::HOST, "industry.tehas")
            .header("sec-fetch-site", "same-origin")
            .header(RELAY_HEADER, "call")
            .header(header::COOKIE, format!("{}=nope", auth::COOKIE));
        refused(&r, req, Vec::new(), StatusCode::UNAUTHORIZED).await;
    }

    /// Another cookie of the browser in another script leaves ours as it is.
    #[tokio::test]
    async fn a_call_beside_a_cookie_in_another_script_is_signed_in() {
        let r = rig(json_answer(200, "{}", "")).await;
        let both = format!("a=\u{e9}; {}", r.cookie);
        let req = Request::builder()
            .uri("/relay/obeya/f/1/board")
            .header(header::HOST, "industry.tehas")
            .header("sec-fetch-site", "same-origin")
            .header(RELAY_HEADER, "call")
            .header(header::COOKIE, both.as_bytes());
        assert_eq!(ask(&r, req, Vec::new()).await.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn only_a_served_annex_with_its_release_pinned_is_called() {
        let r = rig(json_answer(200, "{}", "")).await;
        for path in [
            "/relay/other/f/1/board",
            "/relay/obeya-view/f/1/board",
            "/relay/Obeya/f/1/board",
        ] {
            refused(
                &r,
                call(&r, Method::GET, path),
                Vec::new(),
                StatusCode::NOT_FOUND,
            )
            .await;
        }
        let off = rig_serving(json_answer(200, "{}", ""), &[]).await;
        refused(
            &off,
            call(&off, Method::GET, "/relay/obeya/f/1/board"),
            Vec::new(),
            StatusCode::NOT_FOUND,
        )
        .await;
    }

    #[tokio::test]
    async fn a_path_that_decodes_to_more_than_a_plain_one_is_refused() {
        let r = rig(json_answer(200, "{}", "")).await;
        for path in [
            "/relay/obeya/",
            "/relay/obeya",
            "/relay/obeya/f/a%5cb",
            "/relay/obeya/f/a%3ab",
            "/relay/obeya/f/a%00b",
            "/relay/obeya/f/a%0ab",
            "/relay/obeya/f/a%7f",
            "/relay/obeya/f/%c2%85",
            "/relay/obeya/f/%zz",
            "/relay/obeya/f/%c3",
            "/relay/obeya/f/a:b",
            "/relay/obeya/f/..;x/b",
            "/relay/obeya/f/.;x/b",
            "/relay/obeya/f/1/board?at=%0a",
            "/relay/obeya/-f/1",
        ] {
            let a = ask(&r, call(&r, Method::GET, path), Vec::new()).await;
            assert_eq!(a.status(), StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(word(&a), Some("refused"), "{path}");
        }
        // The door's own plain-path rule answers first, as the relay's
        // refusal too.
        for path in [
            "/relay/obeya/f/../x",
            "/relay/obeya/f/%2e%2e/x",
            "/relay/obeya/f/%2fx",
            "/relay/obeya/f/%252e/x",
        ] {
            let a = ask(&r, call(&r, Method::GET, path), Vec::new()).await;
            assert_eq!(a.status(), StatusCode::BAD_REQUEST, "{path}");
            assert_eq!(word(&a), Some("refused"), "{path}");
        }
        assert!(r.heard.lock().unwrap().is_empty());
        // A colon or an encoded slash in the query is the query's.
        assert_eq!(
            target("f/1/board", Some("at=10:30&p=a%2Fb")).as_deref(),
            Some("/api/f/1/board?at=10:30&p=a%2Fb")
        );
        assert_eq!(target("f/1/", None).as_deref(), Some("/api/f/1/"));
        assert_eq!(target("f//1", None), None);
    }

    #[tokio::test]
    async fn a_method_version_or_body_the_relay_does_not_send_is_refused() {
        let r = rig(json_answer(200, "{}", "")).await;
        let path = "/relay/obeya/f/1/drafts";
        refused(
            &r,
            call(&r, Method::POST, path),
            b"{}".to_vec(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        refused(
            &r,
            call(&r, Method::POST, path).header(METHOD_HEADER, "TRACE"),
            b"{}".to_vec(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        refused(
            &r,
            call(&r, Method::POST, path).header(METHOD_HEADER, "GET"),
            b"{}".to_vec(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        refused(
            &r,
            call(&r, Method::POST, path).header(METHOD_HEADER, "POST"),
            b"not json".to_vec(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        refused(
            &r,
            call(&r, Method::GET, path).header(settings::view::annex::FRAMED_HEADER, "../1"),
            Vec::new(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        refused(
            &r,
            call(&r, Method::POST, path).header(METHOD_HEADER, "POST"),
            vec![b' '; CALL_MAX + 1],
            StatusCode::PAYLOAD_TOO_LARGE,
        )
        .await;
        // At the cap, a call goes.
        let mut big = vec![b' '; CALL_MAX - 2];
        big.splice(0..0, *b"\"");
        big.push(b'"');
        let a = ask(
            &r,
            call(&r, Method::POST, path).header(METHOD_HEADER, "PUT"),
            big,
        )
        .await;
        assert_eq!(a.status(), StatusCode::OK);
    }

    /// A call whose body stops coming is refused, and its connection closes.
    #[tokio::test]
    async fn a_calls_late_body_closes_its_connection() {
        let r = rig(json_answer(200, "{}", "")).await;
        tokio::time::pause();
        let (_comes, rest) = mpsc::channel(1);
        let late = call(&r, Method::POST, "/relay/obeya/f/1/drafts")
            .header(METHOD_HEADER, "POST")
            .body(axum::body::Body::new(Sse(rest)))
            .unwrap();
        let a = Arc::clone(&r.app).ask_door(late).await;
        assert_eq!(a.status(), StatusCode::BAD_REQUEST);
        assert_eq!(a.headers()[header::CONNECTION], "close");
        assert!(r.heard.lock().unwrap().is_empty(), "the annex heard it");
    }

    /// A call that names one of the relay's own headers twice is refused
    /// and reaches no door, as the annex refuses two framed versions: the
    /// route never reads the first and drops the rest.
    #[tokio::test]
    async fn a_call_that_names_a_relay_header_twice_is_refused() {
        let r = rig(json_answer(200, "{}", "")).await;
        let path = "/relay/obeya/f/1/drafts";
        let framed = settings::view::annex::FRAMED_HEADER;
        refused(
            &r,
            call(&r, Method::GET, path)
                .header(framed, FRAMED)
                .header(framed, FRAMED),
            Vec::new(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        refused(
            &r,
            call(&r, Method::GET, path)
                .header(framed, FRAMED)
                .header(framed, "fedcba9876543210"),
            Vec::new(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        refused(
            &r,
            call(&r, Method::POST, path)
                .header(METHOD_HEADER, "POST")
                .header(METHOD_HEADER, "DELETE"),
            b"{}".to_vec(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        refused(
            &r,
            call(&r, Method::GET, path).header(RELAY_HEADER, "call"),
            Vec::new(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        // One of each goes.
        let a = ask(
            &r,
            call(&r, Method::POST, path)
                .header(METHOD_HEADER, "POST")
                .header(framed, FRAMED),
            b"{}".to_vec(),
        )
        .await;
        assert_eq!(a.status(), StatusCode::OK);
        assert_eq!(word(&a), None);
    }

    const OTHER: &str = "plant-b";
    const OTHER_KEY: &str = "other-key-not-real";

    /// [`rig`] with a second annex, [`OTHER`], served beside Obeya, at a door
    /// of its own that answers `answer`, and what that door heard.
    async fn rig_of_two(obeyas: Vec<u8>, others: Vec<u8>) -> (Rig, Heard) {
        let both = [(settings::view::annex::NAME, PINNED), (OTHER, PINNED)];
        let r = rig_serving(obeyas, &both).await;
        let (at, heard) = door(others).await;
        r.app.annexes_with(BTreeMap::from([(
            OTHER.to_owned(),
            crate::AnnexAccess::new("https://b.example.org".to_owned(), ["acme-web".to_owned()])
                .with_door(at, OTHER_KEY.to_owned()),
        )]));
        (r, heard)
    }

    /// A read that names the person its page was drawn for, as a press does.
    async fn read(r: &Rig, path: &str) -> Response<Out> {
        let named = call(r, Method::GET, path).header(settings::view::annex::LOGIN_HEADER, "jules");
        ask(r, named, Vec::new()).await
    }

    /// The frame session that the next call relayed to `annex` carries, whose
    /// door `heard` it.
    async fn relayed_as(r: &Rig, annex: &str, heard: &Heard) -> String {
        let board = format!("/relay/{annex}/f/acme-web/board");
        let board = call(r, Method::GET, &board);
        assert_eq!(ask(r, board, Vec::new()).await.status(), StatusCode::OK);
        let heard = heard.lock().unwrap();
        header_in(&heard.last().unwrap().0, SESSION_HEADER).unwrap()
    }

    /// A relayed call goes to each annex as the account of the sign-in that
    /// makes it, in the same browser or in another, and the end of the first
    /// one's token is its own alone.
    #[tokio::test]
    async fn a_relayed_call_is_its_own_sign_ins() {
        let obeya = settings::view::annex::NAME;
        for (annex, same_browser) in [(obeya, true), (obeya, false), (OTHER, true), (OTHER, false)]
        {
            let answer = || json_answer(200, "{}", "");
            let (mut r, others) = rig_of_two(answer(), answer()).await;
            let (seat, heard) = match annex == obeya {
                true => (Seat::Obeya, Arc::clone(&r.heard)),
                false => (Seat::Annex(annex), others),
            };
            let auth = Arc::clone(&r.auth);
            let at = now();
            let signs_in = |account: &str, ends, held: Option<&str>| {
                let token = format!("token-of-{account}");
                let p = auth::Person::signed_in("jules".into(), account.into(), token, ends);
                let id = auth.sign_in(LANDING, p, held, at).unwrap();
                format!("{}={id}", auth::COOKIE)
            };
            let account = |frame: &str, at| {
                let p = auth.frame_person(seat, frame, at)?;
                Some(p.account().to_owned())
            };
            let first = signs_in("1", at + 60, None);
            r.cookie = first.clone();
            let one = relayed_as(&r, annex, &heard).await;
            assert_eq!(account(&one, at).as_deref(), Some("1"));
            let second = signs_in("2", i64::MAX, same_browser.then_some(first.as_str()));
            r.cookie = second.clone();
            let two = relayed_as(&r, annex, &heard).await;
            assert_eq!(account(&two, at).as_deref(), Some("2"));
            let ours = account(&one, at).is_some();
            assert_eq!(ours, !same_browser, "the first one's frame");
            if ours {
                r.cookie = first.clone();
                let again = relayed_as(&r, annex, &heard).await;
                assert_eq!(again, one, "each keeps its own");
            }
            assert_eq!(account(&one, at + 61), None, "its token's end");
            assert!(auth.person(Some(&second), at + 61).is_some(), "signed in");
            assert_eq!(account(&two, at + 61).as_deref(), Some("2"));
        }
    }

    /// An annex reads the account of the sign-in that calls, by the session a
    /// relayed call carries and by the one of its own sign-in: asked plainly,
    /// for a factory, and for a ticket of it.
    #[tokio::test]
    async fn who_names_the_account_of_either_session() {
        use tehas_ports::fake::{FakeSite, World};
        use tehas_ports::{AccountKind, Standing};
        let obeya = settings::view::annex::NAME;
        let answer = || json_answer(200, "{}", "");
        let (mut r, others) = rig_of_two(answer(), answer()).await;
        let mut keys = workshop_sync::obeya::AnnexKeys::new();
        for (annex, key) in [(obeya, KEY), (OTHER, OTHER_KEY)] {
            let grants = workshop_sync::obeya::Grants::of_words(&["person"]);
            keys = keys.with_key(annex.to_owned(), key.to_owned());
            keys = keys.with_grants(annex.to_owned(), grants);
        }
        r.app.annex_keys_with(keys);
        r.app.set_known(workshop_sync::Known {
            factories: ["acme-web".to_owned()].into(),
            repos: [("acme-web".to_owned(), "acme/acme-web".to_owned())].into(),
            endpoints: Vec::new(),
        });
        let world =
            World::new()
                .private()
                .with_account("jules", AccountKind::Person, Standing::Write);
        let _ = world.clone().ticket(7, |t| t.title("Issue 7"));
        let site: Arc<dyn tehas_ports::Site> = Arc::new(FakeSite::new(&world));
        r.app
            .keep_tickets(Vec::new(), [("acme-web".to_owned(), site)].into());
        let auth = Arc::clone(&r.auth);
        let mut sessions = Vec::new();
        for account in ["1001", "1002"] {
            let token = format!("token-of-{account}");
            let p = auth::Person::signed_in("jules".into(), account.into(), token, i64::MAX);
            let _ = world.clone().person(p.key(), "jules");
            let id = auth.session_for(p.clone(), now()).unwrap();
            r.cookie = format!("{}={id}", auth::COOKIE);
            for (annex, seat, key, heard) in [
                (obeya, Seat::Obeya, KEY, &r.heard),
                (OTHER, Seat::Annex(OTHER), OTHER_KEY, &others),
            ] {
                let verifier = "v".repeat(43);
                let asked = auth::challenge(&verifier);
                let code = auth.frame_code(seat, &p, &asked, now()).unwrap();
                let own = auth.frame_take(seat, &code, &verifier, now()).unwrap();
                let relayed = relayed_as(&r, annex, heard).await;
                assert_ne!(own, relayed);
                sessions.extend([own, relayed].map(|s| (annex, key, s, account)));
            }
            // The first one's sessions are asked again beside the second one's.
            for (annex, key, session, account) in &sessions {
                for (asked, more) in [
                    ("", vec![]),
                    ("?factory=acme-web", vec!["can_read"]),
                    (
                        "?factory=acme-web&number=7",
                        vec!["can_read", "may_withdraw"],
                    ),
                ] {
                    let who = Request::builder()
                        .uri(format!("/annex/{annex}/who{asked}"))
                        .header(header::HOST, "industry.tehas")
                        .header(settings::view::annex::ANNEX_HEADER, *annex)
                        .header(settings::view::annex::ANNEX_KEY_HEADER, *key)
                        .header(SESSION_HEADER, session);
                    let a = ask(&r, who, Vec::new()).await;
                    let status = a.status();
                    let body = text(a).await;
                    assert_eq!(status, StatusCode::OK, "{annex} {asked}: {body}");
                    let who: serde_json::Value = serde_json::from_str(&body).unwrap();
                    assert_eq!(who["login"], "jules", "{annex} {asked}: {body}");
                    assert_eq!(who["account"], *account, "{annex} {asked}: {body}");
                    for word in more {
                        assert_eq!(who[word], true, "{annex} {asked}: {body}");
                    }
                }
            }
        }
    }

    /// `who` of a factory waits in the line of the person's questions and ends in
    /// its time. By a word that is kept it answers at once, whoever has the turn.
    #[tokio::test(start_paused = true)]
    async fn who_waits_for_a_question_in_its_time_and_for_no_turn_with_a_word() {
        use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Gate, Op, World};
        let r = rig(json_answer(200, "{}", "")).await;
        let grants = workshop_sync::obeya::Grants::of_words(&["person"]);
        let keys = workshop_sync::obeya::AnnexKeys::new();
        let obeya = settings::view::annex::NAME;
        let keys = keys.with_key(obeya.to_owned(), KEY.to_owned());
        r.app
            .annex_keys_with(keys.with_grants(obeya.to_owned(), grants));
        r.app.set_known(workshop_sync::Known {
            factories: ["acme-web".to_owned()].into(),
            repos: [("acme-web".to_owned(), "acme/acme-web".to_owned())].into(),
            endpoints: Vec::new(),
        });
        let person = r.auth.person(Some(&r.cookie), now()).unwrap();
        let world = World::new().private().person(person.key(), "jules");
        let gate = Gate::new();
        let held = Fault::Held(gate);
        let site = Faulty::new(FakeSite::new(&world)).on(Op::CodeHost(CodeHostOp::Facts), held);
        let site: Arc<dyn tehas_ports::Site> = Arc::new(site);
        r.app
            .keep_tickets(Vec::new(), [("acme-web".to_owned(), site)].into());
        let session = relayed_as(&r, obeya, &r.heard).await;
        let who = || {
            let who = Request::builder()
                .uri("/annex/obeya/who?factory=acme-web")
                .header(header::HOST, "industry.tehas")
                .header(settings::view::annex::ANNEX_HEADER, obeya)
                .header(settings::view::annex::ANNEX_KEY_HEADER, KEY)
                .header(SESSION_HEADER, &session);
            let app = Arc::clone(&r.app);
            let who = who.body(Out::from(Vec::new())).unwrap();
            tokio::spawn(async move { app.ask_door(who).await })
        };
        let slow = who();
        tokio::task::spawn_blocking(move || gate.arrived())
            .await
            .unwrap();
        tokio::time::advance(Duration::from_secs(31)).await;
        for _ in 0..100 {
            tokio::task::yield_now().await;
        }
        let ended = slow.is_finished();
        gate.open();
        assert!(ended, "it waits longer than its time");
        let slow = slow.await.unwrap();
        assert_eq!(slow.status(), StatusCode::GATEWAY_TIMEOUT);
        let said: serde_json::Value = serde_json::from_str(&text(slow).await).unwrap();
        assert_eq!(said["status"], 504, "{said}");
        assert!(said["title"].is_string(), "{said}");
        r.app.obeya_kept.let_in("acme-web", person.key());
        let _turn = r.app.rights.turn("acme-web", &person).await;
        let kept = tokio::time::timeout(Duration::from_secs(5), who()).await;
        let kept = kept.expect("it waits for the turn").unwrap();
        assert_eq!(kept.status(), StatusCode::OK);
    }

    /// The word that `who` waited for may be over when it comes. Then it asks
    /// again, and that answer counts from the second question.
    #[tokio::test]
    async fn a_second_question_of_who_counts_from_its_own_time() {
        use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Gate, Op, World};
        let r = rig(json_answer(200, "{}", "")).await;
        let obeya = settings::view::annex::NAME;
        let grants = workshop_sync::obeya::Grants::of_words(&["person"]);
        let keys = workshop_sync::obeya::AnnexKeys::new();
        let keys = keys.with_key(obeya.to_owned(), KEY.to_owned());
        r.app
            .annex_keys_with(keys.with_grants(obeya.to_owned(), grants));
        r.app.set_known(workshop_sync::Known {
            factories: ["acme-web".to_owned()].into(),
            repos: [("acme-web".to_owned(), "acme/acme-web".to_owned())].into(),
            endpoints: Vec::new(),
        });
        let person = r.auth.person(Some(&r.cookie), now()).unwrap();
        let world = World::new().private().person(person.key(), "jules");
        let gate = Gate::new();
        let facts = Op::CodeHost(CodeHostOp::Facts);
        let site = Faulty::new(FakeSite::new(&world)).on(facts, Fault::Held(gate));
        let port: Arc<dyn tehas_ports::Site> = Arc::new(site.clone());
        r.app
            .keep_tickets(Vec::new(), [("acme-web".to_owned(), port)].into());
        let session = relayed_as(&r, obeya, &r.heard).await;
        // The first question's word is over as soon as it is here.
        super::super::reader::tests::set_now(now() - 2 * ticket_acts::KEEP);
        let who = Request::builder()
            .uri("/annex/obeya/who?factory=acme-web")
            .header(header::HOST, "industry.tehas")
            .header(settings::view::annex::ANNEX_HEADER, obeya)
            .header(settings::view::annex::ANNEX_KEY_HEADER, KEY)
            .header(SESSION_HEADER, &session);
        let (app, who) = (Arc::clone(&r.app), who.body(Out::from(Vec::new())).unwrap());
        let asked = tokio::spawn(async move { app.ask_door(who).await });
        tokio::task::spawn_blocking(move || gate.arrived())
            .await
            .unwrap();
        let first = now();
        while now() == first {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let second = now();
        gate.open();
        assert_eq!(asked.await.unwrap().status(), StatusCode::OK);
        assert_eq!(site.calls(facts), 2);
        let (at, may) = r.app.obeya_kept.may_read("acme-web", person.key()).unwrap();
        assert!(may && at >= second, "{at} is before {second}");
    }

    fn heads(heard: &Heard) -> Vec<String> {
        let heard = heard.lock().unwrap();
        heard.iter().map(|(head, _)| head.clone()).collect()
    }

    #[tokio::test]
    async fn each_annexs_calls_reach_its_own_plant_alone() {
        let (r, others_heard) = rig_of_two(
            json_answer(200, r#"{"of":"first"}"#, ""),
            json_answer(200, r#"{"of":"other"}"#, ""),
        )
        .await;
        let a = read(&r, "/relay/plant-b/f/acme-web/board").await;
        assert_eq!(text(a).await, r#"{"of":"other"}"#);
        assert!(heads(&r.heard).is_empty(), "Obeya heard another's call");
        let a = read(&r, "/relay/obeya/f/acme-web/board").await;
        assert_eq!(text(a).await, r#"{"of":"first"}"#);
        let (obeyas, others) = (heads(&r.heard), heads(&others_heard));
        assert_eq!((obeyas.len(), others.len()), (1, 1));
        let key = settings::view::annex::ANNEX_KEY_HEADER;
        for (head, host, its) in [
            (&obeyas[0], "plant.example.org", KEY),
            (&others[0], "b.example.org", OTHER_KEY),
        ] {
            assert_eq!(header_in(head, "host").as_deref(), Some(host));
            assert_eq!(header_in(head, key).as_deref(), Some(its));
            // The person is the session's alone: no annex is told a login.
            assert_eq!(
                header_in(head, settings::view::annex::LOGIN_HEADER),
                None,
                "{head}"
            );
        }
        // A press that names its person hands the annex nothing of it either,
        // however the browser writes the header.
        let press = |as_: &str| {
            let named = settings::view::annex::LOGIN_HEADER.to_uppercase();
            let account = crate::web::ACCOUNT_HEADER.to_uppercase();
            call(&r, Method::POST, "/relay/plant-b/a")
                .header(METHOD_HEADER, "POST")
                .header(named, as_)
                .header(account, "1")
        };
        let a = ask(&r, press("jules"), b"{}".to_vec()).await;
        assert_eq!(a.status(), StatusCode::OK);
        let last = heads(&others_heard).pop().unwrap();
        assert!(last.starts_with("POST /api/a "), "{last}");
        for gone in ["login", crate::web::ACCOUNT_HEADER] {
            assert!(!last.to_ascii_lowercase().contains(gone), "{gone}: {last}");
        }
        // One made as somebody else is refused before the annex hears of it.
        let before = heads(&others_heard).len();
        let a = ask(&r, press("robin"), b"{}".to_vec()).await;
        assert_eq!(
            (a.status(), word(&a)),
            (StatusCode::CONFLICT, Some("refused"))
        );
        assert_eq!(a.headers()[crate::web::OTHER_PERSON_HEADER], "true");
        // So is a view's read on a page of somebody else's.
        let named = settings::view::annex::LOGIN_HEADER;
        let a = call(&r, Method::GET, "/relay/plant-b/a").header(named, "robin");
        let a = ask(&r, a, Vec::new()).await;
        assert_eq!(
            (a.status(), word(&a)),
            (StatusCode::CONFLICT, Some("refused"))
        );
        assert_eq!(heads(&others_heard).len(), before);
        // Each session is the person's at that annex and at no other.
        let session = |head: &str| header_in(head, SESSION_HEADER).unwrap();
        let (at_obeya, at_other) = (session(&obeyas[0]), session(&others[0]));
        let alive = |seat, id: &str| r.auth.frame_alive(seat, id, now());
        assert!(alive(Seat::Obeya, &at_obeya) && !alive(Seat::Annex(OTHER), &at_obeya));
        assert!(alive(Seat::Annex(OTHER), &at_other) && !alive(Seat::Obeya, &at_other));
    }

    #[tokio::test]
    async fn a_session_is_kept_by_person_and_annex_and_a_sign_out_ends_both() {
        let ok = || json_answer(200, "{}", "");
        let (r, others) = rig_of_two(ok(), ok()).await;
        for path in ["/relay/plant-b/a", "/relay/obeya/a"].repeat(2) {
            assert_eq!(read(&r, path).await.status(), StatusCode::OK, "{path}");
        }
        // Another person's call at the same annex, and then jules's again.
        let robin = auth::Person::new("robin".into(), "gho_other".into());
        let robin = r.auth.session_for(robin, now()).unwrap();
        let robins = Request::get("/relay/plant-b/a")
            .header(header::HOST, "industry.tehas")
            .header(header::COOKIE, format!("{}={robin}", auth::COOKIE))
            .header("sec-fetch-site", "same-origin")
            .header(RELAY_HEADER, "call");
        assert_eq!(ask(&r, robins, Vec::new()).await.status(), StatusCode::OK);
        read(&r, "/relay/plant-b/a").await;
        let sessions = |heard: &Heard| -> Vec<String> {
            let of = |head: &String| header_in(head, SESSION_HEADER).unwrap();
            heads(heard).iter().map(of).collect()
        };
        let (at_obeya, at_other) = (sessions(&r.heard), sessions(&others));
        assert_eq!(at_obeya[0], at_obeya[1], "one annex's call ended another's");
        assert_eq!(at_other[0], at_other[1], "one annex's call ended another's");
        assert_ne!(at_other[2], at_other[0], "two people on one session");
        assert_eq!(
            at_other[3], at_other[0],
            "one person's call ended another's"
        );
        r.auth.sign_out(Some(&r.cookie), now());
        assert!(!r.auth.frame_alive(Seat::Obeya, &at_obeya[0], now()));
        assert!(!r.auth.frame_alive(Seat::Annex(OTHER), &at_other[0], now()));
    }

    #[tokio::test]
    async fn an_annex_that_is_down_or_shut_leaves_the_others_calls_working() {
        let (r, _) = rig_of_two(json_answer(200, "{}", ""), Vec::new()).await;
        let down = read(&r, "/relay/plant-b/a").await;
        assert_eq!(word(&down), Some("down"));
        assert_eq!(read(&r, "/relay/obeya/a").await.status(), StatusCode::OK);
        // Served, and its door shut at the start: its calls are refused, and
        // go to nobody else's.
        let both = [(settings::view::annex::NAME, PINNED), (OTHER, PINNED)];
        let r = rig_serving(json_answer(200, "{}", ""), &both).await;
        let shut = read(&r, "/relay/plant-b/a").await;
        assert_eq!(shut.status(), StatusCode::NOT_FOUND);
        assert_eq!(word(&shut), Some("refused"));
        assert!(heads(&r.heard).is_empty());
    }

    /// An annex with a tag and an open door whose view site this run does
    /// not serve, as one on for no factory, is not relayed to.
    #[tokio::test]
    async fn an_annex_whose_view_site_is_not_served_is_not_relayed_to() {
        let name = settings::view::annex::NAME;
        let tags = [name, OTHER].map(|a| (a.to_owned(), PINNED.to_owned()));
        let pins = super::super::annex_view::Pins::fixed(tags.into());
        let served = ViewListAnnexes(Vec::new(), [name.to_owned()].into(), Some(pins));
        let r = rig_of(json_answer(200, "{}", ""), served).await;
        let (at, heard) = door(json_answer(200, "{}", "")).await;
        let access = crate::AnnexAccess::new("https://b.example.org".to_owned(), []);
        let access = access.with_door(at, OTHER_KEY.to_owned());
        r.app.annexes_with([(OTHER.to_owned(), access)].into());
        let a = read(&r, "/relay/plant-b/a").await;
        assert_eq!(
            (a.status(), word(&a)),
            (StatusCode::NOT_FOUND, Some("refused"))
        );
        assert!(heads(&heard).is_empty() && heads(&r.heard).is_empty());
    }

    /// An annex that takes the call and says nothing holds up its own caller
    /// and nobody else's.
    #[tokio::test]
    async fn an_annex_that_is_slow_leaves_the_others_calls_working() {
        let silent = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = silent.local_addr().unwrap();
        let both = [(settings::view::annex::NAME, PINNED), (OTHER, PINNED)];
        let r = rig_serving(json_answer(200, "{}", ""), &both).await;
        r.app.annexes_with(BTreeMap::from([(
            OTHER.to_owned(),
            crate::AnnexAccess::new("https://b.example.org".to_owned(), ["acme-web".to_owned()])
                .with_door(at, OTHER_KEY.to_owned()),
        )]));
        let slow = read(&r, "/relay/plant-b/a");
        tokio::pin!(slow);
        // The slow call is under way: its annex has it and says nothing.
        let (_held, _) = tokio::select! {
            _ = &mut slow => panic!("a silent annex answered"),
            got = silent.accept() => got.unwrap(),
        };
        let quick = tokio::time::timeout(CALL_TIMEOUT / 3, read(&r, "/relay/obeya/a"));
        tokio::select! {
            _ = &mut slow => panic!("a silent annex answered"),
            a = quick => assert_eq!(a.expect("Obeya waited").status(), StatusCode::OK),
        }
    }

    /// A body whose one part comes when it is sent.
    struct Late(Option<tokio::sync::oneshot::Receiver<Bytes>>);

    impl hyper::body::Body for Late {
        type Data = Bytes;
        type Error = Infallible;

        fn poll_frame(
            mut self: std::pin::Pin<&mut Self>,
            cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<Option<Result<hyper::body::Frame<Bytes>, Infallible>>> {
            let Some(rx) = &mut self.0 else {
                return std::task::Poll::Ready(None);
            };
            std::pin::Pin::new(rx).poll(cx).map(|part| {
                self.0 = None;
                part.ok().map(|p| Ok(hyper::body::Frame::data(p)))
            })
        }
    }

    /// A call whose body is whole only once the person has signed out goes to
    /// no annex, and makes no session there.
    #[tokio::test]
    async fn a_call_is_asked_again_when_its_body_is_whole() {
        for signed_out in [false, true] {
            let r = rig(json_answer(200, "{}", "")).await;
            let (tx, rx) = tokio::sync::oneshot::channel();
            let body = Out::new(Late(Some(rx)));
            let req =
                call(&r, Method::POST, "/relay/obeya/f/1/queue").header(METHOD_HEADER, "POST");
            let asked = Arc::clone(&r.app).ask_door(req.body(body).unwrap());
            let asked = tokio::spawn(asked);
            tokio::time::sleep(Duration::from_millis(100)).await;
            if signed_out {
                r.auth.sign_out(Some(&r.cookie), now());
            }
            tx.send(Bytes::from_static(b"{}")).unwrap();
            let a = asked.await.unwrap();
            let (status, calls) = if signed_out { (401, 0) } else { (200, 1) };
            assert_eq!(a.status(), status);
            assert_eq!(heads(&r.heard).len(), calls);
            if signed_out {
                assert_eq!(word(&a), Some("refused"));
            }
        }
    }

    /// An annex the workshop was given no address of is not asked at all:
    /// neither its key nor a session of the person leaves. The boot gives
    /// none beside Obeya's while the host's proxy has no site for another
    /// annex (#3224), as it would hand the call to another container.
    #[tokio::test]
    async fn an_annex_with_no_address_is_sent_nothing() {
        let both = [(settings::view::annex::NAME, PINNED), (OTHER, PINNED)];
        let r = rig_serving(json_answer(200, "{}", ""), &both).await;
        r.app.annexes_with(BTreeMap::from([(
            OTHER.to_owned(),
            crate::AnnexAccess::new("https://b.example.org".to_owned(), ["acme-web".to_owned()]),
        )]));
        let a = read(&r, "/relay/plant-b/a").await;
        assert_eq!(a.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(word(&a), Some("down"));
        assert!(heads(&r.heard).is_empty(), "the call went to Obeya's door");
    }

    #[tokio::test]
    async fn an_annex_that_cannot_be_reached_ends_the_call_down() {
        let r = rig(Vec::new()).await;
        // The door closes with no answer.
        let a = ask(
            &r,
            call(&r, Method::GET, "/relay/obeya/f/1/board"),
            Vec::new(),
        )
        .await;
        assert_eq!(a.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(word(&a), Some("down"));
        // No door at all: nothing is asked.
        let d = testing::TestDir::new("workshop-relay-nodoor");
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        app.sign_in_with(Arc::clone(&r.auth));
        app.obeya_with(ObeyaAccess::new(PLANT.to_owned(), KEY.to_owned()));
        app.view_list_annexes(ViewListAnnexes::serving(&[(
            settings::view::annex::NAME,
            PINNED,
        )]));
        let a = app
            .ask_door(
                call(&r, Method::GET, "/relay/obeya/f/1/board")
                    .body(Out::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(a.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(word(&a), Some("down"));
    }

    #[test]
    fn each_way_the_ask_fails_has_its_word() {
        let w = |r: Raw| {
            let a = answer_of(Relayed::Failed(r));
            (
                a.status().as_u16(),
                a.headers()[RELAY_HEADER].to_str().unwrap().to_owned(),
            )
        };
        assert_eq!(w(Raw::Timeout), (504, "down".to_owned()));
        assert_eq!(w(Raw::Refused), (502, "down".to_owned()));
        assert_eq!(w(Raw::NoDoor), (502, "down".to_owned()));
        assert_eq!(w(Raw::CannotAsk), (502, "down".to_owned()));
        assert_eq!(w(Raw::BrokenBody), (502, "down".to_owned()));
        assert_eq!(w(Raw::TooLarge), (502, "failed".to_owned()));
        let reload = answer_of(Relayed::Reload);
        assert_eq!(reload.headers()[RELAY_HEADER], "reload");
        // An answer's type passes only when it is JSON or text, as the
        // relay spells it; an empty answer needs none.
        let typed = |k: Option<&'static str>, body: &'static [u8]| {
            let a = answer_of(Relayed::Answer {
                status: StatusCode::OK,
                kind: k.map(HeaderValue::from_static),
                body: Bytes::from_static(body),
            });
            (
                a.headers().get(RELAY_HEADER).cloned(),
                a.headers().get(header::CONTENT_TYPE).cloned(),
            )
        };
        assert_eq!(
            typed(Some("application/json; charset=utf-8"), b"{}"),
            (None, Some(HeaderValue::from_static("application/json")))
        );
        assert_eq!(
            typed(Some("text/plain"), b"x"),
            (
                None,
                Some(HeaderValue::from_static("text/plain; charset=utf-8"))
            )
        );
        assert_eq!(typed(None, b""), (None, None));
        for bad in [Some("text/html"), Some("application/javascript"), None] {
            assert_eq!(
                typed(bad, b"x").0,
                Some(HeaderValue::from_static("failed")),
                "{bad:?}"
            );
        }
    }

    /// A stream's head waits on the annex's checks of the person, as a
    /// call does, and those may ask industry's door with a cold cache, so
    /// the relay gives it no less time than a call and never ends a stream
    /// `down` while the annex is still asking.
    #[test]
    fn a_streams_head_has_no_less_time_than_a_call() {
        assert!(STREAM_TIMEOUT >= CALL_TIMEOUT);
    }

    #[test]
    fn a_framed_version_is_the_elements_word() {
        for ok in ["2.0.0", "2.0.0-rc.3", "1.0.0+build.1", "a"] {
            assert!(framed_word(ok), "{ok}");
        }
        for bad in ["", ".1", "../1", "1/2", "1 2", &"1".repeat(65)] {
            assert!(!framed_word(bad), "{bad}");
        }
    }

    /// The page's relay names the route's headers as their owners do: it
    /// cannot import a Rust constant, so this holds its copies equal. The
    /// relay is the Interface's file, read as the workshop serves it.
    #[test]
    fn the_pages_relay_names_the_routes_headers_as_their_owners() {
        use crate::ui::assets;
        let served = |path: &str| {
            let file = assets::FILES.iter().find(|a| a.path == path);
            std::str::from_utf8(file.expect("it is served").bytes).unwrap()
        };
        let wire = served(assets::SHELL_RELAY_WIRE_JS);
        for (name, value) in [
            ("RELAY_HEADER", RELAY_HEADER),
            ("METHOD_HEADER", METHOD_HEADER),
            ("FRAMED_HEADER", settings::view::annex::FRAMED_HEADER),
        ] {
            let line = format!("export const {name} = \"{value}\";");
            assert!(wire.contains(&line), "{line}");
        }
        assert!(wire.contains(&format!("const ROUTE = \"/{SEGMENT}/\";")));
        // The person a press names, which every page writes in one way.
        for (name, value) in [
            ("LOGIN_HEADER", settings::view::annex::LOGIN_HEADER),
            ("ACCOUNT_HEADER", crate::web::ACCOUNT_HEADER),
        ] {
            let line = format!("export const {name} = \"{value}\";");
            assert!(served(assets::PAGE_PRESS_WIRE_JS).contains(&line), "{line}");
        }
        // Each header of industry's that a script looks for on an answer is one that
        // an answer here has. So the pages of a later pin that go by another one
        // turn this red.
        let said = [RELAY_HEADER, crate::web::OTHER_PERSON_HEADER];
        let scripts = assets::FILES.iter().filter(|a| a.path.ends_with(".js"));
        let scripts: Vec<_> = scripts.map(|a| served(a.path)).collect();
        let mut looked_for = 0;
        for script in &scripts {
            for (_, rest) in script
                .match_indices("headers.get(")
                .map(|(at, m)| script.split_at(at + m.len()))
            {
                let name = rest.split(')').next().unwrap();
                let set = format!("const {name} = \"");
                let value = match name.strip_prefix('"') {
                    Some(value) => value.trim_end_matches('"'),
                    None => {
                        let of = scripts.iter().find_map(|s| s.split_once(&set));
                        of.unwrap_or_else(|| panic!("{name} is no constant")).1
                    }
                };
                let value = value.split('"').next().unwrap();
                if value.starts_with("x-industry-") {
                    assert!(said.contains(&value), "no answer here says {value}");
                    looked_for += 1;
                }
            }
        }
        assert!(looked_for > 0);
    }
}
