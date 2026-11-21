//! factory add, factory set and pool set on a repository in a directory of
//! its own: what they write, that they keep comments, and that a change
//! that leaves the settings malformed is put back.

use std::path::{Path, PathBuf};

use settings::edit::{FactoryChange, Retag, add, edit_factory, edit_pool, pool_set, retag, set};

const INDUSTRY: &str = r#"# The pools and the sizes.
[github]
app_id = 123456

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
    root: testing::TestDir,
}

impl Repo {
    fn new() -> Repo {
        let root = testing::TestDir::new("industry-edit-test");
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
        budget: None,
        app: None,
    }
}

/// A change with a budget of `day` tokens per UTC day, or `None` for none.
fn budget_change(day: Option<u64>) -> FactoryChange {
    FactoryChange {
        budget: Some(day.map(|n| settings::Budget {
            tokens_per_day: Some(n),
            tokens_per_month: None,
        })),
        ..FactoryChange::default()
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
    let out = edit_pool(INDUSTRY, "main", None, Some(3600), None).unwrap();
    assert!(
        out.contains("ceiling = 4 # model servers allow four\nmax_wait = 3600"),
        "{out}"
    );
    assert!(out.starts_with("# The pools and the sizes."));
    assert!(
        edit_pool(INDUSTRY, "slow", None, Some(60), None)
            .unwrap_err()
            .contains("--ceiling")
    );
    let out = edit_pool(INDUSTRY, "slow", Some(1), None, None).unwrap();
    assert!(out.contains("[pool.slow]\nceiling = 1"), "{out}");
}

/// A budget set on a pool keeps the comments and the other keys, and the
/// span it does not name is not written: settings refuses a budget with both.
#[test]
fn a_pool_budget_edit_writes_one_span_and_loads() {
    let out = edit_pool(
        INDUSTRY,
        "main",
        None,
        None,
        Some(Some(settings::Budget {
            tokens_per_day: Some(4_000_000),
            tokens_per_month: None,
        })),
    )
    .unwrap();
    assert!(
        out.contains("ceiling = 4 # model servers allow four"),
        "{out}"
    );
    assert!(
        out.contains("[pool.main.budget]\ntokens_per_day = 4000000"),
        "{out}"
    );
    assert!(!out.contains("tokens_per_month"), "{out}");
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
fn a_set_of_a_factory_budget_writes_the_table_and_loads() {
    let r = Repo::new();
    set(&r.repo(), "acme-web", &budget_change(Some(500_000))).unwrap();
    let f = &loads(&r.repo()).factories["acme-web"];
    assert_eq!(
        f.budget,
        settings::Budget {
            tokens_per_day: Some(500_000),
            tokens_per_month: None,
        }
    );
    let text = r.read("repo/factories/acme-web/factory.toml");
    assert!(text.starts_with("# acme's web shop"), "{text}");
    assert!(text.contains("[budget]\ntokens_per_day = 500000"), "{text}");

    // Cleared: the loop holds the factory by priority alone again.
    set(&r.repo(), "acme-web", &budget_change(None)).unwrap();
    assert!(loads(&r.repo()).factories["acme-web"].budget.is_none());
    assert!(
        !r.read("repo/factories/acme-web/factory.toml")
            .contains("tokens_per_day"),
        "the table is gone: {}",
        r.read("repo/factories/acme-web/factory.toml")
    );
}

#[test]
fn a_budget_that_would_leave_the_settings_malformed_is_put_back() {
    let r = Repo::new();
    // A budget of 0 tokens starts nothing: settings refuses it, so the file
    // keeps what it had.
    let e = set(&r.repo(), "acme-web", &budget_change(Some(0))).unwrap_err();
    assert!(e.contains("not changed"), "{e}");
    assert_eq!(r.read("repo/factories/acme-web/factory.toml"), FACTORY);
}

#[test]
fn a_pool_budget_is_set_and_cleared_through_pool_set() {
    let r = Repo::new();
    pool_set(
        &r.repo(),
        "main",
        None,
        None,
        Some(Some(settings::Budget {
            tokens_per_day: None,
            tokens_per_month: Some(50_000_000),
        })),
    )
    .unwrap();
    assert_eq!(
        loads(&r.repo()).pools["main"].budget,
        settings::Budget {
            tokens_per_day: None,
            tokens_per_month: Some(50_000_000),
        }
    );
    pool_set(&r.repo(), "main", None, None, Some(None)).unwrap();
    assert!(loads(&r.repo()).pools["main"].budget.is_none());
    assert!(!r.read("repo/industry.toml").contains("tokens_per_month"));

    let e = pool_set(&r.repo(), "main", Some(0), None, None).unwrap_err();
    assert!(e.contains("not changed"), "{e}");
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
    pool_set(&r.repo(), "main", Some(2), Some(3600), None).unwrap();
    pool_set(&r.repo(), "slow", Some(1), None, None).unwrap();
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
    let e = pool_set(&r.repo(), "main", Some(0), None, None).unwrap_err();
    assert!(e.contains("not changed"), "{e}");
    assert_eq!(r.read("repo/industry.toml"), INDUSTRY);
    assert!(pool_set(&r.repo(), "main", None, None, None).is_err());
}

#[test]
fn a_factory_app_is_set_and_taken_out_as_github_app_id_and_slug() {
    let with = |app: Option<(u64, &str)>| FactoryChange {
        app: Some(app.map(|(app_id, slug)| settings::FactoryGithub {
            app_id,
            slug: slug.to_owned(),
        })),
        ..FactoryChange::default()
    };
    let out = edit_factory(FACTORY, &with(Some((77, "acme-web")))).unwrap();
    assert_eq!(
        out,
        format!("{FACTORY}\n[github]\napp_id = 77\nslug = \"acme-web\"\n")
    );
    let out = edit_factory(&out, &with(Some((78, "acme-web-2")))).unwrap();
    assert!(
        out.ends_with("[github]\napp_id = 78\nslug = \"acme-web-2\"\n"),
        "{out}"
    );
    assert_eq!(edit_factory(&out, &with(None)).unwrap(), FACTORY);
}

/// A factory.toml as fleet's tests write it in a settings checkout.
fn factory_toml(tag: &str) -> String {
    format!("tag = \"{tag}\"\npool = \"slow\"\nsize = \"small\"\n\n[workshop]\ntickets = true\n")
}

#[test]
fn retag_changes_the_top_level_tag_only() {
    let text = factory_toml("v0.9.0");
    assert_eq!(
        retag(&text, "v0.9.0", "v1.0.0").unwrap(),
        factory_toml("v1.0.0")
    );
    assert!(retag(&text, "v0.8.0", "v1.0.0").is_err());
    assert!(retag("pool = \"slow\"\n", "v0.9.0", "v1.0.0").is_err());
    let twice = "tag = \"v0.9.0\"\ntag = \"v0.9.0\"\n";
    assert!(retag(twice, "v0.9.0", "v1.0.0").is_err());
    // A `tag` inside a table is some other setting's.
    let nested = "tag = \"v0.9.0\"\n[release]\ntag = \"other\"\n";
    assert_eq!(
        retag(nested, "v0.9.0", "v1.0.0").unwrap(),
        "tag = \"v1.0.0\"\n[release]\ntag = \"other\"\n"
    );
}

#[test]
fn a_retag_read_names_the_file_it_cannot_read_or_retag() {
    let r = Repo::new();
    let checkout = r.repo();
    let e = Retag::read(&checkout, "acme-api", "v0.8.0", "v1.0.0")
        .err()
        .unwrap();
    assert!(e.starts_with("factories/acme-api/factory.toml: "), "{e}");
    let e = Retag::read(&checkout, "acme-web", "v0.7.0", "v1.0.0")
        .err()
        .unwrap();
    assert!(e.starts_with("factories/acme-web/factory.toml: "), "{e}");
    let ok = Retag::read(&checkout, "acme-web", "v0.8.0", "v1.0.0").unwrap();
    ok.write().unwrap();
    let text = std::fs::read_to_string(checkout.join("factories/acme-web/factory.toml")).unwrap();
    assert_eq!(text, FACTORY.replace("v0.8.0", "v1.0.0"));
}
