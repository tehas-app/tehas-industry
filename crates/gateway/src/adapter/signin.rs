//! The sign-in route, `POST /v1/signin/exchange` (#1773 part c): "takes the
//! person's authorisation code and the redirect URI, makes the code
//! exchange with the client secret the upstream holds, and answers the
//! person's short-lived token and its expiry" (tehas-factory's operator
//! spec, part 10.4, "What an upstream must do, version 1").
//!
//! The body's form is checked here: `application/json`, in `identity`, at
//! most [`BODY_MAX`] bytes, one object of exactly `code` and
//! `redirect_uri`, each once, the code a word of letters, digits, `_` and
//! `-` (as github-client takes one) and the URI an absolute `https` URL
//! with a host and no user. Anything else is a `400` with
//! `Tehas-Upstream-Error: protocol`. A body of the form is answered `503`
//! with `not-served`: the exchange itself waits for github-client to name
//! GitHub's exchange path, which no crate but it may write. Nothing of the
//! body is recorded or sent anywhere.

use bytes::Bytes;
use chrono::{DateTime, Utc};
use http_body_util::Full;
use hyper::header::{CONTENT_ENCODING, CONTENT_TYPE, HeaderMap};
use hyper::{Response, StatusCode, Uri};
use serde::Deserialize;

use super::forward::{self, Failure};
use super::gate::{NOT_SERVED, PROTOCOL};

/// The most bytes of a sign-in body: a code and a URI.
const BODY_MAX: usize = 4 << 10;
/// The longest code taken.
const CODE_MAX: usize = 256;

const NOT_YET: Failure = Failure::of(
    StatusCode::SERVICE_UNAVAILABLE,
    NOT_SERVED,
    "not served: the sign-in exchange is not made yet",
);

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

/// The answer to a sign-in exchange of `headers` and `body` at `now`, by
/// `deadline`.
pub(crate) async fn exchange<B>(
    headers: &HeaderMap,
    body: B,
    deadline: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Response<Full<Bytes>>
where
    B: hyper::body::Body<Data = Bytes> + Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    match checked(headers, body, deadline, now).await {
        Ok(()) => NOT_YET.response(),
        Err(f) => f.response(),
    }
}

async fn checked<B>(
    headers: &HeaderMap,
    body: B,
    deadline: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<(), Failure>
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
    Ok(())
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

/// An absolute `https` URL with a host and no user.
fn is_redirect(text: &str) -> bool {
    let Ok(uri) = text.parse::<Uri>() else {
        return false;
    };
    uri.scheme_str() == Some("https")
        && uri
            .authority()
            .is_some_and(|a| !a.as_str().contains('@') && !a.host().is_empty())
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
        assert!(is_redirect("https://a.test/cb?x=1"));
        for bad in [
            "http://a.test/cb",
            "https://u@a.test/cb",
            "/cb",
            "a.test/cb",
            "https:///cb",
            "",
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
