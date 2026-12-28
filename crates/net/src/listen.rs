//! The limits of a program's HTTP/1.1 listener, one owner for the model
//! gateway, the workshop and the sessions' relay: how many connections are
//! open at once, in all and for one address, how long a caller has for a
//! request's head, and the pause after an accept that failed. Every number
//! is a constant here. The gateway's adapter listener keeps limits of its
//! own, since its callers are known by their certificates.
//!
//! Two times bound a connection with no request under way. A caller has
//! [`HEAD_TIME`] from the accept for the head of its first request. A
//! connection kept open after an answer has [`IDLE_TIME`] for its next one,
//! which is more than Caddy and hyper's client keep one idle: a connection
//! that has served a request is closed by them first, not under their next
//! request. One that never sent a request has the first time alone: a client
//! that dialled ahead and sends its first request just as that time ends can
//! have it fail. Neither time runs while a request is answered: a stream lasts
//! as long as it lasts, and one whose caller does not read is ended by
//! [`Unread`].

use std::collections::HashMap;
use std::error::Error;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use hyper::body::{Body, Incoming};
use hyper::server::conn::http1;
use hyper::service::{Service, service_fn};
use hyper::{Request, Response};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

use crate::unread::{Unread, small_send_buffer};

/// How long a caller has for the head of a connection's first request.
pub const HEAD_TIME: Duration = Duration::from_secs(30);
/// How long a connection kept open has from the end of an answer to the end
/// of the next request's head. Above the time a client keeps a connection
/// idle for its next request: 120 s for Caddy, 90 s for hyper's client.
pub const IDLE_TIME: Duration = Duration::from_secs(150);
/// The pause after an accept that failed, so a host with no descriptor left
/// is not asked again without end.
pub const PAUSE: Duration = Duration::from_millis(100);
/// The callers past a limit that are answered at once; the next is closed
/// with no answer.
pub const REFUSALS_MOST: usize = 8;
/// How long one of those is attended to, its answer included.
pub const REFUSAL_TIME: Duration = Duration::from_secs(1);
/// The log says a refusal, and a failed accept, at most once in this long.
pub const SAID_EVERY: Duration = Duration::from_secs(60);
/// The connections a listener takes when the process has too few
/// descriptors for its count, or does not show how many it has.
pub const CONNECTIONS_LEAST: usize = 16;
/// The descriptors one connection takes: its own, and those its request goes
/// on by to a model server or another program. They are two while the client
/// dials a server that has an IPv4 and an IPv6 address and whose first is
/// slow to answer.
const EACH_TAKES: usize = 3;

/// The most connections of the gateway's model listener, where the process
/// has the descriptors for them (its unit asks for them).
pub const MODEL_MOST: usize = 1536;
/// The most of them from one address: a factory's machine with all its
/// cycles (64 at most, by the settings, of four streams each, and half as
/// many again to spare), a service's container, or the host itself, through
/// whose proxy the people with a key come. None for no such limit.
pub const MODEL_EACH: Option<usize> = Some(384);
/// The most connections of the workshop's web server, where the process has
/// the descriptors for them (its unit asks for them). Its browsers come
/// through the host's one proxy, so it has no limit for each address.
pub const WORKSHOP_MOST: usize = 384;
/// The descriptors the workshop keeps for the rest of its work: its
/// sessions' pipes, its stores, its own calls and the files it reads.
pub const WORKSHOP_KEPT: usize = 256;
/// The most connections of the sessions' relay, whose callers are the
/// sessions of one container: under [`MODEL_EACH`], since the gateway sees
/// them all at one address.
pub const RELAY_MOST: usize = 64;
/// The descriptors the relay keeps for the rest of its work.
pub const RELAY_KEPT: usize = 64;

/// The sentence of what a caller past a limit reads.
pub const TOO_MANY: &str = "too many connections are open here";

/// The answer to a caller past a limit: a 503 with a body in the shape of
/// the listener's own refusals, written out once so that saying it costs
/// nothing.
pub fn refusal(content_type: &str, body: &str) -> Arc<str> {
    format!(
        "HTTP/1.1 503 Service Unavailable\r\ncontent-type: {content_type}\r\n\
         content-length: {}\r\nretry-after: 2\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .into()
}

/// The limits of one listener.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The listener, as the log names it.
    pub name: &'static str,
    /// The most connections open at once.
    pub all: usize,
    /// The most of them from one address, or None for no such limit.
    pub each: Option<usize>,
    /// How long a caller has for the head of its first request.
    pub head: Duration,
    /// How long it has for each later one, the time with none included.
    pub idle: Duration,
    /// What a caller past a limit reads, as [`refusal`] writes it.
    pub refusal: Arc<str>,
}

impl Limits {
    /// The limits of a listener that takes `most` connections where the
    /// process has the descriptors for them beside the `kept` it needs for
    /// the rest of its work, and fewer where it has not. Fewer than `most`
    /// is said, once, here.
    pub fn of(
        name: &'static str,
        most: usize,
        each: Option<usize>,
        kept: usize,
        refusal: Arc<str>,
    ) -> Limits {
        let has = descriptors();
        let all = room(has, most, kept);
        if let Some(line) = fewer(name, has, most, all) {
            eprintln!("{line}");
        }
        Limits {
            name,
            all,
            // However few there are, one address never takes them all.
            each: each.map(|each| each.min(all / 2)),
            head: HEAD_TIME,
            idle: IDLE_TIME,
            refusal,
        }
    }
}

/// The connections a listener takes in a process that may open `has`
/// descriptors.
fn room(has: Option<usize>, most: usize, kept: usize) -> usize {
    let left = has.map_or(0, |has| has.saturating_sub(kept) / EACH_TAKES);
    left.max(CONNECTIONS_LEAST).min(most)
}

/// The log's word on a listener that takes `all` connections and was written
/// for `most`, or None where it takes them all.
fn fewer(name: &str, has: Option<usize>, most: usize, all: usize) -> Option<String> {
    let has = has.map_or("an unknown number of".to_owned(), |n| n.to_string());
    (all < most).then(|| {
        format!("{name}: {has} descriptors, so at most {all} connections at once, not {most}")
    })
}

/// The descriptors this process may open, or None when it is not shown.
fn descriptors() -> Option<usize> {
    soft_limit(&std::fs::read_to_string("/proc/self/limits").ok()?)
}

/// The soft limit of open files in the text of `/proc/<pid>/limits`.
fn soft_limit(text: &str) -> Option<usize> {
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("Max open files"))?;
    match line.split_whitespace().next()? {
        "unlimited" => Some(usize::MAX),
        n => n.parse().ok(),
    }
}

/// The places of one listener, in all and for each address: the callers', or
/// those of what the connections go on to.
pub struct Places {
    all: usize,
    each: Option<usize>,
    open: Mutex<Open>,
}

/// The connections open now. The map holds the addresses with one open, and
/// no other, so it is never longer than the places.
#[derive(Default)]
struct Open {
    all: usize,
    of: HashMap<IpAddr, usize>,
}

/// One connection's place, given back when it is dropped, however the
/// connection ends.
pub struct Place {
    places: Arc<Places>,
    at: IpAddr,
}

impl Places {
    /// `all` places, and at most `each` of them for one address.
    pub fn new(all: usize, each: Option<usize>) -> Arc<Places> {
        Arc::new(Places {
            all,
            each,
            open: Mutex::default(),
        })
    }

    /// A place for the address `at`, or None when the listener's or the
    /// address's are taken.
    pub fn take(self: &Arc<Self>, at: IpAddr) -> Option<Place> {
        let at = at.to_canonical();
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let of = open.of.get(&at).copied().unwrap_or(0);
        if open.all >= self.all || self.each.is_some_and(|each| of >= each) {
            return None;
        }
        open.all += 1;
        open.of.insert(at, of + 1);
        Some(Place {
            places: Arc::clone(self),
            at,
        })
    }

    /// How many are taken now.
    pub fn open(&self) -> usize {
        let open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        open.all
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut open = self
            .places
            .open
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        open.all -= 1;
        if let Some(of) = open.of.get_mut(&self.at) {
            *of -= 1;
            if *of == 0 {
                open.of.remove(&self.at);
            }
        }
    }
}

/// How often one thing happened since the log last said it.
#[derive(Default)]
pub struct Seen {
    said: Option<Instant>,
    since: usize,
}

impl Seen {
    /// Count one more, and give the count when it is time to say it.
    pub fn one_more(&mut self) -> Option<usize> {
        self.since += 1;
        let now = Instant::now();
        if self.said.is_some_and(|at| now - at < SAID_EVERY) {
            return None;
        }
        self.said = Some(now);
        Some(std::mem::take(&mut self.since))
    }
}

/// Where connections come from: a socket, or a test's own accepts.
trait Accept: Send {
    fn next(&mut self) -> impl Future<Output = std::io::Result<(TcpStream, SocketAddr)>> + Send;
}

impl Accept for TcpListener {
    async fn next(&mut self) -> std::io::Result<(TcpStream, SocketAddr)> {
        self.accept().await
    }
}

/// Answers connections on `listener` for ever, within `limits`; `service`
/// makes the service of a caller's connection. A connection that broke is
/// the caller's matter, never an error here.
pub async fn serve<S, B>(listener: TcpListener, limits: Limits, service: impl Fn(SocketAddr) -> S)
where
    S: Service<Request<Incoming>, Response = Response<B>> + Send + 'static,
    S::Future: Send + 'static,
    S::Error: Into<Box<dyn Error + Send + Sync>>,
    B: Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn Error + Send + Sync>>,
{
    serve_from(listener, limits, service, |line| eprintln!("{line}")).await;
}

/// [`serve`], over any source of connections, with its log's lines to `say`.
async fn serve_from<S, B>(
    mut listener: impl Accept,
    limits: Limits,
    service: impl Fn(SocketAddr) -> S,
    say: impl Fn(String),
) where
    S: Service<Request<Incoming>, Response = Response<B>> + Send + 'static,
    S::Future: Send + 'static,
    S::Error: Into<Box<dyn Error + Send + Sync>>,
    B: Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn Error + Send + Sync>>,
{
    let Limits {
        name,
        all,
        each,
        head,
        idle,
        refusal,
    } = limits;
    let places = Places::new(all, each);
    let away = Arc::new(Semaphore::new(REFUSALS_MOST));
    let (mut refused, mut failed) = (Seen::default(), Seen::default());
    loop {
        let (stream, peer) = next_of(&mut listener, name, &mut failed, &say).await;
        let Some(place) = places.take(peer.ip()) else {
            if let Some(n) = refused.one_more() {
                say(format!(
                    "{name}: a connection from {} is past the limit, with {} of {all} open \
                     ({n} since the last line of this)",
                    peer.ip(),
                    places.open()
                ));
            }
            if let Ok(turn) = Arc::clone(&away).try_acquire_owned() {
                tokio::spawn(turn_away(stream, Arc::clone(&refusal), turn));
            }
            continue;
        };
        // Without it a slow reader is looked at more coarsely, and served.
        let _ = small_send_buffer(&stream);
        let service = service(peer);
        tokio::spawn(async move {
            // Dropped after the connection, in each way this task can end.
            let _place = place;
            let asked = AtomicBool::new(false);
            let called = &asked;
            let service = service_fn(move |req| {
                called.store(true, Ordering::Relaxed);
                service.call(req)
            });
            // The server under this has one time for every head, so the
            // first one's, which is shorter, is kept here.
            let mut connection = pin!(
                http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(idle)
                    .serve_connection(TokioIo::new(Unread::new(stream)), service)
            );
            let first = tokio::time::timeout(head, connection.as_mut()).await;
            if first.is_err() && asked.load(Ordering::Relaxed) {
                let _ = connection.await;
            }
        });
    }
}

/// The next connection on `listener`. An accept that failed is said to `say`,
/// as often as `failed` lets it, and has its pause ([`PAUSE`]).
pub async fn accepted(
    listener: &mut TcpListener,
    name: &str,
    failed: &mut Seen,
    say: impl Fn(String),
) -> (TcpStream, SocketAddr) {
    next_of(listener, name, failed, &say).await
}

/// [`accepted`], over any source of connections.
async fn next_of(
    listener: &mut impl Accept,
    name: &str,
    failed: &mut Seen,
    say: &impl Fn(String),
) -> (TcpStream, SocketAddr) {
    loop {
        match listener.next().await {
            Ok(c) => return c,
            // The caller was gone before the accept: nothing to wait for.
            Err(e) if caller_gone(e.kind()) => {}
            Err(e) => {
                if let Some(n) = failed.one_more() {
                    say(format!(
                        "{name}: accept: {e} ({n} since the last line of this)"
                    ));
                }
                tokio::time::sleep(PAUSE).await;
            }
        }
    }
}

fn caller_gone(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::ConnectionAborted | ErrorKind::ConnectionReset | ErrorKind::ConnectionRefused
    )
}

/// Says `refusal` to a caller past a limit, within [`REFUSAL_TIME`]. It is
/// said after the caller's first bytes, as an answer that comes before its
/// request is an error to some clients, and what else the caller sends is
/// read and dropped, as a close with bytes unread takes the answer back.
async fn turn_away(mut stream: TcpStream, refusal: Arc<str>, _turn: OwnedSemaphorePermit) {
    let _ = tokio::time::timeout(REFUSAL_TIME, async {
        let mut dropped = [0; 4096];
        if stream.read(&mut dropped).await? == 0 {
            return Ok(());
        }
        stream.write_all(refusal.as_bytes()).await?;
        stream.shutdown().await?;
        while stream.read(&mut dropped).await? > 0 {}
        std::io::Result::Ok(())
    })
    .await;
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    /// Accepts that fail, each with the next kind, for ever.
    struct Failing(Vec<ErrorKind>, Arc<AtomicUsize>);

    impl Accept for Failing {
        async fn next(&mut self) -> std::io::Result<(TcpStream, SocketAddr)> {
            let n = self.1.fetch_add(1, Ordering::Relaxed);
            if n > 5000 {
                // Far past the count: with no pause the clock would stand.
                std::future::pending::<()>().await;
            }
            Err(self.0[n % self.0.len()].into())
        }
    }

    /// The accepts asked for in `time`, and the lines of the log.
    async fn asked(kinds: &[ErrorKind], time: Duration) -> (usize, usize) {
        let count = Arc::new(AtomicUsize::new(0));
        let limits = Limits {
            name: "test",
            all: 1,
            each: None,
            head: HEAD_TIME,
            idle: IDLE_TIME,
            refusal: "".into(),
        };
        let service = |_| {
            hyper::service::service_fn(|_| async {
                Ok::<_, std::convert::Infallible>(Response::new(String::new()))
            })
        };
        let from = Failing(kinds.to_vec(), Arc::clone(&count));
        let lines = AtomicUsize::new(0);
        let run = serve_from(from, limits, service, |_| {
            lines.fetch_add(1, Ordering::Relaxed);
        });
        let _ = tokio::time::timeout(time, run).await;
        (count.load(Ordering::Relaxed), lines.into_inner())
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_accept_has_its_pause_and_a_caller_that_went_has_none() {
        let ten = Duration::from_secs(10);
        let (failed, _) = asked(&[ErrorKind::Other], ten).await;
        assert!((99..=101).contains(&failed), "{failed}");
        let both = [ErrorKind::ConnectionAborted, ErrorKind::Other];
        let (gone, _) = asked(&both, ten).await;
        assert!((198..=202).contains(&gone), "{gone}");
    }

    #[tokio::test(start_paused = true)]
    async fn accepts_that_go_on_failing_have_one_line_in_its_time() {
        let time = 2 * SAID_EVERY + SAID_EVERY / 2;
        let (failed, lines) = asked(&[ErrorKind::Other], time).await;
        assert!(failed > 1000, "{failed}");
        assert_eq!(lines, 3);
    }

    #[tokio::test(start_paused = true)]
    async fn the_log_says_a_thing_once_in_its_time_with_its_count() {
        let mut seen = Seen::default();
        assert_eq!(seen.one_more(), Some(1));
        for _ in 0..500 {
            assert_eq!(seen.one_more(), None);
        }
        tokio::time::advance(SAID_EVERY).await;
        assert_eq!(seen.one_more(), Some(501));
        assert_eq!(seen.one_more(), None);
    }

    #[test]
    fn the_connections_follow_the_descriptors_and_are_never_none() {
        assert_eq!(room(Some(1024), 1000, 424), 200);
        assert_eq!(room(Some(usize::MAX), 1000, 424), 1000);
        for few in [
            None,
            Some(0),
            Some(424),
            Some(424 + 3 * CONNECTIONS_LEAST - 1),
        ] {
            assert_eq!(room(few, 1000, 424), CONNECTIONS_LEAST, "{few:?}");
        }
        assert_eq!(
            room(Some(424 + 3 * CONNECTIONS_LEAST), 1000, 424),
            CONNECTIONS_LEAST
        );
    }

    #[test]
    fn a_listener_says_when_it_takes_fewer_than_its_most() {
        assert_eq!(fewer("test", Some(1536), 384, 384), None);
        assert_eq!(fewer("test", None, 10, 10), None);
        assert_eq!(
            fewer("test", Some(1024), 384, 383).unwrap(),
            "test: 1024 descriptors, so at most 383 connections at once, not 384"
        );
        assert_eq!(
            fewer("test", None, 384, 16).unwrap(),
            "test: an unknown number of descriptors, so at most 16 connections at once, not 384"
        );
    }

    /// What systemd gives a unit that names no number.
    const DEFAULT: usize = 1024;

    /// The descriptors a unit asks for.
    fn asked_by(unit: &str) -> usize {
        unit.lines()
            .find_map(|l| l.strip_prefix("LimitNOFILE="))
            .map_or(DEFAULT, |n| n.parse().expect("a number"))
    }

    /// Beside the connections of the workshop's most, what its unit asks for
    /// leaves three times what the workshop is taken to need. The relay has
    /// its most at the default.
    #[test]
    fn the_containers_units_have_the_descriptors_for_every_connection() {
        let has = asked_by(include_str!(
            "../../../deploy/workshop/industry-workshop.service"
        ));
        assert_eq!(room(Some(has), WORKSHOP_MOST, WORKSHOP_KEPT), WORKSHOP_MOST);
        let left = has - EACH_TAKES * WORKSHOP_MOST - REFUSALS_MOST;
        assert!(left >= 3 * WORKSHOP_KEPT, "{left}");
        let relay = asked_by(include_str!(
            "../../../deploy/workshop/industry-workshop-relay.service"
        ));
        assert_eq!(room(Some(relay), RELAY_MOST, RELAY_KEPT), RELAY_MOST);
    }

    #[test]
    fn one_address_never_has_all_the_places() {
        let each = |most, each| Limits::of("test", most, each, 0, "".into()).each;
        assert_eq!(each(10, Some(256)), Some(5));
        assert_eq!(each(10, Some(3)), Some(3));
        assert_eq!(each(10, None), None);
    }

    #[test]
    fn the_soft_limit_is_read_from_the_kernels_table() {
        let table = "Limit                     Soft Limit           Hard Limit           Units\n\
                     Max processes             7                    8                    processes\n\
                     Max open files            1024                 524288               files\n";
        assert_eq!(soft_limit(table), Some(1024));
        assert_eq!(
            soft_limit(&table.replace("1024", "unlimited")),
            Some(usize::MAX)
        );
        assert_eq!(soft_limit("Max processes 7 8 processes\n"), None);
        assert!(descriptors().is_some_and(|n| n > 0), "this process's own");
    }

    #[test]
    fn an_address_with_nothing_open_is_not_kept() {
        let places = Places::new(3, Some(2));
        let (a, b) = ("192.0.2.1".parse().unwrap(), "192.0.2.2".parse().unwrap());
        let first = places.take(a).unwrap();
        // The same address, as a socket for both families writes it.
        let second = places.take("::ffff:192.0.2.1".parse().unwrap()).unwrap();
        assert!(places.take(a).is_none(), "the address's own limit");
        let other = places.take(b).unwrap();
        assert!(places.take("192.0.2.3".parse().unwrap()).is_none(), "all");
        drop((first, second, other));
        assert_eq!(places.open(), 0);
        assert!(places.open.lock().unwrap().of.is_empty());
    }
}
