//! The gate's live lines, a stream for the whole industry or one factory.
//! The socket lets in the program alone, which shows it to whoever may see
//! it, like the token use beside it.

use std::sync::Arc;

use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;

use super::{Inside, refuse};
use crate::web::lock;

/// One event for each line, the last one first. They have no id: each line
/// is the whole of the last seconds, so there is nothing to catch up on.
pub(super) async fn h_live(State(s): State<Arc<Inside>>, RawQuery(query): RawQuery) -> Response {
    let factory = query.as_deref().and_then(|q| site::param(q, "factory"));
    if let Some(f) = factory
        && !lock(&s.app.board().known).factories.contains(f)
    {
        return refuse(StatusCode::NOT_FOUND, "There is no such factory.");
    }
    Arc::clone(&s.app).live_lines(factory.map(str::to_owned))
}
