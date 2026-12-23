//! What the Interface's program asks the workshop: its first calls, over a
//! local socket that systemd makes and hands over (tehas-app/tehas-interface,
//! `docs/plans/2026-12-15-interface-program.md`, 2.1 to 2.4).
//!
//! The program is another process and another user of the same container. Only
//! that user is answered ([`peer`]); there is no token and no port. Every
//! answer is a page model of the Interface's, filled by [`crate::ui`], and
//! every refusal is the one error shape. The socket is internal: both sides
//! come of one release, and nothing outside it may lean on these paths.
//!
//! Each call reads what the App keeps and changes nothing.

mod handed;
mod peer;

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::Response;
use axum::routing::get;
use serde::Serialize;

pub use handed::{PROGRAM_SOCKET, PROGRAM_USER, ProgramSocket, program_socket};

use crate::ui::{self, hello};
use crate::web::{App, SAY_BODY_MAX, lock};

/// The version of these calls. The program stops on another than its own.
const API: u32 = 1;

struct Inside {
    app: Arc<App>,
    /// `[workshop] listen`: the people's address, which the program binds.
    listen: SocketAddr,
}

/// Answers the program on `socket` for ever.
pub async fn serve_program(
    app: Arc<App>,
    socket: ProgramSocket,
    listen: SocketAddr,
) -> io::Result<()> {
    let listener = peer::Vetted::new(socket)?;
    axum::serve(listener, router(Arc::new(Inside { app, listen }))).await
}

fn router(state: Arc<Inside>) -> Router {
    Router::new()
        .route("/v1/hello", get(h_hello))
        .route("/v1/status", get(h_status))
        .route("/v1/usage", get(h_usage))
        .route("/v1/known", get(h_known))
        .route("/v1/activity", get(h_activity))
        .route("/v1/line", get(h_line))
        .fallback(nothing)
        .method_not_allowed_fallback(nothing)
        .with_state(state)
}

fn answer(v: &impl Serialize) -> Response {
    site::answer(StatusCode::OK, v).map(Body::new)
}

fn refuse(status: StatusCode, title: &str) -> Response {
    site::problem(status, site::kind_of(status), title).map(Body::new)
}

async fn nothing() -> Response {
    refuse(StatusCode::NOT_FOUND, "There is no such call.")
}

/// A read the workshop has not made yet. The program draws the panel as one
/// it has nothing for.
fn unread(what: &str) -> Response {
    let title = format!("{what} has not been read yet.");
    refuse(StatusCode::SERVICE_UNAVAILABLE, &title)
}

/// The start: the versions, where people come in, and what the program holds
/// a request to. Without a sign-in there is no landing site to name, which
/// only a test's server lacks.
async fn h_hello(State(s): State<Arc<Inside>>) -> Response {
    let Some(landing) = s.app.landing_site() else {
        return unread("The sign-in");
    };
    let factories: Vec<String> = s.app.board().tabs.keys().cloned().collect();
    answer(&hello::Hello {
        industry: env!("INDUSTRY_VERSION").to_owned(),
        interface: ui::INTERFACE_TAG.to_owned(),
        api: API,
        listen: s.listen.to_string(),
        origins: origins(&s.app, &landing, &factories),
        factories,
        limits: hello::Limits {
            say_body_max: SAY_BODY_MAX as u64,
        },
    })
}

/// Every site of the people's address by its host name. A factory's own site,
/// `<factory>.<domain>`, which holds the host bridge alone, is not among them:
/// the model has no such site yet.
fn origins(app: &App, landing: &str, factories: &[String]) -> Vec<hello::Origin> {
    use hello::OriginSite::{AnnexView, Chat, Host, Landing};
    let mut sites = vec![(Some(landing.to_owned()), Landing), (app.chat_site(), Chat)];
    for factory in factories {
        let site = app.auth.get().and_then(|a| a.host_site(factory));
        let factory = factory.clone();
        sites.push((site, Host { factory }));
    }
    for annex in app.view_annexes.get().into_iter().flat_map(|(on, _)| on) {
        let label = format!("{annex}{}", settings::view::annex::VIEW_LABEL);
        let annex = annex.clone();
        let site = settings::dashboard_origin(landing, &label);
        sites.push((site, AnnexView { annex }));
    }
    sites
        .into_iter()
        .filter_map(|(origin, site)| {
            let host = origin?.parse::<Uri>().ok()?.host()?.to_owned();
            Some(hello::Origin { host, site })
        })
        .collect()
}

/// The status as the pages read it, from the loop's last.
async fn h_status(State(s): State<Arc<Inside>>) -> Response {
    let Some(status) = s.app.board().status() else {
        return unread("The status");
    };
    match ui::status(&status) {
        Ok(v) => answer(&v),
        Err(e) => {
            eprintln!("industry-workshop: {e}");
            refuse(
                StatusCode::INTERNAL_SERVER_ERROR,
                "The status does not read.",
            )
        }
    }
}

/// The gate's last answer of the token use, without `first_error`: its text
/// can come from any line of the records, and no page draws it. The rows of
/// each person are in it, as the panel is worked out from them, so what a
/// page may show of them is the program's to filter.
async fn h_usage(State(s): State<Arc<Inside>>) -> Response {
    let Some(usage) = s.app.drawn.usage() else {
        return unread("The token use");
    };
    let mut usage = usage.answer().clone();
    usage.first_error = None;
    answer(&usage)
}

async fn h_known(State(s): State<Arc<Inside>>) -> Response {
    let known = ui::known(&lock(&s.app.board().known));
    answer(&known)
}

/// What millwright did, of the last read that worked.
async fn h_activity(State(s): State<Arc<Inside>>) -> Response {
    let kept = ui::activity(&lock(&s.app.board().activity));
    match kept.acts {
        Some(acts) => answer(&acts),
        None => unread("Millwright's activity"),
    }
}

/// The line's table, worked out now from the status's records.
async fn h_line(State(s): State<Arc<Inside>>) -> Response {
    match s.app.board().status() {
        Some(status) => answer(&ui::line_rows(&status, s.app.drawing_at())),
        None => unread("The status"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::ViewListAnnexes;
    use workshop_sync::Store;

    /// The names the program picks a site by, each with no scheme and no
    /// port, an annex's view site among them.
    #[test]
    fn every_site_is_named_by_its_host() {
        let dir = testing::TestDir::new("inside-origins");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let app = App::new(store, notify, Vec::new());
        let annex = settings::view::annex::NAME;
        let origin = "http://industry.example.org:8080".to_owned();
        let auth = workshop_auth::Auth::new(workshop_auth::Sites { origin })
            .with_factories(["acme-web".to_owned()])
            .with_host_sites(true);
        app.sign_in_with(Arc::new(auth));
        app.view_list_annexes(ViewListAnnexes::serving(&[(annex, "v1.0.0")]));
        let landing = app.landing_site().unwrap();
        let got = origins(&app, &landing, &["acme-web".to_owned()]);
        let hosts: Vec<&str> = got.iter().map(|o| o.host.as_str()).collect();
        assert_eq!(
            hosts,
            [
                "industry.example.org",
                "chat.example.org",
                "acme-web-host.example.org",
                &format!("{annex}-view.example.org"),
            ]
        );
        let annex = annex.to_owned();
        assert_eq!(got[3].site, hello::OriginSite::AnnexView { annex });
    }
}
