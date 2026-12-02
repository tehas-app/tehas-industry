//! The body limit: how far a request body is read, and the word said
//! when it is more than the gateway takes. The bound itself stays
//! [`proxy::BODY_MAX`](crate::proxy::BODY_MAX), the one number a caller
//! is answered with. Part of #2091, the limit as a layer before the
//! request path moves.

use bytes::Bytes;
use http_body_util::{BodyExt, Limited};

/// Read a request body as far as the gateway takes it: `Ok` whole, `Err`
/// the refusal word when it is past the bound or cut off.
pub(crate) async fn bounded(body: axum::body::Body) -> Result<Bytes, &'static str> {
    Limited::new(body, crate::proxy::BODY_MAX)
        .collect()
        .await
        .map(|b| b.to_bytes())
        .map_err(|_| "request too large or cut off")
}
