//! What the Interface's program asks the workshop: its reads, over a local
//! socket that systemd makes and hands over (tehas-app/tehas-interface,
//! `docs/plans/2026-12-15-interface-program.md`, 2.1 to 2.4).
//!
//! The program is another process and another user of the same container. Only
//! that user is answered ([`peer`]); there is no token and no port. An answer
//! is a page model of the Interface's, filled by [`crate::ui`], or the JSON
//! and the events a page's script reads, of `web.rs`. Every refusal of its own is the one error
//! shape; what the server under it refuses before a call is asked, as a path
//! that is no text, is not. The socket is internal: both sides come of one
//! release, and nothing outside it may lean on these paths.
//!
//! What writes is a person's presses ([`presses`]), the public addresses that
//! are passed on ([`public`]), and a person's sign-in and sign-out
//! ([`people`]). A call of an annex's framed view goes to that annex, which may write ([`relay`]).
//! The code for an annex's page is kept in memory alone ([`frame`]).
//! The chat's stream has its window here while it is held, and a ticket is read
//! from the code host when what is kept of it is old. A sign-in whose token the
//! code host takes no more, or whose time is over, ends with the call that
//! finds it out. A call that is for a person, or of one factory's repository,
//! asks first who may read it ([`who`]), and one of every factory is answered
//! with what its person may read ([`board`]).
//!
//! The agent has a socket of its own beside it, for the queue alone
//! ([`mill`]), and the annexes and the senders a port ([`door`]).

mod annexes;
mod board;
mod chat;
mod connections;
mod door;
mod frame;
mod handed;
mod held;
mod live;
mod mill;
mod paced;
mod peer;
mod people;
mod plans;
mod presses;
mod public;
mod relay;
mod tickets;
mod who;

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::response::Response;
use axum::routing::{any, delete, get, post};
use serde::Serialize;

pub use door::{DESCRIPTORS, serve_annexes, serve_annexes_for};
pub use handed::{
    ANNEX_SOCKET, AnnexSocket, HandedSockets, MillSocket, NOT_HANDED, PROGRAM_SOCKET, PROGRAM_USER,
    ProgramSocket, mill_socket, mill_sockets, sockets_to_serve,
};
pub use mill::{mill_path, mill_queue, serve_mill};
pub use who::{Handles, handles_of};

use workshop_sync::Failure;

use crate::ui::hello::{Proxied, Proxy, Word};
use crate::ui::{self, hello};
use crate::web::{App, as_problem, host_name};

/// The version of these calls. The program stops on another than its own.
const API: u32 = 2;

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

/// The answer of the program's calls to `req`, of the person of `handle` and of
/// one window, without a socket.
#[cfg(test)]
pub(crate) async fn asked(
    app: &Arc<App>,
    handle: &str,
    mut req: axum::extract::Request,
) -> Response {
    let of = [(who::PERSON, handle), (who::VIEWER, "window-1")];
    for (name, value) in of {
        let value = HeaderValue::from_str(value).expect("it reads");
        req.headers_mut().insert(name, value);
    }
    let state = Arc::new(Inside {
        app: Arc::clone(app),
        listen: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        handles: handles_of(app.people()),
    });
    let answer = tower_service::Service::call(&mut router(state), req).await;
    answer.unwrap_or_else(|never| match never {})
}

fn router(state: Arc<Inside>) -> Router {
    Router::new()
        .route("/v1/hello", get(h_hello))
        .route("/v1/status", get(board::of(board::status)))
        .route("/v1/usage", get(board::of(board::usage)))
        .route("/v1/live", get(live::h_live))
        .route("/v1/known", get(board::of(board::known)))
        .route("/v1/activity", get(board::of(board::activity)))
        .route("/v1/line", get(board::of(board::line)))
        .route("/v1/annexes", get(board::of(annexes::answered)))
        .route("/v1/public/{*rest}", any(public::h_public))
        .route("/v1/relay/", any(relay::h_relay))
        .route("/v1/relay/{*rest}", any(relay::h_relay))
        .route("/v1/people", delete(people::h_sign_out))
        .route("/v1/people/link", post(people::h_link))
        .route("/v1/people/exchange", post(people::h_exchange))
        .route("/v1/people/reads/{f}", get(people::h_reads))
        .route("/v1/factories", get(board::h_factories))
        .route("/v1/people/frame", post(frame::h_frame))
        .route(
            "/v1/f/{f}/milestones",
            get(plans::h_milestones).post(presses::h_milestones),
        )
        .route("/v1/f/{f}/releases", get(plans::h_releases))
        .route("/v1/f/{f}/held", get(held::h_held))
        .route("/v1/f/{f}/ticket/{n}", get(tickets::h_ticket))
        .route("/v1/f/{f}/ticket/{n}/events", get(tickets::h_events))
        .route("/v1/f/{f}/ticket/{n}/act", post(presses::h_act))
        .route("/v1/f/{f}/say", post(presses::h_say))
        .route("/v1/f/{f}/control", post(presses::h_control))
        .route("/v1/f/{f}/lines", get(chat::h_lines))
        .route("/v1/f/{f}/events", get(chat::h_events))
        .route("/v1/f/{f}/queue", get(chat::h_queue).post(presses::h_move))
        .route("/v1/f/{f}/waits", get(chat::h_waits).post(presses::h_wait))
        .fallback(no_such_call)
        .method_not_allowed_fallback(no_such_method)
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

/// The kind of a path or a method that these calls do not have. No other
/// refusal has it, so a thing that is not there reads otherwise.
const NO_SUCH_CALL: &str = "no-such-call";

async fn no_such_call(uri: Uri) -> Response {
    // The bare `/` of a people's site, which is no call but an address.
    if uri.path() == public::HEAD_ALONE {
        return nothing().await;
    }
    let title = "There is no such call.";
    site::problem(StatusCode::NOT_FOUND, NO_SUCH_CALL, title).map(Body::new)
}

/// A path that is one of these calls, asked with a method it has not. The
/// router says in `Allow` which it has.
async fn no_such_method() -> Response {
    let title = "This call has no such method.";
    site::problem(StatusCode::METHOD_NOT_ALLOWED, NO_SUCH_CALL, title).map(Body::new)
}

/// What the agent's socket says of a path that is not its own, and a call that
/// is passed on of an address that is not public.
async fn nothing() -> Response {
    refuse(StatusCode::NOT_FOUND, "There is no such call.")
}

/// A read the workshop has not made yet. The program draws the panel as one
/// it has nothing for.
fn unread(what: &str) -> Response {
    let title = format!("{what} has not been read yet.");
    let status = StatusCode::SERVICE_UNAVAILABLE;
    site::problem(status, ui::NOT_READ_YET, &title).map(Body::new)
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
        proxy: s.app.behind_whom().map_or(Proxied::Unnamed, named),
    })
}

/// The people's proxy as the program is told of it, by the address and the word
/// the workshop itself knows it by, so the two never go by another one. An
/// address that is no machine's of its own is not named, since a caller in the
/// container could have it.
fn named((ip, word): (Ipv4Addr, &redact::Secret)) -> Proxied {
    if ip.is_loopback() || ip.is_unspecified() {
        return Proxied::Unnamed;
    }
    match Word::new(word.expose()) {
        Some(word) => Proxied::By(Proxy {
            address: IpAddr::V4(ip),
            word,
        }),
        None => Proxied::Odd,
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::ViewListAnnexes;
    use workshop_sync::Store;

    /// The program is told of the proxy the workshop itself believes, and of
    /// none where a caller in the container could have the address too.
    #[test]
    fn the_program_goes_by_the_workshop_s_own_proxy() {
        let word = redact::Secret::new("5ecre7");
        let bridge = Ipv4Addr::new(192, 0, 2, 1);
        assert_eq!(
            named((bridge, &word)),
            Proxied::Odd,
            "no word of industry's"
        );
        let word = redact::Secret::new("5ec2e7");
        let told = named((bridge, &word));
        let told = told.proxy().expect("the proxy");
        assert_eq!(told.address, IpAddr::V4(bridge));
        assert_eq!(told.word.expose(), "5ec2e7");
        for none in [
            Ipv4Addr::LOCALHOST,
            Ipv4Addr::new(127, 0, 0, 9),
            Ipv4Addr::UNSPECIFIED,
        ] {
            assert_eq!(named((none, &word)), Proxied::Unnamed, "{none}");
        }
    }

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
