//! A test with a real Caddy passes without one only where nobody requires it.

use std::process::Command;

use testing::{CADDY_REQUIRED, real_caddy};

const NAME: &str = "caddy::a_missing_program_is_red_where_caddy_is_required_and_named";
/// Set in that process: the programs it wants beside Caddy.
const CHILD: &str = "TESTING_CADDY_BESIDE";

/// Runs the test below in a process of its own, where it only asks, and whose
/// PATH holds `there` alone.
fn asks(there: &[&str], beside: &str, required: Option<&str>) -> (bool, String) {
    let dir = testing::TestDir::new("no-caddy");
    for program in there {
        testing::write_exe(&dir.join(program), "#!/bin/sh\nexit 0\n");
    }
    let mut me = Command::new(std::env::current_exe().unwrap());
    me.args(["--exact", NAME, "--nocapture"])
        .env("PATH", dir.path())
        .env(CHILD, beside)
        .env_remove("CI")
        .env_remove(CADDY_REQUIRED);
    if let Some(required) = required {
        me.env(CADDY_REQUIRED, required);
    }
    let out = me.output().unwrap();
    let said = [out.stdout, out.stderr].concat();
    let said = String::from_utf8(said).unwrap();
    assert!(said.contains("running 1 test"), "{said}");
    (out.status.success(), said)
}

#[test]
fn a_missing_program_is_red_where_caddy_is_required_and_named() {
    if let Ok(beside) = std::env::var(CHILD) {
        let beside: Vec<_> = beside.split_whitespace().collect();
        if real_caddy(&beside, "nothing is held").is_some() {
            eprintln!("FOUND");
        }
        return;
    }
    for (there, beside, missing) in [
        (&[][..], "", "no caddy in PATH"),
        (&["node"], "node", "no caddy in PATH"),
        (&["caddy"], "node", "no node in PATH"),
        (&[], "node", "no caddy and no node in PATH"),
    ] {
        for not_set in [None, Some("")] {
            let (passed, said) = asks(there, beside, not_set);
            assert!(
                passed && said.contains(&format!("NOT RUN: {missing}")),
                "{said}"
            );
        }
        let (passed, said) = asks(there, beside, Some("1"));
        assert!(!passed && said.contains(missing), "{said}");
        assert!(!said.contains("NOT RUN"), "{said}");
    }
    let (passed, said) = asks(&["caddy", "node"], "node", Some("1"));
    assert!(passed && said.contains("FOUND"), "{said}");
}
