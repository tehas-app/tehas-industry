//! The rollout lock: where it lives, what a refused take says, and that
//! the kernel, not this crate, lets it go.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use fleet::rollout::{self, HELD, Holder, LOCK, Locked};
use provision::layout::Layout;
use testing::TestDir;

/// A host under `dir` with the fleet state directory made, as
/// `industry init` makes it.
fn host(dir: &Path) -> Layout {
    let l = Layout::under(dir);
    std::fs::create_dir_all(l.fleet()).unwrap();
    l
}

fn holder(pid: u32, since: i64) -> Holder {
    Holder {
        industry: "tehas".to_owned(),
        pid,
        since,
    }
}

#[test]
fn the_lock_lives_in_the_fleet_state_directory_under_the_root() {
    let dir = TestDir::new("fleet-lock");
    let l = host(&dir);
    let _held = rollout::take(&l, &holder(7, 100)).unwrap();
    assert!(
        dir.join("var/lib/industry/state/fleet/fleet.lock")
            .is_file()
    );
    assert_eq!(
        Layout::system().fleet().join(LOCK),
        Path::new("/var/lib/industry/state/fleet/fleet.lock")
    );
}

#[test]
fn its_name_is_apart_from_the_other_locks() {
    assert_eq!(LOCK, "fleet.lock");
    for other in [
        "loop.lock",
        "archive.lock",
        "millwright.lock",
        "history.lock",
    ] {
        assert_ne!(LOCK, other);
    }
    // And its directory sits in the same state tree as the loop's and
    // millwright's.
    let l = Layout::system();
    assert_eq!(l.fleet().parent(), l.state("loop").parent());
}

#[test]
fn a_second_take_is_refused_naming_the_holder_and_the_unit() {
    let dir = TestDir::new("fleet-lock");
    let l = host(&dir);
    let _held = rollout::take(&l, &holder(4242, 1_800_000_000)).unwrap();
    let e = rollout::take(&l, &holder(1, 2)).unwrap_err();
    let Locked::Held {
        path, holder: who, ..
    } = &e
    else {
        panic!("{e:?}");
    };
    assert!(
        path.ends_with("var/lib/industry/state/fleet/fleet.lock"),
        "{path}"
    );
    assert_eq!(who.as_ref(), Some(&holder(4242, 1_800_000_000)));
    let m = e.message();
    assert!(m.contains("process 4242 since 1800000000"), "{m}");
    assert!(
        m.contains("`systemctl status industry-fleet-tehas.service`"),
        "{m}"
    );
    assert_eq!(e.code(), 75);
    assert_eq!(HELD, 75);
}

#[test]
fn a_record_that_cannot_be_read_still_refuses() {
    let dir = TestDir::new("fleet-lock");
    let l = host(&dir);
    let _held = rollout::take(&l, &holder(9, 9)).unwrap();
    // As a holder that died halfway through its record would leave it.
    std::fs::write(l.fleet().join(LOCK), "industry=teh").unwrap();
    let e = rollout::take(&l, &holder(1, 2)).unwrap_err();
    assert!(matches!(e, Locked::Held { holder: None, .. }), "{e:?}");
    let m = e.message();
    assert!(m.contains("its record cannot be read"), "{m}");
    assert!(
        m.contains("systemctl status industry-fleet-tehas.service"),
        "{m}"
    );
    assert_eq!(e.code(), 75);
}

#[test]
fn a_dropped_lock_is_free_and_the_next_take_rewrites_the_record() {
    let dir = TestDir::new("fleet-lock");
    let l = host(&dir);
    drop(rollout::take(&l, &holder(1, 1)).unwrap());
    let _held = rollout::take(&l, &holder(2, 2)).unwrap();
    assert_eq!(
        std::fs::read_to_string(l.fleet().join(LOCK)).unwrap(),
        "industry=tehas\npid=2\nsince=2\n"
    );
}

#[test]
fn a_missing_state_directory_fails_and_is_not_made() {
    let dir = TestDir::new("fleet-lock");
    let l = Layout::under(&dir);
    let e = rollout::take(&l, &holder(1, 1)).unwrap_err();
    assert!(
        matches!(&e, Locked::Failed(m) if m.contains("state/fleet/fleet.lock")),
        "{e:?}"
    );
    assert_eq!(e.code(), 1);
    assert!(!l.fleet().exists());
}

#[test]
fn a_bad_industry_name_takes_nothing() {
    let dir = TestDir::new("fleet-lock");
    let l = host(&dir);
    let bad = Holder {
        industry: "../x".to_owned(),
        pid: 1,
        since: 1,
    };
    assert!(matches!(rollout::take(&l, &bad), Err(Locked::Failed(_))));
    assert!(!l.fleet().join(LOCK).exists());
}

#[test]
fn the_unit_is_named_from_the_industry_alone() {
    assert_eq!(rollout::unit_name("tehas"), "industry-fleet-tehas.service");
    assert_eq!(
        rollout::inspect("tehas"),
        "systemctl status industry-fleet-tehas.service"
    );
}

/// The one removal the crate may hold: the push's private scratch
/// directory under the system temporary directory, which never holds a
/// lock. Each line must stay exactly as it is, so a removal of anything
/// else, or of a path that is not the scratch's own, still fails here.
const SCRATCH_REMOVALS: [&str; 2] = [
    "let _ = std::fs::remove_dir_all(&path);",
    "let _ = std::fs::remove_dir_all(&self.0);",
];

/// The one unlock the crate may hold: `Held` letting go of the lock this
/// process took, when it drops, so a child forked in that moment cannot
/// keep it. It touches no file and no other process's lock.
const OWN_UNLOCK: &str = "let _ = self.0.unlock();";

#[test]
fn nothing_in_the_crate_clears_a_lock_file() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for entry in std::fs::read_dir(&src).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let scratch = path.file_name().is_some_and(|n| n == "push.rs");
        let held = path.file_name().is_some_and(|n| n == "lock.rs");
        for line in text.lines() {
            for word in ["remove_file", "remove_dir", "unlock("] {
                if !line.contains(word) {
                    continue;
                }
                let allowed = (scratch && SCRATCH_REMOVALS.contains(&line.trim()))
                    || (held && word == "unlock(" && line.trim() == OWN_UNLOCK);
                assert!(allowed, "{} has {word}: {}", path.display(), line.trim());
            }
        }
        if scratch {
            // The scratch path those lines remove is the temporary
            // directory's, never the fleet state directory.
            assert!(
                text.contains("std::env::temp_dir().join(format!(\"industry-fleet-push-"),
                "{} no longer builds the scratch under the temporary directory",
                path.display()
            );
        }
    }
}

/// Run by the next test as its own second process: takes the lock under
/// the root it is given, says so, and waits on its standard input.
#[test]
fn helper_holds_the_lock_until_it_ends() {
    let Some(root) = std::env::var_os("FLEET_LOCK_HELPER") else {
        return;
    };
    let l = Layout::under(Path::new(&root));
    let _held = rollout::take(&l, &Holder::this("tehas", 5)).unwrap();
    // Straight to the pipe: the test harness captures `println!`.
    let mut out = std::io::stdout().lock();
    out.write_all(b"held\n").unwrap();
    out.flush().unwrap();
    drop(out);
    let mut rest = String::new();
    let _ = std::io::stdin().read_line(&mut rest);
}

#[test]
fn a_process_that_dies_holding_the_lock_strands_nothing() {
    let dir = TestDir::new("fleet-lock");
    let l = host(&dir);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "lock::helper_holds_the_lock_until_it_ends",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("FLEET_LOCK_HELPER", dir.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let out = BufReader::new(child.stdout.take().unwrap());
    // Wait for the helper to say it holds the lock, not for a time. The
    // harness prints the test's name first on the same line.
    let mut lines = out.lines();
    assert!(
        lines.by_ref().any(|l| l.unwrap().ends_with(" held")),
        "the helper never took the lock"
    );
    let e = rollout::take(&l, &holder(1, 1)).unwrap_err();
    assert!(
        matches!(&e, Locked::Held { holder: Some(h), .. } if h.pid == child.id() && h.since == 5),
        "{e:?}"
    );
    // A crash: no unlock, no clean exit. The kernel lets the lock go.
    child.kill().unwrap();
    child.wait().unwrap();
    let _held = rollout::take(&l, &holder(2, 2)).unwrap();
}
