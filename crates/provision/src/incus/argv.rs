//! Every Incus command line the adapter runs, and nothing else writes one.
//! While callers move onto the port (IND-G1 slices 3 to 12) each line here
//! is the one the caller runs today, word for word, so the old string fakes
//! still pin it.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use crate::create::{BOOT_ASK, BOOT_KILL};
use crate::machines::{
    BridgeSpec, Force, GUEST_KILL_AFTER, GuestFile, GuestPath, HostCommand, HostPath, Kind,
    MachineSpec, NameSuffix, Nic, Note, Owner, ProgramName, PutFile, Reach, Run, Size, Who,
};

/// The one spelling of the program.
pub(crate) const PROGRAM: &str = "incus";

/// The keys of industry's own notes on a machine.
pub(crate) const HOLD_KEY: &str = "user.industry.hold";
pub(crate) const DRAIN_KEY: &str = "user.industry.drain";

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
/// `$3`: beside it first, then renamed over it. It reads fd 0 with cat
/// because under `incus exec` fd 0 is the host's pipe, which a process in
/// an unprivileged container may read but not open again as `/dev/stdin`.
/// The host's own files go the same way: `install /dev/stdin` failed there
/// too, under `industry upgrade` on a host, with "No such file or directory".
pub const PUT_SH: &str = "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" \
    && cat > \"$t\" && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" && mv -f \"$t\" \"$1\"";

/// The throwaway container the bridge probe makes and removes, and its image.
pub(crate) const PROBE: &str = "industry-check";
const PROBE_IMAGE: &str = "images:alpine/3.22";
const GITHUB_LOOP: &str = "for i in $(seq 30); do wget -q -T 5 --spider https://github.com && exit 0; sleep 2; done; exit 1";

/// How long `timeout` waits after a limit before it kills: on the host for
/// a pull, as in a machine for a run's `guest_limit` ([`GUEST_KILL_AFTER`]).
fn kill_after() -> String {
    format!("--kill-after={}s", GUEST_KILL_AFTER.as_secs())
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

pub(crate) fn state(n: &str) -> Line {
    Line::incus(vec![
        "query".to_owned(),
        format!("/1.0/instances/{n}/state"),
    ])
}

/// `incus list`, filtered to the name `n`: it prints the name when the
/// machine is there and nothing when it is not.
pub(crate) fn exists(n: &str) -> Line {
    Line::incus(vec![
        "list".to_owned(),
        "--format".to_owned(),
        "csv".to_owned(),
        "-c".to_owned(),
        "n".to_owned(),
        format!("^{n}$"),
    ])
}

pub(crate) fn info(n: &str) -> Line {
    Line::incus(words(&["info", n]))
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
pub(crate) fn launch(n: &str, spec: &MachineSpec) -> Line {
    let mut out = words(&["launch", spec.image.as_str(), n]);
    let mut config: Vec<String> = Vec::new();
    if spec.kind == Kind::Factory {
        config.extend(words(&FACTORY_CONFIG));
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
    Line::incus(out)
}

pub(crate) fn start(n: &str) -> Line {
    Line::incus(words(&["start", n]))
}

pub(crate) fn stop(n: &str) -> Line {
    Line::incus(words(&["stop", n]))
}

pub(crate) fn delete(n: &str, force: Force) -> Line {
    Line::incus(match force {
        Force::No => words(&["delete", n]),
        Force::Yes => words(&["delete", "--force", n]),
    })
}

/// One question about the boot, bounded by `timeout` on the host: `incus`
/// has no limit of its own on what `incus exec` runs.
pub(crate) fn boot(n: &str) -> Line {
    Line {
        program: "timeout",
        args: words(&[
            BOOT_KILL,
            BOOT_ASK,
            PROGRAM,
            "exec",
            n,
            "--",
            "systemctl",
            "is-system-running",
        ]),
    }
}

pub(crate) fn config_get(n: &str, key: &str) -> Line {
    Line::incus(words(&["config", "get", n, key]))
}

pub(crate) fn note_key(note: Note) -> &'static str {
    match note {
        Note::Hold => HOLD_KEY,
        Note::Drain => DRAIN_KEY,
    }
}

pub(crate) fn note_get(n: &str, note: Note) -> Line {
    config_get(n, note_key(note))
}

pub(crate) fn note_set(n: &str, note: Note, text: &str) -> Line {
    Line::incus(words(&["config", "set", n, note_key(note), text]))
}

pub(crate) fn note_unset(n: &str, note: Note) -> Line {
    Line::incus(words(&["config", "unset", n, note_key(note)]))
}

pub(crate) const CPU_KEY: &str = "limits.cpu";
pub(crate) const MEMORY_KEY: &str = "limits.memory";

pub(crate) fn resize(n: &str, to: Size) -> Line {
    Line::incus(vec![
        "config".to_owned(),
        "set".to_owned(),
        n.to_owned(),
        format!("{CPU_KEY}={}", to.cpus()),
        format!("{MEMORY_KEY}={}", memory(to.memory_mib())),
    ])
}

pub(crate) const ISOLATION_KEY: &str = "security.port_isolation";
pub(crate) const ADDRESS_KEY: &str = "ipv4.address";
pub(crate) const FILTERING_KEY: &str = "security.ipv4_filtering";

pub(crate) fn device_get(n: &str, key: &str) -> Line {
    Line::incus(words(&["config", "device", "get", n, "eth0", key]))
}

/// The machine's own device, made from its profile's, with `nic`'s settings.
pub(crate) fn device_override(n: &str, nic: &Nic) -> Line {
    let mut out = words(&["config", "device", "override", n, "eth0"]);
    out.extend(nic_settings(nic));
    Line::incus(out)
}

pub(crate) fn device_set(n: &str, nic: &Nic) -> Line {
    let mut out = words(&["config", "device", "set", n, "eth0"]);
    out.extend(nic_settings(nic));
    Line::incus(out)
}

/// `run` in `n`: as root, or as a user by `runuser`, which is no login, with
/// the user's systemd manager reachable when the run asks for a session.
/// None for a limit in the machine under one second.
pub(crate) fn exec(n: &str, run: &Run) -> Option<Line> {
    let mut out = words(&["exec", n]);
    if let Some(cwd) = &run.cwd {
        out.extend(["--cwd".to_owned(), cwd.as_str().to_owned()]);
    }
    if let Who::User {
        session: Some(uid), ..
    } = &run.who
    {
        let runtime = format!("/run/user/{uid}");
        out.extend([
            "--env".to_owned(),
            format!("XDG_RUNTIME_DIR={runtime}"),
            "--env".to_owned(),
            format!("DBUS_SESSION_BUS_ADDRESS=unix:path={runtime}/bus"),
        ]);
    }
    for (k, v) in &run.env {
        out.extend(["--env".to_owned(), format!("{}={v}", k.as_str())]);
    }
    out.push("--".to_owned());
    if let Who::User { name, .. } = &run.who {
        out.extend(words(&["runuser", "-u", name.as_str(), "--"]));
    }
    if let Some(limit) = run.guest_limit {
        out.extend([
            "timeout".to_owned(),
            kill_after(),
            whole_secs(limit)?.to_string(),
        ]);
    }
    out.push(run.cmd.program().to_owned());
    out.extend(run.cmd.args().iter().cloned());
    Some(Line::incus(out))
}

/// `args` as root in `n`, kept as a question is.
fn root(n: &str, args: &[&str]) -> Line {
    let mut out = words(&["exec", n, "--"]);
    out.extend(words(args));
    Line::incus(out)
}

/// `feed`'s output into `run` in `n`, in one bash line whose pipe fails
/// when either side does.
pub(crate) fn run_fed(feed: &HostCommand, n: &str, run: &Run) -> Option<Line> {
    let script = format!(
        "set -o pipefail; {} | {}",
        feed.as_str(),
        shell_line(&exec(n, run)?)
    );
    Some(Line {
        program: "bash",
        args: vec!["-c".to_owned(), script],
    })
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

/// The host's `from` at `to` in `n`.
pub(crate) fn push(n: &str, from: &HostPath, to: &GuestFile, tree: bool) -> Line {
    let mut out = words(&["file", "push"]);
    if tree {
        out.push("--recursive".to_owned());
    }
    out.push(from.as_str().to_owned());
    out.push(format!("{n}{}", to.path.as_str()));
    if let Some(ids) = to.owner {
        out.extend([
            "--uid".to_owned(),
            ids.uid.to_string(),
            "--gid".to_owned(),
            ids.gid.to_string(),
        ]);
    }
    if let Some(mode) = to.mode {
        out.extend(["--mode".to_owned(), format!("{:04o}", mode.bits())]);
    }
    Line::incus(out)
}

/// [`PUT_SH`] in `n` for `to`, its body on standard input.
pub(crate) fn put(n: &str, to: &PutFile) -> Line {
    let mode = format!("{:04o}", to.mode.bits());
    let owner = match &to.owner {
        Owner::Root => "root:root".to_owned(),
        Owner::Ids(ids) => format!("{}:{}", ids.uid, ids.gid),
        Owner::User(u) => format!("{0}:{0}", u.as_str()),
        Owner::Group(g) => format!("root:{}", g.as_str()),
    };
    root(
        n,
        &["sh", "-c", PUT_SH, "put", to.path.as_str(), &owner, &mode],
    )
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
pub(crate) fn install_push(n: &str, from: &HostPath, name: &ProgramName) -> Line {
    let (_, new) = program_paths(name);
    Line::incus(vec![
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
    ])
}

/// The pushed program renamed over the one in use.
pub(crate) fn install_move(n: &str, name: &ProgramName) -> Line {
    let (at, new) = program_paths(name);
    root(n, &["mv", "-f", &new, &at])
}

pub(crate) fn cat(n: &str, p: &GuestPath) -> Line {
    root(n, &["cat", p.as_str()])
}

/// `from` in `n` copied to the host's `to`, bounded by `timeout` on the
/// host. Incus names a file of an instance as `<instance>/<path>`;
/// `<name>:` would be a remote. None for a bound under one second.
pub(crate) fn pull(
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
        args,
    })
}

/// `id -u <user>` or `id -g <user>` in `n`.
pub(crate) fn id(n: &str, flag: &str, user: &str) -> Line {
    root(n, &["id", flag, user])
}

pub(crate) fn version() -> Line {
    Line::incus(words(&["--version"]))
}

/// The projects with the client's selected one marked by a `*` on its name,
/// as `project list` shows them in its table.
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

pub(crate) fn profile_get() -> Line {
    Line::incus(words(&[
        "profile", "device", "get", "default", "eth0", "network",
    ]))
}

pub(crate) fn profile_add() -> Line {
    Line::incus(vec![
        "profile".to_owned(),
        "device".to_owned(),
        "add".to_owned(),
        "default".to_owned(),
        "eth0".to_owned(),
        "nic".to_owned(),
        format!("network={BRIDGE}"),
        "name=eth0".to_owned(),
    ])
}

pub(crate) fn probe_info() -> Line {
    info(PROBE)
}

pub(crate) fn probe_launch() -> Line {
    Line::incus(words(&[
        "launch",
        PROBE_IMAGE,
        PROBE,
        "--ephemeral",
        "--quiet",
    ]))
}

/// What a failed probe launch is said as: a broken Incus is not a broken
/// network.
pub(crate) fn probe_refused() -> String {
    format!("cannot start a container from {PROBE_IMAGE} on the bridge")
}

pub(crate) fn probe_reach(target: Reach) -> Line {
    match target {
        Reach::GitHub => root(PROBE, &["sh", "-c", GITHUB_LOOP]),
        Reach::Gateway(at) => {
            let (ip, port) = gateway(at);
            root(PROBE, &["nc", "-z", "-w", "3", &ip, &port])
        }
    }
}

fn gateway(at: SocketAddr) -> (String, String) {
    (at.ip().to_string(), at.port().to_string())
}

pub(crate) fn probe_delete() -> Line {
    delete(PROBE, Force::Yes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_is_whole_seconds_or_none() {
        assert_eq!(whole_secs(Duration::from_millis(999)), None);
        assert_eq!(whole_secs(Duration::from_millis(1500)), Some(2));
        assert_eq!(whole_secs(Duration::from_secs(90)), Some(90));
        assert_eq!(whole_secs(Duration::MAX), None);
        assert_eq!(whole_secs(Duration::from_secs(u64::MAX)), Some(u64::MAX));
    }
}
