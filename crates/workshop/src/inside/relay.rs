//! `/v1/relay/<annex>/<path>`: one call of a view of an annex, framed on a
//! page of the program, for the person the call names (the design's 2.4
//! endpoint 33). The checks, the ask of the annex and the answer are the
//! relay's of the people's address (`web/relay/program.rs`).
//!
//! Every path under it answers as the relay does, never with this socket's own
//! 404: the program tells by the answer whether a write may be done.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::Uri;
use axum::http::uri::PathAndQuery;
use axum::response::Response;

use super::who::handle;
use super::{Inside, signed_out};
use crate::web::relay::{Ended, nobody, read_away, refused_path};

/// What the call's own path begins with. The rest is the annex's name and the
/// path at it, as they came.
const HEAD: &str = "/v1/relay";

/// No answer goes back while the call still comes: what the relay did not
/// read of it is read away first, so that a refusal is heard.
pub(super) async fn h_relay(State(s): State<Arc<Inside>>, mut req: Request) -> Response {
    let answer = relayed(&s, &mut req).await;
    read_away(req.into_body()).await;
    answer
}

async fn relayed(s: &Inside, req: &mut Request) -> Response {
    let handle = match handle(req.headers()) {
        Ok(Some(handle)) => handle.to_owned(),
        Ok(None) => return nobody(),
        Err(refused) => return *refused,
    };
    let path = req.uri().path_and_query().map_or("", PathAndQuery::as_str);
    let path = path.strip_prefix(HEAD).unwrap_or_default();
    let Ok(path) = path.parse::<PathAndQuery>() else {
        return refused_path();
    };
    *req.uri_mut() = Uri::from(path);
    match s.app.relay_of_program(&handle, req).await {
        Ok(answer) => answer,
        Err(Ended) => signed_out(),
    }
}
