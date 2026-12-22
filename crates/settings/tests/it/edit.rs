//! factory add, factory set and pool set on a repository in a directory of
//! its own: what they write, that they keep comments, and that a change
//! that leaves the settings malformed is put back.

use std::path::{Path, PathBuf};

use settings::{FactoryChange, Retag, add, pool_set, retag, set};

const INDUSTRY: &str = r#"# The pools and the sizes.
[adapter]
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
    // The refused add leaves the factory that is there alone: its folder
    // and every file of it are still there, as they were written.
    assert!(r.repo().join("factories/acme-web").is_dir());
    assert_eq!(r.read("repo/factories/acme-web/factory.toml"), FACTORY);
    assert_eq!(r.read("repo/factories/acme-web/instance.env"), WEB_ENV);
    assert_eq!(r.read("repo/factories/acme-web/models.json"), "{}");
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
        (Some(2), 3600)
    );
    assert_eq!(s.pools["slow"].ceiling, Some(1));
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

// --- the listener certificate edit ----------------------------------------

/// `adapter_cert_set` changes that one line and nothing else: the file's
/// comments, blank lines and every other key stay byte for byte, only the
/// quoted path of `adapter_cert` differs. This is the edit a test of the
/// shipped example makes to give the copied settings a listener
/// certificate they can read.
#[test]
fn the_adapter_cert_edit_changes_only_that_line_and_keeps_the_rest() {
    let d = testing::TestDir::new("industry-adapter-cert");
    let text = "# The host and its gateway.\n\
                [adapter]\napp_id = 123456\n\n\
                [gateway]\nlisten = \"192.0.2.1:8480\"\n\
                # the listener's own certificate, as the guide has it\n\
                adapter_cert = \"/etc/industry/adapter/cert.pem\"\n\
                adapter_cert_key = \"/etc/industry/adapter/key.pem\"\n";
    std::fs::write(d.join("industry.toml"), text).unwrap();
    let cert = d.join("adapter-cert.pem");
    std::fs::write(&cert, b"the edit reads no file\n").unwrap();
    let got = settings::adapter_cert_set(d.as_ref(), &cert).unwrap();
    assert_eq!(got, d.join("industry.toml"), "the settings' own file");
    let want = text.replace(
        "adapter_cert = \"/etc/industry/adapter/cert.pem\"",
        &format!("adapter_cert = \"{}\"", cert.display()),
    );
    assert_eq!(
        std::fs::read_to_string(d.join("industry.toml")).unwrap(),
        want,
        "only the certificate's line changed, the rest byte for byte"
    );
    // A file with no line to set is refused, and stays as it was.
    let none = testing::TestDir::new("industry-adapter-cert-none");
    std::fs::write(none.join("industry.toml"), "[adapter]\napp_id = 1\n").unwrap();
    assert!(settings::adapter_cert_set(none.as_ref(), &cert).is_err());
    assert_eq!(
        std::fs::read_to_string(none.join("industry.toml")).unwrap(),
        "[adapter]\napp_id = 1\n"
    );
}

// --- the settings' own: no link into the checkout -------------------------

// An edit reads and writes the settings' own files: a link in the
// checkout, a file another hand can write, or a file with a second name
// stops the command with its path, before a byte is read or a file is
// changed. These are the link cases at the interface of the four commands
// that write: `factory set`, `factory add`, `pool set` and the tag bump.

/// The file outside the checkout that a link could lead an edit to.
fn outside(r: &Repo, name: &str, text: &str) -> PathBuf {
    let at = r.root.join(name);
    std::fs::write(&at, text).unwrap();
    at
}

#[test]
fn a_link_in_place_of_a_factory_file_is_refused_and_its_target_is_left() {
    let r = Repo::new();
    let outside = outside(&r, "outside.toml", "tag = \"v9.9.9\"\n");
    let file = r.repo().join("factories/acme-web/factory.toml");
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&outside, &file).unwrap();
    let e = set(
        &r.repo(),
        "acme-web",
        &change(Some("v0.9.0"), None, None, None),
    )
    .unwrap_err();
    assert!(e.contains("symbolic link"), "{e}");
    assert_eq!(
        std::fs::read_to_string(&outside).unwrap(),
        "tag = \"v9.9.9\"\n",
        "the file behind the link is not read into the edit, nor written"
    );
}

#[test]
fn a_link_in_place_of_a_factory_folder_is_refused_and_its_target_is_left() {
    let r = Repo::new();
    let dir = r.repo().join("factories/acme-web");
    let outside = r.root.join("elsewhere");
    std::fs::rename(&dir, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &dir).unwrap();
    let e = set(
        &r.repo(),
        "acme-web",
        &change(Some("v0.9.0"), None, None, None),
    )
    .unwrap_err();
    assert!(e.contains("symbolic link"), "{e}");
    assert_eq!(
        std::fs::read_to_string(outside.join("factory.toml")).unwrap(),
        FACTORY,
        "nothing was written through the link"
    );
}

#[test]
fn a_link_in_place_of_the_checkout_is_refused() {
    let r = Repo::new();
    let repo = r.repo();
    let outside = r.root.join("elsewhere");
    std::fs::rename(&repo, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &repo).unwrap();
    let e = set(&repo, "acme-web", &change(Some("v0.9.0"), None, None, None)).unwrap_err();
    assert!(e.contains("symbolic link"), "{e}");
    assert_eq!(
        std::fs::read_to_string(outside.join("factories/acme-web/factory.toml")).unwrap(),
        FACTORY,
    );
}

#[test]
fn a_link_in_place_of_industry_toml_is_refused_and_its_target_is_left() {
    let r = Repo::new();
    let outside = outside(&r, "outside.toml", INDUSTRY);
    let file = r.repo().join("industry.toml");
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&outside, &file).unwrap();
    let e = pool_set(&r.repo(), "main", Some(2), None, None).unwrap_err();
    assert!(e.contains("symbolic link"), "{e}");
    assert_eq!(std::fs::read_to_string(&outside).unwrap(), INDUSTRY);
}

/// `pool set` with a link at the checkout itself, the parent folder of the
/// file it writes: the command stops with its path and nothing behind the
/// link is changed.
#[test]
fn a_link_in_place_of_the_checkout_is_refused_by_pool_set() {
    let r = Repo::new();
    let repo = r.repo();
    let outside = r.root.join("elsewhere");
    std::fs::rename(&repo, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &repo).unwrap();
    let e = pool_set(&repo, "main", Some(2), None, None).unwrap_err();
    assert!(e.contains("symbolic link"), "{e}");
    assert_eq!(
        std::fs::read_to_string(outside.join("industry.toml")).unwrap(),
        INDUSTRY,
        "nothing was written through the link"
    );
}

#[test]
fn a_factory_file_anyone_can_write_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let r = Repo::new();
    let file = r.repo().join("factories/acme-web/factory.toml");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o666)).unwrap();
    let e = set(
        &r.repo(),
        "acme-web",
        &change(Some("v0.9.0"), None, None, None),
    )
    .unwrap_err();
    assert!(e.contains("can be written by anyone"), "{e}");
    assert!(e.contains("factories/acme-web/factory.toml"), "{e}");
    assert_eq!(r.read("repo/factories/acme-web/factory.toml"), FACTORY);
}

#[test]
fn a_factory_folder_anyone_can_write_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let r = Repo::new();
    std::fs::set_permissions(
        r.repo().join("factories/acme-web"),
        std::fs::Permissions::from_mode(0o777),
    )
    .unwrap();
    let e = set(
        &r.repo(),
        "acme-web",
        &change(Some("v0.9.0"), None, None, None),
    )
    .unwrap_err();
    assert!(e.contains("can be written by anyone"), "{e}");
    assert_eq!(r.read("repo/factories/acme-web/factory.toml"), FACTORY);
}

#[test]
fn a_file_with_a_second_name_is_refused() {
    let r = Repo::new();
    let file = r.repo().join("factories/acme-web/factory.toml");
    std::fs::hard_link(&file, r.root.join("second-name")).unwrap();
    let e = set(
        &r.repo(),
        "acme-web",
        &change(Some("v0.9.0"), None, None, None),
    )
    .unwrap_err();
    assert!(e.contains("hard link"), "{e}");
    assert_eq!(r.read("repo/factories/acme-web/factory.toml"), FACTORY);
}

#[test]
fn an_add_through_a_linked_factories_folder_is_refused_and_writes_nothing_there() {
    let r = Repo::new();
    let factories = r.repo().join("factories");
    let outside = r.root.join("elsewhere");
    std::fs::rename(&factories, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &factories).unwrap();
    let e = add(
        &r.repo(),
        "acme-api",
        &r.instance(),
        &change(Some("v0.8.0"), Some("main"), Some("small"), None),
    )
    .unwrap_err();
    assert!(e.contains("symbolic link"), "{e}");
    assert!(
        !outside.join("acme-api").exists(),
        "nothing was written through the link"
    );
}

#[test]
fn an_add_into_a_folder_anyone_can_write_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let r = Repo::new();
    std::fs::set_permissions(
        r.repo().join("factories"),
        std::fs::Permissions::from_mode(0o777),
    )
    .unwrap();
    let e = add(
        &r.repo(),
        "acme-api",
        &r.instance(),
        &change(Some("v0.8.0"), Some("main"), Some("small"), None),
    )
    .unwrap_err();
    assert!(e.contains("can be written by anyone"), "{e}");
    assert!(!r.repo().join("factories/acme-api").exists());
}

#[test]
fn an_add_leaves_a_symlinked_instance_file_uncopied() {
    let r = Repo::new();
    let outside = outside(
        &r,
        "instance.env.secret",
        &format!("{API_ENV}# not the settings'\n"),
    );
    let at = r.instance().join("instance.env");
    std::fs::remove_file(&at).unwrap();
    std::os::unix::fs::symlink(&outside, &at).unwrap();
    let e = add(
        &r.repo(),
        "acme-api",
        &r.instance(),
        &change(Some("v0.8.0"), Some("main"), Some("small"), None),
    )
    .unwrap_err();
    assert!(e.contains("instance.env"), "{e}");
    assert!(
        !r.repo().join("factories/acme-api").exists(),
        "the add is taken back; nothing was copied through the link"
    );
    assert_eq!(
        std::fs::read_to_string(&outside).unwrap(),
        format!("{API_ENV}# not the settings'\n")
    );
}

/// What a set leaves at the path: its text, its mode kept.
#[test]
fn a_set_keeps_the_file_s_mode() {
    use std::os::unix::fs::PermissionsExt;
    let r = Repo::new();
    let file = r.repo().join("factories/acme-web/factory.toml");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
    set(
        &r.repo(),
        "acme-web",
        &change(Some("v0.9.0"), None, None, None),
    )
    .unwrap();
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o640,
        "the change is written, not a new file of the writer's own"
    );
}

/// A rename replaces a link, never follows one: a link put in the file's
/// place after the read is taken away, and what it named is left alone.
#[test]
fn a_link_put_in_its_place_after_the_read_is_replaced_not_followed() {
    let r = Repo::new();
    let ok = Retag::read(&r.repo(), "acme-web", "v0.8.0", "v1.0.0").unwrap();
    let file = r.repo().join("factories/acme-web/factory.toml");
    let outside = outside(
        &r,
        "outside",
        "what a link should never be asked to write\n",
    );
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&outside, &file).unwrap();
    ok.write().unwrap();
    assert_eq!(
        std::fs::read_to_string(&outside).unwrap(),
        "what a link should never be asked to write\n"
    );
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("v1.0.0"), "{text}");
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

// --- The carried table goes out with the edit (2.2) --------------------------

/// The settings file's table row of the carry table, `(kind, old, new)`,
/// read from the table the law proves.
fn carried_table_row() -> (&'static str, &'static str, &'static str) {
    *settings::carry::CARRY
        .iter()
        .find(|(kind, _, _)| *kind == "setting")
        .expect("the carry table carries the settings file's table row")
}

/// A `factory set` that means to set the app must not leave a carried table
/// standing beside the new name's: the edit the carry table drives takes the
/// carried table out and writes the new name's.
#[test]
fn setting_a_factory_app_takes_the_carried_github_table_out() {
    let r = Repo::new();
    let (_, old, _) = carried_table_row();
    r.write(
        "repo/factories/acme-web/factory.toml",
        &format!("{FACTORY}\n{old}\napp_id = 77\nslug = \"acme-web\"\n"),
    );
    set(
        &r.repo(),
        "acme-web",
        &FactoryChange {
            app: Some(Some(settings::FactoryAdapter {
                app_id: 78,
                slug: "acme-web".to_owned(),
            })),
            ..FactoryChange::default()
        },
    )
    .unwrap();
    let text = std::fs::read_to_string(r.repo().join("factories/acme-web/factory.toml")).unwrap();
    assert!(
        text.ends_with("[adapter]\napp_id = 78\nslug = \"acme-web\"\n"),
        "{text}"
    );
    assert!(!text.contains(old), "the carried table went out: {text}");
}

/// The same holds when the app is taken out: neither name's table is left
/// behind, so the factory falls back to industry's one App.
#[test]
fn taking_a_factory_app_out_takes_the_carried_github_table_with_it() {
    let r = Repo::new();
    let (_, old, new) = carried_table_row();
    r.write(
        "repo/factories/acme-web/factory.toml",
        &format!(
            "{FACTORY}\n{new}\napp_id = 77\nslug = \"acme-web\"\n\
                  {old}\napp_id = 77\nslug = \"acme-web\"\n"
        ),
    );
    set(
        &r.repo(),
        "acme-web",
        &FactoryChange {
            app: Some(None),
            ..FactoryChange::default()
        },
    )
    .unwrap();
    let text = std::fs::read_to_string(r.repo().join("factories/acme-web/factory.toml")).unwrap();
    assert!(!text.contains(new), "{text}");
    assert!(!text.contains(old), "{text}");
    assert!(text.contains("tag = \"v0.8.0\""), "the rest stays: {text}");
}
