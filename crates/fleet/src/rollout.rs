//! One rollout on the host: take the lock, run the steps in order, stop at
//! the first that fails, and let the lock go whatever came of it. What the
//! steps are and how the unit is started are for the parts that build them;
//! this is the frame they run in.

use crate::layout::Layout;
use crate::lock::{self, Holder, Locked};
use crate::run::Runner;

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
}

impl Step {
    pub fn act(what: &str, program: &str, args: &[&str]) -> Step {
        Step::new(what, program, args, false)
    }

    pub fn check(what: &str, program: &str, args: &[&str]) -> Step {
        Step::new(what, program, args, true)
    }

    fn new(what: &str, program: &str, args: &[&str], check: bool) -> Step {
        Step {
            what: what.to_owned(),
            program: program.to_owned(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            check,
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
}

impl Stopped {
    pub fn message(&self) -> String {
        match self {
            Stopped::Lock(l) => l.message(),
            Stopped::Refused { step, why } => format!("{step}: refused: {why}"),
            Stopped::Check { step, why } => format!("{step}: the check failed: {why}"),
        }
    }

    /// The exit code: [`lock::HELD`] when another rollout holds the lock,
    /// 1 for any other stop.
    pub fn code(&self) -> u8 {
        match self {
            Stopped::Lock(l) => l.code(),
            Stopped::Refused { .. } | Stopped::Check { .. } => 1,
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
    let _held = lock::take(layout, holder).map_err(Stopped::Lock)?;
    for step in steps {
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
