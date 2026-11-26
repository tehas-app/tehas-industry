//! The gateway's answers as a caller sees them, kept in `tests/samples/` as
//! `{status, body}`: tehas-obeya copies them and reads each through its own
//! model client, so the two sides cannot drift apart unseen.
//! `UPDATE_OBEYA_SAMPLES=1 cargo test` writes them again; without it a
//! sample that differs fails its test.
//!
//! The gateway relays what a model server answers as it came, so most cases
//! are a fake server's answer passed through the gateway: what is recorded
//! is what the gateway sent on. The 503 of a pool with no server is the
//! gateway's own.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;

use bytes::Bytes;
use gateway::config::Config;
use gateway::live::InFlight;
use gateway::proxy::Gateway;
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::{Request, Response};
use hyper_util::client::legacy::Client;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/samples");
const KEY: &str = "obeya-key-0123456789abcdef01234567";

/// Every sample, by name; the directory holds these and its README alone.
const ALL: &[&str] = &[
    "gateway.429.json",
    "gateway.503.json",
    "gateway.503.relayed.json",
    "gateway.length.json",
    "gateway.no-usage.json",
    "gateway.stop.json",
    "gateway.tools.object.json",
    "gateway.tools.string.json",
];

const USAGE: &str = r#""usage":{"prompt_tokens":120,"completion_tokens":8,"total_tokens":128}"#;

/// What the fake model server answers for `model`: its status and body.
fn reply(model: &str) -> (u16, String) {
    let choice = |message: &str, finish: &str| {
        format!(
            r#"{{"id":"c1","object":"chat.completion","created":1,"model":"chat","choices":[{{"index":0,"message":{message},"finish_reason":"{finish}"}}]"#
        )
    };
    match model {
        "stop" => (
            200,
            choice(
                r#"{"role":"assistant","content":"Ticket 431 waits for an answer."}"#,
                "stop",
            ) + &format!(",{USAGE}}}"),
        ),
        "tools-string" => (
            200,
            choice(
                r#"{"role":"assistant","content":null,"tool_calls":[{"id":"call-1","type":"function","function":{"name":"read_ticket","arguments":"{\"issue\":431}"}}]}"#,
                "tool_calls",
            ) + &format!(",{USAGE}}}"),
        ),
        // Some servers send the arguments as an object, not as text.
        "tools-object" => (
            200,
            choice(
                r#"{"role":"assistant","content":null,"tool_calls":[{"id":"call-1","type":"function","function":{"name":"read_ticket","arguments":{"issue":431}}}]}"#,
                "tool_calls",
            ) + &format!(",{USAGE}}}"),
        ),
        "length" => (
            200,
            choice(
                r#"{"role":"assistant","content":"Ticket 431 waits for"}"#,
                "length",
            ) + &format!(",{USAGE}}}"),
        ),
        "no-usage" => (
            200,
            choice(
                r#"{"role":"assistant","content":"Ticket 431 waits for an answer."}"#,
                "stop",
            ) + "}",
        ),
        "busy-429" => (
            429,
            r#"{"error":{"message":"no free slot for \"chat\" within 20s","type":"rate_limit"}}"#
                .to_owned(),
        ),
        _ => (
            503,
            r#"{"error":{"message":"server overloaded","type":"server_busy"}}"#.to_owned(),
        ),
    }
}

async fn serve_reply(req: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let body = req.into_body().collect().await.unwrap().to_bytes();
    let asked: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let (status, text) = reply(asked["model"].as_str().unwrap_or_default());
    Ok(Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(text)))
        .unwrap())
}

async fn model_server() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (s, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let svc = hyper::service::service_fn(serve_reply);
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(s), svc)
                    .await;
            });
        }
    });
    addr
}

/// A gateway with pool `main` on `server` and pool `empty` on none, Obeya's
/// key a caller of each.
async fn gateway(server: SocketAddr) -> SocketAddr {
    let text = format!(
        r#"
listen = "127.0.0.1:0"
records = "/dev/null"
[[pool]]
name = "main"
servers = [{{ url = "http://{server}/v1" }}]
[[pool]]
name = "empty"
servers = []
[[caller]]
name = "obeya"
pool = "main"
key_env = "KEY"
[[caller]]
name = "obeya-empty"
pool = "empty"
key_env = "EMPTY"
"#
    );
    let config = Config::parse(&text, |v| match v {
        "KEY" => Some(KEY.into()),
        "EMPTY" => Some(format!("{KEY}-empty")),
        _ => None,
    })
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    tokio::spawn(Gateway::new(config, tx, InFlight::default()).serve(listener));
    addr
}

/// Obeya's call of `model` on `pool`, as its gateway client makes it, and
/// what the gateway answered.
async fn ask(gw: SocketAddr, pool: &str, key: &str, model: &str) -> Value {
    let asked = json!({
        "model": model, "stream": false, "max_tokens": 1024, "temperature": 0.2,
        "messages": [{"role": "user", "content": "What waits on ticket 431?"}],
    });
    let req = Request::builder()
        .method("POST")
        .uri(format!("http://{gw}/{pool}/v1/chat/completions"))
        .header("authorization", format!("Bearer {key}"))
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(asked.to_string())))
        .unwrap();
    let client = Client::builder(TokioExecutor::new()).build_http();
    let resp = client.request(req).await.unwrap();
    let status = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    json!({"status": status, "body": body})
}

fn check(name: &str, v: &Value) {
    assert!(ALL.contains(&name), "{name}: add it to ALL");
    let mut text = serde_json::to_string_pretty(v).unwrap();
    text.push('\n');
    let p = PathBuf::from(DIR).join(name);
    if std::env::var("UPDATE_OBEYA_SAMPLES").is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(DIR).unwrap();
        std::fs::write(&p, text).unwrap();
        return;
    }
    let kept = std::fs::read_to_string(&p).unwrap_or_else(|e| {
        panic!(
            "{}: {e}. Run the test with UPDATE_OBEYA_SAMPLES=1 to write it.",
            p.display()
        )
    });
    assert!(
        kept == text,
        "{} drifted from what the gateway answers. If the change is meant, run the test \
         with UPDATE_OBEYA_SAMPLES=1 and copy the samples into tehas-obeya.\n--- kept\n{kept}\n--- now\n{text}",
        p.display()
    );
}

#[tokio::test]
async fn the_samples_are_what_the_gateway_answers() {
    let gw = gateway(model_server().await).await;
    for (name, model) in [
        ("gateway.stop.json", "stop"),
        ("gateway.tools.string.json", "tools-string"),
        ("gateway.tools.object.json", "tools-object"),
        ("gateway.length.json", "length"),
        ("gateway.no-usage.json", "no-usage"),
        ("gateway.429.json", "busy-429"),
        ("gateway.503.relayed.json", "busy-503"),
    ] {
        let v = ask(gw, "main", KEY, model).await;
        // A relayed answer carries the server's status: the gateway
        // passes it on, it does not make one up.
        let (server, _) = reply(model);
        assert_eq!(
            v["status"].as_u64(),
            Some(u64::from(server)),
            "{name}: the gateway made its own {v:?}, not the server's {server}"
        );
        check(name, &v);
    }
    let empty = ask(gw, "empty", &format!("{KEY}-empty"), "chat").await;
    assert_eq!(
        empty["body"]["error"]["type"], "gateway",
        "the gateway's own"
    );
    check("gateway.503.json", &empty);
}

#[test]
fn the_directory_holds_every_sample_and_no_other() {
    let mut there: Vec<String> = std::fs::read_dir(DIR)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n != "README.md")
        .collect();
    there.sort();
    assert_eq!(
        there, ALL,
        "write the missing ones with UPDATE_OBEYA_SAMPLES=1"
    );
}
