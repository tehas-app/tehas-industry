//! The request gate of the adapter listener: version 1 of "What an upstream
//! must do" (tehas-factory `docs/specs/2026-11-25-plugins-2.0.0-operator.md`,
//! revision 14, part 10.4, with 10.3's path rules). It reads a request's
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
//!   carries the word (#1773). A `Tehas-Permissions` outside its grammar
//!   ([`Permissions`]) is one of them. The forward adds a request body it
//!   does not take.
//! - `503` with `Tehas-Upstream-Error` for what is the upstream's own here:
//!   a deadline already passed (`deadline`, the upstream doesn't send what
//!   it can't finish by then).
//! - `403` with `Tehas-Upstream-Error: destination` is the destinations'
//!   (a host outside the factory's list for its class, in every class),
//!   which the listener judges after the gate, by the factory.
//! - What passes the gate and its destination is forwarded in `none` and
//!   `person`, and in `adapter` with the token the listener mints
//!   ([`super::mint`]); the forward's and the mint's own failures are a
//!   `502`, `503` or `504` with `Tehas-Upstream-Error` naming each, and
//!   the listener's refusals of a factory's repository or permissions a
//!   `403`. `mint/cycle` is answered by the mint, `signin/exchange` checks
//!   its body's form and the fetch route forwards nothing yet: what it
//!   does not serve is answered `503` (`not-served`).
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

/// The credential class of a request, `/v1/<class>/`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// Attach the factory's installation credential.
    Adapter,
    /// Forward the factory's `Authorization`, a person's token, untouched.
    Person,
    /// Attach nothing.
    None,
}

impl Class {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Class::Adapter => "adapter",
            Class::Person => "person",
            Class::None => "none",
        }
    }
}

/// What a request asks for, once it is of the protocol's form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// `/v1/<class>/<host><path>`, with the query kept apart.
    Origin {
        class: Class,
        host: String,
        path: String,
        query: Option<String>,
    },
    /// One of the core-only routes: `mint/cycle`, `signin/exchange` or
    /// `fetch/<form>`, by its first word.
    Core(&'static str),
}

impl Route {
    /// The class word a record names: the class, or the core route's word.
    pub(crate) fn class_word(&self) -> &'static str {
        match self {
            Route::Origin { class, .. } => class.word(),
            Route::Core(word) => word,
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
    /// `Tehas-Permissions` as parsed, when it came: what reads it reads
    /// this, never the header.
    pub(crate) permissions: Option<Permissions>,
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
/// [`PERMISSIONS_MAX`] come. Anything else is refused (#1773).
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
        let mut pairs: Vec<(String, Level)> = Vec::new();
        for pair in value.split(|b| *b == b' ') {
            let mut parts = pair.split(|b| *b == b':');
            let (Some(name), Some(level), None) = (parts.next(), parts.next(), parts.next()) else {
                return None;
            };
            if name.is_empty() || !name.iter().all(|b| b.is_ascii_lowercase() || *b == b'_') {
                return None;
            }
            let level = match level {
                b"read" => Level::Read,
                b"write" => Level::Write,
                _ => return None,
            };
            let name = String::from_utf8(name.to_vec()).ok()?;
            if pairs.len() == PERMISSIONS_MAX || pairs.iter().any(|(n, _)| *n == name) {
                return None;
            }
            pairs.push((name, level));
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
/// The headers of the protocol's own the gate reads. Every other
/// `Tehas-*` is refused.
const TEHAS_READ: [&str; 4] = [REQUEST_ID, DEADLINE, PORT_METHOD, PERMISSIONS];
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
/// serve is answered with: `adapter` to a host that is not GitHub's API,
/// or with no App to mint as, `mint/cycle` with no App, the sign-in
/// exchange past its form check, and the fetch route.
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

/// Gate one request at `now`. `raw_hash`: the request line as the client
/// sent it held a `#`, which the parsed `uri` no longer shows; the request
/// is refused, and its record keeps the route read up to the `#`.
pub(crate) fn gate(
    method: &Method,
    uri: &Uri,
    raw_hash: bool,
    headers: &HeaderMap,
    now: DateTime<Utc>,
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
    let route = route(uri);
    if raw_hash {
        return Err(keep(
            bad("the path breaks the path rules"),
            route.as_ref().ok(),
        ));
    }
    let route = route.map_err(|r| keep(r, None))?;
    let class = match &route {
        Route::Origin { class, .. } => Some(*class),
        Route::Core(_) => None,
    };
    if class.is_some() && !ORIGIN_METHODS.contains(method) {
        return Err(keep(bad("the method is not taken"), Some(&route)));
    }
    headers_allowed(headers, class).map_err(|r| keep(r, Some(&route)))?;
    let permissions = permissions(headers).map_err(|r| keep(r, Some(&route)))?;
    let request_id = id.map_err(|why| keep(bad(why), Some(&route)))?;
    let deadline = deadline(headers, now).map_err(|r| keep(r, Some(&route)))?;
    // A core-only route refuses what its own rules refuse before it is
    // answered anything else (#2486).
    if let Route::Core(word) = &route {
        core_rules(word, method, uri, headers).map_err(|r| keep(r, Some(&route)))?;
    }
    Ok(Passed {
        route,
        request_id,
        deadline,
        permissions,
    })
}

/// `Tehas-Permissions` by its grammar, wherever it comes: parsed, or None
/// without it. A second one is already refused.
fn permissions(headers: &HeaderMap) -> Result<Option<Permissions>, Refused> {
    let Some(v) = headers.get(PERMISSIONS) else {
        return Ok(None);
    };
    Permissions::parse(v.as_bytes())
        .map(Some)
        .ok_or_else(|| bad("Tehas-Permissions is not of its grammar"))
}

/// What the rules of the core-only routes say, all of 10.4 (part 3 brings
/// the credentials these routes serve): the method each takes, whether a
/// body comes, the headers each needs, and the form prefix `fetch` takes.
/// Nothing here is served yet, so the rules land before the routes do, and
/// each route already refuses what it will not take.
fn core_rules(
    word: &'static str,
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
) -> Result<(), Refused> {
    match word {
        // The push credential mint: the cycle's bound comes in the header,
        // so no body comes.
        "mint" => {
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
        // The sign-in exchange takes the authorisation code and the
        // redirect URI: a body.
        "signin" => {
            if method != Method::POST {
                return Err(bad("signin/exchange is taken as POST alone"));
            }
            if !has_body(headers) {
                return Err(bad("signin/exchange needs a body"));
            }
        }
        "fetch" => {
            if method != Method::GET && method != Method::POST {
                return Err(bad("fetch is taken as GET or POST"));
            }
            if fetch_form(uri.path())? == Fetch::Npm && method == Method::POST {
                return Err(bad("npm fetch is taken as GET alone"));
            }
        }
        _ => {}
    }
    Ok(())
}

/// Whether the head says a body comes: a `Content-Length` other than zero,
/// or a `Transfer-Encoding`. The gate reads no body; these two are all a
/// body speaks of before it comes.
fn has_body(headers: &HeaderMap) -> bool {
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

/// The headers by the protocol's rules: no `Tehas-*` but the four it
/// reads, each at most once; no `Cookie`; no `Idempotency-Key`;
/// `Authorization` in `person` alone, where it is needed, and once; and
/// `Tehas-Permissions` on every `adapter` request.
fn headers_allowed(headers: &HeaderMap, class: Option<Class>) -> Result<(), Refused> {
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
    for n in [PORT_METHOD, PERMISSIONS] {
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
    if class == Some(Class::Adapter) && !headers.contains_key(PERMISSIONS) {
        return Err(bad("adapter needs Tehas-Permissions"));
    }
    Ok(())
}

/// The route of the target: `/v1/` and then a class with a host and a
/// path, or a core-only route.
fn route(uri: &Uri) -> Result<Route, Refused> {
    let raw = uri.path();
    let rest = raw
        .strip_prefix("/v1/")
        .ok_or_else(|| bad("not a /v1/ path"))?;
    if rest == "mint/cycle" {
        return Ok(Route::Core("mint"));
    }
    if rest == "signin/exchange" {
        return Ok(Route::Core("signin"));
    }
    if rest.strip_prefix("fetch/").is_some_and(|f| !f.is_empty()) {
        // Its two forms are checked with the route itself, a later part.
        return Ok(Route::Core("fetch"));
    }
    let (word, rest) = rest.split_once('/').ok_or_else(|| bad("no class"))?;
    let class = match word {
        "adapter" => Class::Adapter,
        "person" => Class::Person,
        "none" => Class::None,
        _ => return Err(bad("an unknown class")),
    };
    let (host, path) = match rest.find('/') {
        Some(i) => rest.split_at(i),
        None => return Err(bad("no path after the host")),
    };
    if !is_host(host) {
        return Err(bad("not a host name"));
    }
    path_allowed(path)?;
    let query = uri.query().map(str::to_owned);
    built_again(host, path, query.as_deref())?;
    Ok(Route::Origin {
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
/// decoded form that holds a NUL, a CR or an LF or is not UTF 8.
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
    use hyper::header::{CONTENT_LENGTH, HeaderName, HeaderValue, TRANSFER_ENCODING};

    const NOW: &str = "2026-12-08T12:00:00Z";
    const LATER: &str = "2026-12-08T12:00:30Z";

    fn now() -> DateTime<Utc> {
        NOW.parse().unwrap()
    }

    /// The headers a good `class` request carries.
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

    fn run(method: Method, target: &str, h: &HeaderMap) -> Result<Passed, Refused> {
        let uri: Uri = target.parse().unwrap();
        gate(&method, &uri, false, h, now())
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
                class: c,
                host,
                path,
                query,
            } = p.route
            else {
                panic!("{p:?}")
            };
            assert_eq!(c.word(), class);
            assert_eq!(host, "api.example.com");
            assert_eq!(path, "/items/o/r/issues", "the query kept apart");
            assert_eq!(query.as_deref(), Some("state=open&page=2"));
        }
        // A percent escape that decodes to nothing refused is taken.
        run(
            Method::GET,
            "/v1/none/api.example.com/items/o/r/labels/good%20first",
            &good("none"),
        )
        .unwrap();
    }

    #[test]
    fn the_core_only_routes_are_recognised() {
        // Each route as its own rules take it: mint POST with its bound,
        // signin POST with a body, an npm fetch GET.
        for (target, word, method, headers) in [
            ("/v1/mint/cycle", "mint", Method::POST, mint_headers()),
            (
                "/v1/signin/exchange",
                "signin",
                Method::POST,
                signin_headers(),
            ),
            (
                "/v1/fetch/npm:left-pad@1.3.0",
                "fetch",
                Method::GET,
                good("none"),
            ),
        ] {
            let p = run(method, target, &headers).unwrap();
            assert_eq!(p.route, Route::Core(word), "{target}");
        }
    }

    /// The commit the fetch git form names: 40 hex characters.
    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    /// The headers a good mint/cycle carries.
    fn mint_headers() -> HeaderMap {
        let mut h = good("none");
        h.insert(PERMISSIONS, HeaderValue::from_static("contents:write"));
        h
    }

    /// The headers a good signin/exchange carries.
    fn signin_headers() -> HeaderMap {
        let mut h = good("none");
        h.insert(CONTENT_LENGTH, HeaderValue::from_static("128"));
        h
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
            assert_eq!(p.route, Route::Core("fetch"), "{target}");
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
        get("/v2/adapter/api.example.com/items", "not a /v1/ path");
        get("/adapter/api.example.com/items", "not a /v1/ path");
    }

    #[test]
    fn an_unknown_class_is_refused_with_400() {
        get("/v1/github-read/api.example.com/items", "an unknown class");
        get("/v1/Adapter/api.example.com/items", "an unknown class");
        get("/v1/adapter", "no class");
        get("/v1/mint/other", "an unknown class");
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
        let mut h = good("none");
        h.insert(AUTHORIZATION, HeaderValue::from_static("Bearer x"));
        refused(
            Method::POST,
            "/v1/mint/cycle",
            &h,
            400,
            "Authorization is taken in person alone",
        );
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
        let mint_with = |change: &dyn Fn(&mut HeaderMap)| {
            let mut h = mint_headers();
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
                "/v2/none/api.example.com/x".into(),
                good("none"),
                "not a /v1/ path",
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
                Method::GET,
                "/v1/mint/cycle".into(),
                mint_headers(),
                "mint/cycle is taken as POST alone",
            ),
            (
                Method::POST,
                "/v1/mint/cycle".into(),
                mint_with(&|h| {
                    h.insert(CONTENT_LENGTH, HeaderValue::from_static("1"));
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
        let r = gate(&Method::GET, &uri, true, &good("none"), now()).unwrap_err();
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
}
