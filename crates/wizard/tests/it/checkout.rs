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
fn the_named_names_are_the_only_ones_a_child_is_given() {
    // The allowlist is the only way in (G10 N8-4, #2011): every named
    // name that the wizard has enters, and nothing else does, the
    // wizard's own secrets and any other variable among them.
    use std::collections::BTreeMap;
    let wizard: BTreeMap<&str, &str> = [
        ("PATH", "/usr/bin"),
        ("HOME", "/home/wizard"),
        ("LANG", "C.UTF-8"),
        ("HTTP_PROXY", "http://p1:8080"),
        ("https_proxy", "http://p2:8080"),
        ("SSL_CERT_FILE", "/etc/ssl/certs.pem"),
        ("GIT_SSL_CAINFO", "/etc/ca.pem"),
        ("INDUSTRY_WIZARD_KEY", "ghs_wizard_secret"),
        ("INDUSTRY_GITHUB_APP_KEY", "ghs_app_secret"),
        ("INDUSTRY_WORKSHOP_APP_KEY", "old_app_secret"),
        ("INDUSTRY_STRANGE_TOKEN", "ghp_planted_secret"),
        ("DISPLAY", "wayland-0"),
    ]
    .into_iter()
    .collect();
    let mut cmd = tokio::process::Command::new("git");
    wizard::child_env_by(&mut cmd, |name| {
        wizard.get(name).map(|held| (*held).to_owned())
    });
    let given: BTreeMap<String, String> = cmd
        .as_std()
        .get_envs()
        .filter_map(|(k, v)| {
            Some((
                k.to_string_lossy().into_owned(),
                v?.to_string_lossy().into_owned(),
            ))
        })
        .collect();
    let want: BTreeMap<String, String> = [
        ("PATH", "/usr/bin"),
        ("HOME", "/home/wizard"),
        ("LANG", "C.UTF-8"),
        ("HTTP_PROXY", "http://p1:8080"),
        ("https_proxy", "http://p2:8080"),
        ("SSL_CERT_FILE", "/etc/ssl/certs.pem"),
        ("GIT_SSL_CAINFO", "/etc/ca.pem"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    assert_eq!(given, want);
}

#[test]
fn the_all_purpose_proxy_reaches_a_child_in_both_cases() {
    // #2295: git honours ALL_PROXY through curl, so a person routed only
    // by it keeps the proxy in the wizard's children. Both cases enter
    // when the wizard has them, as the other proxy names do; when it has
    // neither, the child has neither; a proxy name outside the list, such
    // as FTP_PROXY, still reaches no child.
    let given = |held: &[(&str, &str)]| {
        let held: std::collections::BTreeMap<String, String> = held
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let mut cmd = tokio::process::Command::new("git");
        wizard::child_env_by(&mut cmd, |name| held.get(name).cloned());
        cmd.as_std()
            .get_envs()
            .filter_map(|(k, v)| {
                Some((
                    k.to_string_lossy().into_owned(),
                    v?.to_string_lossy().into_owned(),
                ))
            })
            .collect::<std::collections::BTreeMap<String, String>>()
    };
    let both = given(&[
        ("PATH", "/usr/bin"),
        ("ALL_PROXY", "socks5h://p1:1080"),
        ("all_proxy", "http://p2:8080"),
        ("FTP_PROXY", "http://p3:2121"),
        ("ftp_proxy", "http://p4:2121"),
    ]);
    assert_eq!(
        both.get("ALL_PROXY").map(String::as_str),
        Some("socks5h://p1:1080")
    );
    assert_eq!(
        both.get("all_proxy").map(String::as_str),
        Some("http://p2:8080")
    );
    assert!(!both.contains_key("FTP_PROXY"), "{both:?}");
    assert!(!both.contains_key("ftp_proxy"), "{both:?}");
    let upper = given(&[("ALL_PROXY", "http://p1:8080")]);
    assert_eq!(
        upper.get("ALL_PROXY").map(String::as_str),
        Some("http://p1:8080")
    );
    assert!(!upper.contains_key("all_proxy"), "{upper:?}");
    let neither = given(&[("PATH", "/usr/bin"), ("FTP_PROXY", "http://p3:2121")]);
    assert!(!neither.contains_key("ALL_PROXY"), "{neither:?}");
    assert!(!neither.contains_key("all_proxy"), "{neither:?}");
    assert!(!neither.contains_key("FTP_PROXY"), "{neither:?}");
}

#[tokio::test]
async fn a_planted_secret_reaches_neither_child() {
    // The owner's pinning pair on #2011: a wizard environment that
    // holds an unexpected secret-looking variable beside named proxy
    // and certificate names. Neither real child, git nor vipune, sees
    // the planted name; both see the named ones; git still gets the
    // askpass and prompt the git call names.
    let seen = |name: &str| match name {
        "PATH" => Some("/usr/bin:/bin".to_owned()),
        "HOME" => Some("/home/wizard".to_owned()),
        "HTTPS_PROXY" => Some("http://proxy.example:8080".to_owned()),
        "SSL_CERT_DIR" => Some("/etc/ssl/certs".to_owned()),
        // The wizard's own secrets and a new one under a fresh name.
        "INDUSTRY_WIZARD_KEY"
        | "INDUSTRY_GITHUB_APP_KEY"
        | "INDUSTRY_WORKSHOP_APP_KEY"
        | "INDUSTRY_STRANGE_TOKEN" => Some("ghs_planted_secret".to_owned()),
        "DISPLAY" => Some("wayland-0".to_owned()),
        _ => None,
    };
    // The git child, through the real refresh.
    let d = dir("planted");
    let log = d.join("env");
    let git = d.join("git");
    common::write_script(
        &git,
        &format!(
            "#!/bin/sh\nenv >> '{}'\nfor a; do last=$a; done\ncase \"$*\" in *clone*) mkdir -p \"$last/.git\" ;; esac\n",
            log.display()
        ),
    );
    let c = Checkout::at(&d.join("checkout"), "acme/app")
        .with_git(git.to_str().unwrap())
        .with_gap(Duration::ZERO)
        .with_env(seen);
    c.refresh(&Secret::new("t")).await.unwrap();
    let env = fs::read_to_string(&log).unwrap();
    assert!(
        !env.contains("INDUSTRY_STRANGE_TOKEN"),
        "git saw the planted name: {env}"
    );
    assert!(
        !env.contains("INDUSTRY_WIZARD_KEY"),
        "git saw a secret: {env}"
    );
    assert!(
        env.contains("HTTPS_PROXY=http://proxy.example:8080"),
        "{env}"
    );
    assert!(env.contains("SSL_CERT_DIR=/etc/ssl/certs"), "{env}");
    assert!(
        env.contains("GIT_ASKPASS="),
        "the askpass is named at the git call: {env}"
    );
    assert!(env.contains("GIT_TERMINAL_PROMPT=0"), "{env}");
    // The vipune child.
    let vlog = d.join("vipune-env");
    let vipune = d.join("vipune");
    common::write_script(
        &vipune,
        &format!("#!/bin/sh\nenv >> '{}'\nexit 1\n", vlog.display()),
    );
    wizard::tools::search_with_env(&vipune.to_string_lossy(), "p", "t", seen).await;
    let env = fs::read_to_string(&vlog).unwrap();
    assert!(
        !env.contains("INDUSTRY_STRANGE_TOKEN"),
        "vipune saw the planted name: {env}"
    );
    assert!(
        !env.contains("INDUSTRY_GITHUB_APP_KEY"),
        "vipune saw a secret: {env}"
    );
    assert!(
        env.contains("HTTPS_PROXY=http://proxy.example:8080"),
        "{env}"
    );
    assert!(env.contains("SSL_CERT_DIR=/etc/ssl/certs"), "{env}");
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
