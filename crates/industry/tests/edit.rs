//! factory add, factory set and pool set on a repository in a directory of
//! its own: what they write, that they keep comments, and that a change
//! that leaves the settings malformed is put back.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use industry::edit::{FactoryChange, add, edit_factory, edit_pool, pool_set, set};

const INDUSTRY: &str = r#"# The pools and the sizes.
[backend]
kind = "incus"
user = "tehas"
platform = "/srv/tehas"

[pool.main]
ceiling = 4 # model servers allow four

[size.small]
cpus = 4
memory_gib = 8
concurrency = 1
"#;

const FACTORY: &str = "# acme's web shop\ntag = \"v0.8.0\"\npool = \"main\"\nsize = \"small\"\n";
/// What tehas requires of an instance.
const WEB_ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=m\n";
const API_ENV: &str = "TEHAS_REPO=acme/api\nTEHAS_CONTROL_ISSUE=2\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=m\n";

struct Repo {
    root: PathBuf,
}

impl Repo {
    fn new() -> Repo {
        static N: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "industry-edit-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("repo/factories/acme-web")).unwrap();
        std::fs::create_dir_all(root.join("instance")).unwrap();
        let r = Repo { root };
        r.write("repo/industry.toml", INDUSTRY);
        r.write("repo/factories/acme-web/factory.toml", FACTORY);
        r.write("repo/factories/acme-web/instance.env", WEB_ENV);
        r.write("repo/factories/acme-web/models.json", "{}");
        r.write("instance/instance.env", API_ENV);
        r.write("instance/models.json", "{}");
        r.write("instance/README", "notes");
        r
    }

    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }

    fn instance(&self) -> PathBuf {
        self.root.join("instance")
    }

    fn write(&self, path: &str, text: &str) {
        std::fs::write(self.root.join(path), text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.root.join(path)).unwrap()
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn change(
    tag: Option<&str>,
    pool: Option<&str>,
    size: Option<&str>,
    prio: Option<&str>,
) -> FactoryChange {
    FactoryChange {
        tag: tag.map(str::to_owned),
        pool: pool.map(str::to_owned),
        size: size.map(str::to_owned),
        priority: prio.map(str::to_owned),
    }
}

fn loads(repo: &Path) -> settings::Settings {
    settings::load(repo).unwrap()
}

// --- The text edits ---------------------------------------------------------

#[test]
fn a_factory_edit_keeps_comments_and_other_keys() {
    let out = edit_factory(FACTORY, &change(Some("v0.9.0"), None, None, Some("low"))).unwrap();
    assert_eq!(
        out,
        "# acme's web shop\ntag = \"v0.9.0\"\npool = \"main\"\nsize = \"small\"\npriority = \"low\"\n"
    );
}

#[test]
fn a_pool_edit_keeps_comments_and_a_new_pool_needs_a_ceiling() {
    let out = edit_pool(INDUSTRY, "main", None, Some(3600)).unwrap();
    assert!(
        out.contains("ceiling = 4 # model servers allow four\nmax_wait = 3600"),
        "{out}"
    );
    assert!(out.starts_with("# The pools and the sizes."));
    assert!(
        edit_pool(INDUSTRY, "slow", None, Some(60))
            .unwrap_err()
            .contains("--ceiling")
    );
    let out = edit_pool(INDUSTRY, "slow", Some(1), None).unwrap();
    assert!(out.contains("[pool.slow]\nceiling = 1"), "{out}");
}

// --- factory set ------------------------------------------------------------

#[test]
fn set_changes_the_factory() {
    let r = Repo::new();
    set(
        &r.repo(),
        "acme-web",
        &change(Some("v0.9.0"), None, None, Some("high")),
    )
    .unwrap();
    let f = &loads(&r.repo()).factories["acme-web"];
    assert_eq!(
        (f.tag.as_str(), f.priority),
        ("v0.9.0", decision::Priority::High)
    );
    assert!(
        r.read("repo/factories/acme-web/factory.toml")
            .starts_with("# acme's web shop")
    );
}

#[test]
fn a_set_that_would_leave_the_settings_malformed_is_put_back() {
    let r = Repo::new();
    let e = set(
        &r.repo(),
        "acme-web",
        &change(None, Some("nowhere"), None, None),
    )
    .unwrap_err();
    assert!(
        e.contains("pool \"nowhere\" is not in industry.toml"),
        "{e}"
    );
    assert_eq!(r.read("repo/factories/acme-web/factory.toml"), FACTORY);
    let e = set(
        &r.repo(),
        "acme-web",
        &change(Some("latest"), None, None, None),
    )
    .unwrap_err();
    assert!(e.contains("not a release tag"), "{e}");
    assert_eq!(r.read("repo/factories/acme-web/factory.toml"), FACTORY);
}

#[test]
fn set_needs_something_to_set_and_a_factory() {
    let r = Repo::new();
    assert!(set(&r.repo(), "acme-web", &FactoryChange::default()).is_err());
    assert!(
        set(
            &r.repo(),
            "nobody",
            &change(Some("v0.9.0"), None, None, None)
        )
        .is_err()
    );
    assert!(set(&r.repo(), "../x", &change(Some("v0.9.0"), None, None, None)).is_err());
}

#[test]
fn nothing_is_changed_in_settings_that_were_malformed_before() {
    let r = Repo::new();
    r.write("repo/industry.toml", "[pool.main]\n");
    let e = set(
        &r.repo(),
        "acme-web",
        &change(Some("v0.9.0"), None, None, None),
    )
    .unwrap_err();
    assert!(e.contains("malformed already"), "{e}");
    assert_eq!(r.read("repo/factories/acme-web/factory.toml"), FACTORY);
}

// --- factory add ------------------------------------------------------------

#[test]
fn add_copies_the_instance_and_writes_factory_toml() {
    let r = Repo::new();
    let left = add(
        &r.repo(),
        "acme-api",
        &r.instance(),
        &change(Some("v0.8.0"), Some("main"), Some("small"), Some("low")),
    )
    .unwrap();
    assert_eq!(left, ["README"]);
    let s = loads(&r.repo());
    let f = &s.factories["acme-api"];
    assert_eq!(f.priority, decision::Priority::Low);
    assert_eq!(r.read("repo/factories/acme-api/instance.env"), API_ENV);
    assert!(!r.repo().join("factories/acme-api/README").exists());
}

#[test]
fn add_needs_tag_pool_and_size_and_a_new_name() {
    let r = Repo::new();
    let e = add(
        &r.repo(),
        "acme-api",
        &r.instance(),
        &change(Some("v0.8.0"), None, None, None),
    )
    .unwrap_err();
    assert!(e.contains("--tag, --pool and --size"), "{e}");
    let full = change(Some("v0.8.0"), Some("main"), Some("small"), None);
    assert!(
        add(&r.repo(), "acme-web", &r.instance(), &full)
            .unwrap_err()
            .contains("already")
    );
    assert!(add(&r.repo(), "Acme", &r.instance(), &full).is_err());
    assert!(!r.repo().join("factories/Acme").exists());
}

#[test]
fn an_add_with_a_secret_is_taken_back() {
    let r = Repo::new();
    r.write(
        "instance/instance.env",
        &format!("{API_ENV}GH_TOKEN=ghp_x\n"),
    );
    let e = add(
        &r.repo(),
        "acme-api",
        &r.instance(),
        &change(Some("v0.8.0"), Some("main"), Some("small"), None),
    )
    .unwrap_err();
    assert!(e.contains("GH_TOKEN looks like a secret"), "{e}");
    assert!(
        !r.repo().join("factories/acme-api").exists(),
        "nothing left behind"
    );
}

// --- pool set ---------------------------------------------------------------

#[test]
fn pool_set_changes_and_adds_pools() {
    let r = Repo::new();
    pool_set(&r.repo(), "main", Some(2), Some(3600)).unwrap();
    pool_set(&r.repo(), "slow", Some(1), None).unwrap();
    let s = loads(&r.repo());
    assert_eq!(
        (s.pools["main"].ceiling, s.pools["main"].max_wait),
        (2, 3600)
    );
    assert_eq!(s.pools["slow"].ceiling, 1);
    assert!(
        r.read("repo/industry.toml")
            .contains("# model servers allow four")
    );
}

#[test]
fn a_pool_set_that_would_leave_the_settings_malformed_is_put_back() {
    let r = Repo::new();
    let e = pool_set(&r.repo(), "main", Some(0), None).unwrap_err();
    assert!(e.contains("not changed"), "{e}");
    assert_eq!(r.read("repo/industry.toml"), INDUSTRY);
    assert!(pool_set(&r.repo(), "main", None, None).is_err());
}
