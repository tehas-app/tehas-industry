//! A press whose body is long in coming: what let it in is asked again once the
//! body is whole, at the people's address and at the port for the annexes.

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use workshop::{AnnexSocket, serve_annexes_for};

use super::*;

/// The ways a press of an annex comes to the workshop.
#[derive(Clone, Copy, Debug)]
pub(super) enum Way {
    /// The people's address.
    People,
    /// The port for the annexes and the senders.
    Port,
}

const WAYS: [Way; 2] = [Way::People, Way::Port];

impl Rig {
    /// A new connection by `way`. The port is made for this one.
    pub(super) async fn way(&self, way: Way) -> TcpStream {
        let at = match way {
            Way::People => self.addr,
            Way::Port => {
                let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
                let at = listener.local_addr().unwrap();
                let (app, socket) = (Arc::clone(&self.app), AnnexSocket { listener });
                tokio::spawn(serve_annexes_for(app, socket, 1024, |_| true));
                at
            }
        };
        TcpStream::connect(at).await.unwrap()
    }
}

/// How a press of an annex comes, and by whose sign-in its frame was opened.
#[derive(Clone, Copy, Debug)]
pub(super) struct From {
    pub(super) way: Way,
    /// The frame is of a person of the Interface's program, else of one of the
    /// workshop's own pages.
    program: bool,
}

/// Every pair there is: the program's people come with the port alone.
pub(super) const FROM: [From; 3] = [
    From {
        way: Way::People,
        program: false,
    },
    From {
        way: Way::Port,
        program: false,
    },
    From {
        way: Way::Port,
        program: true,
    },
];

impl From {
    /// The sign-in the rig's frame is of: a cookie, or a handle.
    pub(super) fn own(self, r: &Rig) -> String {
        match self.program {
            true => r.handle("jules", "1", true),
            false => r.cookie.clone(),
        }
    }

    /// The session of a frame of that sign-in.
    pub(super) async fn session(self, r: &Rig, own: &str) -> String {
        match self.program {
            true => r.framed(own).await,
            false => r.session_of(own).await,
        }
    }

    /// Opens one more sign-in of the same person, and says which.
    pub(super) fn opens(self, r: &Rig) -> impl Fn() -> String + Clone + Send + Sync + 'static {
        let (auth, people) = (Arc::clone(&r.auth), r.app.people());
        move || {
            let token = "gho_later".to_owned();
            if self.program {
                let ends = now() + 3600;
                let person = Person::signed_in("jules".into(), "1".into(), token, ends);
                let handle = people.open(person, frames::this_moment()).unwrap();
                return handle.expose().to_owned();
            }
            let id = auth.session_for(Person::new("jules".into(), token), now());
            format!("industry_session={}", id.unwrap())
        }
    }

    /// The same of one whom the code host knows.
    pub(super) fn opens_known(self, r: &Rig) -> impl FnOnce() -> String + Send + 'static {
        let (auth, people) = (Arc::clone(&r.auth), r.app.people());
        let (login, ends) = ("jules".to_owned(), now() + 3600);
        let person = match self.program {
            true => Person::signed_in(login, "1".into(), TOKEN.into(), ends),
            false => Person::new(login, TOKEN.into()),
        };
        r.tracker.sign_in(&person);
        move || match self.program {
            true => {
                let handle = people.open(person, frames::this_moment()).unwrap();
                handle.expose().to_owned()
            }
            false => {
                let id = auth.session_for(person, now()).unwrap();
                format!("industry_session={id}")
            }
        }
    }

    /// Whether `sign_in` is still good.
    pub(super) fn lives(self, r: &Rig, sign_in: &str) -> bool {
        match self.program {
            true => r
                .app
                .people()
                .person(sign_in, frames::this_moment())
                .is_some(),
            false => r.auth.person(Some(sign_in), now()).is_some(),
        }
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
async fn late(
    r: &Rig,
    way: Way,
    session: &str,
    (rest, body): (&str, &Value),
    between: impl FnOnce(),
) -> u16 {
    let path = format!("/annex/obeya/f/{FACTORY}/{rest}");
    let headers = [
        ("x-industry-annex", "obeya"),
        ("x-industry-annex-key", OBEYA_KEY),
        ("x-industry-session", session),
    ];
    let at = (LANDING, path.as_str());
    let stream = r.way(way).await;
    let body = body.to_string();
    let answer = crate::support::post_late(stream, at, &headers, &body, between);
    answer.await.0
}

/// The status of a read of the factory's `rest` by `way`.
pub(super) async fn read(r: &Rig, way: Way, session: &str, rest: &str) -> u16 {
    ask(r, way, session, &format!("f/{FACTORY}/{rest}")).await
}

/// The status of a read of `rest`, a path under the annex's door, by `way`.
pub(super) async fn ask(r: &Rig, way: Way, session: &str, rest: &str) -> u16 {
    let mut stream = r.way(way).await;
    let head = format!(
        "GET /annex/obeya/{rest} HTTP/1.1\r\nhost: {LANDING}\r\n\
         x-industry-annex: obeya\r\nx-industry-annex-key: {OBEYA_KEY}\r\n\
         x-industry-session: {session}\r\nconnection: close\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).await.unwrap();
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
    let each = WAYS.into_iter().flat_map(|w| PRESSES.map(|p| (w, p)));
    for (way, rest) in each {
        for want in [401, 403, 200] {
            let r = rig_of(true, true).await;
            r.tracker.track("jules");
            let session = r.session().await;
            let body = good(&r, &session, rest).await;
            let before = all(&r);
            let ends = || match want {
                401 => {
                    r.auth.sign_out(Some(&r.cookie), now());
                }
                403 => {
                    r.tracker.person.hide(true);
                    r.app.rights_run_out();
                }
                _ => {}
            };
            let got = late(&r, way, &session, (rest, &body), ends).await;
            let done = all(&r) != before;
            if got != want || done != (want == 200) {
                wrong.push(format!("{way:?} {rest}: {got} for {want}, done: {done}"));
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
    let each = WAYS.into_iter().flat_map(|w| [(w, true), (w, false)]);
    for (way, hidden) in each {
        let r = rig().await;
        r.tracker.writer("teammate");
        let session = r.signed_in("teammate", TOKEN).await;
        r.tracker.person.hide(hidden);
        for rest in PRESSES {
            if !hidden && !moves.contains(&rest) {
                continue;
            }
            let mut stream = r.way(way).await;
            let head = format!(
                "POST /annex/obeya/f/{FACTORY}/{rest} HTTP/1.1\r\nhost: {LANDING}\r\n\
                 x-industry-annex: obeya\r\nx-industry-annex-key: {OBEYA_KEY}\r\n\
                 x-industry-session: {session}\r\ncontent-length: 20\r\n\r\n"
            );
            stream.write_all(head.as_bytes()).await.unwrap();
            let mut got = [0; 12];
            let read = stream.read_exact(&mut got);
            let read = tokio::time::timeout(Duration::from_secs(5), read).await;
            assert!(
                read.is_ok(),
                "{way:?} {rest}: nothing came, hidden: {hidden}"
            );
            assert_eq!(&got, b"HTTP/1.1 403", "{way:?} {rest}, hidden: {hidden}");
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
    let each = WAYS.into_iter().flat_map(|w| PRESSES.map(|rest| (w, rest)));
    for (way, rest) in each.filter(|(_, rest)| *rest != "report") {
        let mut stream = r.way(way).await;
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
            (way, rest, end.is_ok(), got)
        }));
    }
    let mut wrong = Vec::new();
    for w in waiting {
        let (way, rest, ended, got) = w.await.unwrap();
        if !ended || !got.starts_with("HTTP/1.1 400 ") || !got.contains("whole in time") {
            let line = got.lines().next().unwrap_or("nothing");
            wrong.push(format!("{way:?} {rest}: {line}, ended: {ended}"));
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
    for way in WAYS {
        let r = rig().await;
        let session = r.session().await;
        let rest = "queue";
        let body = good(&r, &session, rest).await;
        let got = late(&r, way, &session, (rest, &body), || ()).await;
        assert_eq!(got, 200, "{way:?}");
        assert_eq!(r.heard().len(), 1, "{way:?}");
    }
}
