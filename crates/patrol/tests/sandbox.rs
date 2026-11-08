//! The real sandbox, bubblewrap: no network, the hidden folders empty, the
//! inputs read-only and the environment four variables, and PWD, which
//! bubblewrap always sets: here the scratch folder. It needs a
//! bubblewrap that may make namespaces, which a runner may not allow, so
//! it runs on request: `cargo test -p patrol -- --ignored`.

mod common;

use common::{NOW, synced};
use patrol::Binary;
use patrol::sandbox::Sandbox;
use patrol::scan::{self, Options};
use std::process::Command;
use testing::TestDir;

#[test]
#[ignore = "needs bubblewrap that may make namespaces: cargo test -p patrol -- --ignored"]
fn the_sandbox_has_no_network_secrets_or_writes() {
    let d = TestDir::new("patrol-bwrap");
    let home = d.join("home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("token"), "a secret").unwrap();
    let clone = d.join("clone");
    std::fs::create_dir_all(&clone).unwrap();
    let git = |args: &[&str]| {
        let ok = Command::new("git")
            .arg("-C")
            .arg(&clone)
            .args([
                "-c",
                "user.name=tehas",
                "-c",
                "user.email=tehas@example.org",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q"]);
    std::fs::write(clone.join("Cargo.lock"), "version = 4\n").unwrap();
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "lock"]);
    synced(&d.join("patrol"), NOW - 60);
    let scanner = d.join("patrol/bin/osv-scanner");
    testing::write_exe(
        &scanner,
        &format!(
            r#"#!/bin/sh
for a in "$@"; do last=$a; done
fail() {{ echo "sandbox: $1" >&2; exit 3; }}
[ "$(grep -c : /proc/net/dev)" = 1 ] || fail "a network besides loopback"
[ ! -e {home}/token ] || fail "the caller's home shows"
touch "$last/written" 2>/dev/null && fail "the source is writable"
touch "$OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY/written" 2>/dev/null && fail "the copy is writable"
touch "$HOME/written" || fail "the scratch is not writable"
names=$(tr '\0' '\n' < /proc/$$/environ | cut -d= -f1 | sort | tr '\n' ' ')
[ "$names" = "HOME OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY PATH PWD TMPDIR " ] || fail "environment $names"
[ "$PWD/home" = "$HOME" ] || fail "PWD is $PWD, not the scratch folder"
[ -f "$OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY/osv-scalibr/crates.io/all.zip" ] || fail "no copy"
echo '{{"results": [{{"source": {{"path": "'$last'/Cargo.lock"}}}}]}}'
"#,
            home = home.display()
        ),
    );
    let o = Options {
        dir: d.join("patrol"),
        scanner: Binary {
            path: scanner.clone(),
            sha256: patrol::sha256_file(&scanner).unwrap(),
        },
        sandbox: Sandbox {
            hide: vec![home.clone()],
            ..Sandbox::workshop(None)
        },
        now: NOW,
    };
    let r = scan::scan("tehas/tools", &clone, &o).unwrap();
    assert_eq!(r.lockfiles.len(), 1);
}
