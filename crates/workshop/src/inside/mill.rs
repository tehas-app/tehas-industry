//! The agent's own way to the queue: for each factory a socket that systemd
//! makes and hands over, for the user of that factory's sessions alone (tehas-app/tehas-interface,
//! `docs/plans/2026-12-15-interface-program.md`, 2.1). The command
//! `industry-workshop queue` asks here, which millwright's skill calls.
//!
//! It reads that factory's queue and moves it as millwright, by the functions
//! the people's address has, and answers nothing else: another factory's queue
//! is as little there as one of a name that nobody has. Who asks is known by
//! the socket, so no header is read for it.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Request, State};
use axum::response::Response;
use axum::routing::get;

use super::{MillSocket, mill_socket, nothing, peer};
use crate::web::{App, nothing_here};

/// Where `factory`'s socket is, on the workshop's machine: beside the
/// program's, in a folder of root's, so nobody else can take it away or put
/// another there.
pub fn mill_path(factory: &str) -> PathBuf {
    PathBuf::from(format!("/run/industry/{}.sock", mill_socket(factory)))
}

/// The path of `factory`'s queue on its socket.
pub fn mill_queue(factory: &str) -> String {
    format!("/v1/f/{factory}/queue")
}

/// Answers the sessions of the one factory `socket` is for, for ever. Once this is called the people's
/// address takes nobody for millwright, also before it is first polled.
pub fn serve_mill(
    app: Arc<App>,
    socket: MillSocket,
) -> impl Future<Output = io::Result<()>> + Send {
    app.millwright_asks_apart();
    async move {
        let listener = peer::Vetted::new(socket.listener, socket.uid, "the queue's socket")?;
        axum::serve(listener, router(app, socket.name)).await
    }
}

fn router(app: Arc<App>, socket: String) -> Router {
    Router::new()
        .route(&mill_queue("{factory}"), get(h_queue).post(h_queue))
        .fallback(nothing)
        .method_not_allowed_fallback(nothing)
        .with_state((app, socket.into()))
}

async fn h_queue(
    State((app, socket)): State<(Arc<App>, Arc<str>)>,
    Path(factory): Path<String>,
    req: Request,
) -> Response {
    if mill_socket(&factory) != *socket {
        return nothing_here();
    }
    app.queue_as_millwright(&factory, req).await
}
