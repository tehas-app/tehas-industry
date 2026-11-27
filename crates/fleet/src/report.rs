//! The report: what a rollout of each industry in `[fleet]` would do, and
//! what stops it, read without changing anything.
//!
//! It loads the laptop's settings checkout and then reads each host over
//! `ssh`, and makes only these reads, each through the runner:
//!
//! - the host's release: `industry version`
//! - each factory's machine state, through the machine port's
//!   [`MachineState`], the Incus adapter over `ssh <host> sudo`
//! - each factory's api: `tehas api --json` in its machine, as its user,
//!   the adapter's line of factory-api's [`Backend`] over the same ssh
//!
//! Nothing is written, started, stopped or launched. It asks GitHub nothing:
//! the tag a factory moves to is the one its `factory.toml` names in the
//! settings checkout, and the host's is `[fleet.<industry>] tag`. Whether a
//! tag has a release is the GitHub check's, which is not made here.

use std::future::Future;
use std::io;
use std::path::Path;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use factory_api::factory::{Backend, Factory as FactoryApi, quote};
use provision::backend::Incus;
use provision::{Fault, How, IncusMachines, Line, MachineName, MachineState, Target, Transport};
use settings::view::fleet::Fleet;

use crate::Seconds;
use crate::approval::checked;
use crate::run::Runner;

/// The one line about the end-to-end gate. It names no repository: the
/// gate is not one a laptop can read.
pub const GATE: &str = "the end-to-end gate cannot be checked from a laptop";

/// The line about the release check this report does not make.
pub const RELEASES: &str = "whether each tag has a release is not checked here";

/// The most a host or factory may report it runs, in characters. The same
/// bound industry's loop keeps (`usable_tag` in its tick).
pub const REPORTED_MAX: usize = 64;

/// What `report` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// The settings checkout did not load, or names no `[fleet]`: its
    /// problems, one per line, and nothing about any machine.
    Settings(Vec<String>),
    /// The industries, in the order the settings hold them.
    Read {
        /// The `now` the report was made at.
        at: Seconds,
        industries: Vec<Industry>,
    },
}

/// One industry of `[fleet]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Industry {
    pub name: String,
    /// Where it is reached: the industry's name, as `ssh` takes it.
    pub target: String,
    pub host: Host,
    /// Its factories, in the order `[fleet]` lists them.
    pub factories: Vec<Factory>,
}

/// The host's programs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Host {
    /// `ssh` could not reach it. Its factories were not asked.
    Unreadable(String),
    Read {
        /// The release the host says it runs.
        running: Reported,
        /// `[fleet.<industry>] tag`, when set.
        planned: Option<String>,
    },
}

/// A release tag as a host or a factory reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reported {
    /// A tag fit to show.
    Tag(String),
    /// An answer with no tag: a factory installed from a checkout.
    None,
    /// An answer that cannot be a tag. What it said is not kept.
    Unusable,
    /// No answer: why.
    Unread(String),
}

/// A factory's machine: the machine port's word for it.
pub use provision::Presence as Machine;

/// One factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Factory {
    pub name: String,
    /// The tag its `factory.toml` names.
    pub planned: String,
    /// Its machine, or why it could not be read. None when the host was
    /// not reached.
    pub machine: Option<Result<Machine, String>>,
    /// What it says it runs. None when it was not asked.
    pub running: Option<Reported>,
}

/// What a rollout would do with a host or a factory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// It already runs the tag.
    Stays(String),
    /// It moves. `from` is None for a factory installed from a checkout.
    Moves { from: Option<String>, to: String },
    /// Nothing is planned for it.
    Unplanned,
    /// What stops it.
    Blocked(String),
}

/// Whether `tag` is fit to show: no longer than `REPORTED_MAX` characters
/// and with no control character, so it is one line.
pub fn usable(tag: &str) -> bool {
    tag.chars().count() <= REPORTED_MAX && !tag.chars().any(char::is_control)
}

/// How the report reaches past a host's release: the state of its
/// machines and its factories' own command. Over ssh in use ([`report`]);
/// a test passes the machine port's fake and a backend of its own.
pub trait HostReach {
    /// The machines on the host `target`. The report only reads them.
    fn machines<'a>(&'a self, target: &'a str) -> impl MachineState + 'a;
    /// The factories on `target`, whose command runs as `user`.
    fn factories<'a>(&'a self, target: &'a str, user: &'a str) -> impl Backend + 'a;
}

/// The report for the settings checkout at `settings_dir`, at `now`, each
/// host read over ssh.
pub fn report(r: &dyn Runner, settings_dir: &Path, now: Seconds) -> Report {
    report_with(r, &OverSsh(r), settings_dir, now)
}

/// [`report`], reaching the machines and factories through `reach`. The
/// hosts' releases are read with `r`.
pub fn report_with(
    r: &dyn Runner,
    reach: &impl HostReach,
    settings_dir: &Path,
    now: Seconds,
) -> Report {
    let s = match settings::load(settings_dir) {
        Ok(s) => s,
        Err(p) => return Report::Settings(p.0),
    };
    let fleet = match Fleet::of(&s) {
        Ok(f) => f,
        Err(e) => return Report::Settings(vec![e]),
    };
    let industries = fleet
        .industries
        .iter()
        .map(|(name, i)| {
            let planned = |f: &String| fleet.planned.get(f).cloned();
            industry(r, reach, &fleet.user, name, i, &planned)
        })
        .collect();
    Report::Read {
        at: now,
        industries,
    }
}

fn industry(
    r: &dyn Runner,
    reach: &impl HostReach,
    user: &str,
    name: &str,
    fleet: &settings::view::fleet::Industry,
    planned: &dyn Fn(&String) -> Option<String>,
) -> Industry {
    let target = name.to_owned();
    let host = host(r, &target, fleet.tag.clone());
    let reached = matches!(host, Host::Read { .. });
    let machines = reach.machines(name);
    let backend = reach.factories(name, user);
    let factories = fleet
        .factories
        .iter()
        .map(|f| {
            let planned = planned(f).unwrap_or_default();
            if !reached {
                return Factory {
                    name: f.clone(),
                    planned,
                    machine: None,
                    running: None,
                };
            }
            let machine = machine(&machines, f);
            let running = matches!(machine, Ok(Machine::Running)).then(|| api(&backend, f));
            Factory {
                name: f.clone(),
                planned,
                machine: Some(machine),
                running,
            }
        })
        .collect();
    Industry {
        name: name.to_owned(),
        target,
        host,
        factories,
    }
}

/// `ssh`'s own failures exit 255; any other status is the remote command's.
const SSH_FAILED: i32 = 255;

fn ssh(r: &dyn Runner, target: &str, args: &[&str]) -> Result<crate::run::Output, String> {
    let target = checked(target)?;
    let mut a = vec![target.to_owned()];
    a.extend(args.iter().map(|x| (*x).to_owned()));
    r.ask("ssh", &a).map_err(|e| format!("ssh: {e}"))
}

fn host(r: &dyn Runner, target: &str, planned: Option<String>) -> Host {
    let out = match ssh(r, target, &["industry", "version"]) {
        Ok(o) if o.status == Some(SSH_FAILED) || o.status.is_none() => {
            return Host::Unreadable(format!("ssh {target}: {}", o.failure()));
        }
        Ok(o) => o,
        Err(e) => return Host::Unreadable(e),
    };
    let running = if !out.ok() {
        Reported::Unread(format!("industry version: {}", out.failure()))
    } else {
        match String::from_utf8(out.stdout) {
            Ok(t) if t.trim().is_empty() => Reported::None,
            Ok(t) if usable(t.trim()) && queue::milestone::is_tag(t.trim()) => {
                Reported::Tag(t.trim().to_owned())
            }
            _ => Reported::Unusable,
        }
    };
    Host::Read { running, planned }
}

/// What it said is not shown: it is not a state industry knows.
const NEITHER: &str = "the machine's state is neither running nor stopped";

/// One read says the machine is gone and the strict read says it is there:
/// the report does not guess a state from a pair that disagrees.
const GONE_AND_THERE: &str = "its state says it is not there and the host's list says it is";

fn machine(machines: &impl MachineState, name: &str) -> Result<Machine, String> {
    // A name Incus could not hold has no machine, and nothing is asked.
    let Ok(m) = MachineName::new(name) else {
        return Ok(Machine::Missing);
    };
    let t = Target::Factory(m);
    match machines.state(&t) {
        // The answer that a machine is not there is the port's strict
        // read's: a read that cannot answer blocks the line, where the
        // report said the machine was gone.
        Ok(Machine::Missing) => match machines.exists(&t) {
            Ok(false) => Ok(Machine::Missing),
            Ok(true) => Err(GONE_AND_THERE.to_owned()),
            Err(e) => Err(e.to_string()),
        },
        Err(Fault::Unread { .. }) => Err(NEITHER.to_owned()),
        got => got.map_err(|e| e.to_string()),
    }
}

/// The hosts over `ssh`, as the runner reaches them.
struct OverSsh<'a>(&'a dyn Runner);

impl HostReach for OverSsh<'_> {
    fn machines<'a>(&'a self, target: &'a str) -> impl MachineState + 'a {
        IncusMachines::new(Ssh { r: self.0, target })
    }

    fn factories<'a>(&'a self, target: &'a str, user: &'a str) -> impl Backend + 'a {
        Factories {
            ssh: Ssh { r: self.0, target },
            // The fleet's ssh read stays on the target's own selection:
            // its settings are the remote host's, not this run's (#1869
            // follow-up, with the factory backend's project over ssh).
            incus: Incus {
                user: user.to_owned(),
                project: None,
            },
        }
    }
}

/// Incus on an industry's host, asked as root: the adapter's line with
/// `ssh <target> sudo` in front. ssh joins the words into one line for the
/// far side's shell, so a word that may carry free text is quoted before it
/// gets here, as the factory's arguments are.
struct Ssh<'a> {
    r: &'a dyn Runner,
    target: &'a str,
}

impl Transport for Ssh<'_> {
    fn call(
        &self,
        line: &Line,
        stdin: Option<&[u8]>,
        how: How,
    ) -> io::Result<factory_api::factory::Output> {
        if stdin.is_some() || how != How::Ask {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the report only asks, with no input",
            ));
        }
        let mut words = vec!["sudo", line.program()];
        words.extend(line.args().iter().map(String::as_str));
        let out = ssh(self.r, self.target, &words).map_err(io::Error::other)?;
        Ok(factory_api::factory::Output {
            status: out.status,
            stdout: out.stdout,
            stderr: out.stderr.trim().to_owned(),
        })
    }
}

/// A factory's machine on an industry's host: fleet's [`Backend`], so the
/// factory's command is named by factory-api's
/// [`factory_api::factory::Factory`] and its line written by the Incus
/// adapter, never here.
struct Factories<'a> {
    ssh: Ssh<'a>,
    incus: Incus,
}

impl Backend for Factories<'_> {
    /// The runner is not async: the command runs here, and the future is
    /// ready when it is returned. Each argument of `tehas` is quoted for
    /// the far side's shell: some carry free text (a limit's reason, a host
    /// message).
    fn run(
        &self,
        factory: &str,
        args: &[String],
    ) -> impl Future<Output = io::Result<factory_api::factory::Output>> + Send {
        let quoted: Vec<String> = args.iter().map(|a| quote(a)).collect();
        let line = self.incus.line(factory, &quoted);
        std::future::ready(self.ssh.call(&line, None, How::Ask))
    }
}

/// The answer of a future that is ready at once, as [`Factories`]' are.
fn now<F: Future<Output = io::Result<factory_api::factory::Output>>>(
    f: F,
) -> io::Result<factory_api::factory::Output> {
    match pin!(f).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(out) => out,
        Poll::Pending => Err(io::Error::other("the factory did not answer at once")),
    }
}

fn api(backend: &impl Backend, name: &str) -> Reported {
    let out = match now(FactoryApi::new(backend, name).api()) {
        Ok(o) => o,
        Err(e) => return Reported::Unread(e.to_string()),
    };
    if !out.ok() {
        // Fleet's own reading of a failure, as for every program it runs.
        let why = crate::run::failure(out.status, &out.stderr);
        return Reported::Unread(format!("tehas api: {why}"));
    }
    let Ok(text) = String::from_utf8(out.stdout) else {
        return Reported::Unread("tehas api: not UTF-8".to_owned());
    };
    match factory_api::Api::parse(&text) {
        Err(e) => Reported::Unread(format!("tehas api: {e}")),
        Ok(a) => match a.tehas {
            Some(t) if t.is_empty() => Reported::None,
            Some(t) if usable(&t) => Reported::Tag(t),
            Some(_) => Reported::Unusable,
            None => Reported::None,
        },
    }
}

impl Host {
    /// What a rollout would do with the host's programs.
    pub fn step(&self) -> Step {
        match self {
            Host::Unreadable(e) => Step::Blocked(format!("the host is unreadable: {e}")),
            Host::Read { planned: None, .. } => Step::Unplanned,
            Host::Read {
                running,
                planned: Some(to),
            } => moving(running, to),
        }
    }
}

impl Factory {
    /// What a rollout would do with this factory.
    pub fn step(&self) -> Step {
        match (&self.machine, &self.running) {
            (None, _) => Step::Blocked("its host was not reached".to_owned()),
            (Some(Err(e)), _) => Step::Blocked(e.clone()),
            (Some(Ok(Machine::Missing)), _) => Step::Blocked("it has no machine".to_owned()),
            (Some(Ok(Machine::Stopped)), _) => Step::Blocked("its machine is stopped".to_owned()),
            (Some(Ok(Machine::Running)), None) => Step::Blocked("it was not asked".to_owned()),
            (Some(Ok(Machine::Running)), Some(r)) => moving(r, &self.planned),
        }
    }
}

fn moving(running: &Reported, to: &str) -> Step {
    match running {
        Reported::Tag(t) if t == to => Step::Stays(t.clone()),
        Reported::Tag(t) => Step::Moves {
            from: Some(t.clone()),
            to: to.to_owned(),
        },
        Reported::None => Step::Moves {
            from: None,
            to: to.to_owned(),
        },
        Reported::Unusable => {
            Step::Blocked("what it reports running is unreadable, not a tag".to_owned())
        }
        Reported::Unread(e) => Step::Blocked(format!("what it runs is unreadable: {e}")),
    }
}

fn step_text(s: &Step) -> String {
    match s {
        Step::Stays(t) => format!("stays at {t}"),
        Step::Moves { from: Some(f), to } => format!("moves from {f} to {to}"),
        Step::Moves { from: None, to } => format!("moves to {to}, from a checkout with no tag"),
        Step::Unplanned => "no tag in [fleet], left as it is".to_owned(),
        Step::Blocked(why) => format!("blocked: {why}"),
    }
}

impl Report {
    /// The report as lines to print.
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        match self {
            Report::Settings(problems) => {
                out.push("the settings do not load; no machine was read:".to_owned());
                out.extend(problems.iter().map(|p| format!("  {p}")));
            }
            Report::Read { at, industries } => {
                out.push(format!("fleet report at {at}, changing nothing"));
                for i in industries {
                    out.push(format!("industry {} (ssh {})", i.name, i.target));
                    out.push(format!("  host: {}", step_text(&i.host.step())));
                    for f in &i.factories {
                        out.push(format!("  factory {}: {}", f.name, step_text(&f.step())));
                    }
                }
                out.push(RELEASES.to_owned());
                out.push(GATE.to_owned());
            }
        }
        out
    }
}
