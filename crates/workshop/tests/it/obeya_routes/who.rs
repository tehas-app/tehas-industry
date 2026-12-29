//! Whose session it is: `GET /annex/obeya/who` names the account of the
//! sign-in that asks, and what the code host said of one account opens
//! nothing for another one of the same login.

use super::frames::this_moment;
use super::*;

const LOGIN: &str = "jules";
const NOT_A_READER: &str = "Your account cannot read this factory's repository.";
/// The ways to ask it: plain, for a factory, and for a ticket of it.
const ASKS: [&str; 3] = ["", "?factory=acme-web", "?factory=acme-web&number=431"];

impl Rig {
    /// A new session of [`LOGIN`], whose account at the code host is `account`.
    async fn of_account(&self, account: &str) -> String {
        let token = format!("gho_of{account}");
        let p = Person::signed_in(LOGIN.into(), account.into(), token, i64::MAX);
        self.tracker.sign_in(&p);
        self.report.register(&p);
        self.framed(&self.doors.handle(p)).await
    }

    /// `GET /annex/obeya/<rest>` with Obeya's key and `session`.
    async fn asks(&self, session: &str, rest: &str) -> hyper::Response<Incoming> {
        let path = format!("/annex/obeya/{rest}");
        self.request("GET", &path, &as_obeya(session), None).await
    }

    async fn who(&self, session: &str, asked: &str) -> Value {
        let (status, who) = whole(self.asks(session, &format!("who{asked}")).await).await;
        assert_eq!(status, 200, "{asked}: {who}");
        who
    }
}

async fn whole(answer: hyper::Response<Incoming>) -> (u16, Value) {
    let status = answer.status().as_u16();
    let body = answer.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&body);
    (status, body.expect("the answer is JSON"))
}

/// Every read of a factory at Obeya's door, under `/annex/obeya/`, as the
/// public list's own generator reads the routes from the web server's code.
fn reads() -> Vec<String> {
    let list = xtask::surface::generate(&xtask::root()).expect("the surface reads");
    let read = |line: &String| {
        let rest = line.strip_prefix("route GET /annex/obeya/f/<factory>/")?;
        // The ticket with a run is the one that has a console.
        let n = if rest.ends_with("/session") {
            "406"
        } else {
            "431"
        };
        let rest = rest.replace("<n>", n).replace("<id>", "opened");
        assert!(!rest.contains('<'), "{line}: a part this test fills");
        let asked = if rest == "activity" { "?issue=431" } else { "" };
        Some(format!("f/{FACTORY}/{rest}{asked}"))
    };
    let reads: Vec<String> = list.names.iter().filter_map(read).collect();
    assert!(!reads.is_empty(), "the list names no read of a factory");
    reads
}

/// Two accounts of one login each read their own: the first alone, then the
/// second, then the first again while both sessions are open.
#[tokio::test]
async fn who_names_the_account_of_the_session_that_asks() {
    let r = rig().await;
    let mut open = Vec::new();
    for account in ["1001", "1002"] {
        open.push((r.of_account(account).await, account));
        for (session, account) in open.iter().rev() {
            for asked in ASKS {
                let who = r.who(session, asked).await;
                let said = (&who["login"], &who["account"]);
                assert_eq!(said, (&json!(LOGIN), &json!(account)), "{asked}");
            }
        }
    }
}

/// One account may read the private factory and is answered at every read of
/// it. Another one of the same login, which the code host does not show the
/// repository, is refused at each, and no answer says anything of the factory.
#[tokio::test]
async fn a_right_to_read_is_of_one_account_and_not_of_its_login() {
    let r = rig().await;
    flow_rig(&r);
    r.app.board().set_activity(Vec::new(), now());
    let first = r.of_account("1001").await;
    let factory = ASKS[1];
    let may = r.who(&first, factory).await;
    assert_eq!(
        (&may["can_read"], &may["can_file"]),
        (&json!(true), &json!(true))
    );
    r.tracker.person.hide(true);
    let mut wrong = Vec::new();
    for (asked, more) in [
        (factory, json!({})),
        (
            ASKS[2],
            json!({"number": 431, "may_withdraw": false, "may_change": false}),
        ),
    ] {
        let mut want = json!({
            "account": "1002", "code_host": may["code_host"], "login": LOGIN,
            "can_read": false, "can_file": false, "visibility": "private",
            "allowed": may["allowed"],
        });
        let more = more.as_object().unwrap().clone();
        want.as_object_mut().unwrap().extend(more);
        // A sign-in of its own each: nothing was said of it before.
        let who = r.who(&r.of_account("1002").await, asked).await;
        if who != want {
            wrong.push(format!("who{asked}: {who}"));
        }
    }
    for read in reads() {
        // The first one still has its yes, so it is the read that answers.
        // The status alone: a stream does not end.
        let answered = r.asks(&first, &read).await.status();
        assert_eq!(answered, 200, "{read}: the first account");
        let refused = r.asks(&r.of_account("1002").await, &read).await;
        if refused.status() != 403 {
            wrong.push(format!("{read}: {}", refused.status()));
            continue;
        }
        let (_, said) = whole(refused).await;
        let want = json!({
            "status": 403, "title": NOT_A_READER,
            "type": "urn:tehas:industry:not-a-reader",
        });
        if said != want {
            wrong.push(format!("{read}: {said}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "the second account:\n{}",
        wrong.join("\n")
    );
}

/// Obeya drops a call while the code host is slow. The question goes on: the
/// next call of the person waits for the same answer, and no second one is
/// asked.
#[tokio::test]
async fn a_question_outlasts_the_read_that_began_it() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let queue = format!("f/{FACTORY}/queue");
    let who = format!("who{}", ASKS[1]);
    let mut wrong = Vec::new();
    for call in [&queue, &who] {
        let r = rig().await;
        let session = r.of_account("1001").await;
        let before = r.tracker.person.facts_asked();
        let answer = r.tracker.person.hold();
        let ask = format!(
            "GET /annex/obeya/{call} HTTP/1.1\r\nhost: {LANDING}\r\n\
             x-industry-annex: obeya\r\nx-industry-annex-key: {OBEYA_KEY}\r\n\
             x-industry-session: {session}\r\n\r\n"
        );
        for _ in 0..3 {
            let mut read = r.doors.port_line().await;
            read.write_all(ask.as_bytes()).await.unwrap();
            while r.tracker.person.facts_asked() == before {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            // Time for a question of its own, were there one.
            tokio::time::sleep(Duration::from_millis(50)).await;
            read.shutdown().await.unwrap();
            // The server has let go of the call once it closes its own end.
            let mut said = Vec::new();
            let _ = read.read_to_end(&mut said).await;
            assert!(said.is_empty(), "{call}: answered too early");
        }
        let release = async { drop(answer) };
        let (next, ()) = tokio::join!(r.asks(&session, call), release);
        assert_eq!(next.status(), 200, "{call}");
        let asked = r.tracker.person.facts_asked() - before;
        if asked != 1 {
            wrong.push(format!("{call}: {asked} questions"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What `who` says of a factory where the code host gives no word on the person,
/// to each of two calls that wait for it.
#[tokio::test]
async fn who_says_that_the_code_host_gave_no_word() {
    use tehas_ports::{Outcome, Passing, Sent};
    let late = Outcome::Unavailable {
        why: Passing::Timeout,
        sent: Sent::Maybe,
    };
    for (refused, status, kind, title) in [
        (
            Outcome::Forbidden,
            403,
            "forbidden",
            "GitHub does not let you read the repository",
        ),
        (
            late,
            502,
            "bad-gateway",
            "GitHub was asked to read the repository: GitHub could not be reached",
        ),
        (
            Outcome::SignedOut,
            401,
            "sign-in",
            "GitHub does not accept your sign-in. Sign in again.",
        ),
    ] {
        let r = rig().await;
        let session = r.of_account("1001").await;
        r.tracker.person.facts_fail(Some(refused.clone()));
        let ask = async || whole(r.asks(&session, "who?factory=acme-web").await).await;
        let both = tokio::join!(ask(), ask());
        let kind = format!("urn:tehas:industry:{kind}");
        let want = (
            status,
            json!({"type": kind, "title": title, "status": status}),
        );
        assert_eq!(both, (want.clone(), want), "{refused:?}");
        let plain = r.asks(&session, "who").await.status();
        let over = if status == 401 { 401 } else { 200 };
        assert_eq!(plain, over, "{refused:?}");
    }
}

/// A sign-in ends while its question is under way, and the answer is a yes: it
/// opens nothing, not to that sign-in and not to the next one of the account.
#[tokio::test]
async fn a_late_yes_opens_nothing_for_a_sign_in_that_is_over() {
    for refused in [false, true] {
        let what = format!("refused: {refused}");
        let r = Arc::new(rig().await);
        let own = r.handle(LOGIN, "1", true);
        let session = r.framed(&own).await;
        let queue = format!("f/{FACTORY}/queue");
        let answer = r.tracker.person.hold();
        let before = r.tracker.person.facts_asked();
        let early = tokio::spawn({
            let (r, session, queue) = (Arc::clone(&r), session.clone(), queue.clone());
            async move { r.asks(&session, &queue).await.status() }
        });
        while r.tracker.person.facts_asked() == before {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if refused {
            // As another question of the same sign-in is refused meanwhile.
            let people = r.app.people();
            let person = people.person(&own, this_moment()).unwrap().looked_up();
            people.end_refused(&person, this_moment());
        } else {
            assert_eq!(r.doors.sign_out(&own).await.status, 204);
        }
        drop(answer);
        // It was let in while the person was still signed in.
        assert_eq!(early.await.unwrap(), 200, "{what}");
        for rest in [queue.as_str(), "who", "who?factory=acme-web"] {
            let next = r.asks(&session, rest).await.status();
            assert_eq!(next, 401, "{what}, {rest}");
        }
        let asked = r.tracker.person.facts_asked() - before;
        assert_eq!(asked, 1, "{what}");
        r.tracker.person.hide(true);
        let next = r.framed(&r.handle(LOGIN, "1", true)).await;
        let next = r.asks(&next, &queue).await.status();
        assert_eq!(next, 403, "{what}, signed in anew");
    }
}

/// The sign-in is refused while a second call of it waits for the same answer.
/// Both are told to sign in, and the sign-in the person made meanwhile stays.
#[tokio::test]
async fn a_refusal_that_others_wait_for_ends_no_newer_sign_in() {
    use tehas_ports::Outcome;
    for call in ["f/acme-web/queue", "who?factory=acme-web"] {
        let r = Arc::new(rig().await);
        let session = r.of_account("1001").await;
        let before = r.tracker.person.facts_asked();
        let answer = r.tracker.person.hold();
        let ask = || {
            let (r, session) = (Arc::clone(&r), session.clone());
            tokio::spawn(async move { r.asks(&session, call).await.status() })
        };
        let first = ask();
        while r.tracker.person.facts_asked() == before {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let second = ask();
        tokio::time::sleep(Duration::from_millis(50)).await;
        let newer = r.of_account("1001").await;
        r.tracker.person.facts_fail(Some(Outcome::SignedOut));
        drop(answer);
        let both = (first.await.unwrap(), second.await.unwrap());
        assert_eq!((both.0.as_u16(), both.1.as_u16()), (401, 401), "{call}");
        r.tracker.person.facts_fail(None);
        assert_eq!(r.asks(&session, "who").await.status(), 401);
        let next = r.asks(&newer, call).await.status();
        assert_eq!(next, 200, "{call}: the newer sign-in");
    }
}

/// A factory whose repository the workshop does not know is not on for Obeya,
/// in the sentence of one that is not served, and nothing is asked about it.
#[tokio::test]
async fn a_factory_without_a_repository_is_not_on() {
    let r = rig().await;
    let session = r.of_account("1001").await;
    r.app.set_known(Known {
        factories: [FACTORY.to_owned()].into(),
        repos: BTreeMap::new(),
        endpoints: Vec::new(),
    });
    let before = r.tracker.person.facts_asked();
    let mut said = Vec::new();
    for f in [FACTORY, "no-such"] {
        let asked = format!("f/{f}/queue");
        said.push(whole(r.asks(&session, &asked).await).await);
    }
    assert_eq!(said[0].0, 404);
    assert_eq!(said[0], said[1]);
    assert_eq!(r.tracker.person.facts_asked(), before);
}
