//! Kani proofs of the graph core (tehas-app/tehas-industry#1412), for every
//! graph of up to six issues and not a sample: a place without an edge is an
//! issue that is not there. [`Core`] is the same code for each size, and the
//! queue runs it with [`super::MOST`].
//!
//! The first two proofs say what [`Core::new`] makes of the edges: the least
//! relation that holds them and goes on from one to the next, which is "waits
//! on, directly or through others". The rest are about any relation that goes on
//! so, [`any_core`], and with it about every core there can be. None of them has
//! to work the closure out anew, which is what costs a solver its time.
//!
//! The numbers are the invariants of the epic, tehas-app/tehas-industry#1406.
//! Proved here are I2 and I5, and what I6 and I8 ask of the core. That a
//! ranked issue can start (I1), the cycle that `would_cycle` names (I6) and
//! the one ask for each group (I8) are about maps and lists around the core:
//! the property tests hold those. Compiled only under the verifier.

use super::Core;
use crate::pick::Standing;

const N: usize = 6;

type Edges = [[bool; N]; N];

fn any_place() -> usize {
    let at = kani::any::<usize>();
    kani::assume(at < N);
    at
}

/// Whether what waits on a place waits on all that this one waits on.
fn goes_on(reach: &Edges) -> bool {
    let mut all = true;
    for a in 0..N {
        for b in 0..N {
            for c in 0..N {
                all &= !(reach[a][b] && reach[b][c]) || reach[a][c];
            }
        }
    }
    all
}

/// Any core there can be, and by the first two proofs no more is asked of one.
fn any_core() -> Core<N> {
    let reach: Edges = kani::any();
    kani::assume(goes_on(&reach));
    Core { reach }
}

/// The core holds every edge and goes on: a way through others is found, however
/// long it is, and with it every cycle.
#[kani::proof]
#[kani::unwind(7)]
#[kani::solver(kissat)]
fn every_way_is_found() {
    let edges: Edges = kani::any();
    let core = Core::new(edges);
    let (a, b, c) = (any_place(), any_place(), any_place());
    assert!(!edges[a][b] || core.reaches(a, b));
    assert!(!(core.reaches(a, b) && core.reaches(b, c)) || core.reaches(a, c));
}

/// The core makes no way up: whatever relation holds the edges and goes on holds
/// all that the core says.
#[kani::proof]
#[kani::unwind(7)]
#[kani::solver(kissat)]
fn no_way_is_made_up() {
    let other = any_core();
    let edges: Edges = kani::any();
    for a in 0..N {
        for b in 0..N {
            kani::assume(!edges[a][b] || other.reach[a][b]);
        }
    }
    let core = Core::new(edges);
    let (a, b) = (any_place(), any_place());
    assert!(!core.reaches(a, b) || other.reaches(a, b));
}

/// I5: a blocker has the best rank among its own and those of all that wait
/// on it: none of them has a better one, and one of them has this one.
#[kani::proof]
#[kani::unwind(7)]
#[kani::solver(kissat)]
fn a_blocker_has_the_best_rank_of_what_waits_on_it() {
    let core = any_core();
    let ranks: [Option<u32>; N] = kani::any();
    let on = any_place();
    let got = core.inherited(&ranks)[on];
    let counts = |from: usize| from == on || core.reaches(from, on);
    let from = any_place();
    if counts(from)
        && let Some(rank) = ranks[from]
    {
        assert!(got.is_some_and(|got| got <= rank));
    }
    if got.is_some() {
        assert!((0..N).any(|from| counts(from) && ranks[from] == got));
    }
}

/// I2: a blocker stands before what waits on it, by the order that sorts the
/// ranking, whatever their own places are. Only an issue that waits on a
/// cycle, or is on one, can stand before what it waits on.
#[kani::proof]
#[kani::unwind(7)]
#[kani::solver(kissat)]
fn a_blocker_stands_before_what_waits_on_it() {
    let core = any_core();
    let own: [u32; N] = kani::any();
    let best = core.inherited(&own.map(Some));
    let (from, on) = (any_place(), any_place());
    kani::assume(core.reaches(from, on));
    kani::assume((0..N).all(|at| !(core.reaches(from, at) && core.on_cycle(at))));
    let standing = |at: usize| Standing {
        best: best[at].unwrap(),
        waits_on: core.count(at),
        own: own[at],
    };
    assert!(standing(on) < standing(from));
}

/// I6, the rule: one more edge closes a cycle exactly when it is from a place
/// to itself or there is a way back already. Without one, who is on a cycle
/// stays as it was. The edges here are all the ways that stood before, which have
/// the same core as the edges that made them.
#[kani::proof]
#[kani::unwind(7)]
#[kani::solver(kissat)]
fn an_edge_closes_a_cycle_only_where_a_way_leads_back() {
    let before = any_core();
    let (from, on, at) = (any_place(), any_place(), any_place());
    let closes = from == on || before.reaches(on, from);
    let mut edges = before.reach;
    edges[from][on] = true;
    let after = Core::new(edges);
    assert!(after.same_cycle(from, on) == closes);
    if !closes {
        assert!(after.on_cycle(at) == before.on_cycle(at));
    }
}

/// I8, what one ask for each group rests on: to wait on each other holds both
/// ways and goes on from one to the next. So a place on a cycle is in one
/// group alone, and any place of the group tells whether another is in it.
#[kani::proof]
#[kani::unwind(7)]
#[kani::solver(kissat)]
fn each_place_on_a_cycle_is_in_one_group() {
    let core = any_core();
    let (a, b, c) = (any_place(), any_place(), any_place());
    assert!(core.same_cycle(a, a) == core.on_cycle(a));
    assert!(core.same_cycle(a, b) == core.same_cycle(b, a));
    if core.same_cycle(a, b) {
        assert!(core.on_cycle(a));
        assert!(core.same_cycle(a, c) == core.same_cycle(b, c));
    }
}
