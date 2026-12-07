//! The wizard's HTTP side: the page each factory's dashboard frames, and the
//! JSON API under `/api/<factory>/` the page calls.
//!
//! Every API call but `session` carries the frame's session in
//! `X-Industry-Session`, and the workshop says who it is (`/wizard/who`) before
//! anything else is read. Drafts are found by (factory, login): another
//! person's draft is not there, so it is a 404 and not a 403. Nothing here
//! writes to GitHub. Filing asks the workshop, which files as the person.
//!
//! The pages' scripts and styles are named here, by the generated names
//! that hold a hash of their bytes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use askama::Template;
use axum::Router;
use axum::extract::{Request as AxumRequest, State};
use axum::routing::any;
use bytes::Bytes;
use factory_api::{ChatHost, PluginSkills};
use http_body_util::{BodyExt, Limited};
use hyper::body::{Body, Frame};
use hyper::header::{self, HeaderMap, HeaderValue};
use hyper::{Method, Request, Response, StatusCode};
use model_client::Model;
use serde_json::{Value, json};
use settings::WizardLimits;
use tokio::sync::mpsc;
use tower_service::Service;

// The hashed paths the page tests ask for. Named one by one, so the set
// grows only when someone decides it does.
pub use crate::assets::{
    INDUSTRY_WIZARD_JS, INDUSTRY_WIZARD_MODEL_JS, INDUSTRY_WIZARD_RENDER_JS,
    INDUSTRY_WIZARD_STATE_JS, INDUSTRY_WIZARD_WIRE_JS, KIT_CSS, PLAIN, THEME_BEESKNEES26_CSS,
    THEME_INDUSTRY_CSS, WIZARD_CSS, WIZARD_JS, WIZARD_JS_IMPORTS,
};
use crate::decide::{self, DraftRow, Kind, Refusal, Visibility};
use crate::store::{Stale, Store, Who};
use crate::tools::Tools;
use crate::turn;
use crate::workshop::{self, Workshop};
use net::now;
use site::param;

/// The body every arm answers with: axum's boxed body, which is what its
/// route table answers with too, so an answer passes through the table
/// unchanged. No arm can fail to answer.
pub type Out = axum::body::Body;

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
pub const NO_DRAFT: &str = "There is no such draft.";
pub const BUSY: &str = "Wait for the answer first.";
pub const BUSY_FILE: &str = "Wait for the reply, then review the ticket again.";
pub const FILED: &str = "This ticket was filed. It carries on on its page.";
pub const NOTHING_TO_FILE: &str = "There is no ticket to file yet.";
pub const COUNT_CHANGED: &str = "The number of drafts changed. Look at the list again.";
pub const WORKSHOP_DOWN: &str = "The wizard cannot reach the sign-in just now. Try again soon.";
pub const UNCOUNTED: &str = "The wizard cannot count this just now, so it did not go through. Try again soon. Your draft is kept.";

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
    /// The route table, page arms and the api arm, state applied and
    /// ready to call, built on first use (#2091). Held weakly: the
    /// table's arms hold the App through their state, so a strong
    /// cache is a cycle and an App that never ends (#2144).
    static_router: Mutex<Weak<Router<()>>>,
}

/// `r` with the wizard's headers: never kept, never sniffed, no referrer,
/// and nothing loaded or framed. The reply's shape is site's.
fn kit(r: Response<http_body_util::Full<Bytes>>) -> Response<Out> {
    let mut r = r.map(axum::body::Body::new);
    let h = r.headers_mut();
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

fn full(status: StatusCode, kind: &'static str, body: impl Into<Bytes>) -> Response<Out> {
    kit(site::reply(status, kind, body))
}

fn answer(status: StatusCode, v: &Value) -> Response<Out> {
    kit(site::json(status, v))
}

/// A refusal in the one error shape (#2093), named by its status's class.
fn error(status: StatusCode, why: &str) -> Response<Out> {
    problem(status, kind_of(status), why, &Beside::default())
}

/// A refusal with the wizard's own members beside the named ones.
fn refuse(status: StatusCode, why: &str, more: &Beside) -> Response<Out> {
    problem(status, kind_of(status), why, more)
}

/// The kind a refusal of `status` is named by when no named kind tells
/// it apart: its class, as the workshop names its own.
fn kind_of(status: StatusCode) -> &'static str {
    match status.as_u16() {
        400 => "bad-request",
        401 => "sign-in",
        403 => "forbidden",
        404 => "not-found",
        409 => "conflict",
        413 => "too-large",
        429 => "too-many",
        502 => "bad-gateway",
        503 => "unavailable",
        s if s < 500 => "bad-request",
        _ => "internal",
    }
}

/// The members a refusal of the wizard carries beside the named ones,
/// what its page reads; each is written only when set.
#[derive(Default, serde::Serialize)]
struct Beside {
    #[serde(skip_serializing_if = "Option::is_none")]
    sign_in: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    busy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stale: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u64>,
    /// The draft's version. `Some(None)` writes it as null: a refusal
    /// before the draft's version was read says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<Option<u32>>,
}

/// The one error shape, RFC 9457 (#2093): [`site::problem`]'s `type`,
/// `title` and `status`, the sentence kept under `error` while the
/// readers move, and the members of `more` the wizard's page reads
/// beside them (`sign_in`, `version`, `stale`, `count`, `busy`). A member
/// of `more` never takes the place of a named one.
fn problem(status: StatusCode, kind: &str, why: &str, more: &Beside) -> Response<Out> {
    let r = site::problem(status, kind, why);
    let more = serde_json::to_value(more).unwrap_or_else(|_| json!({}));
    let Some(more) = more.as_object().filter(|m| !m.is_empty()) else {
        return kit(r);
    };
    let (parts, mut body) = r.into_parts();
    // A `Full` holds its one frame ready: the first poll gives it.
    let mut cx = Context::from_waker(std::task::Waker::noop());
    let bytes = match Pin::new(&mut body).poll_frame(&mut cx) {
        Poll::Ready(Some(Ok(frame))) => frame.into_data().unwrap_or_default(),
        _ => Bytes::new(),
    };
    let mut v: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    if let Some(o) = v.as_object_mut() {
        for (k, x) in more {
            o.entry(k.clone()).or_insert_with(|| x.clone());
        }
    }
    kit(Response::from_parts(
        parts,
        http_body_util::Full::new(Bytes::from(v.to_string())),
    ))
}

/// One accept of a serve listener: Ok carries the new connection.
trait AcceptSource: Send + 'static {
    type Io: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static;
    type Addr: Send;
    fn accept(&mut self) -> impl Future<Output = std::io::Result<(Self::Io, Self::Addr)>> + Send;
    fn local_addr(&self) -> std::io::Result<Self::Addr>;
}

impl AcceptSource for tokio::net::TcpListener {
    type Io = tokio::net::TcpStream;
    type Addr = std::net::SocketAddr;
    async fn accept(&mut self) -> std::io::Result<(Self::Io, Self::Addr)> {
        tokio::net::TcpListener::accept(self).await
    }
    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        tokio::net::TcpListener::local_addr(self)
    }
}

/// The accept loop of the serve, with the base's line: every accept
/// error is said, and the loop goes on. The errors that end one
/// connection pass straight to the next try; the ones that outlive it
/// rest a second first, the backoff axum's own loop gives (it logs
/// through tracing, which is off here, so without this they are
/// silent).
async fn accept_again<S: AcceptSource>(
    source: &mut S,
    mut report: impl FnMut(&str),
) -> (S::Io, S::Addr) {
    loop {
        match source.accept().await {
            Ok(pair) => return pair,
            Err(e) => {
                report(&format!("industry-wizard: accept: {e}"));
                if is_connection_error(&e) {
                    continue;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// The kinds that end one connection, not the serving. Copied from
/// axum 0.8.9's own filter, so the rest matches its loop.
fn is_connection_error(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::ConnectionRefused
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::ConnectionReset
    )
}

/// The listener axum's serve accepts on: its own loop shape, with the
/// errors said on stderr as the hand-written loop said them (#2185).
struct LoudListener<S> {
    source: S,
}

impl<S: AcceptSource> axum::serve::Listener for LoudListener<S> {
    type Io = S::Io;
    type Addr = S::Addr;
    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        accept_again(&mut self.source, |line| eprintln!("{line}")).await
    }
    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.source.local_addr()
    }
}

/// A draft that is not there, or not the asker's: the same answer for both.
fn no_draft() -> Response<Out> {
    error(StatusCode::NOT_FOUND, NO_DRAFT)
}

fn broken(e: &str) -> Response<Out> {
    // The store's words name no person and no text, so they may be logged.
    eprintln!("industry-wizard: {e}");
    error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Something went wrong. Your draft is kept.",
    )
}

/// The page of one factory, an askama template under `assets/`. Each value
/// it writes is escaped by `site::Html` (`askama.toml`).
#[derive(Template)]
#[template(path = "wizard.html")]
struct Page<'a> {
    factory: &'a str,
    landing: &'a str,
    tickets: &'a str,
    issue: &'a str,
}
/// Where the page links an open issue the wizard offers to go to instead,
/// with `{n}` for its number: the ticket's page in the shell,
/// `<landing origin>/f/<factory>/t/<n>` (#2098, spec
/// `docs/specs/2026-12-01-ui-layer.md`), as the workshop's pages link a
/// ticket, and not the factory site's `/host/ticket/<n>`, which only
/// redirects there. Empty when the landing site is no origin or the
/// factory's name no part of that address, and the page then offers no
/// link: a ticket's address on its own site is the ports' link (#1950).
pub fn issue_link(factory: &str, landing: &str) -> String {
    let landing = landing.trim_end_matches('/');
    if settings::is_name(factory) && settings::is_origin(landing) {
        format!("{landing}/f/{factory}/t/{{n}}")
    } else {
        String::new()
    }
}

/// A factory's page: its script and styles from here alone, and framed
/// only by its own dashboard. Without one, by nothing. The page is told
/// the landing site's origin, the one its sign-in code may come from, the
/// workshop's chat site beside it, whose ticket pages it frames after
/// filing, and where an existing issue opens, and nothing else.
fn page(factory: &str, site: &Site, landing: &str) -> Response<Out> {
    let dashboard = site.dashboard.as_deref();
    let issue = issue_link(factory, landing);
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
         font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; {frames}frame-ancestors {ancestors}"
    );
    let page = Page {
        factory,
        landing,
        tickets: &tickets,
        issue: &issue,
    };
    let Ok(html) = page.render() else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the page could not be made",
        );
    };
    let Ok(v) = HeaderValue::from_str(&csp) else {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the page could not be made",
        );
    };
    let mut r = full(StatusCode::OK, "text/html; charset=utf-8", html);
    r.headers_mut().insert(header::CONTENT_SECURITY_POLICY, v);
    r
}

/// The page's scripts and styles ([`crate::assets`]), whose names hold a
/// hash of their bytes, and the theme's fonts. A new release names a changed
/// script or style anew, so a browser may keep each for good; `full` already
/// sends nosniff. The theme is the pinned tehas release's
/// ([`site::theme`]); its font paths are rewritten here to `/assets/`,
/// and its name follows the source bytes, as the rewrite is fixed in the
/// binary. The scripts and styles go out gzip, compressed once, to a browser
/// that takes that; the fonts are compressed already.
fn asset(path: &str, request: &HeaderMap) -> Option<Response<Out>> {
    static THEME: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| site::theme::theme_at("/assets/"));
    static PACKED: site::gzip::Packed = site::gzip::Packed::new();
    let hashed = if path == crate::assets::THEME_BEESKNEES26_CSS {
        Some(("text/css; charset=utf-8", Bytes::from(THEME.as_str())))
    } else {
        crate::assets::FILES
            .iter()
            .find(|a| a.path == path)
            .map(|a| (a.kind, Bytes::from_static(a.bytes)))
    };
    let Some((kind, bytes)) = hashed else {
        let (kind, bytes) = site::theme::font_file(path.strip_prefix("/assets/")?)?;
        let mut r = full(StatusCode::OK, kind, Bytes::from_static(bytes));
        r.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(FONT_CACHE));
        return Some(r);
    };
    let body = PACKED.body(path, request, bytes);
    let mut r = full(StatusCode::OK, kind, body.bytes.clone());
    body.mark(r.headers_mut());
    r.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(HASHED_CACHE),
    );
    Some(r)
}

/// A script under the plain name an import asks for: the page has no
/// import map, so it allows no script inside it ([`crate::assets::PLAIN`]).
/// It is checked before each use.
fn plain(path: &str, request: &HeaderMap) -> Option<Response<Out>> {
    let file = |to: &str| {
        crate::assets::FILES
            .iter()
            .find(|a| a.path == to)
            .map(|a| (a.kind, Bytes::from_static(a.bytes)))
    };
    let mut r = kit(site::modules::plain(
        path,
        &crate::assets::PLAIN,
        file,
        request,
    )?);
    r.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    Some(r)
}

/// A file named by the hash of its bytes never changes.
const HASHED_CACHE: &str = "public, max-age=31536000, immutable";
/// The fonts keep their names across releases.
const FONT_CACHE: &str = "max-age=3600";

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

/// The page side as a route table (#2091). Each arm keeps its answer in
/// the function it had; the table says which path shape reaches which.
/// The arms take `any` and check the method themselves: a method no arm
/// has answers the page 404, as it always did, and never a 405.
fn page_gone() -> Response<Out> {
    error(StatusCode::NOT_FOUND, "There is no such page.")
}

async fn h_health(req: AxumRequest) -> Response<Out> {
    if req.method() != Method::GET {
        return page_gone();
    }
    full(StatusCode::OK, "text/plain; charset=utf-8", "ok")
}

async fn h_page<M: Model>(State(app): State<Arc<App<M>>>, req: AxumRequest) -> Response<Out> {
    if req.method() != Method::GET {
        return page_gone();
    }
    match site::segments(req.uri().path()).as_slice() {
        [_, factory] => match app.sites.get(*factory) {
            Some(site) => page(factory, site, app.workshop.landing()),
            None => error(StatusCode::NOT_FOUND, "There is no wizard here."),
        },
        _ => page_gone(),
    }
}

async fn h_assets(req: AxumRequest) -> Response<Out> {
    if req.method() != Method::GET {
        return page_gone();
    }
    let path = req.uri().path();
    // The plain names live under /assets/ too and are checked first, as
    // they were before the table.
    if let Some(r) = plain(path, req.headers()) {
        return r;
    }
    asset(path, req.headers()).unwrap_or_else(page_gone)
}

async fn h_plain(req: AxumRequest) -> Response<Out> {
    if req.method() != Method::GET {
        return page_gone();
    }
    plain(req.uri().path(), req.headers()).unwrap_or_else(page_gone)
}

/// One api request read as [`h_api`] reads it, kept whole so the
/// per-draft arms and the catch-all read the same shape from one
/// owner (#2091). The guards answer in `h_api`'s order: a path
/// without a factory word is the page 404, and a factory the wizard
/// does not serve answers before the body is read.
struct ApiCall {
    factory: String,
    method: Method,
    rest: Vec<String>,
    query: String,
    session: Option<String>,
    body: Value,
}

impl ApiCall {
    /// The call as [`App::api`] takes it, borrowed from this read.
    fn call<'a>(&'a self, site: &'a Site) -> Call<'a> {
        Call {
            factory: &self.factory,
            site,
            method: &self.method,
            rest: &self.rest,
            query: &self.query,
            session: self.session.as_deref(),
            body: &self.body,
        }
    }

    /// The draft the path names, when the id segment after `drafts`
    /// is a number. The per-draft arms ask this first: a non-numeric
    /// id is not a draft, and the call rides to [`App::api`] with the
    /// rest, as it did before the arms, so the collection answers and
    /// a made-up id keeps its 404.
    fn draft_id(&self) -> Option<i64> {
        self.rest.get(1).and_then(|s| s.parse::<i64>().ok())
    }
}

/// Reads the request as [`h_api`] read it, and hands back the site the
/// factory names along with the call. A failed guard answers, as there.
async fn api_call<M>(
    app: &Arc<App<M>>,
    req: AxumRequest,
) -> Result<(ApiCall, &Site), Box<Response<Out>>> {
    let path = req.uri().path().to_owned();
    let parts = site::segments(&path);
    let Some(factory) = parts.get(1).copied() else {
        return Err(Box::new(page_gone()));
    };
    let Some(site) = app.sites.get(factory) else {
        return Err(Box::new(error(
            StatusCode::NOT_FOUND,
            "There is no wizard here.",
        )));
    };
    let method = req.method().clone();
    let query = req.uri().query().unwrap_or("").to_owned();
    let session = req
        .headers()
        .get(workshop::SESSION_HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = if method == Method::POST {
        match read_body(req.into_body()).await {
            Ok(v) => v,
            Err(r) => return Err(r),
        }
    } else {
        json!({})
    };
    let rest: Vec<String> = parts.iter().skip(2).map(|s| (*s).to_owned()).collect();
    Ok((
        ApiCall {
            factory: factory.to_owned(),
            method,
            rest,
            query,
            session,
            body,
        },
        site,
    ))
}

/// One request on the api side: the site, the frame's session, the call.
/// The table admits the api shape only; [`App::api`] stays the one owner
/// of what a call is and answers, as `split` stayed the parse owner in
/// the gateway's move. Methods are checked there, never by the table: a
/// method no arm has answers what it always did, never a 405. The path
/// is read with [`site::segments`], as it was in `handle`, so the
/// spellings the matcher lets through answer what they always did.
async fn h_api<M: Model + 'static>(
    State(app): State<Arc<App<M>>>,
    req: AxumRequest,
) -> Response<Out> {
    api_answer(app, req).await
}

/// Whether the path has the api shape: the api word and a factory word
/// after it. `handle` decides a `HEAD`'s side with it, and the fallback
/// sends such paths to the api's answers (#2091).
fn api_shape(parts: &[&str]) -> bool {
    matches!(parts, ["api", _, ..])
}

/// The fallback of the table (#2091): a path with the api shape is a
/// call no arm answers, and answers from `App::api` as the catch-all
/// arm had it answer; every other path is the page's 404. Empty
/// segments, a trailing slash included, reach here too and answer what
/// they always did.
async fn h_fallback<M: Model + 'static>(
    State(app): State<Arc<App<M>>>,
    req: AxumRequest,
) -> Response<Out> {
    if !api_shape(&site::segments(req.uri().path())) {
        return page_gone();
    }
    api_answer(app, req).await
}

/// Read the call and let `App::api` answer it, as the catch-all arm
/// did: the api side's one route into the call dispatcher (#2091).
async fn api_answer<M: Model + 'static>(app: Arc<App<M>>, req: AxumRequest) -> Response<Out> {
    let (ac, site) = match api_call(&app, req).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    Arc::clone(&app).api(&ac.call(site)).await
}

/// The draft itself on the table (#2091): GET answers `show` with its
/// stream, DELETE discards a draft that is not filed, and any other
/// method has no answer, as it had none in `App::api`'s draft arm.
/// The preamble and the row run first for every method, in that order,
/// as they did there; the answers are the same functions' lines.
async fn h_draft<M: Model + 'static>(
    State(app): State<Arc<App<M>>>,
    req: AxumRequest,
) -> Response<Out> {
    let (ac, site) = match api_call(&app, req).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let Some(id) = ac.draft_id() else {
        return Arc::clone(&app).api(&ac.call(site)).await;
    };
    let call = ac.call(site);
    let (person, _) = match app.preamble(&call).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let row = match app.draft_row(id, &call, &person) {
        Ok(r) => r,
        Err(r) => return *r,
    };
    match ac.method {
        Method::GET => Arc::clone(&app).show(&call, &row),
        Method::DELETE => {
            if row.filed_number.is_some() {
                return error(StatusCode::CONFLICT, FILED);
            }
            app.with_unheld(&[row.id], |free| {
                if free.is_empty() {
                    return error(StatusCode::CONFLICT, BUSY);
                }
                match app.store.discard(row.id) {
                    Ok(()) => answer(StatusCode::OK, &json!({"discarded": true})),
                    Err(e) => broken(&e),
                }
            })
        }
        _ => error(StatusCode::NOT_FOUND, "There is no such call."),
    }
}

/// POST says something of the draft, as the draft arm's `say` line
/// gave it. The other methods answer after the preamble and the row,
/// as they did there; the rules of the arms are [`h_draft`]'s.
async fn h_say<M: Model + 'static>(
    State(app): State<Arc<App<M>>>,
    req: AxumRequest,
) -> Response<Out> {
    let (ac, site) = match api_call(&app, req).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let Some(id) = ac.draft_id() else {
        return Arc::clone(&app).api(&ac.call(site)).await;
    };
    let call = ac.call(site);
    let (person, _) = match app.preamble(&call).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let row = match app.draft_row(id, &call, &person) {
        Ok(r) => r,
        Err(r) => return *r,
    };
    if ac.method != Method::POST {
        return error(StatusCode::NOT_FOUND, "There is no such call.");
    }
    Arc::clone(&app).say(&call, &person, &row)
}

/// POST changes the draft's words, as the draft arm's `change` line
/// gave it. The rules of the arms are [`h_draft`]'s.
async fn h_change<M: Model + 'static>(
    State(app): State<Arc<App<M>>>,
    req: AxumRequest,
) -> Response<Out> {
    let (ac, site) = match api_call(&app, req).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let Some(id) = ac.draft_id() else {
        return Arc::clone(&app).api(&ac.call(site)).await;
    };
    let call = ac.call(site);
    let (person, _) = match app.preamble(&call).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let row = match app.draft_row(id, &call, &person) {
        Ok(r) => r,
        Err(r) => return *r,
    };
    if ac.method != Method::POST {
        return error(StatusCode::NOT_FOUND, "There is no such call.");
    }
    app.change(&call, &row)
}

/// POST keeps the draft a while longer, as the draft arm's `keep`
/// line gave it. The rules of the arms are [`h_draft`]'s.
async fn h_keep<M: Model + 'static>(
    State(app): State<Arc<App<M>>>,
    req: AxumRequest,
) -> Response<Out> {
    let (ac, site) = match api_call(&app, req).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let Some(id) = ac.draft_id() else {
        return Arc::clone(&app).api(&ac.call(site)).await;
    };
    let call = ac.call(site);
    let (person, _) = match app.preamble(&call).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let row = match app.draft_row(id, &call, &person) {
        Ok(r) => r,
        Err(r) => return *r,
    };
    if ac.method != Method::POST {
        return error(StatusCode::NOT_FOUND, "There is no such call.");
    }
    match app.store.keep(row.id, app.now()) {
        Ok(()) => answer(StatusCode::OK, &json!({"kept": true})),
        Err(e) => broken(&e),
    }
}

/// POST files the draft, as the draft arm's `file` line gave it, on
/// the workshop. The rules of the arms are [`h_draft`]'s.
async fn h_file<M: Model + 'static>(
    State(app): State<Arc<App<M>>>,
    req: AxumRequest,
) -> Response<Out> {
    let (ac, site) = match api_call(&app, req).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let Some(id) = ac.draft_id() else {
        return Arc::clone(&app).api(&ac.call(site)).await;
    };
    let call = ac.call(site);
    let (person, session) = match app.preamble(&call).await {
        Ok(v) => v,
        Err(r) => return *r,
    };
    let row = match app.draft_row(id, &call, &person) {
        Ok(r) => r,
        Err(r) => return *r,
    };
    if ac.method != Method::POST {
        return error(StatusCode::NOT_FOUND, "There is no such call.");
    }
    Arc::clone(&app).file(&call, &session, &person, &row).await
}

fn static_router<M: Model + 'static>() -> Router<Arc<App<M>>> {
    Router::new()
        .route("/health", any(h_health))
        .route("/f/{factory}", any(h_page))
        .route("/assets/{name}", any(h_assets))
        // The plain names outside /assets/, all the ones
        // [`crate::assets::PLAIN`] holds beyond the hashed ones.
        .route("/crates/{*rest}", any(h_plain))
        .route("/vendor/{*rest}", any(h_plain))
        // The api side (#2091): the table says which paths are calls,
        // `App::api` says what each one answers. The collection words
        // keep one arm, and the draft and its four verbs have arms of
        // their own, answering from the same functions the draft arm of
        // `App::api` called. A non-numeric id is not a draft and rides
        // to `App::api` in the handler, which keeps the made-up-id 404
        // where it was. The api word alone keeps its own arm, as the
        // matcher's catch-all took no empty rest: the hand-written
        // branch read it as an empty factory and gave the api's 404,
        // not the page's. Every other api shape, a deeper spelling of a
        // draft path included, answers through [`h_fallback`] as the
        // catch-all arm had it answer: the matcher lets no catch-all
        // sit beside named routes, so the fallback carries the rest.
        // The arms take `any` and check the method themselves, as here.
        .route("/api/", any(h_api))
        .route("/api/{factory}/drafts", any(h_api))
        .route("/api/{factory}/drafts/discard-all", any(h_api))
        .route("/api/{factory}/drafts/{id}", any(h_draft))
        .route("/api/{factory}/drafts/{id}/say", any(h_say))
        .route("/api/{factory}/drafts/{id}/change", any(h_change))
        .route("/api/{factory}/drafts/{id}/keep", any(h_keep))
        .route("/api/{factory}/drafts/{id}/file", any(h_file))
        .fallback(h_fallback)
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
            static_router: Mutex::new(Weak::new()),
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

    /// The route table, built on first use and kept weakly: its arms
    /// hold the App through their state, so a strong cache would be a
    /// cycle and an App that never ends (#2144). A call whose table
    /// has ended builds another; while a holder lives, calls share one
    /// table.
    fn table(self: &Arc<Self>) -> Arc<Router<()>> {
        let mut slot = self.static_router.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(table) = slot.upgrade() {
            return table;
        }
        let table = Arc::new(static_router::<M>().with_state::<()>(Arc::clone(self)));
        *slot = Arc::downgrade(&table);
        table
    }

    /// Answers connections on `listener` for ever. The route table is
    /// the server now (#2091): as in the gateway (#2181), its own
    /// accept loop and HTTP/1 serving answer with the arms' replies,
    /// the workspace builds axum without the http2 feature so this is
    /// HTTP/1 only, and no arm reads the peer. A connection the caller
    /// dropped is not the wizard's error. An accept error is answered
    /// inside the loop too: `LoudListener` says it on stderr, as the
    /// hand-written loop did, and accepts again (#2185). axum's serve
    /// does not return; the command names a serving that ever does and
    /// exits failed, so the unit restarts.
    ///
    /// The serving keeps its `Arc` to the table alive, so calls through
    /// `handle` share one table while it serves (#2144).
    pub async fn serve(self: Arc<Self>, listener: tokio::net::TcpListener) -> std::io::Result<()> {
        let table = self.table();
        axum::serve(
            LoudListener { source: listener },
            Router::clone(&table).into_make_service(),
        )
        .await
    }

    /// Answers one request through the route table: the entry the
    /// tests call. The wire goes through [`App::serve`], which hands
    /// its connections to the same table, so what the arms answer is
    /// what the wire carries (#2091, #2191).
    pub async fn handle<B>(self: Arc<Self>, req: Request<B>) -> Response<Out>
    where
        B: Body<Data = Bytes> + Send + 'static,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        // Everything answers from the route table (#2091): the page
        // arms, and every api path through one arm that hands the call
        // to [`App::api`]. A HEAD on the page side rides with the rest:
        // no arm takes it, the page 404 answers it, and the table's
        // route future empties the HEAD body, as hyper never sent one
        // on the wire (#2191).
        let mut svc = Arc::unwrap_or_clone(self.table());
        let (parts, body) = req.into_parts();
        let areq = AxumRequest::from_parts(parts, axum::body::Body::new(body));
        // The table is always ready, and its answer is the whole reply.
        match svc.call(areq).await {
            Ok(r) => r,
            Err(e) => match e {},
        }
    }

    /// What every api call but `session` pays before its answer: the
    /// frame's session must stand, the workshop must vouch for the
    /// person to this factory, and the first call since the start lets a
    /// checkout that could not be made without a token be made now, not
    /// at the next round. `App::api` runs it for every call and the
    /// per-draft arms run it themselves, so these lines have one owner
    /// (#2091).
    async fn preamble(
        self: &Arc<Self>,
        c: &Call<'_>,
    ) -> Result<(Person, String), Box<Response<Out>>> {
        let Some(session) = c.session else {
            return Err(Box::new(refuse(
                StatusCode::UNAUTHORIZED,
                SIGN_IN,
                &Beside {
                    sign_in: Some(true),
                    ..Beside::default()
                },
            )));
        };
        let person = self.who(session, c.factory).await?;
        // The workshop mints the factory's read token only for a session it
        // takes. The first one since the start lets a checkout that could not
        // be made without a token be made now, not at the next round.
        if let Some(site) = self.sites.get(c.factory)
            && site.tools.token.offer(session)
        {
            let app = Arc::clone(self);
            let factory = c.factory.to_owned();
            tokio::spawn(async move {
                if let Some(site) = app.sites.get(&factory)
                    && let Some(t) = site.tools.token().await
                    && let Err(e) = site.tools.checkout.refresh(&t).await
                {
                    eprintln!("industry-wizard: {factory}: {e}");
                }
            });
        }
        Ok((person, session.to_owned()))
    }

    /// The row of the draft the path names: another person's draft is no
    /// draft, and a store that will not answer is broken. The lines of
    /// `App::api`'s draft arm, shared with the per-draft arms (#2091).
    fn draft_row(
        &self,
        id: i64,
        c: &Call<'_>,
        person: &Person,
    ) -> Result<DraftRow, Box<Response<Out>>> {
        match self.store.owned(id, c.factory, &person.login).transpose() {
            None => Err(Box::new(no_draft())),
            Some(Err(e)) => Err(Box::new(broken(&e))),
            Some(Ok(r)) => Ok(r),
        }
    }

    async fn api(self: Arc<Self>, c: &Call<'_>) -> Response<Out> {
        if c.method == Method::POST && c.rest == ["session"] {
            return self.session(c.body).await;
        }
        let (person, session) = match self.preamble(c).await {
            Ok(v) => v,
            Err(r) => return *r,
        };
        let rest: Vec<&str> = c.rest.iter().map(String::as_str).collect();
        let m = c.method;
        match rest.as_slice() {
            ["drafts"] if m == Method::GET => self.list(c, &person),
            ["drafts"] if m == Method::POST => self.start(c, &person),
            ["drafts", "discard-all"] if m == Method::POST => self.discard_all(c, &person),
            ["drafts", id, more @ ..] => {
                let Some(id) = id.parse::<i64>().ok() else {
                    return no_draft();
                };
                let row = match self.draft_row(id, c, &person) {
                    Ok(r) => r,
                    Err(r) => return *r,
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
                        Arc::clone(&self).file(c, &session, &person, &row).await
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
            Ok(a) if a.status == 401 => refuse(
                StatusCode::UNAUTHORIZED,
                "That sign-in did not work. Sign in again.",
                &Beside {
                    sign_in: Some(true),
                    ..Beside::default()
                },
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
                return Err(Box::new(refuse(
                    StatusCode::UNAUTHORIZED,
                    SIGN_IN,
                    &Beside {
                        sign_in: Some(true),
                        ..Beside::default()
                    },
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
            return refuse(
                StatusCode::CONFLICT,
                COUNT_CHANGED,
                &Beside {
                    count: Some(have),
                    ..Beside::default()
                },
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
                let shaped_with = match self.store.shaped_with(row.id) {
                    Ok(s) => s,
                    Err(e) => return broken(&e),
                };
                let busy = self.running().contains(&row.id);
                let mut draft = draft_json(row, self.now());
                draft["shaped_with"] = json!(shaped_with);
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
        let mut r = Response::new(axum::body::Body::new(Lines(rx)));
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
        // Counted before it is kept: a message the limits cannot see is
        // refused, not let through.
        if let Err(e) = self.store.note_message(c.factory, &p.login, now) {
            self.running().remove(&row.id);
            return uncounted(&e, version);
        }
        let step = match self.store.say(row.id, text, now) {
            Ok(s) => s,
            Err(e) => {
                self.running().remove(&row.id);
                return broken(&e);
            }
        };
        let factory = c.factory.to_owned();
        let draft = row.id;
        tokio::spawn(async move {
            // Removed whatever the turn does, a panic included.
            let _done = Done(&self, draft);
            if let Some(site) = self.sites.get(&factory) {
                // A chat never fails for want of its skills: without them,
                // the turn runs on the wizard's own rules.
                let skills = self.workshop.skills(&factory).await.unwrap_or_else(|e| {
                    eprintln!("wizard: {factory}: no plugin skills this turn: {e}");
                    PluginSkills::none(ChatHost::Wizard)
                });
                turn::run(&self.model, &site.tools, &self.store, draft, &skills, now).await;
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

    /// Gives back the use of a press that filed nothing. One that cannot be
    /// given back stays counted, which only ever holds the limit tighter.
    fn unfiled(&self, press: &Press, now: i64) {
        if let Err(e) = self.store.unnote_filed(&press.factory, &press.login, now) {
            eprintln!("industry-wizard: a press that filed nothing stays counted: {e}");
        }
    }

    /// `file` under the draft's lock.
    async fn file_held(&self, press: &Press) -> Response<Out> {
        let (session, draft, version) = (press.session.as_str(), press.draft, press.version);
        // Read again under the lock: a press before this one may have filed.
        let row = match self.store.draft(draft) {
            Ok(Some(r)) => r,
            Ok(None) => return no_draft(),
            Err(e) => return broken(&e),
        };
        if let Some(number) = row.filed_number {
            let url = self.store.filed_url(row.id).ok().flatten();
            return answer(StatusCode::OK, &json!({"number": number, "url": url}));
        }
        // A turn may change the ticket the person reviewed.
        if self.running().contains(&row.id) {
            return refuse(
                StatusCode::CONFLICT,
                BUSY_FILE,
                &Beside {
                    busy: Some(true),
                    version: Some(Some(row.version)),
                    ..Beside::default()
                },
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
        // Counted before it is filed: once the issue is filed, a failed
        // count could only be dropped or answered as a failure.
        if let Err(e) = self.store.note_filed(&press.factory, &press.login, now) {
            return uncounted(&e, version);
        }
        let a = match self
            .workshop
            .file(session, &press.factory, &key, title, body)
            .await
        {
            Ok(a) => a,
            // The workshop may still file, so the press stays counted.
            Err(_) => {
                return refuse(
                    StatusCode::BAD_GATEWAY,
                    WORKSHOP_DOWN,
                    &Beside {
                        version: Some(Some(version)),
                        ..Beside::default()
                    },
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
                let _ = self
                    .store
                    .append(row.id, Who::Note, &format!("Filed as #{number}."), now);
                answer(StatusCode::OK, &json!({"number": number, "url": url}))
            }
            (401, _) => {
                self.unfiled(press, now);
                refuse(
                    StatusCode::UNAUTHORIZED,
                    SIGN_IN,
                    &Beside {
                        sign_in: Some(true),
                        version: Some(Some(version)),
                        ..Beside::default()
                    },
                )
            }
            // The workshop's words as they are: a 409 says an earlier press may
            // have filed, and the person checks GitHub before filing again.
            (status, _) => {
                if nothing_filed(status) {
                    self.unfiled(press, now);
                }
                let status = StatusCode::from_u16(status)
                    .ok()
                    .filter(|s| s.is_client_error())
                    .unwrap_or(StatusCode::BAD_GATEWAY);
                let why = a.error().unwrap_or(WORKSHOP_DOWN);
                refuse(
                    status,
                    why,
                    &Beside {
                        version: Some(Some(version)),
                        ..Beside::default()
                    },
                )
            }
        }
    }
}

/// Whether the workshop's answer to a press says no issue was made: it
/// refused the press before asking GitHub, or GitHub refused the issue. A
/// 409 may be an earlier press still being looked for, and a 5xx or a
/// filing with no number may have made the issue, so those stay counted.
fn nothing_filed(status: u16) -> bool {
    matches!(status, 400 | 401 | 403 | 404 | 422)
}

/// A request whose use the store could not count. The store's words name no
/// person and no text, so they may be logged.
fn uncounted(e: &str, version: u32) -> Response<Out> {
    eprintln!("industry-wizard: a use not counted, so refused: {e}");
    refuse(
        StatusCode::SERVICE_UNAVAILABLE,
        UNCOUNTED,
        &Beside {
            version: Some(Some(version)),
            ..Beside::default()
        },
    )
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
    refuse(
        status,
        why.text(),
        &Beside {
            version: Some(version),
            ..Beside::default()
        },
    )
}

fn stale_answer(stale: &Stale, version: u32) -> Response<Out> {
    match stale {
        Stale::Changed => problem(
            StatusCode::CONFLICT,
            "stale",
            STALE,
            &Beside {
                stale: Some(true),
                version: Some(Some(version)),
                ..Beside::default()
            },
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

#[cfg(test)]
mod loud_accept {
    use super::*;
    use std::collections::VecDeque;

    struct Flaky {
        fails: VecDeque<std::io::Error>,
    }

    impl AcceptSource for Flaky {
        type Io = tokio::io::DuplexStream;
        type Addr = std::net::SocketAddr;
        async fn accept(&mut self) -> std::io::Result<(Self::Io, Self::Addr)> {
            match self.fails.pop_front() {
                Some(e) => Err(e),
                None => Ok((tokio::io::duplex(8).0, "127.0.0.1:9".parse().unwrap())),
            }
        }
        fn local_addr(&self) -> std::io::Result<Self::Addr> {
            Ok("127.0.0.1:9".parse().unwrap())
        }
    }

    /// The serve's loop keeps the base's line for every accept error
    /// and rests only on the errors that outlive the connection, the
    /// backoff axum's own loop gives (#2185).
    #[tokio::test(start_paused = true)]
    async fn an_accept_error_is_said_and_only_the_standing_ones_rest() {
        let reset = || std::io::Error::from(std::io::ErrorKind::ConnectionReset);
        let mut said: Vec<String> = Vec::new();
        let mut source = Flaky {
            fails: VecDeque::from([std::io::Error::other("the socket is tired"), reset()]),
        };
        let start = tokio::time::Instant::now();
        let (io, _addr) = accept_again(&mut source, |line| said.push(line.to_owned())).await;
        drop(io);
        assert_eq!(
            said,
            vec![
                "industry-wizard: accept: the socket is tired".to_owned(),
                format!("industry-wizard: accept: {}", reset()),
            ]
        );
        // One second for the standing error, nothing for the one that
        // ends a connection.
        assert_eq!(tokio::time::Instant::now() - start, Duration::from_secs(1));
    }
}

#[cfg(test)]
mod table_cache {
    use super::*;

    /// A model that answers nothing: the table test never asks.
    struct Silent;

    impl Model for Silent {
        async fn ask(
            &self,
            _messages: &[model_client::Message],
            _tools: &[model_client::Tool],
        ) -> Result<model_client::Answer, model_client::Failure> {
            unreachable!("the table test asks nothing of the model")
        }
    }

    /// Two calls while a holder lives share one table: the weak slot
    /// keeps the table it built, not a fresh one per call (#2144).
    /// The test comes with the change: table() is new, so no red
    /// preceded it.
    #[test]
    fn two_calls_while_a_holder_lives_share_one_table() {
        let dir = testing::TestDir::new("wizard-table");
        let store = Store::open(&dir.path().join("wizard.db")).unwrap();
        let workshop = Workshop::new(
            "http://workshop.invalid",
            "http://industry.example.org",
            crate::Secret::new("k"),
        )
        .unwrap();
        let app = Arc::new(App::new(Silent, store, workshop, WizardLimits::default()));
        let a = app.table();
        let b = app.table();
        assert!(Arc::ptr_eq(&a, &b), "the second call built another table");
    }

    /// A call whose table has ended builds another: the ended table
    /// leaves the weak slot, and the next call fills it with a live
    /// table that is not the ended one (#2144). The test comes with
    /// the change; its red is shown against a weakened table(), not
    /// against a missing feature.
    #[test]
    fn a_call_whose_table_ended_builds_another() {
        let dir = testing::TestDir::new("wizard-table-rebuild");
        let store = Store::open(&dir.path().join("wizard.db")).unwrap();
        let workshop = Workshop::new(
            "http://workshop.invalid",
            "http://industry.example.org",
            crate::Secret::new("k"),
        )
        .unwrap();
        let app = Arc::new(App::new(Silent, store, workshop, WizardLimits::default()));
        let a = app.table();
        let weak_a = Arc::downgrade(&a);
        assert!(
            app.static_router
                .lock()
                .unwrap()
                .upgrade()
                .is_some_and(|t| Arc::ptr_eq(&t, &a)),
            "the live table did not sit in the slot"
        );
        drop(a);
        assert!(
            app.static_router.lock().unwrap().upgrade().is_none(),
            "the ended table stayed in the slot"
        );
        let b = app.table();
        assert!(
            app.static_router
                .lock()
                .unwrap()
                .upgrade()
                .is_some_and(|t| Arc::ptr_eq(&t, &b)),
            "the rebuilt table did not fill the slot"
        );
        assert!(
            weak_a.upgrade().is_none(),
            "the ended table came back to life: the call reused it"
        );
    }
}

#[cfg(test)]
mod one_error_shape {
    use super::*;

    /// A refusal's own members are written beside the named ones only
    /// when set, a version not read yet as null; the stale draft's kind
    /// is its own and a 500's is `internal` (#2093).
    #[tokio::test]
    async fn the_wizard_s_members_sit_beside_the_named_ones() {
        let r = problem(
            StatusCode::CONFLICT,
            "stale",
            "Look again.",
            &Beside {
                stale: Some(true),
                version: Some(None),
                ..Beside::default()
            },
        );
        assert_eq!(
            r.headers()[header::CONTENT_TYPE],
            "application/problem+json"
        );
        let b = r.into_body().collect().await.unwrap().to_bytes();
        let b: Value = serde_json::from_slice(&b).unwrap();
        let keys: Vec<&str> = b.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(
            keys,
            ["type", "title", "status", "error", "stale", "version"]
        );
        assert_eq!(b["title"], "Look again.");
        assert_eq!(b["error"], "Look again.");
        assert_eq!(b["status"], 409);
        assert_eq!(b["stale"], true);
        assert!(b["version"].is_null());
        assert!(b["type"].as_str().unwrap().ends_with(":stale"));
        let r = error(StatusCode::INTERNAL_SERVER_ERROR, "Broken.");
        let b = r.into_body().collect().await.unwrap().to_bytes();
        let b: Value = serde_json::from_slice(&b).unwrap();
        assert!(b["type"].as_str().unwrap().ends_with(":internal"), "{b}");
        assert_eq!(b.as_object().unwrap().len(), 4, "{b}");
    }
}
