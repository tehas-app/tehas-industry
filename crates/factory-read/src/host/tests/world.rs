//! Factories of the tests' own: their commands, their read port with TLS and
//! the folder of the readers' keys, and a way to cut the host off at each step.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};

use chrono::{DateTime, TimeDelta, Utc};
use factory_api::factory::{Backend, Output};
use redact::Secret;
use serde_json::json;
use testing::TestDir;
use testing::fake_mcp::{self, Script};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;
use tokio_rustls::TlsAcceptor;

use super::super::channel::key_name;
use super::super::{Asked, Host, KeyPlace, Mark, PlaceFault};
use crate::client::tests::server::Pair;
use crate::client::tests::{answer, pin_text};
use crate::commands::{CertPin, KeyId};
use crate::pin::Pinned;
use crate::reads::Factory;
use crate::record::{HttpsRoad, Keys, Reader, Record, RecordError, Road};
use crate::time;
use crate::writing::Writing;

pub(super) const NAME: &str = "acme-web";
pub(super) const REPO: &str = "example/acme-web";

/// This host's mark. The factory's keys are of its making.
pub(super) fn mark() -> Mark {
    Mark::of(&"0".repeat(32)).unwrap()
}

/// The names of its keys at the factory.
pub(super) fn names() -> [String; 3] {
    Reader::ALL.map(|reader| key_name(&mark(), reader))
}

/// A certificate of a factory.
pub(super) struct Made {
    pub(super) pair: Pair,
    pub(super) made: DateTime<Utc>,
    pub(super) ends: DateTime<Utc>,
}

impl Made {
    pub(super) fn pin(&self) -> CertPin {
        CertPin::new(&pin_text(&self.pair)).unwrap()
    }
}

/// A key at a factory.
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) rights: String,
    pub(super) state: &'static str,
    pub(super) made: DateTime<Utc>,
    pub(super) ends: DateTime<Utc>,
}

impl Row {
    pub(super) fn key(&self) -> String {
        key(&self.id)
    }
}

/// The made-up key with the id `id`.
pub(super) fn key(id: &str) -> String {
    format!("tehasr_{id}_{id}{}", "made-up_".repeat(4) + "key")
}

/// What stands at a factory, and how it lies.
pub(super) struct State {
    pub(super) certs: Vec<Made>,
    pub(super) current: Option<usize>,
    pub(super) next: Option<usize>,
    /// The certificate that the port shows, when that is not the current one.
    pub(super) shows: Option<usize>,
    pub(super) keys: Vec<Row>,
    pub(super) word: &'static str,
    pub(super) written: Option<DateTime<Utc>>,
    /// How far its clock is ahead, in seconds.
    pub(super) ahead: i64,
    /// The commands it ran, their arguments joined.
    pub(super) ran: Vec<String>,
    /// What it prints in place of an answer to the command that begins so.
    pub(super) lies: Vec<(&'static str, Lie)>,
    /// What its port answers in place of its status.
    pub(super) says: Option<(&'static str, String)>,
    /// How long what it makes is good, in days.
    pub(super) life: i64,
    /// Ids of keys that somebody else removes just after a list named them.
    pub(super) going: Vec<String>,
    /// Its store of keys is lost with the next removal, which names no key.
    pub(super) loses: bool,
    is_lost: bool,
    /// The keys that its port was sent.
    pub(super) sent: Vec<String>,
}

#[derive(Clone)]
pub(super) enum Lie {
    Prints(String),
    Exits(i32),
    NotRun,
    /// The host's own way ended its side at its bound.
    TimedOut,
    /// The host's own way read no further than its bound.
    TooLong,
    /// A signal ended it.
    Killed,
    Never,
}

pub(super) struct World {
    pub(super) name: String,
    pub(super) repo: String,
    pub(super) at: std::net::SocketAddr,
    first: u32,
    state: Mutex<State>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for World {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub(super) fn real_now() -> DateTime<Utc> {
    DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap()
}

impl World {
    pub(super) fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// A factory with one certificate and a key for each reader, all made ten
    /// days ago and good for eighty more.
    async fn start(name: &str, repo: &str, first: u32) -> Arc<World> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        let (made, ends) = (
            real_now() - TimeDelta::days(10),
            real_now() + TimeDelta::days(80),
        );
        let rights = ["status,events", "status,runs,logs", "status,events,runs"];
        let keys = names().into_iter().zip(rights).zip(first..);
        let keys = keys.map(|((name, rights), id)| Row {
            id: format!("{id:08x}"),
            name,
            rights: rights.to_owned(),
            state: "good",
            made,
            ends,
        });
        let state = State {
            certs: vec![Made {
                pair: Pair::make(),
                made,
                ends,
            }],
            current: Some(0),
            next: None,
            shows: None,
            keys: keys.collect(),
            word: "good",
            written: Some(real_now()),
            ahead: 0,
            ran: Vec::new(),
            lies: Vec::new(),
            says: None,
            life: 90,
            going: Vec::new(),
            loses: false,
            is_lost: false,
            sent: Vec::new(),
        };
        Arc::new_cyclic(|world: &std::sync::Weak<World>| {
            let served = world.clone();
            let task = tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let Some(world) = served.upgrade() else {
                        return;
                    };
                    tokio::spawn(async move { world.serve(stream).await });
                }
            });
            World {
                name: name.to_owned(),
                repo: repo.to_owned(),
                at,
                first,
                state: Mutex::new(state),
                task,
            }
        })
    }

    async fn serve(&self, stream: tokio::net::TcpStream) {
        let config = {
            let state = self.state();
            let Some(shown) = state.shows.or(state.current) else {
                return;
            };
            state.certs[shown].pair.config()
        };
        let Ok(mut tls) = TlsAcceptor::from(Arc::new(config)).accept(stream).await else {
            return;
        };
        let mut request = Vec::new();
        let mut some = [0; 4096];
        while !request.ends_with(b"\r\n\r\n") {
            match tls.read(&mut some).await {
                Ok(n @ 1..) => request.extend_from_slice(&some[..n]),
                _ => return,
            }
        }
        let request = String::from_utf8(request).unwrap();
        let key = request
            .lines()
            .find_map(|l| l.split_once("Bearer ").map(|(_, key)| key.to_owned()));
        let said = self.answers(key.unwrap_or_default());
        let _ = tls.write_all(&said).await;
        let _ = tls.shutdown().await;
    }

    fn answers(&self, key: String) -> Vec<u8> {
        let mut state = self.state();
        let good = state
            .keys
            .iter()
            .any(|k| k.key() == key && k.state == "good" && k.rights.contains("status"));
        state.sent.push(key);
        if let Some((status, body)) = &state.says {
            return answer(status, body.as_bytes());
        }
        if !good {
            return answer("401 Unauthorized", b"{}");
        }
        answer("200 OK", status_of(&self.repo).as_bytes())
    }

    /// What a command prints and its exit status.
    fn command(&self, line: &str) -> (i32, String) {
        let mut state = self.state();
        let now = real_now() + TimeDelta::seconds(state.ahead);
        let words: Vec<&str> = line.split(' ').collect();
        let after = |word: &str| {
            let at = words.iter().position(|w| *w == word).unwrap();
            words[at + 1].to_owned()
        };
        let cert = |of: &Made| {
            json!({"pin": of.pin().as_str(), "made": time::text(of.made),
                   "ends": time::text(of.ends), "certificate": "made up"})
        };
        let answer = match (words[0], words[1]) {
            ("api", _) => json!({"api": 1, "tehas": "v2.4.0", "repo": self.repo,
                                 "features": [crate::FEATURE]}),
            ("read-cert", "show") => {
                let mut shown = json!({"api": 1, "now": time::text(now),
                                       "state": {"word": state.word}});
                if let Some(written) = state.written {
                    shown["state"]["written"] = json!(time::text(written));
                }
                for (field, which) in [("current", state.current), ("next", state.next)] {
                    if let Some(which) = which {
                        shown[field] = cert(&state.certs[which]);
                    }
                }
                shown
            }
            ("read-cert", "make") => {
                let new = state.next.is_none() || words.contains(&"--replace");
                if new {
                    let ends = now + TimeDelta::days(state.life);
                    let pair = Pair::make();
                    state.certs.push(Made {
                        pair,
                        made: now,
                        ends,
                    });
                    state.next = Some(state.certs.len() - 1);
                }
                let mut made = cert(&state.certs[state.next.unwrap()]);
                made["api"] = json!(1);
                made["as"] = json!("next");
                made["new"] = json!(new);
                made
            }
            ("read-cert", "switch") => {
                let to = after("--to");
                let is = |which: Option<usize>| {
                    which.is_some_and(|w| state.certs[w].pin().as_str() == to)
                };
                let switched = match (is(state.next), is(state.current)) {
                    (true, _) => {
                        state.current = state.next.take();
                        true
                    }
                    (_, true) => false,
                    _ => return (1, String::new()),
                };
                json!({"api": 1, "switched": switched, "pin": to})
            }
            ("read-key", "list") => {
                let rows = state.keys.iter().map(|k| {
                    json!({"state": k.state, "id": k.id, "name": k.name,
                           "rights": k.rights.split(',').collect::<Vec<_>>(),
                           "made": time::text(k.made), "ends": time::text(k.ends)})
                });
                let mut list = json!({"api": 1, "keys": rows.collect::<Vec<_>>()});
                if state.is_lost {
                    list["unlisted"] = json!({"word": "list-lost", "step": "any"});
                }
                // One that was taken out is in the one list that finds it.
                let going = std::mem::take(&mut state.going);
                let stays = |k: &Row| k.state != "removed" && !going.contains(&k.id);
                state.keys.retain(stays);
                list
            }
            ("read-key", "make") => {
                let made = state.ran.iter().filter(|l| l.contains("read-key make"));
                let id = self.first + 0x100 + u32::try_from(made.count()).unwrap();
                let row = Row {
                    id: format!("{id:08x}"),
                    name: after("--name"),
                    rights: after("--rights"),
                    state: "good",
                    made: now,
                    ends: now + TimeDelta::days(state.life),
                };
                state.keys.push(row.clone());
                json!({"api": 1, "id": row.id, "name": row.name, "key": row.key(),
                       "rights": row.rights.split(',').collect::<Vec<_>>(), "sameName": 1,
                       "made": time::text(row.made), "ends": time::text(row.ends)})
            }
            ("read-key", "remove") => {
                let id = words[2];
                if state.loses {
                    state.is_lost = true;
                    state.keys.clear();
                }
                let gone: Vec<_> = state.keys.iter().filter(|k| k.id == id).cloned().collect();
                state.keys.retain(|k| k.id != id);
                let gone = gone.iter().map(|k| json!({"id": k.id, "name": k.name}));
                json!({"api": 1, "removed": gone.collect::<Vec<_>>()})
            }
            ("read", "confirm") => {
                (state.word, state.written) = ("good", Some(now));
                return (0, "confirmed".to_owned());
            }
            _ => return (64, String::new()),
        };
        (0, answer.to_string())
    }

    /// A key of this host's for `reader` lands now, by a make that nobody waits for
    /// any more.
    pub(super) fn lands_late(&self, reader: Reader) {
        self.has_key(reader, &format!("{:08x}", self.first + 0xfff), "good");
    }

    /// A key of this host's for `reader` with the id `id` is there, in `state`.
    pub(super) fn has_key(&self, reader: Reader, id: &str, state: &'static str) {
        let row = Row {
            id: id.to_owned(),
            name: key_name(&mark(), reader),
            rights: "status".to_owned(),
            state,
            made: real_now(),
            ends: real_now() + TimeDelta::days(90),
        };
        self.state().keys.push(row);
    }

    /// How many of its commands began with `begin`.
    pub(super) fn count(&self, begin: &str) -> usize {
        let state = self.state();
        state.ran.iter().filter(|l| l.starts_with(begin)).count()
    }
}

/// A whole status of the factory of `repo`.
pub(super) fn status_of(repo: &str) -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../testing/fixtures/read");
    let text = std::fs::read(folder.join("status.full.json")).unwrap();
    let mut sample: serde_json::Value = serde_json::from_slice(&text).unwrap();
    sample["answer"]["repo"] = json!(repo);
    sample["answer"].to_string()
}

/// Cuts the host off at the step with a number: from there on it hears
/// nothing more.
#[derive(Default)]
pub(super) struct Cut {
    at: AtomicUsize,
    steps: AtomicUsize,
    reached: Notify,
}

impl Cut {
    async fn step(&self) {
        let step = self.steps.fetch_add(1, SeqCst) + 1;
        if step == self.at.load(SeqCst) {
            self.reached.notify_one();
            std::future::pending::<()>().await;
        }
    }

    /// Runs `work` until its step `at`, or to its end.
    pub(super) async fn at<T>(&self, at: usize, work: impl Future<Output = T>) -> Option<T> {
        self.steps.store(0, SeqCst);
        self.at.store(at, SeqCst);
        let done = tokio::select! {
            done = work => Some(done),
            () = self.reached.notified() => None,
        };
        self.at.store(0, SeqCst);
        done
    }
}

/// The factories, the folder of the records and that of the keys.
pub(super) struct Bench {
    dir: TestDir,
    pub(super) worlds: Vec<Arc<World>>,
    pub(super) cut: Cut,
    /// How far the host's clock is ahead, in seconds.
    pub(super) ahead: Arc<AtomicI64>,
    /// Whether each step at the keys' place hangs, and how many seconds each
    /// step and each command takes.
    pub(super) stuck: AtomicBool,
    pub(super) slow: AtomicU64,
    /// Files that each list of the place names too, whoever asks.
    pub(super) strays: Mutex<Vec<String>>,
    /// The files whose keys left the place.
    pub(super) taken: Mutex<Vec<String>>,
    mcp: fake_mcp::Fake,
}

impl Backend for Bench {
    async fn run(&self, factory: &str, args: &[String]) -> std::io::Result<Output> {
        let world = self.worlds.iter().find(|w| w.name == factory).unwrap();
        self.takes_its_time().await;
        self.cut.step().await;
        let line = args.join(" ");
        let lie = {
            let state = world.state();
            let lie = state.lies.iter().find(|(begin, _)| line.starts_with(begin));
            lie.map(|(_, lie)| lie.clone())
        };
        let (status, printed) = match lie {
            None => {
                let (status, printed) = world.command(&line);
                (Some(status), printed)
            }
            Some(Lie::Prints(text)) => (Some(0), text),
            Some(Lie::Exits(status)) => (Some(status), "\u{1b}[2J".to_owned()),
            Some(Lie::Killed) => (None, String::new()),
            Some(Lie::NotRun) => return Err(std::io::Error::other("\u{1b}[2J")),
            Some(Lie::TooLong) => return Err(std::io::ErrorKind::FileTooLarge.into()),
            Some(Lie::TimedOut) => return Err(std::io::ErrorKind::TimedOut.into()),
            Some(Lie::Never) => std::future::pending().await,
        };
        world.state().ran.push(line);
        self.cut.step().await;
        Ok(Output {
            status,
            stdout: printed.into_bytes(),
            stderr: "\u{1b}]0;made up\u{7}".to_owned(),
            stderr_bytes: 0,
        })
    }
}

impl KeyPlace for Bench {
    async fn list(&self, _: Reader, factory: &str) -> Result<Vec<String>, PlaceFault> {
        self.place_step().await;
        self.cut.step().await;
        let mut names = names_in(&self.keys());
        names.retain(|name| {
            let staged = name.ends_with(".part");
            if staged {
                std::fs::remove_file(self.keys().join(name)).unwrap();
            }
            !staged && name.starts_with(&format!("{factory}."))
        });
        names.extend(self.strays.lock().unwrap().iter().cloned());
        Ok(names)
    }

    async fn watch_key(&self, file: &str) -> Result<Secret, PlaceFault> {
        self.cut.step().await;
        self.taken.lock().unwrap().push(file.to_owned());
        self.key_in(file).map(Secret::new)
    }

    async fn holds(&self, _: Reader, file: &str, id: &KeyId) -> Result<(), PlaceFault> {
        match self.key_in(file)? == key(id.as_str()) {
            true => Ok(()),
            false => Err(PlaceFault::Damaged),
        }
    }

    async fn put(&self, _: Reader, file: &str, key: &Secret) -> Result<(), PlaceFault> {
        self.place_step().await;
        self.cut.step().await;
        let staged = self.keys().join(format!("{file}.part"));
        files::write_atomic(&staged, key.expose().as_bytes(), 0o600).unwrap();
        self.cut.step().await;
        std::fs::rename(staged, self.keys().join(file)).unwrap();
        self.cut.step().await;
        Ok(())
    }

    async fn remove(&self, _: Reader, file: &str) -> Result<(), PlaceFault> {
        self.place_step().await;
        self.cut.step().await;
        let _ = std::fs::remove_file(self.keys().join(file));
        self.cut.step().await;
        Ok(())
    }
}

pub(super) fn names_in(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let names = entries.map(|e| e.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.collect();
    names.sort();
    names
}

impl Bench {
    /// One factory whose record is sound and was compared a day ago.
    pub(super) async fn new() -> Bench {
        Bench::of(&[(NAME, REPO)]).await
    }

    pub(super) async fn of(factories: &[(&str, &str)]) -> Bench {
        let dir = TestDir::new("factory-read-host");
        for folder in ["records", "keys"] {
            std::fs::create_dir(dir.join(folder)).unwrap();
            let mode = PermissionsExt::from_mode(0o755);
            std::fs::set_permissions(dir.join(folder), mode).unwrap();
        }
        let mut worlds = Vec::new();
        for ((name, repo), n) in factories.iter().zip(1..) {
            worlds.push(World::start(name, repo, n * 0x10000).await);
        }
        let bench = Bench {
            dir,
            worlds,
            cut: Cut::default(),
            ahead: Arc::default(),
            stuck: AtomicBool::default(),
            slow: AtomicU64::default(),
            strays: Mutex::default(),
            taken: Mutex::default(),
            mcp: fake_mcp::start(Script::default()),
        };
        for world in &bench.worlds {
            for (reader, row) in Reader::ALL.into_iter().zip(&world.state().keys) {
                let file = reader.key_file(&world.name, &KeyId::new(&row.id).unwrap());
                files::write_atomic(&bench.keys().join(file), row.key().as_bytes(), 0o600).unwrap();
            }
            bench.record_as_it_is(world);
        }
        bench
    }

    pub(super) fn records(&self) -> PathBuf {
        self.dir.join("records")
    }

    pub(super) fn keys(&self) -> PathBuf {
        self.dir.join("keys")
    }

    pub(super) fn dir(&self) -> &Path {
        &self.dir
    }

    /// The first factory.
    pub(super) fn world(&self) -> &World {
        &self.worlds[0]
    }

    /// Writes the record of `world` with its current certificate and keys.
    pub(super) fn record_as_it_is(&self, world: &World) {
        let state = world.state();
        let cert = &state.certs[state.current.unwrap()];
        let id = |n: usize| KeyId::new(&state.keys[n].id).unwrap();
        let road = HttpsRoad {
            at: world.at,
            pin: Pinned::kept(cert.pin(), cert.ends, real_now()),
            waiting: None,
            keys: Keys {
                watch: id(0),
                console: id(1),
                session: id(2),
            },
            compared: real_now() - TimeDelta::days(1),
        };
        let held = Writing::take_now(&self.records(), &world.name).unwrap();
        // Each factory of a host is read by MCP first.
        match Record::first_mcp(&held, crate::Before::NoKey, real_now()) {
            Ok(()) | Err(RecordError::Stands) => {}
            Err(e) => panic!("{e}"),
        }
        let record = Record::https(&world.name, road);
        record.write(&held, real_now()).unwrap();
    }

    /// The certificate and the keys of the first factory are due.
    pub(super) fn all_due(&self) {
        let (made, ends) = (
            real_now() - TimeDelta::days(70),
            real_now() + TimeDelta::days(20),
        );
        {
            let mut state = self.world().state();
            (state.certs[0].made, state.certs[0].ends) = (made, ends);
            for key in &mut state.keys {
                (key.made, key.ends) = (made, ends);
            }
        }
        self.record_as_it_is(self.world());
    }

    async fn takes_its_time(&self) {
        let slow = std::time::Duration::from_secs(self.slow.load(SeqCst));
        if !slow.is_zero() {
            tokio::time::sleep(slow).await;
        }
    }

    async fn place_step(&self) {
        if self.stuck.load(SeqCst) {
            std::future::pending::<()>().await;
        }
        self.takes_its_time().await;
    }

    /// What a file of the keys holds, looked at inside the place.
    fn key_in(&self, file: &str) -> Result<String, PlaceFault> {
        let file = self.keys().join(file);
        let about = std::fs::metadata(&file).map_err(|_| PlaceFault::Missing)?;
        if about.permissions().mode() & 0o777 != 0o600 {
            return Err(PlaceFault::Open);
        }
        Ok(std::fs::read_to_string(file).unwrap())
    }

    pub(super) fn host(&self) -> Host<'_, Bench, Bench> {
        self.host_of(self, mark())
    }

    /// The host with the mark `mark`, whose factories are asked by `backend`.
    pub(super) fn host_of<'a, B: Backend + Sync>(
        &'a self,
        backend: &'a B,
        mark: Mark,
    ) -> Host<'a, B, Bench> {
        let mut host = Host::new(&self.records(), backend, self, mark);
        let ahead = Arc::clone(&self.ahead);
        host.clock = Arc::new(move || Utc::now() + TimeDelta::seconds(ahead.load(SeqCst)));
        host
    }

    pub(super) fn asked(&self) -> Asked<'_> {
        self.asked_of(0)
    }

    pub(super) fn asked_of(&self, n: usize) -> Asked<'_> {
        Asked {
            name: &self.worlds[n].name,
            repo: &self.worlds[n].repo,
            at: None,
        }
    }

    pub(super) fn road(&self) -> HttpsRoad {
        match Record::read(&self.records(), NAME, real_now())
            .unwrap()
            .road()
        {
            Road::Https(road) => road.clone(),
            Road::Mcp => panic!("the record says MCP"),
        }
    }

    /// The pins that the record trusts, a waiting one among them.
    pub(super) fn pins(&self) -> Vec<Pinned> {
        self.road().pins().cloned().collect()
    }

    /// The record's own bytes.
    pub(super) fn written(&self, factory: &str) -> Vec<u8> {
        std::fs::read(self.records().join(factory).join("record.json")).unwrap()
    }

    /// The first factory as `reader` reads it, who has a key of its MCP server
    /// too.
    pub(super) fn reader(&self, reader: Reader) -> Factory {
        let mcp = Some((self.mcp.url.clone(), Secret::new(fake_mcp::KEY)));
        Factory::new(self.records(), NAME, reader, self.keys(), mcp)
    }

    /// Each reader reads the status by the record, with its own key.
    pub(super) async fn readers_read(&self, when: &str) {
        for reader in Reader::ALL {
            let factory = self.reader(reader);
            let read = factory.reads().unwrap().status().await;
            assert!(read.is_ok(), "{when}: {reader:?}: {:?}", read.err());
        }
        self.asked_no_mcp(when);
    }

    /// Nothing went to an MCP server that would have answered.
    pub(super) fn asked_no_mcp(&self, when: &str) {
        let seen = self.mcp.seen();
        assert!(seen.is_empty(), "{when}: MCP was asked: {seen:?}");
    }

    /// The record, the factory and the folder of the keys name one certificate
    /// and one key for each reader, and nothing is left over.
    pub(super) async fn is_settled(&self, when: &str) {
        let road = self.road();
        {
            let state = self.world().state();
            let current = state.certs[state.current.unwrap()].pin();
            let pin = road.pin.as_ref().map(|p| p.pin().clone());
            assert_eq!(
                (pin, road.waiting),
                (Some(current), None),
                "{when}: the pins"
            );
            assert_eq!(state.next, None, "{when}: a certificate waits");
            let mut keys: Vec<_> = state.keys.iter().map(|k| (&*k.name, &*k.id)).collect();
            keys.sort();
            let ids = Reader::ALL.map(|r| road.keys.of(r).as_str().to_owned());
            let names = names();
            let names = names.iter().map(|n| &**n);
            let mut own: Vec<_> = names.zip(ids.iter().map(|i| &**i)).collect();
            own.sort();
            assert_eq!(keys, own, "{when}: the keys at the factory");
        }
        let mut own = Reader::ALL.map(|r| r.key_file(NAME, road.keys.of(r)));
        own.sort();
        assert_eq!(names_in(&self.keys()), own, "{when}: the keys' files");
        let age = real_now() - road.compared;
        assert!(age < TimeDelta::minutes(2), "{when}: compared {age} ago");
        self.readers_read(when).await;
    }
}
