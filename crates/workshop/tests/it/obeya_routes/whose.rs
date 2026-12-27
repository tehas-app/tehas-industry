//! Whose a press is, through the routes that write on a ticket or file one:
//! the account's of the person who presses, by its number, whatever its login
//! is. A row that names the login alone is read beside the account's.

use rusqlite::{Connection, params};
use workshop_sync::Filed;
use workshop_sync::ticket_chat::{Cut, PENDING_STALE};

use super::logbook::{KEY, boxed, kept, whole};
use super::*;
use crate::site_shaped::Loss;

mod numbers;

const WORDS: &str = "One word.";
/// Where an earlier press put its comment.
const URL: &str = "https://code.example/432#1";

/// The routes whose press is known again: the logbook's box of the ticket's
/// page, Obeya's comment and Obeya's filing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Road {
    Page,
    Comment,
    File,
}

const ROADS: [Road; 3] = [Road::Page, Road::Comment, Road::File];

/// Somebody signed in: at the pages, and in Obeya's frame.
struct Who {
    cookie: String,
    session: String,
}

impl Road {
    /// The answer to `words` of `who` under one key or draft.
    async fn press(self, r: &Rig, who: &Who, words: &str) -> (u16, Value) {
        let comment = json!({"text": words, "answers_ask": true, "key": KEY});
        let filing = json!({"draft": "d9", "kind": "idea", "title": "T", "body": words});
        match self {
            Road::Page => r.act(&who.cookie, 432, boxed(words, KEY)).await,
            Road::Comment => {
                r.obeya(&who.session, "POST", "ticket/432/comment", Some(comment))
                    .await
            }
            Road::File => r.obeya(&who.session, "POST", "file", Some(filing)).await,
        }
    }

    /// How often `words` are at the code host.
    fn made(self, r: &Rig, words: &str) -> usize {
        match self {
            Road::File => taken(r).iter().filter(|(_, text, _)| text == words).count(),
            _ => r.posted(432, words).len(),
        }
    }

    /// The address or the number in the answer to a press that is done. The
    /// page's has none, and shows the ticket.
    #[track_caller]
    fn told(self, answer: &(u16, Value)) -> String {
        let (status, body) = answer;
        assert_eq!(*status, 200, "{self:?}: {body}");
        match self {
            Road::Page => {
                whole(answer);
                String::new()
            }
            Road::Comment => body["url"].as_str().unwrap().to_owned(),
            Road::File => body["number"].to_string(),
        }
    }

    /// The row of `whose` that a press begun at `at` leaves, with the address
    /// or the number where it is `done`, written as 2.2.3 does.
    fn lay(self, r: &Rig, whose: &str, at: i64, done: bool) {
        let db = r.db();
        let key = match self {
            Road::File => {
                let row = match done {
                    true => Filed::Issue {
                        number: 42,
                        url: format!("https://github.example/{REPO}/issues/42"),
                    },
                    false => Filed::Pending { at: Some(at) },
                };
                db.execute(
                    "INSERT INTO kv (factory, key, value) VALUES (?1, ?2, ?3)
                     ON CONFLICT (factory, key) DO UPDATE SET value = excluded.value",
                    params![
                        FACTORY,
                        format!("wizard-draft:{whose}:obeya-p-d9"),
                        serde_json::to_string(&row).unwrap()
                    ],
                )
                .unwrap();
                return;
            }
            Road::Page => kept(KEY, WORDS),
            Road::Comment => KEY.to_owned(),
        };
        db.execute(
            "INSERT INTO comment_keys (factory, issue, login, key, url, at)
             VALUES (?1, ?2, ?3, ?4, NULL, ?5)
             ON CONFLICT (factory, issue, login, key) DO NOTHING",
            params![FACTORY, 432, whose, key, at],
        )
        .unwrap();
        if done {
            db.execute(
                "UPDATE comment_keys SET url = ?5
                 WHERE factory = ?1 AND issue = ?2 AND login = ?3 AND key = ?4",
                params![FACTORY, 432, whose, key, URL],
            )
            .unwrap();
        }
    }

    /// What the answer to a press that [`Road::lay`] laid down as done tells.
    fn laid(self) -> &'static str {
        match self {
            Road::Page => "",
            Road::Comment => URL,
            Road::File => "42",
        }
    }

    /// The end [`Road::lay`] writes, as [`Rig::rows`] has it.
    fn end(self) -> &'static str {
        match self {
            Road::File => "42",
            _ => URL,
        }
    }
}

impl Rig {
    fn db(&self) -> Connection {
        let db = Connection::open(self.dir.path().join("chat.db")).unwrap();
        db.busy_timeout(Duration::from_secs(30)).unwrap();
        db
    }

    /// Every row of a press: whose it is, and its end, or that it waits, or
    /// the note of a cut one.
    fn rows(&self) -> Vec<String> {
        let db = self.db();
        let mut q = db
            .prepare(
                "SELECT login || ' ' || COALESCE(url, 'waits') FROM comment_keys
                 UNION ALL SELECT login || ' cut ' || json_extract(cut, '$.action.kind')
                     FROM cut_presses
                 UNION ALL SELECT replace(substr(key, 14), ':obeya-p-d9', '') || ' '
                     || COALESCE(json_extract(value, '$.number'), 'waits')
                     FROM kv WHERE key GLOB 'wizard-draft:*'
                 ORDER BY 1",
            )
            .unwrap();
        let rows = q.query_map([], |row| row.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }

    /// `login` signs in with the account `number`, and may write.
    async fn signs_in(&self, login: &str, number: &str) -> Who {
        self.enters(login, number, TOKEN).await
    }

    async fn enters(&self, login: &str, number: &str, token: &str) -> Who {
        self.tracker.writer(login);
        let p = Person::signed_in(login.into(), number.into(), token.into(), i64::MAX);
        self.tracker.sign_in(&p);
        let id = self.auth.session_for(p, now()).unwrap();
        let cookie = format!("industry_session={id}");
        let session = self.session_of(&cookie).await;
        Who { cookie, session }
    }

    /// Lays `cut` down as a cut press of `whose` on 432 that began at `at`,
    /// written as 2.2.3 does.
    fn lay_cut(&self, whose: &str, cut: &Cut, at: i64) {
        let cut = Cut { at, ..cut.clone() };
        self.db()
            .execute(
                "INSERT INTO cut_presses (factory, issue, login, cut) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (factory, issue, login) DO UPDATE SET cut = excluded.cut",
                params![FACTORY, 432, whose, serde_json::to_string(&cut).unwrap()],
            )
            .unwrap();
    }

    /// The note of each hold on 432 with the marks written after it.
    fn holds(&self, reason: &str) -> Vec<Written> {
        let writes = self.tracker.writes().into_iter();
        let these = writes.filter(|(n, w, _)| *n == 432 && w.comment.contains(reason));
        these.map(|(_, w, _)| w).collect()
    }
}

fn hold(reason: &str) -> Value {
    json!({"kind": "hold", "reason": reason})
}

/// A rig whose 432 is ready, so that a hold has a mark to take off, and whose
/// code host has our clock.
async fn ready() -> Rig {
    let r = rig_filing_now().await;
    let world = r.tracker.world.clone();
    world.ticket(432, |t| t.mark(mark_of(ticket::READY)));
    r
}

/// Two accounts that have one login, one after the other, press the same
/// under one key: each press is made and each answer is their own. An account
/// whose login is another by now has the answer of its first press.
#[tokio::test]
async fn a_press_is_known_by_the_account_and_not_by_the_login() {
    for road in ROADS {
        let r = rig_filing_now().await;
        let first = r.signs_in("jules", "id-jules").await;
        let next = r.signs_in("jules", "22").await;
        let one = road.told(&road.press(&r, &first, WORDS).await);
        assert_eq!(road.made(&r, WORDS), 1, "{road:?}");
        let two = road.told(&road.press(&r, &next, WORDS).await);
        assert_eq!(road.made(&r, WORDS), 2, "{road:?}: the second's own");
        assert!(road == Road::Page || one != two, "{road:?}: {one}");
        let rows = r.rows();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows[0].starts_with("account 22 "), "{rows:?}");
        assert!(rows[1].starts_with("account id-jules "), "{rows:?}");

        let renamed = r.signs_in("jules-by-now", "id-jules").await;
        let next = r.signs_in("another-by-now", "22").await;
        for (who, first) in [(&renamed, &one), (&next, &two)] {
            let again = road.told(&road.press(&r, who, WORDS).await);
            assert_eq!(&again, first, "{road:?}");
            assert_eq!(road.made(&r, WORDS), 2, "{road:?}: a repeat");
        }
        assert_eq!(r.rows(), rows, "{road:?}");
    }
}

/// A press that 2.2.3 brought to its end is answered by its row, which stays
/// where 2.2.3 finds it.
#[tokio::test]
async fn a_row_of_the_login_that_has_its_end_answers_and_stays() {
    for road in ROADS {
        let r = rig_filing_now().await;
        road.lay(&r, "jules", now() - 2 * PENDING_STALE, true);
        let who = r.signs_in("jules", "id-jules").await;
        let told = road.told(&road.press(&r, &who, WORDS).await);
        assert_eq!(told, road.laid(), "{road:?}");
        assert_eq!(road.made(&r, WORDS), 0, "{road:?}");
        assert_eq!(r.rows(), [format!("jules {}", road.end())], "{road:?}");
    }
}

/// Of two rows, one of the account and one of the login, the one with an end
/// answers, whichever is the later, and nothing goes out.
#[tokio::test]
async fn of_two_rows_the_one_with_an_end_answers() {
    let own = "account id-jules";
    for road in ROADS {
        for (done, waits) in [("jules", own), (own, "jules")] {
            for (first, second) in [(10, 20), (20, 10)] {
                let what = format!("{road:?} {done} {first}");
                let r = rig_filing_now().await;
                road.lay(&r, done, now() - first, true);
                road.lay(&r, waits, now() - second, false);
                let who = r.signs_in("jules", "id-jules").await;
                let told = road.told(&road.press(&r, &who, WORDS).await);
                assert_eq!(told, road.laid(), "{what}");
                assert_eq!(road.made(&r, WORDS), 0, "{what}");
            }
        }
    }
}

/// To sign in and to open the ticket moves no row of the login. The press
/// that names the row does, and is told that the first one is on its way.
#[tokio::test]
async fn a_row_that_waits_goes_to_the_account_by_its_press_alone() {
    for road in ROADS {
        let r = ready().await;
        road.lay(&r, "jules", now() - 60, false);
        r.lay_cut("jules", &cut_of("Their words"), now() - 60);
        let there = r.rows();
        assert_eq!(there.len(), 2, "{there:?}");
        let who = r.signs_in("jules", "id-jules").await;
        let headers = [("cookie", who.cookie.as_str())];
        let path = format!("/api/{FACTORY}/ticket/432");
        let (status, page) = r.send("GET", &path, &headers, None).await;
        assert_eq!(status, 200, "{page}");
        let (status, view) = r.obeya(&who.session, "GET", "ticket/432", None).await;
        assert_eq!(status, 200, "{view}");
        for shown in [page, view] {
            assert!(!shown.to_string().contains("Their words"), "{shown}");
        }
        assert_eq!(r.rows(), there, "{road:?}");

        let (status, body) = road.press(&r, &who, WORDS).await;
        assert_eq!(status, if road == Road::Page { 502 } else { 409 }, "{body}");
        assert!(body["title"].as_str().unwrap().contains(match road {
            Road::Page => "still on its way",
            Road::Comment => workshop::web::KEY_ON_WAY,
            Road::File => "may still be filing",
        }));
        assert_eq!(road.made(&r, WORDS), 0, "{road:?}");
        let mut now_there = r.rows();
        now_there.retain(|row| !row.contains(" cut "));
        let theirs = match road {
            // A look for the first press writes nothing.
            Road::File => "jules waits",
            _ => "account id-jules waits",
        };
        assert_eq!(now_there, [theirs], "{road:?}");
    }
}

/// How a press ends.
#[derive(Clone, Copy, Debug)]
enum End {
    Done,
    Refused,
    Unsure,
}

/// A press that ended leaves what its end says under the account, and no row
/// of the login that waits.
#[tokio::test]
async fn an_ended_press_leaves_no_waiting_row_of_the_login() {
    for road in ROADS {
        for end in [End::Done, End::Refused, End::Unsure] {
            let what = format!("{road:?} {end:?}");
            let r = rig_filing_now().await;
            let state = &r.tracker.shaped.state;
            // Too old to be on its way: the press may go.
            road.lay(&r, "jules", now() - PENDING_STALE, false);
            let who = r.signs_in("jules", "id-jules").await;
            match (end, road) {
                (End::Done, _) => {}
                (End::Refused, Road::File) => {
                    *state.fail_file.lock().unwrap() = Some(Outcome::Forbidden);
                }
                (End::Refused, _) => r.refuse(Some(Outcome::Forbidden)),
                (End::Unsure, Road::File) => {
                    *state.lose_file.lock().unwrap() = Some(Outcome::Unread(Unread::Malformed));
                }
                (End::Unsure, _) => r.lose(Loss::Posted),
            }
            let (status, body) = road.press(&r, &who, WORDS).await;
            assert_eq!(status == 200, matches!(end, End::Done), "{what}: {body}");
            let rows = r.rows();
            let waits = "account id-jules waits";
            match (end, road) {
                (End::Done, _) => {
                    assert_eq!(rows.len(), 1, "{what}: {rows:?}");
                    assert!(rows[0].starts_with("account id-jules "), "{rows:?}");
                    assert_ne!(rows[0], waits, "{what}");
                }
                // Obeya's key is held for its time after a press that failed.
                (End::Refused, Road::Comment) => assert_eq!(rows, [waits], "{what}"),
                (End::Refused, _) => assert_eq!(rows, [""; 0], "{what}"),
                (End::Unsure, Road::File) => assert_eq!(rows, [waits], "{what}"),
                (End::Unsure, _) => {
                    assert_eq!(rows, ["account id-jules cut log", waits], "{what}");
                }
            }
            r.refuse(None);
            let made = road.made(&r, WORDS);
            if let End::Unsure = end {
                road.told(&road.press(&r, &who, WORDS).await);
                assert_eq!((made, road.made(&r, WORDS)), (1, 1), "{what}");
                assert_eq!(r.rows().len(), 1, "{what}: {:?}", r.rows());
            }
        }
    }
}

/// A press that a wall refuses leaves the row of the login as it was: the
/// person's own sign-in, and the right to read.
#[tokio::test]
async fn a_refused_press_leaves_the_row_of_the_login() {
    for road in ROADS {
        for ago in [60, PENDING_STALE] {
            let r = rig_filing_now().await;
            road.lay(&r, "jules", now() - ago, false);
            let who = match road {
                Road::Comment => r.enters("jules", "id-jules", "").await,
                _ => r.signs_in("jules", "id-jules").await,
            };
            r.tracker.person.hide(road != Road::Comment);
            let (status, body) = road.press(&r, &who, WORDS).await;
            assert!((400..500).contains(&status), "{road:?}: {status} {body}");
            assert_ne!(body["title"], workshop::web::KEY_ON_WAY, "{road:?}");
            assert_eq!(road.made(&r, WORDS), 0, "{road:?}");
            assert_eq!(r.rows(), ["jules waits"], "{road:?} {ago}");
        }
    }
}

/// A hold for `reason` that the code host took nothing of.
fn cut_of(reason: &str) -> Cut {
    let action = serde_json::from_value(hold(reason)).unwrap();
    let step = tehas_ports::Step {
        note: Some(format!("On hold: {reason}")),
        unmark: vec![mark_of(ticket::READY)],
        ..Default::default()
    };
    Cut::of(&action, &step, &[], None, now())
}

/// A cut press that names the login alone is finished by the same action with
/// the same words. Whoever has the login and presses something else has their
/// own words sent, is shown nothing of it, and none of its marks is written.
#[tokio::test]
async fn a_cut_press_of_the_login_is_not_finished_by_another_action() {
    let log = json!({"kind": "log", "text": "Mine."});
    let theirs = mark_of("tehas:hold-of-theirs");
    for (press, unmarked) in [(hold("Mine."), true), (log, false)] {
        let r = ready().await;
        let mut cut = cut_of("Their words");
        cut.undone.mark.push(theirs.clone());
        r.lay_cut("jules", &cut, now() - 60);
        let who = r.signs_in("jules", "22").await;
        let answer = r.act(&who.cookie, 432, press.clone()).await;
        whole(&answer);
        assert!(!answer.1.to_string().contains("Their words"), "{answer:?}");
        let writes = r.tracker.writes();
        assert_eq!(writes.len(), 1, "{writes:?}");
        let own = &writes[0].1;
        assert!(own.comment.contains("Mine."), "{own:?}");
        assert!(!own.add.contains(&label_of(&theirs)), "{own:?}");
        let ready = ticket::READY.to_owned();
        assert_eq!(own.remove.contains(&ready), unmarked, "{own:?}");
        assert_eq!(r.rows(), [""; 0], "the press that ended leaves none");
    }
}

/// A cut press of an account is not finished by another account that has its
/// login, not by the same press either: that one is made whole, and the first
/// one still waits for its person.
#[tokio::test]
async fn a_cut_press_of_an_account_is_finished_by_that_account() {
    let r = ready().await;
    let first = r.signs_in("jules", "id-jules").await;
    r.lose(Loss::Posted);
    let (status, body) = r.act(&first.cookie, 432, hold("Wait.")).await;
    assert_eq!(status, 502, "{body}");
    assert_eq!(r.rows(), ["account id-jules cut hold"]);
    let next = r.signs_in("jules", "22").await;
    whole(&r.act(&next.cookie, 432, hold("Wait.")).await);
    let holds = r.holds("Wait.");
    assert_eq!(holds.len(), 2, "{holds:?}");
    assert_eq!(holds[1].remove, [ticket::READY], "{holds:?}");
    assert_eq!(r.rows(), ["account id-jules cut hold"]);
}

/// The login of a person changes after the code host took the note of their
/// press and nothing more: the next press finds the note by the account, and
/// writes what is left.
#[tokio::test]
async fn a_press_cut_before_the_login_changed_is_finished_after_it() {
    let r = ready().await;
    let who = r.signs_in("jules", "id-jules").await;
    r.lose(Loss::Posted);
    let (status, body) = r.act(&who.cookie, 432, hold("Wait.")).await;
    assert_eq!(status, 502, "{body}");
    let holds = r.holds("Wait.");
    assert_eq!((holds.len(), holds[0].remove.len()), (1, 0), "{holds:?}");
    let renamed = r.signs_in(MANAGED, "id-jules").await;
    whole(&r.act(&renamed.cookie, 432, hold("Wait.")).await);
    let holds = r.holds("Wait.");
    assert_eq!(holds.len(), 1, "one note: {holds:?}");
    assert_eq!(holds[0].remove, [ticket::READY], "{holds:?}");
    assert_eq!(r.rows(), [""; 0]);
}

/// Of a cut press of the account and one of the login the later is finished,
/// and one that is too old hides none: there is one note, what was left is
/// written, and no row stays.
#[tokio::test]
async fn of_two_cut_presses_the_later_is_finished() {
    let stale = PENDING_STALE + 1;
    // How long ago the account's began, and the login's.
    for (own, old) in [(0, 0), (0, 30), (30, 0), (stale, 0), (0, stale)] {
        let r = ready().await;
        let who = r.signs_in("jules", "id-jules").await;
        r.lose(Loss::Posted);
        let (status, body) = r.act(&who.cookie, 432, hold("Wait.")).await;
        assert_eq!(status, 502, "{body}");
        let cut = r.store.cut(FACTORY, 432, JULES).unwrap().unwrap();
        // The earlier one is of another press, which nothing here names.
        let at = |ago| match ago {
            0 => cut.clone(),
            _ => cut_of("Their words"),
        };
        r.lay_cut("account id-jules", &at(own), now() - own);
        r.lay_cut("jules", &at(old), now() - old);
        whole(&r.act(&who.cookie, 432, hold("Wait.")).await);
        let holds = r.holds("Wait.");
        assert_eq!(holds.len(), 1, "{own} {old}: {holds:?}");
        assert_eq!(holds[0].remove, [ticket::READY], "{own} {old}");
        assert_eq!(r.tracker.writes().len(), 1, "{own} {old}");
        assert_eq!(r.rows(), [""; 0], "{own} {old}");
    }
}

/// Two presses at once that finish one cut press, kept for the account and for
/// the login since the same second: one takes both and posts the note, and the
/// other posts nothing and is told so.
#[tokio::test]
async fn of_two_presses_at_once_one_finishes_the_cut() {
    let r = ready().await;
    let who = r.signs_in("jules", "id-jules").await;
    let press = || Road::Comment.press(&r, &who, WORDS);
    r.lose(Loss::Unread);
    let (status, body) = press().await;
    assert_eq!(status, 502, "{body}");
    assert_eq!(r.posted(432, WORDS).len(), 0);
    let cut = r.store.cut(FACTORY, 432, JULES).unwrap().unwrap();
    r.lay_cut("jules", &cut, cut.at);
    // Each reads the cut before it claims its key, which waits while nothing
    // can be written: then both have read it and neither has taken it.
    let db = r.db();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let go = async {
        tokio::time::sleep(Duration::from_millis(1000)).await;
        db.execute_batch("COMMIT").unwrap();
    };
    let (first, second, ()) = tokio::join!(press(), press(), go);
    let (done, told) = match first.0 {
        200 => (first, second),
        _ => (second, first),
    };
    assert_eq!((done.0, told.0), (200, 409), "{done:?} {told:?}");
    assert_eq!(told.1["title"], workshop::web::CUT_TAKEN);
    assert_eq!(r.posted(432, WORDS).len(), 1);
    let rows = r.rows();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(
        rows[0].ends_with(done.1["url"].as_str().unwrap()),
        "{rows:?}"
    );
}

/// A draft's row that says nothing of when its press began, `kept` as it lies.
fn lay_draft(r: &Rig, kept: &str) {
    let sql = "INSERT INTO kv (factory, key, value)
         VALUES (?1, 'wizard-draft:jules:obeya-p-d9', ?2)";
    r.db().execute(sql, [FACTORY, kept]).unwrap();
}

/// The ticket `n` of [`WORDS`] that jules filed `ago` seconds before now.
fn filed_before(r: &Rig, n: u64, ago: i64) {
    let world = &r.tracker.world;
    world.set_now(At::new(now() - ago));
    let text = format!("Shaped with the ticket wizard.\n\n{WORDS}");
    world
        .clone()
        .ticket(n, |t| t.title("T").text(&text).author("jules"));
    world.set_now(At::new(now()));
}

const DAY: i64 = 24 * 60 * 60;
/// Rows of a press that recorded no issue and no time.
const TIMELESS: [&str; 2] = ["no json", r#"{"pending":true}"#];

/// A press whose time is not known is looked for among the person's tickets of
/// the last seven days. Where it is not found there, the draft is filed.
#[tokio::test]
async fn a_draft_whose_press_has_no_time_is_looked_for() {
    for kept in TIMELESS {
        for (there, told, new) in [
            (Some(2 * DAY), 61, 0),
            (None, 52, 1),
            (Some(8 * DAY), 52, 1),
        ] {
            let what = format!("{kept} {there:?}");
            let r = rig_filing_now().await;
            if let Some(ago) = there {
                filed_before(&r, 61, ago);
            }
            lay_draft(&r, kept);
            let who = r.signs_in("jules", "id-jules").await;
            for _ in 0..2 {
                let answer = Road::File.press(&r, &who, WORDS).await;
                assert_eq!(Road::File.told(&answer), told.to_string(), "{what}");
                assert_eq!(Road::File.made(&r, WORDS), new, "{what}");
                assert_eq!(r.rows(), [format!("account id-jules {told}")], "{what}");
            }
        }
    }
}

/// Where the look for such a press fails, or the person filed more than it
/// reads, nothing is filed and the row stays. Of the second the person is told
/// what to do.
#[tokio::test]
async fn a_draft_that_cannot_be_looked_for_is_not_filed() {
    let many = "This draft may be filed already, and you filed too many tickets since to look \
                for it here. Look for it in your tickets. If it is not there, file it from a new \
                draft.";
    for kept in TIMELESS {
        for fails in [true, false] {
            let r = rig_filing_now().await;
            lay_draft(&r, kept);
            let who = r.signs_in("jules", "id-jules").await;
            if fails {
                let state = &r.tracker.shaped.state;
                *state.fail_look.lock().unwrap() = Some(Outcome::Unread(Unread::Malformed));
            } else {
                for n in 0..101 {
                    filed_before(&r, 1000 + n, DAY);
                }
            }
            let lies = || -> String {
                let sql = "SELECT value FROM kv WHERE key = 'wizard-draft:jules:obeya-p-d9'";
                r.db().query_row(sql, [], |row| row.get(0)).unwrap()
            };
            let (status, body) = Road::File.press(&r, &who, WORDS).await;
            assert_eq!(status, 502, "{kept} {fails}: {body}");
            let said = body["title"].as_str().unwrap();
            match fails {
                true => assert!(said.contains("look for the issue"), "{said}"),
                false => assert_eq!(said, many),
            }
            assert_eq!(Road::File.made(&r, WORDS), 0, "{kept} {fails}");
            assert_eq!(lies(), kept, "{fails}");
        }
    }
}
