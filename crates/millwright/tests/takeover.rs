//! Takeover: the pure rules, and the command against a fixture: a local bare
//! repository for origin, a clone for the checkout, a scratch home for the
//! factory's host with a kept workspace in it, and an `ssh` of the test's own
//! that runs the host's script there.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use millwright::takeover::{
    CHECK_BOUND, Check, Ending, Evidence, LastRun, Pr, Seen, Source, Verdict, Work, Worktree,
    check_bound, choose, classify, default_branch, from_first_mail, last_run, mail_of_diff,
    origin_repo, parse_read, refuse_running, render_pr, test_files,
};
use testing::write_exe;

fn v(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn seen(workspace: &str, branches: &[(&str, u64)], trees: &[(&str, u64)]) -> Seen {
    Seen {
        workspace: workspace.into(),
        base: "b0".into(),
        branches: branches
            .iter()
            .map(|(b, c)| ((*b).to_owned(), *c))
            .collect(),
        worktrees: trees
            .iter()
            .map(|(p, f)| Worktree {
                path: (*p).to_owned(),
                base: "t0".into(),
                commits: 0,
                files: *f,
            })
            .collect(),
    }
}

fn commits(workspace: &str, branch: &str, commits: u64) -> Source {
    Source::Commits {
        workspace: workspace.into(),
        base: "b0".into(),
        branch: branch.into(),
        commits,
    }
}

#[test]
fn commits_win_over_uncommitted_work_wherever_each_lies() {
    let found = [
        seen("w", &[("feature/issue-1-a", 0)], &[("w/t", 3)]),
        seen("w.before-retry", &[("feature/issue-1-a", 2)], &[]),
    ];
    let (source, left) = choose(&found);
    assert_eq!(
        source,
        Some(commits("w.before-retry", "feature/issue-1-a", 2))
    );
    assert_eq!(left, v(&["3 changed files uncommitted in w/t"]));
}

#[test]
fn the_newest_attempt_comes_first_then_the_most_commits() {
    let found = [
        seen("w", &[("a", 1), ("b", 4), ("c", 0)], &[]),
        seen("w.before-retry", &[("d", 9)], &[]),
    ];
    let (source, left) = choose(&found);
    assert_eq!(source, Some(commits("w", "b", 4)));
    assert_eq!(
        left,
        v(&["1 commits on a in w", "9 commits on d in w.before-retry"])
    );
}

#[test]
fn uncommitted_work_is_taken_when_there_is_no_commit() {
    let found = [seen("w", &[("a", 0)], &[("w/x", 0), ("w/y", 2)])];
    let (source, left) = choose(&found);
    assert_eq!(
        source,
        Some(Source::Worktree {
            workspace: "w".into(),
            worktree: "w/y".into(),
            base: "t0".into(),
            commits: 0,
            files: 2,
        })
    );
    assert!(left.is_empty());
    assert_eq!(choose(&[seen("w", &[("a", 0)], &[])]).0, None);
    assert_eq!(choose(&[]).0, None);
}

#[test]
fn the_read_counts_only_marked_lines_and_must_reach_its_end() {
    let text = "welcome to the host\nmw workspace /h/w-12\nmw base b1\nmw branch 2 feature/issue-12-x\n\
        mw worktree 1 3 t1 /h/w-12/.worktrees/issue-12-a b\nmw failing FAILED: test/a_test.sh: c\n\
        mw lane ENOSPC\nmw unreadable /h/w-12.before-retry\nmw end\n";
    let read = parse_read(text).unwrap();
    assert_eq!(read.seen.len(), 1);
    assert_eq!(read.seen[0].base, "b1");
    assert_eq!(
        read.seen[0].branches,
        [("feature/issue-12-x".to_owned(), 2)]
    );
    assert_eq!(
        read.seen[0].worktrees[0].path,
        "/h/w-12/.worktrees/issue-12-a b"
    );
    assert_eq!(read.seen[0].worktrees[0].commits, 3);
    assert_eq!(read.seen[0].worktrees[0].base, "t1");
    assert_eq!(read.failing, v(&["FAILED: test/a_test.sh: c"]));
    assert_eq!(read.lanes, v(&["ENOSPC"]));
    assert_eq!(read.unreadable, v(&["/h/w-12.before-retry"]));
    assert!(parse_read("mw workspace /h/w-12\n").is_err());
    assert!(parse_read("mw branch x y\nmw workspace w\nmw branch x y\nmw end\n").is_err());
}

#[test]
fn failing_lines_name_test_files() {
    let lines = v(&[
        "FAILED: test/cli_test.sh: a case: with a colon",
        "FAILED: test/cli_test.sh: another case",
        "FAILED: ./test/update_test.sh",
        "FAIL  test/lib_test.sh  more",
        "FAIL  tests (cargo test)",
        "FAILED: no file here",
        "ok    test/ok_test.sh",
    ]);
    assert_eq!(
        test_files(&lines),
        v(&[
            "test/cli_test.sh",
            "test/lib_test.sh",
            "test/update_test.sh"
        ])
    );
}

#[test]
fn a_failing_line_cannot_leave_the_repository() {
    let lines = v(&[
        "FAILED: ../../outside.sh: x",
        "FAILED: test/../../outside.sh: x",
        "FAILED: /etc/profile.sh: x",
    ]);
    assert!(test_files(&lines).is_empty());
}

fn flake() -> Evidence {
    Evidence {
        cap: Some("verify-failed".into()),
        commits: 1,
        failing: v(&["test/a_test.sh"]),
        changed: v(&["lib/a.sh"]),
        on_change: Some(true),
        on_main: Some(true),
        ..Evidence::default()
    }
}

fn outside(e: &Evidence) -> bool {
    matches!(classify(e), Verdict::Outside(_))
}

#[test]
fn failing_files_outside_the_diff_that_pass_on_both_are_outside() {
    assert!(outside(&flake()));
    for (on_change, on_main) in [
        (Some(true), Some(false)),
        (Some(true), None),
        (Some(false), None),
        (None, None),
    ] {
        let e = Evidence {
            on_change,
            on_main,
            ..flake()
        };
        assert!(matches!(classify(&e), Verdict::NotShown(_)), "{e:?}");
    }
}

#[test]
fn a_failing_file_in_the_change_is_inside_whatever_the_cap() {
    let e = Evidence {
        cap: Some("child-timeout:develop".into()),
        changed: v(&["test/a_test.sh"]),
        ..flake()
    };
    assert!(matches!(classify(&e), Verdict::Inside(_)));
}

#[test]
fn a_review_lane_out_of_time_or_disk_is_outside() {
    let e = Evidence {
        cap: Some("review-incomplete".into()),
        lanes: v(&["write ENOSPC"]),
        failing: Vec::new(),
        on_change: None,
        on_main: None,
        ..Evidence::default()
    };
    assert!(outside(&e));
    let no_lanes = Evidence {
        lanes: Vec::new(),
        ..e
    };
    assert!(matches!(classify(&no_lanes), Verdict::NotShown(_)));
}

#[test]
fn a_develop_timeout_counts_only_with_a_commit() {
    let e = Evidence {
        cap: Some("child-timeout:develop".into()),
        commits: 1,
        ..Evidence::default()
    };
    assert!(outside(&e));
    let none = Evidence { commits: 0, ..e };
    assert!(matches!(classify(&none), Verdict::NotShown(_)));
}

#[test]
fn ci_red_on_one_runner_is_outside_and_on_two_is_not() {
    let e = Evidence {
        red_on: v(&["runner-a", "runner-a"]),
        ..Evidence::default()
    };
    assert!(outside(&e));
    let two = Evidence {
        red_on: v(&["runner-a", "runner-b"]),
        ..Evidence::default()
    };
    assert!(matches!(classify(&two), Verdict::NotShown(_)));
}

#[test]
fn an_earlier_attempts_work_gets_no_verdict_from_the_newest_run() {
    let e = Evidence {
        earlier: true,
        ..flake()
    };
    assert!(matches!(classify(&e), Verdict::NotShown(_)));
    let inside = Evidence {
        changed: v(&["test/a_test.sh"]),
        ..e.clone()
    };
    assert!(matches!(classify(&inside), Verdict::NotShown(_)));
    let timeout = Evidence {
        cap: Some("child-timeout:develop".into()),
        commits: 1,
        ..e
    };
    assert!(matches!(classify(&timeout), Verdict::NotShown(_)));
}

#[test]
fn nothing_known_is_not_shown() {
    assert!(matches!(
        classify(&Evidence::default()),
        Verdict::NotShown(_)
    ));
}

fn pr() -> Pr {
    Pr {
        issue: 12,
        subjects: v(&["cli: a change"]),
        cap: Some("verify-failed".into()),
        failing: v(&["FAILED: test/a_test.sh: a case"]),
        verdict: Verdict::Outside("it passes on both".into()),
        onto: "main abc123".into(),
        work: Work::Branch,
        earlier: false,
        replaces: None,
        left_out: Vec::new(),
        checks: vec![
            Check {
                name: "test/a_test.sh".into(),
                ending: Ending::Passed,
                tail: Vec::new(),
            },
            Check {
                name: "scripts/verify.sh --changed".into(),
                ending: Ending::Missing,
                tail: Vec::new(),
            },
        ],
    }
}

#[test]
fn the_pr_text_follows_the_template() {
    let (title, body) = render_pr(&pr());
    assert_eq!(title, "cli: a change");
    assert_eq!(
        body,
        "Fixes #12.\n\n\
         The cycle of #12 built cli: a change and stopped on verify-failed.\n\
         FAILED: test/a_test.sh: a case\n\n\
         Outside the change: it passes on both. Taken from the kept workspace onto main abc123.\n\n\
         Changed on top: unchanged.\n\
         Left out: nothing.\n\n\
         Checks, with a clean HOME:\n\
         - test/a_test.sh: passed\n\
         - scripts/verify.sh --changed: NOT RUN, it is not there\n"
    );
}

#[test]
fn the_pr_text_says_what_is_not_so() {
    let p = Pr {
        cap: None,
        verdict: Verdict::NotShown("no rule held".into()),
        work: Work::Uncommitted,
        left_out: v(&["a", "b"]),
        ..pr()
    };
    let (_, body) = render_pr(&p);
    assert!(body.contains("stopped on a cap not read."), "{body}");
    assert!(
        body.contains("Not shown to be outside the change: no rule held."),
        "{body}"
    );
    assert!(body.contains("never committed or checked"), "{body}");
    assert!(body.contains("Left out: a; b."), "{body}");
}

#[test]
fn the_pr_text_names_the_pull_request_it_replaces_and_an_earlier_attempt() {
    let p = Pr {
        replaces: Some("https://github.com/a/b/pull/9".into()),
        earlier: true,
        ..pr()
    };
    let (_, body) = render_pr(&p);
    assert!(
        body.starts_with("Fixes #12.\nReplaces https://github.com/a/b/pull/9.\n\n"),
        "{body}"
    );
    assert!(
        body.contains("An earlier attempt of #12 built cli: a change."),
        "{body}"
    );
    assert!(!body.contains("FAILED"), "{body}");
    assert!(!body.contains("built cli: a change and stopped"), "{body}");
}

#[test]
fn the_pr_text_says_work_left_in_a_worktree_is_unchecked_and_not_uncommitted() {
    let (_, body) = render_pr(&Pr {
        work: Work::InWorktree,
        ..pr()
    });
    assert!(
        body.contains("left in the inner worktree, and no gate has seen it."),
        "{body}"
    );
    assert!(!body.contains("never committed"), "{body}");
}

#[test]
fn the_pr_text_cuts_a_long_list_of_failing_lines() {
    let failing: Vec<String> = (0..43).map(|i| format!("FAILED: t: {i}")).collect();
    let (_, body) = render_pr(&Pr { failing, ..pr() });
    assert!(body.contains("FAILED: t: 39\n"), "{body}");
    assert!(!body.contains("FAILED: t: 40"), "{body}");
    assert!(body.contains("and 3 more failing lines"), "{body}");
}

const SHA: &str = "0123456789012345678901234567890123456789";

#[test]
fn a_patch_starts_at_its_first_from_line() {
    let mail = format!("From {SHA} Mon Sep 17 00:00:00 2001\nSubject: x\n");
    let stray = format!("Last login: today\nFrom the host\n{mail}");
    assert_eq!(from_first_mail(stray.as_bytes()), Some(mail.as_bytes()));
    assert_eq!(from_first_mail(mail.as_bytes()), Some(mail.as_bytes()));
    assert_eq!(from_first_mail(b"From nobody\nno patch\n"), None);
    assert_eq!(from_first_mail(b""), None);
}

#[test]
fn a_diff_becomes_a_mail_without_what_stood_before_it() {
    let text = b"stray\ndiff --git a/x b/x\n+y\n";
    let mail = mail_of_diff(Work::Uncommitted, 12, "A <a@example.org>", text).unwrap();
    let mail = String::from_utf8(mail).unwrap();
    assert!(mail.starts_with("From 0000"), "{mail}");
    assert!(mail.contains("From: A <a@example.org>\n"), "{mail}");
    assert!(mail.contains("uncommitted work of #12"), "{mail}");
    assert!(!mail.contains("stray"), "{mail}");
    assert!(mail.ends_with("diff --git a/x b/x\n+y\n"), "{mail}");
    assert_eq!(mail_of_diff(Work::Uncommitted, 12, "A", b"no diff\n"), None);
    let mail = mail_of_diff(Work::InWorktree, 12, "A", text).unwrap();
    let mail = String::from_utf8(mail).unwrap();
    assert!(!mail.contains("uncommitted"), "{mail}");
}

#[test]
fn the_default_branch_comes_from_the_symref() {
    assert_eq!(
        default_branch("ref: refs/heads/trunk\tHEAD\nabc\tHEAD\n").as_deref(),
        Some("trunk")
    );
    assert_eq!(default_branch("abc\tHEAD\n"), None);
}

#[test]
fn an_origin_url_gives_owner_and_name() {
    for url in [
        "https://github.com/acme/acme-web.git",
        "https://github.com/acme/acme-web",
        "git@github.com:acme/acme-web.git",
        "ssh://git@github.com/acme/acme-web.git\n",
        "/srv/git/acme/acme-web.git",
    ] {
        assert_eq!(origin_repo(url).as_deref(), Some("acme/acme-web"), "{url}");
    }
    assert_eq!(origin_repo("nothing"), None);
}

#[test]
fn the_last_run_is_the_newest_work_run() {
    let history = r#"line from env.sh
{"api": 1, "cycles": [
  {"kind": "work", "issue": 12, "cap": "first", "pr": "old"},
  {"kind": "work", "issue": 12, "cap": "second"},
  {"kind": "plan", "issue": 12, "pr": "plan"}]}"#;
    assert_eq!(
        last_run(history),
        Ok(LastRun {
            cap: Some("second".into()),
            pr: None
        })
    );
    assert_eq!(
        last_run(r#"{"api":1,"cycles":[{"kind":"work","issue":12,"pr":"u"}]}"#),
        Ok(LastRun {
            cap: None,
            pr: Some("u".into())
        })
    );
    assert_eq!(last_run(r#"{"api":1,"cycles":[]}"#), Ok(LastRun::default()));
    assert!(last_run("no json").is_err());
    assert!(last_run("{}").is_err());
    assert!(
        last_run(r#"{"api":2,"cycles":[]}"#).is_err(),
        "another API version is not read"
    );
}

#[test]
fn a_damaged_history_is_not_read_as_no_run() {
    for history in [
        r#"{"api":1}"#,
        r#"{"api":1,"cycles":null}"#,
        r#"{"api":1,"cycles":"x"}"#,
        r#"{"api":1,"cycles":{"kind":"work","issue":12,"pr":"u"}}"#,
        r#"{"api":1,"cycles":[{"issue":12,"pr":"u"}]}"#,
        r#"{"api":1,"cycles":[{"kind":7,"issue":12,"pr":"u"}]}"#,
        r#"{"api":1,"cycles":[
          {"kind":"work","issue":12,"cap":"first","pr":"old"},
          {"kind":"work","cap":"second"}]}"#,
        r#"{"api":1,"cycles":[
          {"kind":"work","issue":12,"cap":"first","pr":"old"},
          {"kind":"work","issue":"12","cap":"second"}]}"#,
    ] {
        assert!(last_run(history).is_err(), "{history}");
    }
}

#[test]
fn a_line_of_another_kind_is_passed_over() {
    let history = r#"{"api":1,"cycles":[
      {"kind":"work","issue":12,"cap":"first","pr":"u"},
      {"kind":"review","issue":12}]}"#;
    assert_eq!(
        last_run(history),
        Ok(LastRun {
            cap: Some("first".into()),
            pr: Some("u".into())
        })
    );
}

/// `tehas status --json` with these `running` items.
fn status(stale: bool, running: &str) -> String {
    format!(
        r#"{{"api": 1, "time": "2026-10-17T13:59:40Z", "age": 40, "stale": {stale},
        "state": "pass", "reasons": [], "paused": {{"local": false, "label": false}},
        "limit": {{"state": "none"}}, "running": [{running}]}}"#
    )
}

#[test]
fn a_running_or_unknown_cycle_is_refused() {
    let quiet = format!(
        "line from env.sh\n{}",
        status(
            false,
            r#"{"issue": 7, "since": "2026-10-17T13:00:00Z", "step": "review"}"#
        )
    );
    assert_eq!(refuse_running(&quiet, 12), Ok(()));
    assert!(
        refuse_running(&quiet, 7)
            .unwrap_err()
            .contains("is running"),
        "the issue runs"
    );
    for status in [
        "",
        "no json",
        "{}",
        r#"{"stale": false}"#,
        // A running item that does not read could be the issue's own.
        &status(false, r#"{"issue": 12}"#),
        &status(false, "").replace(r#""api": 1"#, r#""api": 2"#),
    ] {
        assert!(refuse_running(status, 12).is_err(), "{status}");
    }
    assert!(refuse_running(&status(true, ""), 12).is_err());
}

// The command, against the fixture.

struct Fixture {
    dir: testing::TestDir,
}

fn sh(dir: &Path, script: &str) -> String {
    let out = Command::new("bash")
        .arg("-c")
        .arg(script)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "Test")
        .env("GIT_AUTHOR_EMAIL", "test@example.org")
        .env("GIT_COMMITTER_NAME", "Test")
        .env("GIT_COMMITTER_EMAIL", "test@example.org")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{script}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
}

const PASSES: &str = "#!/bin/bash\nexit 0\n";
const NUMBERS: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A script the fixture runs, as opposed to a file it only reads. Mode 0755
/// comes from `write_exe`, which never has the target open for writing, so a
/// thread forking elsewhere in this test binary cannot hold it and fail the
/// exec.
fn write_script(path: &Path, text: &str) {
    write_exe(path, text);
}

impl Fixture {
    /// Origin with a default branch, the checkout, and a host with a kept
    /// workspace cloned from origin, so far with no work in it.
    fn new() -> Fixture {
        let dir = testing::TestDir::new("industry-millwright-takeover-test");
        std::fs::create_dir_all(dir.join("host/tehas/work")).unwrap();
        let f = Fixture { dir };
        let seed = f.dir.join("seed");
        write(&seed.join("test/a_test.sh"), PASSES);
        write(&seed.join("lib/numbers"), NUMBERS);
        write(
            &seed.join("scripts/verify.sh"),
            "#!/bin/bash\necho \"$* HOME=$HOME TOKEN=${GH_TOKEN:-unset}\" >.verify-args\n",
        );
        sh(
            &f.dir,
            "git init -q --bare -b main acme/acme-web.git
             git init -q -b main seed
             cd seed && git add . && git commit -qm seed
             git remote add origin ../acme/acme-web.git && git push -q origin main
             cd .. && git clone -q acme/acme-web.git code/acme-web
             git -C code/acme-web config user.name Test
             git -C code/acme-web config user.email test@example.org
             git clone -q acme/acme-web.git host/tehas/work/acme-web-12
             git -C host/tehas/work/acme-web-12 config user.name Test
             git -C host/tehas/work/acme-web-12 config user.email test@example.org",
        );
        write(
            &f.dir.join("host/tehas/env.sh"),
            "echo 'line printed by env.sh'\n",
        );
        f.history("verify-failed");
        f.status(&status(false, ""));
        let tehas = f.dir.join("host/tehas/bin/tehas");
        // Status exits 1 here, as on a factory in `fail`: the object still
        // counts.
        write_script(
            &tehas,
            "#!/bin/bash\nd=$(dirname \"$0\")\n\
             if [ \"$1\" = status ]; then cat \"$d/status.json\"; exit 1; fi\n\
             cat \"$d/history.json\"\n",
        );
        write_script(
            &f.dir.join("bin/ssh"),
            &format!(
                "#!/bin/bash\nd='{d}'\nprintf '%s\\n' \"${{@:1:$(($#-1))}}\" >>\"$d/ssh.args\"\n\
                 [ ! -e \"$d/host-down\" ] || {{ echo 'no route to host' >&2; exit 255; }}\n\
                 export HOME=\"$d/host\"\ncd \"$HOME\" || exit 1\nexec bash -c \"${{@: -1}}\"\n",
                d = f.dir.display()
            ),
        );
        f
    }

    fn history(&self, cap: &str) {
        self.history_of(&format!(r#"{{"kind":"work","issue":12,"cap":"{cap}"}}"#));
    }

    fn history_of(&self, cycle: &str) {
        write(
            &self.dir.join("host/tehas/bin/history.json"),
            &format!("{{\"api\":1,\"cycles\":[{cycle}]}}\n"),
        );
    }

    fn status(&self, json: &str) {
        write(&self.dir.join("host/tehas/bin/status.json"), json);
    }

    fn workspace(&self) -> PathBuf {
        self.dir.join("host/tehas/work/acme-web-12")
    }

    fn checkout(&self) -> PathBuf {
        self.dir.join("code/acme-web")
    }

    fn tree(&self) -> PathBuf {
        self.dir.join("code/acme-web-takeover-12")
    }

    /// A commit on the cycle's branch: the line of `lib/numbers` changed.
    fn commit_work(&self) {
        sh(
            &self.workspace(),
            "git checkout -q -b feature/issue-12-numbers
             sed -i 's/^5$/five/' lib/numbers
             git commit -qam 'numbers: spell five'
             git checkout -q main",
        );
    }

    /// A commit on the default branch of origin, after the cycle's clone.
    fn move_main(&self, script: &str) {
        sh(
            &self.dir.join("seed"),
            &format!("{script}\ngit commit -qam moved\ngit push -q origin main"),
        );
    }

    fn fail_on(&self, line: &str) {
        write(
            &self.dir.join("host/tehas/logs/work-12-1.jsonl"),
            &format!("{{\"text\":\"{line}\"}}\n"),
        );
    }

    fn run_in(&self, dir: &Path, args: &[&str]) -> Output {
        self.command_in(dir, args).output().unwrap()
    }

    fn command_in(&self, dir: &Path, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_industry-millwright"));
        c.arg("takeover")
            .args(["--repo", "acme/acme-web"])
            .args(args)
            .current_dir(dir)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.dir.join("bin").display()),
            )
            .env("HOME", self.dir.join("session"))
            .env("TMPDIR", &self.dir)
            .env("GH_TOKEN", "from-the-session")
            .env("SESSION_ONLY", "yes")
            .env("MW_SSH_HOST", "acme-host")
            .env("MW_SSH_USER", "boss")
            .env_remove("MW_SSH_KEY")
            .env_remove("MW_TAKEOVER_CHECK_SECONDS");
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_in(&self.checkout(), args)
    }

    fn refs(&self) -> String {
        sh(
            &self.dir,
            "git -C acme/acme-web.git for-each-ref --format='%(refname) %(objectname)'",
        )
    }

    /// Nothing of a takeover is left in the checkout.
    fn assert_untouched(&self) {
        let c = self.checkout();
        assert!(!self.tree().exists());
        assert_eq!(sh(&c, "git worktree list | wc -l"), "1");
        assert_eq!(sh(&c, "git branch --list 'takeover/*'"), "");
        assert_eq!(sh(&c, "git status --porcelain"), "");
    }
}

fn code(out: &Output) -> i32 {
    out.status.code().unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn committed_work_lands_on_a_new_branch_with_the_checks_and_the_pr_text() {
    let f = Fixture::new();
    f.commit_work();
    f.fail_on("FAILED: test/a_test.sh: a case");
    f.move_main("sed -i 's/^1$/one/' lib/numbers");
    let before = f.refs();
    let head = sh(&f.checkout(), "git rev-parse HEAD");

    let out = f.run(&["12"]);

    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    let tree = f.tree();
    assert!(
        text.contains(&format!("worktree: {}\n", tree.display())),
        "{text}"
    );
    assert!(text.contains("branch: takeover/issue-12\n"), "{text}");
    assert!(text.contains("pr title: numbers: spell five\n"), "{text}");
    assert!(text.contains("Fixes #12.\n"), "{text}");
    assert!(text.contains("stopped on verify-failed."), "{text}");
    assert!(text.contains("FAILED: test/a_test.sh: a case"), "{text}");
    assert!(text.contains("- test/a_test.sh: passed"), "{text}");
    assert!(
        text.contains("- scripts/verify.sh --changed: passed"),
        "{text}"
    );
    assert!(text.contains("outside: yes,"), "{text}");
    assert!(text.contains("nothing pushed, nothing opened"), "{text}");

    assert_eq!(
        sh(&tree, "git log --format=%s origin/main..HEAD"),
        "numbers: spell five"
    );
    assert_eq!(
        sh(&tree, "git rev-parse --abbrev-ref HEAD"),
        "takeover/issue-12"
    );
    assert_eq!(
        sh(
            &tree,
            "git rev-parse --abbrev-ref '@{upstream}' 2>/dev/null || echo none"
        ),
        "none"
    );
    assert_eq!(sh(&tree, "sed -n '1p;5p' lib/numbers"), "one\nfive");
    assert_eq!(f.refs(), before, "nothing pushed");
    assert_eq!(sh(&f.checkout(), "git rev-parse HEAD"), head);
    assert_eq!(sh(&f.checkout(), "git status --porcelain"), "");
    assert_eq!(
        sh(&f.checkout(), "git worktree list | wc -l"),
        "2",
        "the default branch's worktree is gone again"
    );
    let verify = std::fs::read_to_string(tree.join(".verify-args")).unwrap();
    assert!(verify.starts_with("--changed HOME="), "{verify}");
    assert!(verify.ends_with("TOKEN=unset\n"), "{verify}");
    assert!(!verify.contains("session"), "{verify}");
}

#[test]
fn checks_see_a_clean_home_and_none_of_the_session() {
    let f = Fixture::new();
    f.commit_work();
    f.fail_on("FAILED: test/a_test.sh: a case");
    write(
        &f.dir.join("seed/test/a_test.sh"),
        "#!/bin/bash\n[ -z \"${GH_TOKEN:-}\" ] && [ -z \"${SESSION_ONLY:-}\" ] || exit 7\n\
         case $HOME in */session) exit 8 ;; esac\n[ -z \"$(ls -A \"$HOME\")\" ] || exit 9\n\
         touch \"$HOME/left\"\n",
    );
    f.move_main("true");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
}

#[test]
fn ssh_gets_the_adapters_options_and_no_secret() {
    let f = Fixture::new();
    f.commit_work();
    f.fail_on("FAILED: test/a_test.sh: a case");
    let out = Command::new(env!("CARGO_BIN_EXE_industry-millwright"))
        .args(["takeover", "--repo", "acme/acme-web", "12"])
        .current_dir(f.checkout())
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", f.dir.join("bin").display()),
        )
        .env("HOME", f.dir.join("session"))
        .env("TMPDIR", &f.dir)
        .env("MW_SSH_HOST", "acme-host")
        .env("MW_SSH_USER", "boss")
        .env("MW_SSH_KEY", "~/.ssh/factory")
        .output()
        .unwrap();
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
    let args = std::fs::read_to_string(f.dir.join("ssh.args")).unwrap();
    let first: Vec<&str> = args.lines().take(15).collect();
    assert_eq!(
        first.join(" "),
        format!(
            "-l boss -o BatchMode=yes -o ConnectTimeout=20 -o ServerAliveInterval=60 \
             -o ServerAliveCountMax=4 -i {}/.ssh/factory -o IdentitiesOnly=yes acme-host",
            f.dir.join("session").display()
        )
    );
}

#[test]
fn a_stray_first_line_and_a_moved_main_are_no_obstacle() {
    let f = Fixture::new();
    f.commit_work();
    f.fail_on("FAILED: test/a_test.sh: a case");
    // Three lines from the change, so the patch's context no longer matches
    // and only the three-way merge can place it.
    f.move_main("sed -i 's/^8$/eight/' lib/numbers");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
    assert_eq!(sh(&f.tree(), "sed -n '5p;8p' lib/numbers"), "five\neight");
}

#[test]
fn a_conflict_stops_cleanly_and_keeps_nothing() {
    let f = Fixture::new();
    f.commit_work();
    f.move_main("sed -i 's/^5$/FIVE/' lib/numbers");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 2, "{}{}", stdout(&out), stderr(&out));
    assert!(
        stderr(&out).contains("conflicts in lib/numbers"),
        "{}",
        stderr(&out)
    );
    assert!(stderr(&out).contains("nothing kept"), "{}", stderr(&out));
    assert_eq!(stdout(&out), "");
    f.assert_untouched();
}

#[test]
fn uncommitted_work_with_a_new_file_is_taken_and_said_plainly() {
    let f = Fixture::new();
    let w = f.workspace();
    sh(
        &w,
        "git worktree add -q -b inner .worktrees/issue-12-default
         cd .worktrees/issue-12-default
         sed -i 's/^5$/five/' lib/numbers
         echo new >lib/added
         echo 'gitdir: /container/path/.git/worktrees/issue-12-default' >.git",
    );
    let objects = sh(&w, "find .git/objects -type f | sort");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 5, "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("this work was never committed or checked"),
        "{text}"
    );
    assert!(
        text.contains("never committed or checked by the cycle."),
        "{text}"
    );
    assert!(text.contains("outside: not shown,"), "{text}");
    assert_eq!(
        sh(&f.tree(), "git log --format=%s origin/main..HEAD"),
        "Take over the uncommitted work of #12"
    );
    assert_eq!(sh(&f.tree(), "cat lib/added"), "new");
    assert_eq!(sh(&f.tree(), "sed -n 5p lib/numbers"), "five");
    assert_eq!(
        sh(&w, "find .git/objects -type f | sort"),
        objects,
        "the read wrote nothing in the workspace"
    );
}

#[test]
fn uncommitted_work_beside_commits_is_left_out_and_named() {
    let f = Fixture::new();
    f.commit_work();
    sh(
        &f.workspace(),
        "git worktree add -q .worktrees/issue-12-default feature/issue-12-numbers
         cd .worktrees/issue-12-default
         echo more >>lib/numbers
         echo 'gitdir: /container/path/.git/worktrees/issue-12-default' >.git",
    );
    f.history("child-timeout:develop");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("from: 1 commits on feature/issue-12-numbers"),
        "{text}"
    );
    assert!(
        text.contains("Left out: 1 changed files uncommitted in"),
        "{text}"
    );
    assert_eq!(sh(&f.tree(), "grep -c more lib/numbers || true"), "0");
}

#[test]
fn the_before_retry_copy_is_read_when_the_work_is_only_there() {
    let f = Fixture::new();
    f.commit_work();
    sh(
        &f.dir,
        "mv host/tehas/work/acme-web-12 host/tehas/work/acme-web-12.before-retry
         git clone -q acme/acme-web.git host/tehas/work/acme-web-12",
    );
    f.fail_on("FAILED: test/a_test.sh: a case");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 5, "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).contains("acme-web-12.before-retry"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn commits_of_an_earlier_attempt_get_no_verdict_from_the_newest_run() {
    let f = Fixture::new();
    f.commit_work();
    sh(
        &f.dir,
        "mv host/tehas/work/acme-web-12 host/tehas/work/acme-web-12.before-retry
         git clone -q acme/acme-web.git host/tehas/work/acme-web-12",
    );
    f.history("child-timeout:develop");
    f.fail_on("FAILED: test/a_test.sh: a case");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 5, "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("outside: not shown,"), "{text}");
    assert!(
        text.contains("An earlier attempt of #12 built numbers: spell five."),
        "{text}"
    );
    assert!(
        !text.contains("spell five and stopped on child-timeout:develop"),
        "{text}"
    );
    assert!(!text.contains("\nFAILED: test/a_test.sh"), "{text}");
}

#[test]
fn work_on_an_old_base_keeps_what_main_gained_since() {
    let f = Fixture::new();
    let w = f.workspace();
    sh(
        &w,
        "git worktree add -q -b inner .worktrees/issue-12-default
         cd .worktrees/issue-12-default
         sed -i 's/^5$/five/' lib/numbers
         echo 'gitdir: /container/path/.git/worktrees/issue-12-default' >.git",
    );
    write(&f.dir.join("seed/lib/added"), "from main\n");
    sh(&f.dir.join("seed"), "git add lib/added");
    f.move_main("sed -i 's/^1$/one/' lib/numbers");
    sh(&w, "git fetch -q origin main");
    f.history("child-timeout:develop");

    let out = f.run(&["12"]);

    assert_eq!(code(&out), 5, "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).contains("from: 1 changed files uncommitted"),
        "{}",
        stdout(&out)
    );
    let tree = f.tree();
    assert_eq!(
        sh(&tree, "git diff --name-only origin/main..HEAD"),
        "lib/numbers"
    );
    assert_eq!(sh(&tree, "cat lib/added"), "from main");
    assert_eq!(sh(&tree, "sed -n '1p;5p' lib/numbers"), "one\nfive");
}

#[test]
fn commits_in_an_inner_worktree_are_not_called_uncommitted() {
    let f = Fixture::new();
    sh(
        &f.workspace(),
        "git worktree add -q -b issue-12-default .worktrees/issue-12-default
         cd .worktrees/issue-12-default
         sed -i 's/^5$/five/' lib/numbers
         git commit -qam 'numbers: spell five'
         echo more >>lib/numbers
         echo 'gitdir: /container/path/.git/worktrees/issue-12-default' >.git",
    );
    f.history("child-timeout:develop");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("work left in the inner worktree, no gate has seen it"),
        "{text}"
    );
    assert!(text.contains("with 1 commits, in"), "{text}");
    assert!(!text.contains("never committed"), "{text}");
    assert_eq!(
        sh(&f.tree(), "git log --format=%s origin/main..HEAD"),
        "Take over the work left in a worktree of #12"
    );
    assert_eq!(sh(&f.tree(), "sed -n '5p;$p' lib/numbers"), "five\nmore");
}

#[test]
fn a_pull_request_the_cycle_left_exits_5_and_is_named() {
    let f = Fixture::new();
    f.commit_work();
    f.history_of(
        r#"{"kind":"work","issue":12,"cap":"child-timeout:develop","pr":"https://github.com/acme/acme-web/pull/9"}"#,
    );
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 5, "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("open pull request: https://github.com/acme/acme-web/pull/9"),
        "{text}"
    );
    assert!(
        text.contains("Replaces https://github.com/acme/acme-web/pull/9."),
        "{text}"
    );
    assert!(f.tree().is_dir());
}

#[test]
fn work_already_on_the_default_branch_exits_3_and_keeps_nothing() {
    let f = Fixture::new();
    f.commit_work();
    f.history("child-timeout:develop");
    f.move_main("sed -i 's/^5$/five/' lib/numbers");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 3, "{}{}", stdout(&out), stderr(&out));
    assert!(
        stderr(&out).contains("the work of #12 is already on main; nothing kept"),
        "{}",
        stderr(&out)
    );
    assert_eq!(stdout(&out), "");
    f.assert_untouched();
}

#[test]
fn a_running_cycle_or_an_unread_status_is_left_alone() {
    let f = Fixture::new();
    f.commit_work();
    f.status(&status(
        false,
        r#"{"issue":12,"since":"2026-10-17T13:00:00Z"}"#,
    ));
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 3, "{}{}", stdout(&out), stderr(&out));
    assert!(stderr(&out).contains("is running"), "{}", stderr(&out));
    f.assert_untouched();

    f.status("");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 3, "{}{}", stdout(&out), stderr(&out));
    assert!(stderr(&out).contains("does not say"), "{}", stderr(&out));
    f.assert_untouched();
}

#[test]
fn a_stop_after_the_patch_applied_keeps_nothing() {
    let f = Fixture::new();
    f.commit_work();
    f.fail_on("FAILED: test/a_test.sh: a case");
    // The takeover's own worktree gets through; the default branch's does not.
    let hook = f.checkout().join(".git/hooks/post-checkout");
    write_script(&hook, "#!/bin/bash\ncase $PWD in */main) exit 1 ;; esac\n");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 4, "{}{}", stdout(&out), stderr(&out));
    assert!(stderr(&out).contains("nothing kept"), "{}", stderr(&out));
    f.assert_untouched();
}

#[test]
fn a_failing_check_is_reported_and_the_worktree_stays() {
    let f = Fixture::new();
    f.commit_work();
    f.fail_on("FAILED: test/a_test.sh: a case");
    f.move_main("printf '#!/bin/bash\\necho it broke\\nexit 3\\n' >test/a_test.sh");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 1, "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("- test/a_test.sh: FAILED, exit 3"), "{text}");
    assert!(text.contains("  it broke"), "{text}");
    assert!(text.contains("outside: not shown,"), "{text}");
    assert!(f.tree().join("lib/numbers").is_file());
}

#[test]
fn a_missing_test_file_or_verify_is_never_a_pass() {
    let f = Fixture::new();
    f.commit_work();
    f.fail_on("FAILED: test/gone_test.sh: a case");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 1, "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).contains("- test/gone_test.sh: NOT RUN, it is not there"),
        "{}",
        stdout(&out)
    );

    let f = Fixture::new();
    f.commit_work();
    f.history("child-timeout:develop");
    f.move_main("git rm -q scripts/verify.sh");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 1, "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).contains("- scripts/verify.sh --changed: NOT RUN, it is not there"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn a_failing_file_past_the_fortieth_line_still_settles_it() {
    let f = Fixture::new();
    sh(
        &f.workspace(),
        "git checkout -q -b feature/issue-12-z
         printf '#!/bin/bash\\nexit 0\\n' >test/z_test.sh
         git add test/z_test.sh
         git commit -qm 'test: add z'
         git checkout -q main",
    );
    let mut log = String::new();
    for i in 0..45 {
        log.push_str(&format!(
            "{{\"text\":\"FAILED: test/a_test.sh: case {i}\"}}\n"
        ));
    }
    log.push_str("{\"text\":\"FAILED: test/z_test.sh: last\"}\n");
    write(&f.dir.join("host/tehas/logs/work-12-1.jsonl"), &log);
    f.history("child-timeout:develop");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 5, "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("outside: no, the change touches test/z_test.sh"),
        "{text}"
    );
    assert!(text.contains("and 6 more failing lines"), "{text}");
}

#[test]
fn a_failing_file_the_change_touches_is_not_outside() {
    let f = Fixture::new();
    sh(
        &f.workspace(),
        "git checkout -q -b feature/issue-12-numbers
         echo '# touched' >>test/a_test.sh
         git commit -qam 'test: touch it'
         git checkout -q main",
    );
    f.fail_on("FAILED: test/a_test.sh: a case");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 5, "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).contains("outside: no, the change touches test/a_test.sh"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn the_caps_and_the_named_runner_reach_the_rules() {
    let f = Fixture::new();
    f.commit_work();
    f.history("child-timeout:develop");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));

    let f = Fixture::new();
    f.commit_work();
    let out = f.run(&["12", "--ci-red-on", "runner-a"]);
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).contains("CI is red only on runner-a"),
        "{}",
        stdout(&out)
    );

    let f = Fixture::new();
    f.commit_work();
    f.history("review-incomplete");
    write(
        &f.dir.join("host/tehas/logs/work-12-1.jsonl"),
        "{\"text\":\"write ENOSPC: no space left\"}\n",
    );
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 0, "{}{}", stdout(&out), stderr(&out));
    assert!(
        stdout(&out).contains("a review lane ran out"),
        "{}",
        stdout(&out)
    );
}

#[test]
fn a_host_that_does_not_answer_or_holds_nothing_exits_3() {
    let f = Fixture::new();
    write(&f.dir.join("host-down"), "");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 3);
    assert!(
        stderr(&out).contains("no route to host"),
        "{}",
        stderr(&out)
    );
    f.assert_untouched();

    let f = Fixture::new();
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 3);
    assert!(
        stderr(&out).contains("no work found for #12"),
        "{}",
        stderr(&out)
    );
    f.assert_untouched();

    let f = Fixture::new();
    let out = f.run(&["13"]);
    assert_eq!(code(&out), 3);
    assert!(
        stderr(&out).contains("no kept workspace for #13"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn a_checkout_of_another_repository_or_none_is_refused_with_78() {
    let f = Fixture::new();
    f.commit_work();
    sh(
        &f.checkout(),
        "git remote set-url origin https://github.com/acme/other.git",
    );
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 78);
    assert!(stderr(&out).contains("acme/other"), "{}", stderr(&out));

    let out = f.run_in(&f.dir, &["12"]);
    assert_eq!(code(&out), 78);
}

#[test]
fn a_branch_or_path_already_taken_exits_4_and_is_left_alone() {
    let f = Fixture::new();
    f.commit_work();
    sh(&f.checkout(), "git branch takeover/issue-12");
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 4);
    assert!(stderr(&out).contains("already exists"), "{}", stderr(&out));

    let f = Fixture::new();
    f.commit_work();
    std::fs::create_dir(f.tree()).unwrap();
    let out = f.run(&["12"]);
    assert_eq!(code(&out), 4);
    assert!(f.tree().is_dir());
}

#[test]
fn a_missing_ssh_setting_exits_78_before_anything_runs() {
    let f = Fixture::new();
    let out = Command::new(env!("CARGO_BIN_EXE_industry-millwright"))
        .args(["takeover", "--repo", "acme/acme-web", "12"])
        .current_dir(f.checkout())
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", f.dir.join("bin").display()),
        )
        .env_remove("MW_SSH_HOST")
        .env("MW_SSH_USER", "boss")
        .output()
        .unwrap();
    assert_eq!(code(&out), 78);
    assert!(stderr(&out).contains("MW_SSH_HOST"), "{}", stderr(&out));
    assert!(!f.dir.join("ssh.args").exists());
}

#[test]
fn bad_arguments_exit_64() {
    let bin = env!("CARGO_BIN_EXE_industry-millwright");
    for args in [
        vec!["takeover"],
        vec!["takeover", "--repo", "acme/acme-web"],
        vec!["takeover", "--repo", "acme/acme-web", "x"],
        vec!["takeover", "--repo", "nope", "12"],
        vec!["takeover", "--repo", "acme/acme-web", "12", "--ci-red-on"],
        vec![
            "takeover",
            "--repo",
            "acme/acme-web",
            "12",
            "--ci-red-on",
            "",
        ],
        vec![
            "takeover",
            "--repo",
            "acme/acme-web",
            "12",
            "--ci-red-on",
            " ",
        ],
        vec!["takeover", "--repo", "acme/acme-web", "12", "--force"],
        vec![
            "overlap",
            "--repo",
            "acme/acme-web",
            "12",
            "--ci-red-on",
            "r",
        ],
    ] {
        let out = Command::new(bin).args(&args).output().unwrap();
        assert_eq!(code(&out), 64, "{args:?}");
    }
}

#[test]
fn the_check_bound_is_whole_seconds_in_range_or_an_error() {
    assert_eq!(check_bound(None), Ok(CHECK_BOUND));
    assert_eq!(check_bound(Some("90")), Ok(Duration::from_secs(90)));
    assert_eq!(check_bound(Some("14400")), Ok(Duration::from_secs(14_400)));
    for bad in ["0", "14401", "-1", "1.5", "30s", " 30"] {
        assert!(check_bound(Some(bad)).is_err(), "{bad}");
    }
}

#[test]
fn a_bad_check_bound_stops_before_the_host_is_asked() {
    let f = Fixture::new();
    let out = f
        .command_in(&f.checkout(), &["12"])
        .env("MW_TAKEOVER_CHECK_SECONDS", "forever")
        .output()
        .unwrap();
    assert_eq!(code(&out), 78, "{}{}", stdout(&out), stderr(&out));
    assert!(
        stderr(&out).contains("MW_TAKEOVER_CHECK_SECONDS"),
        "{}",
        stderr(&out)
    );
    assert!(!f.dir.join("ssh.args").exists(), "ssh ran");
    f.assert_untouched();
}

/// Running, and not a zombie waiting for its parent.
fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| {
            s.rsplit_once(')')
                .map(|(_, rest)| rest.trim_start().chars().next())
        })
        .flatten()
        .is_some_and(|state| state != 'Z')
}

#[test]
fn a_check_past_its_bound_fails_with_all_it_started_killed_and_the_worktree_kept() {
    let f = Fixture::new();
    f.commit_work();
    f.fail_on("FAILED: test/a_test.sh: a case");
    // The gate starts a child that holds its output open, then hangs itself.
    let pids = f.dir.join("verify.pids");
    write(
        &f.dir.join("seed/scripts/verify.sh"),
        &format!(
            "#!/bin/bash\nsleep 60 &\necho \"$! $$\" >'{}'\necho 'gate started'\nsleep 60\n",
            pids.display()
        ),
    );
    f.move_main("true");
    let start = Instant::now();
    let out = f
        .command_in(&f.checkout(), &["12"])
        .env("MW_TAKEOVER_CHECK_SECONDS", "1")
        .output()
        .unwrap();
    assert!(
        start.elapsed() < Duration::from_secs(45),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(code(&out), 1, "{}{}", stdout(&out), stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("scripts/verify.sh --changed: FAILED, timed out after 1s"),
        "{text}"
    );
    assert!(text.contains("gate started"), "{text}");
    assert!(
        f.tree().join("lib/numbers").is_file(),
        "the worktree is kept"
    );
    let pids = std::fs::read_to_string(&pids).unwrap();
    for pid in pids.split_whitespace() {
        let pid: u32 = pid.parse().unwrap();
        let gone = Instant::now();
        // A killed process outside the call's reach is reaped by init, soon
        // but not at once.
        while alive(pid) {
            assert!(gone.elapsed() < Duration::from_secs(10), "{pid} still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
