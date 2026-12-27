//! Who moves a factory's work: the people it takes work from, whatever the
//! road the move comes by, and nothing of a move is kept that was not made.

use super::*;

const NOT_YOURS: &str = "Only the people this factory takes work from may change the order of its \
     work. Ask someone who may assign work here.";

/// What a move changes: the order kept, what the session heard, and what was
/// written on the tracker.
fn left(r: &Rig) -> (queue::Order, Vec<String>, usize) {
    let order = r.store.order(FACTORY).unwrap();
    (order, r.heard(), r.tracker.world.wrote().len())
}

/// The moves of the order and of the releases, each one that is good.
async fn moves(r: &Rig, session: &str) -> [(&'static str, Value); 4] {
    let (status, plan) = r
        .obeya(session, "POST", "releases/plan", Some(json!({})))
        .await;
    assert_eq!(status, 200, "{plan}");
    [
        ("queue", json!({"kind": "loose", "issue": 432, "at": 0})),
        (
            "releases/move",
            json!({"pin": {"issue": 431}, "to": "current", "at": 0}),
        ),
        (
            "releases/move",
            json!({"pin": {"issue": 431}, "to": "next", "at": 0}),
        ),
        ("releases/apply", json!({"basis": plan["plan"]["basis"]})),
    ]
}

/// A person who may read the factory's repository, and even write to it, makes
/// the move `n` of [`moves`] nowhere the factory takes no work from them. They
/// are told so before a word of the move is read, and the session hears
/// nothing.
async fn is_not_theirs(n: usize) {
    let r = rig().await;
    r.tracker.writer("teammate");
    let session = r.signed_in("teammate", TOKEN).await;
    let before = left(&r);
    let (rest, body) = moves(&r, &session).await[n].clone();
    for body in [body, json!("no move")] {
        let (status, said) = r.obeya(&session, "POST", rest, Some(body)).await;
        assert_eq!(left(&r), before, "{rest}");
        assert_eq!((status, &said["title"]), (403, &json!(NOT_YOURS)), "{rest}");
    }
}

#[tokio::test]
async fn the_order_is_moved_by_people_the_factory_takes_work_from() {
    is_not_theirs(0).await;
}

#[tokio::test]
async fn a_place_in_a_release_is_given_by_people_the_factory_takes_work_from() {
    is_not_theirs(1).await;
}

#[tokio::test]
async fn another_release_is_given_by_people_the_factory_takes_work_from() {
    is_not_theirs(2).await;
}

#[tokio::test]
async fn auto_release_is_applied_by_people_the_factory_takes_work_from() {
    is_not_theirs(3).await;
}

/// A move of theirs that does not read is refused with what it lacks.
#[tokio::test]
async fn a_move_that_does_not_read_says_what_it_lacks() {
    let r = rig().await;
    let session = r.session().await;
    let before = left(&r);
    for (rest, says) in [
        ("queue", "the body is not a queue move"),
        (
            "releases/move",
            "The press needs a ticket and a release to move it to.",
        ),
        ("releases/apply", "The press names no plan."),
    ] {
        let (status, said) = r.obeya(&session, "POST", rest, Some(json!({}))).await;
        assert_eq!((status, &said["title"]), (400, &json!(says)), "{rest}");
    }
    assert_eq!(left(&r), before);
}

/// The same moves of somebody the factory takes work from are made.
#[tokio::test]
async fn each_move_is_made_for_a_person_the_factory_takes_work_from() {
    for n in 0..4 {
        let r = rig().await;
        let session = r.session().await;
        let (rest, body) = moves(&r, &session).await[n].clone();
        let (status, said) = r.obeya(&session, "POST", rest, Some(body)).await;
        assert_eq!(status, 200, "{rest}: {said}");
        assert_eq!(r.heard().len(), 1, "{rest}");
    }
}

/// "To the top" is a move too: another person's press writes no note and
/// leaves the order, and their page shows the press greyed out with the why.
#[tokio::test]
async fn to_the_top_is_of_the_people_the_factory_takes_work_from() {
    let r = rig().await;
    r.tracker.writer("teammate");
    let session = r.signed_in("teammate", TOKEN).await;
    let before = left(&r);
    let (status, said) = top(&r, &session).await;
    let why = json!(workshop_sync::ticket_chat::NOT_ALLOWED);
    assert_eq!((status, &said["title"]), (409, &why));
    assert_eq!(left(&r), before);
    let (_, page) = r.obeya(&session, "GET", "ticket/432", None).await;
    let press = page["actions"].as_array().unwrap().iter();
    let press = press.clone().find(|a| a["kind"] == "top").unwrap();
    assert_eq!((&press["enabled"], &press["why"]), (&json!(false), &why));
}

/// A refused move is told in the shape Obeya reads: the person stays signed
/// in and in the factory, and hears the sentence.
#[tokio::test]
async fn a_refused_move_is_an_answer_obeya_reads() {
    let r = rig().await;
    r.tracker.writer("teammate");
    let session = r.signed_in("teammate", TOKEN).await;
    let mut asked: Vec<_> = moves(&r, &session).await.map(|m| (m, 403)).to_vec();
    asked.push((("ticket/432/act", json!({"kind": "top"})), 409));
    let headers = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
        ("x-industry-session", session.as_str()),
    ];
    for ((rest, body), status) in asked {
        let path = format!("/annex/obeya/f/{FACTORY}/{rest}");
        let resp = r.request("POST", &path, &headers, Some(body)).await;
        assert_eq!(resp.status(), status, "{rest}");
        assert!(resp.headers().contains_key("x-industry-apis"), "{rest}");
        let said = resp.into_body().collect().await.unwrap().to_bytes();
        let said: Value = serde_json::from_slice(&said).unwrap();
        let kind = said["type"].as_str().unwrap();
        assert!(kind.starts_with("urn:tehas:industry:"), "{rest}: {said}");
        let title = said["title"].as_str().unwrap();
        let why = [NOT_YOURS, workshop_sync::ticket_chat::NOT_ALLOWED];
        assert!(why.contains(&title), "{rest}: {said}");
    }
    let (status, said) = r.obeya(&session, "GET", "ticket/432", None).await;
    assert_eq!(status, 200, "the person is still in: {said}");
}

async fn top(r: &Rig, session: &str) -> (u16, Value) {
    let press = json!({"kind": "top"});
    r.obeya(session, "POST", "ticket/432/act", Some(press))
        .await
}

/// The order changes once the note is written: a press the tracker refused
/// leaves it, and one it may have taken is finished by the next, which moves
/// the ticket and writes no second note.
#[tokio::test]
async fn to_the_top_moves_the_ticket_once_its_note_is_written() {
    let r = rig().await;
    let session = r.session().await;
    let before = left(&r);
    let maybe = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::Maybe,
    };
    for refusal in [Outcome::Forbidden, maybe] {
        *r.tracker.refuse.lock().unwrap() = Some(refusal);
        let (status, said) = top(&r, &session).await;
        assert_eq!(status, 502, "{said}");
        assert_eq!(left(&r), before);
    }
    *r.tracker.refuse.lock().unwrap() = None;
    let (status, said) = top(&r, &session).await;
    assert_eq!(status, 200, "{said}");
    let first = r.store.order(FACTORY).unwrap().priority;
    assert_eq!(first, [Pin::Issue(432)]);
    assert_eq!(r.tracker.writes().len(), 1);
}

/// Where the note is written and the order cannot be kept, the person is told
/// both: what is on the ticket, and that its place is as it was. The press is
/// finished by the next one that can, with the one note.
#[tokio::test]
async fn to_the_top_whose_order_was_not_kept_is_finished_with_one_note() {
    let r = rig().await;
    // A note is looked for among those posted since the press began.
    r.tracker.world.set_now(At::new(now()));
    let session = r.session().await;
    let (before, _, _) = left(&r);
    let db = r.dir.path().join("chat.db");
    no_order_is_kept(&db);
    let why = json!(
        "Your note is on the ticket, but the order of the work is as it was: it could not be \
         saved. Press it again to finish it: the note is not posted twice."
    );
    for _ in 0..2 {
        let (status, said) = top(&r, &session).await;
        assert_eq!((status, &said["title"]), (409, &why));
        assert_eq!(said["type"], "urn:tehas:industry:conflict");
        assert_eq!(left(&r).0, before);
        assert_eq!(r.tracker.writes().len(), 1);
    }
    let db = rusqlite::Connection::open(&db).unwrap();
    db.execute_batch("DROP TRIGGER full").unwrap();
    let (status, said) = top(&r, &session).await;
    assert_eq!(status, 200, "{said}");
    let first = r.store.order(FACTORY).unwrap().priority;
    assert_eq!(first, [Pin::Issue(432)]);
    assert_eq!(r.tracker.writes().len(), 1);
    // That one is done, so another is a press of its own.
    assert_eq!(top(&r, &session).await.0, 200);
    assert_eq!(r.tracker.writes().len(), 2);
}

/// Where the store keeps nothing at all, the person is told that the next press
/// adds a note.
#[tokio::test]
async fn to_the_top_of_which_nothing_is_kept_says_that_a_note_is_added() {
    let r = rig().await;
    let session = r.session().await;
    let db = r.dir.path().join("chat.db");
    no_order_is_kept(&db);
    let full = "CREATE TRIGGER no_cut BEFORE INSERT ON cut_presses \
                BEGIN SELECT raise(ABORT, 'the disk is full'); END;";
    let db = rusqlite::Connection::open(&db).unwrap();
    db.execute_batch(full).unwrap();
    let (status, said) = top(&r, &session).await;
    assert_eq!(status, 409, "{said}");
    let title = said["title"].as_str().unwrap();
    assert!(
        title.ends_with("Pressing again adds a second note."),
        "{title}"
    );
}

/// From now on the store at `path` keeps no work order.
pub(crate) fn no_order_is_kept(path: &std::path::Path) {
    let full = "CREATE TRIGGER full BEFORE INSERT ON kv WHEN NEW.key = 'order' \
                BEGIN SELECT raise(ABORT, 'the disk is full'); END;";
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch(full).unwrap();
}

/// A refused move is told in a problem's words, with what the door says of
/// itself: never as a sign-in that ended, nor as a repository not theirs.
#[tokio::test]
async fn a_refused_move_is_a_problem_of_its_own() {
    let r = rig().await;
    r.tracker.writer("teammate");
    let session = r.signed_in("teammate", TOKEN).await;
    let headers = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
        ("x-industry-session", &*session),
    ];
    for rest in ["queue", "releases/move", "releases/apply"] {
        let path = format!("/annex/obeya/f/{FACTORY}/{rest}");
        let resp = r.request("POST", &path, &headers, Some(json!({}))).await;
        assert_eq!(resp.status(), 403, "{rest}");
        assert_eq!(resp.headers()["content-type"], "application/problem+json");
        assert!(resp.headers().contains_key("x-industry-apis"), "{rest}");
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        let said: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(said["type"], "urn:tehas:industry:forbidden", "{rest}");
        assert_eq!(said["title"], NOT_YOURS, "{rest}");
    }
}

/// A press to finish is of the same people: who is none of them by now writes
/// nothing and leaves the order. The person's own next press moves the ticket.
#[tokio::test]
async fn to_the_top_is_finished_by_the_people_the_factory_takes_work_from() {
    let r = rig().await;
    r.tracker.writer("teammate");
    let session = r.session().await;
    *r.tracker.shaped.state.lose.lock().unwrap() = Some(crate::site_shaped::Loss::Posted);
    assert_eq!(top(&r, &session).await.0, 502);
    let cut = r.store.cut(FACTORY, 432, JULES).unwrap().unwrap();
    let teammate = workshop_sync::Whose {
        login: "teammate",
        account: "id-teammate",
    };
    r.store
        .set_cut(FACTORY, 432, teammate, &cut, now())
        .unwrap();
    let theirs = r.signed_in("teammate", TOKEN).await;
    let before = left(&r);
    let (status, said) = top(&r, &theirs).await;
    let why = json!(workshop_sync::ticket_chat::NOT_ALLOWED);
    assert_eq!((status, &said["title"]), (409, &why));
    assert_eq!(left(&r), before);
    let (status, said) = top(&r, &session).await;
    assert_eq!(status, 200, "{said}");
    let first = r.store.order(FACTORY).unwrap().priority;
    assert_eq!(first, [Pin::Issue(432)]);
}

/// While the order has not been read, "To the top" writes no note, on the page
/// as from Obeya.
#[tokio::test]
async fn to_the_top_writes_no_note_while_the_order_is_not_read() {
    let r = rig_of(false, false).await;
    let session = r.session().await;
    let before = left(&r);
    let (status, said) = top(&r, &session).await;
    assert_eq!(status, 409, "{said}");
    assert_eq!(left(&r), before);
    let press = Some(json!({"kind": "top"}));
    let origin = format!("http://{LANDING}");
    let headers = [("cookie", &*r.cookie), ("origin", &*origin)];
    let path = format!("/api/{FACTORY}/ticket/432/act");
    let (status, said) = r.send("POST", &path, &headers, press).await;
    assert_eq!(status, 409, "{said}");
    assert!(said.to_string().contains("has not been read"), "{said}");
    assert_eq!(left(&r), before);
}

/// Every press that Obeya brings, as the list of the public routes has them, is
/// for who may read the factory's repository: that is asked before the rest,
/// and nothing is done.
#[tokio::test]
async fn every_press_from_obeya_is_for_who_may_read_the_repository() {
    let list = include_str!("../../../../../api/surface-2.3.txt");
    let route = "route POST /annex/obeya/f/<factory>/";
    let presses: Vec<&str> = list.lines().filter_map(|l| l.strip_prefix(route)).collect();
    for moves in ["queue", "releases/move", "releases/apply"] {
        assert!(presses.contains(&moves), "{moves}: {presses:?}");
    }
    let r = rig_of(true, true).await;
    let session = r.session().await;
    r.tracker.person.hide(true);
    let before = left(&r);
    for press in presses {
        let press = press.replace("<n>", "431");
        let (status, said) = r.obeya(&session, "POST", &press, Some(json!({}))).await;
        let why = json!(workshop_sync::obeya::NOT_A_READER);
        assert_eq!((status, &said["title"]), (403, &why), "{press}");
        assert_eq!(left(&r), before, "{press}");
    }
}

/// Whether `r`'s milestones pass was asked for since the last look.
pub(super) async fn a_pass_is_wanted(r: &Rig) -> bool {
    let wanted = r.app.milestones_wanted(FACTORY).unwrap();
    tokio::time::timeout(Duration::ZERO, wanted.notified())
        .await
        .is_ok()
}

/// A release is of a person who may write to the repository. Another one's
/// presses are refused with that, write nothing and ask for no pass.
#[tokio::test]
async fn a_release_press_of_a_person_who_may_not_write_asks_for_no_pass() {
    let r = rig_of(true, true).await;
    release_github(&r);
    let world = r.tracker.world.clone();
    world.with_account("teammate", AccountKind::Person, Standing::Read);
    let theirs = r.signed_in("teammate", TOKEN).await;
    let session = r.session().await;
    let minor = || Some(json!({"kind": "minor"}));
    for step in ["releases/prepare", "releases/release"] {
        let wrote = r.tracker.world.wrote().len();
        let (refused, said) = r.obeya(&theirs, "POST", step, minor()).await;
        let why = json!("Your account cannot merge in this repository.");
        assert_eq!((refused, &said["title"]), (409, &why), "{step}");
        assert_eq!(r.tracker.world.wrote().len(), wrote, "{step}");
        assert!(!a_pass_is_wanted(&r).await, "{step}");
        let (made, said) = r.obeya(&session, "POST", step, minor()).await;
        assert_eq!(made, 200, "{step}: {said}");
        assert!(a_pass_is_wanted(&r).await, "{step}");
        if step == "releases/prepare" {
            read_prepared(&r, "clean");
        }
    }
}

/// Two urgent tickets in no release, so that Auto release moves both, and the
/// moves that change a release: a ticket's, an epic's with its parts, and
/// that Auto release. Each with how many milestones it writes.
async fn release_moves(r: &Rig, session: &str) -> [(&'static str, Value, usize); 3] {
    let mut view = view();
    view.loose.insert(433, item(433, State::NeedsApproval));
    r.app.synced(FACTORY, view, vec![431]).await.unwrap();
    let mut issues = issues();
    issues.insert(433, issue(433, &["bug"], vec![]));
    r.app.board().open_read(
        FACTORY,
        crate::ports_fake::open_items(issues),
        BTreeMap::new(),
    );
    let (status, plan) = r
        .obeya(session, "POST", "releases/plan", Some(json!({})))
        .await;
    assert_eq!((status, &plan["moved"]), (200, &json!(2)), "{plan}");
    let to = |pin: Value, to: &str| json!({"pin": pin, "to": to, "at": 0});
    [
        ("releases/move", to(json!({"issue": 431}), "next"), 1),
        ("releases/move", to(json!({"epic": 405}), "backlog"), 3),
        ("releases/apply", json!({"basis": plan["plan"]["basis"]}), 2),
    ]
}

/// A move between releases is of a person on the factory's list who may write
/// to the repository, by the rule of a pull on the Milestones page. Without
/// either, nothing of it is written, kept or heard, no pass is asked for, and
/// the person stays signed in. With both, the right is asked once a move,
/// however many tickets it holds.
#[tokio::test]
async fn a_move_between_releases_is_of_a_person_on_the_list_who_may_write() {
    let write = workshop_sync::milestones::MAY_NOT_PULL;
    for (login, standing, want, why) in [
        ("teammate", Standing::Write, 403, NOT_YOURS),
        ("teammate", Standing::Read, 403, NOT_YOURS),
        ("jules", Standing::Read, 409, write),
        ("jules", Standing::Write, 200, ""),
    ] {
        for n in 0..3 {
            let r = rig().await;
            let world = r.tracker.world.clone();
            world.with_account(login, AccountKind::Person, standing);
            let session = r.signed_in(login, TOKEN).await;
            let (rest, body, writes) = release_moves(&r, &session).await[n].clone();
            let what = format!("{login}, {standing:?}, {rest} {body}");
            let (before, asked) = (left(&r), r.tracker.person.standings_asked());
            let (status, said) = r.obeya(&session, "POST", rest, Some(body)).await;
            assert_eq!(status, want, "{what}: {said}");
            let asked = r.tracker.person.standings_asked() - asked;
            if want == 200 {
                assert_eq!(r.milestone_writes().len(), writes, "{what}");
                assert_eq!(asked, 1, "{what}");
            } else {
                assert_eq!(said["title"], why, "{what}");
                assert_eq!(left(&r), before, "{what}");
            }
            assert_eq!(a_pass_is_wanted(&r).await, want == 200, "{what}");
            let (status, _) = r.obeya(&session, "GET", "tickets", None).await;
            assert_eq!(status, 200, "{what}: still signed in");
        }
    }
}

/// While it cannot be read whether the person may write, a move between
/// releases says so and writes nothing; the code host refusing the factory's
/// app there signs nobody out, and the same move is made once it answers.
#[tokio::test]
async fn a_move_between_releases_says_when_the_right_to_write_could_not_be_read() {
    let gone = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::No,
    };
    let odd = Outcome::Unread(tehas_ports::Unread::Malformed);
    for fault in [Outcome::SignedOut, gone, odd] {
        for n in 0..3 {
            let r = rig().await;
            let session = r.session().await;
            let (rest, body, writes) = release_moves(&r, &session).await[n].clone();
            let what = format!("{fault:?}, {rest} {body}");
            let before = left(&r);
            r.tracker.person.standing_fails(Some(fault.clone()));
            let (status, said) = r.obeya(&session, "POST", rest, Some(body.clone())).await;
            assert_eq!(status, 502, "{what}: {said}");
            let title = said["title"].as_str().unwrap();
            assert!(title.contains("could not be read"), "{what}: {title}");
            assert_eq!(left(&r), before, "{what}");
            r.tracker.person.standing_fails(None);
            let (status, said) = r.obeya(&session, "POST", rest, Some(body)).await;
            assert_eq!(status, 200, "{what}: {said}");
            assert_eq!(r.milestone_writes().len(), writes, "{what}");
        }
    }
}

/// A person whose own sign-in the code host no longer takes is asked to sign
/// in again, and nothing of the move is written.
#[tokio::test]
async fn a_move_between_releases_of_a_person_who_is_signed_out_says_so() {
    let r = rig().await;
    let session = r.session().await;
    let (rest, body, _) = release_moves(&r, &session).await[2].clone();
    let before = left(&r);
    let Actor::Person(key) = r.jules_actor() else {
        panic!("jules is a person")
    };
    r.tracker.world.sign_out(&key);
    let (status, said) = r.obeya(&session, "POST", rest, Some(body)).await;
    assert_eq!((status, &said["title"]), (401, &json!("sign in first")));
    assert_eq!(left(&r), before);
    let (status, _) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 401, "the session ended");
}

/// A place within the same release writes no milestone, so it asks for the
/// list alone, as the order of the queue does.
#[tokio::test]
async fn a_place_within_a_release_asks_for_the_list_alone() {
    let r = rig().await;
    let world = r.tracker.world.clone();
    world.with_account("jules", AccountKind::Person, Standing::Read);
    let session = r.session().await;
    let (rest, body) = moves(&r, &session).await[1].clone();
    let asked = r.tracker.person.standings_asked();
    let (status, said) = r.obeya(&session, "POST", rest, Some(body)).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(r.tracker.person.standings_asked(), asked);
    assert!(r.milestone_writes().is_empty());
}

/// While the factory's list is not known, a move says so, never that it is
/// not the person's to make.
#[tokio::test]
async fn a_move_says_when_the_list_could_not_be_read() {
    let r = rig_reporting(
        true,
        false,
        settings::Roll::Off,
        settings::Milestones::Industry,
        crate::support::obeya_keys(),
        true,
        false,
    )
    .await;
    let session = r.session().await;
    let before = left(&r);
    for (rest, body) in moves(&r, &session).await {
        let (status, said) = r.obeya(&session, "POST", rest, Some(body)).await;
        assert_eq!(status, 502, "{rest}: {said}");
        let title = said["title"].as_str().unwrap();
        assert!(title.contains("could not be read"), "{rest}: {title}");
        assert_eq!(left(&r), before, "{rest}");
    }
}
