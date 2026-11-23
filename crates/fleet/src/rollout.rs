//! One rollout on the host: take the lock, run the steps in order, stop at
//! the first that fails, and let the lock go whatever came of it. What the
//! steps are and how the unit is started are for the parts that build them;
//! this is the frame they run in.
//!
//! Before each step that starts something new the run asks whether its
//! approval still holds. An expired ticket and a ticket voided by
//! `industry-fleet unlock` both fail that question, so both stop the run
//! the same way: before the next such step, never in the middle of one.
//! A step marked [`Step::within`] finishes what the step before it began,
//! such as the undrain after a drain, so no stop falls before it and no
//! factory is left drained by one.
//!
//! The frame is this file. The parts around it are private modules of
//! their own, named through this one, so a caller asks one module about a
//! rollout: the lock it holds (`take`, `Holder`, `Locked`), the unit the
//! laptop starts it as (`start`, `unit_argv`), and the laptop's `unlock`
//! and `status` of it over `ssh` (`unlock_on_host`, `status`; the host
//! side of both is `crate::unlock`).

use crate::lock;
use crate::run::Runner;
use provision::layout::Layout;

pub use crate::control::{Answer, status, unlock_on_host};
pub use crate::lock::{HELD, Held, Holder, LOCK, Locked, inspect, take, unit};
pub use crate::unit::{UnitError, start, unit_argv, unit_name};

/// One command of a rollout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// What it does, in a few words, for the log and for a failure.
    pub what: String,
    pub program: String,
    pub args: Vec<String>,
    /// A check looks and changes nothing: it confirms the steps before it
    /// did what they should.
    pub check: bool,
    /// It finishes what the step before it began, so the run never stops
    /// before it: the approval is not asked about again until after it.
    pub within: bool,
}

impl Step {
    pub fn act(what: &str, program: &str, args: &[&str]) -> Step {
        Step::new(what, program, args, false)
    }

    pub fn check(what: &str, program: &str, args: &[&str]) -> Step {
        Step::new(what, program, args, true)
    }

    /// This step, as one that finishes the step before it: a cancelled
    /// run still runs it.
    pub fn within(mut self) -> Step {
        self.within = true;
        self
    }

    fn new(what: &str, program: &str, args: &[&str], check: bool) -> Step {
        Step {
            what: what.to_owned(),
            program: program.to_owned(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            check,
            within: false,
        }
    }
}

/// Why a rollout stopped before its end.
#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    /// The lock was not taken: nothing ran.
    Lock(Locked),
    /// A step that acts could not run, or the host refused it.
    Refused { step: String, why: String },
    /// A check found the work not done.
    Check { step: String, why: String },
    /// The approval stopped holding: it expired, or an unlock voided it.
    /// The run stopped between steps. `done` ran to the end, `left` never
    /// started.
    Cancelled {
        why: String,
        done: Vec<String>,
        left: Vec<String>,
    },
}

impl Stopped {
    pub fn message(&self) -> String {
        match self {
            Stopped::Lock(l) => l.message(),
            Stopped::Refused { step, why } => format!("{step}: refused: {why}"),
            Stopped::Check { step, why } => format!("{step}: the check failed: {why}"),
            Stopped::Cancelled { why, done, left } => {
                let list = |l: &[String]| {
                    if l.is_empty() {
                        "nothing".to_owned()
                    } else {
                        l.join("; ")
                    }
                };
                format!(
                    "stopped between steps, nothing cut short: {why}. Done: {}. Not done: {}",
                    list(done),
                    list(left)
                )
            }
        }
    }

    /// The exit code: [`lock::HELD`] when another rollout holds the lock,
    /// 1 for any other stop.
    pub fn code(&self) -> u8 {
        match self {
            Stopped::Lock(l) => l.code(),
            Stopped::Refused { .. } | Stopped::Check { .. } | Stopped::Cancelled { .. } => 1,
        }
    }
}

/// Run `steps` under `holder`'s lock. The lock is taken before the first
/// step and held until this returns, on every path: it is a file that
/// drops when this function ends, and the kernel releases it then.
pub fn run<R: Runner>(
    runner: &R,
    layout: &Layout,
    holder: &Holder,
    steps: &[Step],
    say: &mut impl FnMut(&str),
) -> Result<(), Stopped> {
    run_while(runner, layout, holder, steps, &mut || Ok(()), say)
}

/// [`run`], asking `holds` before the first step and before every step
/// not marked [`Step::within`]. When it answers no, the run stops there
/// with [`Stopped::Cancelled`]: the step running has ended, nothing is
/// killed, and the lock goes as on any other stop.
pub fn run_while<R: Runner>(
    runner: &R,
    layout: &Layout,
    holder: &Holder,
    steps: &[Step],
    holds: &mut impl FnMut() -> Result<(), String>,
    say: &mut impl FnMut(&str),
) -> Result<(), Stopped> {
    let _held = lock::take(layout, holder).map_err(Stopped::Lock)?;
    for (n, step) in steps.iter().enumerate() {
        if !step.within
            && let Err(why) = holds()
        {
            let names = |s: &[Step]| s.iter().map(|s| s.what.clone()).collect();
            return Err(Stopped::Cancelled {
                why,
                done: names(&steps[..n]),
                left: names(&steps[n..]),
            });
        }
        say(&step.what);
        let stop = |why: String| {
            let what = step.what.clone();
            if step.check {
                Stopped::Check { step: what, why }
            } else {
                Stopped::Refused { step: what, why }
            }
        };
        let out = runner
            .run(&step.program, &step.args)
            .map_err(|e| stop(e.to_string()))?;
        if !out.ok() {
            return Err(stop(out.failure()));
        }
    }
    Ok(())
}
