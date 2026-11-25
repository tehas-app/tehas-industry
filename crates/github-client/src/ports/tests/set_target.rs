//! `TicketWrites::set_target` on GitHub (I4 slice 19): a ticket's target
//! is its milestone, read first and set by its number with one `PATCH` of
//! the issue. Each test pins the exact requests through the player, which
//! answers only the next request its recording holds, so a request too
//! many, or one missing, fails `all_played`.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tehas_ports::laws;
use tehas_ports::{
    ALL_MAX, Actor, Outcome, Passing, PortName, Scope, Sent, TargetId, TicketKey, TicketWrites,
};

use super::super::board_cache::{BoardCache, EPICS_REUSE, key_of};
use super::super::issue_reads::{Items, of_item};
use super::super::link_writes::TARGET_FIELDS;
use super::super::replay::{Heard, Step};
use super::super::site::GitHub;
use super::super::tickets::{TARGETS, ticket_question};
use super::super::wire::Fault;
use super::board::{bound, cache, queue_ask};
use super::issues::*;
use super::writes::{answered, read_failures, rest, write_failures, writer, writer_as, writes};
use super::{C, REPO, REPO_PATH};

fn key(n: u64) -> TicketKey {
    TicketKey::Number(NonZeroU64::new(n).unwrap())
}

fn target(n: u64) -> TargetId {
    TargetId::new(n.to_string())
}

/// The read before a target's set of issue `n`, GitHub answering its
/// milestone `on`.
fn milestone_step(n: u64, on: Option<u64>) -> Step {
    let m = on.map_or("null".to_owned(), |m| format!(r#"{{"number":{m}}}"#));
    step(
        body(&of_item("", TARGET_FIELDS), &vars(Some(n), None)),
        ok(one(format!(
            r#"{{"__typename":"Issue","number":{n},"repository":{{"nameWithOwner":"{OWNER}/{NAME}"}},"milestone":{m}}}"#
        ))),
    )
}

/// The `PATCH` of issue `n`'s milestone to `to`, answered `answer`.
fn set_step(n: u64, to: Option<u64>, answer: Heard) -> Step {
    rest(
        "PATCH",
        format!("{REPO_PATH}/issues/{n}"),
        Some(json!({ "milestone": to }).to_string()),
        answer,
    )
}

/// GitHub's answer to the `PATCH`: the issue and its milestone.
fn set_answer(n: u64, on: Option<u64>) -> Heard {
    let m = on.map_or(json!(null), |m| json!({ "number": m, "title": "v2.0" }));
    status(200, &json!({ "number": n, "milestone": m }).to_string())
}

#[test]
fn set_target_reads_the_milestone_then_patches_it_by_number() {
    let (site, player) = played(vec![
        milestone_step(7, None),
        set_step(7, Some(3), set_answer(7, Some(3))),
    ]);
    writer(&site)
        .set_target(&key(7), Some(&target(3)))
        .expect("set");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn set_target_already_there_is_done_with_nothing_sent() {
    let (site, player) = played(vec![milestone_step(7, Some(3)), milestone_step(8, None)]);
    let mut h = writer(&site);
    h.set_target(&key(7), Some(&target(3))).expect("there");
    h.set_target(&key(8), None).expect("none there");
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn set_target_of_none_takes_the_milestone_off_with_null() {
    let (site, player) = played(vec![
        milestone_step(7, Some(3)),
        set_step(7, None, set_answer(7, None)),
    ]);
    writer(&site).set_target(&key(7), None).expect("cleared");
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn set_target_moves_a_ticket_from_one_milestone_to_another() {
    let (site, player) = played(vec![
        milestone_step(7, Some(2)),
        set_step(7, Some(3), set_answer(7, Some(3))),
    ]);
    writer(&site)
        .set_target(&key(7), Some(&target(3)))
        .expect("moved");
    all_played(&player);
}

#[test]
fn set_target_github_answers_with_another_milestone_is_not_applied() {
    for answer in [set_answer(7, Some(2)), set_answer(7, None)] {
        let (site, player) = played(vec![
            milestone_step(7, Some(2)),
            set_step(7, Some(3), answer),
        ]);
        assert_eq!(
            writer(&site).set_target(&key(7), Some(&target(3))),
            Err(Outcome::Forbidden)
        );
        all_played(&player);
    }
    // An answer of another issue is no answer of this write.
    let (site, player) = played(vec![
        milestone_step(7, None),
        set_step(7, Some(3), set_answer(8, Some(3))),
    ]);
    assert_eq!(
        writer(&site).set_target(&key(7), Some(&target(3))),
        Err(Outcome::Unread(tehas_ports::Unread::Inconsistent))
    );
    all_played(&player);
}

#[test]
fn set_target_refuses_what_it_cannot_write_before_any_request() {
    let (site, player) = played(vec![]);
    let mut h = writer(&site);
    // An id that is no milestone's number names no target here.
    for id in ["v2", "", "0", "3a"] {
        assert_eq!(
            h.set_target(&key(7), Some(&TargetId::new(id))),
            Err(Outcome::NotFound),
            "{id:?}"
        );
    }
    // A reader writes no target; nor does a cycle.
    for scope in [Scope::Read, Scope::Cycle] {
        let mut h = writer_as(&site, &Actor::Ours(scope)).expect("a handle");
        assert_eq!(
            h.set_target(&key(7), Some(&target(3))),
            Err(Outcome::Forbidden),
            "{scope:?}"
        );
    }
    all_played(&player);
    assert_eq!(writes(&site), 0);
}

#[test]
fn a_set_that_may_have_landed_is_settled_by_a_read_and_never_sent_again() {
    let maybe = |why| Outcome::Unavailable {
        why,
        sent: Sent::Maybe,
    };
    // It landed: the read shows the milestone asked, so it is done.
    for (fault_of, _) in [
        (fault(Fault::Late), Passing::Timeout),
        (status(500, ""), Passing::Server),
    ] {
        let (site, player) = played(vec![
            milestone_step(7, None),
            set_step(7, Some(3), fault_of),
            milestone_step(7, Some(3)),
        ]);
        writer(&site)
            .set_target(&key(7), Some(&target(3)))
            .expect("settled as done");
        all_played(&player);
        assert_eq!(writes(&site), 1);
    }
    // It did not land: the outcome stands, and nothing is sent again.
    let (site, player) = played(vec![
        milestone_step(7, None),
        set_step(7, Some(3), status(500, "")),
        milestone_step(7, None),
    ]);
    assert_eq!(
        writer(&site).set_target(&key(7), Some(&target(3))),
        Err(maybe(Passing::Server))
    );
    all_played(&player);
    assert_eq!(writes(&site), 1);
    // The settling read fails: still the outcome of the write.
    let (site, player) = played(vec![
        milestone_step(7, None),
        set_step(7, Some(3), fault(Fault::Late)),
        answered(milestone_step(7, None), status(502, "")),
    ]);
    assert_eq!(
        writer(&site).set_target(&key(7), Some(&target(3))),
        Err(maybe(Passing::Timeout))
    );
    all_played(&player);
    assert_eq!(writes(&site), 1);
}

#[test]
fn every_failure_of_the_read_before_a_set_sends_no_write() {
    for (what, answer, want) in read_failures() {
        let (site, player) = played(vec![answered(milestone_step(7, None), answer)]);
        let got = writer(&site).set_target(&key(7), Some(&target(3)));
        all_played(&player);
        let o = got.expect_err(what);
        assert!(want(&o), "{what}: {o:?}");
        assert_eq!(writes(&site), 0, "{what}");
    }
}

#[test]
fn every_failure_of_a_set_is_named_and_sent_once() {
    for (what, answer, want) in write_failures(false) {
        // A write that may have landed is read once more to settle it; any
        // other failure leaves that read unasked.
        let (site, player) = played(vec![
            milestone_step(7, None),
            set_step(7, Some(3), answer),
            milestone_step(7, None),
        ]);
        let got = writer(&site).set_target(&key(7), Some(&target(3)));
        let o = got.expect_err(what);
        assert!(want(&o), "{what}: {o:?}");
        assert!(writes(&site) <= 1, "{what}");
        assert!(player.misses().is_empty(), "{what}: {:?}", player.misses());
        let maybe = matches!(
            o,
            Outcome::Unavailable {
                sent: Sent::Maybe,
                ..
            }
        );
        assert_eq!(player.left(), usize::from(!maybe), "{what}");
    }
}

#[test]
fn a_ticket_set_to_a_target_names_it_as_targets_does() {
    let mut i = Issue::new(7);
    i.milestone = Some((3, "v2.0"));
    let milestones = format!(
        r#"{{"milestones":{{"totalCount":1,"pageInfo":{},"nodes":[{{"number":3,"title":"v2.0","dueOn":"{T2}","createdAt":"{T0}","state":"OPEN","open":{{"totalCount":1}},"closed":{{"totalCount":0}}}}]}}}}"#,
        info(None, None)
    );
    let (site, player) = played(vec![
        milestone_step(7, None),
        set_step(7, Some(3), set_answer(7, Some(3))),
        step(
            body(&ticket_question(None), &vars(Some(7), None)),
            ok(one(i.json())),
        ),
        step(body(TARGETS, &vars(None, Some(None))), ok(data(milestones))),
    ]);
    let mut h = writer(&site);
    h.set_target(&key(7), Some(&target(3))).expect("set");
    assert_eq!(
        laws::tickets::a_ticket_names_its_target_as_targets_does(&mut h, &key(7), ALL_MAX),
        Ok(())
    );
    all_played(&player);
}

// The board's cache: a set tells it before and after; one done or refused
// with nothing sent tells nothing.

fn queue_key() -> (String, String, String) {
    key_of(REPO, "a-reader", &queue_ask(), bound(100))
}

fn keep_one(c: &BoardCache) {
    let at = c.stamp();
    let generation = c.generation(REPO);
    c.keep(
        queue_key(),
        at,
        generation,
        tehas_ports::OpenWork::default(),
    );
    assert!(c.kept(&queue_key(), EPICS_REUSE).is_some(), "kept");
}

fn cached_writer(site: &GitHub, c: &Arc<BoardCache>) -> Items {
    let h = site
        .port(
            &Actor::Ours(Scope::Full),
            C,
            PortName::Tickets,
            true,
            Instant::now() + Duration::from_secs(20),
        )
        .expect("a write handle");
    Items::new(h).with_cache(Arc::clone(c))
}

#[test]
fn a_set_makes_the_kept_answer_of_its_repository_unserved() {
    let (site, player) = played(vec![
        milestone_step(7, None),
        set_step(7, Some(3), set_answer(7, Some(3))),
    ]);
    let (c, _clock) = cache();
    keep_one(&c);
    cached_writer(&site, &c)
        .set_target(&key(7), Some(&target(3)))
        .expect("set");
    all_played(&player);
    assert!(c.kept(&queue_key(), EPICS_REUSE).is_none());
}

#[test]
fn a_set_done_or_refused_with_nothing_sent_leaves_the_kept_answer_served() {
    let (site, player) = played(vec![milestone_step(7, Some(3))]);
    let (c, _clock) = cache();
    keep_one(&c);
    let mut h = cached_writer(&site, &c);
    h.set_target(&key(7), Some(&target(3))).expect("there");
    assert_eq!(
        h.set_target(&key(7), Some(&TargetId::new("v2"))),
        Err(Outcome::NotFound)
    );
    all_played(&player);
    assert!(c.kept(&queue_key(), EPICS_REUSE).is_some());
}
