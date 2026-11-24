//! The writes tell slice 9's read cache (`BoardCache`) of each write, as
//! `Client` tells its own today: before the request and again once the
//! answer is back, so no answer read before a write, or while it was out,
//! is served after it. A write refused before it is sent tells nothing.
//! The site's routes hand every write handle the site's one cache, so a
//! write through the site unserves what the site's board kept, and a write
//! through another site does not.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use tehas_ports::{
    Act, Actor, Mark, MarkerKind, OpenWork, Outcome, Passing, PortName, Refusal, Scope, Sent,
    TicketKey, TicketWrites,
};
use testing::fake_github::{self, Gate};

use super::super::board::Closers;
use super::super::board_cache::{BoardCache, EPICS_REUSE, Served, key_of};
use super::super::issue_reads::{Items, of_item};
use super::super::replay::{Exchange, Step};
use super::super::site::GitHub;
use super::super::ticket_writes::LABELS_FIELDS;
use super::super::words::{mark_name, marker_row_of};
use super::board::{bound, cache, list_q, open_which, queue_ask, seven_and_eight, whole_page};
use super::issues::*;
use super::{C, REPO, REPO_PATH, reads};

fn key(n: u64) -> TicketKey {
    TicketKey::Number(std::num::NonZeroU64::new(n).unwrap())
}

fn approve() -> Mark {
    Mark::Act(Act::Approve)
}

/// The key of the queue's read of `REPO`, as a reader keeps it.
fn queue_key() -> (String, String, String) {
    key_of(REPO, "a-reader", &queue_ask(), bound(100))
}

/// The queue's read of `REPO` kept now, under the repository's current
/// generation.
fn keep_one(c: &BoardCache) {
    let at = c.stamp();
    let generation = c.generation(REPO);
    c.keep(queue_key(), at, generation, OpenWork::default());
    assert!(c.kept(&queue_key(), EPICS_REUSE).is_some(), "kept");
}

fn writer(site: &GitHub, c: &Arc<BoardCache>, deadline: Instant) -> Items {
    let h = site
        .port(
            &Actor::Ours(Scope::Full),
            C,
            PortName::Tickets,
            true,
            deadline,
        )
        .expect("a write handle");
    Items::new(h).with_cache(Arc::clone(c))
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

#[test]
fn a_mark_makes_the_kept_answer_of_its_repository_unserved() {
    let label = mark_name(&approve());
    let (site, player) = played(vec![
        step(
            body(&of_item("", LABELS_FIELDS), &vars(Some(7), None)),
            ok(one(Issue::new(7).json())),
        ),
        Step::Asked(Exchange {
            method: "POST".to_owned(),
            path: format!("{REPO_PATH}/issues/7/labels"),
            body: Some(json!({ "labels": [label.clone()] }).to_string()),
            tag: None,
            bearer: None,
            answer: status(200, &json!([{ "name": label }]).to_string()),
        }),
    ]);
    let (c, _clock) = cache();
    keep_one(&c);
    writer(&site, &c, soon())
        .mark(&key(7), &approve())
        .expect("the mark");
    all_played(&player);
    assert!(c.kept(&queue_key(), EPICS_REUSE).is_none());
}

#[test]
fn a_write_refused_or_done_with_nothing_sent_leaves_the_kept_answer_served() {
    let label = mark_name(&approve());
    let carrying = {
        let mut i = Issue::new(7);
        i.labels = vec![("LA_1".to_owned(), label)];
        i
    };
    let (site, player) = played(vec![step(
        body(&of_item("", LABELS_FIELDS), &vars(Some(7), None)),
        ok(one(carrying.json())),
    )]);
    let (c, _clock) = cache();
    keep_one(&c);
    let mut h = writer(&site, &c, soon());
    // A text holding a marker is refused before any request.
    let marker = marker_row_of(&MarkerKind::HoldCleared).unwrap().open;
    assert_eq!(
        h.note(&key(7), marker, &[]).map(|_| ()),
        Err(Outcome::Refused(Refusal::Invalid))
    );
    // A mark already on is done with nothing sent.
    h.mark(&key(7), &approve()).expect("done");
    all_played(&player);
    assert!(c.kept(&queue_key(), EPICS_REUSE).is_some());
}

/// The read before the write answered, the send step itself is past the
/// handle's deadline: nothing goes out, and the cache is told all the
/// same, as `Client` tells it before its own checks.
#[test]
fn a_write_the_deadline_stops_in_the_send_step_still_unserves_the_kept_answer() {
    let (site, player) = played(vec![]);
    let (c, _clock) = cache();
    keep_one(&c);
    let mut h = writer(&site, &c, Instant::now());
    let body = json!({ "labels": ["x"] });
    let got = h.send_write(
        crate::Method::POST,
        format!("{REPO_PATH}/issues/7/labels"),
        Some(&body),
    );
    all_played(&player);
    assert_eq!(
        got.map(|_| ()),
        Err(Outcome::Unavailable {
            why: Passing::Timeout,
            sent: Sent::No
        })
    );
    assert!(c.kept(&queue_key(), EPICS_REUSE).is_none());
}

/// A read that began while a write was out, held at the fake's gate, may
/// have seen the repository before the write: it is not kept. One begun
/// after the answer came back is.
#[tokio::test]
async fn a_read_begun_while_a_write_was_out_is_not_kept() {
    let gate = Gate::shut();
    let script = fake_github::Script {
        write_gate: Some(gate.clone()),
        ..fake_github::Script::default()
    };
    let r = super::rig_on(script, |_| {});
    let (c, _clock) = cache();
    let site = Arc::clone(&r.site);
    let writes = Arc::clone(&c);
    let write = tokio::task::spawn_blocking(move || {
        let _pass = super::super::wire::InPass::enter();
        let mut h = writer(&site, &writes, soon());
        let body = json!({ "body": "x" });
        h.send_write(
            crate::Method::POST,
            format!("{REPO_PATH}/issues/7/comments"),
            Some(&body),
        )
        .map(|_| ())
    });
    gate.holding().await;
    // The read begins while the write is out.
    let at = c.stamp();
    let generation = c.generation(REPO);
    gate.open();
    let _ = write.await.expect("the write's task");
    c.keep(queue_key(), at, generation, OpenWork::default());
    assert!(c.kept(&queue_key(), EPICS_REUSE).is_none());
    // A read begun after the answer is kept and served.
    keep_one(&c);
}

// Slice 8b's writes: each family tells the cache when it sends, and a
// refused one tells it nothing.

mod more {
    use tehas_ports::{
        BlueprintWrites, Item, Kind, Lost, MarkerEdit, MarkerKind, Outcome, Refusal, Revision,
        TargetEdit, TargetId, TicketWrites,
    };

    use super::super::super::issue_reads::revision;
    use super::super::super::words::{label_colours, marker_row_of};
    use super::super::board::cache;
    use super::super::issues::{all_played, played};
    use super::super::writes::rest;
    use super::super::writes_more::table;
    use super::super::writes_more::{
        as_table, edited, held_step, kind_set, kind_step, label_made, labels_found, labels_step,
        make_step, milestone, wait_done, wait_mutation, waits_step,
    };
    use super::{EPICS_REUSE, REPO_PATH, json, keep_one, key, queue_key, soon, writer};

    #[test]
    fn a_label_made_by_prepare_unserves_and_a_prepared_project_does_not() {
        let first = label_colours().next().unwrap().0;
        let (site, player) = played(vec![
            labels_step(labels_found(as_table)),
            labels_step(labels_found(|i, name, colour| {
                (i > 0).then(|| as_table(i, name, colour)).flatten()
            })),
            make_step(first, label_made(first)),
        ]);
        let (c, _clock) = cache();
        keep_one(&c);
        let mut h = writer(&site, &c, soon());
        h.prepare().expect("as the table says");
        assert!(c.kept(&queue_key(), EPICS_REUSE).is_some());
        h.prepare().expect("made");
        all_played(&player);
        assert!(c.kept(&queue_key(), EPICS_REUSE).is_none());
        assert!(table().len() > 1);
    }

    #[test]
    fn a_type_set_unserves_and_an_unknown_type_does_not() {
        let (site, player) = played(vec![
            kind_step(7, None),
            rest(
                "PATCH",
                format!("{REPO_PATH}/issues/7"),
                Some(json!({ "type": "Bug" }).to_string()),
                kind_set(7, Some("Bug")),
            ),
        ]);
        let (c, _clock) = cache();
        keep_one(&c);
        let mut h = writer(&site, &c, soon());
        assert_eq!(
            h.set_kind(&key(7), Some(&Kind::Unknown)),
            Err(Outcome::Refused(Refusal::Invalid))
        );
        assert!(c.kept(&queue_key(), EPICS_REUSE).is_some());
        h.set_kind(&key(7), Some(&Kind::Bug)).expect("set");
        all_played(&player);
        assert!(c.kept(&queue_key(), EPICS_REUSE).is_none());
    }

    #[test]
    fn a_link_made_unserves_and_a_loop_refused_does_not() {
        let (site, player) = played(vec![
            waits_step((7, &[]), (3, &[7])),
            waits_step((7, &[]), (3, &[])),
            super::step(
                wait_mutation(super::super::super::link_writes::WAIT_ON, 7, 3),
                wait_done(7, 3),
            ),
        ]);
        let (c, _clock) = cache();
        keep_one(&c);
        let mut h = writer(&site, &c, soon());
        assert_eq!(
            h.wait_on(&key(7), &Item::Ticket(key(3))),
            Err(Outcome::Refused(Refusal::Cycle))
        );
        assert!(c.kept(&queue_key(), EPICS_REUSE).is_some());
        h.wait_on(&key(7), &Item::Ticket(key(3))).expect("waits");
        all_played(&player);
        assert!(c.kept(&queue_key(), EPICS_REUSE).is_none());
    }

    #[test]
    fn a_target_changed_unserves_and_a_target_of_no_number_does_not() {
        let (site, player) = played(vec![rest(
            "PATCH",
            format!("{REPO_PATH}/milestones/4"),
            Some(json!({ "state": "closed" }).to_string()),
            milestone(4, "v2", "closed", None),
        )]);
        let (c, _clock) = cache();
        keep_one(&c);
        let mut h = writer(&site, &c, soon());
        assert_eq!(
            h.edit_target(&TargetId::new("v2"), &TargetEdit::Close),
            Err(Outcome::NotFound)
        );
        assert!(c.kept(&queue_key(), EPICS_REUSE).is_some());
        h.edit_target(&TargetId::new("4"), &TargetEdit::Close)
            .expect("closed");
        all_played(&player);
        assert!(c.kept(&queue_key(), EPICS_REUSE).is_none());
    }

    #[test]
    fn an_edit_unserves_and_a_stale_or_foreign_one_does_not() {
        let since = revision(&["T", "Words."]);
        let foreign = marker_row_of(&MarkerKind::HoldCleared).unwrap().open;
        let (site, player) = played(vec![
            held_step(7, "T", "Words."),
            held_step(7, "T", "Words."),
            held_step(7, "T", "Words."),
            rest(
                "PATCH",
                format!("{REPO_PATH}/issues/7"),
                Some(json!({ "body": "New." }).to_string()),
                edited(7, "T", "New."),
            ),
        ]);
        let (c, _clock) = cache();
        keep_one(&c);
        let mut h = writer(&site, &c, soon());
        let none = MarkerEdit::default();
        assert_eq!(
            TicketWrites::edit(
                &mut h,
                &key(7),
                None,
                Some("New."),
                &none,
                &Revision::new("r")
            ),
            Err(Outcome::Conflict(Lost::Changed))
        );
        assert_eq!(
            TicketWrites::edit(&mut h, &key(7), None, Some(foreign), &none, &since),
            Err(Outcome::Refused(Refusal::Invalid))
        );
        assert!(c.kept(&queue_key(), EPICS_REUSE).is_some());
        let no = tehas_ports::BlueprintNo::new(7).unwrap();
        BlueprintWrites::edit(&mut h, no, None, Some("New."), &none, &since).expect("edited");
        all_played(&player);
        assert!(c.kept(&queue_key(), EPICS_REUSE).is_none());
    }
}

/// The queue's read as the board asks it, answered with two open tickets.
pub(super) fn open_step() -> Step {
    let ask = queue_ask();
    list_q(&open_which(&ask.filter), &ask, Closers::None, false, None)
        .step(reads::ok(&whole_page(&seven_and_eight())))
}

/// The read before a mark of `Approve` on issue 7, and the mark.
fn mark_steps() -> Vec<Step> {
    let label = mark_name(&approve());
    vec![
        step(
            body(&of_item("", LABELS_FIELDS), &vars(Some(7), None)),
            ok(one(Issue::new(7).json())),
        ),
        Step::Asked(Exchange {
            method: "POST".to_owned(),
            path: format!("{REPO_PATH}/issues/7/labels"),
            body: Some(json!({ "labels": [label.clone()] }).to_string()),
            tag: None,
            bearer: None,
            answer: status(200, &json!([{ "name": label }]).to_string()),
        }),
    ]
}

/// The queue's read through the site's board route, kept while it is
/// younger than `EPICS_REUSE`: whether it was kept.
pub(super) fn kept_read(site: &GitHub) -> bool {
    let served = site
        .work_until(&Actor::Ours(Scope::Full), C, soon())
        .expect("a board handle")
        .open_work_kept(&queue_ask(), bound(100), EPICS_REUSE)
        .expect("the queue's read");
    matches!(served, Served::Kept { .. })
}

/// The site's board keeps the queue's read; a mark through the same
/// site's write route unserves it, so the next kept read is a new request.
#[test]
fn a_write_through_the_site_unserves_what_its_board_kept() {
    let mut steps = vec![open_step()];
    steps.extend(mark_steps());
    steps.push(open_step());
    let (site, player) = played(steps);
    assert!(!kept_read(&site), "the first read asks GitHub");
    assert!(kept_read(&site), "the second is served as kept");
    tehas_ports::Site::ticket_writes(site.as_ref(), &Actor::Ours(Scope::Full), C)
        .expect("a write handle")
        .mark(&key(7), &approve())
        .expect("the mark");
    assert!(!kept_read(&site), "after the write, GitHub is asked again");
    all_played(&player);
}

/// Each site has a cache of its own: a write through another site of the
/// same project leaves what this site kept served.
#[test]
fn a_write_through_another_site_does_not_share_the_cache() {
    let (site, player) = played(vec![open_step()]);
    let (other, other_player) = played(mark_steps());
    assert!(!kept_read(&site), "the first read asks GitHub");
    tehas_ports::Site::ticket_writes(other.as_ref(), &Actor::Ours(Scope::Full), C)
        .expect("a write handle")
        .mark(&key(7), &approve())
        .expect("the mark");
    assert!(
        kept_read(&site),
        "the other site's write tells this one nothing"
    );
    all_played(&player);
    all_played(&other_player);
    assert!(!Arc::ptr_eq(
        &site.shared().board_cache,
        &other.shared().board_cache
    ));
}
