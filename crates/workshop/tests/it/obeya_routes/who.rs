//! Whose session it is: `GET /annex/obeya/who` names the account of the
//! sign-in that asks, and what the code host said of one account opens
//! nothing for another one of the same login.

use super::held::Way;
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
        let id = self.auth.session_for(p, now()).unwrap();
        self.session_of(&format!("industry_session={id}")).await
    }

    /// `GET /annex/obeya/<rest>` by `way` with Obeya's key and `session`.
    async fn asks(&self, way: Way, session: &str, rest: &str) -> hyper::Response<Incoming> {
        let headers = [
            ("x-industry-annex", "obeya"),
            ("x-industry-annex-key", OBEYA_KEY),
            ("x-industry-session", session),
        ];
        let path = format!("/annex/obeya/{rest}");
        self.request_on(self.way(way).await, "GET", &path, &headers, None)
            .await
    }

    async fn who(&self, way: Way, session: &str, asked: &str) -> Value {
        let (status, who) = whole(self.asks(way, session, &format!("who{asked}")).await).await;
        assert_eq!(status, 200, "{way:?} {asked}: {who}");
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

/// Two accounts of one login each read their own, by the people's address and
/// by the annexes' port: the first alone, then the second, then the first again
/// while both sessions are open.
#[tokio::test]
async fn who_names_the_account_of_the_session_that_asks() {
    for way in [Way::People, Way::Port] {
        let r = rig().await;
        let mut open = Vec::new();
        for account in ["1001", "1002"] {
            open.push((r.of_account(account).await, account));
            for (session, account) in open.iter().rev() {
                for asked in ASKS {
                    let who = r.who(way, session, asked).await;
                    let said = (&who["login"], &who["account"]);
                    assert_eq!(said, (&json!(LOGIN), &json!(account)), "{way:?} {asked}");
                }
            }
        }
    }
}

/// One account may read the private factory and is answered at every read of
/// it. Another one of the same login, which the code host does not show the
/// repository, is refused at each, and no answer says anything of the factory.
#[tokio::test]
async fn a_right_to_read_is_of_one_account_and_not_of_its_login() {
    for way in [Way::People, Way::Port] {
        let r = rig().await;
        flow_rig(&r);
        r.app.board().set_activity(Vec::new(), now());
        let first = r.of_account("1001").await;
        let factory = ASKS[1];
        let may = r.who(way, &first, factory).await;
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
            let who = r.who(way, &r.of_account("1002").await, asked).await;
            if who != want {
                wrong.push(format!("who{asked}: {who}"));
            }
        }
        for read in reads() {
            // The first one still has its yes, so it is the read that answers.
            // The status alone: a stream does not end.
            let answered = r.asks(way, &first, &read).await.status();
            assert_eq!(answered, 200, "{way:?} {read}: the first account");
            let refused = r.asks(way, &r.of_account("1002").await, &read).await;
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
            "{way:?}, the second account:\n{}",
            wrong.join("\n")
        );
    }
}
