//! The port for the annexes and the senders: a third socket that systemd makes
//! and hands over, asked over the network of the workshop's container
//! ([`settings::bridge::ANNEXES_PORT`]).
//!
//! It answers what a program asks with a key of its own, an annex's door and
//! the senders' messages, as the people's address does
//! ([`App::keyed`]), and nothing else: there is no page, no sign-in and no
//! queue. It reads no cookie, and nobody is taken for millwright. Each answer
//! names the versions the door serves.
//!
//! A caller from the bridge's address is let in, as Caddy is, and root in the
//! container ([`lets_in`]). Any other is refused before a byte of it is read.
//! Other programs of the host come from the bridge's address too, so it is the
//! key that says who asks: a connection with no good key yet has none of the
//! places of those with one ([`super::connections`]).

use std::convert::Infallible;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::header::{CONNECTION, HOST, HeaderValue};
use axum::http::{Extensions, Request, StatusCode};
use axum::response::Response;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use settings::view::annex::APIS_HEADER;
use tokio::net::{TcpListener, TcpStream};

use super::connections::{Connection, Connections, Full, Most};
use super::paced::Paced;
use super::public::not_for_these;
use super::{AnnexSocket, is_a_site, nothing, peer, refuse};
use crate::web::{App, Asks, lock, says_served_apis, served_apis};

/// What the port gives a connection.
#[derive(Clone, Copy)]
struct Limits {
    /// How many are open at once.
    most: Most,
    /// How long the head of a request may take, and so how long a connection
    /// may wait for its first one or its next one.
    head: Duration,
    /// How long the next piece of a body may take.
    body: Duration,
}

/// How many descriptors the workshop is to have where it has this port, by
/// `LimitNOFILE=` of its drop-in interface.conf. With them a quarter is the
/// annexes'. The Interface's program has as many, by its own unit.
pub const DESCRIPTORS: usize = 4096;

/// The most connections the calls of the Interface's program take here. It rests
/// on the limits the program sets itself, not on its descriptors: 992 calls with
/// a place, 160 reads under way or kept, 512 questions of the bars, 192 of pages
/// and 257 of open streams. The 256 reads and 64 writes of framed views go on to
/// an annex, which takes one more for each.
pub const PROGRAMS_CALLS: usize = 992 + 160 + 512 + 192 + 257 + 256 + 64;

/// The limits of the port in a process of so many `descriptors`.
///
/// An annex like Obeya holds one event stream for each person and factory with
/// a page open, all under its one name, and asks its other calls beside them.
/// With [`DESCRIPTORS`] an annex has 512 connections, of which 384 may be
/// streams, so a call always finds one of the other 128. All the annexes have
/// 1024. The senders may have 16 calls open, which no annex can take, and one
/// sender 8 of them: another's message finds a place while it alone holds all
/// it can. Two together can hold all 16. With fewer descriptors the annexes'
/// numbers are smaller in proportion. The 32 with no good key yet
/// are enough for Caddy, which sends a call soon on most it opens.
///
/// Caddy closes a connection it does not use after two minutes, also one that
/// it never used. The limit of a head is longer, so that Caddy is the one to
/// close it and sends no call on one that is just being closed. It counts for
/// a caller from the bridge's address and for root; anybody else was refused
/// before it begins ([`lets_in`]).
const fn limits(descriptors: usize) -> Limits {
    let annexes = if descriptors < DESCRIPTORS {
        descriptors / 4
    } else {
        DESCRIPTORS / 4
    };
    Limits {
        most: Most {
            new: 32,
            one_annex: annexes / 2,
            streams: annexes / 2 / 4 * 3,
            annexes,
            one_sender: 8,
            senders: 16,
        },
        head: Duration::from_secs(150),
        body: Duration::from_secs(30),
    }
}

// Caddy's own two minutes. And the port, with one more that waits, and the
// program's calls leave an eighth for the rest of the workshop.
const _: () = {
    let limits = limits(DESCRIPTORS);
    assert!(limits.head.as_secs() > 120);
    assert!(limits.most.all() + 1 + PROGRAMS_CALLS <= DESCRIPTORS / 8 * 7);
};

/// How many files this process may have open, by the text of its
/// `/proc/self/limits`. What does not read is systemd's own 1024.
fn descriptors(limits: &str) -> usize {
    let line = limits
        .lines()
        .find_map(|l| l.strip_prefix("Max open files"));
    match line.and_then(|l| l.split_whitespace().next()) {
        Some("unlimited") => usize::MAX,
        soft => soft.and_then(|n| n.parse().ok()).unwrap_or(1024),
    }
}

/// What the log says at the start where there are fewer than
/// [`DESCRIPTORS`].
fn few(descriptors: usize) -> Option<String> {
    let most = limits(descriptors).most;
    (descriptors < DESCRIPTORS).then(|| {
        format!(
            "the workshop may open {descriptors} files, not {DESCRIPTORS} (LimitNOFILE= of its unit): one annex has {} connections, {} of them for event streams, and all annexes {}",
            most.one_annex, most.streams, most.annexes
        )
    })
}

/// How often the log says at the most that a share is taken.
const SAID_EVERY: Duration = Duration::from_secs(60);

/// Whether a call from `peer` is answered: from `bridge`, the address Caddy
/// and the host's other programs ask from, or from root in the container,
/// whose calls over loopback come from a port below 1024.
fn lets_in(peer: SocketAddr, bridge: Option<Ipv4Addr>) -> bool {
    let ip = peer.ip().to_canonical();
    if ip.is_loopback() {
        return peer.port() < 1024;
    }
    bridge.is_some_and(|bridge| ip == IpAddr::V4(bridge))
}

/// Answers the annexes and the senders on `socket` for ever, asked from
/// `bridge` or by root in the container.
pub async fn serve_annexes(
    app: Arc<App>,
    socket: AnnexSocket,
    bridge: Option<Ipv4Addr>,
) -> io::Result<()> {
    let descriptors =
        descriptors(&std::fs::read_to_string("/proc/self/limits").unwrap_or_default());
    if let Some(said) = few(descriptors) {
        eprintln!("industry-workshop: the annexes' port: {said}");
    }
    let lets_in = move |peer| lets_in(peer, bridge);
    serve_annexes_for(app, socket, descriptors, lets_in).await
}

/// [`serve_annexes`] for the peers `lets_in` says, in a process of so many
/// `descriptors`: a test has no address of a bridge and no port of root's to
/// ask from.
#[doc(hidden)]
pub async fn serve_annexes_for(
    app: Arc<App>,
    socket: AnnexSocket,
    descriptors: usize,
    lets_in: impl Fn(SocketAddr) -> bool,
) -> io::Result<()> {
    serve_within(app, socket, lets_in, limits(descriptors)).await
}

async fn serve_within(
    app: Arc<App>,
    socket: AnnexSocket,
    lets_in: impl Fn(SocketAddr) -> bool,
    limits: Limits,
) -> io::Result<()> {
    socket.listener.set_nonblocking(true)?;
    let listener = TcpListener::from_std(socket.listener)?;
    let connections = Connections::new(limits.most);
    let full = Arc::new(FullSaid::default());
    let stranger = unread(StatusCode::FORBIDDEN, "This address may not ask here.");
    let mut refused = Refused::default();
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(c) => c,
            // It does not listen, and never will.
            Err(e) if e.kind() == io::ErrorKind::InvalidInput => return Err(e),
            Err(e) => {
                eprintln!("industry-workshop: the annexes' port: accept: {e}");
                tokio::time::sleep(peer::PAUSE).await;
                continue;
            }
        };
        if !lets_in(peer) {
            let ip = peer.ip();
            if refused.is_said(ip, Instant::now()) {
                eprintln!("industry-workshop: the annexes' port: refused {ip}: it may not ask");
            }
            close_with(stream, &stranger);
            continue;
        }
        let connection = Arc::new(connections.enter().await);
        let (app, full) = (Arc::clone(&app), Arc::clone(&full));
        tokio::spawn(async move {
            let of = Arc::clone(&connection);
            let service = service_fn(move |req| {
                let (app, of, full) = (Arc::clone(&app), Arc::clone(&of), Arc::clone(&full));
                async move { Ok::<_, Infallible>(answer(app, &of, &full, limits.body, req).await) }
            });
            let serves = async move {
                // A caller that went away is not the server's error.
                let _ = http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(limits.head)
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            };
            // The socket is closed when this is over, and only then is the
            // place free.
            tokio::select! {
                biased;
                () = serves => {}
                () = connection.is_to_close() => {}
            }
        });
    }
}

/// The address the log named last as one that may not ask, and when.
#[derive(Default)]
struct Refused(Option<(IpAddr, Instant)>);

impl Refused {
    /// Whether the log says that `ip` was refused `now`: one that keeps asking
    /// is said once, and many of them at most one a second.
    fn is_said(&mut self, ip: IpAddr, now: Instant) -> bool {
        let is = |(was, at)| was != ip && now.duration_since(at) >= peer::PAUSE;
        let is_said = self.0.is_none_or(is);
        if is_said {
            self.0 = Some((ip, now));
        }
        is_said
    }
}

/// When the log said last that a share is taken.
#[derive(Default)]
struct FullSaid(Mutex<Option<Instant>>);

impl FullSaid {
    fn is_said(&self, now: Instant) -> bool {
        let mut last = lock(&self.0);
        let is_said = last.is_none_or(|at| now.duration_since(at) >= SAID_EVERY);
        if is_said {
            *last = Some(now);
        }
        is_said
    }
}

/// The answer of one call on `connection`, whose place is its caller's from
/// the first good key on. A sender's is closed after it.
async fn answer(
    app: Arc<App>,
    connection: &Connection,
    full: &FullSaid,
    body_within: Duration,
    req: Request<Incoming>,
) -> Response {
    let (mut parts, body) = req.into_parts();
    // The site is its whole name, as on the program's socket.
    let host = parts.headers.get(HOST).and_then(|h| h.to_str().ok());
    let known = host.is_some_and(|h| is_a_site(&app, h));
    // The proxy sends this port neither of its own two, and nobody here goes by
    // them. Another caller may write them.
    not_for_these(&mut parts.headers);
    parts.extensions = Extensions::new();
    let req = Request::from_parts(parts, Body::new(Paced::new(body, body_within)));
    let who = app.asks(&req).filter(|_| known);
    let from_sender = matches!(who, Some(Asks::Sender { .. }));
    if let Some((who, Err(why))) = who.map(|who| (who, connection.is_of(who))) {
        let (what, title) = match why {
            Full::Share => (
                "connections",
                "Too many of your calls are open here. Try again later.",
            ),
            Full::Streams => (
                "event streams",
                "Too many of your event streams are open here. Try again later.",
            ),
        };
        if full.is_said(Instant::now()) {
            let who = match who {
                Asks::Annex { name, .. } => format!("the annex {name}"),
                Asks::Sender { name } => format!("the sender {name}"),
            };
            eprintln!(
                "industry-workshop: the annexes' port: {who} asked with all the {what} open that are theirs"
            );
        }
        return says_served_apis(refuse(StatusCode::SERVICE_UNAVAILABLE, title));
    }
    let answer = match known {
        true => app.keyed(req).await,
        false => None,
    };
    let mut answer = says_served_apis(match answer {
        Some(answer) => answer,
        None => nothing().await,
    });
    // Its places are for open calls: one that rests, whoever opened it, would
    // keep the next call out.
    if from_sender {
        let close = HeaderValue::from_static("close");
        answer.headers_mut().insert(CONNECTION, close);
    }
    answer
}

/// The whole answer, as bytes, of a connection whose call is not read.
fn unread(status: StatusCode, title: &str) -> Vec<u8> {
    let problem = site::problem_body(status, site::kind_of(status), title, &());
    let body = serde_json::to_string(&problem).unwrap_or_default();
    format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/problem+json\r\n{APIS_HEADER}: {}\r\n\
         content-length: {}\r\nconnection: close\r\n\r\n{body}",
        served_apis(),
        body.len()
    )
    .into_bytes()
}

/// Says `answer` on `stream` and closes it. The stream is new, so the kernel
/// takes the few bytes at once and nothing waits here.
fn close_with(stream: TcpStream, answer: &[u8]) {
    use std::io::Write as _;
    if let Ok(mut stream) = stream.into_std() {
        let _ = stream.write_all(answer);
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    const BRIDGE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);

    #[test]
    fn the_bridge_and_root_over_loopback_are_let_in() {
        let of = |peer: &str| lets_in(peer.parse().unwrap(), Some(BRIDGE));
        for peer in [
            "192.0.2.1:811",
            "192.0.2.1:40000",
            "[::ffff:192.0.2.1]:40000",
            "127.0.0.1:1023",
            "127.0.0.1:600",
            "127.0.0.2:600",
            "[::1]:600",
            "[::ffff:127.0.0.1]:600",
        ] {
            assert!(of(peer), "{peer}");
        }
        for peer in [
            "127.0.0.1:1024",
            "127.0.0.1:40000",
            "[::1]:1024",
            "[::ffff:127.0.0.1]:40000",
            // Another machine on the bridge, also from a port of its root's.
            "192.0.2.2:600",
            "192.0.2.254:40000",
            "198.51.100.1:600",
            "[2001:db8::1]:600",
            "0.0.0.0:600",
        ] {
            assert!(!of(peer), "{peer}");
        }
        // With no bridge root alone is left, and one said to be on loopback
        // lets no more of loopback in.
        let at = |peer: &str, bridge| lets_in(peer.parse().unwrap(), bridge);
        assert!(at("127.0.0.1:600", None));
        assert!(!at("192.0.2.1:600", None));
        assert!(!at("127.0.0.1:40000", Some(Ipv4Addr::LOCALHOST)));
    }

    /// The port's own limits, with `new` places for those with no good key.
    const fn with_new(new: usize) -> Limits {
        Limits {
            most: Most {
                new,
                ..limits(DESCRIPTORS).most
            },
            ..limits(DESCRIPTORS)
        }
    }

    /// One that keeps asking is said once, and many at most one a second.
    #[test]
    fn the_log_says_a_stranger_once_and_many_of_them_one_a_second() {
        let ip = |n: u8| IpAddr::from([192, 0, 2, n]);
        let (from, mut refused) = (Instant::now(), Refused::default());
        let mut at = |n, ms| refused.is_said(ip(n), from + Duration::from_millis(ms));
        assert!(at(2, 0), "the first");
        assert!(!at(2, 10) && !at(2, 5_000), "the same again");
        assert!(at(3, 5_000), "another");
        assert!(!at(4, 5_999) && !at(2, 5_999), "within the second");
        assert!(at(4, 6_000));
    }

    /// That a share is taken is said once a minute.
    #[test]
    fn the_log_says_a_taken_share_once_a_minute() {
        let (from, full) = (Instant::now(), FullSaid::default());
        let at = |s| full.is_said(from + Duration::from_secs(s));
        assert!(at(0) && !at(1) && !at(59) && at(60) && !at(119) && at(120));
    }

    /// An App with no factory, asked on a port of its own.
    async fn port(
        lets_in: fn(SocketAddr) -> bool,
        limits: Limits,
    ) -> (testing::TestDir, SocketAddr) {
        let dir = testing::TestDir::new("inside-door");
        let store = workshop_sync::Store::open(&dir.path().join("chat.db")).unwrap();
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let app = App::new(Arc::new(store), notify, Vec::new());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let socket = AnnexSocket { listener };
        tokio::spawn(serve_within(app, socket, lets_in, limits));
        (dir, at)
    }

    /// All that comes on `stream` until its end, within ten seconds.
    async fn heard(stream: &mut TcpStream) -> String {
        let mut said = String::new();
        let all = stream.read_to_string(&mut said);
        let all = tokio::time::timeout(Duration::from_secs(10), all).await;
        all.expect("it stays open").unwrap();
        said
    }

    /// One call on a connection that stays open.
    async fn asked(stream: &mut TcpStream) -> String {
        let ask = b"GET / HTTP/1.1\r\nhost: x\r\n\r\n";
        stream.write_all(ask).await.unwrap();
        let mut said = vec![0; 4096];
        let some = stream.read(&mut said);
        let some = tokio::time::timeout(Duration::from_secs(10), some).await;
        let some = some.expect("no answer").unwrap();
        String::from_utf8(said[..some].to_vec()).unwrap()
    }

    fn is(said: &str, status: &str) {
        assert!(said.starts_with(&format!("HTTP/1.1 {status} ")), "{said}");
        let apis = format!("\r\n{APIS_HEADER}: {}\r\n", served_apis());
        assert!(said.contains(&apis), "{said}");
        let (head, body) = said.split_once("\r\n\r\n").unwrap();
        let length = format!("\r\ncontent-length: {}\r\n", body.len());
        assert!(format!("{head}\r\n").contains(&length), "{said}");
        let body: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["status"].to_string(), status);
    }

    /// A peer that is not let in is refused at once, having sent nothing: the
    /// limit for a head, two minutes and a half here, does not begin for it.
    /// It takes no place either: the only one is free after many of them.
    #[tokio::test]
    async fn a_stranger_is_refused_before_the_limit_begins_and_takes_no_place() {
        let (_dir, at) = port(|peer| lets_in(peer, Some(BRIDGE)), with_new(1)).await;
        for _ in 0..5 {
            let mut stream = TcpStream::connect(at).await.unwrap();
            is(&heard(&mut stream).await, "403");
        }

        static LET_IN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let set = |to| LET_IN.store(to, std::sync::atomic::Ordering::SeqCst);
        let rule = |_| LET_IN.load(std::sync::atomic::Ordering::SeqCst);
        let (_dir, at) = port(rule, with_new(1)).await;
        let mut strangers = Vec::new();
        for _ in 0..3 {
            let mut stream = TcpStream::connect(at).await.unwrap();
            let mut first = [0; 12];
            let said = stream.read_exact(&mut first);
            let said = tokio::time::timeout(Duration::from_secs(10), said).await;
            said.expect("no refusal").unwrap();
            assert_eq!(&first, b"HTTP/1.1 403");
            strangers.push(stream);
        }
        set(true);
        let mut stream = TcpStream::connect(at).await.unwrap();
        is(&asked(&mut stream).await, "404");
    }

    /// With no good key there is no more than a few of them: the oldest is
    /// closed, whether it asked or not, and each next one is answered.
    #[tokio::test]
    async fn the_oldest_with_no_good_key_is_closed_for_the_next() {
        let (_dir, at) = port(|_| true, with_new(2)).await;
        let mut one = TcpStream::connect(at).await.unwrap();
        is(&asked(&mut one).await, "404");
        let mut two = TcpStream::connect(at).await.unwrap();
        let mut three = TcpStream::connect(at).await.unwrap();
        is(&asked(&mut three).await, "404");
        assert_eq!(heard(&mut one).await, "");
        is(&asked(&mut two).await, "404");
        let mut open = Vec::new();
        for _ in 0..20 {
            let mut next = TcpStream::connect(at).await.unwrap();
            is(&asked(&mut next).await, "404");
            open.push(next);
        }
        assert_eq!(heard(&mut two).await, "");
        assert_eq!(heard(&mut three).await, "");
    }

    /// The shares by the descriptors: whole with 4096 and more, else smaller,
    /// which the log says.
    #[test]
    fn the_shares_go_by_the_descriptors() {
        let of = |descriptors| {
            let Most {
                one_annex,
                streams,
                annexes,
                one_sender,
                senders,
                new,
            } = limits(descriptors).most;
            [one_annex, streams, annexes, one_sender, senders, new]
        };
        for much in [4096, 524_288, usize::MAX] {
            assert_eq!(of(much), [512, 384, 1024, 8, 16, 32]);
            assert_eq!(few(much), None);
        }
        assert_eq!(of(4095), [511, 381, 1023, 8, 16, 32]);
        assert_eq!(of(1024), [128, 96, 256, 8, 16, 32]);
        let said = few(1024).unwrap();
        for part in [
            "1024 files, not 4096",
            "has 128 conn",
            "96 of",
            "annexes 256",
        ] {
            assert!(said.contains(part), "{said}");
        }
        assert!(few(4095).is_some());
    }

    /// The first of the two numbers holds, the one a process has.
    #[test]
    fn the_descriptors_are_read_from_the_kernels_text() {
        let text = |soft: &str| {
            format!(
                "Limit                     Soft Limit           Hard Limit           Units     \n\
                 Max processes             99                   99                   processes \n\
                 Max open files            {soft}                 524288               files     \n"
            )
        };
        assert_eq!(descriptors(&text("4096")), 4096);
        assert_eq!(descriptors(&text("unlimited")), usize::MAX);
        assert_eq!(descriptors(&text("?")), 1024);
        assert_eq!(descriptors(""), 1024);
        let own = std::fs::read_to_string("/proc/self/limits").unwrap();
        assert!(own.contains("\nMax open files "), "{own}");
    }

    /// The limit is of the whole head, however it comes, and of the wait for
    /// the next one. An answer in time has nothing to do with it.
    #[tokio::test]
    async fn a_head_that_does_not_come_in_time_ends_the_connection() {
        let short = Limits {
            head: Duration::from_millis(400),
            ..limits(DESCRIPTORS)
        };
        let (_dir, at) = port(|_| true, short).await;
        let from = Instant::now();
        let mut silent = TcpStream::connect(at).await.unwrap();
        assert_eq!(heard(&mut silent).await, "");
        assert!(from.elapsed() >= short.head, "{:?}", from.elapsed());

        let slow = TcpStream::connect(at).await.unwrap();
        let (mut hears, mut says) = slow.into_split();
        let drip = tokio::spawn(async move {
            says.write_all(b"GET / HTTP/1.1\r\nhost: x\r\nx-long: ")
                .await?;
            loop {
                says.write_all(b"a").await?;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            #[expect(unreachable_code)]
            Ok::<(), io::Error>(())
        });
        let end = tokio::time::timeout(Duration::from_secs(10), async {
            let mut said = Vec::new();
            let _ = hears.read_to_end(&mut said).await;
        });
        end.await.expect("a head for ever");
        drip.abort();

        let mut waits = TcpStream::connect(at).await.unwrap();
        is(&asked(&mut waits).await, "404");
        assert_eq!(heard(&mut waits).await, "");
    }

    /// A socket that does not listen is not waited on for ever.
    #[tokio::test]
    async fn a_socket_that_cannot_be_asked_ends_the_serving() {
        let dir = testing::TestDir::new("inside-door-none");
        let store = workshop_sync::Store::open(&dir.path().join("chat.db")).unwrap();
        let (notify, _) = tokio::sync::broadcast::channel(1);
        let app = App::new(Arc::new(store), notify, Vec::new());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        // The same socket, which listens no more once it is shut down.
        let same = std::os::fd::OwnedFd::from(listener.try_clone().unwrap());
        let same = std::net::TcpStream::from(same);
        same.shutdown(std::net::Shutdown::Both).unwrap();
        let served = serve_annexes(app, AnnexSocket { listener }, None);
        let served = tokio::time::timeout(Duration::from_secs(10), served).await;
        assert!(served.expect("it goes on").is_err());
    }
}
