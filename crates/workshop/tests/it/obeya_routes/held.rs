//! A press whose body is long in coming: what let it in is asked again once the
//! body is whole.

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

impl Rig {
    /// Opens one more sign-in of jules, and gives its handle.
    pub(super) fn opens(&self) -> impl Fn() -> String + Clone + Send + Sync + 'static {
        let people = self.app.people();
        move || {
            let person = person("jules", "gho_later");
            let handle = people.open(person, frames::this_moment()).unwrap();
            handle.expose().to_owned()
        }
    }

    /// The same of one whom the code host knows.
    pub(super) fn opens_known(&self) -> impl FnOnce() -> String + Send + 'static {
        let people = self.app.people();
        let person = person("jules", TOKEN);
        self.tracker.sign_in(&person);
        move || {
            let handle = people.open(person, frames::this_moment()).unwrap();
            handle.expose().to_owned()
        }
    }

    /// Whether the sign-in of `handle` is still good.
    pub(super) fn lives(&self, handle: &str) -> bool {
        let people = self.app.people();
        people.person(handle, frames::this_moment()).is_some()
    }
}

/// Each route of a factory that takes a body.
const PRESSES: [&str; 12] = [
    "queue",
    "releases/move",
    "releases/apply",
    "releases/prepare",
    "releases/release",
    "ticket/431/act",
    "ticket/432/comment",
    "ticket/432/text",
    "ticket/432/change",
    "ticket/432/withdraw",
    "file",
    "report",
];

/// A body of the press at `rest` that would be done, once what it needs is there.
async fn good(r: &Rig, session: &str, rest: &str) -> Value {
    let minor = json!({"kind": "minor"});
    match rest {
        "queue" => json!({"kind": "loose", "issue": 432, "at": 0}),
        "releases/move" => json!({"pin": {"issue": 431}, "to": "current", "at": 0}),
        "releases/apply" => {
            let asked = Some(json!({}));
            let (status, plan) = r.obeya(session, "POST", "releases/plan", asked).await;
            assert_eq!(status, 200, "{plan}");
            json!({"basis": plan["plan"]["basis"]})
        }
        "releases/prepare" => {
            release_github(r);
            minor
        }
        "releases/release" => {
            release_github(r);
            let asked = Some(minor.clone());
            let (status, v) = r.obeya(session, "POST", "releases/prepare", asked).await;
            assert_eq!(status, 200, "{v}");
            read_prepared(r, "clean");
            minor
        }
        "ticket/431/act" => json!({"kind": "hold", "reason": "Wait."}),
        "ticket/432/comment" => json!({"text": "One word."}),
        "ticket/432/text" => json!({"append": "One point."}),
        "ticket/432/change" => json!({"title": "Another", "body": "It is another."}),
        "ticket/432/withdraw" => json!({"reason": "Filed twice."}),
        "file" => json!({"draft": "d1", "kind": "idea", "title": "A thing", "body": "It is so."}),
        "report" => {
            obeya_repo(r, 200, false);
            filing("It goes on.", "Nothing.")
        }
        other => panic!("this test knows no press {other}"),
    }
}

/// `body` pressed at `rest`, the head first and the body once `between` ran, when
/// the door has let the press by. The status of the answer.
async fn late(r: &Rig, session: &str, (rest, body): (&str, &Value), between: impl FnOnce()) -> u16 {
    let path = format!("/annex/obeya/f/{FACTORY}/{rest}");
    let headers = as_obeya(session);
    let at = (LANDING, path.as_str());
    let stream = r.doors.port_line().await;
    let body = body.to_string();
    let answer = crate::support::post_late(stream, at, &headers, &body, between);
    answer.await.0
}

/// What a press may change here.
fn all(r: &Rig) -> (queue::Order, Vec<String>, String) {
    let order = r.store.order(FACTORY).unwrap();
    let filed = r.tracker.shaped.state.filed.lock().unwrap().clone();
    let wrote = format!(
        "{:?} {filed:?} {:?}",
        r.tracker.world.wrote(),
        r.report.filed()
    );
    (order, r.heard(), wrote)
}

/// A press whose sign-in, or whose right to read the repository, is gone when
/// its body is whole does nothing and is told so. The same press is done where
/// nothing is gone, so what stops it is not its body.
#[tokio::test]
async fn a_press_is_asked_again_when_its_body_is_whole() {
    let mut wrong = Vec::new();
    for rest in PRESSES {
        for want in [401, 403, 200] {
            let r = rig_of(true, true).await;
            r.tracker.track("jules");
            let session = r.session().await;
            let body = good(&r, &session, rest).await;
            let before = all(&r);
            let ends = || match want {
                401 => {
                    r.app.people().end(&r.mine);
                }
                403 => {
                    r.tracker.person.hide(true);
                    r.app.rights_run_out();
                }
                _ => {}
            };
            let got = late(&r, &session, (rest, &body), ends).await;
            let done = all(&r) != before;
            if got != want || done != (want == 200) {
                wrong.push(format!("{rest}: {got} for {want}, done: {done}"));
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
        for rest in PRESSES {
            if !hidden && !moves.contains(&rest) {
                continue;
            }
            let mut stream = r.doors.port_line().await;
            let head = format!(
                "POST /annex/obeya/f/{FACTORY}/{rest} HTTP/1.1\r\nhost: {LANDING}\r\n\
                 x-industry-annex: obeya\r\nx-industry-annex-key: {OBEYA_KEY}\r\n\
                 x-industry-session: {session}\r\ncontent-length: 20\r\n\r\n"
            );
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
    for rest in PRESSES.into_iter().filter(|rest| *rest != "report") {
        let mut stream = r.doors.port_line().await;
        let head = format!(
            "POST /annex/obeya/f/{FACTORY}/{rest} HTTP/1.1\r\nhost: {LANDING}\r\n\
             x-industry-annex: obeya\r\nx-industry-annex-key: {OBEYA_KEY}\r\n\
             x-industry-session: {session}\r\ncontent-length: 20\r\n\r\n{{"
        );
        waiting.push(tokio::spawn(async move {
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
    let stream = r.doors.port_line().await;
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
    let rest = "queue";
    let body = good(&r, &session, rest).await;
    let got = late(&r, &session, (rest, &body), || ()).await;
    assert_eq!(got, 200);
    assert_eq!(r.heard().len(), 1);
}
