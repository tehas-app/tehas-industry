//! The one-shot carry of a live pause from the old control issue, for a
//! host whose instance still sets `TEHAS_CONTROL_ISSUE`.
//!
//! 2.0 makes pause the host flag alone: `tehas pause` and `tehas resume`.
//! A pause mark left on the control issue holds no cycle of itself, so
//! install.sh reads that issue under the dispatcher's hold, before the
//! first copy of a program of the new release, and carries a live pause
//! into the host flag: the mark on the issue, or its last pause event
//! one that left the host paused. Before that copy the home still holds
//! the old programs, so a run that stops here leaves the old dispatcher
//! running: it honours the labels, so a pause is held while the next run
//! retries. The reads have their once per host: the marker of the carry,
//! `state/pause-carried`, says the issue was read once, whether or not a
//! pause was found: a person who resumed made their choice, and a later
//! run reads nothing. `tehas resume` lifts what the carry wrote.
//!
//! A clean read, an issue which is not there, and a setting which names
//! no issue all write the marker and go on: none of them can hold a mark,
//! so a deleted issue never blocks updates. A read which a passing minute
//! defeats, and a console which can make no handle to ask with, fail
//! closed: the flag of `tehas update` is written and the run stops with
//! 69 without the marker, so nothing starts and the next run reads again.
//! The way out of a stuck 69 is the network or the token, and updating
//! again; or, to let the host skip the read, the marker
//! `state/pause-carried` made by hand, empty and in mode 0600 as the
//! carry writes it. `tehas resume` after checking lifts a fail-closed
//! flag. A flag or a marker which cannot be written stops the run with 69
//! too.
//!
//! install.sh runs this by `console update carry`, the newly installed
//! console and not the one the update started from: on a host's first
//! update onto this code the console in the home is the old one, which
//! knows no carry, while the script is always the new one. The setting is
//! read raw, from the environment or the instance file: the load's rules
//! stop knowing the name when the setting is retired, and the carry must
//! work before that and after it.
//!
//! The same call makes this host's record of `State::CommentsEnded`, which
//! the dispatcher reads: a comment approves no start, and what waited on one
//! is told once.

use super::{output, say, tell, timed};
use crate::settings::Switch;
use std::env;
use std::fs;
use std::fs::File;
use std::io::ErrorKind;
use std::num::NonZeroU64;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;
use tehas_core::accounts::{self, Accounts};
use tehas_core::events::pause_holds_marks;
use tehas_core::file::Temp;
use tehas_core::home::{Home, State};
use tehas_core::pause::{read as read_flag, Pause};
use tehas_core::time::{iso, now};
use tehas_ports::{Account, Act, HappenedKind, Mark, Outcome, TicketKey, Tickets, Window, ALL_MAX};

/// Who writes the carried flag.
const BY: &str = "tehas update";

/// The owner the hold of a failed read writes on its flag: only a flag the
/// update still owns may be lifted by a later clean read. A flag with no
/// owner is a pause a person asked for, whatever its `by` says. The word
/// is the carry's to give and to read, and nobody else's to name.
const OWNER_UPDATE: &str = "update";

/// Whether the flag is the update's own hold: the update's word for
/// itself binds only together with its `by` and a flag that reads. A
/// flag of anybody else is a person's flag, whatever its owner key says.
fn is_update_hold(current: &Pause) -> bool {
    current.state == "ok" && current.by == BY && current.owner == OWNER_UPDATE
}

/// The door of the flag: the one place that acts on it. The lock of the
/// flag's name is taken, the flag is read again behind it, and `act` is
/// asked with the fresh reading and whether it is the update's own hold,
/// so re-read, compare and act stand together under one flock which
/// `tehas pause` shares: a pause taken while GitHub is being asked
/// cannot be lost under the reading that predates it. The reads of the
/// issue stay outside, which need no more than to be read before this.
/// `act` is given the flag as it stands: only a flag the update still
/// owns and which has not changed under it may be removed or written
/// over; a person's flag is left whole.
pub(crate) fn pause_door<R>(
    file: &Path,
    act: impl FnOnce(&Pause, bool) -> Result<R, String>,
) -> Result<R, String> {
    if let Some(dir) = file.parent() {
        if let Err(e) = fs::create_dir_all(dir) {
            return Err(format!("could not create {}: {e}", dir.display()));
        }
    }
    let lock = format!("{}.lock", file.display());
    let f = open_lock(&lock)?;
    let _held = tehas_core::lock::Held::take(f).map_err(|e| format!("{lock}: {e}"))?;
    let current = read_flag(file);
    act(&current, is_update_hold(&current))
}

/// The lock file of the flag's name, opened for the door. It is opened,
/// not made anew: a lock left behind by another maker, a pause run as
/// root for instance, must still open for the service user, who needs
/// it only to hold, and its bytes belong to whoever put them there.
/// Made new, and readable to the other makers, only when it is not
/// there; one made between the reading and the making is opened like
/// any other. The lock is empty and only held: it hides nothing, and
/// holding needs no write.
fn open_lock(lock: &str) -> Result<File, String> {
    match File::open(lock) {
        Ok(f) => Ok(f),
        Err(e) if e.kind() == ErrorKind::NotFound => match File::create_new(lock) {
            Ok(f) => {
                fs::set_permissions(lock, fs::Permissions::from_mode(0o644))
                    .map_err(|e| format!("{lock}: {e}"))?;
                Ok(f)
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                File::open(lock).map_err(|e| format!("{lock}: {e}"))
            }
            Err(e) => Err(format!("{lock}: {e}")),
        },
        Err(e) => Err(format!("{lock}: {e}")),
    }
}

/// Why the carry holds, from the reads of the control issue.
#[derive(Debug, PartialEq, Eq)]
pub enum Why {
    /// The pause mark is on the issue now.
    On,
    /// The last pause event took the mark off, and `who` may not authorise
    /// work here. Empty when the event names nobody.
    RemovedBy(String),
    /// The last pause event applied the mark: nothing took it back.
    Applied,
    /// The issue is not there, or its repository is not there, or the
    /// number names no issue at all: nothing can hold a mark there. `run`
    /// marks the read done and goes on, so a deleted issue never blocks
    /// updates.
    Missing,
    /// No answer could be had: a read a passing minute defeated, or a
    /// console which can make no handle to ask with. `run` fails closed:
    /// it writes the host pause flag, stops with 69 and writes no marker,
    /// so the next run reads again.
    Unreadable,
}

/// What the reads of the control issue say about pausing: `Some` with a
/// [`Why`] when the host is held or held back, `None` when nothing
/// pauses. A number of no issue answers `Missing`: it names nothing to
/// read. Who lifted the mark decides (AGENTS.md rule 5), through
/// [`pause_holds_marks`]. The setting itself is judged before the ask, by
/// [`run`]'s `judge`.
pub fn decide(
    tickets: &mut dyn Tickets,
    control: u64,
    allowed: &dyn Fn(&Account) -> bool,
) -> Option<Why> {
    let Some(control) = NonZeroU64::new(control) else {
        return Some(Why::Missing);
    };
    let key = TicketKey::Number(control);
    let pause = Mark::Act(Act::Pause);
    let Some((_, read)) = tickets.several(std::slice::from_ref(&key)).pop() else {
        return Some(Why::Unreadable);
    };
    let digest = match read {
        Ok(digest) => digest,
        Err(why) => return Some(hold_of(why)),
    };
    if digest.marks.contains(&pause) {
        return Some(Why::On);
    }
    let kinds = [HappenedKind::Marked, HappenedKind::Unmarked];
    let read = match tickets.history(&key, Window::Whole(ALL_MAX), Some(&kinds)) {
        Ok(read) => read,
        Err(why) => return Some(hold_of(why)),
    };
    let (lifted, by) = pause_holds_marks(&read.items, allowed)?;
    Some(if lifted {
        Why::RemovedBy(by)
    } else {
        Why::Applied
    })
}

/// Whose removal of the mark lifts the pause: the accounts of `list`, each by
/// the user id on record under `home`. The install records the ids of everybody
/// listed before this step, so a listed person is known by it.
pub fn lifters(home: &Path, list: &str) -> impl Fn(&Account) -> bool {
    let listed = accounts::listed(list, "");
    let ids = match accounts::settled(home) {
        Ok(p) => Accounts::new(listed, p.ids),
        Err(u) => Accounts::unreadable(listed, &u),
    };
    move |who| ids.counts(who)
}

/// Whether a failed read says nothing can hold a mark there (`Missing`,
/// the site has no such issue) or that no answer was had (`Unreadable`).
fn hold_of(why: Outcome) -> Why {
    if why == Outcome::NotFound {
        Why::Missing
    } else {
        Why::Unreadable
    }
}

/// The carry, run by install.sh under the dispatcher's hold, before the
/// first copy of a program. `tickets` reads the control issue, or is
/// `None` when the console can make no handle to ask with: that fails
/// closed like a read a passing minute defeated. The marker of an earlier
/// carry reads nothing; the person's own flag holds every start and marks
/// the once with it, so a later resume is not undone by a stale label; a
/// flag of the carry itself makes the read had again, and a clean answer
/// then lifts it. Err says the run must stop before any program: a read
/// which failed, with its fail-closed flag written and no marker, or a
/// flag or a marker which could not be written. The caller ends the run,
/// so a pause is never dropped silently, and the next run reads again.
pub(crate) fn run(home: &Path, tickets: Option<Box<dyn Tickets>>) -> Result<(), String> {
    let home = Home::new(home);
    let file = home.state(State::Pause);
    let marker = home.state(State::PauseCarried);
    if marker.exists() {
        return Ok(());
    }
    let held = read_flag(&file);
    // Only the update's own hold falls through to the read below: a clean
    // answer may lift it, and the retry writes both again. Every other
    // flag stands, whatever its by says: an operator's pause, a carried
    // pause, a hold of an older update which named no owner, and a file
    // which is no flag to read.
    let update_hold = is_update_hold(&held);
    if held.state != "none" && !update_hold {
        // The person's own flag holds every start. The once goes on with
        // it, so a resume cannot be undone by a stale label of a later
        // read.
        return write_marker(&marker);
    }
    let Some(raw) = control_setting() else {
        // No issue is named: nothing can hold a mark.
        return write_marker(&marker);
    };
    let (name, control) = judge(&raw);
    let Some(control) = control else {
        // A setting of no number names no issue to read: it can hold no
        // mark, as good as no setting, and is marked the same.
        return write_marker(&marker);
    };
    let Some(mut tickets) = tickets else {
        // No handle to ask with: no answer could be had.
        return fail_closed(&file, &name, &held);
    };
    let list = env::var("TEHAS_ALLOWED_LABELERS").unwrap_or_default();
    let allowed = lifters(home.root(), &list);
    let line = match decide(&mut *tickets, control, &allowed) {
        // The read was had and nothing pauses: the once is spent, and a
        // fail-closed hold of an earlier failed read comes off with it.
        None | Some(Why::Missing) => {
            lift_fail_flag(&file, &held)?;
            return write_marker(&marker);
        }
        Some(Why::Unreadable) => return fail_closed(&file, &name, &held),
        Some(Why::On) => format!(
            "update: the pause mark is on issue #{name}, which no longer pauses: the pause is carried to the host flag; tehas resume lifts it"
        ),
        Some(Why::RemovedBy(_)) | Some(Why::Applied) => format!(
            "update: the last pause event on issue #{name} leaves it paused: the pause is carried to the host flag; tehas resume lifts it"
        ),
    };
    write_flag(&file, &marker, &name, line, &held)
}

/// The fail-closed hold of a read which could not be had: the flag of
/// `tehas update` is written, so no new cycle starts while the old
/// programs stand and the next run retries, and with no marker the next
/// run reads again. Err is the words for the caller: the run stops with
/// them, before any program was copied.
fn fail_closed(file: &Path, name: &str, decided_from: &Pause) -> Result<(), String> {
    pause_door(file, |current, own| {
        if !(current.state == "none" || (own && current == decided_from)) {
            // A pause was taken while the issue was read. The person's
            // flag is never written over, and it holds the host already:
            // the run stops, the once is not spent, and the next run
            // reads again.
            return Err(format!(
                "issue #{name} could not be read and the host is already held by a pause flag: tehas resume lifts it, and the next run reads again"
            ));
        }
        let at = iso(now());
        let reason = format!(
            "control issue #{name} could not be read: tehas update holds the host until the carry reads it again"
        );
        let doc = crate::holds::flag_bytes(BY, &at, &reason, Some(OWNER_UPDATE));
        write_flag_doc(file, doc.as_bytes())?;
        Err(format!(
            "issue #{name} could not be read: the host is held by the pause flag written; tehas resume lifts it, and the next run reads again"
        ))
    })
}

/// A fail-closed flag of an earlier failed read comes off when the read
/// is had at last and answers that nothing pauses. The door re-reads the
/// flag under the lock and removes only what the update still owns and
/// what has not changed since the run decided from it: a pause taken
/// while GitHub was asked leaves a different flag behind, and it is held
/// by that flag now, not lifted by a stale answer. The person's flag and
/// a carried pause normally never come here: the caller reads the flag
/// before the ask and returns on both.
fn lift_fail_flag(file: &Path, decided_from: &Pause) -> Result<(), String> {
    pause_door(file, |current, own| {
        if current.state == "none" {
            return Ok(());
        }
        if !(own && current == decided_from) {
            // What stands here is not the hold this run decided from: a
            // pause taken while the issue was read, or a flag the update
            // no longer owns. It is left whole and the host stays held:
            // the once is not spent and the next run reads again.
            return Err(String::from(
                "the pause flag changed while the control issue was read: the flag that stands is not the update's hold; tehas resume lifts it",
            ));
        }
        if let Err(e) = fs::remove_file(file) {
            if e.kind() == ErrorKind::NotFound {
                return Ok(());
            }
            return Err(format!(
                "could not remove {}: {e}; the host stays held, tehas resume lifts it",
                file.display()
            ));
        }
        Ok(())
    })
}

/// `console update carry`: the one call install.sh makes under the
/// dispatcher's hold, before the first copy of a program, by the newly
/// built console. 69 says a read failed and its fail-closed flag was
/// written, or the carry could not write what a live pause asks for; 78
/// says the host's own settings are refused. Either way install.sh stops
/// there, before any program is copied, so the old programs and the old
/// dispatcher stand, and the next run reads again. 0 says this host needed
/// no read, or had its one.
pub(crate) fn verb(tickets: &dyn Fn() -> Option<Box<dyn Tickets>>) -> u8 {
    let host = match super::host_or_refuse() {
        Ok(host) => host,
        Err(rc) => return rc,
    };
    remove_old_token_dirs(&host.home);
    if let Err(e) = end_comments(&host.home) {
        tell(&format!("update carry: {e}"));
        return 69;
    }
    match run(&host.home, tickets()) {
        Ok(()) => 0,
        Err(e) => {
            tell(&format!("update carry: {e}"));
            69
        }
    }
}

/// The gate of `tehas update --pending` on its follow-ups: the command
/// runs them without running install.sh, and the carry belongs to the
/// script, so it asks here whether the carry has had its one. `Some` is
/// the words the run must stop on, with 69 and no follow-up; `None` says
/// the carry would ask nothing of GitHub: its marker stands, a flag holds
/// the host, or the setting can hold no mark (then the once is marked
/// here, as the carry would have).
pub(crate) fn pending_gate(home: &Path) -> Option<String> {
    let home = Home::new(home);
    let marker = home.state(State::PauseCarried);
    if marker.exists() || read_flag(&home.state(State::Pause)).state != "none" {
        return None;
    }
    let Some(raw) = control_setting() else {
        return write_marker(&marker).err();
    };
    if judge(&raw).1.is_none() {
        return write_marker(&marker).err();
    }
    Some(String::from(
        "tehas update --pending: the pause of the old control issue has not been carried, so no follow-up is run; run tehas update (install.sh carries it), then --pending again",
    ))
}

/// The setting as the carry judges it: the name to speak and the number to
/// ask, or `None` when the value names no issue to read.
fn judge(raw: &str) -> (String, Option<u64>) {
    match raw.parse::<u64>() {
        Ok(control) if control > 0 => (control.to_string(), Some(control)),
        _ => (String::from("?"), None),
    }
}

/// The flag, its bytes, and the marker which says the read has had its
/// once; then the words which say the flag is there. Err is the words of
/// the failure for the caller: the flag and the marker are written before
/// anything is said, so what is said is what is true.
fn write_flag(
    file: &Path,
    marker: &Path,
    name: &str,
    line: String,
    decided_from: &Pause,
) -> Result<(), String> {
    pause_door(file, |current, own| {
        if !(current.state == "none" || (own && current == decided_from)) {
            // The operator paused while the issue was read: their flag
            // stands whole and holds the host. The read was had, so the
            // once goes on with it and no later run carries a stale
            // label under their pause.
            say(&format!(
                "update: the pause mark is on issue #{name}, but the host is already held by a pause flag: tehas resume lifts it"
            ));
            return write_marker(marker);
        }
        let at = iso(now());
        // The word of the label belongs to the adapter's table (R1): the
        // reason of the ruling quotes it, so this builds it from its
        // halves.
        let reason = format!("carried from tehas:{} on control issue #{name}", "pause");
        // The carried pause is the person's own: it names no owner, so
        // no later read lifts it and only `tehas resume` takes it off.
        let doc = crate::holds::flag_bytes(BY, &at, &reason, None);
        write_flag_doc(file, doc.as_bytes())?;
        if let Err(e) = tehas_core::file::write_atomic(marker, b"", 0o600, &Temp::Predictable) {
            // The flag holds the host already; a lost marker would let a
            // later update carry again, which is the lesser harm and is
            // said too.
            return Err(format!(
                "could not write {}: {e}; the host is held by the flag written, tehas resume lifts it",
                marker.display()
            ));
        }
        say(&line);
        say(&format!(
            "no new cycle starts on this host: {}",
            file.display()
        ));
        Ok(())
    })
}

/// The flag's bytes at the file's name: the directory made, the write
/// atomic, mode 0600. Err is the words of the failure for the caller.
fn write_flag_doc(file: &Path, doc: &[u8]) -> Result<(), String> {
    let Some(dir) = file.parent() else {
        return Err(format!(
            "could not find the directory of {}",
            file.display()
        ));
    };
    if let Err(e) = fs::create_dir_all(dir) {
        return Err(format!(
            "could not create {}: {e}; the pause is not carried",
            dir.display()
        ));
    }
    if let Err(e) = tehas_core::file::write_atomic(file, doc, 0o600, &Temp::Predictable) {
        return Err(format!(
            "could not write {}: {e}; the pause is not carried",
            file.display()
        ));
    }
    Ok(())
}

/// The marker alone: the read was had and found nothing to carry. Err is
/// the words of the failure for the caller: with no marker the next run
/// reads again, which is the lesser harm but is said.
fn write_marker(marker: &Path) -> Result<(), String> {
    if let Some(dir) = marker.parent() {
        if let Err(e) = fs::create_dir_all(dir) {
            return Err(format!(
                "could not create {}: {e}; the read is not marked, the next run reads again",
                dir.display()
            ));
        }
    }
    tehas_core::file::write_atomic(marker, b"", 0o600, &Temp::Predictable).map_err(|e| {
        format!(
            "could not write {}: {e}; the read is not marked, the next run reads again",
            marker.display()
        )
    })
}

/// The setting that let a comment approve a start before 2.4.
const COMMENTS: &str = "TEHAS_COMMENT_APPROVAL";

/// A setting that every release of 1.x reads and none of 2.x: those never let a
/// comment approve a start.
const OF_1X: &str = "TEHAS_SPEC_PIPE";

/// How long the installed console may take to name the words of a setting.
const WORDS_LIMIT: u32 = 10;

/// Whether this host is asked for [`COMMENTS`] for the first time: it has no
/// tehas yet, or the console it has is of a release that reads the setting, or
/// of one from before there was such a setting ([`OF_1X`]). The
/// installed programs are asked and not the state: `current` and the history
/// name the new release already, and a state folder may be put back from any
/// time. Whatever cannot be told is no.
fn first_asked(home: &Path) -> bool {
    let absent = |path: &Path| matches!(fs::symlink_metadata(path), Err(e) if e.kind() == ErrorKind::NotFound);
    let console = home.join("libexec/console");
    if absent(&console) {
        return absent(&home.join("env.sh")) && absent(&Home::new(home).state(State::StoreDb));
    }
    [COMMENTS, OF_1X].into_iter().any(|name| {
        let mut ask = timed(WORDS_LIMIT, &console);
        ask.args(["settings", "words", name]);
        let (rc, words) = output(ask.stdin(Stdio::null()).stderr(Stdio::null()));
        rc == 0 && !words.is_empty()
    })
}

/// Writes `State::CommentsEnded`: the time where [`COMMENTS`] is on, at every
/// update that finds it on, and `none` where the load says that it is off or not
/// set on a host that is asked for the first time ([`first_asked`]). The load
/// runs instance.env for it, so a file that one sources counts. A time stays
/// where the setting is off. On any other host with no record what it said is
/// lost: nothing is written, hold comments count, and a person settles it. So it
/// is where the load is not certain: no `none` stands then.
fn end_comments(home: &Path) -> Result<(), String> {
    let file = Home::new(home).state(State::CommentsEnded);
    let kept = tehas_core::approval::comments_ended(home);
    let failed = |e: std::io::Error| format!("could not write {}: {e}", file.display());
    let said = match crate::settings::dropped_switch(COMMENTS)? {
        Switch::On => format!("{}\n", now()),
        // A record that is there and does not read may have held a time.
        Switch::Off if fs::symlink_metadata(&file).is_ok() => return Ok(()),
        Switch::Off if first_asked(home) => "none\n".to_string(),
        Switch::Off => {
            tell(&format!("update carry: {} is not there, and this host does not run a release before 2.4 as far as it can tell, so what it said is lost: nothing is written and hold comments count; see \"When the record is missing\" in the manual", file.display()));
            return Ok(());
        }
        Switch::Unsure(_) if matches!(kept, Ok(Some(_))) => return Ok(()),
        Switch::Unsure(why) => {
            tell(&format!("update carry: whether {COMMENTS} was on is not certain: {why}; hold comments count on this host; see \"When the record is missing\" in the manual"));
            return match kept {
                Ok(None) => fs::remove_file(&file).map_err(failed),
                _ => Ok(()),
            };
        }
    };
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(file.parent().unwrap_or(home))?;
        tehas_core::file::write_atomic(&file, said.as_bytes(), 0o600, &Temp::Predictable)
    };
    write().map_err(failed)
}

/// The raw `TEHAS_CONTROL_ISSUE`: what the load left in the environment,
/// else the line of the instance file, which the load may drop without
/// the carry losing its read. A name no file sets, or a value of spaces
/// only, is no setting.
fn control_setting() -> Option<String> {
    if let Ok(given) = env::var("TEHAS_CONTROL_ISSUE") {
        let given = given.trim();
        return (!given.is_empty()).then(|| given.to_string());
    }
    let dir = crate::settings::instance_dir(&crate::settings::this_environment());
    let text = fs::read_to_string(dir.file(tehas_core::kept::INSTANCE_ENV)).ok()?;
    setting_line(&text, "TEHAS_CONTROL_ISSUE")
}

/// The value `name` holds in an instance file, as its shell would: the
/// last line which sets it, its `export `, its trailing comment and one
/// pair of quotes off. A value of spaces only is no value.
pub(super) fn setting_line(text: &str, name: &str) -> Option<String> {
    let mut found: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
        let Some(rest) = line.strip_prefix(name).and_then(|r| r.strip_prefix('=')) else {
            continue;
        };
        let value = rest.split('#').next().unwrap_or(rest).trim();
        let quoted = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')));
        let value = quoted.unwrap_or(value).trim();
        if !value.is_empty() {
            found = Some(value.to_string());
        }
    }
    found
}

const TOKEN_DIRS: [&str; 5] = [
    "adapter-cycle",
    "adapter-session",
    "adapter-access",
    "adapter-release",
    "adapter-logins",
];

/// The five token dirs of 2.1 held a token each: the upgrade removes them
/// with their contents, so no short lived secret stays behind (carry.rs).
fn remove_old_token_dirs(home: &Path) {
    let state = Home::new(home).state_dir();
    for row in tehas_core::carry::rows() {
        if !TOKEN_DIRS.contains(&row.new) {
            continue;
        }
        let dir = state.join(row.old);
        if let Err(e) = fs::remove_dir_all(&dir) {
            if e.kind() != ErrorKind::NotFound {
                tell(&format!("update carry: {} stayed: {e}", dir.display()));
            }
        }
    }
    // The folders the old `--access` and `--release` asks kept their
    // tokens in: the gate's reads ask stands in a folder of its own
    // since the words went out, and the release ask left the table, so
    // these are no one's again and the tokens they kept would answer no
    // ask anyway (tehas-app/tehas-factory#5226).
    for gone in [state.join("adapter-access"), state.join("adapter-release")] {
        if let Err(e) = fs::remove_dir_all(&gone) {
            if e.kind() != ErrorKind::NotFound {
                tell(&format!("update carry: {} stayed: {e}", gone.display()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{judge, pause_door, remove_old_token_dirs, setting_line, TOKEN_DIRS};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use tehas_core::adapter_fails;
    use tehas_core::carry;
    use tehas_core::home::{Home, State};
    use tehas_core::settings::load::{load, Host, Sourced, Vars};

    const NAME: &str = "TEHAS_CONTROL_ISSUE";

    /// A fresh directory for one door test. The name carries the test's
    /// word, and an old home of the same name is gone before the case.
    fn door_home(word: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tehas-carry-door-{word}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_door_opens_a_lock_it_cannot_write() {
        // #5117: a pause run as root leaves the lock of the flag's name
        // owned by root, at the mode the making gives it. The service
        // user's own pause must still take that lock: opening it read-
        // only is enough to hold it, and its bytes belong to whoever put
        // them there.
        let dir = door_home("read-only");
        let flag = dir.join("pause");
        let lock = dir.join("pause.lock");
        fs::write(&lock, b"marker bytes").unwrap();
        fs::set_permissions(&lock, fs::Permissions::from_mode(0o444)).unwrap();
        let got = pause_door(&flag, |_current, _own| Ok(()));
        assert!(
            got.is_ok(),
            "the door takes a lock it cannot write: {got:?}"
        );
        assert_eq!(
            fs::read(&lock).unwrap(),
            b"marker bytes",
            "the door keeps the bytes of the lock it found",
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_door_makes_a_readable_lock_when_none_is_there() {
        // No lock yet: the door makes one. The lock of the flag's name
        // is empty and only held, so the other accounts that knock on
        // the door must be able to open it too: a first pause run as
        // root may not lock the service user out of its own pause.
        let dir = door_home("new");
        let flag = dir.join("pause");
        let got = pause_door(&flag, |_current, _own| Ok(()));
        assert!(got.is_ok(), "the door makes its lock: {got:?}");
        let mode = fs::metadata(dir.join("pause.lock"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(
            mode & 0o044,
            0o044,
            "the lock the door made is readable by the other makers: {mode:o}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_line_reads_as_its_shell_would() {
        let got = |text: &str| setting_line(text, NAME);
        assert_eq!(got("TEHAS_CONTROL_ISSUE=7\n").as_deref(), Some("7"));
        assert_eq!(got("export TEHAS_CONTROL_ISSUE=7\n").as_deref(), Some("7"));
        assert_eq!(
            got("  export  TEHAS_CONTROL_ISSUE=7\n").as_deref(),
            Some("7")
        );
        assert_eq!(got("TEHAS_CONTROL_ISSUE=\"7\"\n").as_deref(), Some("7"));
        assert_eq!(got("TEHAS_CONTROL_ISSUE='7'\n").as_deref(), Some("7"));
        assert_eq!(
            got("TEHAS_CONTROL_ISSUE=7 # the control issue\n").as_deref(),
            Some("7")
        );
        assert_eq!(
            got("# TEHAS_CONTROL_ISSUE=9\nTEHAS_CONTROL_ISSUE=7\n").as_deref(),
            Some("7")
        );
        // The last line wins, as the shell which runs the file has it.
        assert_eq!(
            got("TEHAS_CONTROL_ISSUE=1\nTEHAS_CONTROL_ISSUE=7\n").as_deref(),
            Some("7")
        );
        assert_eq!(got("TEHAS_REPO=acme/widget\n").as_deref(), None);
        assert_eq!(got("TEHAS_CONTROL_ISSUE=\n").as_deref(), None);
        assert_eq!(got("TEHAS_CONTROL_ISSUE=   \n").as_deref(), None);
        // A value which is no number is still the value the run judges.
        assert_eq!(got("TEHAS_CONTROL_ISSUE=7x\n").as_deref(), Some("7x"));
    }

    #[test]
    fn a_value_of_no_number_judges_like_no_setting() {
        assert_eq!(judge("7"), (String::from("7"), Some(7)));
        assert_eq!(judge("0"), (String::from("?"), None));
        assert_eq!(judge("7x"), (String::from("?"), None));
        assert_eq!(judge(" "), (String::from("?"), None));
    }

    /// An update, of this version and of the ones before it, warns of a
    /// setting that no file of these parts of the release names
    /// (`unknown_keys` in release.rs). A name that is still read is named in
    /// the manual, so it draws the load's own notice and not that warning.
    #[test]
    fn an_update_finds_every_old_setting_name_in_the_parts_it_searches() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for row in carry::rows().iter().filter(|r| r.kind == "setting") {
            let found = std::process::Command::new("grep")
                .args(["-rqsw", "--", row.old])
                .args(["bin", "libexec", "lib", "host", "install.sh", "instances"])
                .current_dir(&root)
                .status()
                .unwrap();
            assert!(found.success(), "{} is named nowhere", row.old);
        }
    }

    /// The law of the 2.1 home: the old words answer with the notice, the
    /// new wins where both stand, writes go to the new alone, the upgrade
    /// removes the old token dirs.
    #[test]
    fn a_home_as_2_1_laid_it_answers_under_the_old_words_until_the_upgrade_removes_them() {
        let d = tehas_core::testdir::TestDir::new("carry-2-1-home");
        let home = d.path();
        let state = Home::new(home).state_dir();
        std::fs::create_dir_all(&state).unwrap();
        let at = 1_700_000_000_i64;
        let line = "1700000000\tfail\n";
        std::fs::write(state.join("github-failures"), line).unwrap();
        let writes = Home::new(home).state(State::AdapterWrites);
        std::fs::write(state.join("github-writes.log"), "one write\n").unwrap();
        for row in carry::rows() {
            if TOKEN_DIRS.contains(&row.new) {
                let dir = state.join(row.old);
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join("token"), "ghs_a_token").unwrap();
            }
        }
        // The folder of the old --access ask stands too: its Metadata-read
        // token must never answer the reads ask of the new one, and the
        // reads keep a folder of their own (#5226).
        let old_access = state.join("adapter-access");
        std::fs::create_dir_all(&old_access).unwrap();
        std::fs::write(old_access.join("token"), "ghs_a_token").unwrap();
        // The folder of the old --release ask stands too: the ask left the
        // table, and its kept token is no one's again (#5226).
        let old_release = state.join("adapter-release");
        std::fs::create_dir_all(&old_release).unwrap();
        std::fs::write(old_release.join("token"), "ghs_a_token").unwrap();
        // The failures file answers old; a write goes only to the new file.
        assert_eq!(adapter_fails::recent(home, at + 1).count, 1);
        adapter_fails::note_label(home, at + 2, "fail");
        assert!(state.join("adapter-failures").exists());
        let old_fails = state.join("github-failures");
        assert_eq!(std::fs::read_to_string(&old_fails).unwrap(), line);
        let old_writes = state.join("github-writes.log");
        assert_eq!(carry::readable(&writes), Some(old_writes));
        let config = home.join(".config/tehas");
        std::fs::create_dir_all(&config).unwrap();
        let old_key = config.join("github-app.pem");
        std::fs::write(&old_key, "-----BEGIN\n").unwrap();
        let new_key = config.join("adapter-app.pem");
        assert_eq!(carry::readable(&new_key), Some(old_key));
        // All five old settings answer, each with its notice; the new wins.
        let lines = [
            "TEHAS_GITHUB_APP_ID=1",
            "TEHAS_ADAPTER_APP_ID=42",
            "TEHAS_REPO=acme/widget",
            "TEHAS_ALLOWED_LABELERS=alice",
            "PI_ENSEMBLE_SUBAGENT_MODEL=test-model",
            "PI_ENSEMBLE_SUBAGENT_PROVIDER=test-provider",
            "TEHAS_GITHUB_RENEW_EVERY=3600",
            "TEHAS_GITHUB_APP_KEY=/h/tehas/app.pem",
            "TEHAS_GITHUB_API=https://gitea.example/api/v1",
            "TEHAS_GITHUB_WRITES_LOG=/h/tehas/writes.log",
        ];
        let mut host = Instance {
            lines: lines.into_iter().map(String::from).collect(),
            warned: Vec::new(),
        };
        let mut vars = Vars::new(
            [("HOME", "/h"), ("TEHAS_INSTANCE_DIR", "/i")]
                .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec())),
        );
        assert_eq!(load(&mut vars, &mut host, "1000"), Ok(()));
        for row in carry::rows().iter().filter(|r| r.kind == "setting") {
            let said = format!("setting `{}` is deprecated since 2.2", row.old);
            assert!(host.warned.iter().any(|w| w.starts_with(&said)), "{said}");
            assert!(!vars.is_set(row.old), "{} stands on", row.old);
        }
        assert_eq!(vars.text("TEHAS_ADAPTER_APP_ID"), "42", "the new name wins");
        assert_eq!(vars.text("TEHAS_ADAPTER_RENEW_EVERY"), "3600");
        remove_old_token_dirs(home);
        for row in carry::rows() {
            if TOKEN_DIRS.contains(&row.new) {
                assert!(!state.join(row.old).exists(), "{} stays behind", row.old);
            }
        }
        assert!(
            !old_access.exists(),
            "the folder of the old --access ask stays behind with its token"
        );
        assert!(
            !old_release.exists(),
            "the folder of the old --release ask stays behind with its token"
        );
    }

    struct Instance {
        lines: Vec<String>,
        warned: Vec<String>,
    }

    impl Host for Instance {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            path.ends_with("instance.env")
                .then(|| self.lines.join("\n").into_bytes())
        }
        fn source(&mut self, _file: &str, env: &Vars) -> Sourced {
            let mut vars: Vec<(Vec<u8>, Vec<u8>)> =
                env.iter().map(|(k, v)| (k.to_vec(), v.to_vec())).collect();
            for line in &self.lines {
                let (k, v) = line.split_once('=').unwrap();
                vars.push((k.as_bytes().to_vec(), v.as_bytes().to_vec()));
            }
            Sourced { vars, ok: true }
        }
        fn cpus(&mut self) -> i64 {
            8
        }
        fn warn(&mut self, line: &str) {
            self.warned.push(line.to_string());
        }
    }
}
