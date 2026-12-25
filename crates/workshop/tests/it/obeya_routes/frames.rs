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

fn this_moment() -> Moment {
    Moment {
        wall: now(),
        steady: std::time::Instant::now(),
    }
}

impl Rig {
    /// A sign-in of `login`: its handle. The code host knows it when `known`.
    fn handle(&self, login: &str, account: &str, known: bool) -> String {
        let ends = now() + 3600;
        let person = Person::signed_in(login.into(), account.into(), TOKEN.into(), ends);
        if known {
            self.tracker.sign_in(&person);
        }
        let handle = self.app.people().open(person, this_moment()).unwrap();
        handle.expose().to_owned()
    }

    /// A session of Obeya's for `handle`, as Obeya gets it.
    async fn framed(&self, handle: &str) -> String {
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
        let path = format!("/annex/obeya/f/{FACTORY}/events");
        let [name, key] = DOOR;
        let headers = [name, key, ("x-industry-session", session.as_str())];
        let answer = self.request("GET", &path, &headers, None).await;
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
