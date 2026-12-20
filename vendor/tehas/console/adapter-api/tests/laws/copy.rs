//! What the host copies of an adapter's answer. An answer's strings and
//! lists may all point at the same bytes of the adapter's memory, so the
//! host that copied every item whole could copy many times the memory the
//! adapter may have. The shim holds each answer to a budget of bytes as it
//! is read: past it the answer is `Unread(Cut)`. wasmtime counts that
//! budget in the adapter's own encoding of its strings, and decoding them
//! to UTF-8 at most triples them, so the budget is a third of what the
//! host may hold. A string an adapter gives an import past the budget is
//! the adapter's fault: a trap.

use std::num::NonZeroU64;
use std::sync::Arc;

use tehas_ports::fake::{FakeSite, World};
use tehas_ports::*;

use crate::probe::{self, Kind, Lie, Strings, ALIASED, MEMORY};

const C: Caller = Caller::new("test.adapter");

/// The most bytes the host holds of one answer as it reads it (`HOST` in
/// src/shim.rs).
const HOST: usize = 64 << 20;

/// The shim's budget of one answer, counted in the adapter's encoding
/// (`ANSWER` in src/shim.rs).
const BUDGET: usize = HOST / 3;

const TRAPPED: Outcome = Outcome::Unavailable {
    why: Passing::Server,
    sent: Sent::Maybe,
};

fn b(n: u32) -> Bound {
    Bound::new(n).unwrap()
}

/// `read`'s answer, and the most bytes this thread held more than before
/// while it ran.
fn measured<R>(read: impl FnOnce() -> R) -> (R, usize) {
    let (before, _) = crate::held_and_most();
    let answer = read();
    let (_, most) = crate::held_and_most();
    (answer, most.saturating_sub(before))
}

/// The aliased probe's `tags`, its strings encoded as `strings`, asked for
/// 4096 tags: it is `Unread(Cut)`, and the host held at most `most` bytes
/// more while it read it. The cut is counted in the handle's reports, and
/// the instance answers no more after it, as after a trap.
fn cut_within(strings: Strings, most: usize) {
    let w = World::new();
    let adapter = probe::aliased(FakeSite::new(&w), strings);
    let mut h = adapter.code_host(&Actor::Ours(Scope::Full), C).unwrap();
    let tags: u32 = 4096;
    let whole = tags as usize * strings.buffer().0 as usize;
    // Copied item by item, the answer is hundreds of times the memory the
    // adapter may have, and far past the budget.
    assert!(whole > 500 * MEMORY);
    assert!(whole > 40 * HOST);
    let (answer, copied) = measured(|| h.tags(b(tags)).map(|t| t.into_items().len()));
    eprintln!(
        "{strings:?}: the host held at most {copied} bytes more while it read {whole} bytes of tags"
    );
    assert_eq!(answer, Err(Outcome::Unread(Unread::Cut)), "{strings:?}");
    assert!(
        copied <= most,
        "{strings:?}: {copied} bytes copied, at most {most} may be"
    );
    // The cut leaves the instance, as a trap does: it answers no more.
    assert_eq!(h.facts().map(|_| ()), Err(TRAPPED));
    let mut trapped = Report::new(PortName::CodeHost, TRAPPED);
    trapped.calls = 1;
    let mut cut = Report::new(PortName::CodeHost, Outcome::Unread(Unread::Cut));
    cut.calls = 1;
    assert_eq!(h.take_reports().unwrap(), vec![trapped, cut], "{strings:?}");
}

#[test]
fn an_aliased_answer_is_cut_before_the_host_copies_past_its_budget() {
    // UTF-8 is copied as it is: the host holds no more than the budget.
    cut_within(Strings::Utf8, BUDGET);
}

#[test]
fn an_aliased_utf16_answer_is_cut_before_the_host_holds_past_its_bound() {
    // Each unit is three bytes in UTF-8, the string grown to 2 MiB.
    cut_within(Strings::Utf16, HOST);
}

#[test]
fn an_aliased_latin1_answer_is_cut_before_the_host_holds_past_its_bound() {
    // Each byte past ASCII is two in UTF-8.
    cut_within(Strings::Latin1, HOST);
}

#[test]
fn an_aliased_latin1_utf16_answer_is_cut_before_the_host_holds_past_its_bound() {
    cut_within(Strings::Latin1Utf16, HOST);
}

#[test]
fn an_import_given_past_the_budget_is_a_trap_and_its_report() {
    let w = World::new();
    let adapter = probe::aliased_import(FakeSite::new(&w));
    let mut h = adapter.tickets(&Actor::Ours(Scope::Full), C).unwrap();
    assert!(probe::NUMBERS as usize * ALIASED as usize > HOST);
    let n = NonZeroU64::new(1).unwrap();
    // The adapter asked past the budget of its own accord: its fault, not
    // an answer cut.
    assert_eq!(h.what_are(&[n]), vec![(n, Err(TRAPPED))]);
    let mut want = Report::new(PortName::Tickets, TRAPPED);
    want.calls = 1;
    assert_eq!(h.take_reports().unwrap(), vec![want]);
}

#[test]
fn an_aliased_answer_within_the_budget_is_read_whole() {
    let w = World::new();
    let adapter = probe::aliased(FakeSite::new(&w), Strings::Utf8);
    let mut h = adapter.code_host(&Actor::Ours(Scope::Full), C).unwrap();
    let tags = h.tags(b(8)).unwrap().into_items();
    assert_eq!(tags.len(), 8);
    for tag in tags {
        assert_eq!(tag.name.as_str().len(), ALIASED as usize);
        assert_eq!(tag.commit.as_str(), "a".repeat(40));
    }
}

/// A text past the budget: each byte counts one, so reading it spends the
/// budget before the answer is whole.
fn past() -> String {
    "a".repeat(BUDGET + (1 << 20))
}

/// An adapter whose `cite` and `link` answer `past()`.
fn citing(site: impl Site + 'static) -> tehas_adapter_api::Adapter<probe::Host> {
    probe::made(site, Lie::Cite(past()), Arc::default(), HOST, Kind::Forward)
        .expect("the probe answers the world")
}

#[test]
fn a_cite_past_the_budget_names_nothing_and_is_counted() {
    let w = World::new();
    let adapter = citing(FakeSite::new(&w));
    let mut h = adapter.tickets(&Actor::Ours(Scope::Full), C).unwrap();
    // Refused as a counted read is: no name, and the cut counted apart
    // from traps.
    assert_eq!(h.cite(&Cite::Account(Login::new("carol"))), "");
    let mut cut = Report::new(PortName::Tickets, Outcome::Unread(Unread::Cut));
    cut.calls = 1;
    assert_eq!(h.take_reports().unwrap(), vec![cut]);
}

#[test]
fn a_link_past_the_budget_answers_none_and_is_counted() {
    let w = World::new();
    let adapter = citing(FakeSite::new(&w));
    let mut h = adapter.tickets(&Actor::Ours(Scope::Full), C).unwrap();
    assert_eq!(h.link(&Cite::Account(Login::new("carol"))), None);
    // The cut leaves the instance, as a trap does: it answers no more.
    let n = NonZeroU64::new(1).unwrap();
    assert_eq!(h.what_is(n).map(|_| ()), Err(TRAPPED));
    let mut trapped = Report::new(PortName::Tickets, TRAPPED);
    trapped.calls = 1;
    let mut cut = Report::new(PortName::Tickets, Outcome::Unread(Unread::Cut));
    cut.calls = 1;
    assert_eq!(h.take_reports().unwrap(), vec![trapped, cut]);
}

#[test]
fn a_code_host_cite_past_the_budget_names_nothing_and_is_counted() {
    let w = World::new();
    let adapter = citing(FakeSite::new(&w));
    let mut h = adapter.code_host(&Actor::Ours(Scope::Full), C).unwrap();
    assert_eq!(h.cite(&Cite::Account(Login::new("carol"))), "");
    let mut cut = Report::new(PortName::CodeHost, Outcome::Unread(Unread::Cut));
    cut.calls = 1;
    assert_eq!(h.take_reports().unwrap(), vec![cut]);
}

#[test]
fn an_adapter_is_made_under_its_stores_memory_limit() {
    let w = World::new();
    let made = |memory| {
        probe::made(
            FakeSite::new(&w),
            Lie::None,
            Default::default(),
            memory,
            Kind::Forward,
        )
        .map(|_| ())
    };
    // The probe's memory is one page of 64 KiB, and it grows it to answer.
    assert!(made(MEMORY).is_ok());
    assert!(made(1 << 10).is_err());
}
