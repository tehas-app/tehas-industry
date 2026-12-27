//! The key of Obeya's comment after a press that failed: free where nothing was
//! written, so that the same press goes at once, and held where the comment may
//! be on the ticket.

use super::*;

const WAITS: &str = "account id-jules waits";
const CUT: &str = "account id-jules cut log";

async fn press(r: &Rig, who: &Who) -> (u16, Value) {
    Road::Comment.press(r, who, WORDS).await
}

/// The press goes through: the answer has the address, and the comment is on
/// the ticket once.
async fn goes(r: &Rig, who: &Who, what: &str) {
    let told = Road::Comment.told(&press(r, who).await);
    assert!(!told.is_empty(), "{what}");
    assert_eq!(r.posted(432, WORDS), ["jules"], "{what}");
    assert_eq!(r.rows(), [format!("account id-jules {told}")], "{what}");
}

#[tokio::test]
async fn a_comment_the_site_refused_goes_at_the_next_press() {
    let not_sent = Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::No,
    };
    for (outcome, answer) in [
        (Outcome::Forbidden, 502),
        (not_sent, 502),
        (Outcome::SignedOut, 401),
    ] {
        let what = format!("{outcome:?}");
        let r = rig_filing_now().await;
        let who = r.signs_in("jules", "id-jules").await;
        r.refuse(Some(outcome));
        let (status, body) = press(&r, &who).await;
        assert_eq!(status, answer, "{what}: {body}");
        assert_eq!(r.posted(432, WORDS).len(), 0, "{what}");
        assert_eq!(r.rows(), [""; 0], "{what}: neither a key nor a cut press");
        r.refuse(None);
        let who = r.signs_in("jules", "id-jules").await;
        goes(&r, &who, &what).await;
    }
}

/// Work on the ticket begins between the two reads of a press.
#[tokio::test]
async fn a_comment_the_ticket_took_no_longer_goes_once_it_does() {
    let r = rig_filing_now().await;
    let who = r.signs_in("jules", "id-jules").await;
    let world = r.tracker.world.clone();
    r.tracker.person.after_read(move || {
        world.ticket(432, |t| {
            t.mark(mark_of(ticket::READY))
                .mark(mark_of(ticket::RUNNING))
        });
    });
    let (status, body) = press(&r, &who).await;
    assert_eq!(status, 409, "{body}");
    assert_ne!(body["title"], workshop::web::KEY_ON_WAY);
    let again = press(&r, &who).await;
    assert_eq!(again, (status, body), "the ticket's own words again");
    assert_eq!(r.posted(432, WORDS).len(), 0);
    assert_eq!(r.rows(), [""; 0]);
}

/// The site did not say what became of the comment. Where nothing tells it, the
/// same press is told that the first one is on its way, and posts nothing.
#[tokio::test]
async fn a_comment_that_may_be_there_is_not_posted_again() {
    for (loss, there) in [
        (Some(Loss::Posted), 1),
        (Some(Loss::PostedUnread), 1),
        (Some(Loss::Unread), 0),
        (None, 0),
    ] {
        let r = rig_filing_now().await;
        let who = r.signs_in("jules", "id-jules").await;
        match loss {
            Some(loss) => r.lose(loss),
            None => r.refuse(Some(unheard())),
        }
        let (status, body) = press(&r, &who).await;
        assert_eq!(status, 502, "{loss:?}: {body}");
        r.refuse(None);
        assert!(r.rows().contains(&WAITS.to_owned()), "{loss:?}");
        // Another press of the person has taken the place of the cut one.
        r.store.clear_cut(FACTORY, 432, JULES).unwrap();
        for _ in 0..2 {
            let (status, body) = press(&r, &who).await;
            assert_eq!(status, 409, "{loss:?}: {body}");
            assert_eq!(body["title"], workshop::web::KEY_ON_WAY, "{loss:?}");
            assert_eq!(r.posted(432, WORDS).len(), there, "{loss:?}");
            assert_eq!(r.rows(), [WAITS], "{loss:?}");
        }
    }
}

/// The press that would finish a cut one is refused: the key and the cut both
/// stay, and the next press finishes it with one comment in all.
#[tokio::test]
async fn a_cut_comment_whose_end_was_refused_is_finished_by_the_next_press() {
    for (loss, there) in [(Loss::Posted, 1), (Loss::Unread, 0)] {
        let what = format!("{loss:?}");
        let r = rig_filing_now().await;
        let who = r.signs_in("jules", "id-jules").await;
        r.lose(loss);
        assert_eq!(press(&r, &who).await.0, 502, "{what}");
        r.refuse(Some(Outcome::Forbidden));
        let (status, body) = press(&r, &who).await;
        assert_eq!(status, 502, "{what}: {body}");
        assert_eq!(r.posted(432, WORDS).len(), there, "{what}");
        assert_eq!(r.rows(), [CUT, WAITS], "{what}");
        r.refuse(None);
        assert_eq!(press(&r, &who).await.0, 200, "{what}");
        assert_eq!(r.posted(432, WORDS), ["jules"], "{what}");
        let rows = r.rows();
        assert_eq!(rows.len(), 1, "{what}: {rows:?}");
        assert_ne!(rows[0], WAITS, "{what}");
        assert_eq!(press(&r, &who).await.0, 200, "{what}");
        assert_eq!(r.posted(432, WORDS), ["jules"], "{what}");
    }
}

/// The site as it may have taken a write whose answer never came.
fn unheard() -> Outcome {
    Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::Maybe,
    }
}

/// A press that no answer came to: the next one looks on the ticket, and posts
/// the comment only where it is not there.
#[tokio::test]
async fn a_comment_that_was_not_heard_of_is_there_once_after_the_next_press() {
    for road in [Road::Page, Road::Comment] {
        for there in [true, false] {
            let what = format!("{road:?} {there}");
            let r = rig_filing_now().await;
            let who = r.signs_in("jules", "id-jules").await;
            if there {
                let world = r.tracker.world.clone();
                *r.tracker.as_refused.lock().unwrap() = Some(Box::new(move || {
                    world.ticket(432, |t| t.comment("jules", WORDS));
                }));
            }
            r.refuse(Some(unheard()));
            let before = r.tracker.comment_ids(432).len();
            let (status, body) = road.press(&r, &who, WORDS).await;
            assert_eq!(status, 502, "{what}: {body}");
            let said = body["title"].as_str().unwrap();
            assert!(said.contains("Press it again"), "{what}: {said}");
            assert_eq!(r.posted(432, WORDS).len(), 0, "{what}");
            r.refuse(None);
            for _ in 0..2 {
                let (status, body) = road.press(&r, &who, WORDS).await;
                assert_eq!(status, 200, "{what}: {body}");
                let now_there = r.tracker.comment_ids(432).len();
                assert_eq!(now_there, before + 1, "{what}");
            }
        }
    }
}

/// So with a press that writes more than its comment: all of it is done by the
/// next one, with one comment.
#[tokio::test]
async fn no_press_that_was_not_heard_of_writes_its_comment_twice() {
    let close = json!({"kind": "close", "reason": "not_planned", "note": "Not now."});
    let withdraw = json!({"reason": "Filed twice."});
    for (path, body, note) in [
        ("act", hold("Wait."), "Wait."),
        ("act", close, "Not now."),
        ("withdraw", withdraw, "Withdrawn by jules: Filed twice."),
    ] {
        let path = format!("ticket/432/{path}");
        let r = ready().await;
        let who = r.signs_in("jules", "id-jules").await;
        let press = async || {
            r.obeya(&who.session, "POST", &path, Some(body.clone()))
                .await
        };
        r.refuse(Some(unheard()));
        let (status, got) = press().await;
        assert_eq!(status, 502, "{note}: {got}");
        let said = got["title"].as_str().unwrap();
        let word = match path.ends_with("act") {
            true => "did not say whether the note was posted",
            false => "was asked to withdraw the issue",
        };
        assert!(said.contains(word), "{note}: {said}");
        assert!(r.tracker.writes().is_empty(), "{note}");
        r.refuse(None);
        let (status, got) = press().await;
        assert_eq!(status, 200, "{note}: {got}");
        let wrote = r.tracker.writes();
        assert_eq!(wrote.len(), 1, "{note}: {wrote:?}");
        assert!(wrote[0].1.comment.contains(note), "{note}: {wrote:?}");
        let done = wrote[0].1.close.is_some() || wrote[0].1.remove == [ticket::READY];
        assert!(done, "{note}: {wrote:?}");
    }
}

/// Lets the presses that stand before the site go when a test ends, however it
/// ends: the runtime waits for them.
struct Held(Arc<crate::site_shaped::State>);

impl Drop for Held {
    fn drop(&mut self) {
        self.0.holding.store(false, Ordering::SeqCst);
    }
}

/// The next read of a ticket fails, once another press stands before the site.
fn fail_beside(state: &Arc<crate::site_shaped::State>) {
    let there = state.arrived.load(Ordering::SeqCst);
    let at = Arc::clone(state);
    *state.as_failed.lock().unwrap() = Some(Box::new(move || {
        let began = std::time::Instant::now();
        while at.arrived.load(Ordering::SeqCst) == there {
            if began.elapsed() > Duration::from_secs(5) {
                drop(Held(at));
                panic!("no other press");
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }));
    *state.fail_board.lock().unwrap() = Some(Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::No,
    });
}

/// Two presses of the same words have read one cut press. One takes it and
/// stands before the site, and the other's read of the ticket fails: the key is
/// still held, so a third press posts nothing.
#[tokio::test]
async fn a_press_that_fails_beside_another_does_not_free_its_key() {
    let bare = json!({"text": WORDS, "answers_ask": true});
    let keyed = json!({"text": WORDS, "answers_ask": true, "key": KEY});
    // The cut press, and the one that takes it. The one that fails has the key.
    for (cut, taker) in [(&keyed, &keyed), (&keyed, &bare), (&bare, &bare)] {
        let what = format!("{cut} {taker}");
        let r = rig_filing_now().await;
        let who = r.signs_in("jules", "id-jules").await;
        let press = async |body: &Value| {
            let body = Some(body.clone());
            r.obeya(&who.session, "POST", "ticket/432/comment", body)
                .await
        };
        r.lose(Loss::Unread);
        assert_eq!(press(cut).await.0, 502, "{what}");
        assert_eq!(r.posted(432, WORDS).len(), 0, "{what}");

        r.hold(true);
        let _held = Held(Arc::clone(&r.tracker.shaped.state));
        // Both have read the cut when they first write to the store, which
        // waits while the database is held. A thread of its own lets it go,
        // since one of them waits on the server's.
        let db = r.db();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        let state = Arc::clone(&r.tracker.shaped.state);
        let person = r.tracker.person.clone();
        let reads_later = taker == &keyed;
        let lets_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1000));
            match reads_later {
                // Each reads the ticket after its claim: the second one fails.
                true => person.after_read(move || fail_beside(&state)),
                false => fail_beside(&state),
            }
            db.execute_batch("COMMIT").unwrap();
        });
        let ended = tokio::sync::Notify::new();
        let ends = async |body: &Value| {
            let got = press(body).await;
            ended.notify_one();
            got
        };
        let third = async {
            let one = tokio::time::timeout(Duration::from_secs(10), ended.notified());
            one.await.expect("one press has failed");
            let rows = r.rows();
            let go = async {
                tokio::time::sleep(Duration::from_millis(500)).await;
                r.hold(false);
            };
            (rows, tokio::join!(press(&keyed), go).0)
        };
        let takes = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            ends(taker).await
        };
        let (one, two, (rows, third)) = tokio::join!(ends(&keyed), takes, third);
        lets_go.join().unwrap();
        let mut answers = [one.0, two.0];
        answers.sort_unstable();
        assert_eq!(answers, [200, 502], "{what}: {one:?} {two:?}");
        assert_eq!(r.posted(432, WORDS), ["jules"], "{what}: {third:?}");
        assert_eq!(rows, [WAITS], "{what}");
        assert_eq!(third.0, 409, "{what}: {third:?}");
        assert_eq!(third.1["title"], workshop::web::KEY_ON_WAY, "{what}");
    }
}

/// A cut comment that is not on the ticket, and a sign-in that ended by the
/// next press: the page is not told that nothing was done, and the press after
/// it posts the comment once.
#[tokio::test]
async fn an_ended_sign_in_over_a_cut_comment_is_no_refusal() {
    let r = rig_filing_now().await;
    let who = r.signs_in("jules", "id-jules").await;
    r.lose(Loss::Unread);
    assert_eq!(Road::Page.press(&r, &who, WORDS).await.0, 502);
    r.refuse(Some(Outcome::SignedOut));
    let (status, body) = Road::Page.press(&r, &who, WORDS).await;
    assert_eq!(status, 502, "{body}");
    let said = body["title"].as_str().unwrap();
    assert!(said.starts_with("Your sign-in ended"), "{said}");
    assert_eq!(r.rows(), [CUT, WAITS]);
    r.refuse(None);
    let who = r.signs_in("jules", "id-jules").await;
    whole(&Road::Page.press(&r, &who, WORDS).await);
    assert_eq!(r.posted(432, WORDS), ["jules"]);
}

/// The store cannot keep the cut press, so only the press itself knows that its
/// comment may be there: its key waits, and the same press posts nothing.
#[tokio::test]
async fn a_comment_whose_cut_press_was_not_kept_is_not_posted_again() {
    let full = "CREATE TRIGGER full BEFORE INSERT ON cut_presses
                BEGIN SELECT RAISE(ABORT, 'full'); END";
    for (road, status, told) in [
        (Road::Page, 502, "still on its way"),
        (Road::Comment, 409, workshop::web::KEY_ON_WAY),
    ] {
        let r = rig_filing_now().await;
        let who = r.signs_in("jules", "id-jules").await;
        r.db().execute_batch(full).unwrap();
        r.lose(Loss::Posted);
        let first = road.press(&r, &who, WORDS).await;
        assert_eq!(first.0, 502, "{road:?}: {first:?}");
        let rows = r.rows();
        let again = road.press(&r, &who, WORDS).await;
        assert_eq!(r.posted(432, WORDS), ["jules"], "{road:?}: {again:?}");
        assert_eq!(rows, [WAITS], "{road:?}");
        assert_eq!(again.0, status, "{road:?}: {again:?}");
        let said = again.1["title"].as_str().unwrap();
        assert!(said.contains(told), "{road:?}: {said}");
    }
}
