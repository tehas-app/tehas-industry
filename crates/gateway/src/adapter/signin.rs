//! The sign-in route, `POST /v1/signin/exchange` (#1773 part c), as
//! tehas-factory's operator spec (revision 14, part 10.4, "What an
//! upstream must do, version 1") asks it:
//!
//! > the sign-in route, `POST <upstream>/v1/signin/exchange`, which takes
//! > the person's authorisation code and the redirect URI, makes the code
//! > exchange with the client secret the upstream holds, and answers the
//! > person's short-lived token and its expiry. The factory keeps the
//! > token in core's keyring (10.2) and never sees the secret;
//!
//! The body's form is checked first: `application/json`, in `identity`, at
//! most [`BODY_MAX`] bytes, one object of exactly `code` and
//! `redirect_uri`, each once, the code a word of letters, digits, `_` and
//! `-` (as github-client takes one) and the URI an absolute `https` URL
//! with a host, no user, and no port or a port in range. Anything else is
//! a `400` with `Tehas-Upstream-Error: protocol`.
//!
//! A body of the form is exchanged by github-client
//! ([`app::sign_in_exchange`]) with the App's sign-in client, its id and
//! secret, which the gateway reads from industry's secrets beside the App's
//! key: one request to GitHub's web root alone, the code and the redirect
//! URI as given, by `Tehas-Deadline` (a `504` with `deadline` past it). The
//! answer is `200` with `{"token": ..., "expires_at": ...}`,
//! `Content-Type: application/json` and `Cache-Control: no-store`. A code
//! GitHub refuses, by its word for a code wrong, past its time or used,
//! `bad_verification_code`, in an answer of success, is a `502` with
//! [`CODE`]. Every other failure of the exchange is a `502` with
//! [`SIGNIN`]: a status not of success, whatever its body says; GitHub's
//! refusal of the gateway's own client (`incorrect_client_credentials`), of
//! the redirect URI (`redirect_uri_mismatch`), or any other error word; an
//! answer that does not read; and a token with no expiry, which is no
//! short-lived token. Nothing of GitHub's answer goes back but its request
//! id, `X-GitHub-Request-Id`, which goes on the request's record, for a
//! good, a refused and a failed exchange alike. With no
//! sign-in client in the settings a body of the form is a `503` with
//! `not-served`. The secret, the code and the token are never recorded,
//! logged or put in an error; the token is in the answer alone.

use bytes::Bytes;
use chrono::{DateTime, Utc};
use http_body_util::Full;
use hyper::header::{CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, HeaderMap, HeaderValue};
use hyper::{Response, StatusCode, Uri};
use serde::Deserialize;

use github_client::app;

use super::forward::{self, Failure};
use super::gate::{NOT_SERVED, PROTOCOL};
use super::mint::AGENT;

/// The most bytes of a sign-in body: a code and a URI.
const BODY_MAX: usize = 4 << 10;
/// The longest code taken.
const CODE_MAX: usize = 256;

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
    "GitHub refused the sign-in's code",
);
const FAILED: Failure = Failure::of(
    StatusCode::BAD_GATEWAY,
    SIGNIN,
    "GitHub failed or refused the sign-in's code exchange, or gave no short-lived token",
);

/// The App's sign-in client: its id and its secret, which its `Debug`
/// leaves out.
pub(crate) struct Client {
    id: String,
    secret: String,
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
        Client { id, secret }
    }
}

/// What makes the exchange: the App's sign-in client, when the settings
/// give it, and GitHub's web root.
pub(crate) struct Exchanger {
    client: Option<Client>,
    web: String,
}

fn bad(why: &'static str) -> Failure {
    Failure::of(StatusCode::BAD_REQUEST, PROTOCOL, why)
}

/// The spec's form: the code and the redirect URI, and nothing else.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    code: String,
    redirect_uri: String,
}

impl Exchanger {
    /// The exchanger of `client` at GitHub's web root `web`. With no client
    /// it makes no exchange, and a body of the form is not served.
    pub(crate) fn new(client: Option<Client>, web: &str) -> Exchanger {
        Exchanger {
            client,
            web: web.to_owned(),
        }
    }

    /// The answer to a sign-in exchange of `headers` and `body` at `now`,
    /// by `deadline`, with GitHub's request id of its answer to the
    /// exchange, good, refused or failed, when it answered with one of 1 to
    /// 128 visible bytes, as the other routes record one, for the request's
    /// record. An exchange cut before GitHub answered has none.
    pub(crate) async fn exchange<B>(
        &self,
        headers: &HeaderMap,
        body: B,
        deadline: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> (Response<Full<Bytes>>, Option<String>)
    where
        B: hyper::body::Body<Data = Bytes> + Send,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let form = match checked(headers, body, deadline, now).await {
            Ok(form) => form,
            Err(f) => return (f.response(), None),
        };
        let Some(client) = &self.client else {
            return (NO_CLIENT.response(), None);
        };
        let mut id = None;
        let made = async {
            let (exchanged, answered) = self.made(client, &form).await;
            id = answered.filter(|a| forward::is_token(a.as_bytes()));
            exchanged
        };
        let reply = match forward::bounded(deadline, Utc::now(), made).await {
            Ok((token, until)) => answer(&token, until),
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
        let (exchanged, id) = app::sign_in_exchange(
            &self.web,
            AGENT,
            (&client.id, &client.secret),
            &form.code,
            &form.redirect_uri,
        )
        .await;
        let exchanged = match exchanged {
            Ok(Some(token)) => Ok(token),
            Ok(None) => Err(REFUSED),
            Err(_) => Err(FAILED),
        };
        (exchanged, id)
    }
}

/// The answer of a sign-in: the person's token and its expiry, as JSON,
/// never to be kept by a cache.
fn answer(token: &str, until: u64) -> Response<Full<Bytes>> {
    let Some(expires_at) = i64::try_from(until)
        .ok()
        .and_then(|s| DateTime::<Utc>::from_timestamp(s, 0))
    else {
        return FAILED.response();
    };
    let body = serde_json::json!({
        "token": token,
        "expires_at": expires_at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    });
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
    let form: Exchange =
        serde_json::from_slice(&raw).map_err(|_| bad("the body is not the exchange's form"))?;
    if !is_code(&form.code) {
        return Err(bad("the code is not a code"));
    }
    if !is_redirect(&form.redirect_uri) {
        return Err(bad("the redirect URI is not an https URL"));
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
