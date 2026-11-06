use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use wizard::memory::{Memory, search, search_with};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("wizard-memory-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn script(dir: &Path, body: &str) -> String {
    let p = dir.join("vipune");
    fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    p.to_string_lossy().into_owned()
}

#[test]
fn no_vipune_is_an_empty_memory() {
    assert!(search_with("vipune-is-not-installed-here", "p", "topic").is_empty());
}

#[test]
fn the_real_search_does_not_panic_either_way() {
    // With or without vipune on this machine, a list comes back.
    let _ = search("wizard-test-project-that-has-nothing", "nothing at all");
}

#[test]
fn memories_are_read_from_the_json() {
    let d = dir("json");
    let log = d.join("argv");
    let bin = script(
        &d,
        &format!(
            "echo \"$@\" > '{}'\ncat <<'EOF'\n{{\"results\": [{{\"id\": \"1\", \"content\": \"retries use backoff\", \"similarity\": 0.5, \"memory_type\": \"fact\"}}]}}\nEOF",
            log.display()
        ),
    );
    let got = search_with(&bin, "tehas", "retry");
    assert_eq!(
        got,
        [Memory {
            text: "retries use backoff".to_owned(),
            similarity: 0.5
        }]
    );
    assert_eq!(
        fs::read_to_string(log).unwrap().trim(),
        "--project tehas search --no-hybrid --recency 0.0 --limit 5 --no-touch --json -- retry"
    );
}

#[test]
fn a_failing_or_garbled_vipune_is_an_empty_memory() {
    let d = dir("bad");
    assert!(search_with(&script(&d, "exit 3"), "p", "t").is_empty());
    assert!(search_with(&script(&d, "echo not json"), "p", "t").is_empty());
}

#[test]
fn a_project_that_looks_like_a_flag_is_not_asked() {
    let d = dir("flag");
    let log = d.join("ran");
    let bin = script(&d, &format!("touch '{}'", log.display()));
    assert!(search_with(&bin, "--db-path", "t").is_empty());
    assert!(!log.exists());
}
