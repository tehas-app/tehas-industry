//! What a press finds where one side has no number of the account, or where a
//! row names the login alone.

use super::*;

const LATER: &str = "22";

/// A row, and the number of a sign-in as `jules` that is not known to be the
/// row's own: the sign-in has none, or the row has the login of an account
/// without one.
const APART: [(&str, &str); 2] = [("account id-jules", ""), ("login jules", LATER)];

/// For a comment on the page, one of Obeya and a draft: neither such a row
/// that is done nor one that waits is found, the press is made and its answer
/// is its own.
#[tokio::test]
async fn a_row_that_is_not_known_to_be_theirs_is_not_found() {
    for road in ROADS {
        for (row, number) in APART {
            for done in [true, false] {
                let what = format!("{road:?} {row} by {number:?} {done}");
                let r = rig_filing_now().await;
                road.lay(&r, row, now() - 60, done);
                let there = r.rows();
                let who = r.signs_in("jules", number).await;
                let answer = road.press(&r, &who, WORDS).await;
                let told = road.told(&answer);
                assert_eq!(road.made(&r, WORDS), 1, "{what}");
                assert!(road == Road::Page || told != road.laid(), "{what}: {told}");
                assert!(!answer.1.to_string().contains(URL), "{what}: {answer:?}");
                let rows = r.rows();
                assert_eq!(rows.len(), 2, "{what}: {rows:?}");
                assert!(rows.contains(&there[0]), "{what}: {rows:?}");
            }
        }
    }
}

/// The same for a cut press, by the same action with the same words: it is not
/// finished, and the row stays.
#[tokio::test]
async fn a_cut_press_that_is_not_known_to_be_theirs_is_not_finished() {
    let theirs = mark_of("tehas:hold-of-theirs");
    for (row, number) in APART {
        let what = format!("{row} by {number:?}");
        let r = ready().await;
        let mut cut = cut_of("Wait.");
        cut.undone.mark.push(theirs.clone());
        r.lay_cut(row, &cut, now() - 60);
        let who = r.signs_in("jules", number).await;
        whole(&r.act(&who.cookie, 432, hold("Wait.")).await);
        let holds = r.holds("Wait.");
        assert_eq!(holds.len(), 1, "{what}: {holds:?}");
        assert!(
            !holds[0].add.contains(&label_of(&theirs)),
            "{what}: {holds:?}"
        );
        assert_eq!(r.rows(), [format!("{row} cut hold")], "{what}");
    }
}

/// A row of the login alone is found by whoever has the login and names the
/// key. The answer has the address or the number, and nothing goes out.
#[tokio::test]
async fn a_row_of_the_login_alone_is_found_by_whoever_has_it() {
    for road in ROADS {
        for number in [LATER, ""] {
            let r = rig_filing_now().await;
            road.lay(&r, "jules", now() - 60, true);
            let who = r.signs_in("jules", number).await;
            let answer = road.press(&r, &who, WORDS).await;
            assert_eq!(road.told(&answer), road.laid(), "{road:?} {number:?}");
            assert_eq!(road.made(&r, WORDS), 0, "{road:?}");
            // One that waits: not made, and nothing of it told.
            let r = rig_filing_now().await;
            road.lay(&r, "jules", now() - 60, false);
            let who = r.signs_in("jules", number).await;
            let (status, body) = road.press(&r, &who, WORDS).await;
            assert!(status == 409 || status == 502, "{road:?}: {status} {body}");
            assert_eq!(road.made(&r, WORDS), 0, "{road:?}");
            // Another key or draft is not found by it.
            let other = json!({"text": WORDS, "answers_ask": true, "key": "another"});
            let (status, body) = match road {
                Road::Page => r.act(&who.cookie, 432, boxed(WORDS, "another")).await,
                Road::Comment => {
                    r.obeya(&who.session, "POST", "ticket/432/comment", Some(other))
                        .await
                }
                Road::File => {
                    let filing =
                        json!({"draft": "d8", "kind": "idea", "title": "T", "body": WORDS});
                    r.obeya(&who.session, "POST", "file", Some(filing)).await
                }
            };
            assert_eq!(status, 200, "{road:?}: {body}");
            assert_eq!(road.made(&r, WORDS), 1, "{road:?}");
        }
    }
}

/// A cut press of the login alone is finished by the same action with the same
/// words, whoever has the login. Other words or another action are a press of
/// its own.
#[tokio::test]
async fn a_cut_press_of_the_login_alone_is_finished_by_the_same_words_alone() {
    let log = json!({"kind": "log", "text": "Wait."});
    for (press, same) in [(hold("Wait."), true), (hold("Wait"), false), (log, false)] {
        let r = ready().await;
        let mut cut = cut_of("Wait.");
        let theirs = mark_of("tehas:hold-of-theirs");
        cut.undone.mark.push(theirs.clone());
        r.lay_cut("jules", &cut, now() - 60);
        let who = r.signs_in("jules", LATER).await;
        let answer = r.act(&who.cookie, 432, press.clone()).await;
        whole(&answer);
        let writes = r.tracker.writes();
        assert_eq!(writes.len(), 1, "{writes:?}");
        let took = writes[0].1.add.contains(&label_of(&theirs));
        assert_eq!(took, same, "{press}: {writes:?}");
        assert_eq!(r.rows(), [""; 0], "{press}");
    }
}

/// The note of a cut press is on the ticket, from an account of another number:
/// the same press of the login posts its own, whether the id is kept or not.
#[tokio::test]
async fn a_note_of_another_number_is_not_theirs_by_its_id() {
    for id_kept in [true, false] {
        let r = ready().await;
        let first = r.signs_in("jules", "id-jules").await;
        r.lose(Loss::Posted);
        assert_eq!(r.act(&first.cookie, 432, hold("Wait.")).await.0, 502);
        let mut cut = r.store.cut(FACTORY, 432, JULES).unwrap().unwrap();
        let ids = r.tracker.comment_ids(432);
        cut.posted = id_kept.then(|| ids.last().unwrap().to_string());
        r.store.clear_cut(FACTORY, 432, JULES).unwrap();
        r.lay_cut("jules", &cut, cut.at);
        let next = r.signs_in("jules", LATER).await;
        whole(&r.act(&next.cookie, 432, hold("Wait.")).await);
        let holds = r.holds("Wait.");
        assert_eq!(holds.len(), 2, "id kept {id_kept}: {holds:?}");
        assert_eq!(r.rows(), [""; 0]);
    }
}

/// A cut press of which nothing was posted, and an equal note of another
/// account with the login: it is taken for the press's own only where one of
/// the two numbers is missing.
#[tokio::test]
async fn an_equal_note_of_another_account_is_told_apart_by_both_numbers() {
    // The caller's number, whether notes have theirs, whether it is taken.
    for (number, numbered, taken) in [
        (LATER, true, false),
        ("", true, true),
        (LATER, false, true),
        ("", false, true),
    ] {
        let what = format!("{number:?} {numbered}");
        let r = ready().await;
        let who = r.signs_in("jules", number).await;
        r.lose(Loss::Unread);
        assert_eq!(r.act(&who.cookie, 432, hold("Wait.")).await.0, 502);
        assert_eq!(r.holds("Wait.").len(), 0, "{what}");
        let cut = r.rows();
        assert_eq!(cut.len(), 1, "{what}: {cut:?}");
        // The other account's own equal press, whole or not, has its note.
        let other = r.signs_in("jules", "id-jules").await;
        r.lose(Loss::Posted);
        assert_eq!(r.act(&other.cookie, 432, hold("Wait.")).await.0, 502);
        assert_eq!(r.holds("Wait.").len(), 1, "{what}");
        let state = &r.tracker.shaped.state;
        state.no_numbers.store(!numbered, Ordering::SeqCst);
        let answer = r.act(&who.cookie, 432, hold("Wait.")).await;
        whole(&answer);
        let holds = r.holds("Wait.");
        assert_eq!(holds.len(), if taken { 1 } else { 2 }, "{what}: {holds:?}");
        assert_eq!(holds.last().unwrap().remove, [ticket::READY], "{what}");
        // The other account's press still waits for its own person.
        assert_eq!(r.rows(), ["account id-jules cut hold"], "{what}");
    }
}

/// A draft whose press has no time is taken for a ticket of the person with the
/// same title and first line, whatever words follow, unless a draft has
/// recorded that ticket.
#[tokio::test]
async fn a_recorded_ticket_is_not_taken_for_a_draft_with_no_time() {
    for recorded in [false, true] {
        let r = rig_filing_now().await;
        filed_before(&r, 61, 2 * DAY);
        if recorded {
            let row = Filed::Issue {
                number: 61,
                url: format!("https://github.example/{REPO}/issues/61"),
            };
            r.store
                .set_filed(FACTORY, JULES, "obeya-p-other", &row)
                .unwrap();
        }
        lay_draft(&r, TIMELESS[1]);
        let who = r.signs_in("jules", "id-jules").await;
        let (status, body) = Road::File.press(&r, &who, "Quite other words.").await;
        assert_eq!(status, 200);
        let made = Road::File.made(&r, "Quite other words.");
        assert_eq!(made, usize::from(recorded), "{body}");
    }
}
