//! The one fake of the containers' tests: a host that answers its command
//! lines, and the machine port's fake world, whose guest commands it
//! answers by the same table. A command, on the host or in a container, is
//! answered by the entry whose parts its line holds, the one with the most
//! text first; anything else exits 0. A step that runs (not asked) exits 0
//! unless its line holds a part of [`Fake::fail`]. A port call is shown as
//! [`told`] writes it, in the order asked, among the host's lines.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

use provision::Output;
use provision::create::Runner;
use provision::releases::Unanswered;
use provision::{
    Call, Ended, FakeMachines, Files, GuestPath, How, IncusMachines, Keep, Line as Sent,
    MachineState, Machines, Nic, Owner, Presence, Ran, Run, Secret, Service, Target, Transport,
    Who,
};
use tehas_ports::fake::World as CodeWorld;
use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op as SiteOp};
use tehas_ports::{
    Actor, AppFacts, AppMade, Caller, Credentials, Got, Login, Minted, Outcome, Report, Reports,
    Scope, SetupCode, SignInCode, SignedIn, Site, WebLink,
};

/// A line in the order asked: whether it was a question, and its text.
pub type Line = (bool, String);

/// The parts of a line, and how it exits, what it prints and what it says.
type Answer = (Vec<String>, i32, String, String);

/// How a host command that ran exits, by its line; None leaves it to the
/// fake's own answer.
type HostRuns = Box<dyn Fn(&str) -> Option<i32>>;

#[derive(Default)]
struct Shared {
    answers: Vec<Answer>,
    /// Each answer that stands once a step whose line holds the part ran.
    after: Vec<(String, Answer)>,
    fails: Vec<String>,
    unstarted: Vec<String>,
    seeds: Vec<(Target, GuestPath, Vec<u8>)>,
    /// Each host line, and how many port calls came before it.
    host: Vec<(bool, String, usize)>,
    /// What each host command and each run in a container was given on its
    /// standard input, by its line.
    inputs: Vec<(String, String)>,
    envs: Vec<(String, String)>,
    /// Each asking the release legs made, and whether the stranger was
    /// shown the repository.
    eyes: Vec<(String, bool)>,
    /// The stranger's reads counted when each lent child stood.
    stranger_at_mint: Vec<u64>,
    /// Whether the lent eye refuses: hidden reads answer `SignedOut`.
    refuse_lent: bool,
}

impl Shared {
    fn reply(&self, line: &str) -> Option<(i32, String, String)> {
        let best = self
            .answers
            .iter()
            .filter(|(parts, ..)| parts.iter().all(|p| line.contains(p.as_str())))
            .max_by_key(|(parts, ..)| parts.iter().map(String::len).sum::<usize>());
        best.map(|(_, status, out, err)| (*status, out.clone(), err.clone()))
    }

    fn run(&mut self, line: &str) -> (i32, String, String) {
        if self.fails.iter().any(|f| line.contains(f.as_str())) {
            return (1, String::new(), "failed".to_owned());
        }
        let now = self.after.iter().filter(|(part, _)| line.contains(part));
        self.answers.extend(now.map(|(_, a)| a.clone()));
        (0, String::new(), String::new())
    }
}

/// Where a release before 2.2.0-beta.1 keeps the digest it has applied.
pub const APPLIED_BEFORE: &str = "/var/lib/industry-workshop/applied";

/// What the question whether [`APPLIED_BEFORE`] is one line gets from `files`.
/// Nothing for any other run.
fn is_line(run: &Run, files: &Files) -> String {
    let [_, _, _, at, word] = run.cmd.args() else {
        return String::new();
    };
    if at != APPLIED_BEFORE {
        return String::new();
    }
    let at = GuestPath::new(at).unwrap();
    let alike = files.get(&at).map(Vec::as_slice) == Some(format!("{word}\n").as_bytes());
    if alike { "yes\n" } else { "no\n" }.to_owned()
}

/// What the question which of some paths stand gets from `files`. Nothing
/// for any other run.
fn standing(run: &Run, files: &Files) -> String {
    match run.cmd.args() {
        [_, ask, _, paths @ ..] if ask.starts_with("for f; do if [ -e ") => paths
            .iter()
            .filter(|p| {
                let under = format!("{p}/");
                files
                    .keys()
                    .any(|at| at.as_str() == **p || at.as_str().starts_with(&under))
            })
            .map(|p| format!("{p}\n"))
            .collect(),
        _ => String::new(),
    }
}

/// The fake host and its machines.
pub struct Fake {
    shared: Arc<Mutex<Shared>>,
    port: FakeMachines,
    /// The one repository the run reads from the code host, and its world.
    code: Option<(&'static str, CodeWorld)>,
    /// The world the App's tokens are minted in: the settings repository's
    /// alone, until a test puts another in its place.
    pub app: RefCell<CodeWorld>,
    /// The scope a mint answers in place of the one asked.
    pub other_scope: RefCell<Option<Scope>>,
    /// The repositories a stranger is shown.
    pub shown: RefCell<Vec<String>>,
    /// The containers there before the run: a launch of one is refused,
    /// and changes nothing.
    there: RefCell<BTreeSet<Target>>,
    host_runs: RefCell<Option<HostRuns>>,
}

/// The settings repository of these tests' hosts.
pub const SETTINGS_REPO: &str = "acme/settings";

/// A world whose App is installed on `repo`.
pub fn installed(repo: &str) -> CodeWorld {
    CodeWorld::new()
        .named(repo)
        .with_app("acme-industry[bot]", &[("contents", "read")])
        .install(repo, "77")
}

impl Default for Fake {
    fn default() -> Fake {
        Fake::new(None)
    }
}

impl Fake {
    /// A host whose code host holds `code`, the one repository a run reads.
    pub fn new(code: Option<(&'static str, CodeWorld)>) -> Fake {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let port = FakeMachines::new();
        let answers = Arc::clone(&shared);
        port.guest(move |t, run, stdin, files| {
            let mut s = answers.lock().unwrap_or_else(|e| e.into_inner());
            for (at, path, bytes) in &s.seeds {
                if at == t && !files.contains_key(path) {
                    files.insert(path.clone(), bytes.clone());
                }
            }
            let line = exec_text(t, run);
            if !stdin.is_empty() {
                s.inputs
                    .push((line.clone(), String::from_utf8_lossy(stdin).into_owned()));
            }
            let (status, stdout, said) = if run.keep == Keep::FirstLine {
                let (status, out, err) = s.reply(&line).unwrap_or_else(|| {
                    (
                        0,
                        is_line(run, files) + &standing(run, files),
                        String::new(),
                    )
                });
                // `test` writes nothing, whatever it answers.
                let quiet = run.cmd.program() == "test";
                let said = if status != 0 && err.is_empty() && !quiet {
                    "failed".to_owned()
                } else {
                    err
                };
                (status, out, said)
            } else {
                s.run(&line)
            };
            Some(Ran {
                ended: Ended::Exit(status),
                stdout: stdout.into_bytes(),
                said,
            })
        });
        Fake {
            shared,
            port,
            code,
            app: RefCell::new(installed(SETTINGS_REPO)),
            other_scope: RefCell::default(),
            shown: RefCell::default(),
            there: RefCell::default(),
            host_runs: RefCell::default(),
        }
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A line holding every one of `parts` exits `status` and prints
    /// `stdout`.
    pub fn answer(&self, parts: &[&str], status: i32, stdout: &str) {
        self.answer_error(parts, status, stdout, "");
    }

    /// [`Fake::answer`], saying `stderr`.
    pub fn answer_error(&self, parts: &[&str], status: i32, stdout: &str, stderr: &str) {
        self.shared().answers.push((
            parts.iter().map(|p| (*p).to_owned()).collect(),
            status,
            stdout.to_owned(),
            stderr.to_owned(),
        ));
    }

    /// Once a step whose line holds `ran` ran, a line holding every one of
    /// `parts` prints `stdout`, whatever it answered before.
    pub fn answer_after(&self, ran: &str, parts: &[&str], stdout: &str) {
        let parts = parts.iter().map(|p| (*p).to_owned()).collect();
        let answer = (parts, 0, stdout.to_owned(), String::new());
        self.shared().after.push((ran.to_owned(), answer));
    }

    /// The question which paths stand is answered from the container's files
    /// from now on, whatever answer it had.
    pub fn looks_at_files(&self) {
        self.port.guest(|_, run, _, files| {
            let there = standing(run, files);
            let ask = run
                .cmd
                .args()
                .get(1)
                .is_some_and(|a| a.starts_with("for f; do if [ -e "));
            ask.then(|| Ran {
                ended: Ended::Exit(0),
                stdout: there.into_bytes(),
                said: String::new(),
            })
        });
    }

    /// The host's commands that run are run by `runs`, where it does.
    pub fn host_runs(&self, runs: impl Fn(&str) -> Option<i32> + 'static) {
        *self.host_runs.borrow_mut() = Some(Box::new(runs));
    }

    /// A step whose line holds `part` fails when it runs.
    pub fn fail(&self, part: &str) {
        self.shared().fails.push(part.to_owned());
    }

    /// The service's container there from an earlier run, at `presence`,
    /// its device still its profile's.
    pub fn there(&self, s: Service, presence: Presence) -> &FakeMachines {
        let t = Target::Service(s);
        self.there.borrow_mut().insert(t.clone());
        self.port.machine(&t, presence)
    }

    /// The service's container there, running.
    pub fn running(&self, s: Service) -> &FakeMachines {
        self.there(s, Presence::Running)
    }

    /// The service's container as a run made it: running, its own device
    /// set to `nic`.
    pub fn made(&self, s: Service, nic: Nic) -> &FakeMachines {
        self.running(s).with_nic(&Target::Service(s), Some(nic))
    }

    /// `text` at `path` in the service's container: there now when the
    /// container is, and put back by the container's first command after
    /// a launch.
    pub fn seed(&self, s: Service, path: &str, text: &str) {
        let t = Target::Service(s);
        let p = GuestPath::new(path).unwrap();
        self.port.file(&t, &p, text.as_bytes());
        let mut shared = self.shared();
        shared
            .seeds
            .retain(|(at, path, _)| !(*at == t && *path == p));
        shared.seeds.push((t, p, text.as_bytes().to_vec()));
    }

    /// The machine port's fake world.
    pub fn port(&self) -> &FakeMachines {
        &self.port
    }

    /// Every line, on the host and of the port, in the order asked.
    pub fn lines(&self) -> Vec<Line> {
        let calls = self.port.calls();
        let host = self.shared().host.clone();
        let there = self.there.borrow();
        let show = |c: &Call| match c {
            Call::Launch(t, _) if there.contains(t) => (true, told(c)),
            c => shown(c),
        };
        let mut all = Vec::new();
        let mut at = 0;
        for (asked, line, seen) in host {
            all.extend(calls[at..seen].iter().map(show));
            at = seen;
            all.push((asked, line));
        }
        all.extend(calls[at..].iter().map(show));
        all
    }

    /// Every line of a step that ran: on the host, and each port call that
    /// may change a machine, but a run that only asks.
    pub fn ran(&self) -> Vec<String> {
        self.lines()
            .into_iter()
            .filter(|(asked, _)| !asked)
            .map(|(_, l)| l)
            .collect()
    }

    /// Every question, on the host and of the port.
    pub fn asked(&self) -> Vec<String> {
        self.lines()
            .into_iter()
            .filter(|(asked, _)| *asked)
            .map(|(_, l)| l)
            .collect()
    }

    /// Every line, asked or run, and every environment value.
    pub fn every_line(&self) -> Vec<String> {
        let mut all: Vec<String> = self.lines().into_iter().map(|(_, l)| l).collect();
        all.extend(self.shared().envs.iter().map(|(k, v)| format!("{k}={v}")));
        all
    }

    /// What each line was given: a host command's input, a run's in a
    /// container, and each body put there, by the line that took it.
    pub fn inputs(&self) -> Vec<(String, String)> {
        let mut all = self.shared().inputs.clone();
        let calls = self.port.calls();
        for (t, p, b) in self.port.bodies() {
            let put = calls
                .iter()
                .find(|c| matches!(c, Call::Put(at, to, _) if *at == t && to.path == p))
                .map(told)
                .unwrap_or_default();
            all.push((put, String::from_utf8_lossy(&b).into_owned()));
        }
        all
    }

    /// What a line holding `contains` was given.
    pub fn input_of(&self, contains: &str) -> Option<String> {
        self.inputs()
            .into_iter()
            .find(|(l, _)| l.contains(contains))
            .map(|(_, t)| t)
    }

    /// Each call made again through the Incus adapter, with what it was
    /// given: every line the adapter writes for it, and the length of what
    /// went on its standard input. A secret is in no line.
    pub fn adapter_lines(&self) -> Vec<(Vec<String>, Option<usize>)> {
        let adapter = IncusMachines::new(Lines::default());
        let bodies = self.port.bodies();
        let inputs = self.shared().inputs.clone();
        for c in self.port.calls() {
            // What a call answers is no matter here: only its lines are.
            let _ = match &c {
                Call::Launch(t, spec) => adapter.launch(t, spec),
                Call::Start(t) => adapter.start(t),
                Call::State(t) => adapter.status(t).map(|_| ()),
                Call::Nic(t) => adapter.nic(t).map(|_| ()),
                Call::SetNic(t, nic) => adapter.set_nic(t, nic).map(|_| ()),
                Call::Show(t, from, at) => adapter.show(t, from, at),
                Call::Shown(t) => adapter.shown(t).map(|_| ()),
                Call::Leases => adapter.leases().map(|_| ()),
                Call::Stop(t) => adapter.stop(t),
                Call::StopHard(t) => adapter.stop_hard(t),
                Call::Unplug(t) => adapter.unplug(t).map(|_| ()),
                Call::PlugIn(t) => adapter.plug_in(t).map(|_| ()),
                Call::Annexes => adapter.annexes().map(|_| ()),
                Call::Push(t, from, to, tree) => adapter.push(t, from, to, *tree),
                Call::InstallProgram(t, from, name) => adapter.install_program(t, from, name),
                Call::Read(t, p) => adapter.read(t, p).map(|_| ()),
                Call::Remove(t, p) => adapter.remove(t, p),
                Call::RemoveFile(t, p) => adapter.remove_file(t, p).map(|_| ()),
                Call::Put(t, to, _) => {
                    let body = bodies
                        .iter()
                        .find(|(at, p, _)| at == t && *p == to.path)
                        .map(|(_, _, b)| b.clone())
                        .unwrap_or_default();
                    // Every body a service puts is text: a unit, an env file.
                    let body = String::from_utf8(body).expect("a body put as text");
                    adapter.put(t, to, &Secret::new(body))
                }
                Call::Exec(t, run, input) => {
                    let mut run = run.clone();
                    if input.is_some() {
                        let line = exec_text(t, &run);
                        let given = inputs
                            .iter()
                            .find(|(l, _)| *l == line)
                            .map(|(_, i)| i.clone())
                            .unwrap_or_default();
                        run.stdin = Some(Secret::new(given));
                    }
                    adapter.exec(t, &run).map(|_| ())
                }
                _ => Ok(()),
            };
        }
        adapter.transport().0.borrow().clone()
    }

    /// The words alone of [`Fake::adapter_lines`].
    pub fn guest_lines(&self) -> Vec<Vec<String>> {
        self.adapter_lines().into_iter().map(|(l, _)| l).collect()
    }

    /// The code host's world.
    pub fn code(&self) -> &CodeWorld {
        &self.code.as_ref().expect("this host has no code host").1
    }

    /// Which eye answered each asking, in order: `true` where the stranger
    /// was shown the repository, `false` where the lent child stood.
    pub fn eyes(&self) -> Vec<(String, bool)> {
        self.shared().eyes.clone()
    }

    /// The stranger's reads counted when the last lent child stood.
    pub fn stranger_reads_at_mint(&self) -> Option<u64> {
        self.shared().stranger_at_mint.last().copied()
    }

    /// The lent eye refuses: hidden reads answer `SignedOut`, and no
    /// other eye opens in its place.
    pub fn refuse_lent_eye(&self) {
        self.shared().refuse_lent = true;
    }

    /// Every call that reached a factory's machine, and every line that ran
    /// tehas.
    pub fn factory_lines(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .port
            .calls()
            .iter()
            .filter(|c| on(c).is_some_and(|t| matches!(t, Target::Factory(_))))
            .map(|c| shown(c).1)
            .collect();
        out.extend(
            self.every_line()
                .into_iter()
                .filter(|l| l.contains("tehas ")),
        );
        out
    }

    fn host(&self, asked: bool, program: &str, args: &[String]) -> String {
        let l = format!("{program} {}", args.join(" "));
        let seen = self.port.calls().len();
        self.shared().host.push((asked, l.clone(), seen));
        l
    }

    fn out((status, stdout, stderr): (i32, String, String)) -> Output {
        Output {
            status: Some(status),
            stdout: stdout.into_bytes(),
            stderr: if status != 0 && stderr.is_empty() {
                "failed".to_owned()
            } else {
                stderr
            },
            stderr_bytes: 0,
        }
    }
}

impl Runner for Fake {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.port
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let l = self.host(true, program, args);
        let s = self.shared();
        if s.unstarted.iter().any(|u| l.starts_with(u.as_str())) {
            return Err(io::Error::new(io::ErrorKind::NotFound, "not found"));
        }
        Ok(Fake::out(s.reply(&l).unwrap_or_default()))
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let l = self.host(false, program, args);
        let own = self.host_runs.borrow().as_ref().and_then(|runs| runs(&l));
        Ok(Fake::out(match own {
            Some(status) => (status, String::new(), String::new()),
            None => self.shared().run(&l),
        }))
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.shared().envs.extend(env.iter().cloned());
        self.run(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let l = self.host(false, program, args);
        let mut s = self.shared();
        s.inputs
            .push((l.clone(), String::from_utf8_lossy(stdin).into_owned()));
        let out = s.run(&l);
        // A file for Caddy stands from here on, for what the same run asks of it
        // afterwards. The test writes the others.
        if let ("sh", [_, _, name, at, ..], 0) = (program, args, out.0)
            && name == "put"
            && at.starts_with(&std::env::temp_dir().display().to_string())
            && at.contains("/etc/caddy/")
            && let Some(folder) = std::path::Path::new(at).parent()
        {
            std::fs::create_dir_all(folder)?;
            std::fs::write(at, stdin)?;
        }
        Ok(Fake::out(out))
    }

    /// Whether a stranger is shown each of `repos`: those of
    /// [`Fake::shown`] alone.
    fn public(&self, repos: &[String]) -> Vec<Result<bool, Unanswered>> {
        let shown = self.shown.borrow();
        repos.iter().map(|r| Ok(shown.contains(r))).collect()
    }

    /// The credential port of every repository, over [`Fake::app`].
    fn credentials(&self, _repo: &str) -> Result<Box<dyn Credentials>, String> {
        let site = FakeSite::new(&self.app.borrow());
        Ok(match *self.other_scope.borrow() {
            None => Box::new(site),
            Some(scope) => Box::new(OtherScope(site, scope)),
        })
    }

    /// The asking the release legs make, answered from the world this host
    /// carries for `repo`: the facts read as a stranger name the eye. A
    /// shown repository answers on the stranger's eye and mints nothing; a
    /// hidden one on the lent child holding its one files token alone.
    fn release_site(&self, repo: &str) -> Result<(Arc<dyn Site>, bool), Unanswered> {
        let (given, world) = self
            .code
            .as_ref()
            .ok_or(format!("{repo}: this host has no code host to ask"))?;
        if *given != repo {
            return Err(format!("{repo}: this host reads {given} alone").into());
        }
        let asked = FakeSite::new(world);
        let shown = match asked
            .code_host(&Actor::Anonymous, Caller::new("annex.asking"))
            .and_then(|mut h| h.facts())
        {
            Ok(facts) => facts.public,
            // A hidden repository answers a stranger as one it does not know.
            Err(ref o) if matches!(o, Outcome::NotFound) => false,
            Err(o) => return Err(format!("the release repository {repo}: {}", o.line()).into()),
        };
        let mut s = self.shared();
        s.eyes.push((repo.to_owned(), shown));
        if shown {
            return Ok((Arc::new(asked), true));
        }
        s.stranger_at_mint.push(world.sent_by(&Actor::Anonymous));
        if s.refuse_lent {
            let refused = Faulty::new(FakeSite::new(world))
                .on(SiteOp::CodeHost(CodeHostOp::Release), Fault::SignedOut)
                .by(Actor::Ours(Scope::Files));
            return Ok((Arc::new(refused), false));
        }
        Ok((Arc::new(asked), false))
    }
}

/// A credential port that mints another scope than it is asked.
struct OtherScope(FakeSite, Scope);

impl Reports for OtherScope {
    fn take_reports(&mut self) -> Got<Vec<Report>> {
        self.0.take_reports()
    }
}

impl Credentials for OtherScope {
    fn app(&mut self) -> Got<AppFacts> {
        Credentials::app(&mut self.0)
    }
    fn is_group(&mut self, name: &Login) -> Got<bool> {
        self.0.is_group(name)
    }
    fn mint(&mut self, _scope: Scope) -> Got<Minted> {
        self.0.mint(self.1)
    }
    fn signed_in(&mut self, code: &SignInCode, back: &WebLink) -> Got<SignedIn> {
        self.0.signed_in(code, back)
    }
    fn app_made(&mut self, code: &SetupCode) -> Got<AppMade> {
        self.0.app_made(code)
    }
}

/// The machine a call is on, if it names one.
fn on(c: &Call) -> Option<&Target> {
    match c {
        Call::State(t)
        | Call::Launch(t, _)
        | Call::Start(t)
        | Call::Stop(t)
        | Call::Delete(t, _)
        | Call::WaitBooted(t, _)
        | Call::Limits(t)
        | Call::Resize(t, _)
        | Call::Nic(t)
        | Call::SetNic(t, _)
        | Call::Show(t, ..)
        | Call::Shown(t)
        | Call::StopHard(t)
        | Call::Unplug(t)
        | Call::PlugIn(t)
        | Call::Exec(t, ..)
        | Call::RunFed(_, t, ..)
        | Call::Push(t, ..)
        | Call::Put(t, ..)
        | Call::InstallProgram(t, ..)
        | Call::Read(t, _)
        | Call::Remove(t, _)
        | Call::RemoveFile(t, _)
        | Call::Pull(t, ..)
        | Call::Ids(t, _) => Some(t),
        _ => None,
    }
}

/// A run in a container as these tests show it: `exec <on>[ as <user>][ in
/// <cwd>][ with <K=V>]: <command>`.
pub fn exec_text(t: &Target, run: &Run) -> String {
    let mut at = format!("exec {}", t.name());
    if let Who::User { name, .. } = &run.who {
        at.push_str(&format!(" as {}", name.as_str()));
    }
    if let Some(cwd) = &run.cwd {
        at.push_str(&format!(" in {}", cwd.as_str()));
    }
    for (k, v) in &run.env {
        at.push_str(&format!(" with {}={v}", k.as_str()));
    }
    let mut cmd = vec![run.cmd.program().to_owned()];
    cmd.extend(run.cmd.args().iter().cloned());
    format!("{at}: {}", cmd.join(" "))
}

fn nic_text(nic: &Nic) -> String {
    let mut out = if nic.port_isolated {
        "isolated"
    } else {
        "open"
    }
    .to_owned();
    if let Some(a) = nic.ipv4 {
        out.push_str(&format!(" at {a}"));
    }
    if nic.ipv4_filtered {
        out.push_str(" filtered");
    }
    out
}

/// A port call as these tests show it, and whether it only asks.
pub fn shown(c: &Call) -> Line {
    let asks = match c {
        Call::Exec(_, run, input) => run.keep == Keep::FirstLine && input.is_none(),
        c => c.is_read(),
    };
    (asks, told(c))
}

/// A port call in the tests' words.
pub fn told(c: &Call) -> String {
    match c {
        Call::Exec(t, run, _) => exec_text(t, run),
        Call::Launch(t, spec) => format!(
            "launch {} {} cpus={} memory={}MiB {}{}",
            t.name(),
            spec.image.as_str(),
            spec.size.cpus(),
            spec.size.memory_mib(),
            nic_text(&spec.nic),
            spec.apparmor
                .as_deref()
                .map(|a| format!(" apparmor {a:?}"))
                .unwrap_or_default()
        ),
        Call::Start(t) => format!("start {}", t.name()),
        Call::Stop(t) => format!("stop {}", t.name()),
        Call::StopHard(t) => format!("stop {} in any case", t.name()),
        Call::Unplug(t) => format!("unplug {}", t.name()),
        Call::PlugIn(t) => format!("plug {} in", t.name()),
        Call::Annexes => "annexes".to_owned(),
        Call::State(t) => format!("state {}", t.name()),
        Call::WaitBooted(t, _) => format!("wait for {} to boot", t.name()),
        Call::Nic(t) => format!("nic {}", t.name()),
        Call::Shown(t) => format!("what {} is shown", t.name()),
        Call::Leases => "the addresses that the host gave".to_owned(),
        Call::Show(t, from, at) => {
            format!("show {} {} at {}", t.name(), from.as_str(), at.as_str())
        }
        Call::SetNic(t, nic) => format!("set nic {} {}", t.name(), nic_text(nic)),
        Call::Push(t, from, to, tree) => format!(
            "push{}{} {} {}:{}",
            if *tree { " tree" } else { "" },
            match &to.owner {
                Some(Owner::User(u)) => format!(" as {}", u.as_str()),
                _ => String::new(),
            },
            from.as_str(),
            t.name(),
            to.path.as_str()
        ),
        Call::Put(t, to, _) => {
            let owner = match &to.owner {
                Owner::Root => "root:root".to_owned(),
                Owner::User(u) => format!("{0}:{0}", u.as_str()),
                Owner::Group(g) => format!("root:{}", g.as_str()),
            };
            format!(
                "put {}:{} {owner} {:04o}",
                t.name(),
                to.path.as_str(),
                to.mode.bits()
            )
        }
        Call::InstallProgram(t, from, name) => format!(
            "install {} as {}:/usr/local/bin/{}",
            from.as_str(),
            t.name(),
            name.as_str()
        ),
        Call::Read(t, p) => format!("read {}:{}", t.name(), p.as_str()),
        Call::Remove(t, p) => format!("remove {}:{}", t.name(), p.as_str()),
        Call::RemoveFile(t, p) => format!("remove file {}:{}", t.name(), p.as_str()),
        other => format!("{other:?}"),
    }
}

/// A transport that keeps each line and the length of its input, and
/// answers every one with exit 0 and nothing printed.
#[derive(Default)]
struct Lines(RefCell<Vec<(Vec<String>, Option<usize>)>>);

impl Transport for Lines {
    fn call(&self, line: &Sent, stdin: Option<&[u8]>, _: How) -> io::Result<Output> {
        self.0
            .borrow_mut()
            .push((line.argv(), stdin.map(<[u8]>::len)));
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }
}
