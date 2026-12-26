//! What a factory plans and has released: its Milestones view and its
//! Releases view, for whoever may read its repository.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;

use super::{Inside, said};

pub(super) async fn h_milestones(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    headers: HeaderMap,
) -> Response {
    let may = s.may_read(&headers, &f).await;
    let person = may.and_then(|()| s.asker(&headers));
    let person = match person {
        Ok(person) => person,
        Err(refused) => return *refused,
    };
    let to = s.app.to_caller(person.as_ref(), &f).await;
    said(Ok(s.app.milestones_json(&f, to)))
}

pub(super) async fn h_releases(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    headers: HeaderMap,
) -> Response {
    let may = s.may_read(&headers, &f).await;
    said(may.map(|()| s.app.releases_json(&f)))
}
