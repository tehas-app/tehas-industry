//! Every Incus command line the adapter runs, and nothing else writes one.
//! While callers move onto the port (IND-G1 slices 3 to 12) each line here
//! is the one the caller runs today, word for word, so the old string fakes
//! still pin it.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use crate::create::{BOOT_ASK, BOOT_KILL, HostLine, WAIT_FIRST};
use crate::machines::{
    Bound, BridgeSpec, Force, GUEST_KILL_AFTER, GuestFile, GuestPath, HostCommand, HostPath, Kind,
    MachineSpec, NameSuffix, Nic, Note, OfSetup, Owner, PUSH_BOUND, ProgramName, PutFile, Run,
    Size, USER_BOUND, UserName, Who,
};

/// The one spelling of the program.
pub(crate) const PROGRAM: &str = "incus";

/// The keys of industry's own notes on a machine.
pub(crate) const HOLD_KEY: &str = "user.industry.hold";
pub(crate) const DRAIN_KEY: &str = "user.industry.drain";
pub(crate) const ANNEX_KEY: &str = "user.industry.annex";
pub(crate) const INSTALL_KEY: &str = "user.industry.install";

/// The bridge the machines are on.
pub const BRIDGE: &str = "incusbr0";

/// The storage pool and the default profile a host is given at init.
pub const PRESEED: &str = "storage_pools:
- name: default
  driver: dir
profiles:
- name: default
  devices:
    root:
      path: /
      pool: default
      type: disk
";

/// Writes standard input to `$1`, owned by `$2` (`user:group`) with mode
/// `$3`: beside it first, then renamed over it. `$4` is how many bytes there
/// are: a pipe that breaks ends as one that is done does. A run that fails
/// leaves the file that was there, and nothing beside it. A folder at `$1` is
/// refused, and so is a link to one: `mv -T` of coreutils replaces the link,
/// that of busybox refuses it. It reads fd 0 with
/// cat because under `incus exec` fd 0 is the host's pipe, which a process in
/// an unprivileged container may read but not open again as `/dev/stdin`.
/// The host's own files go the same way: `install /dev/stdin` failed there
/// too, under `industry upgrade` on a host, with "No such file or directory".
pub const PUT_SH: &str = "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" \
    && rm -f \"$t\" && { cat > \"$t\" \
    && { [ \"$(wc -c < \"$t\")\" -eq \"$4\" ] \
    || { echo \"$1: not the $4 bytes expected\" >&2; false; }; } \
    && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" \
    && if [ -L \"$1\" ] && [ -d \"$1\" ]; then echo \"$1: a link to a folder\" >&2; false; fi \
    && mv -fT \"$t\" \"$1\" \
    || { rm -f \"$t\"; exit 1; }; }";

/// [`PUT_SH`] for a file of a user, run as that user: `$1` is the file, `$2`
/// its mode and `$3` how many bytes there are. What a run that was cut left
/// beside the file goes first. A folder at `$1` is refused.
pub const PUT_AS_USER_SH: &str = "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" \
    && rm -f \"$t\" && { { cat > \"$t\" \
    && [ \"$(wc -c < \"$t\")\" -eq \"$3\" ] \
    || { echo \"$1: not the $3 bytes expected\" >&2; false; }; } \
    && chmod \"$2\" \"$t\" && mv -fT \"$t\" \"$1\" || { rm -f \"$t\"; exit 1; }; }";

/// Runs the words after `$1` once no other step that began so holds `$1`, a
/// folder of this user: the lock is on the folder itself, so no file of it is
/// made or followed. Whoever may read the folder can hold the lock too, so the
/// home's mode says who can keep these steps waiting. The command keeps the
/// lock for as long as it runs itself, whoever waits for it. `flock` is
/// util-linux's, which Debian and Ubuntu always have; a machine without it runs
/// the command as it is. After `$2` seconds of waiting it ends with [`HELD`], the command not
/// run.
pub const ALONE_SH: &str = "if command -v flock > /dev/null; then \
    exec 9< \"$1\" && flock -w \"$2\" -E 75 9 || exit; fi; shift 2; exec \"$@\"";

/// How [`ALONE_SH`] ends when another step still holds the folder.
pub(crate) const HELD: i32 = 75;

/// How long before its limit in the machine a step gives up its wait for the
/// lock, so that it says so itself.
const HELD_MARGIN: Duration = Duration::from_secs(10);

/// The folder whose lock a `tehas setup` holds: root's, on every machine, open
/// to the factory's user, and of no step's making or moving. The steps on the
/// files lock the homes, and tehas a file of its own, never this one.
const SETUP_LOCK: &str = "/home";

/// Runs the words after `$1`, a `tehas setup`, with the lock on the folder `$1`
/// held by the shell that waits for it: it ends with the setup, and what the
/// setup starts does not hold it. A signal is the setup's to end by, so the
/// shell waits on. Where another one holds it, it ends with [`SETUP_HELD`], the
/// command not run. A machine without `flock` runs the command as it is.
pub const SETUP_SH: &str = "if command -v flock > /dev/null; then \
    exec 9< \"$1\" && flock -n -E 113 9 || exit; shift; trap : HUP INT TERM; \
    \"$@\" 9<&-; exit; fi; shift; exec \"$@\"";

/// Runs the words after `$1` unless a `tehas setup` holds the folder `$1`
/// ([`SETUP_SH`]): then it ends with [`SETUP_HELD`].
pub const AFTER_SETUP_SH: &str = "if command -v flock > /dev/null; then \
    exec 9< \"$1\" && flock -n -s -E 113 9 || exit; exec 9<&-; fi; shift; exec \"$@\"";

/// How [`SETUP_SH`] and [`AFTER_SETUP_SH`] end where a setup is at work.
pub(crate) const SETUP_HELD: i32 = 113;

/// The words in front of a command that stands so to a `tehas setup`.
fn of_setup(setup: OfSetup) -> Vec<String> {
    let script = match setup {
        OfSetup::Is => SETUP_SH,
        OfSetup::After => AFTER_SETUP_SH,
    };
    words(&["sh", "-c", script, "setup", SETUP_LOCK])
}

/// The words in front of a command that runs alone among the steps of `user`,
/// or of root's for none, ended after `limit`: its home is the lock.
fn alone(user: Option<&UserName>, limit: Duration) -> Vec<String> {
    let home = user.map_or("/root".to_owned(), |u| format!("/home/{}", u.as_str()));
    let mut out = words(&["sh", "-c", ALONE_SH, "alone"]);
    out.push(home);
    let wait = limit.saturating_sub(HELD_MARGIN).as_secs().max(1);
    out.push(wait.to_string());
    out
}

/// [`alone`] for a file written to a machine within `bound`, ended there
/// before the host stops waiting: a write that waits for the lock is not
/// carried out after its step has failed.
fn alone_within(user: Option<&UserName>, bound: Duration) -> Vec<String> {
    let limit = crate::bounds::guest_limit(bound).unwrap_or(GUEST_KILL_AFTER);
    let mut out = vec![
        "timeout".to_owned(),
        kill_after(),
        limit.as_secs().to_string(),
    ];
    out.extend(alone(user, limit));
    out
}

/// The throwaway container the bridge probe makes and removes, and its image.
pub(crate) const PROBE: &str = "industry-check";
const PROBE_IMAGE: &str = "images:alpine/3.22";
/// Prints each host of `$2` on that answers on port 443, asked side by side
/// and each again until it answers or `$1` seconds are over: a machine that
/// has just started has no network for its first seconds. A try takes 3 s at
/// most, a name that does not resolve too. Only the connect is asked: a host
/// that serves nothing at `/` is reached all the same.
const REACHED_SH: &str = "end=$(($(date +%s) + $1)); shift; for h do \
    (until timeout 3 nc -z -w 3 \"$h\" 443 2>/dev/null; \
    do [ \"$(date +%s)\" -lt \"$end\" ] || exit; sleep 1; done; echo \"$h\") & done; wait";
/// `$1` of [`REACHED_SH`]: with its last pause and its last try the line ends
/// inside the bound on a question, 25 s.
const REACHED_FOR: &str = "18";

/// How long `timeout` waits after a limit before it kills: on the host for
/// a pull, as in a machine for a run's `guest_limit` ([`GUEST_KILL_AFTER`]).
fn kill_after() -> String {
    format!("--kill-after={}s", GUEST_KILL_AFTER.as_secs())
}

/// The project the run's machine lines name, from `[backend] project` or a
/// command's `--project`. None writes the lines exactly as they were: the
/// client's own selected project answers, as today. How a line names it is
/// written here (R1): one word in front of the subcommand, `--project`, moves
/// the whole question into the project, but for `query`, which refuses the
/// flag and takes the project in the address it asks (#3394).
///
/// The name goes into that address as it is. It is lowercase letters, digits
/// and `-` by `settings::is_name`, held where it is read: `[backend] project`
/// by the settings, a run's `--project` by industry's `check_project`.
///
/// The host's own questions ask no project: `version` and `project list`
/// read the client and its selected project, and the storage, the bridge
/// and a first `init` are the server's, not a project's. Everything about
/// a machine, and the default profile a machine boots from, names one when
/// the run does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Project(Option<String>);

impl Project {
    pub(crate) fn new(name: Option<String>) -> Project {
        Project(name)
    }

    /// The flag as one word, when a project is named.
    fn flag(&self) -> Option<String> {
        self.0.as_ref().map(|p| format!("--project={p}"))
    }

    /// The address `path` of a `query`, in the project when one is named.
    fn address(&self, path: String) -> String {
        match &self.0 {
            Some(p) => format!("{path}?project={p}"),
            None => path,
        }
    }

    /// `args` with the flag first: for a line whose program is `incus`.
    pub(crate) fn first(&self, args: Vec<String>) -> Vec<String> {
        match self.flag() {
            Some(f) => std::iter::once(f).chain(args).collect(),
            None => args,
        }
    }

    /// `args` with the flag inserted after position `at`: for a line run
    /// under `timeout` or `bash`, where `incus` is a word inside, not the
    /// program.
    pub(crate) fn after(&self, args: Vec<String>, at: usize) -> Vec<String> {
        match self.flag() {
            Some(f) => {
                let mut out = args[..=at].to_vec();
                out.push(f);
                out.extend(args[at + 1..].iter().cloned());
                out
            }
            None => args,
        }
    }
}

/// The factory's own Docker daemon needs nesting, and the two system calls
/// Docker in a container needs answered by the host.
const FACTORY_CONFIG: [&str; 3] = [
    "security.nesting=true",
    "security.syscalls.intercept.mknod=true",
    "security.syscalls.intercept.setxattr=true",
];

/// One command line: the program and its words. Built here only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub(crate) program: &'static str,
    pub(crate) args: Vec<String>,
}

impl Line {
    pub(crate) fn incus(args: Vec<String>) -> Line {
        Line {
            program: PROGRAM,
            args,
        }
    }

    pub fn program(&self) -> &'static str {
        self.program
    }

    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// The program and its words, as a sample names them.
    pub fn argv(&self) -> Vec<String> {
        std::iter::once(self.program.to_owned())
            .chain(self.args.iter().cloned())
            .collect()
    }
}

fn words(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

/// A duration as `timeout` takes it: whole hours, minutes or seconds.
fn span(s: u64) -> String {
    if s.is_multiple_of(3600) {
        format!("{}h", s / 3600)
    } else if s.is_multiple_of(60) {
        format!("{}m", s / 60)
    } else {
        format!("{s}s")
    }
}

/// A limit for `timeout` in whole seconds, rounded up. None under one
/// second, and None where rounding up would overflow: `timeout` reads 0 as
/// no limit at all.
pub(crate) fn whole_secs(d: Duration) -> Option<u64> {
    if d < Duration::from_secs(1) {
        return None;
    }
    d.as_secs().checked_add(u64::from(d.subsec_nanos() > 0))
}

pub(crate) fn state(p: &Project, n: &str) -> Line {
    Line::incus(vec![
        "query".to_owned(),
        p.address(format!("/1.0/instances/{n}/state")),
    ])
}

/// `incus list`, filtered to the name `n`: it prints the name when the
/// machine is there and nothing when it is not.
pub(crate) fn exists(p: &Project, n: &str) -> Line {
    Line::incus(p.first(vec![
        "list".to_owned(),
        "--format".to_owned(),
        "csv".to_owned(),
        "-c".to_owned(),
        "n".to_owned(),
        format!("^{n}$"),
    ]))
}

/// Every machine's name and the mark of the annex it was launched for, empty
/// on the others, one machine a line.
pub(crate) fn annexes(p: &Project) -> Line {
    Line::incus(p.first(vec![
        "list".to_owned(),
        "--format".to_owned(),
        "csv".to_owned(),
        "-c".to_owned(),
        format!("n,config:{ANNEX_KEY}"),
    ]))
}

pub(crate) fn info(p: &Project, n: &str) -> Line {
    Line::incus(p.first(words(&["info", n])))
}

/// Memory as `limits.memory` takes it: GiB when it is whole ones.
pub(crate) fn memory(mib: u32) -> String {
    if mib.is_multiple_of(1024) {
        format!("{}GiB", mib / 1024)
    } else {
        format!("{mib}MiB")
    }
}

fn nic_settings(nic: &Nic) -> Vec<String> {
    let mut out = vec![format!("security.port_isolation={}", nic.port_isolated)];
    if let Some(at) = nic.ipv4 {
        out.push(format!("ipv4.address={at}"));
    }
    if nic.ipv4_filtered {
        out.push("security.ipv4_filtering=true".to_owned());
    }
    out
}

/// A factory's machine with its size and isolated device; a service
/// container with its limits, AppArmor rules and pinned address, one
/// setting to a `--device`.
pub(crate) fn launch(p: &Project, n: &str, spec: &MachineSpec) -> Line {
    let mut out = words(&["launch", spec.image.as_str(), n]);
    let mut config: Vec<String> = Vec::new();
    if spec.kind == Kind::Factory {
        config.extend(words(&FACTORY_CONFIG));
    }
    if spec.kind == Kind::Annex {
        config.push(format!("{ANNEX_KEY}={n}"));
    }
    config.push(format!("limits.cpu={}", spec.size.cpus()));
    config.push(format!("limits.memory={}", memory(spec.size.memory_mib())));
    if let Some(rules) = &spec.apparmor {
        config.push(format!("raw.apparmor={rules}"));
    }
    for c in config {
        out.extend(["-c".to_owned(), c]);
    }
    for setting in nic_settings(&spec.nic) {
        out.extend(["--device".to_owned(), format!("eth0,{setting}")]);
    }
    Line::incus(p.first(out))
}

pub(crate) fn start(p: &Project, n: &str) -> Line {
    Line::incus(p.first(words(&["start", n])))
}

pub(crate) fn stop(p: &Project, n: &str) -> Line {
    Line::incus(p.first(words(&["stop", n])))
}

/// A clean shutdown that Incus gives up after `secs`.
pub(crate) fn stop_within(p: &Project, n: &str, secs: u64) -> Line {
    Line::incus(p.first(words(&["stop", n, "--timeout", &secs.to_string()])))
}

pub(crate) fn stop_forced(p: &Project, n: &str) -> Line {
    Line::incus(p.first(words(&["stop", n, "--force"])))
}

pub(crate) fn delete(p: &Project, n: &str, force: Force) -> Line {
    Line::incus(p.first(match force {
        Force::No => words(&["delete", n]),
        Force::Yes => words(&["delete", "--force", n]),
    }))
}

/// One question about the boot, bounded by `timeout` on the host: `incus`
/// has no limit of its own on what `incus exec` runs. The flag goes after
/// the `incus` word inside, where `timeout` hands over.
pub(crate) fn boot(p: &Project, n: &str) -> Line {
    Line {
        program: "timeout",
        args: p.after(
            words(
                &[
                    &[BOOT_KILL, BOOT_ASK, PROGRAM, "exec", n, "--"][..],
                    &argv_owners::systemd_argv_no_unit("is-system-running", &[]),
                ]
                .concat(),
            ),
            2,
        ),
    }
}

pub(crate) fn config_get(p: &Project, n: &str, key: &str) -> Line {
    Line::incus(p.first(words(&["config", "get", n, key])))
}

pub(crate) fn note_key(note: Note) -> &'static str {
    match note {
        Note::Hold => HOLD_KEY,
        Note::Drain => DRAIN_KEY,
        Note::Annex => ANNEX_KEY,
        Note::Install => INSTALL_KEY,
    }
}

pub(crate) fn note_get(p: &Project, n: &str, note: Note) -> Line {
    config_get(p, n, note_key(note))
}

pub(crate) fn note_set(p: &Project, n: &str, note: Note, text: &str) -> Line {
    Line::incus(p.first(words(&["config", "set", n, note_key(note), text])))
}

pub(crate) fn note_unset(p: &Project, n: &str, note: Note) -> Line {
    Line::incus(p.first(words(&["config", "unset", n, note_key(note)])))
}

pub(crate) const CPU_KEY: &str = "limits.cpu";
pub(crate) const MEMORY_KEY: &str = "limits.memory";

pub(crate) fn resize(p: &Project, n: &str, to: Size) -> Line {
    Line::incus(p.first(vec![
        "config".to_owned(),
        "set".to_owned(),
        n.to_owned(),
        format!("{CPU_KEY}={}", to.cpus()),
        format!("{MEMORY_KEY}={}", memory(to.memory_mib())),
    ]))
}

pub(crate) const ISOLATION_KEY: &str = "security.port_isolation";
/// The kind of a device, and the kind that is no device.
pub(crate) const DEVICE_KIND: &str = "type";
pub(crate) const NO_DEVICE: &str = "none";
pub(crate) const ADDRESS_KEY: &str = "ipv4.address";
pub(crate) const FILTERING_KEY: &str = "security.ipv4_filtering";

pub(crate) fn device_get(p: &Project, n: &str, key: &str) -> Line {
    Line::incus(p.first(words(&["config", "device", "get", n, "eth0", key])))
}

/// The machine's own device, made from its profile's, with `nic`'s settings.
pub(crate) fn device_override(p: &Project, n: &str, nic: &Nic) -> Line {
    let mut out = words(&["config", "device", "override", n, "eth0"]);
    out.extend(nic_settings(nic));
    Line::incus(p.first(out))
}

pub(crate) fn device_set(p: &Project, n: &str, nic: &Nic) -> Line {
    let mut out = words(&["config", "device", "set", n, "eth0"]);
    out.extend(nic_settings(nic));
    Line::incus(p.first(out))
}

/// The name of the device by which a machine is shown a folder of the host.
const SHOWN: &str = "shown";
pub(crate) const SHOWN_FROM: &str = "source";
pub(crate) const SHOWN_AT: &str = "path";
pub(crate) const SHOWN_READONLY: &str = "readonly";

pub(crate) fn shown_get(p: &Project, n: &str, key: &str) -> Line {
    Line::incus(p.first(words(&["config", "device", "get", n, SHOWN, key])))
}

/// The folder `from` at `at`, which nobody in the machine can write. Without
/// `required` a machine whose folder is gone starts without it.
pub(crate) fn shown_add(p: &Project, n: &str, from: &HostPath, at: &GuestPath) -> Line {
    let mut out = words(&["config", "device", "add", n, SHOWN, "disk"]);
    out.extend([
        format!("{SHOWN_FROM}={}", from.as_str()),
        format!("{SHOWN_AT}={}", at.as_str()),
        format!("{SHOWN_READONLY}=true"),
        "required=false".to_owned(),
    ]);
    Line::incus(p.first(out))
}

pub(crate) fn shown_remove(p: &Project, n: &str) -> Line {
    Line::incus(p.first(words(&["config", "device", "remove", n, SHOWN])))
}

pub(crate) fn device_remove(p: &Project, n: &str) -> Line {
    Line::incus(p.first(words(&["config", "device", "remove", n, "eth0"])))
}

/// A device of the kind `none` in the place of the profile's.
pub(crate) fn device_none(p: &Project, n: &str) -> Line {
    Line::incus(p.first(words(&["config", "device", "add", n, "eth0", NO_DEVICE])))
}

/// The machine's `runuser`, by its whole path: root starts it, and a name
/// alone would be looked up on the `PATH` of the run.
pub(crate) const RUNUSER: &str = "/usr/sbin/runuser";

/// The machine's `env`, by its whole path, which sets a user's run's
/// environment once the run is the user's.
const ENV: &str = "/usr/bin/env";

/// `run` in `n`: as root, or as a user by `runuser`, which is no login, with
/// the user's systemd manager reachable when the run asks for a session.
/// A user's environment is set by `env` after the switch, so `incus` hands
/// root none of it. None for a limit in the machine under one second.
pub(crate) fn exec(p: &Project, n: &str, run: &Run) -> Option<Line> {
    let mut out = words(&["exec", n]);
    if let Some(cwd) = &run.cwd {
        out.extend(["--cwd".to_owned(), cwd.as_str().to_owned()]);
    }
    let env = run.env.iter().map(|(k, v)| format!("{}={v}", k.as_str()));
    let mut users_env = Vec::new();
    match &run.who {
        Who::Root => {
            for e in env {
                out.extend(["--env".to_owned(), e]);
            }
            out.push("--".to_owned());
        }
        Who::User { name, session } => {
            if let Some(uid) = session {
                let runtime = format!("/run/user/{uid}");
                users_env.extend([
                    format!("XDG_RUNTIME_DIR={runtime}"),
                    format!("DBUS_SESSION_BUS_ADDRESS=unix:path={runtime}/bus"),
                ]);
            }
            users_env.extend(env);
            out.extend(words(&["--", RUNUSER, "-u", name.as_str(), "--"]));
        }
    }
    if let Some(limit) = run.guest_limit {
        out.extend([
            "timeout".to_owned(),
            kill_after(),
            whole_secs(limit)?.to_string(),
        ]);
    }
    if !users_env.is_empty() {
        out.push(ENV.to_owned());
        out.extend(users_env);
    }
    if run.alone {
        let user = match &run.who {
            Who::Root => None,
            Who::User { name, .. } => Some(name),
        };
        let Bound::Within(bound) = run.within;
        out.extend(alone(user, run.guest_limit.unwrap_or(bound)));
    }
    out.extend(run.setup.into_iter().flat_map(of_setup));
    out.push(run.cmd.program().to_owned());
    out.extend(run.cmd.args().iter().cloned());
    Some(Line::incus(p.first(out)))
}

/// The program that a line of [`exec`] runs as a user, or one that
/// [`super::factory::Incus`] writes: the word after `runuser -u <user> --`,
/// a limit in the machine and the environment. None for any other line.
pub(crate) fn users_program<S: AsRef<str>>(args: &[S]) -> Option<&str> {
    let mut words = args.iter().map(AsRef::as_ref);
    words.find(|w| *w == RUNUSER)?;
    words.find(|w| *w == "--")?;
    let mut word = words.next()?;
    if word == "timeout" {
        // Its two words, the kill and the limit.
        word = words.nth(2)?;
    }
    if word == ENV || word == "env" {
        word = words.find(|w| !w.contains('='))?;
    }
    Some(word)
}

/// `words` of Incus as a person types them on the host.
fn typed(project: Option<&str>, words: &str) -> String {
    let project = project.map_or(String::new(), |p| format!("--project={p} "));
    format!("sudo incus {project}{words}")
}

/// What a person runs to stop the machine of the factory `name` by hand, where
/// industry's own stop will not.
pub(crate) fn stop_by_hand(project: Option<&str>, name: &str) -> String {
    typed(project, &format!("stop {name}"))
}

/// The command that shows a person what lies in `places` on machine `name`.
pub fn look_in(project: Option<&str>, name: &str, places: &[&str]) -> String {
    let places = places.join(" ");
    typed(project, &format!("exec {name} -- ls -lA {places}"))
}

/// The command that shows a person which steps of industry are at work in
/// machine `name`, a line for each, and none once all have ended: a step with
/// a limit there runs under `timeout`, with this grace as a word of its own. A
/// program that somebody else gave the same word shows too; the look itself
/// does not. It asks for nothing that a machine may lack.
pub fn at_work_in(project: Option<&str>, name: &str) -> String {
    let grace = GUEST_KILL_AFTER.as_secs();
    let look = format!("grep -lszx -e '--kill-[a]fter={grace}s' /proc/[0-9]*/cmdline");
    typed(project, &format!("exec {name} -- sh -c \"{look}\""))
}

/// The command that shows a person the units that run for `user` in machine
/// `name`.
pub fn units_in(project: Option<&str>, name: &str, user: &str) -> String {
    let manager = format!("--machine={user}@");
    let list = argv_owners::systemd_user_argv("list-units", &[&manager], &["'tehas-*'"]);
    typed(project, &format!("exec {name} -- {}", list.join(" ")))
}

/// The way out for a run that a `tehas setup` at work in `name` keeps out: how a
/// person sees whether it still is, and what ends one that never ends, as its
/// lock goes with its process.
pub fn past_a_setup(project: Option<&str>, name: &str) -> String {
    let see = typed(
        project,
        &format!("exec {name} -- flock -n {SETUP_LOCK} echo ended"),
    );
    let anew = typed(project, &format!("restart {name} --force"));
    format!(
        "`{see}` says ended once it has ended, and nothing before. One that never ends goes with `{anew}`, which starts the machine anew and ends every cycle that runs there; a drain stays{WAIT_FIRST}the setup has ended, then run the same command again"
    )
}

/// A run on the host itself as `user`: `runuser -u <user> -- <cmd...>`,
/// which is no login, `cmd`'s first word the program. The one spelling of
/// this line (IND-G3 host rows S2): a caller asks the machine port who and
/// what to run, the adapter writes how. Not an `incus` line: like the bash
/// line of `run_fed`, a host's own line is the adapter's to write.
pub fn host_as_user(user: &str, cmd: &[String]) -> HostLine {
    let mut args = words(&["-u", user, "--"]);
    args.extend_from_slice(cmd);
    HostLine {
        program: "runuser",
        args,
    }
}

/// The line that asks the host for the uid of `user`: `id -u <user>`,
/// whose answer [`uid_of_answer`] reads. A caller of
/// [`host_as_user_from`] asks it through its runner of every non root
/// process whose own uid is known: the answer is how the user is
/// recognised, so that user is asked of the host like any other caller.
pub(crate) fn uid_of_line(user: &str) -> HostLine {
    HostLine {
        program: "id",
        args: words(&["-u", user]),
    }
}

/// The uid in the answer of [`uid_of_line`]: its standard output,
/// trimmed, as one number. No answer, and an answer that is not one
/// number, is no answer: the caller then treats the user as one this
/// host does not say. The read sits with the owner of the line, as the
/// answer is the line's, not a factory's.
pub(crate) fn uid_of_answer(stdout: &[u8]) -> Option<u32> {
    std::str::from_utf8(stdout)
        .ok()
        .map(str::trim)
        .and_then(|text| text.parse().ok())
}

/// The line for a run on the host as `user`, chosen by who this process
/// is. `me` is its effective uid, None when the machine did not say;
/// `user_uid` is the question of the user's uid, asked at most once, and
/// only where the answer can change the line.
///
/// Root, and a process whose uid the machine did not say, take the one
/// runuser line of [`host_as_user`] and ask nothing of the host first:
/// root never runs a command itself in files another user owns, and an
/// unknown caller gets the runuser line, which the machine lets through
/// only for root, rather than a guessed direct one. A process that is
/// that user runs
/// the command itself, `cmd`'s first word the program: the machine's
/// runuser refuses every caller that is not root, that user among them,
/// so that user's own tools are what may read files of their own. Anyone
/// else is refused by name, told who it runs as, who the user is, its
/// uid where the host answers it, and to run the command with sudo or as
/// that user. The order is
/// the safety: root is decided before any question to the host, so an
/// answer to that question that the caller controls can only ever send a
/// non root caller to run the command as itself.
pub(crate) fn host_as_user_from(
    me: Option<u32>,
    user: &str,
    user_uid: impl FnOnce() -> Option<u32>,
    cmd: &[String],
) -> Result<(String, Vec<String>), String> {
    let Some(me) = me.filter(|who| *who != 0) else {
        let line = host_as_user(user, cmd);
        return Ok((line.program.to_owned(), line.args));
    };
    match user_uid() {
        Some(uid) if uid == me => {
            let (program, args) = cmd
                .split_first()
                .ok_or_else(|| format!("{user}: no command was given to run"))?;
            Ok((program.clone(), args.to_vec()))
        }
        uid => Err(match uid {
            Some(uid) => format!(
                "this process runs as uid {me}, which is neither root nor {user} (uid {uid} on this host): run it with sudo, or as {user}"
            ),
            None => format!(
                "this process runs as uid {me}, which is neither root nor {user}, whose uid this host does not say: run it with sudo, or as {user}"
            ),
        }),
    }
}

/// `args` as root in `n`, kept as a question is.
fn root<S: AsRef<str>>(p: &Project, n: &str, args: &[S]) -> Line {
    let mut out = words(&["exec", n, "--"]);
    out.extend(args.iter().map(|a| a.as_ref().to_owned()));
    Line::incus(p.first(out))
}

/// `args` as `user` in `n`, from a folder that every user may enter.
fn own<S: AsRef<str>>(p: &Project, n: &str, user: &UserName, args: &[S]) -> Line {
    let mut out = words(&["exec", n, "--cwd", "/", "--", RUNUSER, "-u"]);
    out.extend(words(&[user.as_str(), "--"]));
    out.extend(args.iter().map(|a| a.as_ref().to_owned()));
    Line::incus(p.first(out))
}

/// `feed`'s output into `run` in `n`, in one bash line whose pipe fails
/// when either side does. The `incus` line inside carries the project, as
/// its own would: the shell does not add it.
pub(crate) fn run_fed(p: &Project, feed: &HostCommand, n: &str, run: &Run) -> Option<Line> {
    Some(fed(feed.as_str(), &exec(p, n, run)?))
}

fn fed(feed: &str, line: &Line) -> Line {
    bash(format!("set -o pipefail; {feed} | {}", shell_line(line)))
}

fn bash(script: String) -> Line {
    Line {
        program: "bash",
        args: vec!["-c".to_owned(), script],
    }
}

/// `line` for a shell: the program, then each word quoted.
pub(crate) fn shell_line(line: &Line) -> String {
    let quoted: Vec<String> = line
        .args
        .iter()
        .map(|a| factory_api::factory::quote(a))
        .collect();
    format!("{} {}", line.program, quoted.join(" "))
}

/// The host's `from` at `to` in `n`: through Incus's file interface, which
/// writes as root, or as the user it belongs to. None for a group's file,
/// and for a user's that names no mode.
pub(crate) fn push(
    p: &Project,
    n: &str,
    from: &HostPath,
    to: &GuestFile,
    tree: bool,
) -> Option<Line> {
    let root_s = match &to.owner {
        None => false,
        Some(Owner::Root) => true,
        Some(Owner::Group(_)) => return None,
        Some(Owner::User(user)) => return push_as_user(p, n, from, to, tree, user),
    };
    let mut out = words(&["file", "push"]);
    if tree {
        out.push("--recursive".to_owned());
    }
    out.push(from.as_str().to_owned());
    out.push(format!("{n}{}", to.path.as_str()));
    if root_s {
        out.extend(words(&["--uid", "0", "--gid", "0"]));
    }
    if let Some(mode) = to.mode {
        out.extend(["--mode".to_owned(), format!("{:04o}", mode.bits())]);
    }
    Some(Line::incus(p.first(out)))
}

/// `from` written by `user` at `to` in `n`, whose folder the user owns. A
/// file is opened on the host before anything runs in the machine, so one
/// that is not there changes nothing; a tree keeps the modes it has on the
/// host.
fn push_as_user(
    p: &Project,
    n: &str,
    from: &HostPath,
    to: &GuestFile,
    tree: bool,
    user: &UserName,
) -> Option<Line> {
    use factory_api::factory::quote;
    let at = to.path.as_str();
    if !tree {
        let mode = format!("{:04o}", to.mode?.bits());
        let mut alone = to
            .alone
            .then(|| alone_within(Some(user), PUSH_BOUND.within));
        if to.after_setup {
            let after = of_setup(OfSetup::After);
            alone.get_or_insert_default().extend(after);
        }
        let line = put_as_user(p, n, user, at, &mode, alone);
        return Some(bash(format!(
            "exec < {} && exec {} \"$(stat -c %s -)\"",
            quote(from.as_str()),
            shell_line(&line)
        )));
    }
    let (parent, name) = (from.as_path().parent()?, from.as_path().file_name()?);
    let feed = format!(
        "tar -cf - -C {} -- {}",
        quote(parent.to_str()?),
        quote(name.to_str()?)
    );
    Some(fed(
        &feed,
        &own(p, n, user, &["tar", "-xpf", "-", "-C", at]),
    ))
}

/// [`PUT_AS_USER_SH`] in `n` as `user`, the body on standard input: how many
/// bytes that has is the last word, which the caller adds.
fn put_as_user(
    p: &Project,
    n: &str,
    user: &UserName,
    at: &str,
    mode: &str,
    alone: Option<Vec<String>>,
) -> Line {
    let mut args = alone.unwrap_or_default();
    args.extend(words(&["sh", "-c", PUT_AS_USER_SH, "put", at, mode]));
    own(p, n, user, &args)
}

/// The put of `to` in `n`, its body on standard input: [`PUT_SH`] as root,
/// or [`PUT_AS_USER_SH`] as the user it belongs to, each told that the body
/// has `len` bytes.
pub(crate) fn put(p: &Project, n: &str, to: &PutFile, len: usize) -> Line {
    let mode = format!("{:04o}", to.mode.bits());
    let owner = match &to.owner {
        Owner::Root => "root:root".to_owned(),
        Owner::Group(g) => format!("root:{}", g.as_str()),
        Owner::User(u) => {
            let alone = to.alone.then(|| alone_within(Some(u), USER_BOUND));
            let mut line = put_as_user(p, n, u, to.path.as_str(), &mode, alone);
            line.args.push(len.to_string());
            return line;
        }
    };
    let (at, len) = (to.path.as_str(), len.to_string());
    let mut args = if to.alone {
        alone_within(None, USER_BOUND)
    } else {
        Vec::new()
    };
    args.extend(words(&["sh", "-c", PUT_SH, "put", at, &owner, &mode, &len]));
    root(p, n, &args)
}

/// Where a program is installed in a machine, and where it is pushed first.
fn program_paths(name: &ProgramName) -> (String, String) {
    let name = name.as_str();
    (
        format!("/usr/local/bin/{name}"),
        format!("/usr/local/bin/.{name}.new"),
    )
}

/// The program pushed beside its place, root's and executable.
pub(crate) fn install_push(p: &Project, n: &str, from: &HostPath, name: &ProgramName) -> Line {
    let (_, new) = program_paths(name);
    Line::incus(p.first(vec![
        "file".into(),
        "push".into(),
        from.as_str().to_owned(),
        format!("{n}{new}"),
        "--uid".into(),
        "0".into(),
        "--gid".into(),
        "0".into(),
        "--mode".into(),
        "0755".into(),
    ]))
}

/// The pushed program renamed over the one in use.
pub(crate) fn install_move(p: &Project, n: &str, name: &ProgramName) -> Line {
    let (at, new) = program_paths(name);
    root(p, n, &["mv", "-f", &new, &at])
}

pub(crate) fn cat(p: &Project, n: &str, at: &GuestPath) -> Line {
    root(p, n, &["cat", at.as_str()])
}

/// `at` in `n` taken away with everything under it, through Incus's file
/// interface, which reaches a stopped instance's files too. Incus names a
/// file of an instance as `<instance>/<path>`.
pub(crate) fn file_delete(p: &Project, n: &str, at: &GuestPath) -> Line {
    Line::incus(p.first(vec![
        "file".to_owned(),
        "delete".to_owned(),
        "--force".to_owned(),
        format!("{n}{}", at.as_str()),
    ]))
}

/// The one file `at` of `n` deleted: a link is taken away itself, and a
/// folder that holds anything is refused.
pub(crate) fn file_delete_one(p: &Project, n: &str, at: &GuestPath) -> Line {
    Line::incus(p.first(vec![
        "file".to_owned(),
        "delete".to_owned(),
        format!("{n}{}", at.as_str()),
    ]))
}

/// `from` in `n` copied to the host's `to`, bounded by `timeout` on the
/// host. Incus names a file of an instance as `<instance>/<path>`;
/// `<name>:` would be a remote. None for a bound under one second. The
/// flag goes after the `incus` word inside, where `timeout` hands over.
pub(crate) fn pull(
    p: &Project,
    n: &str,
    from: &GuestPath,
    to: &HostPath,
    tree: bool,
    within: Duration,
) -> Option<Line> {
    let mut args = vec![
        kill_after(),
        span(whole_secs(within)?),
        PROGRAM.to_owned(),
        "file".to_owned(),
        "pull".to_owned(),
    ];
    if tree {
        args.push("--recursive".to_owned());
    }
    args.push(format!("{n}{}", from.as_str()));
    args.push(to.as_str().to_owned());
    Some(Line {
        program: "timeout",
        args: p.after(args, 2),
    })
}

/// `id -u <user>` or `id -g <user>` in `n`.
pub(crate) fn id(p: &Project, n: &str, flag: &str, user: &str) -> Line {
    root(p, n, &["id", flag, user])
}

pub(crate) fn version() -> Line {
    Line::incus(words(&["--version"]))
}

/// The projects with the client's selected one marked by a `*` on its name,
/// as `project list` shows them in its table. The question is about the
/// client's own selection, so it carries no project of its own.
pub(crate) fn project_list() -> Line {
    Line::incus(words(&["project", "list"]))
}

pub(crate) fn pool_show() -> Line {
    Line::incus(words(&["storage", "show", "default"]))
}

pub(crate) fn pool_source(name: &str) -> Line {
    Line::incus(words(&["storage", "get", name, "source"]))
}

/// Takes [`PRESEED`] on its standard input.
pub(crate) fn init_storage() -> Line {
    Line::incus(words(&["admin", "init", "--preseed"]))
}

pub(crate) fn bridge_show() -> Line {
    Line::incus(words(&["network", "show", BRIDGE]))
}

/// The addresses that the bridge's DHCP gave out, and those that a machine's
/// device names, of the machines of the project.
pub(crate) fn leases(p: &Project) -> Line {
    let line = ["network", "list-leases", BRIDGE, "--format", "json"];
    Line::incus(p.first(words(&line)))
}

pub(crate) const DNSMASQ_KEY: &str = "raw.dnsmasq";

pub(crate) fn bridge_get(key: &str) -> Line {
    Line::incus(words(&["network", "get", BRIDGE, key]))
}

/// Every name under the suffix is the bridge's address. `address=` answers
/// A only; `local=` makes dnsmasq answer every other type for the zone
/// itself, so an AAAA query is not forwarded and left to hang.
pub(crate) fn dnsmasq(suffix: &NameSuffix, at: Ipv4Addr) -> String {
    let n = suffix.as_str();
    format!("address=/{n}/{at}\nlocal=/{n}/")
}

pub(crate) fn bridge_create(spec: &BridgeSpec) -> Line {
    let mut out = vec![
        "network".to_owned(),
        "create".to_owned(),
        BRIDGE.to_owned(),
        format!("ipv4.address={}/{}", spec.at, spec.prefix),
        "ipv4.nat=true".to_owned(),
        "ipv6.address=none".to_owned(),
    ];
    if let Some(names) = &spec.names {
        out.push(format!("{DNSMASQ_KEY}={}", dnsmasq(names, spec.at)));
    }
    Line::incus(out)
}

pub(crate) fn bridge_names(suffix: &NameSuffix, at: Ipv4Addr) -> Line {
    Line::incus(vec![
        "network".to_owned(),
        "set".to_owned(),
        BRIDGE.to_owned(),
        format!("{DNSMASQ_KEY}={}", dnsmasq(suffix, at)),
    ])
}

/// The default profile of the run's project: a machine boots from the
/// profile of the project it is launched into.
pub(crate) fn profile_get(p: &Project) -> Line {
    Line::incus(p.first(words(&[
        "profile", "device", "get", "default", "eth0", "network",
    ])))
}

pub(crate) fn profile_add(p: &Project) -> Line {
    Line::incus(p.first(vec![
        "profile".to_owned(),
        "device".to_owned(),
        "add".to_owned(),
        "default".to_owned(),
        "eth0".to_owned(),
        "nic".to_owned(),
        format!("network={BRIDGE}"),
        "name=eth0".to_owned(),
    ]))
}

pub(crate) fn probe_info(p: &Project) -> Line {
    info(p, PROBE)
}

pub(crate) fn probe_launch(p: &Project) -> Line {
    Line::incus(p.first(words(&[
        "launch",
        PROBE_IMAGE,
        PROBE,
        "--ephemeral",
        "--quiet",
    ])))
}

/// What a failed probe launch is said as: a broken Incus is not a broken
/// network.
pub(crate) fn probe_refused() -> String {
    format!("cannot start a container from {PROBE_IMAGE} on the bridge")
}

/// Asks all of `hosts` in one line, which prints those it reached.
pub(crate) fn probe_hosts(p: &Project, hosts: &[&str]) -> Line {
    let ask = ["sh", "-c", REACHED_SH, "sh", REACHED_FOR];
    root(p, PROBE, &[&ask, hosts].concat())
}

pub(crate) fn probe_gateway(p: &Project, at: SocketAddr) -> Line {
    let (ip, port) = gateway(at);
    root(p, PROBE, &["nc", "-z", "-w", "3", &ip, &port])
}

fn gateway(at: SocketAddr) -> (String, String) {
    (at.ip().to_string(), at.port().to_string())
}

pub(crate) fn probe_delete(p: &Project) -> Line {
    delete(p, PROBE, Force::Yes)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::machines::{EnvName, GuestCommand, HostCommand};

    /// Each note has a key of its own on the machine, by which a machine that
    /// an older industry made is read.
    #[test]
    fn each_note_has_a_key_of_its_own() {
        for (note, key) in [
            (Note::Hold, "user.industry.hold"),
            (Note::Drain, "user.industry.drain"),
            (Note::Annex, "user.industry.annex"),
            (Note::Install, "user.industry.install"),
        ] {
            assert_eq!(note_key(note), key);
        }
    }

    /// The line names the hosts it reached and no other, also one that
    /// answers only at a later try, and ends at its time.
    #[test]
    fn the_hosts_line_prints_the_hosts_it_reached() {
        let d = testing::TestDir::new("probe-hosts");
        testing::write_exe(
            &d.join("nc"),
            "#!/bin/sh\n[ \"$1 $2 $3 $5\" = '-z -w 3 443' ] || exit 2\ncase $4 in\n\
             up.example) exit 0 ;;\n\
             late.example) [ -e \"$0.late\" ] && exit 0; : >\"$0.late\"; exit 1 ;;\n\
             *) exit 1 ;;\nesac\n",
        );
        let out = std::process::Command::new("sh")
            .args(["-c", REACHED_SH, "sh", "3"])
            .args(["down.example", "up.example", "late.example"])
            .env("PATH", format!("{}:/usr/bin:/bin", d.path().display()))
            .output()
            .unwrap();
        let said = String::from_utf8(out.stdout).unwrap();
        let mut reached: Vec<&str> = said.lines().collect();
        reached.sort_unstable();
        assert_eq!(reached, ["late.example", "up.example"]);
    }

    #[test]
    fn a_limit_is_whole_seconds_or_none() {
        assert_eq!(whole_secs(Duration::from_millis(999)), None);
        assert_eq!(whole_secs(Duration::from_millis(1500)), Some(2));
        assert_eq!(whole_secs(Duration::from_secs(90)), Some(90));
        assert_eq!(whole_secs(Duration::MAX), None);
        assert_eq!(whole_secs(Duration::from_secs(u64::MAX)), Some(u64::MAX));
    }

    fn lab() -> Project {
        Project::new(Some("tehas-lab".to_owned()))
    }

    fn flag() -> String {
        "--project=tehas-lab".to_owned()
    }

    /// A run named by a project moves every machine question into it, one
    /// word in front of the subcommand, or in the address of a `query`.
    #[test]
    fn the_project_names_every_machine_line() {
        let p = lab();
        assert_eq!(
            state(&p, "a").argv(),
            ["incus", "query", "/1.0/instances/a/state?project=tehas-lab"],
            "query takes no flag"
        );
        assert_eq!(
            exists(&p, "a").argv(),
            [
                "incus",
                "--project=tehas-lab",
                "list",
                "--format",
                "csv",
                "-c",
                "n",
                "^a$"
            ]
        );
        assert_eq!(
            start(&p, "a").argv(),
            ["incus", "--project=tehas-lab", "start", "a"]
        );
        let run = Run::new(
            Who::Root,
            GuestCommand::new("true", &[]).unwrap(),
            Duration::from_secs(25),
        );
        assert_eq!(
            exec(&p, "a", &run).unwrap().argv(),
            ["incus", "--project=tehas-lab", "exec", "a", "--", "true"]
        );
        assert_eq!(
            note_get(&p, "a", Note::Hold).argv(),
            [
                "incus",
                "--project=tehas-lab",
                "config",
                "get",
                "a",
                HOLD_KEY
            ]
        );
        assert_eq!(
            profile_get(&p).argv()[..2],
            ["incus", "--project=tehas-lab"]
        );
    }

    /// An annex's container carries its name from its launch on, in the same
    /// line, so there is no moment it stands without. Another machine's line
    /// has no word of it.
    #[test]
    fn only_an_annexs_container_is_launched_with_its_name() {
        let spec = |kind| MachineSpec {
            image: crate::machines::Image::new("images:ubuntu/26.04").unwrap(),
            size: Size::new(1, 1024).unwrap(),
            apparmor: None,
            nic: crate::machines::Nic {
                port_isolated: true,
                ipv4: None,
                ipv4_filtered: false,
            },
            kind,
        };
        let line = |kind| launch(&lab(), "sample", &spec(kind)).argv().join(" ");
        let annex = line(Kind::Annex);
        assert!(annex.contains(" -c user.industry.annex=sample "), "{annex}");
        assert_eq!(
            annex.replace(" -c user.industry.annex=sample", ""),
            line(Kind::Service)
        );
        for other in [Kind::Service, Kind::Factory] {
            assert!(!line(other).contains(ANNEX_KEY), "{other:?}");
        }
    }

    /// Under `timeout` the flag goes after the `incus` word inside, not in
    /// front of `timeout`.
    #[test]
    fn a_bounded_line_names_the_project_after_incus() {
        let p = lab();
        // The flag sits after the `incus` word inside `timeout`; the rest
        // of the line is the one of today, which the boot pins keep.
        let argv = boot(&p, "a").argv();
        assert_eq!(&argv[0..3], ["timeout", BOOT_KILL, BOOT_ASK]);
        assert_eq!(&argv[3..7], ["incus", "--project=tehas-lab", "exec", "a"]);
        let at = GuestPath::new("/home/tehas/x").unwrap();
        let to = HostPath::new(std::path::Path::new("/tmp/x")).unwrap();
        let line = pull(&p, "a", &at, &to, false, Duration::from_secs(60)).unwrap();
        let argv = line.argv();
        assert_eq!(&argv[0..2], ["timeout", "--kill-after=30s"]);
        assert_eq!(argv[3], "incus");
        assert_eq!(argv[4], flag());
    }

    /// The `incus` line inside a fed run carries the project too: the shell
    /// adds nothing of its own.
    #[test]
    fn a_fed_run_names_the_project_inside_the_shell_line() {
        let p = lab();
        let feed = HostCommand::shell("cat /tmp/x").unwrap();
        let run = Run::new(
            Who::Root,
            GuestCommand::new("sh", &["-c", "wc -c"]).unwrap(),
            Duration::from_secs(25),
        );
        let line = run_fed(&p, &feed, "a", &run).unwrap();
        assert_eq!(line.program(), "bash");
        assert!(line.args()[1].contains(&flag()), "{:?}", line.args());
    }

    /// No project: every line is the one of today, word for word, so the
    /// samples still pin it.
    #[test]
    fn no_project_writes_the_lines_as_they_were() {
        let p = Project::default();
        assert_eq!(
            state(&p, "a").argv(),
            ["incus", "query", "/1.0/instances/a/state"]
        );
        let argv = boot(&p, "a").argv();
        assert_eq!(
            &argv[0..6],
            ["timeout", BOOT_KILL, BOOT_ASK, "incus", "exec", "a"]
        );
        assert!(!argv.iter().any(|a| a.starts_with("--project")));
        assert!(
            !profile_get(&p)
                .argv()
                .iter()
                .any(|a| a.starts_with("--project"))
        );
    }

    /// The host's own questions read the client and the server, not a
    /// project's machines: they never name one.
    #[test]
    fn the_host_questions_ask_no_project() {
        assert_eq!(version().argv(), ["incus", "--version"]);
        assert_eq!(project_list().argv(), ["incus", "project", "list"]);
        assert_eq!(pool_show().argv(), ["incus", "storage", "show", "default"]);
        assert_eq!(bridge_show().argv(), ["incus", "network", "show", BRIDGE]);
        assert_eq!(
            init_storage().argv(),
            ["incus", "admin", "init", "--preseed"]
        );
    }

    /// The git words the checkout check asks, its file left out so no
    /// name of a settings file is spelled outside the settings code. The
    /// words come through the owner of git's argv, so no law here spells
    /// the git word either.
    fn checkout_words() -> Vec<String> {
        crate::create::strings(&argv_owners::git_argv(&[
            "-C",
            "/r",
            "status",
            "--porcelain",
        ]))
    }

    /// The arguments of the runuser line of [`host_as_user`] around
    /// `cmd`, for the laws that hold a caller to that one line.
    fn runuser_args(cmd: &[String]) -> Vec<String> {
        let mut args = words(&["-u", "industry", "--"]);
        args.extend(cmd.iter().cloned());
        args
    }

    /// Root never runs a command itself in files another user owns, so
    /// its line is the runuser one, and that line may rest on no answer
    /// the host could give: the uid of the user is never asked, so no
    /// answer, false or otherwise, can steer root onto the direct path.
    #[test]
    fn root_takes_the_runuser_line_and_asks_no_uid() {
        let asked = std::cell::Cell::new(false);
        let cmd = checkout_words();
        let (program, args) = host_as_user_from(
            Some(0),
            "industry",
            || {
                asked.set(true);
                Some(0)
            },
            &cmd,
        )
        .unwrap();
        assert_eq!(program, "runuser");
        assert_eq!(args, runuser_args(&cmd));
        assert!(!asked.get(), "root's line rests on no answer of the host");
    }

    /// A process whose own uid the machine did not say is not known safe
    /// to run the command itself in files another user owns, and not
    /// known not to be root: it takes the runuser line, which the
    /// machine lets through for root alone, rather than a direct run on
    /// a guess. The line rests on no answer of the host: the uid of the
    /// user is never asked, so no answer can move this caller onto the
    /// direct path either.
    #[test]
    fn a_process_the_machine_cannot_name_takes_the_runuser_line_and_asks_no_uid() {
        let asked = std::cell::Cell::new(false);
        let cmd = checkout_words();
        let (program, args) = host_as_user_from(
            None,
            "industry",
            || {
                asked.set(true);
                Some(1000)
            },
            &cmd,
        )
        .unwrap();
        assert_eq!(program, "runuser");
        assert_eq!(args, runuser_args(&cmd));
        assert!(
            !asked.get(),
            "the line for an unknown caller rests on no answer of the host"
        );
    }

    /// The machine's runuser refuses every caller that is not root, that
    /// user among them, so that user's own tools are what may read files
    /// of their own: the command runs itself, `cmd`'s first word the
    /// program.
    #[test]
    fn a_process_that_is_the_user_runs_the_command_itself() {
        let cmd = checkout_words();
        let (program, args) =
            host_as_user_from(Some(1000), "industry", || Some(1000), &cmd).unwrap();
        assert_eq!(
            program,
            argv_owners::GIT_PROGRAM,
            "the first word is the program"
        );
        assert_eq!(args, cmd[1..].to_vec(), "the rest are its arguments");
    }

    /// A third process may not drive a check that answers whether root
    /// later acts on files that user can write: it is refused before the
    /// command runs, and the refusal names both, so the caller can see
    /// who it is and who it needs.
    #[test]
    fn a_third_caller_is_refused_naming_both_uids() {
        let cmd = checkout_words();
        let e = host_as_user_from(Some(1000), "industry", || Some(1001), &cmd).unwrap_err();
        assert!(e.contains("1000"), "names who it runs as: {e}");
        assert!(e.contains("1001"), "names the user's uid: {e}");
        assert!(e.contains("industry"), "names the user it needs: {e}");
        assert!(e.contains("sudo"), "says how to run it: {e}");
    }

    /// A host that gives no uid for the user is no ground for a direct
    /// run either: the caller is refused by name, and the refusal says
    /// the uid is one the host does not say rather than naming one.
    #[test]
    fn a_third_caller_is_refused_when_the_host_gives_no_uid() {
        let cmd = checkout_words();
        let e = host_as_user_from(Some(1000), "industry", || None, &cmd).unwrap_err();
        assert!(e.contains("1000"), "names who it runs as: {e}");
        assert!(e.contains("industry"), "names the user it needs: {e}");
        assert!(e.contains("sudo"), "says how to run it: {e}");
    }

    /// The words `incus` gets before the `--` of its `exec`, and the words
    /// after it, which root runs first.
    pub(crate) fn split_exec(argv: &[String]) -> (&[String], &[String]) {
        let at = argv.iter().position(|w| w == "--").expect("an exec line");
        (&argv[..at], &argv[at + 1..])
    }

    /// Root starts the first program of a user's line in a machine by its
    /// whole path, and the `PATH` that `incus exec` hands root names none
    /// of the user's folders: the user's own `PATH` is set only once the
    /// line runs as that user.
    pub(crate) fn assert_root_starts_by_whole_path(argv: &[String], home: &str) {
        let (before, guest) = split_exec(argv);
        let first = guest.first().expect("a program");
        assert!(
            first.starts_with('/'),
            "{first} by its whole path: {argv:?}"
        );
        let env: Vec<&String> = before
            .windows(2)
            .filter(|w| w[0] == "--env")
            .map(|w| &w[1])
            .collect();
        assert!(
            !env.iter().any(|w| w.starts_with("PATH=")),
            "no PATH for root: {argv:?}"
        );
        assert!(
            !env.iter().any(|w| w.contains(home)),
            "nothing of {home} for root: {argv:?}"
        );
    }

    /// A user's run, with the user's `PATH`, its session and a limit in
    /// the machine: root starts runuser by its whole path, and the user's
    /// `PATH` still reaches the command, set after the switch.
    #[test]
    fn a_users_run_starts_its_root_program_by_whole_path() {
        let user_path = "/home/u/tehas/bin:/home/u/.local/bin:/usr/bin:/bin";
        let run = Run {
            who: Who::User {
                name: UserName::new("u").unwrap(),
                session: Some(1001),
            },
            cwd: Some(GuestPath::new("/home/u").unwrap()),
            env: vec![(EnvName::new("PATH").unwrap(), user_path.to_owned())],
            guest_limit: Some(Duration::from_secs(60)),
            ..Run::new(
                Who::Root,
                GuestCommand::new("tehas", &["status"]).unwrap(),
                Duration::from_secs(90),
            )
        };
        let argv = exec(&Project::default(), "a", &run).unwrap().argv();
        assert_root_starts_by_whole_path(&argv, "/home/u");
        let (_, guest) = split_exec(&argv);
        assert_eq!(guest[..3], ["/usr/sbin/runuser", "-u", "u"]);
        assert!(
            guest.contains(&format!("PATH={user_path}")),
            "the user's PATH reaches the command: {argv:?}"
        );
        assert_eq!(guest[guest.len() - 2..], ["tehas", "status"]);
    }

    /// A file written by its user, and a tree unpacked by its user: root
    /// starts runuser by its whole path there too.
    #[test]
    fn a_users_put_starts_its_root_program_by_whole_path() {
        let user = UserName::new("u").unwrap();
        let line = put_as_user(&Project::default(), "a", &user, "/home/u/x", "0600", None);
        assert_root_starts_by_whole_path(&line.argv(), "/home/u");
        let line = own(&Project::default(), "a", &user, &["tar", "-xpf", "-"]);
        assert_root_starts_by_whole_path(&line.argv(), "/home/u");
    }

    /// A run with no command has no first word to make the program: it
    /// is refused by name rather than run as an empty line.
    #[test]
    fn an_empty_command_is_refused_by_name() {
        let e = host_as_user_from(Some(1000), "industry", || Some(1000), &[]).unwrap_err();
        assert!(e.contains("industry"), "names the user it was for: {e}");
        assert!(e.contains("no command"), "says what was missing: {e}");
    }
}
