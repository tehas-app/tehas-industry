//! What a person presses on a page of the program's, `POST` alone (the
//! design's 2.4, endpoints 18 and 20 to 24). Each is done by the function
//! that does it at the people's address, and answered as there, but for an
//! ended sign-in, which ends the program's sessions too.
//!
//! A 4xx, or a 503 with a title, says that nothing was done: the program
//! tells the person so. Once a press may have written something it is
//! answered 502 or 504, whatever stopped it, and one that takes too long 504,
//! unless it was still waiting for its turn on its ticket, which is a 503.

use std::sync::Arc;

use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use bytes::Bytes;
use http_body_util::{BodyExt, LengthLimitError, Limited};
use tokio::time::Instant;

use super::who::VIEWER;
use super::{Inside, refuse, said, signed_out};
use crate::web::{Call, LOOK_FIRST, Pressed, is_viewer};

type S = State<Arc<Inside>>;

pub(super) async fn h_milestones(State(s): S, Path(f): Path<String>, req: Request) -> Response {
    pressed(s, f, Pressed::Milestone, req).await
}

pub(super) async fn h_act(
    State(s): S,
    Path((f, n)): Path<(String, String)>,
    req: Request,
) -> Response {
    pressed(s, f, Pressed::Ticket(n), req).await
}

pub(super) async fn h_say(State(s): S, Path(f): Path<String>, req: Request) -> Response {
    pressed(s, f, Pressed::Word, req).await
}

pub(super) async fn h_wait(State(s): S, Path(f): Path<String>, req: Request) -> Response {
    pressed(s, f, Pressed::Wait, req).await
}

pub(super) async fn h_move(State(s): S, Path(f): Path<String>, req: Request) -> Response {
    pressed(s, f, Pressed::Move, req).await
}

pub(super) async fn h_control(State(s): S, Path(f): Path<String>, req: Request) -> Response {
    pressed(s, f, Pressed::Control, req).await
}

async fn pressed(s: Arc<Inside>, f: String, what: Pressed, req: Request) -> Response {
    said(press(s, f, what, req).await)
}

/// The person is asked for before the body is read, with whether they may
/// read the repository, and again once it is here: a sign-in that ended
/// meanwhile presses nothing. From there the press runs to its end, whatever
/// becomes of the call and however long it takes, so what it wrote is kept
/// with it. Only one that waits for its turn behind another on its ticket
/// goes with its call ([`Call`]).
async fn press(
    s: Arc<Inside>,
    f: String,
    what: Pressed,
    req: Request,
) -> Result<Response, Box<Response>> {
    let until = Instant::now() + s.app.press_limit();
    let (parts, body) = req.into_parts();
    let person = s.person(&parts.headers)?;
    s.app.may_begin(&f, &what, &person).await.map_err(ended)?;
    s.app.may_press(&f, &what, &person)?;
    let viewer = match what.has_window() {
        true => window(&parts.headers)?,
        false => String::new(),
    };
    let until_whole = until.min(Instant::now() + what.body_time());
    let body = whole(body, what.body_max(), until_whole).await?;
    let call = Caller(Arc::default());
    let its = Arc::clone(&call.0);
    let mut done = tokio::spawn(async move {
        s.app.may_be_shown(&f, &what, &person, &body).await?;
        let person = s.person(&parts.headers)?;
        let app = Arc::clone(&s.app);
        app.press(&f, &what, person, &viewer, &body, &its).await
    });
    let in_time = match tokio::time::timeout_at(until, &mut done).await {
        Err(_) if call.0.ends() => Ok(done.await),
        ended => ended,
    };
    let done = match in_time {
        Ok(Ok(done)) => done.unwrap_or_else(|refused| *refused),
        Ok(Err(_)) => {
            // A panic's own words may hold the person's text.
            eprintln!("industry-workshop: a press from the program ended early");
            refuse(StatusCode::BAD_GATEWAY, LOOK_FIRST)
        }
        Err(_) => refuse(StatusCode::GATEWAY_TIMEOUT, LOOK_FIRST),
    };
    Ok(*ended(Box::new(done)))
}

/// `r` as it is, or, where the code host refused the token, the word that
/// ends the program's sessions.
fn ended(r: Box<Response>) -> Box<Response> {
    match r.status() {
        StatusCode::UNAUTHORIZED => Box::new(signed_out()),
        _ => r,
    }
}

/// Who called. Dropped with the call, which ends it for its press too.
struct Caller(Arc<Call>);

impl Drop for Caller {
    fn drop(&mut self) {
        self.0.ends();
    }
}

/// The one window a call names.
fn window(headers: &HeaderMap) -> Result<String, Box<Response>> {
    let mut windows = headers.get_all(VIEWER).iter();
    let one = match (windows.next(), windows.next()) {
        (Some(w), None) => w.to_str().ok().filter(|w| is_viewer(w)),
        _ => None,
    };
    let title = "The call names no window.";
    let one = one.map(str::to_owned);
    one.ok_or_else(|| Box::new(refuse(StatusCode::BAD_REQUEST, title)))
}

async fn whole(body: axum::body::Body, max: usize, until: Instant) -> Result<Bytes, Box<Response>> {
    let no = |status, title| Err(Box::new(refuse(status, title)));
    match tokio::time::timeout_at(until, Limited::new(body, max).collect()).await {
        Ok(Ok(body)) => Ok(body.to_bytes()),
        Ok(Err(e)) if e.is::<LengthLimitError>() => {
            no(StatusCode::PAYLOAD_TOO_LARGE, "The press is too long.")
        }
        Ok(Err(_)) => no(StatusCode::BAD_REQUEST, "The press does not read."),
        Err(_) => no(StatusCode::REQUEST_TIMEOUT, "The press took too long."),
    }
}
