//! `create` on the `incus` backend (spec, "Backends"): a system container
//! for one factory, with its instance directory and tokens, then tehas's own
//! commands on it.
//!
//! Where tehas comes from is the backend's [`settings::Source`]:
//!
//! - A **release** (the default): industry downloads the tag's signed release
//!   and its installer here, checks the installer's signature with the key
//!   every tehas release is signed with, pushes the files in and runs the
//!   installer as root (tehas `host/release/install`: it checks the tarball,
//!   makes the user and prepares the machine with that release's
//!   `bootstrap.sh`). Then `tehas setup`, as the factory's user, with the
//!   values of the factory's `instance.env` (tehas `host/docs/new-project.md`,
//!   "The install").
//! - A **checkout** of the platform repository: cloned at the tag and pushed
//!   in, then `bootstrap.sh` and `install.sh` (tehas `host/docs/host.md`,
//!   "Installing a factory"). For developing tehas.
//!
//! The steps are worked out first, then run in order, and the first that
//! fails stops the rest. Running it again is safe: the container, the user
//! and tehas itself are made only when missing, and the instance directory,
//! the tokens and tehas's own commands are applied each time, as tehas runs
//! them.

use std::io::{self, BufRead, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::backend::{Output, first_line};
use settings::envfile::{sets, value_of};

/// One command, with what it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub what: String,
    pub program: &'static str,
    pub args: Vec<String>,
    /// Variables set for the command alone. A secret travels here, never in
    /// `args` (AGENTS.md rule 5).
    pub env: Vec<(String, String)>,
    /// Skip the step when this command of `check` exits 0: what it makes
    /// is there already.
    pub unless: Option<Vec<String>>,
    /// The program `unless` runs: incus, unless a step says otherwise.
    pub check: &'static str,
    /// Given on its standard input, and never shown: a secret on its way
    /// into a credential or a file of the workshop's container travels here.
    pub stdin: Option<String>,
    /// The container whose boot this step waits for: the step asks for its
    /// state, again and again, until [`boot_state`] says it has booted.
    pub boot_of: Option<String>,
    /// Its failure quotes the last line it printed on standard error: tehas
    /// names there what it refused.
    pub last_error: bool,
}

impl Step {
    pub(crate) fn new(what: &str, program: &'static str, args: Vec<String>) -> Step {
        Step {
            what: what.to_owned(),
            program,
            args,
            env: Vec::new(),
            unless: None,
            check: "incus",
            stdin: None,
            boot_of: None,
            last_error: false,
        }
    }

    /// Skip it when `program args` exits 0.
    pub(crate) fn unless_cmd(mut self, program: &'static str, args: &[&str]) -> Step {
        self.check = program;
        self.unless = Some(args.iter().map(|a| (*a).to_owned()).collect());
        self
    }

    /// Give it `text` on its standard input.
    pub(crate) fn input(mut self, text: String) -> Step {
        self.stdin = Some(text);
        self
    }

    /// `incus` with `args`: the shape every part of industry uses to talk to
    /// a machine.
    pub fn incus(what: &str, args: &[&str]) -> Step {
        Step::new(
            what,
            "incus",
            args.iter().map(|a| (*a).to_owned()).collect(),
        )
    }

    fn unless(mut self, args: &[&str]) -> Step {
        self.unless = Some(args.iter().map(|a| (*a).to_owned()).collect());
        self
    }
}

/// Runs a program. Real, or a fake in the tests.
pub trait Runner {
    /// Run quietly and return what it printed.
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output>;
    /// Run with its output on the terminal, for the long steps.
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output>;
    /// `run`, with `env` set for the command. A runner that does not care
    /// about the environment keeps `run`.
    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        let _ = env;
        self.run(program, args)
    }
    /// `run_env`, keeping the last line the command printed on standard
    /// error for its failure. A runner that cannot keep it keeps `run_env`.
    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.run_env(program, args, env)
    }
    /// `ask`, with `env` set for the command: a token for a command whose
    /// output is needed.
    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        let _ = env;
        self.ask(program, args)
    }
    /// Run quietly with `stdin` on its standard input, the way a secret
    /// reaches a command, and return what it printed.
    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let _ = (program, args, stdin);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this runner gives no standard input",
        ))
    }
    /// `input`, waiting up to `bound` rather than the bound on a question:
    /// for a command that carries a large file, such as a post to the
    /// warehouse. A fake that has no clock keeps `input`.
    fn input_within(
        &self,
        program: &str,
        args: &[String],
        stdin: &[u8],
        bound: Duration,
    ) -> io::Result<Output> {
        let _ = bound;
        self.input(program, args, stdin)
    }
    /// `ask`, waiting up to `bound` rather than the bound on a question: for
    /// a command that does work, such as a prune of a large build cache. A
    /// fake that has no clock keeps `ask`.
    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        let _ = bound;
        self.ask(program, args)
    }
    /// Let `time` pass between two questions. A fake lets none pass.
    fn pause(&self, time: Duration) {
        let _ = time;
    }
    /// The root of GitHub's API that [`crate::github`] asks. A fake points
    /// it at a fake GitHub.
    fn github_api(&self) -> String {
        github_client::API.to_owned()
    }
}

pub struct System;

impl Runner for System {
    fn pause(&self, time: Duration) {
        std::thread::sleep(time);
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        let mut command = Command::new(program);
        command
            .args(args)
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        bounded(program, command, None, ASK_BOUND)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        // A secret on its way in: written to the child, never through a shell.
        let mut command = Command::new(program);
        command.args(args);
        bounded(program, command, Some(stdin.to_vec()), ASK_BOUND)
    }

    fn input_within(
        &self,
        program: &str,
        args: &[String],
        stdin: &[u8],
        bound: Duration,
    ) -> io::Result<Output> {
        let mut command = Command::new(program);
        command.args(args);
        bounded(program, command, Some(stdin.to_vec()), bound)
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let mut command = Command::new(program);
        command.args(args);
        bounded(program, command, None, ASK_BOUND)
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        let mut command = Command::new(program);
        command.args(args);
        bounded(program, command, None, bound)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.run_env(program, args, &[])
    }

    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        let mut child = Command::new(program)
            .args(args)
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| io::Error::new(e.kind(), format!("{program}: {e}")))?;
        // Each line still reaches the terminal as it comes.
        let mut last = String::new();
        if let Some(pipe) = child.stderr.take() {
            let mut terminal = io::stderr();
            for line in io::BufReader::new(pipe).split(b'\n') {
                let line = line?;
                let _ = terminal.write_all(&line);
                let _ = terminal.write_all(b"\n");
                let text = first_line(&line);
                if !text.is_empty() {
                    last = text;
                }
            }
        }
        let status = child.wait()?;
        Ok(Output {
            status: status.code(),
            stdout: Vec::new(),
            stderr: last,
        })
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        let status = Command::new(program)
            .args(args)
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Stdio::null())
            .status()
            .map_err(|e| io::Error::new(e.kind(), format!("{program}: {e}")))?;
        Ok(Output {
            status: status.code(),
            ..Output::default()
        })
    }
}

/// What a factory's machine is made from.
pub struct Machine<'a> {
    pub name: &'a str,
    pub user: &'a str,
    pub image: &'a str,
    pub cpus: u32,
    pub memory_gib: u32,
}

impl Machine<'_> {
    pub fn home(&self) -> String {
        format!("/home/{}", self.user)
    }

    /// The platform checkout on the machine (`Source::Checkout`).
    pub fn platform(&self) -> String {
        format!("{}/tehas/platform", self.home())
    }

    /// The release in use on the machine (`Source::Release`): tehas's
    /// `~/tehas/current`, a link to `versions/<tag>`.
    pub fn current(&self) -> String {
        format!("{}/tehas/current", self.home())
    }

    /// `incus exec` as root.
    pub fn root(&self, args: &[&str]) -> Vec<String> {
        let mut out = vec!["exec", self.name, "--"];
        out.extend_from_slice(args);
        out.into_iter().map(str::to_owned).collect()
    }
}

/// Make the container and the user, and wait for systemd. Each only when
/// missing.
/// Machines on one bridge reach each other directly, past the host's
/// firewall. With port isolation a factory's machine reaches only the host
/// and the outside: a cycle in one factory cannot read another's dashboard,
/// previews or Protolab, which listen without a login on the machine's
/// address for the front proxy on the host.
const ISOLATION: &str = "security.port_isolation=true";
const ISOLATED: &str = "eth0,security.port_isolation=true";

pub fn machine_steps(m: &Machine<'_>) -> Vec<Step> {
    let cpus = m.cpus.to_string();
    let memory = format!("limits.memory={}GiB", m.memory_gib);
    let cpu = format!("limits.cpu={cpus}");
    let id = m.root(&["id", "-u", m.user]);
    let id: Vec<&str> = id.iter().map(String::as_str).collect();
    vec![
        // Nesting, and the two system calls Docker in a container needs
        // answered by the host, give the factory its own Docker daemon.
        Step::incus(
            "make the container",
            &[
                "launch",
                m.image,
                m.name,
                "-c",
                "security.nesting=true",
                "-c",
                "security.syscalls.intercept.mknod=true",
                "-c",
                "security.syscalls.intercept.setxattr=true",
                "-c",
                &cpu,
                "-c",
                &memory,
                "--device",
                ISOLATED,
            ],
        )
        .unless(&["info", m.name]),
        Step::incus("start it", &["start", m.name]).unless(&["exec", m.name, "--", "true"]),
        boot_step(m.name),
        Step::incus(
            "make the factory user",
            &m.root(&["useradd", "--create-home", "--shell", "/bin/bash", m.user])
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        )
        .unless(&id),
        // A machine made before isolation, or by hand, gets it too. Its
        // network device comes from the profile until it is overridden,
        // and only its own device can be read.
        Step::incus(
            "give the machine its own network device",
            &["config", "device", "override", m.name, "eth0", ISOLATION],
        )
        .unless(&[
            "config",
            "device",
            "get",
            m.name,
            "eth0",
            "security.port_isolation",
        ]),
        Step::incus(
            "isolate it from the other machines",
            &["config", "device", "set", m.name, "eth0", ISOLATION],
        ),
        // systemd works out tehas.slice's MemoryMax=75% when it loads the
        // unit, so a machine given more memory while it runs keeps the old
        // ceiling until a reload. A reload stops nothing.
        Step::incus(
            "let systemd see the machine's size",
            &m.root(&["systemctl", "daemon-reload"])
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        ),
    ]
}

/// The cleaner's timer. tehas's cleaner (`tehasbot clean`) runs every hour
/// and keeps the state store's daily backup.
pub const CLEAN_TIMER: &str = "tehas-clean.timer";

/// The share of the machine's memory tehas.slice may use: its
/// `MemoryMax=75%` (tehas `host/slice/tehas.slice`).
pub const SLICE_SHARE: u64 = 75;

const GIB: u64 = 1 << 30;

/// Bytes of an Incus memory value: a number with an optional unit, as
/// `limits.memory` takes it. None for anything else, a percentage among
/// them.
pub fn memory_bytes(value: &str) -> Option<u64> {
    let value = value.trim();
    let split = value
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(value.len());
    let (number, unit) = value.split_at(split);
    let number: u64 = number.parse().ok()?;
    let scale: u64 = match unit {
        "" | "B" => 1,
        "kB" => 1000,
        "MB" => 1000u64.pow(2),
        "GB" => 1000u64.pow(3),
        "TB" => 1000u64.pow(4),
        "KiB" => 1 << 10,
        "MiB" => 1 << 20,
        "GiB" => 1 << 30,
        "TiB" => 1 << 40,
        _ => return None,
    };
    number.checked_mul(scale)
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GiB", bytes as f64 / GIB as f64)
}

/// Whether tehas.slice's `MemoryMax`, as `systemctl show -p MemoryMax
/// --value` answers it, is [`SLICE_SHARE`] of `memory_gib`. systemd rounds
/// to its pages, so within a hundredth counts. A slice with no ceiling, or
/// an answer that is not a number, is a mismatch too: the check fails
/// closed.
pub fn slice_check(memory_max: &str, memory_gib: u32) -> Result<(), String> {
    let want = u64::from(memory_gib) * GIB / 100 * SLICE_SHARE;
    let have = memory_max.trim();
    let Ok(bytes) = have.parse::<u64>() else {
        return Err(format!(
            "tehas.slice's MemoryMax is {have:?}, not {SLICE_SHARE}% of the size's {memory_gib} GiB ({})",
            gib(want)
        ));
    };
    if bytes.abs_diff(want) > want / 100 {
        return Err(format!(
            "tehas.slice's MemoryMax is {}, not {SLICE_SHARE}% of the size's {memory_gib} GiB ({}): \
             systemd in the machine does not see its size",
            gib(bytes),
            gib(want)
        ));
    }
    Ok(())
}

/// The command that answers tehas.slice's `MemoryMax` in the machine.
pub fn slice_memory_max(m: &Machine<'_>) -> Vec<String> {
    m.root(&[
        "systemctl",
        "show",
        "tehas.slice",
        "-p",
        "MemoryMax",
        "--value",
    ])
}

/// Ask the machine for its slice and check it, see [`slice_check`].
pub fn check_slice<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<(), String> {
    let out = runner
        .ask("incus", &slice_memory_max(m))
        .map_err(|e| format!("read tehas.slice: {e}"))?;
    if !out.ok() {
        return Err(format!("read tehas.slice: {}", out.failure()));
    }
    slice_check(&String::from_utf8_lossy(&out.stdout), m.memory_gib)
}

/// One `limits.*` key of the machine, as `incus config get` answers it.
fn limit<R: Runner>(runner: &R, m: &Machine<'_>, key: &str) -> Result<String, String> {
    let args = ["config", "get", m.name, key].map(str::to_owned);
    let out = runner
        .ask("incus", &args)
        .map_err(|e| format!("read {key} of {}: {e}", m.name))?;
    if !out.ok() {
        return Err(format!("read {key} of {}: {}", m.name, out.failure()));
    }
    Ok(first_line(&out.stdout))
}

/// How a machine's limits differ from its size: a line for each key that
/// does, naming what the machine has and what the size wants.
pub fn limits_off<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<Vec<String>, String> {
    let cpu = limit(runner, m, "limits.cpu")?;
    let memory = limit(runner, m, "limits.memory")?;
    let mut off = Vec::new();
    if cpu != m.cpus.to_string() {
        off.push(format!("limits.cpu is {cpu:?}, its size has {}", m.cpus));
    }
    if memory_bytes(&memory) != Some(u64::from(m.memory_gib) * GIB) {
        off.push(format!(
            "limits.memory is {memory:?}, its size has {}GiB",
            m.memory_gib
        ));
    }
    Ok(off)
}

/// Bring a machine that is there to its size: `limits.cpu` and
/// `limits.memory`, which Incus applies to a running machine at once. A
/// machine not made yet is left to the launch, which gives it the size.
///
/// Less memory under a running machine can kill a cycle's processes, so a
/// running machine is only ever given more (AGENTS.md rule 3); a smaller
/// size waits for the machine to be stopped. A limit that cannot be read
/// stops the create (rule 2).
pub fn resize<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let there = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        runner.ask("incus", &args).is_ok_and(|o| o.ok())
    };
    if !there(&["info", m.name]) {
        return Ok(());
    }
    let off = limits_off(runner, m)?;
    if off.is_empty() {
        say("the machine is at its size");
        return Ok(());
    }
    let memory = limit(runner, m, "limits.memory")?;
    let shrinks = memory_bytes(&memory).is_none_or(|have| have > u64::from(m.memory_gib) * GIB);
    if shrinks && there(&["exec", m.name, "--", "true"]) {
        return Err(format!(
            "limits.memory of {name} is {memory:?} and its size has {gib}GiB: less memory under a \
             running machine can kill its cycles. Drain it (industry factory drain {name}), stop it \
             (industry factory stop {name}), then create it again",
            name = m.name,
            gib = m.memory_gib,
        ));
    }
    let cpu = format!("limits.cpu={}", m.cpus);
    let memory = format!("limits.memory={}GiB", m.memory_gib);
    run_steps(
        runner,
        &[Step::incus(
            &format!("give the machine its size ({})", off.join("; ")),
            &["config", "set", m.name, &cpu, &memory],
        )],
        say,
    )
}

/// How long a container gets to boot. A boot takes seconds, so this is long
/// enough for a loaded host, and short enough to tell a person soon.
const BOOT_LIMIT: Duration = Duration::from_secs(300);
const BOOT_PAUSE: Duration = Duration::from_secs(2);
/// The two bounds on one question about the boot, and what each covers:
/// [`ASK_BOUND`] is industry's own, on the call to `incus` (a wedged daemon
/// never answers it); these two are `timeout`'s, on the program `incus exec`
/// runs inside the container, which `incus` has no limit of its own for.
/// [`BOOT_LIMIT`] is looked at only between questions, so a question with no
/// answer at all is ended by [`ASK_BOUND`], not by it.
const BOOT_ASK: &str = "20s";
const BOOT_KILL: &str = "--kill-after=2s";
/// How long any one question waits: past what `timeout` gives the program
/// `incus exec` runs inside the container (`BOOT_ASK`, then `BOOT_KILL` more
/// to one that ignored the TERM), with room left for the transport.
const ASK_BOUND: Duration = Duration::from_secs(25);
/// How often the wait looks to see whether the child has exited.
const ASK_POLL: Duration = Duration::from_millis(20);

/// What a question that outlived its bound says. The same shape as
/// backend's timed-out `incus`, so a caller reads one form of failure.
fn no_answer(program: &str, bound: Duration) -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        format!("{program}: no answer in {bound:?}"),
    )
}

/// Run `command` with `stdin` as its input, or none, and return what it
/// printed within `bound`, [`ASK_BOUND`] for a question. A child still
/// running at the bound is killed and reaped, so nothing of the question is
/// left behind.
///
/// The input and both outputs each have a thread: a child that prints more
/// than a pipe holds, or takes none of its input, still leaves this thread
/// free to watch the clock. Killing the child closes its pipes, which ends
/// those threads.
fn bounded(
    program: &str,
    mut command: Command,
    stdin: Option<Vec<u8>>,
    bound: Duration,
) -> io::Result<Output> {
    let named = |e: io::Error| io::Error::new(e.kind(), format!("{program}: {e}"));
    let mut child = command
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(named)?;
    let began = Instant::now();
    // The writer owns the only end of the input, so the child sees its end
    // when the write is done.
    let writer = match (child.stdin.take(), stdin) {
        (Some(mut pipe), Some(text)) => Some(thread::spawn(move || pipe.write_all(&text))),
        _ => None,
    };
    let out = reader(child.stdout.take());
    let err = reader(child.stderr.take());
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if began.elapsed() < bound => thread::sleep(ASK_POLL),
            ended => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = (out.join(), err.join());
                return Err(match ended {
                    Err(e) => named(e),
                    _ => no_answer(program, bound),
                });
            }
        }
    };
    let joined = |t: thread::JoinHandle<io::Result<Vec<u8>>>| {
        t.join()
            .unwrap_or_else(|_| Err(io::Error::other("the reader panicked")))
            .map_err(named)
    };
    let stdout = joined(out)?;
    let stderr = joined(err)?;
    // A child that exits before taking all of its input breaks the pipe, and
    // its exit status is the answer to report. A broken write counts only when
    // the child says it succeeded.
    if let Some(writer) = writer {
        let wrote = writer
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the writer panicked")));
        if status.success() {
            wrote.map_err(named)?;
        }
    }
    Ok(Output {
        status: status.code(),
        stdout,
        stderr: first_line(&stderr),
    })
}

fn reader<R: Read + Send + 'static>(pipe: Option<R>) -> thread::JoinHandle<io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            pipe.read_to_end(&mut bytes)?;
        }
        Ok(bytes)
    })
}

/// How `timeout` exits when it ended the question, by TERM or by KILL.
const TIMED_OUT: [i32; 2] = [124, 137];

/// Wait until `container` has booted, see [`boot_state`]. `--wait` cannot do
/// this: it blocks for as long as the boot lasts, and it returns at once
/// when the bus is not up yet.
pub(crate) fn boot_step(container: &str) -> Step {
    let args = [
        BOOT_KILL,
        BOOT_ASK,
        "incus",
        "exec",
        container,
        "--",
        "systemctl",
        "is-system-running",
    ];
    Step {
        boot_of: Some(container.to_owned()),
        ..Step::new(
            "wait for systemd",
            "timeout",
            args.map(str::to_owned).to_vec(),
        )
    }
}

/// Where a boot stands, from one answer of `systemctl is-system-running`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Boot {
    /// It has finished, and steps may go on.
    Done,
    /// It has finished with a unit failed. What a failed unit means belongs
    /// to the steps that need it: one failed timer does not stop a create.
    Degraded,
    /// Not finished, or nothing could say. This names what was seen.
    Waiting(String),
}

/// Any answer other than these two means wait: the states of a boot, but
/// also `offline` and a failure to reach the bus, which is how a container
/// answers before systemd has got that far.
pub fn boot_state(out: &Output) -> Boot {
    if out.ok() {
        return Boot::Done;
    }
    let state = first_line(&out.stdout);
    if state == "degraded" {
        return Boot::Degraded;
    }
    if out.status.is_some_and(|s| TIMED_OUT.contains(&s)) {
        return Boot::Waiting("no answer".to_owned());
    }
    if state.is_empty() {
        return Boot::Waiting(format!("none, {}", out.failure()));
    }
    Boot::Waiting(state)
}

/// Ask until the boot is over. Stops when it does not end within
/// [`BOOT_LIMIT`]: the steps after this one need a machine that is up.
fn wait_for_boot<R: Runner>(
    runner: &R,
    step: &Step,
    container: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let mut spent = Duration::ZERO;
    let mut seen = String::new();
    loop {
        let began = Instant::now();
        let out = runner
            .ask(step.program, &step.args)
            // A question the runner could not answer at all ends the wait:
            // asking again would wait as long, and the machine is not there
            // to say anything. The line names the step and the timeout.
            .map_err(|e| format!("{}: {container}: {e}", step.what))?;
        let state = match boot_state(&out) {
            Boot::Done => return Ok(()),
            Boot::Degraded => {
                say(&format!(
                    "{}: {container} is degraded, a unit failed",
                    step.what
                ));
                return Ok(());
            }
            Boot::Waiting(state) => state,
        };
        if state != seen {
            say(&format!("{}: {state}", step.what));
            seen = state;
        }
        spent += began.elapsed() + BOOT_PAUSE;
        if spent >= BOOT_LIMIT {
            return Err(format!(
                "{}: container {container} has not booted after {} seconds, \
                 last state: {seen}; `incus exec {container} -- systemctl list-jobs` \
                 shows what it waits for",
                step.what,
                BOOT_LIMIT.as_secs(),
            ));
        }
        runner.pause(BOOT_PAUSE);
    }
}

/// The user's numeric ids on the machine, for the files pushed to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ids {
    pub uid: u32,
    pub gid: u32,
}

/// Where a machine offering SSH keeps its rules for sshd.
pub const SSHD_RULES: &str = "/etc/ssh/sshd_config.d/10-industry.conf";

/// What the factory's `[machine]` adds to the image, so a rebuilt machine
/// has it too. Nothing when the table is empty. Safe to run again: packages
/// that are there are left alone, so a run upgrades nothing under a cycle.
pub fn machine_extra_steps(
    m: &Machine<'_>,
    ids: Ids,
    extra: &settings::FactoryMachine,
) -> Vec<Step> {
    let incus = |what: &str, cmd: &[&str]| {
        let args = m.root(cmd);
        Step::new(what, "incus", args)
    };
    let mut packages: Vec<&str> = extra.packages.iter().map(String::as_str).collect();
    let ssh = !extra.ssh_keys.is_empty();
    if ssh && !packages.contains(&"openssh-server") {
        packages.push("openssh-server");
    }
    let mut steps = Vec::new();
    if !packages.is_empty() {
        let installed = [&["dpkg", "-s"][..], &packages[..]].concat();
        let installed = m.root(&installed);
        let installed: Vec<&str> = installed.iter().map(String::as_str).collect();
        let install = [
            &[
                "env",
                "DEBIAN_FRONTEND=noninteractive",
                "apt-get",
                "install",
                "-y",
                "-q",
                "--",
            ][..],
            &packages[..],
        ]
        .concat();
        steps.push(
            incus("refresh the package index", &["apt-get", "update", "-q"]).unless(&installed),
        );
        steps.push(incus("install the factory's packages", &install).unless(&installed));
    }
    if ssh {
        let home = m.home();
        let rules = format!(
            "PasswordAuthentication no\nKbdInteractiveAuthentication no\n\
             PermitRootLogin no\nAllowUsers {}\n",
            m.user
        );
        let keys: String = extra.ssh_keys.iter().map(|k| format!("{k}\n")).collect();
        let authorized = format!("{home}/.ssh/authorized_keys");
        let dot_ssh = format!("{home}/.ssh");
        steps.extend([
            incus("write sshd's rules", &["tee", SSHD_RULES]).input(rules),
            incus("check sshd's rules", &["sshd", "-t"]),
            // As the factory's user: root writing in a directory that user
            // owns would follow a link planted there.
            as_user(
                m,
                ids,
                &home,
                "make ~/.ssh",
                &["install", "-d", "-m", "700", "--", &dot_ssh],
            ),
            as_user(
                m,
                ids,
                &home,
                "write the keys that may log in",
                &["tee", "--", &authorized],
            )
            .input(keys),
            as_user(
                m,
                ids,
                &home,
                "close the keys file",
                &["chmod", "600", "--", &authorized],
            ),
            incus("offer SSH", &["systemctl", "enable", "--now", "ssh"]),
            incus(
                "start sshd with its rules",
                &["systemctl", "restart", "ssh"],
            ),
        ]);
    }
    steps
}

/// The key every tehas release is signed with: tehas `host/release/minisign.pub`,
/// the one its installer carries, as the pull step took it from the pinned
/// release (`cargo xtask tehas pull`). The installer checks the tarball with
/// it; industry checks the installer. Never a key from the download.
pub const RELEASE_KEY: &str = include_str!("../../../vendor/tehas/host/release/minisign.pub");

/// Where the release's files go on the machine, for the installer's `--from`.
pub const RELEASE_DIR: &str = "/var/tmp/tehas-release";

/// The files of a release industry needs: the tarball with its checksum and
/// signature, which the installer checks, and the installer with its own
/// signature, which industry checks.
pub fn release_files(tag: &str) -> [String; 5] {
    let tarball = format!("tehas-{tag}-linux-x86_64.tar.gz");
    [
        tarball.clone(),
        format!("{tarball}.sha256"),
        format!("{tarball}.minisig"),
        "install".to_owned(),
        "install.minisig".to_owned(),
    ]
}

/// The step that checks the installer's signature, in `dir`, against `key`,
/// a file holding [`RELEASE_KEY`].
pub fn check_step(dir: &Path, key: &Path) -> Step {
    Step::new(
        "check the installer's signature",
        "minisign",
        [
            "-q",
            "-V",
            "-p",
            &key.display().to_string(),
            "-m",
            &dir.join("install").display().to_string(),
            "-x",
            &dir.join("install.minisig").display().to_string(),
        ]
        .map(str::to_owned)
        .to_vec(),
    )
}

/// Put the release's files on the machine and run its installer as root: it
/// checks the tarball, makes the user and prepares the machine with that
/// release's `bootstrap.sh`, then puts the release in `~/tehas/versions/<tag>`
/// with `~/tehas/current` pointing at it.
pub fn release_steps(m: &Machine<'_>, dir: &Path, tag: &str) -> Vec<Step> {
    let install = format!("{RELEASE_DIR}/install");
    vec![
        Step::incus(
            "clear the release directory on the machine",
            &m.root(&["rm", "-rf", "--", RELEASE_DIR])
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        ),
        // The installer apt-gets minisign before that release's bootstrap.sh
        // refreshes the package index, and a fresh image has none.
        Step::incus(
            "refresh the package index",
            &m.root(&["apt-get", "update", "-q"])
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        ),
        Step::new(
            "push the release",
            "incus",
            vec![
                "file".into(),
                "push".into(),
                "--recursive".into(),
                dir.display().to_string(),
                format!("{}/var/tmp/", m.name),
            ],
        ),
        Step::incus(
            &format!("install tehas {tag}"),
            &m.root(&[
                "sh",
                &install,
                "--version",
                tag,
                "--from",
                RELEASE_DIR,
                m.user,
            ])
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ),
    ]
}

/// The incus command that exits 0 when the machine runs tehas `tag` from a
/// release: `~/tehas/current` is the installer's link to it.
pub fn at_tag(m: &Machine<'_>, tag: &str) -> Vec<String> {
    m.root(&[
        "sh",
        "-c",
        &format!("test \"$(readlink -- {})\" = versions/{tag}", m.current()),
    ])
}

/// What `tehas setup` is given: the factory's required settings, from its
/// `instance.env`, and the model endpoint its `models.json` names for the
/// provider. The token it needs is in the tokens file pushed before it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub instance: settings::Instance,
    pub endpoint: String,
    /// Where the app's key is on the machine for `tehas setup` to install.
    pub app_key: Option<String>,
    /// The industry's app (`[github] app_id`), which `tehas setup` is told
    /// to act as; tehas looks its installation up itself.
    pub app_id: Option<u64>,
    /// The option that names the labelers, as tehas at the factory's tag
    /// spells it ([`labelers_option`]).
    pub labelers_option: &'static str,
}

/// The first tehas release that finds its app's installation itself, which
/// is all industry gives it: the app's ID and key.
pub const MIN_TEHAS: &str = "v0.27.0";

/// The first tehas release that trusts a second app as its millwright,
/// `TEHAS_MILLWRIGHT_APP`. A factory with an app of its own needs it:
/// industry's millwright acts as industry's app, which is then not the
/// factory's.
pub const MIN_TEHAS_FACTORY_APP: &str = "v0.30.0";

/// The app a factory acts as, industry's app, and, when the two differ, the
/// login of industry's app, which the factory trusts as its millwright.
pub struct FactoryApp {
    pub app: crate::github::App,
    pub industry: crate::github::App,
    pub millwright: Option<String>,
}

impl FactoryApp {
    /// For `f` at `tag`, from its tokens: its own `[github]` with
    /// [`settings::FACTORY_APP_KEY`], else industry's app. Both logins are
    /// looked up only for a factory with an app of its own, whose slug must
    /// be its key's. A release
    /// older than [`MIN_TEHAS_FACTORY_APP`] cannot have one; a tag that is no
    /// release is the owner's to place.
    pub fn of<R: Runner>(
        r: &R,
        s: &settings::Settings,
        f: &settings::Factory,
        tokens: &str,
        tag: Option<&str>,
    ) -> Result<FactoryApp, String> {
        let industry =
            crate::github::App::from(settings::app_id(s, tokens)?, &settings::app_key(tokens)?)?;
        let Some(g) = &f.app else {
            return Ok(FactoryApp {
                app: industry.clone(),
                industry,
                millwright: None,
            });
        };
        if let Some(t) = tag
            && crate::lifecycle::is_release_tag(t)
            && crate::lifecycle::newer(MIN_TEHAS_FACTORY_APP, t)
        {
            return Err(format!(
                "{}: tehas {t} is older than {MIN_TEHAS_FACTORY_APP}, the first release that trusts industry's app \
                 as its millwright while acting as an app of its own; set the tag to {MIN_TEHAS_FACTORY_APP} or later, \
                 or take [github] out of its factory.toml",
                f.name
            ));
        }
        let app = crate::github::App::from(g.app_id, &settings::factory_app_key(tokens, &f.name)?)?;
        // The slug in the settings is what the workshop knows the factory's
        // pull requests by: it must be the key's.
        let login = crate::github::login(r, &app)?;
        if login != g.login() {
            return Err(format!(
                "{}: the key in its secrets is of the app {login}, and its factory.toml names {} (ID {}): \
                 put the slug and the key of one app",
                f.name,
                g.login(),
                g.app_id
            ));
        }
        let millwright = crate::github::login(r, &industry)?;
        Ok(FactoryApp {
            app,
            industry,
            millwright: Some(millwright),
        })
    }
}

/// Refuse a tehas release older than [`MIN_TEHAS`], naming both. A tag that
/// is no release, such as a branch of a checkout, is the owner's to place.
pub fn check_min_tehas(tag: &str) -> Result<(), String> {
    if crate::lifecycle::is_release_tag(tag) && crate::lifecycle::newer(MIN_TEHAS, tag) {
        return Err(format!(
            "tehas {tag} is older than {MIN_TEHAS}, the first release that acts as industry's GitHub App; \
             set the factory's tag to {MIN_TEHAS} or later"
        ));
    }
    Ok(())
}

/// What a tehas older than [`MIN_TEHAS`] still reads in `instance.env`: the
/// app's installation on the factory's repository and the app's login. An
/// upgrade pushes the new file before the machine's old tehas runs `tehas
/// update`, and that tehas refuses an app ID with no installation. tehas
/// from [`MIN_TEHAS`] warns of both on every command and ignores them, so
/// they are written only for a tehas that reads them (see
/// [`reads_old_app_lines`]).
pub struct OldTehas {
    pub installation: u64,
    pub login: String,
}

/// Whether tehas at `tag` reads [`OldTehas`] beside the app ID: a release
/// older than [`MIN_TEHAS`]. A tag that is no release, or none (an untagged
/// checkout), cannot be placed, so it gets the lines: a newer tehas only
/// warns of them, an older one refuses to run without them.
pub fn reads_old_app_lines(tag: Option<&str>) -> bool {
    match tag {
        Some(t) if crate::lifecycle::is_release_tag(t) => crate::lifecycle::newer(MIN_TEHAS, t),
        _ => true,
    }
}

impl OldTehas {
    /// Looked up when tehas at `tag` reads it ([`reads_old_app_lines`]),
    /// none otherwise: nothing is asked of GitHub for a tehas that ignores
    /// it.
    pub fn when_read<R: Runner>(
        r: &R,
        app: &crate::github::App,
        repo: &str,
        tag: Option<&str>,
    ) -> Result<Option<OldTehas>, String> {
        if reads_old_app_lines(tag) {
            OldTehas::look_up(r, app, repo).map(Some)
        } else {
            Ok(None)
        }
    }

    /// Looked up as the app on `repo` (`owner/name`), the JSON Web Token in
    /// a request's header only.
    pub fn look_up<R: Runner>(
        r: &R,
        app: &crate::github::App,
        repo: &str,
    ) -> Result<OldTehas, String> {
        Ok(OldTehas {
            installation: crate::github::installation(r, app, repo)?,
            login: crate::github::login(r, app)?,
        })
    }
}

/// `text`, a factory's `instance.env`, naming the industry's app and nothing
/// of an app of the factory's own: the ID is `[github] app_id`, and the
/// installation and logins are looked up. `old`, when given, is written
/// beside it for a tehas older than [`MIN_TEHAS`]; without it, the file
/// names neither, even when the factory's copy still does. tehas sources
/// the file as shell, so the ID's line is last.
pub fn with_app_id(
    text: &str,
    app_id: u64,
    millwright: Option<&str>,
    old: Option<&OldTehas>,
) -> String {
    let mut out: String = text
        .lines()
        .filter(|l| {
            sets(l).is_none_or(|n| {
                n != "TEHAS_GITHUB_APP_ID"
                    && n != MILLWRIGHT_APP
                    && !settings::OBSOLETE_INSTANCE.contains(&n)
            })
        })
        .map(|l| format!("{l}\n"))
        .collect();
    // An old-tag tehas reads these while it runs `tehas update` to the new
    // tag; the new tehas ignores them with a warning.
    if let Some(old) = old {
        out.push_str(&format!(
            "# Set by industry for a tehas older than {MIN_TEHAS}.\n\
             TEHAS_GITHUB_APP_INSTALLATION={}\nTEHAS_BOT_LOGIN={}\n",
            old.installation, old.login
        ));
    }
    out.push_str(&format!(
        "# Set by industry: the app it acts as.\nTEHAS_GITHUB_APP_ID={app_id}\n"
    ));
    if let Some(login) = millwright {
        out.push_str(&format!(
            "# Set by industry: its millwright, industry's app.\n{MILLWRIGHT_APP}={login}\n"
        ));
    }
    out
}

/// The setting of tehas [`MIN_TEHAS_FACTORY_APP`] and later that names a
/// second app the factory trusts as its millwright. Industry writes it and
/// drops any line of the factory's own copy.
pub const MILLWRIGHT_APP: &str = "TEHAS_MILLWRIGHT_APP";

impl Setup {
    /// The arguments after `tehas`.
    pub fn args(&self) -> Vec<String> {
        let i = &self.instance;
        let mut args: Vec<String> = [
            "setup",
            "--repo",
            &i.repo,
            self.labelers_option,
            &i.labellers.join(" "),
            "--control-issue",
            &i.control.to_string(),
            "--provider",
            &i.provider,
            "--model",
            &i.model,
            "--endpoint",
            &self.endpoint,
        ]
        .map(str::to_owned)
        .to_vec();
        if let (Some(id), Some(key)) = (self.app_id, &self.app_key) {
            args.extend([
                "--app-id".to_owned(),
                id.to_string(),
                "--app-key-file".to_owned(),
                key.clone(),
            ]);
        }
        args
    }
}

/// Where tehas comes from, as files on this machine.
pub enum From<'a> {
    /// A checkout of the platform at the factory's tag. With `replace`, put
    /// in place of the one on the machine, for an upgrade; otherwise one
    /// there already is kept.
    Checkout { platform: &'a Path, replace: bool },
    /// The release's files, downloaded and checked here, and what
    /// `tehas setup` is given once they are installed.
    Release { setup: &'a Setup },
}

/// Where the factory's files come from on this machine.
pub struct Sources<'a> {
    pub from: From<'a>,
    /// `factories/<project>/`.
    pub instance: &'a Path,
    /// The files of it tehas reads: all but `factory.toml`.
    pub instance_files: &'a [String],
    /// `instance.env` as pushed, with the size's concurrency.
    pub instance_env: &'a Path,
    /// `models.json` as pushed when industry writes it, pointed at the
    /// gateway; none when the factory has its own.
    pub models: Option<&'a Path>,
    /// A one-line file naming the instance directory on the machine.
    pub instance_dir: &'a Path,
    /// The factory's tokens: its `~/.config/tehas/env`.
    pub env: &'a Path,
    /// The private key of the factory's GitHub App, when it names one.
    pub app_key: Option<&'a Path>,
    /// Switch the factory's MCP server on: it is in `[workshop]` or a managed
    /// factory of `[concierge]`, and its tokens carry the switch and the keys.
    pub mcp: bool,
}

/// Where an upgrade from a checkout stages the new checkout and keeps the
/// old one: beside `~/tehas`, not in it, as `install.sh` owns what is in it.
pub fn staging(user: &str) -> String {
    format!("/home/{user}/tehas-upgrade")
}

/// Where tehas keeps a factory's app key on the machine (tehas
/// `docs/specs/2026-10-24-github-app.md`, "Settings").
pub fn app_key_on_machine(user: &str) -> String {
    format!("/home/{user}/.config/tehas/github-app.pem")
}

/// Where industry puts the app key for `tehas setup`, which checks it and
/// installs it in place; removed once setup has run.
pub fn app_key_for_setup(user: &str) -> String {
    format!("{}.setup", app_key_on_machine(user))
}

/// The directory the instance goes to on the machine.
pub fn instance_on_machine(user: &str) -> String {
    format!("/home/{user}/.config/tehas/instance")
}

/// Quote one word for a `sh -c`/`bash -c` script: single quotes, with every
/// single quote in the word closed, escaped and reopened. The one copy on
/// purpose: adopt, archive and millwright each had their own escaper, and a
/// fix to one does not reach the others.
pub fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// Ask `step` and return its standard output, or say why it failed: the
/// `what` of the step is the name said when the command did not work. The
/// step is asked, not run, so a caller that needs its answer keeps it instead
/// of sending it to the terminal. `ask_as_user` is this for a step built by
/// [`as_user`], which is the common case.
pub fn ask_step<R: Runner>(runner: &R, step: &Step) -> Result<Vec<u8>, String> {
    let out = runner
        .ask(step.program, &step.args)
        .map_err(|e| format!("{}: {e}", step.what))?;
    if !out.ok() {
        return Err(format!("{}: {}", step.what, out.failure()));
    }
    Ok(out.stdout)
}

/// One command as the factory's user, whose answer the command needs: the
/// step `as_user` builds, asked rather than run.
pub fn ask_as_user<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    cwd: &str,
    what: &str,
    cmd: &[&str],
) -> Result<Vec<u8>, String> {
    ask_step(runner, &as_user(m, ids, cwd, what, cmd))
}

/// A command as the factory's user, in `cwd`, with its systemd user manager
/// reachable: tehas enables and restarts its units. runuser is no login, so
/// the tools tehas's bootstrap puts in the user's home are named on PATH:
/// `gh` and the pinned tools in `~/tehas/bin` and `~/.local/bin`, and the
/// cargo that builds tehas's programs from a checkout in `~/.cargo/bin`.
pub fn as_user(m: &Machine<'_>, ids: Ids, cwd: &str, what: &str, cmd: &[&str]) -> Step {
    let runtime = format!("/run/user/{}", ids.uid);
    let home = m.home();
    let path = format!(
        "PATH={home}/tehas/bin:{home}/.local/bin:{home}/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
    );
    let mut args: Vec<String> = [
        "exec",
        m.name,
        "--cwd",
        cwd,
        "--env",
        &format!("XDG_RUNTIME_DIR={runtime}"),
        "--env",
        &format!("DBUS_SESSION_BUS_ADDRESS=unix:path={runtime}/bus"),
        "--env",
        &path,
        "--",
        "runuser",
        "-u",
        m.user,
        "--",
    ]
    .map(str::to_owned)
    .to_vec();
    args.extend(cmd.iter().map(|a| (*a).to_owned()));
    Step::new(what, "incus", args)
}

/// The install in three parts, for what a failure puts back.
pub struct Parts {
    /// tehas's checkout and the directories: before any file of the
    /// factory's is replaced.
    pub prepare: Vec<Step>,
    /// The instance and the tokens pushed, through the tehas command that
    /// takes them (`tehas setup`, or `install.sh` from a checkout). A failure
    /// here puts the factory's previous files back.
    pub apply: Vec<Step>,
    /// After tehas has taken the files.
    pub finish: Vec<Step>,
}

/// Put tehas, the instance and the tokens in place, then run tehas's own
/// commands: for a checkout `bootstrap.sh` and `install.sh`, as root and
/// then as the factory's user; for a release `tehas setup` as the user, the
/// release itself having been installed by [`release_steps`].
pub fn install_steps(m: &Machine<'_>, ids: Ids, src: &Sources<'_>) -> Vec<Step> {
    let p = install_parts(m, ids, src);
    [p.prepare, p.apply, p.finish].concat()
}

/// The instance files tehas reads, and where each is taken from. Only what
/// a push needs is here: a name with nowhere to come from cannot be built,
/// which is what rules out the dummy paths a full install needs besides
/// these.
pub struct InstancePush<'a> {
    /// `factories/<project>/`: where a file the factory holds itself is read
    /// from. Not pushed as a directory.
    pub dir: &'a Path,
    /// The names tehas reads in its instance directory: `instance.env`,
    /// `models.json`, `settings.json`, `sandbox.Dockerfile`, and nothing else. `settings` gates
    /// the names a factory's directory may hold when the command reads it;
    /// this is the last gate before they reach a command line.
    pub files: &'a [String],
    /// `instance.env` as pushed, with the size's concurrency.
    pub instance_env: &'a Path,
    /// `models.json` as industry wrote it, for a factory on the gateway;
    /// none when the factory has its own, which `dir` then holds.
    pub models: Option<&'a Path>,
}

/// The file of a factory's directory tehas reads in its instance, by name.
const INSTANCE_NAMES: [&str; 4] = [
    "instance.env",
    settings::MODELS,
    "settings.json",
    "sandbox.Dockerfile",
];

/// The pushes of the instance files tehas reads: the files the image is
/// built on. `install` pushes them inside its own steps; an upgrade from a
/// release pushes them before `tehas update`, so the new release builds its
/// image on what the factory's files say now and not on what they said
/// before. A name outside [`INSTANCE_NAMES`] pushes nothing: it would be an
/// absolute path or a `../` on the destination of an `incus file push`.
pub fn instance_push_steps(m: &Machine<'_>, ids: Ids, push: &InstancePush<'_>) -> Vec<Step> {
    let uid = ids.uid.to_string();
    let gid = ids.gid.to_string();
    let instance = instance_on_machine(m.user);
    let incus = |what: &str, args: Vec<String>| Step::new(what, "incus", args);
    let push_step = |from: &Path, to: &str, mode: &str| {
        vec![
            "file".into(),
            "push".into(),
            from.display().to_string(),
            format!("{}{to}", m.name),
            "--uid".into(),
            uid.clone(),
            "--gid".into(),
            gid.clone(),
            "--mode".into(),
            mode.into(),
        ]
    };
    push.files
        .iter()
        .filter(|f| INSTANCE_NAMES.contains(&f.as_str()))
        .map(|f| {
            let from = match (f.as_str(), push.models) {
                ("instance.env", _) => push.instance_env.to_path_buf(),
                (settings::MODELS, Some(models)) => models.to_path_buf(),
                _ => push.dir.join(f),
            };
            incus(
                &format!("push {f}"),
                push_step(&from, &format!("{instance}/{f}"), "0600"),
            )
        })
        .collect()
}

/// The files an upgrade from a release pushes before `tehas update`, chosen
/// where the install chooses them ([`instance_files`]): the same set, minus
/// industry's gateway `models.json`, which is built from industry's own
/// models and the pool's servers, and no cycle runs between the two pushes
/// to read the old one.
pub struct UpgradeFiles {
    /// The scratch file the `instance.env` step names, whose directory this
    /// owns. No method hands its steps out: a caller reaches them only
    /// through [`UpgradeFiles::run`], which takes the pushes, so it cannot
    /// hold one after the directory it names is gone.
    work: Scratch,
    dir: PathBuf,
    files: Vec<String>,
}

/// What the upgrade pushes, in the same steps the install uses (see
/// [`instance_push_steps`]). An `instance.env` industry cannot read stops
/// the upgrade here, as it does before `create` touches a machine.
pub fn upgrade_files(
    f: &settings::Factory,
    size: &settings::Size,
    app_id: u64,
    millwright: Option<&str>,
    old: Option<&OldTehas>,
    tokens: &str,
    models: &[(String, String)],
) -> Result<UpgradeFiles, String> {
    let repo_env = f.dir.join("instance.env");
    let text =
        std::fs::read_to_string(&repo_env).map_err(|e| format!("{}: {e}", repo_env.display()))?;
    let name = cycles_setting(&f.tag)?;
    let sized = instance_env(
        &settings::with_lines(&with_app_id(&text, app_id, millwright, old), models),
        size.concurrency,
        &f.tag,
    )?;
    let work = Scratch::new(&f.name).map_err(|e| format!("a scratch directory: {e}"))?;
    let env_file = work.0.join("instance.env");
    std::fs::write(&env_file, &sized).map_err(|e| format!("{}: {e}", env_file.display()))?;
    // Only the owner can read the tokens, as in `install`.
    let tokens_file = work.0.join("env");
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tokens_file)
        .and_then(|mut file| file.write_all(tokens.as_bytes()))
        .map_err(|e| format!("{}: {e}", tokens_file.display()))?;
    // The copy goes to the factory before `tehas update`, which builds its
    // image on it and sources it as shell, so this is the only check it gets
    // before the machine reads it: the install's own comes after. The size
    // sets the variable, so the factory's file must not, and the file that
    // would be pushed must set it exactly once, to the size's value
    // (AGENTS.md rule 2). The other name must not be in it at all: tehas
    // from MAX_CYCLES_FROM refuses the old one.
    for n in [TICKET_CONCURRENCY, MAX_CYCLES] {
        if settings::envfile::value_of(&text, n).is_some() {
            return Err(format!(
                "{}: {n} is set by the factory's size in industry.toml; take it out",
                repo_env.display(),
            ));
        }
    }
    let on_disk =
        std::fs::read_to_string(&env_file).map_err(|e| format!("{}: {e}", env_file.display()))?;
    let got: Vec<(String, String)> = settings::envfile::parse(&on_disk)
        .into_iter()
        .filter(|(n, _)| n == TICKET_CONCURRENCY || n == MAX_CYCLES)
        .collect();
    let want = [(name.to_owned(), size.concurrency.to_string())];
    if got != want {
        return Err(format!(
            "{}: industry appends one line, {name}={}, and the copy it would push holds {got:?}",
            repo_env.display(),
            size.concurrency,
        ));
    }
    Ok(UpgradeFiles {
        work,
        dir: f.dir.clone(),
        files: instance_files(f, false),
    })
}

impl UpgradeFiles {
    /// Run the pushes, as the install's are: the copy with the size's
    /// concurrency for `instance.env`, the factory's own copy of the rest,
    /// then the tokens to `~/.config/tehas/env`, each mode 0600 and owned by
    /// the factory's user. The steps are made and run here, while this holds
    /// the scratch files they read from.
    pub fn run<R: Runner>(
        &self,
        runner: &R,
        m: &Machine<'_>,
        ids: Ids,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        run_steps(runner, &self.push_steps(m, ids), say)
    }

    /// The pushes themselves, for a test that names each step. A caller that
    /// runs them runs them with [`run_steps`] while holding `self`: steps
    /// outliving `self` name a file that is gone, so production goes through
    /// [`UpgradeFiles::run`], which keeps them in one statement.
    pub fn push_steps(&self, m: &Machine<'_>, ids: Ids) -> Vec<Step> {
        let instance = InstancePush {
            dir: &self.dir,
            files: &self.files,
            instance_env: &self.work.0.join("instance.env"),
            models: None,
        };
        let mut steps = instance_push_steps(m, ids, &instance);
        steps.push(Step::new(
            "push the tokens",
            "incus",
            vec![
                "file".into(),
                "push".into(),
                self.work.0.join("env").display().to_string(),
                format!("{}{}/.config/tehas/env", m.name, m.home()),
                "--uid".into(),
                ids.uid.to_string(),
                "--gid".into(),
                ids.gid.to_string(),
                "--mode".into(),
                "0600".into(),
            ],
        ));
        steps
    }
}

/// The files of `f.dir` tehas reads as its instance: `FACTORY_FILES` less
/// `factory.toml`, each present one by its own name, and `models.json` by
/// industry's copy when the factory runs on the gateway. `instance.env` is
/// required by settings, so a factory without one never reaches here.
fn instance_files(f: &settings::Factory, via_gateway: bool) -> Vec<String> {
    let mut files: Vec<String> = settings::FACTORY_FILES
        .into_iter()
        .filter(|file| *file != "factory.toml" && regular_in(&f.dir, file))
        .map(str::to_owned)
        .collect();
    if via_gateway {
        files.push(settings::MODELS.to_owned());
    }
    files
}

/// A regular file `name` in `dir`: not missing, and not a symlink out of it.
/// A settings checkout is moved by root's pull, but reading a host file into
/// a factory's instance is not something to allow on trust (AGENTS.md rule 2).
fn regular_in(dir: &Path, name: &str) -> bool {
    std::fs::symlink_metadata(dir.join(name)).is_ok_and(|md| md.is_file())
}

/// [`install_steps`], in its [`Parts`].
pub fn install_parts(m: &Machine<'_>, ids: Ids, src: &Sources<'_>) -> Parts {
    let home = m.home();
    let platform = m.platform();
    let current = m.current();
    let config = format!("{home}/.config/tehas");
    let instance = instance_on_machine(m.user);
    let owner = format!("{}:{}", m.user, m.user);
    let uid = ids.uid.to_string();
    let gid = ids.gid.to_string();
    let root = |args: &[&str]| m.root(args);
    let push = |from: &Path, to: &str, mode: &str| {
        vec![
            "file".into(),
            "push".into(),
            from.display().to_string(),
            format!("{}{to}", m.name),
            "--uid".into(),
            uid.clone(),
            "--gid".into(),
            gid.clone(),
            "--mode".into(),
            mode.into(),
        ]
    };
    let incus = |what: &str, args: Vec<String>| Step::new(what, "incus", args);

    let mut steps = Vec::new();
    if let From::Checkout {
        platform: from,
        replace,
    } = &src.from
    {
        let push_checkout = |what: &str, to: &str| {
            incus(
                what,
                vec![
                    "file".into(),
                    "push".into(),
                    "--recursive".into(),
                    from.display().to_string(),
                    format!("{}{to}/", m.name),
                ],
            )
        };
        let staging = staging(m.user);
        steps.push(incus(
            "make ~/tehas",
            root(&[
                "install",
                "-d",
                "-o",
                m.user,
                "-g",
                m.user,
                &format!("{home}/tehas"),
            ]),
        ));
        if *replace {
            steps.extend([
                incus(
                    "clear the staging directory",
                    root(&["rm", "-rf", "--", &staging]),
                ),
                incus(
                    "make the staging directory",
                    root(&["install", "-d", "-o", m.user, "-g", m.user, &staging]),
                ),
                push_checkout("push the new platform checkout", &staging),
                incus(
                    "set the old checkout aside",
                    root(&["mv", "-T", &platform, &format!("{staging}/old")]),
                ),
                incus(
                    "put the new checkout in place",
                    root(&["mv", "-T", &format!("{staging}/platform"), &platform]),
                ),
            ]);
        } else {
            steps.push(Step {
                unless: Some(root(&["test", "-d", &format!("{platform}/.git")])),
                ..push_checkout("push the platform checkout", &format!("{home}/tehas"))
            });
        }
        steps.push(incus(
            "give the checkout to the factory user",
            root(&["chown", "-R", &owner, &platform]),
        ));
    }
    steps.push(incus(
        "make ~/.config/tehas",
        root(&[
            "install",
            "-d",
            "-m",
            "700",
            "-o",
            m.user,
            "-g",
            m.user,
            &format!("{home}/.config"),
            &config,
            &instance,
        ]),
    ));
    let prepare = std::mem::take(&mut steps);
    let mut finish = Vec::new();
    // Starts what `adopt` stopped, as tehas's operating.md does after a
    // restore: every enabled timer and path, and the energy service. A unit
    // that runs is left alone. The MCP unit is not in the list: it is
    // started below, with its key.
    let start_units = as_user(
        m,
        ids,
        &home,
        "start the enabled timers and paths",
        &[
            "bash",
            "-c",
            "systemctl --user list-unit-files --state=enabled --plain --no-legend \
             'tehas-*.timer' 'tehas-*.path' tehas-energy.service tehas-top.service \
             | cut -d' ' -f1 | xargs -r systemctl --user start",
        ],
    );
    // The cleaner makes the state store's daily backup (tehas `store
    // upkeep`), and install.sh installs its timer without enabling it, as
    // tehas setup does. Enabled here, the start below runs it.
    let enable_cleaner = as_user(
        m,
        ids,
        &home,
        "enable the cleaner's timer",
        &["systemctl", "--user", "enable", CLEAN_TIMER],
    );
    // tehas never starts the router, and it is what serves the Protolab and
    // the previews (tehas host/docs/edge.md). Their timers say it is wanted.
    // A router that runs is left alone unless its address changed.
    let start_router = as_user(
        m,
        ids,
        &home,
        "start the edge router where it is wanted",
        &[
            "bash",
            "-c",
            &format!(
                "systemctl --user is-enabled -q tehas-protolab.timer tehas-preview.timer || exit 0; \
                 . {home}/tehas/env.sh && \
                 docker compose -f {home}/tehas/edge/router.compose.yaml up -d"
            ),
        ],
    );
    let instance = InstancePush {
        dir: src.instance,
        files: src.instance_files,
        instance_env: src.instance_env,
        models: src.models,
    };
    steps.extend(instance_push_steps(m, ids, &instance));
    steps.extend([
        incus(
            "point tehas at the instance",
            push(src.instance_dir, &format!("{config}/instance-dir"), "0600"),
        ),
        incus(
            "push the tokens",
            push(src.env, &format!("{config}/env"), "0600"),
        ),
    ]);
    if let Some(key) = src.app_key {
        // From a release, tehas setup installs the key; from a checkout
        // nothing does, so it goes where tehas reads it.
        let to = match &src.from {
            From::Release { .. } => app_key_for_setup(m.user),
            From::Checkout { .. } => app_key_on_machine(m.user),
        };
        steps.push(incus("push the app's key", push(key, &to, "0600")));
    }
    match &src.from {
        From::Checkout { .. } => {
            let user = |what: &str, cmd: &[&str]| as_user(m, ids, &platform, what, cmd);
            steps.extend([
                Step {
                    args: [
                        "exec",
                        m.name,
                        "--cwd",
                        &platform,
                        "--",
                        "./bootstrap.sh",
                        "root",
                        m.user,
                    ]
                    .map(str::to_owned)
                    .to_vec(),
                    ..incus("bootstrap.sh root", Vec::new())
                },
                user("bootstrap.sh user", &["./bootstrap.sh", "user"]),
                user("bootstrap.sh check", &["./bootstrap.sh", "check"]),
                Step {
                    last_error: true,
                    ..user("install.sh", &["./install.sh"])
                },
            ]);
            finish.push(enable_cleaner.clone());
            finish.push(start_units.clone());
            finish.push(start_router.clone());
            finish.push(user("install.sh --check", &["./install.sh", "--check"]));
        }
        From::Release { setup } => {
            // tehas is not on the user's PATH before its first install, so
            // the command is named by its path in the release.
            let tehas = format!("{current}/bin/tehas");
            let mut cmd = vec![tehas.as_str()];
            let args = setup.args();
            cmd.extend(args.iter().map(String::as_str));
            steps.push(Step {
                last_error: true,
                ..as_user(m, ids, &home, "tehas setup", &cmd)
            });
            if src.app_key.is_some() {
                finish.push(incus(
                    "remove the app key setup was given",
                    root(&["rm", "-f", "--", &app_key_for_setup(m.user)]),
                ));
            }
            finish.push(enable_cleaner);
            finish.push(start_units);
            finish.push(start_router);
            let check = as_user(
                m,
                ids,
                &current,
                "install.sh --check",
                &["./install.sh", "--check"],
            );
            // tehas setup on a machine that has a tehas, and tehas update,
            // leave the tools at the pins of the tree before: a release that
            // moves host/versions.env names `./bootstrap.sh user` as its
            // adopter action, and the check fails on Dependencies until it
            // runs. It runs only when the check does not pass, so a machine
            // at its pins is not rebuilt.
            finish.push(Step {
                unless: Some(check.args.clone()),
                ..as_user(m, ids, &current, LEVEL_TOOLS, &["./bootstrap.sh", "user"])
            });
            finish.push(check);
        }
    }
    if src.mcp {
        // tehas installs the unit and never switches it on (tehas
        // host/docs/mcp-server.md, "Switching it on"). A restart, not
        // enable --now, so a run again starts it with the key it was given.
        let unit = "tehas-mcp.service";
        finish.extend([
            as_user(
                m,
                ids,
                &home,
                "switch the MCP server on",
                &["systemctl", "--user", "enable", unit],
            ),
            as_user(
                m,
                ids,
                &home,
                "start the MCP server with the key",
                &["systemctl", "--user", "restart", unit],
            ),
        ]);
    } else {
        // A factory taken out of [workshop] and [concierge] has an env with no
        // keys, but its server keeps the ones it started with until it is
        // restarted, and then stays stopped. One the factory's own env
        // switches on starts again on that env. Nothing that is off starts.
        finish.push(as_user(
            m,
            ids,
            &home,
            "restart a running MCP server on the new env",
            &["sh", "-c", RESTART_MCP_SH],
        ));
    }
    Parts {
        prepare,
        apply: steps,
        finish,
    }
}

/// The step of a release's install that brings the tools level with the
/// pins of the tree it installed, when `install.sh --check` does not pass.
pub const LEVEL_TOOLS: &str = "bring the tools level with the release (bootstrap.sh user)";

/// `try-restart` alone fails on a tehas with no such unit.
const RESTART_MCP_SH: &str = "systemctl --user is-active --quiet tehas-mcp.service || exit 0; \
                              exec systemctl --user try-restart tehas-mcp.service";
/// What of `~/.config/tehas` a create replaces: the instance, the tokens,
/// the line naming the instance and the app's key, each as tehas reads it.
/// The key `tehas setup` is given is removed too, but never kept: it is
/// only ever this run's.
pub const REPLACED: [&str; 4] = ["instance", "env", "instance-dir", "github-app.pem"];

/// Where a create keeps the factory's previous files until tehas has taken
/// the new ones.
pub fn kept_on_machine(user: &str) -> String {
    format!("/home/{user}/.config/tehas/industry-kept")
}

/// Which of [`REPLACED`] the machine has now, listed as the factory's user
/// once `~/.config/tehas` is there. An instance directory counts only with a
/// file in it: an empty one is the one this run made. A copy left by a create
/// that did not finish stops the run: it may hold the files that worked, and
/// only a person can tell.
pub fn previous<R: Runner>(runner: &R, m: &Machine<'_>, ids: Ids) -> Result<Vec<String>, String> {
    let config = format!("{}/.config/tehas", m.home());
    let kept = kept_on_machine(m.user);
    let list = as_user(
        m,
        ids,
        &m.home(),
        "list the factory's files",
        &[
            "find",
            &config,
            "-mindepth",
            "1",
            "-maxdepth",
            "2",
            "-printf",
            "%P\n",
        ],
    );
    let out = runner
        .ask(list.program, &list.args)
        .map_err(|e| format!("{}: {e}", list.what))?;
    if !out.ok() {
        return Err(format!("{}: {}", list.what, out.failure()));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let found: Vec<&str> = text.lines().collect();
    let left = "industry-kept";
    if found
        .iter()
        .any(|l| *l == left || l.starts_with(&format!("{left}/")))
    {
        return Err(format!(
            "{kept} on {} holds the files a create kept and did not put back: \
             put them back in {config} or remove {kept}, then create again",
            m.name
        ));
    }
    Ok(REPLACED
        .iter()
        .filter(|name| match **name {
            "instance" => found.iter().any(|l| l.starts_with("instance/")),
            other => found.contains(&other),
        })
        .map(|name| (*name).to_owned())
        .collect())
}

/// Copy `kept`, of [`REPLACED`], aside as the factory's user, before anything
/// is pushed. Nothing when there is nothing to keep: a first create.
pub fn keep_steps(m: &Machine<'_>, ids: Ids, kept: &[String]) -> Vec<Step> {
    if kept.is_empty() {
        return Vec::new();
    }
    let config = format!("{}/.config/tehas", m.home());
    let dir = kept_on_machine(m.user);
    let mut cp = vec!["cp".to_owned(), "-a".to_owned(), "--".to_owned()];
    cp.extend(kept.iter().map(|k| format!("{config}/{k}")));
    cp.push(format!("{dir}/"));
    let cp: Vec<&str> = cp.iter().map(String::as_str).collect();
    let home = m.home();
    vec![
        as_user(
            m,
            ids,
            &home,
            "make the place for the previous files",
            &["mkdir", "-m", "700", "--", &dir],
        ),
        as_user(m, ids, &home, "keep the previous files", &cp),
    ]
}

/// Remove what this run pushed and put `kept` back, as the factory's user.
/// With nothing kept, the first create's files are removed and nothing is
/// put back.
pub fn restore_steps(m: &Machine<'_>, ids: Ids, kept: &[String]) -> Vec<Step> {
    let config = format!("{}/.config/tehas", m.home());
    let dir = kept_on_machine(m.user);
    let home = m.home();
    let mut rm = vec!["rm".to_owned(), "-rf".to_owned(), "--".to_owned()];
    rm.extend(REPLACED.iter().map(|k| format!("{config}/{k}")));
    rm.push(app_key_for_setup(m.user));
    let rm: Vec<&str> = rm.iter().map(String::as_str).collect();
    let mut steps = vec![as_user(
        m,
        ids,
        &home,
        "remove the files this run pushed",
        &rm,
    )];
    if !kept.is_empty() {
        let mut mv = vec!["mv".to_owned(), "-t".to_owned(), config, "--".to_owned()];
        mv.extend(kept.iter().map(|k| format!("{dir}/{k}")));
        let mv: Vec<&str> = mv.iter().map(String::as_str).collect();
        steps.extend([
            as_user(m, ids, &home, "put the previous files back", &mv),
            as_user(
                m,
                ids,
                &home,
                "remove the empty place they were kept",
                &["rmdir", "--", &dir],
            ),
        ]);
    }
    steps
}

/// Remove the copies once tehas has taken the new files, or when keeping
/// them failed before anything was pushed.
pub fn forget_steps(m: &Machine<'_>, ids: Ids, kept: &[String]) -> Vec<Step> {
    if kept.is_empty() {
        return Vec::new();
    }
    let dir = kept_on_machine(m.user);
    vec![as_user(
        m,
        ids,
        &m.home(),
        "remove the copies of the previous files",
        &["rm", "-rf", "--", &dir],
    )]
}

/// Run the install, keeping the factory's previous files until tehas has
/// taken the new ones, and putting them back when it does not: tehas reads
/// the instance on every command, so a refused one left in place stops the
/// factory.
fn apply<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    src: &Sources<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let parts = install_parts(m, ids, src);
    run_steps(runner, &parts.prepare, say)?;
    let kept = previous(runner, m, ids)?;
    if let Err(e) = run_steps(runner, &keep_steps(m, ids, &kept), say) {
        // Nothing is pushed yet: the files in place are the previous ones.
        return Err(match run_steps(runner, &forget_steps(m, ids, &kept), say) {
            Ok(()) => e,
            Err(f) => format!("{e}; {f}"),
        });
    }
    if let Err(e) = run_steps(runner, &parts.apply, say) {
        return Err(
            match (
                run_steps(runner, &restore_steps(m, ids, &kept), say),
                kept.is_empty(),
            ) {
                (Ok(()), false) => format!(
                    "{e}; the previous files are back in place ({})",
                    kept.join(", ")
                ),
                (Ok(()), true) => {
                    format!("{e}; nothing was there before, so the files pushed are removed")
                }
                (Err(r), false) => format!(
                    "{e}; putting the previous files back failed too ({r}): they are in {} on {}",
                    kept_on_machine(m.user),
                    m.name
                ),
                (Err(r), true) => format!("{e}; removing the files pushed failed too ({r})"),
            },
        );
    }
    run_steps(runner, &forget_steps(m, ids, &kept), say)?;
    // Before the timers start: a slice behind the size gives each cycle
    // less memory than its gate needs.
    say("check tehas.slice against the size");
    check_slice(runner, m)?;
    run_steps(runner, &parts.finish, say)
}

/// The name tehas before [`MAX_CYCLES_FROM`] reads for how many cycles run
/// side by side.
pub const TICKET_CONCURRENCY: &str = "TEHAS_TICKET_CONCURRENCY";

/// The name tehas [`MAX_CYCLES_FROM`] and later reads in its place. From
/// that release on the old name stops every command with exit 78, and an
/// older release ignores the new one, so the factory's tag picks the name.
pub const MAX_CYCLES: &str = "TEHAS_MAX_CYCLES";

/// The first tehas release that reads [`MAX_CYCLES`]
/// (tehas `api/renames-1.0.tsv`). Its prereleases read it too.
pub const MAX_CYCLES_FROM: (u64, u64, u64) = (0, 31, 0);

/// The name of the size's setting for tehas at `tag`: [`MAX_CYCLES`] from
/// [`MAX_CYCLES_FROM`], prereleases included, and [`TICKET_CONCURRENCY`]
/// before it. A tag that is no release cannot be placed, so it stops here
/// (AGENTS.md rule 2): either name would stop one side.
pub fn cycles_setting(tag: &str) -> Result<&'static str, String> {
    match crate::lifecycle::release_numbers(tag) {
        Some(n) if n >= MAX_CYCLES_FROM => Ok(MAX_CYCLES),
        Some(_) => Ok(TICKET_CONCURRENCY),
        None => Err(format!(
            "tag {tag:?} is no release tag vX.Y.Z, so industry cannot tell whether that tehas reads {MAX_CYCLES} or {TICKET_CONCURRENCY}"
        )),
    }
}

/// The `tehas setup` option that names the labelers, for tehas at `tag`:
/// `--labelers` from [`MAX_CYCLES_FROM`], which renamed it with the setting
/// and answers the old spelling with exit 64, and `--labellers` before it,
/// which does not know the new one. A tag that is no release stops here.
pub fn labelers_option(tag: &str) -> Result<&'static str, String> {
    match crate::lifecycle::release_numbers(tag) {
        Some(n) if n >= MAX_CYCLES_FROM => Ok("--labelers"),
        Some(_) => Ok("--labellers"),
        None => Err(format!(
            "tag {tag:?} is no release tag vX.Y.Z, so industry cannot tell whether that tehas setup takes --labelers or --labellers"
        )),
    }
}

/// The factory's `instance.env` with its size's concurrency, under the name
/// tehas at `tag` reads ([`cycles_setting`]). tehas sources the file as
/// shell, so the last line wins; settings refuse both names in the
/// repository's copy, so there is no other to win over.
pub fn instance_env(text: &str, concurrency: u32, tag: &str) -> Result<String, String> {
    let name = cycles_setting(tag)?;
    let mut out = text.to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!(
        "# Set by industry from the factory's size.\n{name}={concurrency}\n"
    ));
    Ok(out)
}

/// Run `steps` in order. Stops at the first that fails and says which.
pub fn run_steps<R: Runner>(
    runner: &R,
    steps: &[Step],
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    for step in steps {
        if let Some(check) = &step.unless {
            let there = runner.ask(step.check, check).is_ok_and(|o| o.ok());
            if there {
                say(&format!("{}: already done", step.what));
                continue;
            }
        }
        say(&step.what);
        if let Some(container) = &step.boot_of {
            wait_for_boot(runner, step, container, say)?;
            continue;
        }
        let out = match &step.stdin {
            Some(text) => runner.input(step.program, &step.args, text.as_bytes()),
            None if step.last_error => runner.run_last_error(step.program, &step.args, &step.env),
            None => runner.run_env(step.program, &step.args, &step.env),
        }
        .map_err(|e| format!("{}: {e}", step.what))?;
        if !out.ok() {
            return Err(format!("{}: {}", step.what, out.failure()));
        }
    }
    Ok(())
}

/// The user's ids on the machine.
pub fn ids<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<Ids, String> {
    let read = |flag: &str| -> Result<u32, String> {
        let out = runner
            .ask("incus", &m.root(&["id", flag, m.user]))
            .map_err(|e| e.to_string())?;
        if !out.ok() {
            return Err(format!("id {flag} {}: {}", m.user, out.failure()));
        }
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse()
            .map_err(|_| format!("id {flag} {}: not a number", m.user))
    };
    Ok(Ids {
        uid: read("-u")?,
        gid: read("-g")?,
    })
}

/// The tokens every factory gets, in industry's secrets.
pub const SHARED: &str = "industry.env";

/// Whether a tokens file with `mode`, of group `gid`, can be read by anyone
/// but its owner. Root's group counts as the owner's: systemd gives a unit
/// its credentials as root's, mode 0440, and the unit's user by an ACL.
pub fn readable_by_others(mode: u32, gid: u32) -> bool {
    mode & 0o007 != 0 || (mode & 0o070 != 0 && gid != 0)
}

/// A tokens file in `secrets`, or none when there is none. One that is
/// there must be a file only its owner can read, outside this repository
/// (rule 5).
fn tokens_file(secrets: &Path, repo: &Path, file: &str) -> Result<Option<PathBuf>, String> {
    let path = secrets.join(file);
    let meta = match std::fs::metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    if !meta.is_file() {
        return Err(format!("{}: not a file", path.display()));
    }
    if readable_by_others(meta.permissions().mode(), meta.gid()) {
        return Err(format!(
            "{}: readable by others; chmod 600 it",
            path.display()
        ));
    }
    let (Ok(at), Ok(repo)) = (path.canonicalize(), repo.canonicalize()) else {
        return Err(format!("{}: cannot resolve the path", path.display()));
    };
    if at.starts_with(&repo) {
        return Err(format!(
            "{}: inside the repository; tokens are kept outside it",
            path.display()
        ));
    }
    Ok(Some(at))
}

/// The shared tokens with the factory's own over them: a line of `shared`
/// that sets a name `own` sets too is left out.
pub fn merge_tokens(shared: &str, own: &str) -> String {
    let overridden: Vec<&str> = own.lines().filter_map(sets).collect();
    let mut out: String = shared
        .lines()
        .filter(|l| sets(l).is_none_or(|n| !overridden.contains(&n)))
        .map(|l| format!("{l}\n"))
        .collect();
    out.push_str(own);
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// What of the tokens reaches factory `name`. Nothing named `INDUSTRY_*`,
/// and not `GH_CYCLE_TOKEN`, which tehas no longer takes:
/// those are industry's own, the real model tokens and every factory's
/// gateway key among them. A factory that goes through the gateway
/// (`gateway` names the providers of industry's `models.json`) gets its own
/// key under each provider's name, `TEHAS_MODEL_KEY_<PROVIDER>`, as tehas
/// reads a provider's key, and no other model token.
///
/// A factory whose name is refused ([`settings::reserved_factory_name`])
/// gets nothing: its key would be one of industry's own callers'. Nor do
/// tokens with a line the secrets file's grammar does not take: a filter
/// cannot keep a line off a factory that it cannot name. A name that holds
/// `INDUSTRY_` in any case, such as `exportINDUSTRY_X` or `industry_x`, is
/// taken for one of industry's own and kept back too.
pub fn factory_tokens(
    tokens: &str,
    name: &str,
    gateway: Option<&[String]>,
) -> Result<String, String> {
    if !settings::is_name(name) {
        return Err(format!("{name:?} is not a project name"));
    }
    if let Some(why) = settings::reserved_factory_name(name) {
        return Err(format!("factories/{name}: {why}"));
    }
    settings::envfile::checked("industry's tokens", tokens)?;
    let key_env = settings::gateway_key_env(name);
    let key = value_of(tokens, &key_env);
    let mut out: String = tokens
        .lines()
        .filter(|l| match sets(l) {
            Some(n) if settings::is_industry_env(n) => false,
            Some(n) if n.to_ascii_uppercase().contains("INDUSTRY_") => false,
            // tehas from v0.27.0 refuses it, and no factory is older.
            Some(settings::CYCLE_TOKEN) => false,
            Some(n) if gateway.is_some() && n.starts_with("TEHAS_MODEL_KEY_") => false,
            _ => true,
        })
        .map(|l| format!("{l}\n"))
        .collect();
    if let Some(providers) = gateway {
        let key =
            key.ok_or_else(|| format!("no gateway key: set {key_env} in industry's secrets"))?;
        if key.len() < settings::GATEWAY_KEY_MIN || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(format!(
                "{key_env}: a gateway key is at least {} characters with no spaces",
                settings::GATEWAY_KEY_MIN
            ));
        }
        for p in providers {
            out.push_str(&format!("{}={key}\n", settings::model_key_env(p)));
        }
    }
    Ok(out)
}

/// The key `key_env` from industry's secrets (`all`), as tehas takes it.
fn mcp_key(all: &str, name: &str, section: &str, key_env: &str) -> Result<String, String> {
    let key = value_of(all, key_env).ok_or_else(|| {
        format!(
            "{name} is in {section} and has no MCP key: set {key_env} in industry's secrets (init generates it)"
        )
    })?;
    if settings::is_mcp_key(&key) {
        Ok(key)
    } else {
        Err(format!(
            "{key_env}: an MCP key is at least 32 characters of A-Za-z0-9_-"
        ))
    }
}

/// Whether `[workshop]` and `[concierge]` read factory `name` through its MCP
/// server, each with a key of its own.
fn mcp_readers(settings: &settings::Settings, name: &str) -> (bool, bool) {
    let chat = settings
        .workshop
        .as_ref()
        .is_some_and(|c| c.factories.iter().any(|f| f == name));
    let concierge = settings
        .concierge
        .as_ref()
        .and_then(|c| c.factories.get(name))
        .is_some_and(|f| f.managed);
    (chat, concierge)
}

/// Refused unless factory `name` has the MCP keys an install will write. A
/// command that drains or moves a factory before it installs asks this first
/// (AGENTS.md rule 2).
pub fn check_mcp_keys(
    settings: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    name: &str,
) -> Result<(), String> {
    let (chat, concierge) = mcp_readers(settings, name);
    if chat || concierge {
        let all = tokens(secrets, repo, name)?;
        with_mcp("", &all, name, chat, concierge)?;
    }
    Ok(())
}

/// The tokens of a factory that is in `[workshop]`, or is a managed factory of
/// `[concierge]`: `tokens` with its MCP server switched on and given the
/// factory's keys from industry's secrets (`all`), a full key that the chat
/// reads with and a dashboard key that the concierge reads with. tehas reads
/// them from `~/.config/tehas/env`; a line of the secrets that sets any of
/// [`settings::MCP_SETTINGS`] is left out, so the server has industry's keys
/// alone.
pub fn with_mcp(
    tokens: &str,
    all: &str,
    name: &str,
    chat: bool,
    concierge: bool,
) -> Result<String, String> {
    let full = chat
        .then(|| mcp_key(all, name, "[workshop]", &settings::mcp_key_env(name)))
        .transpose()?;
    let dashboard_env = settings::concierge_mcp_key_env(name);
    let dashboard = concierge
        .then(|| mcp_key(all, name, "[concierge]", &dashboard_env))
        .transpose()?;
    // tehas stops its server on a key in both lists.
    if dashboard.is_some() && dashboard == full {
        return Err(format!(
            "{dashboard_env}: this is the factory's full MCP key too; a key has one scope"
        ));
    }
    let mut out: String = tokens
        .lines()
        .filter(|l| sets(l).is_none_or(|n| !settings::MCP_SETTINGS.contains(&n)))
        .map(|l| format!("{l}\n"))
        .collect();
    if chat {
        out.push_str("# Set by industry: the chat reads this factory through its MCP server.\n");
    }
    if concierge {
        out.push_str(
            "# Set by industry: the concierge reads this factory through its MCP server.\n",
        );
    }
    out.push_str("TEHAS_MCP=1\n");
    if let Some(key) = full {
        out.push_str(&format!("TEHAS_MCP_KEYS={key}\n"));
    }
    if let Some(key) = dashboard {
        out.push_str(&format!("TEHAS_MCP_DASHBOARD_KEYS={key}\n"));
    }
    Ok(out)
}

/// The name in the factory's `~/.config/tehas/env` that tells it which
/// industry runs it, for tehas before v0.31.0: its health and footer name
/// the industry that runs it.
pub const INDUSTRY_VERSION: &str = "TEHAS_INDUSTRY_VERSION";

/// The name tehas v0.31.0 and later reads in place of [`INDUSTRY_VERSION`]
/// (`checks.manager` in health). Those releases ignore the old name and older
/// ones ignore this, so industry writes both, whatever the tag.
pub const MANAGER_VERSION: &str = "TEHAS_MANAGER_VERSION";

/// `tokens` with industry's `version`: a line of the secrets that sets
/// [`INDUSTRY_VERSION`] or [`MANAGER_VERSION`] is left out, and industry's
/// own are added.
pub fn with_industry_version(tokens: &str, version: &str) -> String {
    let mut out: String = tokens
        .lines()
        .filter(|l| !matches!(sets(l), Some(INDUSTRY_VERSION | MANAGER_VERSION)))
        .map(|l| format!("{l}\n"))
        .collect();
    out.push_str(&format!(
        "# Set by industry: the industry that runs this factory.\n\
         {INDUSTRY_VERSION}=v{version}\n\
         {MANAGER_VERSION}=v{version}\n"
    ));
    out
}

/// The providers a `models.json` names, in its order.
pub fn providers(models: &str) -> Result<Vec<String>, String> {
    let v: serde_json::Value =
        serde_json::from_str(models).map_err(|e| format!("{}: {e}", settings::MODELS))?;
    Ok(v.get("providers")
        .and_then(|p| p.as_object())
        .ok_or_else(|| format!("{}: no providers", settings::MODELS))?
        .keys()
        .cloned()
        .collect())
}

/// The endpoint `provider` has in a `models.json`: its `baseUrl`, which
/// `tehas setup` checks offers the model.
pub fn endpoint(models: &str, provider: &str) -> Result<String, String> {
    let v: serde_json::Value =
        serde_json::from_str(models).map_err(|e| format!("{}: {e}", settings::MODELS))?;
    v["providers"][provider]["baseUrl"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| {
            format!(
                "{}: provider {provider:?} has no baseUrl; PI_ENSEMBLE_SUBAGENT_PROVIDER names it",
                settings::MODELS
            )
        })
}

/// Industry's `models.json` for a factory in `pool`: every provider at the
/// gateway's endpoint for the pool, its key the one tehas reads for that
/// provider. No backup endpoint: failover between a pool's servers is the
/// gateway's.
pub fn gateway_models(models: &str, url: &str, pool: &str) -> Result<String, String> {
    models_at(models, url, pool, |name| {
        format!("${}", settings::model_key_env(name))
    })
}

/// Industry's `models.json` for a program that reaches the gateway through
/// `url`, a relay that adds the key: pi needs a word in `apiKey` to call a
/// provider at all, and the relay replaces it.
pub fn relay_models(models: &str, url: &str, pool: &str) -> Result<String, String> {
    models_at(models, url, pool, |_| "relay".to_owned())
}

fn models_at(
    models: &str,
    url: &str,
    pool: &str,
    key: impl Fn(&str) -> String,
) -> Result<String, String> {
    let mut v: serde_json::Value =
        serde_json::from_str(models).map_err(|e| format!("{}: {e}", settings::MODELS))?;
    let providers = v
        .get_mut("providers")
        .and_then(|p| p.as_object_mut())
        .ok_or_else(|| format!("{}: no providers", settings::MODELS))?;
    for (name, p) in providers.iter_mut() {
        let p = p
            .as_object_mut()
            .ok_or_else(|| format!("{}: a provider is not an object", settings::MODELS))?;
        p.insert("baseUrl".into(), format!("{url}/{pool}/v1").into());
        p.insert("apiKey".into(), key(name).into());
        p.remove("backupBaseUrl");
        p.remove("backupApiKey");
    }
    let mut text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

/// Industry's shared tokens alone, [`SHARED`] in `secrets`: what a program
/// that is no factory's reads, such as the loop acting as the App.
pub fn shared_tokens(secrets: &Path, repo: &Path) -> Result<String, String> {
    match tokens_file(secrets, repo, SHARED)? {
        Some(p) => read_tokens(&p),
        None => Err(format!("no {}/{SHARED}", secrets.display())),
    }
}

/// A tokens file's text, refused when a line of it is not one the secrets
/// file's grammar takes (`settings::envfile`): a line the reader cannot name
/// is one no filter can keep off a factory.
fn read_tokens(p: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
    settings::envfile::checked(&p.display().to_string(), &text)?;
    Ok(text)
}

/// Every refusal of the tokens of factory `name` in `secrets`: each line of
/// `<secrets>/industry.env` and `<secrets>/<name>.env` the grammar does not
/// take, and each token industry refuses. A command asks this before it
/// touches a machine, and exits 78 for any.
pub fn refused_tokens(secrets: &Path, repo: &Path, name: &str) -> Vec<String> {
    let mut out = refused_in(secrets, repo, SHARED);
    out.extend(refused_in(secrets, repo, &format!("{name}.env")));
    out
}

/// [`refused_tokens`] of one tokens file. A file that is not there is no
/// problem here: the command says so when it needs one. A file the command
/// would refuse or could not read is one, so a check never vouches for it.
pub fn refused_in(secrets: &Path, repo: &Path, file: &str) -> Vec<String> {
    let p = match tokens_file(secrets, repo, file) {
        Ok(Some(p)) => p,
        Ok(None) => return Vec::new(),
        Err(e) => return vec![e],
    };
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) => return vec![format!("{}: {e}", p.display())],
    };
    let at = p.display().to_string();
    settings::envfile::problems(&text)
        .into_iter()
        .chain(settings::refused_names(&text))
        .map(|e| format!("{at}: {e}"))
        .collect()
}

/// The factory's tokens: `<secrets>/industry.env`, which every factory
/// gets, with `<secrets>/<project>.env` over it. At least one must be there.
pub fn tokens(secrets: &Path, repo: &Path, name: &str) -> Result<String, String> {
    let shared = tokens_file(secrets, repo, SHARED)?;
    let own = tokens_file(secrets, repo, &format!("{name}.env"))?;
    // A factory's own app is its own: its key in the shared layer would be
    // every factory's.
    if let Some(p) = &shared
        && std::fs::read_to_string(p)
            .is_ok_and(|t| value_of(&t, settings::FACTORY_APP_KEY).is_some())
    {
        return Err(format!(
            "{}: {} is a factory's own key; set it with sudo industry secrets set {} --factory <factory> and unset it here",
            p.display(),
            settings::FACTORY_APP_KEY,
            settings::FACTORY_APP_KEY
        ));
    }
    if shared.is_none() && own.is_none() {
        return Err(format!(
            "no tokens: put them in {}/{SHARED}, or {}/{name}.env for this factory alone",
            secrets.display(),
            secrets.display()
        ));
    }
    let read = |p: Option<PathBuf>| match p {
        Some(p) => read_tokens(&p),
        None => Ok(String::new()),
    };
    Ok(merge_tokens(&read(shared)?, &read(own)?))
}

/// Refuse a factory on industry's models whose pool has no model server:
/// `tehas setup` would fail on it, after the machine is made or drained.
pub fn pool_has_servers(
    settings: &settings::Settings,
    f: &settings::Factory,
) -> Result<(), String> {
    match &settings.gateway {
        Some(g) if !f.has_own_models() && !g.has_servers(&f.pool) => Err(format!(
            "{} uses industry's models and its pool has no model server: fill [pool.{}] servers in industry.toml and restart the gateway",
            f.name, f.pool
        )),
        _ => Ok(()),
    }
}

/// Industry's `models.json` for factory `f`, pointed at the gateway, when
/// the factory has none of its own; `None` when it has.
fn models_for(
    settings: &settings::Settings,
    f: &settings::Factory,
) -> Result<Option<String>, String> {
    match (&settings.gateway, f.has_own_models()) {
        (_, true) => Ok(None),
        (Some(g), false) => gateway_models(&g.models, &g.url, &f.pool).map(Some),
        (None, false) => Err(format!(
            "{} has no models.json and industry.toml has no [gateway]",
            f.name
        )),
    }
}

/// The factory's `~/.config/tehas/env` from industry's tokens (`all`), as
/// `create` pushes it: [`factory_tokens`], the MCP switch and keys when
/// `[workshop]` or `[concierge]` reads the factory, and industry's version.
fn env_tokens(
    settings: &settings::Settings,
    name: &str,
    all: &str,
    gateway: Option<&[String]>,
) -> Result<String, String> {
    let mut tokens = factory_tokens(all, name, gateway)?;
    let (chat, concierge) = mcp_readers(settings, name);
    if chat || concierge {
        tokens = with_mcp(&tokens, all, name, chat, concierge)?;
    }
    Ok(with_industry_version(
        &tokens,
        crate::host::release::version(),
    ))
}

/// What `factory upgrade` pushes as the factory's tokens before `tehas
/// update`, the same text `create` pushes: an env left by an older industry
/// can hold a name the new tehas refuses (`GH_CYCLE_TOKEN` from v0.27.0),
/// and `tehas update` reads it. `all` is industry's tokens for the factory
/// ([`tokens`]); a name the settings refuse stops here, as it stops `create`.
pub fn upgrade_tokens(
    settings: &settings::Settings,
    f: &settings::Factory,
    all: &str,
) -> Result<String, String> {
    let refused = settings::refused_secrets(all);
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    let gateway = match models_for(settings, f)? {
        Some(text) => Some(providers(&text)?),
        None => None,
    };
    env_tokens(settings, &f.name, all, gateway.as_deref())
}

/// Make or bring up to date the machine of factory `name`.
pub fn create<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if let Some(f) = settings.factories.get(name) {
        check_min_tehas(&f.tag).map_err(|e| format!("{name}: {e}"))?;
    }
    install(runner, settings, repo, secrets, name, false, say)
}

/// `create`, and with `upgrade` a factory moved to its tag: from a checkout,
/// the checkout at the factory's tag is put in place of the one on the
/// machine; from a release, `tehas update --to` has moved the machine already
/// (lifecycle) and the install only applies the files and runs `tehas setup`
/// again.
pub fn install<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    name: &str,
    upgrade: bool,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let f = settings
        .factories
        .get(name)
        .ok_or_else(|| format!("no factory {name} in {}/factories", repo.display()))?;
    // A setting the factory's rules require and the file leaves out stops
    // the command before it touches a machine or GitHub. Each value is the
    // console's of the factory's own release to check, before the push.
    let unset = crate::lifecycle::unset_required_of(settings, name);
    if !unset.is_empty() {
        return Err(unset.join("\n"));
    }
    let size = settings
        .sizes
        .get(&f.size)
        .ok_or_else(|| format!("{name}: no size {}", f.size))?;
    let settings::Backend::Incus {
        user,
        image,
        source,
    } = &settings.backend;
    pool_has_servers(settings, f)?;
    let via_gateway = !f.has_own_models();
    let models = models_for(settings, f)?;
    let gateway_providers = match &models {
        Some(text) => Some(providers(text)?),
        None => None,
    };
    let repo_env = f.dir.join("instance.env");
    // The repository's copy with the lines [models] adds: what the factory
    // reads, and what tehas setup is given its model from.
    let env_text = settings::with_lines(
        &std::fs::read_to_string(&repo_env).map_err(|e| format!("{}: {e}", repo_env.display()))?,
        &settings.model_lines(f)?,
    );
    let all_tokens = tokens(secrets, repo, name)?;
    // What is no longer used is said first, once; what is refused stops the
    // command before it touches a machine or GitHub.
    for line in settings::obsolete(settings, &all_tokens) {
        say(&line);
    }
    let refused = settings::refused_secrets(&all_tokens);
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    // The key is checked before anything is touched: a bad one would stop at
    // tehas setup, after the machine.
    let apps = FactoryApp::of(runner, settings, f, &all_tokens, Some(&f.tag))?;
    let app = apps.app.clone();
    let tokens = env_tokens(settings, name, &all_tokens, gateway_providers.as_deref())?;
    let (chat, concierge) = mcp_readers(settings, name);
    let mcp = chat || concierge;
    let instance_files = instance_files(f, via_gateway);
    let m = Machine {
        name,
        user,
        image,
        cpus: size.cpus,
        memory_gib: size.memory_gib,
    };

    let work = Scratch::new(name).map_err(|e| format!("a scratch directory: {e}"))?;
    let instance_dir = work.0.join("instance-dir");
    std::fs::write(&instance_dir, format!("{}\n", instance_on_machine(user)))
        .map_err(|e| format!("{}: {e}", instance_dir.display()))?;
    // Only the owner can read the merged tokens, in a directory only the
    // owner can enter, removed when the run ends.
    let env = work.0.join("env");
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&env)
        .and_then(|mut file| file.write_all(tokens.as_bytes()))
        .map_err(|e| format!("{}: {e}", env.display()))?;
    let models_file = match &models {
        Some(text) => {
            let path = work.0.join(settings::MODELS);
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            Some(path)
        }
        None => None,
    };
    let app_key_file = work.0.join("github-app.pem");
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&app_key_file)
        .and_then(|mut file| file.write_all(app.pem.as_bytes()))
        .map_err(|e| format!("{}: {e}", app_key_file.display()))?;
    let instance_env_file = work.0.join("instance.env");
    // Written once the platform is at hand and before the machine is
    // touched. The machine runs the factory's tag when it reads the file;
    // only a tag older than MIN_TEHAS gets the installation and login,
    // looked up on GitHub.
    let write_instance_env = || {
        let old = OldTehas::when_read(runner, &app, &f.repo, Some(&f.tag))?;
        std::fs::write(
            &instance_env_file,
            instance_env(
                &with_app_id(&env_text, app.id, apps.millwright.as_deref(), old.as_ref()),
                size.concurrency,
                &f.tag,
            )?,
        )
        .map_err(|e| format!("{}: {e}", instance_env_file.display()))
    };

    match source {
        settings::Source::Checkout { platform } => {
            let checkout = work.0.join("platform");
            say(&format!("clone the platform at {}", f.tag));
            let clone: Vec<String> = [
                "clone",
                "--quiet",
                "--branch",
                &f.tag,
                "--",
                platform,
                &checkout.display().to_string(),
            ]
            .map(str::to_owned)
            .to_vec();
            let out = runner
                .run("git", &clone)
                .map_err(|e| format!("clone the platform: {e}"))?;
            if !out.ok() {
                return Err(format!("clone the platform: {}", out.failure()));
            }
            write_instance_env()?;
            resize(runner, &m, say)?;
            run_steps(runner, &machine_steps(&m), say)?;
            let ids = ids(runner, &m)?;
            run_steps(runner, &machine_extra_steps(&m, ids, &f.machine), say)?;
            let src = Sources {
                from: From::Checkout {
                    platform: &checkout,
                    replace: upgrade,
                },
                instance: &f.dir,
                instance_files: &instance_files,
                instance_env: &instance_env_file,
                models: models_file.as_deref(),
                instance_dir: &instance_dir,
                env: &env,
                app_key: Some(&app_key_file),
                mcp,
            };
            apply(runner, &m, ids, &src, say)
        }
        settings::Source::Release { repo: release_repo } => {
            // What tehas setup is given. The release's console checks each
            // value below, before setup runs.
            let instance = settings::instance_in_env(&env_text);
            let models_text = match &models {
                Some(text) => text.clone(),
                None => {
                    let own = f.dir.join(settings::MODELS);
                    std::fs::read_to_string(&own).map_err(|e| format!("{}: {e}", own.display()))?
                }
            };
            let setup = Setup {
                endpoint: endpoint(&models_text, &instance.provider)?,
                app_key: Some(app_key_for_setup(user)),
                app_id: Some(app.id),
                labelers_option: labelers_option(&f.tag)?,
                instance,
            };
            // A machine already at the tag needs no download and no
            // installer: tehas update moved it there, or an earlier create
            // did. A machine that is not there yet answers no.
            let installed = runner
                .ask("incus", &at_tag(&m, &f.tag))
                .is_ok_and(|o| o.ok());
            let dir = work.0.join("tehas-release");
            if !installed {
                std::fs::create_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                let key = work.0.join("minisign.pub");
                std::fs::write(&key, RELEASE_KEY).map_err(|e| format!("{}: {e}", key.display()))?;
                // The installation on the release repository's owner is
                // looked up, not read from the instance.
                // Industry's app: a factory's own is on its repositories alone.
                // Read-only, and none for a public repository: the release
                // is only downloaded.
                let token = crate::github::release_token(runner, &apps.industry, release_repo)?;
                fetch_release(
                    runner,
                    release_repo,
                    &f.tag,
                    &dir,
                    &key,
                    token.as_deref(),
                    say,
                )?;
            }
            write_instance_env()?;
            resize(runner, &m, say)?;
            run_steps(runner, &machine_steps(&m), say)?;
            if installed {
                say(&format!("tehas {} is installed", f.tag));
            } else {
                run_steps(runner, &release_steps(&m, &dir, &f.tag), say)?;
            }
            let ids = ids(runner, &m)?;
            let pushed = std::fs::read_to_string(&instance_env_file)
                .map_err(|e| format!("{}: {e}", instance_env_file.display()))?;
            factory_settings_check(runner, &m, ids, &f.tag, &pushed, say)
                .map_err(|e| format!("{}: {e}", repo_env.display()))?;
            run_steps(runner, &machine_extra_steps(&m, ids, &f.machine), say)?;
            let src = Sources {
                from: From::Release { setup: &setup },
                instance: &f.dir,
                instance_files: &instance_files,
                instance_env: &instance_env_file,
                models: models_file.as_deref(),
                instance_dir: &instance_dir,
                env: &env,
                app_key: Some(&app_key_file),
                mcp,
            };
            apply(runner, &m, ids, &src, say)
        }
    }
}

/// The factory's own check of the `instance.env` it is about to be given
/// (#809): the console of the release the machine now runs, asked as the
/// factory's user, before any instance file is pushed. The release prints
/// its rules, and every value a load would check goes to its `settings
/// valid`; a value it refuses stops the command with its own reason.
/// Industry keeps no copy of these rules. The console is told the factory's
/// trees ([`factory_trees`]) on its environment, as its load would be, so a
/// path it refuses under one of them is refused here, before the push
/// (#1035). `tehas api` exits 78 before the instance is set up, which this
/// comes before, so the console is asked for the verb itself. A release
/// without it (feature `settings-rules`, tehas v0.29.0) is refused, as is
/// any other failure (AGENTS.md rule 2).
pub fn factory_settings_check<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tag: &str,
    pushed: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    use factory_api::settings_rules::{
        CONSOLE, NO_SUCH_VERB, Rules, rules_args, valid_answers, valid_args, valid_input,
    };
    let console = format!("{}/{CONSOLE}", m.current());
    let home = m.home();
    let step = |what: &str, args: Vec<String>| {
        let mut cmd = vec![console.as_str()];
        cmd.extend(args.iter().map(String::as_str));
        as_user(m, ids, &home, what, &cmd)
    };
    let ask = step("ask tehas for its settings rules", rules_args());
    let out = runner
        .ask(ask.program, &ask.args)
        .map_err(|e| format!("{}: {e}", ask.what))?;
    if out.status == Some(NO_SUCH_VERB) {
        return Err(format!(
            "tehas {tag} has no feature {:?}, so it cannot check instance.env; move the factory to tehas {} or later",
            factory_api::SETTINGS_RULES,
            factory_api::LOWEST
        ));
    }
    if !out.ok() {
        return Err(format!("{}: {}", ask.what, out.failure()));
    }
    let rules = Rules::parse(&String::from_utf8_lossy(&out.stdout))
        .map_err(|e| format!("{}: {e}", ask.what))?;
    let values = settings::envfile::parse(pushed);
    let mut refused: Vec<String> = rules
        .unset_required(&values)
        .into_iter()
        .map(|name| format!("{name} is not set"))
        .collect();
    let trees = match factory_trees(m, &values) {
        Ok(trees) => trees,
        Err(why) => {
            refused.push(why);
            return Err(format!(
                "tehas {tag} cannot check instance.env: {}",
                refused.join("; ")
            ));
        }
    };
    let pairs = rules.to_check(&values);
    let input =
        valid_input(&pairs).ok_or("a value holds a NUL, which tehas cannot be asked about")?;
    let mut check = step("check instance.env with tehas's rules", valid_args());
    // The console checks a path against the factory's trees only when it is
    // told them, and it is told them on its own environment.
    let at = check
        .args
        .iter()
        .position(|a| a == "--")
        .ok_or("the command as the factory's user has no end of options")?;
    let told = trees
        .iter()
        .flat_map(|(name, path)| ["--env".to_owned(), format!("{name}={path}")]);
    check.args.splice(at..at, told);
    let out = runner
        .input(check.program, &check.args, &input)
        .map_err(|e| format!("{}: {e}", check.what))?;
    if !out.ok() {
        return Err(format!("{}: {}", check.what, out.failure()));
    }
    let answers =
        valid_answers(&out.stdout, pairs.len()).map_err(|e| format!("{}: {e}", check.what))?;
    for ((name, _), why) in pairs.iter().zip(answers) {
        if let Some(why) = why {
            refused.push(format!("{name}: {why}"));
        }
    }
    if !refused.is_empty() {
        return Err(format!("tehas {tag} refuses: {}", refused.join("; ")));
    }
    say(&format!("tehas {tag} takes instance.env"));
    Ok(())
}

/// The trees a merged pull request writes on the factory's machine, as its
/// load will see them once `pushed` is its `instance.env`: `TEHAS_HOME`,
/// `TEHAS_INSTANCE_DIR` and `TEHAS_WORK_REPO`, each the file's own value or
/// where industry places it (`~/tehas`, the instance directory it names in
/// `~/.config/tehas/instance-dir`, and tehas's checkout of `TEHAS_REPO` under
/// the home). A value industry cannot read as a path, or a work repository
/// with no `TEHAS_REPO` to name it, is an error: the check is not run
/// without them (AGENTS.md rule 2).
pub fn factory_trees(
    m: &Machine<'_>,
    pushed: &std::collections::BTreeMap<String, String>,
) -> Result<[(&'static str, String); 3], String> {
    let given = |name: &str| -> Result<Option<String>, String> {
        match pushed.get(name).filter(|v| !v.is_empty()) {
            None => Ok(None),
            Some(v) if is_plain_path(v) => Ok(Some(v.trim_end_matches('/').to_owned())),
            Some(v) => Err(format!(
                "{name} is {v:?}, which industry cannot name as a path for the check"
            )),
        }
    };
    let home = given("TEHAS_HOME")?.unwrap_or_else(|| format!("{}/tehas", m.home()));
    let instance = given("TEHAS_INSTANCE_DIR")?.unwrap_or_else(|| instance_on_machine(m.user));
    let work_repo = match given("TEHAS_WORK_REPO")? {
        Some(path) => path,
        None => match pushed.get("TEHAS_REPO").filter(|r| settings::is_repo(r)) {
            Some(repo) => {
                let (_, name) = repo.split_once('/').unwrap_or_default();
                format!("{home}/repos/{name}")
            }
            None => {
                return Err(
                    "no TEHAS_REPO names the work repository, so it cannot be checked".to_owned(),
                );
            }
        },
    };
    Ok([
        ("TEHAS_HOME", home),
        ("TEHAS_INSTANCE_DIR", instance),
        ("TEHAS_WORK_REPO", work_repo),
    ])
}

/// An absolute path a shell reads as it is: `instance.env` is shell, so a
/// value that expands or quotes is not the path its text shows. The root
/// alone is not one: its trailing slashes trimmed, it names nothing, and the
/// console would check no tree.
fn is_plain_path(v: &str) -> bool {
    v.starts_with('/')
        && !v.trim_end_matches('/').is_empty()
        && v.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-' | b'+' | b'@' | b',')
        })
}

/// Download the release and check its installer, stopping before any
/// machine is touched when the release lacks a file: a tag from before the
/// installer existed cannot make a factory this way. `token` is the bot's,
/// for a repository this machine's `gh` cannot read; without one, `gh`'s own
/// sign-in reads it. Either goes in a request's header, never on a command
/// line.
fn fetch_release<R: Runner>(
    runner: &R,
    repo: &str,
    tag: &str,
    dir: &Path,
    key: &Path,
    token: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let ambient;
    let token = match token {
        Some(t) => Some(t),
        None => {
            ambient = crate::github::ambient_token(runner);
            ambient.as_deref()
        }
    };
    let what = format!("download tehas {tag} from {repo}");
    say(&what);
    let carried = crate::github::release_files(runner, repo, tag, token)
        .map_err(|e| format!("{what}: {e}"))?;
    let wanted = release_files(tag);
    let missing: Vec<&str> = wanted
        .iter()
        .filter(|f| !carried.contains(f))
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "the release {tag} of {repo} lacks {}; industry installs from a release with an installer (tehas v0.10.0 or later)",
            missing.join(", ")
        ));
    }
    crate::github::download_release(runner, repo, tag, &wanted, dir, token)
        .map_err(|e| format!("{what}: {e}"))?;
    run_steps(runner, &[check_step(dir, key)], say)
}

/// A directory of this run's own, removed when dropped: the copy of
/// `instance.env` an upgrade pushes before `tehas update` is written here.
/// Only `create` mints one, so only `create` deletes a directory it made.
pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new(name: &str) -> io::Result<Scratch> {
        static N: AtomicU32 = AtomicU32::new(0);
        // A factory's name is what callers pass; keep the name out of the
        // path if it is not one, so the recursive delete cannot be pointed
        // at a path a caller composed.
        let name = if settings::is_name(name) { name } else { "-" };
        let dir = std::env::temp_dir().join(format!(
            "industry-create-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        // Made new, never one found there: it gets the tokens' neighbours.
        std::fs::create_dir(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::is_plain_path;

    #[test]
    fn a_plain_path_is_absolute_unquoted_and_more_than_the_root() {
        for yes in ["/srv/x", "/srv/x/", "/home/tehas/tehas"] {
            assert!(is_plain_path(yes), "{yes:?}");
        }
        for no in ["/", "//", "$HOME/x", "relative", "/srv/a b", "~/x", ""] {
            assert!(!is_plain_path(no), "{no:?}");
        }
    }
}
