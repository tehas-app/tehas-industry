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
fn with_chat_settings(l: &Layout) {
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

/// The `workshop create` an upgrade runs, as `systemd-run` is called for it.
fn chat_create_line(h: &Host) -> Option<String> {
    h.calls
        .borrow()
        .iter()
        .find(|c| c.starts_with("systemd-run") && c.contains(" workshop create --repo "))
        .cloned()
}

#[test]
fn an_upgrade_brings_the_chats_container_up_to_date_after_the_check() {
    let (r, l, h) = host();
    with_chat_settings(&l);
    let mut said = Vec::new();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut |s: &str| {
        said.push(s.to_owned());
    })
    .unwrap();
    let bin = l.bin().display().to_string();
    let line = chat_create_line(&h).unwrap_or_else(|| panic!("{:#?}", h.calls.borrow()));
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
fn without_a_chat_in_the_settings_the_upgrade_leaves_incus_alone() {
    let (r, l, h) = host();
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    for c in ["incus info workshop", "incus info millwright"] {
        assert!(!h.ran(c), "{:#?}", h.calls.borrow());
    }
    assert!(chat_create_line(&h).is_none());
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_chat_whose_container_is_not_there_is_not_made_by_an_upgrade() {
    let (r, l, h) = host();
    with_chat_settings(&l);
    h.answer("incus info millwright", 1, "");
    h.answer("incus info workshop", 1, "");
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(chat_create_line(&h).is_none(), "{:#?}", h.calls.borrow());
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_container_under_the_old_name_is_brought_up_to_date_too() {
    // workshop create renames it; the upgrade only has to find it.
    let (r, l, h) = host();
    with_chat_settings(&l);
    h.answer("incus info workshop", 1, "");
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap();
    assert!(chat_create_line(&h).is_some(), "{:#?}", h.calls.borrow());
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_failed_check_leaves_the_chats_container_alone() {
    let (r, l, h) = host();
    with_chat_settings(&l);
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, Some("v9.0.0"), false, signed, &mut quiet()).unwrap_err();
    assert!(chat_create_line(&h).is_none(), "{:#?}", h.calls.borrow());
    std::fs::remove_dir_all(r).unwrap();
}

#[test]
fn a_chat_that_does_not_take_the_release_says_so_and_keeps_the_host_upgraded() {
    let (r, l, h) = host();
    with_chat_settings(&l);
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
