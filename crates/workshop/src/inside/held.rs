//! What a factory holds for a person, for those of its labellers who may read
//! its repository.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;

use super::{Inside, said};

pub(super) async fn h_held(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    headers: HeaderMap,
) -> Response {
    match s.reader(&headers, &f).await {
        Ok(person) => said(Ok(s.app.held_json(&f, &person).await)),
        Err(refused) => *refused,
    }
}
