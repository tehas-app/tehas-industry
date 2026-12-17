//! init's machine phase: what the host needs before any setting is read.
//! Incus with its storage, the tools `create` uses, the `industry` user and
//! its directories, the workshop's gate user `industry-gate`, the units written
//! but not started, the link `tehas-industry`, and the preflight's fixes. The network waits for the
//! settings, which name its address.

use std::path::Path;

use super::HostRunner;
use super::preflight::{self, BRIDGE, Fix, Report};
use provision::MachineHost;
use provision::create::{Step, already_done, run_steps};
use provision::layout::units;
use provision::layout::{GATE_SHELL, GATE_USER, Layout, SHELL, USER};

const TOOLS: &str = "install -d -m 0755 /etc/apt/keyrings \
&& curl -fsSL https://cli.github.com/packages/githubcli-archive-keyring.gpg -o /etc/apt/keyrings/githubcli-archive-keyring.gpg \
&& echo \"deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/githubcli-archive-keyring.gpg] https://cli.github.com/packages stable main\" > /etc/apt/sources.list.d/github-cli.list \
&& apt-get update -q && apt-get install -y -q git gh minisign";

fn args(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

fn dir(what: &str, path: &Path, owner: &str, mode: &str) -> Step {
    let at = path.display().to_string();
    Step::new(
        what,
        "install",
        vec![
            "-d".to_owned(),
            "-m".to_owned(),
            mode.to_owned(),
            "-o".to_owned(),
            owner.to_owned(),
            "-g".to_owned(),
            owner.to_owned(),
            at.clone(),
        ],
    )
    .unless_cmd("test", &["-d", &at])
}

/// The machine phase's commands, in order, on either side of the storage,
/// which the machine port makes ([`run`]).
pub struct Steps {
    pub before_storage: Vec<Step>,
    pub after_storage: Vec<Step>,
}

impl Steps {
    /// Every command, in order, the storage left out.
    pub fn iter(&self) -> impl Iterator<Item = &Step> {
        self.before_storage.iter().chain(&self.after_storage)
    }
}

const STORAGE: &str = "Incus storage";

/// The storage pool and the default profile's disk, when the host has no
/// pool. The network is the settings phase's.
fn storage(h: &impl MachineHost, say: &mut impl FnMut(&str)) -> Result<(), String> {
    if matches!(h.pool(), Ok(Some(_))) {
        say(&already_done(STORAGE));
        return Ok(());
    }
    say(STORAGE);
    h.init_storage().map_err(|f| format!("{STORAGE}: {f}"))
}

/// The machine phase: the commands before the storage, the storage, then
/// the rest.
pub fn run<R: HostRunner>(r: &R, s: &Steps, say: &mut impl FnMut(&str)) -> Result<(), String> {
    run_steps(r, &s.before_storage, say)?;
    storage(&r.host(), say)?;
    run_steps(r, &s.after_storage, say)
}

/// The machine phase's commands, in order. The files `write_units` and
/// `write_fix_files` write come first: the reload and the fixes need them.
/// `reload` when either changed a file.
pub fn steps(l: &Layout, r: &Report, reload: bool) -> Steps {
    let mut before = Vec::new();
    if r.fixes.contains(&Fix::InstallIncus) {
        before.extend(preflight::fix_steps(Fix::InstallIncus, BRIDGE));
    }
    before.push(
        Step::new("git, gh and minisign", "sh", args(&["-c", TOOLS])).unless_cmd(
            "sh",
            &[
                "-c",
                "command -v git && command -v gh && command -v minisign",
            ],
        ),
    );
    let mut out = Vec::new();
    out.push(
        Step::new(
            "the industry user",
            "useradd",
            vec![
                "--system".to_owned(),
                "--create-home".to_owned(),
                "--home-dir".to_owned(),
                l.home().display().to_string(),
                "--shell".to_owned(),
                SHELL.to_owned(),
                USER.to_owned(),
            ],
        )
        .unless_cmd("id", &[USER]),
    );
    // An earlier build of the chat gave industry a shell.
    out.push(
        Step::new(
            "industry without a login shell",
            "usermod",
            args(&["--shell", SHELL, USER]),
        )
        .unless_cmd(
            "sh",
            &[
                "-c",
                &format!("test \"$(getent passwd {USER} | cut -d: -f7)\" = {SHELL}"),
            ],
        ),
    );
    // The workshop's gate logs in as this user, never as industry. It is put in
    // no group: it is sudoers that lets it run the gate as industry.
    out.push(
        Step::new(
            "workshop's gate user",
            "useradd",
            vec![
                "--system".to_owned(),
                "--no-create-home".to_owned(),
                "--home-dir".to_owned(),
                l.gate_home().display().to_string(),
                "--shell".to_owned(),
                GATE_SHELL.to_owned(),
                "--user-group".to_owned(),
                GATE_USER.to_owned(),
            ],
        )
        .unless_cmd("id", &[GATE_USER]),
    );
    out.push(dir("the gate user's home", &l.gate_home(), "root", "0755"));
    out.push(
        Step::new(
            "industry in incus-admin",
            "usermod",
            args(&["-aG", "incus-admin", USER]),
        )
        .unless_cmd("sh", &["-c", "id -nG industry | grep -qw incus-admin"]),
    );
    for part in ["loop", "millwright", "gateway", "fleet"] {
        out.push(dir("a state directory", &l.state(part), USER, "0750"));
    }
    out.push(dir("the credentials", &l.credstore(), "root", "0700"));
    // The adapter hosts' base folders; the rows' folders go with the rows.
    out.push(dir(
        "the adapter's certificates",
        &crate::adapter::etc(l),
        "root",
        "0755",
    ));
    out.push(dir(
        "the factories' client pairs",
        &crate::adapter::upstream_base(l),
        "root",
        "0755",
    ));
    out.push(dir(
        "the adapter's programs",
        &crate::adapter::lib(l),
        "root",
        "0755",
    ));
    out.push(dir(
        "the adapter hosts' sockets",
        &crate::adapter::tehas_home(l),
        "root",
        "0755",
    ));
    out.push(dir(
        "the adapter hosts' records",
        &crate::adapter::instances_base(l),
        "root",
        "0755",
    ));
    if let Some(parent) = l.answers().parent() {
        out.push(dir("init's answers", parent, "root", "0755"));
    }
    if reload {
        let reload_words = argv_owners::systemd_argv_no_unit("daemon-reload", &[]);
        out.push(Step::new(
            "systemd: read the units",
            reload_words[0],
            args(&reload_words[1..]),
        ));
    }
    for fix in &r.fixes {
        if *fix != Fix::InstallIncus {
            out.extend(preflight::fix_steps(*fix, BRIDGE));
        }
    }
    Steps {
        before_storage: before,
        after_storage: out,
    }
}

/// Write `path` when its contents differ. True when it changed.
fn put(path: &Path, text: &str) -> Result<bool, String> {
    if std::fs::read_to_string(path).is_ok_and(|t| t == text) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(true)
}

/// Write the units, each only when it changed. True when any did.
pub fn write_units(
    l: &Layout,
    settings: &Path,
    millwright: Option<&[String]>,
) -> Result<bool, String> {
    let mut changed = false;
    for (name, text) in units(l, settings, millwright) {
        changed |= put(&l.units().join(name), &text)?;
    }
    Ok(changed)
}

/// The program `tehas industry ...` runs: tehas runs `tehas-<part>` from
/// PATH for a word that is no command of its own (tehas's
/// docs/specs/2026-11-21-part-commands.md).
pub const PART_PROGRAM: &str = "tehas-industry";

/// `tehas-industry` beside the programs, a link to `industry`. True when it
/// was made or pointed elsewhere before. A file of that name that is no link
/// is not industry's to replace: it is left, and named in the error.
pub fn write_part_link(l: &Layout) -> Result<bool, String> {
    let link = l.bin().join(PART_PROGRAM);
    let shown = link.display();
    match std::fs::symlink_metadata(&link) {
        Ok(m) if !m.file_type().is_symlink() => {
            return Err(format!(
                "{shown} is not a link to industry; left as it is, so tehas industry may not run industry"
            ));
        }
        Ok(_) if std::fs::read_link(&link).is_ok_and(|t| t == Path::new("industry")) => {
            return Ok(false);
        }
        Ok(_) => std::fs::remove_file(&link).map_err(|e| format!("{shown}: {e}"))?,
        Err(_) => {}
    }
    std::fs::create_dir_all(l.bin()).map_err(|e| format!("{}: {e}", l.bin().display()))?;
    std::os::unix::fs::symlink("industry", &link).map_err(|e| format!("{shown}: {e}"))?;
    Ok(true)
}

/// The file the Docker fix needs: the unit that keeps the bridge's rules in
/// Docker's chain.
pub fn write_fix_files(l: &Layout, fixes: &[Fix]) -> Result<bool, String> {
    if !fixes.contains(&Fix::DockerForward) {
        return Ok(false);
    }
    put(
        &l.units().join("industry-forward.service"),
        &preflight::forward_unit(BRIDGE),
    )
}
