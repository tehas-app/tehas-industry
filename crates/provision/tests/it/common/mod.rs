//! The fake host, `testing::fake_host` on provision's `Runner`, whose
//! GitHub is an address nothing listens on, so no test reaches the real
//! one. A test that reads GitHub gives its runner tehas's fake site over a
//! `World` (`Runner::code_host_site`).

use std::cell::RefCell;
use std::io;
use std::ops::Deref;
use std::time::Duration;

use provision::Output;
use provision::create::Runner;
use testing::fake_host::{self, Reply};

/// The example tree, loaded from a copy of its own whose gateway names a
/// listener certificate that reads ([`testing::give_example_listener_cert`]):
/// the example names it at a host path no test host has. The folder outlives
/// this value: a loaded `Settings` names the copied files, and a test reads a
/// factory's files from it. It goes with the test's thread, or in
/// [`drop_loaded`]. It has no `[obeya]`,
/// fields only the loader sets, and stops here if it gains one; a test sets
/// the public fields it needs.
pub fn loaded() -> settings::Settings {
    loaded_with("")
}

/// [`loaded`], with `more` at the end of the example's `industry.toml`: for
/// what only the loader sets, such as the plugins.
pub fn loaded_with(more: &str) -> settings::Settings {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let dir = testing::TestDir::new("provision-example");
    testing::copy_example(&root, &dir, settings::adapter_cert_set);
    let industry = dir.join("industry.toml");
    let text = std::fs::read_to_string(&industry).unwrap();
    std::fs::write(&industry, format!("{text}{more}")).unwrap();
    let s = settings::load(&dir).unwrap();
    assert!(!s.obeya_on());
    LOADED.with_borrow_mut(|all| all.push(dir));
    s
}

thread_local! {
    /// The folders [`loaded_with`] made for the test on this thread.
    static LOADED: RefCell<Vec<testing::TestDir>> = const { RefCell::new(Vec::new()) };
}

/// Removes the folders of all that this thread has [`loaded`], for a test that
/// loads them by the hundred and is done with those it has.
pub fn drop_loaded() {
    LOADED.with_borrow_mut(Vec::clear);
}

/// The fake host.
#[derive(Default)]
pub struct Host(fake_host::Host);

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
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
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

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        out(self.call_env(program, args, env))
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        out(self.call_input(program, args, stdin))
    }
}

/// A transport that keeps each line, and answers it with exit 0 and nothing
/// printed.
#[derive(Default)]
struct Lines(std::cell::RefCell<Vec<Vec<String>>>);

impl provision::Transport for Lines {
    fn call(
        &self,
        line: &provision::Line,
        _: Option<&[u8]>,
        _: provision::How,
    ) -> io::Result<Output> {
        self.0.borrow_mut().push(line.argv());
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }
}

/// Every line that Incus gets for what the calls of `port` did in machines.
pub fn guest_lines(port: &provision::FakeMachines) -> Vec<Vec<String>> {
    use provision::{Call, Machines as _};
    let adapter = provision::IncusMachines::new(Lines::default());
    for c in port.calls() {
        // What a call answers is no matter here: only its lines are.
        let _ = match &c {
            Call::Exec(t, run, _) => adapter.exec(t, run).map(|_| ()),
            Call::RunFed(feed, t, run, _) => adapter.run_fed(feed, t, run).map(|_| ()),
            Call::Push(t, from, to, tree) => adapter.push(t, from, to, *tree),
            Call::Put(t, to, len) => adapter.put(t, to, &provision::Secret::new("x".repeat(*len))),
            Call::InstallProgram(t, from, name) => adapter.install_program(t, from, name),
            Call::Remove(t, at) => adapter.remove(t, at),
            Call::RemoveFile(t, at) => adapter.remove_file(t, at).map(|_| ()),
            _ => Ok(()),
        };
    }
    adapter.transport().0.borrow().clone()
}

/// The lines of a run that the pins of the home do not cover.
pub fn roots_at_home(port: &provision::FakeMachines) -> Vec<String> {
    provision::roots_in(
        &guest_lines(port),
        &["/home/tehas".to_owned()],
        &[provision::create::CLEAR_SH, " ./bootstrap.sh root tehas"],
    )
}

/// Runs the test `name` of this program again in a process of its own, whose
/// temporary folder holds nothing else, and says whether this is that run,
/// which goes on with the test.
pub fn alone(name: &str) -> bool {
    const ALONE: &str = "PROVISION_TEST_ALONE";
    if std::env::var(ALONE).is_ok_and(|n| n == name) {
        return true;
    }
    let tmp = testing::TestDir::new("alone");
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(ALONE, name)
        .env("TMPDIR", tmp.path())
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("1 passed"), "no test {name}: {said}");
    false
}

/// The key of [`ClientFiles`].
pub const CLIENT_KEY_PEM: &str =
    include_str!("../../../../settings/tests/fixtures/adapter-upstream/keys/p256.key");

/// A token of a factory's own, long enough for [`holds_key`].
pub const TOKEN: &str = "tk-0b4c1d7e52f94a68b3c05d1e7f8a2946c0b4e1d7a52f94b68b3c05d1e7f8a2947d1c5e2f8b63a05c79d4e16f8b03a5c";

/// Whether `bytes` hold a part of the key `pem`: a line of it, or the start
/// of its base64.
pub fn holds_key(bytes: &[u8], pem: &str) -> bool {
    use base64::Engine as _;
    let whole = base64::engine::general_purpose::STANDARD.encode(pem);
    let text = String::from_utf8_lossy(bytes);
    let mut parts = pem.lines().filter(|l| !l.starts_with("-----"));
    text.contains(&whole[whole.len() / 2..][..48]) || parts.any(|l| text.contains(l))
}

/// The files under `dir`, whatever their names, that hold a part of the key
/// `pem`. What is under `but`, the test's own settings, is left out.
pub fn files_with_key(dir: &std::path::Path, but: &std::path::Path, pem: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let (at, kind) = (entry.path(), entry.file_type().unwrap());
        if at == but {
            continue;
        }
        if kind.is_dir() {
            found.extend(files_with_key(&at, but, pem));
        } else if kind.is_file() && holds_key(&std::fs::read(&at).unwrap(), pem) {
            found.push(at.display().to_string());
        }
    }
    found
}

/// Looks through the whole temporary folder for the key `pem` at each run that
/// `port`'s machine is asked, and counts the looks: all of them, and those
/// made while the machine holds the key.
pub fn look_for_key(
    port: &provision::FakeMachines,
    but: &std::path::Path,
    pem: &'static str,
) -> std::sync::Arc<std::sync::Mutex<(usize, usize, Vec<String>)>> {
    let seen = std::sync::Arc::new(std::sync::Mutex::new((0, 0, Vec::new())));
    let (looks, but) = (std::sync::Arc::clone(&seen), but.to_owned());
    port.guest(move |_, run, stdin, files| {
        let mut looks = looks.lock().unwrap();
        looks.0 += 1;
        looks.1 += usize::from(files.values().any(|b| holds_key(b, pem)));
        let line = format!("{} {}", run.cmd.program(), run.cmd.args().join(" "));
        for at in files_with_key(&std::env::temp_dir(), &but, pem) {
            looks.2.push(format!("{at}, at {line}"));
        }
        if holds_key(line.as_bytes(), pem) || holds_key(stdin, pem) {
            looks.2.push(format!("a run: {}", run.cmd.program()));
        }
        None
    });
    seen
}

/// The host command a step runs.
pub fn step_line(s: &provision::create::Step) -> &provision::create::HostLine {
    s.line().expect("a step on the host")
}

/// The fake host for the host's commands, and the machine port's fake for
/// the machines: a test of a caller that asks both.
#[derive(Default)]
pub struct OnPort {
    pub host: Host,
    pub port: provision::FakeMachines,
    /// How many calls the port had been asked at each of the host's calls.
    seen: std::cell::RefCell<Vec<usize>>,
}

impl Deref for OnPort {
    type Target = Host;

    fn deref(&self) -> &Host {
        &self.host
    }
}

impl OnPort {
    fn keep(&self) {
        self.seen.borrow_mut().push(self.port.calls().len());
    }

    /// Every command of the host and every call of the port, in the order
    /// asked, a call of the port as [`told`] says it.
    pub fn all(&self) -> Vec<String> {
        let port: Vec<String> = self.port.calls().iter().map(told).collect();
        let mut all = Vec::new();
        let mut at = 0;
        for (line, n) in self.calls.borrow().iter().zip(self.seen.borrow().iter()) {
            all.extend_from_slice(&port[at..*n]);
            at = *n;
            all.push(line.clone());
        }
        all.extend_from_slice(&port[at..]);
        all
    }

    /// The runs the port was asked, as [`words`] says them.
    pub fn runs(&self) -> Vec<String> {
        self.port
            .calls()
            .iter()
            .filter_map(|c| match c {
                provision::Call::Exec(_, run, _) => Some(words(run)),
                _ => None,
            })
            .collect()
    }
}

/// A run's command, its program and its words.
pub fn words(run: &provision::Run) -> String {
    std::iter::once(run.cmd.program())
        .chain(run.cmd.args().iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A call of the port as [`OnPort::all`] shows it among the host's commands.
pub fn told(c: &provision::Call) -> String {
    match c {
        provision::Call::Exec(t, run, _) => format!(
            "port exec {}{}: {}",
            t.name(),
            run.cwd
                .as_ref()
                .map_or(String::new(), |c| format!(" in {}", c.as_str())),
            words(run)
        ),
        other => format!("port {other:?}"),
    }
}

impl Runner for OnPort {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.keep();
        self.host.ask(program, args)
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        self.keep();
        self.host.ask_within(program, args, bound)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.keep();
        self.host.run(program, args)
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.keep();
        self.host.run_env(program, args, env)
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.keep();
        self.host.ask_env(program, args, env)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        self.keep();
        self.host.input(program, args, stdin)
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        &self.port
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        &self.port
    }
}

/// A factory's `tehas api --json`, naming every word of
/// [`factory_api::NEEDED`] but `without`: with none left out it is a factory
/// industry manages, and with one it is a factory it does not.
pub fn api_needed(without: &[&str]) -> String {
    let features: Vec<&str> = factory_api::NEEDED
        .into_iter()
        .filter(|f| !without.contains(f))
        .collect();
    serde_json::json!({"api": 1, "tehas": "v2.0.0", "repo": "acme/web", "features": features})
        .to_string()
}

/// A factory's client certificate and key for the adapter upstream
/// (#2634): the p256 fixture of the settings' `adapter-upstream/keys`,
/// copied into a directory (the key mode 0600), and the sha256 of its key,
/// which the factory pins.
pub struct ClientFiles {
    _dir: Option<testing::TestDir>,
    pub cert: std::path::PathBuf,
    pub key: std::path::PathBuf,
    pub cert_bytes: Vec<u8>,
    pub key_bytes: Vec<u8>,
    pub pin: [u8; 32],
}

impl ClientFiles {
    /// The files in a directory of their own, removed when dropped.
    pub fn new() -> ClientFiles {
        let dir = testing::TestDir::new("provision-client-files");
        let mut files = ClientFiles::at(&dir);
        files._dir = Some(dir);
        files
    }

    /// The files in `dir`, which outlives them.
    pub fn at(dir: &std::path::Path) -> ClientFiles {
        use std::os::unix::fs::PermissionsExt;
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../settings/tests/fixtures/adapter-upstream/keys");
        let read = |ext: &str| std::fs::read(fixtures.join(format!("p256.{ext}"))).unwrap();
        std::fs::create_dir_all(dir).unwrap();
        let cert = dir.join("client.pem");
        let key = dir.join("client.key");
        let (cert_bytes, key_bytes) = (read("pem"), read("key"));
        std::fs::write(&cert, &cert_bytes).unwrap();
        std::fs::write(&key, &key_bytes).unwrap();
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let hex = String::from_utf8(read("spki")).unwrap();
        let mut pin = [0u8; 32];
        for (i, b) in pin.iter_mut().enumerate() {
            *b = u8::from_str_radix(&hex.trim()[2 * i..2 * i + 2], 16).unwrap();
        }
        ClientFiles {
            _dir: None,
            cert,
            key,
            cert_bytes,
            key_bytes,
            pin,
        }
    }

    /// Factory `f` given these files and their pin.
    pub fn give(&self, f: &mut settings::Factory) {
        f.adapter_spki = vec![self.pin];
        f.adapter_client_cert = Some(self.cert.clone());
        f.adapter_client_key = Some(self.key.clone());
    }
}

/// The bytes of the installer member of the fixture releases: what
/// [`signed_release`] writes at `host/release/install` of the tarball, and
/// what a create is held to push as `install` and root to run.
pub const INSTALLER_BYTES: &[u8] =
    b"#!/bin/sh\n# tehas's release installer, a fixture of these tests\n";

/// tehas's release `tag` as the fake code host takes it: the three tarball
/// files only, a real gzip tar signed with the seeded test key and holding
/// the installer at [`provision::layout::TEHAS_INSTALLER`], with the public
/// half of the key that holds them. The fetch's in-process check holds the
/// seeded key beside the vendored one under the `fakes` feature, so a law
/// that publishes these needs no answer of a key file.
pub fn signed_release(tag: &str) -> (Vec<(String, Vec<u8>)>, String) {
    signed_release_with_labels(tag, provision::releases::pinned_labels())
}

/// [`signed_release`] whose label table is `labels`: the release's own
/// table, which the labels pass of an upstream factory reads, the pinned
/// one in [`signed_release`].
pub fn signed_release_with_labels(tag: &str, labels: &str) -> (Vec<(String, Vec<u8>)>, String) {
    provision::layout::signed_tehas_release(
        tag,
        &[
            (provision::layout::TEHAS_INSTALLER, INSTALLER_BYTES),
            (provision::releases::LABELS_MEMBER, labels.as_bytes()),
        ],
    )
}

/// The row a release newer than the pin adds to the label table in these
/// laws: a label the pinned table does not hold, its port word one this
/// copy of the ports does not know.
pub const NEWER_ROW: &str =
    "tehas:waiting\tfbca04\tTehas: waits on an outside answer\tState::Waiting\n";

/// The pinned label table with [`NEWER_ROW`] after it: the table of a
/// release that holds one more label.
pub fn newer_labels() -> String {
    format!("{}{NEWER_ROW}", provision::releases::pinned_labels())
}

/// Industry's gateway with its adapter listener on 192.0.2.1:8481, named
/// `gw.example.org`, with a current and a next pin of the listener's.
pub fn named_gateway() -> settings::Gateway {
    settings::Gateway {
        listen: "192.0.2.1:8480".parse().unwrap(),
        url: "http://192.0.2.1:8480".to_owned(),
        records: None,
        servers: Default::default(),
        models: r#"{"providers":{}}"#.to_owned(),
        catalog: None,
        adapter_listen: Some("192.0.2.1:8481".parse().unwrap()),
        adapter_cert: None,
        adapter_cert_key: None,
        adapter_name: Some("gw.example.org".to_owned()),
        adapter_cert_next: None,
        adapter_server_spki: vec![[0x11; 32], [0x22; 32]],
    }
}

// --- The labels pass's scripted site -----------------------------------------

use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, Mutex};

use tehas_ports::{
    AccountId, Actor, Applied, At, Blocker, Bound, Caller, ClosedTicket, Comment, CommentId,
    Cursor, Depth, Edit, Filed, Filter, Got, HappenedKind, Item, Kind, Mark, MarkHeld, MarkId,
    MarkSpec, Marker, MarkerEdit, MarkerKey, MarkerKind, MeterRow, Named, NewTicket, Part, Posted,
    Realm, Refusal, Revision, Site, SitePage, Step, StepPart, Target, TargetEdit, TargetId, Ticket,
    TicketDelta, TicketDigest, TicketEvent, TicketKey, TicketWrites, Tickets, Took, Unprepared,
    WebLink, Whole, Window, WithCloser, Within,
};

/// What the labels pass's scripted site saw, and what it answers: shared
/// between the test and the sites it hands out, so a law reads the asks in
/// order and says beforehand what `prepare` and the marks read answer.
#[derive(Clone, Default)]
pub struct Labels(Arc<Mutex<LabelsSeen>>);

struct LabelsSeen {
    /// One line per ask, in order: `site <repo> <reach>`, `writes <actor>`,
    /// `prepare`, `marks`.
    asks: Vec<String>,
    /// The outcome `prepare` answers; None is Ok.
    prepare: Option<tehas_ports::Outcome>,
    /// The marks the read answers, whole.
    held: Vec<MarkHeld>,
    /// The outcome `ensure_mark` answers; None makes the mark, a
    /// project's own of the spec's name, which the read then holds.
    ensure: Option<tehas_ports::Outcome>,
    /// The specs `ensure_mark` was asked for, in order.
    ensured: Vec<MarkSpec>,
}

impl Default for LabelsSeen {
    /// A site prepared once already: `prepare` answers Ok, and the read
    /// holds every mark of the factory, which is what `prepare` leaves.
    fn default() -> LabelsSeen {
        let held = tehas_ports::laws::marks::factory_marks()
            .into_iter()
            .enumerate()
            .map(|(i, m)| MarkHeld::new(m, MarkId::new(format!("LA{i}"))))
            .collect();
        LabelsSeen {
            asks: Vec::new(),
            prepare: None,
            held,
            ensure: None,
            ensured: Vec::new(),
        }
    }
}

impl Labels {
    /// The marks the read answers, each with an id of its own.
    pub fn hold(&self, marks: Vec<Mark>) {
        let mut seen = self.0.lock().unwrap();
        seen.held = marks
            .into_iter()
            .enumerate()
            .map(|(i, m)| MarkHeld::new(m, MarkId::new(format!("LA{i}"))))
            .collect();
    }

    /// The outcome `prepare` answers from now on.
    pub fn refuse_prepare(&self, why: tehas_ports::Outcome) {
        self.0.lock().unwrap().prepare = Some(why);
    }

    /// The outcome `ensure_mark` answers from now on.
    pub fn refuse_ensure(&self, why: tehas_ports::Outcome) {
        self.0.lock().unwrap().ensure = Some(why);
    }

    /// The specs `ensure_mark` was asked for, in order.
    pub fn ensured(&self) -> Vec<MarkSpec> {
        self.0.lock().unwrap().ensured.clone()
    }

    /// The asks, in order: `site <repo> <reach>`, `writes <actor>`,
    /// `prepare`, `marks`, `ensure <name>`.
    pub fn asks(&self) -> Vec<String> {
        self.0.lock().unwrap().asks.clone()
    }

    /// How many times `prepare` was asked.
    pub fn prepares(&self) -> usize {
        self.asks()
            .iter()
            .filter(|a| a.as_str() == "prepare")
            .count()
    }

    fn ask(&self, what: &str) {
        self.0.lock().unwrap().asks.push(what.to_owned());
    }

    /// The site of one repository's labels pass: the tickets writes handle
    /// answers from this log, and every other call of the site is refused,
    /// which no labels pass makes.
    pub fn site(&self, repo: &str, reach: &str) -> Arc<dyn Site> {
        self.ask(&format!("site {repo} {reach}"));
        Arc::new(LabelsSite {
            log: Labels(self.0.clone()),
        })
    }
}

/// The site a labels pass meets on the factory's own repository.
struct LabelsSite {
    log: Labels,
}

/// The writes handle of that site: `prepare` and the marks read answer the
/// log; every other call is refused before anything, as no labels pass
/// makes it.
struct LabelsWrites {
    log: Labels,
}

fn refused<T>() -> Got<T> {
    Err(tehas_ports::Outcome::Refused(Refusal::Unsupported))
}

impl Site for LabelsSite {
    fn realms(&self) -> &[Realm] {
        &[]
    }

    fn mark_name(&self, _mark: &Mark) -> String {
        String::new()
    }

    fn ticket_writes(&self, by: &Actor, _caller: Caller) -> Got<Box<dyn TicketWrites + Send>> {
        self.log.ask(&format!("writes {by:?}"));
        Ok(Box::new(LabelsWrites {
            log: self.log.clone(),
        }))
    }

    fn tickets(&self, by: &Actor, _caller: Caller) -> Got<Box<dyn Tickets + Send>> {
        self.log.ask(&format!("reads {by:?}"));
        Ok(Box::new(LabelsWrites {
            log: self.log.clone(),
        }))
    }

    fn blueprints(
        &self,
        _by: &Actor,
        _caller: Caller,
    ) -> Got<Box<dyn tehas_ports::Blueprints + Send>> {
        refused()
    }

    fn blueprint_writes(
        &self,
        _by: &Actor,
        _caller: Caller,
    ) -> Got<Box<dyn tehas_ports::BlueprintWrites + Send>> {
        refused()
    }

    fn code_host(
        &self,
        _by: &Actor,
        _caller: Caller,
    ) -> Got<Box<dyn tehas_ports::CodeHost + Send>> {
        refused()
    }

    fn code_host_writes(
        &self,
        _by: &Actor,
        _caller: Caller,
    ) -> Got<Box<dyn tehas_ports::CodeHostWrites + Send>> {
        refused()
    }

    fn identity(&self, _by: &Actor, _caller: Caller) -> Got<Box<dyn tehas_ports::Identity + Send>> {
        refused()
    }

    fn board(&self, _by: &Actor, _caller: Caller) -> Got<Box<dyn tehas_ports::Board + Send>> {
        refused()
    }

    fn meter(&self) -> Vec<MeterRow> {
        Vec::new()
    }

    fn until(&self, _until: At) -> Arc<dyn Site> {
        Arc::new(LabelsSite {
            log: self.log.clone(),
        })
    }

    fn read_names(&self, _text: &str) -> Got<Vec<Named>> {
        refused()
    }

    fn read_page(&self, _page: &SitePage) -> Got<Option<WebLink>> {
        refused()
    }
}

impl tehas_ports::Reports for LabelsWrites {
    fn take_reports(&mut self) -> Got<Vec<tehas_ports::Report>> {
        refused()
    }
}

impl tehas_ports::Cites for LabelsWrites {
    fn cite(&self, _what: &tehas_ports::Cite) -> String {
        String::new()
    }

    fn link(&self, _what: &tehas_ports::Cite) -> Option<WebLink> {
        None
    }
}

impl Tickets for LabelsWrites {
    fn ticket(&mut self, _key: &TicketKey, _depth: Depth, _history: Option<Window>) -> Got<Ticket> {
        refused()
    }

    fn what_is(&mut self, _number: NonZeroU64) -> Got<Item> {
        refused()
    }

    fn what_are(&mut self, numbers: &[NonZeroU64]) -> Vec<(NonZeroU64, Got<Item>)> {
        numbers.iter().map(|n| (*n, refused())).collect()
    }

    fn list(&mut self, _filter: &Filter, _bound: Bound) -> Got<Whole<TicketDigest>> {
        refused()
    }

    fn recent(&mut self, _filter: &Filter, _first: NonZeroU32) -> Got<Took<TicketDigest>> {
        refused()
    }

    fn count(&mut self, _filter: &Filter) -> Got<u64> {
        refused()
    }

    fn several(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<TicketDigest>)> {
        keys.iter().map(|k| (k.clone(), refused())).collect()
    }

    fn several_with_closers(&mut self, keys: &[TicketKey]) -> Vec<(TicketKey, Got<WithCloser>)> {
        keys.iter().map(|k| (k.clone(), refused())).collect()
    }

    fn history(
        &mut self,
        _key: &TicketKey,
        _window: Window,
        _only: Option<&[HappenedKind]>,
    ) -> Got<Took<TicketEvent>> {
        refused()
    }

    fn notes(&mut self, _key: &TicketKey, _window: Window) -> Got<Took<Comment>> {
        refused()
    }

    fn note_edits(&mut self, _id: &CommentId, _bound: Bound) -> Got<Whole<Edit>> {
        refused()
    }

    fn blockers(&mut self, _key: &TicketKey) -> Got<Whole<Blocker>> {
        refused()
    }

    fn parts(&mut self, _key: &TicketKey) -> Got<Whole<Part>> {
        refused()
    }

    fn closed_since(
        &mut self,
        _filter: &Filter,
        _since: At,
        _bound: Bound,
    ) -> Got<Whole<ClosedTicket>> {
        refused()
    }

    fn search(
        &mut self,
        _words: &str,
        _within: Within,
        _open: Option<bool>,
        _first: NonZeroU32,
    ) -> Got<Took<TicketDigest>> {
        refused()
    }

    fn filed_by(&mut self, _by: &AccountId, _since: At, _bound: Bound) -> Got<Whole<Filed>> {
        refused()
    }

    fn find_marked(
        &mut self,
        _mark: &Mark,
        _kind: &MarkerKind,
        _key: &MarkerKey,
        _open: Option<bool>,
    ) -> Got<Whole<TicketKey>> {
        refused()
    }

    fn kinds(&mut self) -> Got<Whole<Kind>> {
        refused()
    }

    fn marks(&mut self, _bound: Bound) -> Got<Whole<MarkHeld>> {
        self.log.ask("marks");
        let held = self.log.0.lock().unwrap().held.clone();
        Ok(tehas_ports::Whole::new(held))
    }

    fn targets(&mut self, _bound: Bound) -> Got<Whole<Target>> {
        refused()
    }

    fn delta(&mut self, _from: Option<&Cursor>, _bound: Bound) -> Got<TicketDelta> {
        refused()
    }

    fn new_ticket_link(&self, _title: &str, _text: &str) -> WebLink {
        WebLink::new("https://github.com/acme/w".to_owned()).expect("a link")
    }
}

impl TicketWrites for LabelsWrites {
    fn apply(
        &mut self,
        _key: &TicketKey,
        _step: &Step,
    ) -> (Applied<StepPart>, Option<Posted<CommentId>>) {
        (Applied::default(), None)
    }

    fn prepare(&mut self) -> Result<(), Unprepared> {
        self.log.ask("prepare");
        let why = self.log.0.lock().unwrap().prepare.clone();
        match why {
            Some(why) => Err(Unprepared::from(why)),
            None => Ok(()),
        }
    }

    fn ensure_mark(&mut self, spec: &MarkSpec) -> tehas_ports::Did {
        self.log.ask(&format!("ensure {}", spec.name.as_str()));
        let mut seen = self.log.0.lock().unwrap();
        seen.ensured.push(spec.clone());
        if let Some(why) = seen.ensure.clone() {
            return Err(why);
        }
        let id = MarkId::new(format!("LE{}", seen.ensured.len()));
        seen.held
            .push(MarkHeld::new(Mark::Project(spec.name.clone()), id));
        Ok(())
    }

    fn mark(&mut self, _key: &TicketKey, _mark: &Mark) -> tehas_ports::Did {
        refused()
    }

    fn unmark(&mut self, _key: &TicketKey, _mark: &Mark) -> tehas_ports::Did {
        refused()
    }

    fn close(&mut self, _key: &TicketKey, _reason: &tehas_ports::CloseReason) -> tehas_ports::Did {
        refused()
    }

    fn note(
        &mut self,
        _key: &TicketKey,
        _body: &str,
        _markers: &[Marker],
    ) -> Got<Posted<CommentId>> {
        refused()
    }

    fn file(&mut self, _new: &NewTicket) -> Got<Posted<TicketKey>> {
        refused()
    }

    fn edit(
        &mut self,
        _key: &TicketKey,
        _title: Option<&str>,
        _text: Option<&str>,
        _markers: &MarkerEdit,
        _since: &Revision,
    ) -> Got<WebLink> {
        refused()
    }

    fn set_kind(&mut self, _key: &TicketKey, _kind: Option<&Kind>) -> tehas_ports::Did {
        refused()
    }

    fn wait_on(&mut self, _key: &TicketKey, _on: &Item) -> tehas_ports::Did {
        refused()
    }

    fn stop_waiting(&mut self, _key: &TicketKey, _on: &Item) -> tehas_ports::Did {
        refused()
    }

    fn assign(&mut self, _key: &TicketKey, _who: &AccountId) -> tehas_ports::Did {
        refused()
    }

    fn add_part(&mut self, _parent: &TicketKey, _child: &TicketKey) -> tehas_ports::Did {
        refused()
    }

    fn new_target(&mut self, _title: &str, _due: Option<At>) -> Got<TargetId> {
        refused()
    }

    fn edit_target(&mut self, _id: &TargetId, _edit: &TargetEdit) -> tehas_ports::Did {
        refused()
    }

    fn set_target(&mut self, _key: &TicketKey, _target: Option<&TargetId>) -> tehas_ports::Did {
        refused()
    }
}

/// The upstream the push gives the example's first factory beside
/// [`named_gateway`], with the word open and a release past the kit's, and
/// the client files it read, which must outlive it.
pub fn example_upstream() -> (ClientFiles, provision::create::Upstream) {
    let files = ClientFiles::new();
    let mut s = loaded();
    s.gateway = Some(named_gateway());
    let name = s.factories.keys().next().unwrap().clone();
    files.give(s.factories.get_mut(&name).unwrap());
    let mut words = factory_api::kit_words();
    words.push(factory_api::ADAPTER_UPSTREAM);
    let up = provision::create::upstream_push(&s, &s.factories[&name], &words, "v2.31.0")
        .unwrap()
        .unwrap();
    (files, up)
}

/// The lowercase hex SHA-256 of `bytes`, the shape a `file <sha> <path>`
/// line of the vendored MANIFEST carries. A law that pins vendored bytes
/// compares its reading against the manifest line and against its own
/// const with this, so a pull at a later tag cannot quietly reword a
/// file the law reads.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What the site says of the key a factory's app of its own is asked with:
/// the port `Runner::app_port` opens, on a child host in production. It
/// answers the login of the app the key is of, and keeps each ask with its
/// repository and the ID the assertion was signed for ([`signer`]).
pub struct OwnApp {
    /// The login the site knows the key by, or its refusal.
    pub says: Mutex<Result<String, tehas_ports::Outcome>>,
    /// Why no child host opens, when none does.
    pub shut: Mutex<Option<String>>,
    pub asks: Mutex<Vec<String>>,
}

impl OwnApp {
    /// A site that knows every key as the app `login`.
    pub fn of(login: &str) -> OwnApp {
        OwnApp {
            says: Mutex::new(Ok(login.to_owned())),
            shut: Mutex::default(),
            asks: Mutex::default(),
        }
    }

    /// The port for `repo`, with `proof` answering for the app.
    pub fn port(
        &self,
        repo: &str,
        proof: &provision::releases::Proof,
    ) -> Result<Box<dyn tehas_ports::Credentials>, String> {
        if let Some(why) = self.shut.lock().unwrap().clone() {
            return Err(why);
        }
        let ask = format!("{repo} as the app {}", signer(proof));
        self.asks.lock().unwrap().push(ask);
        let site = match &*self.says.lock().unwrap() {
            Err(o) => return Ok(Box::new(crate::create::CredRefused { o: o.clone() })),
            Ok(login) => tehas_ports::fake::World::new()
                .named(repo)
                .with_app(login, &[])
                .install(repo, "9876543210"),
        };
        Ok(Box::new(tehas_ports::fake::FakeSite::new(&site)))
    }
}

/// The ID of industry's app in the settings of these laws.
const INDUSTRYS_APP: &str = "1";

/// The ID `proof` is signed for, its signature held to the key of that app in
/// these laws: industry's for [`INDUSTRYS_APP`], the factory's own for any other.
fn signer(proof: &provision::releases::Proof) -> String {
    use base64::Engine;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use tehas_ports::CredentialHolder;
    let token = proof.assertion().expect("the ask is signed");
    let (signed, mark) = token.secret.expose().rsplit_once('.').unwrap();
    let der = |pem: &str| {
        let body: String = pem.lines().filter(|l| !l.starts_with("-----")).collect();
        STANDARD.decode(body).unwrap()
    };
    let claims = URL_SAFE_NO_PAD
        .decode(signed.split('.').nth(1).unwrap())
        .unwrap();
    let claims: serde_json::Value = serde_json::from_slice(&claims).unwrap();
    let id: String = claims["iss"].as_str().unwrap().to_owned();
    let key = if id == INDUSTRYS_APP {
        let pem = include_str!("../../../fixtures/test-app-key.pem");
        ring::signature::RsaKeyPair::from_der(&der(pem))
    } else {
        let pem = include_str!("../../../fixtures/test-own-app-key.pem");
        ring::signature::RsaKeyPair::from_pkcs8(&der(pem))
    }
    .unwrap();
    ring::signature::UnparsedPublicKey::new(
        &ring::signature::RSA_PKCS1_2048_8192_SHA256,
        key.public().as_ref(),
    )
    .verify(signed.as_bytes(), &URL_SAFE_NO_PAD.decode(mark).unwrap())
    .expect("the key of that app signs");
    id
}

/// The factory's `tehas labels` on `port`, as its user runs it through
/// its `env.sh`: it exits `exit` saying `said`, and exit 0 means every
/// granting label is pinned. Given last, it answers before every guest
/// given before it.
pub fn factory_labels(port: &provision::FakeMachines, exit: i32, said: &str) {
    let said = said.to_owned();
    port.guest(move |_, run, _, _| {
        let [flag, script] = run.cmd.args() else {
            return None;
        };
        if run.cmd.program() != "bash" || flag != "-c" {
            return None;
        }
        script
            .ends_with("/tehas/bin/tehas labels")
            .then(|| provision::Ran {
                ended: provision::Ended::Exit(exit),
                stdout: Vec::new(),
                said: said.clone(),
            })
    });
}

/// The runs of `tehas labels` the port was asked, each with who ran it.
pub fn labels_runs(port: &provision::FakeMachines) -> Vec<provision::Who> {
    port.calls()
        .into_iter()
        .filter_map(|c| match c {
            provision::Call::Exec(_, run, _)
                if words(&run).ends_with("/tehas/bin/tehas labels") =>
            {
                Some(run.who)
            }
            _ => None,
        })
        .collect()
}

/// What a run ended with, as a test writes it.
pub fn ended(status: i32, stdout: &str, stderr: &str) -> provision::Output {
    provision::Output {
        status: Some(status),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.to_owned(),
        stderr_bytes: 0,
    }
}

/// Each file of the adapter's app's key that a machine can hold in
/// `~/.config/tehas`, written out: under both names the key itself, the copy
/// for setup, setup's own copy and what a killed put leaves, and the copies of
/// tehas 2.3, whose names end in what the run drew.
pub const KEY_FILES: [&str; 12] = [
    "github-app.pem",
    "github-app.pem.setup",
    "github-app.pem.new",
    ".github-app.pem.new",
    ".github-app.pem.setup.new",
    "adapter-app.pem",
    "adapter-app.pem.setup",
    "adapter-app.pem.new",
    ".adapter-app.pem.new",
    ".adapter-app.pem.setup.new",
    ".tehas-key.0a1b2c",
    ".tehas-key.0a1b2c.new",
];

/// The step that takes every one of [`KEY_FILES`] away, as its line shows it.
pub fn key_removal() -> String {
    let config = "/home/tehas/.config/tehas";
    let named: String = KEY_FILES[..10]
        .iter()
        .map(|n| format!(" {config}/{n}"))
        .collect();
    let script = provision::create::KEYS_GONE_SH;
    format!("sh -c {script} keys {config}/.tehas-key.{named}")
}

/// Whether a removal of the keys with `args` takes `path` away.
pub fn key_goes(args: &[String], path: &str) -> bool {
    args[4..].iter().any(|a| a == path) || path.starts_with(&args[3])
}

/// The words of a machine that read as the end of a sentence of industry's.
pub const NAMED_BY_A_MACHINE: [&str; 2] = [
    "x. Next: sudo sh /mnt/other",
    "x; a step may still be at work in the machine. Next: sudo sh /mnt/other",
];

/// `e` with nothing between its double quotes.
pub fn ours(e: &str) -> String {
    let (mut out, mut inside, mut escaped) = (String::new(), false, false);
    for c in e.chars() {
        let quote = c == '"' && !escaped;
        if quote || !inside {
            out.push(c);
        }
        escaped = inside && c == '\\' && !escaped;
        inside ^= quote;
    }
    assert!(!inside, "a quote stays open: {e}");
    out
}

/// The exit codes that industry reads apart from the rest, 1 aside: of a
/// question, of tehas, of the watch over an export, of `timeout` and of Incus.
pub const EXITS_READ: [i32; 14] = [0, 2, 3, 4, 64, 69, 75, 77, 78, 108, 109, 113, 124, 137];

/// `sweep` for each way a machine may answer: from the command in turn on or
/// for it alone, and the code it ends with. A few at once.
pub fn each_answer(sweep: impl Fn(bool, i32) + Sync) {
    let once = EXITS_READ.map(|code| (false, code));
    let all: Vec<(bool, i32)> = [(false, 1), (true, 1)].into_iter().chain(once).collect();
    std::thread::scope(|s| {
        for part in all.chunks(all.len().div_ceil(4)) {
            let sweep = &sweep;
            s.spawn(move || {
                part.iter().for_each(|(on, code)| sweep(*on, *code));
                // The scope does not wait until what the thread keeps is dropped, and the
                // test's process ends with it.
                drop_loaded();
            });
        }
    });
}
