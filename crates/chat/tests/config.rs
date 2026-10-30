use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::process;

use chat::config::{factory_config, loopback, providers, reserved, schedule, secret};
use chat::pacer::Schedule;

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
        "acme-millwright[bot]",
    )
    .unwrap();
    assert_eq!(c.repo, "acme/acme-web");
    assert_eq!(c.lanes, 2);
    assert_eq!(c.reserved, BTreeSet::from([5, 10, 11]));
    assert_eq!(
        c.markers,
        BTreeSet::from([
            "alice".to_string(),
            "bob".to_string(),
            "acme-millwright[bot]".to_string()
        ])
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
        "acme-millwright[bot]",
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
        "acme-millwright[bot]",
    )
    .unwrap_err();
    let all = problems.join("\n");
    assert!(all.contains("TEHAS_REPO"), "{all}");
    assert!(all.contains("MW_RESERVED"), "{all}");
    assert!(all.contains("MCP"), "{all}");
    assert!(all.contains("concurrency"), "{all}");
}

#[test]
fn schedule_defaults_and_pass_from_chat() {
    assert_eq!(
        schedule("acme-web", "MW_REPO=acme/acme-web\n", 15).unwrap(),
        Schedule {
            pass_minutes: 15,
            ..Schedule::default()
        }
    );
    assert_eq!(
        schedule("acme-web", "MW_PASS_MINUTES=\nMW_TRIAGE_HOURS=\"\"\n", 10).unwrap(),
        Schedule::default()
    );
}

#[test]
fn schedule_from_millwright_env() {
    let env = "MW_PASS_MINUTES=5\nMW_IMPROVE_HOURS=4\nMW_ERAS_HOURS=\"12\"\nMW_TRIAGE_HOURS=168\n";
    assert_eq!(
        schedule("acme-web", env, 10).unwrap(),
        Schedule {
            pass_minutes: 5,
            improve_hours: 4,
            eras_hours: 12,
            triage_hours: 168,
        }
    );
}

#[test]
fn schedule_fails_closed() {
    for (var, bad) in [
        ("MW_PASS_MINUTES", "0"),
        ("MW_PASS_MINUTES", "121"),
        ("MW_IMPROVE_HOURS", "3h"),
        ("MW_ERAS_HOURS", "06"),
        ("MW_TRIAGE_HOURS", "169"),
        ("MW_TRIAGE_HOURS", "-1"),
        ("MW_IMPROVE_HOURS", "1.5"),
    ] {
        let problems = schedule("acme-web", &format!("{var}={bad}\n"), 10).unwrap_err();
        assert_eq!(problems.len(), 1, "{var}={bad}: {problems:?}");
        assert!(
            problems[0].starts_with(&format!("factories/acme-web/millwright.env: {var}")),
            "{problems:?}"
        );
    }
    let problems = schedule("acme-web", "MW_ERAS_HOURS=x\nMW_TRIAGE_HOURS=0\n", 10).unwrap_err();
    assert_eq!(problems.len(), 2, "{problems:?}");
}

#[test]
fn providers_are_listed() {
    let mut p = providers(r#"{"providers": {"main": {}, "fleet": {}}}"#).unwrap();
    p.sort();
    assert_eq!(p, vec!["fleet".to_string(), "main".to_string()]);
    assert!(providers("{}").is_err());
    assert!(providers("not json").is_err());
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
