//! The host side of the adapter's world, `tehas:adapter@2.0.0`, written
//! from `console/ports` into `api/adapter/adapter.wit` by `cargo xtask
//! adapter-wit` (docs/specs/2026-11-25-plugins-2.0.0-operator.md, 10.2),
//! and the caller's side of the adapter host's sockets (10.6).
//!
//! - `bindings`: what wasmtime generates from the WIT.
//! - `blobs`: `blobs.read`, the files the write call in flight was given,
//!   each checked against its sum before the adapter reads it.
//! - `child`: the caller's starter of a child host, `tehas-adapter
//!   --child`, for the moments no adapter host runs (DS4 3.2).
//! - `cross`: each port type to the world's and back, every answer held to
//!   the ports' rules on the way in.
//! - `direct`: the lender of a caller on the direct path: it lends what
//!   the caller's lender lends and names the entry's hosts, asked of
//!   the system's resolver per call.
//! - `imports`: the check the host's loader runs on a component's imports
//!   before it is instantiated; the loader joins with the adapter host
//!   (#3339).
//! - `shim`: the ports' `Site` and its handles over one pass's instance of
//!   an adapter, and the view with a deadline `Site::until` makes.
//! - `frame`: the wire profile, version 1 (10.2): a pure codec over bytes,
//!   owned here so the host and the callers share one protocol owner.
//! - `sockets`: the five sockets and the port-set table (10.5), owned here
//!   for the same reason; the host binds them.
//! - `caller`: the caller's side of a socket: the frames this end sends
//!   and reads, with the host's questions answered as 10.2 asks.
//! - `typed`: a call's arguments and answer as the profile's items, in the
//!   ports' own shapes.
//! - `site`: `tehas_ports::Site` over the adapter host's local socket
//!   (10.6): the callers take their ports from the operator's adapter
//!   (#3325).
//! - `serve`: the host's side of a caller socket, answered from any
//!   `tehas_ports::Site`: the adapter host's shim, or the ports' fake in a
//!   test.
//! - `operator`: where each program takes its `Site`: the operator's
//!   socket directory, and its caller socket in it.
//! - `http`: `http.request`, the host function an adapter reaches the
//!   network by, in `api/adapter/http.wit`.
//! - `lend`: the tokens core lends the host with each port call (10.4),
//!   the gate's keys while that call is in flight.
//! - `words`: the words that travel on the wire, owned by the caller's
//!   half and re-exported by `http::wire`.
//!
//! The `component` feature, on by default, holds the runtime half: the
//! bindings, blobs, the crossing, the import check, the shim and the
//! request gate. A caller links with `default-features = false`.
//!
//! The laws of the WIT are in `tests/wit_laws.rs`; the ports' laws, run
//! through a component, in `tests/laws`, a module for each handle; the
//! import check's in `tests/laws/imports.rs`; the caller's in
//! `tests/caller_laws.rs`.

// The component runtime half, gated as one feature: a caller links with
// `default-features = false` and takes the rest.
#[cfg(feature = "component")]
pub mod bindings;
#[cfg(feature = "component")]
pub mod blobs;
pub mod caller;
pub mod child;
#[cfg(feature = "component")]
pub mod cross;
pub mod direct;
pub mod frame;
// The holder of the direct path's token, beside the direct lender: it
// holds the ask, the say and the clock the program hands in, and nothing
// of who mints.
pub mod holder;
// The fuzz bodies of #3352, for the workspace in ../../fuzz, and the
// fixed corpora that run as unit tests at the foot of src/fuzz.rs. A
// build for shipping leaves them out.
pub mod credential;
#[cfg(all(feature = "component", any(feature = "fuzzing", test)))]
#[doc(hidden)]
pub mod fuzz;
#[cfg(feature = "component")]
pub mod http;
#[cfg(feature = "component")]
pub mod imports;
pub mod lend;
pub mod minor;
pub mod names;
pub mod operator;
pub mod record;
mod room;
mod scopes;
pub mod serve;
#[cfg(feature = "component")]
pub mod shim;
pub mod site;
pub mod sockets;
pub mod stamp;
pub mod typed;
pub mod words;

/// What an actor may ask of a handle, as the host rules it on every
/// socket: a caller that holds the host's rule before it asks (the forge
/// supervisor) asks it here.
pub use scopes::may;
#[cfg(feature = "component")]
pub use shim::Adapter;

use tehas_ports::{Facts, Got, Named, Outcome, ProjectId, Unread};

/// The version of the adapter's world, `tehas:adapter`, which every import
/// of its package carries. It stands outside the component half: the
/// client of a container says it too.
pub const VERSION: &str = "3.1.0";

/// The refusal of a write whose project's id is not the one on record
/// (#3437), as the ports' `laws::pin` name it: a record that could not be
/// read refuses so too.
pub const PIN_REFUSED: Outcome = Outcome::Unread(Unread::Inconsistent);

/// What an answer of names a reader keeps: each name's `at + len` stands
/// inside `text`, at a byte the text splits at, at or after the last
/// name's end, so the batch is in order and none overlaps the next. One
/// name past the rule is the whole answer's fault: an answer that
/// miscounts its own text is trusted nowhere in it. The shim and the
/// caller's site hold it alike, so it stands outside the component half.
pub(crate) fn kept(names: Vec<Named>, text: &str) -> Got<Vec<Named>> {
    let mut last = 0usize;
    for n in &names {
        let at = usize::try_from(n.at).unwrap_or(usize::MAX);
        let Some(end) = at.checked_add(usize::try_from(n.len).unwrap_or(usize::MAX)) else {
            return Err(MALFORMED);
        };
        if end > text.len()
            || at < last
            || !text.is_char_boundary(at)
            || !text.is_char_boundary(end)
        {
            return Err(MALFORMED);
        }
        last = end;
    }
    Ok(names)
}

/// An answer that does not read: the ports' own failing-closed end.
const MALFORMED: Outcome = Outcome::Unread(Unread::Malformed);

/// The pin's one rule, held by the shim and by the caller's site alike: a
/// write, or a push remote, goes only where the project's id `facts` give
/// is `id`, the one on record. A caller that asks the facts itself, the
/// forge supervisor, holds its writes to it here.
pub fn pin_holds(id: &ProjectId, facts: &Facts) -> Got<()> {
    if facts.id.as_ref() == Some(id) {
        Ok(())
    } else {
        Err(PIN_REFUSED)
    }
}
