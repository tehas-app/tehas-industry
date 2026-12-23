//! `POST /v1/people/frame`: a one-use code for the page of an annex, which the
//! program shows in a frame, for the person the call names (the design's 2.4
//! endpoint 29). The annex trades it at its own door for a session of that
//! sign-in ([`crate::people`]).

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::header::CACHE_CONTROL;
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use http_body_util::{BodyExt, LengthLimitError, Limited};
use interface_model::people::{FrameAsk, FrameCode, Secret};

use super::who::{handle, sign_in};
use super::{Inside, answer, refuse, signed_out};
use crate::people::Moment;
use crate::web::{App, NoFrame};

/// The longest body. The program sends no longer one.
const ASK_MAX: usize = 8 << 10;
/// How long the body may take. The program waits ten seconds for the answer.
const ASK_WAIT: Duration = Duration::from_secs(5);

pub(super) async fn h_frame(State(s): State<Arc<Inside>>, req: Request) -> Response {
    frame(&s.app, req).await.unwrap_or_else(|refused| *refused)
}

/// The handle comes first: without a good one nothing of the body is read.
/// Nothing is waited for once the body is here, so a call that is given up
/// before that leaves no code.
async fn frame(app: &App, req: Request) -> Result<Response, Box<Response>> {
    let (parts, body) = req.into_parts();
    let handle = handle(&parts.headers)?.ok_or_else(sign_in)?;
    let people = app.people();
    if people.person(handle, Moment::now()).is_none() {
        return Err(Box::new(signed_out()));
    }
    let no = |status, title| Box::new(refuse(status, title));
    let body = Limited::new(body, ASK_MAX).collect();
    let body = match tokio::time::timeout(ASK_WAIT, body).await {
        Ok(Ok(body)) => body.to_bytes(),
        Ok(Err(e)) if e.is::<LengthLimitError>() => {
            return Err(no(StatusCode::PAYLOAD_TOO_LARGE, "The call is too long."));
        }
        Ok(Err(_)) => return Err(no(StatusCode::BAD_REQUEST, UNREAD)),
        Err(_) => return Err(no(StatusCode::REQUEST_TIMEOUT, "The call took too long.")),
    };
    // What does not read is not told: it may be a secret.
    let ask: FrameAsk =
        serde_json::from_slice(&body).map_err(|_| no(StatusCode::BAD_REQUEST, UNREAD))?;
    let code = app.frame_code(handle, &ask.origin, ask.challenge.expose());
    let code = code.map_err(|why| match why {
        NoFrame::NoDoor => no(
            StatusCode::NOT_FOUND,
            "There is nothing to sign in to here.",
        ),
        NoFrame::Origin => no(
            StatusCode::BAD_REQUEST,
            "This page may not ask for a sign-in.",
        ),
        NoFrame::Challenge => no(
            StatusCode::BAD_REQUEST,
            "The sign-in of this page does not read. Open it again.",
        ),
        NoFrame::SignedOut => Box::new(signed_out()),
        NoFrame::NoWord => no(
            StatusCode::SERVICE_UNAVAILABLE,
            "The sign-in could not go on. Try again.",
        ),
    })?;
    let code = Secret::new(code.expose());
    let mut r = answer(&FrameCode { code });
    r.headers_mut()
        .insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(r)
}

const UNREAD: &str = "The call does not read.";
