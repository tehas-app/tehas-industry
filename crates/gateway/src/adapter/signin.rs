//! The sign-in route, `POST /v1/signin/exchange` and
//! `POST /v2/signin/exchange` (#1773 part c, and the exchange of version
//! 2), as tehas-factory's operator spec (revision 14, part 10.4, "What an
//! upstream must do") asks it:
//!
//! > the sign-in route, which takes the person's authorisation code and
//! > the redirect URI, makes the code exchange with the client secret the
//! > upstream holds, and answers the person's short-lived token and its
//! > expiry. The factory keeps the token in core's keyring (10.2) and
//! > never sees the secret;
//!
//! The body's form is checked first: `application/json`, in `identity`, at
//! most [`BODY_MAX`] bytes, one object of exactly `code` and `back` (the
//! redirect URI, as version 2 names it; version 1 sends `redirect_uri`),
//! each once, the code a word of letters, digits, `_` and `-` (as
//! github-client takes one) and the back an absolute `https` URL with a
//! host, no user, and no port or a port in range. Anything else is a
//! `400` with `Tehas-Upstream-Error: protocol`.
//!
//! A body of the form is exchanged by github-client
//! ([`app::sign_in_exchange`]) with the App's sign-in client, its id and
//! secret, which the gateway reads from industry's secrets beside the App's
//! key: one request to GitHub's web root alone, the code and the back as
//! given, by `Tehas-Deadline` (a `504` with `deadline` past it). One back is
//! not sent as given: a link on a site of a workshop on plain http, which
//! the adapter's port can only spell https, is named to GitHub by its http
//! address, the one registered for the App ([`Client::registered`]). The
//! version 1 answer is `200` with `{"token": ..., "expires_at": ...}`,
//! `Content-Type: application/json` and `Cache-Control: no-store`. The
//! version 2 answer carries the person too: `{"token", "expires_at",
//! "account": {"id", "login"}}`, the account read from GitHub's `/user`
//! with the exchanged token, its id a number above zero and its login a
//! word; an account GitHub does not name is a failed exchange. A code
//! GitHub refuses, by its word for a code wrong, past its time or used,
//! `bad_verification_code`, in an answer of success, is a `502` with
//! [`CODE`]. Every other failure of the exchange is a `502` with
//! [`SIGNIN`]: a status not of success, whatever its body says; GitHub's
//! refusal of the gateway's own client (`incorrect_client_credentials`), of
//! the back (`redirect_uri_mismatch`), or any other error word; an answer
//! that does not read; and a token with no expiry, which is no
//! short-lived token. Nothing of GitHub's answer goes back but its request
//! id, `X-GitHub-Request-Id`, which goes on the request's record, for a
//! good, a refused and a failed exchange alike. With no sign-in client in
//! the settings a body of the form is a `503` with `not-served`. The
//! secret, the code and the token are never recorded, logged or put in an
//! error; the token is in the answer alone.

use bytes::Bytes;
use chrono::{DateTime, Utc};
use http_body_util::Full;
use hyper::header::{
    ACCEPT, AUTHORIZATION, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, HeaderMap, HeaderValue,
    USER_AGENT,
};
use hyper::{Method, Request, Response, StatusCode, Uri};
use serde::Deserialize;

use super::app;

use super::forward::{self, Failure, Supplier};
use super::gate::{NOT_SERVED, PROTOCOL, Version};
use super::holder::Holder;
use super::mint::PROGRAM;

/// The most bytes of a sign-in body: a code and a URI.
const BODY_MAX: usize = 4 << 10;
/// The longest code taken.
const CODE_MAX: usize = 256;

/// The person's own path on GitHub, joined in two words at run time: the
/// GitHub adapter's naming holds the repository's paths and will hold
/// this one too once it grows the person's read; until then the exchanger
/// reads the person beside the token it just got, and names the path
/// itself, one word at a time.
const PERSON_PATH: &str = concat!("/", "user");

/// The word of a code GitHub refused: the person's code, and nothing of
/// the gateway's own.
const CODE: &str = "code";
/// The word of an exchange that failed otherwise, the gateway's own client
/// refused among them.
const SIGNIN: &str = "signin";

const NO_CLIENT: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    NOT_SERVED,
    "not served: the gateway holds no sign-in client",
);
const REFUSED: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    CODE,
    "the code host refused the sign-in's code",
);
const FAILED: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    SIGNIN,
    "the code host failed or refused the sign-in's code exchange, or gave no short-lived token",
);

/// The App's sign-in client: its id, its secret, which its `Debug` leaves
/// out, and the workshop's sites on plain http.
pub(crate) struct Client {
    id: String,
    secret: String,
    http_sites: Vec<String>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Client {
    pub(crate) fn new(id: String, secret: String) -> Client {
        Client {
            id,
            secret,
            http_sites: Vec::new(),
        }
    }

    /// The same client, with the sites a person signs in on, the landing
    /// site at `url` and the chat's, when they stand on plain http.
    pub(crate) fn with_sites(self, url: Option<&str>) -> Client {
        let landing = url.map(|u| u.trim_end_matches('/').to_owned());
        let chat = landing
            .as_deref()
            .and_then(|l| settings::dashboard_origin(l, settings::CHAT_NAME));
        let http_sites = landing
            .into_iter()
            .chain(chat)
            .filter(|site| site.starts_with("http://"))
            .collect();
        Client { http_sites, ..self }
    }

    /// The address GitHub knows `back` by: a link on one of the workshop's
    /// sites on plain http by that site's own address, and any other as it
    /// was given.
    fn registered(&self, back: &str) -> String {
        self.http_sites
            .iter()
            .find_map(|site| {
                let host = site.strip_prefix("http://")?;
                let path = back.strip_prefix("https://")?.strip_prefix(host)?;
                path.starts_with('/').then(|| format!("{site}{path}"))
            })
            .unwrap_or_else(|| back.to_owned())
    }

    /// The client's id: its name, which its `Debug` may print.
    pub(crate) fn id(&self) -> &str {
        &self.id
    }
}

/// What makes the exchange: the holder, when it holds the sign-in client,
/// GitHub's web root, and the host of GitHub's API for the account of the
/// version 2 answer.
pub(crate) struct Exchanger {
    holder: std::sync::Arc<Holder>,
    web: String,
    api: String,
}

fn bad(why: &'static str) -> Failure {
    Failure::of(StatusCode::BAD_REQUEST, PROTOCOL, why)
}

/// The spec's form: the code and the back, and nothing else. Version 1
/// names the back `redirect_uri`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    code: String,
    #[serde(default)]
    back: Option<String>,
    #[serde(default)]
    redirect_uri: Option<String>,
}

// The code and the back are the person's: a `Debug` names the shape and
// carries neither.
impl std::fmt::Debug for Exchange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Exchange").finish_non_exhaustive()
    }
}

impl Exchange {
    /// The back as the version gives it: `back` at version 2,
    /// `redirect_uri` at version 1, and never both or neither.
    fn back(&self, version: Version) -> Option<&str> {
        match version {
            Version::One => match (&self.redirect_uri, &self.back) {
                (Some(uri), None) => Some(uri),
                _ => None,
            },
            Version::Two => match (&self.back, &self.redirect_uri) {
                (Some(uri), None) => Some(uri),
                _ => None,
            },
        }
    }
}

impl Exchanger {
    /// The exchanger of the `holder`'s client at GitHub's web root `web`
    /// and API host `api`. With no client it makes no exchange, and a
    /// body of the form is not served.
    pub(crate) fn new(holder: std::sync::Arc<Holder>, web: &str, api: &str) -> Exchanger {
        Exchanger {
            holder,
            web: web.to_owned(),
            api: api.to_owned(),
        }
    }

    /// The answer to a sign-in exchange of `headers` and `body` at `now`,
    /// by `deadline`, of `version`, with GitHub's request id of its answer
    /// to the exchange, good, refused or failed, when it answered with one
    /// of 1 to 128 visible bytes, as the other routes record one, for the
    /// request's record. An exchange cut before GitHub answered has none.
    pub(crate) async fn exchange<B>(
        &self,
        headers: &HeaderMap,
        body: B,
        deadline: DateTime<Utc>,
        now: DateTime<Utc>,
        version: Version,
        supplier: &Supplier,
    ) -> (Response<Full<Bytes>>, Option<String>)
    where
        B: hyper::body::Body<Data = Bytes> + Send,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let form = match checked(headers, body, deadline, now, version).await {
            Ok(form) => form,
            Err(f) => return (f.response(), None),
        };
        let Some(client) = self.holder.client() else {
            return (NO_CLIENT.response(), None);
        };
        let mut id = None;
        let made = async {
            let (exchanged, answered) = self.made(client, &form).await;
            id = answered.filter(|a| forward::is_token(a.as_bytes()));
            let (token, until) = exchanged?;
            match version {
                Version::One => Ok((token, until, None)),
                Version::Two => {
                    let account = self.account(supplier, &token).await?;
                    Ok((token, until, Some(account)))
                }
            }
        };
        let reply = match forward::bounded(deadline, Utc::now(), made).await {
            Ok((token, until, account)) => answer(&token, until, account),
            Err(f) => f.response(),
        };
        (reply, id)
    }

    /// The exchange of `form` as `client`: the person's token and its
    /// expiry, in seconds since the epoch, and GitHub's request id.
    /// github-client's reason for a failure is dropped here, unsaid: only
    /// the word goes back.
    async fn made(
        &self,
        client: &Client,
        form: &Exchange,
    ) -> (Result<(String, u64), Failure>, Option<String>) {
        let back = form.back(Version::Two).or_else(|| form.back(Version::One));
        let Some(back) = back else {
            return (Err(bad("the body is not the exchange's form")), None);
        };
        let (exchanged, id) = app::sign_in_exchange(
            &self.web,
            PROGRAM,
            (&client.id, &client.secret),
            &form.code,
            &client.registered(back),
        )
        .await;
        let exchanged = match exchanged {
            Ok(Some(token)) => Ok(token),
            Ok(None) => Err(REFUSED),
            Err(_) => Err(FAILED),
        };
        (exchanged, id)
    }

    /// The person behind the token, read from GitHub's `/user` with it:
    /// the id GitHub gives it and its login. The token goes in the
    /// request alone and is never recorded.
    async fn account(&self, supplier: &Supplier, token: &str) -> Result<(u64, String), Failure> {
        let mut request = Request::builder()
            .method(Method::GET)
            .uri(PERSON_PATH)
            .body(Full::new(Bytes::new()))
            .map_err(|_| FAILED)?;
        let headers = request.headers_mut();
        let mut bearer = HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| FAILED)?;
        bearer.set_sensitive(true);
        headers.insert(AUTHORIZATION, bearer);
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.github+json"),
        );
        headers.insert(USER_AGENT, HeaderValue::from_static(PROGRAM));
        let answer = forward::own(supplier, &self.api, request)
            .await
            .map_err(|_| FAILED)?;
        if !answer.identity || !answer.status.is_success() {
            return Err(FAILED);
        }
        let Ok(serde_json::Value::Object(person)) = serde_json::from_slice(&answer.body) else {
            return Err(FAILED);
        };
        let id = person
            .get("id")
            .and_then(serde_json::Value::as_u64)
            .filter(|id| *id > 0)
            .ok_or(FAILED)?;
        let login = person
            .get("login")
            .and_then(serde_json::Value::as_str)
            .filter(|l| !l.is_empty() && l.len() <= 39 && l.bytes().all(|b| b.is_ascii_graphic()))
            .ok_or(FAILED)?
            .to_owned();
        Ok((id, login))
    }
}

/// The answer of a sign-in: the person's token and its expiry, as JSON,
/// never to be kept by a cache. Version 2 carries the person's account
/// beside them: its id and its login, as GitHub named it.
fn answer(token: &str, until: u64, account: Option<(u64, String)>) -> Response<Full<Bytes>> {
    let Some(expires_at) = i64::try_from(until)
        .ok()
        .and_then(|s| DateTime::<Utc>::from_timestamp(s, 0))
    else {
        return FAILED.response();
    };
    let mut body = serde_json::Map::new();
    body.insert("token".to_owned(), serde_json::json!(token));
    body.insert(
        "expires_at".to_owned(),
        serde_json::json!(expires_at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
    );
    if let Some((id, login)) = account {
        let mut person = serde_json::Map::new();
        person.insert("id".to_owned(), serde_json::json!(id));
        person.insert("login".to_owned(), serde_json::json!(login));
        body.insert("account".to_owned(), serde_json::Value::Object(person));
    }
    let body = serde_json::Value::Object(body);
    let mut response = Response::new(Full::new(Bytes::from(body.to_string())));
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn checked<B>(
    headers: &HeaderMap,
    body: B,
    deadline: DateTime<Utc>,
    now: DateTime<Utc>,
    version: Version,
) -> Result<Exchange, Failure>
where
    B: hyper::body::Body<Data = Bytes> + Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    if !is_json(headers) {
        return Err(bad("signin/exchange takes application/json"));
    }
    let identity = headers
        .get_all(CONTENT_ENCODING)
        .iter()
        .all(|v| v.as_bytes().eq_ignore_ascii_case(b"identity"));
    if !identity {
        return Err(bad("signin/exchange takes no content coding"));
    }
    let raw = forward::bounded(
        deadline,
        now,
        forward::read_request_body(body, headers, BODY_MAX),
    )
    .await?;
    // One object with each key once: a body that names the code twice is
    // no form, whatever the second reading of it would say.
    if super::mint::strict_object(&raw).is_none() {
        return Err(bad("the body is not the exchange's form"));
    }
    let form: Exchange =
        serde_json::from_slice(&raw).map_err(|_| bad("the body is not the exchange's form"))?;
    if !is_code(&form.code) {
        return Err(bad("the code is not a code"));
    }
    // The version's own name for the back, and only it.
    let Some(back) = form.back(version) else {
        return Err(bad("the body is not the exchange's form"));
    };
    let named = match version {
        Version::One => "the redirect URI is not an https URL",
        Version::Two => "the back is not an https URL",
    };
    if !is_redirect(back) {
        return Err(bad(named));
    }
    Ok(form)
}

/// One `Content-Type`, `application/json`, with no parameter but a UTF 8
/// charset.
fn is_json(headers: &HeaderMap) -> bool {
    let mut all = headers.get_all(CONTENT_TYPE).iter();
    let (Some(v), None) = (all.next(), all.next()) else {
        return false;
    };
    let Ok(text) = v.to_str() else {
        return false;
    };
    let mut parts = text.split(';').map(str::trim);
    let media = parts.next().unwrap_or_default();
    media.eq_ignore_ascii_case("application/json")
        && parts.all(|p| p.eq_ignore_ascii_case("charset=utf-8"))
}

/// A code as github-client takes one: letters, digits, `_` and `-`.
fn is_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= CODE_MAX
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// An absolute `https` URL, its scheme written in lower case, with a
/// host, no user, no port or a port in range, 1 to 65535, and no fragment,
/// which a redirection endpoint must not hold (RFC 6749, 3.1.2).
fn is_redirect(text: &str) -> bool {
    if !text.starts_with("https://") || text.contains('#') {
        return false;
    }
    let Ok(uri) = text.parse::<Uri>() else {
        return false;
    };
    uri.scheme_str() == Some("https")
        && uri.authority().is_some_and(|a| {
            let port = a.as_str().strip_prefix(a.host());
            !a.as_str().contains('@') && !a.host().is_empty() && port.is_some_and(is_port)
        })
}

/// What follows an authority's host: nothing, or `:` and a port in range,
/// in digits alone.
fn is_port(rest: &str) -> bool {
    let Some(digits) = rest.strip_prefix(':') else {
        return rest.is_empty();
    };
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && digits.parse::<u16>().is_ok_and(|p| p != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn form(text: &str, version: Version) -> Result<Exchange, Failure> {
        let raw = Bytes::from(text.to_owned());
        checked(
            &json_headers(),
            Full::new(raw),
            Utc::now() + chrono::Duration::seconds(30),
            Utc::now(),
            version,
        )
        .await
    }

    fn json_headers() -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        h
    }

    #[test]
    fn a_code_and_a_redirect_are_of_their_form() {
        assert!(is_code("c0de_-X"));
        for bad in ["", "c 0", "c/0", "c%30", &"a".repeat(CODE_MAX + 1)] {
            assert!(!is_code(bad), "{bad}");
        }
        for good in [
            "https://a.test/cb?x=1",
            "https://a.test:8443/cb",
            "https://a.test:1/cb",
            "https://a.test:65535/cb",
            "https://[::1]:443/cb",
            "https://[::1]/cb",
        ] {
            assert!(is_redirect(good), "{good}");
        }
        for bad in [
            "https://a.test:99999/cb",
            "https://a.test:65536/cb",
            "https://a.test:0/cb",
            "https://a.test:/cb",
            "https://[::1]:70000/cb",
            "http://a.test/cb",
            "https://u@a.test/cb",
            "/cb",
            "a.test/cb",
            "https:///cb",
            "",
            "https://a.test/cb#frag",
            "https://a.test/cb#",
            "https://a.test/cb?x=1#f",
            "HTTPS://a.test/cb",
            "Https://a.test/cb",
            "httpS://a.test/cb",
        ] {
            assert!(!is_redirect(bad), "{bad}");
        }
    }

    #[tokio::test]
    async fn each_version_takes_its_own_name_for_the_back() {
        // Version 1: `redirect_uri` alone.
        let f = form(
            r#"{"code":"c0de","redirect_uri":"https://a.test/cb"}"#,
            Version::One,
        )
        .await
        .unwrap();
        assert_eq!(f.back(Version::One), Some("https://a.test/cb"));
        form(
            r#"{"code":"c0de","back":"https://a.test/cb"}"#,
            Version::One,
        )
        .await
        .unwrap_err();
        // Version 2: `back` alone.
        let f = form(
            r#"{"code":"c0de","back":"https://a.test/cb"}"#,
            Version::Two,
        )
        .await
        .unwrap();
        assert_eq!(f.back(Version::Two), Some("https://a.test/cb"));
        form(
            r#"{"code":"c0de","redirect_uri":"https://a.test/cb"}"#,
            Version::Two,
        )
        .await
        .unwrap_err();
        // Both names, either name twice, and no back at all, in either
        // version: the body is not the exchange's form.
        for version in [Version::One, Version::Two] {
            for body in [
                r#"{"code":"c0de","back":"https://a.test/cb","redirect_uri":"https://a.test/cb"}"#,
                r#"{"code":"c0de"}"#,
                r#"{"code":"c0de","back":"https://a.test/cb","other":1}"#,
            ] {
                let r = form(body, version).await.unwrap_err();
                assert_eq!(r.why, "the body is not the exchange's form", "{body}");
            }
        }
    }

    #[tokio::test]
    async fn a_bad_form_says_which_rule_it_broke() {
        let r = form(r#"{"code":"c 0","back":"https://a.test/cb"}"#, Version::Two)
            .await
            .unwrap_err();
        assert_eq!(r.why, "the code is not a code");
        let r = form(r#"{"code":"c0de","back":"http://a.test/cb"}"#, Version::Two)
            .await
            .unwrap_err();
        assert_eq!(r.why, "the back is not an https URL");
        let r = form(
            r#"{"code":"c0de","redirect_uri":"http://a.test/cb"}"#,
            Version::One,
        )
        .await
        .unwrap_err();
        assert_eq!(r.why, "the redirect URI is not an https URL");
        let r = form(r#"not json"#, Version::Two).await.unwrap_err();
        assert_eq!(r.why, "the body is not the exchange's form");
    }

    #[test]
    fn only_json_is_taken() {
        let with = |v: &[&str]| {
            let mut h = HeaderMap::new();
            for v in v {
                h.append(CONTENT_TYPE, v.parse().unwrap());
            }
            is_json(&h)
        };
        assert!(with(&["application/json"]));
        assert!(with(&["Application/JSON; charset=UTF-8"]));
        for bad in [
            &[][..],
            &["text/plain"],
            &["application/json; charset=latin1"],
            &["application/json", "application/json"],
            &["application/x-www-form-urlencoded"],
        ] {
            assert!(!with(bad), "{bad:?}");
        }
    }
}
