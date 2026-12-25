//! What the Interface's program asks the workshop: its reads, over a local
//! socket that systemd makes and hands over (tehas-app/tehas-interface,
//! `docs/plans/2026-12-15-interface-program.md`, 2.1 to 2.4).
//!
//! The program is another process and another user of the same container. Only
//! that user is answered ([`peer`]); there is no token and no port. An answer
//! is a page model of the Interface's, filled by [`crate::ui`], or the JSON
//! and the events a page's script reads, from the function that answers them
//! on the people's address. Every refusal of its own is the one error
//! shape; what the server under it refuses before a call is asked, as a path
//! that is no text, is not. The socket is internal: both sides come of one
//! release, and nothing outside it may lean on these paths.
//!
//! What writes is a person's presses ([`presses`]), the public addresses that
//! are passed on ([`public`]), and a person's sign-in and sign-out
//! ([`people`]): the first two do what they do at the people's address. The
//! code for an annex's page is kept in memory alone ([`frame`]).
//! The chat's stream has its window here while it is held, and a ticket is read
//! from the code host when what is kept of it is old. A sign-in whose token the
//! code host takes no more, or whose time is over, ends with the call that
//! finds it out. A call that is for a person, or of one factory's repository,
//! asks first who may read it ([`who`]).
//!
//! The agent has a socket of its own beside it, for the queue alone
//! ([`mill`]).

mod annexes;
mod chat;
mod frame;
mod handed;
mod live;
mod mill;
mod peer;
mod people;
mod plans;
mod presses;
mod public;
mod tickets;
mod who;

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::Response;
use axum::routing::{any, delete, get, post};
use serde::Serialize;

pub use handed::{
    AGENT_USER, HandedSockets, MILL_SOCKET, MillSocket, PROGRAM_SOCKET, PROGRAM_USER,
    ProgramSocket, ServedBy, sockets_to_serve,
};
pub use mill::{MILL_PATH, mill_queue, serve_mill};
pub use who::{Handles, handles_of};

use workshop_sync::Failure;

use crate::ui::usage::Panel;
use crate::ui::{self, hello};
use crate::web::{App, Readable, as_problem, host_name, lock};

/// The version of these calls. The program stops on another than its own.
const API: u32 = 1;

struct Inside {
    app: Arc<App>,
    /// `[workshop] listen`: the people's address, which the program binds.
    listen: SocketAddr,
    handles: Handles,
}

/// Answers the program on `socket` for ever, for the people of `handles`.
pub async fn serve_program(
    app: Arc<App>,
    socket: ProgramSocket,
    listen: SocketAddr,
    handles: Handles,
) -> io::Result<()> {
    let listener = peer::Vetted::new(socket.listener, socket.uid, "the program's socket")?;
    let state = Arc::new(Inside {
        app,
        listen,
        handles,
    });
    axum::serve(listener, router(state)).await
}

fn router(state: Arc<Inside>) -> Router {
    Router::new()
        .route("/v1/hello", get(h_hello))
        .route("/v1/status", get(h_status))
        .route("/v1/usage", get(h_usage))
        .route("/v1/live", get(live::h_live))
        .route("/v1/known", get(h_known))
        .route("/v1/activity", get(h_activity))
        .route("/v1/line", get(h_line))
        .route("/v1/annexes", get(annexes::h_annexes))
        .route("/v1/public/{*rest}", any(public::h_public))
        .route("/v1/people", delete(people::h_sign_out))
        .route("/v1/people/link", post(people::h_link))
        .route("/v1/people/exchange", post(people::h_exchange))
        .route("/v1/people/reads/{f}", get(people::h_reads))
        .route("/v1/factories", get(chat::h_factories))
        .route("/v1/people/frame", post(frame::h_frame))
        .route(
            "/v1/f/{f}/milestones",
            get(plans::h_milestones).post(presses::h_milestones),
        )
        .route("/v1/f/{f}/releases", get(plans::h_releases))
        .route("/v1/f/{f}/ticket/{n}", get(tickets::h_ticket))
        .route("/v1/f/{f}/ticket/{n}/events", get(tickets::h_events))
        .route("/v1/f/{f}/ticket/{n}/act", post(presses::h_act))
        .route("/v1/f/{f}/say", post(presses::h_say))
        .route("/v1/f/{f}/control", post(presses::h_control))
        .route("/v1/f/{f}/lines", get(chat::h_lines))
        .route("/v1/f/{f}/events", get(chat::h_events))
        .route("/v1/f/{f}/queue", get(chat::h_queue).post(presses::h_move))
        .route("/v1/f/{f}/waits", get(chat::h_waits).post(presses::h_wait))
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

/// The answer of a call that asked who it is for: the people's own, whose
/// plain 404 is a problem here as on their call paths.
fn said(answer: Result<Response, Box<Response>>) -> Response {
    as_problem(answer.unwrap_or_else(|refused| *refused))
}

/// A handle that names nobody, or nobody any more: the program ends that
/// sign-in's sessions.
fn signed_out() -> Response {
    let title = "Your sign-in has ended. Sign in again.";
    site::problem(StatusCode::UNAUTHORIZED, "signed-out", title).map(Body::new)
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

/// The header that says the last try of a read failed, of which kind that is
/// and when it was ([`ui::failure`]), and never the error's text.
const READ_FAILED: &str = "x-industry-read-failed";

/// The answer of a read the workshop repeats on its own clock: `last`, the
/// last that went well, with the seconds since in `Age`, or that there is
/// none yet; and with either, that the last try failed. Where there is no good
/// read and no failure either, it was not tried yet.
fn reading(what: &str, last: Option<(Response, i64)>, failed: Option<Failure>) -> Response {
    let mut r = match last {
        Some((mut r, age)) => {
            r.headers_mut().insert(header::AGE, HeaderValue::from(age));
            r
        }
        None => {
            let title = format!("There is no good read of {what} yet.");
            let status = StatusCode::SERVICE_UNAVAILABLE;
            site::problem(status, ui::NOT_READ_YET, &title).map(Body::new)
        }
    };
    if let Some(f) = failed {
        let said = HeaderValue::try_from(ui::failure(f).header());
        // An empty object still says that it failed.
        let said = said.unwrap_or(HeaderValue::from_static("{}"));
        r.headers_mut().insert(READ_FAILED, said);
    }
    r
}

/// The start: the versions, where people come in, the factories and the code
/// host. Without a sign-in there is no landing site to name, which only a
/// test's server lacks.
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
        milestones: s.app.milestone_factories(),
        adapter: ui::code_host(),
        proxies: Vec::new(),
    })
}

/// `origin` as a browser writes it, and its host's name alone. A browser
/// leaves out the port that is the scheme's own, and the program refuses an
/// origin that has it.
fn as_browser(origin: &str) -> Option<(String, String)> {
    let uri = origin.parse::<Uri>().ok()?;
    let (scheme, host) = (uri.scheme_str()?, uri.host()?.to_ascii_lowercase());
    let own = if scheme == "https" { 443 } else { 80 };
    let port = match uri.port_u16() {
        Some(port) if port != own => format!(":{port}"),
        _ => String::new(),
    };
    Some((format!("{scheme}://{host}{port}"), host))
}

/// Whether `host`, a `Host` header, is the whole name of a site `hello` names.
/// The port is left out, as the program does.
fn is_a_site(app: &App, host: &str) -> bool {
    let Some(landing) = app.landing_site() else {
        return false;
    };
    let factories: Vec<String> = app.board().tabs.keys().cloned().collect();
    let name = host_name(host);
    let sites = origins(app, &landing, &factories);
    sites.iter().any(|o| o.host.eq_ignore_ascii_case(name))
}

/// Every site of the people's address: its host's name and its whole origin.
/// A factory of `[workshop]` has two: its host site, and its dashboard's,
/// `<factory>.<domain>`, of which only the host bridge comes here.
fn origins(app: &App, landing: &str, factories: &[String]) -> Vec<hello::Origin> {
    use hello::OriginSite::{AnnexView, Chat, Factory, Host, Landing};
    let mut sites = vec![(Some(landing.to_owned()), Landing), (app.chat_site(), Chat)];
    for factory in factories {
        let auth = app.auth.get();
        let host = auth.and_then(|a| a.host_site(factory));
        let own = auth.and_then(|a| a.factory_site(factory));
        let factory = factory.clone();
        sites.push((
            host,
            Host {
                factory: factory.clone(),
            },
        ));
        sites.push((own, Factory { factory }));
    }
    for annex in app.view_annexes.get().into_iter().flat_map(|(on, _)| on) {
        let site = app.view_site(annex);
        let annex = annex.clone();
        sites.push((site, AnnexView { annex }));
    }
    sites
        .into_iter()
        .filter_map(|(origin, site)| {
            let (origin, host) = as_browser(&origin?)?;
            Some(hello::Origin { host, origin, site })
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
/// page may show of them is the program's to filter. Beside it goes the last
/// line of seconds, while it is new enough to draw, so that a page has its
/// graph before its stream begins.
async fn h_usage(State(s): State<Arc<Inside>>) -> Response {
    s.app.usage_view(&Readable::all(), |panel, kept| {
        let last = match panel {
            Panel::Read {
                usage, age, live, ..
            } => {
                let mut usage = usage.answer().clone();
                usage.first_error = None;
                let sent = ui::UsageSent {
                    answer: &usage,
                    live_line: *live,
                };
                Some((answer(&sent), *age))
            }
            Panel::Unread | Panel::Unavailable => None,
        };
        reading("the token use", last, kept.failed)
    })
}

async fn h_known(State(s): State<Arc<Inside>>) -> Response {
    let known = ui::known(&lock(&s.app.board().known));
    answer(&known)
}

/// What millwright did, of the last read that worked.
async fn h_activity(State(s): State<Arc<Inside>>) -> Response {
    let kept = lock(&s.app.board().activity).clone();
    let now = s.app.drawing_at();
    let age = kept.last.as_ref().map(|(_, at)| now.saturating_sub(*at));
    let acts = ui::activity(&kept).acts;
    let last = acts.zip(age).map(|(acts, age)| (answer(&acts), age.max(0)));
    reading("millwright's activity", last, kept.failed)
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

    /// An origin goes over as a browser writes it, whatever the settings'
    /// url has of the scheme's own port or of capitals.
    #[test]
    fn an_origin_has_no_port_of_its_schemes_own() {
        for (from, origin, host) in [
            (
                "https://a.example.org",
                "https://a.example.org",
                "a.example.org",
            ),
            (
                "https://a.example.org:443",
                "https://a.example.org",
                "a.example.org",
            ),
            ("http://A.example:80/", "http://a.example", "a.example"),
            ("http://a.example:443", "http://a.example:443", "a.example"),
            (
                "http://a.example:8490",
                "http://a.example:8490",
                "a.example",
            ),
        ] {
            let want = Some((origin.to_owned(), host.to_owned()));
            assert_eq!(as_browser(from), want, "{from}");
        }
        assert_eq!(as_browser("a.example"), None);
    }

    /// The names the program picks a site by, each with no scheme and no
    /// port, and beside it the whole origin; an annex's view site among
    /// them.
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
                "acme-web.example.org",
                &format!("{annex}-view.example.org"),
            ]
        );
        for o in &got {
            assert_eq!(o.origin, format!("http://{}:8080", o.host));
        }
        let factory = "acme-web".to_owned();
        assert_eq!(got[3].site, hello::OriginSite::Factory { factory });
        let annex = annex.to_owned();
        assert_eq!(got[4].site, hello::OriginSite::AnnexView { annex });
    }
}
