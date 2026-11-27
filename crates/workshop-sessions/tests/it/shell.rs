//! The shell that bounds each command a millwright's pi runs, as pi's
//! settings name it, and the leftovers a stopped pi is cleared of. The
//! command itself, `industry-workshop -c`, is shell_command.rs's.

use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use testing::{TestDir, unique_mark};
use workshop_sessions::leftovers::{self, MARK_ENV};
use workshop_sessions::shell::{self, PiShell};

fn dir() -> TestDir {
    TestDir::new("workshop-shell")
}

#[test]
fn the_bound_defaults_to_ten_minutes_and_refuses_a_bad_value() {
    assert_eq!(shell::bound(None), Ok(Duration::from_secs(600)));
    assert_eq!(shell::bound(Some("45")), Ok(Duration::from_secs(45)));
    for bad in ["", "5", "3601", "10m", "060", "-1"] {
        let e = shell::bound(Some(bad)).unwrap_err();
        assert!(e.starts_with("MW_COMMAND_TIMEOUT"), "{bad}: {e}");
    }
}

#[test]
fn leading_a_group_is_read_after_the_command_name() {
    assert!(shell::leads_group("42 (bash) S 1 42 42 0 -1", 42));
    assert!(!shell::leads_group("42 (bash) S 1 7 7 0 -1", 42));
    // A name with a space and a parenthesis cannot shift the fields.
    assert!(shell::leads_group("42 (a) b 1 9) S 1 42 42 0", 42));
    assert!(!shell::leads_group("", 42));
}

#[test]
fn pi_settings_name_the_shell_and_keep_the_rest() {
    let d = dir();
    let settings = d.path().join("agent/settings.json");
    let shell = PiShell {
        settings: settings.clone(),
        program: PathBuf::from("/usr/local/bin/industry-workshop"),
    };
    shell.install().unwrap();
    let read = || -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap()
    };
    assert_eq!(read()["shellPath"], "/usr/local/bin/industry-workshop");
    std::fs::write(&settings, r#"{"theme":"dark","shellPath":"/bin/zsh"}"#).unwrap();
    shell.install().unwrap();
    assert_eq!(read()["shellPath"], "/usr/local/bin/industry-workshop");
    assert_eq!(read()["theme"], "dark");
}

#[test]
fn pi_settings_that_are_not_an_object_are_refused_and_left() {
    let d = dir();
    let settings = d.path().join("settings.json");
    let shell = PiShell {
        settings: settings.clone(),
        program: PathBuf::from("/usr/local/bin/industry-workshop"),
    };
    for bad in ["{not json", "[]"] {
        std::fs::write(&settings, bad).unwrap();
        let e = shell.install().unwrap_err();
        assert!(e.contains("not a JSON object"), "{e}");
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), bad);
    }
}

/// A staged copy left by a writer killed before its rename goes, and only
/// that. 4194305 is past Linux's highest process id, so it is never alive.
#[test]
fn pi_settings_sweep_only_the_staged_copies_of_dead_writers() {
    let d = dir();
    let settings = d.path().join("settings.json");
    let at = |name: &str| d.path().join(name);
    let dead = ".settings.json.tmp.4194305.3";
    let live = format!(".settings.json.tmp.{}.0", std::process::id());
    let kept = [
        live.as_str(),
        ".settings.json.tmp.4194305.",
        ".settings.json.tmp.4194305.x",
        ".settings.json.tmp.04194305.1",
        ".settings.json.tmp.4194305",
        ".other.json.tmp.4194305.1",
        "settings.json.tmp.4194305.1",
        "notes.txt",
    ];
    for name in kept.iter().chain([&dead]) {
        std::fs::write(at(name), "x").unwrap();
    }
    std::fs::create_dir(at(".settings.json.tmp.4194305.9")).unwrap();
    let shell = PiShell {
        settings: settings.clone(),
        program: PathBuf::from("/usr/local/bin/industry-workshop"),
    };
    shell.install().unwrap();
    assert!(!at(dead).exists());
    for name in kept {
        assert_eq!(std::fs::read_to_string(at(name)).unwrap(), "x", "{name}");
    }
    assert!(at(".settings.json.tmp.4194305.9").is_dir());
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(doc["shellPath"], "/usr/local/bin/industry-workshop");
}

#[test]
fn leftovers_with_the_mark_are_killed_and_others_left() {
    let mark = unique_mark("left");
    let other = unique_mark("other");
    let mut left = Command::new("sleep")
        .arg("600")
        .env(MARK_ENV, &mark)
        .spawn()
        .unwrap();
    let mut kept = Command::new("sleep")
        .arg("600")
        .env(MARK_ENV, &other)
        .spawn()
        .unwrap();
    let found = leftovers::marked(Path::new("/proc"), &mark, std::process::id());
    assert_eq!(found, vec![left.id()]);
    assert_eq!(leftovers::kill(&mark), 1);
    assert_eq!(left.wait().unwrap().signal(), Some(9));
    assert_eq!(kept.try_wait().unwrap(), None);
    let _ = kept.kill();
    let _ = kept.wait();
}
