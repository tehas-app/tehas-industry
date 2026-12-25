//! The temporary folders that a killed run left, and the commands that
//! remove them: those that change the settings, and `settings check`.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use testing::TestDir;

/// The example's settings with the plugin `notes`, and a temporary folder.
struct Clone {
    root: TestDir,
}

impl Clone {
    fn new() -> Clone {
        let root = TestDir::new("industry-left-folders");
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
        std::fs::create_dir(root.join("tmp")).unwrap();
        testing::copy_example(&example, &root.join("repo"), settings::adapter_cert_set);
        let toml = root.join("repo/industry.toml");
        let text = std::fs::read_to_string(&toml).unwrap()
            + &format!(
                "\n[[plugin]]\nname = \"notes\"\nrepo = \"https://127.0.0.1:1/notes\"\n\
                 version = \"1.2.0\"\ncommit = \"{}\"\nceiling = \"view\"\n",
                "1".repeat(40)
            );
        std::fs::write(&toml, text).unwrap();
        Clone { root }
    }

    fn tmp(&self) -> PathBuf {
        self.root.join("tmp")
    }

    /// `industry <words> --repo <clone>`, with the test's own `git` first on
    /// the PATH once it has one.
    fn command(&self, words: &[&str]) -> Command {
        let path = std::env::var("PATH").unwrap_or_default();
        let mut c = Command::new(env!("CARGO_BIN_EXE_industry"));
        c.args(words)
            .arg("--repo")
            .arg(self.root.join("repo"))
            .env(
                "PATH",
                format!("{}:{path}", self.root.join("bin").display()),
            )
            .env("TMPDIR", self.tmp())
            .stdin(Stdio::null());
        c
    }

    fn run(&self, words: &[&str]) -> String {
        let out = self.command(words).output().unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    fn git(&self, script: &str) {
        std::fs::create_dir_all(self.root.join("bin")).unwrap();
        testing::write_exe(&self.root.join("bin/git"), &format!("#!/bin/sh\n{script}"));
    }

    fn line(&self, name: &str) -> String {
        format!(
            "industry: removed from {} the temporary folders that an earlier run left: {name}\n",
            self.tmp().display()
        )
    }
}

/// Each command that changes the settings reads them from a copy in a
/// temporary folder, and removes the ones an earlier run left before that.
/// An upgrade to a tag writes the tag as `factory set` does.
#[test]
fn each_command_that_changes_the_settings_removes_the_folders_an_earlier_run_left() {
    // Above the most the kernel gives, so no process has it.
    let name = format!("industry-settings.{}.0", (1 << 22) + 1);
    for words in [
        &["factory", "set", "acme-web", "--priority", "low"][..],
        &["pool", "set", "main", "--ceiling", "3"],
        &["plugin", "disable", "notes", "--all"],
        &["plugin", "update", "notes", "--version", "1.3.0"],
    ] {
        let d = Clone::new();
        d.git("exit 1\n");
        let left = d.tmp().join(&name);
        std::fs::create_dir(&left).unwrap();
        std::fs::write(left.join("file"), "text").unwrap();
        let err = d.run(words);
        assert_eq!(err.matches(&d.line(&name)).count(), 1, "{words:?}: {err}");
        assert!(!left.exists(), "{words:?}: {err}");
        assert!(!err.contains("usage:"), "{words:?}: {err}");
    }
}

/// The check that is killed waits for the test's `git`, which it asks for
/// the plugin's version. The next check says what it removed after what it
/// refuses: an upgrade reads the first line as why.
#[test]
fn a_check_s_folder_stays_while_its_run_lives_and_goes_once_it_was_killed() {
    let d = Clone::new();
    let asked = d.root.join("asked");
    d.git(&format!("echo > '{}'\nexec sleep 20\n", asked.display()));
    let mut check = d
        .command(&["settings", "check"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let kept = d
        .tmp()
        .join(format!("industry-settings-check-{}", check.id()));
    let begun = std::time::Instant::now();
    while !asked.exists() && begun.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let asks = asked.exists();
    d.git("exit 1\n");
    let while_it_lives = d.run(&["settings", "check"]);
    let stayed = kept.join("settings/industry.toml").exists();
    let locked = settings::hold_folder(&kept).is_none();
    check.kill().unwrap();
    check.wait().unwrap();
    assert!(asks, "the check never asked git");
    assert!(stayed, "the folder of a run that lives was removed");
    assert!(locked, "no lock is on the folder");
    assert!(
        !while_it_lives.contains("temporary folder"),
        "{while_it_lives}"
    );
    assert!(kept.exists(), "a killed run leaves its folder");

    let err = d.run(&["settings", "check"]);
    assert!(!kept.exists(), "the folder of a killed run stays: {err}");
    let name = kept.file_name().unwrap().to_str().unwrap();
    assert!(
        err.ends_with(&d.line(name)),
        "no line of the removal at the end: {err}"
    );
    assert!(err.starts_with("industry: plugin notes: "), "{err}");
    let left = std::fs::read_dir(d.tmp()).unwrap().count();
    assert_eq!(left, 0, "a check that ends leaves nothing");
}
