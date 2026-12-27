//! `ANY /v1/public/<path>`: a call of a public address of the workshop, as
//! the program got it on a people's site and passes it on (the design's 2.4
//! endpoint 32, and 2.5). Which addresses these are, and their answer, is
//! said in one place for both sockets ([`App::passed_on`]).

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::header::{COOKIE, HOST};
use axum::http::uri::PathAndQuery;
use axum::http::{Extensions, HeaderMap, Uri};
use axum::response::Response;

use settings::bridge::{CALLER_HEADER, CALLER_WORD};

use super::{Inside, is_a_site, nothing};
#[cfg(doc)]
use crate::web::App;

/// What the call's own path begins with. The rest is the public address.
const HEAD: &str = "/v1/public";
/// The same with the shortest address, which the router's `{*rest}` is not.
pub(super) const HEAD_ALONE: &str = "/v1/public/";

pub(super) async fn h_public(State(s): State<Arc<Inside>>, req: Request) -> Response {
    let (mut parts, body) = req.into_parts();
    // The site is its whole name, as `hello` gives it.
    let host = parts.headers.get(HOST).and_then(|h| h.to_str().ok());
    if !host.is_some_and(|h| is_a_site(&s.app, h)) {
        return nothing().await;
    }
    let path = parts.uri.path_and_query().map_or("", PathAndQuery::as_str);
    let path = path.strip_prefix(HEAD).unwrap_or_default();
    let Ok(path) = path.parse::<PathAndQuery>() else {
        return nothing().await;
    };
    parts.uri = Uri::from(path);
    not_for_these(&mut parts.headers);
    // What this socket's own table wrote down of the call is not the
    // people's address's to read.
    parts.extensions = Extensions::new();
    let answer = Arc::clone(&s.app).passed_on(Request::from_parts(parts, body));
    match answer.await {
        Some(answer) => answer,
        None => nothing().await,
    }
}

/// Takes off what none of the addresses passed on may read, nor those of the
/// port for the annexes and the senders ([`super::door`]). A cookie that comes
/// here is of a session of the program's, so nobody is signed in by this way.
/// What the people's proxy says of a request is for whoever answers people, for
/// the count: here nobody believes it, and it goes no further.
pub(super) fn not_for_these(headers: &mut HeaderMap) {
    for name in [COOKIE.as_str(), CALLER_HEADER, CALLER_WORD] {
        headers.remove(name);
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, SocketAddr};

    use axum::Router;
    use axum::http::HeaderValue;
    use workshop_sync::Store;

    use super::*;
    use crate::inside::{AnnexSocket, Handles, ProgramSocket, serve_annexes_for, serve_program};
    use crate::web::App;

    /// However often each was written.
    #[test]
    fn what_the_proxy_says_ends_at_the_socket() {
        let mut headers = HeaderMap::new();
        for name in ["cookie", CALLER_HEADER, CALLER_WORD, "x-other"] {
            headers.append(name, HeaderValue::from_static("5ecre7"));
            headers.append(name, HeaderValue::from_static("203.0.113.7"));
        }
        not_for_these(&mut headers);
        assert_eq!(headers.len(), 2, "{headers:?}");
        assert!(headers.contains_key("x-other"));
    }

    /// The names of the headers `with` which `ask` reaches what answers it,
    /// over a real connection.
    async fn behind_the_socket<S>(mut stream: S, ask: &str, host: &str, with: &str) -> Vec<String>
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let ask = format!("{ask} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\n{with}\r\n");
        stream.write_all(ask.as_bytes()).await.unwrap();
        let mut said = String::new();
        let all = stream.read_to_string(&mut said);
        let all = tokio::time::timeout(std::time::Duration::from_secs(10), all).await;
        all.expect("it stays open").unwrap();
        let (head, names) = said.split_once("\r\n\r\n").unwrap();
        assert!(head.starts_with("HTTP/1.1 200 "), "{said}");
        names.split(' ').map(str::to_owned).collect()
    }

    /// A session that hears nothing.
    struct Still;

    impl workshop_sessions::Sink for Still {
        fn input(&self, _: workshop_sessions::Input) {}
    }

    /// What the people's proxy says of a request ends at the program's socket
    /// and at the port for the annexes and the senders, with the cookie: nothing
    /// behind them has it, whoever wrote it there.
    #[tokio::test]
    async fn what_the_proxy_says_reaches_nothing_behind_either_socket() {
        let dir = testing::TestDir::new("inside-headers");
        let store = Arc::new(Store::open(&dir.path().join("chat.db")).unwrap());
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let tab: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
        let app = App::new(store, notify, vec![("acme-web".to_owned(), tab)]);
        let origin = "http://industry.example.org".to_owned();
        let auth = workshop_auth::Auth::new(workshop_auth::Sites { origin })
            .with_factories(["acme-web".to_owned()])
            .with_host_sites(true);
        app.sign_in_with(Arc::new(auth));
        app.behind(Ipv4Addr::LOCALHOST, redact::Secret::new("5ec2e7"));
        let names = |headers: HeaderMap| async move {
            let names: Vec<&str> = headers.keys().map(|k| k.as_str()).collect();
            names.join(" ")
        };
        app.seen_behind_the_sockets(Router::new().fallback(names));

        let with = format!(
            "cookie: a=b\r\n{CALLER_HEADER}: 203.0.113.7\r\n{CALLER_WORD}: 5ec2e7\r\nx-other: 1\r\n"
        );
        let uid = nix::unistd::getuid().as_raw();
        let at = dir.path().join("ui.sock");
        let listener = std::os::unix::net::UnixListener::bind(&at).unwrap();
        let socket = ProgramSocket { listener, uid };
        let listen = SocketAddr::from((Ipv4Addr::LOCALHOST, 8490));
        let handles: Handles = Arc::new(|_: &str| None);
        tokio::spawn(serve_program(Arc::clone(&app), socket, listen, handles));
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = port.local_addr().unwrap();
        let socket = AnnexSocket { listener: port };
        tokio::spawn(serve_annexes_for(app, socket, 1024, |_| true));

        let stream = tokio::net::UnixStream::connect(&at).await.unwrap();
        let ask = "GET /v1/public/host/bridge.json";
        let passed = behind_the_socket(stream, ask, "acme-web.example.org", &with).await;
        let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let ask = "GET /annex/obeya/serves";
        let keyed = behind_the_socket(stream, ask, "industry.example.org", &with).await;
        for names in [passed, keyed] {
            assert_eq!(names, ["host", "connection", "x-other"]);
        }
    }
}
