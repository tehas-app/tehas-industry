//! `POST /v1/people/frame` on the program's socket (`src/inside/frame.rs`):
//! asked with the pinned Interface's own client where that says all, and byte
//! by byte where a caller would not. The codes are traded at the annexes' doors
//! on their port.

use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use interface_inside::{Call, Inside, PeopleError, PersonHandle};
use interface_model::people::Secret;
use serde_json::{Value, json};
use tokio::net::UnixStream;
use workshop::Moment;
use workshop_auth::{Person, challenge};

use crate::doors::send;
use crate::inside::{PERSON, Workshop, own_uid};
use crate::inside_public::{KEY, MEMO_KEY, Pieces, Said, VERIFIER, keyed, workshop};
use crate::support::{FACTORY, LANDING, OBEYA};

const MEMO: &str = "http://memo.tehas";

/// A sign-in of `login`, by its handle. The code host knows its token only
/// when it is [`PERSON`]'s of the rig.
fn handle_of(w: &Workshop, login: &str) -> String {
    let now = Moment::now();
    let person = Person::signed_in(
        login.into(),
        login.into(),
        "made-up".into(),
        now.wall + 3600,
    );
    let handle = w.app.people().open(person, now).unwrap();
    handle.expose().to_owned()
}

fn ask(origin: &str, challenge: &str) -> String {
    json!({"origin": origin, "challenge": challenge}).to_string()
}

/// The answer to `body`, sent for `handles`.
async fn asked(w: &Workshop, handles: &[&str], body: &str) -> Said {
    let stream = UnixStream::connect(&w.socket).await.unwrap();
    let handles: Vec<_> = handles.iter().map(|h| ("x-industry-person", *h)).collect();
    let body = Full::new(Bytes::from(body.to_owned()));
    let call = ("POST", "ui.sock", "/v1/people/frame");
    let got = send(stream, call, &handles, body).await;
    let (status, headers) = (got.status().as_u16(), got.headers().clone());
    let body = got.into_body().collect().await.unwrap().to_bytes();
    Said::of((status, headers, body))
}

/// The status, the kind and the sentence of a refusal.
fn refusal(said: &Said) -> (u16, String, String) {
    let v: Value = serde_json::from_slice(&said.body).unwrap();
    let of = |key: &str| v[key].as_str().unwrap_or_default().to_owned();
    let kind = of("type").rsplit(':').next().unwrap().to_owned();
    (said.status, kind, of("title"))
}

/// What the annex of `key` gets for `code`.
async fn taken(w: &Workshop, annex: &str, key: &[(&str, &str)], code: &str) -> Said {
    let body = json!({"code": code, "verifier": VERIFIER}).to_string();
    let path = format!("/annex/{annex}/take");
    keyed(w, ("POST", LANDING, &path), key, &body).await
}

/// The program's own client gets a code for each open annex's page, and the
/// annex a session of that person for it: once, and no other annex's.
#[tokio::test]
async fn a_code_is_good_at_the_door_of_its_annex() {
    let (w, _) = workshop().await;
    let handle = handle_of(&w, PERSON);
    let inside = Inside::new(&w.socket);
    let call = Call::none().person(PersonHandle::new(&handle));
    let asked = Secret::new(challenge(VERIFIER));
    for (origin, own, other) in [
        (OBEYA, ("obeya", &KEY), ("memo", &MEMO_KEY)),
        (MEMO, ("memo", &MEMO_KEY), ("obeya", &KEY)),
    ] {
        let code = inside.frame_code(origin, &asked, &call).await.unwrap();
        let refused = taken(&w, other.0, other.1, code.expose()).await;
        assert_ne!(refused.status, 200, "{origin}: {refused:?}");
        let got = taken(&w, own.0, own.1, code.expose()).await;
        assert_eq!(got.status, 200, "{origin}: {got:?}");
        let again = taken(&w, own.0, own.1, code.expose()).await;
        assert_ne!(again.status, 200, "{origin}: {again:?}");
        let v: Value = serde_json::from_slice(&got.body).unwrap();
        let session = ("x-industry-session", v["session"].as_str().unwrap());
        let with = [own.1[0], own.1[1], session];
        let who = format!("/annex/{}/who", own.0);
        let got = keyed(&w, ("GET", LANDING, &who), &with, "").await;
        let whose = br#"{"account":"person-1","code_host":"github.com","login":"person-1"}"#;
        assert_eq!(&got.body[..], whose, "{origin}");
    }
}

/// The answer is the code alone, which nothing on the way may keep.
#[tokio::test]
async fn the_code_is_the_whole_answer() {
    let (w, _) = workshop().await;
    let handle = handle_of(&w, PERSON);
    let got = asked(&w, &[&handle], &ask(OBEYA, &challenge(VERIFIER))).await;
    assert_eq!(got.status, 200, "{got:?}");
    let v: Value = serde_json::from_slice(&got.body).unwrap();
    let code = v["code"].as_str().unwrap();
    assert_eq!(v, json!({ "code": code }));
    let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    assert!(code.len() == 64 && code.bytes().all(hex), "{code}");
    let header = |name: &str| {
        let found = got.headers.iter().find(|(k, _)| k == name);
        found.map(|(_, v)| String::from_utf8(v.clone()).unwrap())
    };
    assert_eq!(header("cache-control").as_deref(), Some("no-store"));
    assert_eq!(header("content-type").as_deref(), Some("application/json"));
}

/// The origin is an open annex's to the byte, and the challenge is one.
/// Whatever else is asked, the refusal repeats nothing of it.
#[tokio::test]
async fn a_page_that_may_not_ask_gets_no_code() {
    const ORIGIN: &str = "This page may not ask for a sign-in.";
    const CHALLENGE: &str = "The sign-in of this page does not read. Open it again.";
    let (w, _) = workshop().await;
    let handle = handle_of(&w, PERSON);
    let good = challenge(VERIFIER);
    let look_alikes = |origin: &str| {
        let host = origin.strip_prefix("http://").unwrap();
        [
            host.to_owned(),
            format!("//{host}"),
            format!("https://{host}"),
            format!("HTTP://{host}"),
            origin.to_uppercase(),
            format!("{origin}/"),
            format!("{origin}/room"),
            format!("{origin}?"),
            format!("{origin}#"),
            format!("{origin}:80"),
            format!("{origin}."),
            format!("{origin}.elsewhere.example"),
            format!("http://person-1@{host}"),
            format!("http://a.{host}"),
            format!(" {origin}"),
            format!("{origin}\n"),
            format!("{origin} {origin}"),
            origin[..origin.len() - 1].to_owned(),
        ]
    };
    let mut odd = ["", "null", "*"].map(str::to_owned).to_vec();
    odd.extend([OBEYA, MEMO].into_iter().flat_map(look_alikes));
    // An annex that has no open door, and the workshop's own site.
    odd.extend([
        "http://plans.tehas".to_owned(),
        format!("https://{LANDING}"),
    ]);
    let page = odd.iter().map(|o| (o.as_str(), good.as_str(), ORIGIN));
    let (short, long, hex) = (&good[1..], format!("{good}A"), "a".repeat(64));
    let (padded, slash) = (format!("{short}="), format!("/{short}"));
    let (space, loose) = (format!(" {short}"), format!("{}_", &good[..42]));
    let challenges = ["", short, &long, &hex, &padded, &slash, &space, &loose];
    let challenges = challenges.iter().map(|c| (OBEYA, *c, CHALLENGE));
    for (origin, challenge, says) in page.chain(challenges) {
        let got = asked(&w, &[&handle], &ask(origin, challenge)).await;
        let want = (400, "bad-request".to_owned(), says.to_owned());
        assert_eq!(refusal(&got), want, "{origin:?} {challenge:?}");
    }
}

/// A code is made by a `POST` alone.
#[tokio::test]
async fn another_method_is_no_call() {
    let (w, _) = workshop().await;
    let handle = handle_of(&w, PERSON);
    let with = [("x-industry-person", handle.as_str())];
    let whole = ask(OBEYA, &challenge(VERIFIER));
    for (method, want) in [
        ("GET", 405),
        ("PUT", 405),
        ("PATCH", 405),
        ("DELETE", 405),
        ("OPTIONS", 405),
        ("POST", 200),
    ] {
        let stream = UnixStream::connect(&w.socket).await.unwrap();
        let body = Full::new(Bytes::from(whole.clone()));
        let call = (method, "ui.sock", "/v1/people/frame");
        let got = send(stream, call, &with, body).await;
        assert_eq!(got.status().as_u16(), want, "{method}");
    }
}

/// With no annex's door open there is no page to sign in to.
#[tokio::test]
async fn with_no_open_door_there_is_nothing_to_sign_in_to() {
    let w = Workshop::bare_of(own_uid(), &[FACTORY]).await;
    let handle = handle_of(&w, PERSON);
    let got = asked(&w, &[&handle], &ask(OBEYA, &challenge(VERIFIER))).await;
    let says = "There is nothing to sign in to here.".to_owned();
    assert_eq!(refusal(&got), (404, "not-found".to_owned(), says));
}

/// Nobody gets a code, and neither does a handle that is not good. The handle
/// comes first: the body is not read, and need not come.
#[tokio::test]
async fn without_a_good_handle_nothing_is_read() {
    let (w, _) = workshop().await;
    let (good, ended) = (handle_of(&w, PERSON), handle_of(&w, PERSON));
    w.app.people().end(&ended);
    let unknown = "0".repeat(64);
    let odd: [(&[&str], &str); 6] = [
        (&[], "sign-in"),
        (&[""], "signed-out"),
        (&[&unknown], "signed-out"),
        (&[&ended], "signed-out"),
        (&[&good, &good], "signed-out"),
        (&[&good, &unknown], "signed-out"),
    ];
    let whole = ask(OBEYA, &challenge(VERIFIER));
    for (handles, kind) in odd {
        for body in [whole.as_str(), "no JSON"] {
            let (status, said, _) = refusal(&asked(&w, handles, body).await);
            assert_eq!((status, said.as_str()), (401, kind), "{handles:?}");
        }
    }
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Bytes>();
    let stream = UnixStream::connect(&w.socket).await.unwrap();
    let call = ("POST", "ui.sock", "/v1/people/frame");
    let with = [("x-industry-person", ended.as_str())];
    let got = send(stream, call, &with, Pieces(rx));
    let got = tokio::time::timeout(Duration::from_secs(3), got).await;
    assert_eq!(got.expect("an answer with no body").status(), 401);
    drop(tx);
    assert_eq!(asked(&w, &[&good], &whole).await.status, 200);
}

/// A sign-in that ends while its call's body is under way gets no code.
#[tokio::test]
async fn a_sign_in_that_ends_before_the_body_gets_no_code() {
    let (w, _) = workshop().await;
    let handle = handle_of(&w, PERSON);
    let whole = ask(OBEYA, &challenge(VERIFIER));
    let (first, rest) = whole.split_at(20);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Bytes>();
    tx.send(Bytes::from(first.to_owned())).unwrap();
    let stream = UnixStream::connect(&w.socket).await.unwrap();
    let with = [("x-industry-person", handle.as_str())];
    let call = ("POST", "ui.sock", "/v1/people/frame");
    let answer = send(stream, call, &with, Pieces(rx));
    let ends = async {
        // Long enough for the call to be past its first look at the handle.
        tokio::time::sleep(Duration::from_millis(300)).await;
        w.app.people().end(&handle);
        tx.send(Bytes::from(rest.to_owned())).unwrap();
        drop(tx);
    };
    let (got, ()) = tokio::join!(answer, ends);
    assert_eq!(got.status(), 401);
    let body = got.into_body().collect().await.unwrap().to_bytes();
    let said: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(said["type"], "urn:tehas:industry:signed-out");
}

/// What is no call's body is refused in one sentence, one that is too long
/// before its end, and one that does not come after five seconds.
#[tokio::test]
async fn a_body_that_is_none_is_refused() {
    let (w, _) = workshop().await;
    let handle = handle_of(&w, PERSON);
    let unread = (
        400,
        "bad-request".to_owned(),
        "The call does not read.".into(),
    );
    let half = json!({ "origin": OBEYA }).to_string();
    for body in ["", "{}", "null", "hush-word", "{\"origin\":", &half] {
        assert_eq!(
            refusal(&asked(&w, &[&handle], body).await),
            unread,
            "{body}"
        );
    }
    for (bytes, want) in [(8 * 1024 + 1, 413), (8 * 1024, 408)] {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Bytes>();
        tx.send(Bytes::from(vec![b' '; bytes])).unwrap();
        let stream = UnixStream::connect(&w.socket).await.unwrap();
        let with = [("x-industry-person", handle.as_str())];
        let call = ("POST", "ui.sock", "/v1/people/frame");
        let got = send(stream, call, &with, Pieces(rx));
        let got = tokio::time::timeout(Duration::from_secs(9), got).await;
        assert_eq!(got.expect("within the program's wait").status(), want);
        drop(tx);
    }
}

/// When an annex's call shows that the code host takes the person's token no
/// more, the program's next call for that person says that they are signed out.
#[tokio::test]
async fn a_token_refused_in_a_frame_signs_the_person_out_of_the_program() {
    let (w, _) = workshop().await;
    let (handle, other) = (handle_of(&w, "person-2"), handle_of(&w, PERSON));
    let whole = ask(OBEYA, &challenge(VERIFIER));
    let code = asked(&w, &[&handle], &whole).await;
    let code: Value = serde_json::from_slice(&code.body).unwrap();
    let got = taken(&w, "obeya", &KEY, code["code"].as_str().unwrap()).await;
    let v: Value = serde_json::from_slice(&got.body).unwrap();
    let session = ("x-industry-session", v["session"].as_str().unwrap());
    let with = [KEY[0], KEY[1], session];
    let who = format!("/annex/obeya/who?factory={FACTORY}");
    let got = keyed(&w, ("GET", LANDING, &who), &with, "").await;
    assert_eq!(got.status, 401, "{got:?}");
    let inside = Inside::new(&w.socket);
    let call = |handle: &str| Call::none().person(PersonHandle::new(handle));
    let challenge = Secret::new(challenge(VERIFIER));
    let got = inside.frame_code(OBEYA, &challenge, &call(&handle)).await;
    assert!(matches!(got, Err(PeopleError::SignedOut { .. })), "{got:?}");
    let got = inside.frame_code(OBEYA, &challenge, &call(&other)).await;
    assert!(got.is_ok(), "{got:?}");
}
