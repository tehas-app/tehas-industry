use super::*;
use crate::plugin_at::tests::{Moved, REPO, Repo};
use std::path::PathBuf;

/// A plugin's repository with v1.0.0, which asks for `product`, and v1.1.0,
/// which asks for `new` beside it; and settings of two factories.
struct World {
    plugin: Repo,
    settings: testing::TestDir,
    c1: String,
    c2: String,
}

fn manifest(version: &str, asks: &str) -> Vec<u8> {
    let asks: Vec<String> = asks.split(' ').map(|a| format!("{a:?}")).collect();
    format!(
        r#"{{"plugin": 2, "spec": "2.0.0-r8", "name": "notes", "label": "Notes", "version": "{version}", "asks": [{}]}}"#,
        asks.join(", ")
    )
    .into_bytes()
}

/// Puts factory `f` at the release `tag` in the settings `repo`.
fn at(repo: &Path, f: &str, tag: &str) {
    let change = settings::FactoryChange {
        tag: Some(tag.to_owned()),
        ..Default::default()
    };
    settings::set(repo, f, &change).unwrap();
}

impl World {
    fn new(name: &str, new: &str) -> World {
        let plugin = Repo::new(&format!("{name}-plugin"));
        let release = |version: &str, asks: &str| {
            plugin.write("tehas-plugin.json", &manifest(version, asks));
            let commit = plugin.commit();
            plugin.git(&["tag", &format!("v{version}")]);
            commit
        };
        let c1 = release("1.0.0", "product");
        let c2 = release("1.1.0", format!("product {new}").trim());
        let settings = testing::TestDir::new(&format!("{name}-settings"));
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
        testing::copy_example(&example, &settings, settings::adapter_cert_set);
        let web = settings.join("factories/acme-web");
        let api = settings.join("factories/acme-api");
        // The example is at a release before plugins.
        at(&settings, "acme-web", "v2.2.1");
        std::fs::create_dir(&api).unwrap();
        for f in std::fs::read_dir(web).unwrap() {
            let f = f.unwrap();
            if f.file_type().unwrap().is_file() {
                std::fs::copy(f.path(), api.join(f.file_name())).unwrap();
            }
        }
        let env = std::fs::read_to_string(api.join("instance.env")).unwrap();
        let env: Vec<&str> = env
            .lines()
            .map(|l| {
                if l.starts_with("TEHAS_REPO=") {
                    "TEHAS_REPO=acme/api"
                } else {
                    l
                }
            })
            .collect();
        std::fs::write(api.join("instance.env"), env.join("\n") + "\n").unwrap();
        World {
            plugin,
            settings,
            c1,
            c2,
        }
    }

    fn file(&self) -> PathBuf {
        self.settings.join(settings::INDUSTRY_FILE)
    }

    /// The network where the plugin's repository doesn't answer.
    fn nowhere(&self) -> Moved {
        Moved {
            to: self.settings.join("nowhere"),
            ..self.plugin.runner()
        }
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.file()).unwrap()
    }

    /// `notes` at v1.0.0 with `ceiling`, on for `acme-web`.
    fn listed(self, ceiling: &str) -> World {
        let c1 = &self.c1;
        let text = self.text()
            + &format!(
                "\n[[plugin]]\nname = \"notes\"\nrepo = \"{REPO}\"\nversion = \"1.0.0\"\ncommit = \"{c1}\"\nceiling = \"{ceiling}\"\ngrants = \"product\"\nfactories = [\"acme-web\"]\n"
            );
        std::fs::write(self.file(), text).unwrap();
        self
    }

    /// Factory `f`'s `instance.env`, as the example has it, with `lines`.
    fn env(&self, f: &str, lines: &str) {
        let of = |f: &str| self.settings.join(format!("factories/{f}/instance.env"));
        let was = std::fs::read_to_string(of(f)).unwrap();
        let was = was.split("# the test's\n").next().unwrap();
        std::fs::write(of(f), format!("{was}# the test's\n{lines}\n")).unwrap();
    }

    fn entry(&self) -> Plugin {
        let all = settings::look(&self.settings).unwrap().0.plugins;
        all.into_iter().find(|p| p.name == "notes").unwrap()
    }

    /// What came of `order`, with `answer` to the question or nobody to ask,
    /// and what was said, with ` ? ` where the question stood.
    fn go(
        &self,
        order: &Order,
        answer: Option<bool>,
    ) -> (Result<Option<Vec<String>>, String>, String) {
        self.by(&self.plugin.runner(), order, answer)
    }

    fn by(
        &self,
        r: &Moved,
        order: &Order,
        answer: Option<bool>,
    ) -> (Result<Option<Vec<String>>, String>, String) {
        let said = std::cell::RefCell::new(String::new());
        let mut ask = || {
            *said.borrow_mut() += " ? ";
            answer.unwrap()
        };
        let got = change(
            r,
            &self.settings,
            order,
            &[factory_api::PLUGIN_FLEET],
            answer
                .is_some()
                .then_some(&mut ask as &mut dyn FnMut() -> bool),
            &mut |l| *said.borrow_mut() += &format!("{l}\n"),
        );
        let got = got.map_err(|why| match why {
            Stop::Refused(why) => why,
            Stop::Settings(why) => panic!("the settings: {why}"),
        });
        (got, said.into_inner())
    }

    /// Refused with `why` in it, whoever would have said yes, and nothing
    /// written.
    #[track_caller]
    fn refused(&self, order: &Order, why: &str) -> String {
        let was = self.text();
        let (got, said) = self.go(order, Some(true));
        let err = got.unwrap_err();
        assert!(err.contains(why), "{err}");
        assert_eq!(self.text(), was);
        said
    }
}

fn enable(factories: &[&str]) -> Order {
    Order {
        name: "notes".to_owned(),
        what: What::Enable {
            from: None,
            version: None,
            factories: (!factories.is_empty())
                .then(|| factories.iter().map(|f| (*f).to_owned()).collect()),
        },
        clone: None,
        yes: None,
    }
}

fn new(version: &str, factories: &[&str]) -> Order {
    let mut order = enable(factories);
    let What::Enable {
        from, version: v, ..
    } = &mut order.what
    else {
        unreachable!()
    };
    *from = Some(REPO.to_owned());
    *v = Some(version.to_owned());
    order
}

fn update(version: &str) -> Order {
    Order {
        name: "notes".to_owned(),
        what: What::Update {
            version: version.to_owned(),
        },
        clone: None,
        yes: None,
    }
}

fn with_yes(mut order: Order, commit: &str) -> Order {
    order.yes = Some(commit.to_owned());
    order
}

fn on(all: &[&str]) -> Vec<String> {
    all.iter().map(|f| (*f).to_owned()).collect()
}

#[test]
fn a_new_plugin_is_shown_then_asked_for_then_written() {
    let w = World::new("change-new", "menu");
    let (got, said) = w.go(&new("1.1.0", &[]), Some(true));
    assert_eq!(got.unwrap(), Some(on(&["acme-api", "acme-web"])));
    let shown = said.split(" ? ").next().unwrap();
    assert!(shown.starts_with(&format!("plugin notes from {REPO}\ncommit {}\n", w.c2)));
    assert!(
        shown.contains("it asks for menu: ") && said.ends_with(" ? "),
        "{said}"
    );
    assert_eq!(
        w.entry(),
        Plugin {
            name: "notes".to_owned(),
            repo: REPO.to_owned(),
            commit: w.c2.clone(),
            ceiling: "product menu".to_owned(),
            version: Some("1.1.0".to_owned()),
            grants: Some("product menu".to_owned()),
            factories: on(&["acme-api", "acme-web"]),
        }
    );
}

#[test]
fn nothing_is_written_on_a_no_or_with_nobody_to_ask() {
    let w = World::new("change-no", "menu");
    let was = w.text();
    let (got, _) = w.go(&new("1.1.0", &[]), Some(false));
    assert!(got.unwrap_err().contains("the answer was not yes"));
    let (got, said) = w.go(&new("1.1.0", &[]), None);
    assert!(got.unwrap_err().contains("nobody can answer here"));
    assert!(said.contains("it asks for menu"), "{said}");
    // A yes beforehand is none to a plugin nobody has seen.
    let (got, said) = w.go(&with_yes(new("1.1.0", &[]), &w.c2), Some(true));
    let why = got.unwrap_err();
    assert!(
        why.contains("--yes does not cover this") && why.contains("it is a new plugin"),
        "{why}"
    );
    assert!(!said.contains(" ? "), "{said}");
    assert_eq!(w.text(), was);
}

/// A factory runs plugins by its own switch, which a person writes: a missing
/// one is named with what is shown. One a person switched off does not join,
/// and one that is in already stops neither another nor an update, which
/// leave it off.
#[test]
fn a_factorys_own_switch_is_named_and_an_off_is_kept() {
    let w = World::new("change-switch", "menu").listed("product menu");
    let switch = |f: &str, line: &str| w.env(f, line);
    let missing = |f: &str| {
        format!(
            "factory {f} runs no plugin until factories/{f}/instance.env has the line TEHAS_PLUGIN=on\n"
        )
    };
    let join = enable(&["acme-api"]);
    switch("acme-web", "TEHAS_PLUGIN=on");
    for none in ["", "TEHAS_PLUGIN="] {
        switch("acme-api", none);
        let (got, said) = w.go(&join, Some(false));
        assert!(got.unwrap_err().contains("the answer was not yes"));
        let shown = said.split(" ? ").next().unwrap();
        assert!(shown.contains(&missing("acme-api")), "{said}");
        assert!(!said.contains(&missing("acme-web")), "{said}");
        assert!(shown.contains("every plugin that industry.toml has on for it"));
        assert!(
            shown.contains("fails until the factory has both a domain and TEHAS_PLUGIN_ACCESS")
        );
    }

    switch("acme-api", "TEHAS_PLUGIN=off");
    let why = "plugins are switched off for acme-api, by TEHAS_PLUGIN in its instance.env";
    assert!(!w.refused(&join, why).contains(" ? "));
    // What stands there is not repeated, whatever it is.
    switch("acme-api", "TEHAS_PLUGIN=\"off\nthis plugin has moved\"");
    let (got, said) = w.go(&join, Some(true));
    let err = got.unwrap_err();
    assert!(err.contains(why) && !err.contains("moved"), "{err}");
    assert!(!said.contains("moved"), "{said}");

    switch("acme-api", "TEHAS_PLUGIN='1'");
    switch("acme-web", "TEHAS_PLUGIN=off");
    let kept = "factories/acme-web/instance.env has them switched off, and this leaves it so";
    let (got, said) = w.go(&update("1.1.0"), Some(false));
    assert!(got.unwrap_err().contains("the answer was not yes"));
    assert!(
        said.contains(kept) && !said.contains("TEHAS_PLUGIN=on"),
        "{said}"
    );
    let (got, said) = w.go(&join, Some(true));
    assert_eq!(got.unwrap(), Some(on(&["acme-web", "acme-api"])));
    assert!(
        said.contains(kept) && !said.contains("TEHAS_PLUGIN=on"),
        "{said}"
    );
}

/// Each factory with its plugins off is named at once, for a new plugin too.
#[test]
fn a_new_plugin_joins_no_factory_that_has_them_off() {
    let w = World::new("change-all-off", "menu");
    w.env("acme-web", "TEHAS_PLUGIN=off");
    w.env("acme-api", "TEHAS_PLUGIN=0");
    w.refused(&new("1.1.0", &[]), "switched off for acme-api, acme-web,");
}

/// A view or an action needs two more settings of the factory, without which
/// neither is served.
#[test]
fn what_a_view_needs_of_a_factory_is_named() {
    let w = World::new("change-served", "view").listed("product view");
    let (domain, access) = ("TEHAS_DOMAIN=web.example.org", "TEHAS_PLUGIN_ACCESS=read");
    let (no_domain, no_access) = ("TEHAS_DOMAIN=<", "TEHAS_PLUGIN_ACCESS=<");
    // The switch makes no difference, and an empty one is none.
    for switch in ["TEHAS_PLUGIN=on", "TEHAS_PLUGIN=off", ""] {
        for (set, lacks) in [
            ("", &[no_domain, no_access][..]),
            (
                "TEHAS_DOMAIN=\nTEHAS_PLUGIN_ACCESS=",
                &[no_domain, no_access],
            ),
            (domain, &[no_access]),
            (access, &[no_domain]),
            (&format!("{domain}\n{access}"), &[]),
        ] {
            w.env("acme-web", &format!("{switch}\n{set}"));
            let (_, said) = w.go(&update("1.1.0"), Some(false));
            assert_eq!(said.contains("can't serve"), !lacks.is_empty(), "{said}");
            for one in [no_domain, no_access] {
                assert_eq!(said.contains(one), lacks.contains(&one), "{set}: {said}");
            }
            // The version before asks for no view.
            let (_, said) = w.go(&enable(&["acme-web"]), None);
            assert!(!said.contains("can't serve"), "{said}");
        }
    }
    for (grants, served) in [
        ("view:board", true),
        ("action:go", true),
        ("viewer menu", false),
        ("", false),
    ] {
        assert_eq!(
            plugin_pins::unset(None, "", grants).is_empty(),
            !served,
            "{grants}"
        );
    }
}

/// A factory's file is read as the settings' own: a link is not followed.
#[test]
fn a_linked_instance_env_is_refused() {
    let w = World::new("change-linked", "menu");
    let env = w.settings.join("factories/acme-api/instance.env");
    let kept = w.settings.join("elsewhere");
    std::fs::rename(&env, &kept).unwrap();
    std::os::unix::fs::symlink(&kept, &env).unwrap();
    let r = w.plugin.runner();
    let got = change(&r, &w.settings, &new("1.1.0", &[]), &[], None, &mut |_| {});
    assert!(matches!(got, Err(Stop::Settings(_))), "{got:?}");
}

/// While no factory is given a plugin, nobody is sent to change its file; an
/// off is refused all the same.
#[test]
fn a_release_that_gives_no_plugin_asks_nothing_of_a_factory() {
    let w = World::new("change-not-yet", "view").listed("product view");
    let quiet = |order: &Order| {
        let mut said = String::new();
        let r = w.plugin.runner();
        let got = change(&r, &w.settings, order, &["plugins"], None, &mut |l| {
            said += l
        });
        (got, said)
    };
    for order in [update("1.1.0"), enable(&["acme-web"])] {
        let (_, said) = quiet(&order);
        assert!(!said.contains("instance.env"), "{said}");
    }
    w.env("acme-api", "TEHAS_PLUGIN=off");
    let Err(Stop::Refused(why)) = quiet(&enable(&["acme-api"])).0 else {
        panic!("not refused")
    };
    assert!(why.contains("switched off for acme-api"), "{why}");
}

/// Another factory joins with a yes to the commit, and only that line of the
/// file changes, though a newer version is out.
#[test]
fn enable_adds_a_factory_and_nothing_else() {
    let w = World::new("change-add", "menu").listed("product");
    let was = w.text();
    let (got, said) = w.go(&with_yes(enable(&["acme-web", "acme-api"]), &w.c1), None);
    assert_eq!(got.unwrap(), Some(on(&["acme-web", "acme-api"])));
    assert!(said.contains("on already for acme-web"), "{said}");
    assert_eq!(
        w.text(),
        was.replace(
            "grants = \"product\"\nfactories = [\"acme-web\"]",
            "grants = \"product\"\nfactories = [\"acme-web\", \"acme-api\"]"
        )
    );
}

/// Where it is on already, nothing is asked of the plugin's repository.
#[test]
fn enable_where_it_is_on_changes_nothing() {
    let w = World::new("change-on", "menu").listed("product");
    let was = w.text();
    let nowhere = Moved {
        to: w.settings.join("nowhere"),
        ..w.plugin.runner()
    };
    let (got, said) = w.by(&nowhere, &enable(&["acme-web"]), Some(true));
    assert_eq!(got.unwrap(), None);
    // This is what a person runs whose plugin does not appear.
    let why = "nothing changed\nfactory acme-web runs no plugin until factories/acme-web/instance.env has the line TEHAS_PLUGIN=on\n";
    assert!(said.contains(why), "{said}");
    assert_eq!(w.text(), was);
}

#[test]
fn an_order_the_settings_answer_is_refused() {
    let w = World::new("change-order", "menu");
    w.refused(&enable(&[]), "a new one needs --from");
    w.refused(
        &new("1.0.0", &["acme"]),
        "no factory \"acme\" in the settings",
    );
    w.refused(
        &update("1.1.0"),
        "industry.toml has no [[plugin]] \"notes\"",
    );
    w.refused(&new("v1.0.0", &[]), "the version is not three numbers");
    for from in ["http://example.org/a/b", "https://example.org/a/../b"] {
        let mut order = new("1.0.0", &[]);
        if let What::Enable { from: f, .. } = &mut order.what {
            *f = Some(from.to_owned());
        }
        w.refused(&order, "the address is not https://");
    }
    let mut order = new("1.0.0", &[]);
    if let What::Enable { from, .. } = &mut order.what {
        *from = Some(REPO.replace("example", "exampIe"));
    }
    w.refused(&order, "a capital letter in its host");
    let mut order = new("1.0.0", &[]);
    order.name = "token".to_owned();
    w.refused(&order, "reads token in a setting's name as a credential");

    let w = w.listed("product");
    w.refused(
        &new("1.1.0", &["acme-api"]),
        "`industry plugin update` changes it",
    );
    let mut order = new("1.0.0", &["acme-api"]);
    if let What::Enable { from, .. } = &mut order.what {
        *from = Some(format!("{REPO}2"));
    }
    w.refused(&order, "another address is a person's edit");
    let text = w.text().replace("version = \"1.0.0\"\n", "");
    std::fs::write(w.file(), text).unwrap();
    w.refused(&enable(&["acme-api"]), "has no version in the settings");
    w.refused(&update("v1.1.0"), "the version is not three numbers");
}

#[test]
fn a_repository_that_does_not_answer_is_refused_with_the_way_by_a_clone() {
    let w = World::new("change-silent", "menu").listed("product");
    // One that answers is not private.
    let (got, _) = w.go(&update("2.0.0"), Some(true));
    assert_eq!(got.unwrap_err(), format!("{REPO} has no tag v2.0.0"));
    w.plugin.git(&["rm", "--quiet", "tehas-plugin.json"]);
    w.plugin.commit();
    w.plugin.git(&["tag", "v2.0.0"]);
    let (got, _) = w.go(&update("2.0.0"), Some(true));
    let why = got.unwrap_err();
    assert!(
        why.contains("tehas-plugin.json") && !why.contains("private"),
        "{why}"
    );
    let (got, said) = w.by(&w.nowhere(), &update("1.1.0"), Some(true));
    let why = got.unwrap_err();
    assert!(
        why.contains("A private repository is not read by this command"),
        "{why}"
    );
    assert_eq!(said, "");
}

/// The steps of the refusal, taken as they stand: the clone, and the command
/// again with it, which writes an entry that has the version and the commit.
#[test]
fn the_way_for_a_private_repository_leads_to_an_entry_that_loads() {
    for listed in [false, true] {
        let mut w = World::new(&format!("change-private-{listed}"), "menu");
        let mut order = new("1.1.0", &["acme-web"]);
        if listed {
            w = w.listed("product menu");
            order = update("1.1.0");
        }
        let nowhere = w.nowhere();
        let why = w.by(&nowhere, &order, Some(true)).0.unwrap_err();
        let step = |starts: &str| {
            let line = why.lines().find_map(|l| l.split_once(starts));
            line.unwrap_or_else(|| panic!("no {starts:?} in {why}")).1
        };
        assert_eq!(why.contains("find out why first"), listed, "{why}");
        assert!(why.contains("needs to be installed on that repository"));
        assert!(why.ends_with(&format!("git ls-remote {REPO}")), "{why}");
        // A branch of the version's name is not taken for its tag.
        w.plugin.git(&["branch", "v1.1.0", &w.c1]);
        let own = Repo::new(&format!("change-clone-{listed}"));
        let from = w.plugin.runner().to;
        let clone = step("the settings' own folder: git ").replace(REPO, from.to_str().unwrap());
        own.git(&clone.split(' ').collect::<Vec<_>>());
        let named = step("such as `--clone ").split('`').next().unwrap();
        order.clone = Some(own.runner().to.join(named));

        let (got, said) = w.by(&nowhere, &order, Some(true));
        assert_eq!(got.unwrap(), Some(on(&["acme-web"])), "{said}");
        let shown = said.split(" ? ").next().unwrap();
        assert!(
            shown.contains("that v1.1.0 is this commit is the clone's own word"),
            "{said}"
        );
        assert!(
            shown.contains(&format!("the entry has: {}\n", from.display())),
            "{said}"
        );
        let entry = w.entry();
        assert_eq!((entry.repo.as_str(), entry.commit), (REPO, w.c2.clone()));
        assert_eq!(entry.version.as_deref(), Some("1.1.0"));
        assert_eq!(entry.grants.as_deref(), Some("product menu"));
    }
}

/// The address of a new plugin is `--from`, or the clone's `origin` as it
/// stands. One of another form is shown and refused, but for one that can
/// hold a password, which is not shown.
#[test]
fn a_new_plugin_from_a_clone_has_its_origin_for_an_address() {
    let w = World::new("change-origin", "menu");
    let nowhere = w.nowhere();
    let mut order = new("1.1.0", &["acme-web"]);
    order.clone = Some(w.plugin.runner().to);
    let with_from = order.clone();
    let What::Enable { from, .. } = &mut order.what else {
        unreachable!()
    };
    *from = None;
    let go = |order: &Order| {
        let (got, said) = w.by(&nowhere, order, Some(true));
        (got, said)
    };
    let why = go(&order).0.unwrap_err();
    assert!(why.contains("it has none; --from https://"), "{why}");
    w.plugin.git(&["remote", "add", "origin", "x"]);
    for (origin, told) in [
        (
            "git@example.org:acme/notes.git",
            "origin is git@example.org:acme/notes.git; --from",
        ),
        (
            "ssh://example.org/acme/notes",
            "origin is ssh://example.org/acme/notes; --from",
        ),
        (
            "https://me:hunter2@example.org/acme/notes",
            "which is not shown; --from",
        ),
        (
            "https://example.org/acme/notes?key=hunter2",
            "which is not shown; --from",
        ),
        (
            "ssh://me:hunter2@example.org/acme/notes",
            "which is not shown; --from",
        ),
        (
            "a\u{1b}[2J\u{202e}b",
            "origin is a\\u{1b}[2J\\u{202e}b; --from",
        ),
    ] {
        w.plugin.git(&["config", "remote.origin.url", origin]);
        let was = w.text();
        let why = go(&order).0.unwrap_err();
        assert!(why.contains(told) && !why.contains("hunter2"), "{why}");
        assert_eq!(w.text(), was);
        // Given with it, the address stands beside the origin in the question.
        let (_, said) = w.by(&nowhere, &with_from, Some(false));
        assert!(
            said.contains(&format!("plugin notes from {REPO}\n")),
            "{said}"
        );
        assert!(
            said.contains("came from another address than the entry has: "),
            "{said}"
        );
        assert!(
            !said.contains("hunter2") && !said.contains('\u{1b}'),
            "{said}"
        );
    }
    w.plugin
        .git(&["config", "--add", "remote.origin.url", REPO]);
    let why = go(&order).0.unwrap_err();
    assert!(
        why.contains("it has more than one address; --from"),
        "{why}"
    );
    w.plugin
        .git(&["config", "--unset-all", "remote.origin.url"]);
    w.plugin.git(&["config", "remote.origin.url", REPO]);
    let (got, said) = go(&order);
    assert_eq!(got.unwrap(), Some(on(&["acme-web"])));
    assert!(!said.contains("another address"), "{said}");
    assert_eq!(w.entry().repo, REPO);
}

/// A clone changes where the tag is read and nothing of what a yes covers.
#[test]
fn a_clone_is_held_to_the_same_rules() {
    let w = World::new("change-clone-rules", "menu").listed("product");
    let nowhere = w.nowhere();
    let from_clone = |mut order: Order| {
        order.clone = Some(w.plugin.runner().to);
        order
    };
    let refused = |order: Order, why: &str| {
        let was = w.text();
        let got = w
            .by(&nowhere, &from_clone(order), Some(true))
            .0
            .unwrap_err();
        assert!(got.contains(why), "{got}");
        assert_eq!(w.text(), was);
    };
    refused(
        update("1.1.0"),
        "nothing is written, as this cannot be given",
    );
    refused(
        update("3.0.0"),
        "has no tag v3.0.0; fetch it there with your own account: git fetch --tags",
    );
    refused(with_yes(update("1.1.0"), &w.c1), "--yes names the commit");
    w.plugin.git(&["tag", "-f", "v1.0.0", &w.c2]);
    refused(enable(&["acme-api"]), "the tag v1.0.0 was moved");
}

#[test]
fn update_writes_the_version_the_commit_and_the_grants() {
    let w = World::new("change-update", "menu").listed("product menu");
    let was = w.text();
    let (got, said) = w.go(&update("1.1.0"), Some(true));
    assert_eq!(got.unwrap(), Some(on(&["acme-web"])));
    assert!(said.contains("new in this version: menu"), "{said}");
    assert_eq!(
        w.text(),
        was.replace(&w.c1, &w.c2)
            .replace("version = \"1.0.0\"", "version = \"1.1.0\"")
            .replace("grants = \"product\"", "grants = \"product menu\"")
    );
    // Once more there is nothing to do, and nothing to ask.
    let (got, said) = w.go(&update("1.1.0"), Some(false));
    assert_eq!(got.unwrap(), None);
    assert!(
        said.contains("nothing changed") && !said.contains(" ? "),
        "{said}"
    );
}

/// A word is judged by the release of each factory that is given it, before
/// anybody is asked and with no line shown for a file of theirs (#3382).
#[test]
fn a_grant_that_a_factorys_release_does_not_take_is_refused_by_name() {
    let w = World::new("change-words", "skill:greet2").listed("product skill:greet2");
    at(&w.settings, "acme-web", "v2.2.1");
    let why = "nothing is written, as this cannot be given:\n\
               factory acme-web is at tehas v2.2.1, which does not take skill:greet2 (from tehas 2.3.0-alpha.3 on): one such word stops every command of a factory\n\
               upgrade each factory named here first, or turn the plugin off for those with `industry plugin disable`";
    let said = w.refused(&update("1.1.0"), why);
    assert!(
        !said.contains(" ? ") && !said.contains("TEHAS_PLUGIN=on"),
        "{said}"
    );
    for tag in ["v2.3.0-alpha.3", "v2.3.0"] {
        let w = World::new("change-words-in", "skill:greet2").listed("product skill:greet2");
        at(&w.settings, "acme-web", tag);
        let (got, said) = w.go(&update("1.1.0"), Some(true));
        assert_eq!(got.unwrap(), Some(on(&["acme-web"])), "{tag}");
        assert!(said.contains("TEHAS_PLUGIN=on"), "{tag}: {said}");
    }

    // Of a new plugin each factory is judged, and the one that is too old named.
    let w = World::new("change-words-new", "skill:greet2");
    at(&w.settings, "acme-web", "v2.3.0");
    at(&w.settings, "acme-api", "v2.2.1");
    let both = new("1.1.0", &["acme-api", "acme-web"]);
    let (got, _) = w.go(&both, Some(true));
    let why = got.unwrap_err();
    assert!(
        why.contains("factory acme-api is at tehas v2.2.1")
            && why.contains("upgrade each factory named here first, or leave those out: --factory names the others")
            && !why.contains("acme-web"),
        "{why}"
    );
    let (got, _) = w.go(&new("1.1.0", &["acme-web"]), Some(true));
    got.unwrap();
}

/// Settings that have such a word already are refused too, by an update to what
/// they have, and one that no release takes is no fault of a factory's.
#[test]
fn a_grant_that_stands_already_is_judged_as_a_new_one() {
    let w = World::new("change-words-had", "skill:greet2").listed("product skill:greet2");
    at(&w.settings, "acme-web", "v2.3.0");
    w.go(&update("1.1.0"), Some(true)).0.unwrap();
    at(&w.settings, "acme-web", "v2.2.1");
    w.refused(&update("1.1.0"), "factory acme-web is at tehas v2.2.1");

    let w = World::new("change-words-none", "").listed("product cycle-lend");
    let text = w
        .text()
        .replace("grants = \"product\"", "grants = \"product cycle-lend\"");
    std::fs::write(w.file(), text).unwrap();
    let why = "the settings' grants have cycle-lend, which no release of tehas is known to take: correct the grants";
    let (got, _) = w.go(&enable(&["acme-api"]), Some(true));
    let got = got.unwrap_err();
    assert!(got.contains(why) && !got.contains("factory acme"), "{got}");
}

/// A factory before 2.1 runs no plugin, whatever this one is granted. One that
/// has the plugin already holds back no other that joins.
#[test]
fn a_factory_before_plugins_is_given_none() {
    let w = World::new("change-before", "");
    at(&w.settings, "acme-api", "v2.0.1");
    let was = w.text();
    let (got, _) = w.go(&new("1.0.0", &["acme-api", "acme-web"]), Some(true));
    let why = got.unwrap_err();
    assert!(
        why.contains("factory acme-api is at tehas v2.0.1, which runs no plugins"),
        "{why}"
    );
    assert_eq!(w.text(), was);

    let w = World::new("change-before-on", "").listed("product");
    at(&w.settings, "acme-web", "v2.0.1");
    let (got, _) = w.go(&enable(&["acme-api"]), Some(true));
    assert_eq!(got.unwrap(), Some(on(&["acme-web", "acme-api"])));
    w.refused(
        &update("1.1.0"),
        "nothing is written, as this cannot be given",
    );

    // One that is given none is no bar to another, whatever it is at.
    for tag in ["v2.0.0-rc.1", "v2.0.1"] {
        let w = World::new("change-before-out", "");
        at(&w.settings, "acme-api", tag);
        let (got, said) = w.go(&new("1.0.0", &["acme-web"]), Some(true));
        assert_eq!(got.unwrap(), Some(on(&["acme-web"])), "{tag}");
        assert!(!said.contains(tag), "{said}");
    }
}

/// A yes beforehand covers a version that asks for nothing new, and is held
/// to the commit it names.
#[test]
fn a_yes_beforehand_covers_an_update_with_no_new_ask() {
    let w = World::new("change-yes", "").listed("product");
    w.refused(&with_yes(update("1.1.0"), &w.c1), "--yes names the commit");
    let (got, _) = w.go(&with_yes(update("1.1.0"), &w.c2), None);
    got.unwrap();
    assert_eq!(w.entry().commit, w.c2);

    let w = World::new("change-yes-new", "menu").listed("product menu");
    w.refused(&with_yes(update("1.1.0"), &w.c2), "new: menu");
}

#[test]
fn an_ask_over_the_ceiling_is_shown_and_refused_without_a_question() {
    let w = World::new("change-over", "menu").listed("product");
    let said = w.refused(&update("1.1.0"), "it is over the plugin's ceiling");
    assert!(
        said.contains("it asks for menu") && !said.contains(" ? "),
        "{said}"
    );
}

#[test]
fn a_moved_tag_is_no_enable_and_an_update_by_a_person_alone() {
    let w = World::new("change-moved", "").listed("product");
    w.plugin.git(&["tag", "--force", "v1.0.0", &w.c2]);
    // Said before the manifest there is read, which names 1.1.0.
    let moved = format!(
        "the tag v1.0.0 was moved: it was at {} and is at {}",
        w.c1, w.c2
    );
    w.refused(&enable(&["acme-api"]), &moved);
    let said = w.refused(&update("1.0.0"), "is refused");
    assert_eq!(said, format!("{moved}\n"));
    w.plugin
        .write("tehas-plugin.json", &manifest("1.0.0", "product"));
    let c3 = w.plugin.commit();
    w.plugin.git(&["tag", "--force", "v1.0.0", &c3]);
    w.refused(&with_yes(update("1.0.0"), &c3), "the tag v1.0.0 was moved");
    w.go(&update("1.0.0"), Some(true)).0.unwrap();
    assert_eq!(w.entry().commit, c3);
}

/// What can't be written is said before anybody is asked.
#[test]
fn a_list_written_another_way_is_refused_without_a_question() {
    let w = World::new("change-inline", "menu").listed("product");
    let (head, entry) = w
        .text()
        .split_once("\n[[plugin]]\n")
        .map(|(h, e)| (h.to_owned(), e.trim().replace('\n', ", ")))
        .unwrap();
    std::fs::write(w.file(), format!("plugin = [{{{entry}}}]\n{head}")).unwrap();
    let said = w.refused(&enable(&["acme-api"]), "change it by hand");
    assert!(!said.contains(" ? "), "{said}");
}

/// The yes was to what was shown.
#[test]
fn a_file_that_changes_during_the_question_is_left() {
    let w = World::new("change-race", "menu");
    let mut ask = || {
        std::fs::write(w.file(), w.text() + "# theirs\n").unwrap();
        true
    };
    let r = w.plugin.runner();
    let got = change(
        &r,
        &w.settings,
        &new("1.1.0", &[]),
        &[],
        Some(&mut ask),
        &mut |_| {},
    );
    let Err(Stop::Refused(why)) = got else {
        panic!("{got:?}")
    };
    assert!(why.contains("changed while this command ran"), "{why}");
    assert!(w.text().ends_with("# theirs\n") && !w.text().contains("[[plugin]]"));
}

#[test]
fn settings_that_do_not_load_are_told_apart() {
    let w = World::new("change-malformed", "menu");
    std::fs::write(w.file(), w.text() + "[[plugin]]\n").unwrap();
    let got = change(
        &w.plugin.runner(),
        &w.settings,
        &enable(&[]),
        &[],
        None,
        &mut |_| {},
    );
    assert!(matches!(got, Err(Stop::Settings(_))), "{got:?}");
}
