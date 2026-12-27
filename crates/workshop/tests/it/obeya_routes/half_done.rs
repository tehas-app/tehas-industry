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

/// Two at once of a press that is half done, and two at once of a new one: the
/// ticket has one comment, and the second is told so or that it is done.
#[tokio::test]
async fn two_presses_at_once_leave_one_comment() {
    for half in [true, false] {
        for (n, press, done) in presses() {
            let what = format!("{press} half done: {half}");
            let r = rig_with_a_hold().await;
            let session = r.session().await;
            if half {
                r.lose(Loss::Posted);
                assert_eq!(act(&r, &session, n, &press).await.0, 502, "{what}");
                r.tracker.shaped.state.arrived.store(0, Ordering::SeqCst);
            }
            r.hold(true);
            let second = async {
                r.arrived().await;
                let go = async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    r.hold(false);
                };
                tokio::join!(act(&r, &session, n, &press), go).0
            };
            let (first, second) = tokio::join!(act(&r, &session, n, &press), second);
            assert_eq!(first.0, 200, "{what}: {first:?}");
            let wrote = r.tracker.writes();
            assert_eq!(wrote.len(), 1, "{what}: {second:?} {wrote:?}");
            assert_eq!(second.0, 409, "{what}: {second:?}");
            assert_eq!(second.1["title"], workshop::web::CUT_TAKEN, "{what}");
            assert!(done(&r), "{what}");
        }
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

/// A word to the logbook in between is no end of the press that is half done.
#[tokio::test]
async fn a_half_done_press_is_finished_after_a_comment_in_between() {
    for (n, press, done) in presses() {
        let r = rig_with_a_hold().await;
        let session = r.session().await;
        r.lose(Loss::Posted);
        assert_eq!(act(&r, &session, n, &press).await.0, 502, "{press}");
        let word = json!({"text": "One word.", "answers_ask": true});
        let path = format!("ticket/{n}/comment");
        let (status, said) = r.obeya(&session, "POST", &path, Some(word)).await;
        assert_eq!(status, 200, "{press}: {said}");
        let (status, said) = act(&r, &session, n, &press).await;
        assert_eq!(status, 200, "{press}: {said}");
        assert!(done(&r), "{press}: the rest is done");
        let wrote = r.tracker.writes();
        assert_eq!(wrote.len(), 2, "{press}: {wrote:?}");
    }
}

/// So with "To the top", which leaves the ticket's state as it is too.
#[tokio::test]
async fn a_half_done_press_is_finished_after_a_move_in_between() {
    let r = rig_filing_now().await;
    let session = r.session().await;
    let start = json!({"kind": "start"});
    r.lose(Loss::Posted);
    assert_eq!(act(&r, &session, 432, &start).await.0, 502);
    let top = act(&r, &session, 432, &json!({"kind": "top"})).await;
    assert_eq!(top.0, 200, "{top:?}");
    let (status, said) = act(&r, &session, 432, &start).await;
    assert_eq!(status, 200, "{said}");
    let marks = read(&r, 432).ticket.digest.marks;
    assert!(marks.contains(&mark_of(ticket::READY)), "{marks:?}");
    let wrote = r.tracker.writes();
    assert_eq!(wrote.len(), 2, "{wrote:?}");
}

/// A press of the pages waits for an equal one from Obeya, and finds what that
/// one did.
#[tokio::test]
async fn a_press_of_the_page_waits_for_the_one_from_obeya() {
    let r = rig_filing_now().await;
    let session = r.session().await;
    let hold = json!({"kind": "hold", "reason": "Wait."});
    r.hold(true);
    let page = async {
        r.arrived().await;
        let go = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            r.hold(false);
        };
        tokio::join!(r.act(&r.cookie, 407, hold.clone()), go).0
    };
    let (first, second) = tokio::join!(act(&r, &session, 407, &hold), page);
    assert_eq!(first.0, 200, "{first:?}");
    let sent = json!(workshop_sync::ticket_chat::SENT);
    assert_eq!((second.0, &second.1["title"]), (409, &sent));
    assert_eq!(r.tracker.writes().len(), 1);
}

/// So with a withdrawal: refused in between, or twice at once, it closes the
/// ticket with one comment.
#[tokio::test]
async fn a_withdrawal_is_finished_with_one_comment() {
    let body = json!({"reason": "Filed twice."});
    let path = "ticket/432/withdraw";
    let r = rig_filing_now().await;
    let session = r.session().await;
    let press = || r.obeya(&session, "POST", path, Some(body.clone()));
    r.lose(Loss::Posted);
    assert_eq!(press().await.0, 502);
    r.refuse(Some(Outcome::Forbidden));
    assert_eq!(press().await.0, 403);
    r.refuse(None);
    let (status, said) = press().await;
    assert_eq!(status, 200, "{said}");
    assert!(!workshop_sync::ticket_chat::is_open(&read(&r, 432)));
    assert_eq!(r.tracker.writes().len(), 1);

    let r = rig_filing_now().await;
    let session = r.session().await;
    let press = || r.obeya(&session, "POST", path, Some(body.clone()));
    r.hold(true);
    let second = async {
        r.arrived().await;
        let go = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            r.hold(false);
        };
        tokio::join!(press(), go).0
    };
    let (first, second) = tokio::join!(press(), second);
    assert_eq!(first.0, 200, "{first:?}");
    let wrote = r.tracker.writes();
    assert_eq!(wrote.len(), 1, "{second:?} {wrote:?}");
    let taken = json!(workshop::web::CUT_TAKEN);
    assert_eq!((second.0, &second.1["title"]), (409, &taken));
}

/// Lets every press at the site go when a test ends, however it ends: the
/// runtime waits for them.
struct Goes(Arc<crate::site_shaped::State>);

impl Drop for Goes {
    fn drop(&mut self) {
        self.0.holding.store(false, Ordering::SeqCst);
        *self.0.slow.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Waits until `n` presses have come to the site, for five seconds at most.
async fn have_arrived(r: &Rig, n: usize) {
    let arrived = &r.tracker.shaped.state.arrived;
    let began = std::time::Instant::now();
    while arrived.load(Ordering::SeqCst) < n && began.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// How a hold ends before the same hold is pressed again on the page.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ends {
    /// Released from Obeya.
    FromObeya,
    /// Released from Obeya, and the page's press waits for that one.
    WhileItWaits,
    /// Released on the code host itself.
    AtTheSite,
}

/// The answer of a press is kept for the equal ones that waited behind it. The
/// same press later is made, also while a slow press of somebody else from
/// Obeya is there all the time.
#[tokio::test]
async fn a_press_that_waited_behind_no_equal_one_is_made() {
    for ends in [Ends::FromObeya, Ends::WhileItWaits, Ends::AtTheSite] {
        let r = rig_filing_now().await;
        let session = r.session().await;
        r.tracker.writer("teammate");
        let mate = r.signed_in("teammate", TOKEN).await;
        let hold = json!({"kind": "hold", "reason": "Wait."});
        let release = json!({"kind": "release"});
        let state = Arc::clone(&r.tracker.shaped.state);
        let _goes = Goes(Arc::clone(&state));
        *state.slow.lock().unwrap() = Some("teammate".into());
        r.hold(true);
        let slow = async {
            // The page's press has the turn first.
            have_arrived(&r, 1).await;
            let theirs = json!({"kind": "hold", "reason": "Mine."});
            act(&r, &mate, 407, &theirs).await
        };
        let rest = async {
            let go = async {
                have_arrived(&r, 2).await;
                r.hold(false);
            };
            let (first, ()) = tokio::join!(r.act(&r.cookie, 407, hold.clone()), go);
            assert_eq!(first.0, 200, "{ends:?}: {first:?}");
            let again = match ends {
                Ends::FromObeya => {
                    let released = act(&r, &session, 407, &release).await;
                    assert_eq!(released.0, 200, "{ends:?}: {released:?}");
                    r.act(&r.cookie, 407, hold.clone()).await
                }
                Ends::WhileItWaits => {
                    r.hold(true);
                    let again = async {
                        have_arrived(&r, 3).await;
                        let go = async {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            r.hold(false);
                        };
                        tokio::join!(r.act(&r.cookie, 407, hold.clone()), go).0
                    };
                    let (released, again) = tokio::join!(act(&r, &session, 407, &release), again);
                    assert_eq!(released.0, 200, "{ends:?}: {released:?}");
                    again
                }
                Ends::AtTheSite => {
                    let world = r.tracker.world.clone();
                    world.ticket(407, |t| t.mark(mark_of(ticket::READY)));
                    // As the sync does once the ticket has moved.
                    r.store.clear_pending(FACTORY, 407).unwrap();
                    r.act(&r.cookie, 407, hold.clone()).await
                }
            };
            assert_eq!(again.0, 200, "{ends:?}: {again:?}");
            let marks = read(&r, 407).ticket.digest.marks;
            assert_eq!(marks, [], "{ends:?}: it is held again");
            let held = r.tracker.writes();
            let held = held.iter().filter(|w| w.1.comment.contains("Wait."));
            assert_eq!(held.count(), 2, "{ends:?}: said done and not made");
            *state.slow.lock().unwrap() = None;
        };
        tokio::join!(slow, rest);
    }
}

/// Equal presses of two people are two presses: at once neither is refused for
/// the other's, and one that is half done is not finished by the other's.
#[tokio::test]
async fn equal_presses_of_two_people_are_each_made() {
    let hold = json!({"kind": "hold", "reason": "Wait."});
    for at_once in [true, false] {
        let r = rig_filing_now().await;
        let session = r.session().await;
        r.tracker.writer("teammate");
        let mate = r.signed_in("teammate", TOKEN).await;
        let _goes = Goes(Arc::clone(&r.tracker.shaped.state));
        if at_once {
            r.hold(true);
            let go = async {
                have_arrived(&r, 2).await;
                r.hold(false);
            };
            let (one, two) = (act(&r, &session, 407, &hold), act(&r, &mate, 407, &hold));
            let (one, two, ()) = tokio::join!(one, two, go);
            assert_eq!((one.0, two.0), (200, 200), "{one:?} {two:?}");
        } else {
            r.lose(Loss::Posted);
            assert_eq!(act(&r, &session, 407, &hold).await.0, 502);
            let (status, said) = act(&r, &mate, 407, &hold).await;
            assert_eq!(status, 200, "{said}");
        }
        let wrote = r.tracker.writes();
        let mut by: Vec<&str> = wrote.iter().map(|w| w.2.as_str()).collect();
        by.sort_unstable();
        assert_eq!(by, ["jules", "teammate"], "{at_once}: {wrote:?}");
    }
}
