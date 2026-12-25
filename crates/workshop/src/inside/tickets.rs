//! A ticket's page and the stream of its parts. Both are one person's view,
//! so they want somebody signed in, also where the repository is public.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;

use super::{Inside, said};
use crate::web::Asker;

pub(super) async fn h_ticket(
    State(s): State<Arc<Inside>>,
    Path((f, n)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let person = match s.reader(&headers, &f).await {
        Ok(person) => person,
        Err(refused) => return *refused,
    };
    said(Ok(s.app.ticket_for(&f, &n, Ok(Asker { person })).await))
}

/// The parts as they are now, and each again when it changed. They have no
/// id: a stream opened again begins with the whole view.
pub(super) async fn h_events(
    State(s): State<Arc<Inside>>,
    Path((f, n)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let person = s.reader(&headers, &f).await;
    let of = |person| Arc::clone(&s.app).ticket_events(&f, &n, Ok(Asker { person }));
    let stream = said(person.map(of));
    s.held(stream, headers, &f)
}
