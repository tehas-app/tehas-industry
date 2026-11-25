use crate::common;

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use testing::TestDir;
use wizard::Secret;
use wizard::tools::Checkout;

fn dir(name: &str) -> TestDir {
    TestDir::new(&format!("wizard-checkout-{name}"))
}

/// A `git` that records its arguments and what the askpass program says.
fn fake_git(d: &Path, log: &Path) -> String {
    let p = d.join("git");
    let body = format!(
        "#!/bin/sh\n\
         {{\n\
         echo \"ARGS $*\"\n\
         echo \"ASKPASS $GIT_ASKPASS\"\n\
         echo \"USER $(\"$GIT_ASKPASS\" 'Username for x: ')\"\n\
         echo \"PASS $(\"$GIT_ASKPASS\" 'Password for x: ')\"\n\
         }} >> '{}'\n\
         for a; do last=$a; done\n\
         case \"$*\" in *clone*) mkdir -p \"$last/.git\" ;; esac\n",
        log.display()
    );
    common::write_script(&p, &body);
    p.to_string_lossy().into_owned()
}

#[tokio::test]
async fn the_token_is_not_in_git_arguments() {
    let d = dir("args");
    let log = d.join("log");
    let root = d.join("checkout");
    let c = Checkout::at(&root, "acme/app")
        .with_git(&fake_git(&d, &log))
        .with_gap(Duration::ZERO);
    let token = Secret::new("ghs_secret_token");

    c.refresh(&token).await.unwrap();
    c.refresh(&token).await.unwrap();

    let seen = fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = seen.lines().filter(|l| l.starts_with("ARGS ")).collect();
    assert_eq!(args.len(), 3, "{seen}");
    assert!(args[0].contains("clone --depth 1 https://github.com/acme/app.git"));
    assert!(args[1].contains("fetch --depth 1 origin"));
    assert!(args[2].contains("reset --hard origin/HEAD"));
    assert!(args.iter().all(|a| !a.contains("ghs_secret_token")));
    // The token did reach git, through the askpass program.
    assert!(seen.contains("PASS ghs_secret_token"));
    assert!(seen.contains("USER x-access-token"));
    // And nothing of it is left behind.
    for l in seen.lines().filter_map(|l| l.strip_prefix("ASKPASS ")) {
        assert!(!Path::new(l).exists());
        assert!(!Path::new(l).parent().unwrap().exists());
    }
}

#[tokio::test]
async fn a_refresh_within_ten_minutes_runs_nothing() {
    let d = dir("gap");
    let log = d.join("log");
    let c = Checkout::at(&d.join("checkout"), "acme/app").with_git(&fake_git(&d, &log));
    let token = Secret::new("t");
    c.refresh(&token).await.unwrap();
    c.refresh(&token).await.unwrap();
    assert_eq!(
        fs::read_to_string(&log).unwrap().matches("ARGS ").count(),
        1
    );
}

#[tokio::test]
async fn a_failed_refresh_is_an_error_without_the_token_and_is_tried_again() {
    let d = dir("fail");
    let git = d.join("git");
    let log = d.join("log");
    common::write_script(
        &git,
        &format!(
            "#!/bin/sh\necho \"$GIT_ASKPASS\" >> '{}'\nexit 1\n",
            log.display()
        ),
    );
    let c = Checkout::at(&d.join("checkout"), "acme/app").with_git(git.to_str().unwrap());
    let token = Secret::new("ghs_secret_token");
    let e = c.refresh(&token).await.unwrap_err();
    assert!(!e.contains("ghs_secret_token"));
    assert!(c.refresh(&token).await.is_err());
    let logged = fs::read_to_string(&log).unwrap();
    assert_eq!(logged.lines().count(), 2);
    for askpass in logged.lines() {
        assert!(!Path::new(askpass).parent().unwrap().exists());
    }
}

#[tokio::test]
async fn a_dropped_refresh_leaves_no_token_behind() {
    let d = dir("drop");
    let log = d.join("log");
    let git = d.join("git");
    common::write_script(
        &git,
        &format!(
            "#!/bin/sh\necho \"$GIT_ASKPASS\" >> '{}'\nsleep 30\n",
            log.display()
        ),
    );
    let c = Checkout::at(&d.join("checkout"), "acme/app").with_git(git.to_str().unwrap());
    let token = Secret::new("t");
    let mut refresh = Box::pin(c.refresh(&token));
    // The refresh runs until git has logged its askpass, then is dropped.
    let end = std::time::Instant::now() + Duration::from_secs(30);
    let logged = loop {
        tokio::select! {
            r = &mut refresh => panic!("the refresh ended: {r:?}"),
            () = tokio::time::sleep(Duration::from_millis(20)) => {}
        }
        if let Some(l) = fs::read_to_string(&log).ok().filter(|l| l.ends_with('\n')) {
            break l;
        }
        assert!(std::time::Instant::now() < end, "git never ran");
    };
    drop(refresh);
    let askpass = logged.lines().next().unwrap();
    assert!(!Path::new(askpass).parent().unwrap().exists());
}

/// A `git` that says it started, in `<d>/started`, then waits for
/// `<d>/go` before it writes `f.txt` into the tree. While it waits the
/// refresh holds the tree, so a test sees the middle of a refresh by what
/// happened, not by how long it waited.
fn held_git(d: &Path) -> String {
    let p = d.join("git");
    common::write_script(
        &p,
        &format!(
            "#!/bin/sh\n\
             touch '{started}'\n\
             while [ ! -e '{go}' ]; do sleep 0.02; done\n\
             for a; do last=$a; done\n\
             mkdir -p \"$last\"; echo done > \"$last/f.txt\"\n",
            started = d.join("started").display(),
            go = d.join("go").display(),
        ),
    );
    p.to_string_lossy().into_owned()
}

/// Waits until `held_git` has started, which is inside the refresh.
async fn git_started(d: &Path) {
    let end = std::time::Instant::now() + Duration::from_secs(30);
    while !d.join("started").exists() {
        assert!(std::time::Instant::now() < end, "git never ran");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn reads_wait_for_a_refresh_to_end() {
    let d = dir("lock");
    let c =
        std::sync::Arc::new(Checkout::at(&d.join("checkout"), "acme/app").with_git(&held_git(&d)));
    let c2 = c.clone();
    let refresh = tokio::spawn(async move { c2.refresh(&Secret::new("t")).await });
    git_started(&d).await;
    // The read starts mid-refresh: polled once, it waits for the tree.
    let mut read = Box::pin(c.file("f.txt", 1, 5));
    tokio::select! {
        biased;
        r = &mut read => panic!("the read did not wait: {r:?}"),
        () = std::future::ready(()) => {}
    }
    fs::write(d.join("go"), "").unwrap();
    // And it gets the tree after the refresh.
    assert_eq!(read.await.unwrap(), "done");
    refresh.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_repository_that_is_not_owner_slash_name_is_refused() {
    let d = dir("name");
    let log = d.join("log");
    let git = fake_git(&d, &log);
    for bad in ["--upload-pack=x/y", "a/b/c", "x", "a/../b"] {
        let c = Checkout::at(&d.join("checkout"), bad).with_git(&git);
        assert!(c.refresh(&Secret::new("t")).await.is_err(), "{bad}");
    }
    assert!(!log.exists());
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

#[tokio::test]
async fn a_real_git_clones_then_follows_the_remote() {
    let d = dir("real");
    let work = d.join("work");
    fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "-q", "-b", "main"]);
    fs::write(work.join("a.txt"), "one").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "one"]);
    let remote = d.join("remote/acme");
    fs::create_dir_all(&remote).unwrap();
    git(
        &d,
        &[
            "clone",
            "-q",
            "--bare",
            work.to_str().unwrap(),
            remote.join("app.git").to_str().unwrap(),
        ],
    );

    let root = d.join("checkout");
    let c = Checkout::at(&root, "acme/app")
        .with_remote_base(&format!("file://{}", d.join("remote").display()))
        .with_gap(Duration::ZERO);
    let token = Secret::new("t");
    c.refresh(&token).await.unwrap();
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "one");

    fs::write(work.join("a.txt"), "two").unwrap();
    git(&work, &["commit", "-q", "-am", "two"]);
    git(
        &work,
        &[
            "push",
            "-q",
            remote.join("app.git").to_str().unwrap(),
            "main",
        ],
    );
    c.refresh(&token).await.unwrap();
    assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "two");

    // The token is in no setting of the repository.
    let cfg = fs::read_to_string(root.join(".git/config")).unwrap();
    assert!(!cfg.contains("x-access-token") && !cfg.contains("askpass"));
}

#[test]
fn git_and_vipune_are_not_given_the_wizards_secrets() {
    let mut cmd = tokio::process::Command::new("git");
    wizard::scrubbed(&mut cmd);
    let removed: Vec<String> = cmd
        .as_std()
        .get_envs()
        .filter(|(_, v)| v.is_none())
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    assert!(
        removed.contains(&"INDUSTRY_WIZARD_KEY".to_owned()),
        "{removed:?}"
    );
    assert!(
        removed.contains(&"INDUSTRY_WORKSHOP_APP_KEY".to_owned()),
        "{removed:?}"
    );
    assert!(
        removed.contains(&"INDUSTRY_GITHUB_APP_KEY".to_owned()),
        "{removed:?}"
    );
}

#[tokio::test]
async fn a_try_read_during_a_refresh_is_busy_and_does_not_wait() {
    let d = dir("busy");
    let c =
        std::sync::Arc::new(Checkout::at(&d.join("checkout"), "acme/app").with_git(&held_git(&d)));
    let c2 = c.clone();
    let refresh = tokio::spawn(async move { c2.refresh(&Secret::new("t")).await });
    git_started(&d).await;
    assert_eq!(c.try_file("f.txt", 1, 5), Err(wizard::tools::Busy));
    assert_eq!(c.try_search("done", false), Err(wizard::tools::Busy));
    fs::write(d.join("go"), "").unwrap();
    refresh.await.unwrap().unwrap();
    assert_eq!(c.try_file("f.txt", 1, 5), Ok(Ok("done".to_owned())));
}

/// A `git` that logs its arguments, makes the clone's `.git`, and then
/// fails on any of `fail` (`clone`, `fetch`).
fn failing_git(d: &Path, log: &Path, fail: &str) -> String {
    let p = d.join("git");
    common::write_script(
        &p,
        &format!(
            "#!/bin/sh\n\
             echo \"ARGS $*\" >> '{}'\n\
             for a; do last=$a; done\n\
             case \"$*\" in *clone*) mkdir -p \"$last/.git\" ;; esac\n\
             case \"$*\" in *{fail}*) exit 1 ;; esac\n",
            log.display()
        ),
    );
    p.to_string_lossy().into_owned()
}

#[tokio::test]
async fn a_clone_that_fails_leaves_no_root() {
    let d = dir("reclone");
    let log = d.join("log");
    let root = d.join("checkout");
    let c = Checkout::at(&root, "acme/app")
        .with_git(&failing_git(&d, &log, "clone"))
        .with_gap(Duration::ZERO);
    assert!(c.refresh(&Secret::new("t")).await.is_err());
    // The half clone went to the side, and is gone.
    assert!(!root.exists());
    assert!(!d.join("checkout.tmp").exists());
    let seen = fs::read_to_string(&log).unwrap();
    assert!(seen.contains("checkout.tmp"), "{seen}");
    // The next refresh clones again, not fetches.
    assert!(c.refresh(&Secret::new("t")).await.is_err());
    let seen = fs::read_to_string(&log).unwrap();
    assert_eq!(seen.matches(" clone ").count(), 2, "{seen}");
    assert!(!seen.contains("fetch"), "{seen}");
}

#[tokio::test]
async fn a_fetch_that_fails_clones_next_time() {
    let d = dir("second-pull");
    let log = d.join("log");
    let root = d.join("checkout");
    let c = Checkout::at(&root, "acme/app")
        .with_git(&failing_git(&d, &log, "fetch"))
        .with_gap(Duration::ZERO);
    let token = Secret::new("t");
    c.refresh(&token).await.unwrap();
    assert!(root.join(".git").is_dir());
    assert!(!d.join("checkout.tmp").exists());
    assert!(c.refresh(&token).await.is_err());
    assert!(!root.exists());
    c.refresh(&token).await.unwrap();
    assert!(root.join(".git").is_dir());
    let seen = fs::read_to_string(&log).unwrap();
    let args: Vec<&str> = seen.lines().collect();
    assert_eq!(args.len(), 3, "{seen}");
    assert!(args[0].contains(" clone "));
    assert!(args[1].contains(" fetch "));
    assert!(args[2].contains(" clone "));
}
