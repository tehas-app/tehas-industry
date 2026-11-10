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
    h.answer("systemd-creds decrypt", 0, &app_secrets());
    // The industry's app: its installation on the owner of the repository
    // asked about, and a token for it.
    h.answer(
        "curl -fsS --max-time 30 -X GET -H @- -H Accept: application/vnd.github+json \
         https://api.github.com/repos/tehas-app/tehas-industry/installation",
        0,
        r#"{"id":174742089}"#,
    );
    h.answer(
        "curl -fsS --max-time 30 -X POST -H @- -H Accept: application/vnd.github+json \
         https://api.github.com/app/installations/174742089/access_tokens",
        0,
        r#"{"token":"ghs_minted","expires_at":"2030-01-01T00:00:00Z"}"#,
    );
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
    assert!(newer("0.2.0", "v0.2.0-rc1").is_err());
}

#[test]
fn a_release_candidate_comes_before_its_version() {
    assert!(newer("0.21.0", "v0.22.0-rc.1").unwrap());
    assert!(newer("0.22.0-rc.1", "v0.22.0-rc.2").unwrap());
    assert!(newer("0.22.0-rc.9", "v0.22.0-rc.10").unwrap());
    assert!(newer("0.22.0-rc.2", "v0.22.0").unwrap());
    assert!(!newer("0.22.0", "v0.22.0-rc.2").unwrap());
    assert!(!newer("0.22.0-rc.1", "v0.22.0-rc.1").unwrap());
}

#[test]
fn downgrade_needs_force() {
    let (r, l, h) = host();
    let e = run(&h, &l, Some("v0.0.1"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("--force"), "{e}");
    assert!(
        e.contains("roll back only by renaming the container back by hand"),
        "{e}"
    );
    assert!(!h.ran("gh release download"));
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn the_same_release_needs_force_and_no_rollback_note() {
    let (r, l, h) = host();
    let same = format!("v{}", industry::host::release::version());
    let e = run(&h, &l, Some(&same), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("--force"), "{e}");
    assert!(!e.contains("roll back"), "{e}");
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_forced_downgrade_says_how_to_roll_back_the_rename() {
    let (r, l, h) = host();
    let mut said = Vec::new();
    let _ = run(&h, &l, Some("v0.0.1"), true, signed, &mut |s: &str| {
        said.push(s.to_owned());
    });
    assert!(
        said.iter()
            .any(|s| s.contains("renaming the container back by hand")
                && s.contains("From foreman to the workshop")),
        "{said:#?}"
    );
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

/// A host from a release before the disk guard's timer: `init --units-only`
/// writes its unit, and nothing has enabled or started it.
fn without_disk_timer(h: &Host) {
    let on = "systemctl enable --now industry-disk.timer";
    h.until(
        on,
        "systemctl is-enabled --quiet industry-disk.timer",
        1,
        "",
    );
    h.until(on, "systemctl is-active --quiet industry-disk.timer", 3, "");
}

#[test]
fn an_upgrade_enables_a_unit_the_release_adds() {
    let (r, l, h) = host();
    without_disk_timer(&h);
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let bin = l.bin().display().to_string();
    let calls = h.calls.borrow();
    let at = |line: &str| calls.iter().position(|c| c == line).expect(line);
    assert!(
        at(&format!("{bin}/industry init --units-only"))
            < at("systemctl enable --now industry-disk.timer")
    );
    assert!(!calls.contains(&"systemctl try-restart industry-disk.timer".to_owned()));
    assert!(calls.contains(&"systemctl try-restart industry-loop.service".to_owned()));
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("systemctl enable --now industry-loop")),
        "an enabled unit is only restarted"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with(&format!("install -m 0755 {bin}/industry.prev"))),
        "no rollback"
    );
    drop(calls);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_rollback_turns_off_the_unit_the_release_turned_on() {
    let (r, l, h) = host();
    without_disk_timer(&h);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("industry-loop.service"), "{e}");
    let bin = l.bin().display().to_string();
    let calls = h.calls.borrow();
    let at = |line: &str| calls.iter().position(|c| c == line).expect(line);
    let back = at(&format!(
        "install -m 0755 {bin}/industry.prev {bin}/industry"
    ));
    let off = at("systemctl disable --now industry-disk.timer");
    assert!(at("systemctl enable --now industry-disk.timer") < back);
    assert!(back < off, "{calls:#?}");
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.starts_with("systemctl enable --now"))
            .count(),
        1,
        "the rollback turns nothing on"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("systemctl disable --now industry-loop")),
        "a unit that was enabled stays so"
    );
    drop(calls);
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
    assert!(h.calls.borrow().iter().all(|c| !c.contains("ghs_minted")));
    let envs = h.envs.borrow();
    let (_, env) = envs
        .iter()
        .find(|(l, _)| l.starts_with("gh release download"))
        .unwrap();
    assert!(
        env.iter()
            .any(|(k, v)| k == "GH_TOKEN" && v == "ghs_minted")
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
        "INDUSTRY_GITHUB_APP_KEY={}\n",
        base64::engine::general_purpose::STANDARD.encode(key)
    )
}

#[test]
fn upgrade_mints_for_the_release_repo() {
    let (r, l, h) = host();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(
        h.input_of(
            "curl -fsS --max-time 30 -X GET -H @- -H Accept: application/vnd.github+json \
             https://api.github.com/repos/tehas-app/tehas-industry/installation"
        )
        .is_some(),
        "the installation is looked up on the release repository's owner"
    );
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
    assert!(h.calls.borrow().iter().all(|c| !c.contains("ghs_minted")));
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn no_app_key_stops_the_upgrade() {
    let (r, l, h) = host();
    h.answer("systemd-creds decrypt", 0, "INDUSTRY_MODEL_TOKEN_MAIN=m\n");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("INDUSTRY_GITHUB_APP_KEY is not in industry's secrets"),
        "{e}"
    );
    assert!(!h.calls.borrow().iter().any(|c| c.starts_with("gh ")));
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_user_token_stops_the_upgrade_before_any_command() {
    for name in ["GH_TOKEN", "INDUSTRY_MILLWRIGHT_TOKEN"] {
        let (r, l, h) = host();
        h.answer(
            "systemd-creds decrypt",
            0,
            &format!("{}{name}=ghp_x\n", app_secrets()),
        );
        let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
        assert!(e.contains(&format!("{name} is refused")), "{e}");
        assert!(!h.ran("curl") && !h.ran("gh "), "{:#?}", h.calls.borrow());
        std::fs::remove_dir_all(r).unwrap();
    }
}

#[test]
fn an_upgrade_says_once_what_is_no_longer_used() {
    let (r, l, h) = host();
    let old = format!(
        "INDUSTRY_WORKSHOP_APP_KEY=x\nINDUSTRY_GITHUB_APP_ID=1\n{}",
        app_secrets()
    );
    h.answer("systemd-creds decrypt", 0, &old);
    let mut said = Vec::new();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut |s: &str| {
        said.push(s.to_owned());
    })
    .unwrap();
    for name in ["INDUSTRY_WORKSHOP_APP_KEY", "INDUSTRY_GITHUB_APP_ID"] {
        let line = format!("{name} is no longer used: industry acts as the app in [github]");
        assert_eq!(said.iter().filter(|l| **l == line).count(), 1, "{said:#?}");
    }
    std::fs::remove_dir_all(r).unwrap();
}

/// The settings as they are before the settings pull adds `[github]`.
fn without_github(l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let text = text.replace("[github]\napp_id = 123456\n", "");
    assert!(!text.contains("[github]"));
    std::fs::write(&toml, text).unwrap();
}

#[test]
fn without_github_the_old_app_id_secret_stands_in_and_warns_once() {
    let (r, l, h) = host();
    without_github(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    // What the new release's `settings check` does is `settings::load` of
    // the directory: it must accept settings that lack `[github]`, or this
    // upgrade can never run on a host that has none yet.
    let checked = settings::load(&l.settings());
    assert!(checked.is_ok(), "{:?}", checked.err());
    h.answer_containing("/new/industry settings check", 0, "");
    let mut said = Vec::new();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut |s: &str| {
        said.push(s.to_owned());
    })
    .unwrap();
    assert!(
        h.input_of(
            "curl -fsS --max-time 30 -X POST -H @- -H Accept: application/vnd.github+json \
             https://api.github.com/app/installations/174742089/access_tokens"
        )
        .is_some(),
        "a token was minted"
    );
    let line = "INDUSTRY_GITHUB_APP_ID stands in until industry.toml has [github] app_id: add [github] app_id = 123456 in a pull request";
    assert_eq!(said.iter().filter(|l| *l == line).count(), 1, "{said:#?}");
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn without_github_and_without_the_old_id_the_upgrade_is_refused() {
    let (r, l, h) = host();
    without_github(&l);
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("industry github setup"), "{e}");
    assert!(!h.ran("gh "), "{:#?}", h.calls.borrow());
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn the_old_workshop_key_name_still_upgrades() {
    let (r, l, h) = host();
    let key = app_secrets().replace("INDUSTRY_GITHUB_APP_KEY", "INDUSTRY_WORKSHOP_APP_KEY");
    h.answer("systemd-creds decrypt", 0, &key);
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    std::fs::remove_dir_all(r).unwrap();
}

const CHAT: [&str; 4] = [
    "industry-workshop",
    "industry-mcp",
    "industry-millwright",
    "industry-concierge",
];

/// A host where an earlier release put the chat's programs and skills.
fn with_the_chat(l: &Layout) {
    std::fs::create_dir_all(l.bin()).unwrap();
    for p in CHAT {
        std::fs::write(l.bin().join(p), "old").unwrap();
    }
    std::fs::create_dir_all(l.skills().join("millwright")).unwrap();
    std::fs::write(l.skills().join("millwright/SKILL.md"), "old").unwrap();
}

fn paths(l: &Layout) -> (String, String, String) {
    (
        l.bin().display().to_string(),
        l.skills().display().to_string(),
        l.home().join("upgrade/new").display().to_string(),
    )
}

#[test]
fn an_upgrade_puts_the_chats_programs_and_skills_in_place() {
    let (r, l, h) = host();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let (bin, skills, new) = paths(&l);
    for p in [
        "industry",
        "industry-gateway",
        "industry-workshop",
        "industry-mcp",
        "industry-millwright",
        "industry-concierge",
    ] {
        assert!(
            h.ran(&format!("install -m 0755 {new}/{p} {bin}/{p}")),
            "{p}: {:#?}",
            h.calls.borrow()
        );
    }
    let calls = h.calls.borrow();
    let at = |line: &str| {
        calls
            .iter()
            .position(|c| c == line)
            .unwrap_or_else(|| panic!("{line}: {calls:#?}"))
    };
    let cleared = at(&format!("rm -rf {skills}"));
    let copied = at(&format!("cp -a {new}/skills {skills}"));
    assert!(
        cleared < copied,
        "replaced, so a dropped file does not stay"
    );
    assert!(copied < at(&format!("{bin}/industry init --units-only")));
    // Nothing of the chat was there to keep.
    assert!(!calls.iter().any(|c| c.contains("industry-workshop.prev")));
    assert!(!calls.iter().any(|c| c.contains("skills.prev")));
    drop(calls);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn an_upgrade_keeps_the_chats_programs_and_skills_as_prev() {
    let (r, l, h) = host();
    with_the_chat(&l);
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let (bin, skills, _) = paths(&l);
    for p in CHAT {
        assert!(h.ran(&format!("cp -p {bin}/{p} {bin}/{p}.prev")), "{p}");
    }
    let calls = h.calls.borrow();
    let at = |line: &str| calls.iter().position(|c| c == line).unwrap();
    let kept = at(&format!("cp -a {skills} {skills}.prev"));
    assert!(at(&format!("rm -rf {skills}.prev")) < kept);
    assert!(kept < at(&format!("rm -rf {skills}")));
    drop(calls);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_failed_check_puts_the_chats_programs_and_skills_back() {
    let (r, l, h) = host();
    with_the_chat(&l);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (bin, skills, new) = paths(&l);
    let calls = h.calls.borrow();
    let after = calls
        .iter()
        .position(|c| c == &format!("cp -a {new}/skills {skills}"))
        .unwrap();
    let back = &calls[after + 1..];
    for p in CHAT {
        assert!(
            back.contains(&format!("install -m 0755 {bin}/{p}.prev {bin}/{p}")),
            "{p}: {back:#?}"
        );
    }
    let cleared = back
        .iter()
        .position(|c| c == &format!("rm -rf {skills}"))
        .expect("the new skills cleared");
    let restored = back
        .iter()
        .position(|c| c == &format!("cp -a {skills}.prev {skills}"))
        .expect("the old skills back");
    assert!(cleared < restored);
    drop(calls);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_failed_check_takes_away_what_the_host_did_not_have() {
    let (r, l, h) = host();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (bin, skills, new) = paths(&l);
    let calls = h.calls.borrow();
    let after = calls
        .iter()
        .position(|c| c == &format!("cp -a {new}/skills {skills}"))
        .unwrap();
    let back = &calls[after + 1..];
    for p in CHAT {
        assert!(back.contains(&format!("rm -f {bin}/{p}")), "{p}: {back:#?}");
    }
    assert!(back.contains(&format!("rm -rf {skills}")), "{back:#?}");
    assert!(!back.iter().any(|c| c.contains("skills.prev")), "{back:#?}");
    drop(calls);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_release_without_the_skills_puts_the_old_one_back() {
    let (r, l, h) = host();
    with_the_chat(&l);
    let (bin, skills, new) = paths(&l);
    h.answer(&format!("cp -a {new}/skills"), 1, "");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("is back in place"), "{e}");
    for p in [
        "industry",
        "industry-gateway",
        "industry-workshop",
        "industry-mcp",
        "industry-millwright",
        "industry-concierge",
    ] {
        assert!(
            h.ran(&format!("install -m 0755 {bin}/{p}.prev {bin}/{p}")),
            "{p}"
        );
    }
    assert!(h.ran(&format!("cp -a {skills}.prev {skills}")));
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn skills_that_cannot_be_kept_are_left_as_they_are() {
    let (r, l, h) = host();
    with_the_chat(&l);
    let (bin, skills, _) = paths(&l);
    h.answer(&format!("cp -a {skills} {skills}.prev"), 1, "");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("nothing was changed"), "{e}");
    let calls = h.calls.borrow();
    assert!(
        !calls.iter().any(|c| c == &format!("rm -rf {skills}")),
        "the skills in use stay: {calls:#?}"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("install -m 0755") && c.ends_with(&format!("{bin}/industry")))
    );
    drop(calls);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn what_an_earlier_upgrade_left_is_cleared_before_the_unpack() {
    let (r, l, h) = host();
    // An earlier upgrade that stopped after its unpack leaves its release
    // here; a skill file it had must not reach the new skills.
    let (_, _, new) = paths(&l);
    std::fs::create_dir_all(format!("{new}/skills/gone")).unwrap();
    std::fs::write(format!("{new}/skills/gone/SKILL.md"), "stale").unwrap();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let work = l.home().join("upgrade").display().to_string();
    let calls = h.calls.borrow();
    let at = |line: &str| {
        calls
            .iter()
            .position(|c| c.starts_with(line))
            .unwrap_or_else(|| panic!("{line}: {calls:#?}"))
    };
    let cleared = at(&format!("rm -rf {work}"));
    assert!(cleared < at(&format!("install -d -m 0700 {new}")));
    assert!(cleared < at("gh release download"));
    assert!(cleared < at("tar -xzf"));
    drop(calls);
    std::fs::remove_dir_all(r).unwrap();
}

/// The settings with a `[workshop]` for acme-web.
fn with_workshop_settings(l: &Layout) {
    let dir = l.settings();
    let toml = dir.join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    // `[workshop]` needs its pool to have a model server; the example's has none.
    assert!(text.contains("\nservers = []\n"));
    let mut text = text.replace(
        "\nservers = []\n",
        "\nservers = [{ url = \"https://models.example.org/v1\" }]\n",
    );
    text.push_str(
        "\n[workshop]\nlisten = \"127.0.0.1:8490\"\nfactories = [\"acme-web\"]\n\
         app_id = 1\ninstallation = 2\nlogin = \"acme-chat[bot]\"\n\
         model = \"qwen3.8-flash-next\"\npool = \"main\"\n",
    );
    std::fs::write(&toml, text).unwrap();
    let factory = dir.join("factories/acme-web");
    std::fs::write(factory.join("millwright.env"), "").unwrap();
    let env = factory.join("instance.env");
    let mut text = std::fs::read_to_string(&env).unwrap();
    text.push_str("TEHAS_MILLWRIGHT_LOGIN=acme-chat[bot]\n");
    std::fs::write(&env, text).unwrap();
}

/// The containers of `there` are here, and no other of the workshop's names.
fn containers(h: &Host, there: &[&str]) {
    for c in ["millwright", "foreman", "workshop"] {
        let status = if there.contains(&c) { 0 } else { 1 };
        h.answer(&format!("incus info {c}"), status, "");
    }
}

/// The `workshop create` an upgrade runs, as `systemd-run` is called for it.
fn workshop_create_line(h: &Host) -> Option<String> {
    h.calls
        .borrow()
        .iter()
        .find(|c| c.starts_with("systemd-run") && c.contains(" workshop create --repo "))
        .cloned()
}

#[test]
fn an_upgrade_brings_the_workshops_container_up_to_date_after_the_check() {
    let (r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    let mut said = Vec::new();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut |s: &str| {
        said.push(s.to_owned());
    })
    .unwrap();
    let bin = l.bin().display().to_string();
    let line = workshop_create_line(&h).unwrap_or_else(|| panic!("{:#?}", h.calls.borrow()));
    // The new program, as root, with the settings the host uses.
    assert!(line.contains("--uid=root"), "{line}");
    assert!(
        line.contains(&format!("-- {bin}/industry workshop create --repo ")),
        "{line}"
    );
    let calls = h.calls.borrow();
    let at = |line: &str| calls.iter().position(|c| c.starts_with(line)).unwrap();
    assert!(
        at("systemctl is-active") < at("systemd-run"),
        "the host's check passes first: {calls:#?}"
    );
    assert!(at("incus info workshop") < at("systemd-run"));
    drop(calls);
    assert!(said.iter().any(|s| s == "upgraded to v9.0.0"), "{said:#?}");
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn without_a_workshop_in_the_settings_the_upgrade_leaves_incus_alone() {
    let (r, l, h) = host();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    for c in [
        "incus info workshop",
        "incus info foreman",
        "incus info millwright",
    ] {
        assert!(!h.ran(c), "{:#?}", h.calls.borrow());
    }
    assert!(workshop_create_line(&h).is_none());
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_workshop_whose_container_is_not_there_is_not_made_by_an_upgrade() {
    let (r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &[]);
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(
        workshop_create_line(&h).is_none(),
        "{:#?}",
        h.calls.borrow()
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_container_under_the_old_name_is_brought_up_to_date_too() {
    // workshop create renames it; the upgrade only has to find it.
    let (r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["foreman"]);
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(
        workshop_create_line(&h).is_some(),
        "{:#?}",
        h.calls.borrow()
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_container_under_the_chat_era_name_is_refused_before_any_change() {
    let (r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["millwright"]);
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("upgrade to v0.13.1 first"), "{e}");
    assert!(e.contains("From the chat to foreman"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(!h.ran("install -m 0755"), "{:#?}", h.calls.borrow());
    assert!(workshop_create_line(&h).is_none());
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn two_of_the_workshops_containers_are_refused_before_any_change() {
    for there in [
        &["foreman", "workshop"][..],
        &["millwright", "workshop"],
        &["millwright", "foreman"],
        &["millwright", "foreman", "workshop"],
    ] {
        let (r, l, h) = host();
        with_workshop_settings(&l);
        containers(&h, there);
        let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
        assert!(e.contains("a person decides which"), "{there:?}: {e}");
        assert!(
            !h.ran("install -m 0755"),
            "{there:?}: {:#?}",
            h.calls.borrow()
        );
        std::fs::remove_dir_all(r).unwrap();
    }
}

#[test]
fn a_failed_check_leaves_the_workshops_container_alone() {
    let (r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        workshop_create_line(&h).is_none(),
        "{:#?}",
        h.calls.borrow()
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_workshop_that_does_not_take_the_release_says_so_and_keeps_the_host_upgraded() {
    let (r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    h.answer("systemd-run", 1, "");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("upgraded to v9.0.0"), "{e}");
    assert!(e.contains("sudo industry workshop create"), "{e}");
    let bin = l.bin().display().to_string();
    assert!(
        !h.ran(&format!("install -m 0755 {bin}/industry.prev")),
        "the host's upgrade passed its check and stays: {:#?}",
        h.calls.borrow()
    );
    std::fs::remove_dir_all(r).unwrap();
}

/// A release from before the workshop rename, unpacked: it carries the
/// workshop's program as industry-foreman alone.
fn before_the_rename(l: &Layout) {
    let (_, _, new) = paths(l);
    std::fs::create_dir_all(&new).unwrap();
    std::fs::write(format!("{new}/industry-foreman"), "old").unwrap();
}

#[test]
fn a_rollback_from_before_the_rename_puts_its_industry_foreman_in_place() {
    let (r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["foreman"]);
    before_the_rename(&l);
    let mut said = Vec::new();
    run(&h, &l, Some("v0.13.1"), true, signed, &mut |s: &str| {
        said.push(s.to_owned());
    })
    .unwrap();
    let (bin, _, new) = paths(&l);
    assert!(
        h.ran(&format!(
            "install -m 0755 {new}/industry-foreman {bin}/industry-foreman"
        )),
        "{:#?}",
        h.calls.borrow()
    );
    assert!(
        !h.ran(&format!("install -m 0755 {new}/industry-workshop")),
        "{:#?}",
        h.calls.borrow()
    );
    // That release has no workshop create; its own foreman create is the
    // person's to run.
    assert!(workshop_create_line(&h).is_none());
    assert!(
        said.iter()
            .any(|s| s.contains("sudo industry foreman create")),
        "{said:#?}"
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_chat_era_host_can_go_back_to_a_release_from_before_the_rename() {
    let (r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["millwright"]);
    before_the_rename(&l);
    run(&h, &l, Some("v0.13.1"), true, signed, &mut quiet()).unwrap();
    let (bin, _, new) = paths(&l);
    assert!(h.ran(&format!(
        "install -m 0755 {new}/industry-foreman {bin}/industry-foreman"
    )));
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_rollback_from_before_the_rename_is_refused_while_the_workshop_container_is_here() {
    let (r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["workshop"]);
    before_the_rename(&l);
    let e = run(&h, &l, Some("v0.13.1"), true, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("from before the workshop rename"), "{e}");
    assert!(e.contains("renaming the container back by hand"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(!h.ran("cp -p"), "{:#?}", h.calls.borrow());
    assert!(!h.ran("install -m 0755"), "{:#?}", h.calls.borrow());
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_failed_rollback_from_before_the_rename_puts_industry_foreman_back() {
    let (r, l, h) = host();
    with_the_chat(&l);
    std::fs::write(l.bin().join("industry-foreman"), "new").unwrap();
    containers(&h, &[]);
    before_the_rename(&l);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, Some("v0.13.1"), true, signed, &mut quiet()).unwrap_err();
    let bin = l.bin().display().to_string();
    assert!(h.ran(&format!(
        "cp -p {bin}/industry-foreman {bin}/industry-foreman.prev"
    )));
    assert!(h.ran(&format!(
        "install -m 0755 {bin}/industry-foreman.prev {bin}/industry-foreman"
    )));
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_chat_era_secret_is_refused_before_any_change() {
    let (r, l, h) = host();
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_CHAT_APP_KEY=abc\n{}", app_secrets()),
    );
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("INDUSTRY_CHAT_APP_KEY is a chat-era name"),
        "{e}"
    );
    assert!(e.contains("upgrade to v0.13.1 first"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(!h.ran("install -m 0755"), "{:#?}", h.calls.borrow());
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn the_chat_eras_gate_line_is_refused_before_any_change() {
    let (r, l, h) = host();
    let keys = l.home().join(".ssh/authorized_keys");
    std::fs::create_dir_all(keys.parent().unwrap()).unwrap();
    std::fs::write(
        &keys,
        "restrict,command=\"x\" ssh-ed25519 AAAAOld industry-chat-gate\n",
    )
    .unwrap();
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("industry-chat-gate"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(!h.ran("install -m 0755"), "{:#?}", h.calls.borrow());
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn the_chat_eras_names_in_a_running_container_are_refused_before_any_change() {
    let (r, l, h) = host();
    with_workshop_settings(&l);
    containers(&h, &["foreman"]);
    h.answer("incus info foreman", 0, "Status: RUNNING\n");
    h.answer(
        "incus exec foreman -- sh -c ! test -e /var/lib/industry-chat",
        1,
        "",
    );
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("the chat era's names are still in the foreman container"),
        "{e}"
    );
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(!h.ran("install -m 0755"), "{:#?}", h.calls.borrow());
    std::fs::remove_dir_all(r).unwrap();
}

/// The example's settings with `[millwright]` over acme-web, and its unit
/// written as `init --units-only` would.
fn with_millwright(l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml)
        .unwrap()
        .replace(
            "servers = []",
            "servers = [{ url = \"https://models.example.org/v1\", token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\" }]",
        );
    std::fs::write(
        &toml,
        format!(
            "{text}\n[millwright]\nlogin = \"acme-millwright\"\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\ntickets = \"/srv/industry/archive/tickets.db\"\nfactories = [\"acme-web\"]\n"
        ),
    )
    .unwrap();
    let env = l.settings().join("factories/acme-web/instance.env");
    let text = std::fs::read_to_string(&env).unwrap();
    std::fs::write(
        &env,
        format!("{text}TEHAS_MILLWRIGHT_LOGIN=acme-millwright\n"),
    )
    .unwrap();
    let factories = vec!["acme-web".to_owned()];
    industry::host::machine::write_units(l, &l.settings(), Some(&factories)).unwrap();
}

#[test]
fn a_failed_millwright_run_before_the_upgrade_does_not_roll_it_back() {
    let (r, l, h) = host();
    with_millwright(&l);
    h.answer(
        "systemctl show --property=Result --value industry-millwright.service",
        0,
        "exit-code\n",
    );
    let mut said = Vec::new();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut |x: &str| {
        said.push(x.to_owned())
    })
    .unwrap();
    assert!(h.ran("systemctl try-restart industry-millwright.timer"));
    assert!(
        said.iter()
            .any(|x| x.contains("last run failed: exit-code")),
        "{said:#?}"
    );
    let bin = l.bin().display().to_string();
    assert!(
        !h.ran(&format!("install -m 0755 {bin}/industry.prev")),
        "no rollback"
    );
    std::fs::remove_dir_all(r).unwrap();
}

// --- Skills from other repositories ---------------------------------------------

const SKILLS_COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";

/// The settings with one `[[skills]]` at a tag, GitHub answering for it,
/// the release's skills and the repository's as the unpacks leave them.
fn with_skills_repo(l: &Layout, h: &Host) {
    let toml = l.settings().join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[[skills]]\nrepo = \"acme/skills\"\nref = \"v1.0.0\"\npath = \"skills\"\n");
    std::fs::write(&toml, text).unwrap();
    // The app's installation on the skills repository's owner is a different
    // one from the release repository's.
    h.answer(
        "curl -fsS --max-time 30 -X GET -H @- -H Accept: application/vnd.github+json \
         https://api.github.com/repos/acme/skills/installation",
        0,
        r#"{"id":222}"#,
    );
    h.answer(
        "curl -fsS --max-time 30 -X POST -H @- -H Accept: application/vnd.github+json \
         https://api.github.com/app/installations/222/access_tokens",
        0,
        r#"{"token":"ghs_skills","expires_at":"2030-01-01T00:00:00Z"}"#,
    );
    h.answer(
        "gh api repos/acme/skills/git/ref/tags/v1.0.0",
        0,
        &format!("{{\"object\":{{\"type\":\"commit\",\"sha\":\"{SKILLS_COMMIT}\"}}}}"),
    );
    let (_, _, new) = paths(l);
    std::fs::create_dir_all(format!("{new}/skills/millwright")).unwrap();
    std::fs::write(format!("{new}/skills/millwright/SKILL.md"), "release").unwrap();
    let repo = l.home().join("upgrade/repos/0/skills");
    for s in ["deploy", "review"] {
        std::fs::create_dir_all(repo.join(s)).unwrap();
        std::fs::write(repo.join(s).join("SKILL.md"), format!("# {s}\n")).unwrap();
    }
    // Not a skill: no SKILL.md.
    std::fs::create_dir_all(repo.join("notes")).unwrap();
}

#[test]
fn an_upgrade_puts_a_repositorys_skills_beside_the_releases() {
    let (r, l, h) = host();
    with_skills_repo(&l, &h);
    let mut said = Vec::new();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut |s: &str| {
        said.push(s.to_owned());
    })
    .unwrap();
    let (bin, skills, new) = paths(&l);
    let repo = l
        .home()
        .join("upgrade/repos/0/skills")
        .display()
        .to_string();
    let calls = h.calls.borrow();
    let at = |line: &str| {
        calls
            .iter()
            .position(|c| c == line)
            .unwrap_or_else(|| panic!("{line}: {calls:#?}"))
    };
    let release = at(&format!("cp -a {new}/skills {skills}"));
    let deploy = at(&format!("cp -a {repo}/deploy {skills}/deploy"));
    let review = at(&format!("cp -a {repo}/review {skills}/review"));
    let record = at(&format!(
        "install -m 0644 {} {skills}/REPOS",
        l.home().join("upgrade/REPOS").display()
    ));
    assert!(release < deploy && deploy < review && review < record);
    assert!(record < at(&format!("{bin}/industry init --units-only")));
    assert!(!calls.iter().any(|c| c.contains("/notes")), "{calls:#?}");
    drop(calls);
    let text = std::fs::read_to_string(l.home().join("upgrade/REPOS")).unwrap();
    assert_eq!(
        settings::installed_skill_repos(&text),
        vec![settings::InstalledSkillRepo {
            repo: "acme/skills".to_owned(),
            commit: SKILLS_COMMIT.to_owned(),
            git_ref: "v1.0.0".to_owned(),
            skills: vec!["deploy".to_owned(), "review".to_owned()],
        }]
    );
    assert!(
        said.iter().any(|s| s.contains("skills of acme/skills at")
            && s.contains(SKILLS_COMMIT)
            && s.contains("deploy, review")),
        "{said:#?}"
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_repositorys_skills_are_fetched_with_a_minted_token_in_env_alone() {
    let (r, l, h) = host();
    with_skills_repo(&l, &h);
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(
        h.calls
            .borrow()
            .iter()
            .all(|c| !c.contains("ghs_skills") && !c.contains("ghs_minted"))
    );
    let envs = h.envs.borrow();
    for asked in [
        "gh api repos/acme/skills/git/ref/tags/v1.0.0",
        &format!("gh api repos/acme/skills/tarball/{SKILLS_COMMIT}"),
    ] {
        let (_, env) = envs
            .iter()
            .find(|(l, _)| l == asked)
            .unwrap_or_else(|| panic!("{asked}: {envs:#?}"));
        assert!(
            env.iter()
                .any(|(k, v)| k == "GH_TOKEN" && v == "ghs_skills"),
            "the token of the installation on the skills repository's owner: {asked}"
        );
    }
    drop(envs);
    std::fs::remove_dir_all(r).unwrap();
}

fn nothing_changed(h: &Host, l: &Layout) {
    let (_, skills, _) = paths(l);
    let calls = h.calls.borrow();
    assert!(
        !calls.iter().any(|c| c.contains(".prev")
            || c == &format!("rm -rf {skills}")
            || c.starts_with("install -m 0755")),
        "{calls:#?}"
    );
}

#[test]
fn a_repository_this_machine_cannot_read_stops_before_any_change() {
    let (r, l, h) = host();
    with_skills_repo(&l, &h);
    h.answer("gh api repos/acme/skills/git/ref/tags/v1.0.0", 1, "");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("skills acme/skills"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(
        !e.contains("ghs_skills") && !e.contains("ghs_minted"),
        "{e}"
    );
    nothing_changed(&h, &l);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_tarball_that_does_not_come_stops_before_any_change() {
    let (r, l, h) = host();
    with_skills_repo(&l, &h);
    h.answer("gh api repos/acme/skills/tarball", 1, "");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("skills acme/skills"), "{e}");
    nothing_changed(&h, &l);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_repository_skill_named_as_a_release_skill_stops_before_any_change() {
    let (r, l, h) = host();
    with_skills_repo(&l, &h);
    let repo = l.home().join("upgrade/repos/0/skills/millwright");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("SKILL.md"), "mine").unwrap();
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("skills acme/skills: skill millwright is one of the release's skills"),
        "{e}"
    );
    assert!(e.contains("nothing was changed"), "{e}");
    nothing_changed(&h, &l);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_skill_in_two_repositories_stops_before_any_change() {
    let (r, l, h) = host();
    with_skills_repo(&l, &h);
    let toml = l.settings().join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str(&format!(
        "\n[[skills]]\nrepo = \"other/more\"\nref = \"{SKILLS_COMMIT}\"\n"
    ));
    std::fs::write(&toml, text).unwrap();
    h.answer(
        "curl -fsS --max-time 30 -X GET -H @- -H Accept: application/vnd.github+json \
         https://api.github.com/repos/other/more/installation",
        0,
        r#"{"id":333}"#,
    );
    h.answer(
        "curl -fsS --max-time 30 -X POST -H @- -H Accept: application/vnd.github+json \
         https://api.github.com/app/installations/333/access_tokens",
        0,
        r#"{"token":"ghs_other","expires_at":"2030-01-01T00:00:00Z"}"#,
    );
    let other = l.home().join("upgrade/repos/1/deploy");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("SKILL.md"), "theirs").unwrap();
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("skills other/more: skill deploy is a skill of acme/skills too"),
        "{e}"
    );
    // Pinned by commit: no tag is asked for.
    assert!(!h.ran("gh api repos/other/more/git/ref"));
    nothing_changed(&h, &l);
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_changed_skills_repository_upgrades_the_release_in_place_without_force() {
    let (r, l, h) = host();
    with_skills_repo(&l, &h);
    let same = format!("v{}", industry::host::release::version());
    run(&h, &l, Some(&same), false, signed, &mut quiet()).unwrap();
    assert!(h.ran(&format!("gh api repos/acme/skills/tarball/{SKILLS_COMMIT}")));
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn skills_in_place_as_the_settings_name_them_need_force_for_the_same_release() {
    let (r, l, h) = host();
    with_skills_repo(&l, &h);
    std::fs::create_dir_all(l.skills()).unwrap();
    std::fs::write(
        l.skills().join("REPOS"),
        format!("acme/skills {SKILLS_COMMIT} v1.0.0 deploy review\n"),
    )
    .unwrap();
    let same = format!("v{}", industry::host::release::version());
    let e = run(&h, &l, Some(&same), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("--force"), "{e}");
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_failed_check_puts_the_repositories_skills_of_before_back() {
    let (r, l, h) = host();
    with_the_chat(&l);
    with_skills_repo(&l, &h);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (_, skills, _) = paths(&l);
    let calls = h.calls.borrow();
    let at = |line: &str| {
        calls
            .iter()
            .position(|c| c == line)
            .unwrap_or_else(|| panic!("{line}: {calls:#?}"))
    };
    // skills.prev holds the whole directory, the repositories' skills and
    // their record among it.
    assert!(at(&format!("cp -a {skills} {skills}.prev")) < at(&format!("rm -rf {skills}")));
    let record = calls
        .iter()
        .position(|c| c.ends_with(&format!("{skills}/REPOS")))
        .unwrap();
    let back = calls
        .iter()
        .rposition(|c| c == &format!("cp -a {skills}.prev {skills}"))
        .unwrap();
    assert!(record < back);
    drop(calls);
    std::fs::remove_dir_all(r).unwrap();
}

/// A release that carries a program this upgrade's lists do not name, as
/// v0.19.0 carried industry-patrol for a host on v0.18.1 (#753), beside the
/// laptop's and the workshop's old name, which a host never puts in place.
fn with_a_later_program(l: &Layout) {
    let (_, _, new) = paths(l);
    std::fs::create_dir_all(&new).unwrap();
    for p in [
        "industry-later",
        "industry-fleet",
        "industry-foreman",
        "industry-workshop",
    ] {
        std::fs::write(format!("{new}/{p}"), "new").unwrap();
    }
    // Not a program of the release.
    std::fs::write(format!("{new}/install"), "new").unwrap();
    std::fs::create_dir_all(format!("{new}/industry-dir")).unwrap();
}

#[test]
fn a_program_this_upgrade_does_not_name_is_put_in_place_from_the_release() {
    let (r, l, h) = host();
    with_a_later_program(&l);
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    let (bin, _, new) = paths(&l);
    assert!(
        h.ran(&format!(
            "install -m 0755 {new}/industry-later {bin}/industry-later"
        )),
        "{:#?}",
        h.calls.borrow()
    );
    for p in [
        "industry-fleet",
        "industry-foreman",
        "install",
        "industry-dir",
    ] {
        assert!(
            !h.ran(&format!("install -m 0755 {new}/{p} {bin}/{p}")),
            "{p}: {:#?}",
            h.calls.borrow()
        );
    }
    // Nothing of it was there to keep.
    assert!(!h.ran(&format!(
        "cp -p {bin}/industry-later {bin}/industry-later.prev"
    )));
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_failed_check_takes_away_a_later_program_the_host_did_not_have() {
    let (r, l, h) = host();
    with_a_later_program(&l);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (bin, _, _) = paths(&l);
    assert!(
        h.ran(&format!("rm -f {bin}/industry-later")),
        "{:#?}",
        h.calls.borrow()
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_later_program_the_host_has_is_kept_and_put_back() {
    let (r, l, h) = host();
    with_a_later_program(&l);
    std::fs::create_dir_all(l.bin()).unwrap();
    std::fs::write(l.bin().join("industry-later"), "old").unwrap();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    let (bin, _, _) = paths(&l);
    assert!(h.ran(&format!(
        "cp -p {bin}/industry-later {bin}/industry-later.prev"
    )));
    assert!(
        h.ran(&format!(
            "install -m 0755 {bin}/industry-later.prev {bin}/industry-later"
        )),
        "{:#?}",
        h.calls.borrow()
    );
    std::fs::remove_dir_all(r).unwrap();
}

/// The settings with a table this release does not know, as a newer
/// release's settings are when they are merged before the upgrade.
fn with_an_unknown_table(l: &Layout) {
    let toml = l.settings().join("industry.toml");
    let mut text = std::fs::read_to_string(&toml).unwrap();
    text.push_str("\n[from_a_newer_release]\nsetting = 1\n");
    std::fs::write(&toml, text).unwrap();
    assert!(settings::load(&l.settings()).is_err());
}

#[test]
fn settings_this_release_cannot_read_are_judged_by_the_new_release() {
    let (r, l, h) = host();
    with_an_unknown_table(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    h.answer_containing("/new/industry settings check", 1, "");
    let mut said = Vec::new();
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut |s: &str| {
        said.push(s.to_owned());
    })
    .unwrap_err();
    // The release was read with the old ID secret and the key, and the new
    // release's check was asked: its answer is what stops the upgrade.
    assert!(
        h.input_of(
            "curl -fsS --max-time 30 -X POST -H @- -H Accept: application/vnd.github+json \
             https://api.github.com/app/installations/174742089/access_tokens"
        )
        .is_some(),
        "a token was minted"
    );
    assert!(
        h.ran("gh release download v9.0.0"),
        "{:#?}",
        h.calls.borrow()
    );
    assert!(e.contains("v9.0.0 refuses the settings"), "{e}");
    assert!(
        said.iter()
            .any(|l| l.starts_with("this release cannot read the settings")),
        "{said:#?}"
    );
    // What is no longer used is said only of settings this release read.
    assert!(
        !said
            .iter()
            .any(|l| l.contains("is no longer used") || l.contains("stands in until")),
        "{said:#?}"
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn settings_the_new_release_accepts_but_this_one_cannot_read_change_nothing() {
    let (r, l, h) = host();
    with_an_unknown_table(&l);
    h.answer(
        "systemd-creds decrypt",
        0,
        &format!("INDUSTRY_GITHUB_APP_ID=123456\n{}", app_secrets()),
    );
    h.answer_containing("/new/industry settings check", 0, "");
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(
        e.contains("v9.0.0 accepts the settings") && e.contains("nothing was changed"),
        "{e}"
    );
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn unreadable_settings_without_the_old_id_cannot_read_the_release() {
    let (r, l, h) = host();
    with_an_unknown_table(&l);
    let e = run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(e.contains("INDUSTRY_GITHUB_APP_ID"), "{e}");
    assert!(!h.ran("gh "), "{:#?}", h.calls.borrow());
    std::fs::remove_dir_all(r).unwrap();
}
