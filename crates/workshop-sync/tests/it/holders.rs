//! Whose hold counts: a person of the factory's list, or one who may set
//! labels in the repository.

use std::collections::BTreeSet;
use std::sync::Arc;

use queue::ticket::{self, Action, Ticket};
use tehas_ports::fake::{FakeSite, Fault, Faulty, IdentityOp, Op, World};
use tehas_ports::{AccountKind, At, Standing, WorkItem};
use workshop_sync::open_work::{QueueSite, hold_of, recall};
use workshop_sync::{ASKED_MAX, Whose, judge, ticket_chat};

use super::support;

const T: i64 = 1_793_876_400;

fn allowed() -> BTreeSet<String> {
    ["Alice", "helper[bot]", "scribe[bot]"]
        .map(str::to_owned)
        .into()
}

/// People of each standing; alice is on the factory's list and may only
/// read.
fn world() -> World {
    let mut w = World::new();
    for (login, standing) in [
        ("alice", Standing::Read),
        ("wanda", Standing::Write),
        ("tom", Standing::Triage),
        ("rhea", Standing::Read),
        ("nell", Standing::None),
        ("mona_octo", Standing::Write),
        ("rita_octo", Standing::Read),
    ] {
        w = w.with_account(login, AccountKind::Person, standing);
    }
    w.with_account("helper", AccountKind::Bot, Standing::None)
        .with_account("other", AccountKind::Bot, Standing::None)
        .with_account("scribe", AccountKind::Unknown, Standing::None)
}

/// Ticket 7 of `w` with a hold of each of `by`, a minute apart.
fn held(mut w: World, by: &[String]) -> (World, WorkItem) {
    w = w.ticket(7, |t| t.title("Export"));
    for (i, who) in by.iter().enumerate() {
        w.set_now(At::new(T + 60 * i as i64));
        let (text, marker) = ticket::hold(who, "not yet", &[]);
        w = w.ticket(7, |t| t.comment_marked(who, &text, vec![marker]));
    }
    let item = support::work_item(&w, 7);
    (w, item)
}

fn of(by: &[&str]) -> (World, WorkItem) {
    held(
        world(),
        &by.iter().map(|l| (*l).to_owned()).collect::<Vec<_>>(),
    )
}

/// Who holds `item` once a sync of `q` at `now` has asked.
async fn holder(q: &QueueSite, item: &WorkItem, now: i64) -> Option<String> {
    let mut item = item.clone();
    let them = judge(q, std::slice::from_ref(&item), &allowed(), now).await;
    ticket::settle(&mut item, &them.strangers);
    hold_of(&item).map(|(h, _)| h.by)
}

fn site(w: &World) -> QueueSite {
    QueueSite::new(Arc::new(FakeSite::new(w)))
}

#[tokio::test]
async fn a_hold_is_of_the_people_a_factory_takes_work_from() {
    for (who, counts) in [
        ("alice", true),
        ("wanda", true),
        ("tom", true),
        ("rhea", false),
        ("nell", false),
        // A login with an underscore is judged as any other.
        ("mona_octo", true),
        ("rita_octo", false),
        // An App of the list, whose login the list spells with its `[bot]`.
        ("helper", true),
        ("scribe", true),
        // An App's right cannot be asked for, so its hold counts.
        ("other", true),
    ] {
        let (w, item) = of(&[who]);
        let got = holder(&site(&w), &item, T).await;
        assert_eq!(got.as_deref(), counts.then_some(who));
    }
}

#[tokio::test]
async fn a_hold_that_counts_stands_under_a_later_one_that_does_not() {
    for by in [["wanda", "rhea"], ["rhea", "wanda"]] {
        let (w, item) = of(&by);
        assert_eq!(holder(&site(&w), &item, T).await.as_deref(), Some("wanda"));
    }
}

/// A hold whose author's right cannot be read counts, and is asked about
/// again by the next sync.
#[tokio::test]
async fn a_hold_counts_until_its_author_can_be_asked_about() {
    for op in [IdentityOp::AccountByLogin, IdentityOp::Standing] {
        let (w, item) = of(&["rhea"]);
        let once = Faulty::new(FakeSite::new(&w)).on(Op::Identity(op), Fault::Unreachable);
        let q = QueueSite::new(Arc::new(once.times(1)));
        assert_eq!(holder(&q, &item, T).await.as_deref(), Some("rhea"));
        assert_eq!(holder(&q, &item, T + 1).await, None);
    }
}

/// An answer is used again for five minutes; after that it is asked for,
/// and one that cannot be read then no longer stands. A clock that was set
/// back makes no answer last.
#[tokio::test]
async fn an_answer_about_a_holder_is_kept_five_minutes() {
    let (w, item) = of(&["rhea"]);
    let after = |n| {
        let site = Faulty::new(FakeSite::new(&w))
            .on(Op::Identity(IdentityOp::Standing), Fault::Unreachable);
        QueueSite::new(Arc::new(site.after(n)))
    };
    let q = after(1);
    assert_eq!(holder(&q, &item, T).await, None);
    assert_eq!(holder(&q, &item, T + 299).await, None, "kept");
    assert_eq!(holder(&q, &item, T + 300).await.as_deref(), Some("rhea"));
    let q = after(1);
    assert_eq!(holder(&q, &item, T).await, None);
    assert_eq!(holder(&q, &item, T - 1).await.as_deref(), Some("rhea"));
}

/// Who may write now is what counts: a person who gets the right holds, one
/// who loses it does not.
#[tokio::test]
async fn a_right_that_changed_is_read_again() {
    let (w, item) = of(&["rhea"]);
    let q = site(&w);
    assert_eq!(holder(&q, &item, T).await, None);
    let w = w.with_account("rhea", AccountKind::Person, Standing::Write);
    assert_eq!(holder(&q, &item, T + 300).await.as_deref(), Some("rhea"));
    w.with_account("rhea", AccountKind::Person, Standing::Read);
    assert_eq!(holder(&q, &item, T + 600).await, None);
}

/// One sync asks about a bounded number of accounts. The holds of the rest
/// count until a later one has asked, which it does.
#[tokio::test]
async fn many_holders_are_asked_about_over_a_few_syncs() {
    let many: Vec<String> = (0..50).map(|i| format!("guest-{i:02}")).collect();
    let mut w = world();
    for l in &many {
        w = w.with_account(l, AccountKind::Person, Standing::Read);
    }
    let (w, item) = held(w, &many);
    let q = site(&w);
    let syncs = 50_usize.div_ceil(ASKED_MAX);
    assert_eq!(syncs, 3);
    for i in 1..syncs {
        assert!(holder(&q, &item, T + i as i64).await.is_some(), "{i}");
    }
    assert_eq!(holder(&q, &item, T + 9).await, None);
}

/// A "no" lasts as long as it is fresh, whoever else's right cannot be read:
/// the holds count again after that, and an account that cannot be read does
/// not keep another from its turn.
#[tokio::test]
async fn accounts_that_cannot_be_read_keep_no_other_from_its_turn() {
    let many: Vec<String> = (0..2 * ASKED_MAX)
        .map(|i| format!("guest-{i:02}"))
        .collect();
    let mut w = world();
    for l in &many {
        w = w.with_account(l, AccountKind::Person, Standing::Read);
    }
    let (w, one) = held(w, &["rhea".to_owned()]);
    let (_, all) = held(w.clone(), &many);
    let fault = Fault::Unreachable;
    let down = Faulty::new(FakeSite::new(&w)).on(Op::Identity(IdentityOp::Standing), fault);
    let q = QueueSite::new(Arc::new(down.after(1)));
    assert_eq!(holder(&q, &one, T).await, None);
    let both = [one.clone(), all];
    for i in 0..4 {
        let them = judge(&q, &both, &allowed(), T + 300 + i).await;
        assert!(them.strangers.is_empty(), "{them:?}");
    }
    assert_eq!(holder(&q, &one, T + 21_600).await.as_deref(), Some("rhea"));

    // Up again for one call after 20 that failed: the one asked is not one
    // of the 20.
    let (w, item) = held(w, &many);
    let site = Faulty::new(FakeSite::new(&w))
        .on(Op::Identity(IdentityOp::Standing), Fault::Unreachable)
        .times(ASKED_MAX as u32);
    let q = QueueSite::new(Arc::new(site));
    let first = judge(&q, std::slice::from_ref(&item), &allowed(), T).await;
    assert!(first.strangers.is_empty());
    let next = judge(&q, std::slice::from_ref(&item), &allowed(), T + 1).await;
    assert_eq!(next.strangers.len(), ASKED_MAX);
    assert!(next.strangers.contains("guest-20"), "{next:?}");
}

/// A spent budget ends the sync's asks at once: every hold not asked about
/// counts.
#[tokio::test]
async fn a_spent_budget_ends_the_asks() {
    let (w, item) = of(&["rhea", "nell", "rita_octo"]);
    let spent = Fault::Spent {
        pool: tehas_ports::Pool::Calls,
        until: At::new(T + 3_600),
    };
    let site = Faulty::new(FakeSite::new(&w)).on(Op::Identity(IdentityOp::Standing), spent);
    let site = Arc::new(site);
    let q = QueueSite::new(site.clone());
    assert!(holder(&q, &item, T).await.is_some());
    assert_eq!(site.calls(Op::Identity(IdentityOp::Standing)), 1);
}

/// Of a ticket whose older comments were not read, the hold that was kept
/// stands until `tehas:ready` is put on after it. Of one read whole, the
/// comments say it all.
#[test]
fn a_kept_hold_outlives_a_hundred_comments() {
    let hold = ticket::Hold {
        by: "wanda".into(),
        reason: "not yet".into(),
        waited_on: vec![3],
    };
    let kept = [(7, (Some((hold.clone(), T)), Some(T)))].into();
    let read = |ready: Option<i64>, more: bool| {
        let w = world().ticket(7, |t| {
            let t = t.title("Export").comment("rhea", "hello");
            match ready {
                Some(at) => t.event(
                    tehas_ports::Happened::Marked(ticket::mark_of(ticket::READY)),
                    Some("alice"),
                    Some(At::new(at)),
                ),
                None => t,
            }
        });
        let mut item = support::work_item(&w, 7);
        item.notes.more = more;
        for b in &mut item.blueprints {
            b.comments.more = more;
        }
        recall(&mut item, &kept);
        (
            hold_of(&item).map(|(h, _)| h),
            ticket_chat::logbook(&item).len(),
        )
    };
    assert_eq!(read(None, true), (Some(hold.clone()), 2));
    assert_eq!(read(Some(T), true).0, Some(hold), "put on before it");
    assert_eq!(read(Some(T + 1), true).0, None);
    assert_eq!(read(None, false).0, None);
}

/// A hold that does not count is shown as it was said, with one sentence.
/// The ticket needs no release: it can be started, and tried again once it
/// stopped, and it is not urgent.
#[tokio::test]
async fn beside_a_hold_that_does_not_count_the_ticket_goes_on() {
    let (w, item) = of(&["rhea"]);
    let mut seen = item.clone();
    let them = judge(&site(&w), std::slice::from_ref(&item), &allowed(), T).await;
    ticket::settle(&mut seen, &them.strangers);
    let state = |i: &WorkItem| ticket_chat::item_state(i, true, &[], false);
    let refused = |i: &WorkItem, a| ticket_chat::refused(&state(i), &a, "alice", true);
    assert!(refused(&item, Action::Start).is_some());
    assert_eq!(state(&seen), Ticket::NotReady);
    assert_eq!(refused(&seen, Action::Start), None);
    let urgent =
        |i: &WorkItem| workshop_sync::obeya::urgent_of(i, &queue::View::default(), 7, true);
    assert!(urgent(&item) && !urgent(&seen));

    let mut stopped = seen.clone();
    stopped
        .ticket
        .digest
        .marks
        .push(ticket::mark_of(ticket::NEEDS_PERSON));
    assert_eq!(state(&stopped), Ticket::NeedsPerson);
    assert_eq!(refused(&stopped, Action::Retry), None);

    let said = &ticket_chat::logbook(&seen)[1];
    assert_eq!(said["kind"], "");
    let text = said["text"].as_str().unwrap();
    let (sentence, rest) = text.split_once("\n\n").unwrap();
    assert_eq!(sentence, NOT_HELD);
    assert!(rest.starts_with("Held by rhea: not yet\n"), "{text}");
}

const NOT_HELD: &str = "(This does not hold the ticket: rhea is not a person this factory takes work from and may not set labels in the repository.)";

/// The sentence stands before the comment's words, so a long comment that
/// the page cuts says it too, and so does the entry that has every word.
#[test]
fn a_long_comment_says_first_that_it_holds_nothing() {
    let (_, mut item) = of(&["rhea"]);
    for c in item
        .blueprints
        .iter_mut()
        .flat_map(|b| &mut b.comments.items)
    {
        c.body = "word ".repeat(1_000);
    }
    for c in &mut item.notes.items {
        c.body = "word ".repeat(1_000);
    }
    ticket::settle(&mut item, &["rhea".to_owned()].into());
    let page = &ticket_chat::logbook(&item)[1];
    assert!(page["more"].as_u64().unwrap() > 0, "{page}");
    let id = page["id"].as_str().unwrap();
    for said in [page, &ticket_chat::entry(&item, id).unwrap()] {
        assert!(
            said["text"].as_str().unwrap().starts_with(NOT_HELD),
            "{said}"
        );
    }
}

/// The note of a press that was cut is found on the ticket whether or not
/// its hold counts, so it is never posted twice.
#[tokio::test]
async fn a_cut_hold_is_found_though_it_does_not_count() {
    let (_, mut item) = of(&["rhea"]);
    let c = &item.ticket_comments().items[0];
    let step = tehas_ports::Step {
        note: Some(c.body.clone()),
        markers: c.markers.clone(),
        ..Default::default()
    };
    let hold = Action::Hold {
        reason: "not yet".into(),
    };
    let cut = ticket_chat::Cut::of(&hold, &step, &[], None, T);
    let rhea = Whose {
        login: "rhea",
        account: "",
    };
    assert!(cut.noted(&item, rhea));
    ticket::settle(&mut item, &["rhea".to_owned()].into());
    assert!(cut.noted(&item, rhea));
}

/// The note of a cut press is its author's by the number of the account, also
/// where its id is kept. Where one of the two numbers is missing or empty, the
/// kept id finds it, and without one the login.
#[test]
fn a_cut_note_is_found_by_the_number_of_its_author() {
    let (_, mut item) = of(&["rhea"]);
    let c = &item.ticket_comments().items[0];
    let step = tehas_ports::Step {
        note: Some(c.body.clone()),
        markers: c.markers.clone(),
        ..Default::default()
    };
    let log = Action::Log {
        text: "not yet".into(),
    };
    let mut cut = ticket_chat::Cut::of(&log, &step, &[], None, T);
    let id = c.id.as_str().to_owned();
    // Whether it is found by its words, and by its id.
    for (author, login, account, by_words, by_id) in [
        (Some("7"), "rhea", "7", true, true),
        (Some("7"), "rhea-new", "7", true, true),
        (Some("7"), "rhea", "8", false, false),
        (Some("7"), "Rhea", "", true, true),
        (Some("7"), "tom", "", false, true),
        (Some(""), "rhea", "7", true, true),
        (Some(""), "tom", "7", false, true),
        (Some(""), "tom", "", false, true),
        (None, "rhea", "7", true, true),
        (None, "tom", "7", false, true),
    ] {
        let plans = item.blueprints.iter_mut().map(|b| &mut b.comments);
        for c in plans.chain([&mut item.notes]).flat_map(|t| &mut t.items) {
            c.author.as_mut().unwrap().id = author.map(tehas_ports::AccountId::new);
        }
        for (posted, theirs) in [(None, by_words), (Some(id.clone()), by_id)] {
            cut.posted = posted;
            assert_eq!(
                cut.noted(&item, Whose { login, account }),
                theirs,
                "a note of rhea, number {author:?}, for {login}, number {account:?}, by {:?}",
                cut.posted
            );
        }
    }
}

/// The button that ends a hold says that the ticket starts, since the press
/// puts `tehas:ready` on, whether or not the ticket waited on another.
#[test]
fn the_release_button_says_that_the_ticket_starts() {
    for waited_on in [vec![], vec![3]] {
        let now = Ticket::Held(ticket::Hold {
            by: "alice".into(),
            reason: "not yet".into(),
            waited_on,
        });
        let step = ticket::act(&now, &Action::Release, "alice").unwrap();
        assert!(step.add.contains(&ticket::READY), "{step:?}");
        let buttons = ticket_chat::actions(&now, true, true, "alice");
        let release = buttons.iter().find(|b| b["kind"] == "release").unwrap();
        assert_eq!(release["text"], "Release and start");
    }
}
