//! factory add, factory set and pool set on a repository in a directory of
//! its own: what they write, that they keep comments, and that a change
//! that leaves the settings malformed is put back.

use std::path::{Path, PathBuf};

use settings::{FactoryChange, add, look, plugin_off, plugin_put, pool_set, set};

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

// --- plugin disable ---------------------------------------------------------

/// Two factories, `notes` on for both and `memo` for one.
fn with_plugins() -> Repo {
    let r = Repo::new();
    add(
        &r.repo(),
        "acme-api",
        &r.instance(),
        &change(Some("v0.8.0"), Some("main"), Some("small"), None),
    )
    .unwrap();
    let c = "1".repeat(40);
    r.write(
        "repo/industry.toml",
        &format!(
            r#"{INDUSTRY}
# Ours.
[[plugin]]
name = "memo"
repo = "https://example.org/memo"
commit = "{c}"
ceiling = "view"
grants = "view"
factories = ["acme-web"]

[[plugin]]
name = "notes"
repo = "https://example.org/notes"
version = "1.2.0"
commit = "{c}" # what 1.2.0 was
ceiling = "view"
grants = "view"
factories = ["acme-api", "acme-web"]
"#
        ),
    );
    r
}

/// Where each plugin is on, by the settings as they load.
fn on(r: &Repo) -> Vec<(String, Vec<String>)> {
    loads(&r.repo())
        .plugins
        .into_iter()
        .map(|p| (p.name, p.factories))
        .collect()
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(|n| (*n).to_owned()).collect()
}

/// Off for one factory: the other keeps it, and so does every other entry,
/// the yes to the commit and each comment.
#[test]
fn a_plugin_is_turned_off_for_the_factories_named() {
    let r = with_plugins();
    let was = r.read("repo/industry.toml");
    let off = plugin_off(&r.repo(), "notes", Some(&names(&["acme-api"]))).unwrap();
    assert_eq!(off, ["acme-api"]);
    assert_eq!(
        on(&r),
        [
            ("memo".to_owned(), names(&["acme-web"])),
            ("notes".to_owned(), names(&["acme-web"])),
        ]
    );
    assert_eq!(
        r.read("repo/industry.toml"),
        was.replace(r#"["acme-api", "acme-web"]"#, r#"["acme-web"]"#)
    );
}

/// Off everywhere, by name or by all: the entry stays with its grants, so
/// that turning it on again is no new yes.
#[test]
fn a_plugin_turned_off_everywhere_keeps_its_entry() {
    for which in [Some(names(&["acme-web", "acme-api"])), None] {
        let r = with_plugins();
        let was = r.read("repo/industry.toml");
        let off = plugin_off(&r.repo(), "notes", which.as_deref()).unwrap();
        assert_eq!(off, ["acme-api", "acme-web"]);
        assert_eq!(on(&r)[1], ("notes".to_owned(), names(&[])));
        assert_eq!(
            r.read("repo/industry.toml"),
            was.replace(r#"["acme-api", "acme-web"]"#, "[]")
        );
    }
}

/// In a list of several lines each comment stays with its factory: the ones
/// above its line and the one behind it. Those of a factory that goes, go
/// with it. What stands around the list stays.
#[test]
fn a_plugin_turned_off_keeps_the_other_factories_comments() {
    let list = r#"# Where it is on.
factories = [
    # the api first: ticket 12
    "acme-api", # api why
    # web: ticket 13
    "acme-web", # web why
    # no more for now
] # ask before you add one
"#;
    let without_api = r#"# Where it is on.
factories = [
    # web: ticket 13
    "acme-web", # web why
    # no more for now
] # ask before you add one
"#;
    let without_web = r#"# Where it is on.
factories = [
    # the api first: ticket 12
    "acme-api", # api why
    # no more for now
] # ask before you add one
"#;
    let with_none = r#"# Where it is on.
factories = [
    # no more for now
] # ask before you add one
"#;
    let bare = |s: &str| s.replace("\"acme-web\",", "\"acme-web\"");
    let last = |s: &str| s.replace("\"acme-api\",", "\"acme-api\"");
    let comma_first =
        "factories = [\n    \"acme-api\" # api why\n    , \"acme-web\" # web why\n]\n";
    let behind = |rest: &str| format!("factories = [ # both sites\n{rest}\n");
    let same_line = |rest: &str| behind(&format!("    \"acme-api\",{rest}]"));
    for (from, off, to) in [
        (list.to_owned(), "acme-api", without_api.to_owned()),
        (list.to_owned(), "acme-web", without_web.to_owned()),
        (list.to_owned(), "", with_none.to_owned()),
        // The same with no comma after the last one.
        (bare(list), "acme-api", bare(without_api)),
        (bare(list), "acme-web", last(without_web)),
        (bare(list), "", with_none.to_owned()),
        // A comment behind the bracket is the list's, whatever goes, and
        // never takes in what stood on the line of a factory that went.
        (
            same_line(" \"acme-web\",\n"),
            "acme-api",
            behind("    \"acme-web\",\n]"),
        ),
        (same_line(" \"acme-web\",\n"), "", behind("]")),
        (same_line(" \"acme-web\""), "", behind("]")),
        // A comment before the comma is its factory's too.
        (
            comma_first.to_owned(),
            "acme-web",
            "factories = [\n    \"acme-api\" # api why\n]\n".to_owned(),
        ),
        (
            comma_first.to_owned(),
            "acme-api",
            "factories = [\n     \"acme-web\" # web why\n]\n".to_owned(),
        ),
    ] {
        let r = with_plugins();
        let was = r
            .read("repo/industry.toml")
            .replace("factories = [\"acme-api\", \"acme-web\"]\n", &from);
        r.write("repo/industry.toml", &was);
        let off = (!off.is_empty()).then(|| names(&[off]));
        plugin_off(&r.repo(), "notes", off.as_deref()).unwrap();
        assert_eq!(r.read("repo/industry.toml"), was.replace(&from, &to));
    }
}

/// A comment on a line that holds several factories is all of theirs: it
/// goes when the last of them does. No space is left where one stood.
#[test]
fn a_line_of_several_factories_keeps_its_comments_while_one_stays() {
    let pilots = "[\n    # the pilots: ticket 12\n    \"acme-api\", \"acme-web\", # both\n]";
    let two = "[\n    # first\n    \"acme-api\",\n    # second\n    \"acme-web\" # last\n]";
    for (from, off, to) in [
        (
            pilots,
            "acme-api",
            "[\n    # the pilots: ticket 12\n    \"acme-web\", # both\n]",
        ),
        (
            pilots,
            "acme-web",
            "[\n    # the pilots: ticket 12\n    \"acme-api\", # both\n]",
        ),
        (pilots, "", "[\n]"),
        (
            two,
            "acme-api",
            "[\n    # second\n    \"acme-web\" # last\n]",
        ),
        (two, "acme-web", "[\n    # first\n    \"acme-api\"\n]"),
        (r#"["acme-api", "acme-web"]"#, "acme-api", r#"["acme-web"]"#),
        (r#"["acme-api", "acme-web"]"#, "acme-web", r#"["acme-api"]"#),
        (
            r#"[ "acme-api", "acme-web" ]"#,
            "acme-web",
            r#"[ "acme-api" ]"#,
        ),
        (
            r#"["acme-api", "acme-web",]"#,
            "acme-web",
            r#"["acme-api",]"#,
        ),
        // The literal string is a string too, and stays one.
        (r#"['acme-api', "acme-web"]"#, "acme-web", r#"['acme-api']"#),
    ] {
        let r = with_plugins();
        let list = |of: &str| format!("factories = {of}\n");
        let was = r
            .read("repo/industry.toml")
            .replace(&list(r#"["acme-api", "acme-web"]"#), &list(from));
        r.write("repo/industry.toml", &was);
        let named = (!off.is_empty()).then(|| names(&[off]));
        plugin_off(&r.repo(), "notes", named.as_deref()).unwrap();
        assert_eq!(
            r.read("repo/industry.toml"),
            was.replace(&list(from), &list(to)),
            "{from} without {off:?}"
        );
    }
}

/// Plugins written as one inline list are not edited, and it is said.
#[test]
fn plugins_in_an_inline_list_are_left_for_a_person() {
    let r = with_plugins();
    let text = r.read("repo/industry.toml");
    let (before, _) = text.split_once("# Ours.").unwrap();
    let c = "0123456789abcdef0123456789abcdef01234567";
    let was = format!(
        "plugin = [{{ name = \"notes\", repo = \"https://example.org/notes\", commit = \"{c}\", ceiling = \"view\", grants = \"view\", factories = [\"acme-web\"] }}]\n{before}"
    );
    r.write("repo/industry.toml", &was);
    let e = plugin_off(&r.repo(), "notes", None).unwrap_err();
    assert!(e.contains("change it by hand"), "{e}");
    assert_eq!(r.read("repo/industry.toml"), was);
}

/// Nothing to turn off is no change, and no failure.
#[test]
fn a_plugin_that_is_off_already_changes_nothing() {
    let r = with_plugins();
    let was = r.read("repo/industry.toml");
    // Written again, a file with CRLF line ends would come out with LF.
    let was = was.replace('\n', "\r\n");
    r.write("repo/industry.toml", &was);
    let off = plugin_off(&r.repo(), "memo", Some(&names(&["acme-api"]))).unwrap();
    assert_eq!(off, names(&[]));
    assert_eq!(r.read("repo/industry.toml"), was);
}

/// A name the settings do not have is a slip of the hand, not something
/// that is off.
#[test]
fn a_plugin_or_a_factory_the_settings_do_not_name_is_refused() {
    let r = with_plugins();
    let was = r.read("repo/industry.toml");
    assert_eq!(
        plugin_off(&r.repo(), "nots", None).unwrap_err(),
        "industry.toml has no [[plugin]] nots; it lists memo, notes"
    );
    assert_eq!(
        plugin_off(&r.repo(), "notes", Some(&names(&["acme-web", "acme-wbe"]))).unwrap_err(),
        "no factory acme-wbe in the settings"
    );
    assert_eq!(r.read("repo/industry.toml"), was);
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

// --- plugin enable and update ------------------------------------------------

/// `notes` of [`with_plugins`] as the settings have it.
fn notes(r: &Repo) -> settings::Plugin {
    let all = loads(&r.repo()).plugins;
    all.into_iter().find(|p| p.name == "notes").unwrap()
}

fn put(r: &Repo, want: &settings::Plugin) -> Result<(), String> {
    plugin_put(&r.repo(), &look(&r.repo()).unwrap().1, want, || Ok(()))
}

/// A new version, commit and grants change three values and no comment.
#[test]
fn a_plugin_is_updated_in_its_place() {
    let r = with_plugins();
    let was = r.read("repo/industry.toml");
    let c2 = "2".repeat(40);
    let want = settings::Plugin {
        version: Some("1.3.0".to_owned()),
        commit: c2.clone(),
        grants: Some(String::new()),
        ..notes(&r)
    };
    put(&r, &want).unwrap();
    assert_eq!(notes(&r), want);
    let (memo, entry) = was.split_once("name = \"notes\"").unwrap();
    let entry = entry
        .replace("1.2.0\"\n", "1.3.0\"\n")
        .replace(&"1".repeat(40), &c2)
        .replace("grants = \"view\"", "grants = \"\"");
    assert_eq!(
        r.read("repo/industry.toml"),
        format!("{memo}name = \"notes\"{entry}")
    );
}

/// A value that stays keeps the quotes it is written in.
#[test]
fn a_plugin_s_value_that_stays_is_left_as_it_is_written() {
    let r = with_plugins();
    let was = r
        .read("repo/industry.toml")
        .replace("version = \"1.2.0\"", "version = '1.2.0'");
    assert!(was.contains("'1.2.0'"));
    r.write("repo/industry.toml", &was);
    put(&r, &notes(&r)).unwrap();
    assert_eq!(r.read("repo/industry.toml"), was);
}

/// An entry nobody had granted gets the keys it lacks.
#[test]
fn a_plugin_that_nobody_granted_gets_its_grants_and_factories() {
    let r = with_plugins();
    let c = "1".repeat(40);
    r.write(
        "repo/industry.toml",
        &format!(
            "{INDUSTRY}\n[[plugin]]\nname = \"notes\"\nrepo = \"https://example.org/notes\"\ncommit = \"{c}\"\nceiling = \"view menu\"\n"
        ),
    );
    let want = settings::Plugin {
        version: Some("1.2.0".to_owned()),
        grants: Some("view".to_owned()),
        factories: names(&["acme-web"]),
        ..notes(&r)
    };
    put(&r, &want).unwrap();
    assert_eq!(notes(&r), want);
}

/// A new one stands behind the others, or is the first, and one that asks
/// for nothing has an empty ceiling and empty grants.
#[test]
fn a_new_plugin_gets_an_entry_of_its_own() {
    for (first, words) in [(false, "view"), (true, "view"), (true, "")] {
        let r = with_plugins();
        if first {
            r.write("repo/industry.toml", INDUSTRY);
        }
        // What a section's last lines say of it stays with it.
        // The last file has no end to its last line.
        let end = if words.is_empty() { "" } else { "\n" };
        let was = r.read("repo/industry.toml") + "\n[disk]\n# a setting left out" + end;
        r.write("repo/industry.toml", &was);
        let want = settings::Plugin {
            name: "clock".to_owned(),
            repo: "https://example.org/clock".to_owned(),
            commit: "3".repeat(40),
            ceiling: words.to_owned(),
            version: Some("0.1.0".to_owned()),
            grants: Some(words.to_owned()),
            factories: names(&["acme-web"]),
        };
        put(&r, &want).unwrap();
        assert_eq!(loads(&r.repo()).plugins.last(), Some(&want));
        let c = "3".repeat(40);
        assert_eq!(
            r.read("repo/industry.toml"),
            format!(
                "{}\n\n[[plugin]]\nname = \"clock\"\nrepo = \"https://example.org/clock\"\nceiling = \"{words}\"\nversion = \"0.1.0\"\ncommit = \"{c}\"\ngrants = \"{words}\"\nfactories = [\"acme-web\"]\n",
                was.trim_end()
            )
        );
    }
}

/// A factory joins the list the way the list is written, and each comment
/// stays with what it was behind.
#[test]
fn a_factory_joins_the_list_as_it_is_written() {
    for (from, to) in [
        ("[]", r#"["acme-web"]"#),
        (r#"["acme-api"]"#, r#"["acme-api", "acme-web"]"#),
        (r#"["acme-api",]"#, r#"["acme-api", "acme-web",]"#),
        (
            "[\n    \"acme-api\", # why\n    # no more\n]",
            "[\n    \"acme-api\", # why\n    \"acme-web\",\n    # no more\n]",
        ),
        (
            "[\n  \"acme-api\" # why\n]",
            "[\n  \"acme-api\", # why\n  \"acme-web\"\n]",
        ),
        (
            "[\n    # none yet\n]",
            "[\n    \"acme-web\"\n    # none yet\n]",
        ),
    ] {
        let r = with_plugins();
        let list = |of: &str| format!("factories = {of}\n");
        let was = r
            .read("repo/industry.toml")
            .replace(&list(r#"["acme-api", "acme-web"]"#), &list(from));
        r.write("repo/industry.toml", &was);
        let mut want = notes(&r);
        if !want.factories.contains(&"acme-web".to_owned()) {
            want.factories.push("acme-web".to_owned());
        }
        put(&r, &want).unwrap();
        assert_eq!(notes(&r), want, "{from}");
        assert_eq!(
            r.read("repo/industry.toml"),
            was.replace(&list(from), &list(to)),
            "{from}"
        );
    }
}

/// The yes was to what was shown, so a file that changed since is left.
#[test]
fn a_plugin_is_not_written_over_a_change_made_meanwhile() {
    let r = with_plugins();
    let (_, shown, _) = look(&r.repo()).unwrap();
    let theirs = r.read("repo/industry.toml") + "# one more line\n";
    r.write("repo/industry.toml", &theirs);
    let want = settings::Plugin {
        commit: "2".repeat(40),
        ..notes(&r)
    };
    let why = plugin_put(&r.repo(), &shown, &want, || Ok(())).unwrap_err();
    assert!(why.contains("changed while this command ran"), "{why}");
    assert_eq!(r.read("repo/industry.toml"), theirs);
}

/// What the load refuses is put back.
#[test]
fn a_plugin_the_load_refuses_leaves_the_file_as_it_was() {
    let r = with_plugins();
    let was = r.read("repo/industry.toml");
    let want = settings::Plugin {
        grants: Some("view menu".to_owned()),
        ..notes(&r)
    };
    let why = put(&r, &want).unwrap_err();
    assert!(why.contains("grants asks more than the ceiling"), "{why}");
    assert_eq!(r.read("repo/industry.toml"), was);
}
