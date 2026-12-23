//! The chat of a factory: the tabs, its lines, its queue, what waits for a
//! person, and the stream that keeps a window in step.

use std::sync::Arc;

use axum::extract::{Path, RawQuery, State};
use axum::http::HeaderMap;
use axum::response::Response;

use super::who::VIEWER;
use super::{Inside, said};

/// The tabs, each with what waits in it: for anybody signed in.
pub(super) async fn h_factories(State(s): State<Arc<Inside>>, headers: HeaderMap) -> Response {
    said(s.person(&headers).map(|_| s.app.factories()))
}

/// The lines after `?since=`, or from the first.
pub(super) async fn h_lines(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let query = query.unwrap_or_default();
    let may = s.may_read(&headers, &f).await;
    said(may.map(|()| s.app.lines(&f, &query, "since")))
}

pub(super) async fn h_queue(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    headers: HeaderMap,
) -> Response {
    let may = s.may_read(&headers, &f).await;
    said(may.map(|()| s.app.queue_answer(&f)))
}

pub(super) async fn h_waits(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    headers: HeaderMap,
) -> Response {
    let may = s.may_read(&headers, &f).await;
    said(may.map(|()| s.app.waits_answer(&f)))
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
    let may = s.may_read(&headers, &f).await;
    said(may.map(|()| {
        let one = headers.get_all(VIEWER).iter().count() == 1;
        let viewer = headers.get(VIEWER).filter(|_| one);
        let viewer = viewer.and_then(|v| v.to_str().ok());
        Arc::clone(&s.app).events(&f, viewer, &query, &headers)
    }))
}
