//! `industry annex apply [<name>]` from the command line (#2263): it takes
//! the place of 2.0's `industry obeya create`, which is no command since
//! 2.1. A name is the registry's to take or refuse.

use std::path::PathBuf;
use std::process::{Command, Output};

/// A settings directory with no `industry.toml` and a secrets directory:
/// a command that reads the settings stops at the first read, with 78,
/// before any machine. Its PATH is one empty folder of the test's own,
/// so no program of the host's is found there: no run of these tests
/// reaches a host's machines (#2528).
struct World {
    _dir: testing::TestDir,
    repo: PathBuf,
    secrets: PathBuf,
    bin: PathBuf,
}

impl World {
    fn new() -> World {
        let dir = testing::TestDir::new("industry-annex-cli");
        let repo = dir.join("repo");
        let secrets = dir.join("secrets");
        let bin = dir.join("bin");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&secrets).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        World {
            _dir: dir,
            repo,
            secrets,
            bin,
        }
    }

    /// `industry <words> --repo <repo> --secrets <secrets>`, with the
    /// test's empty folder its whole PATH.
    fn run(&self, words: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(words)
            .arg("--repo")
            .arg(&self.repo)
            .arg("--secrets")
            .arg(&self.secrets)
            .env("PATH", &self.bin)
            .output()
            .unwrap()
    }
}

/// 2.0's verb is no command since 2.1: `industry obeya create` and
/// `industry obeya` end in the usage, as any unknown command does, and
/// run nothing: not even the settings are read.
#[test]
fn the_2_0_obeya_verb_is_an_unknown_command_and_runs_nothing() {
    let w = World::new();
    let bare = Command::new(env!("CARGO_BIN_EXE_industry"))
        .arg("obeya")
        .env("PATH", &w.bin)
        .output()
        .unwrap();
    for out in [w.run(&["obeya", "create"]), w.run(&["obeya"]), bare] {
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(64), "{err}");
        assert!(err.starts_with("usage:"), "{err}");
        // The settings were not read: a read of this empty directory says
        // that industry.toml is not there.
        assert!(!err.contains("industry: industry.toml: "), "{err}");
    }
}

/// `industry annex apply obeya` and `industry annex apply` take the
/// annex's view copy out of the workshop's container first, before the
/// settings load, so a run refused after that clear leaves no copy of a
/// release it did not vouch for served; when that clear itself fails the
/// run stops and says so, and the workshop serves the old copy only while
/// its set names the tag the settings pin (#2528). With no `incus` to ask
/// here, the clear cannot tell whether the container is there, so the run
/// stops with 1 and its reason, failing closed, and the settings are not
/// read. That the
/// settings are read next, with 78, the program's own tests show on a host
/// with no machine. Neither is a usage.
#[test]
fn annex_apply_with_obeya_or_no_name_clears_the_view_copy_first() {
    let w = World::new();
    for words in [&["annex", "apply", "obeya"][..], &["annex", "apply"][..]] {
        let out = w.run(words);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{words:?}: {err}");
        assert!(
            err.starts_with(
                "industry: obeya: stopped: cannot tell whether the workshop's container is \
                 there, so Obeya's view copy may still be in it: "
            ),
            "{words:?}: {err}"
        );
        assert_eq!(err.lines().count(), 1, "{words:?}: {err}");
        assert!(!err.contains("industry.toml"), "{words:?}: {err}");
        assert!(!err.contains("usage"), "{words:?}: {err}");
    }
}

/// A name the code has no entry for is the settings' to know (#3223), so it
/// is refused with 78 after they are read: here they do not load, and the
/// run says why and asks no machine. A name that is not a name is told so
/// too. The word on a name the settings do not register is held by the
/// program's own tests.
#[test]
fn annex_apply_refuses_a_name_the_registry_does_not_hold() {
    let w = World::new();
    let out = w.run(&["annex", "apply", "yokoten"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.starts_with("industry: industry.toml"), "{err}");
    // What they register is not known, so nothing is said of the name.
    assert!(!err.contains("is not an annex industry knows"), "{err}");
    assert!(!err.contains("container"), "{err}");
    let out = w.run(&["annex", "apply", "Obeya"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    assert!(err.contains("annex \"Obeya\" is not a name"), "{err}");
}

/// `industry annex apply` takes one name at most, and its flags as 2.0's
/// verb took them: anything else is a usage.
#[test]
fn annex_apply_takes_one_name_and_its_two_flags() {
    let w = World::new();
    for words in [
        &["annex", "apply", "obeya", "obeya"][..],
        &["annex", "apply", "--json"][..],
        &["annex"][..],
        &["annex", "create"][..],
    ] {
        let out = w.run(words);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(64), "{words:?}: {err}");
    }
}
