//! `industry fleet`: the host takes only the forms `fleet::unlock::parse`
//! takes, and refuses the rest before it looks at the host.

use std::process::Command;

#[test]
fn the_host_refuses_a_fleet_form_it_does_not_take() {
    for args in [
        &["fleet"][..],
        &["fleet", "unlock"],
        &["fleet", "unlock", "tehas", "--force"],
        &["fleet", "unlock", "-f", "tehas"],
        &["fleet", "unlock", "../tehas"],
        &["fleet", "status"],
        &["fleet", "stop", "tehas"],
        &["fleet", "kill", "tehas"],
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(args)
            .env_clear()
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(64), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.starts_with("industry: "), "{args:?}: {err}");
    }
}

#[test]
fn the_usage_names_the_fleet_forms() {
    assert!(industry::host::cli::USAGE.contains("industry fleet unlock [--force] INDUSTRY"));
}
