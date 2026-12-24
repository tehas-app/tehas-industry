//! The laws of a listener's limits, on loopback with small limits and a
//! paused clock: a wait takes no time, and a time that is over is over
//! exactly then.

use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use hyper::body::{Body, Frame, Incoming};
use hyper::{Request, Response};
use net::{Limits, PERIOD, REFUSAL_TIME, REFUSALS_MOST, refusal, serve};
use testing::standing;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket, TcpStream};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};

/// Not the constant, nor what the server under it would take by itself.
const HEAD: Duration = Duration::from_secs(20);
/// The same of the time between two requests.
const IDLE: Duration = Duration::from_secs(100);
const SECOND: Duration = Duration::from_secs(1);
/// Longer than any wait of the listener.
const LONG: Duration = Duration::from_secs(3600);
const FIRST: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 1);
const OTHER: Ipv4Addr = Ipv4Addr::new(127, 0, 0, 2);

/// A body whose pieces a test sends.
struct Pieces(mpsc::UnboundedReceiver<Bytes>);

impl Body for Pieces {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        self.0.poll_recv(cx).map(|p| p.map(|p| Ok(Frame::data(p))))
    }
}

/// More than every buffer on the way of an answer.
const BIG: usize = 16 << 20;

/// A listener of `/` (answered whole), `/stream` (its pieces sent by the
/// returned sender's holder), `/big` (the same, with [`BIG`] bytes sent
/// already) and `/panic`.
async fn listener(
    all: usize,
    each: Option<usize>,
) -> (
    SocketAddr,
    mpsc::UnboundedReceiver<mpsc::UnboundedSender<Bytes>>,
) {
    let socket = TcpListener::bind((FIRST, 0)).await.unwrap();
    let at = socket.local_addr().unwrap();
    let limits = Limits {
        name: "test",
        all,
        each,
        head: HEAD,
        idle: IDLE,
        refusal: refusal("text/plain", "full"),
    };
    let (streams, opened) = mpsc::unbounded_channel();
    tokio::spawn(serve(socket, limits, move |_| {
        let streams = streams.clone();
        hyper::service::service_fn(move |req: Request<Incoming>| {
            let (tx, rx) = mpsc::unbounded_channel();
            match req.uri().path() {
                "/panic" => panic!("asked for"),
                "/stream" => streams.send(tx).unwrap(),
                "/big" => {
                    tx.send(Bytes::from(vec![b'x'; BIG])).unwrap();
                    streams.send(tx).unwrap();
                }
                _ => tx.send(Bytes::from_static(b"served")).unwrap(),
            }
            async move { Ok::<_, Infallible>(Response::new(Pieces(rx))) }
        })
    }));
    (at, opened)
}

async fn from(ip: Ipv4Addr, to: SocketAddr) -> TcpStream {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind(SocketAddr::new(IpAddr::V4(ip), 0)).unwrap();
    socket.connect(to).await.unwrap()
}

async fn ask(s: &mut TcpStream, path: &str) {
    let head = format!("GET {path} HTTP/1.1\r\nhost: test\r\n\r\n");
    s.write_all(head.as_bytes()).await.unwrap();
}

/// What `s` reads until `end` is in it, or until the other side closes,
/// which is under way already: the clock stands.
async fn read_to(s: &mut TcpStream, end: &str) -> String {
    let (mut got, mut buf) = (String::new(), [0; 1024]);
    while !got.contains(end) {
        let read = standing(timeout(LONG, s.read(&mut buf))).await;
        match read.expect("an end") {
            Ok(0) | Err(_) => break,
            Ok(n) => got.push_str(&String::from_utf8_lossy(&buf[..n])),
        }
    }
    got
}

/// Whether a new caller at `ip` is served.
async fn served(ip: Ipv4Addr, at: SocketAddr) -> bool {
    let mut s = from(ip, at).await;
    ask(&mut s, "/").await;
    let got = read_to(&mut s, "served").await;
    assert!(
        got.contains("served") || *got == *refusal("text/plain", "full"),
        "{got:?}"
    );
    got.contains("served")
}

/// Whether a caller is served within a second: the listener sees the end of
/// a connection in a turn of its own.
async fn served_soon(ip: Ipv4Addr, at: SocketAddr) -> bool {
    for _ in 0..100 {
        if served(ip, at).await {
            return true;
        }
        sleep(SECOND / 100).await;
    }
    false
}

/// `s` stays open until just before `time` and is closed by it.
async fn closes_at(s: &mut TcpStream, time: Duration) {
    let mut buf = [0; 64];
    let early = timeout(time - SECOND, s.read(&mut buf)).await;
    assert!(early.is_err(), "before its time: {early:?}");
    sleep(2 * SECOND).await;
    is_closed(s).await;
}

/// `s` is closed, or about to be, at the time the clock shows.
async fn is_closed(s: &mut TcpStream) {
    let mut rest = Vec::new();
    let end = standing(timeout(SECOND, s.read_to_end(&mut rest))).await;
    assert!(end.is_ok(), "open past its time");
}

/// The callers are taken in their order, so the time of those before runs
/// once a later one has its answer.
async fn all_taken(at: SocketAddr) {
    assert!(served(OTHER, at).await);
}

#[tokio::test(start_paused = true)]
async fn a_head_has_its_time_on_the_first_request() {
    let (at, _o) = listener(4, None).await;
    let mut s = from(FIRST, at).await;
    s.write_all(b"GET / HTTP/1.1\r\nhost: test\r\n")
        .await
        .unwrap();
    all_taken(at).await;
    closes_at(&mut s, HEAD).await;
}

/// The time is the whole head's: a caller that sends a little now and then
/// gets no more of it.
#[tokio::test(start_paused = true)]
async fn a_head_that_comes_in_pieces_has_the_same_time() {
    let (at, _o) = listener(4, None).await;
    let mut s = from(FIRST, at).await;
    s.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
    all_taken(at).await;
    for _ in 0..19 {
        sleep(SECOND).await;
        s.write_all(b"a: b\r\n").await.unwrap();
    }
    sleep(2 * SECOND).await;
    is_closed(&mut s).await;
}

/// A client that keeps its connections for less than the time between two
/// requests has each request served on them, one that may not be sent twice
/// too.
#[tokio::test(start_paused = true)]
async fn a_connection_kept_open_takes_its_next_request_long_after_the_last() {
    let (at, _o) = listener(4, None).await;
    let mut s = from(FIRST, at).await;
    for _ in 0..3 {
        s.write_all(b"POST / HTTP/1.1\r\nhost: test\r\ncontent-length: 2\r\n\r\n{}")
            .await
            .unwrap();
        assert!(read_to(&mut s, "0\r\n\r\n").await.contains("served"));
        // Its time begins anew with each answer.
        assert!(IDLE - SECOND > 4 * HEAD);
        sleep(IDLE - SECOND).await;
    }
    ask(&mut s, "/").await;
    assert!(read_to(&mut s, "0\r\n\r\n").await.contains("served"));
    // With no other request it is closed.
    closes_at(&mut s, IDLE).await;
}

/// The head of a later request has no time of its own beside that one.
#[tokio::test(start_paused = true)]
async fn a_later_head_that_does_not_end_is_closed_at_the_idle_time() {
    let (at, _o) = listener(4, None).await;
    let mut s = from(FIRST, at).await;
    ask(&mut s, "/").await;
    assert!(read_to(&mut s, "0\r\n\r\n").await.contains("served"));
    s.write_all(b"GET / HTTP/1.1\r\n").await.unwrap();
    closes_at(&mut s, IDLE).await;
}

#[tokio::test(start_paused = true)]
async fn an_answer_under_way_has_no_time() {
    let (at, mut opened) = listener(4, None).await;
    let mut s = from(FIRST, at).await;
    ask(&mut s, "/stream").await;
    let pieces = opened.recv().await.unwrap();
    for n in 0..5 {
        sleep(20 * HEAD).await;
        pieces.send(Bytes::from(format!("piece {n}"))).unwrap();
        let got = read_to(&mut s, &format!("piece {n}")).await;
        assert!(got.contains(&format!("piece {n}")), "{got:?}");
    }
    drop(pieces);
    assert!(read_to(&mut s, "0\r\n\r\n").await.ends_with("0\r\n\r\n"));
    // And the connection serves its next request.
    ask(&mut s, "/").await;
    assert!(read_to(&mut s, "served").await.contains("served"));
}

#[tokio::test(start_paused = true)]
async fn past_the_most_a_caller_reads_a_503_and_a_free_place_is_taken_again() {
    let (at, mut opened) = listener(2, None).await;
    let mut held = Vec::new();
    for _ in 0..2 {
        let mut s = from(FIRST, at).await;
        ask(&mut s, "/stream").await;
        held.push((opened.recv().await.unwrap(), s));
    }
    assert!(!served(FIRST, at).await);
    assert!(!served(OTHER, at).await, "the listener's most is for all");
    // The streams that were there go on.
    for (pieces, s) in &mut held {
        pieces.send(Bytes::from_static(b"still here")).unwrap();
        assert!(read_to(s, "still here").await.contains("still here"));
    }
    held.pop();
    assert!(served_soon(FIRST, at).await);
}

#[tokio::test(start_paused = true)]
async fn an_address_at_its_most_leaves_the_others_served() {
    let (at, mut opened) = listener(4, Some(2)).await;
    let mut held = Vec::new();
    for _ in 0..2 {
        let mut s = from(FIRST, at).await;
        ask(&mut s, "/stream").await;
        held.push((opened.recv().await.unwrap(), s));
    }
    assert!(!served(FIRST, at).await);
    assert!(served(OTHER, at).await);
    held.clear();
    assert!(served_soon(FIRST, at).await);
}

#[tokio::test(start_paused = true)]
async fn each_way_a_connection_ends_frees_its_place() {
    let (at, mut opened) = listener(1, Some(1)).await;
    // The service panics.
    let mut s = from(FIRST, at).await;
    ask(&mut s, "/panic").await;
    assert_eq!(read_to(&mut s, "served").await, "");
    assert!(served_soon(FIRST, at).await, "a panic");
    // The caller goes in the middle of an answer.
    let mut s = from(FIRST, at).await;
    ask(&mut s, "/stream").await;
    let pieces = opened.recv().await.unwrap();
    drop(s);
    assert!(served_soon(FIRST, at).await, "a caller that went");
    drop(pieces);
    // The head's time is over.
    let s = from(FIRST, at).await;
    assert!(!served(FIRST, at).await);
    sleep(HEAD).await;
    assert!(served_soon(FIRST, at).await, "a head out of time");
    drop(s);
    // What is sent is no request.
    let mut s = from(FIRST, at).await;
    s.write_all(b"\0\0\0\0\r\n\r\n").await.unwrap();
    read_to(&mut s, "nothing ends it").await;
    assert!(served_soon(FIRST, at).await, "no request");
}

/// A refusal is short and few are under way at once: a caller past those is
/// closed with no answer, and their time over, one is answered again.
#[tokio::test(start_paused = true)]
async fn refusals_have_a_number_and_a_time_of_their_own() {
    let (at, mut opened) = listener(1, None).await;
    let mut held = from(FIRST, at).await;
    ask(&mut held, "/stream").await;
    let _pieces = opened.recv().await.unwrap();
    let mut silent = Vec::new();
    for _ in 0..REFUSALS_MOST {
        silent.push(from(FIRST, at).await);
    }
    let mut next = from(FIRST, at).await;
    // Closed at once: no time passes in it.
    assert_eq!(read_to(&mut next, "nothing ends it").await, "");
    sleep(2 * REFUSAL_TIME).await;
    for s in &mut silent {
        is_closed(s).await;
    }
    assert!(!served(FIRST, at).await, "a refusal is answered again");
}

/// A caller that asks for more than the buffers hold and reads none of it is
/// ended after a period in which it took none, and its place is free. In the
/// first one its own system may still take some.
#[tokio::test(start_paused = true)]
async fn an_answer_nobody_reads_frees_its_place() {
    let (at, mut opened) = listener(1, None).await;
    let mut s = from(FIRST, at).await;
    ask(&mut s, "/big").await;
    let _pieces = opened.recv().await.unwrap();
    sleep(PERIOD - SECOND).await;
    assert!(!served(FIRST, at).await, "before its time");
    sleep(PERIOD + SECOND).await;
    assert!(served_soon(FIRST, at).await, "past its time");
}

/// A direct reader of 4 KB a second has its whole answer, of any length.
#[tokio::test(start_paused = true)]
async fn a_slow_reader_has_its_whole_answer() {
    let (at, mut opened) = listener(1, None).await;
    let mut s = from(FIRST, at).await;
    ask(&mut s, "/big").await;
    drop(opened.recv().await.unwrap());
    let (mut read, mut buf) = (0, [0; 4096]);
    loop {
        sleep(SECOND).await;
        let n = s.read(&mut buf).await.expect("it was ended");
        assert!(n > 0, "ended after {read} bytes");
        read += n;
        if buf[..n].ends_with(b"0\r\n\r\n") {
            break;
        }
    }
    assert!(read > BIG, "{read}");
}
