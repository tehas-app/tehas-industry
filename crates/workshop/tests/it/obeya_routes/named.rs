//! The person a press may name: a page writes in [`LOGIN_HEADER`] whom it was
//! drawn for, and a press for another person than the one signed in now does
//! nothing.

use super::*;
use hyper::Request;
use hyper_util::rt::TokioIo;
use settings::view::annex::LOGIN_HEADER;
use workshop_auth::form;

const CHAT: &str = "chat.example.org";
const ACCOUNT_HEADER: &str = "x-industry-account";

impl Rig {
    /// The whole answer of the old web server on the landing site.
    async fn said(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> (u16, Value) {
        let got = self.old(method, path, headers, body).await;
        let status = got.status().as_u16();
        let bytes = got.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
        (status, body)
    }

    /// A `POST` of jules's browser to `host`, from a window of that site,
    /// naming `name` when given.
    async fn press_naming(
        &self,
        (host, path, body): &(&str, String, Value),
        name: Option<&str>,
    ) -> (u16, Value) {
        let named = name.map(|name| (LOGIN_HEADER, name));
        self.press_with(&self.cookie, (host, path, body), named.as_slice())
            .await
    }

    /// The same with `cookie`, and with the headers of `named`.
    async fn press_with(
        &self,
        cookie: &str,
        (host, path, body): (&str, &str, &Value),
        named: &[(&str, &str)],
    ) -> (u16, Value) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::post(path)
            .header("host", host)
            .header("origin", format!("http://{host}"))
            .header("cookie", cookie)
            .header("x-viewer", "window-1");
        for (name, value) in named {
            req = req.header(*name, *value);
        }
        let req = req.body(Full::new(Bytes::from(body.to_string()))).unwrap();
        let resp = tx.send_request(req).await.unwrap();
        let status = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
}

/// Every press there is, on each site that has it.
pub(super) fn presses() -> Vec<(&'static str, String, Value)> {
    let api = format!("/api/{FACTORY}");
    let act = format!("{api}/ticket/432/act");
    let log = json!({"kind": "log", "text": "Noted."});
    let pin = json!({"kind": "pin", "pin": {"issue": 432}, "at": 0});
    vec![
        (LANDING, act.clone(), log.clone()),
        (LANDING, act.clone(), json!({"kind": "top"})),
        (LANDING, act.clone(), json!({"kind": "start"})),
        (CHAT, act, log),
        (CHAT, format!("{api}/say"), json!({"text": "hello"})),
        (CHAT, format!("{api}/waits"), json!({"issue": 431})),
        (CHAT, format!("{api}/queue"), pin),
        (CHAT, format!("{api}/control"), json!({})),
        (
            LANDING,
            format!("/factory/{FACTORY}/milestones"),
            json!({"kind": "assign", "issue": 432, "milestone": 2}),
        ),
    ]
}

/// The rule stands at the door, so a route that is not listed above has it
/// too: here two that do not exist.
#[tokio::test]
async fn a_press_for_another_person_does_nothing() {
    let r = rig().await;
    let order = r.store.order(FACTORY).unwrap().priority;
    let last = r.store.last_seq(FACTORY).unwrap();
    let mut all = presses();
    for host in [LANDING, CHAT] {
        all.push((host, format!("/api/{FACTORY}/of-tomorrow"), json!({})));
    }
    for press in &all {
        for name in ["teammate", "", "jules2"] {
            let (status, body) = r.press_naming(press, Some(name)).await;
            assert_eq!(status, 409, "{press:?} as {name:?}: {body}");
            let title = body["title"].as_str().unwrap();
            assert!(title.contains("signed in as jules now"), "{title}");
            assert!(title.contains("nothing was posted"), "{title}");
        }
    }
    assert!(r.tracker.world.wrote().is_empty());
    assert_eq!(r.store.order(FACTORY).unwrap().priority, order);
    assert_eq!(r.store.last_seq(FACTORY).unwrap(), last);
    assert!(r.heard().is_empty());
}

/// The number of the account decides beside the login, where the press names
/// one: also where the sign-in has none.
#[tokio::test]
async fn a_press_for_another_account_of_the_login_does_nothing() {
    let r = rig().await;
    let of = |account: &str| {
        let p = Person::signed_in(
            "jules".into(),
            account.into(),
            r.jules.token().into(),
            i64::MAX,
        );
        r.tracker.sign_in(&p);
        let id = r.auth.session_for(p, now()).unwrap();
        format!("industry_session={id}")
    };
    let (known, unknown) = (of("7"), of(""));
    let other = "You are signed in to another account now, so nothing was posted. \
                 Load the page again to go on.";
    let title = |body: &Value| body["title"].as_str().unwrap_or_default().to_owned();
    let mut all = presses();
    all.push((LANDING, format!("/api/{FACTORY}/of-tomorrow"), json!({})));
    for (host, path, body) in &all {
        let press = (*host, path.as_str(), body);
        for named in [
            &[(LOGIN_HEADER, "jules"), (ACCOUNT_HEADER, "8")][..],
            &[(ACCOUNT_HEADER, "8")],
        ] {
            let (status, said) = r.press_with(&known, press, named).await;
            assert_eq!((status, title(&said).as_str()), (409, other), "{press:?}");
        }
        // Another login has its own sentence, whatever the number is.
        let named = [(LOGIN_HEADER, "teammate"), (ACCOUNT_HEADER, "8")];
        let (status, said) = r.press_with(&known, press, &named).await;
        assert_eq!(status, 409, "{press:?}");
        assert!(title(&said).contains("signed in as jules now"), "{said}");
        // A sign-in with no number of its own is not known to be of that one.
        let named = [(LOGIN_HEADER, "jules"), (ACCOUNT_HEADER, "7")];
        let (status, said) = r.press_with(&unknown, press, &named).await;
        assert_eq!((status, title(&said).as_str()), (409, other), "{press:?}");
        // Its own number; an empty one and none, as of a page that knows none:
        // the login says who it is.
        for (cookie, account) in [
            (&known, Some("7")),
            (&known, Some("")),
            (&known, None),
            (&unknown, Some("")),
            (&unknown, None),
        ] {
            let mut named = vec![(LOGIN_HEADER, "jules")];
            named.extend(account.map(|number| (ACCOUNT_HEADER, number)));
            let (status, said) = r.press_with(cookie, press, &named).await;
            assert_ne!(status, 401, "{press:?}: {said}");
            assert!(!title(&said).contains("signed in"), "{press:?}: {said}");
            named[0].1 = "teammate";
            let (status, _) = r.press_with(cookie, press, &named).await;
            assert_eq!(status, 409, "{press:?} {account:?}");
        }
    }
}

/// So it is with what a page reads and with its live stream.
#[tokio::test]
async fn a_read_or_a_stream_for_another_account_is_not_answered() {
    let r = rig().await;
    let of = |account: &str| {
        let p = Person::signed_in(
            "jules".into(),
            account.into(),
            r.jules.token().into(),
            i64::MAX,
        );
        r.tracker.sign_in(&p);
        let id = r.auth.session_for(p, now()).unwrap();
        format!("industry_session={id}")
    };
    let (known, unknown) = (of("7"), of(""));
    let chat = format!("/api/{FACTORY}/events?viewer=w0123456789abcdef01234567");
    for (host, path) in [
        (LANDING, "/favicon.svg"),
        (LANDING, "/usage.json"),
        (LANDING, "/live"),
        (CHAT, "/favicon.svg"),
        (CHAT, "/api/factories"),
        (CHAT, chat.as_str()),
    ] {
        for (cookie, login, account, want) in [
            (&known, "jules", Some("7"), 200),
            (&known, "jules", Some("8"), 409),
            (&known, "jules", Some(""), 200),
            (&known, "jules", None, 200),
            (&unknown, "jules", Some("7"), 409),
            (&unknown, "jules", Some(""), 200),
            (&unknown, "jules", None, 200),
            (&unknown, "teammate", None, 409),
        ] {
            let stream = TcpStream::connect(r.addr).await.unwrap();
            let mut with = vec![("cookie", cookie.as_str()), (LOGIN_HEADER, login)];
            with.extend(account.map(|number| (ACCOUNT_HEADER, number)));
            let nothing = Full::new(Bytes::new());
            let got = crate::doors::send(stream, ("GET", host, path), &with, nothing);
            let got = got.await;
            let what = format!("{host}{path} {login} {account:?}");
            assert_eq!(got.status().as_u16(), want, "{what}");
            if want != 409 {
                continue;
            }
            // A read hears nothing of a post.
            let said = got.into_body().collect().await.unwrap().to_bytes();
            let said: Value = serde_json::from_slice(&said).unwrap();
            let title = match login {
                "jules" => {
                    "You are signed in to another account now, and this page was drawn \
                     for a different one. Load the page again to go on."
                }
                _ => {
                    "You are signed in as jules now, and this page was drawn for somebody \
                     else. Load the page again to go on as jules."
                }
            };
            assert_eq!(said["title"], title, "{what}");
        }
    }
}

/// Who is named in other letters is the same person, and a press that names
/// nobody is taken as before: the two answer alike, and neither is stopped
/// for its person.
#[tokio::test]
async fn a_press_for_its_own_person_or_for_nobody_goes_on() {
    for press in presses() {
        let mut said = Vec::new();
        for name in [None, Some("jules"), Some("JuLes")] {
            let r = rig().await;
            let (status, body) = r.press_naming(&press, name).await;
            let title = body["title"].as_str().unwrap_or_default().to_owned();
            assert!(!title.contains("signed in as"), "{press:?}: {title}");
            said.push((status, title));
        }
        assert!(said.iter().all(|s| *s == said[0]), "{press:?}: {said:?}");
    }
}

/// An annex's call has its person in the annex's session: the header is not
/// compared there, whoever's cookie rides along, and the annex's sign-in is
/// taken as without it.
#[tokio::test]
async fn an_annexs_call_is_not_compared() {
    let mut said = Vec::new();
    for named in [false, true] {
        let r = rig().await;
        let session = r.session().await;
        let other = person("teammate", "tok-teammate");
        let other = r.auth.session_for(other, now()).unwrap();
        let other = format!("industry_session={other}");
        let mut riding = vec![
            ("x-industry-annex", "obeya"),
            ("x-industry-annex-key", OBEYA_KEY),
        ];
        if named {
            riding.extend([
                ("cookie", other.as_str()),
                (LOGIN_HEADER, "jules"),
                (ACCOUNT_HEADER, "8"),
            ]);
        }
        let frame = format!(
            "/auth/frame?origin={}&challenge={}",
            form(OBEYA),
            challenge(VERIFIER)
        );
        let (_, page) = r.said("GET", &frame, &[("cookie", &r.cookie)], None).await;
        let page = page.as_str().unwrap().to_owned();
        let at = page.find("{code:\"").expect("a code in the page") + "{code:\"".len();
        let taken = json!({"code": &page[at..at + 64], "verifier": VERIFIER});
        let (status, body) = r
            .said("POST", "/annex/obeya/take", &riding, Some(taken))
            .await;
        assert_eq!(status, 200, "{body}");

        riding.push(("x-industry-session", &session));
        let path = format!("/annex/obeya/f/{FACTORY}/ticket/432/act");
        let hold = json!({"kind": "hold", "reason": "Wait for the key."});
        let (status, body) = r.said("POST", &path, &riding, Some(hold)).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(r.store.presses(FACTORY, 432).unwrap()[0].login, "jules");
        said.push(body["chat"][0]["text"].clone());
    }
    assert_eq!(said[0], said[1]);
}

/// Who somebody is comes from the session alone: a press that names its
/// person in other letters is kept and shown in the session's own.
#[tokio::test]
async fn a_press_is_kept_as_the_session_s_person() {
    let r = rig().await;
    let act = format!("/api/{FACTORY}/ticket/432/act");
    let log = json!({"kind": "log", "text": "Noted."});
    let (status, body) = r.press_naming(&(LANDING, act, log), Some("JuLes")).await;
    assert_eq!(status, 200, "{body}");
    assert!(!body.to_string().contains("JuLes"), "{body}");
    let presses = r.store.presses(FACTORY, 432).unwrap();
    assert_eq!(presses.len(), 1);
    assert_eq!(presses[0].login, "jules");
    assert!(!presses[0].text.contains("JuLes"), "{}", presses[0].text);
}

/// The Rust files under `dir`, put into `out`.
pub(super) fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// The headers are read in one place, the check that refuses, and no program
/// here writes them: so they are in no log line and no record, and go on to no
/// annex, code host or gateway. xtask is left out: it lists the names of
/// these headers and serves nobody.
#[test]
fn the_named_person_is_read_in_one_place() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for krate in std::fs::read_dir(&crates).unwrap() {
        let krate = krate.unwrap().path();
        let src = krate.join("src");
        if krate.ends_with("xtask") || !src.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        sources(&src, &mut files);
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let program = text.split("\n#[cfg(test)]").next().unwrap();
            for line in program.lines().map(str::trim) {
                let names = [
                    "LOGIN_HEADER",
                    LOGIN_HEADER,
                    "ACCOUNT_HEADER",
                    ACCOUNT_HEADER,
                ];
                if !line.starts_with("//") && names.iter().any(|n| line.contains(n)) {
                    let name = file.strip_prefix(&crates).unwrap().display().to_string();
                    found.push(format!("{name}: {line}"));
                }
            }
        }
    }
    found.sort();
    let want = [
        format!("settings/src/view/annex.rs: pub const LOGIN_HEADER: &str = \"{LOGIN_HEADER}\";"),
        format!("workshop/src/web.rs: const ACCOUNT_HEADER: &str = \"{ACCOUNT_HEADER}\";"),
        "workshop/src/web.rs: let account = req.headers().get(ACCOUNT_HEADER);".to_owned(),
        "workshop/src/web.rs: let named = req.headers().get(settings::view::annex::LOGIN_HEADER);"
            .to_owned(),
    ];
    assert_eq!(found, want);
}

/// The header opens nothing: it is no sign-in, and a person it names
/// rightly has every other check to pass still.
#[tokio::test]
async fn the_named_person_is_no_sign_in() {
    let r = rig().await;
    let path = format!("/api/{FACTORY}/ticket/432/act");
    let origin = format!("http://{LANDING}");
    let named = (LOGIN_HEADER, "jules");
    let log = json!({"kind": "log", "text": "Noted."});
    for (headers, want) in [
        (vec![("origin", origin.as_str()), named], 401),
        (vec![("cookie", r.cookie.as_str()), named], 403),
    ] {
        let (status, body) = r.said("POST", &path, &headers, Some(log.clone())).await;
        assert_eq!(status, want, "{body}");
    }
    r.tracker.person.hide(true);
    let press = (LANDING, path, log);
    let (status, body) = r.press_naming(&press, Some("jules")).await;
    assert_eq!(status, 403, "{body}");
    assert!(r.tracker.writes().is_empty());
}
