use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::process;

use workshop::config::{factory_config, loopback, reserved, secret, sender_keys};

const INSTANCE: &str = "TEHAS_REPO=acme/acme-web
TEHAS_ALLOWED_LABELERS=\"alice bob\"
TEHAS_DOMAIN=acme-web.example.org
";

#[test]
fn reserved_reads_as_the_skill_does() {
    assert_eq!(reserved("").unwrap(), BTreeSet::new());
    assert_eq!(
        reserved("51 250-252").unwrap(),
        BTreeSet::from([51, 250, 251, 252])
    );
    for bad in ["0", "07", "5-3", "1-20000", "x", "1,2", "-4"] {
        assert!(reserved(bad).is_err(), "{bad}");
    }
}

#[test]
fn factory_config_from_the_settings() {
    let c = factory_config(
        "acme-web",
        INSTANCE,
        "MW_REPO=acme/acme-web\nMW_RESERVED=\"5 10-11\"\n",
        2,
    )
    .unwrap();
    assert_eq!(c.repo, "acme/acme-web");
    assert_eq!(c.lanes, 2);
    assert_eq!(c.reserved, BTreeSet::from([5, 10, 11]));
    assert_eq!(
        c.markers,
        BTreeSet::from(["alice".to_string(), "bob".to_string(),])
    );
    assert_eq!(c.mcp_url, "http://acme-web.example.org/mcp");
}

#[test]
fn mcp_url_from_millwright_env_wins() {
    let c = factory_config(
        "acme-web",
        INSTANCE,
        "MW_MCP_URL=http://192.0.2.7:8082/mcp\n",
        1,
    )
    .unwrap();
    assert_eq!(c.mcp_url, "http://192.0.2.7:8082/mcp");
}

#[test]
fn factory_config_fails_closed() {
    let problems = factory_config(
        "acme-web",
        "TEHAS_ALLOWED_LABELERS=\n",
        "MW_RESERVED=\"x\"\n",
        0,
    )
    .unwrap_err();
    let all = problems.join("\n");
    assert!(all.contains("TEHAS_REPO"), "{all}");
    assert!(all.contains("MW_RESERVED"), "{all}");
    assert!(all.contains("MCP"), "{all}");
    assert!(all.contains("concurrency"), "{all}");
}

#[test]
fn loopback_for_an_unspecified_listen() {
    assert_eq!(
        loopback("0.0.0.0:8490".parse().unwrap()),
        "127.0.0.1:8490".parse().unwrap()
    );
    assert_eq!(
        loopback("[::]:8490".parse().unwrap()),
        "[::1]:8490".parse().unwrap()
    );
    assert_eq!(
        loopback("192.0.2.4:8490".parse().unwrap()),
        "192.0.2.4:8490".parse().unwrap()
    );
}

#[test]
fn secrets_are_private_and_not_empty() {
    let d = std::env::temp_dir().join(format!("chat-config-{}", process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("KEY");
    // Not `write_exe`: this file is read by `secret`, never exec'd, so no
    // fork can hold it, and the mode is the answer the test reads back.
    std::fs::write(&f, "value\n").unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    let e = secret(&f).unwrap_err();
    assert!(e.contains("600"), "{e}");
    assert!(!e.contains("value"), "{e}");
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(secret(&f).unwrap(), "value");
    std::fs::write(&f, "\n").unwrap();
    assert!(secret(&f).is_err());
    assert!(secret(&d.join("missing")).is_err());
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn sender_keys_are_read_and_a_missing_or_open_one_stops_the_start() {
    let d = std::env::temp_dir().join(format!("chat-senders-{}", process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let names = ["work-session".to_owned()];
    let f = d.join("INDUSTRY_WORKSHOP_SENDER_WORK_SESSION");

    let e = sender_keys(&d, &names).unwrap_err().join("\n");
    assert!(e.contains("work-session"), "{e}");
    assert!(e.contains("INDUSTRY_WORKSHOP_SENDER_WORK_SESSION"), "{e}");

    std::fs::write(&f, "sender-key-value\n").unwrap();
    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).unwrap();
    let e = sender_keys(&d, &names).unwrap_err().join("\n");
    assert!(e.contains("600"), "{e}");
    assert!(!e.contains("sender-key-value"), "{e}");

    std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).unwrap();
    let keys = sender_keys(&d, &names).unwrap();
    assert_eq!(keys["work-session"], "sender-key-value");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_app_id_is_githubs_else_the_old_secret_beside_the_key() {
    let d = std::env::temp_dir().join(format!("chat-app-id-{}", process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let with = settings::load(&example).unwrap();
    let mut without = with.clone();
    without.github = None;
    // [github] wins, whatever the old secret says.
    std::fs::write(d.join("INDUSTRY_GITHUB_APP_ID"), "42\n").unwrap();
    std::fs::set_permissions(
        d.join("INDUSTRY_GITHUB_APP_ID"),
        std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    assert_eq!(workshop::config::app_id(&with, &d).unwrap(), 123_456);
    assert_eq!(workshop::config::app_id(&without, &d).unwrap(), 42);
    std::fs::write(d.join("INDUSTRY_GITHUB_APP_ID"), "zero\n").unwrap();
    assert!(workshop::config::app_id(&without, &d).is_err());
    std::fs::remove_file(d.join("INDUSTRY_GITHUB_APP_ID")).unwrap();
    assert_eq!(
        workshop::config::app_id(&without, &d).unwrap_err(),
        settings::NO_GITHUB
    );
    // The key: the new name, else the old one with a warning, else the new
    // name is what is missing.
    let mut warned = Vec::new();
    assert_eq!(
        workshop::config::app_key_file(&d, |w| warned.push(w.to_owned())),
        "INDUSTRY_GITHUB_APP_KEY"
    );
    std::fs::write(d.join("INDUSTRY_WORKSHOP_APP_KEY"), "k").unwrap();
    assert_eq!(
        workshop::config::app_key_file(&d, |w| warned.push(w.to_owned())),
        "INDUSTRY_WORKSHOP_APP_KEY"
    );
    std::fs::write(d.join("INDUSTRY_GITHUB_APP_KEY"), "k").unwrap();
    assert_eq!(
        workshop::config::app_key_file(&d, |w| warned.push(w.to_owned())),
        "INDUSTRY_GITHUB_APP_KEY"
    );
    assert_eq!(warned.len(), 1, "{warned:?}");
    assert!(warned[0].starts_with("INDUSTRY_WORKSHOP_APP_KEY is no longer used"));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_github_remote_names_its_repository() {
    use workshop::github::repo_of_remote;
    for url in [
        "https://github.com/acme/industry-settings.git\n",
        "https://github.com/acme/industry-settings",
        "git@github.com:acme/industry-settings.git",
    ] {
        assert_eq!(
            repo_of_remote(url).as_deref(),
            Some("acme/industry-settings"),
            "{url}"
        );
    }
    for url in [
        "https://gitlab.com/acme/s.git",
        "https://github.com/acme",
        "",
    ] {
        assert_eq!(repo_of_remote(url), None, "{url}");
    }
}
