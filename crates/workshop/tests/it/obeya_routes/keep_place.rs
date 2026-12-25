//! A ticket that is open and does not read keeps its place in the stored
//! order, through real queue passes over Worlds and the presses between
//! them.

use queue::{Order, Pin};
use tehas_ports::AccountKind;
use tehas_ports::fake::TicketSpec;

use super::*;

/// The work of these laws: loose #431, #432 and #433, and epic #405 with its
/// parts #406 and #407, all ready. Those of `unread` have more open changes
/// than the read takes. `with` changes the ticket it is given, or closes it
/// with None.
fn work(unread: &[u64], with: impl Fn(u64, TicketSpec) -> Option<TicketSpec>) -> World {
    let world = World::new();
    for n in [406, 407, 431, 432, 433, 405] {
        let known = world.clone();
        let mut there = true;
        let spec = |t: TicketSpec| {
            let t = t.title(&format!("Ticket {n}"));
            let t = match n {
                405 => t
                    .mark(mark_of(ticket::EPIC))
                    .part(known.key(406))
                    .part(known.key(407)),
                _ => t.mark(mark_of(ticket::READY)),
            };
            with(n, t.clone()).unwrap_or_else(|| {
                there = false;
                t
            })
        };
        let _made = world.clone().ticket(n, spec);
        if !there {
            let _closed = world
                .clone()
                .ticket(n, |t| t.closed(CloseReason::NotPlanned));
        }
    }
    too_many(world, unread)
}

/// `world` with more open changes on each of `unread` than the read takes.
fn too_many(world: World, unread: &[u64]) -> World {
    for n in unread {
        for i in 0..6 {
            let no = n * 10 + i;
            let _change = world
                .clone()
                .change(no, &format!("work-{no}"), |c| c.closes(*n));
        }
    }
    world
}

/// [`work`] with nothing changed.
fn plain(unread: &[u64]) -> World {
    work(unread, |_, t| Some(t))
}

/// Loose #431 and epic #405 by `author`, whose text names #406 and #407.
/// rhea may only read, so her text makes no epic.
fn named(author: &str, unread: &[u64]) -> World {
    let world = World::new().with_account("rhea", AccountKind::Person, tehas_ports::Standing::Read);
    let ready = [406, 407, 431].into_iter().fold(world, |w, n| {
        w.ticket(n, |t| {
            t.title(&format!("Ticket {n}")).mark(mark_of(ticket::READY))
        })
    });
    let world = ready.ticket(405, |t| {
        t.title("Ticket 405")
            .mark(mark_of(ticket::EPIC))
            .text("- #406\n- #407")
            .author(author)
    });
    too_many(world, unread)
}

fn order(priority: &[Pin], epics: &[u64], loose: &[u64]) -> Order {
    Order {
        priority: priority.to_vec(),
        epics: epics.to_vec(),
        loose: loose.to_vec(),
    }
}

/// A rig whose store holds `made`, after one pass over `world`.
async fn after(made: &Order, world: &World) -> Rig {
    let r = rig().await;
    r.store.set_order(FACTORY, made).unwrap();
    sync(&r, world).await;
    r
}

async fn sync(r: &Rig, world: &World) {
    crate::watch::pass_over(&r.app, &r.store, factory_api::NEEDED.to_vec(), world)
        .await
        .unwrap();
}

fn kept(r: &Rig) -> Order {
    r.store.order(FACTORY).unwrap()
}

/// The order a person made stands through a pass that could not read a
/// ticket of it, and after the next that could: pinned or not, loose, an
/// epic, or a part pinned by itself.
#[tokio::test]
async fn a_ticket_that_did_not_read_keeps_its_place() {
    let made = order(
        &[Pin::Issue(431), Pin::Epic(405), Pin::Issue(407)],
        &[405],
        &[433, 431, 432],
    );
    for n in [431, 433, 406, 407] {
        let r = after(&made, &plain(&[n])).await;
        assert_eq!(kept(&r), made, "#{n} did not read");
        sync(&r, &plain(&[])).await;
        assert_eq!(kept(&r), made, "#{n} reads again");
    }
}

/// While an epic does not read, its parts are not known to be parts and
/// stand among the loose tickets, after every other. They leave that column
/// once it reads.
#[tokio::test]
async fn an_epic_that_did_not_read_keeps_its_place() {
    let made = order(&[Pin::Epic(405), Pin::Issue(431)], &[405], &[433, 431, 432]);
    let r = after(&made, &plain(&[405])).await;
    let now = kept(&r);
    assert_eq!((&now.priority, &now.epics), (&made.priority, &made.epics));
    assert_eq!(now.loose, [433, 431, 432, 406, 407]);
    sync(&r, &plain(&[])).await;
    assert_eq!(kept(&r), made);
}

/// An epic whose parts all run leaves Priority, and one with a part that
/// did not read does not: the part may still be to start.
#[tokio::test]
async fn an_epic_with_a_part_that_did_not_read_stays_in_priority() {
    let made = order(&[Pin::Epic(405)], &[405], &[431, 432, 433]);
    let runs = |n, t: TicketSpec| {
        Some(match n {
            406 | 407 => t.mark(mark_of(ticket::RUNNING)),
            _ => t,
        })
    };
    let r = after(&made, &work(&[406], runs)).await;
    assert_eq!(kept(&r), made);
    sync(&r, &work(&[], runs)).await;
    assert_eq!(kept(&r).priority, []);
}

#[tokio::test]
async fn the_order_stands_when_no_ticket_reads() {
    let made = order(&[Pin::Issue(432), Pin::Epic(405)], &[405], &[433, 431, 432]);
    let r = after(&made, &plain(&[405, 406, 407, 431, 432, 433])).await;
    assert_eq!(kept(&r), made);
    sync(&r, &plain(&[])).await;
    assert_eq!(kept(&r), made);
}

/// A closed ticket leaves the order, beside one that did not read, and so
/// does a pin of one that runs.
#[tokio::test]
async fn a_closed_ticket_leaves_the_order_and_a_running_one_leaves_priority() {
    let made = order(
        &[Pin::Issue(433), Pin::Issue(431), Pin::Issue(432)],
        &[405],
        &[433, 431, 432],
    );
    let world = work(&[431], |n, t| match n {
        433 => None,
        432 => Some(t.mark(mark_of(ticket::RUNNING))),
        _ => Some(t),
    });
    let r = after(&made, &world).await;
    assert_eq!(kept(&r), order(&[Pin::Issue(431)], &[405], &[431, 432]));
}

/// A ticket that comes back as an epic is in one column.
#[tokio::test]
async fn a_ticket_that_reads_again_as_an_epic_stands_once() {
    let made = order(&[Pin::Issue(431)], &[405], &[433, 431, 432]);
    let r = after(&made, &plain(&[431])).await;
    let epic = work(&[], |n, t| match n {
        431 => Some(t.mark(mark_of(ticket::EPIC))),
        _ => Some(t),
    });
    sync(&r, &epic).await;
    assert_eq!(kept(&r), order(&[], &[405, 431], &[433, 432]));
}

/// A press between two passes stores the order with the ticket that did not
/// read at its place, beside what the person moved.
#[tokio::test]
async fn a_press_keeps_the_place_of_a_ticket_that_did_not_read() {
    let made = order(&[Pin::Issue(431)], &[405], &[431, 433, 432]);
    let moved = json!({"kind": "loose", "issue": 432, "at": 0});
    let release = json!({"pin": {"issue": 432}, "to": "next", "at": 0});
    let top = json!({"kind": "top"});
    let unpin = json!({"kind": "unpin", "pin": {"issue": 431}});
    let pinned = [Pin::Issue(431)];
    for (path, body, want) in [
        ("queue", moved, order(&pinned, &[405], &[432, 431, 433])),
        (
            "releases/move",
            release,
            order(&pinned, &[405], &[432, 431, 433]),
        ),
        (
            "ticket/432/act",
            top,
            order(
                &[Pin::Issue(432), Pin::Issue(431)],
                &[405],
                &[431, 433, 432],
            ),
        ),
        // Out of Priority by a person's word, read or not.
        ("queue", unpin, order(&[], &[405], &[431, 433, 432])),
    ] {
        let r = after(&made, &plain(&[431])).await;
        let session = r.session().await;
        let (status, said) = r.obeya(&session, "POST", path, Some(body.clone())).await;
        assert_eq!(status, 200, "{path} {body}: {said}");
        assert_eq!(kept(&r), want, "{path} {body}");
        sync(&r, &plain(&[])).await;
        assert_eq!(kept(&r), want, "{path} {body}, and #431 reads again");
    }
}

/// The place is kept in the store alone: the queue does not show the ticket
/// as one that can start, nor names it next, and a marker that names it
/// holds.
#[tokio::test]
async fn a_ticket_that_did_not_read_is_not_next_and_a_marker_naming_it_holds() {
    let made = order(
        &[Pin::Issue(431), Pin::Issue(432)],
        &[405],
        &[431, 433, 432],
    );
    let world = work(&[431], |n, t| match n {
        432 => {
            let by = vec![tehas_ports::Ref::Here(World::new().key(431))];
            let named = vec![Marker::Blocked { by }];
            let t = t.mark(mark_of(ticket::BLOCKED));
            Some(t.comment_marked("acme-owner", "After it.", named))
        }
        _ => Some(t),
    });
    let r = after(&made, &world).await;
    let session = r.session().await;
    let (status, q) = r.obeya(&session, "GET", "queue", None).await;
    assert_eq!(status, 200, "{q}");
    assert_eq!(q["order"]["priority"], json!([{"issue": 432}]), "{q}");
    assert_eq!(q["order"]["loose"], json!([433, 432]), "{q}");
    let next = q["next"].as_array().unwrap();
    assert!(!next.is_empty(), "{q}");
    assert!(
        !next.contains(&json!(431)) && !next.contains(&json!(432)),
        "{q}"
    );
    let state = &q["view"]["loose"]["432"]["state"];
    assert_eq!(state["Waits"], json!([431]), "{q}");
    assert!(q["view"]["loose"].get("431").is_none(), "{q}");
    assert!(q["view"].get("unread").is_none(), "{q}");
}

/// An epic stops counting while a ticket it names does not read: the epic
/// and the part that read are loose, and the other keeps its pin alone,
/// through a press as well. It is loose once it reads, and is in no column
/// of its own when the epic counts again.
#[tokio::test]
async fn a_part_that_did_not_read_of_an_epic_that_counts_no_more_stands_once() {
    let made = order(&[Pin::Epic(405), Pin::Issue(406)], &[405], &[431]);
    let pin = [Pin::Issue(406)];
    let loose = json!({"kind": "loose", "issue": 407, "at": 0});
    let release = json!({"pin": {"issue": 407}, "to": "next", "at": 0});
    let top = json!({"kind": "top"});
    let on_top = [Pin::Issue(431), Pin::Issue(406)];
    for (path, body, want) in [
        ("queue", loose, order(&pin, &[], &[407, 431, 405])),
        ("releases/move", release, order(&pin, &[], &[407, 431, 405])),
        ("ticket/431/act", top, order(&on_top, &[], &[431, 405, 407])),
    ] {
        let r = after(&made, &named("acme-owner", &[])).await;
        assert_eq!(kept(&r), made, "the epic counts");
        sync(&r, &named("rhea", &[406])).await;
        assert_eq!(kept(&r), order(&pin, &[], &[431, 405, 407]));
        let session = r.session().await;
        let (status, said) = r.obeya(&session, "POST", path, Some(body)).await;
        assert_eq!(status, 200, "{path}: {said}");
        assert_eq!(kept(&r), want, "{path}");
        sync(&r, &named("rhea", &[])).await;
        let mut reads = want.clone();
        reads.loose.push(406);
        assert_eq!(kept(&r), reads, "{path}, and #406 reads again");
        sync(&r, &named("acme-owner", &[406])).await;
        let again = order(&want.priority, &[405], &[431]);
        assert_eq!(kept(&r), again, "{path}, and the epic counts again");
    }
}

/// A ticket that a person put at a place among the loose ones keeps it while
/// it does not read, though the text of somebody who may only read names it.
#[tokio::test]
async fn a_loose_ticket_that_did_not_read_is_in_no_epic_that_does_not_count() {
    let made = order(&[], &[], &[431, 406, 407, 405]);
    let r = after(&made, &named("rhea", &[406])).await;
    assert_eq!(kept(&r), made);
    sync(&r, &named("rhea", &[])).await;
    assert_eq!(kept(&r), made, "#406 reads again");
}

/// "To the top" of a ticket that the queue does not have is refused before
/// anything is written: no note says what was not done.
#[tokio::test]
async fn to_the_top_that_is_refused_writes_no_note() {
    let made = order(&[], &[405], &[433, 431]);
    let r = after(&made, &work(&[], |n, t| (n != 432).then_some(t))).await;
    let session = r.session().await;
    let before = r.tracker.world.wrote().len();
    let top = json!({"kind": "top"});
    let path = "ticket/432/act";
    let (status, said) = r.obeya(&session, "POST", path, Some(top.clone())).await;
    assert_eq!(status, 409, "{said}");
    assert_eq!((r.tracker.world.wrote().len(), kept(&r)), (before, made));
    // One that the queue has gets its note.
    let (status, said) = r.obeya(&session, "POST", "ticket/431/act", Some(top)).await;
    assert_eq!(status, 200, "{said}");
    assert!(r.tracker.world.wrote().len() > before);
}
