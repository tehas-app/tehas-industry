//! What is taken for an answer, and what a refusal becomes.

use std::sync::atomic::Ordering;
use std::time::Duration;

use bytes::Bytes;

use super::super::Said;
use super::*;

/// The bounds, written out here so that a change of theirs is seen.
const ANSWER_MOST: usize = 8 << 20;
const REFUSAL_MOST: usize = 64 << 10;

/// `text` with the line ends of HTTP.
fn raw(text: &str) -> Vec<Say> {
    vec![Say::Bytes(text.replace('\n', "\r\n").into_bytes())]
}

/// Asserts that each of `answers`, by its name, becomes `want`, on the one
/// connection.
/// Each of `answers`, which has begun or is whole, is asked for once.
async fn each_is(want: Failure, answers: Vec<(&str, Vec<Say>)>) {
    for (what, say) in answers {
        let (got, server) = told(say).await;
        assert_eq!(got, Err(want.clone()), "{what}");
        assert_eq!(server.seen.connections(), 1, "{what}: connections");
    }
}

#[tokio::test]
async fn whole_answers_are_read() {
    let chunks = "HTTP/1.1 200 OK\nTransfer-Encoding: chunked\n\n3\nabc\n2\nde\n0\n\n";
    assert_eq!(told(raw(chunks)).await.0.unwrap(), "abcde");
    let early = "HTTP/1.1 100 Continue\n\nHTTP/1.1 200 OK\nContent-Length: 2\n\nab";
    assert_eq!(told(raw(early)).await.0.unwrap(), "ab");
    // A part of a log whose bytes JSON makes six times larger, and the bound.
    for length in [6 << 20, ANSWER_MOST] {
        let (got, _) = told(vec![Say::Bytes(answer("200 OK", &vec![b'x'; length]))]).await;
        assert_eq!(got.unwrap().len(), length);
    }
}

#[tokio::test]
async fn a_refusal_of_64_kib_is_read() {
    let body = vec![b'x'; REFUSAL_MOST];
    let (got, _) = told(vec![Say::Bytes(answer("404 No", &body))]).await;
    let body = Bytes::from(body);
    assert_eq!(got, Err(Failure::Declined(Said { status: 404, body })));
}

/// A factory that leaves the connection open has answered.
#[tokio::test]
async fn an_answer_without_the_connections_end_is_read() {
    let mut say = raw("HTTP/1.1 200 OK\nContent-Length: 2\n\nab");
    say.push(Say::Hold);
    assert_eq!(told(say).await.0.unwrap(), "ab");
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    // Where it points to is a server that would answer.
    let there = Pair::make();
    let good = vec![Say::Bytes(answer("200 OK", b"{}"))];
    let there = Server::start(there.config(), good).await;
    for status in [300, 301, 302, 303, 304, 307, 308] {
        let head = format!("{status} There\nLocation: https://{}/v1/status", there.at);
        each_is(
            Failure::NotUnderstood,
            vec![("a redirect", vec![Say::Bytes(answer(&head, b""))])],
        )
        .await;
    }
    assert_eq!(there.seen.connections(), 0);
}

#[tokio::test]
async fn an_encoded_answer_is_not_understood() {
    let ok = |head: &str| raw(&format!("HTTP/1.1 200 OK\n{head}\n\n2\nab\n0\n\n"));
    each_is(
        Failure::NotUnderstood,
        vec![
            (
                "gzip",
                ok("Content-Encoding: gzip\nTransfer-Encoding: chunked"),
            ),
            (
                "identity",
                ok("Content-Encoding: identity\nTransfer-Encoding: chunked"),
            ),
            ("gzip and chunks", ok("Transfer-Encoding: gzip, chunked")),
        ],
    )
    .await;
}

#[tokio::test]
async fn an_answer_with_a_bad_length_is_not_understood() {
    let ok = |rest: &str| raw(&format!("HTTP/1.1 200 OK\n{rest}"));
    each_is(
        Failure::NotUnderstood,
        vec![
            ("no length", ok("\nab")),
            (
                "two lengths",
                ok("Content-Length: 2\nContent-Length: 3\n\nabc"),
            ),
            (
                "one length twice",
                ok("Content-Length: 2\nContent-Length: 2\n\nab"),
            ),
            (
                "a length and chunks",
                ok("Content-Length: 12\nTransfer-Encoding: chunked\n\n2\nab\n0\n\n"),
            ),
            ("a sign", ok("Content-Length: +2\n\nab")),
            ("a word", ok("Content-Length: two\n\nab")),
            ("cut short", ok("Content-Length: 3\n\nab")),
            (
                "chunks cut short",
                ok("Transfer-Encoding: chunked\n\n2\nab\n"),
            ),
            (
                "a bad chunk",
                ok("Transfer-Encoding: chunked\n\nzz\nab\n0\n\n"),
            ),
            (
                "trailers",
                ok("Transfer-Encoding: chunked\n\n2\nab\n0\nX-A: b\n\n"),
            ),
        ],
    )
    .await;
}

/// With the answer in one piece, a little after it, and as odd bytes.
#[tokio::test]
async fn a_second_answer_spoils_the_first() {
    let one = "HTTP/1.1 200 OK\nContent-Length: 2\n\nab";
    let mut later = raw(one);
    later.push(Say::Pause(Duration::from_millis(100)));
    later.extend(raw(one));
    let refusal = "HTTP/1.1 401 No\nContent-Length: 2\n\nab";
    let mut open = raw(&format!("{one}{one}"));
    open.push(Say::Hold);
    each_is(
        Failure::NotUnderstood,
        vec![
            ("two at once", raw(&format!("{one}{one}"))),
            ("two at once, left open", open),
            ("one later", later),
            ("one byte more", raw(&format!("{one}c"))),
            ("one after a refusal", raw(&format!("{refusal}{one}"))),
        ],
    )
    .await;
}

#[tokio::test]
async fn what_is_no_answer_of_the_interface_is_not_understood() {
    each_is(
        Failure::NotUnderstood,
        vec![
            ("no HTTP", raw("SSH-2.0-OpenSSH_9.9\n\n")),
            ("HTTP/1.0", raw("HTTP/1.0 200 OK\nContent-Length: 2\n\nab")),
            ("a part", vec![Say::Bytes(answer("206 Part", b"ab"))]),
            ("no content", vec![Say::Bytes(answer("204 None", b""))]),
            (
                "another protocol",
                vec![Say::Bytes(answer("101 Switch\nUpgrade: x", b""))],
            ),
            (
                "a status past all",
                vec![Say::Bytes(answer("999 Odd", b""))],
            ),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_connection_closed_in_an_answers_head_is_not_reached() {
    each_is(
        Failure::NotReached,
        vec![
            ("a byte", raw("H")),
            ("half a head", raw("HTTP/1.1 200 OK\nConte")),
            ("early words", raw("HTTP/1.1 100 Continue\n\n")),
        ],
    )
    .await;
}

/// The head's bound to the byte. All of the head but its last byte comes
/// first, so the client has to go on with that much of it.
#[tokio::test]
async fn a_head_of_16_kib_is_read_and_no_larger_one() {
    let head = |size: usize| {
        let start = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nX-A: ";
        let mut first = format!("{start}{}\r\n\r\nab", "a".repeat(size - start.len() - 4));
        let rest = first.split_off(size - 1);
        vec![
            Say::Bytes(first.into_bytes()),
            Say::Pause(Duration::from_millis(100)),
            Say::Bytes(rest.into_bytes()),
        ]
    };
    assert_eq!(told(head(16 << 10)).await.0.unwrap(), "ab");
    let (got, _) = told(head((16 << 10) + 1)).await;
    assert_eq!(got, Err(Failure::TooLarge));
}

/// Each endless answer is left soon after its bound, not at its end.
#[tokio::test]
async fn an_endless_answer_is_too_large() {
    let endless = |first: &str, piece: &[u8]| {
        let mut say = raw(first);
        say.push(Say::Forever(piece.to_vec(), Duration::ZERO));
        say
    };
    let line = format!("X-A: {}\r\n", "a".repeat(100));
    let chunk = format!("1000\r\n{}\r\n", "a".repeat(4096));
    let chunks = "Transfer-Encoding: chunked\n\n";
    // A length over the bound is enough: none of the body comes.
    let named = |status: &str, length: usize| {
        let mut say = raw(&format!("HTTP/1.1 {status}\nContent-Length: {length}\n\n"));
        say.push(Say::Hold);
        say
    };
    for (what, say, most) in [
        ("headers", endless("HTTP/1.1 200 OK\n", line.as_bytes()), 0),
        (
            "one header",
            endless("HTTP/1.1 200 OK\nX-A: ", &[b'a'; 1000]),
            0,
        ),
        (
            "chunks",
            endless(&format!("HTTP/1.1 200 OK\n{chunks}"), chunk.as_bytes()),
            ANSWER_MOST,
        ),
        ("a length", named("200 OK", ANSWER_MOST + 1), 0),
        ("a refusal's length", named("401 No", REFUSAL_MOST + 1), 0),
        (
            "a refusal's chunks",
            endless(&format!("HTTP/1.1 404 No\n{chunks}"), chunk.as_bytes()),
            REFUSAL_MOST,
        ),
        // What is no part of the body is bounded with the connection.
        (
            "early answers",
            endless("", &b"HTTP/1.1 100 Continue\r\n\r\n".repeat(600)),
            ANSWER_MOST,
        ),
        (
            "a chunk's size",
            endless(&format!("HTTP/1.1 200 OK\n{chunks}"), &[b'0'; 16 << 10]),
            ANSWER_MOST,
        ),
    ] {
        let (got, server) = told(say).await;
        assert_eq!(got, Err(Failure::TooLarge), "{what}");
        // What the system's buffers take is not read here.
        let said = server.seen.said.load(Ordering::SeqCst);
        assert!(said <= most + (10 << 20), "{what}: {said} bytes");
    }
}

#[tokio::test]
async fn a_refusal_is_told_with_its_status_and_body() {
    let body = br#"{"title":"No."}"#;
    let said = |status| Said {
        status,
        body: Bytes::from_static(body),
    };
    for (status, want) in [
        (401, Failure::Refused(said(401))),
        (403, Failure::Refused(said(403))),
        (400, Failure::Declined(said(400))),
        (404, Failure::Declined(said(404))),
        (413, Failure::Declined(said(413))),
        (500, Failure::Declined(said(500))),
        // Without a time to come back this is no-source.
        (503, Failure::Declined(said(503))),
    ] {
        let (got, server) = told(vec![Say::Bytes(answer(&format!("{status} No"), body))]).await;
        assert_eq!(got, Err(want), "{status}");
        assert_eq!(server.seen.connections(), 1, "{status}");
    }
}
