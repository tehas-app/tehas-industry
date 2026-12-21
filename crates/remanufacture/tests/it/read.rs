use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use remanufacture::read::{Product, Stop};
use testing::TestDir;

const DAY: i64 = 86_400;
const NOW: i64 = 1_800_000_000;

fn dir(name: &str) -> TestDir {
    TestDir::new(&format!("remanufacture-{name}"))
}

/// git in `dir`, with no settings of the host's and a fixed time.
fn git(dir: &Path, at: i64, args: &[&str]) -> String {
    let date = format!("@{at} +0000");
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .env("GIT_AUTHOR_DATE", &date)
        .env("GIT_COMMITTER_DATE", &date)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn write(root: &Path, path: &str, text: &[u8]) {
    let p = root.join(path);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
}

fn commit(root: &Path, at: i64, files: &[(&str, &[u8])]) {
    for (p, t) in files {
        write(root, p, t);
    }
    git(root, at, &["add", "-A"]);
    git(root, at, &["commit", "-q", "-m", "change"]);
}

/// A product repository as a clone of github.com/acme/app looks: an old
/// module nothing names, an old one the code names, a fresh one, a binary
/// file and files at the top.
fn product(d: &Path) -> PathBuf {
    let root = d.join("app");
    fs::create_dir_all(&root).unwrap();
    git(&root, NOW, &["init", "-q", "-b", "main"]);
    let old = NOW - 500 * DAY;
    commit(
        &root,
        old,
        &[
            ("README.md", b"# app\n"),
            ("crates/legacy/src/lib.rs", b"a\nb\nc\n"),
            ("crates/parser/src/lib.rs", b"1\n2\n3\n4\n"),
            ("crates/parser/logo.png", b"\x89PNG\0\0\0"),
        ],
    );
    commit(
        &root,
        NOW - 10 * DAY,
        &[("crates/core/src/lib.rs", b"use parser::x;\nfn f() {}\n")],
    );
    commit(
        &root,
        NOW - 5 * DAY,
        &[("crates/core/src/lib.rs", b"use parser::x;\nfn g() {}\n")],
    );
    git(
        &root,
        NOW,
        &["remote", "add", "origin", "https://github.com/acme/app.git"],
    );
    let head = git(&root, NOW, &["rev-parse", "HEAD"]);
    git(
        &root,
        NOW,
        &["update-ref", "refs/remotes/origin/main", head.trim()],
    );
    git(
        &root,
        NOW,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    root
}

fn refused(r: Result<Product, Stop>) -> String {
    match r {
        Err(Stop::Refused(why)) => why,
        Err(Stop::Failed(why)) => panic!("failed, not refused: {why}"),
        Ok(p) => panic!("opened at {:?}", p.at),
    }
}

#[test]
fn counts_modules_at_the_default_branch_without_a_tag() {
    let d = dir("branch");
    let root = product(d.path());
    let p = Product::open(&root, "acme/app").unwrap();
    assert_eq!(p.at.kind, "branch");
    assert_eq!(p.at.name, "main");
    let modules = p.modules(2, NOW - 90 * DAY).unwrap();
    let get = |path: &str| modules.iter().find(|m| m.path == path).unwrap();
    assert_eq!(modules.len(), 4, "{modules:?}");

    let legacy = get("crates/legacy");
    assert_eq!((legacy.files, legacy.lines), (1, 3));
    assert_eq!(legacy.last_commit, Some(NOW - 500 * DAY));
    assert_eq!(legacy.recent_commits, 0);
    assert_eq!(legacy.referenced_by, 0);

    // The binary file is a file, but no lines.
    let parser = get("crates/parser");
    assert_eq!((parser.files, parser.lines), (2, 4));
    assert_eq!(parser.referenced_by, 1);

    let core = get("crates/core");
    assert_eq!(core.last_commit, Some(NOW - 5 * DAY));
    assert_eq!(core.recent_commits, 2);

    assert_eq!(get(".").lines, 1);

    let ranked = remanufacture::rank(&modules, NOW, remanufacture::Rule::default());
    let order: Vec<(&str, remanufacture::Verdict)> = ranked
        .iter()
        .map(|r| (r.module.path.as_str(), r.verdict))
        .collect();
    use remanufacture::Verdict::*;
    assert_eq!(
        order,
        [
            ("crates/parser", Remanufacture),
            (".", Remanufacture),
            ("crates/core", Remanufacture),
            ("crates/legacy", Remove),
        ]
    );
}

#[test]
fn reads_the_newest_release_tag_not_the_branch() {
    let d = dir("tag");
    let root = product(d.path());
    let first = git(&root, NOW, &["rev-list", "--max-parents=0", "HEAD"]);
    git(&root, NOW, &["tag", "v0.9.0", first.trim()]);
    git(&root, NOW, &["tag", "-a", "-m", "r", "v0.10.0", "HEAD~1"]);
    git(&root, NOW, &["tag", "v1.0.0-rc1", "HEAD"]);
    let p = Product::open(&root, "acme/app").unwrap();
    assert_eq!(p.at.kind, "tag");
    assert_eq!(p.at.name, "v0.10.0");
    let at = git(&root, NOW, &["rev-parse", "HEAD~1"]);
    assert_eq!(p.at.commit, at.trim());
    let modules = p.modules(2, NOW - 90 * DAY).unwrap();
    let core = modules.iter().find(|m| m.path == "crates/core").unwrap();
    // The commit after the tag is not counted.
    assert_eq!(core.last_commit, Some(NOW - 10 * DAY));
    assert_eq!(core.recent_commits, 1);
}

#[test]
fn the_depth_sets_the_modules() {
    let d = dir("depth");
    let root = product(d.path());
    let p = Product::open(&root, "acme/app").unwrap();
    let paths: Vec<String> = p
        .modules(1, 0)
        .unwrap()
        .into_iter()
        .map(|m| m.path)
        .collect();
    assert_eq!(paths, [".", "crates"]);
}

#[test]
fn a_clone_of_another_repository_is_refused() {
    let d = dir("other");
    let root = product(d.path());
    let why = refused(Product::open(&root, "acme/other"));
    assert!(why.contains("is not github.com/acme/other"), "{why}");
}

/// The clone's origin is read trimmed and matched to the repository with no
/// regard to case, in every form git writes a remote of GitHub, SSH over
/// HTTPS included.
#[test]
fn the_origin_is_matched_by_its_github_forms() {
    let d = dir("origin-forms");
    let root = product(d.path());
    for origin in [
        "https://github.com/acme/app",
        "https://github.com/acme/app/",
        "https://github.com/Acme/App.git",
        "git@github.com:acme/app.git",
        "ssh://git@github.com/acme/app.git/",
        "ssh://git@ssh.github.com:443/acme/app.git",
        "ssh://git@ssh.github.com/acme/app.git",
        " https://github.com/acme/app.git ",
    ] {
        git(&root, NOW, &["remote", "set-url", "origin", origin]);
        Product::open(&root, "acme/app").unwrap_or_else(|e| panic!("{origin}: {e:?}"));
        Product::open(&root, "ACME/APP").unwrap_or_else(|e| panic!("{origin}: {e:?}"));
    }
    for origin in [
        "http://github.com/acme/app.git",
        "https://github.com/acme/app//",
        "https://github.com/acme",
        "https://github.com/../app",
        "https://github.com.evil.example/acme/app.git",
        "git@ssh.github.com:acme/app.git",
        "ssh://git@github.com:22/acme/app.git",
        "/srv/acme/app.git",
        "https://github.com:443/acme/app.git",
        "https://user:token@github.com/acme/app.git",
        "https://gitlab.com/acme/app.git",
        "https://github.com/acme/app/tree/main",
        "https://github.com/acme/app.git.git",
    ] {
        git(&root, NOW, &["remote", "set-url", "origin", origin]);
        let why = refused(Product::open(&root, "acme/app"));
        assert!(
            why.contains(&format!("origin {origin:?} is not github.com/acme/app")),
            "{origin}: {why}"
        );
    }
}

#[test]
fn a_directory_that_is_not_a_clone_is_refused() {
    let d = dir("none");
    let why = refused(Product::open(d.path(), "acme/app"));
    assert!(why.contains("not a git clone"), "{why}");
    let why = refused(Product::open(&d.path().join("missing"), "acme/app"));
    assert!(why.contains("not a git clone"), "{why}");
}

#[test]
fn a_git_that_never_answers_stops_at_the_bound() {
    let d = dir("hung");
    let git = d.path().join("git");
    testing::write_exe(&git, "#!/bin/sh\nexec sleep 30\n");
    let bound = std::time::Duration::from_millis(300);
    let started = std::time::Instant::now();
    // A hung git says nothing of the clone: the count failed, it was not
    // refused, so industry does not call it a bad setting.
    let got = Product::open_with(d.path(), "acme/app", git.to_str().unwrap(), bound);
    let why = match got {
        Err(Stop::Failed(why)) => why,
        other => panic!("not a failure: {:?}", other.err()),
    };
    assert!(why.contains("no answer in"), "{why}");
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(10), "{took:?}");
}

#[test]
fn a_shallow_clone_is_refused() {
    let d = dir("shallow");
    let root = product(d.path());
    let url = format!("file://{}", root.display());
    let shallow = d.path().join("shallow");
    git(
        d.path(),
        NOW,
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            &url,
            shallow.to_str().unwrap(),
        ],
    );
    git(
        &shallow,
        NOW,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/acme/app.git",
        ],
    );
    let why = refused(Product::open(&shallow, "acme/app"));
    assert!(why.contains("shallow"), "{why}");
}

#[test]
fn no_tag_and_no_default_branch_is_refused() {
    let d = dir("nohead");
    let root = product(d.path());
    git(
        &root,
        NOW,
        &["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"],
    );
    let why = refused(Product::open(&root, "acme/app"));
    assert!(why.contains("no release tag"), "{why}");
}

#[test]
fn reading_writes_nothing_to_the_clone() {
    let d = dir("readonly");
    let root = product(d.path());
    let before = listing(&root);
    let p = Product::open(&root, "acme/app").unwrap();
    p.modules(2, 0).unwrap();
    assert_eq!(listing(&root), before);
}

/// Every path under `dir` with its size and modification time.
fn listing(dir: &Path) -> Vec<(PathBuf, u64, std::time::SystemTime)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let meta = e.metadata().unwrap();
            if meta.is_dir() {
                todo.push(e.path());
            }
            out.push((e.path(), meta.len(), meta.modified().unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn a_module_s_tree_is_its_directory_s_and_changes_with_it() {
    let d = dir("tree");
    let root = product(d.path());
    let p = Product::open(&root, "acme/app").unwrap();
    let legacy = p.tree("crates/legacy").unwrap().unwrap();
    let want = git(&root, NOW, &["rev-parse", "HEAD:crates/legacy"]);
    assert_eq!(legacy, want.trim());
    let top = git(&root, NOW, &["rev-parse", "HEAD^{tree}"]);
    assert_eq!(p.tree(".").unwrap().as_deref(), Some(top.trim()));
    assert_eq!(p.tree("crates/missing").unwrap(), None);
    assert_eq!(p.tree("README.md").unwrap(), None, "a file is not a module");
    assert_eq!(p.tree("crates/*").unwrap(), None, "a path, not a pattern");
    assert_eq!(p.tree("crates/legacy/").unwrap(), None);

    commit(&root, NOW, &[("crates/legacy/src/lib.rs", b"a\nb\n")]);
    commit(&root, NOW, &[("crates/core/src/new.rs", b"x\n")]);
    let head = git(&root, NOW, &["rev-parse", "HEAD"]);
    git(
        &root,
        NOW,
        &["update-ref", "refs/remotes/origin/main", head.trim()],
    );
    let p = Product::open(&root, "acme/app").unwrap();
    assert_ne!(p.tree("crates/legacy").unwrap().unwrap(), legacy);
    let parser = git(&root, NOW, &["rev-parse", "HEAD~2:crates/parser"]);
    assert_eq!(
        p.tree("crates/parser").unwrap().as_deref(),
        Some(parser.trim()),
        "a module nothing touched keeps its tree"
    );
}
