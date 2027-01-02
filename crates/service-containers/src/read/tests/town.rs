//! A host with its workshop and factories of the tests' own: each factory has its
//! commands, its user's units and a read port with TLS that is open while its
//! read server runs. The host can be ended at any step, as when the process is
//! killed.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::net::SocketAddr;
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
use testing::{Door, ReadCommands, ReadStart, read_key};

use super::*;
use crate::read::{Ask, Commands, SHOWN, Waits};

pub(super) const ACME: &str = "acme-web";
pub(super) const BETA: &str = "beta";
/// The name of a key that is not of this host.
pub(super) const OTHERS: &str = "of-another-host";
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
    /// What `tehas api` has among its features; none is a factory whose machine is off:
    /// the host's own way to it ends each command with 1.
    pub(super) features: Option<&'static str>,
    /// What its command prints in place of an answer on its release.
    pub(super) api: Option<&'static str>,
    /// The commands that begin so end with this status and do nothing. No status is a
    /// signal, and no words are every command, as where its machine is off.
    pub(super) exits: Vec<(&'static str, Option<i32>)>,
    /// Whether its release has the commands for keys.
    pub(super) knows_keys: bool,
    /// Its files, and the commands that go by them.
    read: ReadCommands<Pair>,
    /// What its port shows, where that is another certificate.
    pub(super) shows: Option<Pair>,
    pub(super) is_set: bool,
    /// The file with its settings cannot be read.
    pub(super) hides_settings: bool,
    /// Its read server ends with this status when it is started.
    pub(super) ends_with: Option<i32>,
    /// So many of its next starts end with 1, and then no more.
    pub(super) fails: u32,
    /// Once a start of its read server does not end, it runs and opens no port.
    pub(super) starts_deaf: bool,
    pub(super) reasons: Vec<String>,
    /// Its unit is active, whatever its port does.
    pub(super) runs: Option<tokio::task::JoinHandle<()>>,
    /// Its port, which nobody else has while its read server is off.
    pub(super) door: Door,
    /// Its read server runs and waits for the clock.
    is_waiting: bool,
    status: i32,
    /// How often systemd has started it again, as it does after each end but 0 and 78.
    restarts: u32,
    /// Its next start is counted, and not begun.
    is_queued: bool,
    pub(super) ran: Vec<String>,
}

impl std::ops::Deref for Factory {
    type Target = ReadCommands<Pair>;

    fn deref(&self) -> &ReadCommands<Pair> {
        &self.read
    }
}

impl std::ops::DerefMut for Factory {
    fn deref_mut(&mut self) -> &mut ReadCommands<Pair> {
        &mut self.read
    }
}

impl testing::ReadCert for Pair {
    fn make() -> Pair {
        Pair::make()
    }

    fn pin(&self) -> &str {
        &self.pin
    }
}

/// What the port of a read server does that runs and answers nobody.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Deaf {
    /// It takes no connection.
    Refuses,
    /// It takes each and closes it at once, as the part on the host does while nothing of
    /// the container waits for one.
    Closes,
    /// It hears the first word of each and ends it then.
    HangsUp,
    /// It keeps each and says nothing.
    IsSilent,
    /// It gives half of an answer to each read.
    IsHalf,
    /// It refuses each read, as for a file that is not there.
    Declines,
    /// It refuses each key, one made just now too.
    RefusesKeys,
    /// It says a word that is no TLS.
    IsOdd,
}

impl Factory {
    /// Its read server runs, and answers nobody any more.
    pub(super) fn goes_deaf(&mut self, how: Deaf) {
        self.stop();
        self.runs = Some(match how {
            Deaf::Refuses => tokio::spawn(std::future::pending()),
            Deaf::IsHalf | Deaf::Declines | Deaf::RefusesKeys => {
                let listener = self.door.opens().unwrap();
                let acceptor = self.served.as_ref().unwrap().acceptor.clone();
                let (status, length, body) = match how {
                    Deaf::IsHalf => ("200 OK", 4000, "{\"api\": 1,".to_owned()),
                    Deaf::RefusesKeys => ("401 Unauthorized", 2, "{}".to_owned()),
                    _ => {
                        let body = no_keys().replace("\"keys\"", "\"live\"");
                        ("503 Service Unavailable", body.len(), body)
                    }
                };
                let answer = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: \
                     {length}\r\nConnection: close\r\n\r\n{body}"
                );
                tokio::spawn(async move {
                    while let Ok((stream, _)) = listener.accept().await {
                        let (acceptor, answer) = (acceptor.clone(), answer.clone());
                        tokio::spawn(async move {
                            let Ok(mut tls) = acceptor.accept(stream).await else {
                                return;
                            };
                            let _ = tls.read(&mut [0; 4096]).await;
                            let _ = tls.write_all(answer.as_bytes()).await;
                            let _ = tls.shutdown().await;
                        });
                    }
                })
            }
            Deaf::IsOdd => {
                let listener = self.door.opens().unwrap();
                tokio::spawn(async move {
                    while let Ok((mut stream, _)) = listener.accept().await {
                        tokio::spawn(async move {
                            let _ = stream.read(&mut [0; 1]).await;
                            let _ = stream.write_all(b"SSH-2.0-odd\r\n").await;
                        });
                    }
                })
            }
            Deaf::Closes | Deaf::HangsUp | Deaf::IsSilent => {
                let listener = self.door.opens().unwrap();
                tokio::spawn(async move {
                    let mut kept = Vec::new();
                    while let Ok((mut stream, _)) = listener.accept().await {
                        if how == Deaf::HangsUp {
                            tokio::spawn(async move { stream.read(&mut [0; 1]).await });
                        } else if how == Deaf::IsSilent {
                            kept.push(stream);
                        }
                    }
                })
            }
        });
    }

    /// Its unit is started, and does what its files make of that. `all` are the factories
    /// that its port asks, itself among them by `name`.
    fn begins(&mut self, name: &str, all: &Factories) {
        let falls = self.fails > 0;
        self.fails = self.fails.saturating_sub(1);
        let starts = match self.ends_with {
            _ if falls => ReadStart::Ends(1),
            Some(status) => ReadStart::Ends(status),
            // By the factory's unit it is off then, and well.
            None if !self.is_set => ReadStart::Ends(0),
            None => self.starts(),
        };
        self.is_waiting = starts == ReadStart::Waits;
        self.is_queued = false;
        match starts {
            ReadStart::Ends(status) => self.status = status,
            ReadStart::Waits => {}
            ReadStart::Opens if self.starts_deaf => {
                self.runs = Some(tokio::spawn(std::future::pending()));
            }
            ReadStart::Opens => {
                let listener = self.door.opens().unwrap();
                self.runs = Some(serve(name.to_owned(), listener, all.clone()));
            }
        }
    }

    pub(super) fn stop(&mut self) {
        self.door.shuts();
        if let Some(runs) = self.runs.take() {
            runs.abort();
        }
        self.is_waiting = false;
    }
}

/// How long these tests wait for what does not come.
const SHORT: Duration = Duration::from_millis(400);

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
    /// Between two looks at a port, and how long a connection stands that counts as kept.
    pub(super) step: Duration,
    /// Until a port answers. A test in which it is to answer gives it the time of a slow
    /// machine.
    pub(super) serves: Duration,
}

/// Its servers go with it: each holds the factories, and they its port.
impl Drop for Town {
    fn drop(&mut self) {
        open(&self.factories).values_mut().for_each(Factory::stop);
    }
}

/// The addresses that one process may take: all tests may run in it.
const OWN: u32 = 4094;

/// The address `n` of this process, from 1 to [`OWN`]. 2048 processes have others, and none
/// is in the half of 127.0.0.0/8 that others use. One whose number is 2048 apart has the same.
fn address(n: u32) -> Ipv4Addr {
    let of = (1 << 23) | (std::process::id() % 2048) << 12 | n;
    Ipv4Addr::from(127 << 24 | of)
}

/// The read port of a factory, on an address that no other test and no other process holds.
fn door() -> Door {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let mut last = None;
    for _ in 0..OWN {
        let n = 1 + NEXT.fetch_add(1, SeqCst) % OWN;
        match Door::hold((address(n), PORT).into()) {
            Ok(door) => return door,
            Err(why) => last = Some(why),
        }
    }
    panic!("no address of its own: {last:?}")
}

/// Another run on this machine can have a process with the same addresses, which holds as
/// many of them as its walks need.
#[tokio::test]
async fn a_port_is_found_beside_a_process_with_the_same_addresses() {
    let others = (1..=200).filter_map(|n| Door::hold((address(n), PORT).into()).ok());
    let others: Vec<Door> = others.collect();
    let own = door();
    assert!(others.iter().all(|other| other.at() != own.at()));
}

fn serve(
    name: String,
    listener: tokio::net::TcpListener,
    factories: Factories,
) -> tokio::task::JoinHandle<()> {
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
                let (is_closed, good) = {
                    let f = &open(&factories)[&name];
                    (
                        f.is_without_source(),
                        f.keys.iter().any(|(id, _)| read_key(id) == key),
                    )
                };
                let (status, body) = match (is_closed, good) {
                    (true, _) => ("503 Service Unavailable", no_keys()),
                    (_, true) => ("200 OK", status_of(&name)),
                    (_, false) => ("401 Unauthorized", "{}".to_owned()),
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

fn status_of(name: &str) -> String {
    let file = "../testing/fixtures/read/status.full.json";
    let text = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
    let mut sample: serde_json::Value = serde_json::from_slice(&text).unwrap();
    sample["answer"]["repo"] = json!(format!("example-org/{name}"));
    sample["answer"].to_string()
}

/// The refusal of a factory whose store of keys cannot be used.
fn no_keys() -> String {
    let file = "../../vendor/tehas/api/read-problem.no-source.json";
    let text = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
    let mut refusal: serde_json::Value = serde_json::from_slice(&text).unwrap();
    refusal["source"] = json!("keys");
    refusal.to_string()
}

/// What the factory's own command prints, and its exit status.
fn command(f: &mut Factory, words: &[&str]) -> (i32, String) {
    let time = now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let answer = match words {
        ["api", ..] => match (f.api, f.features) {
            (Some(odd), _) => return (0, odd.to_owned()),
            (None, features) => json!({
                "api": 1, "tehas": "v2.4.0", "repo": "example-org/any",
                "features": features.unwrap_or_default().split(',').collect::<Vec<_>>(),
            }),
        },
        ["status", ..] => json!({
            "api": 1, "time": time, "age": 0, "stale": false, "state": "warn",
            "reasons": f.reasons, "paused": {"local": false, "label": false},
            "limit": {"state": "none"}, "running": [],
        }),
        ["read-key", ..] if !f.knows_keys => return (64, String::new()),
        words => return f.run(words).unwrap_or((64, String::new())),
    };
    (0, answer.to_string())
}

impl Backend for Town {
    async fn run(&self, factory: &str, args: &[String]) -> io::Result<Output> {
        let line = args.join(" ");
        {
            // Held for as long as the hook looks: two factories are asked at once, and each
            // command is shown to it.
            let mut before = open(&self.before);
            let is_it = |hook: &Hook| hook(self, &format!("{factory}: {line}"));
            if before.as_ref().is_some_and(is_it) {
                *before = None;
            }
        }
        self.cut.step();
        open(&self.log).push(format!("{factory}: tehas {line}"));
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        let (status, printed) = {
            let mut all = open(&self.factories);
            let f = all.get_mut(factory).unwrap();
            let is_off = f.features.is_none().then_some(Some(1));
            let ended = f.exits.iter().find(|(begin, _)| line.starts_with(begin));
            f.ran.push(line.clone());
            match is_off.or(ended.map(|(_, status)| *status)) {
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
            let door = door();
            let std::net::IpAddr::V4(ip) = door.at().ip() else {
                panic!("an address of IPv4");
            };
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
            at.insert(name.to_owned(), door.at());
            let f = Factory {
                features: Some("status,read-interface"),
                api: None,
                exits: Vec::new(),
                knows_keys: true,
                shows: None,
                read: ReadCommands::new(made),
                is_set: true,
                hides_settings: false,
                ends_with: None,
                fails: 0,
                starts_deaf: false,
                reasons: Vec::new(),
                runs: None,
                door,
                is_waiting: false,
                status: 0,
                restarts: 0,
                is_queued: false,
                ran: Vec::new(),
            };
            factories.insert(name.to_owned(), f);
        }
        machine(&machines, "workshop", pin_at(9));
        machines.with_shown(
            &workshop(),
            HostPath::new(&l.read_records()).unwrap(),
            GuestPath::new(SHOWN).unwrap(),
        );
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
            step: Duration::from_millis(50),
            serves: SHORT,
        };
        town.guests();
        town.has_the_way();
        town
    }

    /// The host's units and the workshop's fence, as an `init` leaves them.
    pub(super) fn has_the_way(&self) {
        let to = vec![(BRIDGE, READ_FORWARD_PORT).into()];
        let rules = crate::fence::rules(&[crate::fence::Fenced {
            user: "mill-1".to_owned(),
            uid: 901,
            to,
        }]);
        self.machines
            .file(&workshop(), &path(FENCE), rules.as_bytes());
        fs::create_dir_all(self.l.units()).unwrap();
        for unit in READ_PASS.into_iter().chain([READ_FORWARD]) {
            fs::write(self.l.units().join(unit), "[Unit]\n").unwrap();
        }
    }

    /// The programs in the machines.
    fn guests(&self) {
        let (keys, cut, log) = (self.keys.clone(), self.cut.clone(), self.log.clone());
        let factories = self.factories.clone();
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
                    let all = open(&factories);
                    let status = match &all[on.name()] {
                        f if f.hides_settings => 2,
                        f => i32::from(!f.is_set),
                    };
                    Some(ended(status, String::new()))
                }
                (_, ["--user", "show", ..]) if program == systemctl => {
                    let _on = runtime.enter();
                    let mut all = open(&factories);
                    let f = all.get_mut(on.name()).unwrap();
                    // As systemd 259 shows a unit with the factory's Restart=on-failure and
                    // RestartPreventExitStatus=78: after a 1 it is never failed.
                    let (state, sub) = match (&f.runs, f.status) {
                        _ if f.is_waiting => ("active", "running"),
                        (Some(_), _) => ("active", "running"),
                        (None, 0) => ("inactive", "dead"),
                        (None, 78) => ("failed", "failed"),
                        (None, _) if f.is_queued => ("activating", "auto-restart-queued"),
                        (None, _) => ("activating", "auto-restart"),
                    };
                    let shown = format!(
                        "ActiveState={state}\nSubState={sub}\nNRestarts={}\nExecMainStatus={}\n",
                        f.restarts, f.status
                    );
                    // Each look finds what came after the last: the next start is counted,
                    // and then it is begun.
                    if sub == "auto-restart" {
                        f.restarts += 1;
                        f.is_queued = true;
                    } else if f.is_queued {
                        f.begins(on.name(), &factories);
                    }
                    Some(ended(0, shown))
                }
                (_, ["--user", "enable", ..]) if program == systemctl => {
                    let _on = runtime.enter();
                    let mut all = open(&factories);
                    let f = all.get_mut(on.name()).unwrap();
                    // systemd starts no unit that is active. One that waited for the clock
                    // has opened its port by itself once that was right.
                    if f.runs.is_none() && !(f.is_waiting && f.word == "clock") {
                        f.begins(on.name(), &factories);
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
                let commands = Commands {
                    r: self,
                    machines: &self.machines,
                    backend: self,
                    l: &self.l,
                    s: &self.s,
                    mark: Some(&own),
                    waits: Waits {
                        step: self.step,
                        serves: self.serves,
                        says: SHORT,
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

    /// A person types the factory's own command `line` in the machine of `name`.
    pub(super) fn types(&self, name: &str, line: &str) -> i32 {
        let words: Vec<&str> = line.split(' ').skip(1).collect();
        self.of(name, |f| command(f, &words).0)
    }

    /// A person restarts the read server of `name`. Called in a runtime.
    pub(super) fn restarts(&self, name: &str) {
        let mut all = open(&self.factories);
        let f = all.get_mut(name).unwrap();
        f.stop();
        f.begins(name, &self.factories);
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
            let own = f.keys.iter().filter(|(_, name)| name != OTHERS);
            let own: BTreeSet<String> = own.map(|(id, _)| id.clone()).collect();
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
