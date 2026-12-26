//! The gate's live lines, a stream for the whole industry or one factory, for
//! the person of the call. That of a factory with a public repository is for
//! anybody, as its page is. Nothing of its chat is in it.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;

use super::board::marked;
use super::{Inside, refuse, signed_out};
use crate::web::{Reads, To, UNSURE};

/// One event for each line, the last one first. They have no id: each line
/// is the whole of the last seconds, so there is nothing to catch up on.
/// Without a factory each has the rows the person may see that second, and
/// what they may read goes before the first and when it changes. The stream
/// ends with the sign-in, and one of a factory with the right to read it.
pub(super) async fn h_live(
    State(s): State<Arc<Inside>>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Response {
    let person = match s.asker(&headers) {
        Ok(person) => person,
        Err(refused) => return *refused,
    };
    // The person of the call as they are now; None once their sign-in is over.
    let again = {
        let s = Arc::clone(&s);
        let somebody = person.is_some();
        move || {
            let person = s.asker(&headers).ok()?;
            (person.is_some() == somebody).then_some(person)
        }
    };
    let factory = query.as_deref().and_then(|q| site::param(q, "factory"));
    let Some(f) = factory.map(str::to_owned) else {
        let first = match s.seen(person.as_ref()).await {
            Ok(seen) => seen,
            Err(refused) => return *refused,
        };
        let stream = Arc::clone(&s.app).live_seen(move |app| {
            let person = again()?;
            Some(app.seen_now(person.as_ref()))
        });
        return marked(stream, &first);
    };
    let not = |p| s.app.not_a_labeller(p, &f);
    if let Some(refused) = person.as_ref().and_then(not) {
        return refused;
    }
    match s.app.reads(person.as_ref(), &f, None).await {
        Reads::Yes => {}
        Reads::SignedOut => return signed_out(),
        Reads::Unsure | Reads::Shut => {
            if let Some(refused) = s.app.shut(person.as_ref(), &f).await {
                return refused;
            }
            let title = "Industry could not find out who may read this factory. Try again.";
            let status = StatusCode::SERVICE_UNAVAILABLE;
            return site::problem(status, UNSURE, title).map(Body::new);
        }
        Reads::No | Reads::NoFactory => {
            return refuse(StatusCode::NOT_FOUND, "There is no such factory.");
        }
    }
    let name = f.clone();
    let to = s.app.to_caller(person.as_ref(), &f).await;
    // It ends too when they are somebody here no more, or are from now on.
    Arc::clone(&s.app).live_lines(f, to, move |app| {
        again().is_some_and(|person| {
            let may = app.readable_now(person.as_ref());
            may.has(&name) && to == To::now(person.as_ref(), &may, &name)
        })
    })
}
