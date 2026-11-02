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

use std::io::{self, BufRead, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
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
    /// into a credential or a file of the chat's container travels here.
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

    fn incus(what: &str, args: &[&str]) -> Step {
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
    /// Let `time` pass between two questions. A fake lets none pass.
    fn pause(&self, time: Duration) {
        let _ = time;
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
        let out = Command::new(program)
            .args(args)
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Stdio::null())
            .output()
            .map_err(|e| io::Error::new(e.kind(), format!("{program}: {e}")))?;
        Ok(Output {
            status: out.status.code(),
            stdout: out.stdout,
            stderr: first_line(&out.stderr),
        })
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| io::Error::new(e.kind(), format!("{program}: {e}")))?;
        if let Some(mut pipe) = child.stdin.take() {
            pipe.write_all(stdin)?;
        }
        let out = child.wait_with_output()?;
        Ok(Output {
            status: out.status.code(),
            stdout: out.stdout,
            stderr: first_line(&out.stderr),
        })
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let out = Command::new(program)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| io::Error::new(e.kind(), format!("{program}: {e}")))?;
        Ok(Output {
            status: out.status.code(),
            stdout: out.stdout,
            stderr: first_line(&out.stderr),
        })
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
    ]
}

/// How long a container gets to boot. A boot takes seconds, so this is long
/// enough for a loaded host, and short enough to tell a person soon.
const BOOT_LIMIT: Duration = Duration::from_secs(300);
const BOOT_PAUSE: Duration = Duration::from_secs(2);
/// `timeout` ends one question: `incus exec` has no limit of its own, and
/// [`BOOT_LIMIT`] is only looked at between questions.
const BOOT_ASK: &str = "20s";
const BOOT_KILL: &str = "--kill-after=2s";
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
            .map_err(|e| format!("{}: {e}", step.what))?;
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
/// the one its installer carries. The installer checks the tarball with it;
/// industry checks the installer. Never a key from the download.
pub const RELEASE_KEY: &str = "untrusted comment: minisign public key FE1F47199BDF1A8A
RWSKGt+bGUcf/pFFK6N3AH4IsoKXMavxd+h5Es5pIZiM9H87h949SG12
";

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

/// Download the release at `tag` from `repo` into `dir` and check the
/// installer's signature against `key`, a file holding [`RELEASE_KEY`].
/// `token` is the bot's, for a repository gh is not signed in to; it goes
/// to gh in its environment, never on the command line.
pub fn fetch_steps(
    repo: &str,
    tag: &str,
    dir: &Path,
    key: &Path,
    token: Option<&str>,
) -> Vec<Step> {
    let [tarball, ..] = release_files(tag);
    let dir_s = dir.display().to_string();
    let mut download = Step::new(
        &format!("download tehas {tag} from {repo}"),
        "gh",
        [
            "release",
            "download",
            tag,
            "-R",
            repo,
            "-p",
            &format!("{tarball}*"),
            "-p",
            "install",
            "-p",
            "install.minisig",
            "-D",
            &dir_s,
        ]
        .map(str::to_owned)
        .to_vec(),
    );
    if let Some(t) = token {
        download.env.push(("GH_TOKEN".to_owned(), t.to_owned()));
    }
    let check = Step::new(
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
    );
    vec![download, check]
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
    /// Where the app's key is on the machine for `tehas setup` to install,
    /// when the instance names an app.
    pub app_key: Option<String>,
}

impl Setup {
    /// The arguments after `tehas`.
    pub fn args(&self) -> Vec<String> {
        let i = &self.instance;
        let mut args: Vec<String> = [
            "setup",
            "--repo",
            &i.repo,
            "--labellers",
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
        if let (Some(app), Some(key)) = (&i.app, &self.app_key) {
            args.extend([
                "--app-id".to_owned(),
                app.id.to_string(),
                "--app-installation".to_owned(),
                app.installation.to_string(),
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

/// One file of the factory's instance directory, and the copy of it that is
/// pushed: the factory's own under its directory, or industry's copy of
/// `instance.env` and of `models.json` for a factory that has none of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceFile {
    /// The name tehas reads it under, in its instance directory.
    pub name: String,
    /// The file the push reads.
    pub from: PathBuf,
}

impl InstanceFile {
    /// The one way to name a file for a push, from the one lookup that decided
    /// both: `from` is a regular file this machine can read now, so a step
    /// cannot name a file that is not there.
    fn new(name: &str, from: PathBuf) -> Option<InstanceFile> {
        let real = std::fs::metadata(&from).is_ok_and(|m| m.is_file());
        real.then(|| InstanceFile {
            name: name.to_owned(),
            from,
        })
    }
}

/// The files of `f`'s instance directory that go on the machine, in the order
/// they are pushed, each with the copy of it to push:
/// `settings::FACTORY_FILES` but `factory.toml`, and only those that are
/// there. `instance.env` is always one: industry writes the copy it pushes,
/// in `industry_work`, the directory beside the `instance.env` it holds for
/// this run. A factory with no `models.json` of its own gets industry's,
/// pointed at the gateway, which is the file of that name in the same
/// directory; a factory with one pushes its own. One lookup per file decides
/// both its name and its source, through [`InstanceFile::new`], so a push
/// cannot name a file that was never there: the list [`install`] builds and the
/// list the upgrade's early push builds are both built here, once.
fn instance_files(f: &settings::Factory, industry_work: &Path) -> Vec<InstanceFile> {
    settings::FACTORY_FILES
        .into_iter()
        .filter(|file| *file != "factory.toml")
        .filter_map(|name| {
            // One decision per name: where its copy is, and whether it is
            // there at all. The two files industry writes replace the factory's
            // own, so they are named where they are actually written.
            let own = f.dir.join(name);
            let from = match name {
                settings::INSTANCE_ENV => industry_work.join(name),
                settings::MODELS => {
                    if own.is_file() {
                        own
                    } else {
                        industry_work.join(name)
                    }
                }
                _ => own,
            };
            InstanceFile::new(name, from)
        })
        .collect()
}

/// The arguments of `incus file push` for one file of a factory's: the only
/// shape of that command industry builds for a factory's file, so the install
/// and the upgrade's early push cannot ask for it differently. Only the
/// owner on the machine reads what is pushed.
fn push_args(m: &Machine<'_>, ids: Ids, from: &Path, to: &str) -> Vec<String> {
    let uid = ids.uid.to_string();
    let gid = ids.gid.to_string();
    [
        "file",
        "push",
        &from.display().to_string(),
        &format!("{}{to}", m.name),
        "--uid",
        &uid,
        "--gid",
        &gid,
        "--mode",
        "0600",
    ]
    .iter()
    .map(|a| (*a).to_owned())
    .collect()
}

/// Write the instance files an upgrade pushes before `tehas update --to`, in
/// a directory of the run's own, and push them: the one list `instance_files`
/// builds and the one source per file the install pushes, so the two pushes
/// cannot differ by construction.
///
/// `kept`, what [`previous`] copied aside before this was called, goes back in
/// place when a push fails: tehas reads the instance on every command, so a
/// factory left drained cannot be left building its image on files from a
/// release it does not run.
pub fn stage_instance_files<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    name: &str,
    m: &Machine<'_>,
    ids: Ids,
    kept: &[String],
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    // The run's own directory, removed when this ends: it holds the copies the
    // pushes read, and the value lives to the end of the pushes, so a push
    // cannot be handed a source that is already gone.
    let work = Scratch::new(name).map_err(|e| format!("a scratch directory: {e}"))?;
    let files = write_instance_files(settings, name, work.path())?;
    let pushed = run_steps(runner, &instance_file_steps(m, ids, &files), say);
    // Same as the install: the run's own directory goes when this ends, and a
    // removal that failed is named rather than lost.
    let leaked = work.leak();
    let e = match pushed {
        Ok(()) => match leaked {
            Some(leak) => return Err(format!("the instance files were pushed; {leak}")),
            None => return Ok(()),
        },
        Err(e) => e,
    };
    // The machine has the new files and tehas has not been moved to the
    // release they belong to: put back what was there.
    let back = run_steps(runner, &restore_steps(m, ids, kept), say);
    let e = match leaked {
        Some(leak) => format!("{e}; {leak}"),
        None => e,
    };
    Err(match (back, kept.is_empty()) {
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
    })
}

/// Write `text` as a new file only its owner can read, as [`install`] does
/// for the tokens: a scratch file is read by no one but the run that made it.
fn write_private(path: &Path, text: &str) -> Result<(), String> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Write the instance files of `name` into `dir` and return the list its
/// pushes read: the `instance.env` with the size's concurrency, and, for a
/// factory with none of its own, `models.json` pointed at the gateway. The
/// files are written and the list built from them here, in that order, so a
/// push cannot name a file that is not on disk.
///
/// It refuses a name that is not one, a factory that is not there, a size that
/// is not, a factory on industry's models whose pool has no model server, and
/// one with no `models.json` whose `industry.toml` has no `[gateway]`; it
/// writes the files at 0600, only the run's owner reading them. The pool is
/// checked here too: an upgrade drains the factory before it stages the files,
/// so a pool with no model server has to be refused by the function that builds
/// the file for it, not only by a call made elsewhere before the drain.
///
/// `dir` is the directory the run owns and removes: the tests of this crate
/// name this to inspect a staged file before it is pushed, and
/// [`stage_instance_files`] is what production uses, because it holds `dir`
/// while the pushes read it. A caller that takes the list and drops the
/// directory gets pushes that fail on a missing file, which is why the list
/// itself stays unexported.
pub fn write_instance_files(
    settings: &settings::Settings,
    name: &str,
    dir: &Path,
) -> Result<Vec<InstanceFile>, String> {
    if !settings::is_name(name) {
        // Checked first: the name goes into the path of the directory the
        // scratch files are written in, so no caller that skipped the settings'
        // own check gets a scratch named after arbitrary bytes.
        return Err(format!("{name}: not a factory name"));
    }
    let f = settings
        .factories
        .get(name)
        .ok_or_else(|| format!("no factory {name} in factories"))?;
    let size = settings
        .sizes
        .get(&f.size)
        .ok_or_else(|| format!("{name}: no size {}", f.size))?;
    pool_has_servers(settings, f)?;
    let via_gateway = !f.has_own_models();
    let models = match (&settings.gateway, via_gateway) {
        (_, false) => None,
        (Some(g), true) => Some(gateway_models(&g.models, &g.url, &f.pool)?),
        (None, true) => {
            return Err(format!(
                "{name} has no models.json and industry.toml has no [gateway]"
            ));
        }
    };
    let repo_env = f.dir.join(settings::INSTANCE_ENV);
    let env_text =
        std::fs::read_to_string(&repo_env).map_err(|e| format!("{}: {e}", repo_env.display()))?;
    // Only the owner can read what goes on the machine, as the tokens are:
    // the file carries the factory's reference to the gateway's key.
    write_private(
        &dir.join(settings::INSTANCE_ENV),
        &instance_env(&env_text, size.concurrency),
    )?;
    if let Some(text) = &models {
        write_private(&dir.join(settings::MODELS), text)?;
    }
    Ok(instance_files(f, dir))
}

/// The steps that push the factory's instance files into place. Only the
/// instance: not the tokens, the app's key or the line naming the instance.
pub fn instance_file_steps(m: &Machine<'_>, ids: Ids, files: &[InstanceFile]) -> Vec<Step> {
    let instance = instance_on_machine(m.user);
    files
        .iter()
        .map(|f| {
            let instance_file = format!("{instance}/{}", f.name);
            Step::new(
                &format!("push {}", f.name),
                "incus",
                push_args(m, ids, &f.from, &instance_file),
            )
        })
        .collect()
}

/// Where the factory's files come from on this machine.
pub struct Sources<'a> {
    pub from: From<'a>,
    /// `factories/<project>/`.
    pub instance: &'a Path,
    /// The files of it tehas reads, each with the copy pushed: all but
    /// `factory.toml`, from `instance_files`.
    pub instance_files: &'a [InstanceFile],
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
    /// Switch the factory's MCP server on: it is in `[chat]`, and its
    /// tokens carry the switch and the key.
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

/// [`install_steps`], in its [`Parts`].
pub fn install_parts(m: &Machine<'_>, ids: Ids, src: &Sources<'_>) -> Parts {
    let home = m.home();
    let platform = m.platform();
    let current = m.current();
    let config = format!("{home}/.config/tehas");
    let instance = instance_on_machine(m.user);
    let owner = format!("{}:{}", m.user, m.user);
    let root = |args: &[&str]| m.root(args);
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
    for step in instance_file_steps(m, ids, src.instance_files) {
        steps.push(incus(&step.what, step.args));
    }
    steps.extend([
        incus(
            "point tehas at the instance",
            push_args(m, ids, src.instance_dir, &format!("{config}/instance-dir")),
        ),
        incus(
            "push the tokens",
            push_args(m, ids, src.env, &format!("{config}/env")),
        ),
    ]);
    if let Some(key) = src.app_key {
        // From a release, tehas setup installs the key; from a checkout
        // nothing does, so it goes where tehas reads it.
        let to = match &src.from {
            From::Release { .. } => app_key_for_setup(m.user),
            From::Checkout { .. } => app_key_on_machine(m.user),
        };
        steps.push(incus("push the app's key", push_args(m, ids, key, &to)));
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
            finish.push(start_units);
            finish.push(start_router);
            finish.push(as_user(
                m,
                ids,
                &current,
                "install.sh --check",
                &["./install.sh", "--check"],
            ));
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
    }
    Parts {
        prepare,
        apply: steps,
        finish,
    }
}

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
    run_steps(runner, &parts.finish, say)
}

/// The factory's `instance.env` with its size's concurrency. tehas sources
/// the file as shell, so the last line wins; settings refuse the variable in
/// the repository's copy, so there is no other to win over.
pub fn instance_env(text: &str, concurrency: u32) -> String {
    let mut out = text.to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!(
        "# Set by industry from the factory's size.\nTEHAS_TICKET_CONCURRENCY={concurrency}\n"
    ));
    out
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

/// What of the tokens reaches factory `name`. Nothing named `INDUSTRY_*`:
/// those are industry's own, the real model tokens and every factory's
/// gateway key among them. A factory that goes through the gateway
/// (`gateway` names the providers of industry's `models.json`) gets its own
/// key under each provider's name, `TEHAS_MODEL_KEY_<PROVIDER>`, as tehas
/// reads a provider's key, and no other model token.
pub fn factory_tokens(
    tokens: &str,
    name: &str,
    gateway: Option<&[String]>,
) -> Result<String, String> {
    let key_env = settings::gateway_key_env(name);
    let key = value_of(tokens, &key_env);
    let mut out: String = tokens
        .lines()
        .filter(|l| match sets(l) {
            Some(n) if settings::is_industry_env(n) => false,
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

/// The tokens of a factory in `[chat]`: `tokens` with its MCP server
/// switched on and given the factory's key from industry's secrets
/// (`all`), the one the chat reads with. tehas reads both from
/// `~/.config/tehas/env`; a line of the secrets that sets any of
/// [`settings::MCP_SETTINGS`] is left out, so the server has industry's key
/// alone.
pub fn with_mcp(tokens: &str, all: &str, name: &str) -> Result<String, String> {
    let key_env = settings::mcp_key_env(name);
    let key = value_of(all, &key_env).ok_or_else(|| {
        format!(
            "{name} is in [chat] and has no MCP key: set {key_env} in industry's secrets (init generates it)"
        )
    })?;
    if !settings::is_mcp_key(&key) {
        return Err(format!(
            "{key_env}: an MCP key is at least 32 characters of A-Za-z0-9_-"
        ));
    }
    let mut out: String = tokens
        .lines()
        .filter(|l| sets(l).is_none_or(|n| !settings::MCP_SETTINGS.contains(&n)))
        .map(|l| format!("{l}\n"))
        .collect();
    out.push_str(&format!(
        "# Set by industry: the chat reads this factory through its MCP server.\n\
         TEHAS_MCP=1\nTEHAS_MCP_KEYS={key}\n"
    ));
    Ok(out)
}

/// The bot's token in the factory's tokens, for the release download.
pub fn github_token(tokens: &str) -> Option<String> {
    value_of(tokens, "GH_TOKEN")
}

/// The private key of a factory's GitHub App in its tokens: the PEM file
/// whose base64 is [`github_app::KEY`], checked to be an RSA key. None when
/// the tokens have none.
pub fn app_key(tokens: &str) -> Result<Option<String>, String> {
    value_of(tokens, github_app::KEY)
        .map(|b64| github_app::pem_of_base64(&b64))
        .transpose()
}

/// The tokens of a factory that acts as an app: without `GH_TOKEN`, so no
/// user's token reaches it.
pub fn without_github_token(tokens: &str) -> String {
    tokens
        .lines()
        .filter(|l| sets(l) != Some("GH_TOKEN"))
        .map(|l| format!("{l}\n"))
        .collect()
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
/// provider. Nothing else of a provider survives: no backup endpoint (failover
/// between a pool's servers is the gateway's), and no header or token that
/// could carry a credential onto the machine.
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
        // What the file keeps of a provider is what industry rewrites, plus the
        // model list. A header, a token or any other member is dropped rather
        // than pushed: industry's models are the settings' own, and the loader
        // is not on this path, so a credential that reached the file another
        // way does not reach the machine with it.
        let models = p.remove("models");
        p.clear();
        if let Some(models) = models {
            p.insert("models".into(), models);
        }
        p.insert("baseUrl".into(), format!("{url}/{pool}/v1").into());
        p.insert("apiKey".into(), key(name).into());
    }
    let mut text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    text.push('\n');
    Ok(text)
}

/// The factory's tokens: `<secrets>/industry.env`, which every factory
/// gets, with `<secrets>/<project>.env` over it. At least one must be there.
pub fn tokens(secrets: &Path, repo: &Path, name: &str) -> Result<String, String> {
    let shared = tokens_file(secrets, repo, SHARED)?;
    let own = tokens_file(secrets, repo, &format!("{name}.env"))?;
    if shared.is_none() && own.is_none() {
        return Err(format!(
            "no tokens: put them in {}/{SHARED}, or {}/{name}.env for this factory alone",
            secrets.display(),
            secrets.display()
        ));
    }
    let read = |p: Option<PathBuf>| match p {
        Some(p) => std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display())),
        None => Ok(String::new()),
    };
    Ok(merge_tokens(&read(shared)?, &read(own)?))
}

/// Refuse a factory on industry's models whose pool has no model server:
/// `tehas setup` would fail on it, after the machine is made or drained.
/// [`write_instance_files`] calls it too, so the function that builds the
/// gateway's file owns the check on the gateway's pool and a caller cannot
/// reach the file without it.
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

/// Make or bring up to date the machine of factory `name`.
pub fn create<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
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
    let models = match (&settings.gateway, via_gateway) {
        (_, false) => None,
        (Some(g), true) => Some(gateway_models(&g.models, &g.url, &f.pool)?),
        (None, true) => {
            return Err(format!(
                "{name} has no models.json and industry.toml has no [gateway]"
            ));
        }
    };
    let gateway_providers = match &models {
        Some(text) => Some(providers(text)?),
        None => None,
    };
    let repo_env = f.dir.join(settings::INSTANCE_ENV);
    let env_text =
        std::fs::read_to_string(&repo_env).map_err(|e| format!("{}: {e}", repo_env.display()))?;
    let app = settings::github_app_in_env(&env_text)
        .map_err(|p| format!("{}: {}", repo_env.display(), p.join("; ")))?;
    let all_tokens = tokens(secrets, repo, name)?;
    // The key is checked before anything is touched: a factory that names an
    // app and has no good key would stop at tehas setup, after the machine.
    let app_pem = match &app {
        None => None,
        Some(_) => Some(app_key(&all_tokens)?.ok_or_else(|| {
            format!(
                "{name} names a GitHub App and has no key: set {} in industry's secrets, or in {name}'s own for an app of its own",
                github_app::KEY
            )
        })?),
    };
    let mut tokens = factory_tokens(&all_tokens, name, gateway_providers.as_deref())?;
    if app.is_some() {
        tokens = without_github_token(&tokens);
    }
    let mcp = settings
        .chat
        .as_ref()
        .is_some_and(|c| c.factories.iter().any(|f| f == name));
    if mcp {
        tokens = with_mcp(&tokens, &all_tokens, name)?;
    }
    let m = Machine {
        name,
        user,
        image,
        cpus: size.cpus,
        memory_gib: size.memory_gib,
    };

    let work = Scratch::new(name).map_err(|e| format!("a scratch directory: {e}"))?;
    let dir = work.path();
    let instance_dir = dir.join("instance-dir");
    std::fs::write(&instance_dir, format!("{}\n", instance_on_machine(user)))
        .map_err(|e| format!("{}: {e}", instance_dir.display()))?;
    // Only the owner can read the merged tokens, in a directory only the
    // owner can enter, removed when the run ends.
    let env = dir.join("env");
    write_private(&env, &tokens)?;
    let models_file = match &models {
        Some(text) => {
            let path = dir.join(settings::MODELS);
            write_private(&path, text)?;
            Some(path)
        }
        None => None,
    };
    let app_key_file = match &app_pem {
        Some(pem) => {
            let path = dir.join("github-app.pem");
            write_private(&path, pem)?;
            Some(path)
        }
        None => None,
    };
    let instance_env_file = dir.join(settings::INSTANCE_ENV);
    write_private(
        &instance_env_file,
        &instance_env(&env_text, size.concurrency),
    )?;
    // The list and the source of every file are chosen here, once, from the
    // files this run has just written: what the install pushes is what this
    // says, and the upgrade's early push reads the same list from the same
    // place.
    let instance_files: Vec<InstanceFile> = instance_files(f, dir);

    let run = match source {
        settings::Source::Checkout { platform } => {
            let checkout = work.path().join("platform");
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
                app_key: app_key_file.as_deref(),
                mcp,
            };
            apply(runner, &m, ids, &src, say)
        }
        settings::Source::Release { repo: release_repo } => {
            // What tehas setup is given is checked before anything is
            // downloaded or touched: each value goes on a command line.
            let instance = settings::instance_in_env(&env_text)
                .map_err(|p| format!("{}: {}", repo_env.display(), p.join("; ")))?;
            let models_text = match &models {
                Some(text) => text.clone(),
                None => {
                    let own = f.dir.join(settings::MODELS);
                    std::fs::read_to_string(&own).map_err(|e| format!("{}: {e}", own.display()))?
                }
            };
            let setup = Setup {
                endpoint: endpoint(&models_text, &instance.provider)?,
                app_key: instance.app.as_ref().map(|_| app_key_for_setup(user)),
                instance,
            };
            // A machine already at the tag needs no download and no
            // installer: tehas update moved it there, or an earlier create
            // did. A machine that is not there yet answers no.
            let installed = runner
                .ask("incus", &at_tag(&m, &f.tag))
                .is_ok_and(|o| o.ok());
            let release_dir = work.path().join("tehas-release");
            if !installed {
                std::fs::create_dir(&release_dir)
                    .map_err(|e| format!("{}: {e}", release_dir.display()))?;
                let key = work.path().join("minisign.pub");
                std::fs::write(&key, RELEASE_KEY).map_err(|e| format!("{}: {e}", key.display()))?;
                let token = match (&app, &app_pem) {
                    (Some(app), Some(pem)) => Some(crate::github_app::mint(
                        runner,
                        app.id,
                        app.installation,
                        pem,
                        github_app::now(),
                    )?),
                    _ => github_token(&all_tokens),
                };
                fetch_release(
                    runner,
                    release_repo,
                    &f.tag,
                    &release_dir,
                    &key,
                    token.as_deref(),
                    say,
                )?;
            }
            run_steps(runner, &machine_steps(&m), say)?;
            if installed {
                say(&format!("tehas {} is installed", f.tag));
            } else {
                run_steps(runner, &release_steps(&m, &release_dir, &f.tag), say)?;
            }
            let ids = ids(runner, &m)?;
            run_steps(runner, &machine_extra_steps(&m, ids, &f.machine), say)?;
            let src = Sources {
                from: From::Release { setup: &setup },
                instance: &f.dir,
                instance_files: &instance_files,
                instance_env: &instance_env_file,
                models: models_file.as_deref(),
                instance_dir: &instance_dir,
                env: &env,
                app_key: app_key_file.as_deref(),
                mcp,
            };
            apply(runner, &m, ids, &src, say)
        }
    };
    // The directory is the run's own and goes when this ends; when it does
    // not, the fact is put in the failure rather than dropped, as it holds the
    // factory's tokens and its reference to the gateway's key.
    run.map_err(|e| match work.leak() {
        Some(leak) => format!("{e}; {leak}"),
        None => e,
    })
}

/// Download the release and check its installer, stopping before any
/// machine is touched when the release lacks a file: a tag from before the
/// installer existed cannot make a factory this way.
fn fetch_release<R: Runner>(
    runner: &R,
    repo: &str,
    tag: &str,
    dir: &Path,
    key: &Path,
    token: Option<&str>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let [download, check] =
        <[Step; 2]>::try_from(fetch_steps(repo, tag, dir, key, token)).expect("two steps");
    run_steps(runner, &[download], say)?;
    let missing: Vec<String> = release_files(tag)
        .into_iter()
        .filter(|f| !dir.join(f).is_file())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "the release {tag} of {repo} lacks {}; industry installs from a release with an installer (tehas v0.10.0 or later)",
            missing.join(", ")
        ));
    }
    run_steps(runner, &[check], say)
}

/// A directory of this run's own, removed when dropped. Made new, never one
/// found there: it gets the tokens' neighbours. Whoever holds the files it
/// wrote holds this with them: a directory that vanished under a push would
/// fail a step for no reason. Its [`Scratch::leak`] says why the removal did
/// not happen, so a run that holds the factory's tokens can put that in its
/// own failure instead of losing the directory in silence.
struct Scratch {
    dir: PathBuf,
    leaked: Mutex<Option<String>>,
}

impl Scratch {
    fn new(name: &str) -> io::Result<Scratch> {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "industry-create-{name}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        // Made new, never one found there: it gets the tokens' neighbours.
        std::fs::create_dir(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        Ok(Scratch {
            dir,
            leaked: Mutex::new(None),
        })
    }

    /// Where the run's files are written.
    fn path(&self) -> &Path {
        &self.dir
    }

    /// Why the directory is still there, when it is: a line a caller puts in
    /// its own failure.
    fn leak(&self) -> Option<String> {
        self.leaked.lock().unwrap().clone()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let left = std::fs::remove_dir_all(&self.dir)
            .err()
            .filter(|e| e.kind() != io::ErrorKind::NotFound);
        if let Some(e) = left {
            *self.leaked.lock().unwrap() =
                Some(format!("{} was left behind: {e}", self.dir.display()));
        }
    }
}
