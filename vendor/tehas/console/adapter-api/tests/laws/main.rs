//! The ports' laws run against a component, one module for each handle the
//! adapter's world holds: the probe (`tests/probe`) answers the world from
//! the ports' fakes, and the shim reads it back as the ports' traits.
//! `board` runs the board's laws on two shapes of the probe: one that
//! serves the board, and one that leaves it to the host's `Join`.
//! `copy` holds what the host copies of an answer to its budget, counted
//! by `Counted`, this binary's allocator. `stub` runs the laws against a
//! component that answers nothing: they must break for it, so a passing
//! law above says something about the adapter. `imports` holds the host's
//! check of a component's imports, on the probe and on the components of
//! `tests/imports`. `site` holds the site's own answers (the meter, the
//! marks' names, the markers' text) and the deadline of a view. `minor`
//! holds a component of 3.0.0 and one of 3.1.0 under this host, and
//! `reads` the reads 3.1.0 added to the tickets, blueprints, code host and
//! board.

// The module stands public as the served laws have it, so the helpers
// that one program takes alone are not told dead by the other.
#[path = "../probe/mod.rs"]
pub mod probe;

mod blueprints;
mod board;
mod code_host;
mod code_host_writes;
mod copy;
mod identity;
mod imports;
mod minor;
mod reads;
mod site;
mod stub;
mod ticket_writes;
mod tickets;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

/// The system's allocator, counting on each thread the bytes it holds and
/// the most it held since `copy::peak` last asked.
struct Counted;

thread_local! {
    /// The bytes this thread holds.
    static HELD: Cell<usize> = const { Cell::new(0) };
    /// The most this thread held since the last ask.
    static MOST: Cell<usize> = const { Cell::new(0) };
}

fn grew(by: usize) {
    let _ = HELD.try_with(|held| {
        let now = held.get().saturating_add(by);
        held.set(now);
        let _ = MOST.try_with(|most| most.set(most.get().max(now)));
    });
}

fn shrank(by: usize) {
    let _ = HELD.try_with(|held| held.set(held.get().saturating_sub(by)));
}

/// The bytes this thread holds now, and the most it held since the last
/// call, which starts the next count at what it holds now.
pub(crate) fn held_and_most() -> (usize, usize) {
    let held = HELD.with(Cell::get);
    let most = MOST.with(|most| most.replace(held));
    (held, most)
}

// SAFETY: every call is passed to `System` unchanged, with the layout and
// pointer it was given, so `System`'s guarantees are this allocator's. The
// counts are plain thread locals with const initialisers and no
// destructor: touching them allocates nothing and never reenters.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's guarantees on `layout`, passed on.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            grew(layout.size());
        }
        p
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: as `alloc`.
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            grew(layout.size());
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from `System` through this allocator, with
        // `layout`.
        unsafe { System.dealloc(ptr, layout) };
        shrank(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: as `dealloc`, and the caller's guarantee on `new_size`.
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            shrank(layout.size());
            grew(new_size);
        }
        p
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;
