//! The queue rule (spec `docs/specs/2026-10-29-millwright-chat.md`): which
//! issues of one factory carry `tehas:next`, and which labels change.
//!
//! Pure functions (AGENTS.md rule 4). The caller reads the factory and
//! GitHub, and applies the changes. The only label this decides is
//! `tehas:next`: the queue only sorts.
//!
//! `fields` puts GitHub's own fields in step on a managed factory's tickets
//! (spec `docs/specs/2026-11-05-ticket-state.md`).

pub mod fields;
mod order;
mod pick;
pub mod pull;

pub use order::{Move, apply, describe, held_back, reconcile, settle};
pub use pick::{Changes, Epic, Item, Order, Pin, State, View, labels, pick};
