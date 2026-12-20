//! `industry workshop create` (spec `2026-10-29-millwright-chat.md`, "The
//! container"): the Incus system container `workshop`, beside the
//! factories, that runs `industry-workshop`.
//!
//! Like `factory create` it works the steps out first and runs them in
//! order, each skipped when what it makes is there. It runs in three parts,
//! because two of them need what the one before made:
//!
//! 1. [`container_steps`]: the container, its user and directories, its
//!    tools, node, bun, pi and the pi-rukas clone at the versions the factory pins ([`crate::toolchain`]),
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
//!    command forced, then the files, programs, skills and units. Those are written as one: when the container says it
//!    has applied exactly them (a digest), they are left alone and the workshop
//!    is not restarted. The digest covers the settings the workshop reads from
//!    the clone when it starts too ([`settings::workshop_files`]), so a
//!    change to them restarts it, after the clone is pulled.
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

use crate::machine::{self, Built, dir_in, in_root, root, step, unless};
use crate::toolchain::{self, Toolchain};
use argv_owners::{git_argv, systemd_argv, systemd_argv_no_unit};
use provision::create::{self, ISOLATED, Runner, Step, run_steps};
use provision::layout::{GATE_USER, Layout, USER as HOST_USER};
use provision::{
    Got, Image, Kind, MachineSpec, MachineState, Run, STEP_BOUND, Service, Size, Target,
};

/// The container, and the user that runs the workshop in it. The user keeps
/// millwright's name: the sessions it runs are millwright's.
pub const CONTAINER: &str = settings::WORKSHOP_CONTAINER;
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
/// The view copies of the annexes (#2528), one folder per annex named
/// for it: the annex's vouched set, the tag it was vouched at among it,
/// and the `plugin/` files of its checked package, which the workshop serves on the
/// annex's view site. Beside each copy, not in it, is its set,
/// `<annex>.set.json` ([`ANNEX_VIEW_SET`]): the digests every serve
/// checks the copy against. The folder is root's, mode 0755, and not
/// under [`STATE`], which is the workshop's user's: that user, who runs
/// the sessions, can neither write in it nor rename a copy or a set
/// aside. The copy and its set are root's and read only. The workshop's
/// own reader names the same folder (`workshop::web::annex_view::FOLDER`),
/// and a test holds the two names alike. Named here alone in this crate.
pub const ANNEX_VIEWS: &str = "/var/lib/industry-annex-views";

/// The name of an annex's set beside its view copy in [`ANNEX_VIEWS`],
/// after the annex's name (`workshop::web::annex_view::SET_BESIDE`, which
/// a test holds alike). Named here alone in this crate: the swap is given
/// the set's whole name, never a spelling of its own.
pub const ANNEX_VIEW_SET: &str = ".set.json";
/// The secrets, as files of mode 600 named by their variables.
pub const SECRETS: &str = "/var/lib/industry-workshop/secrets";
/// The App's sign-in: its key, client id and client secret, as files of
/// mode 600 owned by root under [`KEYS`], a folder of mode 700 owned by
/// root. `industry-workshop serve` starts as root, reads these three, and
/// becomes [`USER`] before anything else runs. Every other secret is the
/// user's own file in [`SECRETS`].
pub const KEYS: &str = "/var/lib/industry-workshop-keys";
/// The three files of [`KEYS`], each with what a step calls it.
const SIGN_IN: [(&str, &str); 3] = [
    ("key", settings::GITHUB_APP_KEY),
    ("client id", settings::GITHUB_CLIENT_ID),
    ("client secret", settings::GITHUB_CLIENT_SECRET),
];
/// pi's gh configuration, which serve keeps the app's agent-scoped token in.
pub const GH: &str = "/var/lib/industry-workshop/gh";
/// The settings pull's own gh configuration, with a token that only reads
/// the settings repository: `industry-workshop-pull.service` names it, the
/// first clone writes it and serve keeps it fresh.
pub const PULL_GH: &str = "/var/lib/industry-workshop/pull-gh";
/// The millwright sessions' scratch, one directory per factory, each its
/// pi's `TMPDIR`. On disk: the container's `/tmp` is memory.
pub const SCRATCH: &str = "/var/lib/industry-workshop/tmp";
/// The digest of what the last run wrote, last of all: root's, in a folder
/// of root's.
const APPLIED: &str = "/var/lib/industry-workshop.applied";
/// Where a release up to 2.1.3, and an alpha of 2.2, keeps its own digest, in
/// the folder of the workshop's user. Each ends its run with that write, and
/// from 2.1.0 on takes the file away before its first file. So the last run
/// leaves [`MOVED`] there, as that user, and [`APPLIED`] counts only while it
/// stands.
const APPLIED_BEFORE: &str = "/var/lib/industry-workshop/applied";
/// The word at [`APPLIED_BEFORE`]. It is no digest, so a release that looks
/// there for its own finds none and writes everything.
const MOVED: &str = "moved";
/// Says `yes` where the file `$1` is the one line `$2` and `no` where it is
/// not, and nothing of the file itself.
const IS_LINE_SH: &str = "if [ -f \"$1\" ] && echo \"$2\" | cmp -s - \"$1\"; \
    then echo yes; else echo no; fi";
/// The skills from other repositories, root's and read only, in a folder of
/// root's. The user's own skills folder names each one's place here.
const REPO_SKILLS: &str = "/var/lib/industry-workshop-skills";
/// The gate's private key, as serve reads it.
pub const GATE_KEY: &str = "INDUSTRY_WORKSHOP_GATE_KEY";
/// The user of the relay, which alone holds the gateway key.
pub const RELAY_USER: &str = "workshop-relay";
/// The relay's own directory, which the workshop's user cannot enter.
pub const RELAY_HOME: &str = "/var/lib/industry-workshop-relay";
/// The gateway key, as the relay reads it.
pub const RELAY_KEY: &str = "/var/lib/industry-workshop-relay/gateway-key";

/// Where the relay listens in the container.
pub const RELAY_LISTEN: &str = "127.0.0.1:47810";
/// The comment that marks the gate's line in `authorized_keys`.
const GATE_COMMENT: &str = "industry-workshop-gate";

/// pi, as npm names it. Its version, and node's, bun's and pi-rukas's, are
/// the factory's ([`crate::toolchain`]).
pub const PI_PACKAGE: &str = "@earendil-works/pi-coding-agent";
const PI_RUKAS: &str = "/home/millwright/pi-rukas";
/// Written in the pi-rukas clone once its installer has run at a commit.
const PI_RUKAS_INSTALLED: &str = "/home/millwright/pi-rukas/.industry-installed";

/// The skills installed in the container, from the list the release packs
/// too, so the two cannot differ.
pub fn skill_names() -> impl Iterator<Item = &'static str> {
    include_str!("../../industry/src/workshop-skills")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

/// The skills from other repositories on the host, beside the release's,
/// from `installed`, the repositories `industry upgrade` recorded: installed
/// in the container beside [`skill_names`], and read only to industry (spec
/// `2026-11-05-skills-repos.md`): nothing in the container writes them back.
/// The caller reads the host's record, so this crate reads none of its own.
pub fn repo_skill_names(installed: &[settings::InstalledSkillRepo]) -> Vec<String> {
    installed
        .iter()
        .flat_map(|r| r.skills.iter().cloned())
        .filter(|s| !skill_names().any(|n| n == s))
        .collect()
}

/// The skills on the host: the directory that holds them, one each, and the
/// repositories other than the release's that put some there, as the host's
/// record names them.
#[derive(Clone, Copy)]
pub struct Skills<'a> {
    pub dir: &'a Path,
    pub installed: &'a [settings::InstalledSkillRepo],
}

/// Where the container keeps pi's skills.
fn container_skills() -> String {
    format!("{HOME}/.pi/agent/skills")
}
/// The programs pushed in from the host.
pub const PROGRAMS: [&str; 3] = ["industry-workshop", "industry-mcp", "industry-millwright"];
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

/// The workshop's container on the machine port. With port isolation the
/// workshop reaches the host and the outside, never a factory's machine
/// directly: it reads a factory only through its MCP name on the host.
const ON: Service = Service::Workshop;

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
    /// The skills from other repositories among them, from
    /// [`repo_skill_names`].
    pub repo_skills: Vec<String>,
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
    /// The settings the workshop reads from the clone when it starts, from
    /// [`settings::workshop_files`] for every factory, since the workshop
    /// lists them all. The workshop reads them once, so they go into the
    /// [`digest`], and a change to any of them restarts it. Whole files, not
    /// the parts read: a part left out would be missed again, and a restart a
    /// change did not need costs a moment, the sessions resuming from the
    /// state.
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

/// `cmd` in the workshop's container as root, a step of [`STEP_BOUND`].
fn exec(what: &str, cmd: &[&str]) -> Built<Step> {
    in_root(what, ON, cmd)
}

/// `cmd` in the container as its user, in `cwd`, with `env`, asked as a
/// question is. runuser is no login, so the home is named here.
fn as_user(cwd: &str, env: &[(&str, &str)], cmd: &[&str]) -> Built<Run> {
    let mut all = vec![("HOME", HOME), ("USER", USER)];
    all.extend_from_slice(env);
    machine::as_user(USER, cwd, &all, cmd)
}

/// `cmd` as the container's user in `cwd`, a step of [`STEP_BOUND`].
fn user_step(what: &str, cwd: &str, env: &[(&str, &str)], cmd: &[&str]) -> Built<Step> {
    step(what, ON, as_user(cwd, env, cmd)?, STEP_BOUND)
}

/// A directory in one of the user's, made by the user.
fn dir(path: &str, mode: &str) -> Built<Step> {
    Ok(unless(
        user_step(
            &format!("make {path}"),
            HOME,
            &[],
            &["install", "-d", "-m", mode, "--", path],
        )?,
        ON,
        root(&["test", "-d", path])?,
    ))
}

/// `paths`, in folders of the user's, taken away by the user.
fn user_rm(what: &str, how: &str, paths: &[&str]) -> Built<Step> {
    user_step(what, HOME, &[], &[&["rm", how, "--"], paths].concat())
}

fn dir_of(owner: &str, path: &str, mode: &str) -> Built<Step> {
    dir_in(ON, owner, path, mode)
}

/// The Incus adapter's script that writes standard input to a file beside
/// it, then renames it over ([`provision::PUT_SH`]). The host's own files go
/// the same way.
pub const PUT_SH: &str = provision::PUT_SH;

/// A root file on the host, written from the step's input by [`PUT_SH`].
fn host_put(name: &str, path: &str, mode: &str) -> Step {
    Step::new(
        name,
        "sh",
        strings(&["-c", PUT_SH, "put", path, "root:root", mode]),
    )
}

fn put(p: &Put) -> Built<Step> {
    machine::put_in(ON, p)
}

/// The container, its user, its directories and tools, pi and pi-rukas,
/// and the gate's key pair.
pub fn container_steps(c: &WorkshopMachine<'_>) -> Built<Vec<Step>> {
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
        "d=\"$(mktemp -d)\" && curl -fsSL --proto =https -o \"$d/node.tar.xz\" {node_url} \
         && echo \"{node_sha}  $d/node.tar.xz\" | sha256sum -c --quiet \
         && tar -xJf \"$d/node.tar.xz\" -C /usr/local --strip-components=1 --no-same-owner \
         --anchored --no-wildcards --exclude={top}/CHANGELOG.md --exclude={top}/README.md \
         --exclude={top}/LICENSE && rm -rf \"$d\" && {node_at}"
    );
    let bun_at = format!("test \"$(bun --version)\" = {}", t.bun);
    let (bun_url, bun_sha) = c.bun;
    let bun_install = format!(
        "d=\"$(mktemp -d)\" && curl -fsSL --proto =https -o \"$d/bun.zip\" {bun_url} \
         && echo \"{bun_sha}  $d/bun.zip\" | sha256sum -c --quiet \
         && unzip -q -j \"$d/bun.zip\" '*/bun' -d \"$d\" \
         && install -m 0755 \"$d/bun\" /usr/local/bin/bun && rm -rf \"$d\" && {bun_at}"
    );
    // No Docker runs here, so pi-rukas has no sandbox image and nothing in
    // the container can start one: no nesting.
    let spec = MachineSpec {
        image: Image::new(c.image).map_err(|e| e.to_string())?,
        size: Size::new(2, 4 * 1024).map_err(|e| e.to_string())?,
        apparmor: None,
        nic: ISOLATED,
        kind: Kind::Service,
    };
    let mut steps = machine::isolated_steps(ON, spec)?;
    steps.extend([
        unless(
            exec(
                "make the workshop's user",
                &["useradd", "--create-home", "--shell", "/bin/bash", USER],
            )?,
            ON,
            root(&["id", "-u", USER])?,
        ),
        dir_of(USER, STATE, "0750")?,
        dir(SECRETS, "0700")?,
        dir(GH, "0700")?,
        dir(PULL_GH, "0700")?,
        dir(SCRATCH, "0700")?,
        dir_of("root", KEYS, "0700")?,
        unless(
            exec(
                "make the relay's user",
                &[
                    "useradd",
                    "--system",
                    "--user-group",
                    "--no-create-home",
                    "--shell",
                    "/usr/sbin/nologin",
                    RELAY_USER,
                ],
            )?,
            ON,
            root(&["id", "-u", RELAY_USER])?,
        ),
        dir_of(RELAY_USER, RELAY_HOME, "0700")?,
    ]);
    for d in [".ssh", ".config", ".config/millwright", ".pi", ".pi/agent"] {
        steps.push(dir(&format!("{HOME}/{d}"), "0700")?);
    }
    steps.push(dir(&format!("{HOME}/.pi/agent/skills"), "0755")?);
    let tools = root(&["sh", "-c", TOOLS])?;
    steps.extend([
        unless(machine::apt_update(ON)?, ON, tools.clone()),
        unless(
            machine::apt_install("install the tools", ON, &PACKAGES)?,
            ON,
            tools,
        ),
        unless(
            exec(
                &format!("install node {}", t.node),
                &["sh", "-c", &node_install],
            )?,
            ON,
            root(&["sh", "-c", &node_at])?,
        ),
        unless(
            exec(
                &format!("install bun {}", t.bun),
                &["sh", "-c", &bun_install],
            )?,
            ON,
            root(&["sh", "-c", &bun_at])?,
        ),
        // --ignore-scripts as pi's own instructions have it: pi needs no
        // lifecycle script, and none of its dependencies runs one here.
        unless(
            exec(
                &format!("install pi {}", t.pi),
                &[
                    "npm",
                    "install",
                    "-g",
                    "--ignore-scripts",
                    &format!("{PI_PACKAGE}@{}", t.pi),
                ],
            )?,
            ON,
            root(&["sh", "-c", &pi_at])?,
        ),
        unless(
            user_step(
                "clone pi-rukas",
                HOME,
                &[],
                &git_argv(&["clone", "--quiet", &t.rukas_repo, PI_RUKAS]),
            )?,
            ON,
            root(&["test", "-d", &format!("{PI_RUKAS}/.git")])?,
        ),
    ]);
    Ok(steps)
}

/// The `git ls-remote --tags` of pi-rukas, as the container's user, which
/// [`Toolchain::rukas_target`] reads.
pub fn rukas_tags(t: &Toolchain) -> Built<Run> {
    as_user(
        HOME,
        &[],
        &git_argv(&["ls-remote", "--tags", &t.rukas_repo]),
    )
}

/// The pi-rukas clone moved to `commit`, the one the factory follows. A
/// clone already at it is left alone; a re-pointed tag or a newer release
/// is fetched and checked out.
pub fn rukas_release_steps(commit: &str) -> Built<Vec<Step>> {
    let rukas_at = format!("test \"$(git -C {PI_RUKAS} rev-parse HEAD)\" = {commit}");
    let at = as_user(HOME, &[], &["sh", "-c", &rukas_at])?;
    Ok(vec![
        unless(
            user_step(
                "fetch pi-rukas",
                HOME,
                &[],
                &git_argv(&[
                    "-C", PI_RUKAS, "fetch", "--quiet", "--tags", "--force", "origin",
                ]),
            )?,
            ON,
            at.clone(),
        ),
        unless(
            user_step(
                "move pi-rukas to the commit the factory follows",
                HOME,
                &[],
                &git_argv(&["-C", PI_RUKAS, "checkout", "-q", "--detach", commit]),
            )?,
            ON,
            at,
        ),
    ])
}

/// The toolchain of the text of a factory's versions.env. A value industry
/// cannot read is a bad setting, which stops the verb with 78.
pub fn toolchain_of(versions: &str) -> Result<Toolchain, Stop> {
    toolchain::parse(versions)
        .map_err(|e| Stop::Settings(format!("vendor/tehas/host/versions.env: {e}")))
}

/// pi-rukas in the container, once its clone is there: moved to the commit
/// the factory follows, its engines checked against the pinned bun, then
/// installed. A line asks upstream for its tags; a pinned commit asks
/// nothing, and a commit the fetch does not bring stops at the checkout.
pub fn rukas<R: Runner>(r: &R, tools: &Toolchain, say: &mut impl FnMut(&str)) -> Result<(), Stop> {
    let refs = if tools.rukas_needs_tags() {
        let tags = rukas_tags(tools).map_err(Stop::Failed)?;
        machine::asked(r, ON, &tags).ok_or_else(|| {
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
    let moved = rukas_release_steps(&commit).map_err(Stop::Failed)?;
    run_steps(r, &moved, say).map_err(Stop::Failed)?;
    let package = machine::read(r, ON, &format!("{PI_RUKAS}/extension/package.json"))
        .ok()
        .flatten()
        .ok_or_else(|| Stop::Failed("pi-rukas's extension/package.json: not there".to_owned()))?;
    bun_engine_met(&package, &tools.bun, &format!("{what} ({commit})")).map_err(Stop::Failed)?;
    run_steps(r, &rukas_steps().map_err(Stop::Failed)?, say).map_err(Stop::Failed)
}

/// pi-rukas's own install, once [`bun_engine_met`] has read the clone, and
/// the gate's key pair.
pub fn rukas_steps() -> Built<Vec<Step>> {
    let rukas_installed =
        format!("test \"$(cat {PI_RUKAS_INSTALLED})\" = \"$(git -C {PI_RUKAS} rev-parse HEAD)\"");
    let gate_key = format!("{SECRETS}/{GATE_KEY}");
    Ok(vec![
        // Its installer skips the sandbox image where there is no Docker,
        // as here. The mark says which commit was installed, so a moved
        // clone is installed again.
        unless(
            user_step(
                "install pi-rukas",
                PI_RUKAS,
                &[],
                &[
                    "sh",
                    "-c",
                    &format!("./install.sh && git rev-parse HEAD > {PI_RUKAS_INSTALLED}"),
                ],
            )?,
            ON,
            as_user(HOME, &[], &["sh", "-c", &rukas_installed])?,
        ),
        unless(
            user_step(
                "make the gate's key pair",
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
            )?,
            ON,
            root(&["test", "-s", &gate_key])?,
        ),
    ])
}

/// The settings pull's gh files with `token`, the app's token that only
/// reads the settings repository, and the clone of the settings. git asks gh
/// for the token, so it is in no URL and no config. pi's gh directory is not
/// touched: its token covers the factories only.
pub fn clone_steps(c: &WorkshopMachine<'_>, token: &str) -> Built<Vec<Step>> {
    let [config, hosts] = github_client::ports::gh_files(token)?.map(|(name, text)| {
        put(&Put {
            path: format!("{PULL_GH}/{name}"),
            owner: USER,
            mode: "0600",
            text,
        })
    });
    Ok(vec![
        config?,
        hosts?,
        // A push URL that is no repository: the workshop only reads the clone.
        unless(
            user_step(
                "clone the settings",
                HOME,
                &[("GH_CONFIG_DIR", PULL_GH)],
                &git_argv(&[
                    "clone",
                    "--quiet",
                    "--config",
                    "credential.helper=!gh auth git-credential",
                    "--config",
                    "remote.origin.pushurl=read-only",
                    &c.settings_url,
                    CLONE,
                ]),
            )?,
            ON,
            root(&["test", "-d", &format!("{CLONE}/.git")])?,
        ),
    ])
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

/// Whether the workshop's container, [`CONTAINER`], is here yet. The port's
/// strict read answers: a read that cannot answer is an error, never a
/// container that is not there.
pub fn has_container<R: Runner>(r: &R) -> Got<bool> {
    r.machines().exists(&Target::Service(ON))
}

fn is_gate_line(l: &str) -> bool {
    let l = l.trim_end();
    l.ends_with(&format!(" {GATE_COMMENT}"))
}

/// The gate on the host, then, unless the container has applied them
/// already, the files, programs, skills and units, and a restart.
pub fn workshop_steps(c: &WorkshopMachine<'_>, f: &Found) -> Built<Vec<Step>> {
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
                &c.industry_keys.display().to_string(),
            ]),
        ));
    }
    if f.applied.as_deref() == Some(f.digest.as_str()) {
        return Ok(steps);
    }
    let (units, files): (Vec<&Put>, Vec<&Put>) = c
        .puts
        .iter()
        .partition(|p| p.path.starts_with("/etc/systemd/"));
    // Both cleared before the first file and written after the last step, so
    // a run that stops between them is taken as nothing applied by the next
    // one, of this release or of an earlier. An earlier one, from 2.1.0 on,
    // takes what stands at the second place away before its first file: the
    // run of this release after it, whole or cut, finds nothing applied
    // either.
    steps.push(exec(
        "forget what was applied before",
        &["rm", "-f", "--", APPLIED],
    )?);
    steps.push(user_rm(
        "forget what an earlier release applied",
        "-f",
        &[APPLIED_BEFORE],
    )?);
    for p in files {
        steps.push(put(p)?);
    }
    // A run before the relay left the key where pi can read it.
    steps.push(user_rm(
        "take the gateway key out of workshop's secrets",
        "-f",
        &[&format!(
            "{SECRETS}/{}",
            settings::gateway_key_env(settings::MILLWRIGHT)
        )],
    )?);
    // The sign-in stands in root's KEYS folder: a run that writes takes the
    // three files out of the secrets, with the name a put writes first.
    for (what, name) in SIGN_IN {
        steps.push(user_rm(
            &format!("take the App's {what} out of workshop's secrets"),
            "-f",
            &[
                &format!("{SECRETS}/{name}"),
                &format!("{SECRETS}/.{name}.new"),
            ],
        )?);
    }
    steps.push(patrol_left_on_host(c.bin));
    for p in PROGRAMS {
        steps.push(machine::install(ON, c.bin, p)?);
    }
    let skills = container_skills();
    // Those a repository put there before go first, so one it dropped, or
    // a repository the settings dropped, does not stay.
    for s in f
        .repo_skills
        .iter()
        .filter(|s| !skill_names().any(|n| n == *s))
    {
        steps.push(exec(
            &format!("clear the skill {s} of before"),
            &create::clear_cmd(&skills, s),
        )?);
    }
    steps.push(exec(
        "clear the other repositories' skills",
        &["rm", "-rf", "--", REPO_SKILLS],
    )?);
    if !c.repo_skills.is_empty() {
        steps.push(exec(
            "make the folder of the other repositories' skills, root's",
            &[
                "install",
                "-d",
                "-m",
                "0755",
                "-o",
                "root",
                "-g",
                "root",
                REPO_SKILLS,
            ],
        )?);
    }
    let repo_skill = |s: &str| c.repo_skills.iter().any(|r| r == s);
    for s in skill_names()
        .map(str::to_owned)
        .chain(c.repo_skills.clone())
    {
        let s = s.as_str();
        let (push, from) = (format!("push the skill {s}"), c.skills.join(s));
        // Cleared first, so a file a release removed does not stay.
        steps.push(exec(
            &format!("clear the skill {s}"),
            &create::clear_cmd(&skills, s),
        )?);
        if repo_skill(s) {
            // Read only to industry: root's, and no one may write it, so
            // nothing the millwright runs, an evolving skill's writer among
            // them, changes another repository's skill.
            let at = format!("{REPO_SKILLS}/{s}");
            steps.extend([
                machine::push(&push, ON, &from, &format!("{REPO_SKILLS}/"))?,
                exec(
                    &format!("keep the skill {s} root's"),
                    &["chown", "-R", "root:root", &at],
                )?,
                exec(
                    &format!("keep the skill {s} read only"),
                    &["chmod", "-R", "a-w", &at],
                )?,
                user_step(
                    &format!("name the skill {s} among {USER}'s"),
                    HOME,
                    &[],
                    &["ln", "-s", "-T", "--", &at, &format!("{skills}/{s}")],
                )?,
            ]);
        } else {
            steps.push(machine::push_as(
                &push,
                ON,
                USER,
                &from,
                &format!("{skills}/"),
            )?);
        }
    }
    // Cleared first, so a release with none leaves no other release's
    // commit, and a host with no skills repositories leaves no record of any.
    for (file, what) in [
        ("COMMIT", "the skills commit"),
        (settings::SKILL_REPOS_FILE, "the skills repositories"),
    ] {
        let at = format!("{skills}/{file}");
        steps.push(user_rm(&format!("clear {what}"), "-f", &[&at])?);
        if c.skills.join(file).is_file() {
            steps.push(machine::push_as(
                &format!("push {what}"),
                ON,
                USER,
                &c.skills.join(file),
                &format!("{skills}/"),
            )?);
        }
    }
    for p in units {
        steps.push(put(p)?);
    }
    steps.extend([
        exec(
            "systemd: read the units",
            &systemd_argv_no_unit("daemon-reload", &[]),
        )?,
        exec(
            "pull the settings every five minutes",
            &systemd_argv("enable", &["--now"], "industry-workshop-pull.timer"),
        )?,
        // The workshop reads the settings from the clone when it starts, and the
        // timer can be five minutes behind what this run read. A pull that
        // fails is left to the timer: it is no reason to keep the workshop down.
        exec(
            "bring the settings clone up to date",
            &[
                "sh",
                "-c",
                "systemctl start industry-workshop-pull.service || true",
            ],
        )?,
        exec(
            "start the relay at boot",
            &systemd_argv("enable", &[], "industry-workshop-relay.service"),
        )?,
        exec(
            "start the relay with what was written",
            &systemd_argv("restart", &[], "industry-workshop-relay.service"),
        )?,
        exec(
            "start the workshop at boot",
            &systemd_argv("enable", &[], "industry-workshop.service"),
        )?,
        // Restarted, not only started: a new program or secret is read
        // when serve starts. The sessions resume from the state.
        exec(
            "start the workshop with what was written",
            &systemd_argv("restart", &[], "industry-workshop.service"),
        )?,
        patrol_left_in_container()?,
        user_rm(
            "take away the token of 1.x's patrol",
            "-rf",
            &[&format!("{STATE}/patrol-gh")],
        )?,
        put(&Put {
            path: APPLIED.to_owned(),
            owner: "root",
            mode: "0600",
            text: format!("{}\n", f.digest),
        })?,
        // Last, since the digest counts only with it.
        put(&Put {
            path: APPLIED_BEFORE.to_owned(),
            owner: USER,
            mode: "0600",
            text: format!("{MOVED}\n"),
        })?,
    ]);
    Ok(steps)
}

/// The view copy of annex `annex`, kept on the host at `copy` (a folder
/// named for the annex), into the workshop's container by the push the
/// skills it keeps read only take (#2528): into [`ANNEX_VIEWS`], root's
/// and out of the reach of the workshop's user, beside the copy there,
/// made root's and read only to everyone, then swapped in whole with its
/// set beside it, so the workshop never reads a half-written copy. The
/// workshop checks every file against that set on every serve, never
/// against the copy's own, so the copy is never trusted on its own.
pub(crate) fn annex_view_steps(annex: &str, copy: &Path) -> Built<Vec<Step>> {
    let beside = format!("{ANNEX_VIEWS}/.{annex}.new");
    Ok(vec![
        exec(
            "make the folder of the annexes' view copies, root's",
            &[
                "install",
                "-d",
                "-m",
                "0755",
                "-o",
                "root",
                "-g",
                "root",
                ANNEX_VIEWS,
            ],
        )?,
        exec(
            &format!("clear what is beside {annex}'s view copy"),
            &["rm", "-rf", "--", &beside],
        )?,
        exec(
            &format!("make the folder beside {annex}'s view copy"),
            &[
                "install", "-d", "-m", "0755", "-o", "root", "-g", "root", &beside,
            ],
        )?,
        machine::push(
            &format!("push {annex}'s view copy"),
            ON,
            copy,
            &format!("{beside}/"),
        )?,
        exec(
            &format!("keep {annex}'s view copy root's"),
            &["chown", "-R", "root:root", "--", &beside],
        )?,
        exec(
            &format!("keep {annex}'s view copy read only"),
            &["chmod", "-R", "a-w", "--", &beside],
        )?,
        exec(
            &format!("swap in {annex}'s view copy"),
            &[
                "sh",
                "-c",
                ANNEX_VIEW_SWAP,
                "sh",
                ANNEX_VIEWS,
                annex,
                &format!("{annex}{ANNEX_VIEW_SET}"),
            ],
        )?,
    ])
}

/// The directory with `industry.toml` in the workshop's settings clone
/// for the settings checkout `repo`: the clone itself, or the directory
/// in it at the checkout's own place in its repository. Git is asked as
/// the industry user, whose checkout it is (#2357).
pub(crate) fn settings_in_clone<R: Runner>(r: &R, repo: &Path) -> Result<String, Stop> {
    let repo_s = repo.display().to_string();
    let words = provision::host_as_user(
        HOST_USER,
        &strings(&git_argv(&["-C", &repo_s, "rev-parse", "--show-prefix"])),
    );
    let prefix = asked(r, words.program, &words.args)
        .ok_or_else(|| Stop::Settings(format!("{repo_s}: not a git checkout")))?;
    let prefix = prefix.trim_end_matches('/');
    if prefix.split('/').any(|p| p == ".." || p == ".") || prefix.contains([' ', '\n']) {
        return Err(Stop::Settings(format!(
            "{repo_s}: the settings directory {prefix:?} cannot be named in the container"
        )));
    }
    Ok(if prefix.is_empty() {
        CLONE.to_owned()
    } else {
        format!("{CLONE}/{prefix}")
    })
}

/// The tag the workshop's settings clone pins annex `annex` at now, read
/// from the clone's `industry.toml` in the workshop's container, the file
/// the workshop's view site reads at serve time (#2528); None when it pins
/// none. `dir` is [`settings_in_clone`]'s; `settings` is the tree the run
/// read its settings from, whose first file [`settings::workshop_files`]
/// names is the industry file, so its name is the settings' own. Err when
/// the file cannot be read or its pins parsed.
pub(crate) fn clone_pin<R: Runner>(
    r: &R,
    settings: &Path,
    dir: &str,
    annex: &str,
) -> Result<Option<String>, String> {
    let name = settings::workshop_files(settings, std::iter::empty::<(&str, &Path)>())?
        .into_iter()
        .next()
        .map(|(name, _)| name)
        .ok_or("the settings name no industry file")?;
    let file = format!("{dir}/{name}");
    let run = root(&["cat", "--", &file])?;
    let text = machine::asked(r, ON, &run).ok_or_else(|| format!("{file} cannot be read"))?;
    let pins = settings::view::annex::pins(&text)?;
    Ok(pins.get(annex).cloned())
}

/// The workshop's settings clone brought up to date after a view copy is
/// swapped in (#2528): the workshop serves a copy only while its set names
/// the tag the clone's `industry.toml` pins now. The pull brings the clone
/// to its merged default branch, which need not pin the tag the run
/// vouched for, so the apply reads the clone's pin after it
/// ([`clone_pin`]): the copy is served at once, with no restart, only when
/// the clone pins that tag. The pull timer's own unit, so the clone is
/// pulled as it always is.
pub(crate) fn annex_view_pull_steps() -> Built<Vec<Step>> {
    Ok(vec![exec(
        "bring the workshop's settings clone up to date",
        &systemd_argv("start", &[], "industry-workshop-pull.service"),
    )?])
}

/// The swap of a view copy written beside: the old set gone first, so
/// nothing is served meanwhile; the old copy out of the way, the new one
/// in its place by a rename; its set copied beside it, read only, and
/// renamed in last of all; then the old copy gone. `$1` is
/// [`ANNEX_VIEWS`], `$2` the annex and `$3` its set's name, the annex's
/// with [`ANNEX_VIEW_SET`] after it, never a part of the script.
const ANNEX_VIEW_SWAP: &str = "set -e; cd -- \"$1\"; rm -f -- \"$3\" \".$3.new\"; \
     rm -rf -- \".$2.old\"; \
     if [ -e \"$2\" ] || [ -L \"$2\" ]; then mv -T -- \"$2\" \".$2.old\"; fi; \
     mv -T -- \".$2.new/$2\" \"$2\"; cp -- \"$2/vouched.json\" \".$3.new\"; \
     chmod 0444 -- \".$3.new\"; mv -T -- \".$3.new\" \"$3\"; \
     rm -rf -- \".$2.old\" \".$2.new\"";

/// Every path of annex `annex`'s view copy in the workshop's container,
/// its set first, then the copy and what a broken run left beside them
/// (#2528).
pub(crate) fn annex_view_paths(annex: &str) -> [String; 5] {
    [
        format!("{ANNEX_VIEWS}/{annex}{ANNEX_VIEW_SET}"),
        format!("{ANNEX_VIEWS}/.{annex}{ANNEX_VIEW_SET}.new"),
        format!("{ANNEX_VIEWS}/{annex}"),
        format!("{ANNEX_VIEWS}/.{annex}.new"),
        format!("{ANNEX_VIEWS}/.{annex}.old"),
    ]
}

/// Annex `annex`'s view copy taken out of the running workshop's
/// container, its set first, so nothing of it is served from that moment,
/// with what a broken run left beside it (#2528).
pub(crate) fn annex_view_clear_steps(annex: &str) -> Built<Vec<Step>> {
    let mut rm = vec!["rm".to_owned(), "-rf".to_owned(), "--".to_owned()];
    rm.extend(annex_view_paths(annex));
    let rm: Vec<&str> = rm.iter().map(String::as_str).collect();
    Ok(vec![exec(&format!("take {annex}'s view copy away"), &rm)?])
}

/// The scan user 1.x's night guard made in the workshop's container.
const PATROL_SCAN: &str = "patrol-scan";

/// What 1.x's night guard left in the workshop's container, which 2.0 has
/// no use for: its sudoers rule and the copy a run left beside it,
/// `industry-patrol`, its folder, and the scan user with its home and group.
/// The patrol's token directory, the workshop user's, goes in a step of its
/// own. Both run after the workshop's restart: until then a 1.x workshop
/// renews the patrol's token and writes the directory again. So the sudoers
/// rule and the 1.x program also stay until just after the restart, a few
/// seconds that 1.x itself already had. Each
/// part is skipped when it is not there, so a
/// container that never ran 1.x passes. Delete this and
/// [`patrol_left_on_host`] once no 1.x host remains.
fn patrol_left_in_container() -> Built<Step> {
    let paths = [
        "/etc/sudoers.d/industry-patrol",
        "/etc/sudoers.d/.industry-patrol.new",
        "/usr/local/bin/industry-patrol",
        "/var/lib/industry-patrol",
        "/var/lib/patrol-scan",
    ]
    .join(" ");
    exec(
        "take away what 1.x's patrol left in the container",
        &[
            "sh",
            "-c",
            &format!(
                "rm -rf -- {paths} \
                 && if id -u {PATROL_SCAN} >/dev/null 2>&1; then userdel {PATROL_SCAN}; fi \
                 && if getent group {PATROL_SCAN} >/dev/null; then groupdel {PATROL_SCAN}; fi"
            ),
        ],
    )
}

/// 1.x's `industry-patrol` on the host, and the `.prev` an upgrade kept of
/// it. Delete this once no 1.x host remains.
fn patrol_left_on_host(bin: &Path) -> Step {
    let at = bin.join("industry-patrol");
    Step::new(
        "take away 1.x's industry-patrol on the host",
        "rm",
        strings(&[
            "-f",
            "--",
            &at.display().to_string(),
            &format!("{}.prev", at.display()),
        ]),
    )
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
    if let Some(url) = c.url {
        part("[workshop] url", url.as_bytes());
    }
    for (name, bytes) in &c.start_settings {
        part(name, bytes);
    }
    for s in skill_names()
        .map(str::to_owned)
        .chain(c.repo_skills.iter().cloned())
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
/// clones it over SSH or HTTPS, including the `ssh.github.com` form GitHub
/// documents for SSH over HTTPS (port 443 or default). None for anything else.
pub fn github_https(remote: &str) -> Option<String> {
    let path = github_client::remote_repo_path(remote.trim())?;
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    queue::login::is_repo(path).then(|| format!("https://github.com/{path}.git"))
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

/// The secrets the container gets, as (variable, file contents), checked.
/// Every problem names the variable, never its value.
fn workshop_secrets(
    tokens: &str,
    chat: &settings::Workshop,
    obeya: bool,
) -> Result<Vec<(String, String)>, Stop> {
    let mut problems = settings::refused_secrets(tokens);
    let mut out = Vec::new();
    let missing = |name: &str| format!("{name} is not in industry's secrets");
    // The app's key is the industry's.
    let key_name = settings::GITHUB_APP_KEY;
    match value_of(tokens, key_name) {
        None => problems.push(missing(key_name)),
        // github-client's App setup reads the key as an RSA key the App
        // signs with, with no clock and no request.
        Some(b64) => match github_client::app::pem_of_base64(&b64) {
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
    for name in [settings::GITHUB_CLIENT_ID, settings::GITHUB_CLIENT_SECRET] {
        match value_of(tokens, name) {
            None => problems.push(missing(name)),
            Some(v) if !word(&v) => problems.push(format!("{name}: not one word")),
            Some(v) => out.push((name.to_owned(), v)),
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
    // With [annex.obeya], the workshop takes Obeya's calls with this key, and
    // refuses to start without it; `annex apply` gives Obeya the same.
    if obeya {
        let name = settings::view::annex::ANNEX_OBEYA_KEY;
        match value_of(tokens, name) {
            None => problems.push(missing(name)),
            Some(k) if k.len() < crate::service::KEY_MIN || !word(&k) => problems.push(format!(
                "{name}: Obeya's key is at least {} characters with no spaces",
                crate::service::KEY_MIN
            )),
            Some(k) => out.push((name.to_owned(), k)),
        }
    }
    // A sender's key goes to the workshop alone, which refuses to start without
    // it (spec 2026-11-01-chat-messages.md, "Senders").
    for sender in chat.senders.keys() {
        let name = settings::sender_key_env(sender);
        match value_of(tokens, &name) {
            None => problems.push(missing(&name)),
            Some(k) if !word(&k) => problems.push(format!("{name}: not one word")),
            Some(k) => out.push((name, k)),
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(Stop::Settings(problems.join("\n")))
    }
}

/// Whether `name` is one of the three sign-in secrets the service reads as
/// root from [`KEYS`] before it becomes [`USER`].
fn is_sign_in(name: &str) -> bool {
    SIGN_IN.iter().any(|(_, n)| *n == name)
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
            } else if is_sign_in(&name) {
                // Root's, in their one folder: serve reads these three as
                // root and becomes the user before anything else runs.
                (format!("{KEYS}/{name}"), "root")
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
                 MW_SETTINGS_DIR={settings_dir}/factories/{f}\nMW_REACH=mcp\nMW_GATE=gate\n\
                 MW_MCP_KEY_FILE={SECRETS}/{key}\n",
                // Each factory names its own key, so a read of it from a
                // session the chat started for another factory, or from the
                // sweep, which clears what the chat exported, has one.
                key = settings::mcp_key_env(f),
            ),
        });
    }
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

/// What a command on the host printed, trimmed, when it exited 0.
pub(crate) fn asked<R: Runner>(r: &R, program: &str, args: &[String]) -> Option<String> {
    r.ask(program, args)
        .ok()
        .filter(|o| o.ok())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

/// The skills from other repositories the container's own record names.
/// A container that does not answer has none to clear: the worst left is a
/// skill a repository dropped, never a skill lost.
fn repo_skills_before<R: Runner>(r: &R) -> Vec<String> {
    let at = format!("{}/{}", container_skills(), settings::SKILL_REPOS_FILE);
    machine::read(r, ON, &at)
        .ok()
        .flatten()
        .map(|text| settings::installed_skill_repos(&text))
        .unwrap_or_default()
        .into_iter()
        .flat_map(|r| r.skills)
        .collect()
}

/// The digest the container has applied: `None` when it has applied
/// nothing yet, or when [`MOVED`] does not stand where it was left, as after
/// a run of an earlier release. A read that fails for any other reason stops
/// the verb, since taking it as "nothing applied" would push every file again
/// to a container that may well be live.
fn applied<R: Runner>(r: &R) -> Result<Option<String>, Stop> {
    let digest = machine::read(r, ON, APPLIED).map_err(|e| {
        Stop::Failed(format!(
            "workshop's container did not answer what it has applied ({APPLIED}): {e}"
        ))
    })?;
    if digest.is_none() {
        return Ok(None);
    }
    let ask = ["sh", "-c", IS_LINE_SH, "sh", APPLIED_BEFORE, MOVED];
    let ask = as_user(HOME, &[], &ask).map_err(Stop::Failed)?;
    match machine::asked(r, ON, &ask).as_deref() {
        Some("yes") => Ok(digest),
        Some(_) => Ok(None),
        None => Err(Stop::Failed(format!(
            "workshop's container did not answer what stands at {APPLIED_BEFORE}"
        ))),
    }
}

/// Whether one of the three [`SIGN_IN`] files stands in [`SECRETS`], a link
/// that leads nowhere too, or the name a put writes first. The service does
/// not start beside one of the three, and neither belongs there: such a
/// container has not applied what this run would write, whatever its digest
/// says. No answer stops the verb.
fn sign_in_in_secrets<R: Runner>(r: &R) -> Result<bool, Stop> {
    let names: Vec<String> = SIGN_IN
        .iter()
        .flat_map(|(_, n)| [format!("{SECRETS}/{n}"), format!("{SECRETS}/.{n}.new")])
        .collect();
    let mut ask = vec![
        "sh",
        "-c",
        "for f; do if [ -e \"$f\" ] || [ -L \"$f\" ]; then echo \"$f\"; fi; done",
        "sh",
    ];
    ask.extend(names.iter().map(String::as_str));
    let ask = root(&ask).map_err(Stop::Failed)?;
    machine::asked(r, ON, &ask)
        .map(|there| !there.is_empty())
        .ok_or_else(|| {
            Stop::Failed(format!(
                "workshop's container did not answer what stands in {SECRETS}"
            ))
        })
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
            provision::layout::GATE_SHELL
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

/// Make the workshop's container or bring it up to date. `loaded` holds the
/// settings, loaded as root loads them ([`provision::layout::load_settings`]), whose
/// files the container starts with are read from the tree they were read
/// from, root's copy; `repo` is the settings checkout, as the gate names it,
/// `secrets` industry's secrets (the shared layer with millwright's over
/// it), `skills` the skills to install.
pub fn create<R: Runner>(
    r: &R,
    l: &Layout,
    loaded: &provision::layout::Loaded,
    repo: &Path,
    secrets: &Path,
    skills: Skills<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let Skills {
        dir: skills,
        installed,
    } = skills;
    let s = &loaded.settings;
    let repo_skills = repo_skill_names(installed);
    let chat = s
        .workshop
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [workshop]".to_owned()))?;
    let g = s
        .gateway
        .as_ref()
        .ok_or_else(|| Stop::Settings("industry.toml has no [gateway]".to_owned()))?;
    let (bridge, _) = settings::bridge::bridge(s).map_err(Stop::Settings)?;
    let settings::Backend::Incus { image, .. } = &s.backend;
    let tokens = create::tokens(secrets, repo, settings::MILLWRIGHT).map_err(Stop::Settings)?;
    let app_id = settings::app_id(s).map_err(Stop::Settings)?;
    let secret_files = workshop_secrets(&tokens, chat, s.obeya_on())?;
    gate_user(r)?;
    let tools = toolchain_of(toolchain::VENDORED)?;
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
        .find(|(n, _)| n == settings::GITHUB_APP_KEY)
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let models =
        settings::view::relay_models(&g.models, &format!("http://{RELAY_LISTEN}"), &chat.pool)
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
    for k in &repo_skills {
        if !skills.join(k).join("SKILL.md").is_file() {
            return Err(Stop::Failed(format!(
                "{}: no SKILL.md, though {} names it a skill from another repository; \
                 sudo industry upgrade puts the skills repositories in place again",
                skills.join(k).display(),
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
    // The checkout belongs to the industry user, who can change it and the
    // git config that reaches it. Root asks no git of it: both reads run as
    // that user, on the one host line the machine port owns for a run as a
    // user (`provision::host_as_user`), where git reads a checkout of its
    // own user and needs no `safe.directory` (#2357).
    let words = provision::host_as_user(
        HOST_USER,
        &strings(&git_argv(&["-C", &repo_s, "remote", "get-url", "origin"])),
    );
    let remote = asked(r, words.program, &words.args)
        .ok_or_else(|| Stop::Settings(format!("{repo_s}: not a git checkout with an origin")))?;
    let settings_url = github_https(&remote).ok_or_else(|| {
        Stop::Settings(format!(
            "{repo_s}: origin {remote:?} is not a GitHub repository, which the workshop's App can read"
        ))
    })?;
    let settings_dir = settings_in_clone(r, repo)?;
    let gate_keys_at = l.gate_home().join(".ssh/authorized_keys");
    let industry_keys_at = l.home().join(".ssh/authorized_keys");
    let sudoers_at = l.sudoers_gate();
    let gate_keys_now = read_or_empty(&gate_keys_at)?;
    let industry_keys_now = read_or_empty(&industry_keys_at)?;
    let sudoers_now = read_or_empty(&sudoers_at)?;
    let gate_command = gate_command(&bin.join("industry"), repo, &l.state("loop"))?;
    let c = WorkshopMachine {
        image,
        tools: &tools,
        node: (&node_url, &node_sha),
        bun: (&bun_url, &bun_sha),
        bin: &bin,
        skills,
        repo_skills,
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
        start_settings: settings::workshop_files(
            loaded.dir(),
            s.factories
                .iter()
                .map(|(name, f)| (name.as_str(), f.dir.as_path())),
        )
        .map_err(Stop::Settings)?,
    };
    let digest = digest(&c).map_err(Stop::Failed)?;

    names_again(r, l, s, say)?;
    run_steps(r, &container_steps(&c).map_err(Stop::Failed)?, say).map_err(Stop::Failed)?;
    rukas(r, &tools, say)?;
    let cloned = machine::holds(
        r,
        ON,
        &root(&["test", "-d", &format!("{CLONE}/.git")]).map_err(Stop::Failed)?,
    );
    if cloned {
        say("the settings clone: already there");
    } else {
        let app = github_client::app::App { id: app_id, pem };
        let settings_repo = c
            .settings_url
            .strip_prefix("https://github.com/")
            .and_then(|p| p.strip_suffix(".git"))
            .unwrap_or_default();
        // The workshop's setup is a host command's: a token that reads the
        // settings' code alone, over that one repository.
        let token = provision::github::mint_read(r, &app, settings_repo).map_err(Stop::Failed)?;
        run_steps(r, &clone_steps(&c, &token).map_err(Stop::Failed)?, say).map_err(Stop::Failed)?;
    }
    let public = machine::read(r, ON, &format!("{SECRETS}/{GATE_KEY}.pub"))
        .ok()
        .flatten()
        .and_then(|t| ed25519(&t))
        .ok_or_else(|| {
            Stop::Failed("the gate's public key in the container is not an ed25519 key".to_owned())
        })?;
    let mut applied = applied(r)?;
    if applied.as_deref() == Some(digest.as_str()) && sign_in_in_secrets(r)? {
        say("workshop's secrets hold a sign-in file that belongs in root's folder");
        applied = None;
    }
    let found = Found {
        gate_public: public,
        gate_keys: gate_keys_now,
        industry_keys: industry_keys_now,
        sudoers: sudoers_now,
        applied,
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
    run_steps(r, &workshop_steps(&c, &found).map_err(Stop::Failed)?, say).map_err(Stop::Failed)?;
    Ok(())
}

/// Caddy's names written again from the settings, so a site the settings
/// add or move is served. Caddy restarts only when they change. Only on a
/// host init set up with names: elsewhere there is no Caddy of industry's to
/// change.
pub(crate) fn names_again<R: Runner>(
    r: &R,
    l: &Layout,
    s: &settings::Settings,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let Some(domain) = provision::layout::load(l)
        .ok()
        .flatten()
        .and_then(|a| a.names)
    else {
        return Ok(());
    };
    let bridge = settings::bridge::bridge(s).map_err(Stop::Settings)?;
    let sites = settings::view::Sites::of(s, bridge.0);
    crate::names::apply(r, l, &domain, bridge, &sites, say)
        .map(|_| ())
        .map_err(Stop::Failed)
}

const WORKSHOP: [(&str, &str); 4] = [
    (
        "industry-workshop.service",
        include_str!("../../../deploy/workshop/industry-workshop.service"),
    ),
    (
        "industry-workshop-relay.service",
        include_str!("../../../deploy/workshop/industry-workshop-relay.service"),
    ),
    (
        "industry-workshop-pull.service",
        include_str!("../../../deploy/workshop/industry-workshop-pull.service"),
    ),
    (
        "industry-workshop-pull.timer",
        include_str!("../../../deploy/workshop/industry-workshop-pull.timer"),
    ),
];

/// The units inside the workshop's container, from `deploy/workshop/`, as (file
/// name, contents). `settings` is the directory with `industry.toml` in the
/// container's clone, the clone itself or a directory in it. `gateway` is
/// the gateway's URL, which the relay forwards to.
pub fn workshop_units(settings: &str, gateway: &str) -> Vec<(String, String)> {
    let fill = |text: &str| {
        text.replace("@SETTINGS@", settings)
            .replace("@CLONE@", CLONE)
            .replace("@STATE@", STATE)
            .replace("@KEYS@", KEYS)
            .replace("@RELAY_USER@", RELAY_USER)
            .replace("@RELAY_LISTEN@", RELAY_LISTEN)
            .replace("@RELAY_KEY@", RELAY_KEY)
            .replace("@GATEWAY@", gateway)
    };
    WORKSHOP
        .iter()
        .map(|(name, text)| ((*name).to_owned(), fill(text)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The script on real files: the one line is told from every other
    /// thing that can stand at the path, a folder and a pipe that no one
    /// writes among them, and nothing of the file is said.
    #[test]
    fn one_line_is_told_from_all_else_that_can_stand_there() {
        use std::process::Command;
        let dir = testing::TestDir::new("workshop-is-line");
        let at = dir.join("applied");
        let says = || {
            let out = Command::new("sh")
                .args(["-c", IS_LINE_SH, "sh"])
                .arg(&at)
                .arg(MOVED)
                .output()
                .unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        assert_eq!(says(), "no\n", "nothing there");
        for (text, want) in [
            (format!("{MOVED}\n"), "yes\n"),
            (String::new(), "no\n"),
            (MOVED.to_owned(), "no\n"),
            (format!("{MOVED}\n{MOVED}\n"), "no\n"),
            (format!("{}\n", "ab".repeat(32)), "no\n"),
            ("x".repeat(1 << 20), "no\n"),
        ] {
            std::fs::write(&at, &text).unwrap();
            assert_eq!(says(), want, "{:.80}", text);
        }
        std::fs::remove_file(&at).unwrap();
        std::fs::create_dir(&at).unwrap();
        assert_eq!(says(), "no\n", "a folder");
        std::fs::remove_dir(&at).unwrap();
        assert!(Command::new("mkfifo").arg(&at).status().unwrap().success());
        assert_eq!(says(), "no\n", "a pipe");
        // What an earlier release compares it with is a digest in hex.
        assert!(MOVED.bytes().any(|b| !b.is_ascii_hexdigit()));
    }
}
