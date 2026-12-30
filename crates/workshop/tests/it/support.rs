//! The fixtures and stubs the workshop's test files share.

use factory_read::{Cert, CertPin, HttpsRoad, KeyId, Keys, Pinned, Reader, Record, Writing};
use queue::{Item, State};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::Mutex;
use workshop_auth::Person;
use workshop_sessions::{Input, Sink};
use workshop_sync::Whose;
use workshop_sync::obeya::{AnnexKeys, Grant, Grants};

/// The factory most tests run.
pub const FACTORY: &str = "acme-web";
pub const REPO: &str = "acme/acme-web";
pub const LANDING: &str = "industry.example.org";
/// A factory the workshop knows, which Obeya is not on for.
pub const OFF: &str = "acme-api";
pub const OBEYA: &str = "http://obeya.tehas";
pub const OBEYA_KEY: &str = "obeya-key-not-real";

/// jules, as the store keeps what a press of theirs leaves.
pub const JULES: Whose<'_> = Whose {
    login: "jules",
    account: "id-jules",
};

/// `login` signed in, with the number the World gives their account.
pub fn person(login: &str, token: &str) -> Person {
    let number = format!("id-{login}");
    Person::signed_in(login.into(), number, token.into(), i64::MAX)
}

/// The good `handle` of a sign-in in a session's cookie, by both names that one
/// has. A cookie names nobody at the workshop's own doors.
pub fn cookie_of_a_handle(handle: &str) -> String {
    ["industry_session", "__Host-industry_session"]
        .map(|name| format!("{name}={handle}"))
        .join("; ")
}

/// The grants the rigs give Obeya: every one a person's route asks, so
/// a route's test meets the route and not a grant's refusal (#2271).
/// `factory.read` is left out: an annex reading as itself is its own test.
pub fn person_grants() -> Grants {
    Grants::of(Grant::ALL.into_iter().filter(|g| *g != Grant::FactoryRead))
}

/// The door's table as the rigs serve Obeya: its key and
/// [`person_grants`].
pub fn obeya_keys() -> AnnexKeys {
    AnnexKeys::new()
        .with_key("obeya".into(), OBEYA_KEY.into())
        .with_grants("obeya".into(), person_grants())
}

/// Stands in for the session: keeps what it is handed.
#[derive(Default)]
pub struct Double(pub Mutex<Vec<Input>>);

impl Sink for Double {
    fn input(&self, i: Input) {
        self.0.lock().unwrap().push(i);
    }
}

impl Double {
    pub fn got(&self) -> Vec<Input> {
        self.0.lock().unwrap().clone()
    }
}

/// A sink that drops what it is handed.
#[derive(Default)]
pub struct Quiet;

impl Sink for Quiet {
    fn input(&self, _: Input) {}
}

/// The text of a file of the pages, as the Interface keeps it: what a test
/// compares industry's own words and addresses with.
pub fn page_file(name: &str) -> String {
    let path = std::path::Path::new(workshop::ASSETS_DIR).join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The made-up GitHub app's key, the one fixture the served programs'
/// app-key secret reads.
pub fn app_key_pem() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/test-app-key.pem"),
    )
    .unwrap()
}

pub fn item(issue: u64, state: State) -> Item {
    Item {
        issue,
        title: format!("Issue {issue}"),
        state,
    }
}

pub fn seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .try_into()
        .unwrap()
}

pub fn seconds_now() -> i64 {
    net::now()
}

/// The fields of `base` with a `pad` string whose size makes the
/// serialized body exactly `want` bytes. The size gates refuse only past
/// their cap, so a boundary test needs the exact count: the cap passes
/// and the cap and one is refused, where an estimate past the cap would
/// also pass a gate that had slipped.
pub fn padded(mut base: Value, want: usize) -> Value {
    base["pad"] = json!("");
    let room = want - base.to_string().len();
    base["pad"] = json!("x".repeat(room));
    assert_eq!(base.to_string().len(), want, "the pad math");
    base
}

/// Sends a `POST` whose body comes late: `meanwhile` runs once the server
/// waits for it, and so after what it asks before the body. The status and the
/// body of the answer.
pub(crate) async fn post_late<S>(
    mut stream: S,
    (host, path): (&str, &str),
    headers: &[(&str, &str)],
    body: &str,
    meanwhile: impl FnOnce(),
) -> (u16, String)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut head = format!(
        "POST {path} HTTP/1.1\r\nhost: {host}\r\nconnection: close\r\n\
         expect: 100-continue\r\ncontent-length: {}\r\n",
        body.len()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    let whole = async {
        stream
            .write_all(format!("{head}\r\n").as_bytes())
            .await
            .unwrap();
        let wait = b"HTTP/1.1 100 Continue\r\n\r\n";
        let mut got = vec![0; wait.len()];
        stream.read_exact(&mut got).await.unwrap();
        assert_eq!(String::from_utf8_lossy(&got), String::from_utf8_lossy(wait));
        meanwhile();
        stream.write_all(body.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        answer
    };
    let answer = tokio::time::timeout(std::time::Duration::from_secs(20), whole);
    let answer = answer.await.expect("an answer in time");
    let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
    let (_, body) = answer.split_once("\r\n\r\n").unwrap();
    (status, body.to_owned())
}

/// How the host has a factory read: its record, and the keys of the workshop's
/// watch and console.
pub struct Reads(testing::TestDir);

/// The key of `reader`, made up, and its id.
pub fn read_key(reader: Reader) -> (KeyId, String) {
    let id = match reader {
        Reader::Watch => "0a1b2c30",
        Reader::Console => "0a1b2c31",
        Reader::Session => "0a1b2c32",
    };
    let key = format!("tehasr_{id}_{}key", "made-up_".repeat(5));
    (KeyId::new(id).unwrap(), key)
}

impl Reads {
    /// The record of `factory` says MCP, as each factory's first does.
    pub fn over_mcp(factory: &str) -> Reads {
        let reads = Reads(testing::TestDir::new("workshop-reads"));
        for folder in [reads.records(), reads.keys()] {
            std::fs::create_dir(&folder).unwrap();
            std::fs::set_permissions(&folder, PermissionsExt::from_mode(0o755)).unwrap();
        }
        let held = Writing::take_now(&reads.records(), factory).unwrap();
        Record::first_mcp(&held, factory_read::Before::NoKey, chrono::Utc::now()).unwrap();
        reads
    }

    pub fn records(&self) -> PathBuf {
        self.0.join("records")
    }

    pub fn keys(&self) -> PathBuf {
        self.0.join("keys")
    }

    /// `factory` as the watch reads it, with its MCP server at `url`.
    pub fn factory(&self, factory: &str, url: &str) -> factory_read::Factory {
        self.factory_of(Reader::Watch, factory, url)
    }

    /// The record of `factory` says MCP again.
    pub fn go_back_to_mcp(&self, factory: &str) {
        let held = Writing::take_now(&self.records(), factory).unwrap();
        let without = factory_read::Features::Without;
        Record::back_to_mcp(&held, without, chrono::Utc::now()).unwrap();
    }

    /// The same as `reader` reads it.
    pub fn factory_of(&self, reader: Reader, factory: &str, url: &str) -> factory_read::Factory {
        let mcp = (url.to_owned(), redact::Secret::new(testing::fake_mcp::KEY));
        let (records, keys) = (self.records(), self.keys());
        factory_read::Factory::new(records, factory, reader, keys, Some(mcp))
    }

    /// The record of `factory` says HTTPS from here on, at `fake`.
    pub fn go_over_https(&self, factory: &str, fake: &testing::FakeRead) {
        for reader in [Reader::Watch, Reader::Console] {
            let (id, key) = read_key(reader);
            let file = self.keys().join(reader.key_file(factory, &id));
            settings::write_atomic(&file, key.as_bytes(), 0o600).unwrap();
        }
        let now = chrono::DateTime::from_timestamp(seconds(), 0).unwrap();
        let cert = Cert {
            pin: CertPin::new(&fake.pin).unwrap(),
            made: now,
            ends: now + chrono::TimeDelta::days(30),
            certificate: String::new(),
        };
        let road = HttpsRoad {
            at: fake.at,
            pin: Some(Pinned::take(&cert, now).unwrap()),
            waiting: None,
            keys: Keys {
                watch: read_key(Reader::Watch).0,
                console: read_key(Reader::Console).0,
                session: read_key(Reader::Session).0,
            },
            compared: now,
        };
        let held = Writing::take_now(&self.records(), factory).unwrap();
        Record::https(factory, road).write(&held, now).unwrap();
    }
}
