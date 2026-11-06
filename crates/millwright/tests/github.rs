//! `gh` through the bounded call: a `gh` of the test's own that hangs, that
//! takes none of its input, or that fails with a long stderr.

use std::path::Path;
use std::time::{Duration, Instant};

use millwright::github::{Gh, GitHub};
use testing::{TestDir, write_exe};

const BOUND: Duration = Duration::from_secs(1);
/// Well past [`BOUND`], and well short of the fake's sleep, so a call that
/// waited for the fake to finish fails the test.
const WITHIN: Duration = Duration::from_secs(10);

/// A `gh` that writes its pid and then hangs, as `sleep` itself, so the pid
/// is the process the call has to end.
fn hanging(dir: &Path) -> Gh {
    let gh = dir.join("gh");
    write_exe(
        &gh,
        &format!(
            "#!/bin/bash\necho $$ >'{}'\nexec sleep 60\n",
            dir.join("pid").display()
        ),
    );
    Gh::ambient().with_program(gh, BOUND)
}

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

#[test]
fn a_gh_that_never_answers_ends_at_the_bound_and_is_killed() {
    let dir = TestDir::new("millwright-github-hang");
    let gh = hanging(&dir);
    let start = Instant::now();
    let err = gh.login().unwrap_err();
    assert!(start.elapsed() < WITHIN, "{:?}", start.elapsed());
    assert_eq!(err, "gh api: no answer in 1s");
    assert!(!alive(pid_of(&dir)), "the fake gh still runs");
}

#[test]
fn a_gh_that_takes_none_of_its_input_ends_at_the_bound_and_is_killed() {
    let dir = TestDir::new("millwright-github-stdin");
    let gh = hanging(&dir);
    // More than a pipe holds, so the write blocks for as long as gh runs.
    let body = "x".repeat(1 << 20);
    let start = Instant::now();
    let err = gh.comment("acme/acme-web", 7, &body).unwrap_err();
    assert!(start.elapsed() < WITHIN, "{:?}", start.elapsed());
    assert_eq!(err, "gh issue: no answer in 1s");
    assert!(!alive(pid_of(&dir)), "the fake gh still runs");
}

#[test]
fn a_failed_gh_keeps_its_exit_status_and_the_cause_line() {
    let dir = TestDir::new("millwright-github-stderr");
    let gh = dir.join("gh");
    write_exe(
        &gh,
        "#!/bin/bash\nprintf '%s\\n' 'context one' 'context two' '' \
         'context three' 'HTTP 404: Not Found (https://api.github.com/user)' >&2\n\
         exit 4\n",
    );
    let err = Gh::ambient().with_program(gh, BOUND).login().unwrap_err();
    assert_eq!(
        err,
        "gh api: exit 4: context two; context three; \
         HTTP 404: Not Found (https://api.github.com/user)"
    );
}
