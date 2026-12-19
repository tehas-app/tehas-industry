//! Overlap: the paths an issue names, where they meet a change's,
//! `overlap::line` on tehas's fake site as the operator (I4 slice 16),
//! and the command's own failures.

use crate::unreached;

use std::sync::Arc;

use millwright::Said;
use millwright::{
    Change, FILES_MAX, LINE_MAX, Line, OverlapFound, OverlapKind, Running, exit, meets, overlap,
    overlap_line, paths, shared,
};
use tehas_ports::fake::{BlueprintsOp, BoardOp, ChangeSpec, FakeSite, Fault, Faulty, Op, World};
use tehas_ports::{Act, At, Mark, Pool, Site, State};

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
            Change {
                number: 20,
                files: v(&["libexec/work", "docs/x.md"]),
                closes: vec![11],
            },
            Change {
                number: 21,
                files: v(&["libexec/work"]),
                closes: vec![],
            },
            Change {
                number: 22,
                files: v(&["README.md"]),
                closes: vec![],
            },
            Change {
                number: 24,
                files: v(&["lib/config.sh"]),
                closes: vec![15],
            },
            // The issue's own pull request.
            Change {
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
            OverlapFound {
                kind: OverlapKind::Running,
                number: 10,
                shared: v(&["lib/config.sh"])
            },
            OverlapFound {
                kind: OverlapKind::Running,
                number: 11,
                shared: v(&["libexec/work"])
            },
            OverlapFound {
                kind: OverlapKind::Ready,
                number: 13,
                shared: v(&["libexec/work/run.sh"])
            },
            OverlapFound {
                kind: OverlapKind::Ready,
                number: 15,
                shared: v(&["lib/config.sh"])
            },
            OverlapFound {
                kind: OverlapKind::Pull,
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

/// The command's exit: 0 for no overlap, 1 for one, and 3, never 0, when
/// the issue names no paths, since nothing was compared (rule 2).
#[test]
fn the_exit_is_0_for_none_1_for_an_overlap_and_3_when_nothing_is_compared() {
    let l = line();
    let found = overlap(12, &l);
    assert_eq!(exit(&l, &found), 1);
    assert_eq!(exit(&l, &[]), 0);
    let mut none = l.clone();
    none.running.clear();
    none.ready.clear();
    none.pulls.clear();
    assert_eq!(exit(&none, &overlap(12, &none)), 0);
    let mut bare = l;
    bare.body = "No paths at all.".into();
    assert_eq!(exit(&bare, &overlap(12, &bare)), 3);
    // What was found does not move it off 3: nothing of the issue's own
    // was compared.
    assert_eq!(exit(&bare, &found), 3);
}

// `overlap::line` on tehas's fake site, as the operator.

const RUNNING: Mark = Mark::State(State::Running);
const READY: Mark = Mark::Act(Act::Approve);

/// acme/web, where issue 12 changes `lib/config.sh` and `libexec/`.
fn world() -> World {
    World::new()
        .named("acme/web")
        .ticket(12, |t| t.text("Change `lib/config.sh` and `libexec/`."))
}

fn site(w: &World) -> Arc<dyn Site> {
    Arc::new(FakeSite::new(w))
}

/// The command's lines and exit code for issue 12, as `overlap_verb`
/// gives them.
async fn found(w: &World) -> (Vec<String>, u8) {
    let line = overlap_line(&site(w), &Said::default(), 12).await.unwrap();
    let found = overlap(12, &line);
    let code = exit(&line, &found);
    (found.iter().map(OverlapFound::line).collect(), code)
}

#[tokio::test(flavor = "current_thread")]
async fn line_reads_the_body_the_running_the_ready_and_the_open_changes() {
    let w = world()
        .ticket(10, |t| t.text("Edits `lib/config.sh`.").mark(RUNNING))
        .ticket(13, |t| t.text("Edits `libexec/work`.").mark(READY))
        .ticket(14, |t| t.text("Edits `lib/config.sh`."))
        .change(21, "work-21", |c| c.file("README.md", 1, 0).closes(10));
    let line = overlap_line(&site(&w), &Said::default(), 12).await.unwrap();
    assert_eq!(line.body, "Change `lib/config.sh` and `libexec/`.");
    assert_eq!(
        line.running,
        [Running {
            number: 10,
            body: "Edits `lib/config.sh`.".into()
        }]
    );
    assert_eq!(
        line.ready.iter().map(|r| r.number).collect::<Vec<_>>(),
        [13]
    );
    assert_eq!(
        line.pulls,
        [Change {
            number: 21,
            files: v(&["README.md"]),
            closes: vec![10],
        }]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn no_overlap_is_no_line() {
    let w = world()
        .ticket(10, |t| t.text("Edits `docs/x.md`.").mark(RUNNING))
        .change(20, "work-20", |c| c.file("README.md", 1, 0));
    assert_eq!(found(&w).await, (Vec::new(), 0));
}

/// An issue that names no paths overlaps nothing and exits 3, even beside
/// a running cycle whose paths would meet any.
#[tokio::test(flavor = "current_thread")]
async fn an_issue_without_paths_exits_3() {
    let w = world()
        .ticket(12, |t| t.text("Make the export faster."))
        .ticket(10, |t| t.text("Edits `lib/config.sh`.").mark(RUNNING));
    assert_eq!(found(&w).await, (Vec::new(), 3));
}

#[tokio::test(flavor = "current_thread")]
async fn an_overlap_with_a_running_cycle() {
    let w = world().ticket(10, |t| t.text("Edits `lib/config.sh`.").mark(RUNNING));
    assert_eq!(found(&w).await, (v(&["running #10 lib/config.sh"]), 1));
}

#[tokio::test(flavor = "current_thread")]
async fn an_overlap_with_a_ready_issue_and_not_with_itself() {
    let w = world()
        .ticket(12, |t| t.mark(READY))
        .ticket(13, |t| t.text("Edits `lib/config.sh`.").mark(READY));
    assert_eq!(found(&w).await, (v(&["ready #13 lib/config.sh"]), 1));
}

#[tokio::test(flavor = "current_thread")]
async fn an_overlap_with_an_open_pull_request() {
    let w = world().change(21, "work-21", |c| {
        c.file("libexec/work", 1, 0)
            .file("libexec/status", 1, 0)
            .file("README.md", 1, 0)
    });
    assert_eq!(
        found(&w).await,
        (v(&["pull #21 libexec/status libexec/work"]), 1)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn an_issue_that_is_not_there_fails_the_read() {
    let got = overlap_line(&site(&world()), &Said::default(), 99).await;
    assert!(got.is_err(), "{got:?}");
}

/// A pull request's files read whole up to GitHub's own most: one past it
/// fails the read, never a short list that would miss an overlap.
#[tokio::test(flavor = "current_thread")]
async fn a_pull_request_past_the_files_bound_fails_the_read() {
    let files =
        |n: u32| move |c: ChangeSpec| (0..n).fold(c, |c, i| c.file(&format!("src/f{i}.rs"), 1, 0));
    let w = world().change(21, "work-21", files(FILES_MAX));
    let line = overlap_line(&site(&w), &Said::default(), 12).await.unwrap();
    assert_eq!(line.pulls[0].files.len(), FILES_MAX as usize);
    let w = world().change(21, "work-21", files(FILES_MAX + 1));
    let got = overlap_line(&site(&w), &Said::default(), 12).await;
    assert!(got.is_err(), "{:?}", got.map(|l| l.pulls[0].files.len()));
}

#[tokio::test(flavor = "current_thread")]
async fn a_line_past_its_bound_fails_the_read() {
    let mut w = world();
    for n in 1..=u64::from(LINE_MAX) + 1 {
        w = w.change(100 + n, &format!("work-{n}"), |c| c);
    }
    assert!(overlap_line(&site(&w), &Said::default(), 12).await.is_err());
    let mut w = world();
    for n in 1..=u64::from(LINE_MAX) + 1 {
        w = w.ticket(100 + n, |t| t.mark(READY));
    }
    assert!(overlap_line(&site(&w), &Said::default(), 12).await.is_err());
}

/// A read the budget or the clock stopped fails closed: no line is never
/// "no overlap".
#[tokio::test(flavor = "current_thread")]
async fn a_read_that_fails_fails_closed() {
    let w = world().ticket(10, |t| t.text("Edits `lib/config.sh`.").mark(RUNNING));
    let spent = Fault::Spent {
        pool: Pool::Priced,
        until: At::new(2_000_000),
    };
    for (op, fault) in [
        (Op::Board(BoardOp::OpenWork), spent),
        (Op::Board(BoardOp::OpenChanges), Fault::Timeout),
        (Op::Blueprints(BlueprintsOp::Blueprint), Fault::Timeout),
    ] {
        let s: Arc<dyn Site> = Arc::new(Faulty::new(FakeSite::new(&w)).on(op, fault));
        let got = overlap_line(&s, &Said::default(), 12).await;
        assert!(got.is_err(), "{op:?}: {got:?}");
    }
}

// The command, with no GitHub to reach.

#[test]
fn an_unreadable_line_exits_2() {
    let d = unreached::dir("industry-millwright-overlap-unread");
    let out = unreached::command(&d)
        .args(["overlap", "--repo", "o/r", "12"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(out.stdout.is_empty());
}

#[test]
fn bad_arguments_exit_64() {
    let d = unreached::dir("industry-millwright-overlap-args");
    let fake = testing::fake_http::start();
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
        let out = unreached::command(&d)
            .env(millwright::API_SETTING, &fake.url)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(64), "{args:?}: {out:?}");
    }
    assert!(fake.seen().is_empty(), "GitHub was asked on a bad argument");
}

/// A busy project: the board cuts the one call for the open changes,
/// and the read asks again for less and walks the changes one by one for
/// their files, so the verdict still sees the whole list. A second cut
/// stops the read with the counting line, and no issue is called free of
/// overlap (tehas-industry#3097).
#[tokio::test(flavor = "current_thread")]
async fn a_cut_open_changes_read_goes_on_in_smaller_asks() {
    let w = world().change(21, "work-21", |c| {
        c.file("libexec/work", 1, 0).file("README.md", 1, 0)
    });
    let s: Arc<dyn Site> = Arc::new(
        Faulty::new(FakeSite::new(&w))
            .on(Op::Board(BoardOp::OpenChanges), Fault::Cut)
            .times(1),
    );
    let line = overlap_line(&s, &Said::default(), 12).await.unwrap();
    let found = overlap(12, &line);
    assert_eq!(
        found.iter().map(OverlapFound::line).collect::<Vec<_>>(),
        ["pull #21 libexec/work"]
    );
    assert_eq!(exit(&line, &found), 1);
    let s: Arc<dyn Site> =
        Arc::new(Faulty::new(FakeSite::new(&w)).on(Op::Board(BoardOp::OpenChanges), Fault::Cut));
    let e = overlap_line(&s, &Said::default(), 12).await.unwrap_err();
    assert!(
        e.contains("none read") && e.contains("called free of overlap"),
        "{e}"
    );
}
