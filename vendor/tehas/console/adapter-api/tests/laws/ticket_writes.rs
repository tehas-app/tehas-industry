//! The ports' laws of the tickets port's writes, run against a component:
//! the probe answers the world's `ticket-writes` resource from the ports'
//! fakes, and the shim reads it back as `tehas_ports::TicketWrites`. Each
//! law is the one `console/ports/tests/laws.rs` runs on the fake,
//! unchanged, with its fixtures. The write handle stands beside the read
//! handle the site opened for the same actor and caller, so a law that
//! writes and reads back proves the pairing too.

use crate::probe::{self, Lie};
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.adapter.writes");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn ok(law: laws::Law) {
    if let Err(e) = law {
        panic!("{}: {}", e.law, e.what);
    }
}

/// Each law that reads an item runs in both setups.
fn both() -> [World; 2] {
    [World::same_item(), World::split()]
}

type Adapter = tehas_adapter_api::Adapter<probe::Host>;

/// A tickets write handle through the probe, over the fake of `w`, as `by`.
fn through(w: &World, by: Actor) -> (Adapter, Box<dyn TicketWrites + Send>) {
    let adapter = probe::adapter(FakeSite::new(w), Lie::None);
    let h = adapter.ticket_writes(&by, C).unwrap();
    (adapter, h)
}

#[test]
fn writes_removing_an_absent_mark_is_done() {
    for w in both() {
        let w = w.ticket(1, |t| t.title("a ticket").mark(Mark::Epic));
        let (_a, mut h) = through(&w, full());
        ok(laws::tickets::removing_an_absent_mark_is_done(
            h.as_mut(),
            &w.key(1),
            &Mark::State(State::Running),
        ));
    }
}

#[test]
fn writes_closing_a_closed_ticket_is_done() {
    for w in both() {
        let w = w.ticket(1, |t| t.title("done").closed(CloseReason::Done));
        let (_a, mut h) = through(&w, full());
        ok(laws::tickets::closing_a_closed_ticket_is_done(
            h.as_mut(),
            &w.key(1),
            &CloseReason::NotPlanned,
        ));
    }
}

#[test]
fn writes_a_part_of_another_parent_is_refused() {
    for w in both() {
        let w = w
            .ticket(3, |t| t.title("a part"))
            .ticket(2, |t| t.title("another whole"));
        let k3 = w.key(3);
        let w = w.ticket(1, |t| t.title("the whole").part(k3.clone()));
        let (_a, mut h) = through(&w, full());
        ok(laws::tickets::a_part_of_another_parent_is_refused(
            h.as_mut(),
            &w.key(1),
            &w.key(2),
            &k3,
        ));
    }
}

#[test]
fn writes_an_account_that_cannot_be_assigned_is_refused() {
    for w in both() {
        let w = w
            .with_account("mallory", AccountKind::Person, Standing::None)
            .ticket(1, |t| t.title("a ticket"));
        let (_a, mut h) = through(&w, full());
        ok(
            laws::tickets::an_account_that_cannot_be_assigned_is_refused(
                h.as_mut(),
                &w.key(1),
                &AccountId::new("id-mallory"),
            ),
        );
    }
}

#[test]
fn marks_prepare_one_makes_the_mark_held() {
    for w in both() {
        let (_a, mut h) = through(&w, full());
        ok(laws::marks::prepare_one_makes_the_mark_held(
            h.as_mut(),
            &Mark::State(State::Escalated),
        ));
        let others = h.marks(ALL_MAX).unwrap().into_items();
        assert_eq!(others.len(), 1, "one mark made, not every one: {others:?}");
    }
}

#[test]
fn scopes_a_cycle_marks_and_closes_no_ticket() {
    for scope in [Scope::Cycle, Scope::CycleMerge] {
        for w in both() {
            let on = Mark::State(State::Running);
            let off = Mark::State(State::Question);
            let w = w.ticket(1, |t| t.title("work").mark(on.clone()));
            let marked = NewTicket {
                marks: vec![off.clone()],
                title: "t".into(),
                text: Body::Text(String::new()),
                markers: vec![],
                kind: None,
                priority: Priority::Normal,
                target: None,
                parent: None,
            };
            let site = FakeSite::new(&w);
            let (_a, mut h) = through(&w, Actor::Ours(scope));
            ok(laws::scopes::a_cycle_marks_and_closes_no_ticket(
                h.as_mut(),
                &w.key(1),
                &on,
                &off,
                &marked,
            ));
            // A handle that allows too much breaks it.
            let mut wide = site.ticket_writes(&full(), C).unwrap();
            let e = laws::scopes::a_cycle_marks_and_closes_no_ticket(
                wide.as_mut(),
                &w.key(1),
                &on,
                &off,
                &marked,
            )
            .unwrap_err();
            assert_eq!(e.law, "scopes::a_cycle_marks_and_closes_no_ticket");
        }
    }
}

#[test]
fn writes_a_write_is_idempotent_by_its_inputs() {
    let w = World::new();
    let site = FakeSite::new(&w);
    let adapter = probe::adapter(FakeSite::new(&w), Lie::None);
    let mut writer = Writer {
        tickets: adapter.ticket_writes(&full(), C).unwrap(),
        blueprints: site.blueprint_writes(&full(), C).unwrap(),
        code_host: site.code_host_writes(&full(), C).unwrap(),
    };
    let writes = [
        Write::Prepare,
        Write::EnsureMark(MarkSpec {
            name: MarkName::new("area: docs").unwrap(),
            colour: Colour::new("0e8a16").ok(),
            about: None,
        }),
    ];
    for write in &writes {
        ok(laws::writes::a_write_is_idempotent_by_its_inputs(
            &mut writer,
            write,
            &NoBlobs,
            || w.held(),
        ));
    }
    // A write sent once only is no write the law takes.
    let note = Write::TicketNote {
        ticket: w.key(1),
        body: Body::Text("hello".into()),
        markers: vec![],
    };
    let e = laws::writes::a_write_is_idempotent_by_its_inputs(&mut writer, &note, &NoBlobs, || {
        w.held()
    })
    .unwrap_err();
    assert_eq!(e.law, "writes::a_write_is_idempotent_by_its_inputs");
}

/// A step of these parts, with no markers.
fn step(note: Option<&str>, unmark: &[Mark], mark: &[Mark], close: Option<CloseReason>) -> Step {
    Step {
        note: note.map(str::to_string),
        markers: vec![],
        unmark: unmark.to_vec(),
        mark: mark.to_vec(),
        close,
    }
}

/// Nothing applied, stopped at `part` with `why`, and nothing posted.
fn stopped_at(part: StepPart, why: Outcome) -> (Applied<StepPart>, Option<Posted<CommentId>>) {
    let mut applied = Applied::default();
    applied.stopped = Some((part, why));
    (applied, None)
}

/// A port's report of `calls` calls that answered `outcome`.
fn report(outcome: Outcome, calls: u32) -> Report {
    let mut r = Report::new(PortName::Tickets, outcome);
    r.calls = calls;
    r
}

#[test]
fn a_trap_stops_a_step_at_its_first_part_and_is_the_ports_failure() {
    let trapped = tehas_adapter_api::shim::TRAPPED;
    let w = World::new().ticket(1, |t| t.title("a").mark(Mark::Epic));
    let adapter = probe::adapter(FakeSite::new(&w), Lie::Trap);
    let mut h = adapter.ticket_writes(&full(), C).unwrap();
    let k = w.key(1);
    let running = Mark::State(State::Running);
    // A step with a note stops at the note: the one part that is not
    // idempotent holds the `Maybe`.
    let noted = step(
        Some("a note"),
        std::slice::from_ref(&Mark::Epic),
        std::slice::from_ref(&running),
        Some(CloseReason::Done),
    );
    assert_eq!(
        h.apply(&k, &noted),
        stopped_at(StepPart::Note, trapped.clone())
    );
    // A step of marks alone stops at its first unmark.
    let marks = step(None, &[Mark::Epic], std::slice::from_ref(&running), None);
    assert_eq!(
        h.apply(&k, &marks),
        stopped_at(StepPart::Unmark(Mark::Epic), trapped.clone())
    );
    assert_eq!(h.mark(&k, &running), Err(trapped.clone()));
    assert_eq!(h.count(&Filter::default()), Err(trapped.clone()));
    // Each trap is counted, the read's by the read handle, first, and the
    // writes' by the write resource, after it.
    assert_eq!(
        h.take_reports().unwrap(),
        vec![report(trapped.clone(), 1), report(trapped, 3)]
    );
    assert_eq!(h.take_reports().unwrap(), vec![], "a report is taken once");
}

#[test]
fn a_step_that_fails_applies_nothing_and_stops_at_the_first_part_asked() {
    let trapped = tehas_adapter_api::shim::TRAPPED;
    let w = World::new().ticket(1, |t| t.title("a"));
    let adapter = probe::adapter(FakeSite::new(&w), Lie::Trap);
    let mut h = adapter.ticket_writes(&full(), C).unwrap();
    let k = w.key(1);
    let running = Mark::State(State::Running);
    let cases = [
        (
            Step {
                markers: vec![Marker::HoldCleared],
                close: Some(CloseReason::Done),
                ..Step::default()
            },
            StepPart::Note,
        ),
        (
            step(None, &[Mark::Epic], &[], Some(CloseReason::Done)),
            StepPart::Unmark(Mark::Epic),
        ),
        (
            step(
                None,
                &[],
                &[running.clone(), Mark::Epic],
                Some(CloseReason::Done),
            ),
            StepPart::Mark(running),
        ),
        (
            step(None, &[], &[], Some(CloseReason::NotPlanned)),
            StepPart::Close,
        ),
    ];
    for (asked, first) in &cases {
        assert_eq!(
            h.apply(&k, asked),
            stopped_at(first.clone(), trapped.clone()),
            "{asked:?}"
        );
    }
    assert_eq!(h.take_reports().unwrap(), vec![report(trapped, 4)]);
}

/// The shim's answer, where the ports' faulty fake stops an empty step at
/// `Close`: no part was asked, so none stopped it, and the trap is in the
/// reports alone.
#[test]
fn an_empty_step_that_traps_is_done_empty_and_stopped_at_nothing() {
    let trapped = tehas_adapter_api::shim::TRAPPED;
    let w = World::new().ticket(1, |t| t.title("a"));
    let adapter = probe::adapter(FakeSite::new(&w), Lie::Trap);
    let mut h = adapter.ticket_writes(&full(), C).unwrap();
    assert_eq!(
        h.apply(&w.key(1), &Step::default()),
        (Applied::default(), None)
    );
    assert_eq!(h.take_reports().unwrap(), vec![report(trapped, 1)]);
}

#[test]
fn the_write_and_its_read_handle_are_opened_for_the_same_actor_and_caller() {
    const PAIRED: Caller = Caller::new("test.adapter.paired");
    let by = Actor::Ours(Scope::Cycle);
    for w in both() {
        let w = w.ticket(1, |t| t.title("a"));
        let site = FakeSite::new(&w);
        let adapter = probe::adapter(site.clone(), Lie::None);
        let mut h = adapter.ticket_writes(&by, PAIRED).unwrap();
        let sent = w.sent();
        assert!(h.count(&Filter::default()).is_ok());
        // A cycle marks no ticket, but the request is sent, as the cycle.
        assert_eq!(h.mark(&w.key(1), &Mark::Epic), Err(Outcome::Forbidden));
        assert_eq!(w.sent() - sent, 2, "one read and one write sent");
        assert_eq!(w.sent_by(&by), 2, "both as the cycle");
        let rows: Vec<_> = site
            .meter()
            .into_iter()
            .map(|r| (r.caller, r.port, r.pool, r.calls))
            .collect();
        assert_eq!(
            rows,
            vec![
                (PAIRED, PortName::Tickets, Pool::Calls, 1),
                (PAIRED, PortName::Tickets, Pool::Writes, 1),
            ]
        );
    }
}

#[test]
fn the_reports_of_the_reads_come_first_then_the_writes() {
    let by = Actor::Ours(Scope::Cycle);
    for w in both() {
        let w = w.ticket(1, |t| t.title("a"));
        let (_a, mut h) = through(&w, by.clone());
        let missing = w.key(9);
        let read = h.ticket(&missing, Depth::All, None).map(|_| ());
        let read = read.unwrap_err();
        let wrote = h.close(&w.key(1), &CloseReason::Done).unwrap_err();
        assert_ne!(read, wrote, "the two reports tell apart");
        assert_eq!(
            h.take_reports().unwrap(),
            vec![report(read, 1), report(wrote, 1)]
        );
    }
}
