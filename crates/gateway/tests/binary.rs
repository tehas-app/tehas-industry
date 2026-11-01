//! The gateway as a host runs it: what `main` wires together that no library
//! test can see.

use std::io::Write;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;

const KEY: &str = "sk-factory-a-0123456789-0123456789";
/// More than `live::EVERY`, so a file has its chance to change.
const PATIENCE: Duration = Duration::from_secs(20);

/// An empty directory for one test.
fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("gateway-binary-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A config file in `dir` naming `records`, listening on `listen` and with
/// `server` as the pool's model server.
fn config(dir: &Path, records: &Path, listen: SocketAddr, server: SocketAddr) -> PathBuf {
    let path = dir.join("gateway.toml");
    let text = format!(
        r#"
listen = "{listen}"
records = "{}"
[[pool]]
name = "main"
servers = [{{ url = "http://{server}/v1" }}]
[[caller]]
name = "factory-a"
pool = "main"
key_env = "KEY"
"#,
        records.display()
    );
    std::fs::write(&path, text).unwrap();
    path
}

fn gateway(config: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_industry-gateway"));
    c.arg("--config").arg(config).env("KEY", KEY);
    c
}

/// A running gateway, stopped however the test ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap()
}

/// Start a gateway and connect to it. Another process can take the free port
/// first, which ends the gateway, so that tries again on another.
fn start(dir: &Path, records: &Path, server: SocketAddr) -> (Running, TcpStream) {
    for _ in 0..5 {
        let listen = free_port();
        let path = config(dir, records, listen, server);
        let mut gw = Running(gateway(&path).stderr(Stdio::null()).spawn().unwrap());
        let deadline = Instant::now() + PATIENCE;
        while Instant::now() < deadline && gw.0.try_wait().unwrap().is_none() {
            if let Ok(socket) = TcpStream::connect(listen) {
                return (gw, socket);
            }
            sleep(Duration::from_millis(10));
        }
    }
    panic!("the gateway never listened");
}

/// Wait for `path` to hold JSON that passes `check`. The file is replaced
/// whole, so what is read is always all of one.
fn until(path: &Path, check: impl Fn(&Value) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        if let Ok(text) = std::fs::read_to_string(path)
            && check(&serde_json::from_str(&text).unwrap())
        {
            return;
        }
        sleep(Duration::from_millis(20));
    }
    panic!(
        "{} never came right: {:?}",
        path.display(),
        std::fs::read_to_string(path)
    );
}

#[test]
fn a_records_file_of_the_in_flight_name_stops_the_gateway_and_leaves_nothing() {
    for name in ["live.json", "live.json.tmp"] {
        let d = dir(&format!("refused-{name}"));
        let records = d.join(name);
        let unused = free_port();
        let path = config(&d, &records, unused, unused);
        let out = gateway(&path).output().unwrap();
        assert_eq!(out.status.code(), Some(78), "{name}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("in-flight"), "{stderr}");
        assert!(!records.exists(), "{name} was made");
        assert!(!d.join("live.json").exists(), "{name}: the writer ran");
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[test]
fn the_gateway_writes_what_is_in_flight_beside_its_records() {
    let d = dir("writes");
    let records = d.join("records.jsonl");
    let live = d.join("live.json");
    // Nothing accepts, so a request forwarded here waits for its answer.
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let (gw, mut socket) = start(&d, &records, server.local_addr().unwrap());
    until(&live, |v| v["in_flight"] == serde_json::json!([]));

    let body = r#"{"model":"m"}"#;
    write!(
        socket,
        "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n\
         authorization: Bearer {KEY}\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    until(&live, |v| {
        v["in_flight"][0]["caller"] == "factory-a"
            && v["in_flight"][0]["pool"] == "main"
            && v["in_flight"][0]["model"] == "m"
            && v["in_flight"][0]["requests"] == 1
    });

    drop(gw);
    std::fs::remove_dir_all(&d).unwrap();
}
