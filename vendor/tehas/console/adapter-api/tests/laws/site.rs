//! The site's own answers, run against a component: `realms`, `meter`,
//! `mark-name` and `marker-text` cross the probe (`tests/probe`) to the
//! ports' fake and back, and `Site::until` is the host's, answered by the
//! shim and never asked of the adapter (10.2). The marks' laws are the
//! ones `console/ports/tests/laws.rs` runs on the fake, unchanged.

use std::sync::Arc;

use crate::probe::{self, Lie};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.site");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

fn ours() -> [Mark; 1] {
    [Mark::Project(MarkName::new("bug").unwrap())]
}

/// What a call past its deadline answers.
const TIMEOUT: Outcome = Outcome::Unavailable {
    why: Passing::Timeout,
    sent: Sent::No,
};

/// A time long gone.
fn gone() -> At {
    At::new(1)
}

/// A time an hour from now, by the host's clock.
fn later() -> At {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    At::new(i64::try_from(now).unwrap() + 3600)
}

/// The calls the fake answered, all callers, ports and pools.
fn calls(site: &dyn Site) -> u32 {
    site.meter().iter().map(|r| r.calls).sum()
}

#[test]
fn marks_every_mark_names_a_word() {
    let w = World::same_item();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    ok(laws::marks::every_mark_names_a_word(&adapter, &ours()));
    for m in laws::marks::factory_marks().iter().chain(&ours()) {
        assert_eq!(
            adapter.mark_name(m),
            FakeSite::new(&w).mark_name(m),
            "{m:?} names the fake's word through the component"
        );
    }
}

/// The law writes the cite through the component's `blueprint-writes`
/// and reads it back through the `blueprints` beside it, and the name it
/// must read back is the one the component gives.
#[test]
fn marks_a_cited_mark_reads_back_as_its_name() {
    for w in [World::same_item(), World::new()] {
        let no = match w.key(1) {
            TicketKey::Number(_) => 1,
            TicketKey::Key(_) => 101,
        };
        let w = w.blueprint(no, |b| b.title("a plan"));
        let fake = FakeSite::new(&w);
        let adapter = probe::adapter(fake.clone(), Lie::None);
        let mut h = adapter.blueprint_writes(&full(), C).unwrap();
        for m in laws::marks::factory_marks().iter().chain(&ours()) {
            ok(laws::marks::a_cited_mark_reads_back_as_its_name(
                &adapter,
                h.as_mut(),
                BlueprintNo::new(no).unwrap(),
                m,
            ));
        }
    }
}

#[test]
fn an_unknown_mark_and_an_unwritable_marker_name_nothing() {
    let w = World::same_item();
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    assert_eq!(adapter.mark_name(&Mark::Unknown), "");
    let writable = Marker::HoldCleared;
    assert!(writable.writable());
    assert_eq!(
        adapter.marker_text(&writable),
        FakeSite::new(&w).marker_text(&writable),
        "a writable marker's text crosses the component"
    );
    assert!(!adapter.marker_text(&writable).is_empty());
    let unreadable = Marker::Unreadable {
        kind: MarkerKind::Blocked,
    };
    assert!(!unreadable.writable());
    assert_eq!(adapter.marker_text(&unreadable), "");
}

/// The meter crosses the component whole: after n calls of a caller's
/// handle, its rows sum to n calls, and they are the fake's rows.
#[test]
fn meter_sums_the_calls_made_through_the_component() {
    let w = World::same_item().ticket(1, |t| t.title("first"));
    let fake = FakeSite::new(&w);
    let adapter = probe::adapter(fake.clone(), Lie::None);
    assert!(adapter.meter().is_empty(), "no call, no row");
    let mut h = adapter.tickets(&full(), C).unwrap();
    let n = 5;
    for _ in 0..n {
        h.count(&Filter::default()).unwrap();
    }
    let rows = adapter.meter();
    let mine: u32 = rows
        .iter()
        .filter(|r| r.caller == C && r.port == PortName::Tickets)
        .map(|r| r.calls)
        .sum();
    assert_eq!(mine, n, "{rows:?}");
    assert_eq!(rows, fake.meter(), "the fake's rows, read back whole");
    let view = adapter.until(later());
    assert_eq!(view.meter(), rows, "a view shares its site's meter");
}

#[test]
fn a_call_past_until_answers_timeout_without_a_request() {
    let w = World::same_item().ticket(1, |t| t.title("first"));
    let fake = FakeSite::new(&w);
    let adapter = probe::adapter(fake.clone(), Lie::None);
    let mut before = adapter.tickets(&full(), C).unwrap();
    let view = adapter.until(gone());
    let mut h = view.tickets(&full(), C).unwrap();
    let sent = calls(&fake);
    assert_eq!(h.count(&Filter::default()), Err(TIMEOUT));
    let key = w.key(1);
    let several = h.several(std::slice::from_ref(&key));
    assert_eq!(several, vec![(key, Err(TIMEOUT))], "each key times out");
    let mut i = view.identity(&full(), C).unwrap();
    assert_eq!(i.me().map(|_| ()), Err(TIMEOUT));
    assert_eq!(i.token(Scope::Full).map(|_| ()), Err(TIMEOUT));
    assert_eq!(calls(&fake), sent, "nothing reached the fake");
    assert!(
        before.count(&Filter::default()).is_ok(),
        "a handle made before the view keeps its own deadline"
    );
    assert_eq!(calls(&fake), sent + 1);
    let mut live = adapter.until(later()).tickets(&full(), C).unwrap();
    assert!(
        live.count(&Filter::default()).is_ok(),
        "before until, it asks"
    );
}

#[test]
fn a_view_of_a_view_keeps_the_earlier_deadline() {
    let w = World::same_item();
    let adapter = Arc::new(probe::adapter(FakeSite::new(&w), Lie::None));
    for view in [
        adapter.until(later()).until(gone()),
        adapter.until(gone()).until(later()),
    ] {
        let mut h = view.tickets(&full(), C).unwrap();
        assert_eq!(h.count(&Filter::default()), Err(TIMEOUT));
    }
}
