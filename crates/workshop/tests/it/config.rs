use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;

use workshop::{factory_config, loopback, reserved, secret, sender_keys};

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
    assert_eq!((c.backlog, c.components), (None, None));
}

#[test]
fn the_backlog_and_the_components_are_taken_where_they_are_set() {
    let c = factory_config(
        "acme-web",
        INSTANCE,
        "MW_BACKLOG=acme/backlog\nMW_COMPONENTS=\"web=acme/acme-web host=-\"\n",
        1,
    )
    .unwrap();
    assert_eq!(c.backlog.as_deref(), Some("acme/backlog"));
    assert_eq!(c.components.as_deref(), Some("web=acme/acme-web host=-"));
    let c = factory_config("acme-web", INSTANCE, "MW_BACKLOG=\n", 1).unwrap();
    assert_eq!(c.backlog, None);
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
    let d = testing::TestDir::new("chat-config");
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
}

#[test]
fn sender_keys_are_read_and_a_missing_or_open_one_stops_the_start() {
    let d = testing::TestDir::new("chat-senders");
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
}

#[test]
fn a_github_remote_names_its_repository() {
    use workshop_sync::github::repo_of_remote;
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
