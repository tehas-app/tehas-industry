//! The transport alone, as a caller with no credential uses it: the answer
//! comes back whole with its headers, a redirect is not followed, and nothing
//! listening is a failure the caller words.

use github_client::{Bytes, Failure, Full, Http, Method};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Answers one request with `answer` and gives back what was asked.
async fn serve_once(answer: &'static str) -> (String, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let mut got = Vec::new();
        while !got.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = s.read(&mut buf).await.unwrap();
            if n == 0 {
                break;
            }
            got.extend_from_slice(&buf[..n]);
        }
        s.write_all(answer.as_bytes()).await.unwrap();
        String::from_utf8_lossy(&got).into_owned()
    });
    (url, asked)
}

fn get(http: &Http, url: &str) -> hyper::Request<Full<Bytes>> {
    http.request(Method::GET, url, "application/vnd.github+json")
        .body(Full::new(Bytes::new()))
        .unwrap()
}

#[tokio::test]
async fn the_answer_comes_back_with_its_headers() {
    let (url, asked) = serve_once(
        "HTTP/1.1 403 Forbidden\r\nx-ratelimit-reset: 42\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}",
    )
    .await;
    let http = Http::new("industry-test");
    let a = http
        .exchange(get(&http, &format!("{url}/repos/acme/web")))
        .await
        .unwrap();
    assert_eq!(a.status, 403);
    assert_eq!(a.headers["x-ratelimit-reset"], "42");
    assert_eq!(&a.body[..], b"{}");
    let asked = asked.await.unwrap().to_ascii_lowercase();
    assert!(asked.starts_with("get /repos/acme/web "), "{asked}");
    assert!(asked.contains("user-agent: industry-test"), "{asked}");
    assert!(
        asked.contains("accept: application/vnd.github+json"),
        "{asked}"
    );
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let (url, _asked) = serve_once(
        "HTTP/1.1 301 Moved\r\nlocation: http://127.0.0.1:9/elsewhere\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
    )
    .await;
    let http = Http::new("industry-test");
    let a = http.exchange(get(&http, &url)).await.unwrap();
    assert_eq!(a.status, 301);
}

#[tokio::test]
async fn nothing_listening_is_unreached() {
    let http = Http::new("industry-test");
    let f = http
        .exchange(get(&http, "http://127.0.0.1:9/"))
        .await
        .err()
        .unwrap();
    assert_eq!(f, Failure::Unreached);
}

#[tokio::test]
async fn an_answer_cut_short_broke_off() {
    let (url, _asked) = serve_once(
        "HTTP/1.1 200 OK\r\ncontent-length: 100\r\nconnection: close\r\n\r\n{\"partial\"",
    )
    .await;
    let http = Http::new("industry-test");
    let f = http.exchange(get(&http, &url)).await.err().unwrap();
    assert_eq!(f, Failure::BrokeOff);
}

fn blocking_get(url: &str) -> Result<github_client::Answer, Failure> {
    let req = Http::new("industry-test")
        .request(Method::GET, url, "application/vnd.github+json")
        .body(Full::new(Bytes::new()))
        .unwrap();
    github_client::exchange_blocking("industry-test", req)
}

#[test]
fn a_blocking_exchange_works_outside_any_runtime() {
    let fake = testing::fake_http::Server::start(|_| testing::fake_http::Answer::new(200, "{}"));
    let a = blocking_get(&format!("{}/user", fake.url)).unwrap();
    assert_eq!((a.status, &a.body[..]), (200, &b"{}"[..]));
    assert_eq!(fake.lines(), "GET /user\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocking_exchange_works_inside_a_runtime() {
    let fake = testing::fake_http::Server::start(|_| testing::fake_http::Answer::new(204, ""));
    for _ in 0..2 {
        assert_eq!(blocking_get(&fake.url).unwrap().status, 204);
    }
    assert_eq!(
        blocking_get("http://127.0.0.1:9/").err(),
        Some(Failure::Unreached)
    );
}
