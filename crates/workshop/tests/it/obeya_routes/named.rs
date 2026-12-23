//! The person a press may name: a page writes in [`LOGIN_HEADER`] whom it was
//! drawn for, and a press for another person than the one signed in now does
//! nothing.

use super::*;
use settings::view::annex::LOGIN_HEADER;

const CHAT: &str = "chat.example.org";

impl Rig {
    /// A `POST` of jules's browser to `host`, from a window of that site,
    /// naming `name` when given.
    async fn press_naming(
        &self,
        (host, path, body): &(&str, String, Value),
        name: Option<&str>,
    ) -> (u16, Value) {
        let stream = TcpStream::connect(self.addr).await.unwrap();
        let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .unwrap();
        tokio::spawn(conn);
        let mut req = Request::post(path)
            .header("host", *host)
            .header("origin", format!("http://{host}"))
            .header("cookie", &self.cookie)
            .header("x-viewer", "window-1");
        if let Some(name) = name {
            req = req.header(LOGIN_HEADER, name);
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
        let other = Person::new("teammate".into(), "tok-teammate".into());
        let other = r.auth.session_for(other, now()).unwrap();
        let other = format!("industry_session={other}");
        let mut riding = vec![
            ("x-industry-annex", "obeya"),
            ("x-industry-annex-key", OBEYA_KEY),
        ];
        if named {
            riding.extend([("cookie", other.as_str()), (LOGIN_HEADER, "jules")]);
        }
        let frame = format!(
            "/auth/frame?origin={}&challenge={}",
            form(OBEYA),
            challenge(VERIFIER)
        );
        let (_, page) = r.send("GET", &frame, &[("cookie", &r.cookie)], None).await;
        let page = page.as_str().unwrap().to_owned();
        let at = page.find("{code:\"").expect("a code in the page") + "{code:\"".len();
        let taken = json!({"code": &page[at..at + 64], "verifier": VERIFIER});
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

/// The header is read in one place, the check that refuses, and no program
/// here writes it: so it is in no log line and no record, and goes on to no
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
                if !line.starts_with("//")
                    && (line.contains("LOGIN_HEADER") || line.contains(LOGIN_HEADER))
                {
                    let name = file.strip_prefix(&crates).unwrap().display().to_string();
                    found.push(format!("{name}: {line}"));
                }
            }
        }
    }
    found.sort();
    let want = [
        format!("settings/src/view/annex.rs: pub const LOGIN_HEADER: &str = \"{LOGIN_HEADER}\";"),
        "workshop/src/web.rs: let named = req.headers().get(settings::view::annex::LOGIN_HEADER)?;"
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
        let (status, body) = r.send("POST", &path, &headers, Some(log.clone())).await;
        assert_eq!(status, want, "{body}");
    }
    r.tracker.person.hide(true);
    let press = (LANDING, path, log);
    let (status, body) = r.press_naming(&press, Some("jules")).await;
    assert_eq!(status, 403, "{body}");
    assert!(r.tracker.writes().is_empty());
}
