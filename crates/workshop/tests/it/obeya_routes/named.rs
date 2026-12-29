//! The person a press may name: a page writes in [`LOGIN_HEADER`] whom it was
//! drawn for. The Interface's program refuses a press for another person than the
//! one signed in now. Here the name is nobody's: who presses is known by the
//! handle, or by an annex's session. Two tests ask the old web server still.

use super::*;
use settings::view::annex::LOGIN_HEADER;

const CHAT: &str = "chat.example.org";
const ACCOUNT_HEADER: &str = "x-industry-account";

impl Rig {
    /// What the old web server answers jules's browser that asks `host` from a
    /// window of that site, with the headers of `named` too.
    async fn browser_asks(
        &self,
        (method, host, path): Ask<'_>,
        body: &Value,
        named: &[(&str, &str)],
    ) -> (u16, Value) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let origin = format!("http://{host}");
        let mut with = vec![
            ("origin", origin.as_str()),
            ("cookie", self.cookie.as_str()),
            ("x-viewer", "window-1"),
        ];
        with.extend(named);
        let body = Full::new(Bytes::from(body.to_string()));
        let got = crate::doors::send(stream, (method, host, path), &with, body).await;
        let status = got.status().as_u16();
        let bytes = got.into_body().collect().await.unwrap().to_bytes();
        let said = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, said)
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

/// An empty number of an account says no more than none does: beside another
/// login, a press and a read are refused all the same.
#[tokio::test]
async fn another_login_is_refused_where_the_account_is_empty() {
    let r = rig().await;
    let presses = presses().into_iter().map(|p| ("POST", p.0, p.1, p.2));
    let reads = [(LANDING, "/usage.json"), (CHAT, "/api/factories")];
    let reads = reads.map(|(host, path)| ("GET", host, path.to_owned(), Value::Null));
    for (method, host, path, body) in presses.chain(reads) {
        let ask = (method, host, path.as_str());
        for named in [
            &[(LOGIN_HEADER, "teammate")][..],
            &[(LOGIN_HEADER, "teammate"), (ACCOUNT_HEADER, "")],
        ] {
            let (status, said) = r.browser_asks(ask, &body, named).await;
            let title = said["title"].as_str().unwrap_or_default();
            assert_eq!(status, 409, "{ask:?} {named:?}: {said}");
            assert!(title.contains("signed in as jules now"), "{title}");
        }
    }
    assert!(r.tracker.world.wrote().is_empty());
    assert!(r.heard().is_empty());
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
            let (host, path, body) = &press;
            let ask = ("POST", *host, path.as_str());
            let named = name.map(|name| (LOGIN_HEADER, name));
            let (status, body) = r.browser_asks(ask, body, named.as_slice()).await;
            let title = body["title"].as_str().unwrap_or_default().to_owned();
            assert!(!title.contains("signed in as"), "{press:?}: {title}");
            said.push((status, title));
        }
        assert!(said.iter().all(|s| *s == said[0]), "{press:?}: {said:?}");
    }
}

/// An annex's call has its person in the annex's session: the headers are not
/// compared there, whoever's cookie rides along, and the annex's sign-in is
/// taken as without them.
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
                (LOGIN_HEADER, "teammate"),
                (ACCOUNT_HEADER, "8"),
            ]);
        }
        let asked = challenge(VERIFIER);
        let code = r.doors.frame(&r.mine, OBEYA, &asked).await;
        let taken = json!({"code": code, "verifier": VERIFIER});
        let (status, body) = r
            .send("POST", "/annex/obeya/take", &riding, Some(taken))
            .await;
        assert_eq!(status, 200, "{body}");

        riding.push(("x-industry-session", &session));
        let path = format!("/annex/obeya/f/{FACTORY}/ticket/432/act");
        let hold = json!({"kind": "hold", "reason": "Wait for the key."});
        let (status, body) = r.send("POST", &path, &riding, Some(hold)).await;
        assert_eq!(status, 200, "{body}");
        assert_eq!(r.store.presses(FACTORY, 432).unwrap()[0].login, "jules");
        said.push(body["chat"][0]["text"].clone());
    }
    assert!(said[0].is_string(), "{said:?}");
    assert_eq!(said[0], said[1]);
}

/// Who somebody is comes from the handle alone: a press that names its person
/// in other letters, or another person, is kept and shown as of the sign-in's
/// own.
#[tokio::test]
async fn a_press_is_kept_as_the_session_s_person() {
    let path = format!("/api/{FACTORY}/ticket/432/act");
    let log = json!({"kind": "log", "text": "Noted."}).to_string();
    for (name, account) in [("JuLes", ""), ("teammate", "8")] {
        let r = rig().await;
        let named = [(LOGIN_HEADER, name), (ACCOUNT_HEADER, account)];
        let ask = ("POST", LANDING, path.as_str());
        let got = r.doors.ask(ask, Some(&r.mine), &named, &log).await;
        assert_eq!(got.status, 200, "{name}: {got:?}");
        let body = got.json().to_string();
        assert!(!body.contains(name), "{body}");
        let presses = r.store.presses(FACTORY, 432).unwrap();
        assert_eq!(presses.len(), 1);
        assert_eq!(presses[0].login, "jules");
        assert!(!presses[0].text.contains(name), "{}", presses[0].text);
        let wrote = r.tracker.world.wrote();
        assert!(!wrote.is_empty(), "{name}");
        for write in wrote {
            assert_eq!(write.by.login.as_str(), "jules", "{name}");
        }
    }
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
    let ask = ("POST", LANDING, path.as_str());
    let named = [(LOGIN_HEADER, "jules")];
    let log = json!({"kind": "log", "text": "Noted."}).to_string();
    let got = r.doors.ask(ask, None, &named, &log).await;
    assert_eq!(got.refusal(), (401, "sign-in".to_owned()), "{got:?}");
    r.tracker.person.hide(true);
    let got = r.doors.ask(ask, Some(&r.mine), &named, &log).await;
    assert_eq!(got.refusal(), (403, "not-a-reader".to_owned()), "{got:?}");
    assert!(r.tracker.writes().is_empty());
    assert!(r.store.presses(FACTORY, 432).unwrap().is_empty());
    // It is the same call that is taken where nothing is hidden.
    r.tracker.person.hide(false);
    r.app.rights_run_out();
    let got = r.doors.ask(ask, Some(&r.mine), &named, &log).await;
    assert_eq!(got.status, 200, "{got:?}");
}
