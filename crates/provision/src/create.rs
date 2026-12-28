//! `create` on the `incus` backend (spec, "Backends"): a system container
//! for one factory, with its instance directory and tokens, then tehas's own
//! commands on it.
//!
//! Where tehas comes from is the backend's [`settings::Source`]:
//!
//! - A **release** (the default): industry downloads the tag's signed release
//!   tarball with its sum and its signature, checks the tarball itself in
//!   process with the key every tehas release is signed with, takes the
//!   installer out of it, pushes the files in and runs the installer as root
//!   (tehas `host/release/install`: it checks the tarball,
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

use std::borrow::Cow;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use bounded::{outside_quotes, quoted, replace_outside, word};

use crate::app_key;
use crate::bounds::guest_limit;
use crate::bounds::{
    AFTER_INTERRUPT, APT_BOUND, BOOTSTRAP_BOUND, INSTALL_BOUND, PUT_BACK_BOUND, SETUP_BOUND,
    STEP_BOUND,
};
use crate::incus::IncusMachines;
use crate::incus::argv::{at_work_in, look_in, past_a_setup, units_in};
use crate::incus::factory::{Output, first_line, refusal, runs_tehas};
use crate::incus::transport::{Ending, Local, Transport};
use crate::installed::{self, Install};
pub use crate::machines::USER_BOUND;
use crate::machines::{
    Boot as MachineBoot, Bound, CpuLimit, Ended, EnvName, Fault, GIB, GuestCommand, GuestFile,
    GuestPath, HostCommand, HostPath, Image, Invalid, Keep, Kind, Limits, MachineHost, MachineName,
    MachineSpec, MachineState, Machines, MemoryLimit, Mode, Nic, Note, OfSetup, OwnNic, Owner,
    Presence, ProgramName, PutFile, Ran, Refusal, Run, Secret, Size, Target, UserName, Who,
};
use crate::plugin_pack::{finish, floor};
use crate::releases::{FirstReads, Unanswered};
use settings::envfile::{sets, value_of};
use settings::view::{MAX_CYCLES, MCP_KEYS, mcp_readers, providers};

/// A command on the host: a program and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostLine {
    pub program: &'static str,
    pub args: Vec<String>,
}

/// What a step does: a command on the host, or a change on a factory's
/// machine through the machine port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Host(HostLine),
    Machine { on: String, act: MachineAct },
}

/// A change on a machine: a factory's, or a service's container.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MachineAct {
    /// Made as `spec` says when it is not there; one that is there is
    /// already done.
    Launch(MachineSpec),
    Start,
    /// Asked until it has booted, each state seen said.
    WaitBooted,
    /// Its own network device, isolated from the other machines.
    Isolate,
    /// Its network device set to `nic`, made its own first while it is its
    /// profile's.
    SetNic(Nic),
    /// The same, for a machine whose card may have been taken out: it is put
    /// back first. The machine is stopped before that, as one that runs gets
    /// its profile's card at once, with no filter and any address. One that
    /// has `nic` already is left as it is, and when its card can't be read
    /// the step fails with nothing touched.
    PlugIn(Nic),
    /// The host's folder `from` shown at `at`, read only ([`Machines::show`]).
    Show {
        from: HostPath,
        at: GuestPath,
    },
    Exec(Run),
    /// A file of the host, or with `tree` its directory, put at `to`.
    Push {
        from: HostPath,
        to: GuestFile,
        tree: bool,
    },
    /// `body` written beside `to` and renamed over it. The body is never
    /// shown: its `Debug` is its length.
    Put {
        to: PutFile,
        body: Secret,
    },
    /// The host's program at `from` as `/usr/local/bin/<name>`, put in place
    /// in one rename. Said as two steps: the step's own words, then `put
    /// <name> in place` once it is.
    InstallProgram {
        from: HostPath,
        name: ProgramName,
    },
}

/// What a step is skipped for: a command that exits 0, or a network
/// device that has what the step would give it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    Host(HostLine),
    Machine {
        on: String,
        run: Run,
    },
    /// The machine's device is its own, and has each setting `has` names:
    /// isolation when it asks for it, its address and the filter there.
    Nic {
        on: String,
        has: Option<Nic>,
    },
}

/// One command, with what it is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub what: String,
    pub act: Act,
    /// Variables set for the command alone. A secret travels here, never in
    /// its arguments (AGENTS.md rule 5).
    pub env: Vec<(String, String)>,
    /// Skip the step when this exits 0: what it makes is there already.
    pub unless: Option<Probe>,
    /// Given on its standard input, and never shown: a secret on its way
    /// into a credential or a file of the workshop's container travels here.
    pub stdin: Option<String>,
    /// Its failure quotes the last line it printed on standard error: tehas
    /// names there what it refused.
    pub last_error: bool,
    /// End the command at this bound: for a host command that means to do
    /// work past the bound on a run, such as adopt's move of a factory's
    /// state. A step given its input on standard input takes no bound:
    /// [`run_steps`] carries none through that way, and refuses the
    /// combination before anything runs. A step on the machine carries its
    /// limit in its `Run`.
    pub within: Option<Duration>,
    /// What the program means by an exit, said after the failure the step
    /// quotes: a code tehas gives a meaning of its own, such as 75 for
    /// "run me again" and 78 for a refusal to fix first.
    pub exits: Vec<(i32, String)>,
}

pub(crate) fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

impl Step {
    /// `program args` on the host.
    pub fn new(what: &str, program: &'static str, args: Vec<String>) -> Step {
        Step::of(what, Act::Host(HostLine { program, args }))
    }

    /// `act` on the machine `on`.
    pub fn machine(what: &str, on: &str, act: MachineAct) -> Step {
        Step::of(
            what,
            Act::Machine {
                on: on.to_owned(),
                act,
            },
        )
    }

    fn of(what: &str, act: Act) -> Step {
        Step {
            what: what.to_owned(),
            act,
            env: Vec::new(),
            unless: None,
            stdin: None,
            last_error: false,
            within: None,
            exits: Vec::new(),
        }
    }

    /// The host command it runs; none for a step on the machine port.
    pub fn line(&self) -> Option<&HostLine> {
        match &self.act {
            Act::Host(line) => Some(line),
            Act::Machine { .. } => None,
        }
    }

    /// Skip it when `program args` exits 0 on the host.
    pub fn unless_cmd(mut self, program: &'static str, args: &[&str]) -> Step {
        self.unless = Some(Probe::Host(HostLine {
            program,
            args: strings(args),
        }));
        self
    }

    /// Skip it when `run` exits 0 on the machine `on`.
    pub fn unless_in(mut self, on: &str, run: Run) -> Step {
        self.unless = Some(Probe::Machine {
            on: on.to_owned(),
            run,
        });
        self
    }

    /// Skip it when the device of the machine `on` is its own and, with
    /// `has`, has those settings.
    pub fn unless_nic(mut self, on: &str, has: Option<Nic>) -> Step {
        self.unless = Some(Probe::Nic {
            on: on.to_owned(),
            has,
        });
        self
    }

    /// Give it `text` on its standard input. A run on the machine given one
    /// keeps its output, and its bound, whichever was given first.
    pub fn input(mut self, text: String) -> Step {
        match &mut self.act {
            Act::Machine {
                act: MachineAct::Exec(run),
                ..
            } => {
                run.stdin = Some(Secret::new(text));
                run.keep = Keep::FirstLine;
            }
            _ => self.stdin = Some(text),
        }
        self
    }

    /// A run on the machine ended at `bound`, and in the machine a little
    /// before; a host command ended at `bound`, past the bound on a run, for
    /// one that means to do work, such as adopt's move of a factory's state.
    /// Refused for any other step: a push or a put on the machine has no
    /// bound to give.
    pub fn within(mut self, bound: Duration) -> Result<Step, String> {
        match &mut self.act {
            Act::Machine {
                act: MachineAct::Exec(run),
                ..
            } => {
                *run = ended_at(run.clone(), bound);
                Ok(self)
            }
            Act::Host(_) => {
                self.within = Some(bound);
                Ok(self)
            }
            Act::Machine { .. } => Err(format!("{}: only a run takes a bound", self.what)),
        }
    }

    /// A run on the machine that changes a factory's files or its client's:
    /// one at a time ([`Run::alone`]).
    pub(crate) fn alone(mut self) -> Step {
        if let Act::Machine {
            act: MachineAct::Exec(run),
            ..
        } = &mut self.act
        {
            run.alone = true;
        }
        self
    }

    /// It begins nothing while a `tehas setup` is at work in the machine: the
    /// first step on files of a run, so that none works beside the setup of an
    /// earlier one ([`OfSetup::After`]).
    pub(crate) fn after_setup(mut self) -> Result<Step, String> {
        match &mut self.act {
            Act::Machine {
                act: MachineAct::Exec(run),
                ..
            } => run.setup = Some(OfSetup::After),
            Act::Machine {
                act: MachineAct::Push {
                    to, tree: false, ..
                },
                ..
            } => to.after_setup = true,
            _ => {
                return Err(format!(
                    "{}: only a run or a push waits for a setup",
                    self.what
                ));
            }
        }
        Ok(self)
    }

    /// Its failure with exit `code` says `means` after what it quotes.
    pub fn exit_means(mut self, code: i32, means: &str) -> Step {
        self.exits.push((code, means.to_owned()));
        self
    }

    /// `failure`, the words of a failure that ended with `code`, with what
    /// the step's program means by that code when it gives one.
    fn failure_of(&self, code: Option<i32>, failure: String) -> String {
        match self.exits.iter().find(|(c, _)| Some(*c) == code) {
            Some((_, means)) => format!("{failure}; {means}"),
            None => failure,
        }
    }

    /// Its failure quotes the last line it printed on standard error.
    pub fn last_line(mut self) -> Step {
        match &mut self.act {
            Act::Machine {
                act: MachineAct::Exec(run),
                ..
            } => run.keep = Keep::LastLine,
            _ => self.last_error = true,
        }
        self
    }
}

/// Runs a program. Real, or a fake in the tests.
pub trait Runner {
    /// Run quietly and return what it printed.
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output>;
    /// `ask`, reading neither end further than `cap` rather than
    /// [`ANSWER_MAX`]: a command that says more on either end is ended
    /// there, and the ask fails. A runner that reads everything keeps
    /// `ask_within`; the reader of the answer checks the cap either way.
    fn ask_capped(&self, program: &str, args: &[String], cap: usize) -> io::Result<Output> {
        self.ask_capped_within(program, args, ASK_BOUND, cap)
    }
    /// [`Runner::ask_capped`], ended at `bound`. A fake keeps `ask_within`.
    fn ask_capped_within(
        &self,
        program: &str,
        args: &[String],
        bound: Duration,
        cap: usize,
    ) -> io::Result<Output> {
        let _ = cap;
        self.ask_within(program, args, bound)
    }
    /// Run with its output on the terminal, for the long steps. The real
    /// runner ends a command that outlives the bound on a run, the way its
    /// [`Runner::run_env`] does.
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output>;
    /// `run`, with `env` set for the command. A runner that does not care
    /// about the environment keeps `run`. The real runner ends a command
    /// that outlives the bound on a run; one that means to do more work
    /// takes [`Runner::run_env_within`].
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
    /// `run_last_error`, ended at `bound`. A fake that has no clock keeps
    /// `run_last_error`.
    fn run_last_error_within(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        let _ = bound;
        self.run_last_error(program, args, env)
    }
    /// `run_env`, ended at `bound`. A fake that has no clock keeps
    /// `run_env`.
    fn run_env_within(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        let _ = bound;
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
    /// `ask_env` for a git that is lent no account: no `GIT_` variable of
    /// this process reaches it, only those of `env`, since one of them can
    /// carry configuration and so a header. It is read as
    /// [`Runner::ask_capped`] reads, so the reader of the answer checks
    /// `cap`, for `bound` at the most. A fake that runs no git keeps
    /// `ask_env`.
    fn ask_git(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        cap: usize,
        bound: Duration,
    ) -> io::Result<Output> {
        let _ = (cap, bound);
        self.ask_env(program, args, env)
    }
    /// `ask_git` of each of `asks`, at once: all of them take `bound` at the
    /// most. A fake, whose git takes no time, asks one after another.
    fn ask_gits(
        &self,
        program: &str,
        asks: &[Vec<String>],
        env: &[(String, String)],
        cap: usize,
        bound: Duration,
    ) -> Vec<io::Result<Output>> {
        asks.iter()
            .map(|args| self.ask_git(program, args, env, cap, bound))
            .collect()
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
    /// for a command that carries a large file. A fake that has no clock keeps
    /// `input`.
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
    /// [`Runner::pause`], ended early by an interrupt where the runner hears
    /// one while it waits. The caller asks [`Runner::interrupted`] after it.
    fn pause_or_stop(&self, time: Duration) {
        self.pause(time);
    }
    /// Where industry's releases are downloaded from with no credential:
    /// [`crate::downloads::ROOT`]. A test gives its own.
    fn downloads_root(&self) -> String {
        crate::downloads::ROOT.to_owned()
    }
    /// Where the plugins' confirmed versions are kept:
    /// [`crate::layout::Layout::plugin_records`]. A test gives its own.
    fn plugin_records(&self) -> std::path::PathBuf {
        crate::layout::Layout::system().plugin_records()
    }
    /// GET `url` with no credential, as [`crate::downloads::fetch`]: its
    /// body, or None when there is nothing there. A test gives its own.
    fn fetch(
        &self,
        url: &str,
        limit: u64,
        within: std::time::Duration,
    ) -> Result<Option<Vec<u8>>, String> {
        crate::downloads::fetch(url, limit, within)
    }
    /// The credential port for `repo` (`owner/name`): the App's facts,
    /// the group question of the labelers, and one token for that project
    /// alone. The adapter host of the pinned release answers over its
    /// socket and signs the App's assertion from its own holder: no
    /// program of provision opens the App key. A test gives tehas's fake
    /// world in its place. Err, fail-closed: this host answers no
    /// credential call (AGENTS.md rule 2).
    fn credentials(&self, repo: &str) -> Result<Box<dyn tehas_ports::Credentials>, String> {
        Err(format!(
            "{repo}: the adapter host of the release the pin names answers no credential call of this program yet"
        ))
    }
    /// [`Runner::credentials`] with the cause its host names beside a failed
    /// call. A runner whose port names none keeps this.
    fn road_port(&self, repo: &str) -> Result<Box<dyn crate::releases::RoadPort>, String> {
        let port = self.credentials(repo)?;
        Ok(Box::new(crate::releases::Causeless(port)))
    }
    /// The site tehas's release of `repo` is read through, and which eye
    /// of it answered: production asks through the child host of the
    /// pinned adapter release for that one repository. A repository the
    /// stranger is shown answers on the stranger's child and mints
    /// nothing; a hidden one mints the one files token of that repository
    /// alone and answers on the lent child. That answer alone decides the
    /// actor of every later call on the site, and a refusal of the lent
    /// eye is never followed by a try as a stranger. A test gives
    /// tehas's fake site over a `World` in its place, so no law starts a
    /// child. Err, fail-closed: no child stands without the pinned
    /// program hashed where it will run.
    fn release_site(
        &self,
        repo: &str,
    ) -> Result<(std::sync::Arc<dyn tehas_ports::Site>, bool), Unanswered> {
        crate::releases::files_site_eyes(self, &crate::layout::Layout::system(), repo)
    }
    /// The token that reads the files of `repo` alone, None where a stranger
    /// is shown them ([`Runner::release_site`] asks the same way).
    fn hidden_files(&self, repo: &str) -> Result<Option<tehas_ports::Token>, Unanswered> {
        crate::releases::hidden_files(self, &crate::layout::Layout::system(), repo)
    }

    /// Whether a stranger is shown each of `repos` (`owner/name`), asked
    /// through the stranger's child host with no credential, in
    /// [`crate::releases::SHOWN_WITHIN`] for all. A test gives its fake site.
    fn public(&self, repos: &[String]) -> Vec<Result<bool, Unanswered>> {
        crate::releases::shown_within(repos, crate::releases::SHOWN_WITHIN, |repo| {
            let site = crate::releases::stranger_site(&crate::layout::Layout::system(), repo)?;
            crate::releases::shown_to_stranger(&site, repo)
                .map_err(|e| e.reworded(|said| said.replacen("the release repository ", "", 1)))
        })
    }

    /// The App's own calls for `repo` where no row of the host answers
    /// them, for `industry github setup` and `check`: the credential port
    /// of a child host of the pinned release on the host `l`, `proof`
    /// answering for the App. A test gives tehas's fake world in its
    /// place, so no law starts a child. Err, fail-closed: no child stands
    /// without the pinned program and an account that is not root's.
    fn app_port(
        &self,
        l: &crate::layout::Layout,
        repo: &str,
        proof: &crate::releases::Proof,
    ) -> Result<Box<dyn tehas_ports::Credentials>, String> {
        crate::releases::child_credentials(l, repo, proof)
    }

    /// The code host site the labels pass opens for `repo`
    /// (`owner/name`): the row's socket of the adapter host of the
    /// release the pin names, taken through port-site's rows and vetted
    /// entry. The pass makes tehas's labels there and reads them back,
    /// as industry's own App: the factory on the upstream's path is
    /// given no App key and could not make them itself. A test gives its
    /// scripted site. Err, fail-closed: no row stands for this program.
    fn labels_site(&self, repo: &str) -> Result<std::sync::Arc<dyn tehas_ports::Site>, String> {
        Err(format!(
            "{repo}: the adapter host of the release the pin names stands no row for this program yet"
        ))
    }

    /// The feature words the push is held to: the vendored kit's
    /// ([`factory_api::kit_words`]), never the live factory's `tehas api`.
    /// The install, the upgrade and their plugin and upstream lines read
    /// them here alone. A fake opens a word the kit does not list yet.
    fn kit_words(&self) -> Vec<&'static str> {
        factory_api::kit_words()
    }
    /// What the vendored tehas is, as its pull names it: the newest one a
    /// factory is moved to ([`crate::lifecycle::check_known`]). A fake
    /// stands for an industry that carries another.
    fn kit_tag(&self) -> &str {
        crate::lifecycle::PULLED
    }
    /// The machine port this runner reaches. [`System`] passes the Incus
    /// adapter in; a fake gives a fake world, or the adapter over itself.
    fn machines(&self) -> impl Machines + '_
    where
        Self: Sized;
    /// The machine host's side of the port, as [`Runner::machines`] is.
    fn machine_host(&self) -> impl MachineHost + '_
    where
        Self: Sized;
    /// The Incus project the run names, if any: what [`Runner::machines`]
    /// puts on its lines, and what the two host lines built outside the
    /// port ([`as_user_line`], [`as_user_fed`]) must name too, so a run
    /// reads one project and not two. [`System`] asks as before.
    fn project(&self) -> Option<&str> {
        None
    }
    /// Whether the command was asked to end: no further step begins
    /// ([`run_steps`]), and only what must not stay half done is still
    /// finished ([`finish_steps`]).
    fn interrupted(&self) -> bool {
        false
    }
    /// How long is left of [`AFTER_INTERRUPT`] for all that still speaks to
    /// the machine, None when the command is not interrupted. A runner with no
    /// clock has all of it left.
    fn left(&self) -> Option<Duration> {
        self.interrupted().then_some(AFTER_INTERRUPT)
    }
}

/// [`System`] for a run that names the Incus project its machines live in:
/// every machine-port line names it, so a host whose root client selected
/// another project still reads industry's machines (the argv owner writes
/// how). None asks as [`System`] does. The host's
/// commands make one from `[backend] project` or a `--project` flag.
pub struct OnProject {
    pub project: Option<String>,
    /// When the command was interrupted, set by whoever hears it.
    pub interrupted: Arc<OnceLock<Instant>>,
}

impl OnProject {
    pub fn new(project: Option<String>) -> OnProject {
        OnProject {
            project,
            interrupted: Arc::default(),
        }
    }

    /// The machine port on the run's project: after an interrupt no call of
    /// it goes on past what is left.
    fn adapter(&self) -> IncusMachines<impl Transport + '_> {
        IncusMachines::new(Ending(|| self.left())).with_project(self.project.clone())
    }
}

impl Runner for OnProject {
    fn machines(&self) -> impl Machines + '_ {
        self.adapter()
    }

    fn machine_host(&self) -> impl MachineHost + '_ {
        self.adapter()
    }

    fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    fn interrupted(&self) -> bool {
        self.interrupted.get().is_some()
    }

    fn left(&self) -> Option<Duration> {
        let since = self.interrupted.get()?.elapsed();
        Some(AFTER_INTERRUPT.saturating_sub(since))
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        System.ask(program, args)
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        System.ask_within(program, args, bound)
    }

    fn ask_capped_within(
        &self,
        program: &str,
        args: &[String],
        bound: Duration,
        cap: usize,
    ) -> io::Result<Output> {
        System.ask_capped_within(program, args, bound, cap)
    }

    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        System.ask_env(program, args, env)
    }

    fn ask_git(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        cap: usize,
        bound: Duration,
    ) -> io::Result<Output> {
        System.ask_git(program, args, env, cap, bound)
    }

    fn ask_gits(
        &self,
        program: &str,
        asks: &[Vec<String>],
        env: &[(String, String)],
        cap: usize,
        bound: Duration,
    ) -> Vec<io::Result<Output>> {
        System.ask_gits(program, asks, env, cap, bound)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        System.input(program, args, stdin)
    }

    fn input_within(
        &self,
        program: &str,
        args: &[String],
        stdin: &[u8],
        bound: Duration,
    ) -> io::Result<Output> {
        System.input_within(program, args, stdin, bound)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        System.run(program, args)
    }

    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        System.run_env(program, args, env)
    }

    fn run_env_within(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        System.run_env_within(program, args, env, bound)
    }

    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        System.run_last_error(program, args, env)
    }

    fn run_last_error_within(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        System.run_last_error_within(program, args, env, bound)
    }

    fn credentials(&self, repo: &str) -> Result<Box<dyn tehas_ports::Credentials>, String> {
        System.credentials(repo)
    }

    fn road_port(&self, repo: &str) -> Result<Box<dyn crate::releases::RoadPort>, String> {
        System.road_port(repo)
    }

    fn labels_site(&self, repo: &str) -> Result<std::sync::Arc<dyn tehas_ports::Site>, String> {
        System.labels_site(repo)
    }

    fn pause(&self, time: Duration) {
        System.pause(time);
    }

    fn pause_or_stop(&self, time: Duration) {
        const LOOK: Duration = Duration::from_millis(200);
        let until = Instant::now() + time;
        while !self.interrupted() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            System.pause(left.min(LOOK));
        }
    }
}

pub struct System;

/// The credential port of `repo`'s row on this host.
#[cfg(not(test))]
fn open_road(
    repo: &str,
    adapter: &port_site::entry::Adapter,
) -> Result<tehas_adapter_api::credential::AdapterCredentials, String> {
    port_site::sites::Sites::open_credentials(repo, adapter)
}

#[cfg(test)]
thread_local! {
    /// The folder of a law's own rows file and row sockets.
    pub(crate) static LAW_ROWS: std::cell::RefCell<std::path::PathBuf> =
        std::cell::RefCell::default();
}

/// The same port over [`LAW_ROWS`], in this crate's own unit tests alone:
/// a law drives [`System`] whole and reads nothing of the machine.
#[cfg(test)]
fn open_road(
    repo: &str,
    adapter: &port_site::entry::Adapter,
) -> Result<tehas_adapter_api::credential::AdapterCredentials, String> {
    let dir = LAW_ROWS.with_borrow(Clone::clone);
    port_site::sites::Sites::open_credentials_at(dir.join("rows.json"), &dir, repo, adapter)
}

impl Runner for System {
    fn machines(&self) -> impl Machines + '_ {
        IncusMachines::new(Local)
    }

    fn machine_host(&self) -> impl MachineHost + '_ {
        IncusMachines::new(Local)
    }

    /// The credential port of `repo`: port-site's road opener reads the
    /// rows file, finds the folder by the row's id under its state
    /// folder, and the vetted entry gates the ride. The port holds no
    /// key: the host of the row signs the App's assertion from the
    /// holder it stands with, and the peer rule of those sockets is the
    /// host's own. Where the units never stood, no rows file and no
    /// state folder among them, the refusal comes prefixed `units: `
    /// from port-site, so the create names the command that makes them
    /// stand instead of claiming they stand.
    fn credentials(&self, repo: &str) -> Result<Box<dyn tehas_ports::Credentials>, String> {
        Ok(self.road_port(repo)?)
    }

    fn road_port(&self, repo: &str) -> Result<Box<dyn crate::releases::RoadPort>, String> {
        let adapter = crate::releases::vetted_entry().map_err(|e| format!("{repo}: {e}"))?;
        Ok(Box::new(open_road(repo, &adapter)?))
    }

    /// The site of `repo`s row, opened over the rows socket of the
    /// adapter host: what the labels pass runs its pass on.
    fn labels_site(&self, repo: &str) -> Result<std::sync::Arc<dyn tehas_ports::Site>, String> {
        port_site::sites::Sites::open()?.site(repo)
    }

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
        asked(program, command, None, (ASK_BOUND, &|| None), ANSWER_MAX)
    }

    fn ask_git(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        cap: usize,
        bound: Duration,
    ) -> io::Result<Output> {
        let mut command = Command::new(program);
        command.args(args);
        for (name, _) in std::env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"GIT_") {
                command.env_remove(name);
            }
        }
        command.envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        asked(program, command, None, (bound, &|| None), cap)
    }

    fn ask_gits(
        &self,
        program: &str,
        asks: &[Vec<String>],
        env: &[(String, String)],
        cap: usize,
        bound: Duration,
    ) -> Vec<io::Result<Output>> {
        std::thread::scope(|s| {
            let asked: Vec<_> = asks
                .iter()
                .map(|args| s.spawn(move || self.ask_git(program, args, env, cap, bound)))
                .collect();
            asked
                .into_iter()
                .map(|a| {
                    a.join()
                        .unwrap_or_else(|_| Err(io::Error::other("the question broke off")))
                })
                .collect()
        })
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        // A secret on its way in: written to the child, never through a shell.
        let mut command = Command::new(program);
        command.args(args);
        asked(
            program,
            command,
            Some(stdin),
            (ASK_BOUND, &|| None),
            ANSWER_MAX,
        )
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
        asked(program, command, Some(stdin), (bound, &|| None), ANSWER_MAX)
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let mut command = Command::new(program);
        command.args(args);
        asked(program, command, None, (ASK_BOUND, &|| None), ANSWER_MAX)
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        let mut command = Command::new(program);
        command.args(args);
        asked(program, command, None, (bound, &|| None), ANSWER_MAX)
    }

    fn ask_capped_within(
        &self,
        program: &str,
        args: &[String],
        bound: Duration,
        cap: usize,
    ) -> io::Result<Output> {
        let mut command = Command::new(program);
        command.args(args);
        asked(program, command, None, (bound, &|| None), cap)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.run_env(program, args, &[])
    }

    /// Ended at the bound on a run, [`crate::bounds::STEP_BOUND`], as a
    /// streamed run is: a run that keeps its last line has no way of its
    /// own to go on for ever.
    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        last_error(program, with_env(program, args, env), STEP_BOUND, &|| None)
    }

    fn run_last_error_within(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        last_error(program, with_env(program, args, env), bound, &|| None)
    }

    fn run_env_within(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        let command = with_env(program, args, env);
        to_terminal(program, command, bound, &|| None)
    }

    /// Ended at the bound on a run, [`crate::bounds::STEP_BOUND`]: a wedged
    /// daemon is what ends it. A command that means to run past it carries
    /// a bound of its own ([`Step::within`]).
    fn run_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.run_env_within(program, args, env, STEP_BOUND)
    }
}

/// How long is left for a run once the command is interrupted
/// ([`Runner::left`]).
type Left<'a> = &'a dyn Fn() -> Option<Duration>;

/// `program args`, given `env` beside what this process has.
fn with_env(program: &str, args: &[String], env: &[(String, String)]) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    command
}

/// `command`, named `program`, with its output on the terminal as it comes,
/// killed and reaped at `bound`, or once nothing is `left`.
pub(crate) fn to_terminal(
    program: &str,
    mut command: Command,
    bound: Duration,
    left: Left<'_>,
) -> io::Result<Output> {
    let (kill, out) = (bounded::Kill::Group, bounded::Out::Stream);
    bounded::run_while(program, &mut command, None, bound, left, kill, out)
        .map(|r| Output {
            status: r.status.code(),
            ..Output::default()
        })
        .map_err(|f| io::Error::new(f.kind, f.why))
}

/// `command`, named `program`, with its standard error on the terminal as it
/// comes, its last line kept for the failure, ended as [`to_terminal`]: the words
/// are those of the bounded helper, and what it said last is the likeliest
/// reason it did not finish.
pub(crate) fn last_error(
    program: &str,
    mut command: Command,
    bound: Duration,
    left: Left<'_>,
) -> io::Result<Output> {
    let (kill, out) = (bounded::Kill::Group, bounded::Out::LastLine);
    bounded::run_while(program, &mut command, None, bound, left, kill, out)
        .map(|r| Output {
            status: r.status.code(),
            stdout: Vec::new(),
            stderr: first_line(r.last_line.unwrap_or_default().as_bytes()),
            stderr_bytes: 0,
        })
        .map_err(|f| match f.last_line.as_deref() {
            Some(said) => {
                let said = first_line(said.as_bytes());
                if said.is_empty() {
                    io::Error::new(f.kind, f.why)
                } else {
                    let said = quoted(&said);
                    io::Error::new(f.kind, format!("{}: it said {said}", f.why))
                }
            }
            None => io::Error::new(f.kind, f.why),
        })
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

    /// Its size as the port takes it.
    fn size(&self) -> Result<Size, String> {
        size_of(self.cpus, self.memory_gib)
    }

    /// The machine on the port.
    pub(crate) fn target(&self) -> Result<Target, String> {
        factory_target(self.name)
    }

    /// `program args` as root on the machine, asked as a question is: what
    /// it printed, or why the machine could not run it.
    pub(crate) fn ask_root<R: Runner>(
        &self,
        runner: &R,
        program: &str,
        args: &[&str],
    ) -> Result<Ran, String> {
        self.exec(runner, &root_ask(program, args)?)
    }

    /// `run` on the machine: what it did, or why the machine could not run it.
    pub(crate) fn exec<R: Runner>(&self, runner: &R, run: &Run) -> Result<Ran, String> {
        exec_on(runner, self.name, run)
    }

    /// `cmd` as the factory's user in `cwd`, asked as a question is, with its
    /// systemd user manager reachable: tehas enables and restarts its units.
    /// runuser is no login, so the tools tehas's bootstrap puts in the
    /// user's home are named on PATH: `gh` and the pinned tools in
    /// `~/tehas/bin` and `~/.local/bin`, and the cargo that builds tehas's
    /// programs from a checkout in `~/.cargo/bin`.
    pub(crate) fn user_run(&self, ids: Ids, cwd: &str, cmd: &[&str]) -> Result<Run, String> {
        let home = self.home();
        let path = format!(
            "{home}/tehas/bin:{home}/.local/bin:{home}/.cargo/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
        );
        let bad = |e: Invalid| e.to_string();
        Ok(Run {
            who: Who::User {
                name: UserName::new(self.user).map_err(bad)?,
                session: Some(ids.uid),
            },
            cwd: Some(GuestPath::new(cwd).map_err(bad)?),
            env: vec![(EnvName::new("PATH").map_err(bad)?, path)],
            ..Run::new(Who::Root, guest(cmd)?, ASK_BOUND)
        })
    }

    /// `run` on the machine, its output when it exits 0, or why not in the
    /// words of `what`.
    pub(crate) fn ask_in<R: Runner>(
        &self,
        runner: &R,
        what: &str,
        run: &Run,
    ) -> Result<Vec<u8>, String> {
        let ran = self.exec(runner, run).map_err(|e| format!("{what}: {e}"))?;
        if !ran.ended.ok() {
            return Err(format!("{what}: {}", ran.failure()));
        }
        Ok(ran.stdout)
    }
}

/// `run` on the machine of the factory `name`, however it ended, or why the
/// machine could not run it.
pub(crate) fn exec_on<R: Runner>(runner: &R, name: &str, run: &Run) -> Result<Ran, String> {
    runner
        .machines()
        .exec(&factory_target(name)?, run)
        .map_err(|e| match e {
            Fault::Refused(Refusal::Setup, _) => {
                format!("{e}. {}", past_a_setup(runner.project(), name))
            }
            _ => e.to_string(),
        })
}

/// The machine of the factory `name` on the port.
fn factory_target(name: &str) -> Result<Target, String> {
    crate::hold::machine(name).map(Target::Factory)
}

/// Machines on one bridge reach each other directly, past the host's
/// firewall. With port isolation a factory's machine reaches only the host
/// and the outside: a cycle in one factory cannot read another's dashboard
/// or previews, which listen without a login on the machine's address for
/// the front proxy on the host. Its device has no pinned address.
pub const ISOLATED: Nic = Nic {
    port_isolated: true,
    ipv4: None,
    ipv4_filtered: false,
};

/// Said once the machine's device is isolated: the second half of
/// [`MachineAct::Isolate`].
pub const ISOLATE_SAID: &str = "isolate it from the other machines";

/// `cmd` as root on the machine, asked as a question is.
fn root_ask(program: &str, args: &[&str]) -> Result<Run, String> {
    let cmd = GuestCommand::new(program, args).map_err(|e| e.to_string())?;
    Ok(Run::new(Who::Root, cmd, ASK_BOUND))
}

/// A command for the machine: a program and its arguments.
fn guest(cmd: &[&str]) -> Result<GuestCommand, String> {
    let (program, args) = cmd.split_first().ok_or("a command names a program")?;
    GuestCommand::new(program, args).map_err(|e| e.to_string())
}

/// `run` with its output on the terminal, ended at `within`, and in the
/// machine a little before ([`guest_limit`]).
pub(crate) fn streamed(run: Run, within: Duration) -> Run {
    Run {
        keep: Keep::Stream,
        ..ended_at(run, within)
    }
}

/// `run` ended at `within`, and in the machine a little before
/// ([`guest_limit`]).
pub(crate) fn ended_at(run: Run, within: Duration) -> Run {
    Run {
        within: Bound::Within(within),
        guest_limit: guest_limit(within),
        ..run
    }
}

/// `cmd` as root on the machine, its output on the terminal, ended at
/// [`STEP_BOUND`] unless the step says otherwise ([`Step::within`]).
fn root_step(m: &Machine<'_>, what: &str, cmd: &[&str]) -> Result<Step, String> {
    root_step_env(m, what, cmd, Vec::new())
}

/// `cmd` as root on the machine with `env` beyond the machine's own, its
/// output on the terminal, ended at [`STEP_BOUND`] unless the step says
/// otherwise ([`Step::within`]).
fn root_step_env(
    m: &Machine<'_>,
    what: &str,
    cmd: &[&str],
    env: Vec<(EnvName, String)>,
) -> Result<Step, String> {
    let run = guest(cmd)
        .map(|c| Run {
            env,
            ..Run::new(Who::Root, c, ASK_BOUND)
        })
        .map_err(|e| format!("{what}: {e}"))?;
    Ok(Step::machine(
        what,
        m.name,
        MachineAct::Exec(streamed(run, STEP_BOUND)),
    ))
}

/// Takes $2 with all it holds out of the folder $1. $2 is a name in it: an
/// empty one, `.`, `..` and one with a slash are refused.
pub const CLEAR_SH: &str = "case \"$2\" in \"\"|.|..|*/*) echo \"$2 is no name in $1\" >&2; exit 1;; esac; \
    cd -- \"$1\" && [ \"$(pwd -P)\" = \"$1\" ] && exec rm -rf -- \"./$2\"; \
    echo \"$1 is not that folder itself, so $2 stays\" >&2; exit 1";

/// The command that takes `name` out of `dir` by [`CLEAR_SH`].
pub fn clear_cmd<'a>(dir: &'a str, name: &'a str) -> [&'a str; 6] {
    ["sh", "-c", CLEAR_SH, "clear", dir, name]
}

/// `from`, a directory of the host, put in `to` on the machine, a folder of
/// root's.
fn push_tree(m: &Machine<'_>, what: &str, from: &Path, to: &str) -> Result<Step, String> {
    push_step(m, what, from, to, None, None, true)
}

/// `from`, a file of the host, put at `to` on the machine, root's and of
/// `mode`.
fn push_root(
    m: &Machine<'_>,
    what: &str,
    from: &Path,
    to: &str,
    mode: u32,
) -> Result<Step, String> {
    push_step(m, what, from, to, Some(Owner::Root), Some(mode), false)
}

/// `from`, a file of the host, written at `to` on the machine by the
/// factory's user, mode 0600.
fn push_private(m: &Machine<'_>, what: &str, from: &Path, to: &str) -> Result<Step, String> {
    push_step(m, what, from, to, Some(own(m, what)?), Some(0o600), false)
}

/// `body` written at `to` on the machine by the factory's user, mode 0600,
/// from this process's memory: no file of the host holds it.
fn put_private(m: &Machine<'_>, what: &str, body: &Secret, to: &str) -> Result<Step, String> {
    put_secret(m, what, body, to, own(m, what)?)
}

/// [`put_private`] of a file of `owner`.
fn put_secret(
    m: &Machine<'_>,
    what: &str,
    body: &Secret,
    to: &str,
    owner: Owner,
) -> Result<Step, String> {
    let bad = |e: Invalid| format!("{what}: {e}");
    let to = PutFile {
        path: GuestPath::new(to).map_err(bad)?,
        owner,
        mode: Mode::new(0o600).map_err(bad)?,
        alone: true,
    };
    let body = body.clone();
    Ok(Step::machine(what, m.name, MachineAct::Put { to, body }))
}

/// The factory's user as the owner of a file.
fn own(m: &Machine<'_>, what: &str) -> Result<Owner, String> {
    UserName::new(m.user)
        .map(Owner::User)
        .map_err(|e| format!("{what}: {e}"))
}

fn push_step(
    m: &Machine<'_>,
    what: &str,
    from: &Path,
    to: &str,
    owner: Option<Owner>,
    mode: Option<u32>,
    tree: bool,
) -> Result<Step, String> {
    let bad = |e: Invalid| format!("{what}: {e}");
    let to = GuestFile {
        path: GuestPath::new(to).map_err(bad)?,
        alone: !tree && matches!(owner, Some(Owner::User(_))),
        after_setup: false,
        owner,
        mode: mode.map(Mode::new).transpose().map_err(bad)?,
    };
    let from = HostPath::new(from).map_err(bad)?;
    Ok(Step::machine(
        what,
        m.name,
        MachineAct::Push { from, to, tree },
    ))
}

/// How long systemd's reload may take: seconds, even with many units.
pub const RELOAD_BOUND: Duration = Duration::from_secs(120);

/// `cmd` as root on the machine, its output on the terminal, ended at
/// `within`.
fn root_run(
    what: &str,
    on: &str,
    within: Duration,
    program: &str,
    args: &[&str],
) -> Result<Step, String> {
    let cmd = GuestCommand::new(program, args).map_err(|e| format!("{what}: {e}"))?;
    let run = Run::streamed(Who::Root, cmd, within);
    Ok(Step::machine(what, on, MachineAct::Exec(run)))
}

/// Make the container and the user, and wait for systemd. Each only when
/// missing. A word no command can hold stops it before anything runs.
pub fn machine_steps(m: &Machine<'_>) -> Result<Vec<Step>, String> {
    let user = root_run(
        "make the factory user",
        m.name,
        USER_BOUND,
        "useradd",
        &["--create-home", "--shell", "/bin/bash", m.user],
    )?
    .unless_in(m.name, root_ask("id", &["-u", m.user])?);
    let start = Step::machine("start it", m.name, MachineAct::Start)
        .unless_in(m.name, root_ask("true", &[])?);
    Ok(vec![
        // Nesting, and the two system calls Docker in a container needs
        // answered by the host, give the factory its own Docker daemon.
        Step::machine(
            "make the container",
            m.name,
            MachineAct::Launch(
                factory_spec(m.image, m.cpus, m.memory_gib)
                    .map_err(|e| format!("make the container: {e}"))?,
            ),
        ),
        start,
        boot_step(m.name),
        user,
        // A machine made before isolation, or by hand, gets it too. Its
        // network device comes from the profile until it is overridden.
        Step::machine(
            "give the machine its own network device",
            m.name,
            MachineAct::Isolate,
        ),
        reload_step(m.name)?,
    ])
}

/// systemd works out tehas.slice's MemoryMax=75% when it loads the unit, so
/// a machine given more memory while it runs keeps the old ceiling until a
/// reload. A reload stops nothing.
fn reload_step(name: &str) -> Result<Step, String> {
    let reload = argv_owners::systemd_argv_no_unit("daemon-reload", &[]);
    root_run(
        "let systemd see the machine's size",
        name,
        RELOAD_BOUND,
        reload[0],
        &reload[1..],
    )
}

/// The cleaner's timer. tehas's cleaner (`tehasbot clean`) runs every hour
/// and keeps the state store's daily backup.
pub const CLEAN_TIMER: &str = "tehas-clean.timer";

/// The share of the machine's memory tehas.slice may use: its
/// `MemoryMax=75%` (tehas `host/slice/tehas.slice`).
pub const SLICE_SHARE: u64 = 75;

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
            "tehas.slice's MemoryMax is {}, not {SLICE_SHARE}% of the size's {memory_gib} GiB ({})",
            quoted(have),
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

/// The command that answers tehas.slice's `MemoryMax` in the machine:
/// `systemctl` with these arguments.
pub const SLICE_MEMORY_MAX: [&str; 5] = ["show", "tehas.slice", "-p", "MemoryMax", "--value"];

/// Ask the machine for its slice and check it, see [`slice_check`].
pub fn check_slice<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<(), String> {
    let ask = argv_owners::systemd_argv_no_unit(SLICE_MEMORY_MAX[0], &SLICE_MEMORY_MAX[1..]);
    let ran = m
        .ask_root(runner, ask[0], &ask[1..])
        .map_err(|e| format!("read tehas.slice: {e}"))?;
    if !ran.ended.ok() {
        return Err(format!("read tehas.slice: {}", ran.failure()));
    }
    slice_check(&String::from_utf8_lossy(&ran.stdout), m.memory_gib)
}

/// How a machine's limits differ from `want`, the limits of its size: a
/// line for each that does, naming what the machine has and what the size
/// wants.
fn off(limits: &Limits, want: &Limits, m: &Machine<'_>) -> Vec<String> {
    let mut off = Vec::new();
    if limits.cpu != want.cpu {
        off.push(format!(
            "limits.cpu is {:?}, its size has {}",
            limits.cpu.to_string(),
            m.cpus
        ));
    }
    if limits.memory != want.memory {
        off.push(format!(
            "limits.memory is {:?}, its size has {}GiB",
            limits.memory.to_string(),
            m.memory_gib
        ));
    }
    off
}

/// How a machine's limits differ from its size, see [`off`].
pub fn limits_off<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<Vec<String>, String> {
    let limits = runner
        .machines()
        .limits(&m.target()?)
        .map_err(|e| e.to_string())?;
    Ok(off(&limits, &Limits::of(m.size()?), m))
}

/// One read says the machine is gone and the strict read says it is there:
/// nothing is guessed from a pair that disagrees.
const GONE_AND_THERE: &str = "its state says it is not there and the host's list says it is";

/// Bring a machine that is there to its size: `limits.cpu` and
/// `limits.memory`, which Incus applies to a running machine at once. A
/// machine not made yet is left to the launch, which gives it the size.
///
/// Less memory under a running machine can kill a cycle's processes, so a
/// running machine is only ever given more (AGENTS.md rule 3); a smaller
/// size waits for the machine to be stopped. A memory limit not set, or a
/// share of the host, counts as more. A limit that cannot be read stops the
/// create (rule 2).
pub fn resize<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let port = runner.machines();
    let t = m.target()?;
    let running = match port.state(&t) {
        Ok(Presence::Running) => true,
        Ok(Presence::Stopped) => false,
        // The answer that the machine is not there is the port's strict
        // read's: the size check is not skipped on a read that cannot
        // answer (rule 2).
        Ok(Presence::Missing) => match port.exists(&t) {
            Ok(false) => return Ok(()),
            Ok(true) => {
                return Err(format!("read the state of {}: {GONE_AND_THERE}", m.name));
            }
            Err(f) => return Err(format!("read the state of {}: {f}", m.name)),
        },
        Err(f) => return Err(format!("read the state of {}: {f}", m.name)),
    };
    let size = m.size()?;
    let want = Limits::of(size);
    let limits = port.limits(&t).map_err(|e| e.to_string())?;
    let off = off(&limits, &want, m);
    if off.is_empty() {
        say("the machine is at its size");
        return Ok(());
    }
    let shrinks = !matches!(
        (limits.memory, want.memory),
        (MemoryLimit::Bytes(have), MemoryLimit::Bytes(w)) if have <= w
    );
    if shrinks && running {
        return Err(format!(
            "limits.memory of {name} is {memory:?} and its size has {gib}GiB: less memory under a \
             running machine can kill its cycles. Drain it (industry factory drain {name}), stop it \
             (industry factory stop {name}), then create it again",
            name = m.name,
            memory = limits.memory.to_string(),
            gib = m.memory_gib,
        ));
    }
    let what = format!("give the machine its size ({})", off.join("; "));
    say(&what);
    port.resize(&t, size).map_err(|f| format!("{what}: {f}"))
}

/// Whether `want` is at least `have` on every limit, and more on one: a
/// grow. A limit not set, or a share of the host, is never grown from.
fn grows(have: &Limits, want: &Limits) -> Option<bool> {
    let cpu = match (&have.cpu, &want.cpu) {
        (CpuLimit::Count(h), CpuLimit::Count(w)) => w.cmp(h),
        _ => return None,
    };
    let memory = match (&have.memory, &want.memory) {
        (MemoryLimit::Bytes(h), MemoryLimit::Bytes(w)) => w.cmp(h),
        _ => return None,
    };
    use std::cmp::Ordering::{Equal, Greater, Less};
    match (cpu, memory) {
        (Less, _) | (_, Less) => None,
        (Equal, Equal) => Some(false),
        (Greater | Equal, Greater | Equal) => Some(true),
    }
}

/// Grow a factory's machine to its size while it runs, when the size is
/// larger: `limits.cpu` and `limits.memory`, which Incus applies to a
/// running machine at once, then a systemd reload so tehas.slice takes 75%
/// of the new memory, and the slice checked. More CPUs and memory stop no
/// cycle, and a reload stops nothing (AGENTS.md rule 3).
///
/// Anything else is left alone, without a word, for `industry doctor` to
/// name: a size smaller on any limit (taking memory from a running machine
/// can kill a cycle, so that waits for a drain and `industry factory
/// create`), a limit the machine has unset, a machine stopped or not made.
/// It runs after every settings pull, so it says only what it does.
///
/// The cycles tehas runs at once, `TEHAS_MAX_CYCLES` and
/// `TEHAS_SLICE_CONTAINERS`, reach it only through `tehas setup`, which is
/// not proven safe under running cycles: after a grow, when the machine's
/// copy of `instance.env` holds fewer than `concurrency`, that is said
/// ([`cycles_behind`]). Returns whether it grew.
pub fn grow<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    concurrency: u32,
    say: &mut impl FnMut(&str),
) -> Result<bool, String> {
    let port = runner.machines();
    let t = m.target()?;
    match port.state(&t) {
        Ok(Presence::Running) => {}
        Ok(Presence::Stopped | Presence::Missing) => return Ok(false),
        Err(f) => return Err(format!("read the state of {}: {f}", m.name)),
    }
    let want = Limits::of(m.size()?);
    let have = port.limits(&t).map_err(|e| e.to_string())?;
    if grows(&have, &want) != Some(true) {
        return Ok(false);
    }
    let what = format!(
        "grow the machine while it runs ({})",
        off(&have, &want, m).join("; ")
    );
    say(&what);
    port.resize(&t, m.size()?)
        .map_err(|f| format!("{what}: {f}"))?;
    run_steps(runner, &[reload_step(m.name)?], say)?;
    check_slice(runner, m)?;
    if let Some(line) = cycles_behind(runner, m, concurrency)? {
        say(&line);
    }
    Ok(true)
}

/// When the machine's copy of `instance.env` runs fewer cycles at once than
/// `concurrency`, its size's: a line saying so and that they follow at the
/// next `industry factory create`. None when it runs as many, or the copy
/// is not there or names none.
pub fn cycles_behind<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    concurrency: u32,
) -> Result<Option<String>, String> {
    let t = m.target()?;
    let file = GuestPath::new(&format!("{}/instance.env", instance_on_machine(m.user)))
        .map_err(|e| e.to_string())?;
    let have = runner
        .machines()
        .read(&t, &file)
        .map_err(|e| format!("read {}: {e}", file.as_str()))?
        .and_then(|b| settings::env_value(&String::from_utf8_lossy(&b), MAX_CYCLES))
        .and_then(|v| v.parse::<u32>().ok());
    Ok(have.filter(|n| *n < concurrency).map(|have| {
        format!(
            "it runs {have} cycles at once and its size has {concurrency}: tehas takes them at setup, so they follow at `industry factory create {}`",
            m.name
        )
    }))
}

/// How long a container gets to boot. A boot takes seconds, so this is long
/// enough for a loaded host, and short enough to tell a person soon.
const BOOT_LIMIT: Duration = Duration::from_secs(300);
pub(crate) const BOOT_PAUSE: Duration = Duration::from_secs(2);
/// The two bounds on one question about the boot, and what each covers:
/// [`ASK_BOUND`] is industry's own, on the call to `incus` (a wedged daemon
/// never answers it); these two are `timeout`'s, on the program `incus exec`
/// runs inside the container, which `incus` has no limit of its own for.
/// [`BOOT_LIMIT`] is looked at only between questions, so a question with no
/// answer at all is ended by [`ASK_BOUND`], not by it.
pub(crate) const BOOT_ASK: &str = "20s";
pub(crate) const BOOT_KILL: &str = "--kill-after=2s";
/// How long any one question waits. The machine port owns it, beside the
/// bound of each write its adapter carries; it stays named here for the
/// callers that ask through this module.
pub use crate::machines::{ANSWER_MAX, ASK_BOUND};

/// Run `command`, named `program` in what it reports, with `stdin` as its
/// input or none, and return what it printed within `bound`, [`ASK_BOUND`]
/// for a question: the bounded helper's words kept as an [`io::Error`], so
/// a run that outlived `bound`, or what was `left` of it, or said more than
/// `cap` bytes, is a question with no answer.
pub(crate) fn asked(
    program: &str,
    mut command: Command,
    stdin: Option<&[u8]>,
    (bound, left): (Duration, Left<'_>),
    cap: usize,
) -> io::Result<Output> {
    let of_tehas = runs_tehas(&command);
    let (kill, out) = (bounded::Kill::Group, bounded::Out::Capture(cap));
    bounded::run_while(program, &mut command, stdin, bound, left, kill, out)
        .map(|r| to_output(r, of_tehas))
        .map_err(|f| io::Error::new(f.kind, f.why))
}

/// What a kept run becomes for a caller: its exit code and the answer. Of a
/// factory's `tehas` it is the [`refusal`] that is kept of its error, of any
/// other command the first line.
fn to_output(r: bounded::Ran, of_tehas: bool) -> Output {
    Output {
        status: r.status.code(),
        stdout: r.stdout,
        stderr: match of_tehas {
            true => refusal(&r.stderr),
            false => first_line(&r.stderr),
        },
        stderr_bytes: r.stderr.len(),
    }
}

/// How `timeout` exits when it ended the question, by TERM or by KILL.
pub(crate) const TIMED_OUT: [i32; 2] = [124, 137];

/// Wait until `container` has booted, see [`boot_state`]. `--wait` cannot do
/// this: it blocks for as long as the boot lasts, and it returns at once
/// when the bus is not up yet.
pub fn boot_step(container: &str) -> Step {
    Step::machine("wait for systemd", container, MachineAct::WaitBooted)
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
    Boot::Waiting(word(&state))
}

/// The user's numeric ids on the machine, for the files pushed to it.
pub use crate::machines::Ids;

/// Where a machine offering SSH keeps its rules for sshd.
pub const SSHD_RULES: &str = "/etc/ssh/sshd_config.d/10-industry.conf";

/// What the factory's `[machine]` adds to the image, so a rebuilt machine
/// has it too. Nothing when the table is empty. Safe to run again: packages
/// that are there are left alone, so a run upgrades nothing under a cycle.
pub fn machine_extra_steps(
    m: &Machine<'_>,
    ids: Ids,
    extra: &settings::FactoryMachine,
) -> Result<Vec<Step>, String> {
    let mut packages: Vec<&str> = extra.packages.iter().map(String::as_str).collect();
    let ssh = !extra.ssh_keys.is_empty();
    if ssh && !packages.contains(&"openssh-server") {
        packages.push("openssh-server");
    }
    let mut steps = Vec::new();
    if !packages.is_empty() {
        let installed = root_ask("dpkg", &[&["-s"][..], &packages[..]].concat())?;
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
            root_step(m, "refresh the package index", &["apt-get", "update", "-q"])?
                .within(APT_BOUND)?
                .unless_in(m.name, installed.clone()),
        );
        steps.push(
            root_step(m, "install the factory's packages", &install)?
                .within(APT_BOUND)?
                .unless_in(m.name, installed),
        );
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
            root_step(m, "write sshd's rules", &["tee", SSHD_RULES])?.input(rules),
            root_step(m, "check sshd's rules", &["sshd", "-t"])?,
            // As the factory's user: root writing in a directory that user
            // owns would follow a link planted there.
            as_user(
                m,
                ids,
                &home,
                "make ~/.ssh",
                &["install", "-d", "-m", "700", "--", &dot_ssh],
            )?,
            as_user(
                m,
                ids,
                &home,
                "write the keys that may log in",
                &["tee", "--", &authorized],
            )?
            .input(keys),
            as_user(
                m,
                ids,
                &home,
                "close the keys file",
                &["chmod", "600", "--", &authorized],
            )?,
            root_step(
                m,
                "offer SSH",
                &argv_owners::systemd_argv("enable", &["--now"], "ssh"),
            )?,
            root_step(
                m,
                "start sshd with its rules",
                &argv_owners::systemd_argv("restart", &[], "ssh"),
            )?,
        ]);
    }
    Ok(steps)
}

/// The key every tehas release is signed with: tehas `host/release/minisign.pub`,
/// the one its installer carries, as the pull step took it from the pinned
/// release (`cargo xtask tehas pull`). The installer checks the tarball with
/// it on the machine; industry checks the same bytes itself, in process, and
/// takes the installer out of them. On a create the check stops before any
/// machine is touched; the upgrade reaches it at its install step, after
/// `tehas update` has run, and a refusal there runs no installer and leaves
/// the factory drained as the step's other failures do. Never a key from the
/// download.
pub const RELEASE_KEY: &str = include_str!("../../../vendor/tehas/host/release/minisign.pub");

/// The `mktemp` template of the create's release directory: under root's
/// home, root's alone, a fresh name on every run. The fixed name this
/// replaces sat under the world-writable `/var/tmp`, where the factory's
/// login user could recreate it between root's removal and root's push,
/// and root then wrote the release into a directory that user controlled
/// (tehas-app/tehas-industry#2664).
const RELEASE_TEMPLATE: &str = "/root/tehas-release.XXXXXXXXXX";

/// The name of the run's host folder of the release's files, kept by the
/// push: the installer is given that directory inside the fresh one.
pub(crate) const RELEASE_FOLDER: &str = "tehas-release";

/// The files of a release industry needs: the tarball with its checksum and
/// signature, which industry checks in process before a create touches a
/// machine.
/// The installer is not one of them: industry takes it out of the checked
/// tarball, so a release is never asked for a loose installer or its own
/// signature.
pub fn release_files(tag: &str) -> [String; 3] {
    let tarball = crate::layout::tehas_tarball(tag);
    [
        tarball.clone(),
        format!("{tarball}.sha256"),
        format!("{tarball}.minisig"),
    ]
}

/// The most bytes [`fetch_release`] takes for the installer member of a
/// checked tarball. The installer is one shell script: tehas packs far
/// under this. A release holding a bigger member is refused, so a packed
/// bomb ends in a refusal at the member rather than in memory or on a
/// machine.
const INSTALLER_MAX: u64 = 1 << 20;

mod release {
    use super::*;

    /// The steps that put the release's files of the host folder `dir` into
    /// the fresh directory `work` root just made, and run its installer as
    /// root from there: the installer checks the tarball, makes the user
    /// and prepares the machine with that release's `bootstrap.sh`, then
    /// puts the release in `~/tehas/versions/<tag>` with `~/tehas/current`
    /// pointing at it. On the adapter upstream's path, `upstream`, the
    /// installer is given its options before the user, which it passes to
    /// `bootstrap.sh` (tehas-app/tehas-factory#4677, part E); off it,
    /// none. `work` and `staging` are taken only from
    /// [`super::release_install`], which made each with `mktemp` this run,
    /// checks them and removes them after. `staging` is where the
    /// installer's own `mktemp` lands, its `TMPDIR`: root's at mode 0755
    /// under parents root alone writes, so the factory's login user can
    /// reach the staged tree its part of the bootstrap runs from
    /// (tehas-app/tehas-industry#2796).
    pub fn steps(
        m: &Machine<'_>,
        dir: &Path,
        tag: &str,
        upstream: Option<&Upstream>,
        work: &str,
        staging: &str,
    ) -> Result<Vec<Step>, String> {
        let stage_chain = parent_chain(STAGE_TEMPLATE);
        if stage_chain.is_empty() {
            return Err("the staging template names no parent".to_owned());
        }
        let folder = format!(
            "{work}/{}",
            dir.file_name()
                .and_then(|n| n.to_str())
                .ok_or("the release folder has no name to push under")?
        );
        let install = format!("{folder}/install");
        let mut installer = vec!["sh", install.as_str(), "--version", tag, "--from", &folder];
        if let Some(u) = upstream {
            installer.extend(u.options());
        }
        installer.push(m.user);
        Ok(vec![
            root_step(
                m,
                "check the release directory and its parents are root's alone",
                &["sh", "-c", WORK_SH, "sh", work, WORK_IN, "/"],
            )?,
            // The installer apt-gets minisign before that release's
            // bootstrap.sh refreshes the package index, and a fresh image
            // has none.
            root_step(m, "refresh the package index", &["apt-get", "update", "-q"])?
                .within(APT_BOUND)?,
            push_tree(m, "push the release", dir, &format!("{work}/"))?,
            // The release's own installer stages its unpack with
            // `mktemp -d "${TMPDIR:-/tmp}/tehas-install.XXXXXX"` and runs
            // that release's `bootstrap.sh` from the staging, whose
            // root-only laws refuse a staging the machine's group can
            // write, which `/tmp` is. The staging must also be reachable
            // by the factory's login user, whose part of that bootstrap
            // runs from the staged tree, which rules out the release
            // directory itself: it is, and must stay, of root's alone
            // (tehas-app/tehas-industry#2796). TMPDIR therefore names this
            // run's staging directory under `/var/lib`: root opens it and
            // the check proves it 0755 root's under parents root alone
            // writes, and the run removes it when the install ends
            // either way.
            root_step(
                m,
                "open the staging directory to the machine",
                &["chmod", "755", "--", staging],
            )?,
            {
                let mut check = vec!["sh", "-c", STAGE_SH, "sh", staging];
                check.extend(stage_chain.iter().map(String::as_str));
                root_step(
                    m,
                    "check the staging directory is root's open to the machine",
                    &check,
                )?
            },
            {
                let what = format!("install tehas {tag}");
                let bad = |e: Invalid| format!("{what}: {e}");
                let env = vec![(EnvName::new("TMPDIR").map_err(bad)?, staging.to_owned())];
                root_step_env(m, &what, &installer, env)?.within(INSTALL_BOUND)?
            },
        ])
    }
}

/// The steps of [`release::steps`]: in the shipped build a name of the
/// crate alone, whose only caller is [`release_install`], so its promise
/// that `work` is a directory this run made, checked and removed holds by
/// visibility. The argv-pin laws of this crate's own tests build these
/// steps under `fakes`, as `layout` opens its signed fixtures there.
#[cfg(not(feature = "fakes"))]
pub(crate) use release::steps as release_steps;
#[cfg(feature = "fakes")]
pub use release::steps as release_steps;

/// The create's install of the release (tehas-app/tehas-industry#2664),
/// shaped as the upgrade's root step: root makes a fresh release directory
/// of the template's own shape, the answer taken only if it has that
/// shape, checks it and its parents are root's alone, pushes the checked
/// release in, runs that release's installer from it, and removes the
/// directory whether the install succeeded or not, by the name this run
/// made. A second fresh directory, of the staging template's shape, is
/// made the same way and given to the installer as `TMPDIR`, the place
/// its own `mktemp` stages under (tehas-app/tehas-industry#2796); the
/// steps open it to the machine and check it, and this removes it by its
/// name whether the install succeeded or not, together with the release
/// directory. A release the fetch refused never reaches this: its bytes
/// are checked before any machine is touched.
fn release_install<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    dir: &Path,
    tag: &str,
    upstream: Option<&Upstream>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let made = "make the installer's release directory";
    say(made);
    let run = Run {
        setup: Some(OfSetup::After),
        ..root_ask("mktemp", &["-d", RELEASE_TEMPLATE])?
    };
    let ran = m.exec(runner, &run).map_err(|e| format!("{made}: {e}"))?;
    if !ran.ended.ok() {
        return Err(format!("{made}: {}", ran.failure()));
    }
    let Some(work) = work_dir(&ran.stdout, RELEASE_TEMPLATE) else {
        let e = format!("{made}: mktemp did not answer with a directory of {RELEASE_TEMPLATE}");
        // What root made is removed where the answer names it safely: a
        // word of it of the template's shape, and nothing else.
        let named = named_work_dirs(&ran.stdout, RELEASE_TEMPLATE);
        if named.is_empty() {
            return Err(e);
        }
        let mut argv = vec!["rm", "-rf", "--"];
        argv.extend(named.iter().map(String::as_str));
        let removed = root_step(m, "remove the release directory", &argv)
            .and_then(|step| Ok(finish_steps(runner, &[step], say)?));
        return Err(match removed {
            Ok(()) => e,
            Err(r) => format!("{e}; {r}"),
        });
    };
    // The staging directory of the installer's own `mktemp`, made the same
    // careful way (tehas-app/tehas-industry#2796). Where it cannot be
    // made the release directory this run already made is still removed:
    // the removal tail below does it whatever the install made of itself.
    let staged = "make the installer's staging directory";
    say(staged);
    let mut staging = None;
    let staged_err = match m.ask_root(runner, "mktemp", &["-d", STAGE_TEMPLATE]) {
        Err(e) => Some(format!("{staged}: {e}")),
        Ok(ran) if !ran.ended.ok() => Some(format!("{staged}: {}", ran.failure())),
        Ok(ran) => match work_dir(&ran.stdout, STAGE_TEMPLATE) {
            Some(dir) => {
                staging = Some(dir);
                None
            }
            None => {
                let e =
                    format!("{staged}: mktemp did not answer with a directory of {STAGE_TEMPLATE}");
                // What root made is removed where the answer names it
                // safely: a word of it of the template's shape, and
                // nothing else.
                let named = named_work_dirs(&ran.stdout, STAGE_TEMPLATE);
                if named.is_empty() {
                    Some(e)
                } else {
                    let mut argv = vec!["rm", "-rf", "--"];
                    argv.extend(named.iter().map(String::as_str));
                    let removed = root_step(m, "remove the staging directory", &argv)
                        .and_then(|step| Ok(finish_steps(runner, &[step], say)?));
                    Some(match removed {
                        Ok(()) => e,
                        Err(r) => format!("{e}; {r}"),
                    })
                }
            }
        },
    };
    let done = match (&staging, staged_err) {
        (Some(staging), None) => {
            let steps = release_steps(m, dir, tag, upstream, &work, staging);
            steps.and_then(|steps| run_steps(runner, &steps, say))
        }
        (Some(_), Some(e)) | (None, Some(e)) => Err(e),
        (None, None) => Err(format!("{staged}: the staging was not made")),
    };
    let removed = root_step(
        m,
        "remove the release directory",
        &["rm", "-rf", "--", &work],
    )
    .and_then(|step| Ok(finish_steps(runner, &[step], say)?));
    let removed = match &staging {
        Some(staging) => removed.and_then(|()| {
            root_step(
                m,
                "remove the staging directory",
                &["rm", "-rf", "--", staging],
            )
            .and_then(|step| Ok(finish_steps(runner, &[step], say)?))
        }),
        None => removed,
    };
    match (done, removed) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e), Ok(())) => Err(e),
        (Ok(()), Err(r)) => Err(r),
        (Err(e), Err(r)) => Err(format!("{e}; {r}")),
    }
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
    /// The industry's app (`[adapter] app_id`), which `tehas setup` is told
    /// to act as; tehas looks its installation up itself.
    pub app_id: Option<u64>,
}

/// The App an actor acts as on GitHub: its ID and the key's decoded PEM,
/// read by [`FactoryApp::of`] through the settings' own readers and
/// checked by [`pem_of_base64`], as the built-in client's reader checked
/// it: a key of the wrong shape stops the run before anything is
/// touched, with the reader's own words. The text travels only to the
/// machine, on standard input. The type carries no `Debug` at all, so no
/// formatter can print the pem.
#[derive(Clone)]
pub struct App {
    pub id: u64,
    pub pem: String,
}

/// What a refused key is called. Not the secret's name: the settings
/// own that, and an app's key is under one of two names (industry's
/// app or a factory's own).
const KEY_WHAT: &str = "the app's private key";

/// The PEM file whose base64 the tokens hold, checked to be an RSA key:
/// the reader the built-in client carried, in its own words. The answer
/// is the decoded text, for the file on the machine alone: it
/// never stands in an argument, a log or an error.
pub(crate) fn pem_of_base64(b64: &str) -> Result<String, String> {
    use base64::Engine as _;
    let pem = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| {
            format!("{KEY_WHAT}: not the base64 of the app's .pem file (base64 -w0 key.pem)")
        })?;
    key_pair(&pem).map_err(|e| format!("{KEY_WHAT}: {e}"))?;
    Ok(pem)
}

/// `pem` as the tokens hold it, for a reader that takes it so.
fn pem_to_base64(pem: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(pem)
}

/// The RSA key of a PEM file, as GitHub hands it out (`BEGIN RSA PRIVATE
/// KEY`, PKCS#1) or converted to PKCS#8 (`BEGIN PRIVATE KEY`).
pub(crate) fn key_pair(pem: &str) -> Result<ring::signature::RsaKeyPair, String> {
    use base64::Engine as _;
    let block = |label: &str| {
        let begin = format!("-----BEGIN {label}-----");
        let end = format!("-----END {label}-----");
        let start = pem.find(&begin)? + begin.len();
        let len = pem[start..].find(&end)?;
        Some(
            pem[start..start + len]
                .split_whitespace()
                .collect::<String>(),
        )
    };
    let bad = || "the app's key is not an RSA private key in PEM".to_owned();
    if let Some(b64) = block("RSA PRIVATE KEY") {
        let der = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|_| bad())?;
        ring::signature::RsaKeyPair::from_der(&der).map_err(|_| bad())
    } else if let Some(b64) = block("PRIVATE KEY") {
        let der = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|_| bad())?;
        ring::signature::RsaKeyPair::from_pkcs8(&der).map_err(|_| bad())
    } else {
        Err(bad())
    }
}

/// The app a factory acts as and industry's app, and the millwright's
/// login: the login of industry's App, which the factory with an app of
/// its own trusts as industry's app. The credential port answers it, as
/// the built-in client used to; the road's arms and the arm that runs as
/// industry keep it None.
pub struct FactoryApp {
    pub app: App,
    pub industry: App,
    pub millwright: Option<String>,
}

impl FactoryApp {
    /// For `f` at `release`, the tag the command is to put on its machine
    /// and not the one its file names before an upgrade writes it
    /// (tehas-app/tehas-industry#3274): that release decides whether the
    /// machine is owed a key. From the settings and its tokens: the id it
    /// acts as is
    /// [`settings::view::acting_app_id`]'s line, and the keys come from
    /// the host's tokens as the settings read them, [`settings::app_key`]
    /// and [`settings::factory_app_key`], decoded and checked as
    /// [`pem_of_base64`] checks them: a key of the wrong shape stops the
    /// run here, before anything is touched, as it did in 2.1. The road's
    /// App facts are asked by [`crate::releases::road_gate`] at the create
    /// and the upgrade, not here, and on the direct path the factory's
    /// own setup asks them itself. The own-App arm asks two things, after
    /// the offline checks below: the site, as the factory's own App,
    /// whether the key is that App's ([`crate::releases::key_is_of_its_app`]),
    /// and then industry's App's facts through the credential port, the
    /// millwright's login. A refusal of either stops the run where the old
    /// direct ask stopped it. The key travels to the factory over standard
    /// input ([`put_private`]), and never stands in a file of the host, an
    /// argument, a log or an error. The gateway road needs
    /// no key of provision's: a factory paired to the upstream is handed
    /// none ([`app_key_removal`]), a factory with an App of its own stays
    /// on the direct path and its key, and one off the road is handed its
    /// key by the push.
    pub fn of<R: Runner>(
        r: &R,
        s: &settings::Settings,
        f: &settings::Factory,
        release: &str,
        tokens: &str,
    ) -> Result<FactoryApp, Unanswered> {
        let id = settings::app_id(s)?;
        if f.app.is_none() {
            let road =
                upstream_push(s, f, &r.kit_words(), release).is_ok_and(|pair| pair.is_some());
            if road {
                // The road's copy holds no key: the pushes that give the
                // upstream's pair remove any key an earlier setup left
                // ([`app_key_removal`]), and the empty text travels no
                // further than this answer.
                return Ok(FactoryApp {
                    app: App {
                        id,
                        pem: String::new(),
                    },
                    industry: App {
                        id,
                        pem: String::new(),
                    },
                    millwright: None,
                });
            }
            // The direct path: industry's key, the settings' own words
            // when it is not there, naming the command that sets it.
            let industry = App {
                id,
                pem: pem_of_base64(&settings::app_key(tokens)?)?,
            };
            return Ok(FactoryApp {
                app: industry.clone(),
                industry,
                millwright: None,
            });
        }
        let industry = App {
            id,
            pem: pem_of_base64(&settings::app_key(tokens)?)?,
        };
        let key = settings::factory_app_key(tokens, &f.name)?;
        let app = App {
            id: settings::view::acting_app_id(s, f)?,
            pem: pem_of_base64(&key)?,
        };
        // What can be said without GitHub is said first: a factory that
        // copied a block instead of naming its own pair holds industry's
        // key or names industry's app.
        if app.pem == industry.pem {
            return Err(format!(
                "{}: the key of the factory's app in its secrets is industry's key: put the \
                 key of the app its settings name, the two of one app",
                f.name
            )
            .into());
        }
        if app.id == industry.id {
            return Err(format!(
                "{}: the factory names the adapter's app of industry (ID {}) beside a key of \
                 its own: put the slug and the key of one adapter's app of its own, or name \
                 no app and run as industry",
                f.name, app.id
            )
            .into());
        }
        // Any other key is told apart by the site alone: it is asked as the
        // app the settings name, with the key the secrets hold.
        crate::releases::key_is_of_its_app(r, f, &key)?;
        // The millwright's login: industry's App's own account, asked of
        // the credential port of the factory's repository, as the built-in
        // client's direct ask answered it. The answer is due exactly when
        // the factory has an app of its own ([`settings::view::Pushed::millwright`]).
        let millwright = crate::releases::industry_login(r, &f.repo)?;
        Ok(FactoryApp {
            app,
            industry,
            millwright: Some(millwright),
        })
    }
}

impl Setup {
    /// The arguments after `tehas`.
    pub fn args(&self) -> Vec<String> {
        let i = &self.instance;
        let mut args: Vec<String> = [
            "setup",
            "--repo",
            &i.repo,
            "--labelers",
            &i.labellers.join(" "),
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
    /// The factory's tokens: its `~/.config/tehas/env`. They go to the
    /// machine on standard input, never through a file here.
    pub env: &'a Secret,
    /// The private key of the factory's GitHub App, when it names one. It
    /// goes as the tokens do.
    pub app_key: Option<&'a Secret>,
    /// What the install does with the adapter upstream: on its path the
    /// pushed `instance.env` carries the four lines, the factory reaches
    /// GitHub through the gateway, the App key an earlier setup installed
    /// is removed with the push, and the client's files are pushed.
    pub upstream: UpstreamClient<'a>,
    /// Switch the factory's MCP server on: it is in `[workshop]`, and its
    /// tokens carry the switch and the key.
    pub mcp: bool,
}

/// What an install does with the adapter upstream's client certificate and
/// key on the machine (#2634).
#[derive(Clone, Copy, Debug)]
pub enum UpstreamClient<'a> {
    /// The vendored kit's words do not open the upstream: nothing of it is
    /// touched.
    Closed,
    /// The words open it and the factory's release does not take it: the
    /// client files a factory on the path held are removed, as the App key
    /// is on the path ([`client_removal`]). On the checkout route its root
    /// step is first given the direct option, only when the machine's own
    /// `bootstrap.sh` advertises the upstream options in root's usage
    /// ([`bootstrap_direct_probe`]), so the unit it renders names no
    /// upstream instead of keeping the one the installed unit carries; a
    /// link, a longer file, a missing file and any failed read give the
    /// plain call, and a question that cannot run runs the direct step
    /// first: on a part E tree it renders the unit with no upstream and
    /// the plain step runs after it and changes nothing; on a tree
    /// before part E its `bootstrap.sh` exits 64, the command stops
    /// there, the kept client files are put back, and the plain step
    /// does not run. The removal follows the steps.
    Off,
    /// The factory is on the path: its upstream, whose client key goes to the
    /// machine on standard input, and the file of the run that holds its
    /// client certificate, both put there as root's.
    On {
        upstream: &'a Upstream,
        cert: &'a Path,
    },
}

impl UpstreamClient<'_> {
    /// Whether the factory is on the upstream path.
    fn on(&self) -> bool {
        matches!(self, UpstreamClient::On { .. })
    }

    /// Whether the client's files on the machine are touched at all, so
    /// kept aside first and put back on a failure.
    fn touched(&self) -> bool {
        !matches!(self, UpstreamClient::Closed)
    }
}

/// Where an upgrade from a checkout stages the new checkout and keeps the
/// old one: beside `~/tehas`, not in it, as `install.sh` owns what is in it.
pub fn staging(user: &str) -> String {
    format!("/home/{user}/{STAGING}")
}

/// The name of [`staging`] in the home of the factory's user.
pub(crate) const STAGING: &str = "tehas-upgrade";

/// The step that moves the old checkout into [`staging`].
const ASIDE: &str = "set the old checkout aside";

/// `e`, and where it is [`ASIDE`]'s, what gives the checkout back to the user
/// `m` runs as: an older release that was cut half way left it root's.
fn aside_failed(m: &Machine<'_>, e: String) -> String {
    if !e.starts_with(ASIDE) {
        return e;
    }
    let (at, user, name) = (m.platform(), m.user, m.name);
    format!(
        "{e}. Where an older release was cut half way, {at} is still root's: \
         sudo incus exec {name} -- chown -R {user}:{user} {at} gives it back to {user}, \
         then run the same command again"
    )
}

/// The names a factory's app key has in `~/.config/tehas`: the one of 2.1,
/// which every release reads and industry writes, and the one of 2.2, which
/// that line and later read first.
pub(crate) const APP_KEYS: [&str; 2] = ["github-app.pem", "adapter-app.pem"];

/// How the name of a copy of the key begins that `tehas setup` makes beside
/// it from 2.3 on, while it puts the key in place.
const KEY_COPY: &str = ".tehas-key.";

/// The whole names a key of the app can have in `~/.config/tehas`: each of
/// [`APP_KEYS`], the copy given to setup, the copy `tehas setup` makes before
/// 2.3, and what a killed put of industry's leaves of the first two.
fn app_key_names() -> Vec<String> {
    let forms = |n: &str| {
        [
            n.to_owned(),
            format!("{n}.setup"),
            format!("{n}.new"),
            format!(".{n}.new"),
            format!(".{n}.setup.new"),
        ]
    };
    APP_KEYS.into_iter().flat_map(forms).collect()
}

/// How many files whose names begin with [`KEY_COPY`] are named of a folder:
/// the factory's user picks how many there are.
const COPIES_NAMED: usize = 3;

/// The keys of the adapter's app that [`app_keys_there`] finds.
pub struct AppKeys {
    /// Those in `~/.config/tehas`, by their paths as a person may be shown
    /// them: what [`app_key_removal`] takes away.
    pub there: Vec<String>,
    /// Whether [`app_key_on_machine`] is among them, and no link.
    pub given: bool,
    /// Those in [`kept_on_machine`], which no create takes away.
    pub kept: Vec<String>,
    /// Whether the previous files are partly out of that folder, or not all in
    /// place: a putting back was cut, and the key there may be the only one.
    pub half_back: bool,
}

/// The keys of the adapter's app in the `~/.config/tehas` of machine `m` and in
/// [`kept_on_machine`]. The factory's user lists the folders, so no file is
/// opened and no link is followed.
pub fn app_keys_there<R: Runner>(runner: &R, m: &Machine<'_>, ids: Ids) -> Result<AppKeys, String> {
    let config = format!("{}/.config/tehas/", m.home());
    let what = "list the factory's files";
    let find = ["find", &config, "-mindepth", "1", "-maxdepth", "3"];
    // A name may hold the end of a line, and never the byte between them.
    let find = [&find[..], &["-printf", "%y%P\\0"]].concat();
    let out = ask_as_user(runner, m, ids, &m.home(), what, &find)?;
    let out = String::from_utf8_lossy(&out);
    // The type of each file, a letter, and its path in the folder.
    let files: Vec<(&str, &str)> = out
        .split('\0')
        .filter_map(|f| f.split_at_checked(1))
        .collect();
    let names = app_key_names();
    let keys_in = |dir: &str| {
        let under = files.iter().filter_map(|(_, p)| p.strip_prefix(dir));
        let (copies, named): (Vec<&str>, Vec<&str>) = under
            .filter(|n| n.starts_with(KEY_COPY) || names.iter().any(|k| k == n))
            .filter(|n| !n.contains('/'))
            .partition(|n| n.starts_with(KEY_COPY));
        let shown = named.iter().chain(copies.iter().take(COPIES_NAMED));
        // A person is shown it, and the factory's user names the files.
        let mut keys: Vec<String> = shown.map(|n| word(&format!("{config}{dir}{n}"))).collect();
        if let more @ 1.. = copies.len().saturating_sub(COPIES_NAMED) {
            keys.push(format!("{more} more at {config}{dir}{KEY_COPY}*"));
        }
        keys
    };
    let is_there = |path: &str| files.iter().any(|(_, p)| *p == path);
    let kept = kept_on_machine(m.user);
    let kept = format!("{}/", kept.strip_prefix(&config).unwrap_or(&kept));
    // The putting back takes them out of the folder in this order, the keys
    // last, after it has removed what is in their place. A create that stops
    // at the folder has made an empty instance directory by then.
    let half_back = ["instance/instance.env", "env", "instance-dir"]
        .iter()
        .any(|n| !is_there(n) || !is_there(&format!("{kept}{n}")));
    Ok(AppKeys {
        there: keys_in(""),
        given: files.contains(&("f", APP_KEYS[0])),
        kept: keys_in(&kept),
        half_back,
    })
}

/// Where industry puts a factory's app key on the machine, the one name that
/// every release of tehas reads (tehas `docs/specs/2026-10-24-github-app.md`,
/// "Settings").
pub fn app_key_on_machine(user: &str) -> String {
    format!("/home/{user}/.config/tehas/{}", APP_KEYS[0])
}

/// Where industry puts the app key for `tehas setup`, which checks it and
/// installs it in place; removed once setup has run.
pub fn app_key_for_setup(user: &str) -> String {
    format!("{}.setup", app_key_on_machine(user))
}

/// What a put of the app key that was killed can leave beside each of its two
/// places.
fn app_key_parts(user: &str) -> [String; 2] {
    let [key, _] = APP_KEYS;
    [part(user, key), part(user, &format!("{key}.setup"))]
}

/// What a killed put of `~/.config/tehas/<name>` can leave beside it.
fn part(user: &str, name: &str) -> String {
    format!("/home/{user}/.config/tehas/.{name}.new")
}

/// The step that goes with every push that writes the adapter upstream's
/// pair, the one place it is made: it removes, as the factory's user, the
/// App key under each name it can have ([`app_key_names`], [`KEY_COPY`]),
/// since a factory given the pair reaches GitHub through the gateway and its
/// files carry no key. A link goes itself, and what it names stays. A key
/// that the factory's own `instance.env` names elsewhere is not industry's.
fn app_key_removal(m: &Machine<'_>, ids: Ids) -> Result<Step, String> {
    let what = "remove the key of the adapter's app: the factory reaches the code host through the \
                gateway";
    keys_gone(m, ids, what, app_key_names())
}

/// The names a copy of the key can have, without the two that are read.
fn app_key_copies() -> Vec<String> {
    let mut names = app_key_names();
    names.retain(|n| !APP_KEYS.contains(&n.as_str()));
    names
}

/// The step that removes `names` and every [`KEY_COPY`] from the factory's
/// `~/.config/tehas`, as its user.
fn keys_gone(m: &Machine<'_>, ids: Ids, what: &str, names: Vec<String>) -> Result<Step, String> {
    let config = format!("{}/.config/tehas", m.home());
    let copies = format!("{config}/{KEY_COPY}");
    let mut rm = vec!["sh", "-c", KEYS_GONE_SH, "keys", &copies];
    let names: Vec<String> = names.iter().map(|n| format!("{config}/{n}")).collect();
    rm.extend(names.iter().map(String::as_str));
    as_user(m, ids, &m.home(), what, &rm).map(Step::alone)
}

/// Removes the files after `$1`, and each whose path begins with `$1`.
pub const KEYS_GONE_SH: &str = "at=$1; shift; exec rm -f -- \"$@\" \"$at\"*";

/// The directory the instance goes to on the machine.
pub fn instance_on_machine(user: &str) -> String {
    format!("/home/{user}/.config/tehas/instance")
}

/// One command as the factory's user, whose answer the command needs: what
/// it printed when it exits 0, or why not in the words of `what`.
pub fn ask_as_user<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    cwd: &str,
    what: &str,
    cmd: &[&str],
) -> Result<Vec<u8>, String> {
    let run = m
        .user_run(ids, cwd, cmd)
        .map_err(|e| format!("{what}: {e}"))?;
    m.ask_in(runner, what, &run)
}

/// One command as the factory's user in its home, however it ended, or why the
/// machine could not run it: a question that takes longer than most, ended
/// at `within`. What it prints is kept, which a run with its output on the
/// terminal does not do, and read to `cap` bytes: the factory's user decides
/// how much it prints.
pub(crate) fn ask_as_user_within<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    cmd: &[&str],
    within: Duration,
    cap: usize,
) -> Result<Ran, String> {
    let run = Run {
        keep: Keep::UpTo(cap),
        ..ended_at(m.user_run(ids, &m.home(), cmd)?, within)
    };
    m.exec(runner, &run)
}

/// `tehas <args>` as a command for [`as_user`], the arguments built by
/// factory-api.
pub fn tehas_cmd(args: &[String]) -> Vec<&str> {
    std::iter::once("tehas")
        .chain(args.iter().map(String::as_str))
        .collect()
}

/// A command as the factory's user, in `cwd`, its output on the terminal:
/// as a question of [`ask_as_user`] does, with the same reach of the
/// user's systemd manager and the same PATH.
pub fn as_user(
    m: &Machine<'_>,
    ids: Ids,
    cwd: &str,
    what: &str,
    cmd: &[&str],
) -> Result<Step, String> {
    let run = m
        .user_run(ids, cwd, cmd)
        .map_err(|e| format!("{what}: {e}"))?;
    Ok(Step::machine(
        what,
        m.name,
        MachineAct::Exec(streamed(run, STEP_BOUND)),
    ))
}

/// The command line of a question as the factory's user, for adopt's
/// `tehas state check`: through the machine port Incus's own refusal is a
/// fault, and that reading changes adopt's words, so it stays here until
/// IND-G1 slice 13. The adapter writes it.
pub fn as_user_line(
    m: &Machine<'_>,
    ids: Ids,
    cwd: &str,
    cmd: &[&str],
    project: Option<&str>,
) -> Result<HostLine, String> {
    let run = m.user_run(ids, cwd, cmd)?;
    let p = crate::incus::argv::Project::new(project.map(str::to_owned));
    let line = crate::incus::argv::exec(&p, m.name, &run)
        .ok_or("a limit in the machine is at least one second")?;
    Ok(HostLine {
        program: line.program(),
        args: line.args().to_vec(),
    })
}

/// A shell line on the host that pipes the output of `feed`, a host command
/// quoted by its caller, into `cmd` as the factory's user in `cwd`, and fails
/// when either side does: adopt's move of the state. The adapter writes it.
pub fn as_user_fed(
    m: &Machine<'_>,
    ids: Ids,
    cwd: &str,
    feed: &str,
    cmd: &[&str],
    project: Option<&str>,
) -> Result<HostLine, String> {
    let run = m.user_run(ids, cwd, cmd)?;
    let feed = HostCommand::shell(feed).map_err(|e| e.to_string())?;
    let p = crate::incus::argv::Project::new(project.map(str::to_owned));
    let line = crate::incus::argv::run_fed(&p, &feed, m.name, &run)
        .ok_or("a limit in the machine is at least one second")?;
    Ok(HostLine {
        program: line.program(),
        args: line.args().to_vec(),
    })
}

/// The install in parts, for what a failure puts back.
pub struct Parts {
    /// tehas's checkout and the directories: before any file of the
    /// factory's is replaced.
    pub prepare: Vec<Step>,
    /// The instance and the tokens pushed. A failure here puts the
    /// factory's previous files back.
    pub apply: Vec<Step>,
    /// The tehas command that takes the pushed files, split out of the
    /// apply part so the create's own plugins part can run after the
    /// instance stands and before the command: `tehas setup` from a
    /// release, empty otherwise (tehas-app/tehas-industry#2803). A
    /// failure here puts the factory's previous files back too.
    pub setup: Vec<Step>,
    /// After tehas has taken the files.
    pub finish: Vec<Step>,
}

/// Put tehas, the instance and the tokens in place, then run tehas's own
/// commands: for a checkout `bootstrap.sh` and `install.sh`, as root and
/// then as the factory's user; for a release `tehas setup` as the user, the
/// release itself having been installed by [`release_steps`]. The recorded
/// sequence is the parts in their order; [`apply`] runs them the same way,
/// with the create's plugins call between the pushes and the setup.
pub fn install_steps(m: &Machine<'_>, ids: Ids, src: &Sources<'_>) -> Result<Vec<Step>, String> {
    let p = install_parts(m, ids, src)?;
    Ok([p.prepare, p.apply, p.setup, p.finish].concat())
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

/// The pushes of the instance files tehas reads: the files the image is
/// built on. `install` pushes them inside its own steps; an upgrade from a
/// release pushes them before `tehas update`, so the new release builds its
/// image on what the factory's files say now and not on what they said
/// before. A name outside [`settings::instance_files`] pushes nothing: it would be an
/// absolute path or a `../` on the destination of an `incus file push`.
pub fn instance_push_steps(m: &Machine<'_>, push: &InstancePush<'_>) -> Result<Vec<Step>, String> {
    let instance = instance_on_machine(m.user);
    push.files
        .iter()
        .filter(|f| settings::instance_files().any(|n| n == f.as_str()))
        .map(|f| {
            let from = match (f.as_str(), push.models) {
                ("instance.env", _) => push.instance_env.to_path_buf(),
                (settings::MODELS, Some(models)) => models.to_path_buf(),
                _ => push.dir.join(f),
            };
            push_private(m, &format!("push {f}"), &from, &format!("{instance}/{f}"))
        })
        .collect()
}

/// The files an upgrade from a release pushes before `tehas update`, chosen
/// where the install chooses them ([`settings::view::files`]): the same set, minus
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
    /// The pushed `instance.env` carries the adapter upstream's pair, so
    /// the pushes remove the App key with it ([`app_key_removal`]).
    upstream: bool,
    /// The tokens: like the App key, in no file of the host's scratch.
    tokens: Secret,
    /// The App key the pushes give to a factory leaving the adapter
    /// upstream's path, when this run owes one ([`upgrade_files`]). It is
    /// in no file of the host's scratch.
    app_key: Option<Secret>,
}

/// What the push before `tehas update` hands to the machine beyond the
/// shared files: the four lines with the fifth beside them, or the App
/// key. A factory gets the four lines or its key back, never both.
pub enum MachineTake<'a> {
    /// The four lines the machine carries now, byte for byte, pushed
    /// exactly as they were, with the login of the fifth line when the
    /// road's gate named one before the bump.
    FourLines {
        lines: &'a [String; 4],
        bot_login: Option<&'a str>,
    },
    /// The key of the App its settings name, for the factory whose pushed
    /// copy names no upstream while the release it runs took the adapter
    /// upstream's path: its `tehas update` reads that copy and wants the
    /// key, so the push gives it where the install gives it
    /// ([`app_key_on_machine`]).
    AppKey(&'a str),
}

/// The app a copy of `instance.env` that [`upgrade_files`] pushes names,
/// and under which name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ActingApp {
    /// The app the factory acts as.
    pub id: u64,
    /// Whether every tehas release that reads the copy reads the app under
    /// the 2.2 name ([`settings::view::Pushed::adapter_app_id`]).
    pub adapter_app_id: bool,
}

impl ActingApp {
    /// App `id` in the copy pushed before `tehas update` moves a factory
    /// from release `from`, when one is known, to `to`: both read it, so it
    /// takes the 2.2 name only when both do ([`takes_adapter_app_id`]). The
    /// way back to 2.1 keeps the 2.1 name, and the install after the update
    /// writes the name of the tag it moved to.
    pub fn for_move(id: u64, from: Option<&str>, to: &str) -> ActingApp {
        ActingApp {
            id,
            adapter_app_id: from.is_some_and(takes_adapter_app_id) && takes_adapter_app_id(to),
        }
    }
}

/// What the upgrade pushes, in the same steps the install uses (see
/// [`instance_push_steps`]). An `instance.env` industry cannot read stops
/// the upgrade here, as it does before `create` touches a machine.
/// `machine` names what the machine is given beyond the shared files
/// ([`MachineTake`]): the four lines with the fifth login, or the App
/// key, never both; `None` when the run owes neither.
pub fn upgrade_files(
    f: &settings::Factory,
    app: ActingApp,
    millwright: Option<&str>,
    tokens: &str,
    models: &[(String, String)],
    plugins: &[(String, String)],
    machine: Option<MachineTake<'_>>,
) -> Result<UpgradeFiles, String> {
    let (upstream, bot_login, app_key) = match machine {
        Some(MachineTake::FourLines { lines, bot_login }) => (Some(lines), bot_login, None),
        Some(MachineTake::AppKey(pem)) => (None, None, Some(pem)),
        None => (None, None, None),
    };
    let size = &f.limits;
    let repo_env = f.dir.join("instance.env");
    let text =
        std::fs::read_to_string(&repo_env).map_err(|e| format!("{}: {e}", repo_env.display()))?;
    let sized = settings::view::instance_env(
        &text,
        &settings::view::Pushed {
            models,
            app_id: app.id,
            adapter_app_id: app.adapter_app_id,
            millwright,
            concurrency: size.concurrency,
            slice_containers: f.cycles,
            plugins,
            // The push before `tehas update` reaches the release the
            // factory runs before the move: the caller gives the lines only
            // when that release takes them, since an older one loads the
            // upstream's settings first and stops on them (tehas-factory's
            // operator spec, revision 14), and then the lines the machine
            // carries now ([`upstream_on_machine`]), which its units agree
            // with (decision 1312). The fifth line is the answer the
            // upgrade's road gate gave before the bump; the four with no
            // login push the block exactly as it was.
            upstream,
            bot_login,
        },
    )
    .map_err(|e| format!("{}: {e}", repo_env.display()))?;
    let work = Scratch::new(&f.name).map_err(|e| format!("a scratch directory: {e}"))?;
    let env_file = work.0.join("instance.env");
    std::fs::write(&env_file, &sized).map_err(|e| format!("{}: {e}", env_file.display()))?;
    // The copy goes to the factory before `tehas update`, which builds its
    // image on it and sources it as shell, so this is the only check it gets
    // before the machine reads it: the install's own comes after. The size
    // sets the variable, so the factory's file must not, and the file that
    // would be pushed must set it exactly once, to the size's value
    // (AGENTS.md rule 2).
    if settings::env_value(&text, MAX_CYCLES).is_some() {
        return Err(format!(
            "{}: {MAX_CYCLES} is set by the factory's size in industry.toml; take it out",
            repo_env.display(),
        ));
    }
    let on_disk =
        std::fs::read_to_string(&env_file).map_err(|e| format!("{}: {e}", env_file.display()))?;
    let got: Vec<(String, String)> = settings::env_assignments(&on_disk)
        .into_iter()
        .filter(|(n, _)| n == MAX_CYCLES)
        .collect();
    let want = [(MAX_CYCLES.to_owned(), size.concurrency.to_string())];
    if got != want {
        return Err(format!(
            "{}: industry appends one line, {MAX_CYCLES}={}, and the copy it would push holds {got:?}",
            repo_env.display(),
            size.concurrency,
        ));
    }
    Ok(UpgradeFiles {
        work,
        dir: f.dir.clone(),
        files: settings::view::files(f, false),
        upstream: upstream.is_some(),
        tokens: Secret::new(tokens),
        app_key: app_key.map(Secret::new),
    })
}

impl UpgradeFiles {
    /// Run the pushes, as the install's are: the copy with the size's
    /// concurrency for `instance.env`, the factory's own copy of the rest,
    /// then the tokens to `~/.config/tehas/env`, each mode 0600 and owned by
    /// the factory's user, the App key for a factory leaving the adapter
    /// upstream's path ([`app_key_on_machine`]), and with that pair the App
    /// key's removal ([`app_key_removal`]). The steps are made and run
    /// here, while this holds the scratch files they read from.
    pub fn run<R: Runner>(
        &self,
        runner: &R,
        m: &Machine<'_>,
        ids: Ids,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        let mut steps = self.push_steps(m, ids)?;
        if !steps.is_empty() {
            let first = steps.remove(0).after_setup()?;
            steps.insert(0, first);
        }
        run_steps(runner, &steps, say)
    }

    /// The pushes themselves, for a test that names each step. A caller that
    /// runs them runs them with [`run_steps`] while holding `self`: steps
    /// outliving `self` name a file that is gone, so production goes through
    /// [`UpgradeFiles::run`], which keeps them in one statement.
    pub fn push_steps(&self, m: &Machine<'_>, ids: Ids) -> Result<Vec<Step>, String> {
        let instance = InstancePush {
            dir: &self.dir,
            files: &self.files,
            instance_env: &self.work.0.join("instance.env"),
            models: None,
        };
        let mut steps = instance_push_steps(m, &instance)?;
        steps.push(put_private(
            m,
            "push the tokens",
            &self.tokens,
            &format!("{}/.config/tehas/env", m.home()),
        )?);
        if let Some(key) = &self.app_key {
            // The same key pushed twice does no harm, and the copy this
            // push writes names no upstream, so `tehas update` reads the
            // machine on the App key path and wants it there.
            steps.push(put_private(
                m,
                "push the app's key",
                key,
                &app_key_on_machine(m.user),
            )?);
        }
        if self.upstream {
            // Nothing is kept aside here: the four lines go only to a
            // release that takes them, so a failed `tehas update` after
            // this leaves the factory on a release that runs on the
            // upstream alone.
            steps.push(app_key_removal(m, ids)?);
        }
        Ok(steps)
    }
}

/// The step of an install that starts the factory's enabled timers and
/// paths. An upgrade's install leaves it out: the upgrade runs it once its
/// drain is cleared ([`start_timers`]).
pub(crate) const START_UNITS: &str = "start the enabled timers and paths";

/// The factory's dispatch timer, which runs its polls: the poll writes the
/// health file `tehas status` prints, and the loop takes a factory whose
/// status is stale for down.
pub(crate) const DISPATCH_TIMER: &str = "tehas-dispatch.timer";

/// The step of an upgrade that starts the dispatch timer when it is not
/// active after the timers and paths started.
pub(crate) const START_DISPATCH: &str = "start the dispatch timer where it is not active";

/// [`START_UNITS`] as a step, as the factory's user.
fn start_units_step(m: &Machine<'_>, ids: Ids) -> Result<Step, String> {
    as_user(
        m,
        ids,
        &m.home(),
        START_UNITS,
        &[
            "bash",
            "-c",
            "systemctl --user list-unit-files --state=enabled --plain --no-legend \
             'tehas-*.timer' 'tehas-*.path' \
             | cut -d' ' -f1 | xargs -r systemctl --user start",
        ],
    )
}

/// What the end of an upgrade starts once its drain is cleared, so the
/// first poll after it finds no drain (tehas-app/tehas-industry#3197):
/// the enabled timers and paths, as an install starts them, and then the
/// dispatch timer where it is not active, through the factory's own
/// `systemctl --user`. A release's own steps can leave the dispatch timer
/// stopped, and with it no poll runs.
pub(crate) fn start_timers(m: &Machine<'_>, ids: Ids) -> Result<Vec<Step>, String> {
    let home = m.home();
    let active = m.user_run(
        ids,
        &home,
        &argv_owners::systemd_user_argv("is-active", &["--quiet"], &[DISPATCH_TIMER]),
    )?;
    Ok(vec![
        start_units_step(m, ids)?,
        as_user(
            m,
            ids,
            &home,
            START_DISPATCH,
            &argv_owners::systemd_user_argv("start", &[], &[DISPATCH_TIMER]),
        )?
        .unless_in(m.name, active),
    ])
}

/// [`install_steps`], in its [`Parts`].
pub fn install_parts(m: &Machine<'_>, ids: Ids, src: &Sources<'_>) -> Result<Parts, String> {
    let home = m.home();
    let platform = m.platform();
    let current = m.current();
    let config = format!("{home}/.config/tehas");
    let instance = instance_on_machine(m.user);
    let root = |what: &str, cmd: &[&str]| root_step(m, what, cmd);
    let user = |cwd: &str, what: &str, cmd: &[&str]| as_user(m, ids, cwd, what, cmd);

    let mut steps = Vec::new();
    if let From::Checkout {
        platform: from,
        replace,
    } = &src.from
    {
        let push_checkout = |what: &str, to: &str| {
            push_step(
                m,
                what,
                from,
                &format!("{to}/"),
                Some(own(m, what)?),
                None,
                true,
            )
        };
        let staging = staging(m.user);
        steps.push(
            user(
                &home,
                "make ~/tehas",
                &["install", "-d", "--", &format!("{home}/tehas")],
            )?
            .after_setup()?,
        );
        if *replace {
            steps.extend([
                root("clear the staging directory", &clear_cmd(&home, STAGING))?,
                user(
                    &home,
                    "make the staging directory",
                    &["install", "-d", "--", &staging],
                )?,
                push_checkout("push the new platform checkout", &staging)?,
                user(
                    &home,
                    ASIDE,
                    &["mv", "-T", &platform, &format!("{staging}/old")],
                )?,
                user(
                    &home,
                    "put the new checkout in place",
                    &["mv", "-T", &format!("{staging}/platform"), &platform],
                )?,
            ]);
        } else {
            let there = root_ask("test", &["-d", &format!("{platform}/.git")])?;
            steps.push(
                push_checkout("push the platform checkout", &format!("{home}/tehas"))?
                    .unless_in(m.name, there),
            );
        }
    }
    steps.push(
        user(
            &home,
            "make ~/.config/tehas",
            &[
                "install",
                "-d",
                "-m",
                "700",
                "--",
                &format!("{home}/.config"),
                &config,
                &instance,
            ],
        )?
        .alone(),
    );
    if src.upstream.touched() && !client_first(src) {
        steps.extend(client_dir_steps(m)?);
    }
    let prepare = std::mem::take(&mut steps);
    // The tehas command that takes the pushed files, run by [`apply`]
    // after the create's plugins part and before the finish part
    // (tehas-app/tehas-industry#2803).
    let mut setup_part = Vec::new();
    let mut finish = Vec::new();
    // Starts what `adopt` stopped, as tehas's operating.md does after a
    // restore: every enabled timer and path. A unit
    // that runs is left alone. The MCP unit is not in the list: it is
    // started below, with its key. An upgrade leaves it out and runs it
    // after its undrain ([`start_timers`]).
    let start_units = start_units_step(m, ids)?;
    // The cleaner makes the state store's daily backup (tehas `store
    // upkeep`), and install.sh installs its timer without enabling it, as
    // tehas setup does. Enabled here, the start below runs it.
    let enable_cleaner = user(
        &home,
        "enable the cleaner's timer",
        &argv_owners::systemd_user_argv("enable", &[], &[CLEAN_TIMER]),
    )?;
    // tehas never starts the router, and it is what serves the previews
    // (tehas host/docs/edge.md). Their timer says it is wanted.
    // A router that runs is left alone unless its address changed.
    let start_router = user(
        &home,
        "start the edge router where it is wanted",
        &[
            "bash",
            "-c",
            &format!(
                "systemctl --user is-enabled -q tehas-preview.timer || exit 0; \
                 . {home}/tehas/env.sh && \
                 docker compose -f {home}/tehas/edge/router.compose.yaml up -d"
            ),
        ],
    )?;
    // install.sh records a follow-up for each file it copies that calls for
    // one, and only `tehas update` runs them: `install.sh --check` exits 1
    // while one is owed, so they run before it. With none owed the command
    // changes nothing, as after an upgrade's `tehas update --to`
    // (tehas-app/tehas-industry#2872). It is the installed command, which a
    // release and a checkout both have. env.sh is read first, as the step
    // that makes the labels signs `gh` in through it.
    let follow_ups = user(
        &home,
        FOLLOW_UPS,
        &[
            "bash",
            "-c",
            &crate::incus::factory::installed_tehas_script(
                &home,
                &factory_api::factory::update_pending_args().join(" "),
            ),
        ],
    )?
    .within(INSTALL_BOUND)?
    .last_line()
    .exit_means(75, FOLLOW_UPS_AGAIN)
    .exit_means(78, FOLLOW_UPS_REFUSED);
    let instance = InstancePush {
        dir: src.instance,
        files: src.instance_files,
        instance_env: src.instance_env,
        models: src.models,
    };
    steps.extend(instance_push_steps(m, &instance)?);
    steps.extend([
        push_private(
            m,
            "point tehas at the instance",
            src.instance_dir,
            &format!("{config}/instance-dir"),
        )?,
        put_private(m, "push the tokens", src.env, &format!("{config}/env"))?,
    ]);
    if let Some(key) = src.app_key {
        // From a release, tehas setup installs the key; from a checkout
        // nothing does, so it goes where tehas reads it.
        let to = match &src.from {
            From::Release { .. } => app_key_for_setup(m.user),
            From::Checkout { .. } => app_key_on_machine(m.user),
        };
        steps.push(put_private(m, "push the app's key", key, &to)?);
    }
    if !client_first(src) {
        steps.extend(client_push_steps(m, src.upstream)?);
    }
    if let UpstreamClient::Off = src.upstream {
        // From a release the files go here, before any step that can run
        // a unit. From a checkout they go after its `bootstrap.sh root`,
        // so no unit loads a file that is gone while it still names it.
        if !matches!(src.from, From::Checkout { .. }) {
            steps.push(client_removal(m)?);
        }
    }
    if src.upstream.on() {
        // The keep steps copied the key aside first, so a failure before
        // tehas has taken the new files puts it back, and a success drops
        // the copy with the rest.
        steps.push(app_key_removal(m, ids)?);
    }
    match &src.from {
        From::Checkout { .. } => {
            let user = |what: &str, cmd: &[&str]| user(&platform, what, cmd);
            // On the upstream's path the units are given it by bootstrap,
            // with the values the pushed instance.env names. Off it the
            // machine's own tree decides, at run time: the direct step
            // runs only when the machine's `bootstrap.sh` advertises the
            // upstream options in root's usage, which part E reads as no
            // upstream on the unit; the plain step runs when it does not.
            // Kept as it is, the plain root step would keep the upstream
            // the installed unit carries, and the run would stop once the
            // client files are gone (tehas-app/tehas-factory#4677, part
            // E). A tree whose bootstrap knows none of them refuses any
            // option with 64 and keeps the plain call
            // ([`bootstrap_direct_probe`]), as does every release of its
            // own rule ([`takes_upstream`]). The two steps are the same
            // root step of each shape. A tree question that cannot run
            // answers nothing, so its step runs: the direct one first.
            // On a part E tree it renders the unit with no upstream, and
            // the plain step runs after it and changes nothing. On a
            // tree before part E its `bootstrap.sh` exits 64, the command
            // stops there, the kept client files are put back, and the
            // plain step does not run.
            let root = |args: Vec<&str>| -> Result<Step, String> {
                let bootstrap = Run {
                    cwd: Some(GuestPath::new(&platform).map_err(|e| e.to_string())?),
                    ..root_ask("./bootstrap.sh", &args)?
                };
                Ok(Step::machine(
                    "bootstrap.sh root",
                    m.name,
                    MachineAct::Exec(streamed(bootstrap, BOOTSTRAP_BOUND)),
                ))
            };
            match src.upstream {
                UpstreamClient::On { upstream, .. } => {
                    let mut root_args = vec!["root", m.user];
                    root_args.extend(upstream.options());
                    steps.push(root(root_args)?);
                }
                UpstreamClient::Off => {
                    let mut direct = vec!["root", m.user];
                    direct.extend(["--upstream", "direct"]);
                    steps.push(
                        root(direct)?.unless_in(m.name, bootstrap_direct_probe(&platform, true)?),
                    );
                    steps.push(
                        root(vec!["root", m.user])?
                            .unless_in(m.name, bootstrap_direct_probe(&platform, false)?),
                    );
                }
                UpstreamClient::Closed => {
                    // The word closed: the plain call, exactly as before,
                    // with no question to the tree.
                    steps.push(root(vec!["root", m.user])?);
                }
            }
            if let UpstreamClient::Off = src.upstream {
                // The rendered unit names no upstream, so the files a
                // factory that left the path held can go now: the kept
                // copies put them back when anything before fails.
                steps.push(client_removal(m)?);
            }
            steps.extend([
                user("bootstrap.sh user", &["./bootstrap.sh", "user"])?.within(BOOTSTRAP_BOUND)?,
                user("bootstrap.sh check", &["./bootstrap.sh", "check"])?
                    .within(BOOTSTRAP_BOUND)?,
                user("install.sh", &["./install.sh"])?
                    .within(INSTALL_BOUND)?
                    .last_line(),
            ]);
            finish.push(enable_cleaner.clone());
            finish.push(start_units.clone());
            finish.push(start_router.clone());
            finish.push(follow_ups.clone());
            finish.push(
                user("install.sh --check", &["./install.sh", "--check"])?.within(INSTALL_BOUND)?,
            );
        }
        From::Release { setup } => {
            // tehas is not on the user's PATH before its first install, so
            // the command is named by its path in the release.
            let tehas = format!("{current}/bin/tehas");
            let mut cmd = vec![tehas.as_str()];
            let args = setup.args();
            cmd.extend(args.iter().map(String::as_str));
            let mut setup = user(&home, "tehas setup", &cmd)?
                .within(SETUP_BOUND)?
                .last_line();
            if let Act::Machine {
                act: MachineAct::Exec(run),
                ..
            } = &mut setup.act
            {
                run.setup = Some(OfSetup::Is);
            }
            setup_part.push(setup);
            if src.app_key.is_some() {
                finish.push(
                    user(
                        &home,
                        "remove the app key setup was given",
                        &["rm", "-f", "--", &app_key_for_setup(m.user)],
                    )?
                    .alone(),
                );
            }
            finish.push(enable_cleaner);
            finish.push(start_units);
            finish.push(start_router);
            let check = ["./install.sh", "--check"];
            // tehas setup on a machine that has a tehas, and tehas update,
            // leave the tools at the pins of the tree before: a release that
            // moves host/versions.env names `./bootstrap.sh user` as its
            // adopter action, and the check fails on Dependencies until it
            // runs. It runs only when the check does not pass, so a machine
            // at its pins is not rebuilt.
            let passes = m.user_run(ids, &current, &check)?;
            let level = user(&current, LEVEL_TOOLS, &["./bootstrap.sh", "user"])?
                .within(BOOTSTRAP_BOUND)?;
            finish.push(level.unless_in(m.name, passes));
            // After the tools: a follow-up can build the sandbox image.
            finish.push(follow_ups);
            finish.push(user(&current, "install.sh --check", &check)?.within(INSTALL_BOUND)?);
        }
    }
    if src.mcp {
        // tehas installs the unit and never switches it on (tehas
        // host/docs/mcp-server.md, "Switching it on"). A restart, not
        // enable --now, so a run again starts it with the key it was given.
        let unit = "tehas-mcp.service";
        finish.extend([
            user(
                &home,
                "switch the MCP server on",
                &argv_owners::systemd_user_argv("enable", &[], &[unit]),
            )?,
            user(
                &home,
                "start the MCP server with the key",
                &argv_owners::systemd_user_argv("restart", &[], &[unit]),
            )?,
        ]);
    } else {
        // A factory taken out of [workshop] has an env with no
        // keys, but its server keeps the ones it started with until it is
        // restarted, and then stays stopped. One the factory's own env
        // switches on starts again on that env. Nothing that is off starts.
        finish.push(user(
            &home,
            "restart a running MCP server on the new env",
            &["sh", "-c", RESTART_MCP_SH],
        )?);
    }
    Ok(Parts {
        prepare,
        apply: steps,
        setup: setup_part,
        finish,
    })
}

/// The step of a release's install that brings the tools level with the
/// pins of the tree it installed, when `install.sh --check` does not pass.
pub const LEVEL_TOOLS: &str = "bring the tools level with the release (bootstrap.sh user)";

/// The step of an install that runs what tehas's installer left owed.
pub const FOLLOW_UPS: &str = "run the follow-ups of the install (tehas update --pending)";

/// What [`FOLLOW_UPS`] ending 75 means: tehas asks to be run again, as
/// when no adapter host answers it yet. A factory before tehas 2.2.1 ends
/// 75 for a mint its adapter host refused too, with the same last line, the
/// one a step keeps: only the lines above it tell the two apart
/// (tehas-app/tehas-factory#5725).
pub const FOLLOW_UPS_AGAIN: &str = "75 is the factory's word to run it again, as when no adapter \
     host answers it yet: run the command again once one does. A factory before tehas 2.2.1 \
     ends with the same line for a mint its adapter host refused, and the line does not tell \
     which: when it ends so again, run tehas update --pending as the factory's user and read \
     the lines above the last";

/// What [`FOLLOW_UPS`] ending 78 means: tehas refused, as for a mint its
/// adapter host refused, and running it again changes nothing until that
/// is fixed. Its last line points to the refusal above it, which a step
/// does not keep (tehas-app/tehas-factory#5725).
pub const FOLLOW_UPS_REFUSED: &str = "78 is the factory's refusal, such as a mint its adapter \
     host refused: run tehas update --pending as the factory's user, fix what the lines above \
     the last name, then run the command again; run again as it is, it ends the same way";

/// `try-restart` alone fails on a tehas with no such unit.
const RESTART_MCP_SH: &str = "systemctl --user is-active --quiet tehas-mcp.service || exit 0; \
                              exec systemctl --user try-restart tehas-mcp.service";
/// What of `~/.config/tehas` a create replaces: the instance, the tokens,
/// the line naming the instance and the app's key under both its names, each
/// as tehas reads it. The key `tehas setup` is given is removed too, but never
/// kept: it is only ever this run's.
pub const REPLACED: [&str; 5] = ["instance", "env", "instance-dir", APP_KEYS[0], APP_KEYS[1]];

/// Where a create keeps the factory's previous files until tehas has taken
/// the new ones.
pub fn kept_on_machine(user: &str) -> String {
    format!("/home/{user}/.config/tehas/industry-kept")
}

/// Why a run stops at a copy of the previous files that an earlier one left at
/// `kept`, and what a person does with it: the files belong in `place`.
fn still_kept(m: &Machine<'_>, kept: &str, place: &str) -> String {
    format!(
        "{kept} on {} holds previous files that a create or an upgrade kept and did not take away. \
         Where that run said to put them back, put them back in {place}; where it said nothing, as \
         one that was killed, compare them with the files in place first. Then remove {kept}, and \
         run the same command again",
        m.name
    )
}

/// Err where the factory on `m` cannot be given a new key now, asked before
/// anything is changed: a run before left its files, or what is there is no
/// plain key file or token folder.
pub(crate) fn takes_a_new_key<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
) -> Result<(), String> {
    app_key::look_at_the_folder(runner, m, ids)?;
    previous(runner, m, ids)?;
    let own = kept_on_machine(m.user);
    let left = ["-c", LEFT_SH, "left", &own, CLIENT_KEPT];
    match m.ask_root(runner, "sh", &left)?.ended {
        Ended::Exit(0) => {}
        Ended::Exit(12) => return Err(still_kept(m, CLIENT_KEPT, CLIENT_DIRS)),
        _ => return Err("whether an earlier run left previous files is not known".to_owned()),
    }
    app_key::look(runner, m, ids)
}

/// Which of [`REPLACED`] the machine has now, listed as the factory's user
/// once `~/.config/tehas` is there. An instance directory counts only with a
/// file in it: an empty one is the one this run made. A copy left by a create
/// that did not finish stops the run: it may hold the files that worked, and
/// only a person can tell.
pub fn previous<R: Runner>(runner: &R, m: &Machine<'_>, ids: Ids) -> Result<Vec<String>, String> {
    let config = format!("{}/.config/tehas", m.home());
    let kept = kept_on_machine(m.user);
    let what = "list the factory's files";
    let list = m
        .user_run(
            ids,
            &m.home(),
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
        )
        .map_err(|e| format!("{what}: {e}"))?;
    let out = m.ask_in(runner, what, &list)?;
    let text = String::from_utf8_lossy(&out);
    let found: Vec<&str> = text.lines().collect();
    let left = "industry-kept";
    if found
        .iter()
        .any(|l| *l == left || l.starts_with(&format!("{left}/")))
    {
        return Err(still_kept(m, &kept, &config));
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
pub fn keep_steps(m: &Machine<'_>, ids: Ids, kept: &[String]) -> Result<Vec<Step>, String> {
    if kept.is_empty() {
        return Ok(Vec::new());
    }
    let config = format!("{}/.config/tehas", m.home());
    let dir = kept_on_machine(m.user);
    let mut cp = vec!["cp".to_owned(), "-a".to_owned(), "--".to_owned()];
    cp.extend(kept.iter().map(|k| format!("{config}/{k}")));
    cp.push(format!("{dir}/"));
    let cp: Vec<&str> = cp.iter().map(String::as_str).collect();
    let home = m.home();
    Ok(vec![
        as_user(
            m,
            ids,
            &home,
            "make the place for the previous files",
            &["mkdir", "-m", "700", "--", &dir],
        )?
        .alone(),
        as_user(m, ids, &home, "keep the previous files", &cp)?.alone(),
    ])
}

/// Moves each name after `$2` from the folder `$1` to `$2`. One that is in `$2`
/// alone is there already, and one in neither fails the run, which moves the
/// rest first: run again, it ends as it did once.
pub const MOVE_BACK_SH: &str = "from=$1 to=$2 gone=; shift 2; for n do \
    if [ -e \"$from/$n\" ] || [ -L \"$from/$n\" ]; then \
    mv -fT -- \"$from/$n\" \"$to/$n\" || gone=\"$gone $n (not moved)\"; \
    elif [ ! -e \"$to/$n\" ] && [ ! -L \"$to/$n\" ]; then \
    gone=\"$gone $n (in neither place)\"; fi; done; \
    [ -z \"$gone\" ] || { echo \"not back in $to:$gone\" >&2; exit 1; }";

/// Removes the empty folder `$1`, or finds it gone.
pub const EMPTY_GONE_SH: &str = "{ [ ! -e \"$1\" ] && [ ! -L \"$1\" ]; } || exec rmdir -- \"$1\"";

/// `step`, made to put files back: one at a time, within [`PUT_BACK_BOUND`],
/// its failure quoting the last line it said.
fn putting_back(step: Step) -> Result<Step, String> {
    Ok(step.within(PUT_BACK_BOUND)?.last_line().alone())
}

/// Remove what this run pushed and put `kept` back, as the factory's user.
/// With nothing kept, the first create's files are removed and nothing is
/// put back. Each step may run twice ([`finish_steps`]).
pub fn restore_steps(m: &Machine<'_>, ids: Ids, kept: &[String]) -> Result<Vec<Step>, String> {
    let config = format!("{}/.config/tehas", m.home());
    let dir = kept_on_machine(m.user);
    let home = m.home();
    let mut rm = vec!["rm".to_owned(), "-rf".to_owned(), "--".to_owned()];
    rm.extend(REPLACED.iter().map(|k| format!("{config}/{k}")));
    rm.push(app_key_for_setup(m.user));
    rm.extend(app_key_parts(m.user));
    rm.push(part(m.user, APP_KEYS[1]));
    rm.extend(["env", "instance-dir"].map(|name| part(m.user, name)));
    let rm: Vec<&str> = rm.iter().map(String::as_str).collect();
    let mut steps = vec![as_user(
        m,
        ids,
        &home,
        "remove the files this run pushed",
        &rm,
    )?];
    if !kept.is_empty() {
        let mut mv = vec!["sh", "-c", MOVE_BACK_SH, "back", &dir, &config];
        mv.extend(kept.iter().map(String::as_str));
        steps.extend([
            as_user(m, ids, &home, "put the previous files back", &mv)?,
            as_user(
                m,
                ids,
                &home,
                "remove the empty place they were kept",
                &["sh", "-c", EMPTY_GONE_SH, "empty", &dir],
            )?,
        ]);
    }
    steps.into_iter().map(putting_back).collect()
}

/// Whether the instance home, `~/.config/tehas`, is on the machine, asked
/// before the create makes it. `test` says 1 when it is not there; any other
/// end stops the create before the machine is changed: a rollback that
/// guessed could remove a home that was there before.
pub fn home_there<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<bool, String> {
    let config = format!("{}/.config/tehas", m.home());
    let what = "ask whether ~/.config/tehas is there";
    let ran = m
        .exec(runner, &root_ask("test", &["-e", &config])?)
        .map_err(|e| format!("{what}: {e}"))?;
    match ran.ended {
        Ended::Exit(0) => Ok(true),
        Ended::Exit(1) => Ok(false),
        _ => Err(format!("{what}: {}", ran.failure())),
    }
}

/// Remove the instance home this run made, as the factory's user, after
/// the files it pushed. Nothing when it was there before the run: then it
/// is the factory's, and only what the run pushed into it goes. Everything
/// in a home the run made is the run's, so all of it goes.
pub fn home_removal_steps(m: &Machine<'_>, ids: Ids, made: bool) -> Result<Vec<Step>, String> {
    if !made {
        return Ok(Vec::new());
    }
    let config = format!("{}/.config/tehas", m.home());
    Ok(vec![putting_back(as_user(
        m,
        ids,
        &m.home(),
        "remove ~/.config/tehas, which this run made",
        &["rm", "-rf", "--", &config],
    )?)?])
}

/// Check with a listing of `~/.config`, as the factory's user, that the
/// instance home the run made is gone: a removal that said it was done
/// and left it is a failure, said as one.
pub fn home_gone<R: Runner>(runner: &R, m: &Machine<'_>, ids: Ids) -> Result<(), String> {
    let home = m.home();
    let parent = format!("{home}/.config");
    let what = "list ~/.config after the removal";
    let list = m
        .user_run(
            ids,
            &home,
            &[
                "find",
                &parent,
                "-mindepth",
                "1",
                "-maxdepth",
                "1",
                "-printf",
                "%P\n",
            ],
        )
        .map_err(|e| format!("{what}: {e}"))?;
    let out = m.ask_in(runner, what, &list)?;
    if String::from_utf8_lossy(&out).lines().any(|l| l == "tehas") {
        return Err(format!(
            "{parent}/tehas on {} is still there after its removal",
            m.name
        ));
    }
    Ok(())
}

/// Remove the copies once tehas has taken the new files, or when keeping
/// them failed before anything was pushed.
pub fn forget_steps(m: &Machine<'_>, ids: Ids, kept: &[String]) -> Result<Vec<Step>, String> {
    if kept.is_empty() {
        return Ok(Vec::new());
    }
    let dir = kept_on_machine(m.user);
    Ok(vec![
        as_user(
            m,
            ids,
            &m.home(),
            "remove the copies of the previous files",
            &["rm", "-rf", "--", &dir],
        )?
        .alone(),
    ])
}

/// Where a create keeps the adapter upstream's previous client files, as
/// root, until tehas has taken the new ones: beside root's directory for
/// them, never in the factory's home.
const CLIENT_KEPT: &str = "/etc/tehas/upstream-kept";

/// The directory the client directories of [`client_dir`] are in.
const CLIENT_DIRS: &str = "/etc/tehas/upstream";

/// The parents of [`client_dir`], each left root's and written by root
/// alone.
const CLIENT_PARENTS: [&str; 2] = ["/etc/tehas", CLIENT_DIRS];

/// Make each parent named in its arguments that is not there, root's and
/// 0755, and stop at one that is there and is not a directory of root's
/// that only root can write. A link is not a directory here. What industry
/// did not make keeps its owner and mode: a person decides what to do with
/// it.
const PARENTS_SH: &str = "for d in \"$@\"; do \
    if [ ! -e \"$d\" ] && [ ! -L \"$d\" ]; then \
    install -d -m 755 -o root -g root -- \"$d\" || exit 1; fi; \
    [ -n \"$(find \"$d\" -maxdepth 0 -type d -user 0 ! -perm /022)\" ] || \
    { echo \"$d is not a directory of root's that only root can write\" >&2; exit 1; }; \
    done";

/// Ends with 11 where `$1`, the copy of the factory's previous files, is still
/// there, and with 12 where `$2`, that of its client's, is. It only looks.
pub const LEFT_SH: &str = "if [ -e \"$1\" ] || [ -L \"$1\" ]; then exit 11; fi; \
    if [ -e \"$2\" ] || [ -L \"$2\" ]; then exit 12; fi";

/// The root steps that make the client's directory, root's alone, in
/// parents of root's that only root can write. The second only looks, and stops
/// where an earlier run left a copy of previous files, of the factory's or of
/// the client's: that may be all there is of them, and a person says what of it
/// is wanted, before this run keeps, pushes or takes away anything of the
/// client's.
fn client_dir_steps(m: &Machine<'_>) -> Result<Vec<Step>, String> {
    let mut parents = vec!["sh", "-c", PARENTS_SH, "sh"];
    parents.extend(CLIENT_PARENTS);
    let own = kept_on_machine(m.user);
    let config = format!("{}/.config/tehas", m.home());
    Ok(vec![
        root_step(
            m,
            "check the parents of the adapter upstream's client directory are root's",
            &parents,
        )?
        .after_setup()?,
        root_step(
            m,
            "look for previous files that an earlier run kept",
            &["sh", "-c", LEFT_SH, "left", &own, CLIENT_KEPT],
        )?
        .exit_means(11, &still_kept(m, &own, &config))
        .exit_means(12, &still_kept(m, CLIENT_KEPT, CLIENT_DIRS)),
        root_step(
            m,
            "make the adapter upstream's client directory, root's alone",
            &[
                "install",
                "-d",
                "-m",
                "700",
                "-o",
                "root",
                "-g",
                "root",
                &client_dir(m.user),
            ],
        )?
        .alone(),
    ])
}

/// The pushes of the client's files on the upstream's path, none off it.
/// Root's, outside the factory's home: only the units' credentials read
/// them. The certificate is public; the key is root's alone.
fn client_push_steps(m: &Machine<'_>, c: UpstreamClient<'_>) -> Result<Vec<Step>, String> {
    let UpstreamClient::On { upstream, cert } = c else {
        return Ok(Vec::new());
    };
    // The certificate's push needs no lock: root's locked steps on this folder
    // come right before it in every run, so one left at work has ended by then,
    // and a push that fails is followed by the removal of the whole folder and
    // the return of the kept one.
    Ok(vec![
        push_root(
            m,
            "push the adapter upstream's client certificate",
            cert,
            &client_cert_on_machine(m.user),
            0o644,
        )?,
        put_secret(
            m,
            "push the adapter upstream's client key",
            &upstream.key,
            &client_key_on_machine(m.user),
            Owner::Root,
        )?,
    ])
}

/// Whether the client's files go on before the rest of the install: from a
/// release on the upstream's path, whose installer refuses a credential
/// file that is not there (tehas-app/tehas-factory#4677, part E). From a
/// checkout they go with the instance, before `bootstrap.sh root`.
fn client_first(src: &Sources<'_>) -> bool {
    matches!(src.from, From::Release { .. }) && src.upstream.on()
}

/// Put the client's files on the machine before the release's installer
/// runs: the directory, a copy of the previous files, then the new ones.
/// A failure puts the previous ones back, as [`apply`] does.
fn client_before_installer<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    c: UpstreamClient<'_>,
    upgrade: bool,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    run_steps(runner, &client_dir_steps(m)?, say)?;
    let keep = client_keep_steps(m, c)?;
    let forget = client_forget_steps(m, c)?;
    let push = client_push_steps(m, c)?;
    if let Err(e) = run_steps(runner, &keep, say) {
        // Nothing is pushed yet: the files in place are the previous ones.
        return Err(match finish_steps(runner, &forget, say) {
            Ok(()) => e,
            Err(f) => {
                let left = Leaves {
                    still: f.may_go_on(),
                    partial: &[CLIENT_KEPT],
                    ..Leaves::default()
                };
                let next = what_next(runner, m, upgrade, left);
                let name = m.name;
                format!("{e}; {f}: copies may be left in {CLIENT_KEPT} on {name}{next}")
            }
        });
    }
    run_steps(runner, &push, say).map_err(|e| client_put_back(runner, m, c, upgrade, e, say))
}

/// After failure `e` of a run that pushed the client's files first, put
/// the previous ones back, or remove the new ones when there were none,
/// and say so.
fn client_put_back<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    c: UpstreamClient<'_>,
    upgrade: bool,
    e: String,
    say: &mut impl FnMut(&str),
) -> String {
    let back = client_restore_steps(m, c)
        .map_err(Failed::from)
        .and_then(|r| finish_steps(runner, &r, say));
    let left = Leaves {
        still: back.as_ref().is_err_and(Failed::may_go_on),
        whole: if back.is_ok() { &[] } else { &[CLIENT_KEPT] },
        ..Leaves::default()
    };
    let next = what_next(runner, m, upgrade, left);
    format!("{e}; {}{next}", client_told(m, &back))
}

/// What is said of the client's files once they were put `back`.
fn client_told(m: &Machine<'_>, back: &Result<(), Failed>) -> String {
    match back {
        Ok(()) => "the client's files are as they were before the run".to_owned(),
        Err(r) => format!(
            "putting the client's files back failed too ({r}): what is not back is in {CLIENT_KEPT} on {}",
            m.name
        ),
    }
}

/// What begins the last sentence of a failure, which names the one command that
/// comes next. It is looked for in [`outside_quotes`] alone: words of a machine
/// stand in quotes, and never name the next step.
const NEXT: &str = ". Next: ";

/// What begins it where something in the machine must end first.
pub(crate) const WAIT_FIRST: &str = ". Next: wait until ";

/// What is said when a step ended by its time.
pub(crate) const STILL: &str = "; a step may still be at work in the machine";

/// `e` with `more` said before its last sentence ([`NEXT`]), or at its end where
/// it has none.
pub(crate) fn before_next(e: &str, more: &str) -> String {
    let at = outside_quotes(e).rfind(NEXT);
    let (e, next) = e.split_at(at.unwrap_or(e.len()));
    format!("{e}{more}{next}")
}

/// `e`, which ended a create or an upgrade. Where a step may still be at work in
/// the machine, or the time after an interrupt is over and nothing more was
/// done, a person first sees that step end, and only then goes on: with what `e`
/// names next, or with `again`.
pub(crate) fn told_end<R: Runner>(runner: &R, name: &str, e: String, again: &str) -> String {
    let e = if outside_quotes(&e).contains(STILL) {
        e
    } else if runner.left().is_some_and(|left| left.is_zero()) {
        before_next(&e, STILL)
    } else {
        return e;
    };
    let see = at_work_in(runner.project(), name);
    let (e, next) = match outside_quotes(&e).rfind(NEXT) {
        Some(at) => (e[..at].to_owned(), &e[at + NEXT.len()..]),
        None => (
            format!("{e}; what was done till then stays as it is"),
            again,
        ),
    };
    format!(
        "{e}{WAIT_FIRST}`{see}` prints nothing, as each line of it is a step at work, then run {next}"
    )
}

/// The command that makes the factory again, in the project this one names.
fn create_again<R: Runner>(runner: &R, name: &str) -> String {
    let project = runner.project();
    let project = project.map_or(String::new(), |p| format!(" --project {p}"));
    format!("sudo industry factory create {name}{project}")
}

/// How a run left the machine when files were to be put back or their copies
/// taken away.
#[derive(Clone, Copy, Default)]
struct Leaves<'a> {
    /// A step may still be at work.
    still: bool,
    /// `tehas setup` was begun, which starts timers of its own accord.
    setup: bool,
    /// The places that may still hold previous files.
    whole: &'a [&'a str],
    /// The places of copies that were not made or not taken away to their end:
    /// the files in place are the ones to keep.
    partial: &'a [&'a str],
}

/// The end of what is said when files were to be put back: whether a step may
/// still be at work, what this run did to the timers, and the one command that
/// comes next. An upgrade says itself how its timers are, and which command
/// goes on once nothing is left.
fn what_next<R: Runner>(runner: &R, m: &Machine<'_>, upgrade: bool, left: Leaves<'_>) -> String {
    let (name, project) = (m.name, runner.project());
    let still = if left.still { STILL } else { "" };
    let (verb, timers) = if upgrade {
        ("upgrade", String::new())
    } else if left.setup {
        let look = units_in(project, name, m.user);
        let began = format!("; `tehas setup` may have started its timers: `{look}` shows them");
        ("create", began)
    } else {
        ("create", "; this run started no timers".to_owned())
    };
    let said = format!("{still}{timers}");
    let places = [left.partial, left.whole].concat();
    if places.is_empty() {
        return if upgrade {
            said
        } else {
            format!("{said}{NEXT}{}", create_again(runner, name))
        };
    }
    let look = look_in(project, name, &places);
    let partial = left.partial.join(" and ");
    let mut acts = Vec::new();
    if !partial.is_empty() {
        acts.push(format!(
            "remove {partial}, as the files in place are the good ones and the copies may be partial"
        ));
    }
    match (partial.is_empty(), left.whole) {
        (_, []) => {}
        (true, _) => acts.push("put it back or remove it, remove the place".to_owned()),
        (false, whole) => acts.push(format!(
            "put back what {} holds or remove it, remove that place",
            whole.join(" and ")
        )),
    }
    format!(
        "{said}{NEXT}{look}, which shows what is kept there: {}, and run the {verb} again",
        acts.join("; ")
    )
}

/// Copy the client's directory aside as root, before anything is pushed,
/// when the install touches it ([`UpstreamClient::touched`]). No copy of an
/// earlier run is there, as [`client_dir_steps`] stops at one. The directory
/// is there already, made in those steps too.
fn client_keep_steps(m: &Machine<'_>, c: UpstreamClient<'_>) -> Result<Vec<Step>, String> {
    if !c.touched() {
        return Ok(Vec::new());
    }
    Ok(vec![
        root_step(
            m,
            "make the place for the client's previous files",
            &["mkdir", "-m", "700", "--", CLIENT_KEPT],
        )?
        .alone(),
        root_step(
            m,
            "keep the client's previous files",
            &[
                "cp",
                "-a",
                "--",
                &client_dir(m.user),
                &format!("{CLIENT_KEPT}/"),
            ],
        )?
        .alone(),
    ])
}

/// Remove the client files this run pushed and put the kept ones back, as
/// root. Each step may run twice, as those of [`restore_steps`].
fn client_restore_steps(m: &Machine<'_>, c: UpstreamClient<'_>) -> Result<Vec<Step>, String> {
    if !c.touched() {
        return Ok(Vec::new());
    }
    [
        root_step(
            m,
            "remove the client files this run pushed",
            &["rm", "-rf", "--", &client_dir(m.user)],
        )?,
        root_step(
            m,
            "put the client's previous files back",
            &[
                "sh",
                "-c",
                MOVE_BACK_SH,
                "back",
                CLIENT_KEPT,
                CLIENT_DIRS,
                m.user,
            ],
        )?,
        root_step(
            m,
            "remove the empty place they were kept",
            &["sh", "-c", EMPTY_GONE_SH, "empty", CLIENT_KEPT],
        )?,
    ]
    .into_iter()
    .map(putting_back)
    .collect()
}

/// Remove the copy of the client's files once tehas has taken the new
/// ones.
fn client_forget_steps(m: &Machine<'_>, c: UpstreamClient<'_>) -> Result<Vec<Step>, String> {
    if !c.touched() {
        return Ok(Vec::new());
    }
    Ok(vec![
        root_step(
            m,
            "remove the copy of the client's previous files",
            &["rm", "-rf", "--", CLIENT_KEPT],
        )?
        .alone(),
    ])
}

/// The create's own plugins call, given to [`apply`] to run once the
/// instance files are on the machine and before the setup is asked: the
/// adapter host and the operator must stand when `tehas setup` mints its
/// token through them (tehas-app/tehas-industry#2803). `ran` records that
/// the call ended well, so the create's rollback words name exactly what
/// stands.
#[derive(Clone, Copy)]
struct PluginsRun<'a> {
    dir: &'a Path,
    tag: &'a str,
    p: Plugins<'a>,
    repo: Option<&'a str>,
    rendered: &'a std::cell::Cell<bool>,
    ran: &'a std::cell::Cell<bool>,
}

/// Run the install, keeping the factory's previous files until tehas has
/// taken the new ones, and putting them back when it does not: tehas reads
/// the instance on every command, so a refused one left in place stops the
/// factory. The adapter upstream's client files, root's, are kept and put
/// back with them.
fn apply<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    src: &Sources<'_>,
    plugins: Option<PluginsRun<'_>>,
    how: How<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let units = how.units;
    // The client's files went on first ([`client_first`]): a failure
    // before the rest is kept puts them back.
    let first = client_first(src);
    let plan = match plan_apply(runner, m, ids, src, how, say) {
        Ok(plan) => plan,
        Err(e) if first => {
            return Err(client_put_back(runner, m, src.upstream, !units, e, say));
        }
        Err(e) => return Err(e),
    };
    let ApplyPlan {
        parts,
        keep,
        unkeep,
        restore,
        forget,
    } = plan;
    let setup = std::cell::Cell::new(false);
    let put_back =
        |e: String, say: &mut _| put_back(runner, m, &restore, (!units, setup.get()), e, say);
    if let Err(e) = run_steps(runner, &keep, say) {
        // Nothing of the rest is pushed yet: the files in place are the
        // previous ones.
        let left = finish_steps(runner, &unkeep, say).err();
        let kept = restore.places();
        let e = match &left {
            Some(f) => format!(
                "{e}; {f}: copies may be left in {} on {}",
                kept.join(" and "),
                m.name
            ),
            None => e,
        };
        return Err(match left {
            // Nothing more is begun. The client's files that went on first are
            // the new ones, and their copy is whole.
            Some(f) if f.by_time() || !first => {
                let (partial, whole) = if first {
                    kept.split_at(kept.len() - 1)
                } else {
                    (&kept[..], &[][..])
                };
                let left = Leaves {
                    still: f.may_go_on(),
                    whole,
                    partial,
                    ..Leaves::default()
                };
                format!("{e}{}", what_next(runner, m, !units, left))
            }
            _ if first => client_put_back(runner, m, src.upstream, !units, e, say),
            _ => e,
        });
    }
    if let Err(e) = run_steps(runner, &parts.apply, say) {
        return Err(put_back(e, say));
    }
    // The create's plugins part stands here: the pushes above have made
    // the instance directory and put its pointer where the release's
    // bootstrap looks it up, and the setup has not been asked yet. Run
    // before the instance exists, the bootstrap finds no instance and
    // ends green having installed nothing, and the setup is left without
    // the adapter host it mints its token through
    // (tehas-app/tehas-industry#2803).
    // The user manager is restarted after the part, which makes the
    // instance's group and puts the user in it (#2682): the installer
    // before it found no instance, and the setup starts the dispatcher
    // under that manager.
    if let Some(p) = &plugins {
        let stood = plugins_step(runner, m, p, say).and_then(|()| {
            p.ran.set(true);
            restart_user_manager(runner, m, say)
        });
        if let Err(e) = stood {
            return Err(put_back(e, say));
        }
    }
    // A step is said when it begins, and not when an interrupt came before it.
    let told = &mut |line: &str| {
        setup.set(true);
        say(line);
    };
    if let Err(e) = run_steps(runner, &parts.setup, told) {
        let e = put_back(e, say);
        let asks =
            how.replaces.is_none() && !runner.interrupted() && !outside_quotes(&e).contains(STILL);
        return Err(match src.app_key.filter(|_| asks) {
            Some(pem) => other_key(runner, m, ids, how.release, pem, e),
            None => e,
        });
    }
    if let Some(took) = how.replaces {
        took.set(true);
    }
    finish_steps(runner, &forget, say).map_err(|f| {
        let places = restore.places();
        let left = Leaves {
            still: f.may_go_on(),
            setup: setup.get(),
            partial: &places,
            ..Leaves::default()
        };
        let next = what_next(runner, m, !units, left);
        format!(
            "{f}: the new files are in place, and copies of the previous ones may be left in {} on {}{next}",
            places.join(" and "),
            m.name
        )
    })?;
    if how.replaces.is_some() {
        copies_gone(runner, m, ids, say)?;
    }
    // Before the timers start: a slice behind the size gives each cycle
    // less memory than its gate needs.
    say("check tehas.slice against the size");
    check_slice(runner, m)?;
    let finish: Vec<Step> = parts
        .finish
        .into_iter()
        .filter(|s| units || s.what != START_UNITS)
        .collect();
    run_steps(runner, &finish, say)
}

/// Take away the copies of the key before that an earlier setup or a killed put
/// left beside the two files, once `tehas setup` has taken the new key. The key
/// is replaced whether they go or not, so one that stays is said and no more.
fn copies_gone<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let what = "remove the copies of the key before";
    let step = keys_gone(m, ids, what, app_key_copies())?;
    if let Err(e) = run_steps(runner, &[step], say) {
        say(&format!(
            "{e}; the new key is in place, and a copy of the key before may be left in \
             {}/.config/tehas on {}, as {KEY_COPY}*, {}: remove what is there of them",
            m.home(),
            m.name,
            app_key_copies().join(", ")
        ));
    }
    Ok(())
}

/// What puts the files back that a run of [`apply`] pushed.
struct Restore {
    /// The factory's own files, as its user.
    own: Vec<Step>,
    /// Those of them that are kept, of [`REPLACED`], and where.
    kept: Vec<String>,
    kept_in: String,
    /// The instance home was not there before the run: its rollback
    /// removes it too, and checks that it is gone.
    made: Option<Ids>,
    /// The adapter upstream's client files, as root.
    client: Vec<Step>,
    /// What drops the tokens made with a new key, once the one before is back.
    tokens: Vec<Step>,
}

/// How a run of [`apply`] goes about it.
#[derive(Clone, Copy)]
struct How<'a> {
    /// Whether the finish starts the timers and paths: an upgrade's does
    /// not, as it starts them once its drain is cleared ([`start_timers`]).
    units: bool,
    /// The release that reads the files.
    release: &'a str,
    /// Some where a person asked for the host's key in its place: set once
    /// `tehas setup` has taken it, and from then on it stays.
    replaces: Option<&'a std::cell::Cell<bool>>,
}

/// `e`, the end of a create whose setup failed with the previous files back,
/// with the way out where the factory's key is not `pem`, the host's: setup
/// replaces none, and the same create would end the same way.
fn other_key<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    release: &str,
    pem: &Secret,
    e: String,
) -> String {
    let again = create_again(runner, m.name);
    let Some(said) = e.strip_suffix(&format!("{NEXT}{again}")) else {
        return e;
    };
    if app_key::beside(runner, m, ids, release, pem) != app_key::Beside::Other {
        return e;
    }
    format!(
        "{said}; its key file is not, byte for byte, the key this host holds for it, and a \
         create replaces it only when told to{NEXT}{again} {REPLACE_KEY}, with the factory drained (sudo \
         industry factory drain {})",
        m.name
    )
}

/// The flag of a create that puts the host's key in the place of the factory's.
pub const REPLACE_KEY: &str = "--replace-app-key";

impl Restore {
    /// The places on the machine that hold copies of the previous files.
    fn places(&self) -> Vec<&str> {
        let own = (!self.kept.is_empty()).then_some(self.kept_in.as_str());
        let client = (!self.client.is_empty()).then_some(CLIENT_KEPT);
        own.into_iter().chain(client).collect()
    }
}

/// The words of a failure of the pushed files, of the create's plugins
/// part or of the setup: the copies kept before the pushes go back in
/// place, or the removal of what was pushed is said, with the machine's
/// own words when the putting back fails too. An instance home the run
/// made is removed with the files, and a listing shows it gone. The factory's
/// files and the client's are put back each for itself, but after a run that
/// ended by its time nothing more is begun: the machine may not answer, or
/// still work on them.
fn put_back<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    restore: &Restore,
    (upgrade, setup): (bool, bool),
    e: String,
    say: &mut impl FnMut(&str),
) -> String {
    let Restore { kept, made, .. } = restore;
    let own = finish_steps(runner, &restore.own, say);
    let client = match &own {
        Err(f) if f.by_time() && !restore.client.is_empty() => Err(Failed {
            why: "not begun, as the run before it ended by its time".to_owned(),
            by: By::TooLate,
        }),
        _ => finish_steps(runner, &restore.client, say),
    };
    // Only once the key before is in place: a mint after it reads that one.
    let tokens = own
        .is_ok()
        .then(|| finish_steps(runner, &restore.tokens, say));
    let own = own.and_then(|()| match made {
        Some(ids) => once_more(runner, || Ok(home_gone(runner, m, *ids)?)),
        None => Ok(()),
    });
    let still = [Some(&own), Some(&client), tokens.as_ref()]
        .into_iter()
        .flatten()
        .any(|r| r.as_ref().is_err_and(Failed::may_go_on));
    let mut left = Vec::new();
    if own.is_err() && !kept.is_empty() {
        left.push(restore.kept_in.as_str());
    }
    if client.is_err() {
        left.push(CLIENT_KEPT);
    }
    let said = match (own, kept.is_empty()) {
        (Ok(()), true) if made.is_some() => format!(
            "{e}; nothing was there before, so the files pushed and ~/.config/tehas are removed"
        ),
        (Ok(()), false) => format!(
            "{e}; the previous files are back in place ({})",
            kept.join(", ")
        ),
        (Ok(()), true) => {
            format!("{e}; nothing was there before, so the files pushed are removed")
        }
        (Err(r), false) => format!(
            "{e}; putting the previous files back failed too ({r}): what is not back of {} is in {} on {}",
            kept.join(", "),
            restore.kept_in,
            m.name
        ),
        (Err(r), true) => format!("{e}; removing the files pushed failed too ({r})"),
    };
    let said = match tokens {
        _ if restore.tokens.is_empty() => said,
        Some(Ok(())) => format!("{said}; the tokens made since are dropped"),
        Some(Err(r)) => format!(
            "{said}; dropping the tokens made since failed ({r}): the factory may use one of them \
             until it ends, within the hour"
        ),
        None => format!(
            "{said}; the tokens made since were not dropped: the factory may use one of them until \
             it ends, within the hour"
        ),
    };
    let client = if restore.client.is_empty() {
        String::new()
    } else {
        format!("; {}", client_told(m, &client))
    };
    let left = Leaves {
        // Said once, also of the step that failed.
        still: still && !outside_quotes(&e).contains(STILL),
        setup,
        whole: &left,
        ..Leaves::default()
    };
    let next = what_next(runner, m, upgrade, left);
    format!("{said}{client}{next}")
}

/// The steps that put `pem` in the place of each key file among `kept`, the
/// previous files, and then drop every token made with the key before: `tehas
/// setup` finds its key in place and replaces nothing. The file that is read
/// first is written last, each renamed into place whole, so at any moment the
/// factory reads one whole key. With no key file there setup installs it.
fn key_steps(
    m: &Machine<'_>,
    ids: Ids,
    kept: &[String],
    pem: &Secret,
) -> Result<Vec<Step>, String> {
    let config = format!("{}/.config/tehas", m.home());
    let there = APP_KEYS.iter().filter(|n| kept.iter().any(|k| k == *n));
    let mut steps = there
        .map(|n| {
            let what = format!("put the new key of the adapter's app in {n}");
            put_private(m, &what, pem, &format!("{config}/{n}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let what = "drop the tokens made with the key before";
    steps.push(app_key::drop_tokens(m, ids, what)?);
    Ok(steps)
}

/// The steps of [`apply`], made and its prepare steps run before any file
/// is kept.
struct ApplyPlan {
    parts: Parts,
    keep: Vec<Step>,
    /// What drops the copies when keeping them fails.
    unkeep: Vec<Step>,
    restore: Restore,
    forget: Vec<Step>,
}

/// Make [`apply`]'s steps and run its prepare steps. The steps that put
/// the files back are made before any is pushed: a failure is put back by
/// steps that cannot fail to be made. The client's files pushed first were
/// kept then, and are put back and forgotten with the rest.
fn plan_apply<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    src: &Sources<'_>,
    how: How<'_>,
    say: &mut impl FnMut(&str),
) -> Result<ApplyPlan, String> {
    let mut parts = install_parts(m, ids, src)?;
    // Asked before the prepare steps make it (tehas-app/tehas-industry#2797).
    let made = !home_there(runner, m)?;
    run_steps(runner, &parts.prepare, say).map_err(|e| aside_failed(m, e))?;
    let kept = previous(runner, m, ids)?;
    let mut tokens = Vec::new();
    if let (Some(_), Some(pem)) = (how.replaces, src.app_key) {
        parts.apply.extend(key_steps(m, ids, &kept, pem)?);
        let what = "drop the tokens made since";
        tokens.push(putting_back(app_key::drop_tokens(m, ids, what)?)?);
    }
    let first = client_first(src);
    let own = [
        restore_steps(m, ids, &kept)?,
        home_removal_steps(m, ids, made)?,
    ];
    let client = client_restore_steps(m, src.upstream)?;
    let client_forget = client_forget_steps(m, src.upstream)?;
    let forget = [forget_steps(m, ids, &kept)?, client_forget.clone()].concat();
    let (keep, unkeep) = if first {
        (keep_steps(m, ids, &kept)?, forget_steps(m, ids, &kept)?)
    } else {
        (
            [
                keep_steps(m, ids, &kept)?,
                client_keep_steps(m, src.upstream)?,
            ]
            .concat(),
            forget.clone(),
        )
    };
    Ok(ApplyPlan {
        parts,
        keep,
        unkeep,
        restore: Restore {
            own: own.concat(),
            kept,
            kept_in: kept_on_machine(m.user),
            made: made.then_some(ids),
            client,
            tokens,
        },
        forget,
    })
}

/// What a step says when what it makes is there already.
pub fn already_done(what: &str) -> String {
    format!("{what}: already done")
}

/// Push `pem`, the decoded key of the adapter's app, to where a release
/// before the 2.2 line reads it alone ([`app_key_on_machine`], its 2.1
/// name), owned by the factory's user at mode 0600 as the install gives
/// it. The way back of a factory that left the adapter upstream's path
/// takes it after its `tehas update`, so whatever the update of the
/// release it left did with the file, the key stands there before that
/// run's install starts the units of the older release
/// (tehas-app/tehas-industry#3191). The key travels on standard input,
/// never in a file here, an argument, a log or an error. A push that fails
/// stops the caller with its words, and so does an empty `pem`: the run read
/// the factory as behind the gateway, which holds no key, and its settings
/// have left the gateway since.
pub fn put_app_key_back<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    pem: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if pem.is_empty() {
        return Err(format!(
            "{}: the older release reads its key from the machine, and this run holds no key of the adapter's app to put there: its settings left the gateway while it ran; commit the older tag in the factory's file, then run sudo industry factory upgrade {} again with --tag and that tag, as without it the newest release may be taken",
            m.name, m.name
        ));
    }
    let step = put_private(
        m,
        "push the app's key under the name the older release reads",
        &Secret::new(pem),
        &app_key_on_machine(m.user),
    )?;
    run_steps(runner, &[step], say)
}

/// Run `steps` in order. Stops at the first that fails and says which, and
/// before the next one once the command is interrupted.
pub fn run_steps<R: Runner>(
    runner: &R,
    steps: &[Step],
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    steps.iter().try_for_each(|step| {
        if runner.interrupted() {
            return Err(format!("interrupted before: {}", step.what));
        }
        each_step(runner, step, say).map_err(|f| match (f.by, &step.act) {
            (By::Another, _) => format!("{f}: wait for its end, then run the command again"),
            (By::Setup, Act::Machine { on, .. }) => {
                format!("{f}. {}", past_a_setup(runner.project(), on))
            }
            // A run that the machine should have ended by its own limit.
            (
                By::Time,
                Act::Machine {
                    act: MachineAct::Exec(run),
                    ..
                },
            ) if run.guest_limit.is_some() => {
                format!("{f}{STILL}")
            }
            _ => f.to_string(),
        })
    })
}

/// Why a step failed.
#[derive(Debug)]
pub(crate) struct Failed {
    why: String,
    by: By,
}

/// What ended a step that failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    /// Its answer, or a call that could not be made.
    Answer,
    /// Its time on the host: what it was to change may still be changing.
    Time,
    /// Its limit in the machine, which ended it there.
    Limit,
    /// A `tehas setup` at work in the machine, so it did nothing.
    Setup,
    /// Its time, while another step on the same files was at work.
    Another,
    /// It was not begun: too little time was left.
    TooLate,
}

impl Failed {
    /// Whether no other step on these files may begin after it.
    fn by_time(&self) -> bool {
        self.by != By::Answer
    }

    /// Whether a step may still be at work in the machine.
    fn may_go_on(&self) -> bool {
        matches!(self.by, By::Time | By::Another)
    }
}

impl std::convert::From<String> for Failed {
    fn from(why: String) -> Failed {
        Failed {
            why,
            by: By::Answer,
        }
    }
}

impl std::convert::From<Failed> for String {
    fn from(f: Failed) -> String {
        f.why
    }
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

/// Run `steps` in order, interrupted or not: they put back or take away what
/// a run left half done, so each may run twice. The interrupt ends the step it
/// meets, so that one is run once more, unless it ended by its time. After an
/// interrupt a step has what is left at the most ([`fitted`]), and one that the
/// machine could not end by itself in that time is not begun.
pub(crate) fn finish_steps<R: Runner>(
    runner: &R,
    steps: &[Step],
    say: &mut impl FnMut(&str),
) -> Result<(), Failed> {
    steps.iter().try_for_each(|step| {
        once_more(runner, || {
            each_step(runner, &*fitted(step, runner.left(), true)?, say)
        })
    })
}

/// [`finish_steps`] for steps that start units and change no file: they are
/// tried with whatever is left.
pub(crate) fn start_steps<R: Runner>(
    runner: &R,
    steps: &[Step],
    say: &mut impl FnMut(&str),
) -> Result<(), Failed> {
    steps.iter().try_for_each(|step| {
        once_more(runner, || {
            each_step(runner, &*fitted(step, runner.left(), false)?, say)
        })
    })
}

/// `run`, and once more when the interrupt met it and it failed with an
/// answer.
fn once_more<R: Runner>(
    runner: &R,
    mut run: impl FnMut() -> Result<(), Failed>,
) -> Result<(), Failed> {
    let before = runner.interrupted();
    match run() {
        Err(f) if !f.by_time() && !before && runner.interrupted() => run(),
        done => done,
    }
}

/// `step` as it is run with `left` of the time after an interrupt: a run on the
/// machine is bounded by its own bound, by [`PUT_BACK_BOUND`] and by what is
/// left, the smallest of them. One on `files` with no room for a limit in the
/// machine fails without being run: past its bound it would go on there with
/// nobody waiting.
fn fitted(step: &Step, left: Option<Duration>, files: bool) -> Result<Cow<'_, Step>, Failed> {
    let (
        Some(left),
        Act::Machine {
            act: MachineAct::Exec(run),
            ..
        },
    ) = (left, &step.act)
    else {
        return Ok(Cow::Borrowed(step));
    };
    let Bound::Within(own) = run.within;
    let bound = own.min(PUT_BACK_BOUND).min(left);
    if left.is_zero() || files && guest_limit(bound).is_none() {
        return Err(Failed {
            why: format!(
                "{}: not begun, with {} seconds left after the interrupt",
                step.what,
                left.as_secs()
            ),
            by: By::TooLate,
        });
    }
    let mut step = step.clone();
    if let Act::Machine {
        act: MachineAct::Exec(run),
        ..
    } = &mut step.act
    {
        *run = ended_at(run.clone(), bound);
    }
    Ok(Cow::Owned(step))
}

fn each_step<R: Runner>(runner: &R, step: &Step, say: &mut impl FnMut(&str)) -> Result<(), Failed> {
    if step.unless.as_ref().is_some_and(|p| holds(runner, p)) {
        say(&already_done(&step.what));
        return Ok(());
    }
    let line = match &step.act {
        Act::Host(line) => line,
        Act::Machine { on, act } => {
            // The port takes none of these: a secret given here would be
            // dropped, not sent, and a bound belongs to the `Run` the
            // act carries.
            if !step.env.is_empty()
                || step.stdin.is_some()
                || step.last_error
                || step.within.is_some()
            {
                return Err(format!(
                    "{}: a step on the machine takes no environment, input, last line or bound",
                    step.what
                )
                .into());
            }
            return on_machine(&runner.machines(), step, on, act, say);
        }
    };
    // A bound is not kept with an input: the step runs through `input`,
    // which this loop gives no bound, and the bound would go unheard.
    // Refused like the machine guard above: a caller that wants both
    // says which one it means.
    if step.within.is_some() && step.stdin.is_some() {
        return Err(format!(
            "{}: a step with a bound of its own takes no input",
            step.what
        )
        .into());
    }
    say(&step.what);
    let (program, args) = (line.program, &line.args);
    let out = match &step.stdin {
        Some(text) => runner
            .input(program, args, text.as_bytes())
            .map_err(|e| format!("{}: {e}", step.what))?,
        // A run that keeps its last line waits its own bound, or the
        // bound on a run: it is asked with one either way, so a runner
        // without a clock of its own still sees it.
        None if step.last_error => runner
            .run_last_error_within(program, args, &step.env, step.within.unwrap_or(STEP_BOUND))
            .map_err(|e| match step.within {
                Some(_) => bound_failure(&step.what, e),
                None => format!("{}: {e}", step.what),
            })?,
        None => match step.within {
            Some(bound) => runner
                .run_env_within(program, args, &step.env, bound)
                .map_err(|e| bound_failure(&step.what, e))?,
            None => runner
                .run_env(program, args, &step.env)
                .map_err(|e| format!("{}: {e}", step.what))?,
        },
    };
    if !out.ok() {
        return Err(step
            .failure_of(out.status, format!("{}: {}", step.what, out.failure()))
            .into());
    }
    Ok(())
}

/// How the failure of a step that carries a bound of its own is said. A
/// command cut off at its bound is a write whose end no one saw: it may
/// still be running, or its work may be done. The machine port carries the
/// same truth in `Sent::Maybe`; a host step says it in its line, so a
/// retry or a rollback after a bound starts from that reading. Any other
/// failure keeps its own words: a command that could not start did not run.
fn bound_failure(what: &str, e: io::Error) -> String {
    if e.kind() == io::ErrorKind::TimedOut {
        format!("{what}: {e}: it may still be running or done")
    } else {
        format!("{what}: {e}")
    }
}

/// Whether what `probe` asks holds.
fn holds<R: Runner>(runner: &R, probe: &Probe) -> bool {
    match probe {
        Probe::Host(line) => runner.ask(line.program, &line.args).is_ok_and(|o| o.ok()),
        Probe::Machine { on, run } => Target::of(on).is_ok_and(|t| {
            runner
                .machines()
                .exec(&t, run)
                .is_ok_and(|ran| ran.ended.ok())
        }),
        Probe::Nic { on, has } => Target::of(on).is_ok_and(|t| {
            runner
                .machines()
                .nic(&t)
                .is_ok_and(|nic| nic.is_some_and(|n| has.is_none_or(|w| n.covers(&w))))
        }),
    }
}

/// One change on a factory's machine, said as a step of its own is. A
/// launch and the device say what they did once the port has answered,
/// since the port asks first whether there is anything to do.
fn on_machine(
    port: &impl Machines,
    step: &Step,
    on: &str,
    act: &MachineAct,
    say: &mut impl FnMut(&str),
) -> Result<(), Failed> {
    let what = step.what.as_str();
    let failed = |f: Fault| Failed {
        why: format!("{what}: {f}"),
        by: match f {
            Fault::NoAnswer { .. } => By::Time,
            Fault::Refused(Refusal::Held, _) => By::Another,
            Fault::Refused(Refusal::Setup, _) => By::Setup,
            _ => By::Answer,
        },
    };
    let t = Target::of(on).map_err(|e| format!("{what}: {e}"))?;
    let done = already_done(what);
    match act {
        MachineAct::Launch(spec) => match port.launch(&t, spec) {
            Ok(()) => say(what),
            Err(Fault::Refused(Refusal::Exists, _)) => say(&done),
            Err(f) => {
                say(what);
                return Err(failed(f));
            }
        },
        MachineAct::Start => {
            say(what);
            port.start(&t).map_err(failed)?;
        }
        MachineAct::WaitBooted => {
            say(what);
            let booted = port
                .wait_booted(&t, BOOT_LIMIT, &mut |state| {
                    say(&format!("{what}: {state}"))
                })
                .map_err(failed)?;
            if booted == MachineBoot::Degraded {
                say(&format!("{what}: {on} is degraded, a unit failed"));
            }
        }
        MachineAct::Isolate => {
            match port.set_nic(&t, &ISOLATED) {
                Ok(OwnNic::Had) => say(&done),
                Ok(OwnNic::Made) => say(what),
                Err(f) => {
                    say(what);
                    return Err(failed(f));
                }
            }
            say(ISOLATE_SAID);
        }
        MachineAct::SetNic(nic) => {
            say(what);
            port.set_nic(&t, nic).map_err(failed)?;
        }
        MachineAct::PlugIn(nic) => {
            let has = port.nic(&t).map_err(&failed)?;
            if has.is_some_and(|n| n.covers(nic)) {
                return Ok(());
            }
            say(what);
            if port.state(&t) != Ok(Presence::Stopped) {
                port.stop_hard(&t).map_err(&failed)?;
            }
            port.plug_in(&t).map_err(&failed)?;
            port.set_nic(&t, nic).map_err(failed)?;
        }
        MachineAct::Show { from, at } => {
            let has = port.shown(&t).map_err(&failed)?;
            if has.is_some_and(|(f, a)| (&f, &a) == (from, at)) {
                say(&done);
            } else {
                say(what);
                port.show(&t, from, at).map_err(&failed)?;
            }
        }
        MachineAct::Exec(run) => {
            say(what);
            let ran = port.exec(&t, run).map_err(failed)?;
            if !ran.ended.ok() {
                let code = match ran.ended {
                    Ended::Exit(code) => Some(code),
                    _ => None,
                };
                return Err(Failed {
                    why: step.failure_of(code, format!("{what}: {}", ran.failure())),
                    by: match ran.ended {
                        Ended::GuestLimit => By::Limit,
                        _ => By::Answer,
                    },
                });
            }
        }
        MachineAct::Push { from, to, tree } => {
            say(what);
            port.push(&t, from, to, *tree).map_err(failed)?;
        }
        MachineAct::Put { to, body } => {
            say(what);
            port.put(&t, to, body).map_err(failed)?;
        }
        MachineAct::InstallProgram { from, name } => {
            say(what);
            port.install_program(&t, from, name).map_err(failed)?;
            say(&format!("put {} in place", name.as_str()));
        }
    }
    Ok(())
}

/// A machine of `cpus` and `memory_gib` as the port takes it.
fn size_of(cpus: u32, memory_gib: u32) -> Result<Size, String> {
    let cpus = u16::try_from(cpus).map_err(|_| format!("{cpus} CPUs is too many"))?;
    let mib = memory_gib
        .checked_mul(1024)
        .ok_or_else(|| format!("{memory_gib} GiB is too much"))?;
    Size::new(cpus, mib).map_err(|e| e.to_string())
}

/// Refused when the machine `name` is there and is an annex's container: a
/// create takes a machine that is there as the factory's own. A machine with
/// no mark is not refused, as no factory's has one.
fn not_an_annexs<R: Runner>(runner: &R, name: &str) -> Result<(), String> {
    let m = MachineName::new(name).map_err(|e| e.to_string())?;
    if !runner
        .machines()
        .exists(&Target::Factory(m.clone()))
        .map_err(|f| format!("read the state of {name}: {f}"))?
    {
        return Ok(());
    }
    let mark = runner
        .machines()
        .note(&m, Note::Annex)
        .map_err(|f| format!("{name}: whose machine it is: {f}"))?;
    match mark {
        None => Ok(()),
        Some(annex) => Err(format!(
            "{name}: the machine of that name is the container of annex {annex}, not a \
             factory's. Nothing on it was changed. Where the annex is gone for good, delete \
             its container with incus delete --force {name} and run this again"
        )),
    }
}

/// What a factory's machine is launched with.
fn factory_spec(image: &str, cpus: u32, memory_gib: u32) -> Result<MachineSpec, String> {
    Ok(MachineSpec {
        image: Image::new(image).map_err(|e| e.to_string())?,
        size: size_of(cpus, memory_gib)?,
        apparmor: None,
        nic: ISOLATED,
        kind: Kind::Factory,
    })
}

/// The user's ids on the machine.
pub fn ids<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<Ids, String> {
    let user = UserName::new(m.user).map_err(|e| e.to_string())?;
    runner
        .machines()
        .ids(&m.target()?, &user)
        .map_err(|e| e.to_string())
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
            Some(n) if settings::secrets::is_industry_env(n) => false,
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
        if settings::gateway_key_fault(&key).is_some() {
            return Err(format!(
                "{key_env}: a gateway key is at least {} characters with no spaces",
                settings::GATEWAY_KEY_MIN
            ));
        }
        for p in providers {
            out.push_str(&format!("{}={key}\n", settings::view::model_key_env(p)));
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

/// Refused unless factory `name` has the MCP keys an install will write. A
/// command that drains or moves a factory before it installs asks this first
/// (AGENTS.md rule 2).
pub fn check_mcp_keys(
    settings: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    name: &str,
) -> Result<(), String> {
    if mcp_readers(settings, name) {
        let all = tokens(secrets, repo, name)?;
        with_mcp("", &all, name)?;
    }
    Ok(())
}

/// The tokens of a factory that is in `[workshop]`: `tokens` with its MCP
/// server switched on and given the factory's key from industry's secrets
/// (`all`), a full key that the chat reads with. tehas reads it from
/// `~/.config/tehas/env`; a line of the secrets that sets any of
/// [`settings::MCP_SETTINGS`] is left out, so the server has industry's key
/// alone.
pub fn with_mcp(tokens: &str, all: &str, name: &str) -> Result<String, String> {
    let full = mcp_key(all, name, "[workshop]", &settings::mcp_key_env(name))?;
    let mut out: String = tokens
        .lines()
        .filter(|l| sets(l).is_none_or(|n| !settings::MCP_SETTINGS.contains(&n)))
        .map(|l| format!("{l}\n"))
        .collect();
    out.push_str("# Set by industry: the chat reads this factory through its MCP server.\n");
    out.push_str("TEHAS_MCP=1\n");
    out.push_str(&format!("{}={full}\n", MCP_KEYS));
    Ok(out)
}

/// The first tehas release whose factory can be read over HTTPS.
const READS_SINCE: &str = "v2.4.0-alpha.1";

/// Whether industry switches the read server of a factory at `release` on. While
/// the interface is being built a release refuses the setting with every
/// command, so the vendored kit must have the word too.
pub fn takes_reads(release: &str, words: &[&str]) -> bool {
    words.contains(&factory_read::FEATURE) && at_or_past(release, READS_SINCE)
}

/// Whether a factory at `release` has the unit of the read interface.
pub(crate) fn has_reads(release: &str) -> bool {
    at_or_past(release, READS_SINCE)
}

/// Whether `release` is a release without the read interface. A tag that is no
/// release is not known to be one.
pub fn before_the_reads(release: &str) -> bool {
    before(release, READS_SINCE)
}

/// `tokens` with the factory's read server switched on, or with no word of it. A
/// line of the secrets that sets it is left out: it is industry's to set. The
/// server starts only once a person said yes to it.
pub fn with_read_server(tokens: &str, on: bool) -> String {
    let own = tokens
        .lines()
        .filter(|l| sets(l).is_none_or(|n| n != factory_read::SETTING));
    let mut out: String = own.map(|l| format!("{l}\n")).collect();
    if on {
        out.push_str("# Set by industry: the read interface, for the workshop.\n");
        out.push_str(&format!("{}=on\n", factory_read::SETTING));
    }
    out
}

/// The name in the factory's `~/.config/tehas/env` that tells it which
/// industry runs it: its health (`checks.manager`) and footer name it.
pub const MANAGER_VERSION: &str = "TEHAS_MANAGER_VERSION";

/// `tokens` with industry's `version`: a line of the secrets that sets
/// [`MANAGER_VERSION`] is left out, and industry's own is added.
pub fn with_industry_version(tokens: &str, version: &str) -> String {
    let mut out: String = tokens
        .lines()
        .filter(|l| sets(l) != Some(MANAGER_VERSION))
        .map(|l| format!("{l}\n"))
        .collect();
    out.push_str(&format!(
        "# Set by industry: the industry that runs this factory.\n\
         {MANAGER_VERSION}=v{version}\n"
    ));
    out
}

/// The endpoint `provider` has in a `models.json`: its `baseUrl`, which
/// `tehas setup` checks offers the model.
pub fn endpoint(models: &str, provider: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(models)
        .map_err(|e| format!("{}: {}", settings::MODELS, redact::mask(&e.to_string())))?;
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
    let read = |file: &str| match tokens_file(secrets, repo, file)? {
        Some(p) => std::fs::read_to_string(&p)
            .map(Some)
            .map_err(|e| format!("{}: {e}", p.display())),
        None => Ok(None),
    };
    let own = read(&format!("{name}.env"))?;
    tokens_of(secrets, read(SHARED)?.as_deref(), own.as_deref(), name)
}

/// [`tokens`] of the two layers' texts, None where one is not there. `secrets`
/// is where they stand, for the words of a refusal.
pub fn tokens_of(
    secrets: &Path,
    shared: Option<&str>,
    own: Option<&str>,
    name: &str,
) -> Result<String, String> {
    let at = |file: &str| secrets.join(file).display().to_string();
    // A factory's own app is its own: its key in the shared layer would be
    // every factory's.
    if shared.is_some_and(|t| value_of(t, settings::FACTORY_APP_KEY).is_some()) {
        return Err(format!(
            "{}: {} is a factory's own key; set it with sudo industry secrets set {} --factory <factory> and unset it here",
            at(SHARED),
            settings::FACTORY_APP_KEY,
            settings::FACTORY_APP_KEY
        ));
    }
    if shared.is_none() && own.is_none() {
        return Err(format!(
            "no tokens: put them in {}, or {} for this factory alone",
            at(SHARED),
            at(&format!("{name}.env"))
        ));
    }
    let checked = |file: &str, text: Option<&str>| {
        let text = text.unwrap_or_default();
        settings::envfile::checked(&at(file), text).map(|_| text.to_owned())
    };
    Ok(merge_tokens(
        &checked(SHARED, shared)?,
        &checked(&format!("{name}.env"), own)?,
    ))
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

/// The factory's `~/.config/tehas/env` from industry's tokens (`all`), as
/// `create` pushes it: [`factory_tokens`], the MCP switch and keys when
/// `[workshop]` reads the factory, and `industry_version`,
/// the release industry runs.
fn env_tokens(
    settings: &settings::Settings,
    name: &str,
    all: &str,
    gateway: Option<&[String]>,
    industry_version: &str,
    words: &[&str],
) -> Result<String, String> {
    let mut tokens = factory_tokens(all, name, gateway)?;
    if mcp_readers(settings, name) {
        tokens = with_mcp(&tokens, all, name)?;
        let tag = settings.factories.get(name).map(|f| f.tag.as_str());
        tokens = with_read_server(&tokens, tag.is_some_and(|tag| takes_reads(tag, words)));
    }
    Ok(with_industry_version(&tokens, industry_version))
}

/// What `factory upgrade` pushes as the factory's tokens before `tehas
/// update`, the same text `create` pushes: an env left by an older industry
/// can hold a name the new tehas refuses (`GH_CYCLE_TOKEN` from v0.27.0),
/// and `tehas update` reads it. `all` is industry's tokens for the factory
/// ([`tokens`]); a name the settings refuse stops here, as it stops `create`.
/// `industry_version` is the release industry runs, as for `create`.
pub fn upgrade_tokens(
    settings: &settings::Settings,
    f: &settings::Factory,
    all: &str,
    industry_version: &str,
    words: &[&str],
) -> Result<String, String> {
    let refused = settings::refused_secrets(all);
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    let gateway = match settings::view::models(settings, f)? {
        Some(text) => Some(providers(&text)?),
        None => None,
    };
    env_tokens(
        settings,
        &f.name,
        all,
        gateway.as_deref(),
        industry_version,
        words,
    )
}

/// Make or bring up to date the machine of factory `name`.
/// `industry_version` is the release industry runs, which the factory's env
/// is given: the binary's version, passed in, since this crate's own is
/// not the release's once the code moves out of the binary's crate.
pub fn create<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    name: &str,
    industry_version: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let host = (repo, secrets, industry_version);
    create_as(runner, settings, host, name, false, say)
}

/// [`create`], and with `new_key` the host's key of the adapter's app put in the
/// place of the factory's own, once [`takes_a_new_key`] has let it. It says
/// what holds: up to the end of `tehas setup` a failure puts the key before
/// back, and from there on the new one stays.
pub(crate) fn create_as<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    (repo, secrets, industry_version): (&Path, &Path, &str),
    name: &str,
    new_key: bool,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if let Some(f) = settings.factories.get(name) {
        crate::lifecycle::check_supported(&f.tag).map_err(|e| format!("{name}: {e}"))?;
    }
    let took = std::cell::Cell::new(false);
    let ended = |e: String| {
        let again = create_again(runner, name);
        if !new_key {
            return told_end(runner, name, e, &again);
        }
        if took.get() {
            let stays = format!(
                "; the new key of the adapter's app is in place on {name} and stays, and the \
                 tokens made with the one before are dropped"
            );
            return told_end(runner, name, before_next(&e, &stays), &again);
        }
        let flagged = format!("{again} {REPLACE_KEY}");
        // The end that has files to see to names the create in words alone.
        let e = replace_outside(&e, &again, &flagged);
        let e = replace_outside(&e, "run the create again", &format!("run {flagged}"));
        told_end(runner, name, e, &flagged)
    };
    let ask = Installs {
        repo,
        secrets,
        name,
        upgrade: false,
        // The create installs the release itself: its own installer, not an
        // update, brings the machine to the tag.
        updated: false,
        industry_version,
        // The create asks the road's three calls itself, below.
        bot_login: None,
        // The create fetches and checks the release itself, below, before
        // anything of the machine is touched.
        checked: None,
        // The create reads its Apps itself, below, before anything is
        // touched.
        apps: None,
        replaces: new_key.then_some(&took),
    };
    let missed = install_as(runner, settings, ask, say).map_err(ended)?;
    if new_key {
        say(&format!(
            "{name} has this host's key of the adapter's app now, and the tokens made with the one \
             before are dropped"
        ));
    }
    // Last, once the factory stands: what a person can still turn on there.
    let on = settings.plugin_state(name).on;
    let listed = settings.plugins.iter().map(|p| p.name.as_str());
    let off: Vec<&str> = listed.filter(|p| !on.contains(*p)).collect();
    if !off.is_empty() && runner.kit_words().contains(&factory_api::PLUGIN_FLEET) {
        say(&format!(
            "plugins off on {name}: {}; one is on once its [[plugin]] entry in industry.toml names {name} under factories",
            off.join(", ")
        ));
    }
    whole(name, missed)
}

/// The end of a command that brought factory `name` up, for what its install
/// says of the plugins that are `missed`.
pub(crate) fn whole(name: &str, missed: Option<String>) -> Result<(), String> {
    missed.map_or(Ok(()), |why| {
        Err(format!(
            "{name} is up, but the end of the push did not go well:\n{why}\n\
             once that is cured, sudo industry factory drain {name}, \
             sudo industry factory create {name} and sudo industry factory undrain {name} \
             do that end again"
        ))
    })
}

/// The setting that names a factory's plugins that are switched off: their
/// code and their lines stay, and nothing of them runs.
pub(crate) const PLUGINS_OFF: &str = "TEHAS_PLUGINS_OFF";

/// The plugin lines the push writes into factory `f`'s `instance.env`
/// ([`settings::Settings::plugin_lines`]), held to the feature words
/// `words`. The install, the upgrade and `cargo xtask config-check` take
/// them here alone, and each passes the vendored kit's words
/// ([`factory_api::kit_words`]), never the live factory's `tehas api`:
/// no factory gets a plugin line until industry vendors a kit whose words
/// list [`factory_api::PLUGIN_FLEET`]. Without that word the factory is
/// managed all the same and gets none (spec `2026-12-07-plugin-page.md`,
/// "What industry reads from a factory"). The push writes the
/// whole `instance.env`, so a plugin line an earlier push wrote is gone
/// after it, as with an empty plugin list.
pub fn plugin_push(
    settings: &settings::Settings,
    f: &settings::Factory,
    words: &[&str],
) -> Result<Vec<(String, String)>, String> {
    if !words.contains(&factory_api::PLUGIN_FLEET) {
        return Ok(Vec::new());
    }
    settings.plugin_lines(f, &settings.plugin_state(&f.name))
}

/// The adapter upstream a push gives a factory on its path (#1773, #2634):
/// the four lines of its `instance.env`, and its client certificate and
/// key as [`settings::view::adapter_upstream`] read and checked them, which
/// the install puts on the machine. Shown, the key is left out.
#[derive(Clone, PartialEq, Eq)]
pub struct Upstream {
    /// `TEHAS_ADAPTER_UPSTREAM`, `TEHAS_ADAPTER_UPSTREAM_SPKI`,
    /// `TEHAS_ADAPTER_UPSTREAM_CERT` and `TEHAS_ADAPTER_UPSTREAM_CERT_KEY`,
    /// each `NAME=value`, in that order.
    pub lines: [String; 4],
    cert: Vec<u8>,
    key: Secret,
}

impl std::fmt::Debug for Upstream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Upstream")
            .field("lines", &self.lines)
            .finish_non_exhaustive()
    }
}

impl Upstream {
    /// The value of each line, in their order: what `bootstrap.sh root`
    /// and the release installer are given, byte for byte what
    /// `instance.env` says.
    fn values(&self) -> [&str; 4] {
        self.lines
            .each_ref()
            .map(|l| l.split_once('=').map_or("", |(_, v)| v))
    }

    /// The options that give a factory's units the upstream, its pins and
    /// the paths of its client certificate and key (tehas-app/tehas-factory
    /// #4677, part E), each value one argument.
    fn options(&self) -> [&str; 8] {
        let [upstream, pins, cert, key] = self.values();
        [
            "--upstream",
            upstream,
            "--upstream-spki",
            pins,
            "--upstream-cert",
            cert,
            "--upstream-cert-key",
            key,
        ]
    }
}

/// The step that goes with every install off the adapter upstream's path
/// while the words open it: it removes, as root, the client certificate
/// and key a factory on the path was given, since the release it runs
/// does not take the upstream, and nothing should hold a key no unit uses.
/// The keep steps copied them aside first, so a failed apply puts them
/// back. The release route runs it before its steps. The checkout route
/// runs it after `bootstrap.sh root`, which renders the unit that named
/// the files: none is loaded away while a unit still names it.
fn client_removal(m: &Machine<'_>) -> Result<Step, String> {
    root_step(
        m,
        "remove the adapter upstream's client files: the release does not take the upstream",
        &[
            "rm",
            "-f",
            "--",
            &client_cert_on_machine(m.user),
            &client_key_on_machine(m.user),
            // What a put of the key that was killed can leave beside it.
            &format!("{}/.client.key.new", client_dir(m.user)),
        ],
    )
    .map(Step::alone)
}

/// The directory a factory's client certificate and key for the adapter
/// upstream go to on its machine: root's, mode 0700, outside the user's
/// home, since only the units' credentials read them.
fn client_dir(user: &str) -> String {
    format!("/etc/tehas/upstream/{user}")
}

/// Where the client certificate goes on the machine, root's and mode 0644.
pub fn client_cert_on_machine(user: &str) -> String {
    format!("{}/client.pem", client_dir(user))
}

/// Where the client key goes on the machine, root's and mode 0600.
fn client_key_on_machine(user: &str) -> String {
    format!("{}/client.key", client_dir(user))
}

/// The first tehas release that reads the login's line: v2.1.0-beta.3 takes
/// the four lines and stops with 78 on a file that holds the fifth.
const LOGIN_SINCE: &str = "v2.1.0-beta.4";

/// Whether tehas `release` reads the login's line beside the four.
pub fn takes_login(release: &str) -> bool {
    at_or_past(release, LOGIN_SINCE)
}

/// The first tehas release that reads the app it acts as under the 2.2
/// name, `TEHAS_ADAPTER_APP_ID`. It still reads the 2.1 name too, with
/// a warning on every call; a 2.1 release reads the 2.1 name alone.
const ADAPTER_APP_ID_SINCE: &str = "v2.2.0-alpha.10";

/// Whether tehas `release` reads the app it acts as under the 2.2 name:
/// the push names it so for such a release alone
/// ([`settings::view::Pushed::adapter_app_id`]). A tag that parses as no
/// release answers false, and keeps the name every release reads.
pub fn takes_adapter_app_id(release: &str) -> bool {
    at_or_past(release, ADAPTER_APP_ID_SINCE)
}

/// The upstream lines the push writes into factory `f`'s `instance.env`
/// ([`settings::view::adapter_upstream`]), held to the feature words
/// `words` as [`plugin_push`] is, and to `release`, the tag of the tehas
/// that reads the pushed file. The factory opts in first, from its own
/// `factory.toml`: the path is taken only where the factory names its
/// adapter client pair ([`settings::Factory::adapter_client_cert`] or
/// [`settings::Factory::adapter_client_key`]). One of the two named means
/// the factory asked, and everything below stands, refused by name when a
/// part is missing. A factory that names neither is given None whatever
/// the words and the release, and keeps the App key path as on 2.0: the
/// crossing road is still being built, the gateway forwards the reads a
/// factory makes to poll, and a factory that has to work names neither.
/// None while the words lack
/// [`factory_api::ADAPTER_UPSTREAM`], as the kits of the closed days do:
/// the factory keeps the App key path. The vendored kit lists the word, so
/// a create writes the four lines for a factory that asked, on a release
/// that takes them. With the word, `Err` naming the
/// factory and why there is no upstream to give, whatever the release, and
/// the create or the upgrade stops on it before anything is pushed: never
/// half the lines, and never a fall back to the App key while the word is
/// open and the factory has asked.
/// Then the [`Upstream`] only when `release` takes it
/// ([`takes_upstream`]), and None for an older release, which
/// would stop on it and keeps the App key path. On the path the factory's
/// client certificate and key are read and checked too, and the paths
/// they go to on the machine must pass the factory's path rule: a refusal
/// stops it the same way, so it gives the four lines or none. The
/// install, the upgrade and `cargo xtask config-check` take the lines here
/// alone: the install and the render for the factory's tag, the push
/// before `tehas update` for the tag the factory runs ([`upgrade_files`]).
pub fn upstream_push(
    settings: &settings::Settings,
    f: &settings::Factory,
    words: &[&str],
    release: &str,
) -> Result<Option<Upstream>, String> {
    upstream_push_on(&ClientHost::here(), settings, f, words, release)
}

/// The process that reads a factory's client files for a push, and the
/// host it reads them on. The laws name one of their own, since no law
/// runs as root.
struct ClientHost<'a> {
    /// Where the way to the files begins: `/`.
    start: &'a Path,
    /// The effective uid of the process, None where it does not read.
    uid: Option<u32>,
    /// The text of the host's account file, None where it does not read.
    accounts: Option<String>,
    /// The uid of root's folders, 0.
    root_folders: u32,
    /// The uid of root's files, 0.
    root_files: u32,
}

impl ClientHost<'static> {
    /// This process on this host.
    fn here() -> ClientHost<'static> {
        ClientHost {
            start: Path::new("/"),
            uid: std::fs::read_to_string("/proc/self/status")
                .ok()
                .as_deref()
                .and_then(crate::layout::effective_uid),
            accounts: crate::releases::accounts(),
            root_folders: 0,
            root_files: 0,
        }
    }
}

/// [`upstream_push`] on `host`, which it takes the uid of the user industry
/// from: a read as root takes that user's client files as well as root's.
fn upstream_push_on(
    host: &ClientHost,
    settings: &settings::Settings,
    f: &settings::Factory,
    words: &[&str],
    release: &str,
) -> Result<Option<Upstream>, String> {
    // The opt in, asked of the factory's own settings first: a factory
    // takes the adapter upstream only where its `factory.toml` names its
    // client certificate or its client key. One of the two named means it
    // asked, and everything below stands, refused by name when a part is
    // missing. A factory that names neither is on the App key path, and
    // no line, file or step of the path reaches its machine.
    if f.adapter_client_cert.is_none() && f.adapter_client_key.is_none() {
        return Ok(None);
    }
    if !words.contains(&factory_api::ADAPTER_UPSTREAM) {
        return Ok(None);
    }
    let at = |why: String| format!("{}: {why}", f.name);
    if !takes_upstream(release) {
        settings::view::adapter_upstream(settings, None).map_err(at)?;
        return Ok(None);
    }
    let settings::Backend::Incus { user, .. } = &settings.backend;
    let (cert_at, key_at) = (client_cert_on_machine(user), client_key_on_machine(user));
    // The settings know no account of the host, so the uid of the user
    // industry goes to them from here; without one a read as root takes
    // root's files alone.
    let accounts = host.accounts.as_deref();
    let industry = accounts.and_then(crate::releases::industry_uid);
    let reader = (
        host.start,
        [host.uid, industry],
        [host.root_folders, host.root_files],
    );
    let client = (f, [&*cert_at, &*key_at], reader);
    let given = settings::view::adapter_upstream(settings, Some(client)).map_err(at)?;
    match given {
        ([upstream, pins], Some(([cert_line, key_line], [cert, key]))) => Ok(Some(Upstream {
            lines: [upstream, pins, cert_line, key_line],
            cert,
            // It goes to the machine as text, as each secret does.
            key: String::from_utf8(key).map(Secret::new).map_err(|_| {
                let file = f.adapter_client_key.as_deref().unwrap_or(Path::new(""));
                at(format!(
                    "adapter_client_key {} is not UTF-8 text",
                    file.display()
                ))
            })?,
        })),
        (_, None) => Err(at("the settings gave no client certificate".to_owned())),
    }
}

/// Why the factory `name`'s own `instance.env` holds a line the push of
/// that very text would refuse, or None when it does not: the adapter
/// upstream's five names and the join questions, asked of the factory's
/// text before an upgrade bumps or drains anything, so a hand written
/// line stops the command with nothing touched rather than after the
/// drain (AGENTS.md rule 2), as the create's reads do. The refusal is the
/// push's own words, which the push asks again when it comes. A file that
/// does not read is left to the unset check of the upgrade
/// (`lifecycle::unset_required_of`), which says it first. The push reads
/// only the factory's text before it adds
/// anything of its own, so the values of `Pushed` below stand empty: they
/// cannot change a refusal, and the answer taken here is the refusal
/// alone.
pub(crate) fn refuse_own_upstream_lines(
    settings: &settings::Settings,
    name: &str,
) -> Result<(), String> {
    let Some(f) = settings.factories.get(name) else {
        return Ok(());
    };
    let Ok(text) = std::fs::read_to_string(f.dir.join("instance.env")) else {
        return Ok(());
    };
    push_refuses(&text, None, None)
        .map_err(|why| format!("{}: {why}", f.dir.join("instance.env").display()))
}

/// Refuse a `login` the push would refuse as the fifth line of the adapter
/// upstream's block: asked before an upgrade
/// bumps or drains anything, in the push's own words.
pub(crate) fn refuse_bot_login(login: &str) -> Result<(), String> {
    push_refuses("", Some(&Default::default()), Some(login))
}

/// The refusals of the push of `text` with the upstream's lines and login
/// given, the push itself thrown away.
fn push_refuses(
    text: &str,
    upstream: Option<&[String; 4]>,
    bot_login: Option<&str>,
) -> Result<(), String> {
    settings::view::instance_env(
        text,
        &settings::view::Pushed {
            models: &[],
            app_id: 0,
            adapter_app_id: false,
            millwright: None,
            concurrency: 0,
            slice_containers: None,
            plugins: &[],
            upstream,
            bot_login,
        },
    )
    .map(|_| ())
}

/// The adapter upstream's four lines the machine's `instance.env` carries
/// now, each `NAME=value` as [`Upstream::lines`] has them, read as the
/// factory's user: what the units its last install rendered agree with,
/// and so what the push before `tehas update` gives back byte for byte
/// (decision 1312). `names` is any [`Upstream`] the settings give, read
/// only for the four names. None when the file sets none of them. A file
/// that sets some of them and not the others, one more than once, or one
/// otherwise than the push writes it, stops the upgrade: industry would
/// not give the factory back what it runs on.
pub(crate) fn upstream_on_machine<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    names: &Upstream,
) -> Result<Option<[String; 4]>, String> {
    let path = format!("{}/instance.env", instance_on_machine(m.user));
    let what = "read the adapter upstream the factory runs on";
    let text = ask_as_user(runner, m, ids, &m.home(), what, &["cat", "--", &path])?;
    let text = String::from_utf8(text).map_err(|_| format!("{what}: {path} is not text"))?;
    let set = settings::env_assignments(&text);
    let mut lines = Vec::new();
    for line in &names.lines {
        let name = line.split_once('=').map_or(line.as_str(), |(n, _)| n);
        let values: Vec<&str> = set
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
            .collect();
        match values.as_slice() {
            [] => {}
            [v] if !v.contains(['"', '\'', '$', '`', '\\'])
                && text.lines().any(|l| l == format!("{name}=\"{v}\"")) =>
            {
                lines.push(format!("{name}={v}"));
            }
            _ => {
                return Err(format!(
                    "{what}: {path} sets {name} otherwise than industry writes it, so the upgrade cannot give it back as it is"
                ));
            }
        }
    }
    match <[String; 4]>::try_from(lines) {
        Ok(lines) => Ok(Some(lines)),
        Err(lines) if lines.is_empty() => Ok(None),
        Err(_) => Err(format!(
            "{what}: {path} sets some of the adapter upstream's four lines and not the others"
        )),
    }
}

/// What the upgrade's root step gives the release's `bootstrap.sh plugins`
/// (decision 1311): the plugins slice renders the root's unit, and only it
/// does, since `tehas update` runs as the factory's user.
#[derive(Clone, Copy, Debug)]
enum Plugins<'a> {
    /// On the path: the upstream, its pins and the client's two paths.
    Upstream(&'a Upstream),
    /// Leaving the path for a release that takes the upstream:
    /// `--upstream direct`.
    Direct,
    /// Off the path for a release whose plugins slice refuses the options
    /// with 64 and renders no upstream line.
    Plain,
}

/// Whether the upgrade's install runs the root step, and with what
/// (decision 1329): `open` says the words open the adapter upstream,
/// `now` is the upstream the settings give the factory at its tag, and
/// `release` is that tag. With the word open the install runs it: on the
/// path with the four options; off it with `--upstream direct` from a
/// release that takes the upstream ([`takes_upstream`]) and the plain call
/// from one before, which refuses any option of the upstream's. A release
/// with no plugins part ([`has_plugins_part`]) gets no step: its script
/// ends the call with 64. What the root's part of a 2.1 release left on the
/// machine stays, and 2.0 reads none of it. With the word closed there is
/// no step. A create runs it on the adapter upstream's path, and off it
/// for a release of the 2.2 line ([`crosses_2_2`]), whose every call to
/// its site goes through the adapter host: between the instance files and
/// `tehas setup`, so the adapter host stands when the setup mints its
/// token (tehas-app/tehas-industry#2803). A create of an older release
/// off the path runs none of it. What the
/// machine's own record of the setting says is not asked: a file the
/// factory's user can write does not decide what root runs.
fn plugins_due<'a>(open: bool, now: Option<&'a Upstream>, release: &str) -> Option<Plugins<'a>> {
    match now {
        Some(u) => Some(Plugins::Upstream(u)),
        None if !open || !has_plugins_part(release) => None,
        None if takes_upstream(release) => Some(Plugins::Direct),
        None => Some(Plugins::Plain),
    }
}

/// Whether an install from a release runs the release's plugins part, and
/// with what: `upstream` is what the settings give the factory at `release`,
/// its tag, and `words` the kit's feature words the push is held to. An
/// upgrade runs it where [`plugins_due`] says; a create only on the
/// upstream's path or for a release of the 2.2 line ([`crosses_2_2`]). The
/// install asks it, and so does the create's question before it touches the
/// machine ([`restart_ahead`]): the user manager's restart follows the part.
fn install_plugins<'a>(
    upstream: Option<&'a Upstream>,
    words: &[&str],
    release: &str,
    upgrade: bool,
) -> Option<Plugins<'a>> {
    let open = upstream.is_some() || words.contains(&factory_api::ADAPTER_UPSTREAM);
    plugins_due(open, upstream, release)
        .filter(|_| upgrade || upstream.is_some() || crosses_2_2(release))
}

/// Where root makes the work directory of the upgrade's root step: root's
/// home, root's alone on every image, so no other user can reach what is
/// unpacked in it.
const WORK_IN: &str = "/root";

/// The `mktemp` template of that directory: a fresh name on every run.
const WORK_TEMPLATE: &str = "/root/tehas-plugins.XXXXXXXXXX";

/// The check of the work directory, `$1`, and of each of its parents after
/// it: the directory is root's with mode 0700, each parent root's and
/// written by root alone, none of them a link. Nothing is changed.
const WORK_SH: &str = "w=$1; shift; \
    [ -n \"$(find \"$w\" -maxdepth 0 -type d -user 0 -group 0 -perm 700)\" ] || \
    { echo \"$w is not a directory of root's alone\" >&2; exit 1; }; \
    for d in \"$@\"; do \
    [ -n \"$(find \"$d\" -maxdepth 0 -type d -user 0 ! -perm /022)\" ] || \
    { echo \"$d is not a directory of root's that only root can write\" >&2; exit 1; }; \
    done";

/// The `mktemp` template of the directory the installer stages its unpack
/// in, and so the one name of that place: the installer's own `mktemp`
/// takes it from `TMPDIR` (tehas-app/tehas-industry#2796). Not root's
/// home: the release's `bootstrap.sh` runs the user's part as the
/// factory's login user from the staged tree, and that user cannot
/// traverse a directory of root's alone, which the release directory
/// provably is. Not `/run` either: images commonly mount it noexec, while
/// `bootstrap.sh` is run from the staged tree. `/var/lib` is root's,
/// written by root alone, and mounted to run from on every image.
const STAGE_TEMPLATE: &str = "/var/lib/tehas-stage.XXXXXXXXXX";

/// The check of the staging directory, `$1`, and of each of its parents
/// after it, which the caller gives as the whole chain of
/// [`parent_chain`]: the directory is root's with mode EXACTLY 0755, each
/// parent root's and written by root alone, none of them a link. The one
/// thing this differs from [`WORK_SH`] on is the mode of the directory
/// itself: root still writes it and its parents alone, but the factory's
/// login user must read and traverse it, because its own part of the
/// release's bootstrap runs from the tree staged inside it
/// (tehas-app/tehas-industry#2796).
const STAGE_SH: &str = "w=$1; shift; \
    [ -n \"$(find \"$w\" -maxdepth 0 -type d -user 0 -group 0 -perm 755)\" ] || \
    { echo \"$w is not a directory of root's open to the machine\" >&2; exit 1; }; \
    for d in \"$@\"; do \
    [ -n \"$(find \"$d\" -maxdepth 0 -type d -user 0 ! -perm /022)\" ] || \
    { echo \"$d is not a directory of root's that only root can write\" >&2; exit 1; }; \
    done";

/// The unpack of the release's tarball, `$2`, in the work directory, `$1`,
/// as the release installer does: every entry must be the release's
/// directory, `$3`, or under it, with no `..`, or nothing is unpacked; the
/// files are root's, whoever the archive names.
const UNPACK_SH: &str = "set -eu; cd -- \"$1\"; list=$(tar -tzf \"$2\"); \
    printf '%s\\n' \"$list\" | while IFS= read -r e; do \
    case \"$e\" in \"$3\" | \"$3\"/*) ;; \
    *) echo \"$2 holds $e, outside $3/\" >&2; exit 1 ;; esac; \
    case \"/$e/\" in */../*) echo \"$2 holds $e, with ..\" >&2; exit 1 ;; esac; \
    done; \
    tar -xzf \"$2\" --no-same-owner";

/// The machine's answer to `mktemp`, if it is a directory the template
/// `template` makes: the template with its `X`s made letters and digits.
/// The rule is the same for every fresh root directory of a run: the work
/// directory of the root step and the release directory of the installer.
fn work_dir(said: &[u8], template: &str) -> Option<String> {
    let said = std::str::from_utf8(said).ok()?.strip_suffix('\n')?;
    let stem = template.trim_end_matches('X');
    let fresh = said.strip_prefix(stem)?;
    (fresh.len() == template.len() - stem.len() && fresh.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| said.to_owned())
}

/// The directories of `template`'s shape an answer of `mktemp` that
/// [`work_dir`] refuses names among its words: the ones root can remove
/// knowing it made them.
fn named_work_dirs(said: &[u8], template: &str) -> Vec<String> {
    String::from_utf8_lossy(said)
        .split_ascii_whitespace()
        .filter_map(|w| work_dir(format!("{w}\n").as_bytes(), template))
        .collect()
}

/// Every parent of a directory of `template`'s shape, nearest first, up
/// to and including `/`: the template stripped of its last path segment,
/// then that parent stripped of its own, again and again. The check of
/// the staging takes the whole chain, so deepening the template can only
/// ever add a parent to the check, never silently leave one out — the
/// chain of the `/var/lib` staging must reach `/var` too
/// (tehas-app/tehas-industry#2796).
fn parent_chain(template: &str) -> Vec<String> {
    let mut chain = Vec::new();
    let mut rest = template;
    while let Some((parent, _)) = rest.rsplit_once('/') {
        let parent = if parent.is_empty() { "/" } else { parent };
        if chain.last().is_some_and(|last| last == parent) {
            break;
        }
        chain.push(parent.to_owned());
        rest = parent;
    }
    chain
}

/// The plugins call of the release `tag` unpacked in `work`, for `user`,
/// each value one argument. `repo` names the instance's repository: the
/// adapter host unit that would otherwise carry it is what this very call
/// exists to make, and an instance coming from 2.0 has none either, so
/// `plugin_plan` refuses the call without the repository in every mode,
/// upstream or not (tehas-app/tehas-industry#2803). A release that takes
/// the option is given it, whoever the upstream is; one before the option
/// refuses it with 64 and is given none, which is the caller's
/// [`takes_repo`] tie to the tag.
fn plugins_argv<'a>(
    work: &'a str,
    tag: &str,
    user: &'a str,
    p: Plugins<'a>,
    repo: Option<&str>,
) -> Vec<String> {
    let mut argv = vec![
        format!("{work}/tehas-{tag}/bootstrap.sh"),
        "plugins".to_owned(),
        user.to_owned(),
    ];
    match p {
        Plugins::Upstream(u) => argv.extend(u.options().map(str::to_owned)),
        Plugins::Direct => argv.extend(["--upstream".to_owned(), "direct".to_owned()]),
        Plugins::Plain => {}
    }
    if let Some(repo) = repo {
        argv.extend(["--repo".to_owned(), repo.to_owned()]);
    }
    argv
}

/// The upgrade's root step (decision 1311): root makes a fresh work
/// directory, checks it and its parents are root's alone, takes the
/// checked tarball of the call's tag from its directory into it as
/// root's, unpacks it there and runs that release's `bootstrap.sh
/// plugins` with the call's options and repository ([`plugins_argv`]).
/// The directory is removed whether the step succeeds or not. The call's
/// `rendered` marker is set once the plugins call succeeded, so a
/// removal that fails after it still counts the unit as rendered.
fn plugins_step<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    call: &PluginsRun<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let PluginsRun {
        dir,
        tag,
        p,
        repo,
        rendered,
        ran: _,
    } = *call;
    let made = "make the root step's work directory";
    say(made);
    let ran = m
        .ask_root(runner, "mktemp", &["-d", WORK_TEMPLATE])
        .map_err(|e| format!("{made}: {e}"))?;
    if !ran.ended.ok() {
        return Err(format!("{made}: {}", ran.failure()));
    }
    let Some(work) = work_dir(&ran.stdout, WORK_TEMPLATE) else {
        let e = format!("{made}: mktemp did not answer with a directory of {WORK_TEMPLATE}");
        // What root made is removed where the answer names it safely: a
        // word of it of the template's shape, and nothing else.
        let named = named_work_dirs(&ran.stdout, WORK_TEMPLATE);
        if named.is_empty() {
            return Err(e);
        }
        let mut argv = vec!["rm", "-rf", "--"];
        argv.extend(named.iter().map(String::as_str));
        let removed = root_step(m, "remove the work directory", &argv)
            .and_then(|step| Ok(finish_steps(runner, &[step], say)?));
        return Err(match removed {
            Ok(()) => e,
            Err(r) => format!("{e}; {r}"),
        });
    };
    let tarball = crate::layout::tehas_tarball(tag);
    let release = format!("tehas-{tag}");
    let argv = plugins_argv(&work, tag, m.user, p, repo);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    let steps = (|| {
        Ok::<_, String>(vec![
            root_step(
                m,
                "check the work directory and its parents are root's alone",
                &["sh", "-c", WORK_SH, "sh", &work, WORK_IN, "/"],
            )?,
            push_root(
                m,
                "push the checked release into the work directory",
                &dir.join(&tarball),
                &format!("{work}/{tarball}"),
                0o600,
            )?,
            root_step(
                m,
                "unpack the release in the work directory",
                &["sh", "-c", UNPACK_SH, "sh", &work, &tarball, &release],
            )?,
            root_step(m, &format!("bootstrap.sh plugins from {tag}"), &argv)?
                .within(BOOTSTRAP_BOUND)?,
        ])
    })();
    let done = steps.and_then(|steps| run_steps(runner, &steps, say));
    rendered.set(done.is_ok());
    let removed = root_step(m, "remove the work directory", &["rm", "-rf", "--", &work])
        .and_then(|step| Ok(finish_steps(runner, &[step], say)?));
    match (done, removed) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(e), Ok(())) => Err(e),
        (Ok(()), Err(r)) => Err(r),
        (Err(e), Err(r)) => Err(format!("{e}; {r}")),
    }
}

/// The unit of the factory user's own systemd manager: the dispatcher,
/// the cycles, the MCP server and the plugin gate are user units of it,
/// and they take their groups when it starts them.
fn user_manager_unit(uid: u32) -> String {
    format!("user@{uid}.service")
}

/// Where tehas's bootstrap records the instances on the machine: one file
/// per instance, root's, named by the id of its instance directory, eight
/// lowercase hex digits. The id is also the name of the instance's group,
/// `tehas-<id>`, which the root step adds the factory's user to and which
/// alone may open the adapter host's sockets of the instance.
const INSTANCE_RECORDS: &str = "/etc/tehas/instances";

/// Restart the factory user's systemd manager after the root step that
/// puts the factory's user in the instance group (#2682), on the adapter
/// upstream's path and off it for a release of the 2.2 line
/// ([`crosses_2_2`]). That step has just put the user in the
/// group, which a step run with `runuser` takes fresh but the manager
/// keeps from its own start: a manager that started before it leaves
/// every user unit of the factory outside the group, unable to reach
/// the adapter host. A create and an upgrade alike restart it only when it
/// runs and does not hold the group of the factory's own instance, the one
/// the machine records at the factory's instance path: that group is what
/// the root step has just made, and a manager that holds it needs nothing.
/// The group of another instance never asks for a restart. A manager that
/// does not run is left alone: a unit takes its groups when it starts, and
/// nothing here starts a manager. A restart ends every unit of the manager,
/// so none is made while a cycle runs (AGENTS.md rule 3): the command stops
/// and says to drain the factory first. A restart that fails stops the
/// command, naming the unit.
fn restart_user_manager<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let ids = ids(runner, m)?;
    let unit = user_manager_unit(ids.uid);
    if !manager_lacks_the_group(runner, m, &unit)? {
        return Ok(());
    }
    let name = m.name;
    let cycles = running_cycles(runner, m, ids)?;
    if !cycles.is_empty() {
        return Err(format!(
            "{name}: {} at work, and {unit} runs without the group of the factory's instance: \
             only a restart gives it that group, and it would end them. Drain the factory first \
             (sudo industry factory drain {name}), run this again, then undrain it",
            cycles.join(", ")
        ));
    }
    let words = argv_owners::systemd_argv("restart", &[], &unit);
    let step = root_step(
        m,
        &format!("restart {unit}, the factory user's systemd manager"),
        &words,
    )?;
    run_steps(runner, &[step], say)
}

/// The units of the cycles that run now, by the factory user's own manager.
/// No answer is an error: a cycle may run.
pub(crate) fn running_cycles<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
) -> Result<Vec<String>, String> {
    let words = argv_owners::systemd_user_argv(
        "list-units",
        &[
            "--plain",
            "--no-legend",
            "--state=active,activating,deactivating,reloading",
        ],
        &["tehas-cycle@*.service"],
    );
    let what = format!("ask which cycles of {} run", m.name);
    let said = ask_as_user(runner, m, ids, &m.home(), &what, &words)?;
    Ok(String::from_utf8_lossy(&said)
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect())
}

/// Whether the factory user's manager runs and does not hold the group of
/// the factory's own instance: the one the machine records at the
/// factory's instance path, which is the group the root step of the path
/// has just made. No other record of the machine asks for a restart. A
/// manager with no main pid does not run, and nothing here starts one. A
/// status that cannot be read means the pid is gone, and no manager runs
/// to restart.
fn manager_lacks_the_group<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    unit: &str,
) -> Result<bool, String> {
    let Some(groups) = manager_groups(runner, m, unit)? else {
        return Ok(false);
    };
    let own = own_instance_id(runner, m)?;
    let gid = instance_gid(runner, m, &own)?;
    Ok(!groups.contains(&gid))
}

/// The cycles that run on the machine of the factory `name`, whose user is
/// `user`, asked without the factory's tehas program: [`running_cycles`],
/// for a caller that knows no more of the machine. A manager that does not
/// run has none. No answer is an error, an empty one to the question of the
/// manager's pid too: a cycle may run.
pub(crate) fn cycles_now<R: Runner>(
    runner: &R,
    name: &str,
    user: &str,
) -> Result<Vec<String>, String> {
    // Only asked, never made: the size and the image are read by no one.
    let m = Machine {
        name,
        user,
        image: "",
        cpus: 0,
        memory_gib: 0,
    };
    let ids = ids(runner, &m)?;
    let unit = user_manager_unit(ids.uid);
    match manager_pid(runner, &m, &unit)? {
        ManagerPid::None => Ok(Vec::new()),
        ManagerPid::Unsaid => Err(format!("ask the main pid of {unit}: it answered nothing")),
        ManagerPid::Runs(_) => running_cycles(runner, &m, ids),
    }
}

/// What the machine answers to the question of a manager's main pid.
enum ManagerPid {
    /// `0`: it does not run, or the machine does not know it.
    None,
    /// Nothing at all, which systemd does not say of any unit.
    Unsaid,
    Runs(String),
}

/// The main pid of the factory user's manager `unit`. Nothing here starts
/// one.
fn manager_pid<R: Runner>(runner: &R, m: &Machine<'_>, unit: &str) -> Result<ManagerPid, String> {
    let asked = format!("ask the main pid of {unit}");
    let words = argv_owners::systemd_argv("show", &["-p", "MainPID", "--value"], unit);
    let ran = m
        .ask_root(runner, words[0], &words[1..])
        .map_err(|e| format!("{asked}: {e}"))?;
    if !ran.ended.ok() {
        return Err(format!("{asked}: {}", ran.failure()));
    }
    let pid = ran.stdout.trim_ascii();
    // An answer that is no number is not a machine industry knows, and the
    // command stops.
    if pid.is_empty() {
        return Ok(ManagerPid::Unsaid);
    }
    if pid == b"0" {
        return Ok(ManagerPid::None);
    }
    let pid = std::str::from_utf8(pid)
        .map_err(|e| format!("{asked}: {unit} answered bytes that are no words: {e}"))?;
    if !pid.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("{asked}: {unit} answered {}", quoted(pid)));
    }
    Ok(ManagerPid::Runs(pid.to_owned()))
}

/// The groups the factory user's manager `unit` runs with, or `None` when
/// no manager runs: a manager with no main pid does not run, and a status
/// that cannot be read is a pid that is gone. Nothing here starts one.
fn manager_groups<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    unit: &str,
) -> Result<Option<Vec<u32>>, String> {
    // An empty answer restarts nothing, as before: only what ends a machine
    // asks for more ([`cycles_now`]).
    let ManagerPid::Runs(pid) = manager_pid(runner, m, unit)? else {
        return Ok(None);
    };
    let status = format!("/proc/{pid}/status");
    let asked = format!("read the groups of the manager of {unit}");
    let ran = m
        .ask_root(runner, "cat", &["--", &status])
        .map_err(|e| format!("{asked}: {e}"))?;
    if !ran.ended.ok() {
        // A status the machine cannot read is a pid that is gone: its
        // manager stopped, and no manager runs to restart.
        return Ok(None);
    }
    process_groups(&ran.stdout)
        .map(Some)
        .ok_or_else(|| format!("{asked}: {status} holds no Groups line"))
}

/// The unit of the factory user's systemd manager when `industry factory
/// create` of `name` will restart it on a machine whose instance is there,
/// asked before the create touches the machine
/// (tehas-app/tehas-industry#3147). The restart ends every unit of the
/// manager, the cycles among them, so the command's create asks for a
/// drain first (AGENTS.md rule 3).
///
/// `None` where no restart can come: a factory from a checkout, or one
/// whose install runs no plugins part ([`install_plugins`]); a machine with
/// no instance yet, where no cycle has run and none is asked about; and a
/// manager that does not run, or that holds the group of the factory's own
/// instance already, the group the part keeps. A manager that runs without
/// it, or on a machine that records no such instance or group yet, as one
/// that comes from 2.1, is restarted after the part: that is the unit
/// given back. The caller has found the machine running, or has started it.
pub fn restart_ahead<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    name: &str,
) -> Result<Option<String>, String> {
    let Some(f) = settings.factories.get(name) else {
        return Ok(None);
    };
    let settings::Backend::Incus {
        user,
        image,
        source,
        ..
    } = &settings.backend;
    if !matches!(source, settings::Source::Release { .. }) {
        return Ok(None);
    }
    let words = runner.kit_words();
    let upstream = upstream_push(settings, f, &words, &f.tag)?;
    if install_plugins(upstream.as_ref(), &words, &f.tag, false).is_none() {
        return Ok(None);
    }
    let m = Machine {
        name,
        user,
        image,
        cpus: f.limits.cpus,
        memory_gib: f.limits.memory_gib,
    };
    if !instance_there(runner, name, user)? {
        return Ok(None);
    }
    let unit = user_manager_unit(ids(runner, &m)?.uid);
    let Some(groups) = manager_groups(runner, &m, &unit)? else {
        return Ok(None);
    };
    // No record of the instance, or no group of it, is what the plugins
    // part makes, and the manager that runs now cannot hold it.
    let holds = own_instance_id(runner, &m)
        .and_then(|own| instance_gid(runner, &m, &own))
        .is_ok_and(|gid| groups.contains(&gid));
    Ok((!holds).then_some(unit))
}

/// The release that a create of `name` would replace by an older one, asked
/// before the create touches the machine (tehas-app/tehas-industry#3396). The
/// install puts the older release in place before the machine's `instance.env`
/// is written anew, and one word there that it does not take stops every
/// command of the factory.
///
/// The machine answers, as the factory may be one that a create is to put right
/// ([`crate::incus::factory::release_in_use`]); the caller asks the factory
/// whether it runs the older one all the same. `None` for a factory from a
/// checkout, a machine with no release yet, one whose first create stopped
/// before its instance stood, where no line is there to misread, and a tag
/// that is no release. The caller has found the machine running.
pub fn newer_ahead<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    name: &str,
) -> Result<Option<String>, String> {
    let Some(f) = settings.factories.get(name) else {
        return Ok(None);
    };
    match of_a_release(settings, f) {
        Some(m) => newer_on(runner, &m, &f.tag),
        None => Ok(None),
    }
}

/// The machine of the factory `f`, none where it is from a checkout.
fn of_a_release<'a>(
    settings: &'a settings::Settings,
    f: &'a settings::Factory,
) -> Option<Machine<'a>> {
    let settings::Backend::Incus {
        user,
        image,
        source,
        ..
    } = &settings.backend;
    matches!(source, settings::Source::Release { .. }).then_some(Machine {
        name: &f.name,
        user,
        image,
        cpus: f.limits.cpus,
        memory_gib: f.limits.memory_gib,
    })
}

/// The release in use on the running machine of the factory `f`, where its
/// instance stands. `None` as [`newer_ahead`] has it.
pub(crate) fn runs_there<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    f: &settings::Factory,
) -> Result<Option<String>, String> {
    let Some(m) = of_a_release(settings, f) else {
        return Ok(None);
    };
    let Some(runs) = crate::incus::factory::release_in_use(runner, &m)? else {
        return Ok(None);
    };
    Ok(instance_there(runner, m.name, m.user)?.then_some(runs))
}

/// [`newer_ahead`] of the machine `m`, for a create at `tag`.
fn newer_on<R: Runner>(runner: &R, m: &Machine<'_>, tag: &str) -> Result<Option<String>, String> {
    let Some(runs) = crate::incus::factory::release_in_use(runner, m)? else {
        return Ok(None);
    };
    Ok((before(tag, &runs) && instance_there(runner, m.name, m.user)?).then_some(runs))
}

/// Why a create at `tag` stops before a machine with the newer `runs`, and the
/// ways out. `changed` says what the create did until then, `said` which release
/// the factory says it runs. An upgrade asks the factory first, so where it
/// names none, a create at `runs` comes before the way back. Where it names
/// another one the upgrade goes at once, and nothing sends the factory to
/// `runs`, which it may never have run.
pub fn no_create_back(
    name: &str,
    tag: &str,
    runs: &str,
    said: Option<&str>,
    changed: &str,
) -> String {
    match said {
        None => format!(
            "{name}: its settings have the tag {tag} and its machine holds tehas {runs}, which is \
             newer, but the factory does not say that it runs it: a create would install the older \
             release over settings that it may not read; {changed}. First put {runs} right: take \
             any line that it refuses out of the settings and commit that, drain the factory if it \
             answers (sudo industry factory drain {name}), set the tag to {runs}, run sudo industry \
             factory create {name} and then, unless you had drained it yourself, sudo industry \
             factory undrain {name}. To go back after that, set the tag to {tag} again and run \
             sudo industry factory upgrade {name} --tag {tag}"
        ),
        Some(said) if said != runs => format!(
            "{name}: its settings have the tag {tag} and its machine holds tehas {runs}, which is \
             newer, but the factory says that it runs {said}: a create would install the older \
             release over settings that it may not read; {changed}. Run sudo industry factory \
             upgrade {name} --tag {tag}, which moves it from {said} to {tag}"
        ),
        Some(_) => format!(
            "{name}: its settings have the tag {tag} and it runs tehas {runs}, which is newer: a \
             create would install the older release over settings that it may not read; {changed}. \
             To go back, run sudo industry factory upgrade {name} --tag {tag}; to stay, set the tag \
             to {runs}"
        ),
    }
}

/// Whether the factory's instance directory is on the machine
/// ([`instance_on_machine`]): an earlier create pushed it, and cycles may
/// have run from it, unless that create was cut before `tehas setup`.
pub(crate) fn instance_there<R: Runner>(
    runner: &R,
    name: &str,
    user: &str,
) -> Result<bool, String> {
    path_there(runner, name, &instance_on_machine(user))
}

/// Whether `path` is on the machine of the factory `name`, asked as root.
/// `test` says 1 when it is not there; any other end stops the command.
pub(crate) fn path_there<R: Runner>(runner: &R, name: &str, path: &str) -> Result<bool, String> {
    let what = format!("ask whether {path} is there");
    let ran = exec_on(runner, name, &root_ask("test", &["-e", path])?)
        .map_err(|e| format!("{what}: {e}"))?;
    match ran.ended {
        Ended::Exit(0) => Ok(true),
        Ended::Exit(1) => Ok(false),
        _ => Err(format!("{what}: {}", ran.failure())),
    }
}

/// The id of the factory's own instance: the one record of
/// [INSTANCE_RECORDS] whose line is the factory's instance path, the way
/// tehas's bootstrap writes it from the pointer industry pushed for it.
/// The root step of the path has just recorded it, so a machine where no
/// record names that path is not a machine industry knows, and neither is
/// one where two do: both stop, naming the records.
fn own_instance_id<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<String, String> {
    let asked = format!("find the record of the factory's instance in {INSTANCE_RECORDS}");
    let path = instance_on_machine(m.user);
    let mut named = Vec::new();
    for id in instance_ids(runner, m)? {
        let file = format!("{INSTANCE_RECORDS}/{id}");
        let ran = m
            .ask_root(runner, "cat", &["--", &file])
            .map_err(|e| format!("{asked}: {e}"))?;
        if !ran.ended.ok() {
            return Err(format!("{asked}: {file}: {}", ran.failure()));
        }
        let line = ran.stdout.split(|b| *b == b'\n').next().unwrap_or_default();
        if line == path.as_bytes() {
            named.push(id);
        }
    }
    match named.len() {
        0 => Err(format!(
            "{asked}: {INSTANCE_RECORDS} holds no record of the instance path {path}"
        )),
        1 => Ok(named.remove(0)),
        n => Err(format!(
            "{asked}: {INSTANCE_RECORDS} holds {n} records of the instance path {path}: {}",
            named.join(", ")
        )),
    }
}

/// The groups of a process, from the `Groups:` line of its own status
/// file. A file with no such line is not an answer, and the caller says
/// so naming the file.
fn process_groups(status: &[u8]) -> Option<Vec<u32>> {
    let line = status
        .split(|b| *b == b'\n')
        .find(|l| l.starts_with(b"Groups:"))?;
    line[b"Groups:".len()..]
        .split(|b: &u8| b.is_ascii_whitespace())
        .filter(|n| !n.is_empty())
        .map(|n| std::str::from_utf8(n).ok()?.parse::<u32>().ok())
        .collect()
}

/// The ids of the instances the machine records: the names of the files
/// in its record directory, each eight lowercase hex digits, the shape
/// tehas's own bootstrap gives one. A name of another shape stops the
/// command: industry will not ask for a group of a name the machine made
/// up.
fn instance_ids<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<Vec<String>, String> {
    let asked = format!("read the instance records of {INSTANCE_RECORDS}");
    let ran = m
        .ask_root(runner, "ls", &["-1", "--", INSTANCE_RECORDS])
        .map_err(|e| format!("{asked}: {e}"))?;
    if !ran.ended.ok() {
        return Err(format!("{asked}: {}", ran.failure()));
    }
    ran.stdout
        .split(|b| *b == b'\n')
        .filter(|name| !name.is_empty())
        .map(|name| {
            let id = name.len() == 8
                && name
                    .iter()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b));
            match (id, std::str::from_utf8(name)) {
                (true, Ok(name)) => Ok(name.to_owned()),
                _ => Err(format!(
                    "{asked}: {INSTANCE_RECORDS} holds {}",
                    quoted(&String::from_utf8_lossy(name))
                )),
            }
        })
        .collect()
}

/// The gid of the instance group `tehas-<id>`, read from the machine with
/// `getent`. A machine that has no such group is not one a restart can
/// fix, and stops the command with words naming it; so does an answer
/// that reads like a group line but holds no gid: only the machine's own
/// words decide what its groups are.
fn instance_gid<R: Runner>(runner: &R, m: &Machine<'_>, id: &str) -> Result<u32, String> {
    let group = format!("tehas-{id}");
    let asked = format!("read the gid of the group {group}");
    let ran = m
        .ask_root(runner, "getent", &["group", &group])
        .map_err(|e| format!("{asked}: {e}"))?;
    if !ran.ended.ok() {
        // `getent` exits 2 when the key is nowhere, and 1 when the
        // database is unknown or the arguments are missing (man getent,
        // and the machine answers so): the first says the machine has no
        // such group, and the second answers nothing at all. The root
        // step of the path has just made that group, so its absence is
        // not a machine industry knows. Both ends stop; the second stops
        // with the machine's words.
        return Err(match ran.ended {
            Ended::Exit(2) => format!("{asked}: the machine has no group {group}"),
            _ => format!("{asked}: {}", ran.failure()),
        });
    }
    let line = std::str::from_utf8(&ran.stdout)
        .map_err(|e| format!("{asked}: the line is no words: {e}"))?;
    match line.split(':').nth(2).map(str::parse::<u32>) {
        Some(Ok(gid)) => Ok(gid),
        _ => Err(format!("{asked}: the line holds no gid: {}", quoted(line))),
    }
}

/// Whether tehas `release` is `since` or a later one. A tag that is no
/// release (a branch of a checkout) answers false. `since` is the fixed tag
/// of the first release that takes a thing, never the vendored kit's: the
/// kit moves with every release of industry, and a factory on an earlier
/// release that takes the thing would be left out.
pub fn at_or_past(release: &str, since: &str) -> bool {
    match (
        queue::milestone::Tag::parse(release),
        queue::milestone::Tag::parse(since),
    ) {
        (Some(release), Some(since)) => release >= since,
        _ => false,
    }
}

/// Whether tehas `release` comes before `since`, as [`at_or_past`] reads the
/// two: a tag that parses as no release answers false here too.
pub(crate) fn before(release: &str, since: &str) -> bool {
    queue::milestone::Tag::parse(release).is_some() && !at_or_past(release, since)
}

/// The first tehas release that reaches its site through the adapter host
/// alone: the built-in client left its tree with this tag. The eight alphas
/// before it carry that client still and work without the host.
const HOST_ROAD_SINCE: &str = "v2.2.0-alpha.9";

/// Whether a factory at `release` is of the 2.2 line or later, so that each
/// of its calls goes through its adapter host. A pre-release sorts before
/// its final: the line is never asked for by `v2.2.0`.
pub fn crosses_2_2(release: &str) -> bool {
    at_or_past(release, HOST_ROAD_SINCE)
}

/// The first tehas release whose `bootstrap.sh` has the `plugins` part.
const PLUGINS_PART_SINCE: &str = "v2.1.0-alpha.1";

/// Whether the `bootstrap.sh` of tehas `release` has the `plugins` part: the
/// one of every 2.0 release prints its usage and exits 64 when asked for it.
fn has_plugins_part(release: &str) -> bool {
    at_or_past(release, PLUGINS_PART_SINCE)
}

/// The first tehas release that takes the adapter upstream: its plugins
/// part reads the upstream options and its settings load the four lines.
const UPSTREAM_SINCE: &str = "v2.1.0-beta.3";

/// Whether tehas `release` takes what the vendored kit's words open. The
/// words are the kit's, not the live factory's `tehas api`, so an older
/// release is taken not to, and keeps the App key path. That a release
/// takes the options does not say that it runs with them here: that is
/// [`runs_behind_gateway`]'s to answer.
pub fn takes_upstream(release: &str) -> bool {
    at_or_past(release, UPSTREAM_SINCE)
}

/// The first tehas release whose adapter host keeps its client certificate
/// and key in the machine industry makes. The machine's image writes a drop
/// in for every service that clears the unit's `LoadCredential=`; this
/// release's `bootstrap.sh` is the first to write a later one,
/// `zzzz-tehas.conf`, that says them again. Without it the adapter host
/// stops with 78 (tehas-app/tehas-industry#3264).
const BEHIND_GATEWAY_SINCE: &str = "v2.2.0-alpha.1";

/// The releases past [`BEHIND_GATEWAY_SINCE`] by their number that were made
/// before it, and whose `bootstrap.sh` writes no such drop in.
const BEHIND_GATEWAY_NOT_YET: [&str; 2] = ["v2.3.0-alpha.1", "v2.3.0-alpha.2"];

/// Whether a factory at `release` runs behind the gateway in the machine
/// industry makes. A tag that parses as no release answers false.
fn runs_behind_gateway(release: &str) -> bool {
    at_or_past(release, BEHIND_GATEWAY_SINCE) && !BEHIND_GATEWAY_NOT_YET.contains(&release)
}

/// Refuse the client pair of factory `f`, one half of it too, for `release`,
/// the tag a create or an upgrade is to put on its machine, when that release
/// has an adapter host and it does not run behind the gateway there
/// ([`runs_behind_gateway`]): every 2.1 release. Asked of that tag alone, and
/// never of the release a machine runs now, which [`upstream_push`] answers
/// for: a factory leaves such a release by an upgrade. A 2.0 release has no
/// adapter host, and it and a tag that parses as no release are given no
/// upstream and keep the App key; a move down to one is
/// [`refuse_pair_down_to_2_0`]'s. With the word closed in `words` nobody is.
pub(crate) fn refuse_pair(
    f: &settings::Factory,
    words: &[&str],
    release: &str,
) -> Result<(), String> {
    if !asks_for_the_gateway(f, words) || !has_plugins_part(release) || runs_behind_gateway(release)
    {
        return Ok(());
    }
    Err(format!(
        "{}: tehas {release} cannot run behind the gateway in the machine industry makes; v2.2.0 is the first release that can. {}",
        f.name,
        take_the_pair_out(f)
    ))
}

/// Whether factory `f` names its client pair, one half of it too, with the
/// word for the gateway open in `words`.
fn asks_for_the_gateway(f: &settings::Factory, words: &[&str]) -> bool {
    (f.adapter_client_cert.is_some() || f.adapter_client_key.is_some())
        && words.contains(&factory_api::ADAPTER_UPSTREAM)
}

/// What a refusal of the pair says to do. A factory behind the gateway
/// reaches the code host with the key its pins name until it has left, so
/// where it has pins the order is said first.
fn take_the_pair_out(f: &settings::Factory) -> String {
    let file = settings::factory_file(&f.name);
    let steps = if f.adapter_spki.is_empty() {
        format!("Take adapter_client_cert and adapter_client_key out of {file} and commit that.")
    } else {
        format!(
            "If the factory runs behind the gateway: take adapter_client_cert and adapter_client_key out of {file}, commit that, run the upgrade, and only then take adapter_spki out and commit that. If it does not: take all three out in one commit. The guide says how to see which, under \"Taking a factory off the gateway\"."
        )
    };
    format!(
        "{steps} The factory then runs on the key of the adapter's app. Or give it another tag, v2.2.0 or later, but not {}. Nothing was changed",
        BEHIND_GATEWAY_NOT_YET.join(" or ")
    )
}

/// Whether an upgrade of `f` to `release` has to know which release the
/// factory runs before [`refuse_pair_down_to_2_0`] can answer: the pair is
/// named and `release` is a 2.0 release, which reads none of it.
pub(crate) fn pair_unread_at(f: &settings::Factory, words: &[&str], release: &str) -> bool {
    asks_for_the_gateway(f, words) && is_2_0(release)
}

/// Whether `release` is a release of the 2.0 line, which has no adapter host.
fn is_2_0(release: &str) -> bool {
    queue::milestone::Tag::parse(release).is_some() && !has_plugins_part(release)
}

/// Refuse the client pair of factory `f` for an upgrade to the 2.0 release
/// `to` ([`pair_unread_at`]) from a later one, `runs`, or from none that it
/// can name: it leaves the gateway, and its own `tehas update` refuses that
/// while the pair is there. A factory that runs a 2.0 release has the key of
/// the adapter's app and is moved with the pair named, as it always was
/// (tehas-app/tehas-industry#3274).
pub(crate) fn refuse_pair_down_to_2_0(
    f: &settings::Factory,
    runs: Option<&str>,
    to: &str,
) -> Result<(), String> {
    if runs.is_some_and(is_2_0) {
        return Ok(());
    }
    Err(format!(
        "{}: tehas {to} has no way through the gateway, and the factory runs {}. {}",
        f.name,
        runs.unwrap_or("no release it can name"),
        take_the_pair_out(f)
    ))
}

/// The first tehas release whose plugins part takes the instance's
/// repository as an option of its own: the option first answers in
/// tag `v2.1.0-beta.3` on the factory's own way up. The script of
/// `v2.1.0-beta.2` still reads `do_plugins() { # <user> [--move <id>
/// <path>]` and refuses the option with 64, while beta.3's usage names
/// `[--repo <owner/name>]` and its reader takes it. A tag that parses as
/// no release answers false, keeping such a call option-free like the
/// plain one.
fn takes_repo(release: &str) -> bool {
    at_or_past(release, REPO_OPTION_SINCE)
}

/// The tag [`takes_repo`] measures against, named in the words of its
/// own comment: the first release whose script reads the option.
const REPO_OPTION_SINCE: &str = "v2.1.0-beta.3";

/// The most bytes of the machine tree's `./bootstrap.sh` the question of
/// the direct option reads: 1 MiB, ample for a file far below it (89085
/// bytes at the factory's part-E commit), read with one byte past it so a
/// longer file counts as not taking the option.
const BOOTSTRAP_READ_MAX: u64 = 1048576;

/// The question to the machine's tree, run as root with `platform` as its
/// working directory: the same tree, and the same `./bootstrap.sh`, the
/// root step runs. It reads the file refusing a link as its last part,
/// and at most [`BOOTSTRAP_READ_MAX`] plus one byte; it ends 0 when the
/// file holds a line that begins, after leading blanks, with the root
/// usage line that names `$up_usage`, and a line that begins with the
/// option list opened by the direct option, as the factory's part-E
/// bootstrap does (tehas-app/tehas-factory `bootstrap.sh`: its root usage
/// is `local usage="usage: sudo ./bootstrap.sh root <user> ...
/// $up_usage"`, and `up_usage="[--upstream direct ...`). A link, a file
/// longer than the bound, a missing file and any failed read all answer
/// that the tree does not take the option, which keeps the plain call:
/// such a `bootstrap.sh` refuses any option of the upstream's with 64.
/// The two root steps of an off-path checkout ask this one question,
/// built here alone so they cannot drift. The script ends every path
/// with an `exit` of its own, so the inverted form runs it in a
/// subshell: an `exit` inside an `if` condition would end the whole
/// shell with the script's own status and the inversion would never
/// happen. `inverted` then asks the question the other way round for
/// certain: the outer shell ends 1 when the tree takes the option, so
/// the direct step is skipped only when the tree does not take it, and
/// the plain step is skipped only when it does. A question that cannot
/// run at all does not hold, so the direct step is tried first: on a
/// part E tree it renders the unit with no upstream and the plain step
/// runs after it and changes nothing; on a tree before part E its
/// `bootstrap.sh` exits 64, the command stops there, the kept client
/// files are put back, and the plain step does not run (the comment of
/// the off-path arm says the same).
fn bootstrap_direct_probe(platform: &str, inverted: bool) -> Result<Run, String> {
    let max = BOOTSTRAP_READ_MAX.to_string();
    let plus = (BOOTSTRAP_READ_MAX + 1).to_string();
    let take = format!(
        r#"f=./bootstrap.sh
if [ -L "$f" ]; then exit 1; fi
n=$(head -c {plus} "$f" 2>/dev/null | wc -c)
if [ "$n" -gt {max} ] || [ "$n" -eq 0 ]; then exit 1; fi
if ! head -c {max} "$f" | grep -qE '^[[:blank:]]*local usage="usage: sudo \./bootstrap\.sh root <user> .*\$up_usage"$'; then exit 1; fi
if ! head -c {max} "$f" | grep -qE '^up_usage="\[--upstream direct '; then exit 1; fi
exit 0
"#
    );
    let ask = if inverted {
        format!("if ( {take}); then exit 1; else exit 0; fi")
    } else {
        take
    };
    let probe = root_ask("bash", &["-c", ask.as_str()])?;
    Ok(Run {
        cwd: Some(GuestPath::new(platform).map_err(|e| e.to_string())?),
        ..probe
    })
}

/// Whether the factory's machine is there and does not run.
fn stopped<R: Runner>(runner: &R, m: &Machine<'_>) -> Result<bool, String> {
    let state = runner.machines().state(&m.target()?);
    Ok(state.map_err(|e| format!("read the state of {}: {e}", m.name))? == Presence::Stopped)
}

/// Holds the factory's machine to its address on the bridge
/// ([`crate::address`]), which its reads over HTTPS need. Nothing else does, so
/// what stops it is said and stops no install. An upgrade has `drained` the
/// factory; a create may be of one that works, whose network nobody touches.
fn hold_address<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    m: &Machine<'_>,
    drained: bool,
    say: &mut impl FnMut(&str),
) {
    let Ok((bridge, _)) = settings::bridge::bridge(settings) else {
        return;
    };
    let name = m.name;
    let hold = || -> Result<(), String> {
        let on = m.target()?;
        if crate::address::held(&runner.machines(), &on)
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Ok(());
        }
        if !drained && !crate::lifecycle::at_rest(runner, m)? {
            return Err(format!(
                "{name} is not held to one address, since it is not drained: sudo industry \
                 factory drain {name}, then this create again, then sudo industry factory \
                 undrain {name}"
            ));
        }
        let anew = format!(
            "sudo industry factory stop {name}, sudo industry factory start {name}, then sudo \
             industry factory create {name} while it is drained"
        );
        crate::address::hold(runner, &on, bridge, &anew).map(drop)
    };
    if let Err(why) = hold() {
        say(&format!(
            "{why}. The factory works on, and its reads go as before; they cannot go over HTTPS \
             until that is done"
        ));
    }
}

/// Keep that a create's install of the factory's tag has begun, once its
/// machine is there to carry the record ([`installed`]): the create that ends
/// keeps it as done. An upgrade has kept its own before its `tehas update`.
fn begun<R: Runner>(runner: &R, f: &settings::Factory, upgrade: bool) -> Result<(), String> {
    if upgrade {
        return Ok(());
    }
    installed::write(runner, &f.name, &Install::Begun(f.tag.clone()))
}

/// `create`, and with `upgrade` a factory moved to its tag: from a
/// checkout, the checkout at the factory's tag is put in place of the one
/// on the machine; from a release, the create always installs the release
/// with its installer and runs its plugins part where the factory needs an
/// adapter host ([`plugins_due`]), and the upgrade's `tehas update --to`
/// has moved the machine already (lifecycle), so the install applies the files and runs
/// `tehas setup` again and installs nothing. With the word open the
/// upgrade gets the root step of that release
/// ([`plugins_due`]) after the client files and before the new
/// `instance.env`, and it runs only when this very run saw its own
/// `tehas update` of the tag exit 0 (`updated`): never a literal, never
/// an earlier run's answer. That step runs the tehas that
/// `~/tehas/current` points at, as the login user, so its exit is the
/// machine's own word too: it decides only when root runs the release's
/// step, never what root runs. Root runs the release the upgrade fetched
/// and checked before its bump (`checked`), from a folder only root can
/// write: the install fetches none of its own
/// (tehas-app/tehas-industry#2664). A login user who fakes the exit can
/// make root run that checked step early or again; the rest of the
/// install then goes on as it would: root still runs only industry's
/// own commands and the checked release bytes, and the user's steps
/// run that user's tehas as that user. What
/// `~/tehas/current` points at decides nothing of what root runs: the
/// link is under the factory's own home, which the login user can write;
/// its tehas runs the update whose exit tells when root runs, and root's
/// step never works from the link itself (tehas-app/tehas-industry#2667).
/// A create from a checkout off
/// the path gives its `bootstrap.sh root` the direct option when the
/// machine's own `bootstrap.sh` advertises the upstream options in root's
/// usage ([`bootstrap_direct_probe`]), and removes the client files after
/// that step.
/// An install that went well may still answer with words: the plugins of the
/// settings that the factory does not run now, each with the reason.
#[allow(clippy::too_many_arguments)]
pub fn install<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    name: &str,
    // An upgrade's install starts no timer or path: the upgrade starts
    // them once its drain is cleared ([`start_timers`]).
    upgrade: bool,
    // Whether this very run saw its own `tehas update` of the factory to
    // its tag exit 0: the only thing that lets the upgrade's root step
    // run, and never an earlier run's answer nor a mark left on the
    // drain. A resumed upgrade runs that update again and passes this
    // run's own exit of it (lifecycle). A create passes false: its
    // installer, not an update, brings the machine to the tag.
    updated: bool,
    industry_version: &str,
    // The fifth line of the adapter upstream's block, from the upgrade's
    // road gate before its bump: `Some` with the answer, `Some(None)`
    // when the gate found no push owed the line, which beside an open
    // gate of this install the install refuses. `None` is the create's
    // and a checkout upgrade's: the road's calls are asked here instead.
    bot_login: Option<Option<&str>>,
    // The folder holding the release this run fetched and checked before
    // its bump: the only bytes an upgrade's root step works from. The
    // create passes `None` and fetches its own, into a folder of this
    // install's own; an upgrade whose root step has no folder in front of
    // it refuses rather than fetching after the drain
    // (tehas-app/tehas-industry#2664).
    checked: Option<&Path>,
    // The Apps the upgrade read before its bump: the pushes take them
    // from it and ask GitHub nothing. `None` is the create's own: it
    // reads the Apps here, before anything is touched. An upgrade from a
    // checkout passes it too where the factory acts as industry's app: no
    // one is asked then whose key it holds.
    apps: Option<&FactoryApp>,
    say: &mut impl FnMut(&str),
) -> Result<Option<String>, String> {
    let ask = Installs {
        repo,
        secrets,
        name,
        upgrade,
        updated,
        industry_version,
        bot_login,
        checked,
        apps,
        replaces: None,
    };
    install_as(runner, settings, ask, say)
}

/// What [`install`] is asked, by its names there, and whether the factory's key
/// is replaced ([`How::replaces`]).
#[derive(Clone, Copy)]
struct Installs<'a> {
    repo: &'a Path,
    secrets: &'a Path,
    name: &'a str,
    upgrade: bool,
    updated: bool,
    industry_version: &'a str,
    bot_login: Option<Option<&'a str>>,
    checked: Option<&'a Path>,
    apps: Option<&'a FactoryApp>,
    replaces: Option<&'a std::cell::Cell<bool>>,
}

/// [`install`], as `ask` says.
fn install_as<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    ask: Installs<'_>,
    say: &mut impl FnMut(&str),
) -> Result<Option<String>, String> {
    let Installs {
        repo,
        secrets,
        name,
        upgrade,
        updated,
        industry_version,
        bot_login,
        checked,
        apps,
        replaces,
    } = ask;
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
    let size = &f.limits;
    let settings::Backend::Incus {
        user,
        image,
        source,
        ..
    } = &settings.backend;
    pool_has_servers(settings, f)?;
    let models = settings::view::models(settings, f)?;
    let gateway_providers = match &models {
        Some(text) => Some(providers(text)?),
        None => None,
    };
    let repo_env = f.dir.join("instance.env");
    // The repository's copy with the lines [models] adds: what the factory
    // reads, and what tehas setup is given its model from.
    let repo_text =
        std::fs::read_to_string(&repo_env).map_err(|e| format!("{}: {e}", repo_env.display()))?;
    let model_lines = settings.model_lines(f)?;
    // The settings hold the yes (#3232): a listed plugin is on only where
    // its entry names the factory. The push is held to the vendored kit's
    // words, as to its settings rules, not to the live factory's `tehas api`:
    // while the kit's words lack the fleet word no factory gets a line.
    // Their versions are held to their commits by the command, a create's or
    // an upgrade's, before it asks for a drain or makes one.
    let words = runner.kit_words();
    let plugin_lines = plugin_push(settings, f, &words)?;
    // The upstream, held to the same words: with the word open and no
    // upstream to give, the create stops here, before anything is asked or
    // touched (AGENTS.md rule 2). The pair goes only to a factory whose tag
    // takes it. With the pair the factory reaches the gateway, which holds
    // the App key, so the factory is given none.
    let upstream = upstream_push(settings, f, &words, &f.tag)?;
    let gives_key = upstream.is_none();
    let env_text = settings::view::with_lines(&repo_text, &model_lines);
    let all_tokens = tokens(secrets, repo, name)?;
    // What is refused stops the command before it touches a machine or
    // GitHub.
    let refused = settings::refused_secrets(&all_tokens);
    if !refused.is_empty() {
        return Err(refused.join("\n"));
    }
    // A create's reads of the code host, up to the release below, all come
    // before its first change on the machine: a failure that passes is asked
    // again. An upgrade's install runs after the drain and asks once.
    let mut reads = if upgrade {
        FirstReads::once(runner)
    } else {
        FirstReads::before_a_change(runner)
    };
    // The key is checked before anything is touched: a bad one would stop at
    // tehas setup, after the machine.
    let borrowed;
    let apps = match apps {
        Some(a) => a,
        None => {
            borrowed = reads.ask(say, || {
                FactoryApp::of(runner, settings, f, &f.tag, &all_tokens)
            })?;
            &borrowed
        }
    };
    let app = apps.app.clone();
    let how = How {
        units: !upgrade,
        release: &f.tag,
        replaces,
    };
    if replaces.is_some() {
        // The bytes that are pushed below, and no second read of the secrets:
        // what is set there from now on is of the next run.
        say("ask the code host for a token with the new key, before anything is changed");
        let pushed = pem_to_base64(&app.pem);
        reads.ask(say, || {
            crate::releases::key_gets_a_token(runner, f, app.id, &pushed)
        })?;
    }
    // The road's two calls, before the first write anywhere: the App's
    // facts, then one token as the proof. The create asks them here, as
    // every other read of the create is; the upgrade asked them before
    // its bump and carries the answer to both pushes (#2667). The unit
    // stands on both sides now: the gateway answers its own App fact, so
    // the create and the upgrade read this question as answered.
    let asked = match bot_login {
        Some(asked) => asked.map(str::to_owned),
        // Two tellings, never both at once. Where the opener saw the row
        // and its sockets standing and the road still refused, the row,
        // the certificate and the unit stand, written by the host's
        // prepare before this command asked anything, and the next run
        // takes them as they are. Where the opener answered that no row
        // stands or its sockets never came up (its UNITS refusal), the
        // create says the thing to do instead: this command writes
        // nothing of the three, sudo industry init --units-only does.
        None if upstream.is_some() => Some(
            reads.ask(say, || crate::releases::road_gate(runner, &f.repo)).map_err(|e| {
                match e.strip_prefix(port_site::sites::UNITS) {
                    Some(rest) => format!(
                        "{rest}. Make the row and the units stand with sudo industry init --units-only, then run the command again."
                    ),
                    // The vetted entry that marks no origin a credential
                    // may ride is refused before the sockets were looked
                    // at: it carries neither telling, for a new run
                    // changes nothing there and nobody has seen the units
                    // stand.
                    None if e.contains("marks no origin a credential may ride") => e,
                    None => format!(
                        "{e}. The row, the certificate and the unit stand; the next run takes them as they are."
                    ),
                }
            })?,
        ),
        None => None,
    };
    // The fifth line goes with the four only when the kit's words open
    // the word that loads it and the factory's release reads it; and the upgrade's gate and this install's
    // may not disagree, for nothing here can say which side is wrong.
    let writes_line =
        upstream.is_some() && words.contains(&crate::releases::LOGIN_WORD) && takes_login(&f.tag);
    let bot_login = match (&asked, writes_line) {
        (None, true) => {
            return Err(format!(
                "{name}: this install is to write the adapter upstream's lines with the \
                 login's word open, and the upgrade passed that no push was to write the \
                 login's line: the two gates disagree, and nothing was pushed"
            ));
        }
        (Some(login), true) => Some(login.as_str()),
        _ => None,
    };
    // The copy pushed as instance.env, made before anything is asked or
    // touched: a line of the factory's own it refuses stops the create.
    let env_with = |plugins: &[(String, String)]| {
        settings::view::instance_env(
            &repo_text,
            &settings::view::Pushed {
                models: &model_lines,
                app_id: app.id,
                // The release this install puts in place, and the one that
                // reads the copy from then on.
                adapter_app_id: takes_adapter_app_id(&f.tag),
                millwright: apps.millwright.as_deref(),
                concurrency: size.concurrency,
                slice_containers: f.cycles,
                plugins,
                upstream: upstream.as_ref().map(|u| &u.lines),
                bot_login,
            },
        )
        .map_err(|e| format!("{}: {e}", repo_env.display()))
    };
    let pushed_env = env_with(&plugin_lines)?;
    let tokens = env_tokens(
        settings,
        name,
        &all_tokens,
        gateway_providers.as_deref(),
        industry_version,
        &words,
    )?;
    let mcp = mcp_readers(settings, name);
    let instance_files = settings::view::files(f, true);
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
    let env = Secret::new(tokens);
    let models_file = match &models {
        Some(text) => {
            let path = work.0.join(settings::MODELS);
            std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            Some(path)
        }
        None => None,
    };
    if gives_key && app.pem.is_empty() {
        // The answer this run holds came from the gateway road, which
        // reads no key: a push that now wants one contradicts it, and
        // nothing goes to the machine (AGENTS.md rule 2).
        return Err(format!(
            "{name}: the push owes the machine a key of the adapter's app, and this run holds none: \
             the factory is on the gateway road and its settings name no adapter upstream"
        ));
    }
    let app_key = gives_key.then(|| Secret::new(app.pem.clone()));
    if replaces.is_some() {
        let Some(pem) = &app_key else {
            return Err(format!(
                "{name}: it is behind the gateway and holds no key of the adapter's app, so there \
                 is none to replace: nothing was changed"
            ));
        };
        // Said, and no more: the key goes in whatever the machine answers.
        let ids = ids(runner, &m)?;
        say(&match app_key::beside(runner, &m, ids, &f.tag, pem) {
            app_key::Beside::Same => {
                "the factory says it holds this key already: it is put in place again".to_owned()
            }
            app_key::Beside::Other => {
                "the key file of the factory holds other bytes than this key: it is replaced"
                    .to_owned()
            }
            app_key::Beside::Missing => {
                "the factory holds no key: tehas setup installs this one".to_owned()
            }
            app_key::Beside::NotKnown(why) => format!(
                "whether the factory holds this key already is not known ({why}): it is put in place"
            ),
        });
    }
    // The client's certificate as read and checked, staged before the machine
    // is touched, and its key from memory: the bytes the machine is given are
    // the bytes the settings checked against the pins.
    let client_files = match &upstream {
        Some(u) => {
            let cert = work.0.join("client.pem");
            write_private(&cert, &u.cert)?;
            Some((u, cert))
        }
        None => None,
    };
    let client = match &client_files {
        Some((upstream, cert)) => UpstreamClient::On { upstream, cert },
        None if words.contains(&factory_api::ADAPTER_UPSTREAM) => UpstreamClient::Off,
        None => UpstreamClient::Closed,
    };
    let instance_env_file = work.0.join("instance.env");
    // Written once the platform is at hand and before the machine is
    // touched.
    let write_instance_env = |text: &str| {
        std::fs::write(&instance_env_file, text)
            .map_err(|e| format!("{}: {e}", instance_env_file.display()))
    };

    // The repository the settings loaded and checked with every other
    // value, not a second, lenient read of the file: the repository the
    // labels pass makes tehas's labels on.
    let labels_repo = settings::instance_in_env(&env_text).repo;
    match source {
        settings::Source::Checkout { platform } => {
            let checkout = work.0.join("platform");
            say(&format!("clone the platform at {}", f.tag));
            let checkout_text = checkout.display().to_string();
            let words = argv_owners::git_argv(&[
                "clone",
                "--quiet",
                "--branch",
                &f.tag,
                "--",
                platform,
                &checkout_text,
            ]);
            let clone = strings(&words[1..]);
            let out = runner
                .run(words[0], &clone)
                .map_err(|e| format!("clone the platform: {e}"))?;
            if !out.ok() {
                return Err(format!("clone the platform: {}", out.failure()));
            }
            write_instance_env(&pushed_env)?;
            if !upgrade {
                not_an_annexs(runner, name)?;
            }
            resize(runner, &m, say)?;
            run_steps(runner, &machine_steps(&m)?, say)?;
            hold_address(runner, settings, &m, upgrade, say);
            begun(runner, f, upgrade)?;
            let ids = ids(runner, &m)?;
            run_steps(runner, &machine_extra_steps(&m, ids, &f.machine)?, say)?;
            if !upgrade && client.on() {
                // On the adapter upstream's path the factory is given no
                // App key, so its cycles could not make the labels they
                // read: industry's own agent makes them here, from a
                // checkout, before the install pushes any file and runs
                // `bootstrap.sh root`. From a release they are made
                // after its installer and before `tehas setup`; both
                // orders are before any cycle can run.
                let table = crate::releases::checkout_labels(&checkout)?;
                crate::releases::prepare_labels(runner, &labels_repo, &table)?;
            }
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
                app_key: app_key.as_ref(),
                upstream: client,
                mcp,
            };
            apply(runner, &m, ids, &src, None, how, say)?;
            if !upgrade && client.on() {
                // After the install, which set the instance up: the labels
                // made above are pinned only by the factory's own command.
                pin_labels(runner, &m, ids, "create", say)?;
            }
            if words.contains(&factory_api::PLUGIN_FLEET) && !plugin_lines.is_empty() {
                say(&format!(
                    "{name} runs from a checkout: its settings name its plugins now, and only \
                     `tehas update` as its own user puts them in or takes one off"
                ));
            }
            Ok(None)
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
            // On the upstream path setup is given no key, and so no app:
            // tehas setup takes the two together, and instance.env names
            // the app still.
            let setup = Setup {
                endpoint: endpoint(&models_text, &instance.provider)?,
                app_key: gives_key.then(|| app_key_for_setup(user)),
                app_id: Some(app.id),
                instance,
            };
            // The kind of run this is decides what of the release runs,
            // and what root runs after it: the bytes of that step are
            // the release this run fetched and checked, never
            // `~/tehas/current`, a link under the factory's own home
            // that its login user can write
            // (tehas-app/tehas-industry#2667). What this run saw its own
            // `tehas update` exit decides only when root runs that step:
            // the update is the login user's own tehas, so its exit is
            // the machine's word too, and a login user who fakes it can
            // bring the checked step early or again; the rest of the run
            // then goes on as it would: root still runs only industry's
            // own commands and the checked release bytes, the user's
            // own steps run that user's tehas as that user, and the
            // tag reported is that machine's own answer.
            // The create always installs the release; the installer
            // makes the user, prepares
            // the machine with that release's `bootstrap.sh`, root's unit
            // among its work, and a rerun over an installed release is
            // what the vendored script is built for. The upgrade installs
            // nothing: its update moved the machine, and the root step
            // renders the root's unit from the release.
            let host_road = crosses_2_2(&f.tag);
            let plugins = install_plugins(upstream.as_ref(), &words, &f.tag, upgrade);
            if upgrade && plugins.is_some() && !updated {
                return Err(format!(
                    "the upgrade ran no `tehas update` of {name} to {} that exited 0: \
                     root runs no step of the release",
                    f.tag
                ));
            }
            if upgrade && plugins.is_some() && checked.is_none() {
                return Err(format!(
                    "the upgrade of {name} fetched and checked no release of {} before its \
                     bump: this install fetches none of its own",
                    f.tag
                ));
            }
            // The repository the plugins call is given, from the HOST's
            // settings of the factory ([`settings::Factory::repo`]): never
            // what the machine's own record of the setting says, a file
            // the factory's user can write (the demand of the comment on
            // [`plugins_due`]).
            // The adapter host unit that would otherwise carry it is what
            // the call exists to make, and an instance coming from 2.0 has
            // none either, so the script's `plugin_plan` refuses the call
            // without a repository in every mode, upstream or not
            // (tehas-app/tehas-industry#2803). A release that takes the
            // option is given it wherever its call runs; one before the
            // option refuses it with 64 and is given none
            // ([`takes_repo`]). A factory whose settings name none is
            // refused here, with its name, before anything is pushed.
            let repo = if plugins.is_some() && takes_repo(&f.tag) {
                if f.repo.trim().is_empty() {
                    return Err(format!(
                        "{name}: its settings name no TEHAS_REPO, so the plugins call of \
                         release {} cannot be given the instance's repository",
                        f.tag
                    ));
                }
                Some(f.repo.as_str())
            } else {
                None
            };
            // The create's own copy of the release, fetched and checked
            // here over the bytes as they were downloaded: its sum, its
            // signature and the installer taken out of it. The installer
            // and the root step work from the same file; no second read
            // of another one. The release is read as a stranger through
            // the child host of the adapter release the pin names: the
            // release repository is public, and no credential travels
            // with the read. An upgrade carries the folder its own run
            // made before the bump, and downloads nothing here
            // (tehas-app/tehas-industry#2664).
            let work_dir = work.0.join(RELEASE_FOLDER);
            let dir: &Path = if upgrade {
                checked.unwrap_or(&work_dir)
            } else {
                std::fs::create_dir(&work_dir)
                    .map_err(|e| format!("{}: {e}", work_dir.display()))?;
                fetch_release(runner, release_repo, &f.tag, &work_dir, &mut reads, say)?;
                &work_dir
            };
            write_instance_env(&pushed_env)?;
            if !upgrade {
                not_an_annexs(runner, name)?;
            }
            // A stopped machine says nothing of its factory, whose timers
            // start with it: the drain that the restart of the user's manager
            // takes is asked of it as soon as it runs, before the installer
            // (tehas-app/tehas-industry#3219).
            // Nor which release is in use there ([`newer_ahead`]), which is
            // asked first: a refusal then leaves no record of an install.
            let unasked = !upgrade && stopped(runner, &m)?;
            resize(runner, &m, say)?;
            run_steps(runner, &machine_steps(&m)?, say)?;
            if unasked {
                let changed = format!(
                    "nothing was installed, and the machine, which was stopped, runs now (sudo \
                     industry factory stop {name} stops it)"
                );
                let newer = newer_on(runner, &m, &f.tag);
                if let Some(runs) = newer.map_err(|e| format!("{name}: {changed}: {e}"))? {
                    let said = crate::lifecycle::says_it_runs(runner, &m);
                    let said = said.as_deref();
                    if said != Some(f.tag.as_str()) {
                        return Err(no_create_back(name, &f.tag, &runs, said, &changed));
                    }
                }
                if plugins.is_some() {
                    crate::lifecycle::started_takes_a_drain(runner, settings, &m)?;
                }
            }
            hold_address(runner, settings, &m, upgrade, say);
            begun(runner, f, upgrade)?;
            // The installer refuses a credential file that is not there,
            // so on the upstream's path the client's files go on first,
            // and anything that fails after puts them back.
            let first = client.on();
            if first {
                client_before_installer(runner, &m, client, upgrade, say)?;
            }
            // Once the root step succeeded, the root's unit carries what
            // the release rendered, and a later failure puts back the files
            // and the lines but not the unit: the error says so.
            let rendered = std::cell::Cell::new(false);
            let plugins_ran = std::cell::Cell::new(false);
            // On the upstream's path, and off it for a release of the 2.2
            // line, the create runs the release's plugins part itself,
            // which the installer's bootstrap work leaves out,
            // and it runs inside the apply below: the pushes there make the
            // instance directory and put its pointer where that bootstrap
            // looks it up, so a plugins part run before them found no
            // instance at all and ended green having installed nothing, and
            // `tehas setup` was left with no adapter host to mint its token
            // through (tehas-app/tehas-industry#2803). The call is the
            // upgrade's own, proven shape: plugins_step unpacks a fresh
            // root's own copy of the release this run fetched and checked,
            // checks it root's alone and removes it after, with the
            // upstream values the run already derives for the factory, or
            // none. A failure of the part puts the pushed files back as a
            // failure of the pushes themselves does.
            let plugins_run = if upgrade {
                None
            } else {
                plugins.map(|p| PluginsRun {
                    dir,
                    tag: &f.tag,
                    p,
                    repo,
                    rendered: &rendered,
                    ran: &plugins_ran,
                })
            };
            let ready = (|| {
                if upgrade {
                    // After the client's files, which the plugins slice
                    // refuses to be without, and before the new lines.
                    if let Some(p) = plugins {
                        plugins_step(
                            runner,
                            &m,
                            &PluginsRun {
                                dir,
                                tag: &f.tag,
                                p,
                                repo,
                                rendered: &rendered,
                                ran: &plugins_ran,
                            },
                            say,
                        )?;
                        if first || host_road {
                            // The root step has just put the factory's
                            // user in the instance group, which alone may
                            // open the adapter host's sockets of the
                            // instance. The user's own systemd manager
                            // keeps the groups it started with, so its
                            // units (the dispatcher, the cycles, the MCP
                            // server and the plugin gate) reach none of
                            // them until it runs again (#2682). It runs
                            // before the ids are asked and before any step
                            // runs as the user. A create does the same
                            // after its own plugins part ([`apply`]).
                            restart_user_manager(runner, &m, say)?;
                        }
                    }
                } else {
                    release_install(runner, &m, dir, &f.tag, upstream.as_ref(), say)?;
                }
                let ids = ids(runner, &m)?;
                // Until the end of this push the factory keeps the plugins it
                // runs: its own update alone puts one in or takes one off.
                // Asked here, where the machine runs and has its release, and
                // before its settings change.
                let running = if words.contains(&factory_api::PLUGIN_FLEET) {
                    let running =
                        crate::incus::factory::read_before_push(runner, (settings, f), &m, ids)?;
                    let lines = finish::as_it_runs(settings, f, &running)?;
                    write_instance_env(&env_with(&lines)?)?;
                    Some(running)
                } else {
                    None
                };
                let pushed = std::fs::read_to_string(&instance_env_file)
                    .map_err(|e| format!("{}: {e}", instance_env_file.display()))?;
                factory_settings_check(runner, &m, ids, &f.tag, &pushed, say)
                    .map_err(|e| format!("{}: {e}", repo_env.display()))?;
                if pushed != pushed_env {
                    // The lines the end of this push writes.
                    factory_settings_check(runner, &m, ids, &f.tag, &pushed_env, say)
                        .map_err(|e| format!("{}: {e}", repo_env.display()))?;
                }
                run_steps(runner, &machine_extra_steps(&m, ids, &f.machine)?, say)?;
                Ok((ids, running))
            })();
            let after_root = |e: String| {
                if rendered.get() {
                    // What the create's own plugins call installed stands
                    // with the unit it rendered until a run puts it right:
                    // the words say exactly what is left, so a stopped
                    // create never hides an adapter host and an operator
                    // nobody asked for (tehas-app/tehas-industry#2803).
                    let left = if plugins_ran.get() {
                        ", and the plugins part has left the adapter host and the operator installed, with their units"
                    } else {
                        ""
                    };
                    let unit = format!(
                        "; the root's unit carries what the plugins slice of tehas {} rendered{left} until the create or upgrade is run again, which puts it right",
                        f.tag
                    );
                    before_next(&e, &unit)
                } else {
                    e
                }
            };
            let (ids, running) = match ready {
                Ok(ready) => ready,
                Err(e) if first => {
                    return Err(after_root(client_put_back(
                        runner, &m, client, upgrade, e, say,
                    )));
                }
                Err(e) => return Err(after_root(e)),
            };
            if !upgrade && client.on() {
                // The same call as the checkout's arm, whose order it
                // differs from in its place alone: here, from a release,
                // after its installer and before `tehas setup` runs; from
                // a checkout, before the install. Both are before any
                // cycle can run. The client's files are on the machine
                // since before the installer, so a failure here puts them
                // back, as every later failure does.
                // The table of the release the installer just put in
                // place, which may name labels the pin's does not.
                let made = release_labels(dir, &f.tag).and_then(|table| {
                    crate::releases::prepare_labels(runner, &labels_repo, &table)
                });
                match made {
                    Ok(()) => {}
                    Err(e) if first => {
                        return Err(after_root(client_put_back(
                            runner, &m, client, upgrade, e, say,
                        )));
                    }
                    Err(e) => return Err(after_root(e)),
                }
            }
            let src = Sources {
                from: From::Release { setup: &setup },
                instance: &f.dir,
                instance_files: &instance_files,
                instance_env: &instance_env_file,
                models: models_file.as_deref(),
                instance_dir: &instance_dir,
                env: &env,
                app_key: app_key.as_ref(),
                upstream: client,
                mcp,
            };
            apply(runner, &m, ids, &src, plugins_run, how, say).map_err(after_root)?;
            if !upgrade && client.on() {
                // After `tehas setup`, which set the instance up: the
                // labels made above are pinned only by the factory's own
                // command.
                pin_labels(runner, &m, ids, "create", say).map_err(after_root)?;
            }
            // Once, after the setup of its own create, the factory is
            // asked whether its record holds the project's id, the
            // answer it gives ending the command with the line naming
            // what to run (tehas-app/tehas-factory#5226). The upgrade
            // asks after its update instead (lifecycle).
            if !upgrade
                && let Some(line) =
                    crate::lifecycle::project_record(runner, &m, ids, name, &f.repo, false)
            {
                say(&line);
                return Err(after_root(line));
            }
            if let Some(running) = &running {
                let entry = crate::releases::vetted_entry()?;
                let mut host = floor::Host {
                    r: runner,
                    m: &m,
                    ids,
                    root: entry.git_root.as_deref(),
                    tag: &f.tag,
                    env: &env_with,
                    file: &instance_env_file,
                    say,
                };
                return match finish::finish(&mut host, settings, f, running, upgrade) {
                    // Its plugins are off for the move, and this was what
                    // switches them on: the factory is not to run without.
                    Err(why) if upgrade && runner.interrupted() => {
                        Err(format!("interrupted while its plugins were put in: {why}"))
                    }
                    done => Ok(done.err()),
                };
            }
            Ok(None)
        }
    }
}

/// The step that puts `file` on the machine as the factory's `instance.env`.
pub(crate) fn push_env(m: &Machine<'_>, file: &Path) -> Result<Step, String> {
    let to = format!("{}/instance.env", instance_on_machine(m.user));
    push_private(m, "push instance.env", file, &to)
}

/// Runs the factory's own update to `tag`, the release it has: its plugins
/// are fetched, put in and taken away as its settings say.
pub(crate) fn update_at<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tag: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let home = m.home();
    let update = factory_api::factory::update_args(tag).join(" ");
    let script = crate::incus::factory::tehas_script(&home, &update);
    let what = format!("put the plugins in place (tehas {update})");
    let step = as_user(m, ids, &home, &what, &["bash", "-c", &script])?
        .within(crate::bounds::INSTALL_BOUND)?;
    run_steps(runner, &[step], say)
}

/// How long `tehas labels` may take: a read of the repository's labels, a
/// write for each one it lacks and a second read.
const LABELS_BOUND: Duration = Duration::from_secs(10 * 60);

/// Pin the factory's labels once industry has made them on the adapter
/// upstream's path: `tehas labels` as the factory's user, with its `env.sh`
/// and so the instance as tehas's own commands get them. On that path the
/// factory's own install and update leave the labels, and so their pins,
/// to industry; with no pin of the ready label the factory's credit judge
/// refuses every application of it and starts no work. Its exit 0 means
/// every granting label is pinned (the factory saves each pin before it
/// returns), so industry reads none of its files (AGENTS.md rule 1). A
/// `tehas labels` that does not exit 0 (78 when its tickets handle cannot
/// open or its pins cannot be read, 1 otherwise), or does not end within
/// [`LABELS_BOUND`], stops the command with what to run: it never ends as
/// if the factory could start work. Every release that takes the
/// upstream pins in `tehas labels` (from v2.1.0-beta.3, [`takes_upstream`]),
/// so it runs wherever industry made the labels. `verb` is the command a
/// person runs again: `create` or `upgrade`.
pub(crate) fn pin_labels<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    verb: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    use factory_api::factory::labels_args;
    use queue::ticket::READY;
    let (name, user) = (m.name, m.user);
    let home = m.home();
    let stop = |why: String| {
        format!(
            "{name}: its labels are made, but {why}: its credit judge refuses every {READY} \
             until the factory pins it, so no work starts and the {verb} \
             did not finish. Run `tehas labels` as {user} on the machine of {name} and see that \
             it exits 0, or run `industry factory {verb} {name}` again"
        )
    };
    say("pin the labels (tehas labels)");
    let script = crate::incus::factory::installed_tehas_script(&home, &labels_args().join(" "));
    let run = ended_at(
        m.user_run(ids, &home, &["bash", "-c", &script])?,
        LABELS_BOUND,
    );
    let ran = m
        .exec(runner, &run)
        .map_err(|e| stop(format!("`tehas labels` could not run ({e})")))?;
    if !ran.ended.ok() {
        return Err(stop(format!(
            "`tehas labels` did not pin them ({})",
            ran.failure()
        )));
    }
    say("the labels are pinned: `tehas labels` exited 0");
    Ok(())
}

/// Write `bytes` to a new file at `path` only its owner can read. An error
/// names the path, never the bytes.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|e| format!("{}: {e}", path.display()))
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
/// comes before, so the console is asked for the verb itself. Every tehas
/// from [`factory_api::LOWEST`] has it (feature `settings-rules`), and any
/// failure to answer is refused (AGENTS.md rule 2).
pub fn factory_settings_check<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tag: &str,
    pushed: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    use factory_api::settings_rules::{
        CONSOLE, Rules, rules_args, valid_answers, valid_args, valid_input,
    };
    let console = format!("{}/{CONSOLE}", m.current());
    let home = m.home();
    let run = |what: &str, args: Vec<String>| {
        let mut cmd = vec![console.as_str()];
        cmd.extend(args.iter().map(String::as_str));
        m.user_run(ids, &home, &cmd)
            .map_err(|e| format!("{what}: {e}"))
    };
    let asked = "ask tehas for its settings rules";
    let out = m.ask_in(runner, asked, &run(asked, rules_args())?)?;
    let rules = Rules::read(&out).map_err(|e| format!("{asked}: {e}"))?;
    let values: std::collections::BTreeMap<String, String> =
        settings::env_assignments(pushed).into_iter().collect();
    let mut refused: Vec<String> = rules
        .unset_required(&values)
        .into_iter()
        .map(|name| format!("{} is not set", word(name)))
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
    let checked = "check instance.env with tehas's rules";
    let mut check = run(checked, valid_args())?;
    // The console checks a path against the factory's trees only when it is
    // told them, and it is told them on its own environment.
    for (name, path) in &trees {
        let name = EnvName::new(name).map_err(|e| format!("{checked}: {e}"))?;
        check.env.push((name, path.clone()));
    }
    // Names and values joined by NULs, all from `&str`: text, which
    // redact's Secret holds.
    let input =
        String::from_utf8(input).map_err(|_| format!("{checked}: the input is not text"))?;
    check.stdin = Some(Secret::new(input));
    let out = m.ask_in(runner, checked, &check)?;
    let answers = valid_answers(&out, pairs.len()).map_err(|e| format!("{checked}: {e}"))?;
    for ((name, _), why) in pairs.iter().zip(answers) {
        if let Some(why) = why {
            refused.push(format!("{name}: {}", quoted(&why)));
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
        None => match pushed
            .get("TEHAS_REPO")
            .filter(|r| queue::login::is_repo(r))
        {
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

/// The keys a shipped build trusts for a tehas release: the vendored key
/// the binary carries, [`RELEASE_KEY`], and nothing else. A constant so
/// the law under it holds at compile time, in every build that ships.
const SHIPPED_TEHAS_KEYS: &[&str] = &[RELEASE_KEY];

/// Whether two texts hold the same bytes, written for the law under it:
/// `==` on `&str` does not run in a constant.
#[cfg(not(feature = "fakes"))]
const fn same_text(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// The law of the shipped key list, checked by the compiler in every
/// build without `fakes`: the list holds exactly one key, and that key is
/// [`RELEASE_KEY`]. A second key added to it, or the vendored key dropped
/// from it, stops a release build. A test could not hold this law: the
/// crate's own dev-dependency turns `fakes` on for every test build, so
/// only a build that ships ever sees the list without the fixture key.
#[cfg(not(feature = "fakes"))]
const _: () = {
    assert!(
        SHIPPED_TEHAS_KEYS.len() == 1,
        "a shipped build trusts one key, the vendored one"
    );
    assert!(
        same_text(SHIPPED_TEHAS_KEYS[0], RELEASE_KEY),
        "the key a shipped build trusts is the vendored one"
    );
};

/// The keys [`fetch_release`] trusts for a tehas release, in the order it
/// tries them. The compile time law above holds [`SHIPPED_TEHAS_KEYS`] to
/// exactly [`RELEASE_KEY`], and this body returns that constant mapped
/// and nothing else, one expression with no list to grow.
#[cfg(not(feature = "fakes"))]
fn trusted_tehas_keys() -> Vec<String> {
    SHIPPED_TEHAS_KEYS
        .iter()
        .map(|key| (*key).to_owned())
        .collect()
}

/// The same constant under the `fakes` feature, with the seeded fixture
/// key of the tests pushed after it, so a test can build a release
/// without tehas's private key. This body exists only under the feature.
#[cfg(feature = "fakes")]
fn trusted_tehas_keys() -> Vec<String> {
    let mut keys: Vec<String> = SHIPPED_TEHAS_KEYS
        .iter()
        .map(|key| (*key).to_owned())
        .collect();
    keys.push(crate::layout::tehas_fixture_key());
    keys
}

/// Download the release and check it in process, stopping when the release
/// lacks one of the three tarball files, when its SHA-256 is not the one its
/// `.sha256` names, when its signature does not hold against a key from
/// [`trusted_tehas_keys`], or when the checked tarball holds no installer: a
/// release of that shape cannot make a factory this way. It runs before
/// any machine is touched: on a create, so nothing is pushed; on an
/// upgrade, before the bump and the drain, so a refusal leaves
/// `factory.toml` as it was and the factory undrained
/// (tehas-app/tehas-industry#2664). No key file is read and none is written: the
/// check is given the vendored text directly, and never a key from the
/// download. Under the `fakes` feature the seeded fixture key of the tests
/// holds beside the vendored one, so a test can build a release without
/// tehas's private key; a shipped binary builds without the feature and only
/// the vendored key holds. The create calls it before any machine is
/// touched; the upgrade calls it before its bump and drain, and its
/// install works from those bytes (tehas-app/tehas-industry#2664). The
/// installer root later runs is the member
/// `host/release/install` of the checked tarball, written beside the
/// downloaded files: never a loose file from the download. The release is
/// read through the child host of the adapter release the pin names, on
/// the one site the runner opens for the repository: the stranger first,
/// and only where the stranger is not shown the repository, the one
/// files-scoped token of that repository, held inside the lent child for
/// this read alone. The eye that answered decides the actor of every call
/// of the fetch, and one eye alone; no row is opened, no gateway is
/// asked and the App's key is never read here. A fetch
/// that ends by naming its own failure takes the staging folder with it.
/// A fetch killed outright names no failure and keeps its folder: the
/// run made it, and no later run reuses it, each new run minting a
/// scratch of its own; what the killed run left lies there until a
/// person clears it. `reads` says how often a read that fails for a
/// passing cause is asked: the site is opened again only while none stands,
/// since the files token of a repository comes once a minute.
pub(crate) fn fetch_release<R: Runner>(
    runner: &R,
    repo: &str,
    tag: &str,
    dir: &Path,
    reads: &mut FirstReads<'_, R>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let what = format!("download tehas {tag} from {repo}");
    say(&what);
    // One child for the whole fetch: the runner asks through the pinned
    // adapter host for this repository and hands its peer over once,
    // naming which eye answered. The laws stand in for the child at this
    // same seam, handing a scripted site and the eye it stands for.
    let (site, shown) = reads.ask(say, || runner.release_site(repo))?;
    let read = read_release(&site, shown, repo, tag, dir, reads, say);
    if read.is_err() {
        // The fetch named its own failure, so the staging folder goes
        // whole: a second create beside a dead first one meets no half
        // where it looks. A fetch killed outright never reaches this
        // arm and leaves its folder standing.
        let _ = std::fs::remove_dir_all(dir);
    }
    read
}

/// The fetch and the checks, in this order, none weaker: the three names
/// of the release, the downloads with their byte bounds and staging, the
/// checksum against the named sum, the signature with the compiled-in
/// key, and the installer out of the checked tarball. Every read goes out
/// as `by`, the one eye the asking answered ([`crate::releases::files_actor`]),
/// and never as the other: the stranger's child is asked as a stranger,
/// the lent child only with the handle of the files token it holds.
/// [`fetch_release`] holds the site across the
/// whole and removes the staging folder when this ends in Err.
fn read_release<R: Runner>(
    site: &std::sync::Arc<dyn tehas_ports::Site>,
    shown: bool,
    repo: &str,
    tag: &str,
    dir: &Path,
    reads: &mut FirstReads<'_, R>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let what = format!("download tehas {tag} from {repo}");
    // The eye that answered alone decides the actor of every call made
    // here: the stranger's child as Anonymous, the lent child only as
    // the files scope of the one token it holds. A refusal of the lent
    // eye is never followed by a try as a stranger.
    let by = crate::releases::files_actor(shown);
    let carried = reads
        .ask(say, || {
            crate::releases::release_files_as(site, by.clone(), repo, tag)
        })
        .map_err(|e| format!("{what}: {e}"))?;
    let wanted = release_files(tag);
    let missing: Vec<&str> = wanted
        .iter()
        .filter(|f| !carried.contains(f))
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "the release {tag} of {repo} lacks {}; industry installs from a release tarball with its sum and signature",
            missing.join(", ")
        ));
    }
    reads
        .ask(say, || {
            crate::releases::download_release_as(site, by.clone(), repo, tag, &wanted, dir)
        })
        .map_err(|e| format!("{what}: {e}"))?;
    // The key is industry's own: the vendored text the binary carries,
    // given to the check directly. It is never read back from a file and
    // never a key from the download. Under `fakes` the seeded fixture key
    // of the tests holds beside it, so a test can build a release without
    // tehas's private key.
    say(&format!("check the tarball of tehas {tag}"));
    // The keys the fetch trusts, tried in turn: the vendored key the binary
    // carries is first and alone in a shipped build; under `fakes` the
    // seeded fixture key of the tests holds beside it, so a test can build
    // a release without tehas's private key. It is never a key from the
    // download, and none is read back from a file. When every key refuses,
    // the last refusal is what a person sees, so a trusted-comment refusal
    // of a fixture-signed tarball reads as the key that matches the bytes
    // would.
    let tarball =
        checked_tarball(dir, tag).map_err(|e| format!("check tehas {tag} from {repo}: {e}"))?;
    let installer = crate::layout::tehas_member(
        &tarball[..],
        tag,
        crate::layout::TEHAS_INSTALLER,
        INSTALLER_MAX,
    )
    .map_err(|e| format!("check tehas {tag} from {repo}: {e}"))?;
    // 0644 is enough: root runs it as `sh install`, never through its own
    // name, and the push keeps the file off every path the factory's user
    // can write.
    let install = dir.join("install");
    std::fs::write(&install, &installer).map_err(|e| format!("{}: {e}", install.display()))?;
    std::fs::set_permissions(&install, std::fs::Permissions::from_mode(0o644))
        .map_err(|e| format!("{}: {e}", install.display()))?;
    Ok(())
}

/// The tarball of the release `tag` in `dir`, checked against each of
/// [`trusted_tehas_keys`] in turn: its bytes under the first that holds,
/// else the last refusal, which is what a person sees, so a
/// trusted-comment refusal of a fixture-signed tarball reads as the key
/// that matches the bytes would.
fn checked_tarball(dir: &Path, tag: &str) -> Result<Vec<u8>, String> {
    let mut refusal = String::new();
    for key in trusted_tehas_keys() {
        match crate::layout::checked_tehas_tarball(dir, &key, tag) {
            Ok(bytes) => return Ok(bytes),
            Err(e) => refusal = e,
        }
    }
    Err(refusal)
}

/// The label table of the release `tag` in `dir`, the folder
/// [`fetch_release`] filled: its tarball checked again, as the fetch
/// checked it, and the table taken out of the checked bytes, never out of
/// a loose file (tehas-app/tehas-industry#3186).
pub(crate) fn release_labels(dir: &Path, tag: &str) -> Result<String, String> {
    let tarball = checked_tarball(dir, tag).map_err(|e| format!("check tehas {tag}: {e}"))?;
    crate::releases::release_labels(&tarball, tag)
}

/// A directory of this run's own, removed when dropped: the copy of
/// `instance.env` an upgrade pushes before `tehas update` is written here.
/// Only `create` mints one, so only `create` deletes a directory it made.
/// Its lock is held as long as it is, so that [`clear_scratch`] of another
/// run leaves it.
pub(crate) struct Scratch(pub(crate) PathBuf, Option<File>);

/// What the name of each [`Scratch`] begins with.
const SCRATCH: &str = "industry-create-";

impl Scratch {
    pub fn new(name: &str) -> io::Result<Scratch> {
        static N: AtomicU32 = AtomicU32::new(0);
        // A factory's name is what callers pass; keep the name out of the
        // path if it is not one, so the recursive delete cannot be pointed
        // at a path a caller composed.
        let name = if settings::is_name(name) { name } else { "-" };
        let dir = std::env::temp_dir().join(format!(
            "{SCRATCH}{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        // Made new, never one found there: it gets the files a factory is given.
        std::fs::create_dir(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        let lock = files::hold_folder(&dir);
        Ok(Scratch(dir, lock))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        drop(self.1.take());
    }
}

/// The process id in `name`, if it is the name of a [`Scratch`]. It is read
/// from the right, as a factory's name may hold hyphens and numbers.
fn scratch_pid(name: &str) -> Option<u32> {
    let mut parts = name.strip_prefix(SCRATCH)?.rsplitn(3, '-');
    let n: u32 = parts.next()?.parse().ok()?;
    let pid: u32 = parts.next()?.parse().ok()?;
    let of = parts.next()?;
    // Written again, so that `+7` and `007` are no numbers of ours.
    ((of == "-" || settings::is_name(of)) && name == format!("{SCRATCH}{of}-{pid}-{n}"))
        .then_some(pid)
}

/// Remove each [`Scratch`] that an earlier run of this user left, as a killed
/// one does, and say so.
pub fn clear_scratch(say: &mut impl FnMut(&str)) {
    files::clear_left(scratch_pid, say);
}

#[cfg(test)]
mod tests {
    use super::{
        ClientHost, Plugins, RELEASE_KEY, RELEASE_TEMPLATE, STAGE_TEMPLATE, Scratch, Secret,
        UNPACK_SH, Upstream, WORK_SH, WORK_TEMPLATE, has_plugins_part, is_plain_path,
        named_work_dirs, parent_chain, plugins_argv, plugins_due, refuse_pair, runs_behind_gateway,
        scratch_pid, takes_login, takes_repo, takes_upstream, trusted_tehas_keys, upstream_push,
        upstream_push_on, work_dir,
    };
    use std::path::{Path, PathBuf};
    use std::process::Command;

    /// A process id no process has: above the most the kernel gives.
    const NO_PID: u32 = (1 << 22) + 1;

    /// This user, as the clearing reads it.
    fn me() -> Option<u32> {
        crate::layout::effective_uid(&std::fs::read_to_string("/proc/self/status").unwrap())
    }

    /// The lines of a clearing of `tmp` for the user `me`.
    fn cleared(tmp: &Path, me: Option<u32>) -> Vec<String> {
        let mut lines = Vec::new();
        files::clear_left_in(tmp, me, scratch_pid, &mut |line| {
            lines.push(line.to_owned())
        });
        lines
    }

    /// A folder `name` in `tmp` with a file in it.
    fn folder(tmp: &Path, name: &str) -> PathBuf {
        let at = tmp.join(name);
        std::fs::create_dir(&at).unwrap();
        std::fs::write(at.join("file"), "text").unwrap();
        at
    }

    /// Not a law: the process that the next law runs and kills. It does
    /// nothing in a run of the tests.
    #[test]
    fn helper_keeps_a_temporary_folder_until_it_ends() {
        use std::io::Write;
        if std::env::var_os("INDUSTRY_SCRATCH_HELPER").is_none() {
            return;
        }
        let kept = Scratch::new("acme-web-2").unwrap();
        std::fs::write(kept.0.join("file"), "text").unwrap();
        // Straight to the pipe: the test harness captures `println!`.
        let mut out = std::io::stdout().lock();
        writeln!(out, "\nkept {}", kept.0.display()).unwrap();
        out.flush().unwrap();
        drop(out);
        let _ = std::io::stdin().read_line(&mut String::new());
    }

    #[test]
    fn a_temporary_folder_stays_while_its_run_lives_and_goes_once_it_was_killed() {
        use std::io::BufRead;
        use std::process::Stdio;
        let tmp = testing::TestDir::new("industry-clear-killed");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "create::tests::helper_keeps_a_temporary_folder_until_it_ends",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("INDUSTRY_SCRATCH_HELPER", "1")
            .env("TMPDIR", tmp.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let kept = std::io::BufReader::new(child.stdout.take().unwrap())
            .lines()
            .find_map(|l| l.unwrap().strip_prefix("kept ").map(PathBuf::from))
            .expect("the helper made its folder");
        let while_it_lives = cleared(&tmp, me());
        let stayed = kept.join("file").exists();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(stayed, "the folder of a run that lives was removed");
        assert_eq!(while_it_lives, [""; 0]);
        assert!(kept.join("file").exists(), "a killed run leaves its folder");

        let lines = cleared(&tmp, me());
        assert!(
            !kept.exists(),
            "the folder of a killed run stays: {lines:?}"
        );
        let name = kept.file_name().unwrap().to_str().unwrap();
        assert_eq!(
            lines,
            [format!(
                "removed from {} the temporary folders that an earlier run left: {name}",
                tmp.display()
            )]
        );
        assert_eq!(cleared(&tmp, me()), [""; 0]);
    }

    /// Each of the two signs of a run that lives keeps its folder alone.
    #[test]
    fn a_process_or_a_lock_alone_keeps_a_temporary_folder() {
        let tmp = testing::TestDir::new("industry-clear-lives");
        let fresh = folder(&tmp, &format!("industry-create-a-{}-0", std::process::id()));
        let locked = folder(&tmp, &format!("industry-create-a-{NO_PID}-0"));
        let _lock = files::hold_folder(&locked).unwrap();
        assert_eq!(cleared(&tmp, me()), [""; 0]);
        assert!(fresh.join("file").exists(), "its process lives");
        assert!(locked.join("file").exists(), "its lock is held");
    }

    #[test]
    fn a_temporary_folder_is_locked_as_long_as_it_is_held() {
        let held = Scratch::new("a").unwrap();
        let again = files::hold_folder(&held.0);
        assert!(again.is_none(), "no lock is on the folder");
    }

    #[test]
    fn only_a_real_folder_of_this_user_and_of_our_name_is_removed() {
        let tmp = testing::TestDir::new("industry-clear-ours");
        let elsewhere = testing::TestDir::new("industry-clear-elsewhere");
        let behind = folder(&elsewhere, "behind").join("file");
        let mut stay = Vec::new();
        for name in [
            format!("industry-create-a-{NO_PID}"),
            format!("industry-create-{NO_PID}-0"),
            format!("industry-create-a-{NO_PID}-0-old"),
            format!("industry-create-a-{NO_PID}-0.bak"),
            format!("industry-create-a-+{NO_PID}-0"),
            format!("industry-create-a-{NO_PID}-00"),
            format!("industry-create-A b-{NO_PID}-0"),
            format!("my-industry-create-a-{NO_PID}-0"),
            format!("industry-settings.{NO_PID}.0"),
        ] {
            stay.push(folder(&tmp, &name).join("file"));
        }
        let file = tmp.join(format!("industry-create-file-{NO_PID}-0"));
        std::fs::write(&file, "text").unwrap();
        stay.push(file);
        let link = tmp.join(format!("industry-create-link-{NO_PID}-0"));
        std::os::unix::fs::symlink(elsewhere.join("behind"), &link).unwrap();
        // A link inside a folder that does go is not followed either.
        let ours = folder(&tmp, &format!("industry-create-a-{NO_PID}-0"));
        std::os::unix::fs::symlink(elsewhere.join("behind"), ours.join("link")).unwrap();

        let other = me().map(|uid| uid + 1);
        assert_eq!(cleared(&tmp, other), [""; 0]);
        assert!(ours.exists(), "the folder of another user was removed");

        let lines = cleared(&tmp, me());
        assert!(!ours.exists(), "{lines:?}");
        for at in stay {
            assert!(at.exists(), "{} was removed", at.display());
        }
        assert!(link.symlink_metadata().is_ok(), "the link was removed");
        assert!(behind.exists(), "a link was followed");
        assert_eq!(lines.len(), 1, "{lines:?}");
    }

    #[test]
    fn the_process_is_read_from_the_right_of_a_temporary_folder_s_name() {
        assert_eq!(scratch_pid("industry-create-acme-7-12-3"), Some(12));
        assert_eq!(scratch_pid("industry-create---12-3"), Some(12));
        assert_eq!(scratch_pid("industry-create-12-3"), None);
        assert_eq!(scratch_pid("industry-create--12-3"), None);
    }

    /// What cannot be removed or read is said, and the rest still goes.
    #[test]
    fn a_temporary_folder_that_cannot_be_removed_is_said_and_stops_nothing() {
        let tmp = testing::TestDir::new("industry-clear-shut");
        let mode = std::os::unix::fs::PermissionsExt::from_mode;
        let shut = folder(&tmp, &format!("industry-create-shut-{NO_PID}-0"));
        let open = folder(&tmp, &format!("industry-create-open-{NO_PID}-0"));
        std::fs::set_permissions(&shut, mode(0o000)).unwrap();
        let lines = cleared(&tmp, me());
        std::fs::set_permissions(&shut, mode(0o700)).unwrap();
        assert!(!open.exists(), "{lines:?}");
        assert_eq!(
            lines,
            [
                format!(
                    "{}: a temporary folder that an earlier run left stays: \
                     Permission denied (os error 13)",
                    shut.display()
                ),
                format!(
                    "removed from {} the temporary folders that an earlier run left: \
                     industry-create-open-{NO_PID}-0",
                    tmp.display()
                ),
            ]
        );

        let none = tmp.join("none\u{1b}[31m");
        for (lines, why) in [
            (
                cleared(&none, me()),
                "No such file or directory (os error 2)",
            ),
            (cleared(&none, None), "/proc does not say who runs this"),
        ] {
            assert_eq!(
                lines,
                [format!(
                    "{}/none\\u{{1b}}[31m: not looked through for temporary folders of \
                     earlier runs: {why}",
                    tmp.display()
                )]
            );
        }
    }

    /// An upstream as the push gives it, with no client bytes.
    fn upstream() -> Upstream {
        Upstream {
            lines: [
                "TEHAS_ADAPTER_UPSTREAM=https://gw.example.org:8481",
                "TEHAS_ADAPTER_UPSTREAM_SPKI=aa bb",
                "TEHAS_ADAPTER_UPSTREAM_CERT=/etc/tehas/upstream/tehas/client.pem",
                "TEHAS_ADAPTER_UPSTREAM_CERT_KEY=/etc/tehas/upstream/tehas/client.key",
            ]
            .map(str::to_owned),
            cert: Vec::new(),
            key: Secret::new(""),
        }
    }

    /// A host in a folder of its own, laid as the guide lays the client
    /// files, and the example's settings with acme-web's pair named there.
    /// Everything in it is one uid's, [`ClientTree::me`]: the test's own.
    struct ClientTree {
        dir: testing::TestDir,
        settings: settings::Settings,
        pair: [Vec<u8>; 2],
        me: u32,
    }

    impl ClientTree {
        fn new(tag: &str) -> ClientTree {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let mode = std::fs::Permissions::from_mode;
            let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
            let keys = crates.join("../settings/tests/fixtures/adapter-upstream/keys");
            let read = |ext: &str| std::fs::read(keys.join(format!("p256.{ext}"))).unwrap();
            let pair = [read("pem"), read("key")];
            let spki = String::from_utf8(read("spki")).unwrap();

            let dir = testing::TestDir::new(tag);
            let mut folder = dir.path().to_path_buf();
            std::fs::set_permissions(&folder, mode(0o700)).unwrap();
            for part in ["etc", "industry", "upstream", "acme-web"] {
                folder.push(part);
                std::fs::create_dir(&folder).unwrap();
                std::fs::set_permissions(&folder, mode(0o755)).unwrap();
            }
            for (name, bytes) in ["client.pem", "client.key"].iter().zip(&pair) {
                std::fs::write(folder.join(name), bytes).unwrap();
                std::fs::set_permissions(folder.join(name), mode(0o600)).unwrap();
            }
            let me = std::fs::metadata(dir.path()).unwrap().uid();
            assert_ne!(me, 0, "the laws of the client files must not run as root");

            let example = testing::TestDir::new("provision-client-example");
            testing::copy_example(
                &crates.join("../../example"),
                &example,
                settings::adapter_cert_set,
            );
            let host = crate::layout::Layout::under(dir.path());
            let loaded = crate::layout::load_settings(&host, &example).unwrap();
            let mut settings = loaded.settings.clone();
            settings.gateway = Some(settings::Gateway {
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
                adapter_server_spki: vec![[0x11; 32]],
            });
            let f = settings.factories.get_mut("acme-web").unwrap();
            f.adapter_spki = vec![std::array::from_fn(|i| {
                u8::from_str_radix(&spki[2 * i..2 * i + 2], 16).unwrap()
            })];
            let named = |name: &str| Some(format!("/etc/industry/upstream/acme-web/{name}").into());
            f.adapter_client_cert = named("client.pem");
            f.adapter_client_key = named("client.key");
            ClientTree {
                dir,
                settings,
                pair,
                me,
            }
        }

        /// The push a run as root makes on this host, whose account file
        /// says `accounts`. The folders count as root's, and the files as
        /// those of a user who is not root.
        fn push_as_root(&self, accounts: Option<String>) -> Result<Option<Upstream>, String> {
            let host = ClientHost {
                start: self.dir.path(),
                uid: Some(0),
                accounts,
                root_folders: self.me,
                root_files: self.me + 1,
            };
            let f = &self.settings.factories["acme-web"];
            upstream_push_on(&host, &self.settings, f, &["adapter-upstream"], "v2.31.0")
        }
    }

    /// An account file with root, the user industry and nobody, each of the
    /// last two at the uid and gid given.
    fn accounts(industry: (u32, u32), nobody: (u32, u32)) -> Option<String> {
        Some(format!(
            "root:x:0:0:root:/root:/bin/sh\n\
             nobody:x:{}:{}:nobody:/nonexistent:/usr/sbin/nologin\n\
             industry:x:{}:{}::/var/lib/industry:/usr/sbin/nologin\n",
            nobody.0, nobody.1, industry.0, industry.1
        ))
    }

    /// The whole way from the account file to the files: a push of a run as
    /// root takes the client files of the user the account file names
    /// industry, and gives their bytes.
    #[test]
    fn a_push_as_root_takes_the_client_files_of_the_host_s_user_industry() {
        let tree = ClientTree::new("provision-client-industry");
        let me = tree.me;
        let given = tree
            .push_as_root(accounts((me, me + 2), (me + 3, me + 4)))
            .unwrap()
            .expect("the factory is on the path");
        assert_eq!([given.cert, given.key.expose().into()], tree.pair);
    }

    /// The uid of industry alone opens that way: not its group's number, not
    /// nobody's, and none where the account is root's or no text is there.
    #[test]
    fn a_push_as_root_takes_the_client_files_of_no_other_account() {
        let tree = ClientTree::new("provision-client-others");
        let me = tree.me;
        let refused = |accounts| tree.push_as_root(accounts).unwrap_err();
        let why = refused(accounts((me + 2, me), (me, me)));
        let both = format!(
            "client.pem is owned by uid {me}, not by root (uid {}) or the user industry (uid {})",
            me + 1,
            me + 2
        );
        assert!(why.ends_with(&both), "{why}");
        let unknown = "the uid of the user industry is not known";
        for none in [
            None,
            Some(String::new()),
            accounts((0, me), (me, me)),
            accounts((me, 0), (me, me)),
        ] {
            let why = refused(none.clone());
            assert!(why.ends_with(unknown), "{none:?}: {why}");
        }
    }

    /// The push itself reads on this host: from `/`, as this process, with
    /// root's uid for root's folders and files, and with this host's own
    /// account file. A process that is not root takes files of its own.
    #[test]
    fn the_push_reads_on_this_host_as_this_process() {
        let mut tree = ClientTree::new("provision-client-here");
        let here = ClientHost::here();
        assert_eq!(here.start, std::path::Path::new("/"));
        assert_eq!(here.uid, Some(tree.me));
        assert_eq!((here.root_folders, here.root_files), (0, 0));
        let host_s = std::fs::read("/etc/passwd").unwrap();
        assert_eq!(
            here.accounts.as_deref(),
            Some(&*String::from_utf8_lossy(&host_s))
        );

        let folder = tree.dir.path().join("etc/industry/upstream/acme-web");
        let f = tree.settings.factories.get_mut("acme-web").unwrap();
        f.adapter_client_cert = Some(folder.join("client.pem"));
        f.adapter_client_key = Some(folder.join("client.key"));
        let f = &tree.settings.factories["acme-web"];
        let given = upstream_push(&tree.settings, f, &["adapter-upstream"], "v2.31.0")
            .unwrap()
            .expect("the factory is on the path");
        assert_eq!([given.cert, given.key.expose().into()], tree.pair);
    }

    /// The plugins call each create or upgrade at the machine's tag gets
    /// (decisions 1311 and 1329): with the word open, the four options on
    /// the path, `--upstream direct` off it for a release that takes the
    /// upstream, the plain call off it for one before, and no call for one
    /// with no plugins part; with the word closed, no call.
    #[test]
    fn each_create_or_upgrade_gets_its_plugins_call() {
        let u = upstream();
        let argv = |p| plugins_argv("/root/tehas-plugins.a", "v9.0.0", "tehas", p, None).join(" ");
        let call = "/root/tehas-plugins.a/tehas-v9.0.0/bootstrap.sh plugins tehas";
        for open in [false, true] {
            let p = plugins_due(open, Some(&u), "v2.1.0").unwrap();
            assert_eq!(
                argv(p),
                format!(
                    "{call} --upstream https://gw.example.org:8481 --upstream-spki aa bb \
                     --upstream-cert /etc/tehas/upstream/tehas/client.pem \
                     --upstream-cert-key /etc/tehas/upstream/tehas/client.key"
                )
            );
            let one = plugins_argv("/w", "v9.0.0", "tehas", p, None);
            assert_eq!(one[6], "aa bb", "the pins are one argument");
        }
        let direct = plugins_due(true, None, "v2.1.0-beta.3").unwrap();
        assert!(matches!(direct, Plugins::Direct));
        assert_eq!(argv(direct), format!("{call} --upstream direct"));
        let plain = plugins_due(true, None, "v2.1.0-beta.2").unwrap();
        assert_eq!(argv(plain), call);
        assert!(plugins_due(true, None, "v2.0.1").is_none());
        for release in ["v2.1.0", "v2.1.0-beta.2", "v2.0.1"] {
            assert!(plugins_due(false, None, release).is_none());
        }
    }

    /// The first tags are the ones of the published releases: each line of
    /// the table says what that release's own `bootstrap.sh` takes.
    #[test]
    fn the_first_tags_are_the_ones_the_released_scripts_show() {
        let table = include_str!("../tests/fixtures/factory-bootstrap/released-parts.tsv");
        let mut rows = 0;
        for line in table.lines().filter(|l| !l.starts_with('#')) {
            let row: Vec<&str> = line.split('\t').collect();
            let [tag, _, parts, options] = row[..] else {
                panic!("four fields: {line}");
            };
            let has = |list: &str, word: &str| list.split(' ').any(|w| w == word);
            assert_eq!(has_plugins_part(tag), has(parts, "plugins"), "{tag}");
            assert_eq!(takes_upstream(tag), has(options, "--upstream"), "{tag}");
            assert_eq!(takes_repo(tag), has(options, "--repo"), "{tag}");
            assert_eq!(
                super::at_or_past(tag, crate::plugin_pins::COMPONENT_MAX_SINCE),
                has(options, "--component-max"),
                "{tag}"
            );
            rows += 1;
        }
        assert!(rows > 2, "the table holds the releases");
        assert!(!takes_login("v2.1.0-beta.3") && takes_login("v2.1.0-beta.4"));
    }

    /// The two questions about the upstream have two answers. The tags are
    /// published ones, and the second column says whether that tag's own
    /// `bootstrap.sh` writes the drop in `zzzz-tehas.conf`.
    #[test]
    fn a_release_that_takes_the_upstream_runs_behind_the_gateway_only_with_the_later_drop_in() {
        for (tag, runs) in [
            ("v2.1.0-beta.3", false),
            ("v2.1.0-rc.3", false),
            ("v2.1.0", false),
            ("v2.1.7", false),
            ("v2.2.0-alpha.1", true),
            ("v2.2.0-alpha.16", true),
            ("v2.2.0-beta.1", true),
            ("v2.2.0-rc.2", true),
            ("v2.2.0", true),
            ("v2.2.1-rc.1", true),
            ("v2.3.0-alpha.1", false),
            ("v2.3.0-alpha.2", false),
        ] {
            assert!(takes_upstream(tag), "{tag}");
            assert_eq!(runs_behind_gateway(tag), runs, "{tag}");
        }
        assert!(runs_behind_gateway("v2.3.0-alpha.3") && runs_behind_gateway("v3.0.0"));
        for tag in ["v2.0.1", "v2.1.0-beta.2", "main", ""] {
            assert!(!runs_behind_gateway(tag), "{tag}");
        }
    }

    /// The pair is refused at a 2.1 release alone, named whole or by half. A
    /// 2.0 release and a tag that is no release run on the App key as they
    /// did, and so does every factory while the kit's word is closed.
    #[test]
    fn the_pair_is_refused_only_where_the_release_has_an_adapter_host_that_cannot_run() {
        let tree = ClientTree::new("provision-pair-refused");
        let whole = &tree.settings.factories["acme-web"];
        let without = |cert: bool, key: bool| {
            let mut f = whole.clone();
            f.adapter_client_cert = f.adapter_client_cert.filter(|_| !cert);
            f.adapter_client_key = f.adapter_client_key.filter(|_| !key);
            f
        };
        let open = ["adapter-upstream"];
        for tag in [
            "v2.1.0-alpha.1",
            "v2.1.0-beta.3",
            "v2.1.7",
            "v2.3.0-alpha.1",
        ] {
            for f in [
                without(false, false),
                without(true, false),
                without(false, true),
            ] {
                assert!(refuse_pair(&f, &open, tag).is_err(), "{tag}");
                assert_eq!(refuse_pair(&f, &[], tag), Ok(()), "{tag}");
            }
            assert_eq!(
                refuse_pair(&without(true, true), &open, tag),
                Ok(()),
                "{tag}"
            );
        }
        for tag in ["v2.0.1", "v2.2.0-alpha.1", "v2.2.0", "main", ""] {
            assert_eq!(refuse_pair(whole, &open, tag), Ok(()), "{tag}");
        }
    }

    /// The repository rides the plugins call in every mode, last of the
    /// options: the factory's `plugin_plan` asks for the instance's
    /// repository before it looks at the upstream at all, and refuses on
    /// a machine whose instance has no installed unit to read one from,
    /// upstream or plain alike (tehas-app/tehas-industry#2803). `None`
    /// is the release before the option: it must leave no `--repo`
    /// behind, for that reader exits 64 on an option it does not know.
    #[test]
    fn the_plugins_call_carries_the_repository_in_every_mode() {
        let u = upstream();
        for p in [
            plugins_due(true, Some(&u), "v2.1.0").unwrap(),
            plugins_due(true, None, "v2.1.0").unwrap(),
            plugins_due(true, None, "v2.1.0-beta.2").unwrap(),
        ] {
            let with = plugins_argv("/w", "v9.0.0", "tehas", p, Some("acme/web"));
            assert_eq!(&with[with.len() - 2..], ["--repo", "acme/web"], "{with:?}");
            let without = plugins_argv("/w", "v9.0.0", "tehas", p, None);
            assert_eq!(without.len(), with.len() - 2, "{with:?}");
            assert!(!without.iter().any(|a| a == "--repo"), "{without:?}");
        }
    }

    /// The option joined the factory's bootstrap between beta.2 and
    /// beta.3: beta.2's script prints a plugins usage that stops at
    /// `--move` and exits 64 on the option, beta.3's names it. A name
    /// that parses as no release takes nothing, so an odd tag is given
    /// a plain call rather than one its script would refuse with 64.
    #[test]
    fn the_repository_option_is_given_only_to_a_release_that_takes_it() {
        assert!(
            takes_repo("v2.1.0-beta.3"),
            "the tag its option first stood under"
        );
        assert!(takes_repo("v2.1.0"), "the kit's own tag");
        assert!(takes_repo("v2.31.0"), "far up the line");
        assert!(
            !takes_repo("v2.1.0-beta.2"),
            "its bootstrap knows no --repo: its usage stops at --move"
        );
        assert!(!takes_repo("v2.1.0-alpha.1"));
        assert!(!takes_repo("v2.0.0"));
        assert!(
            !takes_repo("not a tag"),
            "a name that parses as no tag takes nothing"
        );
    }

    /// The argv the create builds meets the factory's own option reader,
    /// never a stand-in: the vendored bootstrap.sh takes the whole
    /// plugins call, the repository beside the upstream options, and
    /// gets as far as its own demand to be root (exit 1, its root
    /// words); it refuses an option it does not know, and the
    /// repository set twice, with 64 and its usage. And the reader from
    /// before the upstream options — the older fixture staged in a
    /// folder with the versions file its top line sources — takes
    /// `--repo` yet refuses `--upstream` with 64, which is why each
    /// option is tied to its own tag ([`takes_repo`],
    /// [`super::takes_upstream`]). The two calls that must stand are
    /// built by [`plugins_argv`] itself, so each reader parses what the
    /// create builds, not a copy a test keeps; the literals stay for
    /// the refusals, which the maker never builds.
    #[test]
    fn the_vendored_reader_takes_the_repository_beside_the_upstream() {
        let vendored = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../vendor/tehas/bootstrap.sh"
        );
        let pin_a = "a".repeat(64);
        let pin_b = "b".repeat(64);
        let u = Upstream {
            lines: [
                "TEHAS_ADAPTER_UPSTREAM=https://gw.example.org:8481".to_owned(),
                format!("TEHAS_ADAPTER_UPSTREAM_SPKI={pin_a} {pin_b}"),
                "TEHAS_ADAPTER_UPSTREAM_CERT=/etc/tehas/upstream/tehas/client.pem".to_owned(),
                "TEHAS_ADAPTER_UPSTREAM_CERT_KEY=/etc/tehas/upstream/tehas/client.key".to_owned(),
            ],
            cert: Vec::new(),
            key: Secret::new(""),
        };
        let run = |script: &str, argv: &[&str]| -> (i32, String) {
            let out = Command::new("bash")
                .arg(script)
                .args(argv)
                .output()
                .expect("bash runs the bootstrap");
            (
                out.status.code().expect("the run ends"),
                String::from_utf8_lossy(&out.stderr).into_owned(),
            )
        };
        let made = plugins_argv(
            "/root/tehas-plugins.a",
            "v9.9.9",
            "tehas",
            Plugins::Upstream(&u),
            Some("acme/web"),
        );
        let argv: Vec<&str> = made.iter().skip(1).map(String::as_str).collect();
        let (code, err) = run(vendored, &argv);
        assert_eq!(code, 1, "{err}");
        assert!(
            err.contains("the plugins part must run as root"),
            "the whole call, repository beside the upstream, parses and stands at the \
             root demand: {err}"
        );
        let (code, err) = run(vendored, &["plugins", "tehas", "--repository", "acme/web"]);
        assert_eq!(code, 64, "{err}");
        assert!(err.contains("usage: sudo ./bootstrap.sh plugins"), "{err}");
        let (code, err) = run(
            vendored,
            &["plugins", "tehas", "--repo", "a/b", "--repo", "c/d"],
        );
        assert_eq!(code, 64, "the repository is taken once: {err}");
        // The reader from before the upstream options lives in a folder
        // of its own: the fixture holds bootstrap.sh alone, so the
        // versions file its top line sources is staged beside it, the
        // six pins the loop above the parts demands of it.
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_nanos();
        let dir = std::env::temp_dir().join(format!("tehas-plugins-reader-{nonce}"));
        std::fs::create_dir_all(dir.join("host")).expect("the staging folder stands");
        let stub = "PI_VERSION=9.9.9\nPI_LOCK_SHA256=a\nCTX7_VERSION=9.9.9\n\
                    CTX7_LOCK_SHA256=b\nPARALLEL_CLI_VERSION=9.9.9\nPARALLEL_CLI_LOCK_SHA256=c\n";
        std::fs::write(dir.join("host/versions.env"), stub).unwrap();
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/factory-bootstrap/pre-part-e/bootstrap.sh"
        );
        let staged = dir.join("bootstrap.sh");
        std::fs::write(&staged, std::fs::read(fixture).expect("the fixture reads")).unwrap();
        let staged = staged.to_str().expect("a path bash can take");
        let made = plugins_argv(
            "/root/tehas-plugins.a",
            "v9.9.9",
            "tehas",
            Plugins::Plain,
            Some("acme/web"),
        );
        let argv: Vec<&str> = made.iter().skip(1).map(String::as_str).collect();
        let (code, err) = run(staged, &argv);
        assert_eq!(code, 1, "{err}");
        assert!(
            err.contains("the plugins part must run as root"),
            "the older reader takes the repository: {err}"
        );
        let (code, err) = run(
            staged,
            &[
                "plugins",
                "tehas",
                "--repo",
                "acme/web",
                "--upstream",
                "direct",
            ],
        );
        assert_eq!(code, 64, "{err}");
        assert!(
            err.contains("usage: sudo ./bootstrap.sh plugins"),
            "the older reader refuses the upstream options: {err}"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Of an answer `work_dir` refuses, only the words of the template's
    /// shape are named for removal. The rule is one rule for both fresh
    /// root directories of a run: the work directory and the release
    /// directory each keep to their own template.
    #[test]
    fn only_a_word_of_the_template_s_shape_is_removed() {
        assert_eq!(
            named_work_dirs(b"/root/tehas-plugins.k3Jd9QpX2a", WORK_TEMPLATE),
            ["/root/tehas-plugins.k3Jd9QpX2a"]
        );
        assert_eq!(
            named_work_dirs(b"made /root/tehas-plugins.k3Jd9QpX2a\n", WORK_TEMPLATE),
            ["/root/tehas-plugins.k3Jd9QpX2a"]
        );
        assert_eq!(
            named_work_dirs(b"made /root/tehas-release.t7Hq2Nxv4P\n", RELEASE_TEMPLATE),
            ["/root/tehas-release.t7Hq2Nxv4P"]
        );
        for none in [
            &b""[..],
            b"/",
            b"/root",
            b"/tmp/tehas-plugins.k3Jd9QpX2a",
            b"/root/tehas-plugins.k3Jd9Qp..a",
            b"/root/tehas-plugins.k3Jd9QpX2a/..",
            b"/root/tehas-plugins.*",
            b"/var/tmp/tehas-release",
            b"/tmp/tehas-release.t7Hq2Nxv4P",
            b"/root/tehas-release.t7Hq2Nxv..P",
        ] {
            assert!(
                named_work_dirs(none, WORK_TEMPLATE).is_empty()
                    && named_work_dirs(none, RELEASE_TEMPLATE).is_empty(),
                "{}",
                String::from_utf8_lossy(none)
            );
        }
    }

    /// Only a directory the template makes is taken from `mktemp`'s
    /// answer: one line, the template's own prefix, and its `X`s made
    /// letters and digits. The other template's answer is refused too:
    /// each fresh root directory of the run keeps to its own template.
    #[test]
    fn the_work_directory_is_one_the_template_makes() {
        assert_eq!(
            work_dir(b"/root/tehas-plugins.k3Jd9QpX2a\n", WORK_TEMPLATE).as_deref(),
            Some("/root/tehas-plugins.k3Jd9QpX2a")
        );
        assert_eq!(
            work_dir(b"/root/tehas-release.t7Hq2Nxv4P\n", RELEASE_TEMPLATE).as_deref(),
            Some("/root/tehas-release.t7Hq2Nxv4P")
        );
        for no in [
            &b"/root/tehas-plugins.k3Jd9QpX2a"[..],
            b"/tmp/tehas-plugins.k3Jd9QpX2a\n",
            b"/root/tehas-plugins.k3Jd9Qp/2a\n",
            b"/root/tehas-plugins.k3Jd9QpX2\n",
            b"/root/tehas-plugins.k3Jd9QpX2ab\n",
            b"/root/tehas-plugins.k3Jd9Qp..a\n",
            b"/root/tehas-plugins.k3Jd9QpX2a\n/root/tehas-plugins.k3Jd9QpX2a\n",
            &b"/root/tehas-release.t7Hq2Nxv4P"[..],
            b"/var/tmp/tehas-release\n",
            b"/tmp/tehas-release.t7Hq2Nxv4P\n",
            b"/root/tehas-release.t7Hq2Nxv4\n",
            b"/root/tehas-release.t7Hq2Nxv4Pa\n",
            b"/root/tehas-release.t7Hq2Nxv4P\n/root/tehas-release.t7Hq2Nxv4P\n",
            b"",
        ] {
            assert!(work_dir(no, WORK_TEMPLATE).is_none(), "{no:?}");
            assert!(work_dir(no, RELEASE_TEMPLATE).is_none(), "{no:?}");
        }
    }

    /// `script` run by `sh` with `args`: whether it exited 0, and its
    /// standard error.
    fn sh(script: &str, args: &[&str]) -> (bool, String) {
        let out = Command::new("sh")
            .args(["-c", script, "sh"])
            .args(args)
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// `tar` with `args` in `dir`.
    fn tar(dir: &std::path::Path, args: &[&str]) {
        let ok = Command::new("tar")
            .current_dir(dir)
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "tar {args:?}");
    }

    /// The unpack, run for real: a release whose entries are all under its
    /// directory is unpacked; one with an entry outside it, or with `..`,
    /// is refused and nothing of it is unpacked.
    #[test]
    fn the_unpack_takes_the_release_s_directory_alone() {
        let scratch = Scratch::new("unpack").unwrap();
        let src = scratch.0.join("src");
        std::fs::create_dir_all(src.join("tehas-v9/host")).unwrap();
        std::fs::create_dir_all(src.join("other")).unwrap();
        std::fs::write(src.join("tehas-v9/bootstrap.sh"), "true\n").unwrap();
        std::fs::write(src.join("other/x"), "x\n").unwrap();
        tar(&src, &["-czf", "../good.tgz", "tehas-v9"]);
        tar(&src, &["-czf", "../outside.tgz", "tehas-v9", "other"]);
        tar(&src, &["-czPf", "../dotdot.tgz", "tehas-v9/../other/x"]);
        for bad in ["outside.tgz", "dotdot.tgz"] {
            let work = scratch.0.join(format!("work-{bad}"));
            std::fs::create_dir(&work).unwrap();
            std::fs::rename(scratch.0.join(bad), work.join(bad)).unwrap();
            let (ok, said) = sh(UNPACK_SH, &[work.to_str().unwrap(), bad, "tehas-v9"]);
            assert!(!ok, "{bad}");
            assert!(said.contains(&format!("{bad} holds ")), "{bad}: {said}");
            let left: Vec<_> = std::fs::read_dir(&work).unwrap().collect();
            assert_eq!(left.len(), 1, "{bad}: nothing unpacked");
        }
        let work = scratch.0.join("work-good");
        std::fs::create_dir(&work).unwrap();
        std::fs::rename(scratch.0.join("good.tgz"), work.join("good.tgz")).unwrap();
        let (ok, said) = sh(UNPACK_SH, &[work.to_str().unwrap(), "good.tgz", "tehas-v9"]);
        assert!(ok, "{said}");
        assert!(work.join("tehas-v9/bootstrap.sh").is_file());
        assert!(!work.join("other").exists());
    }

    /// The chain of a template is its whole way up, nearest parent first,
    /// ending at `/`: the staging check is given every directory above
    /// the fresh one, so a deeper template adds parents to the check and
    /// none is ever silently left out. The staging's own chain names
    /// `/var` beside `/var/lib`, and the work directory's agrees with the
    /// two arguments that check has always taken.
    #[test]
    fn the_parent_chain_walks_a_template_up_to_the_root() {
        assert_eq!(parent_chain(STAGE_TEMPLATE), ["/var/lib", "/var", "/"]);
        assert_eq!(
            parent_chain("/var/lib/tehas-stage.X"),
            ["/var/lib", "/var", "/"]
        );
        assert_eq!(
            parent_chain("/srv/app/data/run.X"),
            ["/srv/app/data", "/srv/app", "/srv", "/"]
        );
        assert_eq!(parent_chain("/root/tehas-release.X"), ["/root", "/"]);
        assert_eq!(parent_chain("/x"), ["/"]);
        assert!(
            parent_chain("without-a-parent").is_empty(),
            "no parent to walk"
        );
    }

    /// The check of the work directory, run for real, refuses one that is
    /// not root's with mode 0700 and changes nothing.
    #[test]
    fn the_work_directory_check_refuses_one_not_root_s_alone() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("work").unwrap();
        let work = scratch.0.join("w");
        std::fs::create_dir(&work).unwrap();
        std::fs::set_permissions(&work, std::fs::Permissions::from_mode(0o755)).unwrap();
        let w = work.to_str().unwrap();
        let (ok, said) = sh(WORK_SH, &[w, "/"]);
        assert!(!ok);
        assert_eq!(said, format!("{w} is not a directory of root's alone\n"));
        let mode = std::fs::metadata(&work).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o755);
    }

    #[test]
    fn a_plain_path_is_absolute_unquoted_and_more_than_the_root() {
        for yes in ["/srv/x", "/srv/x/", "/home/tehas/tehas"] {
            assert!(is_plain_path(yes), "{yes:?}");
        }
        for no in ["/", "//", "$HOME/x", "relative", "/srv/a b", "~/x", ""] {
            assert!(!is_plain_path(no), "{no:?}");
        }
    }

    /// The fetch trusts the vendored key first. Under `fakes` the seeded
    /// fixture key of the tests stands second, and never in place of the
    /// vendored key. That a shipped build trusts the vendored key alone
    /// is no test's work: this module can only run with `fakes`, so the
    /// law lives beside [`trusted_tehas_keys`] as a const check the
    /// compiler makes of every build that ships.
    #[test]
    fn the_fetch_trusts_the_vendored_key_and_no_other_shipped() {
        let keys = trusted_tehas_keys();
        assert_eq!(
            keys.first().map(String::as_str),
            Some(RELEASE_KEY),
            "the vendored key the binary carries is the one the fetch checks against first"
        );
        assert_eq!(
            keys.len(),
            2,
            "under `fakes` the fixture key stands beside it"
        );
        assert_ne!(
            keys[0], keys[1],
            "the fixture key never stands in place of the vendored"
        );
    }

    // --- The fetch over the injected site (I-P17b) --------------------------
    //
    // The laws stand in for the child host at the seam production opens with
    // [`Runner::release_site`]: each hands tehas's fake site over a
    // `World` and names the eye it stands for, the stranger's child for a
    // shown repository and the lent child for a hidden one. Nothing of the
    // fetch can tell the injected site from a started child.

    use super::{MachineHost, Machines, Output, Runner};
    use crate::releases::{PASS, Unanswered};
    use std::io;
    use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World};
    use tehas_ports::{Actor, At, Site};

    /// The release repository of these laws, public as it is by ruling:
    /// the name the settings give the fetch when a host names none.
    const FETCH_REPO: &str = settings::RELEASE_REPO_DEFAULT;

    /// [`super::fetch_release`] with each read asked once.
    fn fetch_once<R: Runner>(
        r: &R,
        repo: &str,
        tag: &str,
        dir: &std::path::Path,
        say: &mut impl FnMut(&str),
    ) -> Result<(), String> {
        let mut once = crate::releases::FirstReads::once(r);
        super::fetch_release(r, repo, tag, dir, &mut once, say)
    }

    /// A runner whose only answer is the injected site and the eye it
    /// stands for: nothing runs, nothing is asked of a machine. The eye
    /// is the law's to name, as the asking in production is the
    /// runner's: a stranger's child for a shown repository, the lent
    /// child for a hidden one.
    struct SiteOnly {
        site: std::sync::Arc<dyn Site>,
        shown: bool,
    }

    impl Runner for SiteOnly {
        fn machines(&self) -> impl Machines + '_ {
            crate::over_runner(self)
        }

        fn machine_host(&self) -> impl MachineHost + '_ {
            crate::over_runner(self)
        }

        fn ask(&self, _program: &str, _args: &[String]) -> io::Result<Output> {
            Err(io::Error::other("nothing runs here"))
        }

        fn run(&self, _program: &str, _args: &[String]) -> io::Result<Output> {
            Err(io::Error::other("nothing runs here"))
        }

        fn release_site(
            &self,
            _repo: &str,
        ) -> Result<(std::sync::Arc<dyn Site>, bool), Unanswered> {
            Ok((std::sync::Arc::clone(&self.site), self.shown))
        }
    }

    /// The release `tag`, a real tarball signed with the tests' fixture
    /// key and holding the installer, on `world`'s code host.
    fn give_release(world: &World, tag: &str) {
        let (files, _key) = crate::layout::signed_tehas_release(
            tag,
            &[(crate::layout::TEHAS_INSTALLER, b"sh install\n")],
        );
        let files: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let _ = world.clone().release(tag, &files);
    }

    fn fetcher(world: &World) -> SiteOnly {
        SiteOnly {
            site: std::sync::Arc::new(FakeSite::new(world)),
            shown: true,
        }
    }

    /// The fetch of a public release lands the three files whole, writes
    /// the installer out of the checked tarball beside them, and asks
    /// nothing with a credential: every answer went to a stranger.
    #[test]
    fn the_fetch_lands_the_files_and_the_installer_and_carries_no_credential() {
        let world = World::new().named(FETCH_REPO);
        give_release(&world, "v9.9.9");
        let dir = testing::TestDir::new("provision-fetch-whole");
        fetch_once(&fetcher(&world), FETCH_REPO, "v9.9.9", &dir, &mut |_| {}).unwrap();
        let tarball = crate::layout::tehas_tarball("v9.9.9");
        for name in [tarball.as_str(), "install"] {
            assert!(dir.join(name).is_file(), "{name} did not land");
        }
        assert!(
            !dir.join(format!("{tarball}.part")).exists(),
            "no part file"
        );
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(
            std::fs::metadata(dir.join("install"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o644,
            "the installer is a file root runs as sh, nothing more"
        );
        assert_eq!(
            world.sent_by(&Actor::Anonymous),
            world.sent(),
            "every read went out as a stranger"
        );
        assert_eq!(
            world.sent_by(&Actor::Ours(tehas_ports::Scope::Files)),
            0,
            "no read carried a token"
        );
    }

    /// A repository a stranger is not shown is read on the lent child:
    /// every read of the fetch goes out as the eye the asking answered,
    /// and the fetch never opens the other eye. The stranger is asked no
    /// second time beside a lent read.
    #[test]
    fn a_private_release_repository_is_read_by_the_lent_eye() {
        let world = World::new().named(FETCH_REPO).private();
        give_release(&world, "v9.9.9");
        let held = testing::TestDir::new("provision-fetch-private");
        let dir = held.join("release");
        let lent = SiteOnly {
            site: std::sync::Arc::new(FakeSite::new(&world)),
            shown: false,
        };
        fetch_once(&lent, FETCH_REPO, "v9.9.9", &dir, &mut |_| {}).unwrap();
        assert!(
            dir.join("install").is_file(),
            "the lent read lands the installer whole"
        );
        assert_eq!(
            world.sent_by(&Actor::Ours(tehas_ports::Scope::Files)),
            world.sent(),
            "every read went out on the lent eye"
        );
        assert_eq!(
            world.sent_by(&Actor::Anonymous),
            0,
            "a lent fetch never opens the stranger's eye"
        );
    }

    /// A fetch that does not finish leaves no half standing: the staging
    /// folder goes whole, and a second create beside the dead first one
    /// meets no half where it looks.
    #[test]
    fn a_fetch_that_dies_in_the_middle_leaves_no_half_for_the_next() {
        let world = World::new().named(FETCH_REPO);
        give_release(&world, "v9.9.9");
        // The second download of the first fetch dies mid-file.
        let dead = SiteOnly {
            site: std::sync::Arc::new(
                Faulty::new(FakeSite::new(&world))
                    .on(Op::CodeHost(CodeHostOp::Download), Fault::SignedOut)
                    .after(1),
            ),
            shown: true,
        };
        let held = testing::TestDir::new("provision-fetch-half");
        let dir = held.join("release");
        let e = fetch_once(&dead, FETCH_REPO, "v9.9.9", &dir, &mut |_| {}).unwrap_err();
        assert!(e.contains("no longer good"), "{e}");
        assert!(!dir.exists(), "no half of the dead fetch stands");
        // The second fetch, to the same path, meets no half and stands.
        fetch_once(&fetcher(&world), FETCH_REPO, "v9.9.9", &dir, &mut |_| {}).unwrap();
        assert!(
            dir.join("install").is_file(),
            "the second fetch stands whole"
        );
    }

    /// The bound is the three passes' own, each pass carrying a bound of
    /// its own rather than the whole fetch one shared bound: a site that
    /// stops answering within it is refused at the pass it stands in, and
    /// the staging folder goes with the refusal. A site that answers each
    /// pass within that pass's bound is not refused by it.
    #[test]
    fn the_fetch_carries_its_own_time_bound() {
        let world = World::new().named(FETCH_REPO);
        give_release(&world, "v9.9.9");
        let held = testing::TestDir::new("provision-fetch-bound");
        let dir = held.join("release");
        // The clock past the bound the fetch takes for its passes: every
        // view of the site is already past its deadline.
        let wall = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        world
            .clock()
            .set(At::new(wall + PASS.as_secs() as i64 + 60));
        let e = fetch_once(&fetcher(&world), FETCH_REPO, "v9.9.9", &dir, &mut |_| {}).unwrap_err();
        assert!(e.contains("timed out"), "{e}");
        assert!(!dir.exists(), "a fetch the bound refused leaves no folder");
    }

    /// The runner of the proof below: it opens the real opener under the
    /// run's own root and nothing else. The fetch asks no other call of a
    /// runner, and a call that came anyway would name itself in the
    /// refusal rather than run a thing on the host.
    struct ProofRunner {
        root: std::path::PathBuf,
    }

    impl Runner for ProofRunner {
        fn machines(&self) -> impl Machines + '_ {
            crate::over_runner(self)
        }

        fn machine_host(&self) -> impl MachineHost + '_ {
            crate::over_runner(self)
        }

        fn ask(&self, program: &str, _args: &[String]) -> io::Result<Output> {
            Err(io::Error::other(format!(
                "the proof runs nothing: {program}"
            )))
        }

        fn run(&self, program: &str, _args: &[String]) -> io::Result<Output> {
            Err(io::Error::other(format!(
                "the proof runs nothing: {program}"
            )))
        }

        fn release_site(&self, repo: &str) -> Result<(std::sync::Arc<dyn Site>, bool), Unanswered> {
            crate::releases::files_site_eyes(self, &crate::layout::Layout::under(&self.root), repo)
        }
    }

    /// The proof the ruling asks beside the head: the fetch of a real
    /// release, asked first as a stranger through the pinned adapter's
    /// own child, into a folder of the run's own, checked and unpacked. It reaches
    /// the network and starts a real child, so it stands ignored: no
    /// chain and no forge runs it. A person runs it with the word
    /// `TEHAS_SERVED_PROOF` naming a root that holds the pinned adapter
    /// release under its own paths, and its log goes with the report.
    /// The pin's tag names the release it reads, so the proof and the
    /// tree's pin always stand on one release.
    #[test]
    #[ignore]
    fn the_served_fetch_reads_the_real_release_through_the_pinned_child() {
        let Some(root) = std::env::var_os("TEHAS_SERVED_PROOF") else {
            panic!("the proof stands only with TEHAS_SERVED_PROOF naming its own root");
        };
        let root = std::path::PathBuf::from(root);
        let pin = crate::adapter::parse_pin(crate::adapter::ADAPTER_PIN).unwrap();
        let repo = settings::RELEASE_REPO_DEFAULT;
        let dir = root.join("fetch");
        let _ = std::fs::remove_dir_all(&dir);
        let runner = ProofRunner { root };
        let mut said: Vec<String> = Vec::new();
        fetch_once(&runner, repo, &pin.tag, &dir, &mut |w| {
            said.push(w.to_owned())
        })
        .expect("the served fetch of the real release, checked");
        for name in super::release_files(&pin.tag) {
            let at = dir.join(&name);
            let meta =
                std::fs::symlink_metadata(&at).unwrap_or_else(|e| panic!("{}: {e}", at.display()));
            assert!(meta.is_file() && meta.len() > 0, "{name}: not landed whole");
        }
        let install = dir.join("install");
        let meta =
            std::fs::symlink_metadata(&install).expect("the installer, out of the checked tarball");
        assert!(meta.is_file() && meta.len() > 0, "the installer is no file");
        for w in &said {
            eprintln!("proof: {w}");
        }
        eprintln!(
            "proof: the fetch read {repo} at {} as a stranger, checked it whole and \
             unpacked its installer",
            pin.tag
        );
    }

    /// A run as the factory's user: root starts runuser by its whole path,
    /// and the user's tool folders reach the command only after the
    /// switch, never the `PATH` root's own program is found on.
    #[test]
    fn a_factory_users_run_starts_its_root_program_by_whole_path() {
        use crate::incus::argv::{Project, exec, tests::assert_root_starts_by_whole_path};
        let m = super::Machine {
            name: "a",
            user: "tehas",
            image: "images:debian/13",
            cpus: 1,
            memory_gib: 1,
        };
        let ids = crate::machines::Ids {
            uid: 1001,
            gid: 1001,
        };
        let run = m
            .user_run(ids, "/home/tehas", &["tehas", "status"])
            .unwrap();
        let argv = exec(&Project::default(), "a", &run).unwrap().argv();
        assert_root_starts_by_whole_path(&argv, "/home/tehas");
        assert!(
            argv.iter()
                .any(|w| w.starts_with("PATH=/home/tehas/tehas/bin:")),
            "the user's tools reach the command: {argv:?}"
        );
    }
}
