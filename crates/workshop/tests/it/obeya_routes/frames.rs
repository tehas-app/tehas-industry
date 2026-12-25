//! The frames of a person signed in through the Interface's program, at the
//! door: their calls, their open streams, and how each ends with the sign-in it
//! came from.

use super::*;
use workshop::Moment;

const DOOR: [(&str, &str); 2] = [
    ("x-industry-annex", "obeya"),
    ("x-industry-annex-key", OBEYA_KEY),
];

/// One frame: its session and its open stream.
struct Room {
    session: String,
    stream: Incoming,
    buf: String,
}

pub(super) fn this_moment() -> Moment {
    Moment {
        wall: now(),
        steady: std::time::Instant::now(),
    }
}

impl Rig {
    /// A sign-in of `login`: its handle. The code host knows it when `known`,
    /// and so does the reports' repository.
    pub(super) fn handle(&self, login: &str, account: &str, known: bool) -> String {
        let ends = now() + 3600;
        let person = Person::signed_in(login.into(), account.into(), TOKEN.into(), ends);
        if known {
            self.tracker.sign_in(&person);
            let world = self.report.world.clone();
            world.person(person.key(), person.login.as_str());
            self.report.shaped.as_person(person.key(), &person.login);
        }
        let handle = self.app.people().open(person, this_moment()).unwrap();
        handle.expose().to_owned()
    }

    /// A session of Obeya's for `handle`, as Obeya gets it.
    pub(super) async fn framed(&self, handle: &str) -> String {
        let asked = challenge(VERIFIER);
        let people = self.app.people();
        let code = people.frame_code(handle, "obeya", &asked, this_moment());
        let body = json!({"code": code.unwrap().expose(), "verifier": VERIFIER});
        let path = "/annex/obeya/take";
        let (status, body) = self.send("POST", path, &DOOR, Some(body)).await;
        assert_eq!(status, 200, "{body}");
        body["session"].as_str().unwrap().to_owned()
    }

    async fn room(&self, session: String) -> Room {
        self.room_by(held::Way::People, session).await
    }

    /// A room whose stream comes by `way`.
    async fn room_by(&self, way: held::Way, session: String) -> Room {
        let path = format!("/annex/obeya/f/{FACTORY}/events");
        let [name, key] = DOOR;
        let headers = [name, key, ("x-industry-session", session.as_str())];
        let stream = self.way(way).await;
        let answer = self.request_on(stream, "GET", &path, &headers, None).await;
        assert_eq!(answer.status(), 200);
        let mut room = Room {
            stream: answer.into_body(),
            session,
            buf: String::new(),
        };
        next_event(&mut room.stream, &mut room.buf, "queue").await;
        room
    }

    /// `room` is over: its stream says so and its session is none.
    async fn is_over(&self, room: &mut Room) {
        let ended = next_event(&mut room.stream, &mut room.buf, "signed_out").await;
        assert_eq!(ended, json!({"error": "sign in first"}));
        let (status, _) = self.obeya(&room.session, "GET", "tickets", None).await;
        assert_eq!(status, 401);
    }

    /// `room` goes on: its session is good, and its stream still hears
    /// what changes, which one that ended does not.
    async fn goes_on(&self, room: &mut Room) {
        let change = Change::Ticket(FACTORY.into(), 432);
        self.app.board().changes.send(change).unwrap();
        let heard = next_event(&mut room.stream, &mut room.buf, "ticket").await;
        assert_eq!(heard, json!({"issue": 432}));
        let (status, _) = self.obeya(&room.session, "GET", "tickets", None).await;
        assert_eq!(status, 200);
    }
}

#[tokio::test]
async fn a_frame_of_the_program_s_person_is_answered_at_the_door() {
    let r = rig().await;
    let handle = r.handle("jules", "1", true);
    let session = r.framed(&handle).await;
    let headers = [DOOR[0], DOOR[1], ("x-industry-session", session.as_str())];
    let who = r.send("GET", "/annex/obeya/who", &headers, None).await;
    assert_eq!(who, (200, json!({"login": "jules"})));
    let (status, _) = r.obeya(&session, "GET", "tickets", None).await;
    assert_eq!(status, 200);
    let out = r
        .send("POST", "/annex/obeya/signout", &headers, Some(json!({})))
        .await;
    assert_eq!(out, (200, json!({"signed_out": true})));
    let (status, _) = r.send("GET", "/annex/obeya/who", &headers, None).await;
    assert_eq!(status, 401);
    let people = r.app.people();
    assert!(people.person(&handle, this_moment()).is_some());
}

/// A room of a person of the program goes on for as long as they are signed
/// in there, as one of the web's does: it hears each change, and its stream
/// does not end by itself.
#[tokio::test]
async fn a_room_of_the_program_s_person_goes_on() {
    let r = rig().await;
    let handle = r.handle("jules", "1", true);
    let mut room = r.room(r.framed(&handle).await).await;
    for _ in 0..3 {
        // Each change has the stream look at its sign-in again.
        r.app.board().paused(FACTORY, "a test".into());
        r.goes_on(&mut room).await;
    }
    r.app.people().end(&handle);
    r.app.board().paused(FACTORY, "a test".into());
    r.is_over(&mut room).await;
}

/// A sign-out ends the rooms of its own sign-in, and those of the person's
/// other browsers go on.
#[tokio::test]
async fn a_sign_out_ends_the_rooms_of_its_own_sign_in() {
    let r = rig().await;
    let (one, two) = (r.handle("jules", "1", true), r.handle("jules", "1", true));
    let mut first = r.room(r.framed(&one).await).await;
    let mut again = r.room(r.framed(&one).await).await;
    let mut second = r.room(r.framed(&two).await).await;
    let mut web = r.room(r.session().await).await;
    r.app.people().end(&one);
    r.app.board().paused(FACTORY, "a test".into());
    r.is_over(&mut first).await;
    r.is_over(&mut again).await;
    r.goes_on(&mut second).await;
    r.goes_on(&mut web).await;
    // Nor does a sign-out on the web reach a room of the program.
    r.auth.sign_out(Some(&r.cookie), now());
    r.app.board().paused(FACTORY, "a test".into());
    r.is_over(&mut web).await;
    r.goes_on(&mut second).await;
}

/// A token the code host refuses on a press ends every room of its person, in
/// each browser, with the open streams. Another person's goes on.
#[tokio::test]
async fn a_refused_token_ends_every_room_of_its_person() {
    let r = rig().await;
    let handles = [("jules", "1"), ("jules", "1"), ("teammate", "2")];
    let [one, two, other] = handles.map(|(login, account)| r.handle(login, account, true));
    let mut first = r.room(r.framed(&one).await).await;
    let mut second = r.room(r.framed(&two).await).await;
    let mut others = r.room(r.framed(&other).await).await;
    *r.tracker.refuse.lock().unwrap() = Some(Outcome::SignedOut);
    let text = Some(json!({"text": "It fails on save."}));
    let press = "ticket/432/comment";
    let (status, _) = r.obeya(&first.session, "POST", press, text).await;
    assert_eq!(status, 401);
    *r.tracker.refuse.lock().unwrap() = None;
    r.app.board().paused(FACTORY, "a test".into());
    r.is_over(&mut first).await;
    r.is_over(&mut second).await;
    r.goes_on(&mut others).await;
    let people = r.app.people();
    let lives = |handle: &str| people.person(handle, this_moment()).is_some();
    assert!(!lives(&one) && !lives(&two) && lives(&other));
}

/// The same of the streams at the port for the annexes, for whose sign-in a
/// frame there may be. A sign-in that opened once the refused question was
/// asked stays, and its room with it.
#[tokio::test]
async fn a_refused_token_ends_the_streams_at_the_port() {
    for from in held::FROM {
        if matches!(from.way, held::Way::People) {
            continue;
        }
        let r = rig().await;
        let (one, two) = (from.own(&r), from.opens_known(&r)());
        let mut first = r.room_by(from.way, from.session(&r, &one).await).await;
        let mut second = r.room_by(from.way, from.session(&r, &two).await).await;
        let (tell, told) = tokio::sync::oneshot::channel();
        let opens = from.opens_known(&r);
        r.app.rights_run_out();
        // The open streams ask for themselves too, and any of the questions may
        // be the refused one. It is refused alone: another that began after the
        // later sign-in would end that one, as the next test has it.
        r.tracker
            .person
            .refuses_once(Outcome::SignedOut, move || tell.send(opens()).unwrap());
        held::read(&r, from.way, &first.session, "tickets").await;
        let later = told.await.unwrap();
        let ended = async {
            while from.lives(&r, &one) || from.lives(&r, &two) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let ended = tokio::time::timeout(LONG, ended).await;
        ended.unwrap_or_else(|_| panic!("{from:?}: they stay"));
        r.app.board().paused(FACTORY, "a test".into());
        r.is_over(&mut first).await;
        r.is_over(&mut second).await;
        assert!(from.lives(&r, &later), "{from:?}: the newer");
        let mut later = r.room_by(from.way, from.session(&r, &later).await).await;
        r.app.board().paused(FACTORY, "a test".into());
        r.goes_on(&mut later).await;
    }
}

/// The other half of that rule. A sign-in that opened during one refused question
/// was there when the next one began, asked for another sign-in of the person:
/// the refusal of that one ends it too, though its own token may be good.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_begun_after_a_sign_in_ends_it_by_its_refusal() {
    for from in held::FROM {
        let r = rig().await;
        let (one, two) = (from.own(&r), from.opens_known(&r)());
        let first = from.session(&r, &one).await;
        let second = from.session(&r, &two).await;
        r.app.rights_run_out();
        let (tell, told) = tokio::sync::oneshot::channel();
        let (begins, begun) = std::sync::mpsc::channel();
        let (opens, person) = (from.opens(&r), r.tracker.person.clone());
        // The first question waits for its answer until the second has begun.
        r.tracker.person.refuses_once(Outcome::SignedOut, move || {
            person.refuses_once(Outcome::SignedOut, move || begins.send(()).unwrap());
            tell.send(opens()).unwrap();
            begun.recv_timeout(LONG).expect("no second question");
        });
        let next = async {
            let later = told.await.unwrap();
            assert!(from.lives(&r, &later), "{from:?}");
            (held::read(&r, from.way, &second, "tickets").await, later)
        };
        let (refused, (refused_too, later)) =
            tokio::join!(held::read(&r, from.way, &first, "tickets"), next);
        assert_eq!([refused, refused_too], [401, 401], "{from:?}");
        let all = [&one, &two, &later].map(|s| from.lives(&r, s));
        assert_eq!(all, [false; 3], "{from:?}");
    }
}

/// The same for one refused on the annex's question of who the person is.
#[tokio::test]
async fn a_token_refused_on_a_question_ends_its_person_s_sessions() {
    let r = rig().await;
    // The code host does not know the first one's token.
    let (one, two) = (r.handle("jules", "1", false), r.handle("jules", "1", true));
    let (first, second) = (r.framed(&one).await, r.framed(&two).await);
    let who = |session: String, query: &'static str| {
        let r = &r;
        async move {
            let headers = [DOOR[0], DOOR[1], ("x-industry-session", session.as_str())];
            let path = format!("/annex/obeya/who{query}");
            r.send("GET", &path, &headers, None).await.0
        }
    };
    assert_eq!(who(second.clone(), "").await, 200);
    assert_eq!(who(first, "?factory=acme-web").await, 401);
    assert_eq!(who(second, "").await, 401);
    assert_eq!(r.app.people().count(), 0);
}
