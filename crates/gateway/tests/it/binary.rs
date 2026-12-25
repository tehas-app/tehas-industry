//! The gateway as a host runs it: what `main` wires together that no library
//! test can see.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::Value;
use testing::{TestDir, free_port};

const KEY: &str = "sk-factory-a-0123456789-0123456789";
/// Too short to be a key.
const SHORT: &str = "sk-factory-c";
/// A key that two callers hold.
const TWICE: &str = "sk-twice-0123456789-0123456789-0123";
/// More than `live::EVERY`, so a file has its chance to change.
const PATIENCE: Duration = Duration::from_secs(20);

/// An empty directory for one test.
fn dir(name: &str) -> TestDir {
    TestDir::new(&format!("gateway-binary-{name}"))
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
    c.env("KEY_SHORT", SHORT).env("KEY_TWICE", TWICE);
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

/// Start a gateway and connect to it. Another process can take the free port
/// first, which ends the gateway, so that tries again on another.
///
/// A connection alone does not show the gateway listens: the process that
/// took the port answers it too. The gateway starts writing `live.json` only
/// once it holds its port, so the file is waited for before connecting.
fn start(dir: &Path, records: &Path, server: SocketAddr) -> (Running, TcpStream) {
    start_with(dir, records, server, "")
}

/// [`start`] with `callers` added to the config, and what the gateway says
/// in `said.txt` of `dir`.
fn start_with(
    dir: &Path,
    records: &Path,
    server: SocketAddr,
    callers: &str,
) -> (Running, TcpStream) {
    let live = records.with_file_name("live.json");
    for _ in 0..5 {
        let _ = std::fs::remove_file(&live);
        let listen = SocketAddr::from(([127, 0, 0, 1], free_port()));
        let path = config(dir, records, listen, server);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, text + callers).unwrap();
        let said = std::fs::File::create(dir.join("said.txt")).unwrap();
        let mut gw = Running(gateway(&path).stderr(said).spawn().unwrap());
        let deadline = Instant::now() + PATIENCE;
        while Instant::now() < deadline && gw.0.try_wait().unwrap().is_none() {
            if live.exists() {
                let socket = TcpStream::connect(listen).unwrap();
                assert!(gw.0.try_wait().unwrap().is_none(), "the gateway stopped");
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
    let d = dir("refused-live.json");
    let records = d.join("live.json");
    let unused = SocketAddr::from(([127, 0, 0, 1], free_port()));
    let path = config(&d, &records, unused, unused);
    let out = gateway(&path).output().unwrap();
    assert_eq!(out.status.code(), Some(78));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("in-flight"), "{stderr}");
    assert!(!records.exists(), "the writer ran");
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
}

/// A rotation must not rename over an older records file. Every name the
/// gateway could pick for the next 30 s is taken, so it has to pick a later
/// one. A probe in `main` that never finds a name taken renames over one of
/// them.
#[test]
fn a_rotation_moves_past_every_name_that_is_taken() {
    let d = dir("rotates");
    let records = d.join("records.jsonl");
    // Full already, so the first record rotates it. The file is sparse.
    let full = std::fs::File::create(&records).unwrap();
    full.set_len(gateway::records::ROTATE_BYTES).unwrap();
    drop(full);

    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    std::thread::spawn(move || {
        for socket in server.incoming() {
            let Ok(mut socket) = socket else { return };
            let _ = socket.read(&mut [0; 4096]);
            let _ = socket.write_all(
                b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\n\
                  content-length: 2\r\nconnection: close\r\n\r\n{}",
            );
        }
    });
    let (gw, mut socket) = start(&d, &records, address);

    let from = chrono::Utc::now();
    let mut taken: Vec<PathBuf> = Vec::new();
    for ms in 0..30_000 {
        let at = from + chrono::TimeDelta::milliseconds(ms);
        let name = format!("records-{}.jsonl", at.format("%Y%m%dT%H%M%S%.3fZ"));
        taken.push(d.join(name));
    }
    for path in &taken {
        std::fs::write(path, "").unwrap();
    }

    let body = r#"{"model":"m"}"#;
    write!(
        socket,
        "POST /main/v1/chat/completions HTTP/1.1\r\nhost: gw\r\n\
         authorization: Bearer {KEY}\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    // The full file is renamed away and a new one begun.
    let deadline = Instant::now() + PATIENCE;
    while std::fs::metadata(&records).map_or(true, |m| m.len() >= gateway::records::ROTATE_BYTES) {
        assert!(Instant::now() < deadline, "the records were never rotated");
        sleep(Duration::from_millis(20));
    }
    drop(gw);

    for path in &taken {
        let len = std::fs::metadata(path).unwrap().len();
        assert_eq!(len, 0, "{} was renamed over", path.display());
    }
    let rotated: Vec<PathBuf> = std::fs::read_dir(&*d)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| std::fs::metadata(p).unwrap().len() == gateway::records::ROTATE_BYTES)
        .collect();
    assert_eq!(rotated.len(), 1, "{rotated:?}");
    assert!(rotated[0] > taken[taken.len() - 1], "{rotated:?}");
}

/// The gateway makes its gaps file and the file's lock, 0600, when it
/// starts, so a first gap only appends (#2170).
#[test]
fn a_start_with_no_gaps_file_makes_it_and_its_lock() {
    use std::os::unix::fs::PermissionsExt;
    let d = dir("gaps-made");
    let records = d.join("records.jsonl");
    let server = SocketAddr::from(([127, 0, 0, 1], free_port()));
    let (_gw, _socket) = start(d.path(), &records, server);
    let gaps = records.with_file_name("gaps.jsonl");
    assert!(gaps.is_file(), "no {}", gaps.display());
    let lock = records.with_file_name("gaps.jsonl.lock");
    let mode = std::fs::metadata(&lock).map(|m| m.permissions().mode() & 0o777);
    assert_eq!(mode.ok(), Some(0o600), "{}", lock.display());
}

/// A gaps file that cannot be made stops the gateway before it listens: a
/// gap it could not keep would be lost (#2170).
#[test]
fn a_gaps_file_that_cannot_be_made_stops_the_gateway() {
    let d = dir("gaps-refused");
    let records = d.join("records.jsonl");
    // A directory where the file should be: it cannot be opened to append.
    std::fs::create_dir(records.with_file_name("gaps.jsonl")).unwrap();
    let unused = SocketAddr::from(([127, 0, 0, 1], free_port()));
    let path = config(&d, &records, unused, unused);
    let mut gw = Running(gateway(&path).stderr(Stdio::piped()).spawn().unwrap());
    let deadline = Instant::now() + PATIENCE;
    let status = loop {
        if let Some(status) = gw.0.try_wait().unwrap() {
            break Some(status);
        }
        if Instant::now() > deadline {
            break None;
        }
        sleep(Duration::from_millis(20));
    };
    let mut stderr = String::new();
    if status.is_some() {
        gw.0.stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
    }
    assert_eq!(status.and_then(|s| s.code()), Some(78), "{stderr}");
    assert!(stderr.contains("gaps.jsonl"), "{stderr}");
}

/// The gateway starts without the callers that have no usable key, and names
/// each with its variable, never with what the variable holds (#3318).
#[test]
fn a_start_names_each_caller_it_leaves_out() {
    let d = dir("left-out");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let callers: String = [
        ("factory-b", "KEY_UNSET"),
        ("factory-c", "KEY_SHORT"),
        ("factory-d", "KEY_TWICE"),
        ("factory-e", "KEY_TWICE"),
    ]
    .map(|(name, var)| format!("[[caller]]\nname = {name:?}\npool = \"main\"\nkey_env = {var:?}\n"))
    .concat();
    let records = d.join("records.jsonl");
    let at = server.local_addr().unwrap();
    let (_gw, _socket) = start_with(&d, &records, at, &callers);
    let said = std::fs::read_to_string(d.join("said.txt")).unwrap();
    let refused = "its model calls are refused until the key is right and the gateway starts again";
    for why in [
        "caller factory-b: KEY_UNSET is not set",
        "caller factory-c: KEY_SHORT is shorter than 32 characters",
        "caller factory-d: its key is also that of caller factory-e",
        "caller factory-e: its key is also that of caller factory-d",
    ] {
        let line = format!("{why}: {refused}");
        assert!(said.lines().any(|l| l == line), "{said}");
    }
    assert!(!said.contains("factory-a"), "{said}");
    assert!(!said.contains(KEY) && !said.contains(SHORT), "{said}");
    assert!(!said.contains(&TWICE[..6]), "{said}");
    assert!(!said.contains(NOBODY), "{said}");
}

/// What the gateway says when it left out every caller.
const NOBODY: &str = "no caller is served: every model call is refused";

/// A gateway that left out every caller says so in one line of its own. One
/// with no caller in its settings left nobody out.
#[test]
fn a_start_that_leaves_out_every_caller_says_so() {
    let d = dir("nobody");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let path = config(
        &d,
        &d.join("records.jsonl"),
        SocketAddr::from(([127, 0, 0, 1], 0)),
        server.local_addr().unwrap(),
    );
    let text = std::fs::read_to_string(&path).unwrap();
    let (none, _) = text.split_once("[[caller]]").unwrap();
    for (text, lines) in [
        (text.replace("\"KEY\"", "\"KEY_UNSET\""), 1),
        (none.to_owned(), 0),
    ] {
        std::fs::write(&path, text).unwrap();
        // A folder where the records belong ends the start after its words.
        let _ = std::fs::create_dir(d.join("records.jsonl"));
        let out = gateway(&path).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(
            said.lines().filter(|l| *l == NOBODY).count(),
            lines,
            "{said}"
        );
        assert_eq!(out.status.code(), Some(78), "{said}");
    }
}

const TOKEN: &str = "INDUSTRY_MODEL_TOKEN_MAIN";

/// The end of a start of the example, its one model server asking for
/// [`TOKEN`], with `--secrets secrets` and `d` as its working folder: its
/// code and what it said.
fn start_with_secrets(d: &TestDir, secrets: &Path) -> (Option<i32>, String) {
    let repo = d.join("settings");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    testing::copy_example(&example, &repo, settings::adapter_cert_set);
    let toml = repo.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let server = format!("[{{ url = \"https://m.example.org/v1\", token_env = \"{TOKEN}\" }}]");
    let asks = text.replace("\nservers = []\n", &format!("\nservers = {server}\n"));
    assert_ne!(asks, text);
    std::fs::write(&toml, asks).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_industry-gateway"));
    c.current_dir(d.path()).arg("--repo").arg(&repo);
    c.arg("--secrets").arg(secrets);
    let out = c.arg("--records").arg(d.join("records.jsonl")).output();
    let out = out.unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    (out.status.code(), said)
}

/// The line that asks for `name`, with the command that sets it.
fn wanted(name: &str) -> String {
    format!("it wants {name}: printf '%s' \"$VALUE\" | sudo industry secrets set {name}\n")
}

/// What a unit with no credentials gives: `--secrets ""` and no file (#3112).
#[test]
fn a_start_with_no_secrets_names_each_it_wants_and_stops_with_78() {
    let d = dir("no-secrets");
    let (code, said) = start_with_secrets(&d, Path::new(""));
    assert_eq!(code, Some(78), "{said}");
    for name in ["INDUSTRY_ADAPTER_APP_KEY", TOKEN] {
        assert!(said.contains(&wanted(name)), "{name}: {said}");
    }
    let front = "the gateway's secrets: ";
    assert!(said.lines().all(|l| l.starts_with(front)), "{said}");
    assert!(!said.contains("is not set"), "it cannot know that: {said}");
}

#[test]
fn a_start_that_lacks_one_name_says_its_command_and_no_value() {
    let d = dir("one-secret");
    let held = format!("INDUSTRY_GATEWAY_KEY_ACME_WEB={KEY}\n");
    std::fs::write(d.join("industry.env"), held).unwrap();
    let (code, said) = start_with_secrets(&d, d.path());
    assert_eq!(code, Some(78), "{said}");
    for name in ["INDUSTRY_ADAPTER_APP_KEY", TOKEN] {
        assert!(said.contains(&wanted(name)), "{name}: {said}");
    }
    assert!(!said.contains("INDUSTRY_GATEWAY_KEY_ACME_WEB"), "{said}");
    assert!(!said.contains(KEY), "a value was said");
}

#[test]
fn a_secrets_file_that_does_not_read_is_not_told_as_missing() {
    let d = dir("unread-secrets");
    std::fs::create_dir(d.join("industry.env")).unwrap();
    let (code, said) = start_with_secrets(&d, d.path());
    assert_eq!(code, Some(78), "{said}");
    assert!(said.starts_with("the gateway's secrets: "), "{said}");
    assert!(!said.contains("it wants"), "{said}");
    assert!(!said.contains("systemd gave"), "{said}");
}
