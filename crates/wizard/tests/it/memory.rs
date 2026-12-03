use crate::common;

use std::fs;
use std::path::Path;

use testing::TestDir;
use wizard::tools::{Memory, search_with};

fn dir(name: &str) -> TestDir {
    TestDir::new(&format!("wizard-memory-{name}"))
}

fn script(dir: &Path, body: &str) -> String {
    let p = dir.join("vipune");
    common::write_script(&p, &format!("#!/bin/sh\n{body}\n"));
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

// The installed vipune against the factory's pin (#2292). The tools are
// asked as a turn asks them, so what the model reads is what is checked.

const NOW: i64 = 1_800_000_000;

/// `search_memory` on a new draft with `bin` as vipune: the tool's answer,
/// and whether the draft counts as searched after it.
async fn search_memory(dir: &Path, bin: &str) -> (serde_json::Value, bool) {
    // The common tools write their own stand-in, beside but not over `bin`.
    let own = dir.join("tools");
    fs::create_dir_all(&own).unwrap();
    let (tools, _) = common::tools(&own, "http://127.0.0.1:9");
    let tools = tools.with_memory_bin(bin);
    let store = common::store(dir);
    let draft = store
        .new_draft("acme", "ann", wizard::decide::Kind::Feature, NOW)
        .unwrap();
    let got = wizard::tools::run(
        &tools,
        &store,
        draft,
        &common::memory_call(),
        &factory_api::Shaping::default(),
        NOW,
    )
    .await;
    (got, store.searched(draft).unwrap())
}

/// A stand-in that answers `version` with `version`, logs each search to
/// `searched` and finds one memory.
fn at_version(dir: &Path, version: &str) -> (String, std::path::PathBuf) {
    let searched = dir.join("searched");
    let bin = script(
        dir,
        &format!(
            "{}\necho \"$@\" >> '{}'\necho '{{\"results\": [{{\"content\": \"retries use backoff\", \"similarity\": 0.5}}]}}'",
            common::vipune_version(version),
            searched.display()
        ),
    );
    (bin, searched)
}

#[tokio::test]
async fn a_vipune_at_the_pin_is_read_as_before() {
    let d = dir("pinned");
    let (bin, searched) = at_version(&d, &common::vipune_pin());
    let (got, marked) = search_memory(&d, &bin).await;
    assert_eq!(got["results"][0]["text"], "retries use backoff", "{got}");
    assert!(got.get("off").is_none(), "{got}");
    assert!(marked);
    assert_eq!(fs::read_to_string(searched).unwrap().lines().count(), 1);
}

#[tokio::test]
async fn a_vipune_of_another_version_is_off_and_says_why() {
    let d = dir("other");
    let (bin, searched) = at_version(&d, "0.0.1");
    let (got, marked) = search_memory(&d, &bin).await;
    assert_eq!(got["results"], serde_json::json!([]), "{got}");
    let off = got["off"].as_str().unwrap_or_default();
    assert!(off.contains("0.0.1"), "{got}");
    assert!(off.contains(&common::vipune_pin()), "{got}");
    // Memory being off does not stop the turn: a ticket can still be
    // proposed after it.
    assert!(marked);
    // The vipune of another version is never asked to search.
    assert!(!searched.exists());
}

#[tokio::test]
async fn the_version_is_asked_once_and_its_verdict_kept() {
    let d = dir("once");
    let asked = d.join("asked");
    let bin = script(
        &d,
        &format!(
            "echo \"$1\" >> '{}'\n{}\necho '{{\"results\": []}}'",
            asked.display(),
            common::vipune_version("0.0.1"),
        ),
    );
    search_memory(&d, &bin).await;
    let (got, _) = search_memory(&d, &bin).await;
    assert!(got["off"].as_str().is_some(), "{got}");
    assert_eq!(fs::read_to_string(asked).unwrap(), "version\n");
}

#[tokio::test]
async fn a_vipune_that_does_not_say_its_version_is_off() {
    let d = dir("unsaid");
    let searched = d.join("searched");
    let bin = script(
        &d,
        &format!(
            "if [ \"$1\" = version ]; then echo not json; exit 0; fi\necho \"$@\" >> '{}'\necho '{{\"results\": []}}'",
            searched.display()
        ),
    );
    let (got, _) = search_memory(&d, &bin).await;
    let off = got["off"].as_str().unwrap_or_default();
    assert!(off.contains("does not say its version"), "{got}");
    assert!(!searched.exists());
}

#[tokio::test]
async fn no_vipune_is_an_empty_memory_without_a_reason() {
    let d = dir("absent");
    let (got, marked) = search_memory(&d, "vipune-is-not-installed-here").await;
    assert_eq!(got["results"], serde_json::json!([]), "{got}");
    // Not there is today's empty read, not a version that is off.
    assert!(got.get("off").is_none(), "{got}");
    assert!(marked);
}
