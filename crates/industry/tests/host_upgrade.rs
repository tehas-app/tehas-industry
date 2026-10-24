//! `industry upgrade`: manual, signed, refused before any change when it
//! cannot hold, and rolled back when the check fails.

mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use common::Host;
use industry::host::answers::{Answers, save};
use industry::host::layout::Layout;
use industry::host::upgrade::{newer, run};

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

fn host() -> (PathBuf, Layout, Host) {
    static N: AtomicU32 = AtomicU32::new(0);
    let r = std::env::temp_dir().join(format!(
        "industry-upgrade-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&r);
    let l = Layout::under(&r);
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &l.settings(),
    );
    save(
        &l,
        &Answers {
            settings_url: "git@github.com:acme/settings.git".into(),
            settings_dir: None,
            names: None,
        },
    )
    .unwrap();
    let h = Host::default();
    h.answer("uname -m", 0, "x86_64\n");
    h.answer("systemd-creds decrypt", 0, "GH_TOKEN=ghp_upgrade_secret\n");
    (r, l, h)
}

fn signed(_: &Path, _: &str, _: &str) -> Result<(), String> {
    Ok(())
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

#[test]
fn versions_compare_as_numbers() {
    assert!(newer("0.1.0", "v0.2.0").unwrap());
    assert!(newer("0.9.0", "v0.10.0").unwrap());
    assert!(!newer("0.2.0", "v0.1.0").unwrap());
    assert!(!newer("0.2.0", "v0.2.0").unwrap());
    assert!(newer("0.2.0", "latest").is_err());
}

#[test]
fn downgrade_needs_force() {
    let (r, l, h) = host();
    let e = run(&h, &l, Some("v0.0.1"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("--force"), "{e}");
    assert!(!h.ran("gh release download"));
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn the_newest_release_is_asked_for_when_none_is_given() {
    let (r, l, h) = host();
    h.answer("gh release view", 0, "v0.0.1\n");
    let e = run(&h, &l, None, false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("v0.0.1"), "{e}");
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn settings_the_new_release_refuses_stop_before_any_change() {
    let (r, l, h) = host();
    h.answer_containing("/new/industry settings check", 78, "");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("settings"), "{e}");
    assert!(
        !h.calls.borrow().iter().any(|c| c.contains(".prev")),
        "{:#?}",
        h.calls.borrow()
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_good_upgrade_keeps_prev_and_rewrites_the_units() {
    let (r, l, h) = host();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let bin = l.bin().display().to_string();
    assert!(h.ran(&format!("cp -p {bin}/industry {bin}/industry.prev")));
    assert!(h.ran(&format!("{bin}/industry init --units-only")));
    assert!(h.ran("systemctl try-restart industry-gateway.service"));
    assert!(
        !h.ran(&format!("install -m 0755 {bin}/industry.prev")),
        "no rollback"
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn failed_check_rolls_back() {
    let (r, l, h) = host();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("industry-loop.service"), "{e}");
    let bin = l.bin().display().to_string();
    let calls = h.calls.borrow();
    let back = calls
        .iter()
        .position(|c| c == &format!("install -m 0755 {bin}/industry.prev {bin}/industry"))
        .expect("the program put back");
    let units = calls
        .iter()
        .rposition(|c| c == &format!("{bin}/industry init --units-only"))
        .unwrap();
    assert!(back < units, "the old program writes its own units back");
    drop(calls);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn token_travels_in_env() {
    let (r, l, h) = host();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(
        h.calls
            .borrow()
            .iter()
            .all(|c| !c.contains("ghp_upgrade_secret"))
    );
    let envs = h.envs.borrow();
    let (_, env) = envs
        .iter()
        .find(|(l, _)| l.starts_with("gh release download"))
        .unwrap();
    assert!(
        env.iter()
            .any(|(k, v)| k == "GH_TOKEN" && v == "ghp_upgrade_secret")
    );
    drop(envs);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_swap_that_fails_halfway_puts_the_first_program_back() {
    let (r, l, h) = host();
    let bin = l.bin().display().to_string();
    h.answer_containing("/new/industry-gateway ", 1, "");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("industry-gateway"), "{e}");
    assert!(
        h.ran(&format!(
            "install -m 0755 {bin}/industry.prev {bin}/industry"
        )),
        "{:#?}",
        h.calls.borrow()
    );
    std::fs::remove_dir_all(r).unwrap();
}

/// The shared secrets, naming industry's own app.
fn app_secrets() -> String {
    use base64::Engine;
    let key = include_str!("../../github-app/tests/fixtures/test-app-key.pem");
    format!(
        "GH_TOKEN=ghp_upgrade_secret\nINDUSTRY_GITHUB_APP_ID=5452597\n\
         INDUSTRY_GITHUB_APP_INSTALLATION=174742089\nINDUSTRY_GITHUB_APP_KEY={}\n",
        base64::engine::general_purpose::STANDARD.encode(key)
    )
}

#[test]
fn with_its_own_app_industry_downloads_with_the_apps_token() {
    let (r, l, h) = host();
    h.answer("systemd-creds decrypt", 0, &app_secrets());
    h.answer(
        "curl -fsS --max-time 30 -X POST -H @- -H Accept: application/vnd.github+json \
         https://api.github.com/app/installations/174742089/access_tokens",
        0,
        r#"{"token":"ghs_minted"}"#,
    );
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let bearer = h
        .input_of("curl -fsS --max-time 30 -X POST -H @-")
        .expect("a token of industry's installation is asked for");
    assert!(
        bearer
            .strip_prefix("Authorization: Bearer ")
            .is_some_and(|jwt| jwt.trim_end().split('.').count() == 3),
        "the app's JSON Web Token travels as a bearer on stdin"
    );
    let envs = h.envs.borrow();
    let (_, download) = envs
        .iter()
        .find(|(l, _)| l.starts_with("gh release download"))
        .unwrap();
    assert_eq!(
        download.as_slice(),
        [("GH_TOKEN".to_owned(), "ghs_minted".to_owned())],
        "the app's token, not the user token beside it"
    );
    drop(envs);
    assert!(
        h.calls
            .borrow()
            .iter()
            .all(|c| !c.contains("ghs_minted") && !c.contains("ghp_upgrade_secret"))
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn neither_an_app_nor_a_token_stops_the_upgrade() {
    let (r, l, h) = host();
    h.answer("systemd-creds decrypt", 0, "INDUSTRY_MODEL_TOKEN_MAIN=m\n");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("neither INDUSTRY_GITHUB_APP_ID nor GH_TOKEN"),
        "{e}"
    );
    assert!(!h.calls.borrow().iter().any(|c| c.starts_with("gh ")));
    std::fs::remove_dir_all(r).unwrap();
}
