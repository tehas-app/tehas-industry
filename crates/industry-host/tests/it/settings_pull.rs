//! `finish_pull` on a real git, cut before and after each of its steps, and
//! with a person's hand between two of them
//! (tehas-app/tehas-industry#3273).

use std::cell::Cell;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use industry_host::finish_pull;
use provision::create::{Runner, System};
use provision::{FakeMachines, MachineHost, Machines, Output};

const FILE: &str = "factories/a/factory.toml";

/// The system's runner with something done before the call `at`: the run is
/// cut there, or a hand comes in between.
struct Between<'a> {
    calls: Cell<usize>,
    at: usize,
    act: &'a dyn Fn() -> io::Result<()>,
    machines: FakeMachines,
}

impl Between<'_> {
    fn step(&self) -> io::Result<()> {
        let n = self.calls.get();
        self.calls.set(n + 1);
        if n == self.at { (self.act)() } else { Ok(()) }
    }
}

impl Runner for Between<'_> {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.step()?;
        System.ask(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.step()?;
        System.run(program, args)
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.machines
    }

    fn machine_host(&self) -> impl MachineHost + '_ {
        &self.machines
    }
}

fn between(at: usize, act: &dyn Fn() -> io::Result<()>) -> Between<'_> {
    Between {
        calls: Cell::new(0),
        at,
        act,
        machines: FakeMachines::new(),
    }
}

/// A checkout that holds the tag v2, not committed, with the merge of the
/// same tag and of another file fetched.
struct Tree {
    root: testing::TestDir,
    checkout: PathBuf,
}

impl Tree {
    fn new() -> Tree {
        let root = testing::TestDir::new("industry-finish-pull");
        let checkout = root.join("checkout");
        let t = Tree { root, checkout };
        let up = t.root.join("upstream");
        t.git(&t.root, &["init", "-q", "-b", "main", "upstream"]);
        t.write(&up, "v1");
        std::fs::write(up.join("notes"), "one\n").unwrap();
        t.git(&up, &["add", "-A"]);
        t.git(&up, &["commit", "-qm", "one"]);
        t.git(&t.root, &["clone", "-q", "upstream", "checkout"]);
        t.write(&up, "v2");
        std::fs::write(up.join("notes"), "two\n").unwrap();
        t.git(&up, &["commit", "-qam", "two"]);
        t.write(&t.checkout, "v2");
        t.git(&t.checkout, &["fetch", "-q"]);
        t
    }

    fn write(&self, dir: &Path, tag: &str) {
        let at = dir.join(FILE);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, format!("tag = \"{tag}\"\n")).unwrap();
    }

    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let dir = dir.display().to_string();
        let mut words = vec![
            "-C",
            dir.as_str(),
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.org",
        ];
        words.extend(args);
        let words = argv_owners::git_argv(&words);
        let out = std::process::Command::new(words[0])
            .args(&words[1..])
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn tag(&self) -> String {
        std::fs::read_to_string(self.checkout.join(FILE)).unwrap()
    }

    fn status(&self) -> String {
        self.git(&self.checkout, &["status", "--porcelain"])
    }

    fn at_upstream(&self) -> bool {
        self.git(&self.checkout, &["rev-parse", "HEAD"])
            == self.git(&self.checkout, &["rev-parse", "@{upstream}"])
    }
}

/// How many commands a whole run is.
fn steps() -> usize {
    let t = Tree::new();
    let r = between(usize::MAX, &|| Ok(()));
    assert_eq!(finish_pull(&r, &t.checkout).unwrap(), [FILE]);
    assert!(t.at_upstream());
    assert_eq!(t.status(), "");
    r.calls.get()
}

/// Cut before any step, the tag stands in the file, the checkout is at the
/// one commit or the other, and the next run ends the pull.
#[test]
fn a_cut_between_any_two_steps_loses_nothing() {
    let steps = steps();
    assert!(steps > 5, "{steps}");
    for at in 0..steps {
        let t = Tree::new();
        let cut = || Err(io::Error::other("cut"));
        finish_pull(&between(at, &cut), &t.checkout).unwrap_err();
        assert_eq!(t.tag(), "tag = \"v2\"\n", "cut at {at}");
        assert!(!t.at_upstream(), "cut at {at}");
        assert_eq!(finish_pull(&System, &t.checkout).unwrap(), [FILE]);
        assert!(t.at_upstream(), "cut at {at}");
        assert_eq!(t.status(), "", "cut at {at}");
    }
}

/// An upgrade, or a person, writes the file between any two steps: what was
/// written stands, whether the pull went on or stopped.
#[test]
fn a_write_between_any_two_steps_stands() {
    for at in 0..steps() {
        let t = Tree::new();
        let hand = || {
            t.write(&t.checkout, "v3");
            Ok(())
        };
        let ended = finish_pull(&between(at, &hand), &t.checkout);
        assert_eq!(t.tag(), "tag = \"v3\"\n", "written at {at}");
        assert_eq!(t.at_upstream(), ended.is_ok(), "written at {at}");
        assert!(t.status().contains(FILE), "written at {at}");
    }
}

/// With nothing in the way there is nothing to finish: the pull failed for
/// another reason, and stays failed.
#[test]
fn a_checkout_with_no_such_change_is_left() {
    let t = Tree::new();
    t.write(&t.checkout, "v1");
    finish_pull(&System, &t.checkout).unwrap_err();
    assert!(!t.at_upstream());
}

/// The hook of an index write runs as often as for git's own merge over a
/// change that is staged: the module's questions and its write run none.
#[test]
fn the_steps_before_the_merge_run_no_hook() {
    let runs = |finish: bool| {
        let t = Tree::new();
        if !finish {
            t.git(&t.checkout, &["add", FILE]);
        }
        let ran = t.root.join("ran");
        let hooks = t.checkout.join(".git/hooks");
        std::fs::create_dir_all(&hooks).unwrap();
        for hook in ["post-index-change", "post-merge", "reference-transaction"] {
            let at = hooks.join(hook);
            std::fs::write(&at, format!("#!/bin/sh\necho {hook} >>{}\n", ran.display())).unwrap();
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        if finish {
            finish_pull(&System, &t.checkout).unwrap();
        } else {
            t.git(
                &t.checkout,
                &["merge", "--ff-only", "--quiet", "@{upstream}"],
            );
        }
        std::fs::read_to_string(&ran).unwrap()
    };
    let plain = runs(false);
    assert!(plain.contains("post-index-change"), "{plain}");
    assert_eq!(runs(true), plain);
}
