//! `drain`, `undrain`, `upgrade`, `start`, `stop` and `destroy` on the
//! `incus` backend (spec, "Backends"). A drain is tehas's own, `tehas
//! drain`, and never stops a cycle (AGENTS.md rule 3). The machine is
//! upgraded, stopped or destroyed only once its factory is drained and no
//! cycle runs.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bounded::{outside_quotes, quoted, replace_outside, word};
use chrono::{DateTime, SubsecRound, Utc};

use factory_api::factory::{ReadFailure, quote};
use factory_api::{Limit, LimitState};
use industry_loop::control::{ReadFrom, Stands};

use crate::archive;
use crate::create::{self, Runner, as_user, ids, install, run_steps, staging};
use crate::cycles;
use crate::hold::{self, Hold};
use crate::incus::argv::stop_by_hand;
use crate::incus::factory::{
    Backend, Factory, Output, first_said, installed_tehas, installed_tehas_script, no_program,
    no_user,
};
use crate::installed::{self, Install, Untold};
use crate::layout::{Layout, as_root};
use crate::machines::{
    Did, Ended, Fault, Force, GuestCommand, Ids, MachineState, Machines, Note, Refusal, Run,
    Target, Who,
};
use crate::patch_line::{self, Beside};
use settings::{FactoryChange, Locked};

/// How long one `tehas drain --wait` waits. The backend's `RUN_TIMEOUT` covers
/// the whole call, and while a cycle runs tehas waits all of this, so what is
/// left must cover `incus`, `runuser` and tehas's start. The drain loop asks
/// again until no cycle runs, so a shorter wait means more calls, not a
/// shorter drain.
pub const DRAIN_WAIT: u32 = 5;

/// How long a drain waits for its cycles before it gives up waiting. The
/// bound ends the wait, never a cycle (AGENTS.md rule 3): the drain stays in
/// place and the cycles run on. Without it a cycle that never ends kept the
/// command, the gate's request and an upgrade waiting forever.
pub const DRAIN_FOR: Duration = Duration::from_secs(30 * 60);

/// How often a drain says it still waits while the same cycles run.
pub const STILL_EVERY: Duration = Duration::from_secs(5 * 60);

/// How long a stop and a create wait for a drained factory to say which cycles
/// run ([`UNSAID`]): as long as tehas itself waits for a poll.
pub const POLL_FOR: Duration = Duration::from_secs(10 * 60);

/// What a factory that is not drained and names no cycle leaves open. It is no
/// word that none runs.
const UNSAID: &str = "the factory cannot say yet which cycles run: a poll of it may hold the lock, a cycle may \
     have ended without its record, or the folder of its cycles or its state store cannot be read \
     (tehas drain on the factory names the next step)";

/// The reason `tehas drain` gives its limit.
const DRAINING: &str = "draining";

/// The value of the drain note (`Note::Drain`) that says the drain the
/// machine holds is an upgrade's. tehas's limit says only "draining", so
/// without it a drain that a failed upgrade left looks like a person's, and
/// the upgrade that then succeeds keeps it: tehas-tehas stood drained for
/// a night that way. The note is industry's own record of the machine, not
/// a factory file (AGENTS.md rule 1).
const BY_UPGRADE: &str = "upgrade";

/// The way out of an upgrade whose archive fails.
const WITHOUT_ARCHIVE: &str = "To upgrade the factory without an archive, take [archive] out of industry.toml, and \
     put it back after the upgrade: while it is out, no factory of this host is archived. The factory keeps the lines of its history, but tehas \
     removes the logs of its cycles after seven days: archive again before that";

/// Whether `name`'s machine carries an upgrade's mark: `Ok(false)` when it
/// carries none, and the failure when the mark does not read, kept apart
/// from no. The loop reads it once a turn for each factory and sends no
/// limit to a factory under the mark, so a stale status read during the
/// upgrade never replaces its drain.
pub fn upgrade_marked<R: Runner>(runner: &R, name: &str) -> Result<bool, String> {
    let m = hold::machine(name).map_err(|e| e.to_string())?;
    runner
        .machines()
        .note(&m, Note::Drain)
        .map(|text| text.as_deref() == Some(BY_UPGRADE))
        .map_err(|e| e.to_string())
}

/// Whether the drain `name` holds was set by an upgrade. A read that fails
/// is no: the drain is then kept, as a person's would be.
fn upgrade_drained<R: Runner>(runner: &R, name: &str) -> bool {
    upgrade_marked(runner, name).unwrap_or(false)
}

/// Set the upgrade's mark on `name`, or clear it, and say why when that
/// failed.
fn set_upgrade_mark<R: Runner>(runner: &R, name: &str, on: bool) -> Result<(), String> {
    let m = hold::machine(name)
        .map_err(|e| format!("the drain's mark on {name} was not changed: {e}"))?;
    let port = runner.machines();
    let done = if on {
        port.set_note(&m, Note::Drain, BY_UPGRADE)
    } else {
        port.clear_note(&m, Note::Drain)
    };
    done.map_err(|e| e.to_string())
}

/// A drain asked for by a person is theirs from then on, so it loses the
/// mark an upgrade may have left: the next upgrade keeps it. A person's
/// undrain takes the mark off through [`undrain_asked`], which stops when
/// it cannot.
pub fn forget_upgrade_drain<R: Runner>(runner: &R, name: &str, say: &mut impl FnMut(&str)) {
    if upgrade_drained(runner, name)
        && let Err(e) = set_upgrade_mark(runner, name, false)
    {
        say(&e);
    }
}

/// The state of a factory's machine.
pub use crate::machines::Presence as Machine;

/// The factory's machine, when its name is one Incus could hold.
fn target(name: &str) -> Option<Target> {
    hold::machine(name).ok().map(Target::Factory)
}

/// The machine of a factory [`machine`] has found there.
fn found(name: &str) -> Result<Target, String> {
    target(name).ok_or_else(|| "no machine".to_owned())
}

/// One read says the machine is gone and the strict read says it is there:
/// nothing is guessed from a pair that disagrees.
const GONE_AND_THERE: &str = "its state says it is not there and the host's list says it is";

/// What the machine reads say, with the port's own answer kept: [`machine`]
/// reads it as the state, and [`destroy`] asks with it what it cannot see.
enum Shape {
    /// There, at this presence.
    There(Machine),
    /// Gone by the state and by the strict list alike.
    Gone,
    /// The state says it is not there and the host's list says it is.
    Disagrees,
    /// A read says the host's machine tools cannot be reached, in its words.
    Unreachable(String),
}

/// The strict pair of reads: the state, and the list that says it gone.
/// The answer that a machine is not there needs both; a pair that
/// disagrees, and a read that cannot answer, are kept apart from gone.
fn shape<R: Runner>(runner: &R, name: &str) -> Result<Shape, String> {
    let Some(t) = target(name) else {
        return Ok(Shape::Gone);
    };
    let port = runner.machines();
    match port.state(&t) {
        Ok(Machine::Missing) => match port.exists(&t) {
            Ok(false) => Ok(Shape::Gone),
            Ok(true) => Ok(Shape::Disagrees),
            Err(Fault::Unreachable(w)) => Ok(Shape::Unreachable(w.to_string())),
            Err(e) => Err(e.to_string()),
        },
        Ok(p) => Ok(Shape::There(p)),
        Err(Fault::Unreachable(w)) => Ok(Shape::Unreachable(w.to_string())),
        Err(e) => Err(e.to_string()),
    }
}

/// The state of `name`'s machine. The answer that a machine is not there
/// is the port's strict read's: a person is not told "no machine" on a
/// read that cannot answer.
pub fn machine<R: Runner>(runner: &R, name: &str) -> Result<Machine, String> {
    match shape(runner, name)? {
        Shape::There(p) => Ok(p),
        Shape::Gone => Ok(Machine::Missing),
        Shape::Disagrees => Err(GONE_AND_THERE.to_owned()),
        Shape::Unreachable(w) => Err(w),
    }
}

fn issues(running: &[u64]) -> String {
    running
        .iter()
        .map(|i| format!("#{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A limit the factory holds until it is cleared.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Held {
    No,
    Drain,
    /// A person's, with its reason.
    Person(String),
    /// A limit in a state industry does not know: it may hold the factory,
    /// so nothing replaces or clears it.
    Unknown,
}

async fn limit<B: Backend>(backend: &B, name: &str) -> Result<Limit, String> {
    let shown = Factory::new(backend, name)
        .limit_read()
        .await
        .map_err(|e| e.to_string())?;
    Ok(shown.limit)
}

fn held_by(limit: &Limit) -> Held {
    if !industry_loop::control::limit_known(limit) {
        return Held::Unknown;
    }
    match &limit.reason {
        _ if !limit.lasts() => Held::No,
        Some(r) if r == DRAINING => Held::Drain,
        r => Held::Person(r.clone().unwrap_or_else(|| "no reason".to_owned())),
    }
}

async fn held<B: Backend>(backend: &B, name: &str) -> Result<Held, String> {
    Ok(held_by(&limit(backend, name).await?))
}

/// The factory's own words for a machine whose create stopped before the
/// instance was pushed. Each shape is pinned to the command that answers
/// it and to the exit that command gives for it: only `tehas limit`
/// failing at exit 78 with the machine's `instance.env` not there, and
/// only `tehas status` at exit 3 saying the health file is missing
/// because the dispatcher has not run. The machine's stderr is its own
/// text, so nothing else reads as these shapes: a wrong command, a wrong
/// exit or other words at all is a real failure, and keeps stopping the
/// command that met it.
///
/// A create that stopped during the install leaves no tehas in the
/// factory user's home at all, so either read ends at `runuser`, which
/// exits 1 when it cannot find the program it is to run, in words the
/// backend alone reads ([`no_program`]): that too is a factory that never
/// came up (tehas-app/tehas-industry#3179), or one that lost its program.
/// A drain, a stop and a destroy ask which ([`idle`]).
fn never_ran(f: &ReadFailure) -> bool {
    let (command, reason) = parts(f);
    if program_gone(f).is_some() {
        return true;
    }
    match command {
        "tehas limit" => {
            reason.starts_with("exit 78:")
                && reason.contains("instance.env")
                && reason.contains("No such file or directory")
        }
        "tehas status" => {
            reason.starts_with("exit 3:")
                && reason.contains("health.json")
                && reason.contains("dispatcher has not run")
        }
        _ => false,
    }
}

/// Whether the read failed because the machine has no such user: its create was
/// cut before it made one, or the settings name another than the factory's.
/// Nothing here tells the two apart, and a factory may work under the other name.
fn user_gone(f: &ReadFailure) -> bool {
    let (command, reason) = parts(f);
    matches!(command, "tehas limit" | "tehas status") && no_user(reason)
}

/// Why a drain, a stop and a destroy do nothing on such a machine ([`user_gone`]),
/// whatever cycles it shows: the factory cannot be drained. One way for each
/// cause.
fn no_user_there(project: Option<&str>, name: &str) -> String {
    format!(
        "the machine has no user of the name that [backend] user in industry.toml gives, so its \
         factory cannot be asked; nothing was changed. Either the name is wrong: put it right and \
         run this again. Or a create was cut before it made the user: where the machine is to go, \
         stop it by hand ({}), which ends any cycle it runs, then destroy it (sudo industry \
         factory destroy {name} --delete-disk)",
        stop_by_hand(project, name)
    )
}

/// The command a read of the factory failed on, and why: the first line of
/// what the machine said, since words are looked for in it.
fn parts(f: &ReadFailure) -> (&str, &str) {
    let (command, reason) = match f {
        ReadFailure::Failed {
            command, reason, ..
        }
        | ReadFailure::Unreadable {
            command, reason, ..
        } => (command, reason),
    };
    (command, first_said(reason))
}

/// The factory's user, when the read failed because the tehas program is
/// not in that user's home.
fn program_gone(f: &ReadFailure) -> Option<&str> {
    let (command, reason) = parts(f);
    no_program(reason).filter(|_| matches!(command, "tehas limit" | "tehas status"))
}

/// What a factory lacks that answered [`never_ran`] and whose machine shows no
/// cycle.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Lacks {
    /// Its machine holds no instance.
    Instance,
    /// Its machine holds an instance and no tehas program.
    Program,
}

impl Lacks {
    /// As a stop and a destroy say it once the machine is stopped or gone.
    fn said(self) -> &'static str {
        match self {
            Lacks::Instance => "its factory had no instance, and the machine showed no cycle",
            Lacks::Program => "its factory had no tehas program, and the machine showed no cycle",
        }
    }
}

/// What the factory lacks that answered `f`, which [`never_ran`] took, once its
/// machine shows no cycle. Its words are no proof: one at work that lost its health
/// file or its `instance.env` says the same, and so does one that works as
/// another user than the settings name. A machine with an instance and no tehas
/// program is one of two: its first create was cut after it pushed the instance
/// and before `tehas setup` put the program in place, and no cycle ever ran; or
/// it lost the program later, and a cycle started before that may still run. So
/// the machine is asked, without the program ([`cycles::now`]). A cycle that
/// runs, and no answer, are an error. Where `tehasbot` still
/// stands, the factory's timer may start another cycle all the same, and
/// without the program no drain keeps it from that
/// (tehas-app/tehas-industry#3219).
fn idle<R: Runner>(runner: &R, name: &str, f: &ReadFailure) -> Result<Lacks, String> {
    let owner = program_gone(f);
    let (gone, put_back, fails) = match owner {
        Some(_) => (
            "the machine runs and holds the factory's instance, but not its tehas program",
            format!(
                ", or put the program back first (sudo industry factory create {name}; one that \
                 refuses the tag names the way)"
            ),
            "both fail",
        ),
        None => (
            "the factory says that it never came up",
            String::new(),
            "that fails",
        ),
    };
    let by_hand = stop_by_hand(runner.project(), name);
    let untold = |e: String| {
        format!(
            "{gone}, and whether a cycle runs cannot be told: {e}; nothing was changed. Run this \
             again{put_back}. Where {fails} and the machine is to go, stop it \
             ({}), which ends any cycle it runs, then destroy it (sudo industry factory destroy {name} --delete-disk)",
            by_hand
        )
    };
    let instance = match owner {
        Some(user) => create::instance_there(runner, name, user).map_err(untold)?,
        None => false,
    };
    let cycles = cycles::now(runner, name).map_err(untold)?;
    if !cycles.is_empty() {
        return Err(format!(
            "{gone}, and a cycle is still at work: {}; nothing was changed. Run this again once it \
             has ended. To end it all the same, stop the machine by hand ({})",
            cycles::named(&cycles),
            by_hand
        ));
    }
    Ok(match instance {
        true => Lacks::Program,
        false => Lacks::Instance,
    })
}

/// A time as tehas writes and takes it.
fn stamp(at: DateTime<Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// What a drain says before it replaces `limit`, as `tehas limit` showed it at
/// `now`: which limit that is, where the loop would leave it alone, and what
/// sets it again. None for a limit of the loop's own, an expired one or none.
fn replaces(limit: &Limit, now: DateTime<Utc>) -> Option<String> {
    match industry_loop::control::stands(limit, ReadFrom::Factory, now.timestamp())? {
        Stands::Until(until) => Some(with_end(limit, until)),
        Stands::Unreadable => Some(
            "the factory cannot read its limit, so which one it is cannot be told; the drain replaces it".to_owned(),
        ),
        // Until cleared or in an unknown state: a drain is there already, or
        // is refused.
        Stands::Cleared | Stands::Unknown => None,
    }
}

/// The most characters of a reason that `tehas limit` keeps
/// (`vendor/tehas/host/docs/api.md`, "tehas limit").
const LIMIT_REASON_MAX: usize = 200;

/// [`replaces`] of a limit that ends at `until`. A person wrote its reason:
/// one that hides something is shown in plain characters, and one longer than
/// [`LIMIT_REASON_MAX`] is cut. Neither is in the line that sets the limit
/// again, which would write it back changed.
fn with_end(limit: &Limit, until: DateTime<Utc>) -> String {
    let until = stamp(until);
    let cycles = match limit.cycles {
        Some(1) => "1 cycle".to_owned(),
        Some(n) => format!("{n} cycles"),
        None => "cycles not said".to_owned(),
    };
    let (reason, aside, option) = match limit.reason.as_deref().filter(|r| !r.is_empty()) {
        None => ("no reason".to_owned(), "", String::new()),
        Some(r) if wire::view_list::hides(r) || r.chars().count() > LIMIT_REASON_MAX => {
            let kept: String = r.chars().take(LIMIT_REASON_MAX).collect();
            let cut = match kept.len() < r.len() {
                true => " (cut after 200 characters)",
                false => "",
            };
            let shown = match wire::view_list::hides(&kept) {
                true => crate::releases::plain(&kept),
                false => kept,
            };
            (
                format!("reason {}{cut}", quote(&shown)),
                " (its reason stands above and is not in the line)",
                String::new(),
            )
        }
        Some(r) => (
            format!("reason {}", quote(r)),
            "",
            format!(" --reason {}", quote(r)),
        ),
    };
    let again = limit.cycles.map_or_else(String::new, |cycles| {
        let plan = match limit.plan {
            Some(true) => " --plan on",
            Some(false) => " --plan off",
            None => "",
        };
        format!(
            ". To set it again after the undrain, run as the factory's user{aside}: tehas limit set --cycles {cycles}{plan} --until {until}{option}"
        )
    });
    format!(
        "it holds a limit industry did not set: {cycles} until {until}, {reason}; the drain replaces it, and an undrain does not put it back{again}"
    )
}

/// What the undrain of an upgrade says at `now` of the limit its drain
/// replaced and [`replaces`] named: None once that limit would have ended.
fn not_put_back(limit: &Limit, now: DateTime<Utc>) -> Option<String> {
    let until = limit.until.filter(|until| *until > now)?;
    Some(format!(
        "the limit until {} that the drain replaced is not put back, as said above",
        stamp(until)
    ))
}

/// The limit as a line says it: its state, and when it ends if it does.
fn told(limit: &Limit) -> String {
    let state = match limit.state {
        LimitState::None => "none",
        LimitState::Ok => "ok",
        LimitState::Expired => "expired",
        LimitState::Unreadable => "unreadable",
        _ => "unknown",
    };
    match limit.until {
        Some(until) => format!("{state} until {}", stamp(until)),
        None => state.to_owned(),
    }
}

fn person(reason: &str) -> String {
    format!(
        "it holds a limit a person set until cleared ({}); a drain would replace it, so clear it on the factory first",
        quoted(reason)
    )
}

const UNKNOWN_LIMIT: &str = "its limit is in a state industry does not know, and may hold the factory; a drain would replace it, so read `tehas limit` on the factory first";

/// Why [`drain_then`] did not end drained.
enum DrainStopped {
    /// The wait ended with the drain in place: cycles still run, or may.
    Waiting(String),
    Failed(String),
}

impl DrainStopped {
    fn why(self) -> String {
        match self {
            DrainStopped::Waiting(why) | DrainStopped::Failed(why) => why,
        }
    }

    /// Its words, with the way out of a drain that stands.
    fn undrain_named(self, name: &str) -> String {
        match self {
            DrainStopped::Waiting(why) => {
                format!("{why} (industry factory undrain {name} clears it)")
            }
            DrainStopped::Failed(why) => why,
        }
    }
}

impl From<String> for DrainStopped {
    fn from(why: String) -> DrainStopped {
        DrainStopped::Failed(why)
    }
}

/// Drain the factory and wait until no cycle runs, for at most `bound`. The
/// drain lasts until `undrain`, so stopping this command, or the bound
/// passing, leaves it in place. The factory's word that it is drained counts
/// once its machine shows no cycle either ([`cycles::now`]): while
/// it shows one the wait goes on, and no answer ends it with the reason.
///
/// Calls `asked` just before `tehas drain` first
/// runs, and `placed` once the factory holds the drain, before any wait:
/// a drain cut off while it waits is still in place. Between the two the
/// drain may stand or not: a run that failed or did not answer may have
/// written the limit all the same. A limit that the loop would leave alone is
/// named before that ([`replaces`]); the answer is the one with an end time
/// that the drain replaced, for the undrain to name.
async fn drain_then<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    bound: Duration,
    say: &mut impl FnMut(&str),
    placed: &mut impl FnMut(),
    asked: &mut impl FnMut(),
) -> Result<Option<Limit>, DrainStopped> {
    // The limit read says both who holds the factory and whether the
    // factory ever came up: a machine whose create stopped before the
    // instance was pushed answers with its own words for it, and has no
    // cycle to drain. Any other answer that does not read keeps failing.
    let replaced = match Factory::new(backend, name).limit_read().await {
        Err(f) if never_ran(&f) => {
            say(match idle(runner, name, &f)? {
                Lacks::Instance => {
                    "drained: the factory says that it holds no instance yet, and the machine \
                     shows no cycle; create it again, or stop and destroy it"
                }
                Lacks::Program => {
                    "the machine shows no cycle now, but it holds no tehas program, so it keeps no \
                     drain; create it again, or stop and destroy it"
                }
            });
            return Ok(None);
        }
        Err(f) if user_gone(&f) => return Err(no_user_there(runner.project(), name).into()),
        Err(f) => return Err(f.to_string().into()),
        Ok(shown) => match held_by(&shown.limit) {
            Held::Person(reason) => return Err(person(&reason).into()),
            Held::Unknown => return Err(UNKNOWN_LIMIT.to_owned().into()),
            Held::No | Held::Drain => replaces(&shown.limit, Utc::now()).and_then(|line| {
                say(&line);
                (shown.limit.state == LimitState::Ok).then_some(shown.limit)
            }),
        },
    };
    let began = tokio::time::Instant::now();
    let mut last: Option<Option<String>> = None;
    let mut said_at = began;
    let mut first = true;
    asked();
    loop {
        let round = tokio::time::Instant::now();
        let read = Factory::new(backend, name)
            .drain_wait_read(DRAIN_WAIT)
            .await;
        // An answer that does not read still placed the drain: the drain
        // stands from the moment tehas answers, so `placed` runs for it
        // before the error, as it did when the read was this loop's own.
        if first && matches!(&read, Err(ReadFailure::Unreadable { .. })) {
            placed();
            first = false;
        }
        let d = read.map_err(|e| e.to_string())?;
        if first {
            placed();
            first = false;
        }
        let running = if d.drained {
            let units = cycles::now(runner, name).map_err(|e| {
                DrainStopped::Waiting(format!(
                    "the factory says that it is drained, but whether a cycle runs on its machine \
                     cannot be told: {e}; the drain stays in place and no cycle was stopped"
                ))
            })?;
            if units.is_empty() {
                say("drained: no cycle runs, and none starts until undrain");
                return Ok(replaced);
            }
            Some(cycles::named(&units))
        } else {
            (!d.running.is_empty()).then(|| issues(&d.running))
        };
        let now = tokio::time::Instant::now();
        let waited = now - began;
        if waited >= bound {
            let waited = minutes(waited);
            let why = match running {
                Some(running) => format!("{running} still running after {waited}"),
                None => format!("after {waited} {UNSAID}"),
            };
            return Err(DrainStopped::Waiting(format!(
                "{why}: stopped waiting, but the drain stays in place and no cycle was stopped"
            )));
        }
        if last.as_ref() != Some(&running) {
            say(&match &running {
                Some(running) => format!("draining; waiting for {running} to finish"),
                None => format!("draining; {UNSAID}"),
            });
            last = Some(running);
            said_at = now;
        } else if now - said_at >= STILL_EVERY {
            let waited = minutes(waited);
            say(&match &running {
                Some(running) => format!("still waiting for {running} after {waited}"),
                None => format!("still waiting after {waited}: {UNSAID}"),
            });
            said_at = now;
        }
        // tehas may have answered at once, as where it had nothing to wait for.
        tokio::time::sleep_until(round + Duration::from_secs(DRAIN_WAIT.into())).await;
    }
}

/// A person's drain: `drain`, and the factory keeps `note` from the moment
/// it holds the drain, so the sweep shows it held on purpose. A note that
/// cannot be kept is said; the drain stands either way. `lock` is the
/// factory's ([`drain_lock`]), let go once the drain and its note stand: the
/// wait for the cycles keeps nobody out.
pub async fn drain_held<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    note: &Hold,
    bound: Duration,
    mut lock: Option<settings::Held>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let mut kept = None;
    let done = drain_then(
        runner,
        backend,
        name,
        bound,
        say,
        &mut || {
            kept = Some(hold::write(runner, name, note));
            drop(lock.take());
        },
        &mut || {},
    )
    .await
    .map(|_| ())
    .map_err(|e| e.undrain_named(name));
    if let Some(Err(e)) = kept {
        say(&format!(
            "{e}; the drain holds, but the sweep will not show why"
        ));
    }
    done
}

/// A person's undrain: `undrain`, and the hold note goes as soon as the
/// clear of the drain is confirmed, before the wait for a poll, so an
/// undrain whose wait fails leaves no note of a drain that is gone. `lock` is
/// the factory's ([`drain_lock`]), let go with that note.
pub async fn undrain_held<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    lock: Option<settings::Held>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    undrain_then(runner, backend, name, say, move || {
        let _until_the_note_is_gone = lock;
        match hold::read(runner, name) {
            Ok(None) => Ok(None),
            // A note that does not read is no use to anyone either.
            Ok(Some(_)) | Err(_) => {
                hold::clear(runner, name).map_err(|e| format!("the drain is gone, but {e}"))?;
                Ok(Some("the hold note is cleared"))
            }
        }
    })
    .await
}

/// `industry factory undrain`, from the command line or the gate: the
/// upgrade's mark comes off first, and then [`undrain_held`]. The loop
/// gives no limit to a factory under the mark, or one whose mark does not
/// read, so a factory undrained with the mark still on would get no limit
/// again. A mark that cannot be read or cleared stops the undrain before
/// anything else, and the drain is kept. The record of an install that did
/// not end stays, and is said: a factory that runs is not one whose upgrade
/// was finished. `lock` is the factory's, as [`undrain_held`] has it.
pub async fn undrain_asked<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    lock: Option<settings::Held>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let marked = match upgrade_marked(runner, name) {
        Ok(false) => false,
        Ok(true) => set_upgrade_mark(runner, name, false)
            .map(|()| true)
            .map_err(|e| {
                format!(
                    "the upgrade's mark on {name} was not cleared: {e}; the drain is kept, as a factory undrained under the mark would get no limit again"
                )
            })?,
        Err(e) => {
            return Err(format!(
                "the upgrade's mark on {name} did not read: {e}; the drain is kept, as a factory undrained under the mark would get no limit again"
            ));
        }
    };
    let undrained = undrain_held(runner, backend, name, lock, say).await;
    // An upgrade that was killed could not say it itself.
    let plugins_off =
        undrained.is_ok() && marked && runner.kit_words().contains(&factory_api::PLUGIN_FLEET);
    // Said too when the undrain failed: the wait for a poll may be all that
    // did, with the drain gone. The end of the install switches the plugins
    // on, so that is the one way out then. An upgrade that stopped before its
    // install had begun switched none off, and nothing is said of them.
    let plugins = match plugins_off {
        true => format!("; the plugins of {name} may be switched off until then"),
        false => String::new(),
    };
    match installed::tell(runner, name) {
        // An upgrade asks the factory's own program before it does anything.
        Ok(Some(Install::Begun(tag)))
            if undrained.is_err() && installed_tag(backend, name).await.is_err() =>
        {
            say(&format!(
                "the install of {tag} on it did not finish, and its own program does not answer; what finishes it: {}; a create that refuses the tag names the way",
                set_up_again(name)
            ));
        }
        Ok(Some(Install::Begun(tag))) => say(&format!(
            "the install of {tag} on it did not finish: sudo industry factory upgrade {name} --tag {tag} finishes it{plugins}"
        )),
        Ok(_) => {}
        Err(Untold::Fault(why) | Untold::Unread(why)) => {
            // A create takes a drained factory, and this one may be none now.
            let gone = undrained.is_ok() || matches!(held(backend, name).await, Ok(Held::No));
            let drain = match gone {
                true => format!("sudo industry factory drain {name}, "),
                false => String::new(),
            };
            let plugins = match plugins_off {
                true => format!(
                    "; the plugins of {name} may be switched off until that has gone through"
                ),
                false => String::new(),
            };
            say(&format!(
                "whether the last install on {name} finished cannot be told: {why}. To do it again: {drain}sudo industry factory create {name}, then sudo industry factory undrain {name}; a create that refuses the tag names the way{plugins}"
            ));
        }
    }
    undrained
}

/// What sets factory `name` up again at the tag in its `factory.toml`, asks its
/// own program nothing, and ends the upgrade's drain.
fn set_up_again(name: &str) -> String {
    format!(
        "sudo industry factory create {name} does{}",
        then_undrain(name)
    )
}

/// What ends the drain once a create has gone through.
fn then_undrain(name: &str) -> String {
    format!(", and sudo industry factory undrain {name} then ends the drain")
}

/// Whole minutes, as `12m`.
fn minutes(d: Duration) -> String {
    format!("{}m", d.as_secs() / 60)
}

/// How long an undrain waits for a poll to show the factory free once its
/// drain is cleared: two of the dispatcher's polls, which come every two
/// minutes (tehas's `host/docs/api.md`).
const STATUS_FOR: Duration = Duration::from_secs(4 * 60);

/// How often the undrain reads the status while it waits.
const STATUS_EVERY: Duration = Duration::from_secs(15);

/// What an undrain names when no poll shows the factory free: the dispatch
/// timer that runs the polls, and the ask for one.
fn no_poll() -> String {
    format!(
        "check, as the factory's user, that its dispatch timer runs (`systemctl --user is-active {}`), then ask a poll with `tehas wake` and read `tehas status`",
        create::DISPATCH_TIMER
    )
}

/// Why `limit` still holds the factory, or None when it holds nothing.
fn holds(limit: &Limit) -> Option<String> {
    match held_by(limit) {
        Held::No if limit.state != LimitState::Unreadable => None,
        Held::No => Some("the factory cannot read its limit".to_owned()),
        Held::Drain => Some("a drain stands again".to_owned()),
        Held::Person(reason) => Some(format!(
            "a limit a person set stands until cleared ({})",
            quoted(&reason)
        )),
        Held::Unknown => Some("its limit is in a state industry does not know".to_owned()),
    }
}

/// Ask the factory for a poll, best-effort: an ask that fails is said, and
/// the status read after it decides.
async fn wake<B: Backend>(backend: &B, name: &str, say: &mut impl FnMut(&str)) {
    if let Err(e) = Factory::new(backend, name).wake().await {
        say(&format!("the factory was not asked for a poll: {e}"));
    }
}

/// Once `tehas limit` holds nothing at `at`: ask the factory for a poll,
/// check that `tehas limit`, which the dispatcher obeys, still holds
/// nothing, then wait, for at most [`STATUS_FOR`] and reading every
/// [`STATUS_EVERY`], for a status written at or after `at` that shows no
/// limit. The loop asks for the limit itself, but takes a factory with no
/// fresh status for down, so the undrain is confirmed only by a poll
/// (tehas-app/tehas-industry#3197). Nothing is cleared here: a drain or a
/// person's hold placed meanwhile is kept, and said. With no such status
/// in time it fails, naming the dispatch timer and the poll to ask, and so it
/// does at an interrupt.
async fn settle<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    at: DateTime<Utc>,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    wake(backend, name, say).await;
    let now = limit(backend, name).await.map_err(|e| {
        format!(
            "`tehas limit` does not read after the clear ({e}); {}",
            no_poll()
        )
    })?;
    if let Some(why) = holds(&now) {
        return Err(format!(
            "after the clear {why}: it is kept and nothing is cleared; read `tehas limit` on the factory"
        ));
    }
    let began = tokio::time::Instant::now();
    loop {
        let why = match Factory::new(backend, name).status_read().await {
            Err(e) => format!("its status does not read ({e})"),
            Ok(s) if s.time() < at || s.stale => {
                "no poll has written its status since the clear".to_owned()
            }
            Ok(s) => {
                let held = !industry_loop::control::limit_known(&s.limit)
                    || s.limit.lasts()
                    || s.limit.state == LimitState::Unreadable;
                if !held {
                    return Ok(());
                }
                // A poll since the clear still shows a hold: one placed
                // meanwhile is kept, never cleared.
                let now = limit(backend, name).await.map_err(|e| {
                    format!(
                        "`tehas limit` does not read while the undrain waits ({e}); {}",
                        no_poll()
                    )
                })?;
                if let Some(why) = holds(&now) {
                    return Err(format!(
                        "while the undrain waited {why}: it is kept and nothing is cleared; read `tehas limit` on the factory"
                    ));
                }
                "its status still holds it".to_owned()
            }
        };
        let waited = tokio::time::Instant::now() - began;
        if waited >= STATUS_FOR {
            return Err(format!(
                "`tehas limit` shows no hold, but {why} after {}, so the undrain is not confirmed: {}",
                minutes(waited),
                no_poll()
            ));
        }
        tokio::select! {
            biased;
            () = interrupted(runner) => return Err(format!(
                "interrupted while the undrain waited for a poll: `tehas limit` shows no hold, but {why}, so the undrain is not confirmed: {}",
                no_poll()
            )),
            () = tokio::time::sleep(STATUS_EVERY) => {}
        }
    }
}

/// What [`clear_drain`] found and did, with when `tehas limit` was read
/// holding nothing: a status written since is a poll's after it.
enum Cleared {
    /// No drain stood: the limit as `tehas limit` showed it.
    Nothing { before: Limit, at: DateTime<Utc> },
    /// The drain is cleared: the limit `tehas limit` shows after the clear,
    /// which holds nothing.
    Drain { after: Limit, at: DateTime<Utc> },
}

impl Cleared {
    fn at(&self) -> DateTime<Utc> {
        match self {
            Cleared::Nothing { at, .. } | Cleared::Drain { at, .. } => *at,
        }
    }

    /// The line an undrain ends with.
    fn said(&self) -> String {
        match self {
            Cleared::Nothing { before, .. } => {
                format!("not drained, nothing to clear; its limit: {}", told(before))
            }
            Cleared::Drain { after, .. } => format!(
                "undrained: the drain is cleared and the loop sets its limits again; its limit: {}",
                told(after)
            ),
        }
    }
}

/// The time now, to the whole second a status's time is written in: a
/// status written in the same second still counts as since.
fn this_second() -> DateTime<Utc> {
    Utc::now().trunc_subsecs(0)
}

/// Clear a drain, and read the limit again to confirm it. A limit set until
/// cleared for another reason is a person's, and is left alone. An error
/// says the drain was not cleared, or that the clear is not confirmed: the
/// drain may still stand.
async fn clear_drain<B: Backend>(backend: &B, name: &str) -> Result<Cleared, String> {
    let at = this_second();
    let before = limit(backend, name).await?;
    match held_by(&before) {
        Held::No => Ok(Cleared::Nothing { before, at }),
        Held::Person(reason) => Err(format!(
            "its limit lasts until cleared but is not a drain ({}); a person set it, so clear it on the factory",
            quoted(&reason)
        )),
        Held::Unknown => Err(
            "its limit is in a state industry does not know, so it is not cleared; read `tehas limit` on the factory".to_owned(),
        ),
        Held::Drain => {
            let at = this_second();
            Factory::new(backend, name)
                .limit_clear_ok()
                .await
                .map_err(|e| e.to_string())?;
            // The clear's exit alone is not the factory's word: read the
            // limit again, and fail closed on a limit that still holds or
            // that the factory cannot read.
            let after = limit(backend, name)
                .await
                .map_err(|e| format!("tehas limit clear ran, but the limit after it: {e}"))?;
            match held_by(&after) {
                Held::No if after.state != LimitState::Unreadable => {
                    Ok(Cleared::Drain { after, at })
                }
                Held::No => Err(
                    "tehas limit clear ran, but the factory cannot read its limit now, so the clear is not confirmed".to_owned(),
                ),
                Held::Drain => Err(
                    "tehas limit clear ran, but the factory still holds its drain".to_owned(),
                ),
                Held::Person(reason) => Err(format!(
                    "tehas limit clear ran, but the factory now holds a limit until cleared ({})",
                    quoted(&reason)
                )),
                Held::Unknown => Err(
                    "tehas limit clear ran, but the factory's limit is now in a state industry does not know, so the clear is not confirmed".to_owned(),
                ),
            }
        }
    }
}

/// Clear a drain, so the loop sets the factory's limits again. A limit
/// set until cleared for another reason is a person's, and is left alone.
/// A drain cleared is undrained only once a poll since shows the factory
/// free ([`settle`]). A factory that was not drained is asked for a poll,
/// best-effort, and nothing is waited for.
pub async fn undrain<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    undrain_then(runner, backend, name, say, || Ok(None)).await
}

/// [`undrain`], running `then` once `tehas limit` confirms the clear (or
/// that no drain stood), before the poll is asked or waited for: what goes
/// with the drain goes even when no poll shows the factory free in time.
/// The line `then` gives is said last, after the undrain's own.
async fn undrain_then<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    say: &mut impl FnMut(&str),
    then: impl FnOnce() -> Result<Option<&'static str>, String>,
) -> Result<(), String> {
    let cleared = clear_drain(backend, name).await?;
    let last = then();
    match &cleared {
        Cleared::Nothing { .. } => wake(backend, name, say).await,
        Cleared::Drain { at, .. } => {
            if let Err(e) = settle(runner, backend, name, *at, say).await {
                return Err(match last {
                    Err(also) => format!("{e}; {also}"),
                    Ok(_) => e,
                });
            }
        }
    }
    let last = last?;
    say(&cleared.said());
    if let Some(line) = last {
        say(line);
    }
    Ok(())
}

/// The words of the undrain at the end of an upgrade that failed before
/// its clear was confirmed. The mark came off just before it, so while the
/// drain may still stand (`tehas limit` does not read, or shows a drain, a
/// state industry does not know or a limit it cannot read) the mark goes
/// on again, best-effort: the loop then leaves the drain alone, and the
/// next upgrade takes it as its own. A drain that no longer stands, or a
/// person's limit, gets no mark.
async fn mark_again<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    e: String,
    say: &mut impl FnMut(&str),
) -> String {
    let stands = match limit(backend, name).await {
        Err(_) => true,
        Ok(l) => match held_by(&l) {
            Held::Drain | Held::Unknown => true,
            Held::No => l.state == LimitState::Unreadable,
            Held::Person(_) => false,
        },
    };
    if !stands {
        return e;
    }
    match set_upgrade_mark(runner, name, true) {
        Ok(()) => {
            say("the drain may still stand, so the upgrade's mark is set on it again");
            format!(
                "{e}; the drain may still stand, and the upgrade's mark is set on it again (industry factory upgrade {name} finishes the upgrade, industry factory undrain {name} clears both)"
            )
        }
        Err(m) => format!(
            "{e}; the drain may still stand, and the upgrade's mark could not be set on it again ({m}): the drain stands unmarked, and `industry factory undrain {name}` clears it"
        ),
    }
}

/// The release tag the factory runs, from `tehas api --json`.
async fn installed_tag<B: Backend>(backend: &B, name: &str) -> Result<Option<String>, String> {
    let api = Factory::new(backend, name)
        .api_read()
        .await
        .map_err(|e| e.to_string())?;
    match api.tehas {
        // Sentences name it as it is, so it is one word.
        Some(tag) if word(&tag) != tag => Err(format!(
            "tehas api: the release it names is no tag: {}",
            quoted(&tag)
        )),
        tag => Ok(tag),
    }
}

/// What `create_factory` acts on.
#[derive(Clone, Copy)]
pub struct Create<'a> {
    pub repo: &'a Path,
    pub secrets: &'a Path,
    pub name: &'a str,
    /// The release industry runs, which the factory's env is given, as
    /// [`create::create`] takes it.
    pub industry_version: &'a str,
}

/// What `upgrade` acts on.
#[derive(Clone, Copy)]
pub struct Upgrade<'a> {
    /// The host, on which the settings are loaded again after a bump as
    /// root loads them ([`crate::layout::load_settings`]).
    pub host: &'a crate::layout::Layout,
    pub repo: &'a Path,
    pub secrets: &'a Path,
    pub name: &'a str,
    pub no_drain: bool,
    /// `--tag`: the tag to move to. It goes into the factory's
    /// `factory.toml` before anything of the machine is touched: before
    /// the bump the machine may have been read, for the release it runs
    /// or its status, and a read changes nothing.
    pub tag: Option<&'a str>,
    /// The release industry runs, which the factory's env is given, as
    /// [`create::create`] takes it.
    pub industry_version: &'a str,
    /// The effective user of the process, None when `/proc` does not say.
    /// The check of the settings checkout lets that user run its own
    /// git, sends root through runuser, and refuses anyone else: the
    /// check answers whether root may later act on settings the industry
    /// user can write.
    pub me: Option<u32>,
}

/// Why `upgrade` stopped. A value industry cannot use is told apart from a
/// failure on the way, so the command exits 78 for them rather than 1: the
/// settings were not written and no machine was touched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// `--tag` is not a release tag, or `factories/<name>/factory.toml`
    /// holds a change that is not committed. Exit 78, as for any setting
    /// industry cannot use. A `git status` that fails is not this: it comes
    /// back as `Stop::Failed`, exit 1. The check looks at that one file, and
    /// git reports a new `factories/<name>/factory.toml` that is not tracked
    /// yet as a change, so such a file trips the refusal too.
    Settings(String),
    /// A flag the command cannot take with these settings, refused before
    /// anything is asked or touched. Exit 64.
    Usage(String),
    /// The factory or its machine refused the move. Exit 1.
    Failed(String),
}

/// Refuse while `file` has a change that is not committed in the settings
/// checkout, other than the tag `tag` that an upgrade is to write there: an
/// earlier run may have written it, and there is nothing left to write.
/// Industry never commits, so it refuses instead: `industry-pull` only
/// fast-forwards, and a checkout it cannot move is left as it is. The pull passes over a change here that is the one that comes in,
/// and over no other: a second tag written over a first that waits for its
/// merge would block every pull after that merge.
fn checkout_is_clean<R: Runner>(
    runner: &R,
    repo: &Path,
    (file, tag): (&str, &str),
    me: Option<u32>,
) -> Result<(), Stop> {
    let repo_text = repo.display().to_string();
    let who = (me, std::cell::OnceCell::new());
    let status = ["status", "--porcelain", "--", file];
    let out = checkout_git(runner, &repo_text, &status, &who)?;
    if !out.ok() {
        return Err(Stop::Failed(format!(
            "cannot check {file}: git status in {repo_text} failed: {}",
            out.failure()
        )));
    }
    if out.stdout.is_empty() {
        return Ok(());
    }
    // Changed in the file or in the index, and not in both.
    if out.stdout.starts_with(b" M ") || out.stdout.starts_with(b"M  ") {
        let at = format!("HEAD:./{file}");
        let last = checkout_git(runner, &repo_text, &["cat-file", "blob", &at], &who)?;
        let now = std::fs::read(repo.join(file));
        if last.ok() && now.is_ok_and(|now| settings::only_the_tag(&last.stdout, &now, tag)) {
            return Ok(());
        }
    }
    Err(Stop::Settings(format!(
        "{file} has changes that are not committed in {repo_text}; commit them or put them back first, as industry-pull leaves a checkout it cannot fast-forward as it is"
    )))
}

/// Git in the settings checkout, for [`checkout_is_clean`], run by `me` with
/// the uid of the industry user kept once it is asked.
fn checkout_git<R: Runner>(
    runner: &R,
    repo: &str,
    asks: &[&str],
    (me, user): &(Option<u32>, std::cell::OnceCell<Option<u32>>),
) -> Result<Output, Stop> {
    let mut words = vec!["-C", repo];
    words.extend(asks);
    let words = create::strings(&argv_owners::git_argv(&words));
    // The check decides whether root later acts on a checkout the
    // industry user can write, so who runs it is settled before the
    // checkout is read, on the line the adapter owns. Root never runs git
    // in that checkout: git would read the user's files and config as
    // root, and refuse for dubious ownership (#2357), so root's line
    // through runuser runs git as the user, where git reads a checkout of
    // its own user. The industry user runs git itself: the elevated run
    // of `sudo industry factory upgrade` is that user, and the machine's
    // runuser refuses every caller that is not root, that user among
    // them, so a check asking runuser of it stopped every host upgrade.
    // Anyone else is refused by name before the checkout is read, and a
    // process whose uid the machine did not say takes root's line, which
    // the machine's runuser then refuses: fail safe, never a direct run
    // on a guess. The uid of the user is asked of the host once, and
    // only where the answer can change the line.
    let uid_line = crate::incus::argv::uid_of_line(crate::layout::USER);
    let ask = || {
        runner
            .ask(uid_line.program, &uid_line.args)
            .ok()
            .filter(|out| out.ok())
            .and_then(|out| crate::incus::argv::uid_of_answer(&out.stdout))
    };
    let user_uid = || *user.get_or_init(ask);
    let (program, args) =
        crate::incus::argv::host_as_user_from(*me, crate::layout::USER, user_uid, &words)
            .map_err(Stop::Failed)?;
    runner
        .ask(&program, &args)
        .map_err(|e| Stop::Failed(e.to_string()))
}

/// `--tag`, refused before the bump and before the machine is asked for the
/// release it runs: the tag must be a release tag, and
/// `factories/<name>/factory.toml` must hold no change that is not
/// committed, but for that tag. A refused bump touches nothing on the
/// machine and leaves the file as it was. The machine may have been read before the
/// refusal, for the release it runs (with `--no-drain`) or, on a plain
/// upgrade, its status: a read changes nothing.
fn refuse_bump<R: Runner>(
    runner: &R,
    repo: &Path,
    name: &str,
    tag: &str,
    me: Option<u32>,
) -> Result<(), Stop> {
    if !queue::milestone::is_tag(tag) {
        return Err(Stop::Settings(format!(
            "--tag {tag:?} is not a release tag like v0.9.0"
        )));
    }
    checkout_is_clean(runner, repo, (&settings::factory_file(name), tag), me)
}

/// `--tag`: write the new tag into the factory's `factory.toml`.
/// `settings::set` loads the settings again, so a change that leaves them
/// malformed is put back and the machine is never moved for it. The tag's
/// shape and the checkout's cleanliness are refused first, before the
/// machine is asked anything ([`refuse_bump`]). True when the
/// file changed: one that names the tag already has nothing to commit.
fn bump_tag(repo: &Path, name: &str, tag: &str, say: &mut impl FnMut(&str)) -> Result<bool, Stop> {
    let file = settings::factory_file(name);
    let bytes = || std::fs::read(repo.join(&file)).ok();
    let before = bytes();
    settings::set(
        repo,
        name,
        &FactoryChange {
            tag: Some(tag.to_owned()),
            ..FactoryChange::default()
        },
    )
    .map_err(Stop::Settings)?;
    say(&format!("{file} now says {tag}"));
    Ok(bytes() != before)
}

/// The release the factory says to move to, from `versions.platform` of its
/// `tehas status --json`: tehas verifies and orders its releases, and
/// industry only decides when to move. None when the factory runs the tag in
/// its `factory.toml` and is not behind, or runs another tag: the upgrade
/// then moves it to the file's tag, so a rollback or a release candidate in
/// the file is not undone. A factory that cannot say stops the upgrade
/// before the machine is touched, and the stop says to pass `--tag`.
async fn status_latest<B: Backend>(
    backend: &B,
    name: &str,
    file_tag: &str,
) -> Result<Option<String>, Stop> {
    let fail = |why: String| {
        Stop::Failed(format!(
            "could not find the newest release for {name}: {why}. Pass --tag vX.Y.Z"
        ))
    };
    let status = Factory::new(backend, name)
        .status_read()
        .await
        .map_err(|e| fail(e.to_string()))?;
    let p = status
        .versions
        .map(|v| v.platform)
        .ok_or_else(|| fail("the factory does not report its versions".to_owned()))?;
    let runs = p
        .release
        .ok_or_else(|| fail("the factory does not say which release it runs".to_owned()))?;
    if runs != file_tag {
        return Ok(None);
    }
    match (p.behind, p.latest) {
        (Some(false), _) => Ok(None),
        (Some(true), Some(latest)) if queue::milestone::is_tag(&latest) && latest != file_tag => {
            Ok(Some(latest))
        }
        _ => Err(fail(
            "the factory does not say whether a newer release is out".to_owned(),
        )),
    }
}

/// Whether `tag` is older than [`factory_api::LOWEST`]. This is industry's
/// own supported range, not a choice between releases: a tag that does not
/// parse is taken as in range, as `settings::load` has already checked its
/// shape. A prerelease comes before its release.
fn below_lowest(tag: &str) -> bool {
    create::before(tag, factory_api::LOWEST)
}

/// Refuse a factory's `tag` older than [`factory_api::LOWEST`], before a
/// command touches its machine (AGENTS.md rule 2). A tag that is no
/// release, such as a branch of a checkout, is the owner's to place.
pub fn check_supported(tag: &str) -> Result<(), String> {
    if below_lowest(tag) {
        return Err(format!(
            "tehas {tag} is older than {lowest}, the lowest release industry manages; \
             set the factory's tag to {lowest} or later",
            lowest = factory_api::LOWEST
        ));
    }
    Ok(())
}

/// Refuse to move a factory to a `tag` newer than `known`, the tehas industry
/// carries ([`Runner::kit_tag`]): the gateway answers a factory's calls by the
/// lists of that one. A later patch of a final's minor passes where its
/// `package` is to be looked at ([`patch_line::fits`]). Where one of the two is
/// no release, a commit or a branch, there is no upper end. Only a move asks
/// this. A factory that runs a newer release keeps every other command, so it
/// is no part of [`check_supported`].
pub fn check_known(tag: &str, known: &str, package: bool) -> Result<(), String> {
    let beside = patch_line::beside(tag, known);
    if beside == Beside::Past || beside == Beside::Patch && !package {
        return Err(format!(
            "tehas {tag} is newer than {known}, the newest release this industry knows; nothing \
             was changed. Industry first, then its factories: run sudo industry upgrade, to a \
             release that knows {tag}, then the same command again"
        ));
    }
    Ok(())
}

/// What is known of the release a factory runs, by reads alone.
enum Runs {
    Release(String),
    /// No machine, or one that names no release.
    None,
    /// The machine is stopped, and its record does not say the tag asked for.
    Stopped,
    /// The machine did not answer, in these words.
    Unread(String),
}

/// What factory `f` runs, asked whether that is `tag`: its own answer first,
/// then the release in use on its machine, then the record of its last install.
/// A stopped machine has the record alone, and is not started for this.
async fn runs_what<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    f: &settings::Factory,
    tag: &str,
) -> Runs {
    let done = || match installed::tell(runner, &f.name) {
        Ok(Some(Install::Done(done))) if done == tag => Some(done),
        _ => None,
    };
    match machine(runner, &f.name) {
        Err(e) => Runs::Unread(e),
        Ok(Machine::Missing) => Runs::None,
        Ok(Machine::Stopped) => done().map_or(Runs::Stopped, Runs::Release),
        Ok(Machine::Running) => {
            if let Some(said) = installed_tag(backend, &f.name).await.ok().flatten() {
                return Runs::Release(said);
            }
            match create::runs_there(runner, settings, f) {
                Err(e) => Runs::Unread(e),
                Ok(there) => there.or_else(done).map_or(Runs::None, Runs::Release),
            }
        }
    }
}

/// [`check_known`] of a create or an upgrade of `f` to `to`. A factory that
/// runs `to` already is not moved: both commands are its repair, and go on. The
/// refusal names what goes on without another industry, where something does.
/// `package` says whether the release's own package is looked at before
/// anything changes ([`refuse_misfit`]).
async fn refuse_unknown<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    f: &settings::Factory,
    to: &str,
    package: bool,
) -> Result<(), String> {
    match check_known(to, runner.kit_tag(), package) {
        Ok(()) => Ok(()),
        Err(e) => unless_it_runs(runner, backend, settings, f, to, e).await,
    }
}

/// Refuse a move of `f` to `to`, whose checked package lies in `dir`, that the
/// gateway or this industry of version `own` is too old for. As
/// [`refuse_unknown`], a factory that runs `to` already goes on. So does one
/// that goes back to a release before the carried one, or that does not say what
/// it runs: a way back is not cut off for a question that its gateway will not
/// answer, and that is said.
async fn refuse_misfit<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    f: &settings::Factory,
    to: &str,
    (dir, own): (&Path, &str),
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let known = runner.kit_tag();
    if patch_line::beside(to, known) == Beside::Same {
        return Ok(());
    }
    let tarball = create::checked_tarball(dir, to)
        .map_err(|e| Stop::Failed(format!("check tehas {to}: {e}")))?;
    let lists = port_site::entry::SHIPPED_LIST;
    let Err(why) = patch_line::fits(&tarball, to, known, own, lists) else {
        return Ok(());
    };
    if patch_line::beside(to, known) == Beside::Before {
        let goes_up = match runs_what(runner, backend, settings, f, to).await {
            Runs::Release(runs) if runs == to => return Ok(()),
            Runs::Release(runs) => create::before(&runs, to),
            Runs::None => true,
            Runs::Stopped | Runs::Unread(_) => false,
        };
        if !goes_up {
            say(&format!("{}: {why}. The way back goes on", f.name));
            return Ok(());
        }
    }
    let e = patch_line::industry_first(&why, to);
    unless_it_runs(runner, backend, settings, f, to, e)
        .await
        .map_err(Stop::Settings)
}

/// Whether the package of `tag` is looked at before a factory is moved to it.
/// The plugin of a release before the carried one asks the gateway only where
/// `words` open the adapter upstream.
fn wants_package(tag: &str, known: &str, words: &[&str]) -> bool {
    match patch_line::beside(tag, known) {
        Beside::Same | Beside::Past => false,
        Beside::Before => words.contains(&factory_api::ADAPTER_UPSTREAM),
        Beside::Patch => true,
    }
}

/// The refusal `e` of a move of `f` to `to`, unless `f` runs `to` already.
async fn unless_it_runs<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    f: &settings::Factory,
    to: &str,
    e: String,
) -> Result<(), String> {
    let (name, known) = (&f.name, runner.kit_tag());
    let way = match runs_what(runner, backend, settings, f, to).await {
        Runs::Release(runs) if runs == to => return Ok(()),
        Runs::Release(runs) if create::before(&runs, known) => {
            format!(". To go to {known} now: sudo industry factory upgrade {name} --tag {known}")
        }
        Runs::Release(runs) if create::at_or_past(&runs, known) => format!(
            ". It runs {runs}: where the install of that did not finish, sudo industry factory \
             upgrade {name} --tag {runs} finishes it"
        ),
        Runs::Release(_) | Runs::None => String::new(),
        Runs::Stopped => format!(
            ". Its machine does not run, so it does not say which release it has: if that is \
             {to} already, run sudo industry factory start {name} first, then this command again"
        ),
        Runs::Unread(why) => format!(". Which release it runs could not be read: {why}"),
    };
    Err(format!("{name}: {e}{way}"))
}

/// What `industry settings check` notes of each factory whose tag is newer
/// than the tehas industry carries, and no patch of its minor, in name order.
/// It refuses nothing: the factory may run that release already.
pub fn unknown(s: &settings::Settings) -> Vec<String> {
    s.factories
        .iter()
        .filter(|(_, f)| patch_line::beside(&f.tag, PULLED) == Beside::Past)
        .map(|(name, f)| {
            format!(
                "factories/{name}/factory.toml: factory {name}'s tehas {tag} is newer than \
                 {PULLED}, the newest release this industry knows; no factory is moved to {tag} \
                 before sudo industry upgrade, to a release that knows it",
                tag = f.tag,
            )
        })
        .collect()
}

/// What `industry settings check` says of each factory whose tag is older
/// than [`factory_api::LOWEST`], in name order. Empty when every factory is
/// in the supported range.
pub fn unsupported(s: &settings::Settings) -> Vec<String> {
    s.factories
        .iter()
        .filter(|(_, f)| below_lowest(&f.tag))
        .map(|(name, f)| {
            format!(
                "factories/{name}/factory.toml: factory {name}'s tehas {} is below the lowest \
                 industry 2.0 manages, {lowest}; move it to {lowest} or later with industry \
                 1.0.x's factory upgrade before the host's upgrade (docs/upgrade-2.0.md)",
                f.tag,
                lowest = factory_api::LOWEST,
            )
        })
        .collect()
}

/// The settings rules of the tehas `cargo xtask tehas pull` put in
/// `vendor/tehas`, and what that tehas is as the pull names it in `PIN`
/// (a tag, or `commit <sha>`). Industry holds no copy of a rule:
/// the file says which settings an instance has to set, and the console of
/// the factory's own release checks each value when `factory create` runs.
const PULLED_RULES: &str = include_str!("../../../vendor/tehas/api/settings-rules.json");
pub(crate) const PULLED: &str = include_str!("../../../vendor/tehas/PIN");

/// What `industry settings check` says of each factory whose `instance.env`,
/// with the lines `[models]` adds, leaves out a setting the pulled release's
/// rules require, in name order.
pub fn unset_required(s: &settings::Settings) -> Vec<String> {
    s.factories
        .keys()
        .flat_map(|name| unset_required_of(s, name))
        .collect()
}

/// The same for the factory `name` alone, which `factory create` asks before
/// it touches a machine. Rules that do not read, or a file that does not,
/// are said too, so the check fails closed.
pub fn unset_required_of(s: &settings::Settings, name: &str) -> Vec<String> {
    let at = format!("factories/{name}/instance.env");
    let tag = PULLED;
    let rules = match factory_api::settings_rules::Rules::parse(PULLED_RULES) {
        Ok(r) => r,
        Err(e) => return vec![format!("tehas {tag}'s settings rules: {e}")],
    };
    let Some(f) = s.factories.get(name) else {
        return vec![format!("{at}: no factory {name}")];
    };
    let text = match std::fs::read_to_string(f.dir.join("instance.env")) {
        Ok(t) => t,
        Err(e) => return vec![format!("{at}: {e}")],
    };
    let lines = match s.model_lines(f) {
        Ok(l) => l,
        Err(e) => return vec![format!("{at}: {e}")],
    };
    let values: std::collections::BTreeMap<String, String> =
        settings::env_assignments(&settings::view::with_lines(&text, &lines))
            .into_iter()
            .collect();
    rules
        .unset_required(&values)
        .into_iter()
        .map(|n| format!("{at}: {n} is not set; tehas {tag} requires it"))
        .collect()
}

/// `industry factory create`: [`create::create`], after the settings it
/// cannot use are refused as [`Stop::Settings`], exit 78, before anything
/// is asked: a tag industry does not manage ([`check_supported`]), one newer
/// than the tehas it carries, unless the factory runs it already, which its
/// machine is asked ([`refuse_unknown`]), a client
/// pair named for a release that does not run behind the gateway
/// ([`create::refuse_pair`]), and an adapter upstream the push must write and
/// cannot ([`create::upstream_push`]). The install stops on the last too,
/// before anything is asked or touched, but as a failure, exit 1: this
/// check makes it the 78 of a setting. A tag that is older than the release
/// the factory runs is refused next ([`refuse_going_back`]). The plugins that
/// are on for the factory, and its own lines for them, are held to what its
/// release takes after that ([`crate::plugin_pins::hold`]), so that nobody
/// drains a factory for a create that is then refused. A create that will
/// restart the manager of the factory's user under a factory that is not
/// drained stops next, before the machine is touched
/// ([`restart_takes_a_drain`]).
/// Everything else that stops the create is [`Stop::Failed`].
pub async fn create_factory<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    target: Create<'_>,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let Create {
        repo,
        secrets,
        name,
        industry_version,
    } = target;
    let settings::Backend::Incus { source, .. } = &settings.backend;
    let from_release = matches!(source, settings::Source::Release { .. });
    let mut checked = None;
    if let Some(f) = settings.factories.get(name) {
        let words = runner.kit_words();
        check_supported(&f.tag).map_err(|e| Stop::Settings(format!("{name}: {e}")))?;
        refuse_unknown(runner, backend, settings, f, &f.tag, from_release)
            .await
            .map_err(Stop::Settings)?;
        create::refuse_pair(f, &words, &f.tag).map_err(Stop::Settings)?;
        create::upstream_push(settings, f, &words, &f.tag).map_err(Stop::Settings)?;
        refuse_going_back(runner, backend, settings, f).await?;
        crate::plugin_pins::refuse_own_cap(f, &f.tag).map_err(Stop::Settings)?;
        crate::plugin_pins::hold(runner, (settings, repo), f, &words, &[&f.tag], say)
            .map_err(Stop::Settings)?;
        // The package that has to be looked at is fetched before the create
        // asks anything else of the machine, and the create installs from the
        // same files. A patch comes before the question for a drain, so that
        // nobody drains for a create that is then refused; of a release
        // before the carried one that question, which costs nothing, is first.
        let look = match source {
            settings::Source::Release { repo } => {
                wants_package(&f.tag, runner.kit_tag(), &words).then_some(repo)
            }
            settings::Source::Checkout { .. } => None,
        };
        let is_patch = patch_line::beside(&f.tag, runner.kit_tag()) == Beside::Patch;
        let of = (settings, f, industry_version);
        if let Some(repo) = look.filter(|_| is_patch) {
            checked = Some(looked_at(runner, backend, of, repo, say).await?);
        }
        restart_takes_a_drain(runner, backend, settings, name, say)
            .await
            .map_err(Stop::Failed)?;
        if let Some(repo) = look.filter(|_| !is_patch) {
            checked = Some(looked_at(runner, backend, of, repo, say).await?);
        }
    }
    let from = checked.as_ref().map(|(_, dir)| dir.as_path());
    create::create(
        runner,
        settings,
        repo,
        secrets,
        name,
        (industry_version, from),
        say,
    )
    .map_err(Stop::Failed)?;
    if let Some(f) = settings.factories.get(name) {
        installed::done(runner, name, &f.tag, say);
    }
    Ok(())
}

/// The question [`restart_takes_a_drain`] could not ask of a machine that
/// was stopped, asked by the create once it has started the machine `m` and
/// before the installer. The factory's timers started with the machine, so a
/// cycle may run already: a create that will restart the manager goes on only
/// under industry's drain, which starts none, as after `industry factory
/// stop`. Any other limit, and one that does not read, stops it with the
/// machine running and nothing installed (tehas-app/tehas-industry#3219).
pub(crate) fn started_takes_a_drain<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    m: &create::Machine<'_>,
) -> Result<(), String> {
    drained_since_the_start(runner, settings, m).map_err(|e| {
        format!(
            "{}: the machine was stopped; this create started it, and it runs now, and \
             nothing was installed: {e}",
            m.name
        )
    })
}

/// [`started_takes_a_drain`], before its error says what the create did.
fn drained_since_the_start<R: Runner>(
    runner: &R,
    settings: &settings::Settings,
    m: &create::Machine<'_>,
) -> Result<(), String> {
    let name = m.name;
    let Some(unit) = create::restart_ahead(runner, settings, name)? else {
        return Ok(());
    };
    // Without the program no drain can be placed, and this create puts it
    // back. The install still asks which cycles run just before the restart.
    if !create::path_there(runner, name, &installed_tehas(&m.home()))? {
        return Ok(());
    }
    let why = match limit_on(runner, m).map(|l| (held_by(&l), l.cycles)) {
        Ok((Held::Drain, Some(0))) => {
            return cycles::none_run(runner, name);
        }
        Ok((Held::Drain, _)) => "its drain lets cycles start".to_owned(),
        Ok((Held::No, _)) => "it holds no drain".to_owned(),
        Ok((Held::Person(reason), _)) => person(&reason),
        Ok((Held::Unknown, _)) => UNKNOWN_LIMIT.to_owned(),
        Err(e) => e,
    };
    Err(format!(
        "the create restarts {unit}, the systemd manager of the factory's user, which ends every \
         cycle it runs, and the factory is not drained: {why}. Drain it first \
         (sudo industry factory drain {name}), which waits for its cycles, then create it (sudo \
         industry factory create {name}) and undrain it (sudo industry factory undrain {name})"
    ))
}

/// Whether nobody works on the machine `m`: it has no factory yet, or
/// industry's drain holds it and no cycle runs. A question that is not answered
/// is an error: a cycle may run.
pub(crate) fn at_rest<R: Runner>(runner: &R, m: &create::Machine<'_>) -> Result<bool, String> {
    if !create::path_there(runner, m.name, &installed_tehas(&m.home()))? {
        return Ok(true);
    }
    let limit = limit_on(runner, m)?;
    let drained = matches!(held_by(&limit), Held::Drain) && limit.cycles == Some(0);
    Ok(drained && cycles::now(runner, m.name)?.is_empty())
}

/// The release that the factory on the machine `m` says it runs, asked from
/// within a create as [`limit_on`] asks. None where it names none.
pub(crate) fn says_it_runs<R: Runner>(runner: &R, m: &create::Machine<'_>) -> Option<String> {
    let ids = ids(runner, m).ok()?;
    let on = OnMachine { runner, m, ids };
    let mut asked = std::pin::pin!(installed_tag(&on, m.name));
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match asked.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(said) => said.ok().flatten(),
        std::task::Poll::Pending => None,
    }
}

/// The limit the factory holds now, asked on its machine `m` from within a
/// create, which is no task: the one factory client, over [`OnMachine`].
fn limit_on<R: Runner>(runner: &R, m: &create::Machine<'_>) -> Result<Limit, String> {
    let on = OnMachine {
        runner,
        m,
        ids: ids(runner, m)?,
    };
    let factory = Factory::new(&on, m.name);
    let mut asked = std::pin::pin!(factory.limit_read());
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    match asked.as_mut().poll(&mut cx) {
        std::task::Poll::Ready(read) => read.map(|show| show.limit).map_err(|f| f.to_string()),
        std::task::Poll::Pending => Err("the factory's limit was not answered".to_owned()),
    }
}

/// A factory's commands over the machine port, as the create runs its own
/// steps. Each has ended when its future is made, so the first poll answers.
struct OnMachine<'a, R> {
    runner: &'a R,
    m: &'a create::Machine<'a>,
    ids: Ids,
}

impl<R: Runner> Backend for OnMachine<'_, R> {
    fn run(
        &self,
        _factory: &str,
        args: &[String],
    ) -> impl Future<Output = std::io::Result<Output>> + Send {
        let home = self.m.home();
        let script = installed_tehas_script(&home, &args.join(" "));
        let ran = self
            .m
            .user_run(self.ids, &home, &["bash", "-c", &script])
            .and_then(|run| self.m.exec(self.runner, &run));
        std::future::ready(ran.map_err(std::io::Error::other).map(|ran| Output {
            status: match ran.ended {
                Ended::Exit(code) => Some(code),
                _ => None,
            },
            stdout: ran.stdout,
            stderr: ran.said,
            stderr_bytes: 0,
        }))
    }
}

/// Refuses a create that would put an older release over the one that the
/// factory runs ([`create::newer_ahead`]). An upgrade to the older tag writes
/// the lines that it can read first. A stopped machine is asked by the create
/// itself, once it has started it.
///
/// A create that stopped after it moved the machine's link to a newer release
/// and before `tehas setup` leaves the link ahead of the factory, which still
/// runs the older one. Where the factory says so itself, the create goes on
/// and puts the link right. No answer is a refusal: a factory whose lines a
/// newer release wrote gives none. One case is not told apart: a setup killed
/// after it copied the newer programs and before it wrote their version.
async fn refuse_going_back<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    f: &settings::Factory,
) -> Result<(), Stop> {
    let (name, tag) = (&f.name, &f.tag);
    if machine(runner, name).map_err(Stop::Failed)? != Machine::Running {
        return Ok(());
    }
    match create::newer_ahead(runner, settings, name).map_err(Stop::Failed)? {
        None => Ok(()),
        Some(runs) => {
            let said = installed_tag(backend, name).await.ok().flatten();
            if said.as_ref() == Some(tag) {
                return Ok(());
            }
            let why =
                create::no_create_back(name, tag, &runs, said.as_deref(), "nothing was changed");
            Err(Stop::Settings(why))
        }
    }
}

/// A create restarts the systemd manager of the factory's user after the
/// release's plugins part where the manager lacks the group of the
/// factory's instance (#2682), and the restart ends every cycle of the
/// manager. The install asks which cycles run just before, but a cycle can
/// start between that question and the restart, so the create of a factory
/// at work stops here, before it touches the machine, unless the factory
/// is drained and no cycle runs, as the stop asks ([`drained`]): a drain
/// starts no cycle until it is undrained (tehas-app/tehas-industry#3147).
/// A machine with no instance yet and a create that will restart nothing
/// ([`create::restart_ahead`]) are not asked about a drain. A machine that is
/// stopped cannot answer: the create asks it once it has started it
/// ([`started_takes_a_drain`]). A factory whose program is gone cannot be
/// drained at all: the create goes on, as it is what puts the program back.
async fn restart_takes_a_drain<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if machine(runner, name)? != Machine::Running {
        return Ok(());
    }
    let Some(unit) = create::restart_ahead(runner, settings, name)? else {
        return Ok(());
    };
    match drained(runner, backend, name, say).await {
        // Only this create puts a program back that is gone, and the restart
        // asks for the cycles itself, right before.
        Ok(Drained::Never(f)) if program_gone(&f).is_none() => idle(runner, name, &f)
            .map(|_| ())
            .map_err(|e| format!("{name}: {e}")),
        Ok(Drained::Ran | Drained::Never(_)) => Ok(()),
        Err(NotDrained::Poll(e)) => Err(format!("{name}: {e}")),
        Err(NotDrained::Machine(e)) => Err(format!(
            "{name}: this create restarts {unit}, the systemd manager of the factory's user, \
             which ends every cycle it runs; nothing was changed. The factory says that it is \
             drained, but {e}"
        )),
        Err(NotDrained::Held { why: e, .. }) => Err(format!(
            "{name}: this create restarts {unit}, the systemd manager of the factory's user, \
             which ends every cycle it runs, and the factory is not drained: {e}; nothing was \
             changed. Once that limit is cleared, drain the factory (sudo industry factory \
             drain {name}), which waits for its cycles, then create it (sudo industry factory \
             create {name}) and undrain it (sudo industry factory undrain {name})"
        )),
        Err(NotDrained::Not(e)) => Err(format!(
            "{name}: this create restarts {unit}, the systemd manager of the factory's user, \
             which ends every cycle it runs, and the factory is not drained ({e}); nothing was \
             changed. Drain it first (sudo industry factory drain {name}), which waits for its \
             cycles, then create it (sudo industry factory create {name}) and undrain it \
             (sudo industry factory undrain {name})"
        )),
    }
}

/// What the upgrade read before its bump: the Apps the factory's files
/// name, read from the settings and the tokens, the tokens they mint
/// from, and the release of the tag the machine will follow, fetched and
/// checked into a folder of the run's own. The pushes after the bump take
/// the Apps and the bytes and download no more
/// (tehas-app/tehas-industry#2664). The folder and the guard that removes
/// it are the run's, and go with it whatever the upgrade did next.
struct PreBump {
    /// The guard that removes the release folder; its path is inside it.
    _work: Option<create::Scratch>,
    /// The checked release, when the install's root step is to work from
    /// it; `None` when nothing of the release runs.
    dir: Option<std::path::PathBuf>,
    apps: create::FactoryApp,
    /// The tokens the pushes read.
    tokens: String,
    /// The answer of the road's three calls, asked with the other
    /// pre-bump checks: the login the gateway's minted tokens act as, the
    /// fifth line, when one of the two pushes is to write it. The pushes
    /// and the install's gate take it as read and ask nothing after the
    /// bump.
    bot_login: Option<String>,
    /// The four lines the machine's `instance.env` carries, read with the
    /// other pre-bump checks when the target of the move is on the path:
    /// the push before `tehas update` gives them back from this one read,
    /// so the machine is asked its lines once per run. `None` when the
    /// machine was not asked: off the path, or on a run that was already
    /// at the tag, where `move_at` asks as it did.
    lines: Option<[String; 4]>,
    /// The user's ids behind that read, carried so `move_at` works from
    /// them and asks the machine for them once.
    ids: Option<Ids>,
}

/// The one question of the factory's own record of the project's id, and
/// the one line it can cost a command (tehas-app/tehas-factory#5226).
/// The id is the factory's to keep: provision writes it nowhere and in
/// no secret of its layer, and only asks, once, of the release on the
/// machine: `tehas api --json`, read as JSON, holds the answer in the
/// field `project.recorded`. A release that carries no `project` at
/// all, one whose `project` is null, a question the machine cannot
/// answer and an answer that does not read are all the same nothing:
/// say nothing and go on. `recorded` true costs no word either;
/// `recorded` false ends the command with the line this gives back,
/// naming the command that is right there: `create` for the create's
/// question, `upgrade` for the upgrade's.
pub fn project_record<R: Runner>(
    runner: &R,
    m: &create::Machine<'_>,
    ids: create::Ids,
    name: &str,
    repo: &str,
    upgrading: bool,
) -> Option<String> {
    let home = m.home();
    let script = crate::incus::factory::tehas_script(&home, "api --json");
    let answer = create::ask_as_user(
        runner,
        m,
        ids,
        &home,
        "ask the factory for its record",
        &["bash", "-c", &script],
    )
    .ok()?;
    let value: serde_json::Value = serde_json::from_slice(&answer).ok()?;
    if value.get("project")?.get("recorded")?.as_bool()? {
        return None;
    }
    let (verb, why) = if upgrading {
        ("upgrade", "to finish the move to the tag")
    } else {
        ("create", "to take the factory's setup")
    };
    Some(format!(
        "{name}: the factory's own record holds no id for {repo}: the factory keeps that id, \
         and industry records it nowhere; run `industry factory {verb} {name}` again {why}"
    ))
}

/// Move the factory to the tag in its `factory.toml`: drain, run the archive
/// job when the settings have `[archive]`, move tehas to that tag, run tehas's install again as `create` does, check the factory
/// reports the tag, then undrain. From a release the move is tehas's own
/// `tehas update --to`, run on the machine as the factory's user, which
/// downloads and checks the release itself; from a checkout, a checkout at
/// that tag is put in place of the one on the machine. A factory a person
/// drained before the upgrade stays drained. Any failure leaves it drained,
/// marked as the upgrade's, and says where it stopped; the next upgrade that
/// succeeds clears that drain. The record of the install ([`installed`]) is
/// begun before the factory is moved and done once its timers have started,
/// whoever set the drain. A factory at its tag whose install did not end
/// ([`standing`]) is not done: neither the mark nor the record is proof that
/// an update of the tag ever exited 0, so the next upgrade runs the install
/// again, and on the release route runs that update first: an upgrade from a
/// checkout has no update step.
///
/// Without `tag`, a factory from a release that runs the tag in its
/// `factory.toml` and says it is behind takes the newest release it names
/// (`versions.platform.latest`) as if it were given as `--tag`. One that runs
/// another tag moves to the file's: a rollback or a release candidate is not
/// undone.
///
/// With `tag` (`--tag`) the factory's `factory.toml` is bumped to it first,
/// and the machine then follows the file: factory.toml is the key. A
/// `factory.toml` with changes that are not committed is refused before
/// anything is written, and a bump is left for the owner to commit. Both
/// that refusal and a `--tag` that is not a release tag say so as
/// `Stop::Settings`, which the command exits 78 for.
///
/// With `no_drain` no drain, undrain or limit call is made and any limit is
/// left as it is. Only the archive job and `tehas update --to` run, then the
/// tag check: the archive takes no lock a cycle holds, tehas's
/// update does not stop a cycle, and the install would run `tehas setup`
/// under running cycles. Instance or token changes then need a drain, a
/// `factory create` and an undrain, since create runs `tehas setup` and
/// drains nothing itself, and a release that needs a drain must not use
/// this flag. With the adapter upstream's word open it is refused with 64
/// before anything is read or asked ([`no_drain_takes_no_upstream`]). It
/// takes a release source only. A failure adds no drain.
///
/// `clock` is read at most once, and only for the archive job.
pub async fn upgrade<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    target: Upgrade<'_>,
    clock: impl FnOnce() -> i64,
    say: &mut impl FnMut(&str),
) -> Result<(), Stop> {
    let Upgrade {
        host,
        repo,
        name,
        tag,
        me,
        ..
    } = target;
    // A flag these words do not allow, before anything is read or asked.
    if target.no_drain {
        no_drain_takes_no_upstream(&runner.kit_words(), name).map_err(Stop::Usage)?;
    }
    let f = settings.factories.get(name).ok_or_else(|| {
        Stop::Settings(format!("no factory {name} in {}/factories", repo.display()))
    })?;
    // Before any other question: a move to a newer tag than industry knows is
    // refused whatever else the settings lack.
    let to = tag.unwrap_or(&f.tag);
    let settings::Backend::Incus { source, .. } = &settings.backend;
    let has_package = !target.no_drain && matches!(source, settings::Source::Release { .. });
    refuse_unknown(runner, backend, settings, f, to, has_package)
        .await
        .map_err(|e| ways_out(runner, repo, name, to, e))?;
    // The upgrade pushes instance.env before the release's console can check
    // it, so a setting the rules require is looked for first.
    let unset = unset_required_of(settings, name);
    if !unset.is_empty() {
        return Err(Stop::Settings(unset.join("\n")));
    }
    // The settings load already refuses a line the factory wrote of the
    // adapter upstream's five, the login line among them. This is the
    // push's own question of the factory's text, asked here too: a line
    // written after the load is caught before the bump, the drain and any
    // push, so it stops the upgrade with nothing touched (AGENTS.md
    // rule 2).
    create::refuse_own_upstream_lines(settings, name).map_err(Stop::Settings)?;
    // The client pair named for a target that does not run behind the
    // gateway. A `--tag` is asked here, before the client files are read: on
    // the way back to such a release the cure is to take the settings out,
    // never to mend the files.
    // A 2.0 target reads none of the pair, so there the question takes the
    // release the factory runs, which is then read here and not again.
    let mut runs = None;
    let words = runner.kit_words();
    if let Some(tag) = tag {
        refuse_pair_at(backend, f, &words, tag, &mut runs).await?;
    }
    // The pushes write the upstream: with the word open and no upstream to
    // give, the upgrade stops here, before anything is asked, drained or
    // pushed, rather than after the move. Which push carries the four lines is
    // the tag's of the release that reads it (`create::upstream_push`).
    // A file's tag that refuses the pair is left to the question of the target
    // below, which says to take the pair out where that tag is the target. A
    // `--tag` of 2.0 reads no client file, so none is asked for here.
    let unread = tag.is_some_and(|tag| create::pair_unread_at(f, &words, tag));
    if !unread && create::refuse_pair(f, &words, &f.tag).is_ok() {
        create::upstream_push(settings, f, &runner.kit_words(), &f.tag).map_err(Stop::Settings)?;
    }
    // The words the pushes go by, which `hold` below needs too. Without a
    // drain nothing is pushed.
    let words = if target.no_drain {
        Vec::new()
    } else {
        runner.kit_words()
    };
    // The archive job's directory before anything is written or asked: one
    // that is not there would stop the upgrade later, after the drain
    // (AGENTS.md rule 2).
    let job = archive::Job::new(settings).map_err(Stop::Failed)?;
    let newest;
    let tag = match (tag, &settings.backend) {
        (
            None,
            settings::Backend::Incus {
                source: settings::Source::Release { .. },
                ..
            },
        ) => {
            newest = status_latest(backend, name, &f.tag).await?;
            match &newest {
                Some(newest) => {
                    say(&format!("the factory says {newest} is the newest release"));
                    refuse_unknown(runner, backend, settings, f, newest, has_package)
                        .await
                        .map_err(|e| patch_of_the_line(e, name, newest, runner.kit_tag()))
                        .map_err(|e| ways_out(runner, repo, name, newest, e))?;
                    Some(newest.as_str())
                }
                None => None,
            }
        }
        _ => tag,
    };
    // The tag the machine will follow must be one industry manages; before
    // the bump, so a refused tag leaves factory.toml as it was.
    check_supported(tag.unwrap_or(&f.tag)).map_err(|e| Stop::Settings(format!("{name}: {e}")))?;
    // The same question of a target that no `--tag` gave: the file's tag, or
    // the newest release the factory just named.
    refuse_pair_at(backend, f, &words, tag.unwrap_or(&f.tag), &mut runs).await?;
    // The pushes write the upstream: with the word open, no upstream to
    // give, or no client certificate and key to push on the path, the
    // upgrade stops here, before the bump, the drain, every push and
    // `tehas update`, rather than after the move. What is checked is the
    // release the machine will follow, the tag factory.toml now names, the
    // target it is given, or the newest release a plain upgrade moves to,
    // and not the tag the file held before the bump: the release that reads
    // the pushed file is the one it runs after the move
    // (`create::upstream_push`). A plain upgrade has already asked the
    // factory its newest release, and the refusal comes after that read;
    // the read is of the factory's own report, and touches nothing.
    create::upstream_push(settings, f, &runner.kit_words(), tag.unwrap_or(&f.tag))
        .map_err(Stop::Settings)?;
    // Without a drain nothing is pushed, so a move off the upstream path is
    // refused here, before the bump and before anything is touched.
    let running = if target.no_drain {
        let from = runs_now(backend, name, &mut runs).await?;
        no_drain_keeps_path(
            settings,
            f,
            &runner.kit_words(),
            from.as_deref(),
            tag.unwrap_or(&f.tag),
        )
        .map_err(Stop::Settings)?;
        Some(from)
    } else {
        None
    };
    // A tag that is not a release, and a `factory.toml` holding a change
    // that is not committed, are refused here, before the machine is asked
    // for the release it runs: a refused bump touches nothing on the
    // machine and leaves the file as it was. With `--no-drain` the
    // machine has already been read above, for the release it runs; a
    // read changes nothing.
    if let Some(tag) = tag {
        refuse_bump(runner, repo, name, tag, me)?;
    }
    // The release the machine runs now is checked too, exactly as the push
    // before `tehas update` will need it (`on_machine` gives its four lines
    // back byte for byte): a factory whose `factory.toml` has moved off the
    // path while the machine still runs on it, with no client certificate
    // and key to read, stops with 78 naming the setting and the path here,
    // before the bump, the drain, the archive, every push and `tehas
    // update`, so the file is left as it was and the factory is not
    // drained at that push. An installed release that cannot be read stops
    // here too, before the bump. The settings and the factory are those
    // before the bump: the client pair settings do not change with the tag.
    // The tag is read once, here, and given to `move_at`, which then asks
    // the machine for it no more.
    let running = match running {
        Some(from) => Some(from),
        None if matches!(
            &settings.backend,
            settings::Backend::Incus {
                source: settings::Source::Release { .. },
                ..
            }
        ) =>
        {
            let from = runs_now(backend, name, &mut runs).await?;
            if let Some(running) = from.as_deref() {
                create::upstream_push(settings, f, &runner.kit_words(), running)
                    .map_err(Stop::Settings)?;
            }
            Some(from)
        }
        // The archive's question below needs it from a checkout too.
        None if job.is_some() => Some(runs_now(backend, name, &mut runs).await?),
        None => runs,
    };
    let from = running.as_ref().and_then(Option::as_deref);
    let ways_out = |e: String| ways_out(runner, repo, name, tag.unwrap_or(&f.tag), e);
    // The plugins of the factory, still before the bump and the drain: by the
    // release it moves to, and by the one it runs now where that one's own
    // `tehas update` reads what is pushed. From a checkout nothing of the old
    // one runs after the push, and without a drain nothing is pushed.
    let mut releases: Vec<&str> = Vec::new();
    if !target.no_drain {
        if let settings::Backend::Incus {
            source: settings::Source::Release { .. },
            ..
        } = &settings.backend
        {
            releases.extend(from);
        }
        releases.push(tag.unwrap_or(&f.tag));
        crate::plugin_pins::refuse_own_cap(f, tag.unwrap_or(&f.tag)).map_err(ways_out)?;
    }
    crate::plugin_pins::hold(runner, (settings, repo), f, &words, &releases, say)
        .map_err(ways_out)?;
    // Whether the host's Incus copies a history, and the history takes one,
    // before the bump and the drain, and only of an upgrade that will copy:
    // one at its tag already runs no archive.
    if let Some(job) = &job
        && !standing(
            runner,
            backend,
            settings,
            name,
            running.as_ref().and_then(Option::as_deref),
            tag.unwrap_or(&f.tag),
            target.no_drain,
        )
        .await
        .map_err(Stop::Failed)?
        .done()
    {
        archive::copies_here(runner)
            .and_then(|()| archive::takes_copies(&job.dir, name))
            .map_err(|e| Stop::Failed(format!("the archive before the upgrade: {e}")))?;
    }
    // What both pushes after the bump will need, read here with the
    // other pre-bump checks: the Apps the factory's files name, read
    // from the settings and the tokens, the tokens they mint from, and
    // the release of the tag the machine will follow, fetched and
    // checked into a folder of this run's own. A factory that copied a
    // block instead of naming its own pair — a key that is industry's
    // key, an app that is industry's app — and a release whose sum,
    // signature or installer is refused all stop the upgrade here, with
    // `factory.toml` as it was and the factory undrained, and so does a key
    // that the site says is of another app than the one `factory.toml`
    // names. The pushes take the Apps and the bytes from the
    // bump and download no more (tehas-app/tehas-industry#2664).
    // Without a drain there is no install and no pre-update push, and
    // nothing to read or fetch.
    // The reads given to `reads` are asked again where their failure passes,
    // as a create does, and share its waits, which are over before the bump
    // and the drain. The plugins' tags above and the factory's own `tehas
    // update --check` on a way back are asked once.
    let mut reads = crate::releases::FirstReads::before_a_change(runner);
    let pre = if !target.no_drain
        && matches!(
            &settings.backend,
            settings::Backend::Incus {
                source: settings::Source::Release { .. },
                ..
            }
        ) {
        let all = create::tokens(target.secrets, repo, name).map_err(Stop::Settings)?;
        let to_now = tag.unwrap_or(&f.tag);
        let apps = reads
            .ask(say, || {
                create::FactoryApp::of(runner, settings, f, to_now, &all)
            })
            .map_err(Stop::Failed)?;
        // The three credential calls of the gateway road, with the other
        // pre-bump checks and before every write. A refusal at any of the
        // three stops the upgrade here, before the bump, the drain and
        // every push, so the factory is left running and undrained.
        // Either push being on the path asks: the one before the update
        // reads the release the machine runs, the install's the tag the
        // file now names.
        let on_path = |release: &str| {
            create::upstream_push(settings, f, &words, release)
                .map_err(Stop::Settings)
                .map(|pair| pair.is_some())
        };
        let target_road = on_path(to_now)?;
        let mut on_road = target_road;
        if let Some(running) = running.as_ref().and_then(|r| r.as_deref()) {
            on_road |= on_path(running)?;
        }
        // The crossing this release does not take (tehas-app/tehas-industry#2907):
        // no upgrade carries a factory that ran plain over to the gateway.
        // Where the target is on the path the machine's own four lines are
        // read here, with the other pre-bump checks and before the road's
        // gate, the fetch and the bump: none of the four stops the upgrade
        // as a settings refusal having changed nothing, and the read's own
        // refusals stop it in their own words. A file that does not read is
        // the read's failure, never "no lines". The answer goes to the push
        // before `tehas update` through `PreBump`, so the machine is asked
        // its lines once per run. The machine is asked whenever the target
        // is on the path, also when it runs that tag already: the same-tag
        // answer proved no install, and a plain factory at the target tag
        // crossed when the skip left its machine unasked. One that holds
        // its four lines answers the question and passes, which is how a
        // resumed upgrade keeps its exception.
        let mut lines = None;
        let mut taken = None;
        let settings::Backend::Incus { user, image, .. } = &settings.backend;
        let size = &f.limits;
        let m = create::Machine {
            name,
            user,
            image,
            cpus: size.cpus,
            memory_gib: size.memory_gib,
        };
        if target_road {
            let ids = create::ids(runner, &m).map_err(Stop::Failed)?;
            let names = create::upstream_push(settings, f, &words, to_now)
                .map_err(Stop::Settings)?
                .expect("the target on the path owes the four lines");
            match create::upstream_on_machine(runner, &m, ids, &names).map_err(Stop::Failed)? {
                Some(found) => (lines, taken) = (Some(found), Some(ids)),
                None => {
                    let at = settings::factory_file(name);
                    return Err(Stop::Settings(format!(
                        "{name}: this release does not move a running factory to the gateway; take adapter_client_cert, adapter_client_key and adapter_spki out of {at} and the upgrade will keep it on the key of the adapter's app; nothing was changed: no bump, no drain, no archive, no push"
                    )));
                }
            }
        }
        let mut bot_login = None;
        if on_road {
            let login = reads
                .ask(say, || crate::releases::road_gate(runner, &f.repo))
                .map_err(Stop::Failed)?;
            // The login is the fifth line of a push to a release that reads
            // it, the one the machine runs or the one it will follow: one of
            // a shape the line refuses stops the upgrade here, not in the
            // push after the drain.
            let reads = running.as_ref().and_then(|r| r.as_deref());
            if words.contains(&crate::releases::LOGIN_WORD)
                && reads.into_iter().chain([to_now]).any(create::takes_login)
            {
                create::refuse_bot_login(&login).map_err(Stop::Failed)?;
                bot_login = Some(login);
            }
        }
        // What the install is to use: its root step of the release, which is
        // due when the upstream is given or the kit's words open the adapter
        // upstream. A package that has to be looked at is fetched too.
        let (work, dir) = if wants_package(to_now, runner.kit_tag(), &words)
            || words.contains(&factory_api::ADAPTER_UPSTREAM)
            || create::upstream_push(settings, f, &words, tag.unwrap_or(&f.tag))
                .map_err(Stop::Settings)?
                .is_some()
        {
            let release_repo = match &settings.backend {
                settings::Backend::Incus {
                    source: settings::Source::Release { repo },
                    ..
                } => repo,
                _ => unreachable!("the match above names the release source"),
            };
            let (guard, made) = fetched(runner, release_repo, name, to_now, &mut reads, say)?;
            let checked = (made.as_path(), target.industry_version);
            refuse_misfit(runner, backend, settings, f, to_now, checked, say)
                .await
                .map_err(|stop| match stop {
                    Stop::Settings(e) => ways_out(e),
                    other => other,
                })?;
            (Some(guard), Some(made))
        } else {
            (None, None)
        };
        // Last, so that as little as can be stands between these reads and
        // the drain (tehas-app/tehas-industry#3190).
        if let Some(from) = running.as_ref().and_then(Option::as_deref)
            && is_way_back(from, to_now)
        {
            let ids = create::ids(runner, &m).map_err(Stop::Failed)?;
            takes_a_release(f).map_err(Stop::Settings)?;
            // A run that stopped after its push left the settings it pushed
            // on the machine. The factory's own check reads them, and one
            // that this run is to put right with its push can fail it: so it
            // is not asked where such a run may have been and the factory is
            // drained anyway. A setting that tehas refuses outright does not
            // come this far: `tehas api` ends 78 on it too.
            let drained = held(backend, name).await.map_err(Stop::Failed)? == Held::Drain;
            let pushed = may_have_pushed(runner, name, drained);
            let mut read = way_back_token(&mut reads, runner, f, (apps.app.id, &all), say);
            if pushed && drained {
                say(&format!(
                    "{name} is drained, and an earlier upgrade may have left its settings on it: its own check of the releases is left out, so the update can still fail to read them; leave {name} drained then, and run the same command again"
                ));
            } else if read.is_ok() {
                read = way_back_list(runner, &m, ids, say);
                // Undrained since: that its check fails can be the doing of
                // what the stopped run pushed.
                if let (Err(e), true) = (&mut read, pushed) {
                    e.push_str(&format!(
                        ". An earlier upgrade of it did not end, and may have left a wrong setting on its machine: then put that right, drain the factory (sudo industry factory drain {name}) and go on"
                    ));
                }
            }
            read.map_err(|e| {
                Stop::Failed(format!(
                    "{e}. The way back from {from} to {to_now} stops before its drain: this run changed nothing, and the factory is as it was. Run the command again once the cause is gone"
                ))
            })?;
            taken = Some(ids);
        }
        Some(PreBump {
            _work: work,
            dir,
            apps,
            tokens: all,
            bot_login,
            lines,
            ids: taken,
        })
    } else {
        None
    };
    // An upgrade from a checkout has no such read: its install reads the
    // Apps itself, after the bump and the drain. Whose key a factory with an
    // app of its own holds is asked of the site, so it is asked here too, and
    // the install takes the answer.
    let own = if pre.is_none() && !target.no_drain && f.app.is_some() {
        let all = create::tokens(target.secrets, repo, name).map_err(Stop::Settings)?;
        Some(
            reads
                .ask(say, || {
                    create::FactoryApp::of(runner, settings, f, tag.unwrap_or(&f.tag), &all)
                })
                .map_err(Stop::Failed)?,
        )
    } else {
        None
    };
    if runner.interrupted() {
        return Err(Stop::Failed(
            "interrupted before it changed anything".to_owned(),
        ));
    }
    let wrote = match tag {
        Some(tag) => bump_tag(repo, name, tag, say)?,
        None => false,
    };
    // The machine follows factory.toml, so the settings are read again after
    // a bump: `install` takes the tag from them too.
    let again = match tag {
        Some(_) => Some(
            crate::layout::load_settings(host, repo)
                .map_err(|p| Stop::Settings(format!("the settings now say:\n{p}")))?,
        ),
        None => None,
    };
    let current = again.as_ref().map_or(settings, |a| &a.settings);
    // The pushes write the entries as they are read now: changed ones are
    // held as those above were, still before the drain.
    let held = match current.factories.get(name) {
        None => Err(Stop::Settings(format!(
            "no factory {name} in {}/factories",
            repo.display()
        ))),
        Some(now) if current.plugins == settings.plugins => Ok(now),
        Some(now) => crate::plugin_pins::hold(runner, (current, repo), now, &words, &releases, say)
            .map(|()| now)
            .map_err(ways_out),
    };
    let plugins_off = AtomicBool::new(false);
    let same_again = AtomicBool::new(false);
    let persons = AtomicBool::new(false);
    // Over a newer release only an upgrade goes ([`create::newer_ahead`]).
    let older = from.is_some_and(|from| create::before(tag.unwrap_or(&f.tag), from));
    let done = match held {
        Err(e) => Err(e),
        Ok(now) => move_at(
            runner,
            backend,
            current,
            target,
            (running, tag.unwrap_or(&now.tag), pre.as_ref(), own.as_ref()),
            (
                job.as_ref().map(|job| (job, clock)),
                &plugins_off,
                &same_again,
                &persons,
            ),
            say,
        )
        .await
        .map_err(|e| {
            let more =
                if plugins_off.load(Ordering::Relaxed) && same_again.load(Ordering::Relaxed) {
                    format!(
                        "; the plugins of {name} may be switched off until that has gone through"
                    )
                } else if plugins_off.load(Ordering::Relaxed) {
                    let on = if older {
                        let tag = tag.unwrap_or(&now.tag);
                        format!("sudo industry factory upgrade {name} --tag {tag} does")
                    } else if persons.load(Ordering::Relaxed) {
                        format!(
                            "sudo industry factory create {name} does; the drain was there before, and it stays until you end it"
                        )
                    } else {
                        set_up_again(name)
                    };
                    format!(
                        "; the plugins of {name} may be switched off, and an undrain does not switch them on: {on}"
                    )
                } else {
                    String::new()
                };
            let e = create::before_next(&e, &more);
            let e = create::told_end(runner, name, e, "the same command again");
            // Without its tag a way back may turn into the way up again.
            let e = if same_again.load(Ordering::Relaxed) && target.tag.is_none() {
                let to = tag.unwrap_or(&now.tag);
                let tagged = format!("run sudo industry factory upgrade {name} --tag {to}");
                let e = replace_outside(&e, "run the same command again", &tagged);
                replace_outside(&e, "run the upgrade again", &tagged)
            } else {
                e
            };
            // No cycle is to begin beside a step or a setup at work.
            Stop::Failed(if outside_quotes(&e).contains(create::WAIT_FIRST) {
                let e = replace_outside(&e, &or_undrain(name), "");
                replace_outside(&e, &then_undrain(name), "")
            } else {
                e
            })
        }),
    };
    if let Some(tag) = tag.filter(|_| wrote) {
        // Nothing here commits a settings change (AGENTS.md rule 6), and the
        // bump stands whatever the machine did next: the reminder is said on
        // the failure path too, so a person is not left to remember an
        // earlier line.
        say(&format!(
            "{} now says {tag} and is not committed: make the same change in a clone of the settings repository and open a pull request. Leave this file as it is: the settings pull after the merge takes it, with nothing left to do here. A pull that stops all the same is in deploy/README.md, \"A settings merge has not arrived\"",
            settings::factory_file(name)
        ));
        // Without the tag a second run may take a newer release, and a way
        // back would then turn into the way up again. With the plugins off on
        // the way up, what goes on is said above.
        let said = plugins_off.load(Ordering::Relaxed) && !older;
        if done.is_err() && target.tag.is_some() && !said {
            say(&format!(
                "to go on with {tag}, run sudo industry factory upgrade {name} --tag {tag}: without the tag the newest release may be taken"
            ));
        }
    }
    done
}

/// The release of `f`'s settings, fetched for its create by an industry of
/// version `own` and not refused ([`refuse_misfit`]).
async fn looked_at<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    (settings, f, own): (&settings::Settings, &settings::Factory, &str),
    release_repo: &str,
    say: &mut impl FnMut(&str),
) -> Result<(create::Scratch, std::path::PathBuf), Stop> {
    let mut reads = crate::releases::FirstReads::before_a_change(runner);
    let (work, dir) = fetched(runner, release_repo, &f.name, &f.tag, &mut reads, say)?;
    refuse_misfit(runner, backend, settings, f, &f.tag, (&dir, own), say).await?;
    Ok((work, dir))
}

/// The release `tag` of tehas, fetched and checked into a folder of this run's
/// own, which goes with the first of the two. It is read as a stranger through
/// the child host the runner opens: no token travels, and the fetch reads, it
/// does not mint.
fn fetched<R: Runner>(
    runner: &R,
    release_repo: &str,
    name: &str,
    tag: &str,
    reads: &mut crate::releases::FirstReads<'_, R>,
    say: &mut impl FnMut(&str),
) -> Result<(create::Scratch, std::path::PathBuf), Stop> {
    let guard = create::Scratch::new(name)
        .map_err(|e| Stop::Failed(format!("a scratch directory: {e}")))?;
    let made = guard.0.join(create::RELEASE_FOLDER);
    std::fs::create_dir(&made).map_err(|e| Stop::Failed(format!("{}: {e}", made.display())))?;
    create::fetch_release(runner, release_repo, tag, &made, reads, say).map_err(Stop::Failed)?;
    Ok((guard, made))
}

/// The refusal `e` of an upgrade without `--tag` to `newest`, with the way that
/// stays open where `newest` is of a later minor than `known`, a final: a patch
/// of the minor that industry carries.
fn patch_of_the_line(e: String, name: &str, newest: &str, known: &str) -> String {
    let tag = queue::milestone::Tag::parse;
    match (tag(newest), tag(known)) {
        (Some(newest), Some(known)) if known.pre.is_none() => {
            let (new, line) = (newest.version, known.version);
            if (new.major, new.minor) <= (line.major, line.minor) {
                return e;
            }
            let (x, y) = (line.major, line.minor);
            format!(
                "{e}. A later patch of tehas {x}.{y}, where one is out, wants no other industry: \
                 sudo industry factory upgrade {name} --tag v{x}.{y}.N, with its number"
            )
        }
        _ => e,
    }
}

/// The refusal `e` of an upgrade of `name` to `to`, before its bump. A factory
/// that an upgrade which failed left drained stays so when this one is
/// refused: the refusal then says how the drain is taken back. No undrain
/// is a way out where a move to a release before 2.2 may have pushed its
/// settings, whichever release the factory runs by now and wherever this
/// run goes. A missing record says nothing here, so it is not counted.
fn ways_out<R: Runner>(runner: &R, repo: &Path, name: &str, to: &str, e: String) -> Stop {
    if !upgrade_drained(runner, name) {
        return Stop::Settings(e);
    }
    let cut = cut_way_back(runner, name, None, true)
        || !create::crosses_2_2(to) && may_have_pushed(runner, name, true);
    let way = if cut {
        "leave it drained, and run the same command again once the cause is gone".to_owned()
    } else {
        format!(
            "if the factory is right as it is, `sudo industry factory undrain {name} --repo {}` takes the drain back",
            std::path::absolute(repo)
                .unwrap_or_else(|_| repo.to_owned())
                .display()
        )
    };
    Stop::Settings(format!(
        "{e}\n{name} is still drained by an upgrade that failed: {way}"
    ))
}

/// The release the factory `name` runs, asked of it once in a command and
/// kept in `runs`.
async fn runs_now<B: Backend>(
    backend: &B,
    name: &str,
    runs: &mut Option<Option<String>>,
) -> Result<Option<String>, Stop> {
    if runs.is_none() {
        let asked = installed_tag(backend, name).await.map_err(|e| {
            Stop::Failed(format!(
                "{e}. An upgrade asks the factory's own program. Where that answers nothing on a machine that runs, sudo industry factory create {name} sets the factory up again, and sudo industry factory undrain {name} then ends the drain that an upgrade left; a create that refuses the tag names the way"
            ))
        });
        *runs = Some(asked?);
    }
    Ok(runs.clone().flatten())
}

/// Refuse the client pair of `f` for the target `to` where the factory cannot
/// keep it there ([`create::refuse_pair`]), or comes down with it to a 2.0
/// release ([`create::refuse_pair_down_to_2_0`]).
async fn refuse_pair_at<B: Backend>(
    backend: &B,
    f: &settings::Factory,
    words: &[&str],
    to: &str,
    runs: &mut Option<Option<String>>,
) -> Result<(), Stop> {
    create::refuse_pair(f, words, to).map_err(Stop::Settings)?;
    if create::pair_unread_at(f, words, to) {
        // A tag industry does not manage is refused with no question asked.
        check_supported(to).map_err(|e| Stop::Settings(format!("{}: {e}", f.name)))?;
        let runs = runs_now(backend, &f.name, runs).await?;
        create::refuse_pair_down_to_2_0(f, runs.as_deref(), to).map_err(Stop::Settings)?;
    }
    Ok(())
}

/// Whether a move from `from` to `to` leaves the 2.2 line for a release
/// before it.
fn is_way_back(from: &str, to: &str) -> bool {
    create::crosses_2_2(from) && !create::crosses_2_2(to)
}

/// Whether `release` is a release before the 2.2 line. A tag that is no
/// release is the owner's to place and is not.
fn before_2_2(release: &str) -> bool {
    queue::milestone::Tag::parse(release).is_some() && !create::crosses_2_2(release)
}

/// Whether an upgrade of `name` may have pushed its settings and stopped
/// after it, the factory `drained` or not as this run finds it. An upgrade
/// begins the record of the install before it pushes, whoever set the drain,
/// and ends it with the install. No record, as an industry before v2.2.2
/// leaves it, or one that does not read, says nothing: then the drain that
/// stands may be of such an upgrade (tehas-app/tehas-industry#3190).
fn may_have_pushed<R: Runner>(runner: &R, name: &str, drained: bool) -> bool {
    match installed::read(runner, name) {
        Ok(Some(Install::Begun(_))) => true,
        Ok(Some(Install::Done(_))) => false,
        Ok(None) | Err(_) => drained,
    }
}

/// Whether the settings on `name`'s machine may be those of a way back to a
/// release before 2.2 that was cut: they stand until another run has pushed its
/// own. The record of the install tells it. One that does not read may be of
/// such a run where the factory is `drained`, and so may a missing one where an
/// upgrade left that drain and the factory runs, `from`, a release before 2.2.
fn cut_way_back<R: Runner>(runner: &R, name: &str, from: Option<&str>, drained: bool) -> bool {
    match installed::read(runner, name) {
        Ok(Some(Install::Begun(tag))) => before_2_2(&tag),
        Ok(Some(Install::Done(_))) => false,
        Ok(None) => drained && from.is_some_and(before_2_2) && upgrade_drained(runner, name),
        Err(_) => drained,
    }
}

/// Refuse a way back of a factory whose settings make its updates come from
/// anything but a release, as from its platform checkout: its `tehas update
/// --to` refuses then, after the drain.
fn takes_a_release(f: &settings::Factory) -> Result<(), String> {
    let file = f.dir.join("instance.env");
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    match settings::env_value(&text, "TEHAS_UPDATE_FROM").as_deref() {
        None | Some("" | "release") => Ok(()),
        Some(from) => Err(format!(
            "{}: TEHAS_UPDATE_FROM={from}: with it the factory's update takes no release. Take the line out and commit that. Nothing was changed",
            file.display()
        )),
    }
}

/// How long `tehas update --check` may take on a factory at work.
const UPDATE_CHECK_BOUND: Duration = Duration::from_secs(10 * 60);

/// The first of the two reads of the code host that a way back makes while
/// the factory still runs with its settings as they were: a token with the
/// key the factory is about to be given, `id` and the key in `tokens`, asked
/// from this host since the factory has no key yet. The other is
/// [`way_back_list`]. After the drain a failed one leaves the factory
/// drained, and one that ran behind the gateway has no way to the code host
/// left by then, so it could not be let go on either
/// (tehas-app/tehas-industry#3190).
///
/// The factory's own `tehas update` reads both again, for it takes no answer
/// from outside, and three more that it has no command for: the ids of the
/// accounts, the plugin's package and the release's files. So a code host
/// that stops answering after this still leaves the factory drained.
fn way_back_token<R: Runner>(
    reads: &mut crate::releases::FirstReads<'_, R>,
    runner: &R,
    f: &settings::Factory,
    (id, tokens): (u64, &str),
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    say("ask the code host what the way back will read, before the drain");
    let key = match f.app {
        Some(_) => settings::factory_app_key(tokens, &f.name)?,
        None => settings::app_key(tokens)?,
    };
    reads.ask(say, || {
        crate::releases::key_gets_a_token(runner, f, id, &key)
    })
}

/// The second read ([`way_back_token`]): the list of the releases, by the
/// factory's own `tehas update --check`, which changes nothing and is asked
/// once: its failure does not say whether it passes. It prints
/// the notes of the releases too: a check that says more than
/// [`create::ANSWER_MAX`] is ended, and the way back stops before the drain.
fn way_back_list<R: Runner>(
    runner: &R,
    m: &create::Machine<'_>,
    ids: Ids,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let args = factory_api::factory::update_check_args().join(" ");
    let home = m.home();
    let script = crate::incus::factory::tehas_script(&home, &args);
    let unread = |why: &str| {
        // The factory's user decides what the command says.
        let why: String = why.chars().filter(|c| !c.is_control()).collect();
        format!(
            "the factory did not read the list of the releases: tehas {args}: {why} (run it as {} on the machine of {} to see all it says)",
            m.user, m.name
        )
    };
    let cmd = ["bash", "-c", &script];
    let ran =
        create::ask_as_user_within(runner, m, ids, &cmd, UPDATE_CHECK_BOUND, create::ANSWER_MAX)
            .map_err(|e| unread(&e))?;
    let status = match ran.ended {
        Ended::Exit(code) => Some(code),
        _ => None,
    };
    if factory_api::factory::update_check_failed(status, &ran.stdout) {
        return Err(unread(&ran.failure()));
    }
    // The upgrade pushes the settings as they are now over that one.
    if status == Some(78) {
        say(&format!(
            "the way back goes on: the settings on the machine are replaced, though {}",
            unread(&ran.failure())
        ));
    }
    Ok(())
}

/// Refuse `--no-drain` while `words` open the adapter upstream, on the path
/// or off it, whatever the tags (decision 1339): only the install after a
/// drain runs the root step that renders the root's unit, and `--no-drain`
/// runs `tehas update` alone, which leaves the unit as the old release
/// rendered it. With the word closed it passes.
fn no_drain_takes_no_upstream(words: &[&str], name: &str) -> Result<(), String> {
    if words.contains(&factory_api::ADAPTER_UPSTREAM) {
        return Err(format!(
            "{name}: with the adapter upstream's word open an upgrade renders the root's unit in its drained install, so run it without --no-drain (`industry factory upgrade {name}`), which drains and undrains it on its own"
        ));
    }
    Ok(())
}

/// Refuse a `--no-drain` move that would take a factory off the adapter
/// upstream's path: with `words` opening it, a factory running `from`, a
/// release that takes the four lines, holds them and no App key, and
/// `to`, one that does not take them, would stop with no upstream and no
/// key to fall back to, since `--no-drain` pushes nothing. A move between two
/// releases on the same path, or with the word closed, passes. While
/// [`no_drain_takes_no_upstream`] runs first it refuses nothing, and it
/// stays as the second line should that one ever let the word through.
fn no_drain_keeps_path(
    settings: &settings::Settings,
    f: &settings::Factory,
    words: &[&str],
    from: Option<&str>,
    to: &str,
) -> Result<(), String> {
    let pair =
        |tag: &str| create::upstream_push(settings, f, words, tag).is_ok_and(|pair| pair.is_some());
    let name = &f.name;
    match from {
        Some(from) if pair(from) && !pair(to) => Err(format!(
            "{name}: upgrade --no-drain would move it from {from}, which runs on the adapter upstream with no key of the adapter's app, to {to}, which does not take the upstream, and pushes nothing to set it up again: upgrade it without --no-drain (`industry factory upgrade {name}`), which drains and undrains it on its own"
        )),
        _ => Ok(()),
    }
}

/// Where a factory stands to the tag an upgrade is to move it to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// It runs another tag.
    Behind,
    /// At the tag, and its install is done.
    There,
    /// At the tag and at work, and nothing says whether its install was
    /// done.
    Unsaid,
    /// At the tag, and its install did not end: an upgrade's mark or the
    /// record of the install says so.
    Unfinished,
    /// At the tag, under a drain that is not an upgrade's, and nothing says
    /// that its install was done.
    Drained,
}

impl Standing {
    /// Whether an upgrade has nothing to do.
    fn done(self) -> bool {
        matches!(self, Standing::There | Standing::Unsaid)
    }
}

/// Where `name`, which runs `from`, stands to the tag `to`.
///
/// The tag alone does not say an upgrade finished: `tehas update` moves the
/// machine to it before the install, so an upgrade that stopped in `tehas
/// setup` leaves a factory that reports the tag with the old instance files
/// and a drain on (issue 1507). An upgrade's mark on that drain says it did
/// not finish, and so does the record of the install, whoever set the drain
/// ([`installed`]); so does a plugin of it that is switched off, though a person
/// undrained the factory. A factory an industry before v2.2.2 left so under a
/// person's drain has neither, and nothing on its machine tells it from one
/// whose install ended: `versions/`, `current` and the units are `tehas
/// update`'s, and what the install writes names no release. So a drained
/// factory without a record of this tag is set up again
/// (tehas-app/tehas-industry#3221). Where the install was done that moves
/// no version and ends no cycle, but it is an install all the same: it
/// pushes the settings as they are now, over any edit by hand on the
/// machine, restarts the factory's MCP server and starts its enabled
/// timers. One at work is left alone. A record or a limit that does not
/// read is an error: nothing may say then that the factory is done.
async fn standing<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    name: &str,
    from: Option<&str>,
    to: &str,
    no_drain: bool,
) -> Result<Standing, String> {
    if from != Some(to) {
        return Ok(Standing::Behind);
    }
    if no_drain {
        return Ok(Standing::There);
    }
    if upgrade_drained(runner, name) || plugins_left_off(runner, settings, name) {
        return Ok(Standing::Unfinished);
    }
    let unsaid = |e: String| {
        format!("{name} runs {to}, but whether its install was finished cannot be told: {e}")
    };
    match installed::read(runner, name).map_err(unsaid)? {
        Some(Install::Begun(_)) => return Ok(Standing::Unfinished),
        Some(Install::Done(tag)) if tag == to => return Ok(Standing::There),
        Some(Install::Done(_)) | None => {}
    }
    Ok(match held(backend, name).await.map_err(unsaid)? {
        Held::Drain => Standing::Drained,
        Held::No | Held::Person(_) | Held::Unknown => Standing::Unsaid,
    })
}

/// Whether factory `name` says that a plugin of its settings is switched off,
/// as only the move of an upgrade leaves one. One that does not say is taken
/// for one that has none.
fn plugins_left_off<R: Runner>(runner: &R, settings: &settings::Settings, name: &str) -> bool {
    let Some(f) = settings.factories.get(name) else {
        return false;
    };
    let named = settings
        .plugins
        .iter()
        .any(|p| p.factories.contains(&f.name));
    if !named || !runner.kit_words().contains(&factory_api::PLUGIN_FLEET) {
        return false;
    }
    let settings::Backend::Incus { user, image, .. } = &settings.backend;
    let m = create::Machine {
        name,
        user,
        image,
        cpus: f.limits.cpus,
        memory_gib: f.limits.memory_gib,
    };
    create::ids(runner, &m)
        .and_then(|ids| crate::incus::factory::read_running(runner, &m, ids))
        .is_ok_and(|runs| runs.iter().any(|r| r.off))
}

/// The machine part of `upgrade`, to the tag `to`. Everything it fails on is
/// the factory or its machine refusing the move, never a setting industry
/// cannot read.
///
/// With `archive` (`[archive]`) the archive job runs after the drain and
/// before the move, and a run that fails stops the upgrade there: a release
/// that raises the analytics' schema starts an empty file, and a move that
/// lost the history cannot be undone (spec, "The analytics copy",
/// "Upgrades"). The caller's clock comes with the job and
/// is read after the drain, just before the archive: its seconds name the
/// analytics copy, and a drain can wait up to [`DRAIN_FOR`], so a time read
/// before it would be too early.
async fn move_at<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    settings: &settings::Settings,
    target: Upgrade<'_>,
    // The Apps come from `pre`, read before the bump: both pushes take
    // them from it and ask GitHub nothing. A checkout upgrade carries no
    // `pre`: its install takes `own`, the Apps of a factory with an app of
    // its own, read before the bump too, and else reads the Apps itself.
    (running, to, pre, own): (
        Option<Option<String>>,
        &str,
        Option<&PreBump>,
        Option<&create::FactoryApp>,
    ),
    // Whether the plugins are switched off on the machine now: set by the
    // push before the update, and taken back once the install is through. And
    // whether the same command is the way out of a failure, and no undrain.
    // And whether the drain was a person's before the upgrade.
    (archive, plugins_off, same_again, persons_drain): (
        Option<(&archive::Job, impl FnOnce() -> i64)>,
        &AtomicBool,
        &AtomicBool,
        &AtomicBool,
    ),
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    let Upgrade {
        repo,
        secrets,
        name,
        no_drain,
        industry_version,
        ..
    } = target;
    let f = settings
        .factories
        .get(name)
        .ok_or_else(|| format!("no factory {name} in {}/factories", repo.display()))?;
    let settings::Backend::Incus {
        user,
        image,
        source,
        ..
    } = &settings.backend;
    // The release the factory runs, when the caller has read it already.
    let from = match running {
        Some(from) => from,
        None => installed_tag(backend, name).await?,
    };
    let stands = standing(
        runner,
        backend,
        settings,
        name,
        from.as_deref(),
        to,
        no_drain,
    )
    .await?;
    match stands {
        Standing::Behind => {}
        Standing::There => {
            say(&format!("already at {to}"));
            return Ok(());
        }
        Standing::Unsaid => {
            say(&format!("already at {to}"));
            say(&format!(
                "industry keeps no record of the end of its install at {to}: if an upgrade to it \
                 stopped on the way, end your development sessions on it, drain it (sudo industry \
                 factory drain {name}; a limit a person set has to be cleared first) and run sudo \
                 industry factory upgrade {name} --tag {to}, which does the install again with the \
                 settings as they are now"
            ));
            return Ok(());
        }
        Standing::Unfinished => say(&format!(
            "at {to} already, but its install did not finish: set up again, with the settings as they are now"
        )),
        Standing::Drained => say(&format!(
            "at {to} already and drained, and nothing says that its install was finished: set up again, with the settings as they are now"
        )),
    }
    if no_drain && !matches!(source, settings::Source::Release { .. }) {
        return Err("--no-drain needs a factory installed from a release".to_owned());
    }
    // Before the drain: the install at the end would refuse these anyway,
    // with the factory drained and moved. Without a drain there is no
    // install, and the env stays as it is.
    if !no_drain {
        create::pool_has_servers(settings, f)?;
        create::check_mcp_keys(settings, repo, secrets, name)?;
    }
    // The tokens a release's `tehas update` will read, made before the
    // drain: one industry cannot make stops the upgrade with nothing
    // touched (AGENTS.md rule 2).
    let pushed = match (no_drain, source) {
        (false, settings::Source::Release { .. }) => {
            // The tokens read once, before the bump, with the Apps that
            // mint from them (tehas-app/tehas-industry#2667).
            let all = pre
                .map(|p| p.tokens.clone())
                .ok_or_else(|| format!("{name}: the upgrade carried no tokens of its own"))?;
            Some(create::upgrade_tokens(
                settings,
                f,
                &all,
                industry_version,
                from.as_deref(),
                &runner.kit_words(),
            )?)
        }
        _ => None,
    };
    let before = if no_drain {
        Held::No
    } else {
        held(backend, name).await?
    };
    match &before {
        Held::Person(reason) => return Err(person(reason)),
        Held::Unknown => return Err(UNKNOWN_LIMIT.to_owned()),
        Held::No | Held::Drain => {}
    }
    // The settings that a cut way back pushed are on the machine, whatever this
    // run's target is.
    let cut = !no_drain && cut_way_back(runner, name, from.as_deref(), before == Held::Drain);
    // At its target, with an install that did not end or may not have.
    let there = matches!(stands, Standing::Unfinished | Standing::Drained);
    // The App key the push before `tehas update` owes a factory that is
    // plain again while the release it runs took the adapter upstream's
    // path: the copy it pushes names no upstream, so the update reads the
    // machine on the App key path and ends 78 for want of a token when it
    // holds no key. It is the key of the App its settings name: the
    // decoded key the answer read before the bump holds, the same answer
    // the install works from. Made before the drain, as the tokens are. The answer
    // reads the settings, the kit's words and the release the machine runs
    // only, never the machine's own file: on a retry of a run that stopped
    // the four lines are already gone, and the same key pushed twice does
    // no harm. A factory naming its pair asked for the path and is refused
    // without it, never keyed; one running a release that takes no upstream
    // kept its key all along, unless an install before 2.2 did not finish: a
    // way back to it may have stopped with the key away.
    let key = match (no_drain, source, runner.kit_words()) {
        (false, settings::Source::Release { .. }, words)
            if words.contains(&factory_api::ADAPTER_UPSTREAM)
                && f.adapter_client_cert.is_none()
                && f.adapter_client_key.is_none()
                && (cut || there || from.as_deref().is_some_and(create::takes_upstream)) =>
        {
            let p = pre.ok_or_else(|| {
                format!("{name}: the upgrade carried no key of the adapter's app")
            })?;
            Some(p.apps.app.pem.clone())
        }
        _ => None,
    };
    // A drain an earlier upgrade left is this upgrade's to clear; any other
    // drain held before is a person's, and stays.
    let persons = before == Held::Drain && !upgrade_drained(runner, name);
    persons_drain.store(persons, Ordering::Relaxed);
    // A factory at its target before 2.2 whose install did not finish may have
    // come from the 2.2 line, which the machine no longer tells. The same
    // command ends that install, as it does one of an upgrade within 2.1.
    let back = from.as_deref().is_some_and(|from| is_way_back(from, to))
        || ((cut || there) && !create::crosses_2_2(to));
    same_again.store(back || cut, Ordering::Relaxed);
    let stays_if = |back: bool| {
        if no_drain {
            String::new()
        } else if back {
            // Its settings no longer name the gateway once they are pushed, so
            // an undrain is no way out for a factory that ran behind it, also
            // where the drain is a person's to clear.
            let until = if persons {
                ""
            } else {
                " until an upgrade succeeds"
            };
            // Without its tag it may turn into the way up again.
            let again = match target.tag {
                Some(_) => "the same command again".to_owned(),
                None => format!("sudo industry factory upgrade {name} --tag {to}"),
            };
            format!(
                "; the factory stays drained{until}: leave it drained, and run {again} once the cause is gone"
            )
        } else if persons {
            "; the factory stays drained".to_owned()
        } else {
            format!(
                "; the factory stays drained until an upgrade succeeds{}",
                or_undrain(name)
            )
        }
    };
    // A move to 2.2 after a cut way back is no way back itself. Until it has
    // pushed its settings those of the cut one are on the machine, so till
    // then it has the words of a way back and leaves the record as it is.
    let late = cut && !back && pushed.is_some();
    let mut stays = stays_if(back || cut);
    // Whether an earlier run of this move may have pushed its settings:
    // an undrain is then no way out either, whatever this run's drain does.
    let pushed_before =
        !no_drain && (back || cut) && may_have_pushed(runner, name, before == Held::Drain);
    // The size is only for the Machine; nothing here changes it.
    let size = &f.limits;
    let m = create::Machine {
        name,
        user,
        image,
        cpus: size.cpus,
        memory_gib: size.memory_gib,
    };
    // Before the drain: an archive another run holds is said with nothing
    // touched. The lock is held until the upgrade ends, so no run of the
    // daily job moves the cursor under it.
    let _lock = match archive {
        Some((job, _)) => Some(archive::lock(&job.dir, name).map_err(|e| match e {
            settings::Locked::Held(path) => {
                format!("another archive holds {path}; upgrade {name} once it has ended")
            }
            settings::Locked::Failed(e) => e,
        })?),
        None => None,
    };
    if stands == Standing::Behind {
        say(&format!(
            "upgrade from {} to {to}",
            from.as_deref().unwrap_or("an untagged checkout"),
        ));
    }
    // The limit that this run's drain replaced, for its undrain to name.
    let mut replaced = None;
    if !no_drain {
        // The mark goes on before the drain, so the loop never meets this
        // upgrade's drain unmarked: it sends no limit to a marked factory,
        // and a limit sent while the update keeps the status stale would
        // replace the drain. A mark that cannot be set stops the upgrade
        // with nothing touched.
        if !persons {
            set_upgrade_mark(runner, name, true).map_err(|e| {
                format!("{e}; the upgrade stops before its drain, and nothing was changed")
            })?;
        }
        let mut placed = false;
        let mut asked = false;
        let drain = async {
            drain_then(
                runner,
                backend,
                name,
                DRAIN_FOR,
                say,
                &mut || placed = true,
                &mut || asked = true,
            )
            .await
        };
        let drained = tokio::select! {
            biased;
            done = drain => done,
            () = interrupted(runner) => {
                let why = format!("interrupted while it drained: {name} is drained or may be");
                Err(DrainStopped::Waiting(why))
            }
        };
        if let Err(e) = drained.map(|limit| replaced = limit) {
            let e = if pushed_before && (asked || before == Held::Drain) {
                format!(
                    "{}; leave the factory drained, and run the same command again once the cause is gone",
                    e.why()
                )
            } else {
                e.undrain_named(name)
            };
            // The mark comes off only when no drain stood before this run
            // and `tehas drain` never ran, so none can stand now. A drain
            // that stands and only ran out of its wait keeps it, as does
            // an earlier upgrade's drain this run resumed, and a run of
            // `tehas drain` that failed or did not answer, which may have
            // written the limit all the same: the next upgrade then takes
            // the drain as its own and the loop leaves it alone.
            if !persons && before == Held::No && !asked {
                set_upgrade_mark(runner, name, false).map_err(|c| {
                    format!(
                        "{e}; the upgrade's mark stays on a factory not drained, so the loop sends it no limit: {c} (industry factory undrain {name} clears it)"
                    )
                })?;
            } else if !persons && !placed {
                say("the drain may stand, so the upgrade's mark stays on it");
                if pushed_before {
                    return Err(format!(
                        "{e}; the drain may stand, so the upgrade's mark stays on it"
                    ));
                }
                return Err(format!(
                    "{e}; the drain may stand, so the upgrade's mark stays on it (industry factory upgrade {name} finishes the upgrade, industry factory undrain {name} clears both)"
                ));
            }
            return Err(e);
        }
    }
    match archive {
        Some((job, clock)) => {
            say("archive before the upgrade");
            let now = u64::try_from(clock()).unwrap_or(0);
            archive::archive(runner, &m, job, now, say).map_err(|e| {
                format!("the archive before the upgrade: {e}. {WITHOUT_ARCHIVE}{stays}")
            })?;
        }
        None => say("no [archive] in industry.toml: nothing is archived before the upgrade"),
    }
    // The archive takes its time, and the drain keeps only the dispatcher from
    // a start: a person may have started a cycle's unit since.
    if !no_drain {
        cycles::none_run(runner, name).map_err(|e| {
            format!(
                "{e}; the upgrade stops before it moves the factory, and the same upgrade \
                     again waits for its cycles by itself{stays}"
            )
        })?;
    }
    // From here on the machine changes, and the tag it reports soon says
    // nothing of the install: the record does, whoever set the drain.
    let begun = |of: &str, stays: &str| {
        installed::write(runner, name, &Install::Begun(of.to_owned()))
            .map_err(|e| format!("{e}; the upgrade stops before it moves the factory{stays}"))
    };
    if !no_drain && !late {
        begun(to, &stays)?;
    }
    // Nothing changes on a machine that this run drained and that has no record:
    // no later run could tell what was done to it. Until this run's own
    // push, the install that may not have finished is the one it runs.
    if let (true, Some(from), Ok(None)) = (late, &from, installed::read(runner, name)) {
        begun(from, &stays)?;
    }
    // The adapter upstream's four lines the factory runs on, read from its
    // machine only when the release it runs takes the upstream: the push
    // before `tehas update` gives them back byte for byte, so the units its
    // last install rendered keep agreeing with them (decision 1312). They
    // are read for that push alone: the exit of this run's own `tehas
    // update` tells when root runs the root step after it, and no file the
    // factory's user can write decides what root runs (decision 1329). A
    // factory never on the path is not asked.
    let on_machine = |ids| -> Result<Option<[String; 4]>, String> {
        let running = match (source, no_drain, from.as_deref()) {
            (settings::Source::Release { .. }, false, Some(running)) => running,
            _ => return Ok(None),
        };
        match create::upstream_push(settings, f, &runner.kit_words(), running)? {
            // The lines read before the bump, from the one question of
            // this run: the push gives them back byte for byte from that
            // read. A run the pre-bump left unasked (one whose target is
            // off the path) reads its machine here, as it did.
            Some(names) => match pre.and_then(|p| p.lines.as_ref()) {
                Some(lines) => Ok(Some(lines.clone())),
                None => create::upstream_on_machine(runner, &m, ids, &names),
            },
            None => Ok(None),
        }
    };
    // Whether this run saw its own `tehas update` of the tag exit 0:
    // this run's own update step's exit, never a literal and never an
    // earlier run's answer. Nothing else lets the install's root step
    // run. The step runs the tehas that `~/tehas/current` points at, as
    // the login user: its exit is the machine's own word too, like the
    // answer that reports the tag. So it decides only when root runs
    // the release's step, never what root runs: root runs the release
    // this run fetched and checked itself before the drain, from a
    // folder only root can write. A login user who fakes that exit can
    // make root run the checked step early or again; the rest of the run
    // then goes on as it would: root still runs only industry's own
    // commands and the checked release bytes, the user's own steps run
    // that user's tehas as that user, and the tag reported is that
    // machine's own answer. Before this gate the
    // install asked the machine what that link pointed at, and that
    // answer could make root skip or run the step.
    // The mark an earlier upgrade left says only that an install was
    // left owed, not that an update of the tag ever exited 0: a run
    // whose update failed leaves both. So a resumed upgrade from a
    // release runs the same update step again, as the user and under
    // the same bound, and this run keeps this step's own exit as the
    // word, whatever program answered it.
    let mut updated = false;
    if let settings::Source::Release { .. } = source {
        // The ids the pre-bump read of the machine's lines took, carried
        // so the machine gives them once per run; a run that never asked
        // (a no-drain move, or one whose target is off the path) asks
        // here, as it did.
        let ids = match pre.and_then(|p| p.ids) {
            Some(ids) => ids,
            None => ids(runner, &m).map_err(|e| format!("{e}{stays}"))?,
        };
        // `tehas update` builds the image, so the instance files have to be
        // on the machine before it runs: files pushed after it are read by
        // the next build and not this one (issue 133; tehas
        // `host/docs/api.md`, `tehas update`). Only with a drain: --no-drain
        // runs `tehas update` and nothing else, and `tehas setup` under
        // running cycles is what it exists to avoid (deploy/README.md).
        // The tokens go too: the factory's env from an older industry can
        // hold a name the new tag refuses, and `tehas update` reads it
        // (issue 972).
        if let Some(tokens) = &pushed {
            // `run` takes the pushes itself: the steps name a file in the
            // scratch directory the guard owns, and no caller holds one.
            // The machine's tehas, at the tag it is upgraded from, runs
            // `tehas update` on the pushed file. The Apps came from
            // before the bump, read with the tokens: this push asks
            // GitHub nothing.
            let apps = pre.map(|p| &p.apps).ok_or_else(|| {
                format!("{name}: the upgrade carried no key of the adapter's app: {stays}")
            })?;
            let app = &apps.app;
            let models = settings.model_lines(f).map_err(|e| format!("{e}{stays}"))?;
            // Held to the vendored kit's words, not the live factory's
            // `tehas api`, as the install is (`create::plugin_push`).
            // Only what the factory runs goes along, as far as the settings
            // still allow it, and switched off: the install puts in what is
            // new and switches all on, once the factory is at its tag.
            let mut plugins = create::plugin_push(settings, f, &runner.kit_words())
                .map_err(|e| format!("{e}{stays}"))?;
            if runner.kit_words().contains(&factory_api::PLUGIN_FLEET) {
                plugins = crate::incus::factory::read_before_push(runner, (settings, f), &m, ids)
                    .and_then(|runs| crate::plugin_pack::finish::as_it_moves(settings, f, runs))
                    .map_err(|e| format!("{e}{stays}"))?;
            }
            // From this push on, though it may fail halfway.
            if plugins.iter().any(|(line, _)| line == create::PLUGINS_OFF) {
                plugins_off.store(true, Ordering::Relaxed);
            }
            // The four lines the factory runs on, unchanged: the units
            // `tehas update` leaves agree with them. One not on the path,
            // or on a release that does not take it, gets none.
            let was = on_machine(ids).map_err(|e| format!("{e}{stays}"))?;
            create::upgrade_files(
                f,
                create::ActingApp::for_move(app.id, from.as_deref(), to),
                apps.millwright.as_deref(),
                tokens,
                &models,
                &plugins,
                // The machine is given its lines or its key, never both:
                // the settings that name the pair owe the four lines, with
                // the fifth login the road's gate answered before the
                // bump; the settings that name neither half owe the key
                // before the update, for a factory plain again on a
                // release that took the path. None in every other shape,
                // where the machine keeps whatever it holds. The two can
                // no longer be given together, and the settings answer
                // says at most one is owed: a run that finds otherwise
                // stops, it does not choose. The millwright line beside
                // them is the pre-bump Apps' answer, asked of the
                // credential port with the other pre-bump checks: this
                // push asks the site nothing of its own.
                match (was.as_ref(), key.as_deref()) {
                    (Some(lines), None) => Some(create::MachineTake::FourLines {
                        // The fifth line the road's gate named before
                        // the bump: this push writes no login of its own.
                        // The tehas the machine runs reads this file, so
                        // one that stops on the line is given the four.
                        lines,
                        bot_login: pre
                            .as_ref()
                            .and_then(|p| p.bot_login.as_deref())
                            .filter(|_| from.as_deref().is_some_and(create::takes_login)),
                    }),
                    (None, Some(pem)) => Some(create::MachineTake::AppKey(pem)),
                    (None, None) => None,
                    (Some(_), Some(_)) => {
                        return Err(format!(
                            "{name}: the upgrade owed both the four lines and the key of the adapter's app: {stays}"
                        ));
                    }
                },
            )
            .map_err(|e| format!("{e}{stays}"))?
            .run(runner, &m, ids, say)
            .map_err(|e| create::before_next(&e, &stays))?;
            if late {
                begun(to, &stays)?;
                stays = stays_if(back);
                same_again.store(back, Ordering::Relaxed);
            }
        }
        // A release that offers no read interface has no unit to stop, or one that
        // it does not run.
        if from.as_deref().is_some_and(create::has_reads) && create::before_the_reads(to) {
            let words =
                argv_owners::systemd_user_argv("disable", &["--now"], &[factory_read::UNIT]);
            let off = as_user(&m, ids, &m.home(), "stop the factory's read server", &words)
                .and_then(|step| run_steps(runner, &[step], say));
            if let Err(e) = off {
                say(&format!(
                    "{e}; {to} offers no read interface, so its health may warn of that unit \
                     until, as the factory's user, systemctl --user disable --now {}",
                    factory_read::UNIT
                ));
            }
        }
        // tehas update downloads the release with gh, signed in as the bot.
        // A login shell is signed in through tehas's env.sh, with the app's
        // token (the instance names the industry's app). runuser is no login,
        // so the step reads env.sh first. Nothing secret is on the command line; the user and the tag
        // are checked names.
        let home = m.home();
        let update = factory_api::factory::update_args(to).join(" ");
        let script = crate::incus::factory::tehas_script(&home, &update);
        let step = as_user(
            &m,
            ids,
            &home,
            &format!("tehas {update}"),
            &["bash", "-c", &script],
        )
        .and_then(|s| s.within(crate::bounds::INSTALL_BOUND)?.after_setup())
        .map_err(|e| format!("{e}{stays}"))?;
        run_steps(runner, &[step], say).map_err(|e| create::before_next(&e, &stays))?;
        updated = true;
        // On the way back from the 2.2 line to a release before it, the key
        // owed to a factory that left the adapter upstream's path goes up
        // under its 2.1 name again, after the update and before the install
        // starts the units of the older release, which reads that name alone
        // (tehas-app/tehas-industry#3191).
        if from.as_deref().is_some_and(|from| is_way_back(from, to))
            && let Some(pem) = key.as_deref()
        {
            create::put_app_key_back(runner, &m, pem, say).map_err(|e| format!("{e}{stays}"))?;
        }
        // After the update of its own upgrade, and once, the factory is
        // asked whether its record holds the project's id. The id is the
        // factory's to keep: provision writes it nowhere and in no secret
        // of its layer, and only asks. A release that carries no record
        // to ask says nothing and goes on; a record that is there and
        // empty ends the command with the line naming what to run
        // (tehas-app/tehas-factory#5226). The create asks after its
        // setup instead (create).
        if let Some(line) = crate::lifecycle::project_record(runner, &m, ids, name, &f.repo, true) {
            say(&line);
            return Err(format!("{line}{stays}"));
        }
    }
    // The timers and paths, which the install no longer starts, through
    // the factory's own `systemctl --user` as its user.
    let start = |say: &mut dyn FnMut(&str)| -> Result<(), String> {
        let ids = match pre.and_then(|p| p.ids) {
            Some(ids) => ids,
            None => ids(runner, &m)?,
        };
        Ok(create::start_steps(
            runner,
            &create::start_timers(&m, ids)?,
            &mut |l: &str| say(l),
        )?)
    };
    // The factory stays drained: its timers start all the same, and one
    // that does not is added to the words.
    let drained = |e: String, say: &mut dyn FnMut(&str)| match start(say) {
        Ok(()) => create::before_next(&e, "; its timers and paths are started"),
        Err(t) => {
            let not = format!("; starting its timers and paths failed too: {t}");
            create::before_next(&e, &not)
        }
    };
    let missed = if no_drain {
        None
    } else {
        match install(
            runner,
            settings,
            repo,
            secrets,
            name,
            true,
            // Whether this very run saw its own `tehas update` of the
            // tag exit 0: never a literal, never an earlier run's
            // answer (tehas-app/tehas-industry#2667). A resumed upgrade
            // ran the update again, and this is that step's exit of
            // this run. The step is the login user's own tehas, so the
            // exit is the machine's word too: it decides only when root
            // runs the release's step, never what root runs, which is
            // the release this run fetched and checked itself. A
            // checkout upgrade brings false: its route has no update
            // step, and its install arm runs no root step.
            updated,
            industry_version,
            // As the gate answered before the bump: `Some(None)` when it
            // found no push owed the line. A checkout upgrade carries no
            // pre-bump read at all, and its install asks the road itself.
            pre.map(|p| p.bot_login.as_deref()),
            // The bytes the release check before the bump made this run
            // fetch: the install works from that folder and downloads no
            // release of its own (tehas-app/tehas-industry#2664).
            pre.and_then(|p| p.dir.as_deref()),
            // The Apps read before the bump: the install takes them
            // from the run and asks GitHub nothing.
            pre.map(|p| &p.apps).or(own),
            say,
        ) {
            Ok(missed) => {
                plugins_off.store(false, Ordering::Relaxed);
                missed
            }
            // A failed install leaves the factory drained under the mark, and
            // its timers and paths are started all the same, once.
            Err(e) => return Err(drained(create::before_next(&e, &stays), &mut *say)),
        }
    };
    // After the install the factory's timers and paths are this run's to
    // start: on the way to the undrain only after it, and on every other
    // way out, where the factory stays drained, before the run ends.
    let ready = async {
        if !no_drain
            && create::upstream_push(settings, f, &runner.kit_words(), to)
                .map_err(|e| format!("{e}{stays}"))?
                .is_some()
        {
            // On the adapter upstream's path the factory is given no App
            // key, so its cycles could not make the labels they read:
            // industry's own agent makes or puts them back here, after the
            // install that follows `tehas update` and before the undrain,
            // so no cycle reads a label that is not there. `prepare` puts
            // back only what differs, so a resumed upgrade asks them with
            // nothing to send. The repository the settings loaded and
            // checked with every other value, not a second, lenient read
            // of the file.
            // From the table of the release the factory now runs, which may
            // name labels the pin's does not (tehas-app/tehas-industry#3186):
            // the one this run fetched and checked before the bump.
            let table = match (source, pre.and_then(|p| p.dir.as_deref())) {
                (_, Some(dir)) => create::release_labels(dir, to),
                (settings::Source::Checkout { .. }, None) => {
                    Ok(crate::releases::pinned_labels().to_owned())
                }
                (settings::Source::Release { .. }, None) => Err(format!(
                    "{name}: the upgrade holds no release of {to} to read its labels from"
                )),
            }
            .map_err(|e| format!("{e}{stays}"))?;
            crate::releases::prepare_labels(runner, &f.repo, &table)
                .map_err(|e| format!("{e}{stays}"))?;
            // Pinned by the factory's own command, as its user, before the
            // undrain: a cycle after it counts a person's ready label.
            let ids = match pre.and_then(|p| p.ids) {
                Some(ids) => ids,
                None => ids(runner, &m).map_err(|e| format!("{e}{stays}"))?,
            };
            create::pin_labels(runner, &m, ids, "upgrade", say)
                .map_err(|e| format!("{e}{stays}"))?;
        }
        let now = installed_tag(backend, name).await?;
        if now.as_deref() != Some(to) {
            return Err(format!(
                "tehas reports {}, not {to}{stays}",
                now.as_deref().unwrap_or("no tag"),
            ));
        }
        if let settings::Source::Checkout { .. } = source {
            let staged = staging(user);
            if let Some(why) = clear_staging(runner, name, &m.home())? {
                say(&format!(
                    "the old checkout in {staged} was not removed: {why}"
                ));
            }
        }
        Ok::<(), String>(())
    }
    .await;
    if no_drain {
        // No install ran, so no timer is this run's to start.
        ready?;
        say(&format!("at {to}"));
        return Ok(());
    }
    if let Err(e) = ready {
        return Err(drained(e, &mut *say));
    }
    if persons {
        start(&mut *say).map_err(|e| format!("{e}{stays}"))?;
        installed::done(runner, name, to, say);
        say(&format!(
            "at {to}; it was drained before, so it stays drained"
        ));
        return create::whole(name, missed);
    }
    say(&format!("at {to}"));
    // The mark goes before the undrain: a factory undrained under the mark
    // would never be given a limit again. A mark that cannot be cleared
    // keeps the drain.
    if let Err(e) = set_upgrade_mark(runner, name, false) {
        return Err(drained(
            format!(
                "{e}; the factory stays drained under the upgrade's mark (industry factory undrain {name} clears both)"
            ),
            &mut *say,
        ));
    }
    // An undrain that fails while the drain may still stand puts the mark
    // back. Once the clear is confirmed the drain is gone, so a failure
    // after it leaves the mark off.
    let cleared = match clear_drain(backend, name).await {
        Ok(cleared) => cleared,
        Err(e) => {
            let e = mark_again(runner, backend, name, e, say).await;
            return Err(drained(e, &mut *say));
        }
    };
    if matches!(cleared, Cleared::Drain { .. })
        && let Some(line) = replaced.and_then(|limit| not_put_back(&limit, Utc::now()))
    {
        say(&line);
    }
    // The undrain comes before the timers and paths start, so the first
    // poll after them finds no drain (tehas-app/tehas-industry#3197). Then
    // a poll is asked, and the factory is undrained once a status written
    // since shows it free.
    start(&mut *say).map_err(|e| {
        format!(
            "{e}; the drain is cleared, but the factory's timers and paths did not all start, so the undrain is not confirmed: {}",
            no_poll()
        )
    })?;
    installed::done(runner, name, to, say);
    settle(runner, backend, name, cleared.at(), say).await?;
    say(&cleared.said());
    create::whole(name, missed)
}

/// The other way out of a drained factory whose upgrade failed.
fn or_undrain(name: &str) -> String {
    format!(" or `industry factory undrain {name}`")
}

/// Ends once the command is interrupted.
async fn interrupted<R: Runner>(runner: &R) {
    while !runner.interrupted() {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// Make the lock file of `project`'s creates and upgrades, as root: industry's
/// user, whom the work runs as, may hold and write it, but the folder is
/// root's, so no other file can come in its place.
pub fn lock_place(l: &Layout, project: &str) -> Result<(), String> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    if !settings::is_name(project) {
        return Err(format!("{project:?} is no factory's name"));
    }
    let at = l.factory_lock(project);
    let dir = at.parent().unwrap_or(&at);
    let made = std::fs::create_dir_all(dir).and_then(|()| {
        let (m, root) = (std::fs::symlink_metadata(dir)?, l.root.metadata()?.uid());
        if !m.is_dir() || m.uid() != root {
            return Err(std::io::Error::other("is not a folder of root's"));
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755))?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&at)
    });
    made.map_err(|e| format!("{}: {e}", dir.display()))?;
    archive::owner(&l.home()).map_or(Ok(()), |industry| archive::give(&at, industry))
}

/// Record the install of `project` as begun where it has a machine: an upgrade
/// to the tag it runs then installs, where it would else find nothing to do.
/// `tag` is what the record names where there is none yet. The answer is the
/// lock of its creates and upgrades ([`change_lock`]) and whether there is a
/// machine. The lock is to be held until what the install gives is in place: an
/// install at work has read that already.
pub fn begin_again<R: Runner>(
    runner: &R,
    l: &Layout,
    project: &str,
    tag: &str,
) -> Result<(Option<settings::Held>, bool), Locked> {
    let lock = change_lock(l, project)?;
    let machine = Target::Factory(hold::machine(project).map_err(Locked::Failed)?);
    let there = runner.machines().exists(&machine);
    let there = there.map_err(|e| Locked::Failed(e.to_string()))?;
    if there {
        let begun = match installed::read(runner, project).map_err(Locked::Failed)? {
            Some(Install::Begun(tag) | Install::Done(tag)) => tag,
            None => tag.to_owned(),
        };
        installed::write(runner, project, &Install::Begun(begun)).map_err(Locked::Failed)?;
    }
    Ok((lock, there))
}

/// Take the one lock of a create or an upgrade of `project`. The process that
/// does the work holds it, so the kernel frees it with that process. Held by
/// another, it answers with the unit that one runs in, empty when the file
/// names none. None for a user who is not root, where root has made no place
/// for it ([`lock_place`]).
pub fn change_lock(l: &Layout, project: &str) -> Result<Option<settings::Held>, Locked> {
    take_lock(l, project, None)
}

/// [`change_lock`], with `word` in the file in the place of the unit. A user
/// who may only read the file takes the lock with a `word` all the same, and
/// writes nothing.
fn take_lock(
    l: &Layout,
    project: &str,
    word: Option<&str>,
) -> Result<Option<settings::Held>, Locked> {
    if as_root(l) {
        lock_place(l, project).map_err(Locked::Failed)?;
    }
    let group = std::fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let mine = group.trim().rsplit('/').next().unwrap_or_default();
    let at = l.factory_lock(project);
    if !at.exists() {
        // In a unit of root's making, root found no such factory a moment ago.
        return if mine.starts_with("industry-factory-") {
            Err(Locked::Failed(
                "the settings changed as the command began: run it again".to_owned(),
            ))
        } else {
            Ok(None)
        };
    }
    lock_file(&at, mine, word).map(Some)
}

fn lock_file(at: &Path, mine: &str, word: Option<&str>) -> Result<settings::Held, Locked> {
    let lock = match word {
        Some(_) => files::Lock::new().may_only_read(),
        None => files::Lock::new(),
    };
    let held = lock.take(at).map_err(|e| match e {
        Locked::Held(at) => {
            let mut unit = std::fs::read_to_string(at).unwrap_or_default();
            // industry's user writes the file, and root shows it.
            let odd = |c: char| !c.is_ascii_alphanumeric() && !"-_.@:".contains(c);
            if unit.len() > 255 || unit.contains(odd) {
                unit.clear();
            }
            Locked::Held(unit)
        }
        failed => failed,
    })?;
    match std::fs::write(at, word.unwrap_or(mine)) {
        Err(e) if word.is_some() && e.kind() == std::io::ErrorKind::PermissionDenied => {}
        done => done.map_err(|e| Locked::Failed(format!("{}: {e}", at.display())))?,
    }
    Ok(held)
}

/// What the lock file says while a drain or an undrain has it, where a create
/// or an upgrade names its unit.
const A_DRAIN: &str = "drain";

/// [`change_lock`] for a person's drain or undrain of `project`. A create or an
/// upgrade sets and clears the factory's drain itself, so while one has the
/// lock neither may change it. A user who may only read the lock's file, as
/// one with settings of their own, takes it too.
pub fn drain_lock(l: &Layout, project: &str) -> Result<Option<settings::Held>, Locked> {
    take_lock(l, project, Some(A_DRAIN))
}

/// Whether the lock is held by a drain or an undrain, by what [`change_lock`]
/// answered. It is free again in moments.
pub fn by_a_drain(held: &str) -> bool {
    held == A_DRAIN
}

/// What is at work on a factory whose lock is held, by what [`change_lock`]
/// answered: as a line says it.
pub fn at_work(held: &str) -> String {
    match held {
        A_DRAIN => "a drain or undrain of it has just begun".to_owned(),
        "" => "a create or upgrade of it runs, its unit not known (systemctl list-units \
               'industry-factory-*' shows them)"
            .to_owned(),
        unit => format!("a create or upgrade of it runs in {unit}"),
    }
}

/// Take the staged checkout out of `home`, the factory user's in `name`'s
/// machine: why it was not, if it was not. The upgrade is proven by then,
/// so a machine that is gone, stopped or out of reach is said, as a failed
/// removal is; only a call that got no answer or lost it stops the upgrade,
/// as before.
fn clear_staging<R: Runner>(runner: &R, name: &str, home: &str) -> Result<Option<String>, String> {
    let [sh, args @ ..] = create::clear_cmd(home, create::STAGING);
    let rm = GuestCommand::new(sh, &args).map_err(|e| e.to_string())?;
    match runner
        .machines()
        .exec(&found(name)?, &Run::new(Who::Root, rm, create::ASK_BOUND))
    {
        Ok(ran) if ran.ended.ok() => Ok(None),
        Ok(ran) => Ok(Some(ran.failure())),
        Err(e @ (Fault::NotFound(_) | Fault::NotRunning(_) | Fault::Unreachable(_))) => {
            Ok(Some(e.to_string()))
        }
        Err(e) => Err(e.to_string()),
    }
}

/// What [`drained`] found: the factory is drained and no cycle runs, or
/// its own words say it never came up.
enum Drained {
    Ran,
    /// In its words, a machine whose create stopped before the instance was
    /// pushed, or in the install before tehas was in the factory user's home.
    /// With the failure that said so, for [`idle`], which asks the machine.
    Never(ReadFailure),
}

/// Why [`drained`] refused.
enum NotDrained {
    /// A limit industry never replaces with a drain, a person's or one in
    /// a state it does not know: nothing asked the factory to change it.
    /// `stop` is the stop's line for it; `why` names it in the words
    /// `drain` refuses it with, which the create follows with its own
    /// advice.
    Held { stop: String, why: String },
    /// The factory is drained, and could not say which cycles run
    /// ([`UNSAID`]): the bound is over, or the command was interrupted.
    Poll(String),
    /// The factory is drained, and its machine shows a cycle or did not say
    /// ([`cycles::none_run`]).
    Machine(String),
    /// No drain held, a cycle that still runs, or a read that failed.
    Not(String),
}

impl NotDrained {
    /// The stop's line.
    fn line(self) -> String {
        match self {
            NotDrained::Held { stop, .. } => stop,
            NotDrained::Poll(e) | NotDrained::Machine(e) | NotDrained::Not(e) => e,
        }
    }
}

/// Fail unless the factory holds a drain and no cycle runs. A factory that
/// answers with its own words for a machine that never came up ([`never_ran`])
/// is not refused here: [`idle`] asks its machine. The cycles are read with
/// `tehas drain`, which places the drain it reports, so it is asked only of
/// a factory that holds industry's own drain already ([`held_by`]): a
/// person's lasting limit, cycles 0 or not, and one in a state industry
/// does not know are refused, and never replaced. While the factory cannot say
/// which cycles run ([`UNSAID`]), it is asked again, as the drain does, for
/// at most [`POLL_FOR`]. A cycle that runs is not waited for. The factory's
/// word that none runs counts once its machine names none either, asked last
/// ([`cycles::now`]): what follows may end every cycle there.
async fn drained<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    say: &mut impl FnMut(&str),
) -> Result<Drained, NotDrained> {
    let unread = |f: ReadFailure| match f {
        f if never_ran(&f) => Ok(Drained::Never(f)),
        f if user_gone(&f) => Err(NotDrained::Not(no_user_there(runner.project(), name))),
        f => Err(NotDrained::Not(f.to_string())),
    };
    if let Err(f) = Factory::new(backend, name).status_read().await {
        return unread(f);
    }
    // The status's limit is the last poll's, older than a drain placed a
    // moment ago: `tehas limit` reads the one held now. tehas drain cannot
    // say it, as it places the drain it reports. A factory that lost its
    // `instance.env` alone says here that it never came up.
    let now = match Factory::new(backend, name).limit_read().await {
        Ok(shown) => shown.limit,
        Err(f) => return unread(f),
    };
    // Only tehas drain's own limit is a drain. A person's lasting limit of
    // 0 cycles holds the factory too, but tehas drain below would replace
    // it, and the stop would then hold the factory as drained unasked.
    match held_by(&now) {
        Held::Drain if now.cycles == Some(0) => {}
        Held::Person(reason) => {
            return Err(NotDrained::Held {
                stop: format!(
                    "not drained: it holds a limit a person set until cleared ({}), not a drain; clear it on the factory, then run industry factory drain {name}",
                    quoted(&reason)
                ),
                why: person(&reason),
            });
        }
        Held::Unknown => {
            return Err(NotDrained::Held {
                stop: UNKNOWN_LIMIT.to_owned(),
                why: UNKNOWN_LIMIT.to_owned(),
            });
        }
        Held::Drain | Held::No => {
            return Err(NotDrained::Not(format!(
                "not drained: run industry factory drain {name} first"
            )));
        }
    }
    // With the drain held, tehas drain changes nothing and reads the
    // cycles now.
    let began = tokio::time::Instant::now();
    let mut told = false;
    loop {
        let asked = tokio::time::Instant::now();
        let d = Factory::new(backend, name)
            .drain_wait_read(DRAIN_WAIT)
            .await
            .map_err(|f| NotDrained::Not(f.to_string()))?;
        if d.drained {
            return cycles::none_run(runner, name)
                .map(|()| Drained::Ran)
                .map_err(NotDrained::Machine);
        }
        if !d.running.is_empty() {
            return Err(NotDrained::Not(format!(
                "cycles still run: {}",
                issues(&d.running)
            )));
        }
        // Not drained and no cycle named ([`UNSAID`]).
        let waited = began.elapsed();
        let why = if runner.interrupted() {
            format!("interrupted: {UNSAID}")
        } else if waited >= POLL_FOR {
            format!("after {} {UNSAID}", minutes(waited))
        } else {
            if !told {
                say(&format!("{UNSAID}; waiting for its answer"));
                told = true;
            }
            // tehas may answer at once, as where it cannot ask for the lock.
            let next = asked + Duration::from_secs(DRAIN_WAIT.into());
            tokio::time::sleep_until(next).await;
            continue;
        };
        return Err(NotDrained::Poll(format!(
            "{why}; nothing was changed, and the factory stays drained: run the same command again"
        )));
    }
}

/// `act` on `name`'s machine, once [`machine`] has found it there.
fn change<R: Runner>(
    runner: &R,
    name: &str,
    act: impl FnOnce(&dyn Machines, &Target) -> Did,
) -> Result<(), String> {
    act(&runner.machines(), &found(name)?).map_err(|e| e.to_string())
}

/// Start the factory's machine. A drain held before it stopped still holds,
/// and so does its hold note, no longer marked stopped.
pub fn start<R: Runner>(runner: &R, name: &str, say: &mut impl FnMut(&str)) -> Result<(), String> {
    match machine(runner, name)? {
        Machine::Missing => {
            return Err(format!(
                "no machine: run industry factory create {name} first"
            ));
        }
        Machine::Running => say("already running"),
        Machine::Stopped => {
            change(runner, name, |m, t| m.start(t))?;
            say("started; a drain it held still holds until undrain");
        }
    }
    match hold::read(runner, name) {
        Ok(Some(h)) if h.stopped => {
            let h = Hold {
                stopped: false,
                ..h
            };
            match hold::write(runner, name, &h) {
                Ok(()) => say(&format!("held: {}", h.line())),
                Err(e) => say(&format!("{e}; the sweep still shows it stopped")),
            }
        }
        Ok(_) => {}
        Err(e) => say(&e),
    }
    Ok(())
}

/// Stop the factory's machine, once it is drained. The hold note is kept
/// and marked stopped, with `asked` as the note when there was none.
pub async fn stop<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    asked: Hold,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    match machine(runner, name)? {
        // A create that stopped before the launch leaves no machine at
        // all: the stop is idempotent, and keeps no note, as nothing holds
        // a machine that is not there.
        Machine::Missing => {
            say("no machine, nothing to stop");
            return Ok(());
        }
        Machine::Stopped => say("already stopped"),
        Machine::Running => match drained(runner, backend, name, say)
            .await
            .map_err(NotDrained::line)?
        {
            Drained::Ran => {
                change(runner, name, |m, t| m.stop(t))?;
                say("stopped");
            }
            Drained::Never(f) => {
                let idle = idle(runner, name, &f)?;
                change(runner, name, |m, t| m.stop(t))?;
                say(&format!("stopped; {}", idle.said()));
            }
        },
    }
    // A note that does not read is replaced: the stop is the newer word.
    let note = hold::stopped(hold::read(runner, name).ok().flatten(), asked);
    match hold::write(runner, name, &note) {
        Ok(()) => say(&format!("held: {}", note.line())),
        Err(e) => say(&format!(
            "{e}; the machine is stopped, but the sweep will not show why"
        )),
    }
    Ok(())
}

/// Ask the port to delete the machine `t`, said before: a big disk goes slowly.
fn delete<R: Runner>(runner: &R, t: &Target, force: Force, say: &mut impl FnMut(&str)) -> Did {
    say("asking Incus to delete the machine and its disk; a big disk can take minutes");
    runner.machines().delete(t, force)
}

/// Ask the port to delete `name`'s machine, and answer as `destroy` does:
/// a machine that is not there is done, a machine that really runs is
/// refused the usual way, and anything else is said with `why`, the word
/// that made this delete a question rather than a routine one.
fn deleted(did: Did, name: &str, why: &str, say: &mut impl FnMut(&str)) -> Result<(), String> {
    match did {
        Ok(()) => {
            say("destroyed, with its disk");
            Ok(())
        }
        Err(Fault::NotFound(_)) => {
            say("no machine; nothing to destroy");
            Ok(())
        }
        Err(Fault::Refused(Refusal::Running, _)) => Err(format!(
            "the machine runs: drain and stop it first (industry factory stop {name})"
        )),
        Err(e) => {
            let mut said = match why {
                "" => e.to_string(),
                why => format!("{why}; the delete: {e}"),
            };
            if matches!(e, Fault::NoAnswer { .. } | Fault::Lost { .. }) {
                said.push_str(&format!(
                    ". Incus may still be deleting it: sudo industry factory destroy {name} \
                     --delete-disk, run again, says whether it is gone"
                ));
            }
            Err(said)
        }
    }
}

/// Delete the factory's machine. On Incus the disk is the container's
/// own, so it cannot be kept: `delete_disk` says the owner asked for it
/// to go too. A machine that is not cleanly stopped is taken when it is
/// half created: when its state and the host's list disagree, when a read
/// says the host cannot be reached, or when its factory answers with its
/// own words for a machine that never came up ([`never_ran`]) and runs no
/// cycle ([`idle`]). A machine that really runs is still refused
/// (AGENTS.md rule 3): the delete is asked without force, and the port
/// keeps a running machine.
pub async fn destroy<R: Runner, B: Backend>(
    runner: &R,
    backend: &B,
    name: &str,
    delete_disk: bool,
    say: &mut impl FnMut(&str),
) -> Result<(), String> {
    if !delete_disk {
        return Err(
            "on incus the disk goes with the machine: say --delete-disk to destroy both".to_owned(),
        );
    }
    match shape(runner, name)? {
        Shape::Gone => {
            say("no machine; nothing to destroy");
            Ok(())
        }
        Shape::There(Machine::Running) => {
            // The status words say the dispatcher never ran, and the limit read
            // that there is no instance at all. Only when both answer their
            // shape, and the machine names no cycle, is it forced away;
            // otherwise the delete is asked without force and the port keeps a
            // running machine.
            let t = found(name)?;
            match Factory::new(backend, name).status_read().await {
                Err(f) if user_gone(&f) => Err(no_user_there(runner.project(), name)),
                Err(f) if never_ran(&f) => {
                    let proved = matches!(
                        Factory::new(backend, name).limit_read().await,
                        Err(l) if never_ran(&l)
                    );
                    if proved {
                        // Asked last: the force ends whatever runs there.
                        let idle = idle(runner, name, &f)?;
                        let did = delete(runner, &t, Force::Yes, say);
                        match did {
                            Ok(()) => {
                                say(&format!("destroyed, with its disk; {}", idle.said()));
                                Ok(())
                            }
                            e => deleted(e, name, "the machine runs", say),
                        }
                    } else {
                        let did = delete(runner, &t, Force::No, say);
                        deleted(did, name, "the machine runs", say)
                    }
                }
                _ => Err(format!(
                    "the machine runs: drain and stop it first (industry factory stop {name})"
                )),
            }
        }
        Shape::There(Machine::Stopped) => {
            let t = found(name)?;
            let did = delete(runner, &t, Force::No, say);
            deleted(did, name, "", say)
        }
        // Half created, already gone, or out of reach: not cleanly
        // stopped either way, and the person asked for it to go. The
        // delete is asked without force, and the port answers what is
        // there: a machine that really runs is still refused.
        Shape::There(Machine::Missing) | Shape::Disagrees => {
            let t = found(name)?;
            let did = delete(runner, &t, Force::No, say);
            deleted(did, name, GONE_AND_THERE, say)
        }
        Shape::Unreachable(w) => {
            let t = found(name)?;
            let did = delete(runner, &t, Force::No, say);
            deleted(did, name, &w, say)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A user who may only read a factory's lock file drains and undrains
    /// while nothing has the lock, and is refused with what has it otherwise.
    /// A create or an upgrade writes its unit there, or does not begin. (Root
    /// may write any file.)
    #[test]
    fn a_drain_takes_a_lock_whose_file_may_only_be_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = testing::TestDir::new("lock-read-only");
        let at = dir.join("a.lock");
        std::fs::write(&at, "x.service").unwrap();
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o444)).unwrap();
        let drain = || lock_file(&at, "", Some(A_DRAIN));
        let root = std::fs::OpenOptions::new().write(true).open(&at).is_ok();
        assert_eq!(lock_file(&at, "x.service", None).is_ok(), root);
        let upgrade = files::Lock::new().may_only_read().take(&at).unwrap();
        assert!(matches!(drain(), Err(Locked::Held(unit)) if unit == "x.service"));
        drop(upgrade);
        let held = drain();
        assert!(held.is_ok(), "{held:?}");
        let second = files::Lock::new().may_only_read().take(&at);
        assert!(matches!(second, Err(Locked::Held(_))), "{second:?}");
    }
}
