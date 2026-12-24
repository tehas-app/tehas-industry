//! The law of a gateway whose model listener is full while each of its calls
//! dials a slow model server at two addresses: the adapter listener beside it
//! still serves, and still reads the settings.
//!
//! That gateway is a process of its own with few descriptors: this test
//! again, told by [`CHILD`]. The callers and the model servers are here.

use super::rows_laws::{Pulled, ready_at, settle};
use super::*;
use gateway::proxy::Gateway;
use std::net::Ipv6Addr;
use std::process::{Child, Command};
use std::time::Instant;
use tokio::net::TcpSocket;

/// The folder the child serves from.
const CHILD: &str = "GATEWAY_FULL_LAWS_CHILD";
/// The child's descriptors. With what it keeps for two model servers it takes
/// [`CALLS`] calls. Were each counted with two descriptors it would take 572,
/// which want 1716.
const DESCRIPTORS: usize = 1600;
const CALLS: usize = 381;
/// The callers' addresses, and the calls of each: more in all than the child
/// would take with two descriptors for each.
const FROM: u8 = 4;
const EACH: usize = 150;
/// Well under the time the child gives each model server.
const PROMPT: Duration = Duration::from_secs(2);
const KEY: &str = "sk-factory-a-0123456789-0123456789";

struct Stopped(Child);

impl Drop for Stopped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A port on which nothing answers a connection, at both loopback addresses,
/// with what keeps it so.
fn silent() -> (u16, Vec<Box<dyn std::any::Any>>) {
    for _ in 0..20 {
        let v4 = TcpSocket::new_v4().unwrap();
        v4.bind(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let port = v4.local_addr().unwrap().port();
        let v6 = TcpSocket::new_v6().unwrap();
        if v6.bind((Ipv6Addr::LOCALHOST, port).into()).is_err() {
            continue;
        }
        let mut kept: Vec<Box<dyn std::any::Any>> = Vec::new();
        for socket in [v4, v6] {
            let at = socket.local_addr().unwrap();
            kept.push(Box::new(socket.listen(0).unwrap()));
            // Its queue full, a listener lets the next one wait.
            while let Ok(s) = std::net::TcpStream::connect_timeout(&at, Duration::from_millis(200))
            {
                kept.push(Box::new(s));
            }
        }
        return (port, kept);
    }
    panic!("no port is free at both addresses");
}

/// The child: both listeners, each model server's name at two addresses. It
/// ends by itself if nobody ends it.
async fn child(dir: &Path) {
    let servers = std::fs::read_to_string(dir.join("servers")).unwrap();
    let config = gateway::config::Config::parse(&servers, |_| Some(KEY.to_owned())).unwrap();
    let both = net::Resolver::new(|_| {
        Box::pin(async {
            let all: [SocketAddr; 2] =
                [(Ipv6Addr::LOCALHOST, 0).into(), ([127, 0, 0, 1], 0).into()];
            Ok(Box::new(all.into_iter()) as net::Addrs)
        })
    });
    let model = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let adapter = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = [&model, &adapter].map(|l| l.local_addr().unwrap().to_string());
    let (records, _kept) = tokio::sync::mpsc::unbounded_channel();
    let live = gateway::live::InFlight::default();
    tokio::spawn(Gateway::with_resolver(config, records, live, &both).serve(model));
    tokio::spawn(serve(ready_at(dir), adapter));
    std::fs::write(dir.join("at.new"), at.join("\n")).unwrap();
    std::fs::rename(dir.join("at.new"), dir.join("at")).unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_are_read_while_each_call_dials_two_addresses() {
    if let Some(dir) = std::env::var_os(CHILD) {
        return child(Path::new(&dir)).await;
    }
    let run = Pulled::new(&[pin_of("a")]);
    let (one, _one) = silent();
    let (two, _two) = silent();
    std::fs::write(
        run.dir.join("servers"),
        format!(
            "listen = \"127.0.0.1:0\"\nrecords = \"unused\"\n[[pool]]\nname = \"main\"\n\
             servers = [{{ url = \"http://model.test:{one}/v1\" }}, \
             {{ url = \"http://model.test:{two}/v1\" }}]\n\
             [[caller]]\nname = \"factory-a\"\npool = \"main\"\nkey_env = \"KEY\"\n"
        ),
    )
    .unwrap();
    let started = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("ulimit -Sn {DESCRIPTORS} && exec \"$0\" \"$@\""))
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "--nocapture"])
        .arg("adapter::tests::full_laws::the_settings_are_read_while_each_call_dials_two_addresses")
        .env(CHILD, run.dir.path())
        .spawn();
    let gw = Stopped(started.unwrap());
    let end = Instant::now() + Duration::from_secs(20);
    let at = loop {
        if let Ok(at) = std::fs::read_to_string(run.dir.join("at")) {
            break at;
        }
        assert!(Instant::now() < end, "the gateway never listened");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let (model, adapter) = at.split_once('\n').unwrap();
    let (model, adapter): (SocketAddr, SocketAddr) =
        (model.parse().unwrap(), adapter.parse().unwrap());
    let open = || {
        let of = format!("/proc/{}/fd", gw.0.id());
        std::fs::read_dir(of).unwrap().count()
    };

    let mut held = Vec::new();
    for from in 1..=FROM {
        for _ in 0..EACH {
            let s = TcpSocket::new_v4().unwrap();
            s.bind(([127, 0, 0, from], 0).into()).unwrap();
            let mut s = s.connect(model).await.unwrap();
            let ask = format!(
                "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n\
                 authorization: Bearer {KEY}\r\ncontent-length: 2\r\n\r\n{{}}"
            );
            // One past the limit may be closed already.
            let _ = s.write_all(ask.as_bytes()).await;
            held.push(s);
        }
    }
    // Each call dials the second address 300 ms after the first, and holds
    // both for five seconds.
    let end = Instant::now() + PROMPT;
    while open() < 3 * CALLS && Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(600)).await;
    let full = open();
    assert!(full >= 3 * CALLS, "{full} descriptors open");

    settle(&run.settings(), &[pin_of("b")], None);
    run.rows_written();
    let as_b = client(&[&version::TLS13], Some("b"), ALPN_H1);
    let got = tokio::time::timeout(PROMPT, send(adapter, as_b, GOOD)).await;
    let still = open();
    assert!(
        matches!(&got, Ok(Ok(answer)) if answer.starts_with("HTTP/1.1 ")),
        "{got:?} with {still} of {DESCRIPTORS} descriptors open"
    );
    assert!(still >= 3 * CALLS, "{still} descriptors open at the end");
    let as_a = client(&[&version::TLS13], Some("a"), ALPN_H1);
    refused_in_handshake(&send(adapter, as_a, GOOD).await);
    drop(held);
}
