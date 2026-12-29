//! What the shared doors of the tests (`doors.rs`) let by: only what the real
//! ones do. A call that leaves out a required value is refused, and an address
//! that no program asks ends the test.

use std::sync::Arc;

use http_body_util::BodyExt;
use serde_json::json;
use testing::TestDir;
use workshop_auth::{Person, challenge};

use crate::doors::{Answer, Doors};
use crate::inside::{FACTORY_SITE, Workshop};
use crate::inside_public::{KEY, VERIFIER, workshop};
use crate::support::{FACTORY, LANDING, OBEYA};

const CHAT: &str = "chat.example.org";

/// Doors of a workshop where everything asked below is there, and the handle of
/// its person.
async fn doors() -> (TestDir, Workshop, Doors, String) {
    let (w, _) = workshop().await;
    let dir = TestDir::new("doors");
    let doors = Doors::of(&w.app, dir.path());
    let person: Person = w.person.clone().unwrap();
    let handle = doors.handle(person);
    (dir, w, doors, handle)
}

/// The status of a refusal, and its kind.
fn refusal(got: &Answer) -> (u16, String) {
    let kind = got.json()["type"].as_str().unwrap_or_default().to_owned();
    (got.status, kind.rsplit(':').next().unwrap().to_owned())
}

/// Each door answers a whole call, and refuses it with any one of its
/// required values left out or wrong.
#[tokio::test]
async fn a_call_that_leaves_out_a_required_value_is_refused() {
    let (_dir, _w, doors, handle) = doors().await;
    let say = format!("/api/{FACTORY}/say");
    let word = r#"{"text":"start epic 1"}"#;
    let (who, window) = (Some(handle.as_str()), [("x-viewer", "w1")]);
    for (who, window, want) in [
        (None, &window[..], (401, "sign-in")),
        (Some("nobody-s"), &window, (401, "signed-out")),
        (who, &[], (400, "bad-request")),
        (who, &[window[0], window[0]], (400, "bad-request")),
    ] {
        let got = doors.ask(("POST", CHAT, &say), who, window, word).await;
        assert_eq!(refusal(&got), (want.0, want.1.to_owned()), "{got:?}");
    }
    let got = doors.ask(("POST", CHAT, &say), who, &window, word).await;
    assert_eq!((got.status, got.json()), (200, json!({"ok": true})));

    let serves = "/annex/obeya/serves";
    for (host, key, want) in [
        (LANDING, &KEY[..], 200),
        (LANDING, &KEY[..1], 401),
        (LANDING, &KEY[1..], 401),
        (CHAT, &KEY, 404),
        ("elsewhere.example", &KEY, 404),
    ] {
        let got = doors.ask(("GET", host, serves), None, key, "").await;
        assert_eq!(got.status, want, "{host} {}: {got:?}", key.len());
        // What the port alone says of every call.
        assert!(got.headers.contains_key("x-industry-apis"), "{got:?}");
    }
    for (host, want) in [(FACTORY_SITE, 200), (LANDING, 404)] {
        let ask = ("GET", host, "/host/bridge.json");
        assert_eq!(doors.ask(ask, None, &[], "").await.status, want, "{host}");
    }
}

/// A call that is passed on whatever its address is answered by the socket
/// itself, which has the host bridge alone.
#[tokio::test]
async fn any_address_is_passed_on_and_the_bridge_alone_answers() {
    let (_dir, _w, doors, _) = doors().await;
    for (host, path, want) in [
        (FACTORY_SITE, "/host/bridge.json", 200),
        (LANDING, "/host/bridge.json", 404),
        (FACTORY_SITE, "/", 404),
        (LANDING, "/annex/obeya/serves", 404),
    ] {
        let got = doors.passed_on(("GET", host, path), &KEY).await;
        assert_eq!(got.status, want, "{host}{path}: {got:?}");
    }
}

/// The port is asked any address too, and has the annexes' doors and the
/// senders' messages alone.
#[tokio::test]
async fn any_address_is_asked_at_the_port_and_its_own_alone_answers() {
    let (_dir, _w, doors, _) = doors().await;
    for (host, path, want) in [
        (LANDING, "/annex/obeya/serves", 200),
        (LANDING, "/obeya/serves", 404),
        (FACTORY_SITE, "/host/bridge.json", 404),
    ] {
        let got = doors.at_the_port(("GET", host, path), &KEY, "").await;
        assert_eq!(got.status, want, "{host}{path}: {got:?}");
    }
}

/// The program's call for a frame is refused as the socket refuses it, and a
/// sign-out ends the one sign-in it names.
#[tokio::test]
async fn a_sign_out_ends_the_sign_in_it_names() {
    let (_dir, w, doors, handle) = doors().await;
    let other = doors.handle(w.person.clone().unwrap());
    let asked = async |handle: &str, origin: &str| {
        let asked = challenge(VERIFIER);
        doors.frame_asked(handle, origin, &asked).await.status
    };
    assert_eq!(asked(&handle, OBEYA).await, 200);
    assert_eq!(asked(&handle, "http://elsewhere.example").await, 400);
    assert_eq!(doors.sign_out(&handle).await.status, 204);
    assert_eq!(asked(&handle, OBEYA).await, 401);
    assert_eq!(asked(&other, OBEYA).await, 200);
}

/// The code of a frame is one that the annex trades for a session of the
/// sign-in, and is none without the word that goes with its challenge.
#[tokio::test]
async fn a_frame_s_code_is_traded_at_the_port() {
    let (_dir, w, doors, handle) = doors().await;
    let take = async |verifier: &str| {
        let code = doors.frame(&handle, OBEYA, &challenge(VERIFIER)).await;
        let body = json!({"code": code, "verifier": verifier}).to_string();
        let ask = ("POST", LANDING, "/annex/obeya/take");
        doors.ask(ask, None, &KEY, &body).await
    };
    assert_ne!(take(&"a".repeat(43)).await.status, 200);
    let got = take(VERIFIER).await;
    assert_eq!(got.status, 200, "{got:?}");
    let session = got.json()["session"].as_str().unwrap().to_owned();
    let with = [KEY[0], KEY[1], ("x-industry-session", session.as_str())];
    let who = async || {
        let ask = ("GET", LANDING, "/annex/obeya/who");
        doors.ask(ask, None, &with, "").await
    };
    let login = w.person.as_ref().unwrap().login.as_str();
    assert_eq!(who().await.json()["login"], login);
    w.app.people().end(&handle);
    assert_eq!(who().await.status, 401);
}

/// The window that the old address of a stream has in its query is the one the
/// socket hears, and the rest of the query goes on.
#[tokio::test]
async fn a_stream_s_window_comes_out_of_its_query() {
    let (_dir, w, doors, handle) = doors().await;
    w.app.note(FACTORY, "one");
    let path = format!("/api/{FACTORY}/events?viewer=w1&tail=1");
    let none = http_body_util::Empty::new();
    let ask = ("GET", CHAT, path.as_str());
    let mut got = doors.open(ask, Some(&handle), &[], none).await;
    assert_eq!(got.status(), 200);
    let mut said = String::new();
    let line = async {
        while !said.contains(r#""one""#) {
            let piece = got.body_mut().frame().await.unwrap().unwrap();
            said.push_str(str::from_utf8(piece.data_ref().unwrap()).unwrap());
        }
    };
    let limit = std::time::Duration::from_secs(20);
    tokio::time::timeout(limit, line).await.expect("the line");
    let here = || w.app.board().tabs[FACTORY].presence.lock().unwrap();
    assert_eq!(here().here(net::now()), 1);
    let path = format!("/api/{FACTORY}/events?tail=1");
    let got = doors.ask(("GET", CHAT, &path), Some(&handle), &[], "");
    assert_eq!(got.await.status, 400);
}

/// Whether the doors know `ask`, sent for `who` with `headers`.
async fn is_known(
    doors: &Arc<Doors>,
    ask: (&'static str, &'static str, &'static str),
    who: Option<&str>,
    headers: &'static [(&'static str, &'static str)],
) -> bool {
    let (doors, who) = (Arc::clone(doors), who.map(str::to_owned));
    let asked = async move { doors.ask(ask, who.as_deref(), headers, "").await };
    tokio::spawn(asked).await.is_ok()
}

/// What no program asks is asked nowhere: a page, a file, a step of the
/// sign-in, a path on another site or with another method, a cookie where a
/// handle says who it is, and a handle where none is read.
#[tokio::test]
async fn an_address_that_no_program_asks_ends_the_test() {
    let (_dir, _w, doors, handle) = doors().await;
    let doors = Arc::new(doors);
    for ask in [
        ("GET", LANDING, "/"),
        ("GET", LANDING, "/usage.json"),
        ("GET", LANDING, "/live"),
        ("GET", LANDING, "/auth/signin"),
        ("GET", LANDING, "/factory/acme-web"),
        ("GET", LANDING, "/factory/acme-web/milestones"),
        ("GET", LANDING, "/api/acme-web/lines"),
        ("GET", CHAT, "/chat"),
        ("GET", CHAT, "/api/acme-web/say"),
        ("PUT", CHAT, "/api/acme-web/queue"),
        ("GET", CHAT, "/api/acme-web/another"),
        ("GET", CHAT, "/v1/f/acme-web/lines"),
        ("GET", FACTORY_SITE, "/api/acme-web/ticket/9"),
    ] {
        assert!(!is_known(&doors, ask, None, &[]).await, "{ask:?}");
    }
    let lines = ("GET", CHAT, "/api/acme-web/lines");
    let serves = ("GET", LANDING, "/annex/obeya/serves");
    let who = Some(handle.as_str());
    assert!(is_known(&doors, lines, who, &[]).await);
    assert!(is_known(&doors, serves, None, &[]).await);
    assert!(!is_known(&doors, lines, None, &[("cookie", "a=b")]).await);
    assert!(!is_known(&doors, serves, who, &[]).await);
}
