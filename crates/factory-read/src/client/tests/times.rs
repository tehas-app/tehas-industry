//! How long a read may take. The clock is paused and the connections are
//! pipes, so each time is the client's own to the second.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use rustls::ServerConfig;
use tokio::io::{AsyncReadExt, DuplexStream, duplex};
use tokio::time::Instant;

use super::server::{Seen, serve};
use super::*;

const SECOND: Duration = Duration::from_secs(1);

/// A factory at the other end of pipes.
struct Piped {
    client: Client,
    config: Arc<ServerConfig>,
    seen: Arc<Seen>,
    say: Vec<Say>,
}

impl Piped {
    fn new(say: Vec<Say>) -> Piped {
        let pair = Pair::make();
        let clock = Arc::new(Stands(Some(NOW)));
        let nowhere = "127.0.0.1:1".parse().unwrap();
        Piped {
            client: Client::with_clock(nowhere, NAME, vec![pin(&pair)], clock).unwrap(),
            config: Arc::new(pair.config()),
            seen: Arc::default(),
            say,
        }
    }

    async fn dial(&self) -> std::io::Result<DuplexStream> {
        self.dial_to(self.say.clone())
    }

    /// A connection to the factory while it says `say`.
    fn dial_to(&self, say: Vec<Say>) -> std::io::Result<DuplexStream> {
        let (ours, theirs) = duplex(64 << 10);
        let (config, seen) = (Arc::clone(&self.config), Arc::clone(&self.seen));
        tokio::spawn(serve(theirs, config, say, seen));
        Ok(ours)
    }

    async fn read(&self, ask: Ask) -> Result<bytes::Bytes, Failure> {
        let key = key();
        let read = self.client.read_over(|| self.dial(), &key, PATH, ask);
        // A read without an end fails too.
        let day = tokio::time::timeout(86_400 * SECOND, read);
        day.await.expect("it never ended")
    }
}

/// What a read of a factory that says `say` gives, and its seconds.
async fn timed(say: Vec<Say>, ask: Ask) -> (Result<bytes::Bytes, Failure>, u64, usize) {
    let piped = Piped::new(say);
    let began = Instant::now();
    let got = piped.read(ask).await;
    let connections = piped.seen.connections();
    (got, began.elapsed().as_secs(), connections)
}

#[tokio::test(start_paused = true)]
async fn a_connection_that_is_never_made_ends_after_five_seconds() {
    let piped = Piped::new(vec![]);
    let began = Instant::now();
    let never = std::future::pending::<std::io::Result<DuplexStream>>;
    let key = key();
    let read = piped.client.read_over(never, &key, PATH, Ask::Log);
    let got = tokio::time::timeout(86_400 * SECOND, read).await;
    assert_eq!(got.expect("it never ended"), Err(Failure::TooSlow));
    assert_eq!(began.elapsed().as_secs(), 5);
}

/// The other side takes the connection and says nothing.
#[tokio::test(start_paused = true)]
async fn a_handshake_ends_after_five_seconds() {
    let piped = Piped::new(vec![]);
    let began = Instant::now();
    let kept = Cell::new(None);
    let silent = || {
        let (ours, theirs) = duplex(64 << 10);
        kept.set(Some(theirs));
        std::future::ready(Ok(ours))
    };
    let key = key();
    let read = piped.client.read_over(silent, &key, PATH, Ask::Log);
    let got = tokio::time::timeout(86_400 * SECOND, read).await;
    assert_eq!(got.expect("it never ended"), Err(Failure::TooSlow));
    assert_eq!(began.elapsed().as_secs(), 5);
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_trickles_ends_with_its_time() {
    let trickle = |first: &str, piece: &str| {
        let first = first.replace('\n', "\r\n").into_bytes();
        let piece = piece.replace('\n', "\r\n").into_bytes();
        vec![Say::Bytes(first), Say::Forever(piece, SECOND)]
    };
    let ok = "HTTP/1.1 200 OK\n";
    for (what, say) in [
        ("nothing", vec![Say::Hold]),
        ("a head", trickle(&format!("{ok}X-A: "), "a")),
        (
            "a body",
            trickle(&format!("{ok}Content-Length: 999\n\n"), "a"),
        ),
        (
            "chunks",
            trickle(&format!("{ok}Transfer-Encoding: chunked\n\n"), "1\na\n"),
        ),
        ("early words", trickle("", "HTTP/1.1 100 Continue\n\n")),
    ] {
        for (ask, seconds) in [(Ask::Facts, 20), (Ask::Log, 70)] {
            let got = timed(say.clone(), ask).await;
            assert_eq!(got, (Err(Failure::TooSlow), seconds, 1), "{what} {ask:?}");
        }
    }
}

/// Three tries, and between them the wait the factory names, from one second
/// to ten, or five when it names none that reads.
#[tokio::test(start_paused = true)]
async fn a_busy_factory_is_asked_three_times() {
    for (head, wait) in [
        ("503 Busy\nRetry-After: 5", 5),
        ("429 Many\nRetry-After: 3", 3),
        ("429 Many", 5),
        ("503 Busy\nRetry-After: 0", 1),
        ("503 Busy\nRetry-After: 86400", 10),
        ("503 Busy\nRetry-After: 99999999999999999999999", 10),
        ("503 Busy\nRetry-After: -1", 5),
        ("503 Busy\nRetry-After: Sun, 27 Dec 2099 22:30:00 GMT", 5),
    ] {
        let got = timed(vec![Say::Bytes(answer(head, b"{}"))], Ask::Facts).await;
        assert_eq!(got, (Err(Failure::Busy), 2 * wait, 3), "{head}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_factory_that_is_busy_first_is_read_after() {
    let piped = Piped::new(vec![]);
    let dial = || {
        let head = match piped.seen.connections() {
            0 => "503 Busy\nRetry-After: 2",
            1 => "429 Many\nRetry-After: 3",
            _ => "200 OK",
        };
        std::future::ready(piped.dial_to(vec![Say::Bytes(answer(head, b"{}"))]))
    };
    let (key, began) = (key(), Instant::now());
    let got = piped.client.read_over(dial, &key, PATH, Ask::Facts).await;
    assert_eq!(got.unwrap(), "{}");
    assert_eq!(began.elapsed().as_secs(), 5);
    assert_eq!(piped.seen.connections(), 3);
}

/// An answer that is whole in its time stays one while the connection's end
/// is waited for past that time.
#[tokio::test(start_paused = true)]
async fn the_wait_for_the_end_is_not_in_the_tries_time() {
    for (ask, seconds) in [(Ask::Facts, 20), (Ask::Log, 70)] {
        let late = Say::Pause(seconds * SECOND - SECOND / 2);
        let say = vec![late, Say::Bytes(answer("200 OK", b"{}")), Say::Hold];
        let (got, took, _) = timed(say, ask).await;
        assert_eq!(
            (got.unwrap().as_ref(), took),
            (&b"{}"[..], u64::from(seconds))
        );
    }
}

/// The worst that a busy and slow factory can do to one read.
#[tokio::test(start_paused = true)]
async fn all_the_tries_together_end() {
    let busy = answer("503 Busy\nRetry-After: 999", b"{}");
    let slow = vec![Say::Pause(19 * SECOND), Say::Bytes(busy)];
    let got = timed(slow, Ask::Facts).await;
    assert_eq!(got, (Err(Failure::Busy), 3 * 19 + 2 * 10, 3));
    let busy = answer("503 Busy\nRetry-After: 999", b"{}");
    let slow = vec![Say::Pause(69 * SECOND), Say::Bytes(busy), Say::Hold];
    let got = timed(slow, Ask::Log).await;
    assert_eq!(got, (Err(Failure::Busy), 3 * (69 + 1) + 2 * 10, 3));
}

/// The third log read waits for one of the two before it, and asks nothing
/// meanwhile. An ordinary read goes past them.
#[tokio::test(start_paused = true)]
async fn two_logs_are_read_at_once() {
    let slow = vec![Say::Pause(10 * SECOND), Say::Bytes(answer("200 OK", b"{}"))];
    let piped = Piped::new(slow);
    let began = Instant::now();
    let (a, b, c) = tokio::join!(
        piped.read(Ask::Log),
        piped.read(Ask::Log),
        piped.read(Ask::Log)
    );
    assert!(a.is_ok() && b.is_ok() && c.is_ok());
    assert_eq!(piped.seen.most.load(Ordering::SeqCst), 2);
    assert_eq!(began.elapsed().as_secs(), 20);
    let _ = tokio::join!(
        piped.read(Ask::Log),
        piped.read(Ask::Log),
        piped.read(Ask::Facts)
    );
    assert_eq!(piped.seen.most.load(Ordering::SeqCst), 3);
}

/// A log read gives its place back however it ends.
#[tokio::test(start_paused = true)]
async fn a_log_read_that_fails_or_is_dropped_leaves_its_place() {
    for (what, say) in [
        ("closed", vec![]),
        ("declined", vec![Say::Bytes(answer("404 No", b"{}"))]),
        (
            "busy",
            vec![Say::Bytes(answer("503 B\nRetry-After: 1", b""))],
        ),
        ("slow", vec![Say::Hold]),
    ] {
        let piped = Piped::new(say);
        assert!(piped.read(Ask::Log).await.is_err(), "{what}");
        assert_eq!(piped.client.logs.available_permits(), 2, "{what}");
        let read = piped.read(Ask::Log);
        let dropped = tokio::time::timeout(Duration::ZERO, read).await;
        assert!(dropped.is_err(), "{what}: it had ended");
        assert_eq!(piped.client.logs.available_permits(), 2, "{what}, dropped");
    }
}

/// The wait for a place among the log reads has an end of its own.
#[tokio::test(start_paused = true)]
async fn the_wait_for_a_log_read_ends() {
    let piped = Piped::new(vec![]);
    let _both = piped.client.logs.acquire_many(2).await.unwrap();
    let began = Instant::now();
    assert_eq!(piped.read(Ask::Log).await, Err(Failure::Busy));
    assert_eq!(began.elapsed().as_secs(), 70);
    assert_eq!(piped.seen.connections(), 0);
}

/// How a connection of the tests fails before an answer has begun.
#[derive(Clone, Copy, Debug)]
enum Fails {
    Refused,
    Closed,
    /// After the client's hello.
    AfterHello,
    /// After the whole request.
    AfterRequest,
}

impl Piped {
    /// A connection that fails as `fails` says.
    async fn dial_failing(&self, fails: Fails) -> std::io::Result<DuplexStream> {
        let (ours, mut theirs) = duplex(64 << 10);
        match fails {
            Fails::Refused => return Err(std::io::ErrorKind::ConnectionRefused.into()),
            Fails::Closed => drop(theirs),
            Fails::AfterHello => {
                tokio::spawn(async move { theirs.read(&mut [0; 4096]).await });
            }
            Fails::AfterRequest => return self.dial_to(vec![]),
        }
        Ok(ours)
    }

    /// What a read gives whose first `failing` connections fail, the seconds
    /// it takes, and its connections.
    async fn read_after(
        &self,
        fails: Fails,
        failing: usize,
        ask: Ask,
    ) -> (Result<bytes::Bytes, Failure>, u64, usize) {
        let dialled = Cell::new(0);
        let dial = async || {
            dialled.set(dialled.get() + 1);
            if dialled.get() <= failing {
                self.dial_failing(fails).await
            } else {
                self.dial().await
            }
        };
        let (key, began) = (key(), Instant::now());
        let read = self.client.read_over(dial, &key, PATH, ask);
        let got = tokio::time::timeout(86_400 * SECOND, read).await;
        let took = began.elapsed().as_secs();
        (got.expect("it never ended"), took, dialled.get())
    }
}

const FAILS: [Fails; 4] = [
    Fails::Refused,
    Fails::Closed,
    Fails::AfterHello,
    Fails::AfterRequest,
];

#[tokio::test(start_paused = true)]
async fn a_connection_that_fails_before_an_answer_is_made_again() {
    for fails in FAILS {
        for ask in [Ask::Facts, Ask::Log] {
            let piped = Piped::new(vec![Say::Bytes(answer("200 OK", b"{}"))]);
            let (got, took, dialled) = piped.read_after(fails, 2, ask).await;
            assert_eq!(got.as_deref(), Ok(&b"{}"[..]), "{fails:?}");
            assert_eq!((took, dialled), (2, 3), "{fails:?}");
        }
    }
}

/// Five times more and no sixth, a second before each.
#[tokio::test(start_paused = true)]
async fn a_connection_is_made_again_five_times_at_most() {
    for fails in FAILS {
        let piped = Piped::new(vec![Say::Bytes(answer("200 OK", b"{}"))]);
        let (got, took, dialled) = piped.read_after(fails, 5, Ask::Facts).await;
        assert!(got.is_ok(), "{fails:?}: {got:?}");
        assert_eq!((took, dialled), (5, 6), "{fails:?}");
        let got = piped.read_after(fails, 6, Ask::Facts).await;
        assert_eq!(got, (Err(Failure::NotReached), 5, 6), "{fails:?}");
    }
}

/// Each new connection shows its certificate: one that is not pinned is sent
/// nothing, and is not asked again.
#[tokio::test(start_paused = true)]
async fn a_try_again_looks_at_the_certificate_and_ends_at_a_wrong_one() {
    let mut piped = Piped::new(vec![Say::Bytes(answer("200 OK", b"{}"))]);
    piped.config = Arc::new(Pair::make().config());
    let (got, took, dialled) = piped.read_after(Fails::Closed, 1, Ask::Facts).await;
    let wrong = matches!(got, Err(Failure::NotThisFactory { .. }));
    assert!(wrong, "{got:?}");
    assert_eq!((took, dialled), (1, 2));
    assert_eq!(piped.seen.requests(), "");
}

/// An answer that has begun, or time that ran out, is not asked for again.
#[tokio::test(start_paused = true)]
async fn an_answer_that_has_begun_is_not_asked_for_again() {
    let cut = |text: &str| vec![Say::Bytes(text.replace('\n', "\r\n").into_bytes())];
    for (what, say, failure, took) in [
        ("a byte", cut("H"), Failure::NotReached, 0),
        (
            "a body",
            cut("HTTP/1.1 200 OK\nContent-Length: 9\n\n{"),
            Failure::NotUnderstood,
            0,
        ),
        ("silence", vec![Say::Hold], Failure::TooSlow, 20),
    ] {
        let got = timed(say, Ask::Facts).await;
        assert_eq!(got, (Err(failure), took, 1), "{what}");
    }
}

/// Busy tries and closed ones have a count of their own each, and one end:
/// however slow each of them is, a read takes no longer than three busy tries.
#[tokio::test(start_paused = true)]
async fn busy_and_closed_tries_have_one_end() {
    assert_eq!(Ask::Facts.whole(), 83 * SECOND);
    assert_eq!(Ask::Log.whole(), 233 * SECOND);
    let busy = |pause: Duration, wait: u32| {
        let head = format!("503 Busy\nRetry-After: {wait}");
        vec![
            Say::Pause(pause),
            Say::Bytes(answer(&head, b"{}")),
            Say::Hold,
        ]
    };
    let closed = |pause: Duration| vec![Say::Pause(pause)];
    let half = SECOND / 2;
    // The answers in their order, from the first again at the end.
    let run = async |ask: Ask, says: Vec<Vec<Say>>| {
        let piped = Piped::new(vec![]);
        let dialled = Cell::new(0);
        let dial = || {
            let say = says[dialled.get() % says.len()].clone();
            dialled.set(dialled.get() + 1);
            std::future::ready(piped.dial_to(say))
        };
        let (key, began) = (key(), Instant::now());
        let read = piped.client.read_over(dial, &key, PATH, ask);
        let got = tokio::time::timeout(86_400 * SECOND, read).await;
        (got.expect("it never ended"), began.elapsed(), dialled.get())
    };

    // Quick ones: both counts go to their end, 2 waits and 5.
    let quick = vec![
        closed(Duration::ZERO),
        closed(Duration::ZERO),
        busy(Duration::ZERO, 1),
        closed(Duration::ZERO),
    ];
    let (got, _, dialled) = run(Ask::Facts, quick).await;
    assert_eq!((got, dialled), (Err(Failure::NotReached), 8));

    for (ask, last) in [(Ask::Facts, 20), (Ask::Log, 70)] {
        let slow = last * SECOND - half;
        for says in [
            vec![closed(slow)],
            vec![closed(slow), busy(slow, 10)],
            vec![busy(slow, 10), closed(slow)],
            vec![busy(slow, 10), busy(slow, 10), closed(slow)],
        ] {
            let (got, took, dialled) = run(ask, says).await;
            assert!(got.is_err() && dialled < 6, "{dialled} tries");
            let whole = ask.whole();
            assert!(took <= whole, "{ask:?}: {took:?} of {whole:?}");
            assert!(took + 12 * SECOND > whole, "{ask:?}: {took:?} alone");
        }
    }
}

/// A log read that waits for its next try has no place meanwhile, and takes
/// one again for the try.
#[tokio::test(start_paused = true)]
async fn a_log_read_that_waits_holds_no_place() {
    let head = "503 Busy\nRetry-After: 9";
    for (what, say) in [
        ("closed", vec![]),
        ("busy", vec![Say::Bytes(answer(head, b"{}"))]),
    ] {
        let piped = Piped::new(say);
        let seen = async {
            tokio::time::sleep(SECOND / 2).await;
            let free = piped.client.logs.available_permits();
            assert_eq!(free, 2, "{what}: it holds a place while it waits");
            // With no place to have, no further try is made.
            let both = piped.client.logs.acquire_many(2).await.unwrap();
            let before = piped.seen.connections();
            tokio::time::sleep(30 * SECOND).await;
            assert_eq!(piped.seen.connections(), before, "{what}: no place");
            drop(both);
        };
        let (got, ()) = tokio::join!(piped.read(Ask::Log), seen);
        assert!(got.is_err(), "{what}");
        assert_eq!(piped.client.logs.available_permits(), 2, "{what}");
    }
}

#[tokio::test]
async fn a_connection_sends_each_packet_at_once() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stream = crate::client::dial(listener.local_addr().unwrap()).await;
    assert!(stream.unwrap().nodelay().unwrap(), "TCP_NODELAY is not set");
}
