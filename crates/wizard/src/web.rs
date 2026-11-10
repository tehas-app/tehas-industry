//! The wizard's HTTP side: the page each factory's dashboard frames, and the
//! JSON API under `/api/<factory>/` the page calls.
//!
//! Every API call but `session` carries the frame's session in
//! `X-Industry-Session`, and the workshop says who it is (`/wizard/who`) before
//! anything else is read. Drafts are found by (factory, login): another
//! person's draft is not there, so it is a 404 and not a 403. Nothing here
//! writes to GitHub. Filing asks the workshop, which files as the person.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use concierge::model::Model;
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Frame};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use serde_json::{Value, json};
use settings::WizardLimits;
use tokio::sync::mpsc;

use crate::decide::{self, DraftRow, Kind, Refusal, Visibility};
use crate::store::{Stale, Store, Who};
use crate::tools::Tools;
use crate::turn;
use crate::workshop::{self, Workshop};

pub type Out = BoxBody<Bytes, Infallible>;

const BODY_MAX: usize = 64 << 10;
const STREAM_POLL: Duration = Duration::from_millis(300);
const STREAM_KEEP: Duration = Duration::from_secs(15);
/// A stream ends after this, and the page opens another.
const STREAM_LIFE: Duration = Duration::from_secs(600);
/// How often a stream asks the workshop again whether the session still stands.
const STREAM_WHO: Duration = Duration::from_secs(60);

pub const NO_READ: &str = "You can't see this project on GitHub.";
pub const SIGN_IN: &str = "Sign in to carry on. Your drafts are kept.";
pub const STALE: &str = "This draft changed in another tab. It has been loaded again.";
pub const NOT_FOUND: &str = "There is no such draft.";
pub const BUSY: &str = "Wait for the answer first.";
pub const BUSY_FILE: &str = "Wait for the reply, then review the ticket again.";
pub const FILED: &str = "This ticket was filed. It carries on on its page.";
pub const NOTHING_TO_FILE: &str = "There is no ticket to file yet.";
pub const COUNT_CHANGED: &str = "The number of drafts changed. Look at the list again.";
pub const WORKSHOP_DOWN: &str = "The wizard cannot reach the sign-in just now. Try again soon.";

fn cannot_file(repo: &str) -> String {
    format!("You can't open issues on {repo}, so a ticket can't be filed from here.")
}

/// One factory the wizard serves.
pub struct Site {
    pub tools: Tools,
    /// The one origin that may frame this factory's page.
    pub dashboard: Option<String>,
}

/// Who the workshop says the session is.
struct Person {
    login: String,
    can_file: bool,
    visibility: Visibility,
}

pub struct App<M> {
    model: M,
    store: Store,
    workshop: Workshop,
    sites: BTreeMap<String, Site>,
    limits: WizardLimits,
    clock: Box<dyn Fn() -> i64 + Send + Sync>,
    /// The drafts a turn is running on, one turn each.
    running: Mutex<HashSet<i64>>,
    /// One lock per draft, held from reading it to marking it filed, so two
    /// presses on one draft file once.
    filing: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn full(status: StatusCode, kind: &'static str, body: impl Into<Bytes>) -> Response<Out> {
    let mut r = Response::new(Full::new(body.into()).boxed());
    *r.status_mut() = status;
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
    );
    r
}

fn answer(status: StatusCode, v: &Value) -> Response<Out> {
    full(status, "application/json", v.to_string())
}

fn error(status: StatusCode, why: &str) -> Response<Out> {
    answer(status, &json!({ "error": why }))
}

fn not_found() -> Response<Out> {
    error(StatusCode::NOT_FOUND, NOT_FOUND)
}

fn broken(e: &str) -> Response<Out> {
    // The store's words name no person and no text, so they may be logged.
    eprintln!("industry-wizard: {e}");
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Something went wrong. Your draft is kept.",
    )
}

/// The page of one factory, with `{{factory}}` and `{{landing}}` to fill.
const PAGE: &str = include_str!("../assets/wizard.html");
const SCRIPT: &str = include_str!("../assets/wizard.js");
/// The stream reader the ticket page shares, kept with the workshop's assets
/// so there is one copy.
const STREAM: &str = include_str!("../../workshop/assets/stream.js");
/// The helpers every page script shares, kept with the workshop's assets too.
const KIT: &str = include_str!("../../workshop/assets/kit.js");
const STYLE: &str = include_str!("../assets/wizard.css");

/// `s` as it may stand in an HTML attribute.
fn escaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Where the page links an open issue the wizard offers to go to instead,
/// with `{n}` for its number: the ticket page on the factory's own site
/// (spec `docs/specs/2026-11-08-host-bridge.md`), as the workshop's pages
/// link a ticket, or, when the landing site gives no factory site, the issue
/// on GitHub. Empty when neither is a safe address, and the page then offers
/// no link.
pub fn issue_link(factory: &str, repo: &str, landing: &str) -> String {
    let site = settings::is_name(factory)
        .then(|| settings::dashboard_origin(landing.trim_end_matches('/'), factory))
        .flatten()
        .filter(|o| settings::is_origin(o));
    match site {
        Some(origin) => format!("{origin}/host/ticket/{{n}}"),
        // A dot in a segment could walk the link off GitHub's repository.
        None if settings::is_repo(repo) && repo.split('/').all(|part| !part.contains('.')) => {
            format!("https://github.com/{repo}/issues/{{n}}")
        }
        None => String::new(),
    }
}

/// A factory's page: its script and styles from here alone, and framed
/// only by its own dashboard. Without one, by nothing. The page is told
/// the landing site's origin, the one its sign-in code may come from, the
/// workshop's chat site beside it, whose ticket pages it frames after
/// filing, and where an existing issue opens, and nothing else.
fn page(factory: &str, site: &Site, landing: &str) -> Response<Out> {
    let dashboard = site.dashboard.as_deref();
    let issue = issue_link(factory, &site.tools.repo, landing);
    let ancestors = dashboard.unwrap_or("'none'");
    let tickets = settings::dashboard_origin(landing, settings::CHAT_NAME)
        .filter(|t| settings::is_origin(t))
        .unwrap_or_default();
    let frames = if tickets.is_empty() {
        String::new()
    } else {
        format!("frame-src {tickets}; ")
    };
    let csp = format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
         connect-src 'self'; base-uri 'none'; form-action 'none'; {frames}frame-ancestors {ancestors}"
    );
    let html = PAGE
        .replace("{{factory}}", &escaped(factory))
        .replace("{{landing}}", &escaped(landing))
        .replace("{{tickets}}", &escaped(&tickets))
        .replace("{{issue}}", &escaped(&issue));
    let mut r = full(StatusCode::OK, "text/html; charset=utf-8", html);
    match HeaderValue::from_str(&csp) {
        Ok(v) => {
            r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
            r
        }
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the page could not be made",
        ),
    }
}

/// The page's script or styles. Asked again each time, so a new release
/// is taken at once; `full` already sends nosniff.
fn asset(kind: &'static str, body: &'static str) -> Response<Out> {
    let mut r = full(StatusCode::OK, kind, body);
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    r
}

/// Lines of JSON as they come, for a `fetch` stream.
struct Lines(mpsc::Receiver<Bytes>);

impl Body for Lines {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0.poll_recv(cx).map(|b| b.map(|b| Ok(Frame::data(b))))
    }
}

fn draft_json(d: &DraftRow, now: i64) -> Value {
    json!({
        "id": d.id,
        "kind": d.kind,
        "part": d.part,
        "title": d.title,
        "body": d.body,
        "touched": d.touched,
        "kept": d.kept,
        "filed_number": d.filed_number,
        "version": d.version,
        "expiry": decide::expiry(d.touched, now),
    })
}

/// The query's value of `name`.
fn param<'a>(query: &'a str, name: &str) -> Option<&'a str> {
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v)
}

async fn read_body<B>(body: B) -> Result<Value, Box<Response<Out>>>
where
    B: Body<Data = Bytes>,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let bytes = Limited::new(body, BODY_MAX)
        .collect()
        .await
        .map_err(|_| {
            Box::new(error(
                StatusCode::PAYLOAD_TOO_LARGE,
                "the request is too big",
            ))
        })?
        .to_bytes();
    if bytes.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice::<Value>(&bytes)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| {
            Box::new(error(
                StatusCode::BAD_REQUEST,
                "the body is not a JSON object",
            ))
        })
}

fn version_of(v: &Value) -> Option<u32> {
    v["version"].as_u64().and_then(|n| u32::try_from(n).ok())
}

impl<M: Model + 'static> App<M> {
    pub fn new(model: M, store: Store, workshop: Workshop, limits: WizardLimits) -> App<M> {
        App {
            model,
            store,
            workshop,
            sites: BTreeMap::new(),
            limits,
            clock: Box::new(now),
            running: Mutex::new(HashSet::new()),
            filing: Mutex::new(HashMap::new()),
        }
    }

    /// Serves `factory` with these tools.
    pub fn add(&mut self, factory: &str, tools: Tools, dashboard: Option<String>) {
        self.sites
            .insert(factory.to_owned(), Site { tools, dashboard });
    }

    /// Another clock. For tests.
    pub fn with_clock(mut self, clock: impl Fn() -> i64 + Send + Sync + 'static) -> App<M> {
        self.clock = Box::new(clock);
        self
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn sites(&self) -> &BTreeMap<String, Site> {
        &self.sites
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn running(&self) -> std::sync::MutexGuard<'_, HashSet<i64>> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a press holds `draft`'s filing lock just now.
    fn filing_held(&self, draft: i64) -> bool {
        self.filing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&draft)
            .is_some_and(|l| l.try_lock().is_err())
    }

    /// Runs `f` with those of `drafts` no press is filing, and keeps any
    /// press from starting on them until it returns: the map stays locked,
    /// and each free draft's filing lock is held.
    fn with_unheld<T>(&self, drafts: &[i64], f: impl FnOnce(&[i64]) -> T) -> T {
        let map = self.filing.lock().unwrap_or_else(|e| e.into_inner());
        let mut held = Vec::new();
        let mut free = Vec::new();
        for id in drafts {
            match map.get(id) {
                Some(l) => {
                    if let Ok(g) = Arc::clone(l).try_lock_owned() {
                        held.push(g);
                        free.push(*id);
                    }
                }
                None => free.push(*id),
            }
        }
        let out = f(&free);
        // Before the map: a press's entry counts the locks still out.
        drop(held);
        drop(map);
        out
    }

    /// Whether a filing lock of `draft` is in the map. For tests.
    pub fn filing_kept(&self, draft: i64) -> bool {
        self.filing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&draft)
    }

    /// Waits until no turn runs. For tests and for a clean stop.
    pub async fn settled(&self) {
        while !self.running().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Answers connections on `listener` for ever.
    pub async fn serve(self: Arc<Self>, listener: tokio::net::TcpListener) {
        loop {
            let (stream, _) = match listener.accept().await {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("industry-wizard: accept: {e}");
                    continue;
                }
            };
            let app = Arc::clone(&self);
            tokio::spawn(async move {
                let service = hyper::service::service_fn(move |req| {
                    let app = Arc::clone(&app);
                    async move { Ok::<_, Infallible>(app.handle(req).await) }
                });
                // A page that went away is not the server's error.
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(hyper_util::rt::TokioIo::new(stream), service)
                    .await;
            });
        }
    }

    pub async fn handle<B>(self: Arc<Self>, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let method = req.method().clone();
        let path = req.uri().path().to_owned();
        let query = req.uri().query().unwrap_or("").to_owned();
        if method == Method::GET && path == "/health" {
            return full(StatusCode::OK, "text/plain; charset=utf-8", "ok");
        }
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        match parts.as_slice() {
            ["f", factory] if method == Method::GET => match self.sites.get(*factory) {
                Some(site) => page(factory, site, self.workshop.landing()),
                None => error(StatusCode::NOT_FOUND, "There is no wizard here."),
            },
            ["assets", "wizard.js"] if method == Method::GET => {
                asset("text/javascript; charset=utf-8", SCRIPT)
            }
            ["assets", "kit.js"] if method == Method::GET => {
                asset("text/javascript; charset=utf-8", KIT)
            }
            ["assets", "stream.js"] if method == Method::GET => {
                asset("text/javascript; charset=utf-8", STREAM)
            }
            ["assets", "wizard.css"] if method == Method::GET => {
                asset("text/css; charset=utf-8", STYLE)
            }
            ["api", factory, rest @ ..] => {
                let Some(site) = self.sites.get(*factory) else {
                    return error(StatusCode::NOT_FOUND, "There is no wizard here.");
                };
                let rest: Vec<String> = rest.iter().map(|s| (*s).to_owned()).collect();
                let session = req
                    .headers()
                    .get(workshop::SESSION_HEADER)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);
                let body = if method == Method::POST {
                    match read_body(req.into_body()).await {
                        Ok(v) => v,
                        Err(r) => return *r,
                    }
                } else {
                    json!({})
                };
                let call = Call {
                    factory,
                    site,
                    method: &method,
                    rest: &rest,
                    query: &query,
                    session: session.as_deref(),
                    body: &body,
                };
                Arc::clone(&self).api(&call).await
            }
            _ => error(StatusCode::NOT_FOUND, "There is no such page."),
        }
    }

    async fn api(self: Arc<Self>, c: &Call<'_>) -> Response<Out> {
        if c.method == Method::POST && c.rest == ["session"] {
            return self.session(c.body).await;
        }
        let Some(session) = c.session else {
            return answer(
                StatusCode::UNAUTHORIZED,
                &json!({"error": SIGN_IN, "sign_in": true}),
            );
        };
        let person = match self.who(session, c.factory).await {
            Ok(p) => p,
            Err(r) => return *r,
        };
        let rest: Vec<&str> = c.rest.iter().map(String::as_str).collect();
        let m = c.method;
        match rest.as_slice() {
            ["drafts"] if m == Method::GET => self.list(c, &person),
            ["drafts"] if m == Method::POST => self.start(c, &person),
            ["drafts", "discard-all"] if m == Method::POST => self.discard_all(c, &person),
            ["drafts", id, more @ ..] => {
                let Some(row) = id
                    .parse::<i64>()
                    .ok()
                    .and_then(|id| self.store.owned(id, c.factory, &person.login).transpose())
                else {
                    return not_found();
                };
                let row = match row {
                    Ok(r) => r,
                    Err(e) => return broken(&e),
                };
                match (m, more) {
                    (&Method::GET, []) => Arc::clone(&self).show(c, &row),
                    (&Method::DELETE, []) if row.filed_number.is_some() => {
                        error(StatusCode::CONFLICT, FILED)
                    }
                    (&Method::DELETE, []) => self.with_unheld(&[row.id], |free| {
                        if free.is_empty() {
                            return error(StatusCode::CONFLICT, BUSY);
                        }
                        match self.store.discard(row.id) {
                            Ok(()) => answer(StatusCode::OK, &json!({"discarded": true})),
                            Err(e) => broken(&e),
                        }
                    }),
                    (&Method::POST, ["say"]) => Arc::clone(&self).say(c, &person, &row),
                    (&Method::POST, ["change"]) => self.change(c, &row),
                    (&Method::POST, ["keep"]) => match self.store.keep(row.id, self.now()) {
                        Ok(()) => answer(StatusCode::OK, &json!({"kept": true})),
                        Err(e) => broken(&e),
                    },
                    (&Method::POST, ["file"]) => {
                        Arc::clone(&self).file(c, session, &person, &row).await
                    }
                    _ => error(StatusCode::NOT_FOUND, "There is no such call."),
                }
            }
            _ => error(StatusCode::NOT_FOUND, "There is no such call."),
        }
    }

    /// Trades the frame's code for a session. Neither the code nor the
    /// verifier is kept or logged.
    async fn session(&self, body: &Value) -> Response<Out> {
        let (Some(code), Some(verifier)) = (body["code"].as_str(), body["verifier"].as_str())
        else {
            return error(
                StatusCode::BAD_REQUEST,
                "the body needs a code and a verifier",
            );
        };
        match self.workshop.take(code, verifier).await {
            Ok(a) if a.status == 200 => match a.body["session"].as_str() {
                Some(s) => answer(StatusCode::OK, &json!({"session": s})),
                None => error(StatusCode::BAD_GATEWAY, WORKSHOP_DOWN),
            },
            Ok(a) if a.status == 401 => answer(
                StatusCode::UNAUTHORIZED,
                &json!({"error": "That sign-in did not work. Sign in again.", "sign_in": true}),
            ),
            _ => error(StatusCode::BAD_GATEWAY, WORKSHOP_DOWN),
        }
    }

    /// Who the session is to this factory, or the answer that ends the call:
    /// signed out, or not allowed to read the repository.
    async fn who(&self, session: &str, factory: &str) -> Result<Person, Box<Response<Out>>> {
        let a = self
            .workshop
            .who(session, factory)
            .await
            .map_err(|_| Box::new(error(StatusCode::BAD_GATEWAY, WORKSHOP_DOWN)))?;
        match a.status {
            200 => {}
            401 => {
                return Err(Box::new(answer(
                    StatusCode::UNAUTHORIZED,
                    &json!({"error": SIGN_IN, "sign_in": true}),
                )));
            }
            _ => return Err(Box::new(error(StatusCode::BAD_GATEWAY, WORKSHOP_DOWN))),
        }
        let b = &a.body;
        let Some(login) = b["login"].as_str().filter(|l| !l.is_empty()) else {
            return Err(Box::new(error(StatusCode::BAD_GATEWAY, WORKSHOP_DOWN)));
        };
        // Fail closed: what the workshop did not say is not allowed.
        if b["can_read"].as_bool() != Some(true) {
            return Err(Box::new(error(StatusCode::FORBIDDEN, NO_READ)));
        }
        let visibility = if b["visibility"].as_str() == Some("public") {
            Visibility::Public
        } else {
            Visibility::Private
        };
        Ok(Person {
            login: login.to_ascii_lowercase(),
            can_file: b["can_file"].as_bool() == Some(true),
            visibility,
        })
    }

    fn list(&self, c: &Call<'_>, p: &Person) -> Response<Out> {
        let now = self.now();
        let mut drafts = match self.store.drafts(c.factory, &p.login) {
            Ok(d) => d,
            Err(e) => return broken(&e),
        };
        decide::drafts_order(&mut drafts);
        let repo = &c.site.tools.repo;
        let mut out = json!({
            "login": p.login,
            "can_file": p.can_file,
            "audience": decide::audience(p.visibility, repo),
            "drafts": drafts.iter().map(|d| draft_json(d, now)).collect::<Vec<_>>(),
        });
        if !p.can_file {
            out["notice"] = json!(cannot_file(repo));
        }
        answer(StatusCode::OK, &out)
    }

    fn start(&self, c: &Call<'_>, p: &Person) -> Response<Out> {
        if !p.can_file {
            return error(StatusCode::FORBIDDEN, &cannot_file(&c.site.tools.repo));
        }
        let Some(kind) = c.body["kind"].as_str().and_then(Kind::of) else {
            return error(StatusCode::BAD_REQUEST, "kind is feature or bug");
        };
        let now = self.now();
        let count = match self.store.count(c.factory, &p.login, None, now) {
            Ok(n) => n,
            Err(e) => return broken(&e),
        };
        if let Err(why) = decide::may_start(&self.limits, &count) {
            return refused(why, None);
        }
        match self.store.new_draft(c.factory, &p.login, kind, now) {
            Ok(id) => answer(StatusCode::CREATED, &json!({"id": id, "version": 1})),
            Err(e) => broken(&e),
        }
    }

    fn discard_all(&self, c: &Call<'_>, p: &Person) -> Response<Out> {
        let ids: Vec<i64> = match self.store.drafts(c.factory, &p.login) {
            Ok(d) => d.iter().map(|d| d.id).collect(),
            Err(e) => return broken(&e),
        };
        let have = ids.len() as u64;
        if c.body["count"].as_u64() != Some(have) {
            return answer(
                StatusCode::CONFLICT,
                &json!({"error": COUNT_CHANGED, "count": have}),
            );
        }
        // A draft a press is filing is left to it: it may be on GitHub by
        // the time the press ends. Only the others are discarded and counted.
        self.with_unheld(&ids, |free| {
            match self.store.discard_these(c.factory, &p.login, free) {
                Ok(n) => answer(
                    StatusCode::OK,
                    &json!({"discarded": n, "filing": ids.len() - free.len()}),
                ),
                Err(e) => broken(&e),
            }
        })
    }

    fn show(self: Arc<Self>, c: &Call<'_>, row: &DraftRow) -> Response<Out> {
        match param(c.query, "after") {
            Some(after) => match after.parse::<i64>() {
                Ok(after) => match c.session {
                    Some(s) => self.stream(row.id, after, c.factory.to_owned(), s.to_owned()),
                    None => error(StatusCode::UNAUTHORIZED, SIGN_IN),
                },
                Err(_) => error(StatusCode::BAD_REQUEST, "after is a line's number"),
            },
            None => {
                let lines = match self.store.lines(row.id, 0) {
                    Ok(l) => l,
                    Err(e) => return broken(&e),
                };
                let busy = self.running().contains(&row.id);
                let mut draft = draft_json(row, self.now());
                if row.filed_number.is_some() {
                    draft["filed_url"] = json!(self.store.filed_url(row.id).ok().flatten());
                }
                answer(
                    StatusCode::OK,
                    &json!({"draft": draft, "lines": lines, "busy": busy}),
                )
            }
        }
    }

    /// The lines after `after` as they come, one JSON object a line, and
    /// `{"version": n}` when the draft moves to a new version. A blank line
    /// now and then keeps the connection open. It ends when the draft is
    /// gone, after ten minutes, or when the workshop, asked again each minute, no
    /// longer lets the session read the project.
    fn stream(
        self: Arc<Self>,
        draft: i64,
        after: i64,
        factory: String,
        session: String,
    ) -> Response<Out> {
        let (tx, rx) = mpsc::channel::<Bytes>(16);
        tokio::spawn(async move {
            let send = |v: Value| {
                let tx = tx.clone();
                async move {
                    let mut b = serde_json::to_vec(&v).unwrap_or_default();
                    b.push(b'\n');
                    tx.send(Bytes::from(b)).await.is_ok()
                }
            };
            let started = tokio::time::Instant::now();
            let mut asked = tokio::time::Instant::now();
            let mut last = after;
            let mut version = None;
            let mut quiet = tokio::time::Instant::now();
            while started.elapsed() < STREAM_LIFE {
                if asked.elapsed() >= STREAM_WHO {
                    asked = tokio::time::Instant::now();
                    if self.sites.contains_key(&factory)
                        && let Err(r) = self.who(&session, &factory).await
                    {
                        let status = r.status().as_u16();
                        let why = if status == 401 {
                            SIGN_IN
                        } else if status == 403 {
                            NO_READ
                        } else {
                            WORKSHOP_DOWN
                        };
                        let _ = send(json!({"error": why, "sign_in": status == 401})).await;
                        return;
                    }
                }
                let now_at = match self.store.version(draft) {
                    Ok(Some(v)) => v,
                    Ok(None) => {
                        let _ = send(json!({"gone": true})).await;
                        return;
                    }
                    Err(_) => return,
                };
                let Ok(lines) = self.store.lines(draft, last) else {
                    return;
                };
                for line in lines {
                    last = line.seq;
                    if !send(json!(line)).await {
                        return;
                    }
                    quiet = tokio::time::Instant::now();
                }
                if version != Some(now_at) {
                    version = Some(now_at);
                    if !send(json!({"version": now_at})).await {
                        return;
                    }
                    quiet = tokio::time::Instant::now();
                }
                if quiet.elapsed() >= STREAM_KEEP {
                    if tx.send(Bytes::from_static(b"\n")).await.is_err() {
                        return;
                    }
                    quiet = tokio::time::Instant::now();
                }
                tokio::select! {
                    () = tx.closed() => return,
                    () = tokio::time::sleep(STREAM_POLL) => {}
                }
            }
        });
        let mut r = Response::new(Lines(rx).boxed());
        let h = r.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-ndjson"),
        );
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        h.insert(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        );
        h.insert(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        );
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
        );
        r
    }

    fn say(self: Arc<Self>, c: &Call<'_>, p: &Person, row: &DraftRow) -> Response<Out> {
        if row.filed_number.is_some() {
            return error(StatusCode::CONFLICT, FILED);
        }
        let Some(text) = c.body["text"].as_str().map(str::trim) else {
            return error(StatusCode::BAD_REQUEST, "the body needs text");
        };
        let Some(version) = version_of(c.body) else {
            return error(
                StatusCode::BAD_REQUEST,
                "the body needs the draft's version",
            );
        };
        // Not while a turn runs, nor while a press files it: the ticket
        // filed is the one reviewed. Checked first, so a busy draft gets no
        // note.
        if self.filing_held(row.id) || self.running().contains(&row.id) {
            return error(StatusCode::CONFLICT, BUSY);
        }
        let now = self.now();
        let count = match self.store.count(c.factory, &p.login, Some(row.id), now) {
            Ok(n) => n,
            Err(e) => return broken(&e),
        };
        if let Err(why) = decide::may_send(&self.limits, &count, text.chars().count()) {
            if !matches!(why, Refusal::Empty | Refusal::TooLong) {
                let _ = self.store.append(row.id, Who::Note, why.text(), now);
            }
            return refused(why, Some(row.version));
        }
        if self.filing_held(row.id) || !self.running().insert(row.id) {
            return error(StatusCode::CONFLICT, BUSY);
        }
        let version = match self.store.bump(row.id, version) {
            Ok(v) => v,
            Err(stale) => {
                self.running().remove(&row.id);
                return stale_answer(&stale, row.version);
            }
        };
        let step = match self.store.say(row.id, text, now) {
            Ok(s) => s,
            Err(e) => {
                self.running().remove(&row.id);
                return broken(&e);
            }
        };
        let _ = self.store.note_message(c.factory, &p.login, now);
        let factory = c.factory.to_owned();
        let draft = row.id;
        tokio::spawn(async move {
            // Removed whatever the turn does, a panic included.
            let _done = Done(&self, draft);
            if let Some(site) = self.sites.get(&factory) {
                turn::run(&self.model, &site.tools, &self.store, draft, now).await;
            }
        });
        answer(
            StatusCode::ACCEPTED,
            &json!({"version": version, "step": step}),
        )
    }

    fn change(&self, c: &Call<'_>, row: &DraftRow) -> Response<Out> {
        if row.filed_number.is_some() {
            return error(StatusCode::CONFLICT, FILED);
        }
        let (Some(step), Some(version)) = (
            c.body["step"]
                .as_u64()
                .filter(|s| *s >= 1)
                .and_then(|s| u32::try_from(s).ok()),
            version_of(c.body),
        ) else {
            return error(
                StatusCode::BAD_REQUEST,
                "the body needs a step and a version",
            );
        };
        if self.filing_held(row.id) || self.running().contains(&row.id) {
            return error(StatusCode::CONFLICT, BUSY);
        }
        if let Err(stale) = self.store.bump(row.id, version) {
            return stale_answer(&stale, row.version);
        }
        match self.store.supersede(row.id, step) {
            Ok(w) => answer(
                StatusCode::OK,
                &json!({"version": w.version, "superseded": w.lines,
                        "card_cleared": w.card_cleared}),
            ),
            Err(e) => broken(&e),
        }
    }

    /// Files the draft. The work runs in a task of its own, which the
    /// request only waits for: a page that goes away cannot cut it between
    /// the workshop's answer and marking the draft filed.
    async fn file(
        self: Arc<Self>,
        c: &Call<'_>,
        session: &str,
        p: &Person,
        row: &DraftRow,
    ) -> Response<Out> {
        let Some(version) = version_of(c.body) else {
            return error(
                StatusCode::BAD_REQUEST,
                "the body needs the draft's version",
            );
        };
        let press = Press {
            factory: c.factory.to_owned(),
            repo: c.site.tools.repo.clone(),
            session: session.to_owned(),
            login: p.login.clone(),
            can_file: p.can_file,
            draft: row.id,
            version,
        };
        let task = tokio::spawn(async move {
            let lock = Arc::clone(
                self.filing
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .entry(press.draft)
                    .or_default(),
            );
            // Takes the entry out when this press is the last, however the
            // task ends.
            let _entry = Entry {
                app: &self,
                draft: press.draft,
                lock: &lock,
            };
            let _filing = lock.lock().await;
            self.file_held(&press).await
        });
        task.await
            .unwrap_or_else(|_| broken("store: a filing task ended early"))
    }

    /// `file` under the draft's lock.
    async fn file_held(&self, press: &Press) -> Response<Out> {
        let (session, draft, version) = (press.session.as_str(), press.draft, press.version);
        // Read again under the lock: a press before this one may have filed.
        let row = match self.store.draft(draft) {
            Ok(Some(r)) => r,
            Ok(None) => return not_found(),
            Err(e) => return broken(&e),
        };
        if let Some(number) = row.filed_number {
            let url = self.store.filed_url(row.id).ok().flatten();
            return answer(StatusCode::OK, &json!({"number": number, "url": url}));
        }
        // A turn may change the ticket the person reviewed.
        if self.running().contains(&row.id) {
            return answer(
                StatusCode::CONFLICT,
                &json!({"error": BUSY_FILE, "busy": true, "version": row.version}),
            );
        }
        let (Some(title), Some(body)) = (&row.title, &row.body) else {
            return error(StatusCode::CONFLICT, NOTHING_TO_FILE);
        };
        if !press.can_file {
            return error(StatusCode::FORBIDDEN, &cannot_file(&press.repo));
        }
        let now = self.now();
        let count = match self
            .store
            .count(&press.factory, &press.login, Some(row.id), now)
        {
            Ok(n) => n,
            Err(e) => return broken(&e),
        };
        if let Err(why) = decide::may_file(&self.limits, &count) {
            return refused(why, Some(row.version));
        }
        let key = match self.store.filing_key(row.id) {
            Ok(k) => k,
            Err(e) => return broken(&e),
        };
        let version = match self.store.bump(row.id, version) {
            Ok(v) => v,
            Err(stale) => return stale_answer(&stale, row.version),
        };
        let a = match self
            .workshop
            .file(session, &press.factory, &key, title, body)
            .await
        {
            Ok(a) => a,
            Err(_) => {
                return answer(
                    StatusCode::BAD_GATEWAY,
                    &json!({"error": WORKSHOP_DOWN, "version": version}),
                );
            }
        };
        let number = a.body["number"].as_u64().filter(|n| *n > 0);
        match (a.status, number) {
            (200 | 201, Some(number)) => {
                let url = a.body["url"].as_str().unwrap_or_default();
                if let Err(e) = self.store.mark_filed(row.id, number, url) {
                    return broken(&e);
                }
                let _ = self.store.note_filed(&press.factory, &press.login, now);
                let _ = self
                    .store
                    .append(row.id, Who::Note, &format!("Filed as #{number}."), now);
                answer(StatusCode::OK, &json!({"number": number, "url": url}))
            }
            (401, _) => answer(
                StatusCode::UNAUTHORIZED,
                &json!({"error": SIGN_IN, "sign_in": true, "version": version}),
            ),
            // The workshop's words as they are: a 409 says an earlier press may
            // have filed, and the person checks GitHub before filing again.
            (status, _) => {
                let status = StatusCode::from_u16(status)
                    .ok()
                    .filter(|s| s.is_client_error())
                    .unwrap_or(StatusCode::BAD_GATEWAY);
                let why = a.error().unwrap_or(WORKSHOP_DOWN);
                answer(status, &json!({"error": why, "version": version}))
            }
        }
    }
}

/// A press of "File it on GitHub", owned, so its task outlives the request.
struct Press {
    factory: String,
    repo: String,
    session: String,
    login: String,
    can_file: bool,
    draft: i64,
    version: u32,
}

/// Removes a draft's filing lock from the map when its last press ends.
struct Entry<'a, M: Model + 'static> {
    app: &'a App<M>,
    draft: i64,
    lock: &'a Arc<tokio::sync::Mutex<()>>,
}

impl<M: Model + 'static> Drop for Entry<'_, M> {
    fn drop(&mut self) {
        let mut locks = self.app.filing.lock().unwrap_or_else(|e| e.into_inner());
        // The map's and this press's: no other press waits on it.
        if Arc::strong_count(self.lock) == 2 {
            locks.remove(&self.draft);
        }
    }
}

/// Takes the draft off the running set when the turn ends, however it ends.
struct Done<'a, M: Model + 'static>(&'a App<M>, i64);

impl<M: Model + 'static> Drop for Done<'_, M> {
    fn drop(&mut self) {
        self.0.running().remove(&self.1);
    }
}

fn refused(why: Refusal, version: Option<u32>) -> Response<Out> {
    let status = match why {
        Refusal::Empty | Refusal::TooLong => StatusCode::BAD_REQUEST,
        Refusal::Rest => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::TOO_MANY_REQUESTS,
    };
    answer(status, &json!({"error": why.text(), "version": version}))
}

fn stale_answer(stale: &Stale, version: u32) -> Response<Out> {
    match stale {
        Stale::Changed => answer(
            StatusCode::CONFLICT,
            &json!({"error": STALE, "stale": true, "version": version}),
        ),
        Stale::Failed(e) => broken(e),
    }
}

/// One API call, as the router read it.
struct Call<'a> {
    factory: &'a str,
    site: &'a Site,
    method: &'a Method,
    rest: &'a [String],
    query: &'a str,
    session: Option<&'a str>,
    body: &'a Value,
}
