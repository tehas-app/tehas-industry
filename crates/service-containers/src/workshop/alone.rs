//! One run at a time over the workshop's container: whoever changes something
//! in it holds its lock from before the first change to after the last.
//!
//! A command that takes more than one lock takes them in one order: an
//! upgrade's own, this one, a factory's ([`Layout::factory_lock`]), the one of
//! the proxy's names ([`Layout::names_lock`]). What writes the names asks for an
//! [`Alone`], so nobody has theirs first.

use std::path::PathBuf;
use std::time::Duration;

use files::{Held, Lock, Locked};
use provision::create::Runner;
use provision::layout::Layout;

use super::{APPLIED, ON, Stop};
use crate::machine;

/// The variable by which an upgrade has the `workshop create` it starts wait
/// for its turn ([`in_turn`]). It says no more than that: a run that has it
/// takes the lock as any other does.
pub const WAITS: &str = "INDUSTRY_WORKSHOP_CREATE_WAITS";

/// How long a run waits for its turn: as long as one step of a `workshop
/// create` may take ([`provision::STEP_BOUND`]). One that holds the container
/// longer has several such steps to do, and a person decides then.
pub const TURN: Duration = provision::STEP_BOUND;

/// The lock's file. It stays, and only the lock on it counts; what is in it
/// names the run that took it last.
pub fn lock_file(l: &Layout) -> PathBuf {
    l.names_lock().with_file_name("industry-workshop.lock")
}

/// The run that may change the workshop's container, for as long as this
/// lives. The kernel ends it with the process, however that ends. Only
/// [`alone`] and [`in_turn`] give one, so what asks for it runs under the
/// lock.
#[derive(Debug)]
#[must_use = "the container is free again when this is dropped"]
pub struct Alone(#[expect(dead_code, reason = "held, not read")] Held);

/// Take the container for the run `command`. Refused at once while another
/// run has it, before this one changed anything.
///
/// Root's alone, as whoever can open the file can hold it.
pub fn alone(l: &Layout, command: &str) -> Result<Alone, Stop> {
    match take(l, command, None)? {
        Ok(alone) => Ok(alone),
        Err(holder) => Err(at_work(l, &holder)),
    }
}

/// [`alone`], where a run that finds another at work waits for it, `limit` at
/// most, and says so first. It is refused as there when the time is over.
pub fn in_turn(
    l: &Layout,
    command: &str,
    limit: Duration,
    say: &mut impl FnMut(&str),
) -> Result<Alone, Stop> {
    let holder = match take(l, command, None)? {
        Ok(alone) => return Ok(alone),
        Err(holder) => holder,
    };
    let minutes = limit.as_secs() / 60;
    say(&format!(
        "waiting for the run at work on the workshop's container{holder}, {minutes} minutes at \
         most"
    ));
    take(l, command, Some(limit))?.map_err(|holder| match at_work(l, &holder) {
        Stop::Failed(why) => Stop::Failed(format!("waited {minutes} minutes: {why}")),
        other => other,
    })
}

/// Who has the container is not this run.
fn at_work(l: &Layout, holder: &str) -> Stop {
    Stop::Failed(format!(
        "another run is at work on the workshop's container{holder}. This one changed nothing \
         there: run it again when that one has ended, and leave the lock {} where it is",
        lock_file(l).display()
    ))
}

/// The lock, or who has it.
fn take(l: &Layout, command: &str, wait: Option<Duration>) -> Result<Result<Alone, String>, Stop> {
    let lock = Lock::new().mode(0o600).refuse_links();
    let lock = match wait {
        Some(limit) => lock.wait(limit, Duration::from_millis(200)),
        None => lock,
    };
    match lock.take_as(&lock_file(l), &format!("industry {command}")) {
        Ok(held) => Ok(Ok(Alone(held))),
        Err(Locked::Held(path)) => Ok(Err(match files::holder(&path).as_str() {
            "" => String::new(),
            named => format!(": {named}"),
        })),
        Err(Locked::Failed(why)) => Err(Stop::Failed(why)),
    }
}

/// Whether the workshop's container runs with no record of a whole `workshop
/// create` ([`APPLIED`]) while no run has the container: a run takes the record
/// away before it changes the workshop, and leaves one as its last step. False
/// where the container does not say, as one that is stopped does not, and where it
/// is not known whether a run has the container. The lock is looked at on both
/// sides of the question, so neither a run that ends nor one that begins at it
/// counts.
pub fn create_did_not_end<R: Runner>(r: &R, l: &Layout) -> bool {
    let free = || matches!(files::is_held(&lock_file(l)), Ok(false));
    free() && matches!(machine::read(r, ON, APPLIED), Ok(None)) && free()
}

/// Industry's keys for a container, as text, read when they are asked for: under
/// the lock, so an `industry secrets unset` that ended before is seen, and one
/// that comes after finds what this run wrote.
#[derive(Clone, Copy)]
pub struct Keys<'a> {
    read: &'a dyn Fn() -> Result<String, String>,
    renew: Option<&'a Renew<'a>>,
    alone: &'a Alone,
}

/// Makes the key of this name anew in industry's secrets, in each layer that
/// sets it and that [`Keys`] are read from. What it has to say goes to the
/// second, and never a value.
pub type Renew<'a> = dyn Fn(&str, &mut dyn FnMut(&str)) -> Result<(), String> + 'a;

impl<'a> Keys<'a> {
    pub fn under(alone: &'a Alone, read: &'a dyn Fn() -> Result<String, String>) -> Keys<'a> {
        Keys {
            read,
            renew: None,
            alone,
        }
    }

    /// These, for a run that can make one anew where it stands.
    pub fn renewed_by(self, renew: &'a Renew<'a>) -> Keys<'a> {
        Keys {
            renew: Some(renew),
            ..self
        }
    }

    pub(crate) fn renew(&self) -> Option<&'a Renew<'a>> {
        self.renew
    }

    pub(crate) fn alone(&self) -> &'a Alone {
        self.alone
    }

    pub(crate) fn read(&self) -> Result<String, Stop> {
        (self.read)().map_err(Stop::Settings)
    }
}
