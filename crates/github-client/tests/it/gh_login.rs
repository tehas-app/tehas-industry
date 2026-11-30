//! The operator's credential as `gh` holds it (`ports::GhLogin`, I4 slice
//! 16, from the millwright's `Gh`), against a `gh` of the test's own: one
//! that hangs, one that fails with a long stderr, and one that answers and
//! logs each call, behind a fake GitHub that shows what was sent.

use std::path::Path;
use std::time::{Duration, Instant};

use github_client::ports::{GhLogin, MILLWRIGHT, api_root, blocking, gh_files};
use tehas_ports::Actor;
use testing::fake_http::Answer;
use testing::{TestDir, write_exe};

const BOUND: Duration = Duration::from_secs(1);
/// Well past [`BOUND`], and well short of the fake's sleep, so a call that
/// waited for the fake to finish fails the test.
const WITHIN: Duration = Duration::from_secs(10);
/// The bound for a fake that answers at once: a loaded host can take more
/// than [`BOUND`] to start a shell, and only a hang needs the tight one.
const ANSWERS: Duration = Duration::from_secs(30);
const TOKEN: &str = "gho_not_a_real_token_0123";

/// The pid the fake wrote, waited for, as the fake writes it after it starts.
fn pid_of(dir: &Path) -> u32 {
    let file = dir.join("pid");
    let start = Instant::now();
    loop {
        if let Some(pid) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            return pid;
        }
        assert!(start.elapsed() < WITHIN, "the fake gh never started");
        std::thread::sleep(Duration::from_millis(20));
    }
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

fn site_err(login: &GhLogin) -> String {
    match login.site(
        "industry-millwright",
        "acme/web",
        Some("http://127.0.0.1:9"),
    ) {
        Ok(_) => panic!("a site with no token"),
        Err(e) => e,
    }
}

#[test]
fn a_gh_that_never_gives_the_token_ends_at_the_bound_and_is_killed() {
    let dir = TestDir::new("github-client-gh-hang");
    let gh = dir.join("gh");
    write_exe(
        &gh,
        &format!(
            "#!/bin/bash\necho $$ >'{}'\nexec sleep 60\n",
            dir.join("pid").display()
        ),
    );
    let start = Instant::now();
    let err = site_err(&GhLogin::with_program(gh, BOUND));
    assert!(start.elapsed() < WITHIN, "{:?}", start.elapsed());
    assert_eq!(err, "gh auth: no answer in 1s");
    assert!(!alive(pid_of(&dir)), "the fake gh still runs");
}

#[test]
fn a_failed_gh_keeps_its_exit_status_and_the_cause_line() {
    let dir = TestDir::new("github-client-gh-stderr");
    let gh = dir.join("gh");
    write_exe(
        &gh,
        "#!/bin/bash\nprintf '%s\\n' 'context one' 'context two' '' \
         'context three' 'You are not logged into any GitHub hosts.' >&2\n\
         exit 4\n",
    );
    assert_eq!(
        site_err(&GhLogin::with_program(gh, ANSWERS)),
        "gh auth: exit 4: context two; context three; \
         You are not logged into any GitHub hosts."
    );
}

#[test]
fn a_root_that_is_not_https_or_this_machine_is_refused_before_gh_is_asked() {
    let dir = TestDir::new("github-client-gh-root");
    let gh = dir.join("gh");
    write_exe(
        &gh,
        &format!(
            "#!/bin/bash\necho asked >>'{}'\n",
            dir.join("gh.log").display()
        ),
    );
    let login = GhLogin::with_program(gh, ANSWERS);
    for root in ["http://example.com", "ftp://x", "https://"] {
        let err = match login.site("industry-millwright", "acme/web", Some(root)) {
            Ok(_) => panic!("{root} taken"),
            Err(e) => e,
        };
        assert!(
            err.contains("not https:// or http:// to this machine"),
            "{err}"
        );
    }
    assert!(!dir.join("gh.log").exists(), "gh was asked");
    assert_eq!(
        api_root("https://ghe.example/api/v3/").unwrap(),
        "https://ghe.example/api/v3"
    );
    assert_eq!(api_root("http://[::1]:8080").unwrap(), "http://[::1]:8080");
}

#[tokio::test]
async fn the_token_is_asked_once_for_every_site_and_sent_as_a_bearer() {
    let dir = TestDir::new("github-client-gh-bearer");
    let gh = dir.join("gh");
    write_exe(
        &gh,
        &format!(
            "#!/bin/bash\necho \"$*\" >>'{}'\necho {TOKEN}\n",
            dir.join("gh.log").display()
        ),
    );
    let fake = testing::fake_http::start_with(|_| {
        Answer::new(
            200,
            r#"{"name":"web","full_name":"acme/web","default_branch":"main","private":false,"archived":false,"has_issues":true,"owner":{"login":"acme"}}"#,
        )
    });
    let login = GhLogin::with_program(gh, ANSWERS);
    for repo in ["acme/web", "acme/api"] {
        let site = login
            .site("industry-millwright", repo, Some(&fake.url))
            .unwrap();
        let _ = blocking(&site, MILLWRIGHT, |h| {
            let mut c = h.code_host(&Actor::Operator)?;
            Ok(c.facts().map(|_| ()))
        })
        .await;
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("gh.log")).unwrap(),
        "auth token\n",
        "gh is asked for the token once, and only for it"
    );
    let asked = fake.seen();
    assert!(!asked.is_empty());
    for a in &asked {
        assert_eq!(
            a.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
    }
}

#[test]
fn a_root_with_a_user_part_or_another_host_is_refused() {
    for root in [
        "http://localhost:@evil.example",
        "http://localhost:80@evil.example/",
        "http://127.0.0.1.evil.example:80",
        "http://localhost",
        "http://[::1]",
        "https://user@ghe.example",
        "http://evil.example:80/127.0.0.1:",
    ] {
        assert!(api_root(root).is_err(), "{root} taken");
    }
    for root in [
        "http://localhost:8080",
        "http://127.0.0.1:9/",
        "https://api.github.com",
    ] {
        assert!(api_root(root).is_ok(), "{root} refused");
    }
}

/// gh's files hold the token as one word: an empty token, or one that could
/// add a line or a key to hosts.yml, is refused before any text is made.
#[test]
fn gh_files_take_a_token_of_one_word() {
    let [config, hosts] = gh_files("ghs_abc").unwrap();
    assert_eq!(config, ("config.yml", "version: \"1\"\n".to_owned()));
    assert_eq!(
        hosts,
        (
            "hosts.yml",
            "github.com:\n    oauth_token: ghs_abc\n    git_protocol: https\n".to_owned()
        )
    );
    for bad in ["", "ghs_x\nuser: other", "ghs x", "ghs_\u{e9}", "ghs_\t"] {
        assert!(gh_files(bad).is_err(), "{bad:?}");
    }
}
