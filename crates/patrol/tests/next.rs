//! Which target to patrol next: a pure choice from the targets, their
//! records, the copy's index and the lockfiles now.

use std::collections::BTreeMap;

use patrol::copy::Advisory;
use patrol::next::{self, Lockfiles, Target};
use patrol::record::{self, Record};
use patrol::targets;
use testing::TestDir;

/// The copy the records were patrolled against: 2026-11-01T00:00:00Z.
const PATROLLED: i64 = 1_793_491_200;
const BEFORE: &str = "2026-10-20T00:00:00Z";
const AFTER: &str = "2026-11-05T00:00:00Z";

fn sha(c: char) -> String {
    c.to_string().repeat(64)
}

fn lockfiles(list: &[(&str, char)]) -> BTreeMap<String, String> {
    list.iter()
        .map(|(p, c)| ((*p).to_owned(), sha(*c)))
        .collect()
}

fn target(name: &str, list: &[(&str, char)]) -> Target {
    Target {
        name: name.to_owned(),
        lockfiles: Some(lockfiles(list)),
    }
}

fn record(name: &str, list: &[(&str, char)], packages: &[&str]) -> Record {
    Record {
        target: name.to_owned(),
        tag: "v1.0.0".to_owned(),
        commit: "c".repeat(40),
        copy_synced_at: PATROLLED,
        lockfiles: lockfiles(list),
        packages: packages.iter().map(|p| (*p).to_owned()).collect(),
        not_covered: BTreeMap::new(),
        filed: Vec::new(),
        done_at: PATROLLED + 60,
    }
}

fn records(list: Vec<Record>) -> BTreeMap<String, Record> {
    list.into_iter().map(|r| (r.target.clone(), r)).collect()
}

fn index(list: &[(&str, &str, &[&str])]) -> BTreeMap<String, Advisory> {
    list.iter()
        .map(|(id, modified, packages)| {
            (
                (*id).to_owned(),
                Advisory {
                    modified: (*modified).to_owned(),
                    packages: packages.iter().map(|p| (*p).to_owned()).collect(),
                },
            )
        })
        .collect()
}

const LOCK: &[(&str, char)] = &[("Cargo.lock", 'a')];

#[test]
fn never_patrolled_comes_first() {
    let targets = [target("tehas/a", LOCK), target("tehas/b", LOCK)];
    let recs = records(vec![record("tehas/a", LOCK, &["crates.io/idna"])]);
    let idx = index(&[("RUSTSEC-1", AFTER, &["crates.io/idna"])]);
    let d = next::due(&targets, &recs, &idx).unwrap();
    assert_eq!(d.target, "tehas/b");
    assert!(d.never_patrolled);
    assert_eq!(d.why(), "never patrolled");
}

#[test]
fn a_changed_lockfile_is_due() {
    let recs = records(vec![record("tehas/a", LOCK, &["crates.io/idna"])]);
    let idx = index(&[("RUSTSEC-1", BEFORE, &["crates.io/idna"])]);
    assert_eq!(next::due(&[target("tehas/a", LOCK)], &recs, &idx), None);
    let d = next::due(&[target("tehas/a", &[("Cargo.lock", 'b')])], &recs, &idx).unwrap();
    assert_eq!(d.target, "tehas/a");
    assert_eq!(d.lockfiles, Lockfiles::Changed);
    assert!(d.advisories.is_empty());

    // Lockfiles that could not be read count as changed.
    let unread = Target {
        name: "tehas/a".to_owned(),
        lockfiles: None,
    };
    let d = next::due(&[unread], &recs, &idx).unwrap();
    assert_eq!(d.lockfiles, Lockfiles::Unread);
}

#[test]
fn an_added_or_removed_lockfile_is_due() {
    let two = &[("Cargo.lock", 'a'), ("web/bun.lock", 'b')][..];
    let recs = records(vec![record("tehas/a", two, &[])]);
    let idx = index(&[]);
    assert_eq!(next::due(&[target("tehas/a", two)], &recs, &idx), None);
    let added = &[
        ("Cargo.lock", 'a'),
        ("web/bun.lock", 'b'),
        ("site/package-lock.json", 'c'),
    ][..];
    assert!(next::due(&[target("tehas/a", added)], &recs, &idx).is_some());
    assert!(next::due(&[target("tehas/a", LOCK)], &recs, &idx).is_some());
}

/// A lockfile the scanner does not read is in the record with its hash, so
/// a change to it is a reason to look, and no change is none.
#[test]
fn a_not_covered_lockfile_is_compared_by_hash() {
    let mut r = record("tehas/a", LOCK, &[]);
    r.not_covered.insert("web/bun.lockb".to_owned(), sha('d'));
    let recs = records(vec![r]);
    let idx = index(&[]);
    let same = &[("Cargo.lock", 'a'), ("web/bun.lockb", 'd')][..];
    assert_eq!(next::due(&[target("tehas/a", same)], &recs, &idx), None);
    let changed = &[("Cargo.lock", 'a'), ("web/bun.lockb", 'z')][..];
    let d = next::due(&[target("tehas/a", changed)], &recs, &idx).unwrap();
    assert_eq!(d.lockfiles, Lockfiles::Changed);
    // Gone is a change too.
    assert!(next::due(&[target("tehas/a", LOCK)], &recs, &idx).is_some());
}

/// An old record holds a not-covered lockfile by path only: it counts as
/// changed once, until a patrol records its hash.
#[test]
fn a_not_covered_lockfile_without_a_hash_is_due() {
    let mut r = record("tehas/a", LOCK, &[]);
    r.not_covered
        .insert("web/bun.lockb".to_owned(), record::UNKNOWN.to_owned());
    let recs = records(vec![r]);
    let now = &[("Cargo.lock", 'a'), ("web/bun.lockb", 'd')][..];
    let d = next::due(&[target("tehas/a", now)], &recs, &index(&[])).unwrap();
    assert_eq!(d.lockfiles, Lockfiles::Changed);
}

#[test]
fn a_new_advisory_for_a_package_is_due() {
    let recs = records(vec![record("tehas/a", LOCK, &["npm/minimist"])]);
    let idx = index(&[
        ("GHSA-old", BEFORE, &["npm/minimist"]),
        ("GHSA-new", AFTER, &["npm/minimist"]),
    ]);
    let d = next::due(&[target("tehas/a", LOCK)], &recs, &idx).unwrap();
    assert_eq!(d.advisories, ["GHSA-new"]);
    assert_eq!(d.lockfiles, Lockfiles::Same);
}

/// An advisory known at the last patrol and modified since is due again:
/// a new affected range, a fix, a score.
#[test]
fn a_changed_advisory_for_a_package_is_due() {
    let recs = records(vec![record("tehas/a", LOCK, &["crates.io/idna"])]);
    let idx = index(&[("RUSTSEC-2024-0421", AFTER, &["crates.io/idna"])]);
    let d = next::due(&[target("tehas/a", LOCK)], &recs, &idx).unwrap();
    assert_eq!(d.advisories, ["RUSTSEC-2024-0421"]);

    // A modified time that does not read counts as changed.
    let idx = index(&[("RUSTSEC-2024-0421", "yesterday", &["crates.io/idna"])]);
    assert!(next::due(&[target("tehas/a", LOCK)], &recs, &idx).is_some());
}

#[test]
fn an_advisory_for_another_package_is_not_due() {
    let recs = records(vec![record("tehas/a", LOCK, &["crates.io/idna"])]);
    let idx = index(&[
        ("RUSTSEC-9", AFTER, &["crates.io/other"]),
        // The same name in another ecosystem is another package.
        ("GHSA-9", AFTER, &["npm/idna"]),
    ]);
    assert_eq!(next::due(&[target("tehas/a", LOCK)], &recs, &idx), None);
}

#[test]
fn most_new_advisories_first() {
    let recs = records(vec![
        record("tehas/a", LOCK, &["crates.io/one"]),
        record("tehas/b", LOCK, &["crates.io/one", "crates.io/two"]),
        record("tehas/c", LOCK, &["crates.io/one"]),
    ]);
    let idx = index(&[
        ("RUSTSEC-1", AFTER, &["crates.io/one"]),
        ("RUSTSEC-2", AFTER, &["crates.io/two"]),
    ]);
    let all = [
        target("tehas/a", LOCK),
        target("tehas/b", LOCK),
        target("tehas/c", LOCK),
    ];
    let d = next::due(&all, &recs, &idx).unwrap();
    assert_eq!(d.target, "tehas/b");
    assert_eq!(d.advisories.len(), 2);
    // A tie goes by name.
    let d = next::due(&[all[2].clone(), all[0].clone()], &recs, &idx).unwrap();
    assert_eq!(d.target, "tehas/a");
}

#[test]
fn nothing_due_names_none() {
    let recs = records(vec![
        record("tehas/a", LOCK, &["crates.io/idna"]),
        record("tehas/b", LOCK, &["npm/minimist"]),
    ]);
    let idx = index(&[
        ("RUSTSEC-1", BEFORE, &["crates.io/idna"]),
        ("GHSA-1", BEFORE, &["npm/minimist"]),
    ]);
    let all = [target("tehas/a", LOCK), target("tehas/b", LOCK)];
    assert_eq!(next::due(&all, &recs, &idx), None);
    assert_eq!(next::due(&[], &recs, &idx), None);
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

[patrol]
targets = ["tehas/web", "tehas/tools"]
"#;

const FACTORY: &str = "tag = \"v0.8.0\"\npool = \"main\"\nsize = \"small\"\n";
const ENV: &str = "TEHAS_REPO=tehas/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n";
const MODELS: &str = r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#;

fn settings(factory: &str) -> settings::Settings {
    let d = TestDir::new("patrol-next");
    std::fs::write(d.join("industry.toml"), INDUSTRY).unwrap();
    let f = d.join("factories/tehas-web");
    std::fs::create_dir_all(&f).unwrap();
    std::fs::write(f.join("factory.toml"), factory).unwrap();
    std::fs::write(f.join("instance.env"), ENV).unwrap();
    std::fs::write(f.join("models.json"), MODELS).unwrap();
    settings::load(&d).unwrap()
}

/// tehas/web is factory tehas-web's product, never patrolled, and
/// tehas/tools is not due. Listed, tehas/web is still never named until
/// the factory says `[patrol] product = true`.
#[test]
fn a_product_is_never_named_without_its_setting() {
    let recs = records(vec![record("tehas/tools", LOCK, &[])]);
    let pick = |s: &settings::Settings| {
        let list: Vec<Target> = targets::patrolled(s)
            .unwrap()
            .into_iter()
            .map(|n| target(&n, LOCK))
            .collect();
        next::due(&list, &recs, &BTreeMap::new()).map(|d| d.target)
    };
    let off = settings(FACTORY);
    assert_eq!(targets::patrolled(&off).unwrap(), ["tehas/tools"]);
    assert_eq!(pick(&off), None);

    let off = settings(&format!("{FACTORY}\n[patrol]\nproduct = false\n"));
    assert_eq!(pick(&off), None);

    let on = settings(&format!("{FACTORY}\n[patrol]\nproduct = true\n"));
    assert_eq!(
        targets::patrolled(&on).unwrap(),
        ["tehas/web", "tehas/tools"]
    );
    assert_eq!(pick(&on).as_deref(), Some("tehas/web"));

    let none = {
        let d = TestDir::new("patrol-next-none");
        std::fs::write(
            d.join("industry.toml"),
            INDUSTRY.split("[patrol]").next().unwrap(),
        )
        .unwrap();
        settings::load(&d).unwrap()
    };
    assert_eq!(targets::patrolled(&none).unwrap_err(), targets::NO_PATROL);
}
