//! The gateway's listeners serve within limits: the model listener's own
//! (`net::serve`, whose laws are that crate's), and the adapter listener
//! beside it in the same process.
//!
//! The gateway of the first test is a process of its own on loopback, with
//! a small number of descriptors, and is stopped with its test.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gateway::config::Config;
use gateway::live::InFlight;
use gateway::proxy::Gateway;
use net::{CONNECTIONS_LEAST, HEAD_TIME, MODEL_EACH, MODEL_MOST};
use testing::{Port, TestDir, standing};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpSocket};
use tokio::sync::mpsc;

const PATIENCE: Duration = Duration::from_secs(20);
/// The descriptors that gateway is given: what it keeps, its model servers'
/// share included, leaves the model listener 20 connections.
const DESCRIPTORS: usize = 580;
/// Its model servers, which nothing calls.
const SERVERS: [&str; 4] = ["a", "b", "c", "d"];
/// More connections than it has descriptors for.
const MANY: usize = 620;
/// More descriptors than it has open with the half of those 20 that one
/// address may take, and fewer than it would have if the files', the model
/// servers' or the adapter listener's share were left out.
const OPEN: usize = 36;
/// How long the adapter listener has for its first bytes: well under each
/// time the gateway gives a client, so an answer in it did not wait for a
/// place to be freed by one of those.
const PROMPT: Duration = Duration::from_secs(3);

struct Running {
    child: Child,
    model: SocketAddr,
    adapter: SocketAddr,
    _dir: TestDir,
    _ports: [Port; 2],
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The example's gateway with both listeners on loopback.
fn start(name: &str) -> Running {
    for _ in 0..5 {
        let dir = TestDir::new(&format!("gateway-limits-{name}"));
        let ports = [Port::hold(), Port::hold()];
        let [model, adapter] = [ports[0].at(), ports[1].at()];
        let repo = dir.join("settings");
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
        testing::copy_example(&example, &repo, settings::adapter_cert_set);
        let toml = repo.join("industry.toml");
        let text = std::fs::read_to_string(&toml)
            .unwrap()
            .replace(
                "listen = \"192.0.2.1:8480\"",
                &format!("listen = \"{model}\""),
            )
            .replace("\"192.0.2.1:8481\"", &format!("\"{adapter}\""));
        let pair = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/adapter");
        let text: String = text
            .lines()
            .map(|l| match l.split_once(" = ") {
                Some(("servers", _)) => {
                    let of = |s| format!("{{ url = \"http://127.0.0.1:9/{s}/v1\" }}");
                    format!("servers = [{}]\n", SERVERS.map(of).join(", "))
                }
                Some(("adapter_name", _)) => "adapter_name = \"localhost\"\n".to_owned(),
                Some(("adapter_cert", _)) => {
                    format!("adapter_cert = {:?}\n", pair.join("server.pem"))
                }
                Some(("adapter_cert_key", _)) => {
                    format!("adapter_cert_key = {:?}\n", pair.join("server.key"))
                }
                _ => format!("{l}\n"),
            })
            .collect();
        std::fs::write(&toml, text).unwrap();
        std::fs::write(
            dir.join("industry.env"),
            "INDUSTRY_GATEWAY_KEY_ACME_WEB=sk-factory-a-0123456789-0123456789\n",
        )
        .unwrap();
        let mut c = Command::new("/bin/sh");
        c.args([
            "-c",
            &format!("ulimit -n {DESCRIPTORS} && exec \"$0\" \"$@\""),
        ])
        .arg(env!("CARGO_BIN_EXE_industry-gateway"))
        .arg("--repo")
        .arg(&repo)
        .arg("--secrets")
        .arg(dir.path())
        .arg("--records")
        .arg(dir.join("records.jsonl"))
        .stdin(Stdio::null())
        .stderr(std::fs::File::create(dir.join("said")).unwrap())
        .process_group(0);
        let mut run = Running {
            child: c.spawn().unwrap(),
            model,
            adapter,
            _dir: dir,
            _ports: ports,
        };
        let end = Instant::now() + PATIENCE;
        while Instant::now() < end && run.child.try_wait().unwrap().is_none() {
            // Its own word and an answer: another program may have the port.
            let said = std::fs::read_to_string(run._dir.join("said")).unwrap();
            if said.contains(&format!("adapter listener: localhost on {adapter}\n"))
                && matches!(greeted(adapter), Ok(HANDSHAKE))
            {
                return run;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        eprintln!(
            "{}",
            std::fs::read_to_string(run._dir.join("said")).unwrap()
        );
    }
    panic!("the gateway never listened");
}

/// The first byte the adapter listener answers a TLS greeting with, or why
/// none came. A connection alone shows nothing: the host takes it before
/// the program does.
fn greeted(adapter: SocketAddr) -> std::io::Result<u8> {
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(rustls::RootCertStore::empty())
    .with_no_client_auth();
    let name = "gw.example.org".try_into().unwrap();
    let mut tls = rustls::ClientConnection::new(Arc::new(config), name).unwrap();
    let mut socket = TcpStream::connect(adapter)?;
    socket.set_read_timeout(Some(PROMPT))?;
    tls.write_tls(&mut socket)?;
    let mut first = [0; 1];
    socket.read_exact(&mut first)?;
    Ok(first[0])
}

/// The first byte of a TLS handshake record.
const HANDSHAKE: u8 = 0x16;

#[test]
fn the_adapter_listener_serves_while_the_model_listener_is_at_its_limit() {
    let gw = start("both");
    assert_eq!(greeted(gw.adapter).unwrap(), HANDSHAKE, "before");
    let held: Vec<TcpStream> = (0..MANY)
        .map(|_| {
            let mut s = TcpStream::connect(gw.model).unwrap();
            // Waiting for the rest of its head. A connection closed already
            // is no error here.
            let _ = write!(s, "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n");
            s
        })
        .collect();
    std::thread::sleep(Duration::from_millis(500));
    let open = std::fs::read_dir(format!("/proc/{}/fd", gw.child.id()))
        .unwrap()
        .count();
    assert!(open < OPEN, "{open} descriptors open");
    let answer = greeted(gw.adapter);
    assert!(
        matches!(answer, Ok(HANDSHAKE)),
        "{answer:?} with {open} of {DESCRIPTORS} descriptors open"
    );
    drop(held);
}

/// 580 is well over what it needs to count by, and too few for all.
#[test]
fn a_gateway_with_fewer_connections_than_its_most_says_so_once() {
    let gw = start("fewer");
    let said = std::fs::read_to_string(gw._dir.join("said")).unwrap();
    let line = format!(
        "gateway: {DESCRIPTORS} descriptors, so at most 20 connections at once, not {MODEL_MOST}"
    );
    assert_eq!(said.lines().filter(|l| *l == line).count(), 1, "{said}");
}

const KEY: &str = "sk-factory-a-0123456789-0123456789";

/// The model listener in this process, with no model server.
async fn model() -> SocketAddr {
    model_with("").await
}

/// The same with `servers`, as the pool's list has them.
async fn model_with(servers: &str) -> SocketAddr {
    let text = format!(
        "listen = \"127.0.0.1:0\"\nrecords = \"unused\"\n\
         [[pool]]\nname = \"main\"\nservers = [{servers}]\n\
         [[caller]]\nname = \"factory-a\"\npool = \"main\"\nkey_env = \"KEY\"\n"
    );
    let config = Config::parse(&text, |_| Some(KEY.to_owned())).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let (records, _) = mpsc::unbounded_channel();
    tokio::spawn(Gateway::new(config, records, InFlight::default()).serve(listener));
    at
}

async fn from(ip: [u8; 4], to: SocketAddr) -> tokio::net::TcpStream {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind(SocketAddr::from((ip, 0))).unwrap();
    socket.connect(to).await.unwrap()
}

/// Everything `s` reads until the other side closes, which must be at the
/// time the clock shows, or [`PROMPT`] after it.
async fn all_of(s: &mut tokio::net::TcpStream) -> String {
    let mut got = Vec::new();
    let end = standing(tokio::time::timeout(PROMPT, s.read_to_end(&mut got))).await;
    assert!(end.is_ok(), "still open");
    String::from_utf8(got).unwrap()
}

/// What `s` reads first after it sent `ask`.
async fn answer(s: &mut tokio::net::TcpStream, ask: &str) -> String {
    let mut buf = [0; 1024];
    let n = standing(tokio::time::timeout(PROMPT, async {
        s.write_all(ask.as_bytes()).await.unwrap();
        s.read(&mut buf).await
    }));
    let n = n.await.expect("no answer").unwrap();
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[tokio::test(start_paused = true)]
async fn a_models_caller_has_a_time_for_its_head() {
    let at = model().await;
    let mut s = from([127, 0, 0, 1], at).await;
    s.write_all(b"POST /main/v1/chat/completions HTTP/1.1\r\n")
        .await
        .unwrap();
    // The callers are taken in their order, so the time of the first runs
    // once a later one has its answer.
    let mut later = from([127, 0, 0, 1], at).await;
    let got = answer(&mut later, "GET / HTTP/1.1\r\nhost: gw\r\n\r\n").await;
    assert!(got.starts_with("HTTP/1.1 "), "{got:?}");
    let early = tokio::time::timeout(HEAD_TIME - PROMPT, s.read(&mut [0; 1])).await;
    assert!(early.is_err(), "before its time: {early:?}");
    tokio::time::sleep(2 * PROMPT).await;
    assert_eq!(all_of(&mut s).await, "");
}

/// A client in front of the gateway keeps a connection idle for up to two
/// minutes and may send its next call at any time of them.
#[tokio::test(start_paused = true)]
async fn a_models_caller_may_call_again_on_a_connection_two_minutes_old() {
    let mut s = from([127, 0, 0, 1], model().await).await;
    for _ in 0..3 {
        let ask = format!(
            "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n\
             authorization: Bearer {KEY}\r\ncontent-length: 2\r\n\r\n{{}}"
        );
        let got = answer(&mut s, &ask).await;
        assert!(got.contains("the pool has no model server"), "{got:?}");
        tokio::time::sleep(Duration::from_secs(121)).await;
    }
}

/// A call refused for its key is over with its answer, whatever body it
/// said would come.
#[tokio::test(start_paused = true)]
async fn a_call_with_no_key_is_over_with_its_answer() {
    let mut s = from([127, 0, 0, 1], model().await).await;
    s.write_all(
        b"POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\ncontent-length: 9\r\n\r\n",
    )
    .await
    .unwrap();
    let got = all_of(&mut s).await;
    assert!(got.starts_with("HTTP/1.1 401 "), "{got}");
}

#[tokio::test(start_paused = true)]
async fn one_address_at_its_limit_leaves_the_others_their_places() {
    let each = MODEL_EACH.expect("a number for one address");
    let at = model().await;
    let ask = format!(
        "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n\
         authorization: Bearer {KEY}\r\ncontent-length: 2\r\n\r\n{{}}"
    );
    // The connection, kept open after its answer, and what it read.
    let asked = async |ip| {
        let mut s = from(ip, at).await;
        let got = answer(&mut s, &ask).await;
        (s, got)
    };
    let served = "the pool has no model server";
    let mut held = Vec::new();
    let refused = loop {
        let (s, got) = asked([127, 0, 0, 1]).await;
        if !got.contains(served) {
            break got;
        }
        held.push(s);
        assert!(held.len() <= each, "more than the address's most");
    };
    let (head, body) = refused.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 503 "), "{head}");
    assert!(head.contains("\r\ncontent-type: application/problem+json\r\n"));
    assert!(head.contains(&format!("\r\ncontent-length: {}\r\n", body.len())));
    let body: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["type"], "urn:tehas:industry:unavailable");
    assert_eq!(body["status"], 503);
    // Fewer where this process has few descriptors, and never next to none.
    assert!(held.len() >= CONNECTIONS_LEAST / 2, "{}", held.len());
    let (_s, got) = asked([127, 0, 0, 2]).await;
    assert!(got.contains(served), "{got}");
}

/// After many calls at once, 32 connections to the model server are kept
/// for the next ones and the others are closed.
#[tokio::test(start_paused = true)]
async fn the_connections_kept_idle_to_a_model_server_have_a_number() {
    const CALLS: usize = 40;
    const KEPT: usize = 32;
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("{{ url = \"http://{}/v1\" }}", server.local_addr().unwrap());
    let (ended, mut ends) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        // Every call is there before the first answer, so each has a
        // connection of its own.
        let all = Arc::new(tokio::sync::Barrier::new(CALLS));
        loop {
            let (mut s, _) = server.accept().await.unwrap();
            let (all, ended) = (Arc::clone(&all), ended.clone());
            tokio::spawn(async move {
                let mut buf = [0; 4096];
                assert!(s.read(&mut buf).await.unwrap() > 0);
                all.wait().await;
                let answer = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                              content-length: 2\r\n\r\n{}";
                s.write_all(answer.as_bytes()).await.unwrap();
                while s.read(&mut buf).await.is_ok_and(|n| n > 0) {}
                ended.send(()).unwrap();
            });
        }
    });
    let at = model_with(&url).await;
    let mut calls = Vec::new();
    for _ in 0..CALLS {
        let mut s = from([127, 0, 0, 1], at).await;
        let ask = format!(
            "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\nconnection: close\r\n\
             authorization: Bearer {KEY}\r\ncontent-length: 2\r\n\r\n{{}}"
        );
        s.write_all(ask.as_bytes()).await.unwrap();
        calls.push(s);
    }
    for s in &mut calls {
        let got = all_of(s).await;
        assert!(got.starts_with("HTTP/1.1 200 "), "{got}");
    }
    for n in 0..CALLS - KEPT {
        let end = standing(tokio::time::timeout(PROMPT, ends.recv())).await;
        assert!(end.is_ok(), "only {n} closed");
    }
    let more = tokio::time::timeout(PROMPT, ends.recv()).await;
    assert!(more.is_err(), "more closed");
}
