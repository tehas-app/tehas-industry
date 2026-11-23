//! One rollout of one industry runs as one transient systemd unit on its
//! host, started from the laptop. The unit's name comes from the industry
//! alone, so a second laptop computes the same one and systemd refuses to
//! start it twice.
//!
//! The unit is detached: `systemd-run` returns once the unit has started,
//! and the laptop may drop its ssh connection while the rollout goes on.
//! Neither `--wait` nor `--pipe` is given, because `--pipe` waits for the
//! unit as `--wait` does and hands it the caller's descriptors, which close
//! with the connection. The rollout's output goes to the journal.
//!
//! This module builds the arguments and starts the unit. It never ends a
//! unit: a live rollout ends when its ticket expires.

use std::fmt;
use std::path::Path;

use crate::approval::{checked, on_root};
use crate::run::Runner;
use provision::layout::{Layout, USER};

/// The program the unit runs, under the layout's program directory.
pub const PROGRAM: &str = "industry-fleet";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnitError {
    /// `industry` is not a `settings::is_name` name. Its text names it.
    BadName(String),
}

impl fmt::Display for UnitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UnitError::BadName(name) => write!(f, "{name:?} is not an industry name"),
        }
    }
}

impl std::error::Error for UnitError {}

/// The systemd transient unit one rollout of `industry` runs as. A function
/// of the name alone, so every laptop computes the same one.
pub fn unit_name(industry: &str) -> String {
    format!("industry-fleet-{industry}.service")
}

/// The credential layer a factory's own secrets are in, or the shared one,
/// as `industry secrets` names them.
fn layer(project: Option<&str>) -> String {
    format!("{}.env", project.unwrap_or("industry"))
}

/// The `systemd-run` arguments for one rollout of one industry, as the
/// industry user with the shared layer and, for a project, its own. An
/// industry or project name that is not a name is refused before anything
/// is built.
pub fn unit_argv(
    l: &Layout,
    industry: &str,
    settings: &Path,
    project: Option<&str>,
) -> Result<Vec<String>, UnitError> {
    if !settings::is_name(industry) {
        return Err(UnitError::BadName(industry.to_owned()));
    }
    if let Some(p) = project
        && !settings::is_name(p)
    {
        return Err(UnitError::BadName(p.to_owned()));
    }
    let mut a: Vec<String> = vec![
        "--collect".to_owned(),
        "--quiet".to_owned(),
        format!("--unit={}", unit_name(industry)),
        format!("--uid={USER}"),
        "-p".to_owned(),
        "SupplementaryGroups=incus-admin".to_owned(),
        "-p".to_owned(),
        format!("LoadCredentialEncrypted={}", layer(None)),
    ];
    if let Some(p) = project {
        a.push("-p".to_owned());
        a.push(format!("LoadCredentialEncrypted={}", layer(Some(p))));
    }
    a.push("--".to_owned());
    a.push(l.bin().join(PROGRAM).display().to_string());
    a.push("run".to_owned());
    a.push("--industry".to_owned());
    a.push(industry.to_owned());
    a.push("--plan".to_owned());
    a.push(l.plan_file().display().to_string());
    a.push("--repo".to_owned());
    a.push(settings.display().to_string());
    Ok(a)
}

/// Characters an argument may have and reach the host's shell unchanged:
/// ssh joins its arguments into one line the far side splits again.
fn plain(a: &str) -> bool {
    !a.is_empty()
        && a.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./:@+=,-".contains(&b))
}

/// Start one rollout of `industry` on `target`. Returns once systemd has
/// started the unit; a unit of that name already there is refused by
/// systemd and reported, never replaced. Nothing runs when a name or an
/// argument is refused.
pub fn start(
    r: &dyn Runner,
    target: &str,
    l: &Layout,
    industry: &str,
    settings: &Path,
    project: Option<&str>,
) -> Result<(), String> {
    let argv = unit_argv(l, industry, settings, project).map_err(|e| e.to_string())?;
    let target = checked(target)?;
    if let Some(bad) = argv.iter().find(|a| !plain(a)) {
        return Err(format!(
            "industry {industry}: {bad:?} would not reach the host as one argument"
        ));
    }
    let mut args = vec!["systemd-run".to_owned()];
    args.extend(argv);
    let out = r
        .ask("ssh", &on_root(target, &args))
        .map_err(|e| format!("ssh: {e}"))?;
    if !out.ok() {
        return Err(format!(
            "industry {industry}: start {} on {target}: {}",
            unit_name(industry),
            out.failure()
        ));
    }
    Ok(())
}
