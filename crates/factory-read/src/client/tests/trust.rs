//! Which server is taken for the factory, and what the others are sent.

use std::sync::Arc;

use rustls::HandshakeKind;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::{bearer, tls};
use super::*;

const GOOD: &[u8] = br#"{"api":1}"#;

fn good() -> Vec<Say> {
    let head = "200 OK\nContent-Type: application/json";
    vec![Say::Bytes(answer(head, GOOD))]
}

/// Lets a server's task see the end of the connection, and then says what
/// `server` was sent once TLS was agreed: every byte, and the wire's too.
async fn sent_nothing(server: &Server, what: &str) {
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(server.seen.requests(), "", "{what}: a request arrived");
    assert!(!server.seen.wire_holds(KEY), "{what}: the key arrived");
    assert_eq!(server.seen.connections(), 1, "{what}: connections");
}

#[tokio::test]
async fn the_pinned_factory_gets_one_request_and_its_answer_is_read() {
    let (got, server) = told(good()).await;
    assert_eq!(got.unwrap(), GOOD);
    let asked = format!(
        "GET {PATH} HTTP/1.1\r\nhost: {NAME}\r\nauthorization: Bearer {KEY}\r\n\
         accept: application/json\r\nconnection: close\r\n\r\n"
    );
    assert_eq!(server.seen.requests(), asked);
    assert!(!server.seen.wire_holds(KEY), "the key was readable");
    assert_eq!(server.seen.connections(), 1);
    let names = server.seen.names.lock().unwrap().clone();
    assert_eq!(names, [Some(NAME.to_owned())]);
}

/// During a renewal two certificates are trusted, each with its own end.
#[tokio::test]
async fn either_of_two_pins_is_taken() {
    let (one, two) = (Pair::make(), Pair::make());
    for shown in [&one, &two] {
        let server = Server::start(shown.config(), good()).await;
        let client = client_with(&server, vec![pin(&one), pin(&two)]);
        let got = client.read(&key(), PATH, Ask::Facts).await;
        assert_eq!(got.unwrap(), GOOD);
    }
}

#[tokio::test]
async fn another_certificate_is_sent_no_byte_of_a_request() {
    let (mine, other) = (Pair::make(), Pair::make());
    let server = Server::start(other.config(), good()).await;
    let client = client_with(&server, vec![pin(&mine)]);
    let got = client.read(&key(), PATH, Ask::Facts).await;
    let failure = Failure::NotThisFactory {
        seen: Some(other.spki),
        held: vec![pin(&mine)],
    };
    assert_eq!(got, Err(failure));
    sent_nothing(&server, "another certificate").await;
}

#[tokio::test]
async fn the_right_certificate_without_its_key_is_sent_no_byte_of_a_request() {
    let (mine, other) = (Pair::make(), Pair::make());
    let server = Server::start(mine.config_signed_by(&other), good()).await;
    let client = client_with(&server, vec![pin(&mine)]);
    let got = client.read(&key(), PATH, Ask::Facts).await;
    let failure = Failure::NotThisFactory {
        seen: Some(mine.spki),
        held: vec![pin(&mine)],
    };
    assert_eq!(got, Err(failure));
    sent_nothing(&server, "a stolen certificate").await;
}

/// A pin is good through its last second. The end beside the shown
/// certificate's own pin counts, and no time at all is no good time.
#[tokio::test]
async fn a_certificate_past_its_end_is_sent_no_byte_of_a_request() {
    let (pair, other) = (Pair::make(), Pair::make());
    let of = |ends| Pin {
        spki: pair.spki,
        ends,
    };
    let ended = |ends| Some(Failure::Ended(Some(of(ends))));
    for (pins, clock, failure) in [
        (vec![of(NOW)], Some(NOW), None),
        (vec![of(NOW - 1)], Some(NOW), ended(NOW - 1)),
        (vec![of(NOW - 1), pin(&other)], Some(NOW), ended(NOW - 1)),
        (vec![of(NOW + 9), of(NOW - 1)], Some(NOW), ended(NOW - 1)),
        (vec![of(-1)], Some(NOW), ended(-1)),
        (vec![of(NOW + 9)], None, Some(Failure::Ended(None))),
    ] {
        let what = format!("{:?} at {clock:?}", pins.iter().map(|p| p.ends).max());
        let server = Server::start(pair.config(), good()).await;
        let client = Client::with_clock(server.at, NAME, pins, Arc::new(Stands(clock))).unwrap();
        let got = client.read(&key(), PATH, Ask::Facts).await;
        if let Some(failure) = failure {
            assert_eq!(got, Err(failure), "{what}");
            sent_nothing(&server, &what).await;
        } else {
            assert_eq!(got.unwrap(), GOOD, "{what}");
        }
    }
}

/// The system's clock gives no time while it stands before 1970, rather than
/// one at which every pin is good.
#[test]
fn a_clock_before_1970_gives_no_time() {
    let epoch = std::time::SystemTime::UNIX_EPOCH;
    let second = std::time::Duration::from_secs(1);
    let since = |now| tls::since_epoch(now).map(|time| time.as_secs());
    assert_eq!(since(epoch - second), None);
    assert_eq!(since(epoch + second), Some(1));
}

/// What a person is told when the certificate is not taken.
#[test]
fn a_failure_over_the_certificate_names_the_pins() {
    let of = |byte, ends| Pin {
        spki: [byte; 32],
        ends,
    };
    let (one, two, other) = ("01".repeat(32), "02".repeat(32), "0a".repeat(32));
    let held = vec![of(1, 5), of(2, 6)];
    let wrong = |seen: Option<u8>| {
        let (seen, held) = (seen.map(|byte| [byte; 32]), held.clone());
        Failure::NotThisFactory { seen, held }.to_string()
    };
    let holds = format!("; held for this factory: {one} {two}");
    for (said, want) in [
        (
            wrong(Some(10)),
            format!(
                "the certificate shown is not one pinned for this factory: its pin is {other}{holds}"
            ),
        ),
        (
            wrong(Some(2)),
            format!("the certificate with the pin {two} was shown without its private key{holds}"),
        ),
        (
            wrong(None),
            format!("the certificate shown cannot be read{holds}"),
        ),
        (
            Failure::Ended(Some(of(1, 5))).to_string(),
            format!(
                "the factory's certificate has passed its end, second 5 since 1970; its pin is {one}"
            ),
        ),
    ] {
        assert_eq!(said, want);
    }
}

#[tokio::test]
async fn tls_1_2_is_sent_no_byte_of_a_request() {
    let pair = Pair::make();
    let server = Server::start(pair.config_of_1_2(), good()).await;
    let client = client_with(&server, vec![pin(&pair)]);
    let got = client.read(&key(), PATH, Ask::Facts).await;
    assert_eq!(got, Err(Failure::NotUnderstood));
    sent_nothing(&server, "TLS 1.2").await;
}

/// The server offers tickets and early data. Each connection shows its
/// certificate all the same.
#[tokio::test]
async fn no_connection_goes_on_from_an_earlier_one() {
    let pair = Pair::make();
    let server = Server::start(pair.config(), good()).await;
    let client = client_with(&server, vec![pin(&pair)]);
    for _ in 0..3 {
        let got = client.read(&key(), PATH, Ask::Facts).await;
        assert_eq!(got.unwrap(), GOOD);
    }
    let kinds = server.seen.kinds.lock().unwrap().clone();
    assert_eq!(kinds, [Some(HandshakeKind::Full); 3]);
}

/// A port that speaks plain HTTP is sent a TLS hello and nothing else.
#[tokio::test]
async fn plain_http_is_never_spoken() {
    let pair = Pair::make();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let plain = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        stream.write_all(&answer("200 OK", GOOD)).await.unwrap();
        let mut all = Vec::new();
        let _ = stream.read_to_end(&mut all).await;
        let again = std::time::Duration::from_millis(100);
        let again = tokio::time::timeout(again, listener.accept()).await;
        (all, again.is_ok())
    });
    let clock = Arc::new(Stands(Some(NOW)));
    let client = Client::with_clock(at, NAME, vec![pin(&pair)], clock).unwrap();
    let got = client.read(&key(), PATH, Ask::Facts).await;
    assert_eq!(got, Err(Failure::NotUnderstood));
    let (all, again) = plain.await.unwrap();
    assert!(!again, "it came a second time");
    assert_eq!(all[0], 22, "it began with something else than a hello");
    let text = String::from_utf8_lossy(&all);
    assert!(!text.contains(KEY) && !text.contains("GET "), "{text}");
}

#[tokio::test]
async fn a_shut_port_is_not_reached() {
    let pair = Pair::make();
    let held = tokio::net::TcpSocket::new_v4().unwrap();
    held.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let client = Client::new(held.local_addr().unwrap(), NAME, vec![pin(&pair)]).unwrap();
    let got = client.read(&key(), PATH, Ask::Facts).await;
    assert_eq!(got, Err(Failure::NotReached));
}

/// The key, the path and the other side's words are in nothing that a program
/// might print.
#[tokio::test]
async fn nothing_that_prints_holds_the_key_or_the_others_words() {
    assert!(bearer(&key()).unwrap().is_sensitive());
    let pair = Pair::make();
    let mine = pin(&pair);
    let mut printed = String::new();
    for head in ["401 No", "403 No", "404 No", "503 No", "302 No"] {
        let refusal = answer(head, format!("the others' words {KEY}").as_bytes());
        let server = Server::start(pair.config(), vec![Say::Bytes(refusal)]).await;
        let client = client_with(&server, vec![mine.clone()]);
        let got = client.read(&key(), PATH, Ask::Facts).await.unwrap_err();
        printed += &format!("{got}\n{got:?}\n{got:#?}\n{client:?}\n{client:#?}\n");
        let wrong = Secret::new(format!("{KEY}\n"));
        let wrong = client.read(&wrong, PATH, Ask::Facts).await.unwrap_err();
        printed += &format!("{wrong}\n{wrong:?}\n");
    }
    assert!(printed.contains("the key cannot be used"));
    for secret in [KEY, PATH, "the others' words"] {
        assert!(!printed.contains(secret), "{secret} is printed");
    }
}

/// A program reads from a task of its own, on any thread.
#[tokio::test]
async fn a_read_may_go_from_thread_to_thread() {
    fn sent<T: Send>(what: T) -> T {
        what
    }
    let pair = Pair::make();
    let server = Server::start(pair.config(), good()).await;
    let client = client_with(&server, vec![pin(&pair)]);
    let key = key();
    let got = sent(client.read(&key, PATH, Ask::Log)).await;
    assert_eq!(got.unwrap(), GOOD);
}

#[tokio::test]
async fn what_cannot_be_used_opens_no_connection() {
    let pair = Pair::make();
    let server = Server::start(pair.config(), good()).await;
    let new = |name: &str, pins| Client::new(server.at, name, pins).map(|_| ());
    for name in ["", "a b", "127.0.0.1", "::1", "a\r\nb"] {
        let got = new(name, vec![pin(&pair)]);
        let want = Err(Failure::Unusable("the factory's name"));
        assert_eq!(got, want, "{name:?}");
    }
    let got = new(NAME, vec![]);
    assert_eq!(got, Err(Failure::Unusable("an empty list of pins")));

    let client = client_with(&server, vec![pin(&pair)]);
    for bad in ["", "a b", "a\r\nX: y", "a\n", "\u{e9}"] {
        let got = client.read(&Secret::new(bad), PATH, Ask::Facts).await;
        assert_eq!(got, Err(Failure::Unusable("the key")), "{bad:?}");
    }
    let long = format!("/{}", "a".repeat(4 << 10));
    for bad in [
        "",
        "v1/status",
        "/a b",
        "/a#b",
        "/\u{e9}",
        "*",
        "/a\r\nX: y",
        &long,
        "https://127.0.0.1/v1/status",
    ] {
        let got = client.read(&key(), bad, Ask::Facts).await;
        assert_eq!(got, Err(Failure::Unusable("the path")), "{bad:?}");
    }
    assert_eq!(server.seen.connections(), 0);
}
