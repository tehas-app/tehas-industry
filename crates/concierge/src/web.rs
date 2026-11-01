//! The HTTP side: one page and a small API, open to anyone (spec, "The API").
//!
//! A visitor is a secret in a header and an address is a hash, so nothing
//! here sets a cookie or a CORS header, and no request carries a secret in its
//! URL. Every error's body is this file's own words. Logs say the factory and
//! a word, never what was said, a secret or an address.

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Incoming};
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::{Value, json};
use settings::ConciergeFactory;
use tokio::net::TcpListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast};
use tokio::time::Instant;

use crate::config::Config;
use crate::draft;
use crate::gate::State;
use crate::github::{Filer, Unfiled};
use crate::limits::{self, CALLS_AT_ONCE, Refusal, TURNS_WAITING};
use crate::model::Model;
use crate::reach::{Facts, Gated};
use crate::store::{self, Claim, Conversation, Draft, Kind, Line, Press, Secret, Store};
use crate::tools::Scope;
use crate::turn::{self, Outcome};

/// The largest request taken: a message is far smaller.
pub const BODY_MAX: usize = 8 << 10;
pub const CONNECTIONS: usize = 256;
/// The most lines one answer carries.
pub const LINES_MAX: u32 = 100;
/// A conversation is read only after this long with no message.
const READ_ONLY_SECS: i64 = 86_400;
const STORE_MAX: u64 = 256 << 20;
const WAIT: Duration = Duration::from_secs(25);
const REQUEST: Duration = Duration::from_secs(10);
/// How often a read that waits looks at the gate, and for a draft made during
/// a turn.
const LOOK: Duration = Duration::from_secs(2);
/// The longest a connection lives: a request, the longest wait and a reader
/// that takes its time. A reader that stops must not keep its place.
const LIFE: Duration = Duration::from_secs(60);
/// The bucket of a request that names no address (spec, "Visitors").
const UNKNOWN: &str = "unknown";
/// Said of a refusal that has no sentence of its own: the store is full.
const STORE_FULL: &str = "store-full";

const NOT_FOUND: &str = "Not found.";
const NO_SECRET: &str = "This chat cannot be opened here.";
const TURN_RUNNING: &str = "The concierge is still answering. Please wait for it.";
const NOT_A_MESSAGE: &str = "That is not a message.";
const NOT_A_LINE: &str = "That is not a line's number.";
const NOT_JSON: &str = "A message is sent as JSON.";
const TOO_LARGE: &str = "That request is too large.";
const TOO_SLOW: &str = "That request took too long.";
const BROKEN: &str = "Something went wrong here. Please try again.";
const ALREADY_FILED: &str = "This chat has filed an issue, or is filing one now.";
const NOT_TAKEN: &str = "GitHub did not take this. You can try again, or open it on GitHub.";
const NOT_SURE: &str = "GitHub did not say if this was filed. Look there before you file it \
                        yourself.";

const PAGE: &str = include_str!("../assets/concierge.html");
const STYLE: &str = include_str!("../assets/concierge.css");
const SCRIPT: &str = include_str!("../assets/concierge.js");
// The chat's look, by path at build time: no Rust dependency on the chat.
const THEME: &str = include_str!("../../chat/assets/theme.css");
const FONTS: [(&str, &[u8]); 4] = [
    (
        "IBMPlexSans-400.woff2",
        include_bytes!("../../chat/assets/fonts/IBMPlexSans-400.woff2"),
    ),
    (
        "IBMPlexSans-500.woff2",
        include_bytes!("../../chat/assets/fonts/IBMPlexSans-500.woff2"),
    ),
    (
        "IBMPlexSans-600.woff2",
        include_bytes!("../../chat/assets/fonts/IBMPlexSans-600.woff2"),
    ),
    (
        "IBMPlexMono-400.woff2",
        include_bytes!("../../chat/assets/fonts/IBMPlexMono-400.woff2"),
    ),
];
const FONT_LICENCE: &str = include_str!("../../chat/assets/fonts/IBMPlex-OFL.txt");
const ASSET_CACHE: &str = "max-age=3600";
const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";
const TEXT: &str = "text/plain; charset=utf-8";

/// The time as the service sees it, moved by the tests.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;
/// Where a log line goes. It is given whole, so a test can read every one.
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;
type Out = Full<Bytes>;

pub fn wall_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
    })
}

/// What the spec fixes. The tests shorten them.
pub struct Options {
    pub log: Log,
    /// How long a read waits for a line.
    pub wait: Duration,
    pub look: Duration,
    /// How long a whole request may take to arrive.
    pub request: Duration,
    pub store_max: u64,
    /// The App, when `[concierge]` has one. The File it button and its path
    /// follow this and nothing else, so one cannot show without the other.
    pub filer: Option<Filer>,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            log: Arc::new(|line| eprintln!("industry-concierge: {line}")),
            wait: WAIT,
            look: LOOK,
            request: REQUEST,
            store_max: STORE_MAX,
            filer: None,
        }
    }
}

/// A std mutex's guard, poison or not: what is behind one here is whole
/// between statements.
fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The conversations with a turn running, and who to tell when one ends.
struct Running {
    /// Held for the whole of accepting a message, so two requests cannot both
    /// pass a limit that has room for one.
    set: Mutex<HashSet<i64>>,
    ended: broadcast::Sender<i64>,
}

/// Ends a turn however its task ends, so a chat cannot stay stuck.
struct TurnEnd {
    running: Arc<Running>,
    conversation: i64,
}

impl Drop for TurnEnd {
    fn drop(&mut self) {
        locked(&self.running.set).remove(&self.conversation);
        // Nobody waiting is not an error.
        let _ = self.running.ended.send(self.conversation);
    }
}

/// The reads waiting now. One each per conversation: a secret is free to use
/// on many connections, and each wait holds one of the 256.
#[derive(Default)]
struct Waits {
    chats: HashSet<i64>,
    /// As an address came, in memory, for as long as a read waits.
    addresses: HashMap<String, usize>,
    factories: HashMap<String, usize>,
}

fn one_less(counts: &mut HashMap<String, usize>, key: &str) {
    if let Some(n) = counts.get_mut(key) {
        *n -= 1;
        if *n == 0 {
            counts.remove(key);
        }
    }
}

/// One read's wait for a line, given back however the read ends.
struct Wait {
    waits: Arc<Mutex<Waits>>,
    conversation: i64,
    factory: String,
    address: String,
}

impl Drop for Wait {
    fn drop(&mut self) {
        let mut waits = locked(&self.waits);
        waits.chats.remove(&self.conversation);
        one_less(&mut waits.addresses, &self.address);
        one_less(&mut waits.factories, &self.factory);
    }
}

pub struct App<M, F> {
    config: Config,
    store: Arc<Store>,
    model: Arc<M>,
    facts: Arc<F>,
    clock: Clock,
    options: Options,
    /// The model calls at once. A turn holds its place from its first call to
    /// its last (spec, "The loop", step 2).
    places: Arc<Semaphore>,
    /// The turns let in: those with a place and those waiting for one.
    seats: Arc<Semaphore>,
    running: Arc<Running>,
    /// A read waits only for a running turn, and a turn has a seat, so the
    /// seats bound what all factories together can hold of the 256. The
    /// bounds in here keep one address or one factory from taking those.
    waits: Arc<Mutex<Waits>>,
    /// `theme.css` with its fonts where this service keeps them.
    theme: String,
}

/// Why a message goes no further.
enum Stop {
    Refused(Refusal),
    StoreFull,
    TurnRunning,
    Broken,
}

impl From<Refusal> for Stop {
    fn from(r: Refusal) -> Stop {
        Stop::Refused(r)
    }
}

impl From<String> for Stop {
    /// A store's error text goes no further: it is not this file's words.
    fn from(_: String) -> Stop {
        Stop::Broken
    }
}

/// Why a secret opens nothing here.
enum Barred {
    Stranger,
    /// A secret of another factory: to this path, nothing is there.
    OtherFactory,
    Broken,
}

impl From<String> for Barred {
    fn from(_: String) -> Barred {
        Barred::Broken
    }
}

impl From<Barred> for Response<Out> {
    fn from(b: Barred) -> Response<Out> {
        match b {
            Barred::Stranger => unauthorized(),
            Barred::OtherFactory => not_found(),
            Barred::Broken => broken(),
        }
    }
}

/// A message taken: its turn can start.
struct Taken {
    conversation: i64,
    seq: i64,
    secret: Option<Secret>,
    seat: OwnedSemaphorePermit,
}

fn answer(status: StatusCode, kind: &'static str, body: impl Into<Bytes>) -> Response<Out> {
    let mut r = Response::new(Full::new(body.into()));
    *r.status_mut() = status;
    r.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    r
}

fn json_answer(status: StatusCode, v: &Value) -> Response<Out> {
    answer(status, "application/json", v.to_string())
}

fn error(status: StatusCode, words: &str) -> Response<Out> {
    json_answer(status, &json!({ "error": words }))
}

fn not_found() -> Response<Out> {
    error(StatusCode::NOT_FOUND, NOT_FOUND)
}

fn broken() -> Response<Out> {
    error(StatusCode::INTERNAL_SERVER_ERROR, BROKEN)
}

fn unauthorized() -> Response<Out> {
    let mut r = error(StatusCode::UNAUTHORIZED, NO_SECRET);
    r.headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    r
}

fn refusal(r: Refusal) -> Response<Out> {
    let status = match r {
        Refusal::Closed | Refusal::ReadOnly => StatusCode::FORBIDDEN,
        _ => StatusCode::TOO_MANY_REQUESTS,
    };
    json_answer(status, &json!({"refused": r.word(), "text": r.text()}))
}

/// What every answer carries. A page and an asset set their own policy and
/// caching first.
fn finish(r: &mut Response<Out>) {
    let h = r.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-store"));
    h.entry(header::CONTENT_SECURITY_POLICY)
        .or_insert(HeaderValue::from_static(
            "default-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ));
}

/// The page's policy. A dashboard's origin was checked by `config::load`, so
/// it holds nothing that could end the directive.
fn policy(dashboard: &str) -> Result<HeaderValue, header::InvalidHeaderValue> {
    HeaderValue::from_str(&format!(
        "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
         img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
         frame-ancestors {dashboard}"
    ))
}

/// What an address counts as. One person holds a whole IPv6 /64, so that is
/// the unit, and an IPv4-mapped address is the IPv4 address it names, or one
/// person would count twice. Text that is no address counts as it is.
fn counted(address: &str) -> String {
    match address.parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => a.to_string(),
        Ok(IpAddr::V6(a)) => a.to_ipv4_mapped().map_or_else(
            || Ipv6Addr::from(a.to_bits() & (u128::MAX << 64)).to_string(),
            |v4| v4.to_string(),
        ),
        Err(_) => address.to_owned(),
    }
}

/// The address a request counts under: the last value of the one header that
/// says, as the proxy in front adds its own at the end.
fn address_of(headers: &HeaderMap, name: &str) -> String {
    headers
        .get_all(name)
        .iter()
        .next_back()
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map_or_else(|| UNKNOWN.to_owned(), counted)
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"))
}

fn bearer(value: &HeaderValue) -> Option<&str> {
    value.to_str().ok()?.strip_prefix("Bearer ")
}

fn message_text(body: &[u8]) -> Option<String> {
    let v: Value = serde_json::from_slice(body).ok()?;
    let text = v.get("text")?.as_str()?;
    (!text.trim().is_empty()).then(|| text.to_owned())
}

fn after_of(query: Option<&str>) -> Option<i64> {
    let given = query
        .into_iter()
        .flat_map(|q| q.split('&'))
        .find_map(|kv| kv.strip_prefix("after="));
    given.map_or(Some(0), |v| v.parse().ok().filter(|n| *n >= 0))
}

fn read_only(c: &Conversation, now: i64) -> bool {
    now - c.last >= READ_ONLY_SECS
}

/// All of a request's body, within the time it has.
async fn body_of(req: Request<Incoming>, by: Instant) -> Result<Bytes, Response<Out>> {
    let large = || error(StatusCode::PAYLOAD_TOO_LARGE, TOO_LARGE);
    if req.body().size_hint().lower() > BODY_MAX as u64 {
        return Err(large());
    }
    let read = Limited::new(req.into_body(), BODY_MAX).collect();
    match tokio::time::timeout_at(by, read).await {
        Ok(Ok(body)) => Ok(body.to_bytes()),
        Ok(Err(_)) => Err(large()),
        Err(_) => Err(error(StatusCode::REQUEST_TIMEOUT, TOO_SLOW)),
    }
}

impl<M, F> App<M, F>
where
    M: Model + 'static,
    F: Facts + Gated + 'static,
{
    pub fn new(
        config: Config,
        store: Arc<Store>,
        model: Arc<M>,
        facts: Arc<F>,
        clock: Clock,
    ) -> Arc<App<M, F>> {
        App::with(config, store, model, facts, clock, Options::default())
    }

    pub fn with(
        config: Config,
        store: Arc<Store>,
        model: Arc<M>,
        facts: Arc<F>,
        clock: Clock,
        options: Options,
    ) -> Arc<App<M, F>> {
        let (ended, _) = broadcast::channel(256);
        Arc::new(App {
            config,
            store,
            model,
            facts,
            clock,
            options,
            places: Arc::new(Semaphore::new(CALLS_AT_ONCE)),
            seats: Arc::new(Semaphore::new(CALLS_AT_ONCE + TURNS_WAITING)),
            running: Arc::new(Running {
                set: Mutex::new(HashSet::new()),
                ended,
            }),
            waits: Arc::new(Mutex::new(Waits::default())),
            theme: THEME.replace("url(\"/fonts/", "url(\"/assets/"),
        })
    }

    /// Answers connections on `listener` for ever. A connection carries one
    /// request: an idle one held open would keep one of the 256 places.
    pub async fn serve(self: Arc<Self>, listener: TcpListener) {
        let places = Arc::new(Semaphore::new(CONNECTIONS));
        loop {
            let Ok(place) = Arc::clone(&places).acquire_owned().await else {
                return;
            };
            let stream = match listener.accept().await {
                Ok((stream, _)) => stream,
                Err(_) => {
                    self.log("accept failed");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            let app = Arc::clone(&self);
            tokio::spawn(async move {
                let _place = place;
                let by = Instant::now() + app.options.request;
                let request = app.options.request;
                let service =
                    hyper::service::service_fn(move |req| Arc::clone(&app).handle(req, by));
                let connection = hyper::server::conn::http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(request)
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(stream), service);
                // A visitor who went away is not the server's error.
                let _ = tokio::time::timeout(LIFE, connection).await;
            });
        }
    }

    fn log(&self, line: &str) {
        (self.options.log)(line);
    }

    fn open(&self, project: &str) -> bool {
        matches!(self.facts.state(project), State::Open { .. })
    }

    async fn handle(
        self: Arc<Self>,
        req: Request<Incoming>,
        by: Instant,
    ) -> Result<Response<Out>, Infallible> {
        let path = req.uri().path().to_owned();
        let parts: Vec<&str> = path.split('/').collect();
        let get = req.method() == Method::GET;
        let post = req.method() == Method::POST;
        let mut r = match parts.as_slice() {
            ["", "health"] if get => answer(StatusCode::OK, TEXT, "ok"),
            ["", "assets", file] if get => self.asset(file),
            ["", "f", project] if get => self.page(project),
            ["", "f", project, "messages"] if post => self.message(project, req, by).await,
            ["", "f", project, "lines"] if get => self.lines(project, req).await,
            ["", "f", project, "drafts", id, "file"] if post && self.options.filer.is_some() => {
                self.file(project, id, req, by).await
            }
            _ => not_found(),
        };
        finish(&mut r);
        Ok(r)
    }

    /// A fixed list, so no path from a request reaches a file.
    fn asset(&self, file: &str) -> Response<Out> {
        let mut r = match file {
            "theme.css" => answer(StatusCode::OK, CSS, self.theme.clone()),
            "concierge.css" => answer(StatusCode::OK, CSS, STYLE),
            "concierge.js" => answer(StatusCode::OK, JS, SCRIPT),
            "IBMPlex-OFL.txt" => answer(StatusCode::OK, TEXT, FONT_LICENCE),
            _ => match FONTS.iter().find(|(name, _)| *name == file) {
                Some((_, bytes)) => answer(StatusCode::OK, "font/woff2", *bytes),
                None => return not_found(),
            },
        };
        r.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(ASSET_CACHE));
        r
    }

    fn page(&self, project: &str) -> Response<Out> {
        let Some(factory) = self.config.concierge.factories.get(project) else {
            return not_found();
        };
        let Ok(csp) = policy(&factory.dashboard) else {
            return broken();
        };
        let open = self.open(project);
        let closed = if open {
            String::new()
        } else {
            format!("<p class=\"note\">{}</p>", Refusal::Closed.text())
        };
        // Settings, checked by `config::load`, escaped all the same: this is
        // the one place text goes into HTML.
        let body = PAGE
            .replace("{project}", &escaped(project))
            .replace("{repo}", &escaped(&factory.repo))
            .replace("{open}", if open { "true" } else { "false" })
            .replace("{hidden}", if open { "" } else { " hidden" })
            .replace("{closed}", &closed);
        let mut r = answer(StatusCode::OK, "text/html; charset=utf-8", body);
        r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, csp);
        r
    }

    /// Says no to a message, counts it and logs its word.
    fn refuse(&self, project: &str, day: i64, r: Refusal) -> Response<Out> {
        let _ = self.store.note_refusal(project, day, r.word());
        self.log(&format!("{project} refused {}", r.word()));
        refusal(r)
    }

    /// The conversation a request's secret opens, or None when it has no
    /// secret. A header that is there and says nothing is not "no secret", or
    /// a bad one would open a new chat.
    fn visitor(&self, project: &str, headers: &HeaderMap) -> Result<Option<Conversation>, Barred> {
        let Some(value) = headers.get(header::AUTHORIZATION) else {
            return Ok(None);
        };
        let hash = Secret::hash(bearer(value).ok_or(Barred::Stranger)?);
        match self.store.conversation(project, &hash)? {
            Some(c) => Ok(Some(c)),
            None if self.store.secret_is_known(&hash)? => Err(Barred::OtherFactory),
            None => Err(Barred::Stranger),
        }
    }

    /// Every check of a message after the gate, in the spec's order, and the
    /// message stored when they all pass. Nothing is stored or counted before
    /// the last check, so a refused message costs nothing.
    fn accept(
        &self,
        project: &str,
        conversation: Option<&Conversation>,
        text: &str,
        address: &str,
        now: i64,
    ) -> Result<Taken, Stop> {
        let mut running = locked(&self.running.set);
        if let Some(c) = conversation {
            if read_only(c, now) {
                return Err(Refusal::ReadOnly.into());
            }
            if running.contains(&c.id) {
                return Err(Stop::TurnRunning);
            }
        }
        let new = conversation.is_none();
        let id = conversation.map(|c| c.id);
        let address = self.store.address(store::day(now), address)?;
        let count = self.store.count(project, id, &address, now)?;
        let chars = text.chars().count();
        limits::may_send(&self.config.concierge.limits, &count, new, chars)?;
        if new && self.store.size()? >= self.options.store_max {
            return Err(Stop::StoreFull);
        }
        let Ok(seat) = Arc::clone(&self.seats).try_acquire_owned() else {
            return Err(Refusal::Busy.into());
        };
        // Before the line: if this write fails, a visitor loses a place in
        // the rate and not a limit.
        self.store.note_window(&address, now)?;
        let (conversation, secret) = match id {
            Some(id) => (id, None),
            None => {
                let secret = Secret::new()?;
                let hash = Secret::hash(secret.text());
                let id = self
                    .store
                    .open_conversation(project, &hash, &address, now)?;
                (id, Some(secret))
            }
        };
        let seq = self.store.append(conversation, Kind::Visitor, text, now)?;
        running.insert(conversation);
        Ok(Taken {
            conversation,
            seq,
            secret,
            seat,
        })
    }

    /// Runs one turn in a task of its own, so a visitor who leaves does not
    /// stop it. It waits for a place with its seat in hand.
    fn start_turn(self: &Arc<Self>, project: &str, taken: Taken, now: i64) {
        let app = Arc::clone(self);
        let project = project.to_owned();
        let Taken {
            conversation, seat, ..
        } = taken;
        let end = TurnEnd {
            running: Arc::clone(&self.running),
            conversation,
        };
        tokio::spawn(async move {
            let _end = end;
            let _seat = seat;
            let Some(repo) = app
                .config
                .concierge
                .factories
                .get(&project)
                .map(|f| f.repo.clone())
            else {
                return;
            };
            let Ok(_place) = Arc::clone(&app.places).acquire_owned().await else {
                return;
            };
            let scope = Scope {
                factory: &project,
                repo: &repo,
                conversation,
                now,
                limits: &app.config.concierge.limits,
            };
            let prompt = turn::prompt(&project, &repo);
            let outcome = turn::run(&*app.model, &*app.facts, &app.store, &scope, &prompt).await;
            let word = match outcome {
                Outcome::Replied => "replied",
                Outcome::Rest => Refusal::Rest.word(),
            };
            app.log(&format!("{project} {word}"));
        });
    }

    async fn message(
        self: &Arc<Self>,
        project: &str,
        req: Request<Incoming>,
        by: Instant,
    ) -> Response<Out> {
        if !self.config.concierge.factories.contains_key(project) {
            return not_found();
        }
        let (parts, body) = req.into_parts();
        let body = match body_of(Request::new(body), by).await {
            Ok(b) => b,
            Err(r) => return r,
        };
        // Taken here and only here: the visitor's line and the turn's counts
        // must fall on one day, or a message taken back lands on the wrong one.
        let now = (self.clock)();
        let day = store::day(now);
        if !self.open(project) {
            return self.refuse(project, day, Refusal::Closed);
        }
        let conversation = match self.visitor(project, &parts.headers) {
            Ok(c) => c,
            Err(b) => return b.into(),
        };
        if !is_json(&parts.headers) {
            return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, NOT_JSON);
        }
        let Some(text) = message_text(&body) else {
            return error(StatusCode::BAD_REQUEST, NOT_A_MESSAGE);
        };
        let address = address_of(&parts.headers, &self.config.concierge.address_header);
        match self.accept(project, conversation.as_ref(), &text, &address, now) {
            Ok(taken) => {
                let mut v = json!({"seq": taken.seq});
                if let Some(secret) = &taken.secret {
                    v["secret"] = json!(secret.text());
                }
                self.log(&format!("{project} message"));
                self.start_turn(project, taken, now);
                json_answer(StatusCode::ACCEPTED, &v)
            }
            Err(Stop::Refused(r)) => self.refuse(project, day, r),
            Err(Stop::StoreFull) => {
                let _ = self.store.note_refusal(project, day, STORE_FULL);
                self.log(&format!("{project} refused {STORE_FULL}"));
                refusal(Refusal::FactoryDay)
            }
            Err(Stop::TurnRunning) => error(StatusCode::CONFLICT, TURN_RUNNING),
            Err(Stop::Broken) => {
                self.log(&format!("{project} store-failed"));
                broken()
            }
        }
    }

    /// A visitor's press: the one way anything reaches the [`Filer`]. Every
    /// check that costs nothing comes first, so a press past a limit asks
    /// GitHub nothing. The rest runs in a task of its own: a visitor who leaves
    /// must not stop it between posting and marking the draft filed.
    async fn file(
        self: &Arc<Self>,
        project: &str,
        id: &str,
        req: Request<Incoming>,
        by: Instant,
    ) -> Response<Out> {
        let Some(repo) = self
            .config
            .concierge
            .factories
            .get(project)
            .map(|f| f.repo.clone())
        else {
            return not_found();
        };
        let (parts, body) = req.into_parts();
        if let Err(r) = body_of(Request::new(body), by).await {
            return r;
        }
        let now = (self.clock)();
        let day = store::day(now);
        if !self.open(project) {
            return self.refuse(project, day, Refusal::Closed);
        }
        let conversation = match self.visitor(project, &parts.headers) {
            Ok(Some(c)) => c,
            Ok(None) => return unauthorized(),
            Err(b) => return b.into(),
        };
        let Ok(draft) = id.parse() else {
            return not_found();
        };
        let address = address_of(&parts.headers, &self.config.concierge.address_header);
        let Ok(address) = self.store.address(day, &address) else {
            return self.store_failed(project);
        };
        if self.store.note_window(&address, now).is_err() {
            return self.store_failed(project);
        }
        let press = Press {
            factory: project.to_owned(),
            conversation: conversation.id,
            draft,
            address,
            now,
        };
        let limits = &self.config.concierge.limits;
        match self.store.claim(&press, |c| limits::may_file(limits, c)) {
            Ok(Claim::Taken(draft)) => {
                let app = Arc::clone(self);
                tokio::spawn(async move { app.post(press, &repo, &draft).await })
                    .await
                    .unwrap_or_else(|_| broken())
            }
            Ok(Claim::NoDraft) => not_found(),
            Ok(Claim::Filed) => error(StatusCode::CONFLICT, ALREADY_FILED),
            Ok(Claim::Refused(r)) => self.refuse(project, day, r),
            Err(_) => self.store_failed(project),
        }
    }

    /// Files a claimed draft. GitHub is asked last of all whether the
    /// repository is public, then the stored text goes as it is. A claim that
    /// comes to nothing is given back, unless an issue may have been made.
    async fn post(&self, press: Press, repo: &str, draft: &Draft) -> Response<Out> {
        let project = &press.factory;
        let Some(filer) = &self.options.filer else {
            return not_found();
        };
        let open = self.facts.recheck(project, press.now).await;
        if !matches!(open, State::Open { .. }) {
            self.give_back(&press);
            return self.refuse(project, store::day(press.now), Refusal::Closed);
        }
        let body = draft::filed_body(&draft.body);
        let at = u64::try_from(press.now).unwrap_or_default();
        match filer.file(repo, &draft.title, &body, at).await {
            Ok(url) => {
                // The issue is there whatever the store says, and the claim
                // keeps the chat from filing it again.
                if self
                    .store
                    .mark_filed(press.conversation, draft.id, &url)
                    .is_err()
                {
                    self.log(&format!("{project} store-failed"));
                }
                self.log(&format!("{project} filed"));
                json_answer(StatusCode::CREATED, &json!({"url": url}))
            }
            Err(Unfiled::Refused) => {
                self.give_back(&press);
                self.log(&format!("{project} file-refused"));
                error(StatusCode::BAD_GATEWAY, NOT_TAKEN)
            }
            Err(Unfiled::Unsure) => {
                self.log(&format!("{project} file-unsure"));
                error(StatusCode::BAD_GATEWAY, NOT_SURE)
            }
        }
    }

    fn give_back(&self, press: &Press) {
        if self.store.unclaim(press).is_err() {
            self.log(&format!("{} store-failed", press.factory));
        }
    }

    fn store_failed(&self, project: &str) -> Response<Out> {
        self.log(&format!("{project} store-failed"));
        broken()
    }

    fn line(&self, factory: &ConciergeFactory, c: &Conversation, line: &Line) -> Value {
        let mut v = json!({
            "seq": line.seq,
            "at": line.at,
            "kind": line.kind,
            "text": line.text,
        });
        if let Some(d) = &line.draft {
            v["id"] = json!(d.id);
            v["title"] = json!(d.title);
            v["body"] = json!(d.body);
            v["link"] = json!(draft::link(&factory.repo, &d.title, &d.body));
            v["file"] = json!(self.options.filer.is_some() && !c.filed);
            v["filed"] = json!(d.filed);
            v["unsure"] = json!(c.claimed);
        }
        v
    }

    async fn lines(self: &Arc<Self>, project: &str, req: Request<Incoming>) -> Response<Out> {
        let Some(factory) = self.config.concierge.factories.get(project) else {
            return not_found();
        };
        if !self.open(project) {
            return refusal(Refusal::Closed);
        }
        let id = match self.visitor(project, req.headers()) {
            Ok(Some(c)) => c.id,
            Ok(None) => return unauthorized(),
            Err(b) => return b.into(),
        };
        let Some(after) = after_of(req.uri().query()) else {
            return error(StatusCode::BAD_REQUEST, NOT_A_LINE);
        };
        let address = address_of(req.headers(), &self.config.concierge.address_header);
        let by = Instant::now() + self.options.wait;
        // Before the first read, so a turn that ends after it is still heard.
        let mut ended = self.running.ended.subscribe();
        let mut woken = false;
        let mut wait = None;
        loop {
            if !self.open(project) {
                return refusal(Refusal::Closed);
            }
            // Before the lines, so a turn that ends between the two is read
            // again and its last line is not missed.
            let thinking = locked(&self.running.set).contains(&id);
            let Ok(lines) = self.store.lines(id, after, LINES_MAX) else {
                return broken();
            };
            // With no turn running no line can come, so a place would be held
            // for nothing, by a secret that lives for 30 days.
            if !thinking || !lines.is_empty() || woken || Instant::now() >= by {
                return self.lines_answer(project, factory, id, &lines, thinking);
            }
            if wait.is_none() {
                wait = self.take_wait(project, &address, id);
                if wait.is_none() {
                    return self.lines_answer(project, factory, id, &lines, thinking);
                }
            }
            let look = by.min(Instant::now() + self.options.look);
            tokio::select! {
                () = tokio::time::sleep_until(look) => {}
                got = ended.recv() => {
                    // Fallen behind is a reason to look too.
                    woken = !matches!(got, Ok(c) if c != id);
                }
            }
        }
    }

    fn take_wait(&self, factory: &str, address: &str, conversation: i64) -> Option<Wait> {
        let mut waits = locked(&self.waits);
        let here = waits.addresses.get(address).copied().unwrap_or(0);
        let there = waits.factories.get(factory).copied().unwrap_or(0);
        if !limits::may_wait(here, there) || !waits.chats.insert(conversation) {
            return None;
        }
        *waits.addresses.entry(address.to_owned()).or_default() += 1;
        *waits.factories.entry(factory.to_owned()).or_default() += 1;
        Some(Wait {
            waits: Arc::clone(&self.waits),
            conversation,
            factory: factory.to_owned(),
            address: address.to_owned(),
        })
    }

    /// The chat is read last, so its state goes with the lines. One the sweep
    /// removed during the wait opens nothing any more.
    fn lines_answer(
        &self,
        project: &str,
        factory: &ConciergeFactory,
        id: i64,
        lines: &[Line],
        thinking: bool,
    ) -> Response<Out> {
        let now = (self.clock)();
        // 401 makes the page forget its only key, so only a chat that is
        // really gone may answer it.
        let c = match self.store.conversation_by_id(project, id) {
            Ok(Some(c)) => c,
            Ok(None) => return unauthorized(),
            Err(_) => {
                self.log(&format!("{project} store-failed"));
                return broken();
            }
        };
        let lines: Vec<Value> = lines.iter().map(|l| self.line(factory, &c, l)).collect();
        let state = if read_only(&c, now) {
            "read-only"
        } else {
            "open"
        };
        json_answer(
            StatusCode::OK,
            &json!({"lines": lines, "thinking": thinking, "state": state}),
        )
    }
}
