//! `industry factory archive <project>` (spec `2026-10-17-industry.md`,
//! "Backends", the `archive` row, and epic #244): copy a factory's cycle
//! history into industry's archive and keep the cursor, so each cycle is
//! copied once.
//!
//! The state is `<dir>/history/<project>/cursor`, one line, and
//! `<dir>/history/<project>/cycles`, where the copies land: the cursor names
//! what the factory has already given and is written only after the copy of
//! those cycles is in place. A run that fails halfway copies them again next
//! time rather than losing them. A copy arrives in a folder of its run's own
//! and moves into `cycles` once it is looked at ([`arrival`]). [`cycles_dir`]
//! and [`cursor_path`] are what name that layout, so a reader of the archive
//! (the timer of #244 part 3, the analytics copy of #58) goes through them
//! rather than re-deriving it.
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

use std::collections::BTreeSet;
use std::fs::{File, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt, lchown};
use std::path::{Path, PathBuf};
use std::time::Duration;

use factory_api::factory::quote;

use crate::analytics;
use crate::bounds::STEP_BOUND;
use crate::create::{Ids, Machine, Runner, ask_as_user, ended_at, ids, streamed};
use crate::disk::{self, parse_df};
use crate::machines::{
    Ended, GuestPath, HISTORY_MAX, HostPath, Keep, MachineHost, Machines, Run, Version,
};

mod arrival;
mod stores;
mod watch;

use arrival::{Arrival, Kind};
use stores::Verdict;
pub use watch::ROOM_LEFT;

/// What `tehas export --after` is given when the archive holds no cursor yet:
/// every line of the factory's history comes after it. `--after` cannot be
/// left out. A cursor of three numbers is compared by the third alone, the
/// line's place in the store, which begins at 1 and may not be written as 0,
/// so none of them names a place before the first line. tehas still reads the
/// older cursor of two numbers, and compares it by the time of the end and
/// then the issue: this one is before every line that ended after 1970 began.
/// Read at each tehas from [`factory_api::LOWEST`] to v2.4.0-alpha.2.
///
/// It is the one cursor of two numbers here. [`Cursor::parse`] refuses it, as
/// it does any other, so it is never read from a cursor file or written to
/// one. The README points here rather than repeating the value.
pub const FIRST_CURSOR: &str = "0-1";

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

/// The lowest Incus client that copies a factory's history. It is the copy's
/// own: the lowest Incus of a host is init's question.
const COPIES_FROM: Version = Version { major: 7, minor: 7 };

/// How long a cursor is allowed to be on its line: a cursor is three groups
/// of digits, so this is room to spare. The file is the operator's to read,
/// so it is read narrowly, as `first_line` bounds what it keeps of
/// a command's answer.
pub const CURSOR_MAX: usize = 64;

/// The mode of a project's history directory, so the cursor and the copies
/// under it are not readable by others.
pub const HISTORY_DIR_MODE: u32 = 0o750;

/// A cursor: three dash-separated groups of digits, or [`FIRST_CURSOR`], which
/// [`Cursor::first`] alone makes. The type is the point — the cursor is read from a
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
            Err(format!("{} is not a cursor", bounded::word(text)))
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
    let path = &cursor_path(dir, project);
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

/// The user and the group that a file belongs to, by their numbers.
pub(crate) type Owner = (u32, u32);

/// Who owns the folder `at`.
pub(crate) fn owner(at: &Path) -> Result<Owner, String> {
    std::fs::metadata(at)
        .map(|m| (m.uid(), m.gid()))
        .map_err(|e| format!("{}: {e}", at.display()))
}

/// Give `at` to `owner`: what a run of root's leaves in the archive is then
/// the user's whose timer works there next. Any other user may give nothing
/// away, and what it made stays its own.
pub(crate) fn give(at: &Path, owner: Owner) -> Result<(), String> {
    match lchown(at, Some(owner.0), Some(owner.1)) {
        Err(e) if e.kind() != io::ErrorKind::PermissionDenied => {
            Err(format!("{}: {e}", at.display()))
        }
        _ => Ok(()),
    }
}

/// The folder `at` and those above it, each one made here given to the owner
/// of the folder it stands in.
pub(crate) fn make_folder(at: &Path) -> Result<(), String> {
    if at.is_dir() {
        return Ok(());
    }
    let up = at.parent().unwrap_or(at);
    if up != at {
        make_folder(up)?;
    }
    match std::fs::create_dir(at) {
        Ok(()) => give(at, owner(up)?),
        Err(_) if at.is_dir() => Ok(()),
        Err(e) => Err(format!("{}: {e}", at.display())),
    }
}

/// Replace the file `name` of `folder` whole at mode 600, the file its
/// folder's owner's as [`give`] has it.
pub(crate) fn write_in(folder: &Path, name: &str, text: &[u8]) -> Result<(), String> {
    let path = folder.join(name);
    let mode = 0o600;
    match files::write_atomic_owned(&path, text, mode, owner(folder)?) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            settings::write_atomic(&path, text, mode)
        }
        done => done,
    }
    .map_err(|e| format!("{}: {e}", path.display()))
}

/// Write `project`'s cursor in `dir`, its history directory made and put at
/// [`HISTORY_DIR_MODE`]: a file of this process alone at mode 600, then a
/// rename onto the name. A reader sees the old line or the new one, never
/// half of either, and two runs of one project never stage into the same
/// file. `main.rs` holds this project's archive lock for the whole run, so
/// no second writer is here today; the unique name is what makes the promise
/// need no such assumption.
fn write_cursor(dir: &Path, project: &str, cursor: &Cursor) -> Result<(), String> {
    let history = &history_dir(dir, project);
    make_folder(history)?;
    set_mode(history, HISTORY_DIR_MODE)?;
    write_in(history, CURSOR, cursor.text().as_bytes())
}

/// The mode of `path`, said rather than failed: an archive on a filesystem
/// that cannot take a mode still holds its copies.
pub(crate) fn set_mode(path: &Path, mode: u32) -> Result<(), String> {
    std::fs::set_permissions(path, Permissions::from_mode(mode))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Flush `path`, a file or a folder, to the device. An archive on a
/// filesystem that cannot take a sync is answered as any other failure of the
/// write is.
pub(crate) fn sync(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

/// The `next` of the export's answer (`stdout`, read by factory-api's
/// [`factory_api::Export`]), or None when it copied nothing: tehas then gives
/// back `asked`, the cursor it was asked from. Any other `next` that is not a
/// cursor is refused rather than kept: it would be asked for as the start of
/// the next run.
fn next_cursor(stdout: &[u8], asked: &Cursor) -> Result<Option<Cursor>, String> {
    let answer = factory_api::Export::read("tehas export", stdout)?;
    if answer.next == asked.0 {
        return Ok(None);
    }
    Cursor::parse(&answer.next)
        .map(Some)
        .map_err(|e| format!("tehas export: next {e}"))
}

/// The template `mktemp -d` takes. The name is made on the machine as the
/// factory's user, so a run never writes into another factory's leftover.
const TEMPLATE: &str = "industry-archive.XXXXXXXXXX";

/// The prefix of the name [`TEMPLATE`] makes, and so the only shape the
/// answer of `mktemp` may have: the same name later names what the run
/// deletes on the machine. It is on the machine's disk: `/tmp` there is of its
/// memory, which an export of gigabytes would take from the running cycles.
const TMP_PREFIX: &str = "/var/tmp/industry-archive.";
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
        &["mktemp", "-d", "--", &format!("/var/tmp/{TEMPLATE}")],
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
    // Lines name it as it is, so it is one word.
    let name = bounded::word(tmp);
    if !tmp.starts_with(TMP_PREFIX) || tmp[TEMP_PREFIX_FROM..].contains('/') || name != tmp {
        return Err(format!(
            "make a directory for the export: mktemp printed {name}, not a name under {TMP_PREFIX}"
        ));
    }
    Ok(tmp.to_owned())
}

/// Take the directories away that runs which were cut left on the machine, as
/// the factory's user: only a name [`TEMPLATE`] makes, of that user, that is
/// older than [`EXPORT_BOUND`], when an export that writes there has ended.
/// `/tmp` is where earlier releases made theirs. `find` prints each one it
/// takes, on the terminal; a failure is said, and never fatal.
fn remove_left<R: Runner>(runner: &R, m: &Machine<'_>, ids: Ids, say: &mut impl FnMut(&str)) {
    let what = "remove what cut runs left on the machine";
    let (uid, older) = (
        ids.uid.to_string(),
        format!("+{}", EXPORT_BOUND.as_secs() / 60),
    );
    let cmd = [
        "find",
        "/var/tmp",
        "/tmp",
        "-mindepth",
        "1",
        "-maxdepth",
        "1",
        "-regextype",
        "posix-extended",
        "-type",
        "d",
        "-user",
        &uid,
        "-regex",
        r"(/var)?/tmp/industry-archive\.[A-Za-z0-9]{10}",
        "-mmin",
        &older,
        "-printf",
        r"remove %p, left by a run that was cut\n",
        "-exec",
        "rm",
        "-rf",
        "--",
        "{}",
        "+",
    ];
    let run = match m.user_run(ids, "/", &cmd) {
        Ok(run) => streamed(run, STEP_BOUND),
        Err(e) => return say(&format!("{what}: {e}")),
    };
    match m.exec(runner, &run) {
        Ok(ran) if ran.ended.ok() => {}
        Ok(ran) => say(&format!("{what}: {}", ran.failure())),
        Err(e) => say(&format!("{what}: {e}")),
    }
}

/// The bound on an export. tehas masks and writes the logs and transcripts of
/// each cycle, which for a long history takes far longer than a question. One
/// that still runs after two hours is ended, in the machine a little before
/// ([`ended_at`]): left running there it would write on into the directory
/// that [`remove_tmp`] takes away.
pub const EXPORT_BOUND: Duration = Duration::from_secs(2 * 60 * 60);

/// The export's answer, as its command printed it. Asked rather than run:
/// its standard output carries the next cursor, and a step run by `run_steps`
/// sends that output to the terminal, where it is lost and the cursor cannot
/// move. A run that loses the cursor copies the same cycles again, which is
/// safe, and never skips one.
///
/// It goes to `to`, which it makes itself where it is not there, in the run's
/// directory `tmp`. There it is watched in the machine ([`watch`]): one that
/// takes the room the disk must keep is ended, and is a failure.
fn export<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    (tmp, to): (&str, &str),
    cursor: &Cursor,
    say: &mut impl FnMut(&str),
) -> Result<Vec<u8>, String> {
    let what = "export the cycles";
    say(&format!(
        "{what} on the machine; this may take up to {} hours",
        EXPORT_BOUND.as_secs() / 3600
    ));
    let args = format!("export --json --after {} {}", cursor.quoted(), quote(to));
    let failed = |e: String| format!("{what}: {e}");
    let home = m.home();
    let line = crate::incus::factory::tehas_script(&home, &args);
    let cmd = ["bash", "-c", watch::WATCH, "watch", tmp, &line];
    let run = Run {
        keep: Keep::UpTo(HISTORY_MAX),
        ..ended_at(m.user_run(ids, &home, &cmd).map_err(failed)?, EXPORT_BOUND)
    };
    let ran = m.exec(runner, &run).map_err(failed)?;
    watch::answer(ran, say).map_err(failed)
}

/// `tehas <args>` as the factory's user, its answer read to [`HISTORY_MAX`]
/// since it holds the lines of the history. `args` is a part of a shell line.
fn tehas_run(m: &Machine<'_>, ids: Ids, args: &str) -> Result<Run, String> {
    let home = m.home();
    // tehas's tools are in the factory's home and its env.sh holds the
    // settings a non-login shell does not get; as_user puts the tools on
    // PATH and this reads the rest.
    let script = crate::incus::factory::tehas_script(&home, args);
    Ok(Run {
        keep: Keep::UpTo(HISTORY_MAX),
        ..m.user_run(ids, &home, &["bash", "-c", &script])?
    })
}

/// Remove the export's directory from the machine. Said, and not fatal: the
/// name came from `mktemp -d` in this run and [`make_tmp`] refused any other,
/// so nothing else writes there and a leftover costs only the space. Run
/// rather than asked, its output on the terminal, within [`STEP_BOUND`]: its
/// answer is not wanted, and `rm` of a tree this run copied down should not
/// be buffered.
fn remove_tmp<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tmp: &str,
    say: &mut impl FnMut(&str),
) {
    let what = "remove the export's directory";
    let run = match m.user_run(ids, "/", &["rm", "-rf", "--", tmp]) {
        Ok(run) => streamed(run, STEP_BOUND),
        Err(e) => return say(&format!("{what}: {e}")),
    };
    match m.exec(runner, &run) {
        Ok(ran) if ran.ended.ok() => {}
        Ok(ran) => say(&format!("{what}: {}", ran.failure())),
        Err(e) => say(&format!("{what}: {e}")),
    }
}

/// The bound on a copy down: a pull has no limit of its own, so one that
/// stalls would hold the run open with no word said. Generous on purpose:
/// what is copied is what the export just wrote, and an unfinished copy
/// only costs the cycles of the next run. A copy past it may have happened
/// in part.
pub const COPY_BOUND: Duration = Duration::from_secs(4 * 60 * 60);

/// What the machine says of the room that a copy of `$1` takes, two counts of
/// KiB: as it lies there, where a file takes whole blocks, and by what its
/// files hold, which is more where that disk packs them.
const SIZE: &str = r#"du -lsk -- "$1" && du -lsk --apparent-size -- "$1""#;

/// The bytes a copy of `on_machine` takes on the host.
fn size_of<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    on_machine: &str,
) -> Result<u64, String> {
    let what = "read its size on the machine";
    let run = m.user_run(ids, "/", &["sh", "-c", SIZE, "size", on_machine]);
    let run = run.map_err(|e| format!("{what}: {e}"))?;
    let du = m.ask_in(runner, what, &ended_at(run, STEP_BOUND))?;
    let text = String::from_utf8_lossy(&du);
    let counts: Option<Vec<u64>> = text
        .lines()
        .map(|l| {
            l.split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()?
                .checked_mul(1024)
        })
        .collect();
    match counts.as_deref() {
        Some([lies, holds]) => Ok(*lies.max(holds)),
        _ => Err(format!("{what}: du printed no two counts")),
    }
}

/// Refuse a copy of `on_machine` into the host's folder `into` that would take
/// the room which is to stay free there. An export has just left as much on
/// the machine's disk, and by default that disk and the archive's are one.
fn room_here<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    on_machine: &str,
    into: &Path,
) -> Result<(), String> {
    let bytes = size_of(runner, m, ids, on_machine)?;
    let at = into.display().to_string();
    let what = format!("read the free room of {at}");
    let args = ["-Pk", "--", &at].map(str::to_owned);
    let free = disk::ask(runner, "df", &args)
        .and_then(|df| parse_df(&at, &df))
        .map_err(|e| format!("{what}: {e}"))?
        .free;
    match watch::no_room_for(bytes, free) {
        Some(why) => Err(format!(
            "not begun, since it would fill the disk of the archive: {why}. Make room on that \
             disk, then run this again"
        )),
        None => Ok(()),
    }
}

/// One copy down of `on_machine`, or with `tree` the directory, to `dest`,
/// said as a step is: once, before it runs. It is begun only where the host
/// has the room for it ([`room_here`]); one that others leave no room for
/// while it runs ends by that, and is a failure as any other.
fn copy_down<R: Runner>(
    runner: &R,
    (m, ids): (&Machine<'_>, Ids),
    what: &str,
    on_machine: &str,
    dest: &Path,
    tree: bool,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    say(what);
    let failed = |e: String| format!("{what}: {e}");
    let t = m.target().map_err(failed)?;
    let from = GuestPath::new(on_machine).map_err(|e| failed(e.to_string()))?;
    let to = HostPath::new(dest).map_err(|e| failed(e.to_string()))?;
    room_here(runner, m, ids, on_machine, dest.parent().unwrap_or(dest)).map_err(failed)?;
    runner
        .machines()
        .pull(&t, &from, &to, tree, COPY_BOUND)
        .map_err(|f| failed(f.to_string()))
}

/// The copy down, once the export has arrived in `tmp`: one pull of the
/// whole export into the run's own folder ([`Arrival`]), then its move into
/// `history`'s cycles, which are in one folder first
/// ([`arrival::one_layout`]). A copy that fails costs the batch again rather
/// than resuming. The cursor is written after the move and never before, and
/// the copy is on the disk by then: one sync for each file and folder of this
/// run's copy, and one for each folder of the history that took one.
fn copy_cycles<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tmp: &str,
    history: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let what = format!("copy the cycles to {}", history.display());
    let failed = |e: String| format!("{what}: {e}");
    arrival::one_layout(history, say).map_err(failed)?;
    let fresh = Arrival::new(history, say).map_err(failed)?;
    let on_machine = format!("{tmp}/{CYCLES}");
    copy_down(
        runner,
        (m, ids),
        &what,
        &on_machine,
        &fresh.target(),
        true,
        say,
    )?;
    fresh.put_in(history).map_err(failed)
}

/// The file the analytics copy writes, in the run's own directory.
const ANALYTICS_FILE: &str = "analytics.db";

/// What the factory's tehas speaks, its `tehas api`.
fn ask_api<R: Runner>(runner: &R, m: &Machine<'_>, ids: Ids) -> Result<factory_api::Api, String> {
    let args = factory_api::factory::api_args().join(" ");
    let script = crate::incus::factory::tehas_script(&m.home(), &args);
    let what = "ask what the factory speaks";
    let api = ask_as_user(runner, m, ids, &m.home(), what, &["bash", "-c", &script])?;
    factory_api::Api::read("tehas api", &api)
        .map_err(|_| format!("{what}: tehas api printed no answer this reads"))
}

/// Fetch the factory's analytics into `<dir>/analytics/copies/`, after the
/// copy, through the run's directory `tmp`. A factory whose `tehas api`
/// does not name [`analytics::FEATURE`], or whose analytics are off (exit
/// [`analytics::SETTINGS`] with [`analytics::SAYS_OFF`] on standard error),
/// is skipped and said. Anything else that keeps the copy from arriving is
/// an error, another 78 among them: `upgrade` stops on it. The copy lands
/// under a partial name and is renamed only once whole and a plain file, so a
/// reader of the folder never finds half a file under a copy's name. Answers
/// whether a copy came.
fn fetch_analytics<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    api: &factory_api::Api,
    (tmp, dir): (&str, &Path),
    now: u64,
    say: &mut impl FnMut(&str),
) -> Result<bool, String> {
    let home = m.home();
    if !api.has(analytics::FEATURE) {
        say("analytics: the factory's tehas has no analytics; not copied");
        return Ok(false);
    }
    let on_machine = format!("{tmp}/{ANALYTICS_FILE}");
    let what = "copy the analytics";
    let run = m
        .user_run(
            ids,
            &home,
            &[
                "bash",
                "-c",
                &crate::incus::factory::tehas_script(
                    &m.home(),
                    &format!("analytics copy --to {} --json", quote(&on_machine)),
                ),
            ],
        )
        .map_err(|e| format!("{what}: {e}"))?;
    let ran = m.exec(runner, &run).map_err(|e| format!("{what}: {e}"))?;
    if ran.ended == Ended::Exit(analytics::SETTINGS) {
        if ran.said.contains(analytics::SAYS_OFF) {
            say("analytics: off on the factory; not copied");
            return Ok(false);
        }
        return Err(format!(
            "{what}: {}: the factory's settings are missing or malformed, or \
             its analytics are off and it did not say so as this reads; \
             `tehas analytics` as the factory's user says which",
            ran.failure()
        ));
    }
    if !ran.ended.ok() {
        return Err(format!("{what}: {}", ran.failure()));
    }
    let copies = analytics::copies_dir(dir);
    analytics::make_dir(&copies)?;
    let whole = analytics::free_place(&copies, m.name, now);
    let part = whole.with_added_extension("part");
    let what = format!("copy the analytics to {}", whole.display());
    let copied = copy_down(runner, (m, ids), &what, &on_machine, &part, false, say)
        .and_then(|()| arrival::arrived(&part, Kind::File).map_err(|e| format!("{what}: {e}")))
        .and_then(|()| give(&part, owner(&copies)?))
        // On the disk before it has its name: older copies go once it is there.
        .and_then(|()| sync(&part).map_err(|e| format!("{what}: {e}")));
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    if let Err(e) = set_mode(&part, analytics::COPY_MODE) {
        say(&format!("{what}: {e}"));
    }
    std::fs::rename(&part, &whole).map_err(|e| format!("{}: {e}", whole.display()))?;
    let mut state = analytics::read_state(dir, m.name)?;
    state.fetched = Some(now);
    analytics::write_state(dir, m.name, &state)?;
    say(&format!("analytics: copied to {}", whole.display()));
    Ok(true)
}

/// The export and the copy of one run, in the order that keeps the promise:
/// the cursor of the export's answer is returned only once the copy has come
/// down, so a caller that writes it cannot move past cycles it does not hold.
/// None when the export gave back `cursor`, having copied nothing.
///
/// What a failed pull brought goes with the run's folder: a pull has no
/// resume, so a failure asks for the same cycles again. A run cut during the
/// move leaves the cycles moved so far, and the next run copies them again
/// over those.
fn export_and_copy<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tmp: &str,
    cursor: &Cursor,
    history: &Path,
    say: &mut impl FnMut(&str),
) -> Result<Option<Cursor>, String> {
    let stdout = export(runner, m, ids, (tmp, tmp), cursor, say)?;
    let next = next_cursor(&stdout, cursor)?;
    copy_cycles(runner, m, ids, tmp, history, say)?;
    Ok(next)
}

/// The place in the store of a factory's first line of history.
const FIRST_PLACE: u64 = 1;

/// Refuse one more export of the whole history where the machine has less than
/// [`ROOM_LEFT`] free: that one can wait.
fn room_for_one_more<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tmp: &str,
) -> Result<(), String> {
    let what = "read the free room of the machine's /var/tmp";
    let df = ask_as_user(runner, m, ids, "/", what, &["df", "-Pk", "--", tmp])?;
    let free = parse_df(tmp, &String::from_utf8_lossy(&df))
        .map_err(|e| format!("{what}: {e}"))?
        .free;
    if free < ROOM_LEFT {
        return Err(format!(
            "the machine has {} MiB free under /var/tmp, and the whole history is exported again \
             only where {} GiB are",
            free >> 20,
            ROOM_LEFT >> 30
        ));
    }
    Ok(())
}

/// Bring the cycles that the factory holds and `history` lacks, whichever place
/// they have, once this run's own copy is in it. Releases before 2.3 began an
/// archive after the first line (tehas-app/tehas-industry#3412), and a store
/// brought back from an older copy gives places out below the archive's cursor
/// (tehas-app/tehas-industry#3413).
///
/// A cycle's folder is named by its cursor, and an export writes one for every
/// line, so the names alone say what is lacking. `held` are the cursors the
/// factory holds, None where they were not read: a line it cleaned away is not
/// among them, and asks for nothing. `tehas export` takes no end, so all the
/// cycles are exported again on the machine, beside this run's own export in
/// `tmp`, and those that are lacking alone are copied down, each put in place
/// before the next: the copies that are here stay as they are, since an export
/// of today holds less of an old cycle than one of its own day. The archive's
/// cursor is not touched. That export takes its time and its room once, and only
/// where the machine has [`ROOM_LEFT`] ([`room_for_one_more`]). The error is
/// what the archive lacks, and why.
fn bring_missing<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    tmp: &str,
    held: Option<Vec<String>>,
    history: &Path,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    const FIRST: &str = "the factory's first cycle";
    let is_first = |cursor: &String| factory_api::cursor_seq(cursor) == Some(FIRST_PLACE);
    let tried_again = |what: &str, e: String| {
        format!("the archive lacks {what}; the next archive tries again: {e}")
    };
    let here = arrival::folders(history)?;
    let lacks_first = !here.iter().any(is_first);
    let Some(held) = held else {
        // That the history was not read is said where it was asked.
        return match lacks_first {
            true => Err(tried_again(
                FIRST,
                "the factory's history was not read".to_owned(),
            )),
            false => Ok(()),
        };
    };
    if lacks_first && !held.iter().any(is_first) {
        say("the archive lacks the factory's first cycle, and the factory no longer holds it");
    }
    let mut missing: Vec<String> = held
        .into_iter()
        .filter(|c| factory_api::cursor_seq(c).is_some() && !here.contains(c))
        .collect();
    missing.sort_by_key(|c| factory_api::cursor_seq(c));
    missing.dedup();
    let what = match missing.as_slice() {
        [] => return Ok(()),
        [one] if is_first(one) => FIRST.to_owned(),
        [one] => format!("the cycle {one}, which the factory holds"),
        [one, .., last] => format!(
            "{} cycles that the factory holds, from {one} to {last}",
            missing.len()
        ),
    };
    let fetched = (|| {
        room_for_one_more(runner, m, ids, tmp)?;
        say(&format!(
            "the archive lacks {what}: the whole history is exported again for it"
        ));
        let beside = format!("{tmp}/first");
        export(runner, m, ids, (tmp, &beside), &Cursor::first(), say)?;
        for cycle in &missing {
            let name = match is_first(cycle) {
                true => FIRST.to_owned(),
                false => format!("the cycle {cycle}"),
            };
            let what = format!("copy {name} to {}", history.display());
            let failed = |e: String| format!("{what}: {e}");
            let fresh = Arrival::new(history, say).map_err(failed)?;
            let to = fresh.place(cycle).map_err(failed)?;
            let on_machine = format!("{beside}/{CYCLES}/{cycle}");
            copy_down(runner, (m, ids), &what, &on_machine, &to, true, say)?;
            fresh.put_in(history).map_err(failed)?;
        }
        Ok(())
    })();
    fetched.map_err(|e| tried_again(&what, e))
}

/// Refuse a host whose Incus client is older than [`COPIES_FROM`], or does
/// not say its version. [`archive`] asks this first, and `upgrade` asks it
/// before its first write as well.
pub(crate) fn copies_here<R: Runner>(runner: &R) -> Result<(), String> {
    let (stands, then) = match runner.machine_host().version() {
        Ok(Some(v)) if v >= COPIES_FROM => return Ok(()),
        Ok(Some(v)) => (
            format!("Incus is {}.{}", v.major, v.minor),
            "Upgrade Incus, then run this again: on Debian or Ubuntu, with Zabbly's stable \
             packages, sudo apt-get update && sudo apt-get install --only-upgrade incus",
        ),
        Ok(None) | Err(_) => (
            "the version of Incus could not be read".to_owned(),
            "Run incus --version and see what it says, then run this again",
        ),
    };
    Err(format!(
        "{stands}; industry needs {}.{} or newer to copy a factory's history. {then}; \
         \"Upgrading Incus\" in deploy/README.md has the rest",
        COPIES_FROM.major, COPIES_FROM.minor
    ))
}

/// Refuse a history of `project` in `dir` that takes no copy, with nothing
/// changed: `upgrade` asks it beside [`copies_here`], and [`archive`] asks it
/// again before its copy comes down. A history not there yet takes one.
pub(crate) fn takes_copies(dir: &Path, project: &str) -> Result<(), String> {
    arrival::takes_copies(&history_dir(dir, project)).map(|_| ())
}

/// The bound on the read of the whole history, which is ended in the machine
/// too. tehas reads its store and asks its site once for the links; an upgrade
/// waits for it with the factory drained.
pub const HISTORY_BOUND: Duration = Duration::from_secs(5 * 60);

/// The cursors of the lines the factory holds, by `tehas history`.
fn read_lines<R: Runner>(runner: &R, m: &Machine<'_>, ids: Ids) -> Result<Vec<String>, String> {
    let args = factory_api::history_all();
    let what = "read the history";
    let run = tehas_run(m, ids, &args.join(" ")).map_err(|e| format!("{what}: {e}"))?;
    let stdout = m.ask_in(runner, what, &ended_at(run, HISTORY_BOUND))?;
    let shown = factory_api::factory::shown(&args);
    let lines = factory_api::HistoryLines::read(&shown, &stdout)?;
    Ok(lines.cursors().map(str::to_owned).collect())
}

/// What a person does where a history cannot be moved aside.
const BY_HAND: &str = "Nothing was copied. Move cycles, cursor, store and moving, those that are \
                       there, out of the project's history folder to a place of your own, then \
                       run this again: it copies the whole history";

/// Where this run begins, and the cursors of the lines the factory holds where
/// an archive goes on and they were read.
type Begin = (Cursor, Option<Vec<String>>);

/// Whether `history` is of the store the factory has now, whose id is `id`,
/// None when tehas gave none. Where it is, the run goes on from `cursor`; where
/// it is another store's, that history is moved aside and the run begins at
/// the start ([`stores`]).
///
/// Two ids that differ say it alone. Two that are the same leave the case of a
/// store brought back from an older copy, which the lines tell; where the lines
/// cannot be read then, it is said and the run goes on. With an id missing the
/// lines alone can tell, so without them the run stops.
///
/// The id is kept only here, once the stores are known to be one or the archive
/// begins anew, and before a copy comes down: what a cut run leaves then has
/// its own store's id beside it.
fn same_store<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    ids: Ids,
    history: &Path,
    cursor: Cursor,
    id: Option<String>,
    say: &mut impl FnMut(&str),
) -> Result<Begin, String> {
    let kept = stores::kept_id(history)?;
    let mut archived = stores::archived(history)?;
    if cursor != Cursor::first() {
        archived.insert(cursor.to_string());
    }
    let same_id = id.is_some() && kept == id;
    let differ = id.is_some() && kept.is_some() && !same_id;
    let mut held = None;
    // What a cut run brought of another store may be its only copy.
    let verdict = if differ && (!archived.is_empty() || !arrival::left(history)?.is_empty()) {
        Verdict::Another
    } else if archived.is_empty() {
        Verdict::Same
    } else {
        match read_lines(runner, m, ids) {
            Ok(lines) => {
                let verdict = stores::judge(same_id, &archived, &lines);
                held = Some(lines);
                verdict
            }
            Err(e) if same_id => {
                say(&format!(
                    "the factory's history could not be compared with the archive, which goes on \
                     from its cursor: {e}"
                ));
                Verdict::Same
            }
            Err(e) => {
                return Err(format!(
                    "cannot tell whether {} is the history of this factory or of an earlier one \
                     of its name: {e}. Nothing was copied. Run {} as the factory's user to see \
                     why it does not answer. Or move cycles and cursor out of that folder to a \
                     place of your own: the next archive then copies the whole history",
                    history.display(),
                    factory_api::factory::shown(&factory_api::history_all())
                ));
            }
        }
    };
    let begin = match verdict {
        Verdict::Same => cursor,
        Verdict::Shorter => {
            say(
                "the factory's history ends before the archive's cursor, as that of a store \
                 brought back from an older copy does; the archive keeps what it holds",
            );
            cursor
        }
        Verdict::Another => {
            let ends = archived
                .iter()
                .max_by_key(|c| factory_api::cursor_seq(c))
                .map_or_else(|| cursor.to_string(), Clone::clone);
            let aside = stores::set_aside(history, &ends)
                .map_err(|e| format!("move another store's history aside: {e}. {BY_HAND}"))?;
            say(&format!(
                "the archive is of another store than the factory has now, as after a factory was \
                 made again under its name: it is moved to {}, and this store's history is \
                 copied from its first cycle",
                aside.display()
            ));
            held = None;
            Cursor::first()
        }
    };
    if let Some(id) = id.filter(|id| verdict == Verdict::Another || kept.as_ref() != Some(id)) {
        stores::keep_id(history, &id)?;
    }
    Ok((begin, held))
}

/// Copy one factory's history into the archive `dir` and keep its cursor,
/// then fetch its analytics, and delete the copies of them that are past the
/// bound ([`analytics::past_bound`]): those of this factory and of the projects
/// that are no longer in the settings. A run that moved copies which waited for a
/// post deletes none, so that their reader finds each of them. `job` has
/// `[archive] dir`, and [`check_dir`] has said it is there. `now` names the analytics copy. A host
/// whose Incus does not copy a history is refused first ([`copies_here`]).
///
/// The export and the copy are one step of the run, and the temporary
/// directory comes off the machine whichever way they went: the name is this
/// run's own, made by `mktemp -d` just now. A failure at either leaves the
/// cursor as it was, so those cycles are copied again next time, and no
/// analytics are fetched. A fetch of the analytics that fails is the run's
/// failure too, after the cursor has moved. An archive that lacks a cycle the
/// factory holds gets it ([`bring_missing`]); where that fails it is said and
/// not the run's failure, and the next run tries again, so it never stops an
/// upgrade.
///
/// Before the cursor is used, the factory is asked whether it still has the
/// store the archive is of ([`same_store`]). A run that did not fail keeps its
/// time and what it left undone in the factory's [`analytics::State`].
pub fn archive<R: Runner>(
    runner: &R,
    m: &Machine<'_>,
    job: &Job,
    now: u64,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let (project, dir) = (m.name, job.dir.as_path());
    // Before anything that can end the run: one that is never good is late from
    // here on.
    if let Err(e) = analytics::first_try(dir, project, now) {
        say(&format!("the time of this try is not kept: {e}"));
    }
    let waited = analytics::keep_waiting(dir, project, say);
    match &waited {
        Ok(0) => {}
        Ok(n) => say(&format!(
            "analytics: moved to {}, copies from before: {n}",
            analytics::copies_dir(dir).display()
        )),
        Err(e) => say(&format!(
            "analytics: the earlier copies stay where they are: {e}"
        )),
    }
    analytics::say_left_waiting(dir, |of| of == project || job.factories.contains(of), say);
    copies_here(runner)?;
    // The machine's ids first: with none of them no step below would run,
    // and a factory whose machine is not up is said before its archive is
    // made ready.
    let ids = ids(runner, m).map_err(|e| format!("no running machine: {e}"))?;
    let history = history_dir(dir, project);
    if let Some(aside) = stores::finish(&history)
        .map_err(|e| format!("move another store's history aside: {e}. {BY_HAND}"))?
    {
        say(&format!(
            "a move of another store's history that was cut is done: it is in {}",
            aside.display()
        ));
    }
    let cursor = read_cursor(dir, project)?;
    make_folder(&history)?;
    set_mode(&history, HISTORY_DIR_MODE)?;
    let api = ask_api(runner, m, ids);
    let id = api.as_ref().ok().and_then(|api| api.store_id());
    let id = id.map(str::to_owned);
    // What this run says that is no failure and that a person is to see.
    let mut left = Vec::new();
    let mut told = |line: &str| {
        say(line);
        left.push(line.to_owned());
    };
    let (cursor, held) = same_store(runner, m, ids, &history, cursor, id, &mut told)?;
    remove_left(runner, m, ids, say);
    let tmp = make_tmp(runner, m, ids)?;
    let done = export_and_copy(runner, m, ids, &tmp, &cursor, &history, say);
    let fetched = match &done {
        Ok(_) => api.and_then(|api| fetch_analytics(runner, m, ids, &api, (&tmp, dir), now, say)),
        Err(_) => Ok(false),
    };
    // A run from the start has asked for every cycle already. One that goes on
    // knows what the factory holds, or its history was not read.
    let mut whole = true;
    if done.is_ok() && cursor != Cursor::first() {
        whole = held.is_some();
        if let Err(line) = bring_missing(runner, m, ids, &tmp, held, &history, say) {
            whole = false;
            say(&line);
            left.push(line);
        }
    }
    remove_tmp(runner, m, ids, &tmp, say);
    match done? {
        // The cursor moves only now: the copy is in place, so these cycles
        // will not be asked for again.
        Some(next) => {
            write_cursor(dir, project, &next)?;
            say(&format!("cursor {next}"));
        }
        None if whole => say("nothing new; the cursor stays"),
        // Said above: the archive lacks a cycle, or may lack one.
        None => say("the cursor stays"),
    }
    if fetched? && waited == Ok(0) {
        analytics::delete_past_bound(dir, now, |of| job.bounds(project, of), say);
    }
    let kept = analytics::read_state(dir, project).and_then(|state| {
        let state = analytics::State {
            archived: Some(now),
            left,
            ..state
        };
        analytics::write_state(dir, project, &state)
    });
    if let Err(e) = kept {
        say(&format!("the time of this archive is not kept: {e}"));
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

/// Take the lock one run of `project` holds, making its history directory
/// first: on a factory never archived the directory is not there yet, and
/// the lock is the first thing a run writes. Both belong to the owner of the
/// folder they stand in.
pub fn lock(dir: &Path, project: &str) -> Result<settings::Held, settings::Locked> {
    let history = history_dir(dir, project);
    make_folder(&history)
        .and_then(|()| set_mode(&history, HISTORY_DIR_MODE))
        .map_err(settings::Locked::Failed)?;
    let held = settings::lock_as(&history, LOCK)?;
    owner(&history)
        .and_then(|owner| give(&history.join(LOCK), owner))
        .map_err(settings::Locked::Failed)?;
    Ok(held)
}

/// What a run of the archive job needs besides the machine: `[archive]
/// dir`, checked, and which factories the settings have. `factory archive` and
/// `factory upgrade` both make it before they touch a machine.
#[derive(Debug, PartialEq, Eq)]
pub struct Job {
    pub dir: PathBuf,
    /// The settings' factories, those refused for their own files among them.
    pub factories: BTreeSet<String>,
}

impl Job {
    /// Whether a run of `project` holds the analytics copies of `of` to their
    /// bound: its own, and those of a project that has no run any more. Another
    /// factory's own run does it, which knows whether it has just moved some.
    fn bounds(&self, project: &str, of: &str) -> bool {
        of == project || !self.factories.contains(of)
    }

    /// The job of these settings, or None without `[archive]`. Fails for a
    /// directory industry cannot write into.
    pub fn new(settings: &settings::Settings) -> Result<Option<Job>, String> {
        let Some(archive) = settings.archive.as_ref() else {
            return Ok(None);
        };
        check_dir(&archive.dir)?;
        Ok(Some(Job {
            dir: archive.dir.clone(),
            factories: settings
                .factories
                .keys()
                .chain(settings.refused.keys())
                .cloned()
                .collect(),
        }))
    }
}
