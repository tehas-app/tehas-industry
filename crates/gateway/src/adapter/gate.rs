//! The request gate of the adapter listener: versions 1 and 2 of "What an
//! upstream must do" (tehas-factory
//! `docs/specs/2026-11-25-plugins-2.0.0-operator.md`, revision 14, part
//! 10.4, with 10.3's path rules). Version 2 is what a 2.2 factory speaks;
//! version 1 is served for a 2.1 factory by the same code, one step after
//! the gate: the fixed table of [`super::mint`]. It reads a request's
//! method, target and headers and answers either the parsed request or the
//! refusal, with its status. It reads no body and holds no state, so each
//! rule is a plain function a test can call.
//!
//! The statuses the spec names: an unknown class is `400`. The ones it
//! leaves open are settled among `400`, `403`, `502`, `503` and `504`, the
//! gate's here and the rest in the listener ([`super`]) and its forward
//! ([`super::forward`]):
//! - `400` for every request that is not of the protocol's form: a
//!   `CONNECT`, a full target URL, a version other than `/v1/`, a path or
//!   host the rules refuse, a header the protocol refuses, a header it
//!   needs missing or malformed, or `Authorization` twice. The request is
//!   wrong whatever the upstream's state, so it is the factory's to fix.
//!   Each refusal of the gate's carries `Tehas-Upstream-Error: protocol`,
//!   so the factory tells it from a supplier's own `400`, which never
//!   carries the word (#1773). The forward adds a request body it
//!   does not take.
//! - `503` with `Tehas-Upstream-Error` for what is the upstream's own here:
//!   a deadline already passed (`deadline`, the upstream doesn't send what
//!   it can't finish by then).
//! - `403` with `Tehas-Upstream-Error: destination` is the destinations'
//!   (a host outside the factory's list for its class, in every class),
//!   which the listener judges after the gate, by the factory.
//! - What passes the gate and its destination is forwarded in `none` and
//!   `person`; the forward's own failures are a `502`, `503` or `504` with
//!   `Tehas-Upstream-Error` naming each, and what is not served a `503`.
//!
//! Two rules beside 10.4's, for the forwarding: an upgrade (`Connection:
//! upgrade`, `Upgrade`, or h2c's `HTTP2-Settings`) is refused, since a
//! request is answered, never tunnelled; and an origin route takes the
//! methods of a REST call alone, [`ORIGIN_METHODS`].

use chrono::{DateTime, Utc};
use hyper::header::{
    AUTHORIZATION, CONNECTION, CONTENT_LENGTH, COOKIE, HeaderMap, TRANSFER_ENCODING, UPGRADE,
};
use hyper::{Method, StatusCode, Uri};

/// The protocol of a request, by the version word of its target. Version 2
/// is what a 2.2 factory speaks; version 1 is served for a 2.1 factory by
/// the same code after one step, the fixed table of [`super::mint`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Version {
    One,
    Two,
}

/// The credential class of a request, `/<version>/<class>/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// Attach the factory's installation credential.
    Adapter,
    /// Forward the factory's `Authorization`, a person's token, untouched.
    Person,
    /// Attach nothing.
    None,
    /// The credential host's way back for one row of a call under way:
    /// version 2 alone.
    Open,
}

impl Class {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Class::Adapter => "adapter",
            Class::Person => "person",
            Class::None => "none",
            Class::Open => "open",
        }
    }
}

/// What a request asks for, once it is of the protocol's form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// `/<version>/<class>/<host><path>`, with the query kept apart.
    Origin {
        version: Version,
        class: Class,
        host: String,
        path: String,
        query: Option<String>,
    },
    /// One of the core-only routes.
    Core(Version, Core),
}

/// A core-only route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Core {
    /// `/v1/fetch/<form>`, by its first word.
    Fetch,
    /// `/v1/mint/cycle`: the cycle's credential, bounded by
    /// `Tehas-Permissions`.
    MintCycle,
    /// `/v2/mint/<scope>`: one scope, asked raw.
    MintScope(String),
    /// `/v2/app`: what the site says of the App.
    App,
    /// `/v1/signin/exchange` and `/v2/signin/exchange`.
    Signin,
}

impl Route {
    pub(crate) fn version(&self) -> Version {
        match self {
            Route::Origin { version, .. } | Route::Core(version, _) => *version,
        }
    }

    /// The class word a record names: the class, or the core route's word.
    pub(crate) fn class_word(&self) -> &'static str {
        match self {
            Route::Origin { class, .. } => class.word(),
            Route::Core(_, Core::Fetch) => "fetch",
            Route::Core(_, Core::MintCycle | Core::MintScope(_)) => "mint",
            Route::Core(_, Core::App) => "app",
            Route::Core(_, Core::Signin) => "signin",
        }
    }
}

/// A request the gate passes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Passed {
    pub(crate) route: Route,
    pub(crate) request_id: String,
    /// `Tehas-Deadline`, still ahead when the gate read it.
    pub(crate) deadline: DateTime<Utc>,
    /// `Tehas-Permissions` as parsed, version 1 alone: the `adapter` class
    /// and `mint/cycle` carry it, and what reads it reads this, never the
    /// header.
    pub(crate) permissions: Option<Permissions>,
    /// `Tehas-Scope`, version 2 alone: the `adapter` class carries it. The
    /// word is the entry's to know; the gate only reads its grammar.
    pub(crate) scope: Option<String>,
}

/// The level of one `Tehas-Permissions` pair, `Read` below `Write`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Level {
    Read,
    Write,
}

impl Level {
    /// The level as GitHub writes it.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Level::Read => "read",
            Level::Write => "write",
        }
    }
}

/// `Tehas-Permissions`, parsed: one or more `name:level` pairs by single
/// spaces, in the order sent. A name is one or more of `a` to `z` and `_`,
/// a level `read` or `write`; each name comes once, and at most
/// [`PERMISSIONS_MAX`] come. Anything else is refused (#1773). Version 1
/// alone sends it: version 2 asks one scope word instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Permissions(Vec<(String, Level)>);

/// The most names one `Tehas-Permissions` holds.
const PERMISSIONS_MAX: usize = 16;

impl Permissions {
    /// The pairs, in the order sent.
    pub(crate) fn pairs(&self) -> &[(String, Level)] {
        &self.0
    }

    /// The pairs of `value`, or None when it is not of the grammar.
    pub(crate) fn parse(value: &[u8]) -> Option<Permissions> {
        let text = std::str::from_utf8(value).ok()?;
        let mut pairs: Vec<(String, Level)> = Vec::new();
        for pair in text.split(' ') {
            let (name, level) = pair.split_once(':')?;
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
                return None;
            }
            let level = match level {
                "read" => Level::Read,
                "write" => Level::Write,
                _ => return None,
            };
            if pairs.len() == PERMISSIONS_MAX || pairs.iter().any(|(n, _)| *n == name) {
                return None;
            }
            pairs.push((name.to_owned(), level));
        }
        Some(Permissions(pairs))
    }
}

/// A request the gate refuses: the status, the `Tehas-Upstream-Error` word
/// ([`PROTOCOL`] for a `400`, or the word of a status of the upstream's
/// own), and the reason, a fixed phrase that
/// never holds a value of the request. What of the request was read before
/// the refusal, for its record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refused {
    pub(crate) status: StatusCode,
    pub(crate) upstream_error: Option<&'static str>,
    pub(crate) why: &'static str,
    /// Boxed, so a refusal stays small beside the request it answers.
    pub(crate) route: Option<Box<Route>>,
    pub(crate) request_id: Option<String>,
}

pub(crate) const REQUEST_ID: &str = "tehas-request-id";
pub(crate) const DEADLINE: &str = "tehas-deadline";
pub(crate) const PORT_METHOD: &str = "tehas-port-method";
pub(crate) const PERMISSIONS: &str = "tehas-permissions";
/// The scope the `adapter` class asks of a version 2 request, where
/// version 1 sends `Tehas-Permissions`.
pub(crate) const SCOPE: &str = "tehas-scope";
/// The headers of the protocol's own the gate reads. Every other
/// `Tehas-*` is refused.
const TEHAS_READ: [&str; 5] = [REQUEST_ID, DEADLINE, PORT_METHOD, PERMISSIONS, SCOPE];
/// h2c's settings header, which comes with its upgrade.
const HTTP2_SETTINGS: &str = "http2-settings";
/// Reserved in version 1: the upstream keeps no idempotency store.
const IDEMPOTENCY_KEY: &str = "idempotency-key";
/// The longest request id taken: an id longer than this is no id the
/// factory makes, and the record would carry it.
const REQUEST_ID_MAX: usize = 128;

/// The methods an origin route takes.
pub(crate) const ORIGIN_METHODS: [Method; 6] = [
    Method::GET,
    Method::HEAD,
    Method::POST,
    Method::PUT,
    Method::PATCH,
    Method::DELETE,
];

/// The word of the 503 a passed request of a route the listener does not
/// serve is answered with: `adapter` and the fetch route.
pub(crate) const NOT_SERVED: &str = "not-served";

/// The word of every `400` the listener answers itself: the gate's, a
/// request body the upstream does not take, and a first line too long or
/// too slow. The request is not of the protocol's form. A supplier's `400`
/// never carries it, nor does a `400` the HTTP parser sends by itself for
/// a broken head.
pub(crate) const PROTOCOL: &str = "protocol";

fn bad(why: &'static str) -> Refused {
    Refused {
        status: StatusCode::BAD_REQUEST,
        upstream_error: Some(PROTOCOL),
        why,
        route: None,
        request_id: None,
    }
}

/// Whether the request, as a class at a host with a path and a query, is a
/// label row of the entry's reach on the factory's own repository: the one
/// request whose path may hold an escaped slash. The listener answers it
/// from the reach it holds ([`super::label_row`]).
pub(crate) type LabelRow<'a> = &'a dyn Fn(Class, &str, &str, Option<&str>) -> bool;

/// Gate one request at `now`. `raw_hash`: the request line as the client
/// sent it held a `#`, which the parsed `uri` no longer shows; the request
/// is refused, and its record keeps the route read up to the `#`.
pub(crate) fn gate(
    method: &Method,
    uri: &Uri,
    raw_hash: bool,
    headers: &HeaderMap,
    now: DateTime<Utc>,
    label_row: LabelRow<'_>,
) -> Result<Passed, Refused> {
    let id = request_id(headers);
    let read_id = id.as_ref().ok().cloned();
    // A refusal keeps what was read before it, for its record.
    let keep = |mut r: Refused, route: Option<&Route>| {
        r.request_id.clone_from(&read_id);
        r.route = route.cloned().map(Box::new);
        r
    };
    if method == Method::CONNECT {
        return Err(keep(bad("CONNECT is not taken"), None));
    }
    if uri.scheme().is_some() || uri.authority().is_some() {
        return Err(keep(bad("a full target URL is not taken"), None));
    }
    let route = route(uri, label_row);
    if raw_hash {
        return Err(keep(
            bad("the path breaks the path rules"),
            route.as_ref().ok(),
        ));
    }
    let route = route.map_err(|r| keep(r, None))?;
    let class = match &route {
        Route::Origin { class, .. } => Some(*class),
        Route::Core(_, _) => None,
    };
    if class.is_some() && !ORIGIN_METHODS.contains(method) {
        return Err(keep(bad("the method is not taken"), Some(&route)));
    }
    headers_allowed(headers, route.version(), class).map_err(|r| keep(r, Some(&route)))?;
    // Version 1 carries the permissions bound in the header; version 2
    // asks one scope word, in the `adapter` class alone.
    let permissions = match route.version() {
        Version::One => permissions(headers).map_err(|r| keep(r, Some(&route)))?,
        Version::Two => None,
    };
    let scope = match &route {
        Route::Origin {
            version: Version::Two,
            class: Class::Adapter,
            ..
        } => Some(scope_word(headers).map_err(|r| keep(r, Some(&route)))?),
        _ => None,
    };
    let request_id = id.map_err(|why| keep(bad(why), Some(&route)))?;
    let deadline = deadline(headers, now).map_err(|r| keep(r, Some(&route)))?;
    // A core-only route refuses what its own rules refuse before it is
    // answered anything else (#2486).
    if let Route::Core(_, core) = &route {
        core_rules(core, method, uri, headers).map_err(|r| keep(r, Some(&route)))?;
    }
    Ok(Passed {
        route,
        request_id,
        deadline,
        permissions,
        scope,
    })
}

/// `Tehas-Permissions` by its grammar, wherever it comes: parsed, or None
/// without it. A second one is already refused. Version 2 alone is refused
/// the header, so it is only asked here of a version 1 request.
fn permissions(headers: &HeaderMap) -> Result<Option<Permissions>, Refused> {
    let Some(v) = headers.get(PERMISSIONS) else {
        return Ok(None);
    };
    Permissions::parse(v.as_bytes())
        .map(Some)
        .ok_or_else(|| bad("Tehas-Permissions is not of its grammar"))
}

/// `Tehas-Scope` of a request that must carry it: one word, a lowercase
/// letter then letters, digits and hyphens, of at most [`SCOPE_MAX`]. The
/// word itself is the entry's to know; the gate judges its grammar only.
fn scope_word(headers: &HeaderMap) -> Result<String, Refused> {
    let refused = || bad("the scope is not a word");
    let v = headers.get(SCOPE).ok_or_else(refused)?;
    let word = v.to_str().map_err(|_| refused())?;
    if !is_scope(word) {
        return Err(refused());
    }
    Ok(word.to_owned())
}

/// The longest scope word taken.
const SCOPE_MAX: usize = 32;

/// Whether `word` is a scope word of the grammar: a lowercase letter then
/// letters, digits and hyphens, of at most [`SCOPE_MAX`]. The word itself
/// names no permission; [`super::mint`]'s table judges what a word may
/// mint.
pub(crate) fn is_scope(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= SCOPE_MAX
        && word.as_bytes()[0].is_ascii_lowercase()
        && !word.as_bytes()[word.len() - 1].is_ascii_punctuation()
        && word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// What the rules of the core-only routes say, all of 10.4: the method
/// each takes, whether a body comes, the headers each needs, and the form
/// prefix `fetch` takes.
fn core_rules(core: &Core, method: &Method, uri: &Uri, headers: &HeaderMap) -> Result<(), Refused> {
    match core {
        // The push credential mint: the cycle's bound comes in the header,
        // so no body comes.
        Core::MintCycle => {
            if method != Method::POST {
                return Err(bad("mint/cycle is taken as POST alone"));
            }
            if has_body(headers) {
                return Err(bad("mint/cycle takes no body"));
            }
            if !headers.contains_key(PERMISSIONS) {
                return Err(bad("mint/cycle needs Tehas-Permissions"));
            }
        }
        // The raw mint asks its one scope in the path, so no body comes.
        Core::MintScope(_) => {
            if method != Method::POST {
                return Err(bad("mint is taken as POST alone"));
            }
            if has_body(headers) {
                return Err(bad("mint takes no body"));
            }
        }
        Core::App => {
            if method != Method::GET {
                return Err(bad("app is taken as GET alone"));
            }
        }
        // The sign-in exchange takes the authorisation code and the
        // redirect URI: a body.
        Core::Signin => {
            if method != Method::POST {
                return Err(bad("signin/exchange is taken as POST alone"));
            }
            if !has_body(headers) {
                return Err(bad("signin/exchange needs a body"));
            }
        }
        Core::Fetch => {
            if method != Method::GET && method != Method::POST {
                return Err(bad("fetch is taken as GET or POST"));
            }
            if fetch_form(uri.path())? == Fetch::Npm && method == Method::POST {
                return Err(bad("npm fetch is taken as GET alone"));
            }
        }
    }
    Ok(())
}

/// Whether the head says a body comes: a `Content-Length` other than zero,
/// or a `Transfer-Encoding`. The gate reads no body; these two are all a
/// body speaks of before it comes.
pub(super) fn has_body(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_LENGTH)
        .is_some_and(|v| v.as_bytes() != b"0")
        || headers.contains_key(TRANSFER_ENCODING)
}

/// The form a `fetch` route takes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fetch {
    Git,
    Npm,
}

/// The fetch form prefix, one of the two of part 3, never a host and
/// path: `git:<host>/<owner>/<repo>@<commit>` on a host the release names,
/// and `npm:<name>@<version>` on the public npm registry. A host is a name
/// here and a commit its whole sha; the set a release names and the
/// registry come with the destinations, a later part. The route also
/// carries the follow up requests of 10.4: the path may continue past a
/// whole form, by a `/`, and the target may carry a query. This rule
/// judges the form prefix alone, and what follows it is judged by the
/// change that serves these routes. A malformed prefix is refused.
fn fetch_form(path: &str) -> Result<Fetch, Refused> {
    let refused = || bad("the fetch form is not one of the two");
    let form = path.strip_prefix("/v1/fetch/").ok_or_else(refused)?;
    if let Some(rest) = form.strip_prefix("git:") {
        let (host, rest) = rest.split_once('/').ok_or_else(refused)?;
        let (owner, rest) = rest.split_once('/').ok_or_else(refused)?;
        let (repo, rest) = rest.split_once('@').ok_or_else(refused)?;
        // The commit is the form's whole sha: a `/` ends it and opens the
        // follow up path, which is not judged here.
        let commit = match rest.find('/') {
            Some(i) => &rest[..i],
            None => rest,
        };
        let whole_sha = commit.len() == 40
            && commit
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !is_host(host) || !is_name(owner) || !is_name(repo) || !whole_sha {
            return Err(refused());
        }
        return Ok(Fetch::Git);
    }
    if let Some(rest) = form.strip_prefix("npm:") {
        // A scoped name is `@scope/pkg`, both parts a word; an unscoped
        // name is one word. The version follows the name's `@`.
        let named = |word: &str| {
            !word.is_empty()
                && word.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'_')
                })
                && word.bytes().any(|b| b.is_ascii_alphanumeric())
        };
        let after_name = match rest.strip_prefix('@') {
            Some(scoped) => {
                let (scope, rest) = scoped.split_once('/').ok_or_else(refused)?;
                if !named(scope) {
                    return Err(refused());
                }
                let (pkg, rest) = rest.split_once('@').ok_or_else(refused)?;
                if !named(pkg) {
                    return Err(refused());
                }
                rest
            }
            None => {
                let (pkg, rest) = rest.split_once('@').ok_or_else(refused)?;
                if !named(pkg) {
                    return Err(refused());
                }
                rest
            }
        };
        // The version ends where the follow up path begins: a `/`, or the
        // end of the path. What follows is not judged here.
        let version = match after_name.find('/') {
            Some(i) => &after_name[..i],
            None => after_name,
        };
        let version_ok = !version.is_empty()
            && version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+' | b'_'));
        if !version_ok {
            return Err(refused());
        }
        return Ok(Fetch::Npm);
    }
    Err(refused())
}

/// An owner or repository word: letters, digits and inner marks, not the
/// empty word.
fn is_name(word: &str) -> bool {
    !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// `Tehas-Request-Id`: one, a token of visible ASCII up to
/// [`REQUEST_ID_MAX`].
fn request_id(headers: &HeaderMap) -> Result<String, &'static str> {
    let mut all = headers.get_all(REQUEST_ID).iter();
    let (Some(v), None) = (all.next(), all.next()) else {
        return Err("one Tehas-Request-Id is needed");
    };
    let b = v.as_bytes();
    if b.is_empty() || b.len() > REQUEST_ID_MAX || !b.iter().all(u8::is_ascii_graphic) {
        return Err("Tehas-Request-Id is not a token");
    }
    Ok(String::from_utf8_lossy(b).into_owned())
}

/// `Tehas-Deadline`: one, RFC 3339 in UTC, not yet passed.
fn deadline(headers: &HeaderMap, now: DateTime<Utc>) -> Result<DateTime<Utc>, Refused> {
    let mut all = headers.get_all(DEADLINE).iter();
    let (Some(v), None) = (all.next(), all.next()) else {
        return Err(bad("one Tehas-Deadline is needed"));
    };
    let text = v
        .to_str()
        .map_err(|_| bad("Tehas-Deadline is not RFC 3339 UTC"))?;
    let at = DateTime::parse_from_rfc3339(text)
        .ok()
        .filter(|t| t.offset().local_minus_utc() == 0 && text.ends_with(['Z', 'z']))
        .ok_or_else(|| bad("Tehas-Deadline is not RFC 3339 UTC"))?;
    let at = at.with_timezone(&Utc);
    if at <= now {
        return Err(Refused {
            status: StatusCode::SERVICE_UNAVAILABLE,
            upstream_error: Some("deadline"),
            why: "Tehas-Deadline has passed",
            route: None,
            request_id: None,
        });
    }
    Ok(at)
}

/// The headers by the protocol's rules: no `Tehas-*` but the five it
/// reads, each at most once; no `Cookie`; no `Idempotency-Key`;
/// `Authorization` in `person` alone, where it is needed, and once; and the
/// bound each version carries: `Tehas-Permissions` on every version 1
/// `adapter` request, `Tehas-Scope` on every version 2 one, never the
/// other version's word and never outside `adapter`.
fn headers_allowed(
    headers: &HeaderMap,
    version: Version,
    class: Option<Class>,
) -> Result<(), Refused> {
    for name in headers.keys() {
        let n = name.as_str();
        if n.starts_with("tehas-") && !TEHAS_READ.contains(&n) {
            return Err(bad("a Tehas- header the protocol does not have"));
        }
        if headers.get_all(name).iter().count() > 1 && TEHAS_READ.contains(&n) {
            return Err(bad("a Tehas- header twice"));
        }
    }
    if headers.contains_key(COOKIE) {
        return Err(bad("Cookie is not taken"));
    }
    let upgrade = headers.contains_key(UPGRADE)
        || headers.contains_key(HTTP2_SETTINGS)
        || headers.get_all(CONNECTION).iter().any(|v| {
            v.as_bytes()
                .split(|b| *b == b',')
                .any(|t| t.trim_ascii().eq_ignore_ascii_case(b"upgrade"))
        });
    if upgrade {
        return Err(bad("an upgrade is not taken"));
    }
    if headers.contains_key(IDEMPOTENCY_KEY) {
        return Err(bad("Idempotency-Key is reserved"));
    }
    match (class, headers.contains_key(AUTHORIZATION)) {
        (Some(Class::Person), false) => return Err(bad("person needs Authorization")),
        (Some(Class::Person), true) => {
            // One credential, forwarded as it came: never one picked of two.
            if headers.get_all(AUTHORIZATION).iter().count() > 1 {
                return Err(bad("Authorization twice"));
            }
        }
        (_, true) => return Err(bad("Authorization is taken in person alone")),
        (_, false) => {}
    }
    for n in [PORT_METHOD, PERMISSIONS, SCOPE] {
        if let Some(v) = headers.get(n)
            && (v.is_empty()
                || !v
                    .as_bytes()
                    .iter()
                    .all(|b| b.is_ascii_graphic() || *b == b' '))
        {
            return Err(bad("a Tehas- header is not visible ASCII"));
        }
    }
    match version {
        Version::One => {
            if headers.contains_key(SCOPE) {
                return Err(bad("Tehas-Scope is version 2 alone"));
            }
            if class == Some(Class::Adapter) && !headers.contains_key(PERMISSIONS) {
                return Err(bad("adapter needs Tehas-Permissions"));
            }
        }
        Version::Two => {
            if headers.contains_key(PERMISSIONS) {
                return Err(bad("Tehas-Permissions is version 1 alone"));
            }
            if class == Some(Class::Adapter) {
                if !headers.contains_key(SCOPE) {
                    return Err(bad("adapter needs Tehas-Scope"));
                }
            } else if headers.contains_key(SCOPE) {
                return Err(bad("Tehas-Scope is taken in adapter alone"));
            }
        }
    }
    Ok(())
}

/// The route of the target: `/v1/` or `/v2/`, then a class with a host and
/// a path, or a core-only route. The core routes each exist in one version
/// alone, save `signin/exchange`, and `open` is a class of version 2 only.
fn route(uri: &Uri, label_row: LabelRow<'_>) -> Result<Route, Refused> {
    let raw = uri.path();
    let (version, rest) = if let Some(rest) = raw.strip_prefix("/v1/") {
        (Version::One, rest)
    } else if let Some(rest) = raw.strip_prefix("/v2/") {
        (Version::Two, rest)
    } else {
        return Err(bad("not a /v1/ or /v2/ path"));
    };
    match version {
        Version::One => {
            if rest == "mint/cycle" {
                return Ok(Route::Core(Version::One, Core::MintCycle));
            }
            if rest == "signin/exchange" {
                return Ok(Route::Core(Version::One, Core::Signin));
            }
            if rest.strip_prefix("fetch/").is_some_and(|f| !f.is_empty()) {
                // Its two forms are checked with the route itself, a later
                // part.
                return Ok(Route::Core(Version::One, Core::Fetch));
            }
        }
        Version::Two => {
            if rest == "app" {
                return Ok(Route::Core(Version::Two, Core::App));
            }
            if rest == "signin/exchange" {
                return Ok(Route::Core(Version::Two, Core::Signin));
            }
            if let Some(word) = rest.strip_prefix("mint/") {
                // The one scope is asked in the path; its grammar is judged
                // here, its meaning in the mint.
                if !is_scope(word) {
                    return Err(bad("the scope is not a word"));
                }
                return Ok(Route::Core(Version::Two, Core::MintScope(word.to_owned())));
            }
        }
    }
    let (word, rest) = rest.split_once('/').ok_or_else(|| bad("no class"))?;
    let class = match (version, word) {
        (Version::One | Version::Two, "adapter") => Class::Adapter,
        (Version::One | Version::Two, "person") => Class::Person,
        (Version::One | Version::Two, "none") => Class::None,
        (Version::Two, "open") => Class::Open,
        _ => return Err(bad("an unknown class")),
    };
    let (host, path) = match rest.find('/') {
        Some(i) => rest.split_at(i),
        None => return Err(bad("no path after the host")),
    };
    if !is_host(host) {
        return Err(bad("not a host name"));
    }
    let query = uri.query().map(str::to_owned);
    // The slash of a label's name stands escaped in its one segment: in
    // version 2, as the factory or a person, on a label row of the reach.
    // The path rules then read it as the slash it stands for, so a dot
    // part or an empty part of the name is refused here too.
    let named = version == Version::Two
        && matches!(class, Class::Adapter | Class::Person)
        && path.contains("%2F")
        && label_row(class, host, path, query.as_deref());
    if named {
        path_allowed(&path.replace("%2F", "/"))?;
    } else {
        path_allowed(path)?;
    }
    built_again(host, path, query.as_deref())?;
    Ok(Route::Origin {
        version,
        class,
        host: host.to_owned(),
        path: path.to_owned(),
        query,
    })
}

/// A DNS name in lower case: labels of letters, digits and inner hyphens,
/// at least two, the last not all digits. So no port, no user, no address
/// literal.
pub(crate) fn is_host(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && labels
            .last()
            .is_some_and(|l| !l.bytes().all(|b| b.is_ascii_digit()))
}

/// 10.3's path rules: `^/[!-~]*$`, and no `?`, `#`, `\`, `%2F`, `%5C` (in
/// either case), `//` or dot segment, in the raw or the percent-decoded
/// form. An escape that does not decode is refused too, and so is a
/// decoded form that holds a NUL, a CR or an LF or is not UTF 8. The
/// escaped slash of a label's name is the route's to take ([`route`]).
pub(crate) fn path_allowed(path: &str) -> Result<(), Refused> {
    let refused = || bad("the path breaks the path rules");
    if !path.starts_with('/') || !path.bytes().all(|b| (b'!'..=b'~').contains(&b)) {
        return Err(refused());
    }
    let decoded = percent_decoded(path.as_bytes()).ok_or_else(refused)?;
    if std::str::from_utf8(&decoded).is_err()
        || decoded.iter().any(|b| matches!(b, 0 | b'\r' | b'\n'))
    {
        return Err(refused());
    }
    for form in [path.as_bytes(), decoded.as_slice()] {
        if holds_refused(form) {
            return Err(refused());
        }
    }
    Ok(())
}

fn holds_refused(form: &[u8]) -> bool {
    let lower = form.to_ascii_lowercase();
    let has = |needle: &[u8]| lower.windows(needle.len()).any(|w| w == needle);
    has(b"?")
        || has(b"#")
        || has(b"\\")
        || has(b"%2f")
        || has(b"%5c")
        || has(b"//")
        || form
            .split(|b| *b == b'/')
            .any(|seg| seg == b"." || seg == b"..")
}

/// `raw` with each percent escape decoded once, or None for an escape
/// that does not decode.
pub(crate) fn percent_decoded(raw: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            let hex = raw.get(i + 1..i + 3)?;
            let text = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(text, 16).ok()?);
            i += 3;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    Some(out)
}

/// The URL built on the parsed origin, `https://<host>`, with the path and
/// the query set, parsed again: its scheme, host and port must be the
/// origin's and its path the one given, so the target names no other
/// place.
fn built_again(host: &str, path: &str, query: Option<&str>) -> Result<(), Refused> {
    let refused = || bad("the URL built on the origin is not the origin's");
    let origin: Uri = format!("https://{host}").parse().map_err(|_| refused())?;
    let target = match query {
        Some(q) => format!("{path}?{q}"),
        None => path.to_owned(),
    };
    let built = Uri::builder()
        .scheme("https")
        .authority(host)
        .path_and_query(target)
        .build()
        .map_err(|_| refused())?;
    let again: Uri = built.to_string().parse().map_err(|_| refused())?;
    let same = again.scheme() == origin.scheme()
        && again.host() == origin.host()
        && again.port_u16().is_none()
        && origin.port_u16().is_none()
        && again.path() == path
        && again.query() == query;
    if same { Ok(()) } else { Err(refused()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hyper::header::{HeaderName, HeaderValue};

    const NOW: &str = "2026-12-08T12:00:00Z";
    const LATER: &str = "2026-12-08T12:00:30Z";

    fn now() -> DateTime<Utc> {
        NOW.parse().unwrap()
    }

    /// The headers a good version 1 `class` request carries.
    fn good(class: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(REQUEST_ID, HeaderValue::from_static("req-1"));
        h.insert(DEADLINE, HeaderValue::from_static(LATER));
        h.insert(PORT_METHOD, HeaderValue::from_static("issues.list"));
        if class == "adapter" {
            h.insert(PERMISSIONS, HeaderValue::from_static("issues:read"));
        }
        if class == "person" {
            h.insert(AUTHORIZATION, HeaderValue::from_static("Bearer person"));
        }
        h
    }

    /// The headers a good version 2 `class` request carries.
    fn good_v2(class: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(REQUEST_ID, HeaderValue::from_static("req-1"));
        h.insert(DEADLINE, HeaderValue::from_static(LATER));
        h.insert(PORT_METHOD, HeaderValue::from_static("issues.list"));
        if class == "adapter" {
            h.insert(SCOPE, HeaderValue::from_static("session"));
        }
        if class == "person" {
            h.insert(AUTHORIZATION, HeaderValue::from_static("Bearer person"));
        }
        h
    }

    /// The headers a good `mint/cycle` carries.
    fn mint_headers() -> HeaderMap {
        let mut h = good("none");
        h.insert(PERMISSIONS, HeaderValue::from_static("contents:write"));
        h
    }

    /// The headers a good `signin/exchange` carries.
    fn signin_headers() -> HeaderMap {
        let mut h = good("none");
        h.insert(CONTENT_LENGTH, HeaderValue::from_static("128"));
        h
    }

    fn run(method: Method, target: &str, h: &HeaderMap) -> Result<Passed, Refused> {
        let uri: Uri = target.parse().unwrap();
        gate(&method, &uri, false, h, now(), &|_, _, _, _| false)
    }

    #[track_caller]
    fn refused(method: Method, target: &str, h: &HeaderMap, status: u16, why: &str) {
        match run(method, target, h) {
            Ok(p) => panic!("{target}: passed as {p:?}; expected {why:?}"),
            Err(r) => {
                assert_eq!(r.status.as_u16(), status, "{target}: {r:?}");
                assert_eq!(r.why, why, "{target}");
                if status == 400 {
                    assert_eq!(r.upstream_error, Some("protocol"), "{target}: {why}");
                }
            }
        }
    }

    fn get(target: &str, why: &str) {
        refused(Method::GET, target, &good("adapter"), 400, why);
    }

    #[test]
    fn a_good_request_of_each_class_passes() {
        for class in ["adapter", "person", "none"] {
            let target = format!("/v1/{class}/api.example.com/items/o/r/issues?state=open&page=2");
            let p = run(Method::GET, &target, &good(class)).unwrap();
            assert_eq!(p.request_id, "req-1");
            let Route::Origin {
                version,
                class: c,
                host,
                path,
                query,
            } = p.route
            else {
                panic!("{p:?}")
            };
            assert_eq!(version, Version::One);
            assert_eq!(c.word(), class);
            assert_eq!(host, "api.example.com");
            assert_eq!(path, "/items/o/r/issues", "the query kept apart");
            assert_eq!(query.as_deref(), Some("state=open&page=2"));
            // Version 1 keeps the bound in the header; version 2 has none.
            assert_eq!(p.permissions.is_some(), class == "adapter");
            assert_eq!(p.scope, None);
        }
        for class in ["adapter", "person", "none", "open"] {
            let target = format!("/v2/{class}/api.example.com/items/o/r/issues?state=open&page=2");
            let p = run(Method::GET, &target, &good_v2(class)).unwrap();
            let Route::Origin {
                version,
                class: c,
                host,
                path,
                query,
            } = p.route
            else {
                panic!("{p:?}")
            };
            assert_eq!(version, Version::Two);
            assert_eq!(c.word(), class);
            assert_eq!(host, "api.example.com");
            assert_eq!(path, "/items/o/r/issues", "the query kept apart");
            assert_eq!(query.as_deref(), Some("state=open&page=2"));
            assert_eq!(p.permissions, None);
            // The scope word travels with the adapter class alone.
            assert_eq!(
                p.scope.as_deref(),
                (class == "adapter").then_some("session")
            );
        }
        // A percent escape that decodes to nothing refused is taken.
        run(
            Method::GET,
            "/v1/none/api.example.com/items/o/r/labels/good%20first",
            &good("none"),
        )
        .unwrap();
    }

    /// The commit the fetch git form names: 40 hex characters.
    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn fetch_takes_its_two_forms_and_their_methods() {
        let git = format!("/v1/fetch/git:github.com/acme/web@{SHA}");
        run(Method::GET, &git, &good("none")).unwrap();
        run(Method::POST, &git, &good("none")).unwrap();
        run(Method::GET, "/v1/fetch/npm:left-pad@1.3.0", &good("none")).unwrap();
        run(
            Method::GET,
            "/v1/fetch/npm:@babel/core@7.2.0",
            &good("none"),
        )
        .unwrap();
        refused(
            Method::POST,
            "/v1/fetch/npm:left-pad@1.3.0",
            &good("none"),
            400,
            "npm fetch is taken as GET alone",
        );
        refused(
            Method::HEAD,
            &git,
            &good("none"),
            400,
            "fetch is taken as GET or POST",
        );
        refused(
            Method::PUT,
            "/v1/fetch/npm:left-pad@1.3.0",
            &good("none"),
            400,
            "fetch is taken as GET or POST",
        );
    }

    #[test]
    fn fetch_refuses_what_is_not_one_of_its_two_forms() {
        let neither = [
            "other",
            "npm:left-pad",
            "npm:@1.3.0",
            "npm:left-pad@",
            "npm:Left-Pad@1.3.0",
            "git:github.com/acme/web@deadbeef",
            "git:github.com/acme/web@0123456789ABCDEF0123456789abcdef01234567",
            "git:GitHub.com/acme/web@{SHA}",
            "git:192.0.2.7/acme/web@{SHA}",
            "git:github.com/acme/web/x@{SHA}",
            "git:github.com//web@{SHA}",
            "git:github.com/acme/@{SHA}",
            // A commit that is not the whole sha, with a follow up path or
            // without one: the prefix is judged, whatever follows it.
            "git:github.com/acme/web@{SHA}0",
            "git:github.com/acme/web@{SHA}g",
            "git:github.com/acme/web@{SHA}f/x",
            "git:github.com/acme/web@0123456789ABCDEF0123456789abcdef01234567/x",
            // A version empty before the follow up path.
            "npm:left-pad@/-/x.tgz",
        ];
        for form in neither {
            let target = format!("/v1/fetch/{}", form.replace("{SHA}", SHA));
            refused(
                Method::GET,
                &target,
                &good("none"),
                400,
                "the fetch form is not one of the two",
            );
        }
    }

    /// 10.4's fetch route also carries the follow up requests of git smart
    /// HTTP and the npm registry. This rule judges the form prefix alone:
    /// a path that continues past a whole form, by a `/`, and a query both
    /// pass it, and the change that serves these routes judges what
    /// follows. Each request below passes as the fetch core route.
    #[test]
    fn fetch_takes_the_follow_up_requests_after_its_form() {
        let git = format!("/v1/fetch/git:github.com/acme/web@{SHA}");
        let npm = "/v1/fetch/npm:left-pad@1.3.0";
        let scoped = "/v1/fetch/npm:@babel/core@7.2.0";
        for (method, target) in [
            // Git smart HTTP: the capability advertisement and the pack.
            (
                Method::GET,
                format!("{git}/info/refs?service=git-upload-pack"),
            ),
            (Method::POST, format!("{git}/git-upload-pack")),
            // The archive, and the npm tarball, plain and scoped.
            (Method::GET, format!("{git}/archive.tar.gz")),
            (Method::GET, format!("{npm}/-/left-pad-1.3.0.tgz")),
            (Method::GET, format!("{scoped}/-/core-7.2.0.tgz")),
            // A query on a whole form passes the rule too.
            (Method::GET, format!("{npm}?format=doc")),
        ] {
            let p = run(method, &target, &good("none")).unwrap();
            assert_eq!(p.route, Route::Core(Version::One, Core::Fetch), "{target}");
        }
    }

    #[test]
    fn connect_is_refused() {
        refused(
            Method::CONNECT,
            "api.example.com:443",
            &good("adapter"),
            400,
            "CONNECT is not taken",
        );
    }

    #[test]
    fn a_full_target_url_is_refused() {
        get(
            "https://api.example.com/items/o/r",
            "a full target URL is not taken",
        );
    }

    #[test]
    fn another_version_is_refused() {
        get(
            "/v3/adapter/api.example.com/items",
            "not a /v1/ or /v2/ path",
        );
        get("/adapter/api.example.com/items", "not a /v1/ or /v2/ path");
    }

    /// Each core route as its own rules take it, in the version that has
    /// it: `mint/cycle` and `fetch` are version 1, `mint/<scope>` and `app`
    /// version 2, `signin/exchange` both.
    #[test]
    fn the_core_only_routes_are_recognised() {
        for (target, route, method, headers) in [
            (
                "/v1/mint/cycle",
                Route::Core(Version::One, Core::MintCycle),
                Method::POST,
                mint_headers(),
            ),
            (
                "/v1/signin/exchange",
                Route::Core(Version::One, Core::Signin),
                Method::POST,
                signin_headers(),
            ),
            (
                "/v1/fetch/npm:left-pad@1.3.0",
                Route::Core(Version::One, Core::Fetch),
                Method::GET,
                good("none"),
            ),
            (
                "/v2/mint/session",
                Route::Core(Version::Two, Core::MintScope("session".into())),
                Method::POST,
                good_v2("none"),
            ),
            (
                "/v2/app",
                Route::Core(Version::Two, Core::App),
                Method::GET,
                good_v2("none"),
            ),
            (
                "/v2/signin/exchange",
                Route::Core(Version::Two, Core::Signin),
                Method::POST,
                {
                    let mut h = good_v2("none");
                    h.insert(CONTENT_LENGTH, HeaderValue::from_static("128"));
                    h
                },
            ),
        ] {
            let p = run(method, target, &headers).unwrap();
            assert_eq!(p.route, route, "{target}");
            assert_eq!(p.route.version(), route.version(), "{target}");
        }
    }

    #[test]
    fn an_unknown_class_is_refused_with_400() {
        get("/v1/github-read/api.example.com/items", "an unknown class");
        get("/v1/Adapter/api.example.com/items", "an unknown class");
        get("/v1/adapter", "no class");
        get("/v1/mint/other", "an unknown class");
        // The open class is version 2 alone.
        get("/v1/open/api.example.com/items", "an unknown class");
        get("/v2/github-read/api.example.com/items", "an unknown class");
    }

    /// The raw mint takes POST with no body, and the `app` route GET
    /// alone; the scope word of the mint path is judged by the gate's
    /// grammar.
    #[test]
    fn the_version_two_core_routes_take_their_own_form() {
        run(Method::POST, "/v2/mint/session", &good_v2("none")).unwrap();
        run(Method::POST, "/v2/mint/read", &good_v2("none")).unwrap();
        refused(
            Method::GET,
            "/v2/mint/session",
            &good_v2("none"),
            400,
            "mint is taken as POST alone",
        );
        let mut h = good_v2("none");
        h.insert(CONTENT_LENGTH, HeaderValue::from_static("42"));
        refused(
            Method::POST,
            "/v2/mint/session",
            &h,
            400,
            "mint takes no body",
        );
        run(Method::GET, "/v2/app", &good_v2("none")).unwrap();
        refused(
            Method::POST,
            "/v2/app",
            &good_v2("none"),
            400,
            "app is taken as GET alone",
        );
        for word in ["Session", "full-", "-full", "1full", "", &"a".repeat(33)] {
            refused(
                Method::POST,
                &format!("/v2/mint/{word}"),
                &good_v2("none"),
                400,
                "the scope is not a word",
            );
        }
        // The longest word the grammar takes passes.
        run(
            Method::POST,
            &format!("/v2/mint/{}", "a".repeat(32)),
            &good_v2("none"),
        )
        .unwrap();
    }

    #[test]
    fn mint_takes_post_with_its_bound_and_no_body() {
        run(Method::POST, "/v1/mint/cycle", &mint_headers()).unwrap();
        refused(
            Method::GET,
            "/v1/mint/cycle",
            &mint_headers(),
            400,
            "mint/cycle is taken as POST alone",
        );
        let mut h = mint_headers();
        h.insert(CONTENT_LENGTH, HeaderValue::from_static("42"));
        refused(
            Method::POST,
            "/v1/mint/cycle",
            &h,
            400,
            "mint/cycle takes no body",
        );
        let mut h = good("none");
        h.insert(TRANSFER_ENCODING, HeaderValue::from_static("chunked"));
        refused(
            Method::POST,
            "/v1/mint/cycle",
            &h,
            400,
            "mint/cycle takes no body",
        );
        refused(
            Method::POST,
            "/v1/mint/cycle",
            &good("none"),
            400,
            "mint/cycle needs Tehas-Permissions",
        );
    }

    #[test]
    fn signin_takes_post_with_a_body() {
        run(Method::POST, "/v1/signin/exchange", &signin_headers()).unwrap();
        refused(
            Method::GET,
            "/v1/signin/exchange",
            &signin_headers(),
            400,
            "signin/exchange is taken as POST alone",
        );
        refused(
            Method::POST,
            "/v1/signin/exchange",
            &good("none"),
            400,
            "signin/exchange needs a body",
        );
        let mut h = good("none");
        h.insert(CONTENT_LENGTH, HeaderValue::from_static("0"));
        refused(
            Method::POST,
            "/v1/signin/exchange",
            &h,
            400,
            "signin/exchange needs a body",
        );
        // A chunked body is a body.
        let mut h = good("none");
        h.insert(TRANSFER_ENCODING, HeaderValue::from_static("chunked"));
        run(Method::POST, "/v1/signin/exchange", &h).unwrap();
    }

    #[test]
    fn adapter_needs_its_permissions() {
        let mut h = good("adapter");
        h.remove(PERMISSIONS);
        refused(
            Method::GET,
            "/v1/adapter/api.example.com/x",
            &h,
            400,
            "adapter needs Tehas-Permissions",
        );
        // Version 2 asks its one word instead, in the adapter alone, by
        // its grammar; neither version takes the other's header.
        let mut h = good_v2("adapter");
        h.remove(SCOPE);
        refused(
            Method::GET,
            "/v2/adapter/api.example.com/x",
            &h,
            400,
            "adapter needs Tehas-Scope",
        );
        let mut h = good_v2("adapter");
        h.insert(SCOPE, HeaderValue::from_static("Full"));
        refused(
            Method::GET,
            "/v2/adapter/api.example.com/x",
            &h,
            400,
            "the scope is not a word",
        );
        for word in ["-a", "a-", "1a", "a b", "a%b", "~", &"a".repeat(33)] {
            let mut h = good_v2("adapter");
            h.insert(SCOPE, HeaderValue::from_str(word).unwrap());
            let r = run(Method::GET, "/v2/adapter/api.example.com/x", &h).unwrap_err();
            assert_eq!(r.why, "the scope is not a word", "{word:?}");
        }
        for class in ["person", "none", "open"] {
            let mut h = good_v2(class);
            h.insert(SCOPE, HeaderValue::from_static("session"));
            refused(
                Method::GET,
                &format!("/v2/{class}/api.example.com/x"),
                &h,
                400,
                "Tehas-Scope is taken in adapter alone",
            );
        }
        let mut h = good("none");
        h.insert(SCOPE, HeaderValue::from_static("session"));
        refused(
            Method::GET,
            "/v1/none/api.example.com/x",
            &h,
            400,
            "Tehas-Scope is version 2 alone",
        );
        let mut h = good_v2("none");
        h.insert(PERMISSIONS, HeaderValue::from_static("issues:read"));
        refused(
            Method::GET,
            "/v2/none/api.example.com/x",
            &h,
            400,
            "Tehas-Permissions is version 1 alone",
        );
    }

    /// Sixteen names, `a_` to `p_`, each with a level, as one value.
    fn pairs(n: u8) -> String {
        (b'a'..b'a' + n)
            .map(|c| {
                format!(
                    "{}_perm:{}",
                    c as char,
                    if c % 2 == 0 { "read" } else { "write" }
                )
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// The routes that read `Tehas-Permissions` (`adapter` and
    /// `mint/cycle`) and one that carries it beside (`none`), each with
    /// `value` in it.
    fn with_permissions(value: &[u8]) -> Vec<(Method, &'static str, HeaderMap)> {
        let v = HeaderValue::from_bytes(value).unwrap();
        let mut adapter = good("adapter");
        adapter.insert(PERMISSIONS, v.clone());
        let mut mint = mint_headers();
        mint.insert(PERMISSIONS, v.clone());
        let mut none = good("none");
        none.insert(PERMISSIONS, v);
        vec![
            (Method::GET, "/v1/adapter/api.example.com/x", adapter),
            (Method::POST, "/v1/mint/cycle", mint),
            (Method::GET, "/v1/none/api.example.com/x", none),
        ]
    }

    #[test]
    fn permissions_of_the_grammar_pass() {
        for value in [
            "issues:read".to_owned(),
            "contents:write".to_owned(),
            "pull_requests:write issues:read".to_owned(),
            "_:read".to_owned(),
            "a_b_:write".to_owned(),
            pairs(16),
        ] {
            for (method, target, h) in with_permissions(value.as_bytes()) {
                if let Err(r) = run(method, target, &h) {
                    panic!("{target} {value:?}: refused as {r:?}");
                }
            }
        }
        // The pairs are kept typed, in the order sent.
        let (method, target, h) =
            with_permissions(b"pull_requests:write issues:read").swap_remove(0);
        let p = run(method, target, &h).unwrap();
        assert_eq!(
            p.permissions,
            Some(Permissions(vec![
                ("pull_requests".into(), Level::Write),
                ("issues".into(), Level::Read),
            ]))
        );
        let p = run(Method::GET, "/v1/none/api.example.com/x", &good("none")).unwrap();
        assert_eq!(p.permissions, None);
        assert_eq!(
            Permissions::parse(pairs(16).as_bytes()).map(|p| p.0.len()),
            Some(16)
        );
        assert_eq!(Permissions::parse(pairs(17).as_bytes()), None);
    }

    /// What is not one or more `name:level` pairs by single spaces, names
    /// of `a` to `z` and `_`, levels `read` or `write`, each name once, at
    /// most sixteen, is a `400` of the protocol before anything else is
    /// done with it (#1773).
    #[test]
    fn permissions_outside_the_grammar_are_a_protocol_400() {
        let seventeen = pairs(17);
        let refused: Vec<&[u8]> = vec![
            seventeen.as_bytes(),
            b"issues:read issues:write",
            b"issues:read issues:read",
            b"issues:admin",
            b"issues:Read",
            b"Issues:read",
            b"issues:READ",
            b"",
            b"issues:read  pulls:read",
            b" issues:read",
            b"issues:read ",
            b"issues:read\tpulls:read",
            b"issues:read,pulls:read",
            b"issues:read, pulls:read",
            b"issues2:read",
            b"is-sues:read",
            b"is.sues:read",
            b"issues",
            b"issues read",
            b"issues:read:write",
            b"issues::read",
            b":read",
            b"issues:",
            b"issues:read ",
            "issues:r\u{e9}ad".as_bytes(),
            "iss\u{fc}es:read".as_bytes(),
        ];
        for value in refused {
            for (method, target, h) in with_permissions(value) {
                match run(method, target, &h) {
                    Ok(p) => panic!("{target} {value:?}: passed as {p:?}"),
                    Err(r) => {
                        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{target} {value:?}");
                        assert_eq!(
                            r.upstream_error,
                            Some("protocol"),
                            "{target} {value:?}: {r:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_host_that_is_not_a_name_is_refused() {
        for host in [
            "api.example.com:443",
            "user@api.example.com",
            "192.0.2.7",
            "API.example.com",
            "localhost",
            "-a.example",
            "a..example",
        ] {
            get(&format!("/v1/none/{host}/x"), "not a host name");
        }
        get("/v1/none/api.example.com", "no path after the host");
    }

    #[test]
    fn the_path_rules_refuse_each_form() {
        for path in [
            "/a//b",
            "/a/./b",
            "/a/../b",
            "/a/..",
            "/a/%2e%2e/b",
            "/a/%2E/b",
            "/a%2Fb",
            "/a%2fb",
            "/a%5Cb",
            "/a%5cb",
            "/a%3Fb",
            "/a%23b",
            "/a%2F%2Fb",
            "/a/%2F/b",
            "/a%252Fb",
            "/a%zz",
            "/a%2",
        ] {
            get(
                &format!("/v1/none/api.example.com{path}"),
                "the path breaks the path rules",
            );
        }
        // A backslash hyper's target parser takes: the rule holds there too.
        assert!(path_allowed("/a\\b").is_err());
        assert!(path_allowed("/a b").is_err());
        assert!(path_allowed("a").is_err());
    }

    /// An escaped slash passes where the reach names the request a label
    /// row, in version 2 and the classes `adapter` and `person`, and the
    /// rest of the path keeps the path rules there.
    #[test]
    fn an_escaped_slash_passes_on_a_label_row_alone() {
        let ask = |target: &str, h: &HeaderMap, row: bool| {
            let uri: Uri = target.parse().unwrap();
            gate(&Method::DELETE, &uri, false, h, now(), &|_, _, _, _| row)
        };
        let person = || {
            let mut h = good_v2("person");
            h.insert(AUTHORIZATION, HeaderValue::from_static("Bearer t"));
            h
        };
        let at = "api.example.com/items/7/labels";
        for (class, h) in [("adapter", good_v2("adapter")), ("person", person())] {
            let target = format!("/v2/{class}/{at}/kind%2Fbug");
            let passed = ask(&target, &h, true).expect("a label row passes");
            let Route::Origin { path, .. } = passed.route else {
                panic!("an origin route");
            };
            assert_eq!(path, "/items/7/labels/kind%2Fbug", "the path as it came");
            assert!(ask(&target, &h, false).is_err(), "{class}: no label row");
            for name in [
                "kind%2fbug",
                "a%252Fb",
                "a%2F..",
                "..%2Fa",
                "a%2F.%2Fb",
                "a%2F%2E%2E%2Fb",
                "a%2F%2Fb",
                "%2Fa",
                "a%2%2FFb",
                "a%2Fb%5C",
                "a%2Fb/..",
                "a%2Fb%00",
            ] {
                let target = format!("/v2/{class}/{at}/{name}");
                let refused = ask(&target, &h, true).expect_err(name);
                assert_eq!(refused.why, "the path breaks the path rules", "{name}");
            }
        }
        for (class, h) in [
            ("v2/none", good_v2("none")),
            ("v2/open", good_v2("open")),
            ("v1/none", good("none")),
            ("v1/adapter", good("adapter")),
            ("v1/person", good("person")),
        ] {
            let refused = ask(&format!("/{class}/{at}/kind%2Fbug"), &h, true).unwrap_err();
            assert_eq!(refused.why, "the path breaks the path rules", "{class}");
        }
    }

    #[test]
    fn a_decoded_path_holds_no_control_byte_and_is_utf_8() {
        for path in [
            "/a%00b",
            "/a%0d%0ab",
            "/a%0Db",
            "/a%0Ab",
            "/a%c0%af",
            "/a%ff",
            "/a%e2%82",
        ] {
            get(
                &format!("/v1/none/api.example.com{path}"),
                "the path breaks the path rules",
            );
        }
        // UTF 8 beyond ASCII, escaped, is a path the rules take.
        assert!(path_allowed("/caf%C3%A9").is_ok());
    }

    #[test]
    fn a_tehas_header_the_protocol_does_not_have_is_refused() {
        let mut h = good("adapter");
        h.insert(
            HeaderName::from_static("tehas-other"),
            HeaderValue::from_static("1"),
        );
        refused(
            Method::GET,
            "/v1/adapter/api.example.com/x",
            &h,
            400,
            "a Tehas- header the protocol does not have",
        );
    }

    #[test]
    fn a_tehas_header_twice_is_refused() {
        let mut h = good("adapter");
        h.append(DEADLINE, HeaderValue::from_static(LATER));
        refused(
            Method::GET,
            "/v1/adapter/api.example.com/x",
            &h,
            400,
            "a Tehas- header twice",
        );
    }

    #[test]
    fn cookie_is_refused() {
        let mut h = good("person");
        h.insert(COOKIE, HeaderValue::from_static("a=b"));
        refused(
            Method::GET,
            "/v1/person/api.example.com/x",
            &h,
            400,
            "Cookie is not taken",
        );
    }

    #[test]
    fn idempotency_key_is_reserved() {
        let mut h = good("adapter");
        h.insert(IDEMPOTENCY_KEY, HeaderValue::from_static("k"));
        refused(
            Method::POST,
            "/v1/adapter/api.example.com/x",
            &h,
            400,
            "Idempotency-Key is reserved",
        );
    }

    #[test]
    fn authorization_is_refused_but_in_person() {
        for class in ["adapter", "none"] {
            let mut h = good(class);
            h.insert(AUTHORIZATION, HeaderValue::from_static("Bearer x"));
            refused(
                Method::GET,
                &format!("/v1/{class}/api.example.com/x"),
                &h,
                400,
                "Authorization is taken in person alone",
            );
        }
        let mut h = good("person");
        h.remove(AUTHORIZATION);
        refused(
            Method::GET,
            "/v1/person/api.example.com/x",
            &h,
            400,
            "person needs Authorization",
        );
    }

    #[test]
    fn a_person_request_with_two_authorizations_is_refused() {
        let mut h = good("person");
        h.append(AUTHORIZATION, HeaderValue::from_static("Bearer other"));
        refused(
            Method::GET,
            "/v1/person/api.example.com/x",
            &h,
            400,
            "Authorization twice",
        );
    }

    #[test]
    fn a_request_id_is_needed_and_a_token() {
        let mut h = good("none");
        h.remove(REQUEST_ID);
        refused(
            Method::GET,
            "/v1/none/api.example.com/x",
            &h,
            400,
            "one Tehas-Request-Id is needed",
        );
        h.insert(REQUEST_ID, HeaderValue::from_static("two words"));
        refused(
            Method::GET,
            "/v1/none/api.example.com/x",
            &h,
            400,
            "Tehas-Request-Id is not a token",
        );
        h.insert(
            REQUEST_ID,
            HeaderValue::from_str(&"x".repeat(REQUEST_ID_MAX + 1)).unwrap(),
        );
        refused(
            Method::GET,
            "/v1/none/api.example.com/x",
            &h,
            400,
            "Tehas-Request-Id is not a token",
        );
    }

    #[test]
    fn a_malformed_deadline_is_refused() {
        for value in [
            "tomorrow",
            "2026-12-08T13:00:30+01:00",
            "2026-12-08 12:00:30",
            "1765195230",
        ] {
            let mut h = good("none");
            h.insert(DEADLINE, HeaderValue::from_str(value).unwrap());
            refused(
                Method::GET,
                "/v1/none/api.example.com/x",
                &h,
                400,
                "Tehas-Deadline is not RFC 3339 UTC",
            );
        }
        let mut h = good("none");
        h.remove(DEADLINE);
        refused(
            Method::GET,
            "/v1/none/api.example.com/x",
            &h,
            400,
            "one Tehas-Deadline is needed",
        );
    }

    #[test]
    fn a_passed_deadline_is_refused_as_the_upstreams_own() {
        for value in [NOW, "2026-12-08T11:59:59Z"] {
            let mut h = good("none");
            h.insert(DEADLINE, HeaderValue::from_str(value).unwrap());
            let r = run(Method::GET, "/v1/none/api.example.com/x", &h).unwrap_err();
            assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(r.upstream_error, Some("deadline"));
            assert_eq!(r.request_id.as_deref(), Some("req-1"), "recorded");
        }
    }

    #[test]
    fn a_refusal_keeps_what_was_read_for_its_record() {
        let mut h = good("none");
        h.insert(COOKIE, HeaderValue::from_static("a=b"));
        let r = run(Method::GET, "/v1/none/api.example.com/x?q=1", &h).unwrap_err();
        assert_eq!(r.request_id.as_deref(), Some("req-1"));
        assert_eq!(
            r.route.map(|b| *b),
            Some(Route::Origin {
                version: Version::One,
                class: Class::None,
                host: "api.example.com".into(),
                path: "/x".into(),
                query: Some("q=1".into()),
            })
        );
    }

    #[test]
    fn an_upgrade_or_h2c_is_refused() {
        for (name, value) in [
            ("connection", "upgrade"),
            ("connection", "keep-alive, Upgrade"),
            ("upgrade", "h2c"),
            ("upgrade", "websocket"),
            ("http2-settings", "AAMAAABkAARAAAAAAAIAAAAA"),
        ] {
            let mut h = good("none");
            h.insert(
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            );
            refused(
                Method::GET,
                "/v1/none/api.example.com/x",
                &h,
                400,
                "an upgrade is not taken",
            );
        }
    }

    #[test]
    fn an_origin_takes_the_methods_of_a_rest_call_alone() {
        for method in ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"] {
            run(
                method.parse().unwrap(),
                "/v1/none/api.example.com/x",
                &good("none"),
            )
            .unwrap();
        }
        for method in ["OPTIONS", "TRACE", "PROPFIND"] {
            refused(
                method.parse().unwrap(),
                "/v1/none/api.example.com/x",
                &good("none"),
                400,
                "the method is not taken",
            );
        }
    }

    #[test]
    fn the_built_url_is_checked_again() {
        assert!(built_again("api.example.com", "/x", Some("a=1")).is_ok());
        assert!(built_again("api.example.com", "/x", None).is_ok());
    }

    /// Every reason the gate refuses a request with is a `400` of the
    /// gateway's own, and carries `Tehas-Upstream-Error: protocol`, so the
    /// factory tells it from a supplier's `400` (#1773).
    #[test]
    fn every_refusal_reason_of_the_gate_carries_the_protocol_word() {
        let with = |class: &str, change: &dyn Fn(&mut HeaderMap)| {
            let mut h = good(class);
            change(&mut h);
            h
        };
        let with_v2 = |class: &str, change: &dyn Fn(&mut HeaderMap)| {
            let mut h = good_v2(class);
            change(&mut h);
            h
        };
        let origin = "/v1/none/api.example.com/x";
        let git = format!("/v1/fetch/git:github.com/acme/web@{SHA}");
        let cases: Vec<(Method, String, HeaderMap, &str)> = vec![
            (
                Method::CONNECT,
                "api.example.com:443".into(),
                good("none"),
                "CONNECT is not taken",
            ),
            (
                Method::GET,
                "https://api.example.com/x".into(),
                good("none"),
                "a full target URL is not taken",
            ),
            (
                Method::GET,
                "/v3/none/api.example.com/x".into(),
                good("none"),
                "not a /v1/ or /v2/ path",
            ),
            (Method::GET, "/v1/adapter".into(), good("none"), "no class"),
            (
                Method::GET,
                "/v1/other/api.example.com/x".into(),
                good("none"),
                "an unknown class",
            ),
            (
                Method::GET,
                "/v1/none/api.example.com".into(),
                good("none"),
                "no path after the host",
            ),
            (
                Method::GET,
                "/v1/none/localhost/x".into(),
                good("none"),
                "not a host name",
            ),
            (
                Method::GET,
                "/v1/none/api.example.com/a//b".into(),
                good("none"),
                "the path breaks the path rules",
            ),
            (
                Method::OPTIONS,
                origin.into(),
                good("none"),
                "the method is not taken",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.insert(
                        HeaderName::from_static("tehas-other"),
                        HeaderValue::from_static("1"),
                    );
                }),
                "a Tehas- header the protocol does not have",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.append(DEADLINE, HeaderValue::from_static(LATER));
                }),
                "a Tehas- header twice",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.insert(COOKIE, HeaderValue::from_static("a=b"));
                }),
                "Cookie is not taken",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.insert(UPGRADE, HeaderValue::from_static("h2c"));
                }),
                "an upgrade is not taken",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.insert(IDEMPOTENCY_KEY, HeaderValue::from_static("k"));
                }),
                "Idempotency-Key is reserved",
            ),
            (
                Method::GET,
                "/v1/person/api.example.com/x".into(),
                with("person", &|h| {
                    h.remove(AUTHORIZATION);
                }),
                "person needs Authorization",
            ),
            (
                Method::GET,
                "/v1/person/api.example.com/x".into(),
                with("person", &|h| {
                    h.append(AUTHORIZATION, HeaderValue::from_static("Bearer b"));
                }),
                "Authorization twice",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.insert(AUTHORIZATION, HeaderValue::from_static("Bearer x"));
                }),
                "Authorization is taken in person alone",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.insert(PORT_METHOD, HeaderValue::from_bytes(b"a\tb").unwrap());
                }),
                "a Tehas- header is not visible ASCII",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.remove(REQUEST_ID);
                }),
                "one Tehas-Request-Id is needed",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.insert(REQUEST_ID, HeaderValue::from_static("two words"));
                }),
                "Tehas-Request-Id is not a token",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.remove(DEADLINE);
                }),
                "one Tehas-Deadline is needed",
            ),
            (
                Method::GET,
                origin.into(),
                with("none", &|h| {
                    h.insert(DEADLINE, HeaderValue::from_static("tomorrow"));
                }),
                "Tehas-Deadline is not RFC 3339 UTC",
            ),
            (
                Method::PUT,
                git.clone(),
                good("none"),
                "fetch is taken as GET or POST",
            ),
            (
                Method::POST,
                "/v1/fetch/npm:left-pad@1.3.0".into(),
                good("none"),
                "npm fetch is taken as GET alone",
            ),
            (
                Method::GET,
                "/v1/fetch/other".into(),
                good("none"),
                "the fetch form is not one of the two",
            ),
            (
                Method::GET,
                "/v1/mint/cycle".into(),
                mint_headers(),
                "mint/cycle is taken as POST alone",
            ),
            (
                Method::POST,
                "/v1/mint/cycle".into(),
                with("none", &|h| {
                    h.insert(PERMISSIONS, HeaderValue::from_static("contents:write"));
                    h.insert(CONTENT_LENGTH, HeaderValue::from_static("42"));
                }),
                "mint/cycle takes no body",
            ),
            (
                Method::POST,
                "/v1/mint/cycle".into(),
                good("none"),
                "mint/cycle needs Tehas-Permissions",
            ),
            (
                Method::GET,
                "/v1/signin/exchange".into(),
                signin_headers(),
                "signin/exchange is taken as POST alone",
            ),
            (
                Method::POST,
                "/v1/signin/exchange".into(),
                good("none"),
                "signin/exchange needs a body",
            ),
            (
                Method::GET,
                "/v1/adapter/api.example.com/x".into(),
                with("adapter", &|h| {
                    h.remove(PERMISSIONS);
                }),
                "adapter needs Tehas-Permissions",
            ),
            (
                Method::GET,
                "/v1/adapter/api.example.com/x".into(),
                with("adapter", &|h| {
                    h.insert(PERMISSIONS, HeaderValue::from_static("issues:admin"));
                }),
                "Tehas-Permissions is not of its grammar",
            ),
            (
                Method::GET,
                "/v1/none/api.example.com/x".into(),
                with("none", &|h| {
                    h.insert(SCOPE, HeaderValue::from_static("session"));
                }),
                "Tehas-Scope is version 2 alone",
            ),
            (
                Method::GET,
                "/v2/none/api.example.com/x".into(),
                with_v2("none", &|h| {
                    h.insert(PERMISSIONS, HeaderValue::from_static("issues:read"));
                }),
                "Tehas-Permissions is version 1 alone",
            ),
            (
                Method::GET,
                "/v2/adapter/api.example.com/x".into(),
                with_v2("adapter", &|h| {
                    h.remove(SCOPE);
                }),
                "adapter needs Tehas-Scope",
            ),
            (
                Method::GET,
                "/v2/adapter/api.example.com/x".into(),
                with_v2("adapter", &|h| {
                    h.insert(SCOPE, HeaderValue::from_static("Full"));
                }),
                "the scope is not a word",
            ),
            (
                Method::GET,
                "/v2/none/api.example.com/x".into(),
                with_v2("none", &|h| {
                    h.insert(SCOPE, HeaderValue::from_static("session"));
                }),
                "Tehas-Scope is taken in adapter alone",
            ),
            (
                Method::GET,
                "/v2/mint/session".into(),
                good_v2("none"),
                "mint is taken as POST alone",
            ),
            (
                Method::POST,
                "/v2/mint/session".into(),
                with_v2("none", &|h| {
                    h.insert(CONTENT_LENGTH, HeaderValue::from_static("42"));
                }),
                "mint takes no body",
            ),
            (
                Method::POST,
                "/v2/app".into(),
                good_v2("none"),
                "app is taken as GET alone",
            ),
        ];
        let mut whys = std::collections::BTreeSet::new();
        for (method, target, h, why) in &cases {
            let r = run(method.clone(), target, h).unwrap_err();
            assert_eq!(r.why, *why, "{target}");
            assert_eq!(r.status, StatusCode::BAD_REQUEST, "{target}: {why}");
            assert_eq!(r.upstream_error, Some("protocol"), "{target}: {why}");
            whys.insert(*why);
        }
        assert_eq!(whys.len(), cases.len(), "one case per reason");
        // A raw `#` the parsed target no longer shows, and the URL built
        // again, each a refusal of the same kind.
        let uri: Uri = origin.parse().unwrap();
        let r = gate(
            &Method::GET,
            &uri,
            true,
            &good("none"),
            now(),
            &|_, _, _, _| false,
        )
        .unwrap_err();
        assert_eq!(
            (r.status, r.upstream_error),
            (StatusCode::BAD_REQUEST, Some("protocol"))
        );
        let r = built_again("api.example.com", "x", None).unwrap_err();
        assert_eq!(
            (r.status, r.upstream_error),
            (StatusCode::BAD_REQUEST, Some("protocol"))
        );
        // The upstream's own words stay their own: a passed deadline is a
        // `503` named `deadline`.
        let h = with("none", &|h| {
            h.insert(DEADLINE, HeaderValue::from_static(NOW));
        });
        let r = run(Method::GET, origin, &h).unwrap_err();
        assert_eq!(
            (r.status, r.upstream_error),
            (StatusCode::SERVICE_UNAVAILABLE, Some("deadline"))
        );
    }
}
