//! The type check of the pages' scripts: TypeScript's native `tsc`, pinned
//! by version, reads each crate's scripts with their JSDoc types
//! (`--checkJs --noEmit`). Nothing is transformed or written: the scripts
//! stay what is served.
//!
//! The scripts are modules: each imports what it takes from another (`Kit`,
//! `Swap`, `Stream`) by its relative path, which `tsc` follows. The scripts
//! one crate serves are checked together. `cargo xtask web` runs it, and so does a test of this
//! crate, when the pinned `tsc` is there: `INDUSTRY_TSC` names it, or `tsc`
//! on `PATH` is that version. CI installs it and names it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::web::{Target, kind, read_assets};

/// The `tsc` the check is written for. The native compiler from the
/// `typescript` package; CI installs the same version.
pub const TSC_VERSION: &str = "7.0.2";

/// The variable that names the `tsc` to run.
pub const TSC_VAR: &str = "INDUSTRY_TSC";

/// How `tsc` reads the scripts: each one a module, as the pages load them,
/// its imports found as a browser finds them, by path. Not strict yet: the
/// scripts predate the check, and strict mode asks for a type on every
/// parameter.
pub const OPTIONS: [&str; 17] = [
    "--noEmit",
    "--allowJs",
    "--checkJs",
    "--strict",
    "false",
    "--target",
    "es2022",
    "--module",
    "esnext",
    "--moduleResolution",
    "bundler",
    "--moduleDetection",
    "force",
    "--lib",
    "es2023,dom,dom.iterable",
    "--pretty",
    "false",
];

/// The scripts `target` serves, by their paths under `root`. Test files and
/// styles are left out.
pub fn scripts(root: &Path, target: &Target) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for source in target.sources {
        for (name, _) in read_assets(&root.join(source.dir))? {
            let named = source.only.is_empty() || source.only.contains(&name.as_str());
            if named && kind(&name) == Some("JS") {
                out.push(root.join(source.dir).join(name));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The arguments that check `scripts`.
pub fn args(scripts: &[PathBuf]) -> Vec<OsString> {
    let mut out: Vec<OsString> = OPTIONS.iter().map(OsString::from).collect();
    out.extend(scripts.iter().map(|p| p.clone().into_os_string()));
    out
}

/// The version in what `tsc --version` prints: `Version 7.0.2`.
pub fn parse_version(out: &str) -> Option<&str> {
    let v = out.trim().strip_prefix("Version ")?;
    (!v.is_empty() && !v.contains(char::is_whitespace)).then_some(v)
}

/// The version of the `tsc` at `path`.
pub fn version_of(path: &Path) -> Result<String, String> {
    let out = Command::new(path)
        .arg("--version")
        .output()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    match parse_version(&text) {
        Some(v) if out.status.success() => Ok(v.to_owned()),
        _ => Err(format!(
            "{} --version: no version in {:?}",
            path.display(),
            text.trim()
        )),
    }
}

/// Which `tsc` to run. One that is `named` must be the pinned version, or
/// the check fails: it was named on purpose. One found `on_path` is used
/// only when it is that version, and otherwise the check is skipped, since
/// another version reads the scripts differently.
pub fn choose(
    named: Option<PathBuf>,
    on_path: Option<PathBuf>,
    version: impl Fn(&Path) -> Result<String, String>,
) -> Result<Option<PathBuf>, String> {
    if let Some(path) = named {
        let v = version(&path).map_err(|e| format!("{TSC_VAR}: {e}"))?;
        if v != TSC_VERSION {
            return Err(format!(
                "{TSC_VAR} is {}, tsc {v}; the check is written for {TSC_VERSION}",
                path.display()
            ));
        }
        return Ok(Some(path));
    }
    Ok(on_path.filter(|p| version(p).is_ok_and(|v| v == TSC_VERSION)))
}

/// The `tsc` to run: `INDUSTRY_TSC`, or `tsc` on `PATH`, as [`choose`] says.
pub fn find_tsc() -> Result<Option<PathBuf>, String> {
    let named = std::env::var_os(TSC_VAR)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let on_path = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("tsc"))
            .find(|p| p.is_file())
    });
    choose(named, on_path, version_of)
}

/// The vendored files tsc reads but this check does not hold: the kit and
/// its Solid are tehas's, checked where they are written, and the bundle is
/// minified.
pub const NOT_CHECKED: &str = "vendor/tehas/";

/// `report`, what tsc printed, without the errors in the files under
/// [`NOT_CHECKED`]. An error is its first line and the indented lines after
/// it.
pub fn held_errors(report: &str) -> String {
    let mut out = Vec::new();
    let mut keep = true;
    for line in report.lines() {
        if !line.starts_with(char::is_whitespace) {
            keep = !line.starts_with(NOT_CHECKED);
        }
        if keep {
            out.push(line);
        }
    }
    out.join("\n")
}

/// Checks `scripts` with the `tsc` at `tsc`. What it reports is the error.
pub fn check(tsc: &Path, root: &Path, scripts: &[PathBuf]) -> Result<(), String> {
    let out = Command::new(tsc)
        .args(args(scripts))
        .current_dir(root)
        .output()
        .map_err(|e| format!("{}: {e}", tsc.display()))?;
    if out.status.success() {
        return Ok(());
    }
    let mut report = String::from_utf8_lossy(&out.stdout).into_owned();
    report.push_str(&String::from_utf8_lossy(&out.stderr));
    let report = report.trim();
    if report.is_empty() {
        return Err(format!("tsc failed ({}) and said nothing", out.status));
    }
    let held = held_errors(report);
    if held.trim().is_empty() {
        return Ok(());
    }
    Err(held)
}

/// Checks the scripts of every target under `root`.
pub fn check_targets(tsc: &Path, root: &Path, targets: &[Target]) -> Result<(), String> {
    let mut failed = Vec::new();
    for target in targets {
        if let Err(e) = check(tsc, root, &scripts(root, target)?) {
            let name = target
                .generated
                .split('/')
                .nth(1)
                .unwrap_or(target.generated);
            failed.push(format!("the scripts of {name}:\n{e}"));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}
