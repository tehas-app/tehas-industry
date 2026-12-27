//! The press of the ticket page's logbook box, `POST /api/<f>/ticket/<n>/act`
//! with `{"kind": "log", "text", "key"}` (tehas-app/tehas-industry#3129). The
//! box empties itself on an answer with all four parts, and reads one below
//! 500 as "not posted".

use super::*;
use crate::site_shaped::Loss;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use workshop::web::LOG_MAX;
use workshop_sync::CommentKey;

pub(super) const KEY: &str = "log-5d2410efe3d07d3cb37acfe43bb6e494";
const TEXT: &str = "First line\n\nsecond";

pub(super) fn boxed(text: &str, key: &str) -> Value {
    json!({"kind": "log", "text": text, "key": key})
}

/// The key as the store keeps it beside Obeya's. A press waits on a key kept
/// before an update of the workshop, so its form stays.
pub(super) fn kept(key: &str, text: &str) -> String {
    use sha2::Digest;
    let sum = sha2::Sha256::digest(text.as_bytes());
    let sum: String = sum.iter().map(|b| format!("{b:02x}")).collect();
    format!(" logbook {key} {sum}")
}

impl Rig {
    /// A cookie of `login`, signed in on the landing site.
    fn cookie_of(&self, login: &str) -> String {
        let p = person(login, TOKEN);
        self.tracker.sign_in(&p);
        let id = self.auth.session_for(p, now()).unwrap();
        format!("industry_session={id}")
    }

    /// `body` pressed on ticket `n`'s page as whoever `cookie` signs in.
    pub(super) async fn act(&self, cookie: &str, n: u64, body: Value) -> (u16, Value) {
        let origin = format!("http://{LANDING}");
        let headers = [("cookie", cookie), ("origin", origin.as_str())];
        let path = format!("/api/{FACTORY}/ticket/{n}/act");
        self.send("POST", &path, &headers, Some(body)).await
    }

    /// [`Rig::act`] on 432 with the body written as given, on a connection
    /// the caller holds and may drop.
    async fn act_raw(&self, body: &str) -> TcpStream {
        let mut stream = TcpStream::connect(self.addr).await.unwrap();
        let head = format!(
            "POST /api/{FACTORY}/ticket/432/act HTTP/1.1\r\nhost: {LANDING}\r\n\
             origin: http://{LANDING}\r\ncookie: {}\r\nconnection: close\r\n\
             content-length: {}\r\n\r\n",
            self.cookie,
            body.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        // A body refused by its length alone may close before it is read.
        let _ = stream.write_all(body.as_bytes()).await;
        stream
    }

    /// Who posted `text` on `n`, once for each time.
    pub(super) fn posted(&self, n: u64, text: &str) -> Vec<String> {
        let writes = self.tracker.writes().into_iter();
        writes
            .filter(|(at, w, _)| *at == n && w.comment == text)
            .map(|(_, _, login)| login)
            .collect()
    }

    /// What the store says of jules's key on `n`, with nothing written.
    fn key_of(&self, n: u64, text: &str) -> CommentKey {
        let key = kept(KEY, text);
        self.store
            .claim(FACTORY, n, JULES, &key, now(), true)
            .unwrap()
    }

    pub(super) fn hold(&self, held: bool) {
        let state = &self.tracker.shaped.state;
        state.holding.store(held, Ordering::SeqCst);
    }

    /// Waits until one press stands before GitHub.
    pub(super) async fn arrived(&self) {
        until(|| self.tracker.shaped.state.arrived.load(Ordering::SeqCst) > 0).await;
    }

    /// GitHub answers the next note as `loss` has it. A lost note is looked
    /// for by when it was posted, so the World's clock is ours.
    pub(super) fn lose(&self, loss: Loss) {
        self.tracker.world.set_now(tehas_ports::At::new(now()));
        *self.tracker.shaped.state.lose.lock().unwrap() = Some(loss);
    }

    /// GitHub answers every write of a person with `o`.
    pub(super) fn refuse(&self, o: Option<Outcome>) {
        *self.tracker.refuse.lock().unwrap() = o;
    }
}

async fn until(done: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("within ten seconds");
}

/// The answer the box takes as posted: 200 with the page's four parts.
#[track_caller]
pub(super) fn whole((status, body): &(u16, Value)) {
    assert_eq!(*status, 200, "{body}");
    for part in ["head", "progress", "chat", "logbook"] {
        assert!(body["parts"][part].is_string(), "{part}: {body}");
    }
}

/// The status line of the answer on `stream`.
async fn status_on(mut stream: TcpStream) -> String {
    let mut got = Vec::new();
    // A refused body may end in a reset after the answer.
    let _ = stream.read_to_end(&mut got).await;
    let got = String::from_utf8_lossy(&got).into_owned();
    got.lines().next().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn the_boxs_text_is_posted_as_its_person_and_shown_in_the_answer() {
    let r = rig().await;
    let got = r
        .act(&r.cookie, 432, boxed(&format!("  {TEXT}\n "), KEY))
        .await;
    whole(&got);
    assert_eq!(r.posted(432, TEXT), ["jules"]);
    let logbook = got.1["parts"]["logbook"].as_str().unwrap();
    assert!(logbook.contains("<p>First line</p>"), "{logbook}");
    // A press without a key is taken as well, each time it is made.
    let bare = json!({"kind": "log", "text": "Bare"});
    for times in 1..=2 {
        whole(&r.act(&r.cookie, 432, bare.clone()).await);
        assert_eq!(r.posted(432, "Bare").len(), times);
    }
}

/// A press answers with its view and that view's parts by name, and what the
/// person wrote is text there and no markup.
#[tokio::test]
async fn a_press_answers_with_the_parts_of_its_view() {
    let r = rig().await;
    let hold = json!({"kind": "hold", "reason": "read #3 <b>first</b>"});
    let (status, mut view) = r.act(&r.cookie, 432, hold).await;
    assert_eq!(status, 200, "{view}");
    let parts = view.as_object_mut().unwrap().remove("parts").unwrap();
    let drawn: serde_json::Map<String, Value> = workshop::parts(&view)
        .into_iter()
        .map(|(name, html)| (name.to_owned(), json!(html)))
        .collect();
    assert_eq!(drawn.len(), 4);
    let chat = parts["chat"].as_str().unwrap();
    assert!(chat.contains("&lt;b&gt;first"), "{chat}");
    assert_eq!(parts, Value::Object(drawn));
}

#[tokio::test]
async fn a_repeated_key_answers_as_the_first_did_and_posts_nothing() {
    let r = rig().await;
    whole(&r.act(&r.cookie, 432, boxed(TEXT, KEY)).await);
    for key in [KEY.to_owned(), format!(" {KEY} ")] {
        whole(&r.act(&r.cookie, 432, boxed(TEXT, &key)).await);
    }
    assert_eq!(r.posted(432, TEXT).len(), 1);
    // Even when work on the ticket has begun since, which takes no press.
    r.tracker.world.clone().ticket(432, |t| {
        t.mark(mark_of(ticket::READY))
            .mark(mark_of(ticket::RUNNING))
    });
    whole(&r.act(&r.cookie, 432, boxed(TEXT, KEY)).await);
    assert_eq!(r.posted(432, TEXT).len(), 1);
    // The same key on another ticket is another comment.
    whole(&r.act(&r.cookie, 407, boxed(TEXT, KEY)).await);
    assert_eq!(r.posted(407, TEXT).len(), 1);
}

#[tokio::test]
async fn two_presses_at_once_post_one_comment() {
    let r = rig().await;
    r.hold(true);
    let first = r.act(&r.cookie, 432, boxed(TEXT, KEY));
    let second = async {
        r.arrived().await;
        let go = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            r.hold(false);
        };
        tokio::join!(r.act(&r.cookie, 432, boxed(TEXT, KEY)), go).0
    };
    let (first, second) = tokio::join!(first, second);
    whole(&first);
    assert_eq!(first, second, "it waits, and has the first one's answer");
    assert_eq!(r.posted(432, TEXT).len(), 1);
}

/// A press whose key another one holds, as after a workshop that was stopped
/// on the way, posts nothing and sends the person to the logbook.
#[tokio::test]
async fn a_press_whose_key_is_held_posts_nothing() {
    let r = rig().await;
    let held = kept(KEY, TEXT);
    let claim = r.store.claim(FACTORY, 432, JULES, &held, now(), false);
    claim.unwrap();
    let (status, body) = r.act(&r.cookie, 432, boxed(TEXT, KEY)).await;
    // The first one's comment may be out by now, so this is no refusal.
    assert_eq!(status, 502, "{body}");
    let said = body["title"].as_str().unwrap();
    assert!(
        said.contains("still on its way. Look at the logbook"),
        "{said}"
    );
    assert_eq!(r.posted(432, TEXT).len(), 0);
}

/// The person's connection ends while GitHub is asked: the press runs to its
/// end, and the next one of the same key finds it.
#[tokio::test]
async fn a_press_after_a_lost_connection_posts_nothing_more() {
    let r = rig().await;
    r.hold(true);
    let stream = r.act_raw(&boxed(TEXT, KEY).to_string()).await;
    r.arrived().await;
    drop(stream);
    // Long enough for the server to see that nobody listens any more.
    tokio::time::sleep(Duration::from_millis(100)).await;
    r.hold(false);
    until(|| matches!(r.key_of(432, TEXT), CommentKey::Posted(_))).await;
    whole(&r.act(&r.cookie, 432, boxed(TEXT, KEY)).await);
    assert_eq!(r.posted(432, TEXT).len(), 1);
}

/// GitHub took the comment and its answer was lost: the answer is in doubt,
/// and the next press finds the comment on the ticket.
#[tokio::test]
async fn a_press_after_githubs_lost_answer_finds_the_comment() {
    let r = rig().await;
    r.lose(Loss::Posted);
    let (status, body) = r.act(&r.cookie, 432, boxed(TEXT, KEY)).await;
    assert_eq!(status, 502, "{body}");
    assert!(!body.to_string().contains("First line"), "{body}");
    for _ in 0..2 {
        whole(&r.act(&r.cookie, 432, boxed(TEXT, KEY)).await);
    }
    assert_eq!(r.posted(432, TEXT).len(), 1);
}

/// GitHub's answer to the comment does not read, whether it took the comment
/// or not: the key is kept, and the next press posts only what is not there.
#[tokio::test]
async fn a_press_whose_answer_did_not_read_posts_one_comment() {
    for (loss, there) in [(Loss::PostedUnread, 1), (Loss::Unread, 0)] {
        let r = rig().await;
        r.lose(loss);
        let (status, body) = r.act(&r.cookie, 432, boxed(TEXT, KEY)).await;
        assert_eq!(status, 502, "{loss:?}: {body}");
        assert!(!body.to_string().contains("First line"), "{body}");
        assert_eq!(r.posted(432, TEXT).len(), there, "{loss:?}");
        assert_eq!(r.key_of(432, TEXT), CommentKey::Pending, "{loss:?}");
        for _ in 0..2 {
            whole(&r.act(&r.cookie, 432, boxed(TEXT, KEY)).await);
            assert_eq!(r.posted(432, TEXT).len(), 1, "{loss:?}");
        }
    }
}

/// So with every other press that writes a comment: pressed again, it writes
/// the comment only when it is not there, and then what comes after it.
#[tokio::test]
async fn no_other_press_writes_its_comment_twice_after_an_answer_that_did_not_read() {
    let keyed = json!({"text": TEXT, "answers_ask": true, "key": KEY});
    let unkeyed = json!({"text": TEXT, "answers_ask": true});
    let hold = json!({"kind": "hold", "reason": "Wait for the copy."});
    let close = json!({"kind": "close", "reason": "not_planned", "note": "Not now."});
    let withdraw = json!({"reason": "filed twice"});
    for (path, body) in [
        ("comment", keyed),
        ("comment", unkeyed),
        ("act", hold),
        ("act", close),
        ("withdraw", withdraw),
    ] {
        // What the press writes when nothing goes wrong.
        let r = rig().await;
        let session = r.session().await;
        let path = format!("ticket/432/{path}");
        let press = async |r: &Rig, session: &str| {
            r.obeya(session, "POST", &path, Some(body.clone())).await
        };
        let (status, got) = press(&r, &session).await;
        assert_eq!(status, 200, "{path} {body}: {got}");
        let want = r.tracker.writes();
        assert_eq!(want.len(), 1, "{want:?}");
        for (loss, there) in [(Loss::PostedUnread, 1), (Loss::Unread, 0)] {
            let r = rig().await;
            let session = r.session().await;
            r.lose(loss);
            let (status, got) = press(&r, &session).await;
            assert_eq!(status, 502, "{loss:?} {path} {body}: {got}");
            assert_eq!(r.tracker.writes().len(), there, "{loss:?} {path} {body}");
            let (status, got) = press(&r, &session).await;
            assert_eq!(status, 200, "{loss:?} {path} {body}: {got}");
            let wrote = r.tracker.writes();
            assert_eq!(format!("{wrote:?}"), format!("{want:?}"), "{loss:?}");
        }
    }
}

/// The same, with a sign-in that has ended by the second press: that one
/// must not read as "not posted" either.
#[tokio::test]
async fn an_ended_sign_in_after_a_lost_answer_is_no_refusal() {
    let r = rig().await;
    r.lose(Loss::Posted);
    assert_eq!(r.act(&r.cookie, 432, boxed(TEXT, KEY)).await.0, 502);
    r.refuse(Some(Outcome::SignedOut));
    let (status, body) = r.act(&r.cookie, 432, boxed(TEXT, KEY)).await;
    assert_eq!(status, 502, "{body}");
    r.refuse(None);
    let again = r.cookie_of("jules");
    let (status, body) = r.act(&again, 432, boxed(TEXT, KEY)).await;
    assert!(status == 200 || status >= 500, "{status}: {body}");
    assert_eq!(r.posted(432, TEXT).len(), 1);
}

/// So with the other presses that write a comment first.
#[tokio::test]
async fn an_ended_sign_in_after_a_lost_answer_is_no_refusal_of_any_press() {
    for body in [
        json!({"kind": "hold", "reason": "Wait for the copy."}),
        json!({"kind": "close", "reason": "not_planned", "note": "Not now."}),
    ] {
        let r = rig().await;
        r.lose(Loss::Posted);
        assert_eq!(r.act(&r.cookie, 432, body.clone()).await.0, 502, "{body}");
        r.refuse(Some(Outcome::SignedOut));
        let (status, got) = r.act(&r.cookie, 432, body.clone()).await;
        assert_eq!(status, 502, "{body}: {got}");
        let said = got["title"].as_str().unwrap();
        assert!(said.starts_with("Your sign-in ended"), "{body}: {said}");
        assert_eq!(r.act(&r.cookie, 432, body.clone()).await.0, 401, "{body}");
    }
}

/// A reply whose note may be on the ticket is brought to its end, whichever
/// question waits by then: it is held to the question before it is written.
#[tokio::test]
async fn a_reply_that_was_written_is_finished_whatever_waits_now() {
    let reply = json!({"kind": "reply", "text": "Draw it round.", "question": 1});
    let r = rig().await;
    r.plan_434();
    r.lose(Loss::Posted);
    let (status, got) = r.act(&r.cookie, 434, reply.clone()).await;
    assert_eq!(status, 502, "{got}");
    r.floor.will_ask(QUESTION_PARK);
    let (status, got) = r.act(&r.cookie, 434, reply.clone()).await;
    assert_eq!(status, 200, "{got}");
    assert_eq!(r.posted(434, "Draw it round.").len(), 1);
    r.floor.will_ask(QUESTION_PARK);
    let another = json!({"kind": "reply", "text": "And blue.", "question": 1});
    let (status, got) = r.act(&r.cookie, 434, another).await;
    assert_eq!(status, 409, "{got}");
    assert!(r.posted(434, "And blue.").is_empty());
}

/// A press that is done stays done when the ticket cannot be shown after it.
#[tokio::test]
async fn a_done_press_that_cannot_be_shown_says_that_it_is_done() {
    let r = rig().await;
    let state = &r.tracker.shaped.state;
    state.unread_once_written.store(true, Ordering::SeqCst);
    let hold = json!({"kind": "hold", "reason": "Wait for the copy."});
    let (status, got) = r.act(&r.cookie, 432, hold).await;
    assert_eq!(status, 502, "{got}");
    let said = got["title"].as_str().unwrap();
    assert!(said.starts_with("The press is done, but"), "{said}");
}

#[tokio::test]
async fn one_key_with_another_text_is_another_comment() {
    let r = rig().await;
    whole(&r.act(&r.cookie, 432, boxed(TEXT, KEY)).await);
    whole(&r.act(&r.cookie, 432, boxed("Other words", KEY)).await);
    for text in [TEXT, "Other words"] {
        whole(&r.act(&r.cookie, 432, boxed(text, KEY)).await);
        assert_eq!(r.posted(432, text).len(), 1, "{text}");
    }
}

/// A key is its person's: another person's press of it is their own comment,
/// and so is the same person's comment through Obeya.
#[tokio::test]
async fn one_key_of_two_people_or_of_obeya_is_not_one_comment() {
    let r = rig().await;
    whole(&r.act(&r.cookie, 432, boxed(TEXT, KEY)).await);
    let mate = r.cookie_of("teammate");
    whole(&r.act(&mate, 432, boxed(TEXT, KEY)).await);
    assert_eq!(r.posted(432, TEXT), ["jules", "teammate"]);
    let session = r.session().await;
    // Even the form the store keeps the box's key in is another key here:
    // Obeya's are trimmed of the space it begins with.
    for (key, times) in [(KEY.to_owned(), 3), (kept(KEY, TEXT), 4)] {
        let body = json!({"text": TEXT, "answers_ask": true, "key": key});
        let (status, body) = r
            .obeya(&session, "POST", "ticket/432/comment", Some(body))
            .await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(r.posted(432, TEXT).len(), times);
    }
}

/// A press that ended without a word, as when the workshop was stopped in
/// the middle of it, holds its key for half an hour. After that the key
/// posts again.
#[tokio::test]
async fn a_key_nothing_was_heard_of_posts_again_after_half_an_hour() {
    let r = rig().await;
    let stale = workshop_sync::ticket_chat::PENDING_STALE;
    for (text, ago) in [(TEXT, stale - 60), ("Older", stale + 1)] {
        let got = r
            .store
            .claim(FACTORY, 432, JULES, &kept(KEY, text), now() - ago, false);
        assert_eq!(got, Ok(CommentKey::Claimed));
    }
    let (status, _) = r.act(&r.cookie, 432, boxed(TEXT, KEY)).await;
    assert_eq!(status, 502);
    assert!(r.posted(432, TEXT).is_empty());
    whole(&r.act(&r.cookie, 432, boxed("Older", KEY)).await);
    assert_eq!(r.posted(432, "Older").len(), 1);
}

/// A press that wrote nothing says so, and leaves its key free: the next one
/// posts at once.
#[tokio::test]
async fn a_refused_press_leaves_its_key_free() {
    let r = rig().await;
    r.refuse(Some(Outcome::Forbidden));
    let (status, body) = r.act(&r.cookie, 432, boxed(TEXT, KEY)).await;
    assert_eq!(status, 502, "{body}");
    assert!(!body.to_string().contains("First line"), "{body}");
    r.refuse(None);
    whole(&r.act(&r.cookie, 432, boxed(TEXT, KEY)).await);
    assert_eq!(r.posted(432, TEXT).len(), 1);
    // Refused by the ticket's state, before GitHub is asked to write.
    let (status, body) = r.act(&r.cookie, 406, boxed(TEXT, KEY)).await;
    assert_eq!(status, 409, "{body}");
    assert_eq!(r.key_of(406, TEXT), CommentKey::Claimed, "no key is held");
}

/// Once the comment is written no answer is below 500, whatever the ticket
/// cannot be shown for.
#[tokio::test]
async fn nothing_after_a_posted_comment_reads_as_not_posted() {
    let unseen = json!("The comment is posted, but the ticket could not be shown again.");
    let r = rig().await;
    // The ticket reads until the comment is written, and not after it.
    let state = &r.tracker.shaped.state;
    state.unread_once_written.store(true, Ordering::SeqCst);
    let (status, body) = r.act(&r.cookie, 432, boxed(TEXT, KEY)).await;
    assert_eq!((status, &body["title"]), (502, &unseen), "{body}");
    assert_eq!(r.posted(432, TEXT).len(), 1);
    state.unread.store(false, Ordering::SeqCst);
    whole(&r.act(&r.cookie, 432, boxed(TEXT, KEY)).await);
    assert_eq!(r.posted(432, TEXT).len(), 1);
    // A ticket that is gone since is a 404 to every reader.
    let key = kept(KEY, TEXT);
    let claim = r.store.claim(FACTORY, 987, JULES, &key, now(), false);
    assert_eq!(claim, Ok(CommentKey::Claimed));
    r.store.record(FACTORY, 987, JULES, &key, "").unwrap();
    let (status, body) = r.act(&r.cookie, 987, boxed(TEXT, KEY)).await;
    assert_eq!((status, &body["title"]), (502, &unseen), "{body}");
}

/// Who posted and may no longer read the repository is refused as anybody who
/// may not, and shown nothing of the ticket.
#[tokio::test]
async fn a_posted_key_shows_nothing_to_who_may_no_longer_read() {
    let r = rig().await;
    let key = kept(KEY, TEXT);
    let claim = r.store.claim(FACTORY, 432, JULES, &key, now(), false);
    assert_eq!(claim, Ok(CommentKey::Claimed));
    r.store.record(FACTORY, 432, JULES, &key, "").unwrap();
    r.tracker.person.hide(true);
    let (status, body) = r.act(&r.cookie, 432, boxed(TEXT, KEY)).await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(body["title"], workshop_sync::obeya::NOT_A_READER);
    assert!(body.get("parts").is_none(), "{body}");
    assert!(r.tracker.writes().is_empty());
}

/// Who may not read the repository posts nothing, is shown nothing of the
/// ticket, and leaves no key behind.
#[tokio::test]
async fn a_person_who_may_not_read_the_repository_cannot_press() {
    let r = rig().await;
    r.tracker.person.hide(true);
    for body in [boxed(TEXT, KEY), json!({"kind": "log", "text": TEXT})] {
        let (status, body) = r.act(&r.cookie, 432, body).await;
        assert_eq!(status, 403, "{body}");
        assert_eq!(body["title"], workshop_sync::obeya::NOT_A_READER);
        assert!(body.get("parts").is_none() && body.get("logbook").is_none());
    }
    assert!(r.tracker.writes().is_empty());
    assert_eq!(r.key_of(432, TEXT), CommentKey::Claimed);
    assert!(r.store.presses(FACTORY, 432).unwrap().is_empty());
}

/// Each check of a press comes before anything is written.
#[tokio::test]
async fn a_press_of_the_box_keeps_every_check() {
    let r = rig().await;
    let path = format!("/api/{FACTORY}/ticket/432/act");
    let origin = format!("http://{LANDING}");
    let (ours, me) = (("origin", origin.as_str()), ("cookie", r.cookie.as_str()));
    let theirs = ("origin", "http://other.example.org");
    for (headers, want) in [(vec![ours], 401), (vec![me], 403), (vec![me, theirs], 403)] {
        let (status, body) = r
            .send("POST", &path, &headers, Some(boxed(TEXT, KEY)))
            .await;
        assert_eq!(status, want, "{headers:?}: {body}");
    }
    for body in [
        // A page from before the update names a message of the old chat.
        json!({"kind": "log", "row": 1}),
        json!({"kind": "log", "row": 1, "text": TEXT, "key": KEY}),
        json!({"kind": "log"}),
        json!({"kind": "log", "text": 7}),
        boxed(" \n ", KEY),
        boxed(&"x".repeat(LOG_MAX + 1), KEY),
        boxed(TEXT, "  "),
        boxed(TEXT, &"k".repeat(201)),
        json!({"kind": "log", "text": TEXT, "key": 7}),
    ] {
        let (status, got) = r.act(&r.cookie, 432, body).await;
        assert_eq!(status, 400, "{got}");
    }
    whole(
        &r.act(&r.cookie, 432, boxed("Long key", &"k".repeat(200)))
            .await,
    );
    assert_eq!(r.tracker.writes().len(), 1);
}

/// Every text of [`LOG_MAX`] characters goes through, also written as
/// escapes, twelve bytes a character at the most. No other press has a body
/// of that size.
#[tokio::test]
async fn the_longest_text_goes_through_however_it_is_written() {
    let r = rig().await;
    let escaped = "\\ud83d\\ude00".repeat(LOG_MAX);
    let body = format!(r#"{{"kind":"log","text":"{escaped}","key":"{KEY}"}}"#);
    let said = status_on(r.act_raw(&body).await).await;
    assert_eq!(said, "HTTP/1.1 200 OK");
    assert_eq!(r.posted(432, &"\u{1f600}".repeat(LOG_MAX)).len(), 1);
    let top = json!({"kind": "top", "pad": "x".repeat(BODY_MAX)});
    let far = json!({"kind": "log", "text": "x".repeat(LOG_MAX * 14)});
    for body in [top, far] {
        let (status, _) = r.act(&r.cookie, 432, body).await;
        assert_eq!(status, 413);
    }
    assert_eq!(r.tracker.writes().len(), 1);
}
