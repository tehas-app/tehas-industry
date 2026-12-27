//! The check of the pins, on small repositories made here: no test reaches
//! the network.

use testing::TestDir;

use xtask::root;

use super::*;

/// A repository with one commit, tagged `v2.2.0`, on the branch `v2.2`.
struct Repo(TestDir);

impl Repo {
    fn new() -> Repo {
        let repo = Repo(TestDir::new("xtask-pins"));
        repo.git(&["init", "-q", "-b", "v2.2"]);
        repo.commit("first").tag("v2.2.0");
        repo
    }

    /// Git here with no settings of the host's.
    fn git(&self, args: &[&str]) -> &Repo {
        let words = argv_owners::git_argv(args);
        let out = Command::new(words[0])
            .args(["-c", "user.name=t", "-c", "user.email=t@example.test"])
            .args(&words[1..])
            .current_dir(self.0.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        self
    }

    /// A commit that adds the file `name`.
    fn commit(&self, name: &str) -> &Repo {
        std::fs::write(self.0.join(name), name).unwrap();
        self.git(&["add", "."]).git(&["commit", "-q", "-m", name])
    }

    /// An annotated tag, as a release has.
    fn tag(&self, tag: &str) -> &Repo {
        self.git(&["tag", "-a", "-m", tag, tag])
    }

    fn pin(&self, tag: &str) -> Held {
        Held {
            files: vec!["the.pin".to_owned()],
            repo: self.0.to_string_lossy().into_owned(),
            tag: tag.to_owned(),
            commit: None,
        }
    }

    fn ask(&self, tag: &str) -> Result<Vec<String>, String> {
        ask(&self.pin(tag))
    }
}

fn ask(pin: &Held) -> Result<Vec<String>, String> {
    asked(pin, &TestDir::new("xtask-pins-scratch"), LIMIT)
}

/// The newer line leaves the older one before its patch `v2.2.1`.
fn parted() -> Repo {
    let repo = Repo::new();
    repo.git(&["branch", "v2.3"])
        .commit("patch")
        .tag("v2.2.1")
        .git(&["checkout", "-q", "v2.3"])
        .commit("newer");
    repo
}

#[test]
fn a_pin_without_the_newest_patch_fails_and_names_both_tags() {
    let repo = parted();
    repo.tag("v2.3.0-alpha.1");
    let why = repo.ask("v2.3.0-alpha.1").unwrap_err();
    assert!(why.contains("v2.3.0-alpha.1 does not hold v2.2.1"), "{why}");
}

#[test]
fn a_pin_with_the_newest_patch_passes() {
    let repo = parted();
    repo.git(&["merge", "-q", "--no-ff", "-m", "Merge v2.2.1", "v2.2.1"])
        .tag("v2.3.0-alpha.1");
    let said = repo.ask("v2.3.0-alpha.1").unwrap();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].ends_with("v2.3.0-alpha.1 holds v2.2.1"), "{said:?}");

    // The next patch comes out: the same pin holds the last one alone.
    repo.git(&["checkout", "-q", "v2.2"])
        .commit("patch-2")
        .tag("v2.2.2");
    let why = repo.ask("v2.3.0-alpha.1").unwrap_err();
    assert!(why.contains("does not hold v2.2.2"), "{why}");
}

#[test]
fn a_patch_squashed_into_the_newer_line_is_not_held() {
    let repo = parted();
    repo.git(&["merge", "-q", "--squash", "v2.2.1"])
        .git(&["commit", "-q", "-m", "v2.2.1"])
        .tag("v2.3.0-alpha.1");
    assert!(repo.0.join("patch").is_file(), "the patch's file is there");
    let why = repo.ask("v2.3.0-alpha.1").unwrap_err();
    assert!(why.contains("does not hold v2.2.1"), "{why}");
    assert!(
        why.contains("a merge commit that keeps both parents"),
        "{why}"
    );
    assert!(why.contains("A squash or a cherry-pick is not"), "{why}");
}

#[test]
fn a_candidate_of_the_older_line_is_no_patch() {
    let repo = Repo::new();
    repo.git(&["branch", "v2.3"])
        .commit("candidate")
        .tag("v2.2.1-rc.1")
        .git(&["checkout", "-q", "v2.3"])
        .commit("newer")
        .tag("v2.3.0-alpha.1");
    let said = repo.ask("v2.3.0-alpha.1").unwrap();
    assert!(said[0].ends_with("holds v2.2.0"), "{said:?}");
}

#[test]
fn an_older_line_without_a_published_patch_is_said_and_passes() {
    let repo = Repo::new();
    repo.git(&["tag", "v2.1.0-beta.1"]);
    let said = repo.ask("v2.2.0").unwrap();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].ends_with("no older line has a published patch"),
        "{said:?}"
    );

    let first = Repo::new();
    let said = first.ask("v2.2.0").unwrap();
    assert!(
        said[0].ends_with("no older line has a published patch"),
        "{said:?}"
    );
}

/// Of several older lines the one right before the pin's is asked about.
#[test]
fn the_line_right_before_the_pin_s_is_the_one_asked() {
    let repo = parted();
    repo.git(&["tag", "v2.1.0", "v2.2.0"]).tag("v2.3.0-alpha.1");
    let why = repo.ask("v2.3.0-alpha.1").unwrap_err();
    assert!(why.contains("does not hold v2.2.1"), "{why}");
}

/// A line of prereleases alone between the two does not hide the patch.
#[test]
fn the_nearest_older_line_that_has_a_patch_is_asked() {
    let repo = parted();
    repo.tag("v2.3.0-alpha.1")
        .commit("next")
        .tag("v2.4.0-alpha.1");
    let why = repo.ask("v2.4.0-alpha.1").unwrap_err();
    assert!(why.contains("does not hold v2.2.1"), "{why}");
}

/// A pin may itself be on the older line, as a plugin's is until its newer
/// line is taken.
#[test]
fn a_pin_that_stayed_on_an_older_line_holds_that_line_s_newest_patch() {
    let repo = parted();
    // While no newer line has a tag, the pin's line is the newest.
    assert!(repo.ask("v2.2.0").unwrap()[0].ends_with("no older line has a published patch"));
    repo.tag("v2.3.0-alpha.1");
    let why = repo.ask("v2.2.0").unwrap_err();
    assert!(why.contains("v2.2.0 does not hold v2.2.1"), "{why}");
    let said = repo.ask("v2.2.1").unwrap();
    assert!(said[0].ends_with("v2.2.1 holds v2.2.1"), "{said:?}");
}

#[test]
fn what_cannot_be_read_is_not_found_out_and_no_pass() {
    let repo = parted();
    repo.tag("v2.3.0-alpha.1");
    let gone = Held {
        repo: repo.0.join("gone").to_string_lossy().into_owned(),
        ..repo.pin("v2.3.0-alpha.1")
    };
    let why = ask(&gone).unwrap_err();
    assert!(why.contains("NOT FOUND OUT"), "{why}");

    // The pinned tag is not among the published ones.
    let why = repo.ask("v2.3.0-alpha.2").unwrap_err();
    assert!(why.contains("NOT FOUND OUT"), "{why}");
    assert!(why.contains("no tag v2.3.0-alpha.2"), "{why}");

    // The tags are listed, and the patch's commit cannot be fetched.
    let patch = git(
        &["-C", &repo.pin("").repo, "rev-parse", "v2.2.1^{commit}"],
        LIMIT,
    )
    .unwrap();
    let (folder, file) = patch.trim().split_at(2);
    std::fs::remove_file(repo.0.join(format!(".git/objects/{folder}/{file}"))).unwrap();
    let why = repo.ask("v2.3.0-alpha.1").unwrap_err();
    assert!(why.contains("NOT FOUND OUT"), "{why}");
}

/// Git's answer about a commit it does not have is neither yes nor no.
#[test]
fn git_s_own_failure_is_no_answer() {
    let repo = Repo::new();
    let at = |rev: &str| {
        let sha = git(&["-C", &repo.pin("").repo, "rev-parse", rev], LIMIT).unwrap();
        Commit::parse(sha.trim()).unwrap()
    };
    let (here, none) = (
        at("v2.2.0^{commit}"),
        Commit::parse(&"a".repeat(40)).unwrap(),
    );
    let tag = "v2.2.0";
    let ask = |patch: &Commit| {
        let scratch = TestDir::new("xtask-pins-scratch");
        holds(
            &repo.pin("").repo,
            (tag, &here),
            (tag, patch),
            &scratch,
            LIMIT,
        )
    };
    assert_eq!(ask(&here), Ok(true));
    let why = ask(&none).unwrap_err();
    assert!(why.contains("merge-base"), "{why}");
}

/// A server that takes the call and never answers.
#[test]
fn a_repository_that_does_not_answer_in_time_is_not_found_out() {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let pin = Held {
        repo: format!("git://{}/silent", silent.local_addr().unwrap()),
        ..Repo::new().pin("v2.2.0")
    };
    // The answer comes from the limit: without one the test's own server
    // goes away after ten seconds, and git says something else.
    let over = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(10));
        drop(silent);
    });
    let limit = Duration::from_millis(500);
    let why = asked(&pin, &TestDir::new("xtask-pins-scratch"), limit).unwrap_err();
    assert!(!over.is_finished(), "{why}");
    assert!(why.contains("NOT FOUND OUT"), "{why}");
    assert!(why.contains("no answer in 500ms"), "{why}");
}

#[test]
fn a_tag_that_names_another_commit_than_the_pin_is_refused() {
    let repo = Repo::new();
    let pin = Held {
        commit: Some(Commit::parse(&"a".repeat(40)).unwrap()),
        ..repo.pin("v2.2.0")
    };
    let why = ask(&pin).unwrap_err();
    assert!(why.contains("the pin names commit aaaa"), "{why}");
}

#[test]
fn every_pin_is_asked_when_one_fails() {
    let (bad, good) = (parted(), Repo::new());
    bad.tag("v2.3.0-alpha.1");
    let pins = [
        bad.pin("v2.3.0-alpha.1"),
        good.pin("v2.2.0"),
        bad.pin("v2.3.0-alpha.9"),
    ];
    let (held, not) = all(&pins);
    assert_eq!((held.len(), not.len()), (1, 2), "{held:?} {not:?}");
}

/// What this tree pins, whatever the tags are today: the factory once for
/// its three files, the plugin industry ships, and the Interface.
#[test]
fn every_pin_of_this_tree_is_found() {
    let held = held(&root()).unwrap();
    let of = |file: &str| -> Vec<&Held> {
        held.iter()
            .filter(|h| h.files.iter().any(|f| f == file))
            .collect()
    };
    for file in [
        "vendor/tehas/MANIFEST",
        ADAPTER_PIN,
        FRONT_PIN,
        COMPONENT_PIN,
        "vendor/tehas/api/plugins-default",
        "Cargo.lock",
    ] {
        assert!(!of(file).is_empty(), "{file}: {held:?}");
    }
    let named = |file: &str, end: &str| of(file).iter().all(|h| h.repo.ends_with(end));
    assert!(named(FRONT_PIN, "/tehas-factory"), "{held:?}");
    assert!(named("Cargo.lock", "/tehas-interface"), "{held:?}");
    assert!(
        held.iter().all(|h| h.repo.starts_with("https://")),
        "{held:?}"
    );
}

#[test]
fn two_files_of_one_release_are_one_pin_and_of_two_are_two() {
    let commit = |c: char| Some(Commit::parse(&c.to_string().repeat(40)).unwrap());
    let mut out = Vec::new();
    for (file, tag, at) in [
        ("a", "v1.0.0", None),
        ("b", "v1.0.0", commit('b')),
        ("c", "v1.0.0", commit('c')),
        ("d", "v1.0.1", None),
    ] {
        add(&mut out, file.to_owned(), "r", tag, at).unwrap();
    }
    let files: Vec<_> = out.iter().map(|h| h.files.join(" ")).collect();
    assert_eq!(files, ["a b", "c", "d"]);
    assert_eq!(out[0].commit, commit('b'));
    let why = add(&mut out, "e".to_owned(), "r", "main", None).unwrap_err();
    assert!(why.contains("not a release tag"), "{why}");
}

#[test]
fn a_crate_that_is_taken_by_no_tag_is_refused() {
    let at = "a".repeat(40);
    let lock = |what: &str| format!("source = \"git+https://example.test/r?{what}#{at}\"\n");
    assert_eq!(locked(&lock("tag=v1.0.0")).unwrap().len(), 1);
    let why = locked(&lock("branch=main")).unwrap_err();
    assert!(why.contains("not taken by a tag"), "{why}");
}

/// The last lines of the release's own checks, run with a cargo that ends
/// with `rc`: whether they ended well, and what they printed.
fn last_checks(rc: u8) -> (bool, String) {
    let script = std::fs::read_to_string(root().join("scripts/pack-release_test.sh")).unwrap();
    let from = |mark: &str| &script[script.find(mark).unwrap_or_else(|| panic!("no {mark}"))..];
    let (fail, _) = from("fail() {").split_once("\n}\n").unwrap();
    let last = from("\n# The pins, asked");
    let dir = TestDir::new("xtask-pins-checks");
    let cargo = dir.join("cargo");
    std::fs::write(&cargo, format!("#!/bin/sh\nexit {rc}\n")).unwrap();
    std::fs::set_permissions(&cargo, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap();
    let out = Command::new("bash")
        .args([
            "-c",
            &format!("set -euo pipefail\nroot=.\n{fail}\n}}\n{last}"),
        ])
        .env("PATH", format!("{}:{path}", dir.to_string_lossy()))
        .output()
        .unwrap();
    let said = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8(said).unwrap())
}

#[test]
fn the_release_s_own_checks_end_where_the_pins_do_not_pass() {
    assert_eq!(last_checks(0), (true, "pack-release: ok\n".to_owned()));
    let (passed, said) = last_checks(1);
    assert!(!passed, "{said}");
    assert!(
        said.contains("the check of the pins did not pass"),
        "{said}"
    );
    assert!(!said.contains("ok"), "{said}");
}

/// The step is worth nothing where nobody runs it: the steps of a release
/// name it before the tag, and the release's own checks run it.
#[test]
fn a_release_asks_the_pins() {
    let read = |file: &str| std::fs::read_to_string(root().join(file)).unwrap();
    let checks = read("scripts/pack-release_test.sh");
    assert!(
        checks
            .lines()
            .any(|l| l == r#"(cd "$root" && cargo run -q -p xtask --locked -- pins) ||"#),
        "the release's own checks do not ask the pins"
    );
    let steps = read("AGENTS.md");
    let (_, tagging) = steps.split_once("Check again just before tagging").unwrap();
    let (tagging, _) = tagging.split_once("\n4. ").unwrap();
    assert!(
        tagging.contains("`cargo xtask pins`"),
        "the steps before a tag do not name the check of the pins"
    );
    assert!(!read("scripts/verify.sh").contains("xtask --locked -- pins"));
}
