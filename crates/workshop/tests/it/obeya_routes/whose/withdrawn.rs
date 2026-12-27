//! A withdrawal whose close failed is pressed again and finds its note on the
//! ticket. Only the person's own note of this withdrawal is taken for it.

use super::*;
use tehas_ports::Happened;

/// The note of a withdrawal of jules that is on the ticket already.
const FIRST: &str = "Withdrawn by jules: First.";

/// `text` on 432 by jules, made at `at`.
fn noted(r: &Rig, text: &str, at: i64) {
    let world = r.tracker.world.clone();
    world.ticket(432, |t| t.note(9001, "jules", At::new(at), text));
}

/// 432 was closed at `at` and opened again by somebody else.
fn closed_and_opened(r: &Rig, at: Option<i64>) {
    let closed = Happened::Closed {
        reason: CloseReason::NotPlanned,
        closer: None,
    };
    let at = at.map(At::new);
    let world = r.tracker.world.clone();
    world.ticket(432, |t| {
        t.event(closed, Some("jules"), at)
            .event(Happened::Reopened, Some("teammate"), at)
    });
}

impl Rig {
    async fn withdraw(&self, who: &Who, reason: &str) -> (u16, Value) {
        let asked = Some(json!({"reason": reason}));
        self.obeya(&who.session, "POST", "ticket/432/withdraw", asked)
            .await
    }

    /// The same, and the site did all of it.
    async fn withdraws(&self, who: &Who, reason: &str) {
        let (status, body) = self.withdraw(who, reason).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(body, json!({"number": 432, "closed": true}));
        let last = person_writes(self).pop();
        assert!(matches!(last, Some(Write::Close { .. })), "{last:?}");
    }

    /// The notes that the presses put on 432.
    fn notes(&self) -> Vec<String> {
        let writes = person_writes(self).into_iter();
        let notes = writes.filter_map(|w| match w {
            Write::TicketNote { body, .. } => Some(body),
            _ => None,
        });
        notes
            .map(|body| match body {
                tehas_ports::Body::Text(text) => text,
                other => panic!("{other:?}"),
            })
            .collect()
    }
}

/// A ticket that was withdrawn and opened again is withdrawn with the reason
/// given now. A note and its close often have one second.
#[tokio::test]
async fn a_ticket_that_was_opened_again_is_withdrawn_with_its_new_reason() {
    let at = now() - 600;
    for (what, closes) in [
        ("closed after the note", vec![Some(at + 1)]),
        ("closed in its second", vec![Some(at)]),
        (
            "closed before and after it",
            vec![Some(at - 60), Some(at + 1)],
        ),
        (
            "closed after and before it",
            vec![Some(at + 1), Some(at - 60)],
        ),
        ("closed at no known time", vec![None]),
    ] {
        let r = rig_filing_now().await;
        let who = r.signs_in("jules", "id-jules").await;
        noted(&r, FIRST, at);
        for close in closes {
            closed_and_opened(&r, close);
        }
        r.withdraws(&who, "Second.").await;
        assert_eq!(r.notes(), ["Withdrawn by jules: Second."], "{what}");
    }
}

/// The note went out and the close did not: the same press again closes the
/// ticket and posts nothing more, also where an earlier withdrawal is on it.
#[tokio::test]
async fn a_withdrawal_pressed_again_after_a_failed_close_has_one_note() {
    for before in [false, true] {
        let r = rig_filing_now().await;
        let who = r.signs_in("jules", "id-jules").await;
        if before {
            noted(&r, FIRST, now() - 600);
            closed_and_opened(&r, Some(now() - 600));
        }
        r.lose(Loss::Posted);
        let (status, body) = r.withdraw(&who, "Second.").await;
        assert_eq!(status, 502, "{body}");
        assert_eq!(r.notes(), ["Withdrawn by jules: Second."], "{before}");
        r.withdraws(&who, "Second.").await;
        assert_eq!(r.notes(), ["Withdrawn by jules: Second."], "{before}");
    }
}

/// The login of the person changes between the two presses.
#[tokio::test]
async fn a_withdrawal_pressed_again_under_another_login_has_one_note() {
    let r = rig_filing_now().await;
    let who = r.signs_in("jules", "id-jules").await;
    r.lose(Loss::Posted);
    assert_eq!(r.withdraw(&who, "Filed twice.").await.0, 502);
    let renamed = r.signs_in(MANAGED, "id-jules").await;
    r.withdraws(&renamed, "Filed twice.").await;
    assert_eq!(r.notes(), ["Withdrawn by jules: Filed twice."]);
}

/// A note of the login is the person's own unless the numbers of the two
/// accounts say otherwise.
#[tokio::test]
async fn a_withdrawal_of_another_account_with_the_login_is_not_theirs() {
    // The caller's number, whether notes have theirs, whether it is taken.
    for (number, numbered, taken) in [
        ("22", true, false),
        ("id-jules", true, true),
        ("", true, true),
        ("22", false, true),
        ("", false, true),
    ] {
        let r = rig_filing_now().await;
        noted(&r, FIRST, now() - 60);
        let state = &r.tracker.shaped.state;
        state.no_numbers.store(!numbered, Ordering::SeqCst);
        let who = r.signs_in("jules", number).await;
        r.withdraws(&who, "Second.").await;
        let own: &[&str] = match taken {
            true => &[],
            false => &["Withdrawn by jules: Second."],
        };
        assert_eq!(r.notes(), own, "{number:?} {numbered}");
    }
}

/// Another comment of the person is no note of a withdrawal.
#[tokio::test]
async fn a_comment_that_only_begins_like_a_withdrawal_is_none() {
    for text in [
        "Withdrawn by jules",
        "Withdrawn by : nobody.",
        "Withdrawn by mistake last time: see above.",
        "It was withdrawn by jules: why?",
    ] {
        let r = rig_filing_now().await;
        let who = r.signs_in("jules", "id-jules").await;
        noted(&r, text, now() - 60);
        r.withdraws(&who, "Second.").await;
        assert_eq!(r.notes(), ["Withdrawn by jules: Second."], "{text}");
    }
}
