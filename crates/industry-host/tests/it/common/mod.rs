//! The fake host for the host tests, `testing::fake_host` on provision's
//! `Runner` with tehas's fake site over one `World` per repository as its
//! code host (I4 slice 22b) and the machine port's fake world as its
//! machines, and a prompt that answers from a script.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::ops::Deref;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use industry_host::HostRunner;
use industry_host::Prompt;
use provision::Output;
use provision::create::Runner;
use provision::layout::Layout;
use provision::releases::Unanswered;
use provision::{
    Bridge, BridgeProbe, FakeMachines, MachineHost, Machines, Reach as Reaches, Version,
};
use tehas_ports::fake::{FakeSite, Fault, Faulty, Op, World};
use tehas_ports::{Actor, Scope, Site};
use testing::fake_host::{self, Reply};

/// The code host the host's commands read releases, tags and tarballs
/// from: one `World` per repository, made public on first ask, and who
/// each site was made to act as.
#[derive(Default)]
pub struct Code {
    worlds: Mutex<HashMap<String, World>>,
    reaches: Mutex<Vec<(String, &'static str)>>,
    faults: Mutex<Vec<(String, Op, Fault)>>,
}

impl Code {
    /// `repo`'s world, made on first ask.
    pub fn world(&self, repo: &str) -> World {
        self.worlds
            .lock()
            .unwrap()
            .entry(repo.to_owned())
            .or_insert_with(|| World::new().named(repo))
            .clone()
    }

    /// The release `tag` of `repo`, carrying `files`, each a name and its
    /// body.
    pub fn release(&self, repo: &str, tag: &str, files: &[(&str, &str)]) {
        let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (*n, b.as_bytes())).collect();
        let _ = self.world(repo).release(tag, &files);
    }

    /// Every later call of `op` on `repo` answers `fault`.
    pub fn fail(&self, repo: &str, op: Op, fault: Fault) {
        self.faults
            .lock()
            .unwrap()
            .push((repo.to_owned(), op, fault));
    }

    /// Who each site was made to act as, by repository, in order.
    pub fn reaches(&self) -> Vec<(String, &'static str)> {
        self.reaches.lock().unwrap().clone()
    }

    /// How many requests `repo`'s world answered `actor`.
    pub fn sent_by(&self, repo: &str, actor: &Actor) -> u64 {
        self.world(repo).sent_by(actor)
    }

    /// How many requests `repo`'s world answered the App with a token
    /// that reads code alone.
    pub fn read_as_files(&self, repo: &str) -> u64 {
        self.sent_by(repo, &Actor::Ours(Scope::Files))
    }

    /// How many requests every world answered.
    pub fn sent(&self) -> u64 {
        self.worlds.lock().unwrap().values().map(World::sent).sum()
    }
}

/// Where industry's releases are downloaded from on the fake host.
pub const DOWNLOADS: &str = "https://downloads.example/tehas-industry";

/// The object storage industry's releases are downloaded from with no
/// credential (#1824): each URL's body, and every URL asked, in order.
#[derive(Default)]
pub struct Shelf {
    files: Mutex<HashMap<String, Vec<u8>>>,
    asked: Mutex<Vec<String>>,
}

impl Shelf {
    /// `body` at `path` under [`DOWNLOADS`].
    pub fn put(&self, path: &str, body: &[u8]) {
        self.files
            .lock()
            .unwrap()
            .insert(format!("{DOWNLOADS}/{path}"), body.to_vec());
    }

    /// Release `tag` carrying `files`, each a name and its body.
    pub fn release(&self, tag: &str, files: &[(&str, &str)]) {
        for (n, b) in files {
            self.put(&format!("{tag}/{n}"), b.as_bytes());
        }
    }

    /// Every URL asked, in order.
    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// The fake host, with the code host its runner asks, the object storage
/// it downloads industry's releases from, and its machines.
pub struct Host(
    fake_host::Host,
    pub Code,
    pub Shelf,
    FakeMachines,
    /// The starts of the lines a bounded run gives no answer to in its
    /// bound, as the real runner says it.
    RefCell<Vec<String>>,
    /// Who and what `ask_as` was asked to run, in order: the user and the
    /// command, its first word the program.
    RefCell<Vec<(String, Vec<String>)>>,
    /// The Incus project the run names, as a `--project` flag gives it.
    std::cell::OnceCell<String>,
    /// The releases a law gives for the `tehas` command, `None` for the
    /// pins this program carries.
    RefCell<Option<Tehas>>,
    /// What stood at each ask for the `tehas` command, in order.
    RefCell<Vec<Asked>>,
    /// What a program does while the host waits for it, by a part of its line.
    RefCell<Vec<(String, Does)>>,
    /// The machines of the project the settings name, where they are not the
    /// run's own.
    std::cell::OnceCell<FakeMachines>,
);

/// A runner that reaches [`Host::elsewhere`]'s machines and nothing else.
struct Elsewhere<'a>(&'a FakeMachines);

impl Runner for Elsewhere<'_> {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl Machines + '_ {
        self.0
    }

    fn ask(&self, program: &str, _: &[String]) -> io::Result<Output> {
        panic!("{program} is asked of the machines alone")
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }
}

/// What a stand-in program does.
type Does = Box<dyn FnOnce()>;

/// A tehas release as a law makes it: the pin of the adapter files, and
/// the release whose tarball holds the command.
pub struct Tehas {
    pub adapter: industry_host::adapter::Pin,
    pub front: industry_host::Pin,
    pub site: Arc<dyn Site>,
}

/// The host at the moment the `tehas` command was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    /// The folder of the adapter's pin held exactly the pinned files.
    pub folder: bool,
    /// The account the child host runs as had been made.
    pub account: bool,
}

/// The adapter pin this program carries.
pub fn carried_pin() -> industry_host::adapter::Pin {
    industry_host::adapter::parse_pin(industry_host::adapter::ADAPTER_PIN).unwrap()
}

/// The bridge of the example's `[gateway] listen`.
const BRIDGE_AT: Bridge = Bridge::At(std::net::Ipv4Addr::new(192, 0, 2, 1), 24);

/// The example's gateway, as a container on the bridge reaches it.
pub fn gateway() -> Reaches {
    Reaches::Gateway("192.0.2.1:8480".parse().unwrap())
}

/// The hosts of the code host's plugin, as a container on the bridge reaches
/// them: those no factory works without, then those that serve files alone.
pub fn code_hosts() -> (Vec<Reaches>, Vec<Reaches>) {
    let entry = provision::releases::vetted_entry().unwrap();
    let hosts = provision::releases::code_hosts(&entry).unwrap();
    let reach = |needed: bool| {
        let of = hosts.iter().filter(|h| h.needed == needed);
        of.map(|h| Reaches::CodeHost(h.name.clone())).collect()
    };
    (reach(true), reach(false))
}

/// A host that is ready for init: Incus 7.7 with its storage, the bridge
/// at the example's address on the default profile, and a container on it
/// reaches the code host and the example's gateway. No machine is made.
impl Default for Host {
    fn default() -> Host {
        let (needed, files) = code_hosts();
        let h = Host(
            fake_host::Host::default(),
            Code::default(),
            Shelf::default(),
            FakeMachines::new(),
            RefCell::default(),
            RefCell::default(),
            std::cell::OnceCell::new(),
            RefCell::default(),
            RefCell::default(),
            RefCell::default(),
            std::cell::OnceCell::new(),
        );
        h.incus(true, true)
            .with_bridge(Some(BRIDGE_AT))
            .reachable(&[needed, files, vec![gateway()]].concat());
        h
    }
}

impl Host {
    /// Incus 7.7, with its storage pool when `pool`, and the default
    /// profile on the bridge when `profile`.
    pub fn incus(&self, pool: bool, profile: bool) -> &FakeMachines {
        self.3
            .host(Some(Version { major: 7, minor: 7 }), pool, profile)
    }

    /// The machines and the host's side of the machine port.
    pub fn port(&self) -> &FakeMachines {
        &self.3
    }

    /// A bounded run of a line starting with `starts` runs out its bound:
    /// it is recorded, and answers as the real runner does at the bound.
    pub fn times_out(&self, starts: &str) {
        self.4.borrow_mut().push(starts.to_owned());
    }

    /// The settings' machines are in another project than the run's own.
    pub fn elsewhere(&self) -> &FakeMachines {
        self.10.get_or_init(FakeMachines::new)
    }

    /// What the program of `line` does while the host waits for it, if any.
    fn at_work(&self, line: &str) {
        let at = self.9.borrow().iter().position(|(p, _)| line.contains(p));
        if let Some(at) = at {
            let (_, does) = self.9.borrow_mut().remove(at);
            does();
        }
    }

    /// The next bounded or fed run whose line has `part` in it does `does`.
    pub fn does(&self, part: &str, does: impl FnOnce() + 'static) {
        self.9.borrow_mut().push((part.to_owned(), Box::new(does)));
    }

    /// The run names the Incus project `name`, as `--project` does.
    pub fn on_project(&self, name: &str) {
        self.6.set(name.to_owned()).unwrap();
    }

    /// The release the `tehas` command and the adapter files are of.
    pub fn of_tehas(&self, t: Tehas) {
        *self.7.borrow_mut() = Some(t);
    }

    /// What stood at each ask for the `tehas` command since the last look.
    pub fn asked_tehas(&self) -> Vec<Asked> {
        self.8.take()
    }

    /// Who and what the host was asked to run as a user, in order: each
    /// ask's user and command, its first word the program.
    pub fn asked_as(&self) -> Vec<(String, Vec<String>)> {
        self.5.borrow().clone()
    }
}

impl Deref for Host {
    type Target = fake_host::Host;

    fn deref(&self) -> &fake_host::Host {
        &self.0
    }
}

fn out(reply: Reply) -> io::Result<Output> {
    Ok(Output {
        status: Some(reply.status),
        stderr: if reply.ok() {
            String::new()
        } else {
            "failed".to_owned()
        },
        stdout: reply.stdout,
        stderr_bytes: 0,
    })
}

impl Runner for Host {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.3
    }

    fn project(&self) -> Option<&str> {
        self.6.get().map(String::as_str)
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        out(self.call_within(program, args, bound))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        out(self.call(program, args))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    /// Its bound is recorded with the line, as `ask_within`'s is; the run
    /// answers as any other unless the test made it run out its bound.
    fn run_env_within(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        self.bounds.borrow_mut().push((line.clone(), bound));
        let reply = self.call_env(program, args, env);
        self.at_work(&line);
        if self.4.borrow().iter().any(|s| line.starts_with(s.as_str())) {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("{program}: no answer in {bound:?}"),
            ));
        }
        out(reply)
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        self.at_work(&format!("{program} {}", args.join(" ")));
        out(self.call_input(program, args, stdin))
    }

    fn downloads_root(&self) -> String {
        DOWNLOADS.to_owned()
    }

    fn fetch(&self, url: &str, limit: u64, _: Duration) -> Result<Option<Vec<u8>>, String> {
        self.2.asked.lock().unwrap().push(url.to_owned());
        match self.2.files.lock().unwrap().get(url) {
            Some(b) if b.len() as u64 > limit => Err(format!("{url}: past {limit} bytes")),
            got => Ok(got.cloned()),
        }
    }

    /// The reading's eye, answered from the code world this host carries
    /// for `repo`: the fake site stands in place of a child, so no law
    /// starts one, and the record names which eye answered. The faults a
    /// law laid on the repository answer from the site itself.
    fn release_site(&self, repo: &str) -> Result<(Arc<dyn Site>, bool), Unanswered> {
        let world = self.1.world(repo);
        let mut faulty = Faulty::new(FakeSite::new(&world));
        let faults = self.1.faults.lock().unwrap().clone();
        for (_, op, fault) in faults.iter().filter(|(at, _, _)| at == repo) {
            faulty = faulty.on(*op, *fault);
        }
        let site: Arc<dyn Site> = Arc::new(faulty);
        let shown = provision::releases::shown_to_stranger(&site, repo)?;
        self.1
            .reaches
            .lock()
            .unwrap()
            .push((repo.to_owned(), if shown { "stranger" } else { "app" }));
        Ok((site, shown))
    }

    /// Whether a stranger is shown each of `repos`, from its world and the
    /// faults laid on it.
    fn public(&self, repos: &[String]) -> Vec<Result<bool, Unanswered>> {
        let shown = |repo: &String| self.release_site(repo).map(|(_, shown)| shown);
        repos.iter().map(shown).collect()
    }
}

impl HostRunner for Host {
    fn on_project_of(&self, _: &settings::Settings) -> Option<impl Runner + '_> {
        self.10.get().map(Elsewhere)
    }

    fn host(&self) -> impl MachineHost + BridgeProbe + '_ {
        &self.3
    }

    /// Records who and what the port was asked to run, and answers as the
    /// real runner does: on the line the adapter's spelling makes, so a
    /// test's answers still match by their words.
    fn ask_as(&self, user: &str, cmd: &[String]) -> io::Result<Output> {
        self.5.borrow_mut().push((user.to_owned(), cmd.to_vec()));
        let line = provision::host_as_user(user, cmd);
        out(self.call(line.program, &line.args))
    }

    fn adapter_pin(&self) -> Result<industry_host::adapter::Pin, String> {
        Ok(match &*self.7.borrow() {
            Some(t) => t.adapter.clone(),
            None => carried_pin(),
        })
    }

    /// Notes what stands, and refuses as the child host does where its
    /// files do not; then the shipped install, on the law's release.
    fn tehas_command(&self, l: &Layout) -> Result<Option<String>, String> {
        let t = self.7.borrow();
        let Some(t) = &*t else {
            return industry_host::install(l, &industry_host::pinned()?, std::env::consts::ARCH);
        };
        let dir = industry_host::adapter::program_dir(l, &t.adapter.tag);
        let folder = industry_host::adapter::folder_holds(&dir, &t.adapter);
        let account = self.ran("useradd --system --create-home");
        self.8.borrow_mut().push(Asked { folder, account });
        industry_host::install_from(l, &t.front, "x86_64", || {
            if folder {
                Ok(t.site.clone())
            } else {
                Err(format!("{}: the files do not stand here", dir.display()))
            }
        })
    }
}

/// Answers questions from a script; a question past its end is refused, as
/// a preseeded run refuses every one.
#[derive(Default)]
pub struct Script {
    pub lines: VecDeque<String>,
    pub hidden: VecDeque<String>,
    pub asked: Vec<String>,
    pub asked_hidden: Vec<String>,
    pub waits: Vec<String>,
}

impl Prompt for Script {
    fn line(&mut self, question: &str, default: Option<&str>) -> Result<String, String> {
        self.asked.push(question.to_owned());
        match self.lines.pop_front() {
            Some(a) if a.is_empty() => default
                .map(str::to_owned)
                .ok_or_else(|| "no answer".to_owned()),
            Some(a) => Ok(a),
            None => Err(format!("needs an answer: {question}")),
        }
    }

    fn hidden(&mut self, question: &str) -> Result<String, String> {
        self.asked_hidden.push(question.to_owned());
        self.hidden
            .pop_front()
            .ok_or_else(|| format!("needs an answer: {question}"))
    }

    fn wait(&mut self, message: &str) -> Result<(), String> {
        self.waits.push(message.to_owned());
        Ok(())
    }
}

/// A release's tarball as bytes: each member of `members`, a name, its
/// bytes and its mode, written as one regular file, or as a directory
/// when the name ends in `/` and it holds no bytes. The headers are the
/// raw tar format the release walk reads, one name per entry under the
/// GNU magic, and the whole is gzipped.
pub fn release_tar(members: &[(&str, &[u8], u32)]) -> Vec<u8> {
    fn header(name: &str, mode: u32, size: u64, dir: bool) -> [u8; 512] {
        let mut b = [0u8; 512];
        let put = |b: &mut [u8; 512], at: usize, text: &str| {
            b[at..at + text.len()].copy_from_slice(text.as_bytes());
        };
        put(&mut b, 0, name);
        put(&mut b, 100, &format!("{mode:07o}\0"));
        put(&mut b, 108, "0000000\0");
        put(&mut b, 116, "0000000\0");
        put(&mut b, 124, &format!("{size:011o}\0"));
        put(&mut b, 136, "00000000000\0");
        b[148..156].copy_from_slice(b"        ");
        b[156] = if dir { b'5' } else { b'0' };
        b[257..265].copy_from_slice(b"ustar  \0");
        let sum: u32 = b.iter().map(|x| *x as u32).sum();
        put(&mut b, 148, &format!("{sum:07o}\0"));
        b
    }
    let mut raw = Vec::new();
    for (name, bytes, mode) in members {
        let dir = name.ends_with('/');
        let size = if dir { 0 } else { bytes.len() as u64 };
        raw.extend_from_slice(&header(name, *mode, size, dir));
        if !dir {
            raw.extend_from_slice(bytes);
            let rem = bytes.len() % 512;
            if rem != 0 {
                raw.resize(raw.len() + 512 - rem, 0);
            }
        }
    }
    raw.extend_from_slice(&[0u8; 1024]);
    use flate2::write::GzEncoder;
    use std::io::Write as _;
    let mut gz = GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&raw).unwrap();
    gz.finish().unwrap()
}

/// The host command a step runs.
pub fn line(s: &provision::create::Step) -> &provision::create::HostLine {
    s.line().expect("a step on the host")
}

/// The host command a step is skipped for, and its arguments.
pub fn unless(s: &provision::create::Step) -> (&'static str, String) {
    match &s.unless {
        Some(provision::create::Probe::Host(l)) => (l.program, l.args.join(" ")),
        other => panic!("{other:?}"),
    }
}

/// The copied example with its gateway's adapter listener lines taken out:
/// the example names the listener, and a law about a gateway that reads
/// no App key needs settings that name none.
pub fn without_adapter_listener(settings: &std::path::Path) {
    let toml = settings.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let kept: String = text
        .lines()
        .filter(|l| {
            ![
                "adapter_listen",
                "adapter_name",
                "adapter_cert",
                "adapter_cert_key",
            ]
            .iter()
            .any(|k| l.starts_with(&format!("{k} =")))
        })
        .map(|l| format!("{l}\n"))
        .collect();
    assert_ne!(kept, text, "the example names the listener");
    std::fs::write(&toml, kept).unwrap();
}
