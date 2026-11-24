//! tehas's ports, answered for GitHub: industry's GitHub adapter, grown here
//! in place of the raw calls (plan I4, the bridge decision of #1673).
//! What it answers is tehas-ports' types, never a status, a header or
//! GitHub's own words. A consumer outside the crate names only `blocking`
//! (over any `Site`), the `Handles` a pass makes, its caller's name and,
//! until the adapter reads a change whole, the engineer's `Interim`; the
//! rest stays private.
//!
//! The foundation (I4, slice 2):
//! - `site`: `GitHub`, the `Site` of one project, its meter and the
//!   `Setup` it is wired into, alone or as the code host of a split.
//! - `bridge`: `blocking`, the one way an async caller reaches a handle,
//!   and `Pass`, which makes a pass's handles.
//! - `wire`: one request out, live, recorded or played back, bounded by
//!   the pass's deadline.
//! - `outcome`: GitHub's answers as `Outcome`.
//! - `pools`: which budgets a request draws on.
//! - `tokens`: `Tokens`, a `TokenStore` in memory.
//! - `keyring`: `Keyring`, people's credentials and given tokens.
//! - `identity`: the identity handle, with the factory's tokens.
//! - `replay`: the recorder and the player of the adapter's tests.
//! - `callers`: the names the meter counts callers under.
//! - `words`: the label of each of tehas's marks and how each marker is
//!   written (slice 1).
//!
//! Slice 3: `ledger`, the file `Ledger` of one trust domain; `notices`, its
//! one-line notices; `health`, the watch over both.
//!
//! Slice 9: `board`, the joined reads (`Board`) on slices 4 and 5's
//! handle and mappings, and `board_cache`, what it keeps between reads.
//! No route reaches it yet: the wiring gives `Site::board` its handle.
//!
//! Slice 7, the engineer first: `blocking` and `Handles` for a consumer,
//! and `Interim`, the engineer's old REST reads behind the code host and
//! tickets ports. It goes once the adapter's code host answers `change`
//! and a filter of bodies, the scoring's two reads, which slice 4 left
//! `Refused(Unsupported)` until slice 5's marker reader.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no production caller yet: the consumers move onto the ports later in I4"
    )
)]

mod blueprint_writes;
mod edit_writes;
mod link_writes;
mod blueprints;
// The board and the cache of its reads (slice 9).
mod board;
mod board_cache;
mod bridge;
mod callers;
mod code_host;
mod identity;
mod issue_reads;
mod keyring;
// The reader of markers; legacy's 1.0 project markers read through it
// (slice 5b).
pub(crate) mod marker_text;
// The writer of markers, the reader's inverse, and the writes of the
// tickets and blueprints ports (slice 8).
mod marker_write;
mod outcome;
mod pools;
mod replay;
mod site;
mod ticket_writes;
mod tickets;
mod tokens;
mod wire;
// `legacy` reads labels and the blocked marker's word through it (slice 6).
pub(crate) mod words;
// No caller until a consumer is wired to the ledger, its health and its
// notices (I4, slice 13).
mod health;
mod ledger;
mod notices;

// The engineer's old GitHub path behind the ports (I4 slice 7), until the
// adapter's code host reads a change whole and a filter of bodies.
mod interim;

#[cfg(test)]
mod tests;

pub(crate) use wire::Fault;

// What a consumer outside this crate names (I4 slice 7, the engineer
// first): the one way into the ports, the handles a pass makes, and the
// consumers' callers.
pub use bridge::{Handles, blocking_on as blocking};
pub use callers::ENGINEER;
pub use interim::Interim;
