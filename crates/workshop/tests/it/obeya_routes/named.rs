//! The person a press may name: a page writes in [`LOGIN_HEADER`] whom it was
//! drawn for. The Interface's program refuses a press for another person than the
//! one signed in now. Here the name is nobody's: who presses is known by the
//! handle, or by an annex's session.

use super::*;
use settings::view::annex::LOGIN_HEADER;

const ACCOUNT_HEADER: &str = "x-industry-account";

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
