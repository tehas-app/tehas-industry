use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use wizard::memory::{Memory, search_with};

/// A test directory, removed when the test ends.
struct Tmp(PathBuf);

impl std::ops::Deref for Tmp {
    type Target = PathBuf;
    fn deref(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Tmp {
    let d = std::env::temp_dir().join(format!("wizard-memory-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    Tmp(d)
}

fn script(dir: &Path, body: &str) -> String {
    let p = dir.join("vipune");
    fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    p.to_string_lossy().into_owned()
}

#[tokio::test]
async fn no_vipune_is_an_empty_memory() {
    assert!(
        search_with("vipune-is-not-installed-here", "p", "topic")
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn memories_are_read_from_the_json() {
    let d = dir("json");
    let log = d.join("argv");
    let bin = script(
        &d,
        &format!(
            "echo \"$@\" > '{}'\ncat <<'EOF'\n{{\"results\": [{{\"id\": \"1\", \"content\": \"retries use backoff\", \"similarity\": 0.5, \"memory_type\": \"fact\"}}]}}\nEOF",
            log.display()
        ),
    );
    let got = search_with(&bin, "tehas", "retry").await;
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

#[tokio::test]
async fn a_failing_or_garbled_vipune_is_an_empty_memory() {
    let d = dir("bad");
    assert!(
        search_with(&script(&d, "exit 3"), "p", "t")
            .await
            .is_empty()
    );
    assert!(
        search_with(&script(&d, "echo not json"), "p", "t")
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn a_project_that_looks_like_a_flag_is_not_asked() {
    let d = dir("flag");
    let log = d.join("ran");
    let bin = script(&d, &format!("touch '{}'", log.display()));
    assert!(search_with(&bin, "--db-path", "t").await.is_empty());
    assert!(!log.exists());
}

#[tokio::test]
async fn a_slow_vipune_is_cut_off_and_an_answer_too_large_is_empty() {
    let d = dir("slow");
    let started = std::time::Instant::now();
    assert!(
        search_with(&script(&d, "exec sleep 30"), "p", "t")
            .await
            .is_empty()
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
    let big = script(&d, "head -c 2000000 /dev/zero | tr '\\0' 'x'");
    assert!(search_with(&big, "p", "t").await.is_empty());
}
