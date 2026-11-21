//! The commit and push of the tags a rollout moved, from the laptop's own
//! settings checkout. Every test calls `push_moved` directly. The fake
//! answers a line nobody stubbed with exit 0 and nothing printed, so every
//! case stubs `gh auth token` itself.

use crate::common;

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use common::Host;
use fleet::push::{ASKPASS, MovedFactory, PushError, PushOutcome, branch, push_moved};
use fleet::run::{Output, Runner, System};
use settings::edit::retag;
use settings::factory_file;
use testing::TestDir;

const TOKEN: &str = "gho_fleettesttoken0123456789";
const URL: &str = "https://github.com/example-org/industry-settings.git";

/// 2025-11-06 12:02 UTC.
fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_762_430_520)
}

const BRANCH: &str = "industry-fleet/tehas/20251106-1202";

fn moved(factory: &str, from: &str, to: &str) -> MovedFactory {
    MovedFactory {
        factory: factory.to_owned(),
        from_tag: from.to_owned(),
        to_tag: to.to_owned(),
        moved: true,
    }
}

fn factory_toml(tag: &str) -> String {
    format!("tag = \"{tag}\"\npool = \"slow\"\nsize = \"small\"\n\n[workshop]\ntickets = true\n")
}

/// A checkout on disk with these factories at these tags. Its git is the
/// fake's, so only the files are real.
fn checkout(dir: &Path, factories: &[(&str, &str)]) -> PathBuf {
    let ck = dir.join("settings");
    for (name, tag) in factories {
        let file = ck.join(factory_file(name));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, factory_toml(tag)).unwrap();
    }
    ck
}

/// A fake whose checkout is level with origin and clean, holding `token`.
fn level(ck: &Path, token: &str) -> Host {
    let h = Host::default();
    let c = ck.display();
    h.answer("gh auth token", 0, &format!("{token}\n"));
    h.answer(&format!("git -C {c} remote get-url origin"), 0, URL);
    h.answer(
        &format!("git -C {c} symbolic-ref --short HEAD"),
        0,
        "main\n",
    );
    h.answer(&format!("git -C {c} status --porcelain"), 0, "");
    h.answer(&format!("git -C {c} rev-list"), 0, "0\t0\n");
    h
}

/// Every file under `dir`, read whole.
fn files_under(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files_under(&p));
        } else if let Ok(b) = std::fs::read(&p) {
            out.push((p, b));
        }
    }
    out
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

/// The token is in no call line, no argument, no environment value but
/// none at all (the askpass path holds no token either), and no file.
fn assert_token_nowhere(h: &Host, dirs: &[&Path]) {
    for c in h.calls.borrow().iter() {
        assert!(!c.contains(TOKEN), "a call line holds the token: {c}");
    }
    for (p, args) in h.argvs.borrow().iter() {
        assert!(args.iter().chain([p]).all(|a| !a.contains(TOKEN)));
    }
    for (l, env) in h.envs.borrow().iter() {
        for (k, v) in env {
            assert!(!v.contains(TOKEN), "{k} for {l} holds the token");
        }
    }
    for d in dirs {
        for (p, b) in files_under(d) {
            assert!(!holds(&b, TOKEN), "{} holds the token", p.display());
        }
    }
}

fn git_calls(h: &Host) -> Vec<Vec<String>> {
    h.argvs
        .borrow()
        .iter()
        .filter(|(p, _)| p == "git")
        .map(|(_, a)| a.clone())
        .collect()
}

#[test]
fn the_branch_is_named_for_the_industry_and_the_minute_in_utc() {
    assert_eq!(branch("tehas", now()), BRANCH);
    assert_eq!(
        branch("tehas", UNIX_EPOCH + Duration::from_secs(951_785_999)),
        "industry-fleet/tehas/20000229-0059"
    );
    assert_eq!(
        branch("tehas", UNIX_EPOCH),
        "industry-fleet/tehas/19700101-0000"
    );
    assert_eq!(branch("tehas", now()), branch("tehas", now()));
}

#[test]
fn a_rollout_that_moved_nothing_runs_nothing_and_says_so() {
    for list in [
        vec![],
        vec![
            moved("alpha", "v0.9.0", "v0.9.0"),
            MovedFactory {
                moved: false,
                ..moved("beta", "v0.9.0", "v0.9.1")
            },
        ],
    ] {
        let h = Host::default();
        let out = push_moved(&h, Path::new("/nonexistent"), "tehas", &list, now()).unwrap();
        assert_eq!(out, PushOutcome::NothingMoved);
        assert_eq!(out.code(), 0);
        assert!(
            out.message().contains("no factory moved"),
            "{}",
            out.message()
        );
        assert!(h.calls.borrow().is_empty(), "{:?}", h.calls.borrow());
    }
}

#[test]
fn the_moved_tags_go_in_one_commit_on_one_new_branch() {
    let dir = TestDir::new("fleet-push-moved");
    let ck = checkout(
        &dir,
        &[("alpha", "v0.9.0"), ("beta", "v0.9.0"), ("gamma", "v0.9.0")],
    );
    let h = level(&ck, TOKEN);
    let list = [
        moved("alpha", "v0.9.0", "v0.9.1"),
        moved("beta", "v0.9.0", "v0.9.0"),
        MovedFactory {
            moved: false,
            ..moved("gamma", "v0.9.0", "v0.9.1")
        },
    ];
    let out = push_moved(&h, &ck, "tehas", &list, now()).unwrap();
    assert_eq!(
        out,
        PushOutcome::Pushed {
            branch: BRANCH.to_owned(),
            commits: vec![list[0].clone()],
        }
    );
    assert_eq!(out.code(), 0);

    let c = ck.display().to_string();
    let lines: Vec<String> = h.calls.borrow().clone();
    let want = [
        "gh auth token".to_owned(),
        format!("git -C {c} remote get-url origin"),
        format!("git -C {c} symbolic-ref --short HEAD"),
        format!("git -C {c} -c credential.helper= fetch --quiet origin main"),
        format!("git -C {c} status --porcelain -- factories/alpha/factory.toml"),
        format!("git -C {c} diff --cached --quiet"),
        format!("git -C {c} rev-list --left-right --count HEAD...origin/main"),
        format!("git -C {c} switch --quiet -c {BRANCH}"),
        format!("git -C {c} add -- factories/alpha/factory.toml"),
    ];
    assert_eq!(lines[..want.len()], want);
    assert!(lines[want.len()].starts_with(&format!("git -C {c} commit --quiet -m ")));
    // The commit names its files, so nothing else in the index goes in.
    let commit: Vec<Vec<String>> = git_calls(&h)
        .into_iter()
        .filter(|a| a.get(2).map(String::as_str) == Some("commit"))
        .collect();
    assert_eq!(commit.len(), 1);
    assert_eq!(
        commit[0][commit[0].len() - 2..],
        ["--".to_owned(), "factories/alpha/factory.toml".to_owned()]
    );
    assert_eq!(
        lines[want.len() + 1..],
        [
            format!("git -C {c} switch --quiet main"),
            format!(
                "git -C {c} -c credential.helper= push --quiet origin refs/heads/{BRANCH}:refs/heads/{BRANCH}"
            ),
        ]
    );

    // Only the factory that moved to a new tag is added, and only its file
    // changed.
    let add: Vec<Vec<String>> = git_calls(&h)
        .into_iter()
        .filter(|a| a.get(2).map(String::as_str) == Some("add"))
        .collect();
    assert_eq!(
        add,
        [vec![
            "-C".to_owned(),
            c.clone(),
            "add".to_owned(),
            "--".to_owned(),
            "factories/alpha/factory.toml".to_owned(),
        ]]
    );
    let read = |n: &str| std::fs::read_to_string(ck.join(factory_file(n))).unwrap();
    assert_eq!(read("alpha"), factory_toml("v0.9.1"));
    assert_eq!(read("beta"), factory_toml("v0.9.0"));
    assert_eq!(read("gamma"), factory_toml("v0.9.0"));
    assert_token_nowhere(&h, &[&dir]);
}

#[test]
fn every_git_call_is_on_the_laptop_checkout_and_the_remote_ones_carry_askpass() {
    let dir = TestDir::new("fleet-push-dash-c");
    let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
    let h = level(&ck, TOKEN);
    push_moved(
        &h,
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap();

    let c = ck.display().to_string();
    let git = git_calls(&h);
    assert!(!git.is_empty());
    for a in &git {
        assert_eq!(a[..2], ["-C".to_owned(), c.clone()], "{a:?}");
    }
    // The commands that talk to origin are the fetch and the push, and
    // nothing else; each has GIT_ASKPASS and no credential helper of the
    // laptop's.
    let remote: Vec<_> = h
        .envs
        .borrow()
        .iter()
        .filter(|(l, _)| l.starts_with("git "))
        .cloned()
        .collect();
    assert_eq!(remote.len(), 2, "{remote:?}");
    assert!(remote[0].0.contains(" fetch "));
    assert!(remote[1].0.contains(" push "));
    for (l, env) in &remote {
        assert!(env.iter().any(|(k, _)| k == "GIT_ASKPASS"), "{l}: {env:?}");
        assert!(l.contains("-c credential.helper= "), "{l}");
    }
    // No program but git and gh runs: no ssh, nothing on a host.
    for (p, _) in h.argvs.borrow().iter() {
        assert!(p == "git" || p == "gh", "{p} ran");
    }
}

#[test]
fn the_credential_is_read_once_from_gh_auth_token_and_from_nothing_else() {
    let dir = TestDir::new("fleet-push-token");
    let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
    let h = level(&ck, TOKEN);
    push_moved(
        &h,
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap();

    let gh: Vec<String> = h
        .calls
        .borrow()
        .iter()
        .filter(|c| c.starts_with("gh "))
        .cloned()
        .collect();
    assert_eq!(gh, ["gh auth token"]);
    assert!(h.env_of("gh auth token").is_some(), "read through ask_env");
    for c in h.calls.borrow().iter() {
        for banned in [
            "systemd-creds",
            "curl",
            "access_tokens",
            "credstore",
            "secrets",
        ] {
            assert!(!c.contains(banned), "{c}");
        }
    }
    assert_token_nowhere(&h, &[&dir]);
}

/// The fake, and a look at the askpass script while git would run it.
struct Watching {
    host: Host,
    seen: std::cell::RefCell<Vec<PathBuf>>,
}

impl Watching {
    fn look(&self, env: &[(String, String)]) {
        let Some((_, path)) = env.iter().find(|(k, _)| k == "GIT_ASKPASS") else {
            return;
        };
        let path = PathBuf::from(path);
        let script = std::fs::read_to_string(&path).unwrap();
        assert_eq!(script, ASKPASS);
        assert!(!script.contains(TOKEN));
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o700, "only its owner reads or runs it");
        let parent = path.parent().unwrap();
        assert_eq!(mode(parent), 0o700);
        assert!(parent.starts_with(std::env::temp_dir()));
        self.seen.borrow_mut().push(path);
    }
}

impl Runner for Watching {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.host.ask(program, args)
    }
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.host.run(program, args)
    }
    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        self.host.input(program, args, stdin)
    }
    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        self.look(env);
        self.host.ask_env(program, args, env)
    }
}

#[test]
fn the_askpass_script_lives_in_the_run_s_private_directory_and_goes_with_it() {
    let dir = TestDir::new("fleet-push-askpass");
    let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
    let w = Watching {
        host: level(&ck, TOKEN),
        seen: Default::default(),
    };
    push_moved(
        &w,
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap();
    let seen = w.seen.borrow();
    assert_eq!(seen.len(), 2, "the fetch and the push");
    assert_eq!(seen[0], seen[1]);
    assert!(!seen[0].exists());
    assert!(!seen[0].parent().unwrap().exists());
    assert_token_nowhere(&w.host, &[&dir]);
}

#[test]
fn no_token_refuses_before_any_git_and_names_it() {
    for (status, stdout) in [
        (0, ""),
        (0, "  \n"),
        (1, ""),
        (4, TOKEN),
        (0, "two words\n"),
        (0, "tok\u{e9}n\n"),
    ] {
        let dir = TestDir::new("fleet-push-no-token");
        let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
        let h = level(&ck, TOKEN);
        h.answer("gh auth token", status, stdout);
        let e = push_moved(
            &h,
            &ck,
            "tehas",
            &[moved("alpha", "v0.9.0", "v0.9.1")],
            now(),
        )
        .unwrap_err();
        assert!(
            matches!(e, PushError::NoCredential(_)),
            "{status} {stdout:?}: {e:?}"
        );
        assert_eq!(e.code(), 78);
        assert!(e.message().contains("gh auth token"), "{}", e.message());
        assert!(h.ran("gh auth token"), "the read was made");
        assert!(!h.ran("git"), "{:?}", h.calls.borrow());
        assert_eq!(h.calls.borrow().len(), 1);
        assert_eq!(
            std::fs::read_to_string(ck.join(factory_file("alpha"))).unwrap(),
            factory_toml("v0.9.0")
        );
    }
}

/// The refusal touched nothing: no branch, no commit, no push, no ssh.
fn assert_refused_before_changing(h: &Host, ck: &Path) {
    for c in h.calls.borrow().iter() {
        for word in [" switch ", " add ", " commit ", " push "] {
            assert!(!c.contains(word), "{c}");
        }
        assert!(!c.starts_with("ssh"), "{c}");
    }
    assert_eq!(
        std::fs::read_to_string(ck.join(factory_file("alpha"))).unwrap(),
        factory_toml("v0.9.0")
    );
}

#[test]
fn a_dirty_factory_file_refuses_naming_it() {
    let dir = TestDir::new("fleet-push-dirty");
    let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
    let h = level(&ck, TOKEN);
    h.answer(
        &format!("git -C {} status --porcelain", ck.display()),
        0,
        " M factories/alpha/factory.toml\n",
    );
    let e = push_moved(
        &h,
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap_err();
    assert!(matches!(e, PushError::CheckoutNotClean(_)), "{e:?}");
    assert_eq!(e.code(), 78);
    assert!(
        e.message().contains("factories/alpha/factory.toml"),
        "{}",
        e.message()
    );
    // The fetch came first, so the check was against a fresh origin.
    let fetch = h.calls.borrow().iter().position(|c| c.contains(" fetch "));
    let status = h.calls.borrow().iter().position(|c| c.contains(" status "));
    assert!(fetch.unwrap() < status.unwrap());
    assert_eq!(
        h.count(&format!(
            "git -C {} -c credential.helper= fetch",
            ck.display()
        )),
        1
    );
    assert_refused_before_changing(&h, &ck);
}

#[test]
fn a_checkout_behind_or_ahead_of_origin_refuses() {
    for (counts, word) in [("0\t3\n", "behind origin/main"), ("2\t0\n", "not level")] {
        let dir = TestDir::new("fleet-push-behind");
        let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
        let h = level(&ck, TOKEN);
        h.answer(&format!("git -C {} rev-list", ck.display()), 0, counts);
        let e = push_moved(
            &h,
            &ck,
            "tehas",
            &[moved("alpha", "v0.9.0", "v0.9.1")],
            now(),
        )
        .unwrap_err();
        assert!(matches!(e, PushError::CheckoutNotClean(_)), "{e:?}");
        assert_eq!(e.code(), 78);
        assert!(e.message().contains(word), "{}", e.message());
        assert_refused_before_changing(&h, &ck);
    }
}

#[test]
fn a_checkout_with_no_origin_refuses_naming_it_and_fetches_nothing() {
    let dir = TestDir::new("fleet-push-no-origin");
    let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
    let h = level(&ck, TOKEN);
    h.answer(
        &format!("git -C {} remote get-url origin", ck.display()),
        2,
        "",
    );
    let e = push_moved(
        &h,
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap_err();
    assert!(matches!(e, PushError::CheckoutNotClean(_)), "{e:?}");
    assert_eq!(e.code(), 78);
    assert!(e.message().contains("origin"), "{}", e.message());
    assert!(!h.calls.borrow().iter().any(|c| c.contains(" fetch ")));
    assert!(
        !h.calls
            .borrow()
            .iter()
            .any(|c| c.contains(" remote add") || c.contains(" set-url"))
    );
    assert_refused_before_changing(&h, &ck);
}

#[test]
fn a_record_that_does_not_match_the_file_refuses_before_any_write() {
    let dir = TestDir::new("fleet-push-mismatch");
    let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
    let h = level(&ck, TOKEN);
    let e = push_moved(
        &h,
        &ck,
        "tehas",
        &[moved("alpha", "v0.8.0", "v0.9.1")],
        now(),
    )
    .unwrap_err();
    assert!(matches!(e, PushError::CheckoutNotClean(_)), "{e:?}");
    assert!(
        e.message().contains("factories/alpha/factory.toml"),
        "{}",
        e.message()
    );
    assert_refused_before_changing(&h, &ck);
}

#[test]
fn a_failed_push_exits_1_and_names_the_local_branch() {
    let dir = TestDir::new("fleet-push-fails");
    let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
    let h = level(&ck, TOKEN);
    h.answer_containing(" push ", 1, "");
    let e = push_moved(
        &h,
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap_err();
    assert!(matches!(e, PushError::Push(_)), "{e:?}");
    assert_eq!(e.code(), 1);
    assert!(e.message().contains(BRANCH), "{}", e.message());
    // The failed run left alpha's file at v0.9.1, as a real one would.
    let e = {
        let h = level(&ck, TOKEN);
        h.answer_containing(" fetch ", 128, "");
        push_moved(
            &h,
            &ck,
            "tehas",
            &[moved("alpha", "v0.9.1", "v0.9.2")],
            now(),
        )
        .unwrap_err()
    };
    assert!(matches!(e, PushError::Git(_)), "{e:?}");
    assert_eq!(e.code(), 1);
}

#[test]
fn retag_changes_the_top_level_tag_only() {
    let text = factory_toml("v0.9.0");
    assert_eq!(
        retag(&text, "v0.9.0", "v1.0.0").unwrap(),
        factory_toml("v1.0.0")
    );
    assert!(retag(&text, "v0.8.0", "v1.0.0").is_err());
    assert!(retag("pool = \"slow\"\n", "v0.9.0", "v1.0.0").is_err());
    let twice = "tag = \"v0.9.0\"\ntag = \"v0.9.0\"\n";
    assert!(retag(twice, "v0.9.0", "v1.0.0").is_err());
    // A `tag` inside a table is some other setting's.
    let nested = "tag = \"v0.9.0\"\n[release]\ntag = \"other\"\n";
    assert_eq!(
        retag(nested, "v0.9.0", "v1.0.0").unwrap(),
        "tag = \"v1.0.0\"\n[release]\ntag = \"other\"\n"
    );
}

/// Real git with an environment of the fixture's own, and `gh` answered by
/// the fake: the token never goes through a script or a file.
struct RealGit {
    gh: Host,
    env: Vec<(String, String)>,
    /// When set, a file of this checkout is staged right after the fleet's
    /// own `git add`, past the pre-flight, to show the commit's pathspec
    /// keeps it out.
    stage_after_add: Option<PathBuf>,
}

impl RealGit {
    fn env(&self, more: &[(String, String)]) -> Vec<(String, String)> {
        let mut all = self.env.clone();
        all.extend_from_slice(more);
        all
    }
}

impl Runner for RealGit {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask_env(program, args, &[])
    }
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask_env(program, args, &[])
    }
    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        assert_ne!(program, "gh");
        System.input(program, args, stdin)
    }
    fn ask_env(
        &self,
        program: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> io::Result<Output> {
        if program == "gh" {
            return self.gh.ask_env(program, args, env);
        }
        assert_eq!(program, "git", "only git runs for real");
        let out = System.ask_env(program, args, &self.env(env))?;
        if let Some(ck) = &self.stage_after_add
            && args.get(2).map(String::as_str) == Some("add")
        {
            std::fs::write(ck.join("other"), "not the fleet's\n").unwrap();
            git(ck, &self.env, &["add", "other"]);
        }
        Ok(out)
    }
}

fn git(dir: &Path, env: &[(String, String)], args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
}

/// A bare origin and the laptop's clone of it, with an identity and a
/// home of their own, so no developer's configuration or credential is in
/// play and nothing leaves the machine.
struct Fixture {
    dir: TestDir,
    env: Vec<(String, String)>,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let dir = TestDir::new(name);
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        // Should git ask for a credential, this answers nothing and fails.
        let refuse = dir.join("no-credential");
        testing::write_exe(&refuse, "#!/bin/sh\nexit 1\n");
        let pair = |k: &str, v: &str| (k.to_owned(), v.to_owned());
        let env = vec![
            pair("HOME", &home.display().to_string()),
            pair(
                "XDG_CONFIG_HOME",
                &home.join(".config").display().to_string(),
            ),
            pair("GIT_CONFIG_NOSYSTEM", "1"),
            pair("GIT_CONFIG_GLOBAL", "/dev/null"),
            pair("GIT_AUTHOR_NAME", "Test"),
            pair("GIT_AUTHOR_EMAIL", "test@example.org"),
            pair("GIT_COMMITTER_NAME", "Test"),
            pair("GIT_COMMITTER_EMAIL", "test@example.org"),
            pair("GIT_ASKPASS", &refuse.display().to_string()),
            pair("GIT_TERMINAL_PROMPT", "0"),
        ];
        let f = Fixture { dir, env };
        git(
            &f.dir,
            &f.env,
            &["init", "--quiet", "--bare", "-b", "main", "origin.git"],
        );
        git(
            &f.dir,
            &f.env,
            &["clone", "--quiet", "origin.git", "settings"],
        );
        let ck = f.checkout();
        git(&ck, &f.env, &["config", "user.name", "Test"]);
        git(&ck, &f.env, &["config", "user.email", "test@example.org"]);
        git(&ck, &f.env, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        for (n, t) in [("alpha", "v0.9.0"), ("beta", "v0.9.0")] {
            let file = ck.join(factory_file(n));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, factory_toml(t)).unwrap();
        }
        git(&ck, &f.env, &["add", "."]);
        git(&ck, &f.env, &["commit", "--quiet", "-m", "seed"]);
        git(&ck, &f.env, &["push", "--quiet", "origin", "main"]);
        f
    }

    fn checkout(&self) -> PathBuf {
        self.dir.join("settings")
    }

    fn origin(&self) -> PathBuf {
        self.dir.join("origin.git")
    }

    fn runner(&self) -> RealGit {
        let gh = Host::default();
        gh.answer("gh auth token", 0, &format!("{TOKEN}\n"));
        RealGit {
            gh,
            env: self.env.clone(),
            stage_after_add: None,
        }
    }

    fn refs(&self) -> String {
        git(
            &self.origin(),
            &self.env,
            &["for-each-ref", "--format=%(refname) %(objectname)"],
        )
    }
}

#[test]
fn real_git_commits_and_pushes_to_a_bare_origin_with_no_network_or_credential() {
    let f = Fixture::new("fleet-push-real");
    let r = f.runner();
    let before = f.refs();
    let list = [
        moved("alpha", "v0.9.0", "v0.9.1"),
        moved("beta", "v0.9.0", "v0.9.0"),
    ];
    let out = push_moved(&r, &f.checkout(), "tehas", &list, now()).unwrap();
    assert_eq!(
        out,
        PushOutcome::Pushed {
            branch: BRANCH.to_owned(),
            commits: vec![list[0].clone()],
        }
    );

    let after = f.refs();
    let main = before.lines().next().unwrap();
    assert!(after.contains(main), "main is as it was: {after}");
    let new: Vec<&str> = after.lines().filter(|l| !before.contains(l)).collect();
    assert_eq!(new.len(), 1, "{after}");
    assert!(
        new[0].starts_with(&format!("refs/heads/{BRANCH} ")),
        "{after}"
    );

    let o = f.origin();
    assert_eq!(
        git(
            &o,
            &f.env,
            &["rev-list", "--count", &format!("main..{BRANCH}")]
        ),
        "1"
    );
    assert_eq!(
        git(&o, &f.env, &["diff", "--name-only", "main", BRANCH]),
        "factories/alpha/factory.toml"
    );
    assert_eq!(
        git(
            &o,
            &f.env,
            &["show", &format!("{BRANCH}:factories/alpha/factory.toml")]
        ),
        factory_toml("v0.9.1").trim_end()
    );
    let message = git(&o, &f.env, &["log", "-1", "--format=%B", BRANCH]);
    assert!(message.contains("alpha: v0.9.0 to v0.9.1"), "{message}");
    assert!(!message.contains("beta"), "{message}");

    // The checkout is back on main, as origin has it, and clean.
    let ck = f.checkout();
    assert_eq!(
        git(&ck, &f.env, &["symbolic-ref", "--short", "HEAD"]),
        "main"
    );
    assert_eq!(git(&ck, &f.env, &["status", "--porcelain"]), "");
    assert_token_nowhere(&r.gh, &[&f.dir]);
}

#[test]
fn real_git_refuses_a_dirty_file_and_a_checkout_behind_origin() {
    let f = Fixture::new("fleet-push-real-dirty");
    let ck = f.checkout();
    std::fs::write(
        ck.join(factory_file("alpha")),
        factory_toml("v0.9.0") + "# edit\n",
    )
    .unwrap();
    let before = f.refs();
    let e = push_moved(
        &f.runner(),
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap_err();
    assert!(
        e.message().contains("factories/alpha/factory.toml"),
        "{e:?}"
    );
    assert_eq!(f.refs(), before);

    // Put back, then origin moves on from another clone.
    git(&ck, &f.env, &["checkout", "--", "."]);
    git(&f.dir, &f.env, &["clone", "--quiet", "origin.git", "other"]);
    let other = f.dir.join("other");
    std::fs::write(other.join("README"), "moved on\n").unwrap();
    git(&other, &f.env, &["add", "README"]);
    git(&other, &f.env, &["commit", "--quiet", "-m", "moved on"]);
    git(&other, &f.env, &["push", "--quiet", "origin", "main"]);
    let before = f.refs();
    let e = push_moved(
        &f.runner(),
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap_err();
    assert!(e.message().contains("behind origin/main"), "{e:?}");
    assert_eq!(e.code(), 78);
    assert_eq!(f.refs(), before);
}

#[test]
fn a_staged_change_in_another_file_refuses() {
    let dir = TestDir::new("fleet-push-staged");
    let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
    let h = level(&ck, TOKEN);
    h.answer(
        &format!("git -C {} diff --cached --quiet", ck.display()),
        1,
        "",
    );
    let e = push_moved(
        &h,
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap_err();
    assert!(matches!(e, PushError::CheckoutNotClean(_)), "{e:?}");
    assert_eq!(e.code(), 78);
    assert!(e.message().contains("staged"), "{}", e.message());
    assert_refused_before_changing(&h, &ck);
}

#[test]
fn a_failing_index_check_is_a_git_error() {
    let dir = TestDir::new("fleet-push-staged-fail");
    let ck = checkout(&dir, &[("alpha", "v0.9.0")]);
    let h = level(&ck, TOKEN);
    h.answer(
        &format!("git -C {} diff --cached --quiet", ck.display()),
        128,
        "",
    );
    let e = push_moved(
        &h,
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap_err();
    assert!(matches!(e, PushError::Git(_)), "{e:?}");
    assert_refused_before_changing(&h, &ck);
}

#[test]
fn real_git_refuses_a_staged_change_in_another_file() {
    let f = Fixture::new("fleet-push-real-staged");
    let ck = f.checkout();
    std::fs::write(ck.join("other"), "not the fleet's\n").unwrap();
    git(&ck, &f.env, &["add", "other"]);
    let before = f.refs();
    let e = push_moved(
        &f.runner(),
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap_err();
    assert!(matches!(e, PushError::CheckoutNotClean(_)), "{e:?}");
    assert!(e.message().contains("staged"), "{}", e.message());
    assert_eq!(f.refs(), before);
    // The staged change is still staged, on main, and nothing else moved.
    assert_eq!(
        git(&ck, &f.env, &["symbolic-ref", "--short", "HEAD"]),
        "main"
    );
    assert_eq!(git(&ck, &f.env, &["status", "--porcelain"]), "A  other");
    assert_eq!(
        std::fs::read_to_string(ck.join(factory_file("alpha"))).unwrap(),
        factory_toml("v0.9.0")
    );
}

#[test]
fn real_git_keeps_a_file_staged_past_the_pre_flight_out_of_the_commit() {
    let f = Fixture::new("fleet-push-real-pathspec");
    let ck = f.checkout();
    let r = RealGit {
        stage_after_add: Some(ck.clone()),
        ..f.runner()
    };
    let out = push_moved(
        &r,
        &ck,
        "tehas",
        &[moved("alpha", "v0.9.0", "v0.9.1")],
        now(),
    )
    .unwrap();
    assert_eq!(out.code(), 0);
    let o = f.origin();
    assert_eq!(
        git(&o, &f.env, &["diff", "--name-only", "main", BRANCH]),
        "factories/alpha/factory.toml"
    );
    // The other change is the developer's still: staged, not committed.
    assert_eq!(git(&ck, &f.env, &["status", "--porcelain"]), "A  other");
}
