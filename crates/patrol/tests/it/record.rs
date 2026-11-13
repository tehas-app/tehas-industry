//! The record a patrol keeps, and `industry-patrol next` and `done` end to
//! end, with settings, a copy and a clone made here.

use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::{Command, Output};

use common::{NOW, synced};
use patrol::record::{self, Scan, Store};
use testing::TestDir;

fn sha(c: char) -> String {
    c.to_string().repeat(64)
}

fn scan(target: &str, copy: i64) -> Scan {
    Scan {
        target: target.to_owned(),
        tag: "v1.2.0".to_owned(),
        commit: "c".repeat(40),
        copy_synced_at: copy,
        lockfiles: BTreeMap::from([("Cargo.lock".to_owned(), sha('a'))]),
        packages: BTreeSet::from(["crates.io/idna".to_owned()]),
        not_covered: BTreeMap::from([("web/bun.lockb".to_owned(), sha('d'))]),
    }
}

#[test]
fn done_records_the_last_scan() {
    let d = TestDir::new("patrol-record");
    let store = Store::open(&d).unwrap();
    store.save_scan(&scan("tehas/tools", NOW - 7200)).unwrap();
    store.save_scan(&scan("tehas/tools", NOW - 3600)).unwrap();
    let locks = BTreeMap::from([("Cargo.lock".to_owned(), sha('a'))]);
    let r = store
        .done(
            "tehas/tools",
            NOW - 3600,
            &locks,
            &["backlog#12".to_owned()],
            NOW,
        )
        .unwrap();
    assert_eq!(r.tag, "v1.2.0");
    assert_eq!(r.packages, BTreeSet::from(["crates.io/idna".to_owned()]));
    // The lockfile the scan found and could not read is kept with its hash.
    assert_eq!(
        r.not_covered,
        BTreeMap::from([("web/bun.lockb".to_owned(), sha('d'))])
    );
    drop(store);

    // It stays across opens, one row per target.
    let all = Store::open(&d).unwrap().records().unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all["tehas/tools"], r);
    assert_eq!(all["tehas/tools"].filed, ["backlog#12"]);
}

#[test]
fn done_refuses_what_the_scan_did_not_read() {
    let d = TestDir::new("patrol-record-refuse");
    let store = Store::open(&d).unwrap();
    let locks = BTreeMap::from([("Cargo.lock".to_owned(), sha('a'))]);
    let why = store
        .done("tehas/tools", NOW, &locks, &[], NOW)
        .unwrap_err();
    assert!(why.contains("no scan of tehas/tools"), "{why}");

    store.save_scan(&scan("tehas/tools", NOW - 3600)).unwrap();
    let why = store
        .done("tehas/tools", NOW, &locks, &[], NOW)
        .unwrap_err();
    assert!(why.contains("read the copy synced at"), "{why}");
    let other = BTreeMap::from([("Cargo.lock".to_owned(), sha('b'))]);
    let why = store
        .done("tehas/tools", NOW - 3600, &other, &[], NOW)
        .unwrap_err();
    assert!(why.contains("read other lockfiles"), "{why}");
    let more = BTreeMap::from([
        ("Cargo.lock".to_owned(), sha('a')),
        ("bun.lock".to_owned(), sha('b')),
    ]);
    assert!(
        store
            .done("tehas/tools", NOW - 3600, &more, &[], NOW)
            .is_err()
    );
    assert!(store.records().unwrap().is_empty());
}

/// The scan found web/bun.lockb and reported it as not covered: the patrol
/// can record that it looked at it, with the hash the scan saw.
#[test]
fn done_accepts_a_lockfile_the_scan_found_and_did_not_read() {
    let d = TestDir::new("patrol-record-not-covered");
    let store = Store::open(&d).unwrap();
    store.save_scan(&scan("tehas/tools", NOW - 3600)).unwrap();
    let all = BTreeMap::from([
        ("Cargo.lock".to_owned(), sha('a')),
        ("web/bun.lockb".to_owned(), sha('d')),
    ]);
    let r = store
        .done("tehas/tools", NOW - 3600, &all, &[], NOW)
        .unwrap();
    assert_eq!(
        r.lockfiles,
        BTreeMap::from([("Cargo.lock".to_owned(), sha('a'))])
    );
    assert_eq!(
        r.not_covered,
        BTreeMap::from([("web/bun.lockb".to_owned(), sha('d'))])
    );
}

#[test]
fn done_refuses_a_not_covered_lockfile_with_another_hash() {
    let d = TestDir::new("patrol-record-not-covered-hash");
    let store = Store::open(&d).unwrap();
    store.save_scan(&scan("tehas/tools", NOW - 3600)).unwrap();
    let wrong = BTreeMap::from([
        ("Cargo.lock".to_owned(), sha('a')),
        ("web/bun.lockb".to_owned(), sha('e')),
    ]);
    let why = store
        .done("tehas/tools", NOW - 3600, &wrong, &[], NOW)
        .unwrap_err();
    assert!(why.contains("read other lockfiles"), "{why}");
    // A file the scan never found is refused, whatever its hash.
    let unseen = BTreeMap::from([
        ("Cargo.lock".to_owned(), sha('a')),
        ("site/package-lock.json".to_owned(), sha('d')),
    ]);
    let why = store
        .done("tehas/tools", NOW - 3600, &unseen, &[], NOW)
        .unwrap_err();
    assert!(why.contains("read other lockfiles"), "{why}");
    // A lockfile the scan read cannot be left out.
    let only = BTreeMap::from([("web/bun.lockb".to_owned(), sha('d'))]);
    assert!(
        store
            .done("tehas/tools", NOW - 3600, &only, &[], NOW)
            .is_err()
    );
    assert!(store.records().unwrap().is_empty());
}

/// Rows written before the hashes were kept hold `not_covered` as a list
/// of paths. They still load, with no hash, so the next comparison counts
/// those lockfiles as changed once.
#[test]
fn an_old_row_of_paths_only_loads() {
    let d = TestDir::new("patrol-record-old-row");
    drop(Store::open(&d).unwrap());
    let db = rusqlite::Connection::open(d.join(record::FILE)).unwrap();
    let locks = format!(r#"{{"Cargo.lock":"{}"}}"#, sha('a'));
    db.execute(
        "INSERT INTO scans (target, tag, commit_id, copy_synced_at, lockfiles, packages,
                            not_covered)
         VALUES ('tehas/tools', 'v1.2.0', 'c', ?1, ?2, '[]', '[\"web/bun.lockb\"]')",
        rusqlite::params![NOW - 3600, locks],
    )
    .unwrap();
    db.execute(
        "INSERT INTO patrols (target, tag, commit_id, copy_synced_at, lockfiles, packages,
                              not_covered, filed, done_at)
         VALUES ('tehas/web', 'v1.0.0', 'c', ?1, ?2, '[]', '[\"pi/bun.lockb\"]', '[]', ?3)",
        rusqlite::params![NOW - 3600, locks, NOW],
    )
    .unwrap();
    drop(db);

    let store = Store::open(&d).unwrap();
    let s = store.scan("tehas/tools").unwrap().unwrap();
    assert_eq!(
        s.not_covered,
        BTreeMap::from([("web/bun.lockb".to_owned(), record::UNKNOWN.to_owned())])
    );
    let all = store.records().unwrap();
    assert_eq!(
        all["tehas/web"].not_covered,
        BTreeMap::from([("pi/bun.lockb".to_owned(), record::UNKNOWN.to_owned())])
    );
    // The read lockfiles alone still record from an old scan.
    let read = BTreeMap::from([("Cargo.lock".to_owned(), sha('a'))]);
    assert!(
        store
            .done("tehas/tools", NOW - 3600, &read, &[], NOW)
            .is_ok()
    );
}

#[test]
fn the_arguments_read_strictly() {
    let h = sha('a');
    assert_eq!(
        record::lockfile_arg(&format!("web/bun.lock={h}")).unwrap(),
        ("web/bun.lock".to_owned(), h.clone())
    );
    for bad in [
        format!("Cargo.lock={}", "A".repeat(64)),
        format!("Cargo.lock={}", "a".repeat(63)),
        "Cargo.lock".to_owned(),
        format!("={h}"),
        format!("../Cargo.lock={h}"),
        format!("/etc/Cargo.lock={h}"),
    ] {
        assert!(record::lockfile_arg(&bad).is_err(), "{bad}");
    }
    assert_eq!(
        record::filed_arg("backlog#12").as_deref(),
        Some("backlog#12")
    );
    assert_eq!(record::filed_arg("backlog#"), None);
    assert_eq!(record::filed_arg("#12"), None);
    assert_eq!(record::filed_arg("back log#1"), None);
    assert_eq!(record::copy_date("2026-11-08T12:00:00Z").unwrap(), NOW);
    assert_eq!(record::copy_date(&NOW.to_string()).unwrap(), NOW);
    assert!(record::copy_date("2026-11-08").is_err());
}

const INDUSTRY: &str = r#"
[github]
app_id = 123456

[backend]
kind = "incus"
user = "tehas"

[pool.main]
ceiling = 4

[size.small]
cpus = 4
memory_gib = 8
concurrency = 1
"#;

const PATROL: &str = "\n[patrol]\ntargets = [\"tehas/tools\", \"tehas/web\"]\n";
const FACTORY: &str = "tag = \"v0.8.0\"\npool = \"main\"\nsize = \"small\"\n";
const ENV: &str = "TEHAS_REPO=tehas/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n";
const MODELS: &str = r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#;

/// A settings folder, a patrol folder with a synced copy, and a clone of
/// tehas/tools with a Cargo.lock at v1.0.0.
struct Setup {
    dir: TestDir,
}

impl Setup {
    fn new(industry: &str) -> Setup {
        let dir = TestDir::new("patrol-cli");
        let s = dir.join("settings");
        let f = s.join("factories/tehas-web");
        std::fs::create_dir_all(&f).unwrap();
        std::fs::write(s.join("industry.toml"), industry).unwrap();
        std::fs::write(f.join("factory.toml"), FACTORY).unwrap();
        std::fs::write(f.join("instance.env"), ENV).unwrap();
        std::fs::write(f.join("models.json"), MODELS).unwrap();
        synced(&dir.join("patrol"), NOW - 3600);
        let clone = dir.join("clone");
        std::fs::create_dir_all(&clone).unwrap();
        git(&clone, &["init", "-q", "-b", "main"]);
        std::fs::write(clone.join("Cargo.lock"), "version = 4\n").unwrap();
        git(&clone, &["add", "."]);
        git(&clone, &["commit", "-q", "-m", "one"]);
        git(&clone, &["tag", "v1.0.0"]);
        Setup { dir }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_industry-patrol"))
            .args(args)
            .arg("--dir")
            .arg(self.dir.join("patrol"))
            .arg("--settings")
            .arg(self.dir.join("settings"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap()
    }

    fn clone_arg(&self) -> String {
        format!("tehas/tools={}", self.dir.join("clone").display())
    }
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
        .args(args)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn next_without_patrol_stops() {
    let s = Setup::new(INDUSTRY);
    let out = s.run(&["next"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert!(text(&out.stderr).contains("no [patrol] in industry.toml"));
}

#[test]
fn next_names_a_due_target_and_done_settles_it() {
    let s = Setup::new(&format!("{INDUSTRY}{PATROL}"));
    let clone = s.clone_arg();
    let out = s.run(&["next", "--clone", &clone]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    // tehas/web is the factory's product: never named.
    assert_eq!(text(&out.stdout), "tehas/tools\n");
    assert!(text(&out.stderr).contains("never patrolled"));

    let lock = patrol::sha256_hex(b"version = 4\n");
    {
        let store = Store::open(&s.dir.join("patrol")).unwrap();
        let mut sc = scan("tehas/tools", NOW - 3600);
        sc.lockfiles = BTreeMap::from([("Cargo.lock".to_owned(), lock.clone())]);
        sc.packages = BTreeSet::new();
        // The clone has no other lockfile.
        sc.not_covered = BTreeMap::new();
        store.save_scan(&sc).unwrap();
    }
    let arg = format!("Cargo.lock={lock}");
    let out = s.run(&[
        "done",
        "tehas/tools",
        "2026-11-08T11:00:00Z",
        &arg,
        "backlog#3",
    ]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert!(text(&out.stdout).starts_with("recorded: tehas/tools at v1.2.0"));

    let out = s.run(&["next", "--clone", &clone]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "");
    assert!(text(&out.stderr).contains("nothing is due"));

    // Without its clone, its lockfiles are not read: due again.
    let out = s.run(&["next"]);
    assert_eq!(text(&out.stdout), "tehas/tools\n");
    assert!(text(&out.stderr).contains("not read"));
}

#[test]
fn done_refuses_a_target_or_an_argument_it_should() {
    let s = Setup::new(&format!("{INDUSTRY}{PATROL}"));
    let arg = format!("Cargo.lock={}", sha('a'));
    let out = s.run(&["done", "tehas/web", "2026-11-08T11:00:00Z", &arg]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("product = true"));
    let out = s.run(&["done", "tehas/other", "2026-11-08T11:00:00Z", &arg]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("not in [patrol] targets"));

    for bad in [
        vec![
            "done",
            "tehas/tools",
            "2026-11-08T11:00:00Z",
            "Cargo.lock=abc",
        ],
        vec!["done", "tehas/tools", "2026-11-08T11:00:00Z", "backlog#3"],
        vec!["done", "tehas/tools", "soon", &arg],
        vec!["done", "tehas/tools", "2026-11-08T11:00:00Z"],
    ] {
        let out = s.run(&bad);
        assert_eq!(out.status.code(), Some(64), "{bad:?}");
    }
    assert!(
        Store::open(&s.dir.join("patrol"))
            .unwrap()
            .records()
            .unwrap()
            .is_empty()
    );
}
