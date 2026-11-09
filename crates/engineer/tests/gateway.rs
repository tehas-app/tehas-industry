//! The gateway client against a stand-in gateway on 127.0.0.1: what it
//! sends, and what it makes of the answer.

use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use engineer::gateway::{Answer, Gateway, Model};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};

const KEY: &str = "gw-key-0123456789abcdef0123456789abcdef";

/// One request the stand-in saw: path, authorization header and body.
type Seen = (String, String, Value);

/// A gateway that answers every request with `status` and `body`.
fn start(status: u16, body: Value) -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let shared = seen.clone();
    let body = body.to_string();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let seen = shared.clone();
                let body = body.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |req: Request<Incoming>| {
                        let seen = seen.clone();
                        let body = body.clone();
                        async move {
                            let (parts, got) = req.into_parts();
                            let got = got.collect().await.unwrap().to_bytes();
                            seen.lock().unwrap().push((
                                parts.uri.path().to_owned(),
                                parts.headers["authorization"].to_str().unwrap().to_owned(),
                                serde_json::from_slice(&got).unwrap(),
                            ));
                            Ok::<_, Infallible>(
                                Response::builder()
                                    .status(status)
                                    .body(Full::new(Bytes::from(body)))
                                    .unwrap(),
                            )
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
    });
    (url, seen)
}

#[tokio::test(flavor = "current_thread")]
async fn it_asks_the_pool_under_its_key_with_the_schema() {
    let (url, seen) = start(
        200,
        json!({
            "choices": [{"message": {"content": "{\"verdicts\": [\"supported\"]}"}}],
            "usage": {"total_tokens": 321},
        }),
    );
    let gw = Gateway::new(&format!("{url}/"), "main", KEY.to_owned(), "checker-1");
    let schema = json!({"type": "object"});
    let a = gw.ask("Check this.", &schema).await.unwrap();
    assert_eq!(
        a,
        Answer {
            text: "{\"verdicts\": [\"supported\"]}".to_owned(),
            tokens: 321
        }
    );
    let seen = seen.lock().unwrap();
    let (path, auth, body) = &seen[0];
    assert_eq!(path, "/main/v1/chat/completions");
    assert_eq!(auth, &format!("Bearer {KEY}"));
    assert_eq!(body["model"], "checker-1");
    assert_eq!(body["temperature"], 0);
    assert_eq!(body["messages"][0]["content"], "Check this.");
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(body["response_format"]["json_schema"]["schema"], schema);
}

#[tokio::test(flavor = "current_thread")]
async fn an_answer_without_usage_is_counted_from_its_length() {
    let (url, _) = start(
        200,
        json!({"choices": [{"message": {"content": "12345678"}}]}),
    );
    let gw = Gateway::new(&url, "main", KEY.to_owned(), "arex-2");
    let a = gw.ask("abcdefgh", &json!({})).await.unwrap();
    assert_eq!(a.tokens, 4);
}

#[tokio::test(flavor = "current_thread")]
async fn a_failing_gateway_is_an_error_without_the_key() {
    let (url, _) = start(502, json!({"error": "no server"}));
    let gw = Gateway::new(&url, "main", KEY.to_owned(), "arex-2");
    let err = gw.ask("Score this.", &json!({})).await.unwrap_err();
    assert_eq!(err, "the gateway answered 502 for arex-2");

    let (url, _) = start(200, json!({"choices": []}));
    let gw = Gateway::new(&url, "main", KEY.to_owned(), "arex-2");
    let err = gw.ask("Score this.", &json!({})).await.unwrap_err();
    assert!(err.contains("no message"), "{err}");
    assert!(!err.contains(KEY));
}
