//! Overlap: the paths an issue names, where they meet a change's, and the
//! command against a `gh` of the test's own.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use millwright::github::{LINE_MAX, line_query};
use millwright::overlap::{Found, Kind, Line, Pull, Running, meets, overlap, paths, shared};
use serde_json::{Value, json};

fn v(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn paths_are_backticked_spans_with_a_slash_or_an_extension() {
    let body = "Touch `lib/config.sh`, `bootstrap.sh` and `libexec/`.\n\
        Not `tehas:ready`, `v0.18.0`, `MW_REPO`, `factory overlap 12`,\n\
        `~/work/notes.md`, `/usr/local/bin/x`, `https://example.org/a.md`\n\
        or `foo.bar()`. `./src/main.rs:42` is `src/main.rs`; ``crates/a/b.rs``.";
    assert_eq!(
        paths(body),
        v(&[
            "bootstrap.sh",
            "crates/a/b.rs",
            "lib/config.sh",
            "libexec/",
            "src/main.rs"
        ])
    );
}

#[test]
fn fenced_blocks_and_stray_backticks_are_not_paths() {
    let body = "```\nlib/config.sh\n```\nThen `libexec/work` and a stray ` here.";
    assert_eq!(paths(body), v(&["libexec/work"]));
    assert_eq!(paths("`a.rs` and `a.rs`"), v(&["a.rs"]));
    assert!(paths("no code here").is_empty());
}

#[test]
fn a_directory_meets_the_files_under_it() {
    assert!(meets("libexec/", "libexec/work"));
    assert!(meets("libexec/work", "libexec"));
    assert!(meets("lib/config.sh", "lib/config.sh"));
    assert!(!meets("lib", "library/x.sh"));
    assert!(!meets("libexec/work", "libexec/status"));
}

#[test]
fn shared_paths_are_the_deeper_of_each_pair() {
    let ours = v(&["libexec/", "bootstrap.sh"]);
    let theirs = v(&["libexec/work", "libexec/status", "README.md"]);
    assert_eq!(
        shared(&ours, &theirs),
        v(&["libexec/status", "libexec/work"])
    );
}

fn line() -> Line {
    Line {
        body: "Change `lib/config.sh` and `libexec/work`.".into(),
        running: vec![
            Running {
                number: 10,
                body: "Edits `lib/config.sh`.".into(),
            },
            Running {
                number: 11,
                body: "Edits `docs/x.md`.".into(),
            },
        ],
        ready: vec![
            // Running too: listed once, as running.
            Running {
                number: 10,
                body: "Edits `lib/config.sh`.".into(),
            },
            Running {
                number: 13,
                body: "Edits `libexec/work/run.sh`.".into(),
            },
            Running {
                number: 14,
                body: "Edits `README.md`.".into(),
            },
            // Its own pull request is #24, so #24 is not listed again.
            Running {
                number: 15,
                body: "Edits `docs/y.md`.".into(),
            },
        ],
        pulls: vec![
            // Closes the running #11, so its files are #11's.
            Pull {
                number: 20,
                files: v(&["libexec/work", "docs/x.md"]),
                closes: vec![11],
            },
            Pull {
                number: 21,
                files: v(&["libexec/work"]),
                closes: vec![],
            },
            Pull {
                number: 22,
                files: v(&["README.md"]),
                closes: vec![],
            },
            Pull {
                number: 24,
                files: v(&["lib/config.sh"]),
                closes: vec![15],
            },
            // The issue's own pull request.
            Pull {
                number: 23,
                files: v(&["lib/config.sh"]),
                closes: vec![12],
            },
        ],
    }
}

#[test]
fn overlap_names_running_cycles_and_pull_requests() {
    let found = overlap(12, &line());
    assert_eq!(
        found,
        vec![
            Found {
                kind: Kind::Running,
                number: 10,
                shared: v(&["lib/config.sh"])
            },
            Found {
                kind: Kind::Running,
                number: 11,
                shared: v(&["libexec/work"])
            },
            Found {
                kind: Kind::Ready,
                number: 13,
                shared: v(&["libexec/work/run.sh"])
            },
            Found {
                kind: Kind::Ready,
                number: 15,
                shared: v(&["lib/config.sh"])
            },
            Found {
                kind: Kind::Pull,
                number: 21,
                shared: v(&["libexec/work"])
            },
        ]
    );
    assert_eq!(found[0].line(), "running #10 lib/config.sh");
    assert_eq!(found[2].line(), "ready #13 libexec/work/run.sh");
    assert_eq!(found[4].line(), "pull #21 libexec/work");
}

#[test]
fn the_issue_itself_and_a_body_without_paths_overlap_nothing() {
    let mut l = line();
    l.running.retain(|r| r.number == 10);
    l.ready.clear();
    l.pulls.clear();
    assert!(overlap(10, &l).is_empty());
    l.body = "No paths at all.".into();
    assert!(overlap(12, &l).is_empty());
}

// The command, with a `gh` that answers from a file or fails.

fn stub(name: &str, answer: Option<&Value>) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "industry-millwright-overlap-{}-{name}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let script = match answer {
        Some(a) => {
            std::fs::write(dir.join("answer.json"), a.to_string()).unwrap();
            format!(
                "#!/bin/sh\necho \"$*\" >>'{d}/args'\ncat '{d}/answer.json'\n",
                d = dir.display()
            )
        }
        None => "#!/bin/sh\necho 'GraphQL: Could not resolve to an Issue' >&2\nexit 1\n".into(),
    };
    let gh = dir.join("gh");
    std::fs::write(&gh, script).unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_industry-millwright"))
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .output()
        .unwrap()
}

fn answer(running: Value, pulls: Value) -> Value {
    answer_with_ready(running, json!([]), pulls)
}

fn answer_with_ready(running: Value, ready: Value, pulls: Value) -> Value {
    json!({"data": {"repository": {
        "issue": {"body": "Change `lib/config.sh` and `libexec/`."},
        "running": {"totalCount": running.as_array().unwrap().len(), "nodes": running},
        "ready": {"totalCount": ready.as_array().unwrap().len(), "nodes": ready},
        "pullRequests": {"totalCount": pulls.as_array().unwrap().len(), "nodes": pulls},
    }}})
}

fn pull(number: u64, files: &[&str], closes: &[u64]) -> Value {
    json!({
        "number": number,
        "files": {"totalCount": files.len(), "nodes": files.iter().map(|f| json!({"path": f})).collect::<Vec<_>>()},
        "closingIssuesReferences": {"nodes": closes.iter().map(|n| json!({"number": n})).collect::<Vec<_>>()},
    })
}

#[test]
fn no_overlap_exits_0() {
    let a = answer(
        json!([{"number": 10, "body": "Edits `docs/x.md`."}]),
        json!([pull(20, &["README.md"], &[])]),
    );
    let d = stub("none", Some(&a));
    let out = run(&d, &["overlap", "--repo", "o/r", "12"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stdout.is_empty());
    let args = std::fs::read_to_string(d.join("args")).unwrap();
    assert!(args.contains("owner=o") && args.contains("name=r") && args.contains("n=12"));
}

#[test]
fn an_overlap_with_a_running_cycle_exits_1() {
    let a = answer(
        json!([{"number": 10, "body": "Edits `lib/config.sh`."}]),
        json!([]),
    );
    let out = run(
        &stub("running", Some(&a)),
        &["overlap", "--repo", "o/r", "12"],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "running #10 lib/config.sh\n"
    );
}

#[test]
fn an_overlap_with_an_open_pull_request_exits_1() {
    let a = answer(
        json!([]),
        json!([pull(21, &["libexec/work", "libexec/status"], &[])]),
    );
    let out = run(&stub("pull", Some(&a)), &["overlap", "--repo", "o/r", "12"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "pull #21 libexec/status libexec/work\n"
    );
}

#[test]
fn an_unreadable_line_exits_2() {
    let out = run(&stub("fails", None), &["overlap", "--repo", "o/r", "12"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let missing = json!({"data": {"repository": {"issue": null,
        "running": {"totalCount": 0, "nodes": []}, "ready": {"totalCount": 0, "nodes": []},
        "pullRequests": {"totalCount": 0, "nodes": []}}}});
    let out = run(
        &stub("missing", Some(&missing)),
        &["overlap", "--repo", "o/r", "12"],
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("no such issue"));
    let long = json!({"data": {"repository": {"issue": {"body": "`a.rs`"},
        "running": {"totalCount": 0, "nodes": []}, "ready": {"totalCount": 0, "nodes": []},
        "pullRequests": {"totalCount": 101, "nodes": []}}}});
    let out = run(
        &stub("long", Some(&long)),
        &["overlap", "--repo", "o/r", "12"],
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let long_ready = json!({"data": {"repository": {"issue": {"body": "`a.rs`"},
        "running": {"totalCount": 0, "nodes": []}, "ready": {"totalCount": 101, "nodes": []},
        "pullRequests": {"totalCount": 0, "nodes": []}}}});
    let out = run(
        &stub("long-ready", Some(&long_ready)),
        &["overlap", "--repo", "o/r", "12"],
    );
    assert_eq!(out.status.code(), Some(2), "{out:?}");
}

#[test]
fn an_overlap_with_a_ready_issue_exits_1() {
    let a = answer_with_ready(
        json!([]),
        json!([{"number": 12, "body": "Itself: `lib/config.sh`."},
               {"number": 13, "body": "Edits `lib/config.sh`."}]),
        json!([]),
    );
    let out = run(
        &stub("ready", Some(&a)),
        &["overlap", "--repo", "o/r", "12"],
    );
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "ready #13 lib/config.sh\n"
    );
}

#[test]
fn an_issue_without_paths_exits_3() {
    let mut a = answer(
        json!([{"number": 10, "body": "Edits `lib/config.sh`."}]),
        json!([]),
    );
    a["data"]["repository"]["issue"]["body"] = json!("No paths named.");
    let out = run(
        &stub("nopaths", Some(&a)),
        &["overlap", "--repo", "o/r", "12"],
    );
    assert_eq!(out.status.code(), Some(3), "{out:?}");
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("nothing compared"));
}

#[test]
fn the_query_reads_as_many_as_it_checks() {
    let q = line_query();
    let page = format!("first: {LINE_MAX})");
    let connections: Vec<&str> = q
        .lines()
        .filter(|l| l.contains("issues(") || l.contains("pullRequests("))
        .collect();
    assert_eq!(connections.len(), 3, "{q}");
    assert!(connections.iter().all(|l| l.contains(&page)), "{q}");
}

#[test]
fn bad_arguments_exit_64() {
    let d = stub("args", Some(&answer(json!([]), json!([]))));
    for args in [
        &["overlap", "12"][..],
        &["overlap", "--repo", "o/r"],
        &["overlap", "--repo", "or", "12"],
        &["overlap", "--repo", "o/r", "012"],
        &["overlap", "--repo", "o/r", "x"],
        &["overlap", "--repo", "o/r", "12", "13"],
        &["nope", "--repo", "o/r", "12"],
        &[],
    ] {
        let out = run(&d, args);
        assert_eq!(out.status.code(), Some(64), "{args:?}: {out:?}");
    }
    assert!(!d.join("args").exists(), "gh ran on a bad argument");
}
