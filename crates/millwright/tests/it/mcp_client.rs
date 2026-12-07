//! The `industry-mcp` command's own exits and its one line of JSON, run
//! against the fake factory server. The client it calls with is the `mcp`
//! crate's, and its own tests are there.

use testing::fake_mcp as fake;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use fake::{KEY, Script};
use serde_json::json;
use testing::TestDir;

fn status_script() -> Script {
    Script::default().tool("factory_status", json!({"status": "pass"}))
}

fn scratch(name: &str) -> TestDir {
    TestDir::new(&format!("industry-mcp-{name}"))
}

fn cli(url: Option<&str>, key_file: Option<&PathBuf>, args: &[&str]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_industry-mcp"));
    cmd.args(args)
        .env_remove("MW_MCP_URL")
        .env_remove("MW_MCP_KEY_FILE");
    if let Some(u) = url {
        cmd.env("MW_MCP_URL", u);
    }
    if let Some(k) = key_file {
        cmd.env("MW_MCP_KEY_FILE", k);
    }
    cmd.output().unwrap()
}

/// The key file, which lives as long as the `TestDir` that holds it.
fn key_file(name: &str) -> (TestDir, PathBuf) {
    let dir = scratch(name);
    let path = dir.join("key");
    std::fs::write(&path, format!("{KEY}\n")).unwrap();
    // The host writes a key at 600; the reader refuses looser modes.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    (dir, path)
}

#[test]
fn cli_prints_one_line_of_json() {
    let fake = fake::start(status_script());
    let (_dir, key) = key_file("ok");
    let out = cli(
        Some(&fake.url),
        Some(&key),
        &["call", "factory_status", "{}"],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "{\"status\":\"pass\"}\n"
    );
}

#[test]
fn cli_exits_69_for_missing_tool() {
    let fake = fake::start(status_script());
    let (_dir, key) = key_file("missing");
    let out = cli(Some(&fake.url), Some(&key), &["call", "factory_events"]);
    assert_eq!(out.status.code(), Some(69), "{out:?}");
}

#[test]
fn cli_exits_78_without_url() {
    let (_dir, key) = key_file("nourl");
    let out = cli(None, Some(&key), &["call", "factory_status"]);
    assert_eq!(out.status.code(), Some(78), "{out:?}");
}

#[test]
fn cli_exits_78_without_the_key_file() {
    let dir = scratch("nokey");
    let missing = dir.join("absent");
    let out = cli(
        Some("http://192.0.2.1/mcp"),
        Some(&missing),
        &["call", "factory_status"],
    );
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    let out = cli(
        Some("http://192.0.2.1/mcp"),
        None,
        &["call", "factory_status"],
    );
    assert_eq!(out.status.code(), Some(78), "{out:?}");
}

#[test]
fn cli_exits_78_when_the_key_file_is_loose_or_special() {
    let dir = scratch("loose-key");
    let path = dir.join("key");
    // A distinctive value, not the one-character fake key, so the guard
    // that the refusal leaks nothing says something.
    const BYTES: &str = "loose-key-bytes-must-not-appear";
    std::fs::write(&path, format!("{BYTES}\n")).unwrap();
    // Group, other or special bits on the key's file are a wrong setting:
    // the key is read through the rule every other secret goes by.
    for loose in [0o640, 0o604, 0o4600, 0o2600] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(loose)).unwrap();
        let out = cli(
            Some("http://192.0.2.1/mcp"),
            Some(&path),
            &["call", "factory_status"],
        );
        assert_eq!(out.status.code(), Some(78), "{out:?} for {loose:o}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("mode 600"), "{err}");
        assert!(!err.contains(BYTES), "the key's bytes stay out: {err}");
    }
}

#[test]
fn cli_exits_78_when_the_key_path_is_not_a_regular_file() {
    let dir = scratch("dir-key");
    let d = dir.join("key");
    std::fs::create_dir(&d).unwrap();
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
    let out = cli(
        Some("http://192.0.2.1/mcp"),
        Some(&d),
        &["call", "factory_status"],
    );
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("not a regular file"), "{err}");
}

#[test]
fn cli_exits_64_for_a_bad_argument() {
    let (_dir, key) = key_file("bad");
    let out = cli(
        Some("http://192.0.2.1/mcp"),
        Some(&key),
        &["call", "factory_status", "not json"],
    );
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    let out = cli(Some("http://192.0.2.1/mcp"), Some(&key), &["nope"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
}

#[test]
fn cli_exits_77_when_refused() {
    let fake = fake::start(status_script());
    let dir = scratch("refused");
    let path = dir.join("key");
    std::fs::write(&path, "wrong\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let out = cli(Some(&fake.url), Some(&path), &["call", "factory_status"]);
    // Its own code, apart from 1: the read path is broken, the factory may
    // well be up.
    assert_eq!(out.status.code(), Some(77), "{out:?}");
    assert!(!String::from_utf8_lossy(&out.stderr).contains("wrong"));
}

#[test]
fn cli_exits_78_for_a_plain_http_url_off_the_network() {
    let (_dir, key) = key_file("public");
    let out = cli(
        Some("http://8.8.8.8/mcp"),
        Some(&key),
        &["call", "factory_status"],
    );
    assert_eq!(out.status.code(), Some(78), "{out:?}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("MW_MCP_URL") && err.contains("use https"),
        "{err}"
    );
}
