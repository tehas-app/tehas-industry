//! The relay of a framed annex view (docs/specs/2026-12-01-ui-layer.md,
//! section 7.4). The Interface's program has the page's side of it,
//! `/relay/<annex>/<path>` on the landing site: it knows the page's own call and
//! the person's session. What it asks here ([`program`]) is checked again: that
//! the annex is one this workshop serves now, with a release pinned and on for a
//! factory, and that the path decodes once to a plain one. Then the call goes to
//! the annex's API root, [`API_ROOT`], over the annex's own door, with the annex
//! key and a frame session of the person, as the annex's own calls of the workshop
//! carry them, through the one ask of the door ([`ask::relay_door`]). Nothing goes
//! on but the method, the path, the factory and the JSON body. The framed version
//! is the view site's own word, its `/_v/<version>/`: a call framed from a version
//! the site no longer serves ends `reload` here, and the annex is told the release
//! the view was framed from, the tag the settings pin, which it holds to its own
//! version.
//!
//! What the relay says itself it says in [`RELAY_HEADER`], as the word the
//! view's call ends with: `refused` (signed out, an annex not served, a path,
//! method, version or body the relay does not send), `down` (the annex cannot be
//! reached in time), `reload` (the view site or the annex does not serve the framed
//! version) or `failed` (an answer over the view's cap, of a type the relay does
//! not pass on, or a 101). Every other answer is the annex's own, its status and
//! body passed on with JSON or text as the relay spells it, or its event stream as
//! it comes. Every answer is sniff free and sandboxed ([`ANSWER_POLICY`]).

use std::time::Duration;

use super::ask::{self, Raw, Relay, Relayed};
use super::*;

mod program;
pub(crate) use program::{Ended, nobody, read_away};

/// The header the route says its own outcome in, the word a view's call
/// ends with. An answer without it is the annex's.
pub(crate) use settings::view::annex::RELAY_HEADER;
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
/// The methods of a write.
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
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Gate, Op, World};
    use tehas_ports::{AccountKind, Site, Standing};
    use workshop_sync::obeya::{AnnexKeys, Grants, ObeyaAccess};

    use super::*;

    const OBEYA: &str = settings::view::annex::NAME;
    const OTHER: &str = "plant-b";
    const WEB: &str = "acme-web";

    /// The key of `annex`.
    fn key_of(annex: &str) -> String {
        format!("{annex}-key-not-real")
    }

    /// A workshop whose factory [`WEB`] is reached through `site`, with two
    /// annexes that are on for it.
    struct Rig {
        app: Arc<App>,
        _dir: testing::TestDir,
    }

    fn rig(site: Arc<dyn Site>) -> Rig {
        let dir = testing::TestDir::new("workshop-who");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let app = App::new(store, broadcast::channel(16).0, Vec::new());
        app.sign_in_with(Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        })));
        let access = ObeyaAccess::new("http://obeya.tehas".to_owned(), key_of(OBEYA));
        app.obeya_with(access.with_factories([WEB.to_owned()]));
        let other = crate::AnnexAccess::new("http://b.tehas".to_owned(), [WEB.to_owned()]);
        app.annexes_with([(OTHER.to_owned(), other)].into());
        let mut keys = AnnexKeys::new();
        for annex in [OBEYA, OTHER] {
            keys = keys.with_key(annex.to_owned(), key_of(annex));
            keys = keys.with_grants(annex.to_owned(), Grants::of_words(&["person"]));
        }
        app.annex_keys_with(keys);
        app.set_known(Known {
            factories: [WEB.to_owned()].into(),
            repos: [(WEB.to_owned(), "acme/acme-web".to_owned())].into(),
            endpoints: Vec::new(),
        });
        app.keep_tickets(Vec::new(), [(WEB.to_owned(), site)].into());
        Rig { app, _dir: dir }
    }

    fn jules(account: &str) -> auth::Person {
        let token = format!("token-of-{account}");
        auth::Person::signed_in("jules".into(), account.into(), token, i64::MAX)
    }

    impl Rig {
        /// The handle of a new sign-in of `person`.
        fn open(&self, person: auth::Person) -> String {
            let handle = self.app.people.open(person, Moment::now());
            handle.unwrap().expose().to_owned()
        }

        /// The session that a relayed call of `handle` carries to `annex`.
        fn relayed(&self, handle: &str, annex: &str) -> String {
            let session = self.app.people.frame_for(handle, annex, Moment::now());
            session.unwrap().expose().to_owned()
        }

        /// `annex` asks who has `session` there, with `more` of a query.
        fn who(
            &self,
            annex: &str,
            session: &str,
            more: &str,
        ) -> impl Future<Output = Response<Out>> + Send + 'static {
            let who = Request::get(format!("/annex/{annex}/who{more}"))
                .header(header::HOST, "industry.tehas")
                .header(settings::view::annex::ANNEX_HEADER, annex)
                .header(settings::view::annex::ANNEX_KEY_HEADER, key_of(annex))
                .header(SESSION_HEADER, session)
                .body(axum::body::Body::empty())
                .unwrap();
            let app = Arc::clone(&self.app);
            async move { app.keyed(who).await.expect("a call of an annex") }
        }
    }

    async fn read(answer: Response<Out>) -> (StatusCode, Value) {
        let status = answer.status();
        let body = answer.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap())
    }

    /// An annex reads the account of the sign-in that calls, by the session a
    /// relayed call carries and by the one of its own sign-in: asked plainly,
    /// for a factory, and for a ticket of it.
    #[tokio::test]
    async fn who_names_the_account_of_either_session() {
        let world =
            World::new()
                .private()
                .with_account("jules", AccountKind::Person, Standing::Write);
        let _ = world.clone().ticket(7, |t| t.title("Issue 7"));
        let r = rig(Arc::new(FakeSite::new(&world)));
        let people = Arc::clone(&r.app.people);
        let mut sessions = Vec::new();
        for account in ["1001", "1002"] {
            let p = jules(account);
            let _ = world.clone().person(p.key(), "jules");
            let handle = r.open(p);
            for annex in [OBEYA, OTHER] {
                let (verifier, now) = ("v".repeat(43), Moment::now());
                let asked = auth::challenge(&verifier);
                let code = people.frame_code(&handle, annex, &asked, now).unwrap();
                let own = people.frame_take(annex, code.expose(), &verifier, now);
                let own = own.unwrap().expose().to_owned();
                let relayed = r.relayed(&handle, annex);
                assert_ne!(own, relayed);
                sessions.extend([own, relayed].map(|s| (annex, s, account)));
            }
            // The first one's sessions are asked again beside the second one's.
            for (annex, session, account) in &sessions {
                for (asked, more) in [
                    ("", vec![]),
                    ("?factory=acme-web", vec!["can_read"]),
                    (
                        "?factory=acme-web&number=7",
                        vec!["can_read", "may_withdraw"],
                    ),
                ] {
                    let (status, who) = read(r.who(annex, session, asked).await).await;
                    assert_eq!(status, StatusCode::OK, "{annex} {asked}: {who}");
                    assert_eq!(who["login"], "jules", "{annex} {asked}: {who}");
                    assert_eq!(who["account"], *account, "{annex} {asked}: {who}");
                    for word in more {
                        assert_eq!(who[word], true, "{annex} {asked}: {who}");
                    }
                }
            }
        }
    }

    /// `who` of a factory waits in the line of the person's questions and ends in
    /// its time. By a word that is kept it answers at once, whoever has the turn.
    #[tokio::test(start_paused = true)]
    async fn who_waits_for_a_question_in_its_time_and_for_no_turn_with_a_word() {
        let person = jules("1001");
        let world = World::new().private().person(person.key(), "jules");
        let gate = Gate::new();
        let held = Fault::Held(gate);
        let site = Faulty::new(FakeSite::new(&world)).on(Op::CodeHost(CodeHostOp::Facts), held);
        let r = rig(Arc::new(site));
        let session = r.relayed(&r.open(person.clone()), OBEYA);
        let who = || tokio::spawn(r.who(OBEYA, &session, "?factory=acme-web"));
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
        let (status, said) = read(slow.await.unwrap()).await;
        assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
        assert_eq!(said["status"], 504, "{said}");
        assert!(said["title"].is_string(), "{said}");
        r.app.obeya_kept.let_in(WEB, person.key());
        let _turn = r.app.rights.turn(WEB, &person).await;
        let kept = tokio::time::timeout(Duration::from_secs(5), who()).await;
        let kept = kept.expect("it waits for the turn").unwrap();
        assert_eq!(kept.status(), StatusCode::OK);
    }

    /// The word that `who` waited for may be over when it comes. Then it asks
    /// again, and that answer counts from the second question.
    #[tokio::test]
    async fn a_second_question_of_who_counts_from_its_own_time() {
        let person = jules("1001");
        let world = World::new().private().person(person.key(), "jules");
        let gate = Gate::new();
        let facts = Op::CodeHost(CodeHostOp::Facts);
        let site = Faulty::new(FakeSite::new(&world)).on(facts, Fault::Held(gate));
        let r = rig(Arc::new(site.clone()));
        let session = r.relayed(&r.open(person.clone()), OBEYA);
        // The first question's word is over as soon as it is here.
        super::super::reader::tests::set_now(now() - 2 * ticket_acts::KEEP);
        let asked = tokio::spawn(r.who(OBEYA, &session, "?factory=acme-web"));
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
        let (at, may) = r.app.obeya_kept.may_read(WEB, person.key()).unwrap();
        assert!(may && at >= second, "{at} is before {second}");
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
        for bad in [
            Some("text/html"),
            Some("application/javascript"),
            Some("application/jsonfoo"),
            // A list, whichever type is the first.
            Some("application/json, text/html"),
            Some("application/json;a=b, text/html"),
            Some("text/plain,text/html"),
            None,
        ] {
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
}
