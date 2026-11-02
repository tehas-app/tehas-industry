//! `industry factory archive <project>` (spec `2026-10-17-industry.md`,
//! "Backends", the `archive` row, and epic #244): copy a factory's cycle
//! history into industry's archive and keep the cursor, so each cycle is
//! copied once.
//!
//! The export runs on the factory's machine as its user, in a directory
//! `mktemp -d` made under `/tmp`, outside its home: `tehas export --json
//! --after <cursor> <tmp>`. tehas writes an export nowhere else, so the
//! machine keeps nothing of the factory once the copy has come down with
//! `incus file pull --recursive` and the temporary directory is removed.
//!
//! The cursor is one line in `<dir>/history/<project>/cursor`, written only
//! after the copy is in place: a run that fails halfway copies those cycles
//! again next time rather than losing them. `tehas export` prints its answer
//! as JSON and names the next cursor in it; an export that found nothing
//! prints no next, and the file stays as it was.
//!
//! Without `[archive] dir` the command stops before it runs anything:
//! [`check_dir`] is what refuses, as `settings` reads that section as
//! optional (AGENTS.md rule 2). The analytics copy of the same job is #58
//! and is not here.

use std::io;
use std::path::{Path, PathBuf};

use crate::create::{Ids, Machine, Runner, Step, as_user, ids, run_steps};

/// What `tehas export` takes as the start when the archive holds no cursor
/// yet (tehas `console/src/export.rs`, `cursor_shaped`).
pub const FIRST_CURSOR: &str = "0-1-1";

/// The factory's history under the archive's directory.
pub fn history_dir(dir: &Path, project: &str) -> PathBuf {
    dir.join("history").join(project)
}

/// The cursor file of `project` in the archive `dir`.
pub fn cursor_path(dir: &Path, project: &str) -> PathBuf {
    history_dir(dir, project).join("cursor")
}

/// The cursor of `project`, or [`FIRST_CURSOR`] when the archive has none:
/// the first run of a factory whose cycles were never copied.
pub fn read_cursor(dir: &Path, project: &str) -> Result<String, String> {
    let path = cursor_path(dir, project);
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let line = text.lines().next().unwrap_or_default().trim().to_owned();
            if line.is_empty() {
                return Err(format!("{}: no cursor on its first line", path.display()));
            }
            Ok(line)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(FIRST_CURSOR.to_owned()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Write `project`'s cursor in `dir`: a temporary file in its own directory,
/// then a rename onto the name. A reader sees the old line or the new one,
/// never half of either.
pub fn write_cursor(dir: &Path, project: &str, cursor: &str) -> Result<(), String> {
    let history = history_dir(dir, project);
    std::fs::create_dir_all(&history).map_err(|e| format!("{}: {e}", history.display()))?;
    let tmp = history.join("cursor.tmp");
    std::fs::write(&tmp, format!("{cursor}\n")).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let path = cursor_path(dir, project);
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

/// The `next` of an export's JSON, or None when it printed none.
pub fn next_cursor(json: &str) -> Result<Option<String>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("tehas export: {e}"))?;
    match v.get("next") {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(cursor)) if !cursor.is_empty() => Ok(Some(cursor.clone())),
        Some(other) => Err(format!("tehas export: next is {other}, not a cursor")),
    }
}

/// Quote one word for the script the step runs.
fn quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// The template `mktemp -d` takes. The name is made on the machine as the
/// factory's user, so a run never writes into another factory's leftover.
const TEMPLATE: &str = "industry-archive.XXXXXXXXXX";

/// One command as the factory's user, whose answer the command needs. The
/// step is what `as_user` builds; `ask` keeps its standard output instead of
/// sending it to the terminal.
fn ask_as_user<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    cwd: &str,
    what: &str,
    cmd: &[&str],
) -> Result<Vec<u8>, String> {
    let step = as_user(m, ids, cwd, what, cmd);
    let out = runner
        .ask(step.program, &step.args)
        .map_err(|e| format!("{what}: {e}"))?;
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    Ok(out.stdout)
}

/// The directory the export goes to, made on the machine outside the
/// factory's home. `mktemp -d` prints the name it made, on standard output:
/// the command is asked, not run, so that line is read instead of printed.
fn make_tmp<R: Runner>(runner: &R, m: &Machine<'_>, ids: Ids) -> Result<String, String> {
    let stdout = ask_as_user(
        runner,
        m,
        ids,
        "/",
        "make a directory for the export",
        &["mktemp", "-d", "--", &format!("/tmp/{TEMPLATE}")],
    )?;
    let tmp = String::from_utf8_lossy(&stdout).trim().to_owned();
    if tmp.is_empty() {
        return Err("make a directory for the export: mktemp printed no name".to_owned());
    }
    Ok(tmp)
}

/// The export's answer, as its command printed it. Asked rather than run:
/// its standard output carries the next cursor, and a step run by `run_steps`
/// sends that output to the terminal, where it is lost and the cursor cannot
/// move. A run that loses the cursor copies the same cycles again, which is
/// safe, and never skips one.
fn export<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tmp: &str,
    cursor: &str,
) -> Result<String, String> {
    let home = m.home();
    // tehas's tools are in the factory's home and its env.sh holds the
    // settings a non-login shell does not get; as_user puts the tools on
    // PATH and this reads the rest.
    let script = format!(
        ". {home}/tehas/env.sh; exec {}/bin/tehas export --json --after {} {}",
        m.current(),
        quote(cursor),
        quote(tmp),
    );
    let stdout = ask_as_user(
        runner,
        m,
        ids,
        &home,
        "export the cycles",
        &["bash", "-c", &script],
    )?;
    String::from_utf8(stdout).map_err(|_| "export the cycles: its answer is not UTF-8".to_owned())
}

/// Remove the export's directory from the machine. Said, and not fatal: the
/// name came from `mktemp -d` in this run, so nothing else writes there and
/// a leftover costs only the space.
fn remove_tmp<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tmp: &str,
    say: &mut impl FnMut(&str),
) {
    let step = as_user(
        m,
        ids,
        "/",
        "remove the export's directory",
        &["rm", "-rf", "--", tmp],
    );
    match runner.ask(step.program, &step.args) {
        Ok(out) if out.ok() => {}
        Ok(out) => say(&format!("{}: {}", step.what, out.failure())),
        Err(e) => say(&format!("{}: {e}", step.what)),
    }
}

/// The copy down, once the export has arrived in `tmp`. The cursor is
/// written after these steps and never before them. The temporary directory
/// is taken off the machine by `remove_tmp`, whichever way this goes: the
/// name is this run's own, made by `mktemp -d` just now.
fn copy_steps(m: &Machine<'_>, tmp: &str, history: &Path) -> Vec<Step> {
    let on_machine = format!("{tmp}/cycles");
    vec![Step::new(
        &format!("copy the cycles to {}", history.display()),
        "incus",
        vec![
            "file".to_owned(),
            "pull".to_owned(),
            "--recursive".to_owned(),
            format!("{}:{on_machine}", m.name),
            history.join("cycles").display().to_string(),
        ],
    )]
}

/// Copy one factory's history into the archive `dir` and keep its cursor.
/// `dir` is `[archive] dir`, and [`check_dir`] has said it is there.
///
/// A failure at the export or the copy leaves the cursor as it was, so the
/// cycles of that run are copied again next time.
pub fn archive<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    dir: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let project = m.name;
    let history = history_dir(dir, project);
    let cursor = read_cursor(dir, project)?;
    // The machine's ids first: with none of them no step below would run,
    // and a factory whose machine is not up is said before its archive is
    // made ready.
    let ids = ids(runner, m).map_err(|e| format!("no running machine: {e}"))?;
    std::fs::create_dir_all(&history).map_err(|e| format!("{}: {e}", history.display()))?;
    let tmp = make_tmp(runner, m, ids)?;
    // Whatever the export or the copy makes of it, the run takes the
    // directory back off the machine: the name is this run's alone.
    let done = export(runner, m, ids, &tmp, &cursor).and_then(|json| {
        let next = next_cursor(&json)?;
        run_steps(runner, &copy_steps(m, &tmp, &history), say)?;
        Ok(next)
    });
    remove_tmp(runner, m, ids, &tmp, say);
    let next = done?;
    match next {
        // The cursor moves only now: the copy is in place, so these cycles
        // will not be asked for again.
        Some(next) => {
            write_cursor(dir, project, &next)?;
            say(&format!("cursor {next}"));
        }
        None => say("nothing new; the cursor stays"),
    }
    Ok(())
}

/// Refuse an archive directory industry cannot write into, before a machine
/// is touched: it must be there and be a directory. `settings` checked only
/// that the path is absolute.
pub fn check_dir(dir: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(dir).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => {
            format!("{}: no archive directory; make it first", dir.display())
        }
        _ => format!("{}: {e}", dir.display()),
    })?;
    if !meta.is_dir() {
        return Err(format!("{}: not a directory", dir.display()));
    }
    Ok(())
}
