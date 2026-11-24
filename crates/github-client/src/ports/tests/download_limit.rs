//! A download's limit on the live wire, where it bounds the read itself,
//! and the bytes a recording keeps of a download. The live tests serve on
//! a local listener, so nothing reaches GitHub.

use std::time::Duration;

use tehas_ports::{ALL_MAX, Bound, Outcome, Unread};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::super::replay::{Heard, Recorder, Step};
use super::super::wire::{Ask, Fault};
use super::REPO_PATH;
use super::host_writes::release_json;
use super::issues::status;
use super::p3_reads::{tag, tags_page, tags_q};
use super::reads::{ok, ours, played};
use super::release_reads::{AT, asset, asset_q, file, get, releases_page, tag_name};
use crate::{Answer, Bytes, Full, HeaderMap, Http, Method};

/// Serves `head` and then each of `chunks` as one chunk of a chunked body,
/// ending it when `end`; otherwise the connection stays open, the body
/// unfinished, until the test is over.
async fn serve(head: &'static str, chunks: Vec<Vec<u8>>, end: bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let mut got = Vec::new();
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = s.read(&mut buf).await.unwrap();
            if n == 0 {
                return;
            }
            got.extend_from_slice(&buf[..n]);
        }
        s.write_all(head.as_bytes()).await.unwrap();
        for chunk in chunks {
            s.write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
                .await
                .unwrap();
            s.write_all(&chunk).await.unwrap();
            s.write_all(b"\r\n").await.unwrap();
        }
        if end {
            s.write_all(b"0\r\n\r\n").await.unwrap();
        }
        tokio::time::sleep(Duration::from_secs(60)).await;
        drop(s);
    });
    url
}

const CHUNKED: &str = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n";

/// A download of `url` held to `most`, within a short wait: a read the
/// limit does not stop runs into it, `Late`.
async fn fetch(url: &str, most: u64) -> Result<Answer, Fault> {
    let http = Http::new("industry-test");
    let req = http
        .request(Method::GET, url, "application/octet-stream")
        .body(Full::new(Bytes::new()))
        .unwrap();
    http.exchange_up_to(req, Duration::from_secs(3), most).await
}

#[tokio::test]
async fn the_live_read_stops_at_the_limit_with_the_rest_unsent() {
    // Four chunks of ten, the body never ended: only the limit stops it.
    let url = serve(CHUNKED, vec![vec![b'x'; 10]; 4], false).await;
    assert_eq!(fetch(&url, 25).await.map(|_| ()), Err(Fault::TooLarge));
    // One byte past the limit, the body ended: still past it.
    let url = serve(CHUNKED, vec![vec![b'x'; 10]; 3], true).await;
    assert_eq!(fetch(&url, 29).await.map(|_| ()), Err(Fault::TooLarge));
}

#[tokio::test]
async fn a_body_of_exactly_the_limit_is_read() {
    let url = serve(CHUNKED, vec![vec![b'x'; 10]; 3], true).await;
    let answer = fetch(&url, 30).await.expect("within the limit");
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body.len(), 30);
}

#[tokio::test]
async fn a_refusal_past_a_small_limit_is_read_as_a_refusal() {
    let body = br#"{"message":"Not Found","documentation_url":"x"}"#.to_vec();
    let url = serve(
        "HTTP/1.1 404 Not Found\r\ntransfer-encoding: chunked\r\n\r\n",
        vec![body.clone()],
        true,
    )
    .await;
    let answer = fetch(&url, 5).await.expect("a refusal");
    assert_eq!(answer.status, 404);
    assert_eq!(answer.body.to_vec(), body);
}

#[test]
fn a_played_refusal_past_a_small_limit_is_not_found() {
    let small = release_json(77, "v1.3.0", false, &asset(9, "web.tar.gz", 3));
    let p = played(vec![
        releases_page(&[small]),
        get(
            asset_q(),
            true,
            status(404, r#"{"message":"Not Found","documentation_url":"x"}"#),
        ),
    ]);
    let mut sink = Vec::new();
    let got = p
        .code_host(&ours())
        .download(&tag_name(), &file(), 5, &mut sink);
    assert_eq!(got, Err(Outcome::NotFound));
    assert!(sink.is_empty());
    p.all_asked();
}

/// What `recorder` kept of its one step.
fn heard(recorder: &Recorder) -> Heard {
    let recording = recorder.recording("bytes");
    let Some(Step::Asked(ex)) = recording.steps.first() else {
        panic!("a step");
    };
    ex.answer.clone()
}

fn answer(body: &[u8]) -> Result<Answer, Fault> {
    Ok(Answer {
        status: 200,
        headers: HeaderMap::new(),
        body: Bytes::copy_from_slice(body),
    })
}

#[test]
fn a_recording_never_keeps_other_bytes_than_a_download_gave() {
    let mut ask = Ask::new(Method::GET, asset_q());
    ask.limit = Some(100);
    // A gzip file is not UTF-8: kept as unrecorded, not as other bytes.
    let recorder = Recorder::new();
    recorder.record(&ask, &answer(&[0x1f, 0x8b, 0x08, 0xff]));
    assert_eq!(heard(&recorder), Heard::Fault(Fault::Unrecorded));
    // A file with a token-shaped run, which scrubbing would change.
    let recorder = Recorder::new();
    recorder.record(&ask, &answer(b"see ghs_abc123 here"));
    assert_eq!(heard(&recorder), Heard::Fault(Fault::Unrecorded));
    // A text file is kept as it came.
    let recorder = Recorder::new();
    recorder.record(&ask, &answer(b"plain text"));
    assert!(matches!(heard(&recorder), Heard::Answer { body, .. } if body == "plain text"));
    // An API answer is still scrubbed, as before.
    let recorder = Recorder::new();
    let api = Ask::new(Method::GET, REPO_PATH);
    recorder.record(&api, &answer(b"see ghs_abc123 here"));
    assert!(
        matches!(heard(&recorder), Heard::Answer { body, .. } if body == "see <scrubbed> here")
    );
}

#[test]
fn tags_past_the_bound_are_cut_on_the_first_page() {
    // Past the bound by the first page's total: one question, not the
    // pages up to the bound.
    let nodes = vec![tag("v1.3.0", AT, "2026-11-22T10:00:00Z", true)];
    let p = played(vec![tags_q(ALL_MAX.get(), None).step(ok(&tags_page(
        1500,
        Some("t1"),
        &nodes,
    )))]);
    assert_eq!(
        p.code_host(&ours()).tags(ALL_MAX),
        Err(Outcome::Unread(Unread::Cut))
    );
    p.all_asked();
    // At the bound the list is read whole.
    let bound = Bound::new(1).unwrap();
    let p = played(vec![tags_q(1, None).step(ok(&tags_page(1, None, &nodes)))]);
    assert_eq!(
        p.code_host(&ours()).tags(bound).map(|t| t.items().len()),
        Ok(1)
    );
    p.all_asked();
}
