//! The request gate of the adapter listener: version 1 of "What an upstream
//! must do" (tehas-factory `docs/specs/2026-11-25-plugins-2.0.0-operator.md`,
//! revision 13, part 10.4, with 10.3's path rules). It reads a request's
//! method, target and headers and answers either the parsed request or the
//! refusal, with its status. It reads no body and holds no state, so each
//! rule is a plain function a test can call.
//!
//! The statuses the spec names: an unknown class is `400`. The ones it
//! leaves open are settled here, among `400`, `403` and `503`:
//! - `400` for every request that is not of the protocol's form: a
//!   `CONNECT`, a full target URL, a version other than `/v1/`, a path or
//!   host the rules refuse, a header the protocol refuses or a header it
//!   needs missing or malformed. The request is wrong whatever the
//!   upstream's state, so it is the factory's to fix.
//! - `503` with `Tehas-Upstream-Error` for what is the upstream's own: a
//!   deadline already passed (`deadline`, the upstream doesn't send what it
//!   can't finish by then) and every request that passes, since no class
//!   forwards yet (`not-served`).
//! - `403` is left to the destinations of a class (a host outside the
//!   entry), which come with the forwarding.

use chrono::{DateTime, Utc};
use hyper::header::{AUTHORIZATION, COOKIE, HeaderMap};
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
}

/// A request the gate refuses: the status, the `Tehas-Upstream-Error` word
/// for a status of the upstream's own, and the reason, a fixed phrase that
/// never holds a value of the request. What of the request was read before
/// the refusal, for its record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refused {
    pub(crate) status: StatusCode,
    pub(crate) upstream_error: Option<&'static str>,
    pub(crate) why: &'static str,
    pub(crate) route: Option<Route>,
    pub(crate) request_id: Option<String>,
}

pub(crate) const REQUEST_ID: &str = "tehas-request-id";
pub(crate) const DEADLINE: &str = "tehas-deadline";
pub(crate) const PORT_METHOD: &str = "tehas-port-method";
pub(crate) const PERMISSIONS: &str = "tehas-permissions";
/// The headers of the protocol's own the gate reads. Every other
/// `Tehas-*` is refused.
const TEHAS_READ: [&str; 4] = [REQUEST_ID, DEADLINE, PORT_METHOD, PERMISSIONS];
/// Reserved in version 1: the upstream keeps no idempotency store.
const IDEMPOTENCY_KEY: &str = "idempotency-key";
/// The longest request id taken: an id longer than this is no id the
/// factory makes, and the record would carry it.
const REQUEST_ID_MAX: usize = 128;

/// The word of the 503 every passed request is answered with in this part:
/// nothing forwards yet.
pub(crate) const NOT_SERVED: &str = "not-served";

fn bad(why: &'static str) -> Refused {
    Refused {
        status: StatusCode::BAD_REQUEST,
        upstream_error: None,
        why,
        route: None,
        request_id: None,
    }
}

/// Gate one request at `now`. Not built yet: it refuses every request.
pub(crate) fn gate(
    method: &Method,
    uri: &Uri,
    headers: &HeaderMap,
    now: DateTime<Utc>,
) -> Result<Passed, Refused> {
    let _ = (method, uri, headers, now, AUTHORIZATION, COOKIE, TEHAS_READ);
    Err(bad("not built yet"))
}

/// Not built yet.
pub(crate) fn path_allowed(path: &str) -> Result<(), Refused> {
    let _ = path;
    Ok(())
}

/// Not built yet.
fn built_again(host: &str, path: &str, query: Option<&str>) -> Result<(), Refused> {
    let _ = (host, path, query);
    Ok(())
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
        gate(&method, &uri, h, now())
    }

    #[track_caller]
    fn refused(method: Method, target: &str, h: &HeaderMap, status: u16, why: &str) {
        match run(method, target, h) {
            Ok(p) => panic!("{target}: passed as {p:?}; expected {why:?}"),
            Err(r) => {
                assert_eq!(r.status.as_u16(), status, "{target}: {r:?}");
                assert_eq!(r.why, why, "{target}");
            }
        }
    }

    fn get(target: &str, why: &str) {
        refused(Method::GET, target, &good("adapter"), 400, why);
    }

    #[test]
    fn a_good_request_of_each_class_passes() {
        for class in ["adapter", "person", "none"] {
            let target = format!("/v1/{class}/api.github.com/repos/o/r/issues?state=open&page=2");
            let p = run(Method::GET, &target, &good(class)).unwrap();
            assert_eq!(p.request_id, "req-1");
            let Route::Origin { class: c, host, path, query } = p.route else {
                panic!("{p:?}")
            };
            assert_eq!(c.word(), class);
            assert_eq!(host, "api.github.com");
            assert_eq!(path, "/repos/o/r/issues", "the query kept apart");
            assert_eq!(query.as_deref(), Some("state=open&page=2"));
        }
        // A percent escape that decodes to nothing refused is taken.
        run(
            Method::GET,
            "/v1/none/api.github.com/repos/o/r/labels/good%20first",
            &good("none"),
        )
        .unwrap();
    }

    #[test]
    fn the_core_only_routes_are_recognised() {
        for (target, word) in [
            ("/v1/mint/cycle", "mint"),
            ("/v1/signin/exchange", "signin"),
            ("/v1/fetch/npm:left-pad@1.3.0", "fetch"),
        ] {
            let p = run(Method::POST, target, &good("none")).unwrap();
            assert_eq!(p.route, Route::Core(word), "{target}");
        }
    }

    #[test]
    fn connect_is_refused() {
        refused(
            Method::CONNECT,
            "api.github.com:443",
            &good("adapter"),
            400,
            "CONNECT is not taken",
        );
    }

    #[test]
    fn a_full_target_url_is_refused() {
        get(
            "https://api.github.com/repos/o/r",
            "a full target URL is not taken",
        );
    }

    #[test]
    fn another_version_is_refused() {
        get("/v2/adapter/api.github.com/repos", "not a /v1/ path");
        get("/adapter/api.github.com/repos", "not a /v1/ path");
    }

    #[test]
    fn an_unknown_class_is_refused_with_400() {
        get("/v1/github-read/api.github.com/repos", "an unknown class");
        get("/v1/Adapter/api.github.com/repos", "an unknown class");
        get("/v1/adapter", "no class");
        get("/v1/mint/other", "an unknown class");
    }

    #[test]
    fn a_host_that_is_not_a_name_is_refused() {
        for host in [
            "api.github.com:443",
            "user@api.github.com",
            "192.0.2.7",
            "API.github.com",
            "localhost",
            "-a.example",
            "a..example",
        ] {
            get(&format!("/v1/none/{host}/x"), "not a host name");
        }
        get("/v1/none/api.github.com", "no path after the host");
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
                &format!("/v1/none/api.github.com{path}"),
                "the path breaks the path rules",
            );
        }
        // A backslash hyper's target parser takes: the rule holds there too.
        assert!(path_allowed("/a\\b").is_err());
        assert!(path_allowed("/a b").is_err());
        assert!(path_allowed("a").is_err());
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
            "/v1/adapter/api.github.com/x",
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
            "/v1/adapter/api.github.com/x",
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
            "/v1/person/api.github.com/x",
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
            "/v1/adapter/api.github.com/x",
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
                &format!("/v1/{class}/api.github.com/x"),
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
            "/v1/person/api.github.com/x",
            &h,
            400,
            "person needs Authorization",
        );
    }

    #[test]
    fn adapter_needs_its_permissions() {
        let mut h = good("adapter");
        h.remove(PERMISSIONS);
        refused(
            Method::GET,
            "/v1/adapter/api.github.com/x",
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
            "/v1/none/api.github.com/x",
            &h,
            400,
            "one Tehas-Request-Id is needed",
        );
        h.insert(REQUEST_ID, HeaderValue::from_static("two words"));
        refused(
            Method::GET,
            "/v1/none/api.github.com/x",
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
            "/v1/none/api.github.com/x",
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
                "/v1/none/api.github.com/x",
                &h,
                400,
                "Tehas-Deadline is not RFC 3339 UTC",
            );
        }
        let mut h = good("none");
        h.remove(DEADLINE);
        refused(
            Method::GET,
            "/v1/none/api.github.com/x",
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
            let r = run(Method::GET, "/v1/none/api.github.com/x", &h).unwrap_err();
            assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(r.upstream_error, Some("deadline"));
            assert_eq!(r.request_id.as_deref(), Some("req-1"), "recorded");
        }
    }

    #[test]
    fn a_refusal_keeps_what_was_read_for_its_record() {
        let mut h = good("none");
        h.insert(COOKIE, HeaderValue::from_static("a=b"));
        let r = run(Method::GET, "/v1/none/api.github.com/x?q=1", &h).unwrap_err();
        assert_eq!(r.request_id.as_deref(), Some("req-1"));
        assert_eq!(
            r.route,
            Some(Route::Origin {
                class: Class::None,
                host: "api.github.com".into(),
                path: "/x".into(),
                query: Some("q=1".into()),
            })
        );
    }

    #[test]
    fn the_built_url_is_checked_again() {
        assert!(built_again("api.github.com", "/x", Some("a=1")).is_ok());
        assert!(built_again("api.github.com", "/x", None).is_ok());
    }
}
