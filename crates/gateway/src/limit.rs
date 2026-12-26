//! The body limit: how far a request body is read, the word said when it
//! is more than the gateway takes, and the table's own layer that reads
//! it (#2091). The bound itself stays
//! [`proxy::BODY_MAX`](crate::proxy::BODY_MAX), the one number a caller
//! is answered with.

use axum::extract::Request as AxumRequest;
use axum::middleware::Next;
use axum::response::Response;
use bytes::Bytes;
use http_body_util::{BodyExt, Limited};
use hyper::StatusCode;

/// The whole body the layer read, carried to the handler in the request's
/// extensions.
#[derive(Clone)]
pub(crate) struct Bounded(pub(crate) Bytes);

/// The route's layer on the table (#2091): read the body as far as the
/// bound, answer the 413 here, and hand the whole bytes on. It sits past
/// the gate's refusals, so a call the gateway refuses for its shape, pool,
/// key or path never has its body read, and no oversized call is recorded
/// or relayed.
pub(crate) async fn layer(req: AxumRequest, next: Next) -> Response<axum::body::Body> {
    let (mut parts, body) = req.into_parts();
    let whole = match bounded(body).await {
        Ok(b) => b,
        Err(words) => return crate::proxy::refuse(StatusCode::PAYLOAD_TOO_LARGE, words),
    };
    parts.extensions.insert(Bounded(whole));
    next.run(AxumRequest::from_parts(parts, axum::body::Body::empty()))
        .await
}

/// Read a request body as far as the gateway takes it: `Ok` whole, `Err`
/// the refusal word when it is past the bound or cut off.
async fn bounded(body: axum::body::Body) -> Result<Bytes, &'static str> {
    Limited::new(body, crate::proxy::BODY_MAX)
        .collect()
        .await
        .map(|b| b.to_bytes())
        .map_err(|_| "request too large or cut off")
}
