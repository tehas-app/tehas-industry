//! The ports' laws against a stub component: the stub (`Kind::Stub`)
//! answers nothing of its own, every method of a handle traps, and the
//! laws fail for it (docs/specs/2026-11-25-plugins-2.0.0-operator.md,
//! 10.2). This is the proof that the law runner tests something: the
//! same laws that pass over the probe answering from the fakes break on
//! a component that gives no answer, so a passing law is a fact about
//! the adapter, not a silence of the runner.

use std::num::NonZeroU32;

use crate::probe;
use tehas_adapter_api::shim::TRAPPED;
use tehas_ports::fake::{FakeSite, World};
use tehas_ports::laws;
use tehas_ports::*;

const C: Caller = Caller::new("test.stub");

fn full() -> Actor {
    Actor::Ours(Scope::Full)
}

fn b(n: u32) -> Bound {
    Bound::new(n).unwrap()
}

fn n32(n: u32) -> NonZeroU32 {
    NonZeroU32::new(n).unwrap()
}

/// A law that must be broken, with the fake's own fixtures before it:
/// what passes on the fake must break on the stub.
fn broken(law: laws::Law) {
    match law {
        Ok(()) => panic!("the stub passed a law it answers nothing of"),
        Err(e) => {
            assert!(!e.law.is_empty(), "a broken law names itself");
            assert!(
                e.what.contains("the site failed"),
                "{}: saw {}, expected the port's failure",
                e.law,
                e.what
            );
        }
    }
}

/// A world with the items the laws read, as the other law tests build.
fn world() -> World {
    let w = World::same_item()
        .ticket(1, |t| t.title("first").mark(Mark::Epic))
        .ticket(2, |t| t.title("second").closed(CloseReason::Done))
        .ticket(3, |t| t.title("third"));
    w.advance(10);
    w
}

/// A read that gave no answer is the port's failure, and the instance is
/// entered no more after one (shim: a trap ends the pass). So each read
/// that must trap gets a stub of its own.
#[test]
fn the_stub_opens_its_handles_and_answers_nothing() {
    let w = world();
    let a = probe::stub(FakeSite::new(&w));
    assert!(a.realms().is_empty(), "the stub claims no realm");
    let mut h = a
        .tickets(&full(), C)
        .expect("the stub opens a tickets handle");
    assert_eq!(
        h.list(&Filter::default(), b(10)).unwrap_err(),
        TRAPPED,
        "a read answers the port's failure"
    );
    let a = probe::stub(FakeSite::new(&w));
    let mut h = a
        .tickets(&full(), C)
        .expect("the stub opens a tickets handle");
    assert_eq!(
        h.count(&Filter::default()).unwrap_err(),
        TRAPPED,
        "a count answers it too"
    );
    let a = probe::stub(FakeSite::new(&w));
    let mut i = a
        .identity(&full(), C)
        .expect("the stub opens an identity handle");
    assert_eq!(i.me().unwrap_err(), TRAPPED, "even of itself");
    let a = probe::stub(FakeSite::new(&w));
    let mut ch = a
        .code_host(&full(), C)
        .expect("the stub opens a code host handle");
    assert_eq!(
        ch.facts().map(|_| ()).unwrap_err(),
        TRAPPED,
        "and of the code host"
    );
    let a = probe::stub(FakeSite::new(&w));
    let mut bl = a
        .blueprints(&full(), C)
        .expect("the stub opens a blueprints handle");
    let mut into = Vec::new();
    assert_eq!(
        bl.fetch(&AttachmentId::new("a1"), 10, &mut into),
        Err(TRAPPED),
        "a sink answers no request, so none is sent"
    );
    assert!(into.is_empty());
}

#[test]
fn the_laws_break_for_the_stub() {
    let w = world();
    let a = probe::stub(FakeSite::new(&w));
    let mut tickets = a.tickets(&full(), C).unwrap();
    broken(laws::tickets::recent_is_newest_updated_first(
        tickets.as_mut(),
        &Filter::default(),
        n32(2),
        b(50),
    ));
    let a = probe::stub(FakeSite::new(&w));
    let mut tickets = a.tickets(&full(), C).unwrap();
    broken(laws::tickets::count_is_the_lists_length(
        tickets.as_mut(),
        &[Filter::default()],
        b(50),
    ));
    let a = probe::stub(FakeSite::new(&w));
    let mut tickets = a.tickets(&full(), C).unwrap();
    broken(laws::tickets::kinds_hold_no_unknown(tickets.as_mut()));
    let a = probe::stub(FakeSite::new(&w));
    let mut identity = a.identity(&full(), C).unwrap();
    broken(laws::identity::an_accounts_spellings_fold_to_one_login(
        identity.as_mut(),
        &[Login::new("tehas-bot"), Login::new("Tehas-Bot")],
    ));
    let a = probe::stub(FakeSite::new(&w));
    let mut writes = a.ticket_writes(&full(), C).unwrap();
    broken(laws::tickets::removing_an_absent_mark_is_done(
        writes.as_mut(),
        &w.key(1),
        &Mark::State(State::Running),
    ));
    let a = probe::stub(FakeSite::new(&w));
    let mut blueprints = a.blueprints(&full(), C).unwrap();
    broken(laws::blueprints::attachments_in_a_text_are_the_blueprints(
        blueprints.as_mut(),
        BlueprintNo::new(1).unwrap(),
    ));
    let a = probe::stub(FakeSite::new(&w));
    let mut blueprint_writes = a.blueprint_writes(&full(), C).unwrap();
    broken(laws::blueprints::an_edit_moves_the_revision(
        blueprint_writes.as_mut(),
        BlueprintNo::new(1).unwrap(),
    ));
    let a = probe::stub(FakeSite::new(&w));
    let mut code_host = a.code_host(&full(), C).unwrap();
    broken(
        laws::code_host::branch_checks_are_the_branch_then_its_checks(
            code_host.as_mut(),
            &Branch::new("main").unwrap(),
            &Branch::new("gone/branch").unwrap(),
            "test",
        ),
    );
    let at = w.head("main").unwrap();
    let w = w.tag("v3.0.0", &at).tag("v3.0.1", &at);
    let a = probe::stub(FakeSite::new(&w));
    let mut code_host_writes = a.code_host_writes(&full(), C).unwrap();
    broken(laws::code_host::a_release_gives_its_notes(
        code_host_writes.as_mut(),
        &TagName::new("v3.0.0").unwrap(),
        &TagName::new("v3.0.1").unwrap(),
    ));
    // The stub opens its board, so the host's `Join` never answers for it,
    // and each joined read traps.
    let at = w.now();
    let w = w.ticket(4, |t| t.title("big").events(5, at));
    let a = probe::stub(FakeSite::new(&w));
    let mut board = a.board(&full(), C).unwrap();
    let mut ask = BoardAsk::new(Depth::Cut { notes: 0 });
    ask.history = Some(Window::Whole(b(3)));
    broken(laws::board::one_item_fails_alone(
        board.as_mut(),
        &ask,
        b(50),
        &w.key(4),
    ));
}

/// The site's own answers break for the stub too: its `mark-name` and
/// `marker-text` trap, so every mark names nothing and the marks' law
/// breaks, and its `meter` traps, so the meter is empty after a call the
/// fake counted.
#[test]
fn the_site_answers_break_for_the_stub() {
    let w = world();
    let fake = FakeSite::new(&w);
    let a = probe::stub(fake.clone());
    let law = laws::marks::every_mark_names_a_word(&a, &[]);
    let e = law.expect_err("the stub names no mark");
    assert!(e.what.contains("names nothing"), "{}", e.what);
    let a = probe::stub(fake.clone());
    assert_eq!(a.marker_text(&Marker::HoldCleared), "");
    let a = probe::stub(fake.clone());
    let mut direct = fake.tickets(&full(), C).unwrap();
    direct.count(&Filter::default()).unwrap();
    assert!(!fake.meter().is_empty(), "the fake counted the call");
    assert!(a.meter().is_empty(), "the stub's meter answers nothing");
}
