//! `industry workshop create` (spec `2026-10-29-millwright-chat.md`, "The
//! container"): the Incus system container `workshop`, beside the
//! factories, that runs `industry-workshop`.
//!
//! Like `factory create` it works the steps out first and runs them in
//! order, each skipped when what it makes is there. It runs in three parts,
//! because two of them need what the one before made:
//!
//! 1. [`container_steps`]: the container, its user and directories, the
//!    patrol's scan user and folder, its tools, node, bun, pi and the
//!    pi-rukas clone at the versions the factory pins ([`crate::toolchain`]),
//!    then [`rukas_release_steps`] to the pi-rukas commit the factory follows,
//!    and, once the clone's engines are met, [`rukas_steps`]:
//!    pi-rukas's install and the gate's key pair, made in the container so
//!    the private key never leaves it.
//! 2. [`clone_steps`], only while the container has no clone of the
//!    settings: the pull's gh files with a token that only reads the
//!    settings, and the clone. The pull timer keeps it fresh after that with
//!    the token serve renews in the pull's directory.
//! 3. [`workshop_steps`]: the sudoers drop-in that lets the gate's user run the
//!    gate as industry, the gate's public key as that user's one key, its
//!    command forced, then the files, the patrol's sudoers rule, programs,
//!    skills and units. Those are written as one: when the container says it
//!    has applied exactly them (a digest), they are left alone and the workshop
//!    is not restarted. The digest covers the settings the workshop reads from
//!    the clone when it starts too ([`start_settings`]), so a change to them
//!    restarts it, after the clone is pulled.
//!
//! Every secret reaches the container on a command's standard input, never
//! on its command line (AGENTS.md rule 5). Everything that can be checked is
//! checked before the first step (rule 2).
//!
//! The gateway key goes to the relay's user, not the workshop's: pi runs as
//! the workshop's user, so anything that user can read, pi's tools can print.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use settings::envfile::value_of;
use sha2::{Digest, Sha256};

use crate::backend::Output;
use crate::create::{self, Runner, Step, boot_step, run_steps};
use crate::host::layout::{GATE_USER, Layout, USER as HOST_USER};
use crate::host::settings_phase;
use crate::host::units::workshop_units;
use crate::toolchain::{self, Toolchain};

/// The container, and the user that runs the workshop in it. The user keeps
/// millwright's name: the sessions it runs are millwright's.
pub const CONTAINER: &str = "workshop";
pub const USER: &str = "millwright";
pub const HOME: &str = "/home/millwright";
/// The workshop's state: transcripts, shift records, its database, gh's files and
/// the clone.
pub const STATE: &str = "/var/lib/industry-workshop";
/// The read-only clone of the settings repository.
pub const CLONE: &str = "/var/lib/industry-workshop/settings";
/// Where the milestones pass keeps each factory's extra milestones, one
/// title a line in `<factory>.extra`: open industry milestones between next
/// and the backlog, which are no slot (the workshop's
/// `milestones::extra_path`). `industry doctor` names them.
pub const MILESTONES_EXTRA: &str = "/var/lib/industry-workshop/milestones";
/// The secrets, as files of mode 600 named by their variables.
pub const SECRETS: &str = "/var/lib/industry-workshop/secrets";
/// pi's gh configuration, which serve keeps the app's agent-scoped token in.
pub const GH: &str = "/var/lib/industry-workshop/gh";
/// The settings pull's own gh configuration, with a token that only reads
/// the settings repository: `industry-workshop-pull.service` names it, the
/// first clone writes it and serve keeps it fresh.
pub const PULL_GH: &str = "/var/lib/industry-workshop/pull-gh";
/// The millwright sessions' scratch, one directory per factory, each its
/// pi's `TMPDIR`. On disk: the container's `/tmp` is memory.
pub const SCRATCH: &str = "/var/lib/industry-workshop/tmp";
/// The digest of what the last run wrote, last of all.
const APPLIED: &str = "/var/lib/industry-workshop/applied";
/// The gate's private key, as serve reads it.
pub const GATE_KEY: &str = "INDUSTRY_WORKSHOP_GATE_KEY";
/// The user of the relay, which alone holds the gateway key.
pub const RELAY_USER: &str = "workshop-relay";
/// The relay's own directory, which the workshop's user cannot enter.
pub const RELAY_HOME: &str = "/var/lib/industry-workshop-relay";
/// The gateway key, as the relay reads it.
pub const RELAY_KEY: &str = "/var/lib/industry-workshop-relay/gateway-key";

/// The names before the rename (`docs/plans/2026-11-07-workshop-rename.md`),
/// which [`rename_steps`] and [`moved_steps`] move to the ones above. Kept
/// for one release.
pub const OLD_CONTAINER: &str = "foreman";
const OLD_STATE: &str = "/var/lib/industry-foreman";
const OLD_RELAY_HOME: &str = "/var/lib/industry-foreman-relay";
const OLD_RELAY_USER: &str = "foreman-relay";
const OLD_GATE_KEY: &str = "INDUSTRY_FOREMAN_GATE_KEY";
const OLD_PROGRAM: &str = "/usr/local/bin/industry-foreman";
const OLD_UNITS: [&str; 4] = [
    "industry-foreman.service",
    "industry-foreman-relay.service",
    "industry-foreman-pull.service",
    "industry-foreman-pull.timer",
];
/// The container's name in the chat era, before the foreman rename. This
/// release does not move a host from it: v0.13.1 does
/// ([`settings::CHAT_ERA_UPGRADE`]).
pub const CHAT_ERA_CONTAINER: &str = "millwright";
/// What the chat era left in the container, which v0.13.1's foreman
/// migration moves. One still there means that migration stopped halfway.
const CHAT_ERA_PATHS: [&str; 3] = [
    "/var/lib/industry-chat",
    "/var/lib/industry-chat-relay",
    "/usr/local/bin/industry-chat",
];
const CHAT_ERA_RELAY_USER: &str = "chat-relay";
/// The gate's comment in the chat era. A line with it in industry's keys is
/// one v0.13.1 takes out.
const CHAT_ERA_GATE_COMMENT: &str = "industry-chat-gate";
/// The patrol's scan user and its sudoers drop-in (`crates/patrol`, the
/// night guard's decided question 3): the scan runs as that user, which
/// owns nothing and cannot enter [`STATE`].
const PATROL_USER: &str = patrol::sandbox::USER;
const PATROL_SUDOERS: &str = "/etc/sudoers.d/industry-patrol";
/// Where the relay listens in the container.
pub const RELAY_LISTEN: &str = "127.0.0.1:47810";
/// The comment that marks the gate's line in `authorized_keys`.
const GATE_COMMENT: &str = "industry-workshop-gate";
/// [`GATE_COMMENT`] before the rename, still read as the gate's line.
const OLD_GATE_COMMENT: &str = "industry-foreman-gate";

/// pi, as npm names it. Its version, and node's, bun's and pi-rukas's, are
/// the factory's ([`crate::toolchain`]).
pub const PI_PACKAGE: &str = "@earendil-works/pi-coding-agent";
const PI_RUKAS: &str = "/home/millwright/pi-rukas";
/// Written in the pi-rukas clone once its installer has run at a commit.
const PI_RUKAS_INSTALLED: &str = "/home/millwright/pi-rukas/.industry-installed";

/// The skills installed in the container, from the list the release packs
/// too, so the two cannot differ.
pub fn skill_names() -> impl Iterator<Item = &'static str> {
    include_str!("workshop-skills")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// The skills from other repositories on the host, beside the release's in
/// `skills`, as `industry upgrade` recorded them: installed in the container
/// beside [`skill_names`], and read only to industry (spec
/// `2026-11-05-skills-repos.md`): nothing in the container writes them back.
pub fn repo_skill_names(skills: &Path) -> Vec<String> {
    crate::host::skill_repos::installed(skills)
        .into_iter()
        .flat_map(|r| r.skills)
        .filter(|s| !skill_names().any(|n| n == s))
        .collect()
}

/// Where the container keeps pi's skills.
fn container_skills() -> String {
    format!("{HOME}/.pi/agent/skills")
}
/// The programs pushed in from the host.
/// `industry-patrol` is the night guard's: the sudo rule
/// [`PATROL_SUDOERS`] names it at this place, owned by root.
pub const PROGRAMS: [&str; 4] = [
    "industry-workshop",
    "industry-mcp",
    "industry-millwright",
    "industry-patrol",
];
/// Whether `bun` meets what pi-rukas's `extension/package.json` asks of bun
/// in its `engines`. Only `>=x.y.z` is read; anything else is not guessed
/// at. `rukas` names the pi-rukas taken, for the message.
pub fn bun_engine_met(package_json: &str, bun: &str, rukas: &str) -> Result<(), String> {
    let v: serde_json::Value = serde_json::from_str(package_json)
        .map_err(|e| format!("pi-rukas's extension/package.json: {e}"))?;
    let Some(range) = v.pointer("/engines/bun") else {
        return Ok(());
    };
    let want = range
        .as_str()
        .and_then(|r| r.trim().strip_prefix(">="))
        .and_then(|r| toolchain::three(r.trim()))
        .ok_or_else(|| format!("pi-rukas asks for bun {range}, which industry cannot read"))?;
    let have = toolchain::three(bun).unwrap_or_default();
    if have >= want {
        Ok(())
    } else {
        Err(format!(
            "pi-rukas {rukas} asks for bun {range}, and the factory pins bun {bun}"
        ))
    }
}

/// What the workshop and the skills run besides node: git and gh, jq and
/// sqlite3 for the skill's scripts, ssh for the gate, curl, xz and unzip
/// for node and bun.
// tesseract-ocr reads the text of an image attached in a ticket chat when
// no vision model is set or it does not answer (#970).
const PACKAGES: [&str; 10] = [
    "git",
    "gh",
    "jq",
    "sqlite3",
    "openssh-client",
    "ca-certificates",
    "curl",
    "xz-utils",
    "unzip",
    "tesseract-ocr",
];
const TOOLS: &str = "command -v git && command -v gh && command -v jq && command -v sqlite3 \
                     && command -v ssh && command -v curl && command -v xz && command -v unzip \
                     && command -v tesseract";

/// With port isolation the workshop reaches the host and the outside, never a
/// factory's machine directly: it reads a factory only through its MCP
/// name on the host.
const ISOLATION: &str = "security.port_isolation=true";
const ISOLATED: &str = "eth0,security.port_isolation=true";

/// What a run says when the host lacks a program or skill of a release. An
/// upgrade runs the program already on the host, and one from an older
/// release puts only the programs that release knew in place: the second
/// run, with the new program, brings the rest.
pub(crate) const SHIPPED: &str = "A newer release ships it: sudo industry upgrade, \
    then sudo industry upgrade --force --version <the same tag> when the host was on \
    a release without it, or install again";

/// Why `create` stopped: a setting or secret (78), or a failure (1).
#[derive(Debug)]
pub enum Stop {
    Settings(String),
    Failed(String),
}

/// A file written in the container, given on the command's standard input.
pub struct Put {
    pub path: String,
    pub owner: &'static str,
    pub mode: &'static str,
    pub text: String,
}

/// What the container is made from, all of it read and checked before the
/// first step. It holds the secrets, so it has no `Debug`.
pub struct WorkshopMachine<'a> {
    pub image: &'a str,
    /// The versions the factory pins.
    pub tools: &'a Toolchain,
    /// node's tarball and its sha256, from [`Toolchain::node_tarball`].
    pub node: (&'a str, &'a str),
    /// bun's zip and its sha256, from [`Toolchain::bun_zip`].
    pub bun: (&'a str, &'a str),
    /// The host's programs, `industry-workshop` and `industry-mcp` among them.
    pub bin: &'a Path,
    /// The skills on the host, one directory each.
    pub skills: &'a Path,
    /// The settings repository, as the clone reaches it.
    pub settings_url: String,
    /// The gate as industry runs it, from [`gate_command`].
    pub gate_command: String,
    /// The gate user's `authorized_keys`.
    pub gate_keys: PathBuf,
    /// The industry user's `authorized_keys`, where an earlier build put
    /// the gate's key.
    pub industry_keys: PathBuf,
    /// The sudoers drop-in for the gate user.
    pub sudoers: PathBuf,
    /// The files, in the order they are written.
    pub puts: Vec<Put>,
    /// `[workshop] url`, which is in none of those files: the workshop reads it from
    /// the clone when it starts.
    pub url: Option<&'a str>,
    /// `[workshop] host_label`, read from the clone too.
    pub host_label: Option<&'a str>,
    /// The settings the workshop reads from the clone when it starts, from
    /// [`start_settings`], so a change to any of them restarts it.
    pub start_settings: Vec<(String, Vec<u8>)>,
}

/// What the container answered once its first part was made.
pub struct Found {
    /// The gate's public key, `ssh-ed25519 <base64>`.
    pub gate_public: String,
    /// The gate user's `authorized_keys` as it is.
    pub gate_keys: String,
    /// The industry user's `authorized_keys` as it is.
    pub industry_keys: String,
    /// The sudoers drop-in as it is.
    pub sudoers: String,
    /// The digest the container says it has applied.
    pub applied: Option<String>,
    /// The digest of what this run would write.
    pub digest: String,
    /// The skills from other repositories the container has, as its own
    /// record of them says, so a skill a repository dropped does not stay.
    pub repo_skills: Vec<String>,
}

pub(crate) fn strings(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

/// `incus exec` in `container`, as root.
pub(crate) fn exec_in(container: &str, args: &[&str]) -> Vec<String> {
    let mut out = strings(&["exec", container, "--"]);
    out.extend(strings(args));
    out
}

/// `incus exec` in the workshop's container, as root.
fn exec(args: &[&str]) -> Vec<String> {
    exec_in(CONTAINER, args)
}

/// `incus exec` in the container as its user, in `cwd`, with `env`.
/// runuser is no login, so the home is named here.
fn as_user(cwd: &str, env: &[&str], args: &[&str]) -> Vec<String> {
    let mut out = strings(&[
        "exec",
        CONTAINER,
        "--cwd",
        cwd,
        "--env",
        "HOME=/home/millwright",
        "--env",
        "USER=millwright",
    ]);
    for e in env {
        out.push("--env".to_owned());
        out.push((*e).to_owned());
    }
    out.extend(strings(&["--", "runuser", "-u", USER, "--"]));
    out.extend(strings(args));
    out
}

pub(crate) fn incus(what: &str, args: Vec<String>) -> Step {
    Step::new(what, "incus", args)
}

/// Skipped when `args` exits 0 under incus.
pub(crate) fn unless(mut step: Step, args: Vec<String>) -> Step {
    step.check = "incus";
    step.unless = Some(args);
    step
}

/// A directory of `user`'s in `container`.
pub(crate) fn dir_in(container: &str, user: &str, path: &str, mode: &str) -> Step {
    unless(
        incus(
            &format!("make {path}"),
            exec_in(
                container,
                &["install", "-d", "-m", mode, "-o", user, "-g", user, path],
            ),
        ),
        exec_in(container, &["test", "-d", path]),
    )
}

fn dir(path: &str, mode: &str) -> Step {
    dir_in(CONTAINER, USER, path, mode)
}

fn dir_of(owner: &str, path: &str, mode: &str) -> Step {
    dir_in(CONTAINER, owner, path, mode)
}

/// Writes standard input to `$1`, owned by `$2` (`user:group`) with mode `$3`: beside it
/// first, then renamed over it. It reads fd 0 with cat because under
/// `incus exec` fd 0 is the host's pipe, which a process in an
/// unprivileged container may read but not open again as `/dev/stdin`.
/// The host's own files go the same way: `install /dev/stdin` failed there
/// too, under `industry upgrade` on a host, with "No such file or directory".
pub const PUT_SH: &str = "umask 077 && t=\"$(dirname \"$1\")/.$(basename \"$1\").new\" \
    && cat > \"$t\" && chown \"$2\" \"$t\" && chmod \"$3\" \"$t\" && mv -f \"$t\" \"$1\"";

/// A root file on the host, written from the step's input by [`PUT_SH`].
fn host_put(name: &str, path: &str, mode: &str) -> Step {
    Step::new(
        name,
        "sh",
        strings(&["-c", PUT_SH, "put", path, "root:root", mode]),
    )
}

/// `p` written in `container`.
pub(crate) fn put_in(container: &str, p: &Put) -> Step {
    incus(
        &format!("write {}", p.path),
        exec_in(
            container,
            &[
                "sh",
                "-c",
                PUT_SH,
                "put",
                &p.path,
                &format!("{0}:{0}", p.owner),
                p.mode,
            ],
        ),
    )
    .input(p.text.clone())
}

/// The shell test that passes when nothing of the chat era is in a
/// container.
fn chat_era_gone() -> String {
    CHAT_ERA_PATHS
        .iter()
        .map(|p| format!("! test -e {p}"))
        .chain([format!("! id -u {CHAT_ERA_RELAY_USER} >/dev/null 2>&1")])
        .collect::<Vec<_>>()
        .join(" && ")
}

/// The container under its old name, `foreman`, renamed `workshop`: first
/// checked for anything of the chat era, started for that when it is
/// stopped, then its units stopped and kept from starting at boot, then the
/// container stopped, since Incus renames only a stopped one. Run only when
/// the old container is there and the new one is not; [`moved_steps`] does
/// the rest inside it once it runs again. The sessions stop mid-pass, as on
/// any restart, and pick up from GitHub.
pub fn rename_steps() -> Vec<Step> {
    let old_units = OLD_UNITS.join(" ");
    vec![
        // A stopped container takes no exec, and the check has to come
        // before anything that a rename makes hard to undo.
        incus(
            &format!("start the {OLD_CONTAINER} container, to check it"),
            strings(&["start", OLD_CONTAINER]),
        )
        .unless_cmd(
            "sh",
            &[
                "-c",
                &format!("incus info {OLD_CONTAINER} | grep -qx 'Status: RUNNING'"),
            ],
        ),
        unless(
            incus(
                &format!(
                    "the chat era's names are still in the {OLD_CONTAINER} container; {}",
                    settings::CHAT_ERA_UPGRADE
                ),
                exec_in(OLD_CONTAINER, &["false"]),
            ),
            exec_in(OLD_CONTAINER, &["sh", "-c", &chat_era_gone()]),
        ),
        // A stopped container takes no exec; [`moved_steps`] stops the units
        // first thing once it runs again.
        Step::new(
            "stop foreman's units in the container under its old name",
            "sh",
            strings(&[
                "-c",
                &format!(
                    "incus exec {OLD_CONTAINER} -- systemctl disable --now {old_units} \
                     2>/dev/null || true"
                ),
            ]),
        ),
        incus(
            &format!("stop the {OLD_CONTAINER} container"),
            strings(&["stop", OLD_CONTAINER]),
        )
        .unless_cmd(
            "sh",
            &[
                "-c",
                &format!("incus info {OLD_CONTAINER} | grep -qx 'Status: STOPPED'"),
            ],
        ),
        incus(
            &format!("rename the {OLD_CONTAINER} container {CONTAINER}"),
            strings(&["rename", OLD_CONTAINER, CONTAINER]),
        ),
    ]
}

/// Inside the container, what had the old names: the old units stopped and
/// removed first, so nothing runs from what moves, then the state and the relay's
/// directory moved, the relay's user renamed, the gate's key under its new
/// name and the secrets under their old names gone. Each is
/// skipped once done, so a container renamed by hand, or a run that stopped
/// halfway, is finished here. A new directory already beside an old one
/// stops the run: which one is real is a person's to say. So does anything
/// of the chat era, before any move: this release does not know it.
pub fn moved_steps() -> Vec<Step> {
    let mv = |old: &str, new: &str| {
        format!(
            "if [ -e {new} ]; then echo \"{old} and {new} are both there\" >&2; exit 1; fi; \
             mv {old} {new}"
        )
    };
    let gone = |path: &str| exec(&["sh", "-c", &format!("! test -e {path}")]);
    let old_key = format!("{SECRETS}/{OLD_GATE_KEY}");
    let old_secrets = format!("{SECRETS}/{}*", settings::OLD_SECRET_PREFIX);
    let old_units: Vec<String> = OLD_UNITS
        .iter()
        .map(|u| format!("/etc/systemd/system/{u}"))
        .collect();
    vec![
        unless(
            incus(
                &format!(
                    "the chat era's names are still in the container; {}",
                    settings::CHAT_ERA_UPGRADE
                ),
                exec(&["false"]),
            ),
            exec(&["sh", "-c", &chat_era_gone()]),
        ),
        unless(
            incus(
                "take out the units under their old names",
                exec(&[
                    "sh",
                    "-c",
                    &format!(
                        "systemctl disable --now {} 2>/dev/null; rm -f {} && systemctl daemon-reload",
                        OLD_UNITS.join(" "),
                        old_units.join(" ")
                    ),
                ]),
            ),
            exec(&[
                "sh",
                "-c",
                &old_units
                    .iter()
                    .map(|u| format!("! test -e {u}"))
                    .collect::<Vec<_>>()
                    .join(" && "),
            ]),
        ),
        unless(
            incus(
                &format!("move {OLD_STATE} to {STATE}"),
                exec(&["sh", "-c", &mv(OLD_STATE, STATE)]),
            ),
            gone(OLD_STATE),
        ),
        unless(
            incus(
                &format!("move {OLD_RELAY_HOME} to {RELAY_HOME}"),
                exec(&["sh", "-c", &mv(OLD_RELAY_HOME, RELAY_HOME)]),
            ),
            gone(OLD_RELAY_HOME),
        ),
        unless(
            incus(
                &format!("rename the user {OLD_RELAY_USER} {RELAY_USER}"),
                exec(&[
                    "sh",
                    "-c",
                    &format!(
                        "usermod -l {RELAY_USER} {OLD_RELAY_USER} \
                         && groupmod -n {RELAY_USER} {OLD_RELAY_USER}"
                    ),
                ]),
            ),
            exec(&[
                "sh",
                "-c",
                &format!("! id -u {OLD_RELAY_USER} >/dev/null 2>&1"),
            ]),
        ),
        unless(
            incus(
                "the gate's key under its new name",
                exec(&[
                    "sh",
                    "-c",
                    &format!(
                        "{} && mv {old_key}.pub {SECRETS}/{GATE_KEY}.pub",
                        mv(&old_key, &format!("{SECRETS}/{GATE_KEY}"))
                    ),
                ]),
            ),
            gone(&old_key),
        ),
        unless(
            incus(
                "take out industry-foreman, the workshop's program under its old name",
                exec(&["rm", "-f", "--", OLD_PROGRAM]),
            ),
            gone(OLD_PROGRAM),
        ),
        unless(
            incus(
                "take the secrets under their old names out",
                exec(&["sh", "-c", &format!("rm -f -- {old_secrets}")]),
            ),
            exec(&[
                "sh",
                "-c",
                &format!("! ls -d -- {old_secrets} >/dev/null 2>&1"),
            ]),
        ),
    ]
}

fn put(p: &Put) -> Step {
    put_in(CONTAINER, p)
}

/// `container` from `image`, port isolated, running, and booted as
/// [`boot_step`] tells it. `limits` are its `-c` settings, `nic` more
/// settings of its network device. No nesting: nothing in it runs a
/// container.
pub(crate) fn isolated_steps(
    container: &str,
    image: &str,
    limits: &[&str],
    nic: &[String],
) -> Vec<Step> {
    let isolation_on = format!(
        "test \"$(incus config device get {container} eth0 security.port_isolation)\" = true"
    );
    let mut launch = strings(&["launch", image, container]);
    for l in limits {
        launch.extend(strings(&["-c", l]));
    }
    launch.extend(strings(&["--device", ISOLATED]));
    // incus takes one setting to a --device.
    for setting in nic {
        launch.extend(strings(&["--device", &format!("eth0,{setting}")]));
    }
    vec![
        unless(
            incus(&format!("make the container {container}"), launch),
            strings(&["info", container]),
        ),
        unless(
            incus("start it", strings(&["start", container])),
            exec_in(container, &["true"]),
        ),
        boot_step(container),
        // A container made by hand, or before isolation, gets it too.
        unless(
            incus(
                "give the container its own network device",
                strings(&["config", "device", "override", container, "eth0", ISOLATION]),
            ),
            strings(&[
                "config",
                "device",
                "get",
                container,
                "eth0",
                "security.port_isolation",
            ]),
        ),
        incus(
            "isolate it from the factories",
            strings(&["config", "device", "set", container, "eth0", ISOLATION]),
        )
        .unless_cmd("sh", &["-c", &isolation_on]),
    ]
}

/// `program` from `bin`, beside itself in `container`, then renamed over
/// itself: the service may be running it, and a rename leaves either the
/// old program or the new one.
pub(crate) fn push_program(container: &str, bin: &Path, program: &str) -> [Step; 2] {
    let at = format!("/usr/local/bin/{program}");
    let new = format!("/usr/local/bin/.{program}.new");
    [
        incus(
            &format!("push {program}"),
            vec![
                "file".into(),
                "push".into(),
                bin.join(program).display().to_string(),
                format!("{container}{new}"),
                "--uid".into(),
                "0".into(),
                "--gid".into(),
                "0".into(),
                "--mode".into(),
                "0755".into(),
            ],
        ),
        incus(
            &format!("put {program} in place"),
            exec_in(container, &["mv", "-f", &new, &at]),
        ),
    ]
}

/// The container, its user, its directories and tools, pi and pi-rukas,
/// and the gate's key pair.
pub fn container_steps(c: &WorkshopMachine<'_>) -> Vec<Step> {
    let t = c.tools;
    let pi_at = format!("test \"$(pi --version)\" = {}", t.pi);
    let node_at = format!("test \"$(node --version)\" = v{}", t.node);
    let (node_url, node_sha) = c.node;
    let top = node_url
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .trim_end_matches(".tar.xz");
    // Into /usr/local, where npm then puts pi, without the tarball's own
    // notes at its top. The last test makes the step fail when node is not
    // the pinned one, whatever the image had.
    let node_install = format!(
        "curl -fsSL --proto =https -o /tmp/node.tar.xz {node_url} \
         && echo '{node_sha}  /tmp/node.tar.xz' | sha256sum -c --quiet \
         && tar -xJf /tmp/node.tar.xz -C /usr/local --strip-components=1 --no-same-owner \
         --anchored --no-wildcards --exclude={top}/CHANGELOG.md --exclude={top}/README.md \
         --exclude={top}/LICENSE && rm -f /tmp/node.tar.xz && {node_at}"
    );
    let bun_at = format!("test \"$(bun --version)\" = {}", t.bun);
    let (bun_url, bun_sha) = c.bun;
    let bun_install = format!(
        "curl -fsSL --proto =https -o /tmp/bun.zip {bun_url} \
         && echo '{bun_sha}  /tmp/bun.zip' | sha256sum -c --quiet \
         && rm -rf /tmp/bun && unzip -q -j /tmp/bun.zip '*/bun' -d /tmp/bun \
         && install -m 0755 /tmp/bun/bun /usr/local/bin/bun && rm -rf /tmp/bun /tmp/bun.zip \
         && {bun_at}"
    );
    let mut apt_install = strings(&[
        "exec",
        CONTAINER,
        "--env",
        "DEBIAN_FRONTEND=noninteractive",
        "--",
        "apt-get",
        "install",
        "-y",
        "-q",
        "--no-install-recommends",
    ]);
    apt_install.extend(strings(&PACKAGES));
    // No Docker runs here, so pi-rukas has no sandbox image and nothing in
    // the container can start one.
    let mut steps = isolated_steps(
        CONTAINER,
        c.image,
        &["limits.cpu=2", "limits.memory=4GiB"],
        &[],
    );
    // Before the directories and users below, which would otherwise be
    // made new beside the old ones.
    steps.extend(moved_steps());
    steps.extend([
        unless(
            incus(
                "make the workshop's user",
                exec(&["useradd", "--create-home", "--shell", "/bin/bash", USER]),
            ),
            exec(&["id", "-u", USER]),
        ),
        dir(STATE, "0750"),
        dir(SECRETS, "0700"),
        dir(GH, "0700"),
        dir(PULL_GH, "0700"),
        dir(SCRATCH, "0700"),
        unless(
            incus(
                "make the relay's user",
                exec(&[
                    "useradd",
                    "--system",
                    "--user-group",
                    "--no-create-home",
                    "--shell",
                    "/usr/sbin/nologin",
                    RELAY_USER,
                ]),
            ),
            exec(&["id", "-u", RELAY_USER]),
        ),
        dir_of(RELAY_USER, RELAY_HOME, "0700"),
        unless(
            incus(
                "make the patrol's scan user",
                exec(&[
                    "useradd",
                    "--system",
                    "--user-group",
                    "--no-create-home",
                    "--home-dir",
                    patrol::sandbox::HOME,
                    "--shell",
                    "/usr/sbin/nologin",
                    PATROL_USER,
                ]),
            ),
            exec(&["id", "-u", PATROL_USER]),
        ),
        dir_of(PATROL_USER, patrol::sandbox::HOME, "0700"),
        // The workshop user's, and the scan user reads it through its
        // group: the scanner, the copy and a scan's lockfiles. New files
        // and folders in it take that group.
        unless(
            incus(
                &format!("make {}", patrol::DIR),
                exec(&[
                    "install",
                    "-d",
                    "-m",
                    "2750",
                    "-o",
                    USER,
                    "-g",
                    PATROL_USER,
                    patrol::DIR,
                ]),
            ),
            exec(&["test", "-d", patrol::DIR]),
        ),
    ]);
    for d in [".ssh", ".config", ".config/millwright", ".pi", ".pi/agent"] {
        steps.push(dir(&format!("{HOME}/{d}"), "0700"));
    }
    steps.push(dir(&format!("{HOME}/.pi/agent/skills"), "0755"));
    let tools = exec(&["sh", "-c", TOOLS]);
    steps.extend([
        unless(
            incus(
                "refresh the package index",
                exec(&["apt-get", "update", "-q"]),
            ),
            tools.clone(),
        ),
        unless(incus("install the tools", apt_install), tools),
        unless(
            incus(
                &format!("install node {}", t.node),
                exec(&["sh", "-c", &node_install]),
            ),
            exec(&["sh", "-c", &node_at]),
        ),
        unless(
            incus(
                &format!("install bun {}", t.bun),
                exec(&["sh", "-c", &bun_install]),
            ),
            exec(&["sh", "-c", &bun_at]),
        ),
        // --ignore-scripts as pi's own instructions have it: pi needs no
        // lifecycle script, and none of its dependencies runs one here.
        unless(
            incus(
                &format!("install pi {}", t.pi),
                exec(&[
                    "npm",
                    "install",
                    "-g",
                    "--ignore-scripts",
                    &format!("{PI_PACKAGE}@{}", t.pi),
                ]),
            ),
            exec(&["sh", "-c", &pi_at]),
        ),
        unless(
            incus(
                "clone pi-rukas",
                as_user(
                    HOME,
                    &[],
                    &["git", "clone", "--quiet", &t.rukas_repo, PI_RUKAS],
                ),
            ),
            exec(&["test", "-d", &format!("{PI_RUKAS}/.git")]),
        ),
    ]);
    steps
}

/// The `git ls-remote --tags` of pi-rukas, as the container's user, which
/// [`Toolchain::rukas_target`] reads.
pub fn rukas_tags(t: &Toolchain) -> Vec<String> {
    as_user(HOME, &[], &["git", "ls-remote", "--tags", &t.rukas_repo])
}

/// The pi-rukas clone moved to `commit`, the one the factory follows. A
/// clone already at it is left alone; a re-pointed tag or a newer release
/// is fetched and checked out.
pub fn rukas_release_steps(commit: &str) -> Vec<Step> {
    let rukas_at = format!("test \"$(git -C {PI_RUKAS} rev-parse HEAD)\" = {commit}");
    vec![
        unless(
            incus(
                "fetch pi-rukas",
                as_user(
                    HOME,
                    &[],
                    &[
                        "git", "-C", PI_RUKAS, "fetch", "--quiet", "--tags", "--force", "origin",
                    ],
                ),
            ),
            as_user(HOME, &[], &["sh", "-c", &rukas_at]),
        ),
        unless(
            incus(
                "move pi-rukas to the release the factory follows",
                as_user(
                    HOME,
                    &[],
                    &["git", "-C", PI_RUKAS, "checkout", "-q", "--detach", commit],
                ),
            ),
            as_user(HOME, &[], &["sh", "-c", &rukas_at]),
        ),
    ]
}

/// pi-rukas's own install, once [`bun_engine_met`] has read the clone, and
/// the gate's key pair.
pub fn rukas_steps() -> Vec<Step> {
    let rukas_installed =
        format!("test \"$(cat {PI_RUKAS_INSTALLED})\" = \"$(git -C {PI_RUKAS} rev-parse HEAD)\"");
    let gate_key = format!("{SECRETS}/{GATE_KEY}");
    vec![
        // Its installer skips the sandbox image where there is no Docker,
        // as here. The mark says which commit was installed, so a moved
        // clone is installed again.
        unless(
            incus(
                "install pi-rukas",
                as_user(
                    PI_RUKAS,
                    &[],
                    &[
                        "sh",
                        "-c",
                        &format!("./install.sh && git rev-parse HEAD > {PI_RUKAS_INSTALLED}"),
                    ],
                ),
            ),
            as_user(HOME, &[], &["sh", "-c", &rukas_installed]),
        ),
        unless(
            incus(
                "make the gate's key pair",
                as_user(
                    HOME,
                    &[],
                    &[
                        "ssh-keygen",
                        "-q",
                        "-t",
                        "ed25519",
                        "-N",
                        "",
                        "-C",
                        GATE_COMMENT,
                        "-f",
                        &gate_key,
                    ],
                ),
            ),
            exec(&["test", "-s", &gate_key]),
        ),
    ]
}

/// The settings pull's gh files with `token`, the app's token that only
/// reads the settings repository, and the clone of the settings. git asks gh
/// for the token, so it is in no URL and no config. pi's gh directory is not
/// touched: its token covers the factories only.
pub fn clone_steps(c: &WorkshopMachine<'_>, token: &str) -> Vec<Step> {
    let gh_env = format!("GH_CONFIG_DIR={PULL_GH}");
    vec![
        put(&Put {
            path: format!("{PULL_GH}/config.yml"),
            owner: USER,
            mode: "0600",
            text: "version: \"1\"\n".to_owned(),
        }),
        put(&Put {
            path: format!("{PULL_GH}/hosts.yml"),
            owner: USER,
            mode: "0600",
            text: format!("github.com:\n    oauth_token: {token}\n    git_protocol: https\n"),
        }),
        // A push URL that is no repository: the workshop only reads the clone.
        unless(
            incus(
                "clone the settings",
                as_user(
                    HOME,
                    &[&gh_env],
                    &[
                        "git",
                        "clone",
                        "--quiet",
                        "--config",
                        "credential.helper=!gh auth git-credential",
                        "--config",
                        "remote.origin.pushurl=read-only",
                        &c.settings_url,
                        CLONE,
                    ],
                ),
            ),
            exec(&["test", "-d", &format!("{CLONE}/.git")]),
        ),
    ]
}

/// The gate user's `authorized_keys`: the gate's key, and only it. sshd
/// runs the command through the user's shell, and sudo runs it as industry.
pub fn gate_keys(command: &str, public: &str) -> String {
    format!("restrict,command=\"sudo -n -u {HOST_USER} {command}\" {public} {GATE_COMMENT}\n")
}

/// The sudoers drop-in: the gate user may run exactly the gate as industry,
/// and keeps no variable but the request.
pub fn sudoers(command: &str) -> String {
    format!(
        "# Written by industry workshop create: the workshop's gate key logs in as\n\
         # {GATE_USER}, which may run the gate as {HOST_USER} and nothing else.\n\
         Defaults:{GATE_USER} env_keep = \"SSH_ORIGINAL_COMMAND\"\n\
         {GATE_USER} ALL = ({HOST_USER}) NOPASSWD: {command}\n"
    )
}

fn is_chat_era_gate_line(l: &str) -> bool {
    l.trim_end().ends_with(&format!(" {CHAT_ERA_GATE_COMMENT}"))
}

/// Which name the workshop's container is here under: [`CONTAINER`],
/// [`OLD_CONTAINER`], or none when there is none yet. A container under
/// the chat era's name alone is a host this release does not move, and two
/// or more of the three names are refused: a person decides which is real.
pub fn container_here<R: Runner>(r: &R) -> Result<Option<&'static str>, String> {
    let there: Vec<&'static str> = [CHAT_ERA_CONTAINER, OLD_CONTAINER, CONTAINER]
        .into_iter()
        .filter(|name| {
            r.ask("incus", &strings(&["info", name]))
                .is_ok_and(|o| o.ok())
        })
        .collect();
    match there.as_slice() {
        [] => Ok(None),
        [CHAT_ERA_CONTAINER] => Err(format!(
            "the {CHAT_ERA_CONTAINER} container is the workshop's container under its \
             chat-era name; {}",
            settings::CHAT_ERA_UPGRADE
        )),
        [one] => Ok(Some(one)),
        [.., last] => Err(format!(
            "the {} and the {last} containers are {} here; {CHAT_ERA_CONTAINER} and \
             {OLD_CONTAINER} are {CONTAINER}'s old names, and a person decides which \
             one is real and deletes the others",
            there[..there.len() - 1].join(", the "),
            if there.len() == 2 { "both" } else { "all" }
        )),
    }
}

/// What the chat era left that an upgrade can see before it changes
/// anything: a secret under a chat-era name in `secrets`, the chat era's gate
/// line in industry's keys, and, when `container` runs, the chat era's paths
/// or relay user in it. A stopped container is checked by `workshop create`,
/// which starts it for that before any rename.
pub fn chat_era_left<R: Runner>(
    r: &R,
    l: &Layout,
    secrets: &str,
    container: Option<&str>,
) -> Result<(), String> {
    let mut problems: Vec<String> = settings::envfile::parse(secrets)
        .keys()
        .filter_map(|name| settings::chat_era_secret(name))
        .collect();
    let keys = l.home().join(".ssh/authorized_keys");
    let industry_keys = match std::fs::read_to_string(&keys) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", keys.display())),
    };
    if industry_keys.lines().any(is_chat_era_gate_line) {
        problems.push(format!(
            "{} holds the chat era's gate key ({CHAT_ERA_GATE_COMMENT}); {}",
            keys.display(),
            settings::CHAT_ERA_UPGRADE
        ));
    }
    if let Some(c) = container {
        let running = r.ask("incus", &strings(&["info", c])).is_ok_and(|o| {
            o.ok()
                && String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .any(|l| l == "Status: RUNNING")
        });
        let gone = || {
            r.ask("incus", &exec_in(c, &["sh", "-c", &chat_era_gone()]))
                .is_ok_and(|o| o.ok())
        };
        if running && !gone() {
            problems.push(format!(
                "the chat era's names are still in the {c} container; {}",
                settings::CHAT_ERA_UPGRADE
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

fn is_gate_line(l: &str) -> bool {
    let l = l.trim_end();
    [GATE_COMMENT, OLD_GATE_COMMENT]
        .iter()
        .any(|c| l.ends_with(&format!(" {c}")))
}

/// The gate on the host, then, unless the container has applied them
/// already, the files, programs, skills and units, and a restart.
pub fn workshop_steps(c: &WorkshopMachine<'_>, f: &Found) -> Vec<Step> {
    let mut steps = Vec::new();
    let rules = sudoers(&c.gate_command);
    if f.sudoers != rules {
        // Checked beside the drop-in and renamed over it, so sudo never
        // reads a file visudo refused. sudo skips a name with a dot.
        let at = c.sudoers.display().to_string();
        let new = c
            .sudoers
            .with_file_name(".industry-gate.new")
            .display()
            .to_string();
        steps.extend([
            host_put(
                "the gate's sudoers rule, beside the one in use",
                &new,
                "0440",
            )
            .input(rules),
            Step::new(
                "check the gate's sudoers rule",
                "visudo",
                strings(&["-cf", &new]),
            ),
            Step::new(
                "put the gate's sudoers rule in place",
                "mv",
                strings(&["-f", &new, &at]),
            ),
        ]);
    }
    let ssh = c
        .gate_keys
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let keys = c.gate_keys.display().to_string();
    // root's, so the gate's user cannot change what its key may run.
    steps.push(
        Step::new(
            "make the gate user's .ssh",
            "install",
            strings(&["-d", "-m", "0755", "-o", "root", "-g", "root", &ssh]),
        )
        .unless_cmd("test", &["-d", &ssh]),
    );
    let want = gate_keys(&c.gate_command, &f.gate_public);
    if f.gate_keys != want {
        steps.push(
            host_put(
                "let the gate's key run the gate, and nothing else",
                &keys,
                "0644",
            )
            .input(want),
        );
    }
    if f.industry_keys.lines().any(is_gate_line) {
        // sed keeps the file's owner and mode, and every other key.
        steps.push(Step::new(
            "take the gate's key off the industry user",
            "sed",
            strings(&[
                "-i",
                "-e",
                &format!("/ {GATE_COMMENT}[[:space:]]*$/d"),
                "-e",
                &format!("/ {OLD_GATE_COMMENT}[[:space:]]*$/d"),
                &c.industry_keys.display().to_string(),
            ]),
        ));
    }
    if f.applied.as_deref() == Some(f.digest.as_str()) {
        return steps;
    }
    let (units, files): (Vec<&Put>, Vec<&Put>) = c
        .puts
        .iter()
        .partition(|p| p.path.starts_with("/etc/systemd/"));
    steps.extend(files.into_iter().map(put));
    steps.extend(patrol_sudoers_steps());
    // A run before the relay left the key where pi can read it.
    steps.push(incus(
        "take the gateway key out of workshop's secrets",
        exec(&[
            "rm",
            "-f",
            "--",
            &format!(
                "{SECRETS}/{}",
                settings::gateway_key_env(settings::MILLWRIGHT)
            ),
        ]),
    ));
    for p in PROGRAMS {
        steps.extend(push_program(CONTAINER, c.bin, p));
    }
    let skills = container_skills();
    // Those a repository put there before go first, so one it dropped, or
    // a repository the settings dropped, does not stay.
    for s in f
        .repo_skills
        .iter()
        .filter(|s| !skill_names().any(|n| n == *s))
    {
        steps.push(incus(
            &format!("clear the skill {s} of before"),
            exec(&["rm", "-rf", "--", &format!("{skills}/{s}")]),
        ));
    }
    let repo_skills = repo_skill_names(c.skills);
    let repo_skill = |s: &str| repo_skills.iter().any(|r| r == s);
    for s in skill_names().map(str::to_owned).chain(repo_skills.clone()) {
        let s = s.as_str();
        let at = format!("{skills}/{s}");
        // Cleared first, so a file a release removed does not stay.
        steps.extend([
            incus(
                &format!("clear the skill {s}"),
                exec(&["rm", "-rf", "--", &at]),
            ),
            incus(
                &format!("push the skill {s}"),
                vec![
                    "file".into(),
                    "push".into(),
                    "--recursive".into(),
                    c.skills.join(s).display().to_string(),
                    format!("{CONTAINER}{skills}/"),
                ],
            ),
        ]);
        if repo_skill(s) {
            // Read only to industry: root's, and no one may write it, so
            // nothing the millwright runs, an evolving skill's writer among
            // them, changes another repository's skill.
            steps.extend([
                incus(
                    &format!("keep the skill {s} root's"),
                    exec(&["chown", "-R", "root:root", &at]),
                ),
                incus(
                    &format!("keep the skill {s} read only"),
                    exec(&["chmod", "-R", "a-w", &at]),
                ),
            ]);
        } else {
            steps.push(incus(
                &format!("give the skill {s} to {USER}"),
                exec(&["chown", "-R", &format!("{USER}:{USER}"), &at]),
            ));
        }
    }
    // Cleared first, so a release with none leaves no other release's
    // commit, and a host with no skills repositories leaves no record of any.
    for (file, what) in [
        ("COMMIT", "the skills commit"),
        (settings::SKILL_REPOS_FILE, "the skills repositories"),
    ] {
        let at = format!("{skills}/{file}");
        steps.push(incus(
            &format!("clear {what}"),
            exec(&["rm", "-f", "--", &at]),
        ));
        if c.skills.join(file).is_file() {
            steps.extend([
                incus(
                    &format!("push {what}"),
                    vec![
                        "file".into(),
                        "push".into(),
                        c.skills.join(file).display().to_string(),
                        format!("{CONTAINER}{at}"),
                    ],
                ),
                incus(
                    &format!("give {what} to {USER}"),
                    exec(&["chown", &format!("{USER}:{USER}"), &at]),
                ),
            ]);
        }
    }
    steps.extend(units.into_iter().map(put));
    steps.extend([
        incus(
            "systemd: read the units",
            exec(&["systemctl", "daemon-reload"]),
        ),
        incus(
            "pull the settings every five minutes",
            exec(&[
                "systemctl",
                "enable",
                "--now",
                "industry-workshop-pull.timer",
            ]),
        ),
        // The workshop reads the settings from the clone when it starts, and the
        // timer can be five minutes behind what this run read. A pull that
        // fails is left to the timer: it is no reason to keep the workshop down.
        incus(
            "bring the settings clone up to date",
            exec(&[
                "sh",
                "-c",
                "systemctl start industry-workshop-pull.service || true",
            ]),
        ),
        incus(
            "start the relay at boot",
            exec(&["systemctl", "enable", "industry-workshop-relay.service"]),
        ),
        incus(
            "start the relay with what was written",
            exec(&["systemctl", "restart", "industry-workshop-relay.service"]),
        ),
        incus(
            "start the workshop at boot",
            exec(&["systemctl", "enable", "industry-workshop.service"]),
        ),
        // Restarted, not only started: a new program or secret is read
        // when serve starts. The sessions resume from the state.
        incus(
            "start the workshop with what was written",
            exec(&["systemctl", "restart", "industry-workshop.service"]),
        ),
        put(&Put {
            path: APPLIED.to_owned(),
            owner: "root",
            mode: "0600",
            text: format!("{}\n", f.digest),
        }),
    ]);
    steps
}

/// The patrol's sudoers drop-in: written beside, checked, then renamed
/// into place, so sudo never reads a file visudo refused. sudo skips a
/// name with a dot.
fn patrol_sudoers_steps() -> Vec<Step> {
    let new = "/etc/sudoers.d/.industry-patrol.new";
    vec![
        put(&Put {
            path: new.to_owned(),
            owner: "root",
            mode: "0440",
            text: patrol::sandbox::sudoers(USER),
        }),
        incus(
            "check the patrol's sudoers rule",
            exec(&["visudo", "-cf", new]),
        ),
        incus(
            "put the patrol's sudoers rule in place",
            exec(&["mv", "-f", new, PATROL_SUDOERS]),
        ),
    ]
}

/// The digest of everything [`workshop_steps`] writes after the gate's key: the
/// files, the programs and the skills, read from the host.
pub fn digest(c: &WorkshopMachine<'_>) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut part = |name: &str, bytes: &[u8]| {
        h.update(name.as_bytes());
        h.update([0]);
        h.update((bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    for p in &c.puts {
        part(
            &format!("{} {} {}", p.path, p.owner, p.mode),
            p.text.as_bytes(),
        );
    }
    for p in PROGRAMS {
        let path = c.bin.join(p);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        part(p, &bytes);
    }
    part(PATROL_SUDOERS, patrol::sandbox::sudoers(USER).as_bytes());
    if let Some(url) = c.url {
        part("[workshop] url", url.as_bytes());
    }
    if let Some(label) = c.host_label {
        part("[workshop] host_label", label.as_bytes());
    }
    for (name, bytes) in &c.start_settings {
        part(name, bytes);
    }
    for s in skill_names()
        .map(str::to_owned)
        .chain(repo_skill_names(c.skills))
    {
        let mut files = Vec::new();
        walk(&c.skills.join(&s), &mut files)?;
        files.sort();
        for path in files {
            let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let rel = path.strip_prefix(c.skills).unwrap_or(&path);
            part(&rel.display().to_string(), &bytes);
        }
    }
    for file in ["COMMIT", settings::SKILL_REPOS_FILE] {
        if let Ok(bytes) = std::fs::read(c.skills.join(file)) {
            part(file, &bytes);
        }
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The files of the settings `repo` the workshop reads when it starts, by
/// their path in it: industry.toml and, for each of `factories` (every
/// factory the settings have, since the workshop lists them all), the
/// factory's own settings. The workshop reads them once, so these go into
/// the [`digest`], and a change to any of them restarts it. Whole files, not
/// the parts read: a part left out would be missed again, and a restart a
/// change did not need costs a moment, the sessions resuming from the state.
/// A file a factory may leave out is named as missing; one that cannot be
/// read stops the verb.
pub fn start_settings<'a>(
    repo: &Path,
    factories: impl IntoIterator<Item = (&'a str, &'a Path)>,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let read = |path: &Path, optional: bool| match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if optional && e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    };
    let mut out = Vec::new();
    let industry = read(&repo.join("industry.toml"), false)?.unwrap_or_default();
    out.push(("industry.toml".to_owned(), industry));
    for (name, dir) in factories {
        for (file, optional) in START_FILES {
            let at = format!("factories/{name}/{file}");
            match read(&dir.join(file), *optional)? {
                Some(bytes) => out.push((at, bytes)),
                None => out.push((format!("{at} (none)"), Vec::new())),
            }
        }
    }
    Ok(out)
}

/// A factory's files the workshop reads when it starts, and whether the
/// factory may leave each out.
const START_FILES: &[(&str, bool)] = &[
    ("factory.toml", false),
    ("instance.env", false),
    ("millwright.env", true),
];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", dir.display()))?;
        let t = e
            .file_type()
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        if t.is_dir() {
            walk(&e.path(), out)?;
        } else {
            out.push(e.path());
        }
    }
    Ok(())
}

/// `https://github.com/<owner>/<name>.git` for a GitHub remote, as git
/// clones it over SSH or HTTPS. None for anything else.
pub fn github_https(remote: &str) -> Option<String> {
    let r = remote.trim();
    let path = r
        .strip_prefix("git@github.com:")
        .or_else(|| r.strip_prefix("ssh://git@github.com/"))
        .or_else(|| r.strip_prefix("https://github.com/"))?;
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    settings::is_repo(path).then(|| format!("https://github.com/{path}.git"))
}

/// An ed25519 public key, `ssh-ed25519 <base64>`, from a `.pub` line.
pub fn ed25519(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    let (kind, key) = (words.next()?, words.next()?);
    let base64 = key
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b));
    (kind == "ssh-ed25519" && base64 && key.len() > 16).then(|| format!("{kind} {key}"))
}

/// One word a secret may be: no space, no newline, nothing unprintable.
pub(crate) fn word(v: &str) -> bool {
    !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic())
}

/// The secret `name` in `tokens`, or under its name before the rename, which
/// is said ([`settings::renamed_secret`]). Both set and different is an
/// error: either could be the real one.
fn renamed(tokens: &str, name: &str, say: &mut impl FnMut(&str)) -> Result<Option<String>, String> {
    let old = settings::old_secret_name(name).and_then(|o| value_of(tokens, &o));
    let r = settings::renamed_secret(name, value_of(tokens, name), old)?;
    if let Some(note) = &r.note {
        say(note);
    }
    Ok(r.value)
}

/// The secrets the container gets, as (variable, file contents), checked.
/// Every problem names the variable, never its value.
fn workshop_secrets(
    tokens: &str,
    app_id: u64,
    chat: &settings::Workshop,
    wizard: bool,
    obeya: bool,
    say: &mut impl FnMut(&str),
) -> Result<Vec<(String, String)>, Stop> {
    let mut problems: Vec<String> = settings::envfile::parse(tokens)
        .keys()
        .filter_map(|name| settings::chat_era_secret(name))
        .collect();
    let mut out = Vec::new();
    let missing = |name: &str| format!("{name} is not in industry's secrets");
    // The app's key is the industry's: its own name first, else the
    // workshop's (or the foreman's) old one. The container gets it under the
    // name the host has it by, and the workshop reads either.
    let mut key_name = settings::GITHUB_APP_KEY;
    let key = match value_of(tokens, settings::GITHUB_APP_KEY) {
        Some(k) => Ok(Some(k)),
        None => {
            key_name = settings::WORKSHOP_APP_KEY;
            renamed(tokens, settings::WORKSHOP_APP_KEY, say)
        }
    };
    match key {
        Err(e) => problems.push(e),
        Ok(None) => problems.push(missing(settings::GITHUB_APP_KEY)),
        Ok(Some(b64)) => match github_app::pem_of_base64(&b64).and_then(|pem| {
            github_app::jwt(app_id, &pem, u64::try_from(web_kit::now()).unwrap_or(0)).map(|_| pem)
        }) {
            Ok(pem) => out.push((key_name.to_owned(), pem)),
            Err(_) => problems.push(format!(
                "{key_name}: not the base64 of the App's .pem file (base64 -w0 key.pem)"
            )),
        },
    }
    let gateway = settings::gateway_key_env(settings::MILLWRIGHT);
    match value_of(tokens, &gateway) {
        None => problems.push(missing(&gateway)),
        Some(k) if k.len() < settings::GATEWAY_KEY_MIN || !word(&k) => problems.push(format!(
            "{gateway}: a gateway key is at least {} characters with no spaces",
            settings::GATEWAY_KEY_MIN
        )),
        Some(k) => out.push((gateway, k)),
    }
    // Nothing of the workshop is served without a GitHub sign-in, which needs
    // the App's client id and secret and the url GitHub sends people back to.
    // Under the industry's own names; the workshop's old ones stand in only
    // where the host has no new one.
    for (new, old) in [
        (settings::GITHUB_CLIENT_ID, settings::WORKSHOP_CLIENT_ID),
        (
            settings::GITHUB_CLIENT_SECRET,
            settings::WORKSHOP_CLIENT_SECRET,
        ),
    ] {
        let (name, got) = match value_of(tokens, new) {
            Some(v) => (new, Ok(Some(v))),
            None => (old, renamed(tokens, old, say)),
        };
        match got {
            Err(e) => problems.push(e),
            Ok(None) => problems.push(missing(new)),
            Ok(Some(v)) if !word(&v) => problems.push(format!("{name}: not one word")),
            Ok(Some(v)) => out.push((name.to_owned(), v)),
        }
    }
    if chat.url.is_none() {
        problems.push(
            "industry.toml: [workshop] url is needed for the sign-in: GitHub sends people back to <url>/auth/callback"
                .to_owned(),
        );
    }
    for f in &chat.factories {
        let name = settings::mcp_key_env(f);
        match value_of(tokens, &name) {
            None => problems.push(missing(&name)),
            Some(k) if !word(&k) => problems.push(format!("{name}: not one word")),
            Some(k) => out.push((name, k)),
        }
    }
    // With [wizard], the workshop takes the wizard's calls with this key, and
    // refuses to start without it; `wizard create` gives the wizard the same.
    if wizard {
        let name = settings::WIZARD_KEY;
        match value_of(tokens, name) {
            None => problems.push(missing(name)),
            Some(k) if k.len() < crate::wizard::KEY_MIN || !word(&k) => problems.push(format!(
                "{name}: the wizard's key is at least {} characters with no spaces",
                crate::wizard::KEY_MIN
            )),
            Some(k) => out.push((name.to_owned(), k)),
        }
    }
    // With [obeya], the same for Obeya's key.
    if obeya {
        let name = settings::OBEYA_KEY;
        match value_of(tokens, name) {
            None => problems.push(missing(name)),
            Some(k) if k.len() < crate::wizard::KEY_MIN || !word(&k) => problems.push(format!(
                "{name}: Obeya's key is at least {} characters with no spaces",
                crate::wizard::KEY_MIN
            )),
            Some(k) => out.push((name.to_owned(), k)),
        }
    }
    // A sender's key goes to the workshop alone, which refuses to start without
    // it (spec 2026-11-01-chat-messages.md, "Senders").
    for sender in chat.senders.keys() {
        let name = settings::sender_key_env(sender);
        match renamed(tokens, &name, say) {
            Err(e) => problems.push(e),
            Ok(None) => problems.push(missing(&name)),
            Ok(Some(k)) if !word(&k) => problems.push(format!("{name}: not one word")),
            Ok(Some(k)) => out.push((name, k)),
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(Stop::Settings(problems.join("\n")))
    }
}

/// The files the container gets: the secrets, the gate's SSH settings,
/// pi's models, each factory's local settings for the skill, and the units.
fn puts(
    secrets: Vec<(String, String)>,
    bridge: Ipv4Addr,
    host_key: &str,
    models: String,
    settings_dir: &str,
    gateway_url: &str,
    factories: &[String],
) -> Vec<Put> {
    let gateway_key = settings::gateway_key_env(settings::MILLWRIGHT);
    let mut out: Vec<Put> = secrets
        .into_iter()
        .map(|(name, value)| {
            let (path, owner) = if name == gateway_key {
                (RELAY_KEY.to_owned(), RELAY_USER)
            } else {
                (format!("{SECRETS}/{name}"), USER)
            };
            Put {
                path,
                owner,
                mode: "0600",
                text: format!("{}\n", value.trim_end()),
            }
        })
        .collect();
    out.push(Put {
        path: format!("{HOME}/.ssh/config"),
        owner: USER,
        mode: "0600",
        text: format!(
            "# Written by industry workshop create: the gate, the one command workshop\n\
             # may run on the host, as industry.\n\
             Host gate\n    HostName {bridge}\n    User {GATE_USER}\n    \
             IdentityFile {SECRETS}/{GATE_KEY}\n    IdentitiesOnly yes\n    BatchMode yes\n    \
             StrictHostKeyChecking yes\n    UserKnownHostsFile {HOME}/.ssh/known_hosts\n"
        ),
    });
    out.push(Put {
        path: format!("{HOME}/.ssh/known_hosts"),
        owner: USER,
        mode: "0644",
        text: format!("{bridge} {host_key}\n"),
    });
    // Every provider is at the relay, and no key is in this file.
    out.push(Put {
        path: format!("{HOME}/.pi/agent/models.json"),
        owner: USER,
        mode: "0600",
        text: models,
    });
    for f in factories {
        out.push(Put {
            path: format!("{HOME}/.config/millwright/{f}.env"),
            owner: USER,
            mode: "0600",
            text: format!(
                "# Written by industry workshop create. Read after millwright.env, so a\n\
                 # value here wins.\n\
                 MW_SETTINGS_DIR={settings_dir}/factories/{f}\nMW_REACH=mcp\nMW_GRANT=millwright\nMW_GATE=gate\n\
                 MW_MCP_KEY_FILE={SECRETS}/{key}\n",
                // Each factory names its own key, so a read of it from a
                // session the chat started for another factory, or from the
                // sweep, which clears what the chat exported, has one.
                key = settings::mcp_key_env(f),
            ),
        });
    }
    // industry-patrol reads its settings from here: the clone, or the
    // folder of it the settings are in.
    out.push(Put {
        path: patrol::SETTINGS_FILE.to_owned(),
        owner: USER,
        mode: "0644",
        text: format!("{settings_dir}\n"),
    });
    for (name, text) in workshop_units(settings_dir, gateway_url) {
        out.push(Put {
            path: format!("/etc/systemd/system/{name}"),
            owner: "root",
            mode: "0644",
            text,
        });
    }
    out
}

pub(crate) fn asked<R: Runner>(r: &R, program: &str, args: &[String]) -> Option<String> {
    r.ask(program, args)
        .ok()
        .filter(|o| o.ok())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

/// The digest the container has applied: `None` when it has applied
/// nothing yet. A read that fails for any other reason stops the verb,
/// since taking it as "nothing applied" would push every file again to a
/// container that may well be live.
/// The skills from other repositories the container's own record names.
/// A container that does not answer has none to clear: the worst left is a
/// skill a repository dropped, never a skill lost.
fn repo_skills_before<R: Runner>(r: &R) -> Vec<String> {
    let at = format!("{}/{}", container_skills(), settings::SKILL_REPOS_FILE);
    r.ask("incus", &exec(&["cat", &at]))
        .ok()
        .filter(Output::ok)
        .map(|o| settings::installed_skill_repos(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
        .into_iter()
        .flat_map(|r| r.skills)
        .collect()
}

fn applied<R: Runner>(r: &R) -> Result<Option<String>, Stop> {
    applied_of(r.ask("incus", &exec(&["cat", APPLIED]))).map_err(|e| {
        Stop::Failed(format!(
            "workshop's container did not answer what it has applied ({APPLIED}): {e}"
        ))
    })
}

/// [`applied`]'s answer from `cat`'s: the digest, no file, or why not.
/// Only `cat`'s own "No such file or directory" is a missing file; `incus
/// exec` also exits non-zero when the container is not running.
fn applied_of(got: std::io::Result<Output>) -> Result<Option<String>, String> {
    let o = got.map_err(|e| e.to_string())?;
    if o.ok() {
        Ok(Some(String::from_utf8_lossy(&o.stdout).trim().to_owned()))
    } else if o.stderr.starts_with("cat:") && o.stderr.ends_with("No such file or directory") {
        Ok(None)
    } else {
        Err(o.failure())
    }
}

/// A path that can stand in the gate's command: absolute, with nothing that
/// ends sshd's `command="..."` or that sudoers reads as its own syntax.
fn plain_path(p: &Path) -> Result<String, Stop> {
    let s = p.display().to_string();
    let special = |c: char| c.is_whitespace() || "\"'\\,:=*?[]#!".contains(c);
    if p.is_absolute() && !s.contains(special) {
        Ok(s)
    } else {
        Err(Stop::Failed(format!(
            "{s}: the gate's command needs an absolute path with no space, quote or \
             sudoers character"
        )))
    }
}

/// The gate as the forced command runs it, as industry.
pub fn gate_command(industry: &Path, repo: &Path, state: &Path) -> Result<String, Stop> {
    Ok(format!(
        "{} millwright-gate --repo {} --state {}",
        plain_path(industry)?,
        plain_path(repo)?,
        plain_path(state)?
    ))
}

/// sshd runs the gate's forced command through the gate user's login shell,
/// so with nologin every `ssh gate` fails. It has a shell, so it must be in
/// no group but its own: incus-admin, say, is root on the host.
fn gate_user<R: Runner>(r: &R) -> Result<(), Stop> {
    let line = asked(r, "getent", &strings(&["passwd", GATE_USER])).unwrap_or_default();
    let shell = line
        .lines()
        .next()
        .and_then(|l| l.split(':').nth(6))
        .unwrap_or("");
    let none = shell.is_empty()
        || !shell.starts_with('/')
        || shell.ends_with("/nologin")
        || shell.ends_with("/false");
    if none {
        return Err(Stop::Settings(format!(
            "the {GATE_USER} user's shell is {shell:?}, and sshd runs the gate's command \
             through it; run sudo industry init, which makes it with {}",
            crate::host::layout::GATE_SHELL
        )));
    }
    let groups = asked(r, "id", &strings(&["-nG", GATE_USER])).unwrap_or_default();
    if groups.split_whitespace().collect::<Vec<_>>() != [GATE_USER] {
        return Err(Stop::Settings(format!(
            "the {GATE_USER} user is in the groups {groups:?}; it has a shell, so it must be \
             in its own group only, as init makes it"
        )));
    }
    Ok(())
}

/// A file as it is, empty when it is not there. One that is there and
/// cannot be read stops the run: it is not replaced unseen.
fn read_or_empty(p: &Path) -> Result<String, Stop> {
    match std::fs::read_to_string(p) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(Stop::Failed(format!("{}: {e}", p.display()))),
    }
}

/// Make the workshop's container or bring it up to date. `repo` is the
/// settings directory, `secrets` industry's secrets (the shared layer with
/// millwright's over it), `skills` the skills to install.
pub fn create<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    repo: &Path,
    secrets: &Path,
    skills: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let chat = s
        .workshop
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [workshop]".to_owned()))?;
    let g = s
        .gateway
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [gateway]".to_owned()))?;
    let (bridge, _) = settings_phase::bridge(s).map_err(Stop::Settings)?;
    let settings::Backend::Incus { image, .. } = &s.backend;
    let tokens = create::tokens(secrets, repo, settings::MILLWRIGHT).map_err(Stop::Settings)?;
    let app_id = settings::app_id(s, &tokens).map_err(Stop::Settings)?;
    let mut secret_files = workshop_secrets(
        &tokens,
        app_id,
        chat,
        s.wizard.is_some(),
        s.obeya.is_some(),
        say,
    )?;
    // Without [github] the workshop finds the ID as every command does: from
    // the old secret, handed to it beside the key.
    if s.github.is_none() {
        secret_files.push((settings::GITHUB_APP_ID.to_owned(), app_id.to_string()));
    }
    gate_user(r)?;
    let tools = toolchain::vendored().map_err(Stop::Failed)?;
    let arch = std::env::consts::ARCH;
    let pinned_for = |what: &str| {
        Stop::Failed(format!(
            "the factory pins {what} for x86_64 only, not {arch}; the workshop's container needs it"
        ))
    };
    let (node_url, node_sha) = tools.node_tarball(arch).ok_or_else(|| pinned_for("node"))?;
    let (bun_url, bun_sha) = tools.bun_zip(arch).ok_or_else(|| pinned_for("bun"))?;
    let pem = secret_files
        .iter()
        .find(|(n, _)| n == settings::GITHUB_APP_KEY || n == settings::WORKSHOP_APP_KEY)
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let models = create::relay_models(&g.models, &format!("http://{RELAY_LISTEN}"), &chat.pool)
        .map_err(Stop::Settings)?;

    let bin = l.bin();
    for p in PROGRAMS {
        if !bin.join(p).is_file() {
            return Err(Stop::Failed(format!(
                "{}: missing; the workshop's container runs it. {SHIPPED}",
                bin.join(p).display()
            )));
        }
    }
    for k in skill_names() {
        if !skills.join(k).join("SKILL.md").is_file() {
            return Err(Stop::Failed(format!(
                "{}: no SKILL.md; the workshop's container installs that skill. {SHIPPED}",
                skills.join(k).display()
            )));
        }
    }
    for k in repo_skill_names(skills) {
        if !skills.join(&k).join("SKILL.md").is_file() {
            return Err(Stop::Failed(format!(
                "{}: no SKILL.md, though {} names it a skill from another repository; \
                 sudo industry upgrade puts the skills repositories in place again",
                skills.join(&k).display(),
                skills.join(settings::SKILL_REPOS_FILE).display()
            )));
        }
    }
    let host_key_file = l.host_key();
    let host_key = std::fs::read_to_string(&host_key_file)
        .ok()
        .and_then(|t| ed25519(&t))
        .ok_or_else(|| {
            Stop::Failed(format!(
                "{}: not the host's ed25519 key, which the container pins",
                host_key_file.display()
            ))
        })?;
    let repo_s = repo.display().to_string();
    // The checkout is industry's and this runs as root, which git refuses
    // without safe.directory. These only read.
    let remote = asked(
        r,
        "git",
        &strings(&[
            "-C",
            &repo_s,
            "-c",
            "safe.directory=*",
            "remote",
            "get-url",
            "origin",
        ]),
    )
    .ok_or_else(|| Stop::Settings(format!("{repo_s}: not a git checkout with an origin")))?;
    let settings_url = github_https(&remote).ok_or_else(|| {
        Stop::Settings(format!(
            "{repo_s}: origin {remote:?} is not a GitHub repository, which the workshop's App can read"
        ))
    })?;
    let prefix = asked(
        r,
        "git",
        &strings(&[
            "-C",
            &repo_s,
            "-c",
            "safe.directory=*",
            "rev-parse",
            "--show-prefix",
        ]),
    )
    .ok_or_else(|| Stop::Settings(format!("{repo_s}: not a git checkout")))?;
    let prefix = prefix.trim_end_matches('/');
    if prefix.split('/').any(|p| p == ".." || p == ".") || prefix.contains([' ', '\n']) {
        return Err(Stop::Settings(format!(
            "{repo_s}: the settings directory {prefix:?} cannot be named in the container"
        )));
    }
    let settings_dir = if prefix.is_empty() {
        CLONE.to_owned()
    } else {
        format!("{CLONE}/{prefix}")
    };
    let gate_keys_at = l.gate_home().join(".ssh/authorized_keys");
    let industry_keys_at = l.home().join(".ssh/authorized_keys");
    let sudoers_at = l.sudoers_gate();
    let gate_keys_now = read_or_empty(&gate_keys_at)?;
    let industry_keys_now = read_or_empty(&industry_keys_at)?;
    if industry_keys_now.lines().any(is_chat_era_gate_line) {
        return Err(Stop::Failed(format!(
            "{} holds the chat era's gate key ({CHAT_ERA_GATE_COMMENT}); {}",
            industry_keys_at.display(),
            settings::CHAT_ERA_UPGRADE
        )));
    }
    let sudoers_now = read_or_empty(&sudoers_at)?;
    let gate_command = gate_command(&bin.join("industry"), repo, &l.state("loop"))?;
    let c = WorkshopMachine {
        image,
        tools: &tools,
        node: (&node_url, &node_sha),
        bun: (&bun_url, &bun_sha),
        bin: &bin,
        skills,
        settings_url,
        gate_command,
        gate_keys: gate_keys_at,
        industry_keys: industry_keys_at,
        sudoers: sudoers_at,
        puts: puts(
            secret_files,
            bridge,
            &host_key,
            models,
            &settings_dir,
            &g.url,
            &chat.factories,
        ),
        url: chat.url.as_deref(),
        host_label: chat.host_label.as_deref(),
        start_settings: start_settings(
            repo,
            s.factories
                .iter()
                .map(|(name, f)| (name.as_str(), f.dir.as_path())),
        )
        .map_err(Stop::Settings)?,
    };
    let digest = digest(&c).map_err(Stop::Failed)?;

    if container_here(r).map_err(Stop::Failed)? == Some(OLD_CONTAINER) {
        run_steps(r, &rename_steps(), say).map_err(Stop::Failed)?;
    }
    // On every run, not only the one that renamed: a run that stopped after
    // the rename leaves Caddy on the old name, and a re-run finds no rename
    // to do.
    names_again(r, l, s, say)?;
    run_steps(r, &container_steps(&c), say).map_err(Stop::Failed)?;
    let refs = if tools.rukas_needs_tags() {
        asked(r, "incus", &rukas_tags(&tools)).ok_or_else(|| {
            Stop::Failed(format!(
                "{}: no answer to git ls-remote --tags",
                tools.rukas_repo
            ))
        })?
    } else {
        String::new()
    };
    let (commit, what) = tools.rukas_target(&refs).ok_or_else(|| {
        Stop::Failed(format!(
            "{}: no commit for {:?}, which the factory follows",
            tools.rukas_repo, tools.rukas_follow
        ))
    })?;
    say(&format!("pi-rukas: {what} ({commit})"));
    run_steps(r, &rukas_release_steps(&commit), say).map_err(Stop::Failed)?;
    let package = asked(
        r,
        "incus",
        &exec(&["cat", &format!("{PI_RUKAS}/extension/package.json")]),
    )
    .ok_or_else(|| Stop::Failed("pi-rukas's extension/package.json: not there".to_owned()))?;
    bun_engine_met(&package, &tools.bun, &what).map_err(Stop::Failed)?;
    run_steps(r, &rukas_steps(), say).map_err(Stop::Failed)?;
    let cloned = r
        .ask("incus", &exec(&["test", "-d", &format!("{CLONE}/.git")]))
        .is_ok_and(|o| o.ok());
    if cloned {
        say("the settings clone: already there");
    } else {
        let app = github_app::App { id: app_id, pem };
        let settings_repo = c
            .settings_url
            .strip_prefix("https://github.com/")
            .and_then(|p| p.strip_suffix(".git"))
            .unwrap_or_default();
        let name = settings_repo
            .split_once('/')
            .map(|(_, n)| n)
            .unwrap_or_default();
        let scope = github_app::Scope::read(&[name.to_owned()]);
        let token =
            crate::github::mint(r, &app, settings_repo, Some(&scope)).map_err(Stop::Failed)?;
        run_steps(r, &clone_steps(&c, &token), say).map_err(Stop::Failed)?;
    }
    let public = asked(
        r,
        "incus",
        &exec(&["cat", &format!("{SECRETS}/{GATE_KEY}.pub")]),
    )
    .and_then(|t| ed25519(&t))
    .ok_or_else(|| {
        Stop::Failed("the gate's public key in the container is not an ed25519 key".to_owned())
    })?;
    let found = Found {
        gate_public: public,
        gate_keys: gate_keys_now,
        industry_keys: industry_keys_now,
        sudoers: sudoers_now,
        applied: applied(r)?,
        digest,
        repo_skills: repo_skills_before(r),
    };
    match found.applied.as_deref() {
        Some(d) if d == found.digest => {
            say("workshop's files, programs and skills: already applied");
        }
        Some(_) => say("workshop's files, programs and skills: changed, applying them again"),
        None => say("workshop's files, programs and skills: none applied yet, applying them"),
    }
    run_steps(r, &workshop_steps(&c, &found), say).map_err(Stop::Failed)?;
    Ok(())
}

/// Caddy's names written again, so they reach the container by its new name.
/// They change only after a rename, and Caddy restarts only when they do.
/// Only on a host init set up with names: elsewhere there is no Caddy of
/// industry's to change.
pub(crate) fn names_again<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let Some(domain) = crate::host::answers::load(l)
        .ok()
        .flatten()
        .and_then(|a| a.names)
    else {
        return Ok(());
    };
    let bridge = settings_phase::bridge(s).map_err(Stop::Settings)?;
    let sites = crate::host::names::Sites::of(s, bridge.0);
    crate::host::names::apply(r, l, &domain, bridge, &sites, say)
        .map(|_| ())
        .map_err(Stop::Failed)
}
