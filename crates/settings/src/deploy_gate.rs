//! Whether an app may move from the release it runs (the source) to another
//! (the target), judged by the state store's schema alone. Pure: five numbers
//! go in and a verdict comes out (AGENTS.md rule 4). No file, network or
//! clock is read here, and nothing here runs a command.
//!
//! The caller reads everything first. The deploy command parses its
//! arguments, loads the settings, resolves the app and its one factory, reads
//! the target and source declarations from GitHub, asks the machine for the
//! schema `store check` reports, and only then calls [`decide`]; a deploy
//! that is allowed goes on to the upgrade. That machine ask changes nothing,
//! so a refusal still means nothing was written. Do not move the read after
//! the gate: without the number on disk the gate cannot decide.
//!
//! Only the state store's schema is compared, the number `store check`
//! reports. tehas has an analytics store with a schema of its own, and that
//! number is never compared here.
//!
//! The rules, in the order they are asked. The first that holds is the one
//! reason a refusal carries:
//!
//! 1. `MalformedReport`: the store check gave no readable schema. Absent or
//!    unreadable, the answer arrives as `None`; a negative number is judged
//!    malformed where the answer is parsed, before it reaches this gate.
//! 2. `DiskDisagrees`: the schema on disk is not the one the source release
//!    declares. The range rules below compare against the source, so they
//!    mean nothing when the store is not what the source says it is.
//! 3. `ForwardStepTooLarge`: the target is more than one schema ahead of the
//!    source. One step at a time.
//! 4. `BelowAppFloor`: the target is below the app's schema floor, a value
//!    that arrives from the app's settings. A floor of 0 is a floor like any
//!    other, not a sign that there is none.
//! 5. `AboveMinRollbackCeiling`: the target is above the source's
//!    `min_rollback`. Despite its name, `min_rollback` is a ceiling, not a
//!    floor: the source declares the highest schema it lets a deploy go to.
//!    So a release that raises the schema must raise `min_rollback` in its
//!    successor, or this rule blocks that successor.
//!
//! The rules compare and never subtract, so a rollback step does not
//! underflow, and the one addition is checked.

use std::fmt;

/// Why a deploy is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    MalformedReport,
    DiskDisagrees { on_disk: u64, source: u64 },
    ForwardStepTooLarge { target: u64, source: u64 },
    BelowAppFloor { target: u64, floor: u64 },
    AboveMinRollbackCeiling { target: u64, min_rollback: u64 },
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reason::MalformedReport => {
                f.write_str("the store check gave no readable schema for the state store")
            }
            Reason::DiskDisagrees { on_disk, source } => write!(
                f,
                "the state store is at schema {on_disk}, but the running release declares schema {source}"
            ),
            Reason::ForwardStepTooLarge { target, source } => write!(
                f,
                "schema {target} is more than one step ahead of schema {source}"
            ),
            Reason::BelowAppFloor { target, floor } => {
                write!(f, "schema {target} is below the app's schema floor {floor}")
            }
            Reason::AboveMinRollbackCeiling {
                target,
                min_rollback,
            } => write!(
                f,
                "schema {target} is above min-rollback {min_rollback}, the highest schema the running release allows"
            ),
        }
    }
}

/// The verdict. A refusal holds at least one reason, and today exactly one:
/// the first rule that held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gate {
    Allow,
    Refuse { reasons: Vec<Reason> },
}

/// Whether the target release may be deployed over the source. This is the
/// whole approval: nothing else is asked.
pub fn decide(
    target_schema: u64,
    source_schema: u64,
    source_min_rollback: u64,
    schema_on_disk: Option<u64>,
    schema_floor: u64,
) -> Gate {
    match first_reason(
        target_schema,
        source_schema,
        source_min_rollback,
        schema_on_disk,
        schema_floor,
    ) {
        None => Gate::Allow,
        Some(reason) => Gate::Refuse {
            reasons: vec![reason],
        },
    }
}

fn first_reason(
    target: u64,
    source: u64,
    min_rollback: u64,
    on_disk: Option<u64>,
    floor: u64,
) -> Option<Reason> {
    let Some(on_disk) = on_disk else {
        return Some(Reason::MalformedReport);
    };
    if on_disk != source {
        return Some(Reason::DiskDisagrees { on_disk, source });
    }
    // `target > source + 1`, where nothing is above `u64::MAX + 1`.
    if source.checked_add(1).is_some_and(|next| target > next) {
        return Some(Reason::ForwardStepTooLarge { target, source });
    }
    if target < floor {
        return Some(Reason::BelowAppFloor { target, floor });
    }
    if target > min_rollback {
        return Some(Reason::AboveMinRollbackCeiling {
            target,
            min_rollback,
        });
    }
    None
}
