//! The queue rule (spec `docs/specs/2026-10-29-millwright-chat.md`): the
//! order one factory's ready issues should start in, which the workshop sends
//! with `tehas order set`.
//!
//! Pure functions (AGENTS.md rule 4). The caller reads the factory and
//! GitHub, and applies the changes. The only label this decides is `epic`
//! (see `epic`).
//!
//! `awaiting` lists what waits for a person's approval, in start order.
//!
//! `milestone` names and numbers a managed factory's releases (spec
//! `docs/specs/2026-11-05-ticket-state.md`, "Milestones").
//!
//! `ticket` is a managed factory's one state per ticket and what each action
//! on it changes (spec `docs/specs/2026-11-05-ticket-state.md`).
//!
//! `line` is the per-pass record of one factory's line, and its table.
//!
//! `epic` says which issue's title marks it an epic, and when industry
//! writes the `epic` label. Epics live here, not in the factory.
//!
//! `blocked` is the one reading of a `tehas:blocked` marker: what holds a
//! ticket and what an epic's comments name as its parts.
//!
//! `fields` puts GitHub's own fields in step on a managed factory's tickets
//! (spec `docs/specs/2026-11-05-ticket-state.md`).
//!
//! `graph` holds the hard edges between issues and says when one more would
//! close a cycle.
//!
//! `release` keeps the three releases of a factory whose milestones
//! industry keeps: current, next and the backlog, Auto release, the refill
//! of an empty next, and the roll after a minor release (spec
//! `docs/specs/2026-11-12-release-target.md`). Obeya plans with the same
//! three.
//!
//! `paths` reads the paths an issue says it changes. `rank` holds an
//! issue whose paths meet running work or an issue ranked ahead of it: the
//! overlap hold lives here, in industry, and not in the factory.
//!
//! `login` says whether two GitHub logins are one account.
//!
//! `stall` learns which issues the dispatcher keeps refusing, so `rank`
//! leaves them out until tehas says why it does not start one.

/// A const text with each `{label::NAME}` replaced, when it is built, by
/// the label of that const of [`ticket`]: a usage, a question or a
/// model's prompt names a label and the word stays in `ticket.rs`.
///
/// ```
/// assert_eq!(queue::fill!("apply `{label::READY}`"), "apply `tehas:ready`");
/// ```
///
/// A placeholder that names no label stops the build:
///
/// ```compile_fail
/// const TEXT: &str = queue::fill!("{label::NOT_A_LABEL}");
/// ```
///
/// So does one written another way, in any case:
///
/// ```compile_fail
/// const TEXT: &str = queue::fill!("{label:READY}");
/// ```
///
/// ```compile_fail
/// const TEXT: &str = queue::fill!("{Label::READY}");
/// ```
///
/// ```compile_fail
/// const TEXT: &str = queue::fill!("{label::READY");
/// ```
#[macro_export]
macro_rules! fill {
    ($text:expr) => {{
        const TEXT: &str = $text;
        const LEN: usize = $crate::ticket::filled_len(TEXT);
        const BYTES: [u8; LEN] = $crate::ticket::filled::<LEN>(TEXT);
        match ::core::str::from_utf8(&BYTES) {
            Ok(s) => s,
            Err(_) => panic!("a filled text is not UTF-8"),
        }
    }};
}

mod awaiting;
mod blocked;
mod budget;
mod epic;
mod fields;
mod graph;
pub mod line;
pub mod login;
pub mod milestone;
mod order;
mod paths;
mod pick;
mod pull;
pub mod release;
mod stall;
pub mod ticket;

pub use awaiting::awaiting;
pub use blocked::{
    Held, Link as BlockedLink, Linked, Links, Note, Reads, Says, held_by, last_marker,
    link_numbers, links, marker, named,
};
pub use budget::{
    Asked, FIELDS_EVERY_SECS, SYNC_FLOOR_SECS, WRITES_PER_PASS, first, may_write, sync_wait,
};
pub use epic::{Read, titled, to_label};
pub use fields::{
    Changes, Fields, Link as FieldsLink, Options, Place, REFUSED_HOLD_SECS, Refused, fields,
    retract, type_of,
};
pub use graph::{Graph, would_cycle};
pub use order::{Move, apply, describe, held_back, reconcile, settle};
pub use paths::{meets, path, paths, shared};
pub use pick::{Epic, Item, Order, Overlap, Picked, Pin, State, Unnamed, View, pick, rank};
pub use pull::{Mark, STATE_LABELS, STATE_MARKS, bare, issue_of, mark, mark_of, wanted, wanted_of};
pub use stall::{Decided, SYNCS, Said, Seen, Stall, Stalls};
