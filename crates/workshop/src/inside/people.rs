//! The calls about people (the design's 2.4 endpoints 25 to 28): whether
//! somebody may read a factory's repository. The program keeps no answer.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::response::Response;
use interface_model::people::{ReadsAnswer, ReadsWord};

use super::{Inside, answer, signed_out};
use crate::web::Reads;

/// Endpoint 27: whether the person of the call, or anybody for a call with
/// none, may read `f`'s repository. A handle that names nobody is refused
/// before the factory is looked at.
pub(super) async fn h_reads(
    State(s): State<Arc<Inside>>,
    Path(f): Path<String>,
    headers: HeaderMap,
) -> Response {
    let person = match s.asker(&headers) {
        Ok(person) => person,
        Err(refused) => return *refused,
    };
    let reads = match s.app.reads(person.as_ref(), &f, None).await {
        Reads::Yes => ReadsWord::Yes,
        Reads::No => ReadsWord::No,
        Reads::Unsure => ReadsWord::Unsure,
        Reads::SignedOut => return signed_out(),
    };
    answer(&ReadsAnswer { reads })
}
