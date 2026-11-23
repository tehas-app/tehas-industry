//! The host side of a manual unlock, and the status the laptop shows.
//!
//! `industry fleet unlock|status <industry>` on the host runs these, as
//! the industry user, so nothing here needs root. They touch the fleet
//! state directory and nothing else: no factory file, no git, no
//! credential, and they start no process.
//!
//! An unlock never stops a rollout. It voids the ticket by moving the plan
//! file aside, so no ticket verifies against the host any more, the same
//! refusal an expired ticket gets. A live rollout asks about its approval
//! before each step, sees that, and stops between steps on its own, and
//! its lock goes with it. The lock itself is an `flock` the kernel drops
//! when its holder ends, so a run that died holds nothing: what it leaves
//! is its record in the lock file, which `--force` clears. A lock a live
//! process holds is never taken from it.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::Seconds;
use crate::lock::{self, HELD, Holder, LOCK};
use crate::ticket::TICKET_LIFE;
use provision::layout::Layout;

/// Where an unlock moves the plan file: beside it, so what was voided can
/// still be read, and out of the name every ticket is checked against.
pub const VOID: &str = "plan.void";

/// The exit code of a form the host does not take: 64, `EX_USAGE`.
pub const USAGE: u8 = 64;

/// The host-side forms, and only these.
pub const FORMS: &str = "industry fleet unlock <industry>
industry fleet unlock --force <industry>
industry fleet status <industry>";

/// One host-side command, as [`parse`] read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Form {
    /// Void the ticket; with `force`, also clear a lock no process holds.
    Unlock { industry: String, force: bool },
    /// Say what holds the industry, changing nothing.
    Status { industry: String },
}

/// The arguments after `industry fleet`. Exactly the forms of [`FORMS`]:
/// any other word, order, flag or count is refused, and so is an industry
/// that is not a name.
pub fn parse(args: &[String]) -> Result<Form, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (form, industry) = match args.as_slice() {
        ["unlock", i] => (Some(false), *i),
        ["unlock", "--force", i] => (Some(true), *i),
        ["status", i] => (None, *i),
        _ => return Err(format!("the fleet commands are:\n{FORMS}")),
    };
    if !settings::is_name(industry) {
        return Err(format!("{industry:?} is not an industry name"));
    }
    let industry = industry.to_owned();
    Ok(match form {
        Some(force) => Form::Unlock { industry, force },
        None => Form::Status { industry },
    })
}

/// What the lock file says of the last run that took it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    /// Nothing: no run took it, or `--force` cleared it.
    Empty,
    /// A record that does not parse, as after a holder that died
    /// mid-write.
    Unreadable,
    Holder(Holder),
}

/// The rollout lock, as an unlock or a status found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lock {
    /// No lock file: no rollout has run on this host.
    Absent,
    /// A live process holds it.
    Held(Record),
    /// No process holds it. The record is what the last holder left.
    Free(Record),
    /// No process held it and `--force` cleared the record shown.
    Cleared(Record),
}

/// The plan a ticket is checked against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    None,
    /// Written at this time, so its ticket expires by the time plus
    /// [`TICKET_LIFE`] at the latest: the laptop signs once the file is
    /// written.
    Written(Seconds),
    /// An unlock moved it aside, at this time.
    Void(Seconds),
}

/// What `industry fleet unlock` did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unlocked {
    pub industry: String,
    pub force: bool,
    /// When the plan it voided was written; `None` when there was none.
    pub voided: Option<Seconds>,
    pub lock: Lock,
}

impl Unlocked {
    /// What to tell the person, one line each.
    pub fn lines(&self) -> Vec<String> {
        let i = &self.industry;
        let mut l = vec![match self.voided {
            Some(t) => format!(
                "voided the ticket: the plan written at {} is now {VOID}, so no ticket verifies, as on expiry",
                utc(t)
            ),
            None => "no plan on the host, so no ticket to void".to_owned(),
        }];
        l.push(match &self.lock {
            Lock::Absent => "no lock: no rollout has run here".to_owned(),
            Lock::Held(r) => format!(
                "the lock is held by {}: it is not stopped. It stops before its next step and lets the lock go; `{}` follows it",
                who(r),
                follow(i)
            ),
            Lock::Free(Record::Empty) => "the lock is free".to_owned(),
            Lock::Free(r) => format!(
                "the lock is free; its record names {}, a run that ended. `industry-fleet unlock --force {i}` clears it",
                who(r)
            ),
            Lock::Cleared(Record::Empty) => "the lock was free, with nothing to clear".to_owned(),
            Lock::Cleared(r) => format!("cleared the lock left by {}", who(r)),
        });
        if self.force && matches!(self.lock, Lock::Held(_)) {
            l.push(format!(
                "--force clears only a lock no process holds; run it again once `{}` shows the run has ended",
                inspect(i)
            ));
        }
        l
    }

    /// 0, or [`HELD`] when `--force` found a live holder and so cleared
    /// nothing of the lock.
    pub fn code(&self) -> u8 {
        if self.force && matches!(self.lock, Lock::Held(_)) {
            HELD
        } else {
            0
        }
    }
}

/// What `industry fleet status` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub industry: String,
    pub plan: Plan,
    pub lock: Lock,
    /// When it looked.
    pub at: Seconds,
}

impl Status {
    /// The ticket and the lock, each with the command that resolves it.
    pub fn lines(&self) -> Vec<String> {
        let i = &self.industry;
        let ticket = match self.plan {
            Plan::None => "ticket: none, there is no plan on the host".to_owned(),
            Plan::Void(t) => format!(
                "ticket: void, an unlock voided the plan at {}. A new rollout of {i} shows its plan and asks again",
                utc(t)
            ),
            Plan::Written(t) if t + TICKET_LIFE <= self.at => format!(
                "ticket: expired by {}, for the plan written at {}",
                utc(t + TICKET_LIFE),
                utc(t)
            ),
            Plan::Written(t) => format!(
                "ticket: for the plan written at {}, expires by about {}. `industry-fleet unlock {i}` voids it",
                utc(t),
                utc(t + TICKET_LIFE)
            ),
        };
        let lock = match &self.lock {
            Lock::Absent => "lock: none, no rollout has run here".to_owned(),
            Lock::Held(r) => format!(
                "lock: held by {}. `industry-fleet unlock {i}` stops it before its next step",
                who(r)
            ),
            Lock::Free(Record::Empty) | Lock::Cleared(_) => {
                "lock: free, a new rollout can start".to_owned()
            }
            Lock::Free(r) => format!(
                "lock: free, its record names {}, a run that ended. `industry-fleet unlock --force {i}` clears it",
                who(r)
            ),
        };
        vec![ticket, lock]
    }
}

/// The command that follows the rollout unit's log on the host.
pub fn follow(industry: &str) -> String {
    format!("journalctl -fu {}", crate::unit::unit_name(industry))
}

fn inspect(industry: &str) -> String {
    lock::inspect(industry)
}

fn who(r: &Record) -> String {
    match r {
        Record::Holder(h) => format!("process {} since {}", h.pid, utc(h.since)),
        Record::Unreadable | Record::Empty => "a holder unknown, its record unreadable".to_owned(),
    }
}

/// Run one form on `layout`'s host at `now`: the lines to print and the
/// exit code.
pub fn host(layout: &Layout, form: &Form, now: Seconds) -> Result<(Vec<String>, u8), String> {
    match form {
        Form::Unlock { industry, force } => {
            let u = void_and_clear(layout, industry, *force)?;
            Ok((u.lines(), u.code()))
        }
        Form::Status { industry } => {
            let s = status(layout, industry, now)?;
            Ok((s.lines(), 0))
        }
    }
}

/// Void `industry`'s ticket and, with `force`, clear a lock no process
/// holds. The ticket goes first, so a live rollout is already bound to stop
/// whatever the lock says.
pub fn void_and_clear(layout: &Layout, industry: &str, force: bool) -> Result<Unlocked, String> {
    if !settings::is_name(industry) {
        return Err(format!("{industry:?} is not an industry name"));
    }
    let plan = layout.plan_file();
    let voided = match written(&plan)? {
        None => None,
        Some(t) => {
            let to = layout.fleet().join(VOID);
            std::fs::rename(&plan, &to)
                .map_err(|e| format!("move {} to {}: {e}", plan.display(), to.display()))?;
            Some(t)
        }
    };
    let lock = probe(layout, force)?;
    Ok(Unlocked {
        industry: industry.to_owned(),
        force,
        voided,
        lock,
    })
}

/// The ticket and the lock of `industry`, changing nothing.
pub fn status(layout: &Layout, industry: &str, now: Seconds) -> Result<Status, String> {
    if !settings::is_name(industry) {
        return Err(format!("{industry:?} is not an industry name"));
    }
    let plan = match written(&layout.plan_file())? {
        Some(t) => Plan::Written(t),
        None => match changed(&layout.fleet().join(VOID))? {
            Some(t) => Plan::Void(t),
            None => Plan::None,
        },
    };
    Ok(Status {
        industry: industry.to_owned(),
        plan,
        lock: probe(layout, false)?,
        at: now,
    })
}

/// When the file at `path` was last written, or `None` when there is none.
fn written(path: &Path) -> Result<Option<Seconds>, String> {
    match std::fs::metadata(path) {
        Ok(m) => Ok(Some(seconds(m.modified(), path)?)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// When the file at `path` was last moved or written, its status change,
/// or `None` when there is none.
fn changed(path: &Path) -> Result<Option<Seconds>, String> {
    use std::os::unix::fs::MetadataExt;
    match std::fs::metadata(path) {
        Ok(m) => Ok(Some(m.ctime())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn seconds(t: std::io::Result<std::time::SystemTime>, path: &Path) -> Result<Seconds, String> {
    let t = t.map_err(|e| format!("{}: {e}", path.display()))?;
    let d = t
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Seconds::try_from(d.as_secs()).map_err(|e| format!("{}: {e}", path.display()))
}

/// Look at the lock without waiting. A lock a process holds is reported and
/// left. A free one is taken for the moment it takes to read its record,
/// and with `clear` the record is emptied under it; it is let go when this
/// returns, by an unlock (see [`crate::lock::Held`]). The file is never made here and never
/// removed: `industry init` owns it, and only the `flock` decides.
fn probe(layout: &Layout, clear: bool) -> Result<Lock, String> {
    let path = layout.fleet().join(LOCK);
    let shown = path.display().to_string();
    let mut file = match OpenOptions::new().read(true).write(clear).open(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Lock::Absent),
        Err(e) => return Err(format!("{shown}: {e}")),
    };
    // A shared take is enough to see a holder, and a status needs no more.
    let taken = if clear {
        file.try_lock()
    } else {
        file.try_lock_shared()
    };
    match taken {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(Lock::Held(record(&mut file))),
        Err(TryLockError::Error(e)) => return Err(format!("{shown}: {e}")),
    }
    let mut held = crate::lock::Held(file);
    let found = record(&mut held.0);
    if !clear {
        return Ok(Lock::Free(found));
    }
    if found != Record::Empty {
        held.0
            .set_len(0)
            .and_then(|()| held.0.sync_data())
            .map_err(|e| format!("{shown}: clear the record: {e}"))?;
    }
    Ok(Lock::Cleared(found))
}

fn record(file: &mut File) -> Record {
    let mut text = String::new();
    if file.read_to_string(&mut text).is_err() {
        return Record::Unreadable;
    }
    if text.is_empty() {
        return Record::Empty;
    }
    match Holder::parse(&text) {
        Some(h) => Record::Holder(h),
        None => Record::Unreadable,
    }
}

/// `seconds` as an ISO 8601 instant in UTC, `2026-11-07T10:00:00Z`.
pub fn utc(seconds: Seconds) -> String {
    let days = seconds.div_euclid(86_400);
    let s = seconds.rem_euclid(86_400);
    // Days to a civil date, after Howard Hinnant's `civil_from_days`.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}
