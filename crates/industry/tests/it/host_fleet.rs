//! `industry fleet`, whose names stand without effect from 2.4 until 3.0
//! (`api/frozen-2.x.txt`).

use std::process::Command;

fn fleet(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_industry"))
        .arg("fleet")
        .args(args)
        .env_clear()
        .output()
        .unwrap()
}

/// Each form 2.3 took is still taken, says in one line that it does nothing
/// and what to use, and ends with 0. Deprecated: for removal in v3.0.
#[test]
fn a_known_fleet_command_says_that_it_does_nothing() {
    for args in [
        &["unlock", "acme"][..],
        &["unlock", "--force", "acme"],
        &["status", "acme"],
    ] {
        let out = fleet(args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(0), "{args:?}: {err}");
        assert!(out.stdout.is_empty(), "{args:?}");
        assert_eq!(
            err,
            "industry: fleet: does nothing since industry 2.4; move the host with industry \
             upgrade, and each factory with industry factory upgrade\n",
            "{args:?}"
        );
    }
}

/// A form 2.3 refused is a usage error as it was.
#[test]
fn a_fleet_form_that_was_never_taken_is_a_usage_error() {
    for args in [
        &[][..],
        &["unlock"],
        &["unlock", "tehas", "--force"],
        &["unlock", "-f", "tehas"],
        &["unlock", "../tehas"],
        &["status"],
        &["status", "--force", "tehas"],
        &["stop", "tehas"],
        &["kill", "tehas"],
    ] {
        let out = fleet(args);
        assert_eq!(out.status.code(), Some(64), "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.starts_with("industry: "), "{args:?}: {err}");
    }
}

#[test]
fn the_usage_names_no_fleet_command() {
    assert!(!industry::host::cli::USAGE.contains("industry fleet"));
}
