//! A press on a ticket is done when its last step is. One whose comment is on
//! the ticket and whose rest is not is finished by the same press, also after
//! the site refused it in between, with one comment in all.

use super::*;
use crate::site_shaped::Loss;

/// The ticket, the press, and whether what it leaves on the ticket is there.
type Pressed = (u64, Value, fn(&Rig) -> bool);

/// Each press that writes a comment and then does something more.
fn presses() -> Vec<Pressed> {
    fn marked(r: &Rig, n: u64, label: &str) -> bool {
        read(r, n).ticket.digest.marks.contains(&mark_of(label))
    }
    vec![
        (407, json!({"kind": "hold", "reason": "Wait."}), |r| {
            !marked(r, 407, ticket::READY)
        }),
        (432, json!({"kind": "start"}), |r| {
            marked(r, 432, ticket::READY)
        }),
        (432, json!({"kind": "plan"}), |r| {
            marked(r, 432, ticket::PLAN)
        }),
        (432, json!({"kind": "refine"}), |r| {
            marked(r, 432, ticket::REFINE)
        }),
        (431, json!({"kind": "retry"}), |r| {
            marked(r, 431, ticket::READY)
        }),
        (436, json!({"kind": "release"}), |r| {
            marked(r, 436, ticket::READY)
        }),
        (
            407,
            json!({"kind": "close", "reason": "not_planned", "note": "Not now."}),
            |r| !workshop_sync::ticket_chat::is_open(&read(r, 407)),
        ),
        (432, json!({"kind": "top"}), |r| {
            r.store.order(FACTORY).unwrap().priority == [Pin::Issue(432)]
        }),
    ]
}

/// Ticket `n` as the site has it now.
fn read(r: &Rig, n: u64) -> tehas_ports::WorkItem {
    let site = r.tracker.site();
    let mut board = site
        .board(&Actor::Ours(Scope::Read), Caller::new("test"))
        .unwrap();
    board
        .work_item(&r.tracker.world.key(n), &page_ask())
        .unwrap()
}

async fn act(r: &Rig, session: &str, n: u64, press: &Value) -> (u16, Value) {
    let path = format!("ticket/{n}/act");
    r.obeya(session, "POST", &path, Some(press.clone())).await
}

/// A rig with a ticket that is held, 436, beside its others.
async fn rig_with_a_hold() -> Rig {
    let r = rig_filing_now().await;
    let (text, marker) = ticket::hold("jules", "Wait.", &[]);
    r.tracker.insert(issue(436, &[], vec![]));
    let world = r.tracker.world.clone();
    world.ticket(436, |t| t.comment_marked("jules", &text, vec![marker]));
    r
}

/// The answer to the comment is lost and the press that would finish it is
/// refused: the third does the rest, with the one comment.
#[tokio::test]
async fn a_press_whose_end_was_refused_is_finished_by_the_next() {
    for (n, press, done) in presses() {
        for refusal in [
            Outcome::Forbidden,
            Outcome::Unavailable {
                why: Passing::Server,
                sent: Sent::No,
            },
            Outcome::Unavailable {
                why: Passing::Timeout,
                sent: Sent::Maybe,
            },
        ] {
            let what = format!("{press} {refusal:?}");
            let r = rig_with_a_hold().await;
            let session = r.session().await;
            r.lose(Loss::Posted);
            let (status, said) = act(&r, &session, n, &press).await;
            assert_eq!(status, 502, "{what}: {said}");
            assert!(!done(&r), "{what}: not done yet");
            r.refuse(Some(refusal));
            for _ in 0..2 {
                let (status, said) = act(&r, &session, n, &press).await;
                assert_eq!(status, 502, "{what}: {said}");
            }
            r.refuse(None);
            let (status, said) = act(&r, &session, n, &press).await;
            assert_eq!(status, 200, "{what}: {said}");
            assert!(done(&r), "{what}: the rest is done");
            let wrote = r.tracker.writes();
            assert_eq!(wrote.len(), 1, "{what}: {wrote:?}");
        }
    }
}

/// A repeat that finds the comment on the ticket answers the comment's address,
/// and so does each one after it.
#[tokio::test]
async fn a_repeat_that_finds_the_comment_answers_its_address() {
    for loss in [Loss::Posted, Loss::PostedUnread] {
        let r = rig_filing_now().await;
        let session = r.session().await;
        r.lose(loss);
        let press = asked_with_key("One word.", "chat-9");
        let path = "ticket/432/comment";
        let (status, said) = r.obeya(&session, "POST", path, Some(press.clone())).await;
        assert_eq!(status, 502, "{loss:?}: {said}");
        let there = read(&r, 432)
            .ticket_comments()
            .items
            .last()
            .unwrap()
            .link
            .clone();
        for _ in 0..2 {
            let (status, said) = r.obeya(&session, "POST", path, Some(press.clone())).await;
            assert_eq!(status, 200, "{loss:?}: {said}");
            assert_eq!(said["url"], there.as_str(), "{loss:?}");
        }
        assert_eq!(r.posted(432, "One word.").len(), 1, "{loss:?}");
    }
}

/// A hold that is done is done: the same person's next one and another
/// person's are told that it is held, and write nothing.
#[tokio::test]
async fn a_hold_that_was_finished_is_held_already() {
    let r = rig_filing_now().await;
    let session = r.session().await;
    let hold = json!({"kind": "hold", "reason": "Wait."});
    r.lose(Loss::Posted);
    assert_eq!(act(&r, &session, 407, &hold).await.0, 502);
    assert_eq!(act(&r, &session, 407, &hold).await.0, 200);
    r.tracker.writer("teammate");
    let mate = r.signed_in("teammate", TOKEN).await;
    let other = json!({"kind": "hold", "reason": "Another reason."});
    // Until the factory has looked, the person's own is told that it is sent.
    let (status, said) = act(&r, &session, 407, &hold).await;
    let sent = json!(workshop_sync::ticket_chat::SENT);
    assert_eq!((status, &said["title"]), (409, &sent));
    r.store.clear_pending(FACTORY, 407).unwrap();
    for (who, press) in [(&session, &hold), (&session, &other), (&mate, &hold)] {
        let (status, said) = act(&r, who, 407, press).await;
        assert_eq!(status, 409, "{said}");
        assert_eq!(said["title"], "It is held already.");
    }
    assert_eq!(r.tracker.writes().len(), 1);
}

/// A half-done hold and a read of the ticket that fails: nothing is said of the
/// hold and nothing is written, and the next press finishes it.
#[tokio::test]
async fn a_read_that_fails_leaves_a_half_done_hold_as_it_is() {
    let r = rig_filing_now().await;
    let session = r.session().await;
    let hold = json!({"kind": "hold", "reason": "Wait."});
    r.lose(Loss::Posted);
    assert_eq!(act(&r, &session, 407, &hold).await.0, 502);
    *r.tracker.shaped.state.fail_board.lock().unwrap() = Some(Outcome::Unavailable {
        why: Passing::Server,
        sent: Sent::No,
    });
    assert_eq!(act(&r, &session, 407, &hold).await.0, 502);
    assert_eq!(r.tracker.writes().len(), 1);
    let (status, said) = act(&r, &session, 407, &hold).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(r.tracker.writes().len(), 1);
    assert_eq!(read(&r, 407).ticket.digest.marks, []);
}

/// Who may only read finishes nothing: the code host refuses them as it does
/// any press of theirs, and another person's half-done press is not theirs.
#[tokio::test]
async fn a_half_done_press_gives_nobody_a_right() {
    let r = rig_filing_now().await;
    let session = r.session().await;
    let start = json!({"kind": "start"});
    let mate = r.signed_in("teammate", TOKEN).await;
    let refused = act(&r, &mate, 432, &start).await;
    let why = json!(workshop_sync::ticket_chat::NOT_ALLOWED);
    assert_eq!((refused.0, &refused.1["title"]), (409, &why));
    r.lose(Loss::Posted);
    assert_eq!(act(&r, &session, 432, &start).await.0, 502);
    assert_eq!(act(&r, &mate, 432, &start).await, refused);
    let marks = read(&r, 432).ticket.digest.marks;
    assert!(!marks.contains(&mark_of(ticket::READY)), "{marks:?}");
    assert_eq!(r.tracker.writes().len(), 1);
}
