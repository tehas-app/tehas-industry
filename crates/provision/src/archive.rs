//! `industry factory archive <project>` (spec `2026-10-17-industry.md`,
//! "Backends", the `archive` row, and epic #244): copy a factory's cycle
//! history into industry's archive and keep the cursor, so each cycle is
//! copied once.
//!
//! The state is `<dir>/history/<project>/cursor`, one line, and
//! `<dir>/history/<project>/cycles`, where the copies land: the cursor names
//! what the factory has already given and is written only after the copy of
//! those cycles is in place. A run that fails halfway copies them again next
//! time rather than losing them. [`cycles_dir`] and [`cursor_path`] are what
//! name that layout, so a reader of the archive (the timer of #244 part 3,
//! the analytics copy of #58) goes through them rather than re-deriving it.
//!
//! `tehas export` writes an export nowhere but the directory it is given —
//! tehas's `console/src/export.rs`, which is also where `cursor_shaped`, the
//! rule [`Cursor`] enforces here, lives. Read at tehas 0.7.1, tehas's version
//! when this command was written: nothing here can ask the installed tehas,
//! and if a release ever writes beside the export its name reaches the
//! `rm -rf` of [`remove_tmp`].
//!
//! The export and `mktemp` are asked quietly, because what matters is their
//! answer and not their progress; the copy and the cleanup are said.

use std::fs::Permissions;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use factory_api::factory::quote;

use crate::analytics;
use crate::create::{Ids, Machine, Runner, Step, as_user_line, ask_as_user, ids, run_steps};

/// What `tehas export` takes as the start when the archive holds no cursor
/// yet: tehas's own start, the `0-1-1` its `cursor_shaped` in
/// `console/src/export.rs` accepts first, read at tehas 0.7.1. tehas is a
/// separate repository and does not publish its start over the factory API,
/// so nothing here can check it against the tehas on the machine: a release
/// that changed its start would silently disagree with this constant, and a
/// fresh factory would ask for the wrong range. The README points here rather
/// than repeating the value.
pub const FIRST_CURSOR: &str = "0-1-1";

/// The directory of the copies, under the project's history.
pub const CYCLES: &str = "cycles";
/// The cursor file, beside the copies.
pub const CURSOR: &str = "cursor";
/// The lock one run of one project holds, in its history directory: the
/// cursor is read and moved by this command alone, so the copy of a cycle
/// happens once only while no second run of the same project is open (the
/// same discipline as millwright's lock). `main.rs` takes it for the run, and
/// the test here holds it to show what a second run meets.
pub const LOCK: &str = "archive.lock";

/// How long a cursor is allowed to be on its line: a cursor is three groups
/// of digits, so this is room to spare. The file is the operator's to read,
/// so it is read narrowly, as `backend::first_line` bounds what it keeps of
/// a command's answer. [`read_cursor_at`] and [`write_cursor_at`] hold this
/// and the directory's mode for every cursor file, the archive's own and
/// `history`'s lines cursor, which sit in one directory and take the same
/// edit by the same hand.
pub const CURSOR_MAX: usize = 64;

/// The mode of a project's history directory, so the cursor and the copies
/// under it are not readable by others.
pub const HISTORY_DIR_MODE: u32 = 0o750;

/// A cursor: three dash-separated groups of digits, the rule
/// [`FIRST_CURSOR`] cites. The type is the point — the cursor is read from a
/// file an operator can edit and reaches the export's shell line, so a
/// string that is not a cursor is refused where it is read rather than by
/// tehas exiting 64.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor(String);

impl Cursor {
    /// The start of a factory's history, from [`FIRST_CURSOR`].
    pub fn first() -> Cursor {
        Cursor(FIRST_CURSOR.to_owned())
    }

    /// The cursor `text`, or why it is not one. The shape is
    /// [`factory_api::cursor_shaped`], the rule tehas itself applies to the
    /// word, so the type and the argument builder accept one set of cursors.
    pub fn parse(text: &str) -> Result<Cursor, String> {
        if factory_api::cursor_shaped(text) {
            Ok(Cursor(text.to_owned()))
        } else {
            Err(format!("{text} is not a cursor"))
        }
    }

    /// What the cursor file holds: the cursor and its line ending.
    fn text(&self) -> String {
        format!("{self}\n")
    }

    /// The cursor quoted for the script the export step runs. The only path
    /// from a cursor to a shell line, so the quoting cannot be skipped by a
    /// caller that builds the command itself.
    fn quoted(&self) -> String {
        quote(&self.0)
    }
}

impl std::fmt::Display for Cursor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// What the export's JSON says: the cursor of the next cycle, absent when the
/// export found nothing. `cycles` is read by nobody here and is not demanded,
/// so an answer that counts its cycles is accepted and one that does not is
/// not refused. Bound to a type rather than read out of a `serde_json::Value`,
/// so an answer that is not an object with that field fails here.
#[derive(serde::Deserialize)]
struct Export {
    next: Option<String>,
}

/// The factory's history under the archive's directory. A factory's name is
/// what callers pass, so a name that is not one keeps the project out of the
/// path rather than composing a directory outside the archive: the same
/// refusal as `create`'s `Scratch::new`.
pub fn history_dir(dir: &Path, project: &str) -> PathBuf {
    let name = if settings::is_name(project) {
        project
    } else {
        "-"
    };
    dir.join("history").join(name)
}

/// Where the copies of `project`'s cycles land.
pub fn cycles_dir(dir: &Path, project: &str) -> PathBuf {
    history_dir(dir, project).join(CYCLES)
}

/// The cursor file of `project` in the archive `dir`.
pub fn cursor_path(dir: &Path, project: &str) -> PathBuf {
    history_dir(dir, project).join(CURSOR)
}

/// The cursor of `project`, or [`Cursor::first`] when the archive has none:
/// the first run of a factory whose cycles were never copied. A file whose
/// line is not a cursor is refused here, where it is read, and not by tehas
/// exiting 64 on the export: the operator's mistake is an editor left open on
/// this path, so the name said is this path's.
fn read_cursor(dir: &Path, project: &str) -> Result<Cursor, String> {
    read_cursor_at(&cursor_path(dir, project))
}

/// The cursor on the first line of `path`, or [`Cursor::first`] when the file
/// is not there: the one way any cursor file is read, so the length bound
/// above is a rule of this module and not of a caller that happened to
/// remember it. A file whose line is not a cursor is refused here, where it
/// is read, and not by tehas exiting 64 on the export: the operator's mistake
/// is an editor left open on this path, so the name said is this path's.
pub fn read_cursor_at(path: &Path) -> Result<Cursor, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let line = text.lines().next().unwrap_or_default().trim();
            if line.is_empty() {
                return Err(format!("{}: no cursor on its first line", path.display()));
            }
            if line.len() > CURSOR_MAX {
                return Err(format!(
                    "{}: its cursor is longer than {CURSOR_MAX} characters",
                    path.display()
                ));
            }
            Cursor::parse(line).map_err(|e| format!("{}: {e}", path.display()))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Cursor::first()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Write `project`'s cursor in `dir`: a file of this process alone at mode
/// 600, then a rename onto the name. A reader sees the old line or the new
/// one, never half of either, and two runs of one project never stage into
/// the same file. `main.rs` holds this project's archive lock for the whole
/// run, so no second writer is here today; the unique name is what makes the
/// promise need no such assumption.
fn write_cursor(dir: &Path, project: &str, cursor: &Cursor) -> Result<(), String> {
    write_cursor_at(&history_dir(dir, project), CURSOR, cursor)
}

/// Write `cursor` to `name` in `history`: the directory made and put at
/// [`HISTORY_DIR_MODE`], the file replaced whole at mode 600. A reader sees
/// the old line or the new one, never half of either.
pub fn write_cursor_at(history: &Path, name: &str, cursor: &Cursor) -> Result<(), String> {
    std::fs::create_dir_all(history).map_err(|e| format!("{}: {e}", history.display()))?;
    set_mode(history, HISTORY_DIR_MODE)?;
    let path = history.join(name);
    settings::write_atomic(&path, cursor.text().as_bytes(), 0o600)
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The mode of `path`, said rather than failed: an archive on a filesystem
/// that cannot take a mode still holds its copies.
pub fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    std::fs::set_permissions(path, Permissions::from_mode(mode))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The `next` of an export's JSON, or None when it printed none. A `next`
/// that is not a cursor is refused rather than kept: it would be asked for
/// as the start of the next run.
fn next_cursor(json: &str) -> Result<Option<Cursor>, String> {
    let answer: Export = serde_json::from_str(json).map_err(|e| format!("tehas export: {e}"))?;
    match answer.next {
        None => Ok(None),
        Some(next) => Cursor::parse(&next)
            .map(Some)
            .map_err(|e| format!("tehas export: next {e}")),
    }
}

/// The template `mktemp -d` takes. The name is made on the machine as the
/// factory's user, so a run never writes into another factory's leftover.
const TEMPLATE: &str = "industry-archive.XXXXXXXXXX";

/// The prefix of the name [`TEMPLATE`] makes, and so the only shape the
/// answer of `mktemp` may have: the same name later names what the run
/// deletes on the machine.
const TMP_PREFIX: &str = "/tmp/industry-archive.";
/// Where the name `mktemp` made begins, just after the directory and the
/// dot: nothing below the run's own directory is believed, so an answer that
/// names a path it did not make stops the run before the `rm -rf`.
const TEMP_PREFIX_FROM: usize = TMP_PREFIX.len();

/// The directory the export goes to, made on the machine outside the
/// factory's home. `mktemp -d` prints the name it made, on standard output:
/// the command is asked, not run, so that line is read instead of printed.
/// The answer is believed only in the shape this run's template can make,
/// because everything below trusts it as the path to remove.
fn make_tmp<R: Runner>(runner: &R, m: &Machine<'_>, ids: Ids) -> Result<String, String> {
    let stdout = ask_as_user(
        runner,
        m,
        ids,
        "/",
        "make a directory for the export",
        &["mktemp", "-d", "--", &format!("/tmp/{TEMPLATE}")],
    )?;
    let text = String::from_utf8(stdout)
        .map_err(|_| "make a directory for the export: its answer is not UTF-8".to_owned())?;
    let mut lines = text.lines();
    let tmp = lines
        .next()
        .ok_or("make a directory for the export: mktemp printed no name")?;
    if lines.next().is_some() {
        return Err(
            "make a directory for the export: mktemp printed more than one name".to_owned(),
        );
    }
    if !tmp.starts_with(TMP_PREFIX) || tmp[TEMP_PREFIX_FROM..].contains('/') {
        return Err(format!(
            "make a directory for the export: mktemp printed {tmp}, not a name under {TMP_PREFIX}"
        ));
    }
    Ok(tmp.to_owned())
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
    cursor: &Cursor,
) -> Result<String, String> {
    let home = m.home();
    // tehas's tools are in the factory's home and its env.sh holds the
    // settings a non-login shell does not get; as_user puts the tools on
    // PATH and this reads the rest.
    let script = crate::backend::tehas_script(
        &m.home(),
        &format!("export --json --after {} {}", cursor.quoted(), quote(tmp)),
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
/// name came from `mktemp -d` in this run and [`make_tmp`] refused any other,
/// so nothing else writes there and a leftover costs only the space. Run
/// rather than asked: its answer is not wanted, and `rm` of a tree this run
/// copied down should not be buffered.
fn remove_tmp<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tmp: &str,
    say: &mut impl FnMut(&str),
) {
    let what = "remove the export's directory";
    let line = as_user_line(m, ids, "/", &["rm", "-rf", "--", tmp]);
    match runner.run(line.program, &line.args) {
        Ok(out) if out.ok() => {}
        Ok(out) => say(&format!("{what}: {}", out.failure())),
        Err(e) => say(&format!("{what}: {e}")),
    }
}

/// `timeout` bounds the copy down: `incus file pull` has no limit of its
/// own, so a pull that stalls would hold the run open with no word said, as
/// `create`'s `BOOT_ASK` bounds its execs. Generous on purpose: what is
/// copied is what the export just wrote, and an unfinished copy only costs
/// the cycles of the next run. The timeout wraps `incus` itself, so the
/// argument list after the two timeout flags is the `file pull` and nothing
/// else.
const COPY_ASK: &str = "4h";
/// How `timeout` ends the copy: TERM, then KILL.
const COPY_KILL: &str = "--kill-after=30s";
/// The bound the step carries for the copy: what [`COPY_ASK`] and
/// [`COPY_KILL`] can take, and 30 s more, so the runner ends the
/// `timeout` only after `timeout` has ended the copy, the way a post
/// waits past curl's `--max-time` ([`crate::analytics::POST_MAX_TIME`]).
/// A run without a bound of its own waits the bound on a run, which a
/// copy this size outruns: keep this past `COPY_ASK` and `COPY_KILL`.
const COPY_BOUND: Duration = Duration::from_secs(4 * 60 * 60 + 30 + 30);
/// The program the bounded copy runs.
const INCUS: &str = "incus";

/// The copy down, once the export has arrived in `tmp`: one `incus file pull`
/// of the whole export, so a copy that fails costs the batch again rather
/// than resuming. The cursor is written after these steps and never before
/// them.
fn copy_steps(m: &Machine<'_>, tmp: &str, history: &Path) -> Vec<Step> {
    let dest = history.join(CYCLES);
    vec![pull_step(
        &format!("copy the cycles to {}", history.display()),
        m,
        &format!("{tmp}/{CYCLES}"),
        &dest,
        true,
    )]
}

/// One bounded `incus file pull` of `on_machine` into `dest`. incus names a
/// file of an instance as `<instance>/<path>`; `<name>:` would be a remote.
fn pull_step(what: &str, m: &Machine<'_>, on_machine: &str, dest: &Path, recursive: bool) -> Step {
    let src = format!("{}{on_machine}", m.name);
    let dest = dest.display().to_string();
    // `timeout` runs `incus`, so its flags come first and the pull follows:
    // one argument list, built the way every other incus step is built.
    let mut pull: Vec<&str> = vec!["file", "pull"];
    if recursive {
        pull.push("--recursive");
    }
    pull.extend([src.as_str(), dest.as_str()]);
    let args = std::iter::once(COPY_KILL)
        .chain(std::iter::once(COPY_ASK))
        // The program `timeout` runs, named as the first word of what it is
        // given: `create`'s boot step wraps `incus` the same way.
        .chain(std::iter::once(INCUS))
        .chain(pull)
        .map(str::to_owned)
        .collect();
    // The step carries a bound of its own: the copy is one of the runs
    // that mean to outlast the bound on a run, and the runner should end
    // `timeout` only after `timeout` has ended the copy.
    Step::new(what, "timeout", args).within(COPY_BOUND)
}

/// The file the analytics copy writes, in the run's own directory.
const ANALYTICS_FILE: &str = "analytics.db";

/// Fetch the factory's analytics into `<dir>/analytics/pending/`, after the
/// copy, through the run's directory `tmp`. A factory whose `tehas api`
/// does not name [`analytics::FEATURE`], or whose analytics are off (exit
/// [`analytics::SETTINGS`] with [`analytics::SAYS_OFF`] on standard error),
/// is skipped and said. Anything else that keeps the copy from arriving is
/// an error, another 78 among them: `upgrade` stops on it. The copy lands
/// under a partial name and is renamed only once whole, so a post never
/// sends half a file.
fn fetch_analytics<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tmp: &str,
    dir: &Path,
    now: u64,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let home = m.home();
    let api = ask_as_user(
        runner,
        m,
        ids,
        &home,
        "ask what the factory speaks",
        &[
            "bash",
            "-c",
            &crate::backend::tehas_script(&m.home(), "api --json"),
        ],
    )?;
    let api = std::str::from_utf8(&api)
        .ok()
        .and_then(|t| factory_api::Api::parse(t.trim()).ok())
        .ok_or("ask what the factory speaks: tehas api printed no answer this reads")?;
    if !api.has(analytics::FEATURE) {
        say("analytics: the factory's tehas has no analytics; not copied");
        return Ok(());
    }
    let on_machine = format!("{tmp}/{ANALYTICS_FILE}");
    let what = "copy the analytics";
    let line = as_user_line(
        m,
        ids,
        &home,
        &[
            "bash",
            "-c",
            &crate::backend::tehas_script(
                &m.home(),
                &format!("analytics copy --to {} --json", quote(&on_machine)),
            ),
        ],
    );
    let out = runner
        .ask(line.program, &line.args)
        .map_err(|e| format!("{what}: {e}"))?;
    if out.status == Some(analytics::SETTINGS) {
        if out.stderr.contains(analytics::SAYS_OFF) {
            say("analytics: off on the factory; not copied");
            return Ok(());
        }
        return Err(format!(
            "{what}: {}: the factory's settings are missing or malformed, or \
             its analytics are off and it did not say so as this reads; \
             `tehas analytics report` as the factory's user says which",
            out.failure()
        ));
    }
    if !out.ok() {
        return Err(format!("{what}: {}", out.failure()));
    }
    let pending = analytics::pending_dir(dir);
    analytics::make_dir(&pending)?;
    let name = analytics::pending_name(m.name, now);
    let part = pending.join(format!("{name}.part"));
    let whole = pending.join(&name);
    let pull = pull_step(
        &format!("copy the analytics to {}", whole.display()),
        m,
        &on_machine,
        &part,
        false,
    );
    if let Err(e) = run_steps(runner, &[pull], say) {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, &whole).map_err(|e| format!("{}: {e}", whole.display()))?;
    let mut state = analytics::read_state(dir, m.name)?;
    state.fetched = Some(now);
    analytics::write_state(dir, m.name, &state)?;
    say(&format!("analytics: copied to {}", whole.display()));
    Ok(())
}

/// The export and the copy of one run, in the order that keeps the promise:
/// the cursor of the export's answer is returned only once the copy has come
/// down, so a caller that writes it cannot move past cycles it does not hold.
///
/// What a failed pull leaves under `cycles` is not claimed to be whole:
/// `incus file pull` has no resume and this does not check completeness
/// after it, so the guarantee is that a failure asks for the same cycles
/// again, not that a partial tree never appears.
fn export_and_copy<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tmp: &str,
    cursor: &Cursor,
    history: &Path,
    say: &mut impl FnMut(&str),
) -> Result<Option<Cursor>, String> {
    let json = export(runner, m, ids, tmp, cursor)?;
    let next = next_cursor(&json)?;
    run_steps(runner, &copy_steps(m, tmp, history), say)?;
    Ok(next)
}

/// Copy one factory's history into the archive `dir` and keep its cursor,
/// then fetch its analytics and send the waiting copies to the warehouse
/// (`post`, None without `[warehouse]`). `dir` is `[archive] dir`, and
/// [`check_dir`] has said it is there. `now` names the analytics copy.
///
/// The export and the copy are one step of the run, and the temporary
/// directory comes off the machine whichever way they went: the name is this
/// run's own, made by `mktemp -d` just now. A failure at either leaves the
/// cursor as it was, so those cycles are copied again next time, and no
/// analytics are fetched. A fetch of the analytics that fails is the run's
/// failure too, after the cursor has moved. The post never fails the run:
/// a copy the warehouse did not take waits for the next one.
pub fn archive<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    dir: &Path,
    now: u64,
    post: Option<&analytics::Post<'_>>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let project = m.name;
    // The machine's ids first: with none of them no step below would run,
    // and a factory whose machine is not up is said before its archive is
    // made ready.
    let ids = ids(runner, m).map_err(|e| format!("no running machine: {e}"))?;
    let cursor = read_cursor(dir, project)?;
    let history = history_dir(dir, project);
    std::fs::create_dir_all(&history).map_err(|e| format!("{}: {e}", history.display()))?;
    set_mode(&history, HISTORY_DIR_MODE)?;
    let tmp = make_tmp(runner, m, ids)?;
    let done = export_and_copy(runner, m, ids, &tmp, &cursor, &history, say);
    let fetched = match &done {
        Ok(_) => fetch_analytics(runner, m, ids, &tmp, dir, now, say),
        Err(_) => Ok(()),
    };
    remove_tmp(runner, m, ids, &tmp, say);
    match done? {
        // The cursor moves only now: the copy is in place, so these cycles
        // will not be asked for again.
        Some(next) => {
            write_cursor(dir, project, &next)?;
            say(&format!("cursor {next}"));
        }
        None => say("nothing new; the cursor stays"),
    }
    // What waits from earlier runs goes too when this run's fetch failed.
    analytics::send(runner, dir, project, post, say);
    fetched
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

/// Take the lock one run of `project` holds, making its history directory
/// first: on a factory never archived the directory is not there yet, and
/// the lock is the first thing a run writes.
pub fn lock(dir: &Path, project: &str) -> Result<settings::Held, settings::Locked> {
    let history = history_dir(dir, project);
    std::fs::create_dir_all(&history)
        .map_err(|e| settings::Locked::Failed(format!("{}: {e}", history.display())))?;
    set_mode(&history, HISTORY_DIR_MODE).map_err(settings::Locked::Failed)?;
    settings::lock_as(&history, LOCK)
}

/// What a run of the archive job needs besides the machine: `[archive]
/// dir`, checked, and the warehouse's URL and key when `[warehouse]` is set.
/// `factory archive` and `factory upgrade` both make it before they touch a
/// machine. Not `Debug`: it holds the key.
pub struct Job {
    pub dir: PathBuf,
    warehouse: Option<(String, String)>,
}

/// Why a [`Job`] could not be made.
#[derive(Debug, PartialEq, Eq)]
pub enum Unready {
    /// A setting or secret industry cannot use: the commands exit 78.
    Settings(String),
    /// The archive directory is not one industry can write into.
    Failed(String),
}

impl Job {
    /// The job of these settings, or None without `[archive]`. A directory
    /// that is not there fails before the key is read, as the command did.
    pub fn new(
        settings: &settings::Settings,
        secrets: Option<&Path>,
    ) -> Result<Option<Job>, Unready> {
        let Some(archive) = settings.archive.as_ref() else {
            return Ok(None);
        };
        check_dir(&archive.dir).map_err(Unready::Failed)?;
        // The key before the machine: a warehouse with no key is a missing
        // setting (AGENTS.md rule 2).
        let warehouse = match settings.warehouse.as_ref() {
            None => None,
            Some(w) => Some((
                w.url.clone(),
                analytics::key(secrets).map_err(Unready::Settings)?,
            )),
        };
        Ok(Some(Job {
            dir: archive.dir.clone(),
            warehouse,
        }))
    }

    /// The warehouse's post, None without `[warehouse]`.
    pub fn post(&self) -> Option<analytics::Post<'_>> {
        self.warehouse
            .as_ref()
            .map(|(url, key)| analytics::Post { url, key })
    }
}
