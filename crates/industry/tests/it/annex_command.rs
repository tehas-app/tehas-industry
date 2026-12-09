//! `industry annex apply [<name>]` from the command line (#2263): it takes
//! the place of 2.0's `industry obeya create`, which is no command since
//! 2.1. A name is the registry's to take or refuse.

use std::path::PathBuf;
use std::process::{Command, Output};

/// A settings directory with no `industry.toml` and a secrets directory:
/// a command that reads the settings stops at the first read, with 78,
/// before any machine.
struct World {
    _dir: testing::TestDir,
    repo: PathBuf,
    secrets: PathBuf,
}

impl World {
    fn new() -> World {
        let dir = testing::TestDir::new("industry-annex-cli");
        let repo = dir.join("repo");
        let secrets = dir.join("secrets");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&secrets).unwrap();
        World {
            _dir: dir,
            repo,
            secrets,
        }
    }

    /// `industry <words> --repo <repo> --secrets <secrets>`, with no incus
    /// on the PATH: a machine the command touched would fail it another way.
    fn run(&self, words: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_industry"))
            .args(words)
            .arg("--repo")
            .arg(&self.repo)
            .arg("--secrets")
            .arg(&self.secrets)
            .env("PATH", "/usr/bin:/bin")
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
        .env("PATH", "/usr/bin:/bin")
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

/// `industry annex apply obeya` and `industry annex apply` reach what 2.0's
/// `obeya create` reached: the settings, read first, stop the command with
/// 78 and the read's own sentence before any machine but the clear of the
/// annex's view copy in the workshop's container, which goes first so a
/// refused run leaves none served (#2528). With no workshop running here,
/// the clear says so and the run goes on. Neither is a usage.
#[test]
fn annex_apply_with_obeya_or_no_name_reads_the_settings_first() {
    let w = World::new();
    for words in [&["annex", "apply", "obeya"][..], &["annex", "apply"][..]] {
        let out = w.run(words);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(78), "{words:?}: {err}");
        let (cleared, read) = err
            .split_once("industry: industry.toml: ")
            .unwrap_or_else(|| panic!("{words:?}: {err}"));
        assert_eq!(
            cleared,
            "industry: obeya: the workshop is not running, so it serves no view copy of Obeya\n",
            "{words:?}: {err}"
        );
        assert!(!read.is_empty(), "{words:?}: {err}");
        assert!(!err.contains("usage"), "{words:?}: {err}");
    }
}

/// A name the registry does not hold is refused with the registry's own
/// sentence and 78, before the settings are read; a name that is not a
/// name, the same way.
#[test]
fn annex_apply_refuses_a_name_the_registry_does_not_hold() {
    let w = World::new();
    let out = w.run(&["annex", "apply", "yokoten"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(78), "{err}");
    let said = settings::view::annex::name_refused("yokoten").unwrap();
    assert_eq!(err, format!("industry: {said}\n"));
    assert_eq!(
        said,
        "annex yokoten is not an annex industry knows; the registry holds obeya"
    );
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
