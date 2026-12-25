//! `ANY /v1/public/<path>`: a call of a public address of the workshop, as
//! the program got it on a people's site and passes it on (the design's 2.4
//! endpoint 32, and 2.5). Which addresses these are, and their answer, is
//! the web server's to say ([`App::passed_on`]).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::{COOKIE, HOST};
use axum::http::uri::PathAndQuery;
use axum::http::{Extensions, Uri};
use axum::response::Response;

use super::{Inside, is_a_site, nothing};
#[cfg(doc)]
use crate::web::App;

/// What the call's own path begins with. The rest is the public address.
const HEAD: &str = "/v1/public";
/// The same with the shortest address, which the router's `{*rest}` is not.
pub(super) const HEAD_ALONE: &str = "/v1/public/";

pub(super) async fn h_public(State(s): State<Arc<Inside>>, req: Request) -> Response {
    let (mut parts, body) = req.into_parts();
    // The site is its whole name, as `hello` gives it.
    let host = parts.headers.get(HOST).and_then(|h| h.to_str().ok());
    if !host.is_some_and(|h| is_a_site(&s.app, h)) {
        return nothing().await;
    }
    let path = parts.uri.path_and_query().map_or("", PathAndQuery::as_str);
    let path = path.strip_prefix(HEAD).unwrap_or_default();
    let Ok(path) = path.parse::<PathAndQuery>() else {
        return nothing().await;
    };
    parts.uri = Uri::from(path);
    // None of the addresses passed on reads a cookie, and one that comes
    // here is of a session of the program's: so nobody is signed in by this
    // way.
    parts.headers.remove(COOKIE);
    // What this socket's own table wrote down of the call is not the
    // people's address's to read.
    parts.extensions = Extensions::new();
    let answer = Arc::clone(&s.app).passed_on(Request::from_parts(parts, body));
    match answer.await {
        Some(answer) => answer,
        None => nothing().await,
    }
}
