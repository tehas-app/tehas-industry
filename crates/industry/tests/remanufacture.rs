//! `industry remanufacture count`, run as the command: the inventory of a
//! factory's product, and what stops it before the product is read.

use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const DAY: i64 = 86_400;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "industry-remanufacture-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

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

fn commit(root: &Path, at: i64, files: &[(&str, &str)]) {
    for (p, t) in files {
        let p = root.join(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, t).unwrap();
    }
    git(root, at, &["add", "-A"]);
    git(root, at, &["commit", "-q", "-m", "change"]);
}

/// The example settings in `d/repo`, and a clone of acme-web's product,
/// github.com/example-org/acme-web, in `d/clone`, tagged v1.0.0.
fn setup(d: &Dir) -> (PathBuf, PathBuf) {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let repo = d.0.join("repo");
    copy_tree(&example, &repo);
    let clone = d.0.join("clone");
    std::fs::create_dir_all(&clone).unwrap();
    let t = now();
    git(&clone, t, &["init", "-q", "-b", "main"]);
    commit(
        &clone,
        t - 600 * DAY,
        &[
            ("README.md", "# acme-web\n"),
            ("crates/old/src/lib.rs", "a\nb\nc\nd\n"),
            ("crates/unused/src/lib.rs", "x\n"),
        ],
    );
    commit(
        &clone,
        t - 3 * DAY,
        &[("crates/web/src/main.rs", "use old::page;\n")],
    );
    git(&clone, t, &["tag", "v1.0.0"]);
    git(
        &clone,
        t,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/example-org/acme-web.git",
        ],
    );
    (repo, clone)
}

fn count(repo: &Path, factory: &str, clone: &Path, json: bool) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_industry"));
    c.args(["remanufacture", "count", factory, "--repo"])
        .arg(repo)
        .arg("--clone")
        .arg(clone);
    if json {
        c.arg("--json");
    }
    c.output().expect("the command runs")
}

#[test]
fn ranks_the_product_s_modules_as_json() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let out = count(&repo, "acme-web", &clone, true);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(r["factory"], "acme-web");
    assert_eq!(r["repo"], "example-org/acme-web");
    assert_eq!(r["at"]["kind"], "tag");
    assert_eq!(r["at"]["name"], "v1.0.0");
    assert_eq!(r["depth"], 2);
    let order: Vec<(&str, &str)> = r["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["path"].as_str().unwrap(), m["verdict"].as_str().unwrap()))
        .collect();
    assert_eq!(
        order,
        [
            ("crates/old", "remanufacture"),
            (".", "remanufacture"),
            ("crates/web", "remanufacture"),
            ("crates/unused", "remove"),
        ]
    );
    assert_eq!(r["modules"][0]["lines"], 4);
    assert_eq!(r["modules"][0]["idle_days"], 600);
    assert_eq!(r["modules"][0]["referenced_by"], 1);
    assert_eq!(r["modules"][2]["recent_commits"], 1);
}

#[test]
fn prints_a_table_by_default() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let out = count(&repo, "acme-web", &clone, false);
    assert_eq!(out.status.code(), Some(0));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.starts_with("acme-web (example-org/acme-web) at tag v1.0.0"),
        "{text}"
    );
    assert_eq!(text.lines().count(), 6, "{text}");
}

#[test]
fn the_factory_sets_the_depth() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let toml = repo.join("factories/acme-web/factory.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, format!("{text}\n[remanufacture]\ndepth = 1\n")).unwrap();
    let out = count(&repo, "acme-web", &clone, true);
    assert_eq!(out.status.code(), Some(0));
    let r: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(r["depth"], 1);
    let paths: Vec<&str> = r["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["path"].as_str().unwrap())
        .collect();
    // The root is older than anything under crates/, which changed 3 days ago.
    assert_eq!(paths, [".", "crates"]);
}

#[test]
fn a_depth_out_of_range_stops_it_with_78() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let toml = repo.join("factories/acme-web/factory.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    std::fs::write(&toml, format!("{text}\n[remanufacture]\ndepth = 9\n")).unwrap();
    let out = count(&repo, "acme-web", &clone, true);
    assert_eq!(out.status.code(), Some(78));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("remanufacture depth 9"));
}

#[test]
fn an_unknown_factory_stops_it_with_78() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let out = count(&repo, "nope", &clone, true);
    assert_eq!(out.status.code(), Some(78));
    assert!(out.stdout.is_empty());
    assert!(String::from_utf8_lossy(&out.stderr).contains("nope: no such factory"));
}

#[test]
fn a_clone_of_another_repository_stops_it_with_78() {
    let d = dir();
    let (repo, clone) = setup(&d);
    git(
        &clone,
        now(),
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/example-org/other.git",
        ],
    );
    let out = count(&repo, "acme-web", &clone, true);
    assert_eq!(out.status.code(), Some(78));
    assert!(out.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("is not github.com/example-org/acme-web")
    );
}

#[test]
fn a_missing_clone_stops_it_with_78() {
    let d = dir();
    let (repo, _) = setup(&d);
    let out = count(&repo, "acme-web", &d.0.join("missing"), true);
    assert_eq!(out.status.code(), Some(78));
    assert!(out.stdout.is_empty());
}

#[test]
fn a_missing_clone_flag_is_a_bad_argument() {
    let d = dir();
    let (repo, _) = setup(&d);
    let out = Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["remanufacture", "count", "acme-web", "--repo"])
        .arg(&repo)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(64));
}

fn sent(repo: &Path, args: &[&str], clone: &Path, state: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["remanufacture", "sent"])
        .args(args)
        .arg("--repo")
        .arg(repo)
        .arg("--clone")
        .arg(clone)
        .arg("--state")
        .arg(state)
        .output()
        .expect("the command runs")
}

fn count_in(repo: &Path, clone: &Path, state: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_industry"))
        .args(["remanufacture", "count", "acme-web", "--json", "--repo"])
        .arg(repo)
        .arg("--clone")
        .arg(clone)
        .arg("--state")
        .arg(state)
        .output()
        .expect("the command runs")
}

/// Each module's path and the backlog issue count marks it with.
fn marks(out: &Output) -> Vec<(String, Option<u64>)> {
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let r: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    r["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["path"].as_str().unwrap().to_owned(), m["sent"].as_u64()))
        .collect()
}

fn mark_of(out: &Output, module: &str) -> Option<u64> {
    marks(out).into_iter().find(|(m, _)| m == module).unwrap().1
}

fn state(d: &Dir) -> PathBuf {
    let s = d.0.join("state");
    std::fs::create_dir_all(&s).unwrap();
    s
}

#[test]
fn a_module_sent_is_marked_and_not_sent_again_until_it_changes() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let st = state(&d);
    assert!(
        marks(&count_in(&repo, &clone, &st))
            .iter()
            .all(|(_, s)| s.is_none())
    );

    let out = sent(&repo, &["acme-web", "crates/old", "12"], &clone, &st);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("sent as #12 at tag v1.0.0"));
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(st.join("remanufacture-acme-web.json")).unwrap())
            .unwrap();
    assert_eq!(record["factory"], "acme-web");
    assert_eq!(record["modules"]["crates/old"]["backlog"], 12);
    assert_eq!(record["modules"]["crates/old"]["at"], "tag v1.0.0");
    let tree = git(&clone, now(), &["rev-parse", "v1.0.0:crates/old"]);
    assert_eq!(record["modules"]["crates/old"]["tree"], tree.trim());

    assert_eq!(
        mark_of(&count_in(&repo, &clone, &st), "crates/old"),
        Some(12)
    );

    let again = sent(&repo, &["acme-web", "crates/old", "13"], &clone, &st);
    assert_eq!(again.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&again.stderr).contains("sent as #12"));

    // A commit to another module, released: crates/old is still the same.
    commit(
        &clone,
        now(),
        &[("crates/web/src/main.rs", "use old::x;\n")],
    );
    git(&clone, now(), &["tag", "v1.1.0"]);
    assert_eq!(
        mark_of(&count_in(&repo, &clone, &st), "crates/old"),
        Some(12)
    );

    // A change to it that is not released yet is not read.
    commit(&clone, now(), &[("crates/old/src/lib.rs", "a\n")]);
    assert_eq!(
        mark_of(&count_in(&repo, &clone, &st), "crates/old"),
        Some(12)
    );

    git(&clone, now(), &["tag", "v1.2.0"]);
    assert_eq!(mark_of(&count_in(&repo, &clone, &st), "crates/old"), None);
    let out = sent(&repo, &["acme-web", "crates/old", "14"], &clone, &st);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        mark_of(&count_in(&repo, &clone, &st), "crates/old"),
        Some(14)
    );
}

#[test]
fn count_without_state_marks_nothing() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let st = state(&d);
    let out = sent(&repo, &["acme-web", "crates/old", "12"], &clone, &st);
    assert_eq!(out.status.code(), Some(0));
    let plain = count(&repo, "acme-web", &clone, true);
    assert!(marks(&plain).iter().all(|(_, s)| s.is_none()));
}

#[test]
fn sent_refuses_an_unknown_factory_with_78_and_writes_nothing() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let st = state(&d);
    let out = sent(&repo, &["nope", "crates/old", "12"], &clone, &st);
    assert_eq!(out.status.code(), Some(78));
    assert!(String::from_utf8_lossy(&out.stderr).contains("nope: no such factory"));
    assert_eq!(std::fs::read_dir(&st).unwrap().count(), 0);
}

#[test]
fn sent_refuses_a_module_that_is_not_one_with_78_and_writes_nothing() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let st = state(&d);
    for module in [
        "crates/gone",
        "crates",
        "README.md",
        "crates/old/src",
        "/etc",
    ] {
        let out = sent(&repo, &["acme-web", module, "12"], &clone, &st);
        assert_eq!(out.status.code(), Some(78), "{module}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("not a module of acme-web"),
            "{module}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    assert!(!st.join("remanufacture-acme-web.json").exists());
}

#[test]
fn a_backlog_number_that_is_not_a_positive_integer_is_a_bad_argument() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let st = state(&d);
    for n in ["0", "-1", "abc", "#12", ""] {
        let out = sent(&repo, &["acme-web", "crates/old", n], &clone, &st);
        assert_eq!(out.status.code(), Some(64), "{n:?}");
    }
    assert_eq!(std::fs::read_dir(&st).unwrap().count(), 0);
}

#[test]
fn a_missing_state_directory_stops_both_with_78() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let missing = d.0.join("missing");
    let out = sent(&repo, &["acme-web", "crates/old", "12"], &clone, &missing);
    assert_eq!(out.status.code(), Some(78));
    assert!(!missing.exists());
    let out = count_in(&repo, &clone, &missing);
    assert_eq!(out.status.code(), Some(78));
    assert!(out.stdout.is_empty());
}

#[test]
fn a_record_that_does_not_read_stops_both_with_78_and_is_kept() {
    let d = dir();
    let (repo, clone) = setup(&d);
    let st = state(&d);
    let file = st.join("remanufacture-acme-web.json");
    for bad in [
        "not json",
        r#"{"factory":"other","modules":{}}"#,
        r#"{"factory":"acme-web","modules":{"../x":{"tree":"a","commit":"b","at":"tag v1.0.0","backlog":1,"time":0}}}"#,
        r#"{"factory":"acme-web","modules":{"crates/old":{"tree":"a","commit":"b","at":"tag v1.0.0","backlog":0,"time":0}}}"#,
    ] {
        std::fs::write(&file, bad).unwrap();
        let out = count_in(&repo, &clone, &st);
        assert_eq!(out.status.code(), Some(78), "{bad}");
        assert!(out.stdout.is_empty());
        let out = sent(&repo, &["acme-web", "crates/old", "12"], &clone, &st);
        assert_eq!(out.status.code(), Some(78), "{bad}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), bad);
    }
}
