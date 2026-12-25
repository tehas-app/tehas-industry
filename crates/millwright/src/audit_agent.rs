//! `industry-millwright audit-agent <clone> <brief-file>`, for
//! `scripts/audit-agent`, which loads the settings: starts the agent
//! of one audit (skills/millwright-audit, "One audit") in its own clone, with
//! no way to reach a credential of the pass that started it (#1159).
//!
//! An audit's agent reads a component to find its faults. One that held the
//! session's `gh` closed the pull request it was auditing, so the bar is not
//! prose in its brief, and not a cleaned environment either: an agent that
//! runs as the pass's user can read the pass's `/proc/<pid>/environ`, its
//! `gh` hosts.yml and its SSH keys. So the agent runs in a sandbox that
//! `bwrap` makes, and in it those things do not exist:
//!
//! - A user, PID, IPC and UTS namespace of its own, with a `/proc` of its
//!   own: no process of the pass is in it, so no environ of one can be read.
//!   bwrap itself starts from the agent's cleaned environment, since it is
//!   the namespace's first process.
//! - A mount namespace of its own in which only the system's folders
//!   ([`ROOTS`]) are there, read-only. `/home`, `/root`, `/var/lib`, `/run`,
//!   `/srv` and `/mnt` are not: the pass's home, its `gh` and SSH folders,
//!   its state and every secrets folder of a host are absent. The home is an
//!   empty tmpfs at the same path, and `/tmp` and `/var/tmp` are tmpfs too,
//!   so what the agent writes there goes when it ends. A path a private
//!   variable names that lies under one of [`ROOTS`] is covered over.
//! - The clone, the one place it writes, and its `.git` read-only: a hook
//!   or a configuration the agent wrote there would run as the pass the next
//!   time it ran git in the clone.
//! - No descriptor of the pass but a pipe for each of its output and
//!   error, and /dev/null for its input. A descriptor reaches past the
//!   mounts: one open on a folder lists the pass's home, and one on a file
//!   reopens it for reading and writing through `/proc/self/fd`. So an
//!   inherited one stops the run ([`leaked`]), and `scripts/audit-agent`
//!   closes them before it starts this.
//! - An environment of only the variables [`PASSED`] and [`ENV_ENV`] name:
//!   the pass's environment holds more credentials than any list of them
//!   (a harness's own messaging token is one), so what is not named stays.
//! - The network stays, for the agent's model. No forge credential is in
//!   reach: no `GH_` or `GITHUB_` variable, a git configuration with no
//!   credential helper that sends every push to a transport that does not
//!   exist, no login in the empty home, and no SSH agent. The agent's own model
//!   login is the one credential it may see: [`KEEP_ENV`] names the paths of
//!   the agent's install and login to show it, read-only, and refuses any
//!   that is or holds a credential of the pass ([`forbidden`]).
//!
//! `MW_AUDIT` marks the environment, so `file-issue` refuses to file from it:
//! the agent returns its findings as text, and the parent files them.
//!
//! A host where bwrap is missing or cannot make the namespaces stops with
//! 78 and says what to install or allow. There is no run without the
//! sandbox. An audit's agent gets no root, and AppArmor on Ubuntu denies
//! `unshare --user` to a plain user while it lets bwrap make the same
//! namespaces.
//!
//! The command is `MW_AUDIT_AGENT`, the harness's headless run (`pi -p`,
//! `claude -p`), split on whitespace and run with no shell, the brief's text
//! as its last argument. Without it no agent starts (78): a harness that
//! cannot start an agent of its own runs no audit.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use crate::unicode_vars;

/// The setting that names the agent's command.
pub const AGENT_ENV: &str = "MW_AUDIT_AGENT";
/// The setting that names, in words, the paths of the agent's install and
/// login to show it read-only: absolute, or relative to the home.
pub const KEEP_ENV: &str = "MW_AUDIT_AGENT_KEEP";
/// The setting that names, in words, the variables of the pass passed on to
/// the agent beside [`PASSED`]: its model's login and endpoint.
pub const ENV_ENV: &str = "MW_AUDIT_AGENT_ENV";
/// The variables passed on to the agent whatever the settings say, beside
/// every `LC_` one: none carries a credential.
pub const PASSED: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LANGUAGE",
    "TERM",
    "COLORTERM",
    "NO_COLOR",
    "TZ",
];
/// Set in the agent's environment, so the skill's write verbs refuse there.
pub const MARK: &str = "MW_AUDIT";
/// bubblewrap, at its fixed place: a program found on PATH could be anyone's.
pub const BWRAP: &str = "/usr/bin/bwrap";

pub const USAGE: &str = "usage: industry-millwright audit-agent <clone> <brief-file>
  starts MW_AUDIT_AGENT, the harness's headless command (`pi -p`), in
  <clone>, the audit's own clone of its target, with the text of
  <brief-file> as its last argument, in a bwrap sandbox: its own user, PID
  and mount namespaces and /proc, only the system's folders read-only, an
  empty home and /tmp, the clone the one place it writes and its .git
  read-only, no descriptor of the caller's but its own output and error
  through pipes, and only PATH, HOME, the locale and terminal variables and
  those MW_AUDIT_AGENT_ENV names (its model's login) of the environment.
  MW_AUDIT_AGENT_KEEP names, in words, the agent's install and
  login to show it read-only (absolute, or relative to the home); one that
  is or holds ~/.ssh, ~/.config, ~/.gnupg, a secrets folder or a path a
  forge or key variable names is refused. No forge credential: no GH_ or
  GITHUB_ variable, no login in the empty home, a git configuration that
  pushes nowhere and has no credential helper, no SSH agent, and neither
  MW_MCP_KEY_FILE nor MW_CHAT_KEY_FILE. MW_AUDIT=1 marks it,
  and file-issue refuses new and comment there. What the agent prints is
  the audit's findings, for the parent to file.
exit: the agent's own; 64 bad usage, a clone that is not a git checkout,
      holds a credential or the home, or a brief that does not read; 78
      MW_AUDIT_AGENT not set, MW_AUDIT_AGENT_KEEP or MW_AUDIT_AGENT_ENV
      refused, a descriptor inherited open, the agent's program outside the
      sandbox, or no sandbox on this host";

/// The variables left out of the agent's environment, beside every `GH_`,
/// `GITHUB_` and `GIT_CONFIG` one: each could carry a credential, point at
/// one, or point at a place the sandbox does not have.
pub const DROPPED: &[&str] = &[
    "SSH_AUTH_SOCK",
    "SSH_ASKPASS",
    "GIT_ASKPASS",
    "GIT_SSH",
    "GIT_SSH_COMMAND",
    "MW_MCP_KEY_FILE",
    "MW_CHAT_KEY_FILE",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_RUNTIME_DIR",
    "TMPDIR",
];

/// The variables whose paths the agent may not be shown, beside every
/// dropped one and every one ending in `_FILE`: the pass's settings and
/// state.
pub const PRIVATE_PATHS: &[&str] = &[
    "MW_CONFIG_DIR",
    "MW_SETTINGS_DIR",
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "GNUPGHOME",
];

/// The folders of the home that hold credentials or the pass's settings and
/// state.
pub const HOME_PRIVATE: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".config",
    ".local/state",
    ".netrc",
    ".git-credentials",
    ".password-store",
    ".docker",
    ".kube",
    ".aws",
];

/// The folders of a host that hold its services' state and secrets
/// (`/var/lib/industry-workshop/secrets`) and its runtime sockets. Neither is
/// in the sandbox, which shows only [`ROOTS`]; a kept path inside one is
/// refused.
pub const HOST_PRIVATE: &[&str] = &["/var/lib", "/run"];

/// The system's folders, shown read-only where the machine has them.
pub const ROOTS: &[&str] = &[
    "/usr", "/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32", "/etc", "/opt", "/nix",
];

/// systemd's resolver folder, which `/etc/resolv.conf` points into on many
/// hosts. It holds no secret, and without it the model's name does not
/// resolve.
pub const RESOLVER: &str = "/run/systemd/resolve";

/// The namespaces. The network is the host's, for the agent's model;
/// `--disable-userns` keeps the agent from making a user namespace of its
/// own inside, and `--new-session` from pushing keys into the pass's
/// terminal.
pub const NAMESPACES: &[&str] = &[
    "--unshare-all",
    "--share-net",
    "--unshare-user",
    "--disable-userns",
    "--die-with-parent",
    "--new-session",
];

/// The git configuration the agent runs with, in place of the user's and the
/// system's. Every push URL is rewritten to `audit-no-push:`, a transport git
/// has no helper for, so a push fails before it connects.
pub const GIT_CONFIG: &str = "[credential]
\thelper =
[url \"audit-no-push:\"]
\tpushInsteadOf = https://
\tpushInsteadOf = http://
\tpushInsteadOf = ssh://
\tpushInsteadOf = git@
\tpushInsteadOf = git://
\tpushInsteadOf = file://
\tpushInsteadOf = /
";

/// Whether `name` stays out of the agent's environment.
pub fn dropped(name: &str) -> bool {
    name.starts_with("GH_")
        || name.starts_with("GITHUB_")
        || name.starts_with("GIT_CONFIG")
        || DROPPED.contains(&name)
}

/// The words of [`ENV_ENV`], or why one is refused: a forge variable, a
/// setting of the pass (`MW_`), or one that names a file or folder of the
/// pass's.
pub fn passed_names(value: Option<&str>) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for name in value.unwrap_or("").split_whitespace() {
        if dropped(name)
            || crate::environment::is_setting(name)
            || name.ends_with("_FILE")
            || PRIVATE_PATHS.contains(&name)
        {
            return Err(format!(
                "{ENV_ENV} {name}: not passed to an audit's agent: it is a forge variable, a setting of the pass or a path of its"
            ));
        }
        out.push(name.to_owned());
    }
    Ok(out)
}

/// The agent's environment: of `parent`, only what [`PASSED`], `LC_` and
/// `named` cover and [`dropped`] does not, and the audit's own git
/// configuration.
pub fn environment(
    parent: impl IntoIterator<Item = (String, String)>,
    named: &[String],
    git_config: &Path,
) -> BTreeMap<String, String> {
    let passed = |k: &str| {
        !dropped(k) && (PASSED.contains(&k) || k.starts_with("LC_") || named.iter().any(|n| n == k))
    };
    let mut env: BTreeMap<String, String> = parent.into_iter().filter(|(k, _)| passed(k)).collect();
    for (k, v) in [
        ("GIT_CONFIG_GLOBAL", git_config.display().to_string()),
        ("GIT_CONFIG_NOSYSTEM", "1".to_owned()),
        ("GIT_TERMINAL_PROMPT", "0".to_owned()),
        ("GIT_SSH_COMMAND", "false".to_owned()),
        ("TMPDIR", "/tmp".to_owned()),
        (MARK, "1".to_owned()),
    ] {
        env.insert(k.to_owned(), v);
    }
    env
}

/// The words of `MW_AUDIT_AGENT`, or why it names no command.
pub fn agent_words(value: Option<&str>) -> Result<Vec<String>, String> {
    let words: Vec<String> = value
        .unwrap_or("")
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    if words.is_empty() {
        return Err(format!(
            "industry-millwright: {AGENT_ENV} names no command, so no audit's agent starts: set it in the factory's millwright.env to the harness's headless run, such as `pi -p`"
        ));
    }
    Ok(words)
}

/// `path` with `.` and `..` taken out, without reading the disk.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

/// `path` as the disk resolves it when it is there, else [`lexical`]: a
/// symlink cannot carry a kept path into a private one unseen.
fn resolved(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| lexical(path))
}

/// Whether `a` and `b` are one path or one holds the other.
pub fn overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// The paths the agent may not be shown: the home's private folders, the
/// host's, and every absolute path the parent's environment names in a
/// dropped variable, one ending in `_FILE` or one of [`PRIVATE_PATHS`],
/// each also as the disk resolves it.
pub fn forbidden<K: AsRef<str>, V: AsRef<OsStr>>(
    home: &Path,
    parent: impl IntoIterator<Item = (K, V)>,
) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = HOME_PRIVATE.iter().map(|p| home.join(p)).collect();
    out.extend(HOST_PRIVATE.iter().map(PathBuf::from));
    for (k, v) in parent {
        let (k, v) = (k.as_ref(), Path::new(v.as_ref()));
        let named = dropped(k) || k.ends_with("_FILE") || PRIVATE_PATHS.contains(&k);
        if named && v.has_root() {
            out.push(lexical(v));
        }
    }
    let resolved_too: Vec<PathBuf> = out.iter().map(|p| resolved(p)).collect();
    out.extend(resolved_too);
    out.sort();
    out.dedup();
    out
}

/// Why a kept path is refused, if it is: it is, holds or lies in a
/// [`forbidden`] one, or has a component named `secrets`.
pub fn refused(path: &Path, forbidden: &[PathBuf]) -> Option<String> {
    if path.components().any(|c| c.as_os_str() == "secrets") {
        return Some("a secrets folder".to_owned());
    }
    forbidden
        .iter()
        .find(|f| overlap(path, f))
        .map(|f| format!("it overlaps {}", f.display()))
}

/// One kept path: where it is on the host, and where the agent sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub source: PathBuf,
    pub at: PathBuf,
}

/// The words of [`KEEP_ENV`] as kept paths, or why one is refused. Each must
/// be there; a relative one is under the home.
pub fn kept(value: Option<&str>, home: &Path, forbidden: &[PathBuf]) -> Result<Vec<Kept>, String> {
    let mut out = Vec::new();
    for word in value.unwrap_or("").split_whitespace() {
        let at = lexical(&if word.starts_with('/') {
            PathBuf::from(word)
        } else {
            home.join(word.strip_prefix("~/").unwrap_or(word))
        });
        let source = std::fs::canonicalize(&at)
            .map_err(|e| format!("{KEEP_ENV} {word}: {}: {e}", at.display()))?;
        for p in [&at, &source] {
            if let Some(why) = refused(p, forbidden) {
                return Err(format!(
                    "{KEEP_ENV} {word}: {} is not shown to an audit's agent: {why}",
                    p.display()
                ));
            }
        }
        out.push(Kept { source, at });
    }
    Ok(out)
}

/// What a path is, for [`bwrap_args`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    Link(PathBuf),
}

/// What the disk says `path` is, without following a last symlink.
pub fn look(path: &Path) -> Option<Kind> {
    let m = std::fs::symlink_metadata(path).ok()?;
    if m.file_type().is_symlink() {
        return std::fs::read_link(path).ok().map(Kind::Link);
    }
    Some(if m.is_dir() { Kind::Dir } else { Kind::File })
}

/// What the sandbox is made of.
#[derive(Clone, Debug)]
pub struct Layout {
    pub home: PathBuf,
    pub clone: PathBuf,
    pub keep: Vec<Kept>,
    /// Paths of [`forbidden`], covered over where they lie under a root.
    pub hide: Vec<PathBuf>,
}

/// bwrap's arguments up to the agent's command, in the order bwrap mounts
/// them: a later mount lies over an earlier one.
pub fn bwrap_args(layout: &Layout, look: impl Fn(&Path) -> Option<Kind>) -> Vec<OsString> {
    let mut a: Vec<OsString> = NAMESPACES.iter().map(OsString::from).collect();
    let mut push = |words: &[&dyn AsRef<std::ffi::OsStr>]| {
        a.extend(words.iter().map(|w| w.as_ref().to_owned()));
    };
    for root in ROOTS.iter().map(Path::new) {
        match look(root) {
            Some(Kind::Dir) => push(&[&"--ro-bind", &root, &root]),
            Some(Kind::Link(to)) => push(&[&"--symlink", &to, &root]),
            _ => {}
        }
    }
    push(&[&"--dev", &"/dev"]);
    push(&[&"--proc", &"/proc"]);
    push(&[&"--tmpfs", &"/tmp"]);
    push(&[&"--tmpfs", &"/var/tmp"]);
    if look(Path::new(RESOLVER)) == Some(Kind::Dir) {
        push(&[&"--ro-bind", &RESOLVER, &RESOLVER]);
    }
    for h in &layout.hide {
        if !ROOTS.iter().any(|r| h.starts_with(r)) {
            continue;
        }
        match look(h) {
            Some(Kind::Dir) => push(&[&"--tmpfs", h, &"--remount-ro", h]),
            Some(_) => push(&[&"--ro-bind", &"/dev/null", h]),
            None => {}
        }
    }
    push(&[&"--tmpfs", &layout.home]);
    for k in &layout.keep {
        push(&[&"--ro-bind", &k.source, &k.at]);
    }
    let git = layout.clone.join(".git");
    push(&[&"--bind", &layout.clone, &layout.clone]);
    push(&[&"--ro-bind", &git, &git]);
    push(&[&"--chdir", &layout.clone]);
    a
}

/// Whether `lower`, a text in lower case, holds one of the code host's token
/// `prefixes`, which may have capitals of their own. Nothing is asked of
/// what follows, so a prefix of three letters or so would find itself in a
/// clean configuration: the vetted list has none that short today.
fn names_a_token<'a>(lower: &str, mut prefixes: impl Iterator<Item = &'a str>) -> bool {
    prefixes.any(|p| lower.contains(&p.to_ascii_lowercase()))
}

/// Whether a clone's git configuration carries a credential: a host token
/// anywhere, a URL anywhere (a remote's `url` or `pushurl`, an `insteadOf`
/// section's name) with a password, or an http one with a user, or an extra
/// header (how `actions/checkout` keeps its token). The clone is shown to
/// the agent. A prefix counts in any case and with anything after it, which
/// redact's gate does not take: in a git configuration any trace of a token
/// is one too many, and no prose is refused there.
pub fn credential_in(git_config: &str) -> bool {
    let lower = git_config.to_ascii_lowercase();
    if lower.contains("extraheader") || names_a_token(&lower, redact::host_prefixes()) {
        return true;
    }
    lower.match_indices("://").any(|(i, _)| {
        let before = &lower[..i];
        let start = before
            .char_indices()
            .rev()
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || "+.-".contains(*c)))
            .map_or(0, |(j, c)| j + c.len_utf8());
        let scheme = &before[start..];
        let authority = lower[i + 3..]
            .split(|c: char| c == '/' || c == '"' || c == ']' || c.is_whitespace())
            .next()
            .unwrap_or("");
        authority
            .rsplit_once('@')
            .is_some_and(|(user, _)| user.contains(':') || scheme.starts_with("http"))
    })
}

/// The descriptors above the standard three that this process holds open
/// past an exec, each with what it is open on. Every one of them would pass
/// through bwrap into the sandbox. Read from `/proc/self/fdinfo`, whose
/// `flags` carry `O_CLOEXEC`; this program's own descriptors all have it.
pub fn leaked() -> Vec<(u32, PathBuf)> {
    const CLOEXEC: u32 = 0o2_000_000;
    let Ok(dir) = std::fs::read_dir("/proc/self/fd") else {
        return vec![(u32::MAX, PathBuf::from("/proc/self/fd does not read"))];
    };
    let mut out = Vec::new();
    for entry in dir.flatten() {
        let Some(fd) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        if fd < 3 {
            continue;
        }
        let flags = std::fs::read_to_string(format!("/proc/self/fdinfo/{fd}"))
            .ok()
            .and_then(|info| {
                info.lines()
                    .find_map(|l| l.strip_prefix("flags:"))
                    .and_then(|v| u32::from_str_radix(v.trim(), 8).ok())
            });
        match flags {
            Some(f) if f & CLOEXEC != 0 => {}
            // Gone between the listing and the read: the listing's own.
            None if !Path::new(&format!("/proc/self/fd/{fd}")).exists() => {}
            _ => out.push((fd, std::fs::read_link(entry.path()).unwrap_or_default())),
        }
    }
    out
}

/// Whether the agent's program is in the sandbox: under a root, a kept path
/// or the clone, both where PATH finds it and where it resolves to.
pub fn visible(program: &Path, layout: &Layout) -> bool {
    let shown = |p: &Path| {
        ROOTS.iter().any(|r| p.starts_with(r))
            || layout
                .keep
                .iter()
                .any(|k| p.starts_with(&k.at) || p.starts_with(&k.source))
            || p.starts_with(&layout.clone)
    };
    shown(program) && shown(&resolved(program))
}

/// `name` as the agent's PATH finds it.
fn on_path(name: &str, path: Option<&str>) -> Option<PathBuf> {
    if name.contains('/') {
        return Some(PathBuf::from(name));
    }
    path?
        .split(':')
        .filter(|d| d.starts_with('/'))
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
}

/// Whether bwrap is at [`BWRAP`] and can make the sandbox's namespaces on
/// this host, or what to do about it.
pub fn probe() -> Result<(), String> {
    probe_at(Path::new(BWRAP))
}

/// [`probe`], of the bwrap at `bwrap`.
pub fn probe_at(bwrap: &Path) -> Result<(), String> {
    let fix = "install bubblewrap 0.8 or newer at /usr/bin/bwrap and let it make user namespaces \
               (on Ubuntu 24.04 and later its AppArmor profile bwrap-userns-restrict does; \
               elsewhere sysctl kernel.unprivileged_userns_clone=1)";
    let shown = bwrap.display();
    if !bwrap.is_file() {
        return Err(format!("{shown} is not there: {fix}"));
    }
    let out = Command::new(bwrap)
        .args(NAMESPACES)
        .args(["--ro-bind", "/", "/", "--proc", "/proc", "--", "/bin/true"])
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{shown}: {e}: {fix}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "{shown} cannot make the sandbox here ({}): {fix}",
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

/// What an audit answers in the workshop's chat.
const NOT_IN_THE_CHAT: &str = "Not in the workshop's chat: its sessions have no internet. Run it \
                               on a machine of yours.";

/// Runs the verb and gives its exit code.
pub fn run(args: &[String], var: impl Fn(&str) -> Option<String>) -> u8 {
    let [clone, brief] = args else {
        eprintln!("{USAGE}");
        return 64;
    };
    if var("MW_WATCHED").is_some_and(|v| !v.is_empty()) {
        eprintln!("{NOT_IN_THE_CHAT}");
        return 78;
    }
    let words = match agent_words(var(AGENT_ENV).as_deref()) {
        Ok(w) => w,
        Err(why) => {
            eprintln!("{why}");
            return 78;
        }
    };
    let Some(home) =
        var("HOME").filter(|h| h.starts_with('/') && lexical(Path::new(h)) != Path::new("/"))
    else {
        eprintln!(
            "industry-millwright: HOME is not an absolute path below /, so the agent's empty home has no place"
        );
        return 78;
    };
    let home = lexical(Path::new(&home));
    let clone = resolved(Path::new(clone));
    let git_dir = clone.join(".git");
    if !git_dir.is_dir() {
        eprintln!(
            "industry-millwright: {} is not a git checkout: an audit reads a clone of its own",
            clone.display()
        );
        return 64;
    }
    // The raw environment, not the map of `main`'s one scan: this is not a
    // settings getter, and the scan drops the pairs that are not Unicode,
    // which are exactly the ones a forbidden path could hide in. Every path
    // that forbidden covers is covered, one that is not Unicode too. Only
    // the Unicode variables can reach the agent, and a setting of the
    // millwright's that is not Unicode stops the audit before anything is
    // written or started (#2131).
    let parent: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    let passed = match unicode_vars(parent.clone()) {
        Ok(p) => p,
        Err(why) => {
            eprintln!("{why}");
            return 78;
        }
    };
    let forbidden = forbidden(
        &home,
        parent
            .iter()
            .map(|(k, v)| (k.to_string_lossy(), v.as_os_str())),
    );
    // The clone is bound as it is, so one that holds the home or a private
    // folder would show it. One inside a private folder shows only itself.
    let home_too = [home.clone(), resolved(&home)];
    if let Some(f) = forbidden
        .iter()
        .chain(&home_too)
        .find(|f| f.starts_with(&clone))
    {
        eprintln!(
            "industry-millwright: {} holds {}: an audit reads a clone of its own",
            clone.display(),
            f.display()
        );
        return 64;
    }
    match std::fs::read_to_string(git_dir.join("config")) {
        Ok(c) if !credential_in(&c) => {}
        Ok(_) => {
            eprintln!(
                "industry-millwright: {}/.git/config carries a credential (a password or token in a remote URL, or an extra header): clone the target without one",
                clone.display()
            );
            return 64;
        }
        Err(e) => {
            eprintln!("industry-millwright: {}/.git/config: {e}", clone.display());
            return 64;
        }
    }
    let brief = match std::fs::read_to_string(brief) {
        Ok(b) if !b.trim().is_empty() => b,
        Ok(_) => {
            eprintln!("industry-millwright: the brief {brief} is empty");
            return 64;
        }
        Err(e) => {
            eprintln!("industry-millwright: the brief {brief}: {e}");
            return 64;
        }
    };
    let keep = match kept(var(KEEP_ENV).as_deref(), &home, &forbidden) {
        Ok(k) => k,
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            return 78;
        }
    };
    let named = match passed_names(var(ENV_ENV).as_deref()) {
        Ok(n) => n,
        Err(why) => {
            eprintln!("industry-millwright: {why}");
            return 78;
        }
    };
    let layout = Layout {
        home: home.clone(),
        clone: clone.clone(),
        keep,
        hide: forbidden,
    };
    let program = on_path(&words[0], var("PATH").as_deref());
    if !program.as_deref().is_some_and(|p| visible(p, &layout)) {
        eprintln!(
            "industry-millwright: the agent's program {} is not in the audit's sandbox, which shows only {} and what {KEEP_ENV} names: name its install there",
            program.as_deref().unwrap_or(Path::new(&words[0])).display(),
            ROOTS.join(" ")
        );
        return 78;
    }
    let leaks = leaked();
    if !leaks.is_empty() {
        let list: Vec<String> = leaks
            .iter()
            .map(|(fd, at)| format!("{fd} ({})", at.display()))
            .collect();
        eprintln!(
            "industry-millwright: descriptors {} are open past exec and would pass into the audit's sandbox, where one reaches past its mounts: start it through scripts/audit-agent, which closes them",
            list.join(", ")
        );
        return 78;
    }
    if let Err(why) = probe() {
        eprintln!("industry-millwright: no audit's agent starts without its sandbox: {why}");
        return 78;
    }
    // The git configuration sits in the clone's own git folder, which the
    // agent sees read-only, so nothing is left in the tree and a second
    // audit of another clone has its own.
    let audit_dir = git_dir.join("audit");
    let git_config = audit_dir.join("gitconfig");
    let made =
        std::fs::create_dir_all(&audit_dir).and_then(|()| std::fs::write(&git_config, GIT_CONFIG));
    if let Err(e) = made {
        eprintln!(
            "industry-millwright: the audit's configuration under {}: {e}",
            audit_dir.display()
        );
        return 64;
    }
    let env = environment(passed, &named, &git_config);
    // Pipes, not this process's own output: through /proc/self/fd the agent
    // could reopen a file this writes to (a pass's log) to read it.
    let child = Command::new(BWRAP)
        .args(bwrap_args(&layout, look))
        .arg("--")
        .args(&words)
        .arg(brief)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let status =
        child.and_then(|mut c| {
            let out = c.stdout.take().map(|mut o| {
                std::thread::spawn(move || std::io::copy(&mut o, &mut std::io::stdout()))
            });
            let err = c.stderr.take().map(|mut e| {
                std::thread::spawn(move || std::io::copy(&mut e, &mut std::io::stderr()))
            });
            let status = c.wait();
            for t in [out, err].into_iter().flatten() {
                let _ = t.join();
            }
            status
        });
    match status {
        Ok(s) => {
            use std::os::unix::process::ExitStatusExt;
            s.code()
                .or_else(|| s.signal().map(|n| 128 + n))
                .and_then(|c| u8::try_from(c).ok())
                .unwrap_or(1)
        }
        Err(e) => {
            eprintln!("industry-millwright: {BWRAP}: {e}");
            127
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every prefix of the list today is lower case, so this one is made up.
    #[test]
    fn a_prefix_with_capitals_is_found_in_the_lowered_text() {
        let made_up = || ["MadeUp_"].into_iter();
        assert!(names_a_token("url = https://madeup_1@h/r", made_up()));
        assert!(!names_a_token("url = https://madeup@h/r", made_up()));
    }
}
