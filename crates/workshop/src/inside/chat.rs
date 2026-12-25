//! The chat of a factory: its lines, its queue, what waits for a
//! person, and the stream that keeps a window in step. It holds what people
//! wrote, so it wants somebody signed in, also where the repository is public.

use std::sync::Arc;

use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;

use super::who::VIEWER;
use super::{Inside, said};

/// The lines after `?after=`, or from the first, as at the people's address.
pub(super) async fn h_lines(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let query = query.unwrap_or_default();
    let may = s.reader(&headers, &f).await;
    said(may.map(|_| s.app.lines(&f, &query, "after")))
}

pub(super) async fn h_queue(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    headers: HeaderMap,
) -> Response {
    let may = s.reader(&headers, &f).await;
    said(may.map(|_| s.app.queue_answer(&f)))
}

pub(super) async fn h_waits(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    headers: HeaderMap,
) -> Response {
    let may = s.reader(&headers, &f).await;
    said(may.map(|_| s.app.waits_answer(&f)))
}

/// The stream of a window, which is here for as long as it is open. It goes
/// on after `last-event-id`, else after `?after=`, else with the last
/// `?tail=` lines, else with the next line. A call that names two windows
/// names none.
pub(super) async fn h_events(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let query = query.unwrap_or_default();
    let person = s.reader(&headers, &f).await;
    let stream = said(person.map(|person| {
        let one = headers.get_all(VIEWER).iter().count() == 1;
        let viewer = headers.get(VIEWER).filter(|_| one);
        let viewer = viewer.and_then(|v| v.to_str().ok());
        Arc::clone(&s.app).events(&f, (viewer, Some(&person)), &query, &headers, None)
    }));
    s.held(stream, headers, &f)
}
