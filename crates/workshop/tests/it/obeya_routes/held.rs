//! A press whose body is long in coming: what let it in is asked again once the
//! body is whole.

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

/// Each route of a factory that takes a body, with one it would read.
fn presses() -> [(&'static str, Value); 12] {
    [
        ("queue", json!({"kind": "loose", "issue": 432, "at": 0})),
        (
            "releases/move",
            json!({"pin": {"issue": 431}, "to": "current", "at": 0}),
        ),
        ("releases/apply", json!({"basis": "none"})),
        ("releases/prepare", json!({"kind": "minor"})),
        ("releases/release", json!({"kind": "minor"})),
        ("ticket/431/act", json!({"kind": "hold", "reason": "Wait."})),
        ("ticket/431/comment", json!({"text": "One word."})),
        ("ticket/431/text", json!({"point": "One point."})),
        ("ticket/431/change", json!({"text": "Another."})),
        ("ticket/431/withdraw", json!({"text": "No more."})),
        ("file", json!({"title": "A thing", "body": "It is so."})),
        ("report", json!({"title": "A thing"})),
    ]
}

/// `body` pressed at `rest`, the head first and the body once `between` ran.
/// The status of the answer.
async fn late(r: &Rig, session: &str, rest: &str, body: &Value, between: impl FnOnce()) -> u16 {
    let body = body.to_string();
    let head = format!(
        "POST /annex/obeya/f/{FACTORY}/{rest} HTTP/1.1\r\nhost: {LANDING}\r\n\
         x-industry-annex: obeya\r\nx-industry-annex-key: {OBEYA_KEY}\r\n\
         x-industry-session: {session}\r\nconnection: close\r\n\
         content-length: {}\r\n\r\n",
        body.len()
    );
    let mut stream = TcpStream::connect(r.addr).await.unwrap();
    stream.write_all(head.as_bytes()).await.unwrap();
    // The door has let it by.
    tokio::time::sleep(Duration::from_millis(100)).await;
    between();
    stream.write_all(body.as_bytes()).await.unwrap();
    let mut got = String::new();
    let end = stream.read_to_string(&mut got);
    let soon = Duration::from_secs(10);
    tokio::time::timeout(soon, end).await.unwrap().unwrap();
    let status = got.split(' ').nth(1).expect("a status line");
    status.parse().unwrap()
}

/// What a press may change here.
fn all(r: &Rig) -> (queue::Order, Vec<String>, String) {
    let order = r.store.order(FACTORY).unwrap();
    let wrote = format!("{:?}", r.tracker.world.wrote());
    (order, r.heard(), wrote)
}

/// A press whose sign-in, or whose right to read the repository, is gone when
/// its body is whole does nothing and is told so.
#[tokio::test]
async fn a_press_is_asked_again_when_its_body_is_whole() {
    let mut wrong = Vec::new();
    for (rest, body) in presses() {
        for want in [401, 403] {
            let r = rig_of(true, true).await;
            let session = r.session().await;
            let before = all(&r);
            let ends = || {
                if want == 401 {
                    r.auth.sign_out(Some(&r.cookie), now());
                } else {
                    r.tracker.person.hide(true);
                    r.app.rights_run_out();
                }
            };
            let got = late(&r, &session, rest, &body, ends).await;
            if got != want || all(&r) != before {
                wrong.push(format!("{rest}: {got} for {want}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Who may not read the repository is told so at once, before any of the body,
/// and so is a reader who may not move the work.
#[tokio::test]
async fn a_press_that_may_not_be_made_waits_for_no_body() {
    let moves = ["queue", "releases/apply", "releases/move"];
    for hidden in [true, false] {
        let r = rig().await;
        r.tracker.writer("teammate");
        let session = r.signed_in("teammate", TOKEN).await;
        r.tracker.person.hide(hidden);
        for (rest, _) in presses() {
            if !hidden && !moves.contains(&rest) {
                continue;
            }
            let head = format!(
                "POST /annex/obeya/f/{FACTORY}/{rest} HTTP/1.1\r\nhost: {LANDING}\r\n\
                 x-industry-annex: obeya\r\nx-industry-annex-key: {OBEYA_KEY}\r\n\
                 x-industry-session: {session}\r\ncontent-length: 20\r\n\r\n"
            );
            let mut stream = TcpStream::connect(r.addr).await.unwrap();
            stream.write_all(head.as_bytes()).await.unwrap();
            let mut got = [0; 12];
            let read = stream.read_exact(&mut got);
            let read = tokio::time::timeout(Duration::from_secs(5), read).await;
            assert!(read.is_ok(), "{rest}: nothing came, hidden: {hidden}");
            assert_eq!(&got, b"HTTP/1.1 403", "{rest}, hidden: {hidden}");
        }
    }
}

/// A press whose body stays away is let go after its time, all of them at
/// once, and nothing is done.
#[tokio::test]
async fn a_press_whose_body_stays_away_is_let_go() {
    let r = rig_of(true, true).await;
    let session = r.session().await;
    let before = all(&r);
    let mut waiting = Vec::new();
    for (rest, _) in presses().into_iter().filter(|(rest, _)| *rest != "report") {
        let head = format!(
            "POST /annex/obeya/f/{FACTORY}/{rest} HTTP/1.1\r\nhost: {LANDING}\r\n\
             x-industry-annex: obeya\r\nx-industry-annex-key: {OBEYA_KEY}\r\n\
             x-industry-session: {session}\r\ncontent-length: 20\r\n\r\n{{"
        );
        let addr = r.addr;
        waiting.push(tokio::spawn(async move {
            let mut stream = TcpStream::connect(addr).await.unwrap();
            stream.write_all(head.as_bytes()).await.unwrap();
            let mut got = String::new();
            let end = stream.read_to_string(&mut got);
            let end = tokio::time::timeout(Duration::from_secs(15), end).await;
            (rest, end.is_ok(), got)
        }));
    }
    let mut wrong = Vec::new();
    for w in waiting {
        let (rest, ended, got) = w.await.unwrap();
        if !ended || !got.starts_with("HTTP/1.1 400 ") || !got.contains("whole in time") {
            let line = got.lines().next().unwrap_or("nothing");
            wrong.push(format!("{rest}: {line}, ended: {ended}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert_eq!(all(&r), before);
}

/// A report's output may take long to come, and as long as it goes on it has
/// ten minutes in all. Then its connection is closed, and nothing is filed.
#[tokio::test]
async fn a_report_that_goes_on_coming_has_ten_minutes() {
    let r = rig_of(true, true).await;
    let session = r.session().await;
    let before = all(&r);
    let head = format!(
        "POST /annex/obeya/f/{FACTORY}/report HTTP/1.1\r\nhost: {LANDING}\r\n\
         x-industry-annex: obeya\r\nx-industry-annex-key: {OBEYA_KEY}\r\n\
         x-industry-session: {session}\r\ncontent-length: 1000\r\n\r\n"
    );
    tokio::time::pause();
    let began = tokio::time::Instant::now();
    let stream = TcpStream::connect(r.addr).await.unwrap();
    let (mut from, mut to) = stream.into_split();
    to.write_all(head.as_bytes()).await.unwrap();
    let sends = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            if to.write_all(b" ").await.is_err() {
                return;
            }
        }
    });
    let mut got = String::new();
    from.read_to_string(&mut got).await.unwrap();
    let took = began.elapsed().as_secs();
    sends.abort();
    assert!(got.starts_with("HTTP/1.1 400 "), "{got}");
    assert!(got.contains("did not arrive whole in time"), "{got}");
    assert!((600..620).contains(&took), "{took} s");
    assert_eq!(all(&r), before);
}

/// One that is still good when its body is whole is made.
#[tokio::test]
async fn a_press_whose_body_comes_late_is_made() {
    let r = rig().await;
    let session = r.session().await;
    let (rest, body) = presses()[0].clone();
    assert_eq!(late(&r, &session, rest, &body, || ()).await, 200);
    assert_eq!(r.heard().len(), 1);
}
