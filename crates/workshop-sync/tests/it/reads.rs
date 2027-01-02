//! How a factory is read, as the host and the factory leave it for the
//! workshop: a record, the workshop's keys, and the factory's two doors.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use chrono::{DateTime, TimeDelta, Utc};
use factory_read::{
    Cert, CertPin, Factory, Features, HttpsRoad, KeyId, Keys, Pinned, Reader, Record, Writing,
};
use testing::{FakeRead, TestDir, fake_mcp};

/// The records and the keys of one factory.
pub struct Host {
    dir: TestDir,
    name: String,
}

fn id(reader: Reader) -> KeyId {
    let id = match reader {
        Reader::Watch => "0a1b2c30",
        Reader::Console => "0a1b2c31",
        Reader::Session => "0a1b2c32",
    };
    KeyId::new(id).unwrap()
}

/// A made-up key of `reader`.
pub fn key(reader: Reader) -> String {
    format!("tehasr_{}_{}key", id(reader).as_str(), "made-up_".repeat(5))
}

/// The time `ago` before now, in whole seconds as a record has it.
fn before(ago: TimeDelta) -> DateTime<Utc> {
    DateTime::from_timestamp((Utc::now() - ago).timestamp(), 0).unwrap()
}

impl Host {
    /// The host of `name` with the watch's key placed and no record yet.
    pub fn new(name: &str) -> Host {
        let host = Host {
            dir: TestDir::new("workshop-reads"),
            name: name.to_owned(),
        };
        for folder in [host.records(), host.keys()] {
            std::fs::create_dir(&folder).unwrap();
            std::fs::set_permissions(&folder, PermissionsExt::from_mode(0o755)).unwrap();
        }
        host.place(Reader::Watch);
        host
    }

    /// The same with a record that says MCP, as each factory's first does.
    pub fn over_mcp(name: &str) -> Host {
        let host = Host::new(name);
        Record::first_mcp(&host.hold(), factory_read::Before::NoKey, Utc::now()).unwrap();
        host
    }

    fn records(&self) -> PathBuf {
        self.dir.join("records")
    }

    fn keys(&self) -> PathBuf {
        self.dir.join("keys")
    }

    fn hold(&self) -> Writing {
        Writing::take_now(&self.records(), &self.name).unwrap()
    }

    /// The file with the key of `reader`.
    pub fn key_file(&self, reader: Reader) -> PathBuf {
        self.keys().join(reader.key_file(&self.name, &id(reader)))
    }

    pub fn place(&self, reader: Reader) {
        settings::write_atomic(&self.key_file(reader), key(reader).as_bytes(), 0o600).unwrap();
    }

    /// The record says HTTPS from here on, with the pin and the port of `fake`.
    pub fn goes_over_https(&self, fake: &FakeRead) {
        self.trusts(fake.at, &fake.pin);
    }

    /// The same with `pin`, whatever the port shows.
    pub fn trusts(&self, at: std::net::SocketAddr, pin: &str) {
        self.writes(at, pin, TimeDelta::zero(), TimeDelta::days(30));
    }

    /// The same with a certificate that ended an hour ago.
    pub fn trusted(&self, fake: &FakeRead) {
        // One that ends within days is not taken, so it was taken before.
        let ago = TimeDelta::days(20);
        self.writes(fake.at, &fake.pin, ago, ago - TimeDelta::hours(1));
    }

    /// The record of a pin that was taken `ago` and lasts `lasts` from then.
    fn writes(&self, at: std::net::SocketAddr, pin: &str, ago: TimeDelta, lasts: TimeDelta) {
        let made = before(ago);
        let cert = Cert {
            pin: CertPin::new(pin).unwrap(),
            made,
            ends: made + lasts,
            certificate: String::new(),
        };
        let road = HttpsRoad {
            at,
            pin: Some(Pinned::take(&cert, made).unwrap()),
            waiting: None,
            keys: Keys {
                watch: id(Reader::Watch),
                console: id(Reader::Console),
                session: id(Reader::Session),
            },
            compared: before(TimeDelta::zero()),
        };
        let record = Record::https(&self.name, road);
        record.write(&self.hold(), Utc::now()).unwrap();
    }

    /// The factory has no read interface any more, and the record says MCP.
    pub fn goes_back_to_mcp(&self) {
        Record::back_to_mcp(&self.hold(), Features::Without, Utc::now()).unwrap();
    }

    /// The record's own file.
    pub fn record(&self) -> PathBuf {
        Record::file(&self.records(), &self.name)
    }

    /// The factory as the workshop's watch reads it, with the MCP server at
    /// `url` beside its interface.
    pub fn factory(&self, url: &str) -> Factory {
        let mcp = (url.to_owned(), redact::Secret::new(fake_mcp::KEY));
        Factory::new(
            self.records(),
            &self.name,
            Reader::Watch,
            self.keys(),
            Some(mcp),
        )
    }
}

/// The factory's own sample of the refusal `kind`.
pub fn refusal(kind: &str) -> serde_json::Value {
    let api = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/tehas/api");
    let text = std::fs::read(api.join(format!("read-problem.{kind}.json"))).unwrap();
    serde_json::from_slice(&text).unwrap()
}

/// The two answers of the sample `name` that a factory gives of the same
/// facts: over HTTPS and over MCP.
pub fn sampled(name: &str) -> (serde_json::Value, serde_json::Value) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../testing/fixtures/read");
    let text = std::fs::read(folder.join(format!("{name}.json"))).unwrap();
    let sample: serde_json::Value = serde_json::from_slice(&text).unwrap();
    (sample["answer"].clone(), sample["mcp"].clone())
}
