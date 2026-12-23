//! The agent's own way to the queue: a second socket that systemd makes and
//! hands over, for the agent's user alone (tehas-app/tehas-interface,
//! `docs/plans/2026-12-15-interface-program.md`, 2.1). The command
//! `industry-workshop queue` asks here, which millwright's skill calls.
//!
//! It reads a factory's queue and moves it as millwright, by the functions
//! the people's address has, and answers nothing else. Who asks is known by
//! the socket, so no header is read for it.

use std::io;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Request, State};
use axum::response::Response;
use axum::routing::get;

use super::{MillSocket, nothing, peer};
use crate::web::App;

/// Where the socket is, on the workshop's machine: beside the program's, in
/// a folder of root's, so nobody else can take it away or put another there.
pub const MILL_PATH: &str = "/run/industry/mill.sock";

/// The path of `factory`'s queue on the socket.
pub fn mill_queue(factory: &str) -> String {
    format!("/v1/f/{factory}/queue")
}

/// Answers the agent on `socket` for ever. Once this is called the people's
/// address takes nobody for millwright, also before it is first polled.
pub fn serve_mill(
    app: Arc<App>,
    socket: MillSocket,
) -> impl Future<Output = io::Result<()>> + Send {
    app.millwright_asks_apart();
    async move {
        let listener = peer::Vetted::new(socket.listener, socket.uid, "the queue's socket")?;
        axum::serve(listener, router(app)).await
    }
}

fn router(app: Arc<App>) -> Router {
    Router::new()
        .route(&mill_queue("{factory}"), get(h_queue).post(h_queue))
        .fallback(nothing)
        .method_not_allowed_fallback(nothing)
        .with_state(app)
}

async fn h_queue(
    State(app): State<Arc<App>>,
    Path(factory): Path<String>,
    req: Request,
) -> Response {
    app.queue_as_millwright(&factory, req).await
}
