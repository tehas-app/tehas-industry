//! A person's sandbox on a factory's line (epic #1843), the industry's
//! part: [`place`] starts one as a cycle is placed (#1848), and [`sweep`]
//! applies the one rule for its life (#1849). Both reach the factory only
//! through `factory_api`'s handle, `tehas session` of the interface posted
//! on tehas-factory #3424; the decisions are pure (`decision::place`,
//! `control::life`).
//!
//! Nothing calls either yet: the front door (#1847) asks for a sandbox,
//! and hands the sweep what herdr saw of each one's use. The person's
//! token passes through here to the factory's standard input and nowhere
//! else.

use std::collections::BTreeMap;
use std::time::Duration;

use decision::{DiskHold, Place, Priority, Seconds};
use factory_api::Status;
use factory_api::factory::{Backend, Factory};
use factory_api::session::{SESSIONS, SessionFailure, SessionWait};
use futures_util::future::join_all;

use crate::control::{self, Answer, Life, Rescue, Rescues, Use};

/// The person a sandbox is for. Its token is never shown: this type has no
/// `Debug`.
pub struct Person<'a> {
    /// The GitHub login, which the front door has let in.
    pub login: &'a str,
    /// git's `Name <email>`, from the person's machine.
    pub author: &'a str,
    /// The person's GitHub user access token (#1846).
    pub token: &'a [u8],
}

/// The pool a factory is placed in: its ceiling, every factory of it, and
/// whether the host's disk guard holds them.
pub struct Room<'a> {
    pub pool: decision::Pool,
    pub members: &'a [String],
    pub disk_held: Option<DiskHold>,
}

/// A sandbox that runs for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The factory's name for it, for `tehas session attach`.
    pub name: String,
    /// False when the person's sandbox already ran.
    pub new: bool,
    /// What the last idle sandbox pushed, named on the first login after.
    pub rescue: Option<Rescue>,
}

/// What [`place`] did. Each line is for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    Placed(Placed),
    /// Nothing started yet; ask again.
    Wait(String),
    /// Nothing started, and asking again will not change that.
    No(String),
}

/// Place a sandbox for `person` on `factory`, as a cycle is placed: it
/// takes one place in the factory's pool, and a full pool is a wait with a
/// line that says so. The person's own sandbox, when it runs, needs no new
/// place and takes the new token. Every factory of the pool is read first,
/// and one that does not answer places nothing (AGENTS.md rule 2).
pub async fn place<B: Backend + Sync>(
    backend: &B,
    room: &Room<'_>,
    factory: &str,
    person: &Person<'_>,
    rescues: &mut Rescues,
) -> Placement {
    if !room.members.iter().any(|m| m == factory) {
        return Placement::No(format!("{factory} is in no pool of this industry."));
    }
    let handle = Factory::new(backend, factory);
    match handle.api_read().await {
        Ok(api) if api.has(SESSIONS) => {}
        Ok(_) => {
            return Placement::No(format!("{factory} runs a tehas with no sandboxes yet."));
        }
        Err(e) => {
            return Placement::Wait(format!("{factory} did not answer: {e}."));
        }
    }
    let statuses = join_all(
        room.members
            .iter()
            .map(|m| async move { (m, Factory::new(backend, m).status_read().await) }),
    )
    .await;
    let mut seen = Vec::new();
    let mut runs = false;
    for (name, status) in &statuses {
        let unread = || {
            Placement::Wait(format!(
                "The room in {factory}'s pool cannot be read now: {name} did not answer."
            ))
        };
        let Ok(s) = status else { return unread() };
        let Some(sessions) = &s.sessions else {
            return unread();
        };
        if !s.lists_every_cycle() {
            return Placement::Wait(format!(
                "The room in {factory}'s pool cannot be read now: {name} did not say all of its cycles."
            ));
        }
        if *name == factory {
            runs = sessions.iter().any(|x| x.login == person.login);
        }
        seen.push(observed(name, s, room.disk_held));
    }
    if !runs {
        match decision::place(&room.pool, &seen, factory) {
            Place::Room => {}
            Place::Full {
                ceiling,
                cycles,
                sandboxes,
            } => {
                return Placement::Wait(format!(
                    "The pool is full: {} and {} take its {ceiling} places. \
                     Your sandbox on {factory} starts when one is free.",
                    counted(cycles, "cycle"),
                    counted(sandboxes, "sandbox"),
                ));
            }
            Place::DiskHeld(hold) => {
                return Placement::Wait(
                    match hold {
                        DiskHold::Full => {
                            "The host's disk is over its hold line: nothing new starts until it is freed."
                        }
                        DiskHold::Silent => {
                            "The host's disk guard has stopped reporting: nothing new starts until it reports again."
                        }
                        DiskHold::Unread => {
                            "How full the host's disk is could not be read: nothing new starts until it is."
                        }
                    }
                    .to_owned(),
                );
            }
            Place::NotInPool => {
                return Placement::No(format!("{factory} is in no pool of this industry."));
            }
        }
    }
    match handle
        .session_start(person.login, person.author, person.token)
        .await
    {
        Ok(s) => Placement::Placed(Placed {
            rescue: s.new.then(|| rescues.take(factory, person.login)).flatten(),
            name: s.name,
            new: s.new,
        }),
        Err(SessionFailure::Wait(SessionWait::Full)) => Placement::Wait(format!(
            "{factory}'s machine has no room for another sandbox now. \
             Your sandbox starts when one is free."
        )),
        Err(SessionFailure::Wait(SessionWait::Ending)) => Placement::Wait(format!(
            "Your last sandbox on {factory} is being saved. Try again in a minute."
        )),
        Err(SessionFailure::Wait(_)) => {
            Placement::Wait(format!("{factory} asks to wait. Try again in a minute."))
        }
        Err(SessionFailure::Off(_)) => {
            Placement::No(format!("{factory} has its sandboxes turned off."))
        }
        Err(SessionFailure::Refused(why)) => {
            Placement::No(format!("{factory} refused the sandbox: {why}"))
        }
        Err(e) => Placement::No(format!("Your sandbox on {factory} did not start: {e}")),
    }
}

/// A factory of the pool as the decision counts it: its cycles and its
/// sandboxes, read as the loop reads them.
fn observed(name: &str, s: &Status, disk_held: Option<DiskHold>) -> decision::Factory {
    let mut f = control::observe(name, Priority::Normal, Answer::Status(s), 0, false);
    f.disk_held = disk_held;
    f
}

fn counted(n: u32, one: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n if one.ends_with('x') => format!("{n} {one}es"),
        n => format!("{n} {one}s"),
    }
}

/// What [`sweep`] did to one sandbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Saved and removed; the rescue, when it pushed anything, is kept for
    /// the person's next login.
    Saved(Option<Rescue>),
    /// The save failed (an expired token, a repository rule): the sandbox
    /// stays as it was, and the next sweep saves it again.
    Kept(String),
}

/// One sandbox the sweep acted on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Swept {
    pub login: String,
    pub outcome: Outcome,
}

/// Apply the rule for life to every sandbox on `factory` at `now`: one
/// idle for `idle` is saved, its work pushed as the person to a rescue
/// branch, and removed. `uses` is what the front door saw of each, by
/// login; a sandbox it saw nothing of is judged from its start. A factory
/// that does not answer, or whose sandboxes do not read, is left as it is.
pub async fn sweep<B: Backend + Sync>(
    backend: &B,
    factory: &str,
    idle: Duration,
    uses: &BTreeMap<String, Use>,
    now: Seconds,
    rescues: &mut Rescues,
) -> Result<Vec<Swept>, String> {
    let handle = Factory::new(backend, factory);
    let status = handle.status_read().await.map_err(|e| e.to_string())?;
    let sessions = status
        .sessions
        .ok_or_else(|| format!("{factory}'s status lists sandboxes that do not read"))?;
    let idle = Seconds::try_from(idle.as_secs()).unwrap_or(Seconds::MAX);
    let mut swept = Vec::new();
    for s in sessions {
        let used = uses.get(&s.login).copied().unwrap_or_default();
        if control::life(idle, s.since.timestamp(), used, now) == Life::Lives {
            continue;
        }
        let outcome = match handle.session_save(&s.name).await {
            Ok(saved) if saved.ended => {
                let rescue = (!saved.pushed.is_empty()).then_some(Rescue {
                    branch: saved.branch,
                    pushed: saved.pushed,
                });
                if let Some(r) = &rescue {
                    rescues.keep(factory, &s.login, r.clone());
                }
                Outcome::Saved(rescue)
            }
            Ok(_) => Outcome::Kept("tehas session: saved and not ended".to_owned()),
            Err(e) => Outcome::Kept(e.to_string()),
        };
        swept.push(Swept {
            login: s.login,
            outcome,
        });
    }
    Ok(swept)
}
