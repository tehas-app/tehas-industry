//! A host with its workshop and factories of the tests' own: each factory has its
//! commands, its user's units and a read port with TLS that is open while its
//! read server runs. The host can be ended at any step, as when the process is
//! killed.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::process::Command;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use provision::Ids;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::runtime::Handle;
use tokio_rustls::TlsAcceptor;

use super::leaving::{BRIDGE, FENCE, ended, mark, path, workshop};
use factory_api::factory::{Backend, Output};
use provision::UserName;
use provision::create::Runner;
use provision::layout::{READ_FORWARD, READ_FORWARD_PORT, READ_PASS};

use super::*;
use crate::read::{Ask, Commands, SHOWN, Waits};

pub(super) const ACME: &str = "acme-web";
pub(super) const BETA: &str = "beta";
pub(super) const ON: &str = "--user enable --now tehas-read.service";

/// How a command ended, what it said, and what it asked.
pub(super) type Done = (Result<(), String>, Vec<String>, Vec<String>);

/// A certificate and its private key.
#[derive(Clone)]
pub(super) struct Pair {
    acceptor: TlsAcceptor,
    pub(super) pin: String,
}

impl Pair {
    pub(super) fn make() -> Pair {
        let dir = TestDir::new("industry-read-pair");
        let run = |line: &str| {
            let mut sh = Command::new("sh");
            let out = sh.args(["-ec", line]).current_dir(&*dir).output().unwrap();
            assert!(out.status.success(), "openssl");
            out.stdout
        };
        run(
            "openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes \
             -days 90 -subj /CN=tehas-read -keyout key.pem -out cert.pem",
        );
        let pin = run("openssl x509 -in cert.pem -noout -pubkey >pub.pem; \
             openssl pkey -pubin -in pub.pem -outform DER -out pub.der; \
             openssl dgst -sha256 -binary pub.der");
        let cert = CertificateDer::from_pem_file(dir.join("cert.pem")).unwrap();
        let key = PrivateKeyDer::from_pem_file(dir.join("key.pem")).unwrap();
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = rustls::ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap();
        Pair {
            acceptor: TlsAcceptor::from(Arc::new(config)),
            pin: pin.iter().map(|b| format!("{b:02x}")).collect(),
        }
    }
}

/// One factory.
pub(super) struct Factory {
    /// What `tehas api` has among its features; none is a factory that does not
    /// answer at all.
    pub(super) features: Option<&'static str>,
    /// What its command prints in place of an answer on its release.
    pub(super) api: Option<&'static str>,
    /// Each of its commands ends with this status and does nothing, as when its machine
    /// is off. None within is a signal.
    pub(super) exits: Option<Option<i32>>,
    /// Whether its release has the commands for keys.
    pub(super) knows_keys: bool,
    pub(super) served: Option<Pair>,
    /// What its port shows, where that is another certificate.
    pub(super) shows: Option<Pair>,
    pub(super) keys: Vec<(String, String)>,
    pub(super) word: &'static str,
    pub(super) written: Option<DateTime<Utc>>,
    pub(super) is_set: bool,
    /// Its read server ends with this status when it is started.
    pub(super) ends_with: Option<i32>,
    pub(super) reasons: Vec<String>,
    pub(super) closed: bool,
    pub(super) runs: Option<tokio::task::JoinHandle<()>>,
    status: i32,
    pub(super) ran: Vec<String>,
    /// By which its certificates have their dates: they are the same at each look.
    since: DateTime<Utc>,
    /// The id of the key that it made last.
    made: u32,
}

impl Factory {
    pub(super) fn stop(&mut self) {
        if let Some(runs) = self.runs.take() {
            runs.abort();
        }
    }
}

pub(super) type Factories = Arc<Mutex<BTreeMap<String, Factory>>>;

fn open<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The step at which the host is ended, and how many there were.
#[derive(Clone, Default)]
pub(super) struct Cut {
    at: Arc<AtomicUsize>,
    steps: Arc<AtomicUsize>,
}

impl Cut {
    fn step(&self) {
        let step = self.steps.fetch_add(1, SeqCst) + 1;
        assert!(step != self.at.load(SeqCst), "the host is ended here");
    }
}

/// What happens beside a factory's command, once: it is given the command until it
/// says that it was the one.
type Hook = Box<dyn Fn(&Town, &str) -> bool + Send>;

pub(super) struct Town {
    _dir: TestDir,
    pub(super) l: Layout,
    pub(super) s: settings::Settings,
    pub(super) machines: FakeMachines,
    pub(super) factories: Factories,
    pub(super) at: BTreeMap<String, SocketAddr>,
    /// The files with keys in the workshop's container.
    pub(super) keys: Arc<Mutex<BTreeMap<String, String>>>,
    pub(super) cut: Cut,
    /// Each step in its order: the host's, a machine's and a factory's.
    pub(super) log: Arc<Mutex<Vec<String>>>,
    /// Whether the workshop's container reaches the forwarder.
    pub(super) is_reached: Arc<Mutex<bool>>,
    pub(super) before: Mutex<Option<Hook>>,
}

/// An address of this machine that no other test has.
fn address() -> Ipv4Addr {
    // One process may run all tests: 4094 for each, and 2048 processes. None is in the
    // half of 127.0.0.0/8 that others use.
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let own = 1 + NEXT.fetch_add(1, SeqCst) % 4094;
    let of = (1 << 23) | (std::process::id() % 2048) << 12 | own;
    Ipv4Addr::from(127 << 24 | of)
}

fn serve(name: String, at: SocketAddr, factories: Factories) -> tokio::task::JoinHandle<()> {
    let listener = TcpListener::bind(at).unwrap();
    listener.set_nonblocking(true).unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let shown = {
                let all = open(&factories);
                let f = &all[&name];
                f.shows.clone().or_else(|| f.served.clone())
            };
            let Some(shown) = shown else { continue };
            let (name, factories) = (name.clone(), factories.clone());
            tokio::spawn(async move {
                let Ok(mut tls) = shown.acceptor.accept(stream).await else {
                    return;
                };
                let (mut request, mut some) = (Vec::new(), [0; 4096]);
                while !request.ends_with(b"\r\n\r\n") {
                    match tls.read(&mut some).await {
                        Ok(n @ 1..) => request.extend_from_slice(&some[..n]),
                        _ => return,
                    }
                }
                let request = String::from_utf8(request).unwrap();
                let key = request.lines().find_map(|l| l.split_once("Bearer "));
                let key = key.map(|(_, key)| key.to_owned()).unwrap_or_default();
                let good = open(&factories)[&name]
                    .keys
                    .iter()
                    .any(|(id, _)| secret(id) == key);
                let (status, body) = match good {
                    true => ("200 OK", status_of(&name)),
                    false => ("401 Unauthorized", "{}".to_owned()),
                };
                let said = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = tls.write_all(said.as_bytes()).await;
                let _ = tls.shutdown().await;
            });
        }
    })
}

/// The key with the id `id`, whole.
pub(super) fn secret(id: &str) -> String {
    format!("tehasr_{id}_{}", "k".repeat(43))
}

fn status_of(name: &str) -> String {
    let file = "../testing/fixtures/read/status.full.json";
    let text = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
    let mut sample: serde_json::Value = serde_json::from_slice(&text).unwrap();
    sample["answer"]["repo"] = json!(format!("example-org/{name}"));
    sample["answer"].to_string()
}

fn text(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// What the factory's own command prints, and its exit status.
fn command(f: &mut Factory, words: &[&str]) -> (i32, String) {
    let day = |n| text(now() + chrono::TimeDelta::days(n));
    let answer = match words {
        ["api", ..] => match (f.api, f.features) {
            (Some(odd), _) => return (0, odd.to_owned()),
            (None, features) => json!({
                "api": 1, "tehas": "v2.4.0", "repo": "example-org/any",
                "features": features.unwrap_or_default().split(',').collect::<Vec<_>>(),
            }),
        },
        ["status", ..] => json!({
            "api": 1, "time": text(now()), "age": 0, "stale": false, "state": "warn",
            "reasons": f.reasons, "paused": {"local": false, "label": false},
            "limit": {"state": "none"}, "running": [],
        }),
        ["read-cert", "show", ..] => {
            let mut shown = json!({"api": 1, "now": text(now()), "state": {"word": f.word}});
            if let Some(written) = f.written {
                shown["state"]["written"] = json!(text(written));
            }
            if let Some(served) = &f.served {
                shown["current"] = json!({
                    "pin": served.pin, "made": text(f.since - chrono::TimeDelta::days(10)),
                    "ends": text(f.since + chrono::TimeDelta::days(80)), "certificate": "made up",
                });
            }
            shown
        }
        ["read-key", ..] if !f.knows_keys => return (64, String::new()),
        ["read-key", "list", ..] => {
            let rows = f.keys.iter().map(|(id, name)| {
                json!({"state": "good", "id": id, "name": name, "made": day(-1), "ends": day(89)})
            });
            let mut list = json!({"api": 1, "keys": rows.collect::<Vec<_>>()});
            if f.closed {
                list["closed"] = json!({"word": "log-lost", "step": "rm -rf everything"});
            }
            list
        }
        ["read-key", "make", "--name", name, ..] => {
            f.made += 1;
            let id = format!("{:08x}", f.made);
            f.keys.push((id.clone(), (*name).to_owned()));
            json!({"api": 1, "id": id, "key": secret(&id), "made": day(0), "ends": day(90)})
        }
        ["read-key", "remove", id, ..] => {
            let gone: Vec<_> = f.keys.iter().filter(|(k, _)| k == id).cloned().collect();
            f.keys.retain(|(k, _)| k != id);
            let gone = gone
                .iter()
                .map(|(id, name)| json!({"id": id, "name": name}));
            json!({"api": 1, "removed": gone.collect::<Vec<_>>()})
        }
        ["read", "confirm"] => {
            (f.word, f.written) = ("good", Some(now()));
            return (0, "confirmed".to_owned());
        }
        _ => return (64, String::new()),
    };
    (0, answer.to_string())
}

impl Backend for Town {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        let line = args.join(" ");
        let hook = open(&self.before).take();
        if let Some(hook) = hook.filter(|hook| !hook(self, &format!("{factory}: {line}"))) {
            *open(&self.before) = Some(hook);
        }
        self.cut.step();
        open(&self.log).push(format!("{factory}: tehas {line}"));
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        let (status, printed) = {
            let mut all = open(&self.factories);
            let f = all.get_mut(factory).unwrap();
            f.ran.push(line);
            if f.features.is_none() {
                return Err(io::Error::other("no answer"));
            }
            match f.exits {
                Some(status) => (status, String::new()),
                None => {
                    let (status, printed) = command(f, &words);
                    (Some(status), printed)
                }
            }
        };
        self.cut.step();
        Ok(Output {
            status,
            stdout: printed.into_bytes(),
            stderr: String::new(),
            stderr_bytes: 0,
        })
    }
}

impl Runner for Town {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        Runner::run(self, program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.cut.step();
        open(&self.log).push(format!("{program} {}", args.join(" ")));
        self.cut.step();
        Ok(Output {
            status: Some(0),
            stdout: Vec::new(),
            stderr: String::new(),
            stderr_bytes: 0,
        })
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.machines
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        &self.machines
    }

    fn kit_words(&self) -> Vec<&'static str> {
        vec![factory_read::FEATURE]
    }
}

/// One step at the place of the keys.
fn read_keys(
    keys: &mut BTreeMap<String, String>,
    (step, folder, name): (&str, &str, &str),
    stdin: &[u8],
) -> provision::Ran {
    let own = |file: &str| file.contains(".session.") == folder.contains("mills");
    let printed = match step {
        "list" => {
            let of = format!("{name}.");
            let names = keys.keys().filter(|f| f.starts_with(&of) && own(f));
            names.map(|f| format!("{f}\n")).collect()
        }
        "put" => {
            let key = String::from_utf8(stdin.to_vec()).unwrap();
            keys.insert(name.to_owned(), key);
            String::new()
        }
        "remove" => {
            keys.remove(name);
            String::new()
        }
        "clear" => {
            let of = format!("{name}.");
            keys.retain(|f, _| !f.starts_with(&of) || !own(f));
            String::new()
        }
        _ => match keys.get(name) {
            None => return ended(66, String::new()),
            Some(key) if step == "show" => key.clone(),
            Some(_) => String::new(),
        },
    };
    ended(0, printed)
}

impl Town {
    /// A host that is ready for a first yes to each of two factories, which are
    /// read by MCP. Neither has a certificate yet.
    pub(super) fn new() -> Town {
        let (dir, l) = host();
        let repo = dir.join("settings");
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
        testing::copy_tree(&example, &repo);
        let mut s = provision::layout::load_settings(&l, &repo)
            .unwrap()
            .settings;
        let mut f = s.factories[ACME].clone();
        f.tag = "v2.4.0".to_owned();
        s.factories.insert(ACME.to_owned(), f.clone());
        (f.name, f.repo) = (BETA.to_owned(), "example-org/beta".to_owned());
        s.factories.insert(BETA.to_owned(), f);
        s.workshop = Some(a_workshop(&[ACME, BETA]));
        assert_eq!(first(&l, &[ACME, BETA]), Vec::<String>::new());

        let machines = FakeMachines::new();
        let user = UserName::new("tehas").unwrap();
        let (mut at, mut factories) = (BTreeMap::new(), BTreeMap::new());
        for (name, made) in [(ACME, 0x10000), (BETA, 0x20000)] {
            let ip = address();
            let on = Target::of(name).unwrap();
            machine(&machines, name, Some(pinned(ip)));
            machines.user(
                &on,
                &user,
                Ids {
                    uid: 1000,
                    gid: 1000,
                },
            );
            at.insert(name.to_owned(), SocketAddr::from((ip, PORT)));
            let f = Factory {
                features: Some("status,read-interface"),
                api: None,
                exits: None,
                knows_keys: true,
                served: None,
                shows: None,
                keys: Vec::new(),
                word: "new",
                written: None,
                is_set: true,
                ends_with: None,
                reasons: Vec::new(),
                closed: false,
                runs: None,
                status: 0,
                ran: Vec::new(),
                since: now(),
                made,
            };
            factories.insert(name.to_owned(), f);
        }
        let to = vec![(BRIDGE, READ_FORWARD_PORT).into()];
        let rules = crate::fence::rules(&[crate::fence::Fenced {
            user: "mill-1".to_owned(),
            uid: 901,
            to,
        }]);
        machine(&machines, "workshop", pin_at(9));
        machines.with_shown(
            &workshop(),
            HostPath::new(&l.read_records()).unwrap(),
            GuestPath::new(SHOWN).unwrap(),
        );
        machines.file(&workshop(), &path(FENCE), rules.as_bytes());
        fs::create_dir_all(l.units()).unwrap();
        for unit in READ_PASS.into_iter().chain([READ_FORWARD]) {
            fs::write(l.units().join(unit), "[Unit]\n").unwrap();
        }
        let town = Town {
            _dir: dir,
            l,
            s,
            machines,
            factories: Arc::new(Mutex::new(factories)),
            at,
            keys: Arc::default(),
            cut: Cut::default(),
            log: Arc::default(),
            is_reached: Arc::new(Mutex::new(true)),
            before: Mutex::default(),
        };
        town.guests();
        town
    }

    /// The programs in the machines.
    fn guests(&self) {
        let (keys, cut, log) = (self.keys.clone(), self.cut.clone(), self.log.clone());
        let (factories, at) = (self.factories.clone(), self.at.clone());
        let (is_reached, runtime) = (self.is_reached.clone(), Handle::current());
        self.machines.guest(move |on, run, stdin, _| {
            cut.step();
            let systemctl = argv_owners::systemd_argv_no_unit("show", &[])[0];
            let program = run.cmd.program();
            let words: Vec<&str> = run.cmd.args().iter().map(String::as_str).collect();
            open(&log).push(format!("{}: {program} {}", on.name(), words.join(" ")));
            let done = match (program, words.as_slice()) {
                (_, ["read-keys", step, _, folder, name]) => {
                    Some(read_keys(&mut open(&keys), (step, folder, name), stdin))
                }
                ("getent", ["passwd"]) => {
                    let mills = [ACME, BETA].map(|f| crate::workshop::Mill::of(f).user());
                    let mills = mills.map(|user| format!("{user}:x:2\n")).concat();
                    Some(ended(0, format!("root:x:0\nmillwright:x:1\n{mills}")))
                }
                ("timeout", _) => {
                    let status = if *open(&is_reached) { 0 } else { 1 };
                    Some(ended(status, String::new()))
                }
                ("grep", _) => {
                    let is_set = open(&factories)[on.name()].is_set;
                    Some(ended(i32::from(!is_set), String::new()))
                }
                (_, ["--user", "show", ..]) if program == systemctl => {
                    let all = open(&factories);
                    let f = &all[on.name()];
                    let state = match (&f.runs, f.status) {
                        (Some(_), _) => "active",
                        (None, 0) => "inactive",
                        (None, _) => "failed",
                    };
                    let shown = format!("ActiveState={state}\nExecMainStatus={}\n", f.status);
                    Some(ended(0, shown))
                }
                (_, ["--user", "enable", ..]) if program == systemctl => {
                    let _on = runtime.enter();
                    let mut all = open(&factories);
                    let f = all.get_mut(on.name()).unwrap();
                    match f.ends_with {
                        Some(status) => f.status = status,
                        None if f.runs.is_none() => {
                            f.served.get_or_insert_with(Pair::make);
                            (f.word, f.written) = ("good", Some(now()));
                            let name = on.name().to_owned();
                            let port = at[on.name()];
                            f.runs = Some(serve(name, port, factories.clone()));
                        }
                        None => {}
                    }
                    Some(ended(0, String::new()))
                }
                _ => None,
            };
            cut.step();
            done
        });
    }

    pub(super) fn of<T>(&self, name: &str, what: impl FnOnce(&mut Factory) -> T) -> T {
        what(open(&self.factories).get_mut(name).unwrap())
    }

    /// Does `what` in a thread of its own, as a person at a terminal who answers
    /// each question with the next of `answers`, or as nobody at none. Ended at
    /// the step `cut` it gives none.
    pub(super) fn does<T: Send>(
        &self,
        cut: usize,
        answers: Option<&[bool]>,
        what: impl for<'c> AsyncFnOnce(
            &Commands<'c, Town, FakeMachines, Town>,
            Ask<'_>,
            &mut Vec<String>,
        ) -> T
        + Send,
    ) -> Option<(T, Vec<String>, Vec<String>)> {
        self.cut.steps.store(0, SeqCst);
        self.cut.at.store(cut, SeqCst);
        let own = mark();
        let done = std::thread::scope(|threads| {
            let run = threads.spawn(|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                let (mut said, mut asked) = (Vec::new(), Vec::new());
                let mut left = answers.unwrap_or_default().iter();
                let mut ask = |question: &str| {
                    asked.push(question.to_owned());
                    *left.next().expect("no more is asked")
                };
                let ask: Ask<'_> = match answers {
                    Some(_) => Some(&mut ask),
                    None => None,
                };
                let short = Duration::from_millis(400);
                let commands = Commands {
                    r: self,
                    machines: &self.machines,
                    backend: self,
                    l: &self.l,
                    s: &self.s,
                    mark: Some(&own),
                    waits: Waits {
                        step: Duration::from_millis(50),
                        serves: short,
                        says: short,
                    },
                };
                let done = runtime.block_on(what(&commands, ask, &mut said));
                (done, said, asked)
            });
            run.join().ok()
        });
        self.cut.at.store(0, SeqCst);
        assert!(done.is_some() || cut > 0, "it ended early");
        done
    }

    /// `industry read on` with a yes to each question.
    pub(super) fn turned_on(&self, name: &str) -> Done {
        self.on_cut(0, name).unwrap()
    }

    pub(super) fn on_cut(&self, cut: usize, name: &str) -> Option<Done> {
        self.does(cut, Some(&[true, true]), async |c, ask, said| {
            c.on(name, None, ask, &mut |l: &str| said.push(l.to_owned()))
                .await
        })
    }

    /// The word of a step that makes keys for `name` is as old as an hour.
    pub(super) fn an_hour_later(&self, name: &str) {
        self.hours_later(name, 1);
    }

    pub(super) fn hours_later(&self, name: &str, hours: u64) {
        let word = self.l.read_records().join(name).join("first-step");
        let word = fs::File::options().write(true).open(word).unwrap();
        let then = std::time::SystemTime::now() - Duration::from_secs(hours * 60 * 60);
        word.set_modified(then).unwrap();
    }

    pub(super) fn log(&self) -> Vec<String> {
        open(&self.log).clone()
    }

    pub(super) fn files(&self) -> Vec<String> {
        open(&self.keys).keys().cloned().collect()
    }

    /// The readers of `name` read by the record alone: its certificate, one key for
    /// each, at the factory and as a file, and its line in the list.
    pub(super) fn is_settled(&self, name: &str, when: &str) {
        let Ok(Road::Https(road)) = road(&self.l, name) else {
            panic!("{when}: {name} is not read over HTTPS");
        };
        let of = [&road.keys.watch, &road.keys.console, &road.keys.session];
        let ids: BTreeSet<String> = of.iter().map(|id| id.as_str().to_owned()).collect();
        assert_eq!(ids.len(), 3, "{when}");
        let (own, served) = self.of(name, |f| {
            let own: BTreeSet<String> = f.keys.iter().map(|(id, _)| id.clone()).collect();
            (own, f.served.as_ref().unwrap().pin.clone())
        });
        assert_eq!(own, ids, "{when}: the keys at the factory");
        let files = self.files();
        let files = files.iter().filter(|f| f.starts_with(&format!("{name}.")));
        let files: BTreeSet<String> = files
            .map(|f| f.rsplit_once('.').unwrap().1.to_owned())
            .collect();
        assert_eq!(files, ids, "{when}: the files");
        let pin = road.pin.as_ref().map(|p| p.pin().as_str().to_owned());
        assert_eq!((pin, road.waiting), (Some(served), None), "{when}");
        assert_eq!(road.at, (BRIDGE, READ_FORWARD_PORT).into(), "{when}");
        let line = format!("{name}.incus {}\n", self.at[name]);
        assert!(list(&self.l).contains(&line), "{when}: {}", list(&self.l));
    }
}

pub(super) fn a_workshop(factories: &[&str]) -> settings::Workshop {
    settings::Workshop {
        listen: "0.0.0.0:8085".parse().unwrap(),
        factories: factories.iter().map(|f| (*f).to_owned()).collect(),
        pass_minutes: 30,
        shift_hours: 8,
        shift_context_tokens: 100_000,
        model: "any".to_owned(),
        pool: "main".to_owned(),
        public_text: false,
        url: None,
        tickets: settings::Tickets::Managed,
        annexes: Vec::new(),
        senders: BTreeMap::new(),
    }
}
