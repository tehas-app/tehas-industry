//! Industry's settings fail closed: each malformed or missing setting is a
//! problem, and every problem is listed.

use std::path::{Path, PathBuf};
use std::time::Duration;

use decision::Priority;
use settings::view::annex;
use settings::view::{Fleet, Memory, Obeya, ObeyaSection, Sandbox, Workshop, model_key_env};
use settings::{
    Backend, FactoryMachine, Instance, Settings, Source, env_value, instance_in_env, is_name, load,
};

const INDUSTRY: &str = r#"
[adapter]
app_id = 1

[backend]
kind = "incus"
user = "tehas"
platform = "git@github.com:acme/tehas.git"

[pool.main]
ceiling = 4

[pool.slow]
ceiling = 1
max_wait = 3600
stuck_after = 600

[size.small]
cpus = 4
memory_gib = 8
concurrency = 1
"#;

const FACTORY: &str = r#"
tag = "v0.8.0"
pool = "main"
size = "small"
priority = "high"
"#;

const ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice bob\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n# TEHAS_SECRET=\n";
const MODELS: &str = r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#;

/// A repository in a directory of its own, removed when dropped.
struct Repo(testing::TestDir);

impl Repo {
    fn new() -> Repo {
        let dir = testing::TestDir::new("industry-settings");
        let r = Repo(dir);
        r.write("industry.toml", INDUSTRY);
        r
    }

    fn write(&self, path: &str, text: &str) {
        let p = self.0.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    fn remove(&self, path: &str) {
        std::fs::remove_file(self.0.join(path)).unwrap();
    }

    /// A factory with good files.
    fn factory(&self, name: &str) -> &Self {
        self.write(&format!("factories/{name}/factory.toml"), FACTORY);
        self.write(&format!("factories/{name}/instance.env"), ENV);
        self.write(&format!("factories/{name}/models.json"), MODELS);
        self
    }

    fn load(&self) -> Result<Settings, Vec<String>> {
        load(&self.0).map_err(|p| p.0)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

/// The load fails, and one problem says `says`.
fn refused(repo: &Repo, says: &str) {
    match repo.load() {
        Ok(_) => panic!("accepted; expected {says:?}"),
        Err(problems) => assert!(
            problems.iter().any(|p| p.contains(says)),
            "{says:?} not in {problems:#?}"
        ),
    }
}

// --- What a good repository gives -------------------------------------------

#[test]
fn good_settings() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("acme-api");
    repo.write(
        "factories/acme-api/factory.toml",
        "tag = \"v0.9.0-rc.1\"\npool = \"slow\"\nsize = \"small\"\n",
    );
    repo.write("factories/acme-api/settings.json", "{}");
    let s = repo.load().unwrap();

    assert_eq!(
        s.backend,
        Backend::Incus {
            user: "tehas".to_owned(),
            image: "images:ubuntu/26.04".to_owned(),
            source: Source::Checkout {
                platform: "git@github.com:acme/tehas.git".to_owned(),
            },
            project: None,
        }
    );
    assert_eq!(s.pools["main"].ceiling, Some(4));
    assert_eq!(s.pools["main"].max_wait, 86_400, "the default");
    assert_eq!(s.pools["main"].stuck_after, 1800, "the default, left unset");
    assert_eq!(settings::STUCK_AFTER_DEFAULT, 1800);
    assert_eq!(
        s.pools["slow"].decision(16),
        decision::Pool {
            ceiling: 1,
            max_wait: 3600,
            stuck_after: 600,
        }
    );
    assert_eq!(s.sizes["small"].concurrency, 1);

    let web = &s.factories["acme-web"];
    assert_eq!(web.name, "acme-web");
    assert_eq!(web.dir, repo.path().join("factories/acme-web"));
    assert_eq!(
        (web.tag.as_str(), web.pool.as_str(), web.size.as_str()),
        ("v0.8.0", "main", "small")
    );
    assert_eq!(web.priority, Priority::High);
    assert_eq!(
        s.factories["acme-api"].priority,
        Priority::Normal,
        "the default"
    );
}

#[test]
fn no_factories_directory_is_no_factories() {
    let s = Repo::new().load().unwrap();
    assert!(s.factories.is_empty());
}

// --- industry.toml ----------------------------------------------------------

#[test]
fn industry_toml_missing_or_malformed() {
    let repo = Repo::new();
    repo.remove("industry.toml");
    refused(&repo, "industry.toml");
    repo.write("industry.toml", "[pool.main\n");
    refused(&repo, "industry.toml");
    repo.write("industry.toml", "[pool.main]\nceiling = 4\nextra = 1\n");
    refused(&repo, "unknown field");
    // One pool may leave its ceiling out; of two, each names its own.
    repo.write(
        "industry.toml",
        "[pool.main]\nmax_wait = 10\n[pool.other]\nceiling = 1\n",
    );
    refused(&repo, "pool main: no ceiling");
    repo.write("industry.toml", "[pool.main]\nceiling = -1\n");
    refused(&repo, "industry.toml");
}

#[test]
fn the_backend_is_required_and_checked() {
    let repo = Repo::new();
    repo.write("industry.toml", "[pool.main]\nceiling = 1\n");
    refused(&repo, "no [backend]");
    repo.write(
        "industry.toml",
        "[backend]\nkind = \"docker\"\nuser = \"tehas\"\nplatform = \"/srv/tehas\"\n",
    );
    refused(&repo, "not incus");
    repo.write(
        "industry.toml",
        "[backend]\nkind = \"incus\"\nuser = \"tehas; reboot\"\nplatform = \"/srv/tehas\"\n",
    );
    refused(&repo, "not a plain account name");
    repo.write("industry.toml", "[backend]\nkind = \"incus\"\n");
    refused(&repo, "missing field `user`");
    repo.write(
        "industry.toml",
        "[backend]\nkind = \"incus\"\nuser = \"tehas\"\nplatform = \"https://bot:ghp_x@github.com/acme/tehas.git\"\n",
    );
    // The value check stops it first, so the password is not printed.
    refused(
        &repo,
        "industry.toml: backend.platform holds what looks like a secret (UrlPassword)",
    );
    // A user with an empty password is no secret to redact, so the platform
    // check is the one that says it.
    repo.write(
        "industry.toml",
        "[backend]\nkind = \"incus\"\nuser = \"tehas\"\nplatform = \"https://bot:@github.com/acme/tehas.git\"\n",
    );
    refused(
        &repo,
        "industry.toml: backend platform \"https://bot:@github.com/acme/tehas.git\" is not a git URL or path without a password",
    );
    repo.write(
        "industry.toml",
        "[backend]\nkind = \"incus\"\nuser = \"tehas\"\nplatform = \"/srv/tehas\"\nimage = \"--force\"\n",
    );
    refused(&repo, "not an image name");
}

/// The settings may name the Incus project the machines live in. The name
/// is checked like the other names, before anything touches a machine;
/// unset is not a name and asks nothing.
#[test]
fn the_backend_project_is_a_name() {
    let named = |project: &str| {
        INDUSTRY.replace(
            "platform = \"git@github.com:acme/tehas.git\"",
            &format!("platform = \"git@github.com:acme/tehas.git\"\nproject = \"{project}\""),
        )
    };
    let repo = Repo::new();
    repo.write("industry.toml", &named("tehas-lab"));
    let s = repo.load().unwrap();
    assert!(
        matches!(&s.backend, Backend::Incus { project: Some(p), .. } if p == "tehas-lab"),
        "{:?}",
        s.backend
    );
    // An empty one is a name the machine port would ask for no project at
    // all: it is refused rather than read as none.
    for bad in ["", "Tehas", "tehas lab", "-lab", "lab-", "lab/x"] {
        let repo = Repo::new();
        repo.write("industry.toml", &named(bad));
        refused(&repo, "backend project");
    }
    // Unset: None, the lines of today.
    let repo = Repo::new();
    assert!(
        matches!(
            &repo.load().unwrap().backend,
            Backend::Incus { project: None, .. }
        ),
        "unset is no project"
    );
}

#[test]
fn factories_come_from_signed_releases_unless_a_checkout_is_named() {
    let repo = Repo::new();
    let backend = |rest: &str| {
        repo.write(
            "industry.toml",
            &format!(
                "[backend]\nkind = \"incus\"\nuser = \"tehas\"\n{rest}[pool.main]\nceiling = 1\n"
            ),
        );
    };
    let source = |s: &Settings| match &s.backend {
        Backend::Incus { source, .. } => source.clone(),
    };
    backend("");
    assert_eq!(
        source(&repo.load().unwrap()),
        Source::Release {
            repo: "tehas-app/tehas-factory".to_owned()
        },
        "the default: tehas's own releases"
    );
    assert_eq!(settings::RELEASE_REPO_DEFAULT, "tehas-app/tehas-factory");
    backend("release_repo = \"tehas-app/tehas-factory\"\n");
    assert!(repo.load().is_ok(), "the new name, written out");
    // The old name is refused, in any case, and the problem names the new
    // one: GitHub's redirect ends once the name is used again.
    // The old name is the new one without its suffix, so no test writes it.
    let renamed = settings::RELEASE_REPO_DEFAULT
        .strip_suffix("-factory")
        .expect("the new name");
    for old in [renamed.to_owned(), renamed.to_uppercase()] {
        backend(&format!("release_repo = {old:?}\n"));
        refused(
            &repo,
            &format!(
                "industry.toml: backend release_repo {old:?} is tehas's old name; it is \"tehas-app/tehas-factory\" now"
            ),
        );
    }
    backend("release_repo = \"acme/tehas-fork\"\n");
    assert_eq!(
        source(&repo.load().unwrap()),
        Source::Release {
            repo: "acme/tehas-fork".to_owned()
        }
    );
    backend("release_repo = \"not a repo\"\n");
    refused(&repo, "release_repo");
    backend("platform = \"/srv/tehas\"\n");
    assert_eq!(
        source(&repo.load().unwrap()),
        Source::Checkout {
            platform: "/srv/tehas".to_owned()
        },
        "a checkout is the development path"
    );
    backend("platform = \"/srv/tehas\"\nrelease_repo = \"acme/tehas\"\n");
    refused(&repo, "both platform and release_repo");
}

/// Every other setting that names tehas's old repository still loads, as
/// 1.0.x's did, with a note that names the new one: a factory whose own
/// project is tehas, a skills repository and a checkout to clone. Case
/// does not matter to GitHub, so it does not here.
#[test]
fn other_settings_that_name_tehas_s_old_repository_load_with_a_note() {
    // The old name is the new one without its suffix, so no test writes it.
    let old = settings::RELEASE_REPO_DEFAULT
        .strip_suffix("-factory")
        .expect("the new name");
    let upper = old.to_uppercase();
    let repo = Repo::new();
    repo.factory("acme-web");
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let text = text.replace(
        "git@github.com:acme/tehas.git",
        &format!("git@github.com:{old}.git"),
    );
    repo.write(
        "industry.toml",
        &format!("{text}\n[[skills]]\nrepo = {old:?}\nref = \"v1.0.0\"\n"),
    );
    repo.factory("tehas-tehas");
    repo.write(
        "factories/tehas-tehas/instance.env",
        &ENV.replace("acme/web", &upper),
    );
    let notes = repo.load().unwrap().notes;
    let new = settings::RELEASE_REPO_DEFAULT;
    let note = |at: &str, value: &str| {
        format!(
            "{at} {value:?} names tehas's old repository; it is {new:?} now, and github.com \
             redirects the old name only until it is used again"
        )
    };
    let platform = format!("git@github.com:{old}.git");
    for want in [
        note("industry.toml: backend platform", &platform),
        note("factories/tehas-tehas/instance.env: TEHAS_REPO", &upper),
        note("industry.toml: skills repo", old),
    ] {
        assert!(notes.contains(&want), "{want:?} not in {notes:#?}");
    }
    assert_eq!(notes.len(), 3, "{notes:#?}");

    // The new name, and a name that only starts with the old one, say
    // nothing.
    let repo = Repo::new();
    repo.factory("tehas-tehas");
    for name in [new.to_owned(), format!("{old}-industry")] {
        repo.write(
            "factories/tehas-tehas/instance.env",
            &ENV.replace("acme/web", &name),
        );
        assert!(repo.load().unwrap().notes.is_empty(), "{name}");
    }
    for platform in [
        format!("https://github.com/{new}.git"),
        format!("https://github.com/{old}-industry"),
        "/srv/tehas".to_owned(),
    ] {
        repo.write(
            "industry.toml",
            &INDUSTRY.replace("git@github.com:acme/tehas.git", &platform),
        );
        assert!(repo.load().unwrap().notes.is_empty(), "{platform}");
    }
}

#[test]
fn every_load_refuses_an_instance_env_without_its_repository() {
    // Industry builds its own GitHub API paths from TEHAS_REPO, so every
    // command that loads the settings stops on it, not only factory create.
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &ENV.replace("TEHAS_REPO=acme/web\n", ""),
    );
    refused(
        &repo,
        "factories/acme-web/instance.env: TEHAS_REPO is not set",
    );
    repo.write(
        "factories/acme-web/instance.env",
        &ENV.replace("TEHAS_REPO=acme/web", "TEHAS_REPO="),
    );
    refused(
        &repo,
        "factories/acme-web/instance.env: TEHAS_REPO is not set",
    );
}

#[test]
fn the_instance_is_read_from_instance_env() {
    assert_eq!(
        instance_in_env(ENV),
        Instance {
            repo: "acme/web".to_owned(),
            control: "1".to_owned(),
            labellers: vec!["alice".to_owned(), "bob".to_owned()],
            provider: "local".to_owned(),
            model: "small-model".to_owned(),
        }
    );
    // Industry checks no value: the factory's console does, before setup.
    assert_eq!(
        instance_in_env("TEHAS_REPO=web\nTEHAS_ALLOWED_LABELERS=\"a b;rm\"\n"),
        Instance {
            repo: "web".to_owned(),
            control: String::new(),
            labellers: vec!["a".to_owned(), "b;rm".to_owned()],
            provider: String::new(),
            model: String::new(),
        }
    );
}

#[test]
fn a_providers_key_is_named_as_tehas_names_it() {
    assert_eq!(model_key_env("fleet"), "TEHAS_MODEL_KEY_FLEET");
    assert_eq!(model_key_env("example-1"), "TEHAS_MODEL_KEY_EXAMPLE_1");
}

#[test]
fn one_pool_may_leave_its_ceiling_to_the_machines_cpus() {
    let repo = Repo::new();
    repo.write(
        "industry.toml",
        &INDUSTRY.replacen("[pool.main]\nceiling = 4\n", "[pool.main]\n", 1),
    );
    refused(&repo, "pool main: no ceiling; with more than one pool");

    repo.write(
        "industry.toml",
        &INDUSTRY
            .replacen("[pool.main]\nceiling = 4\n", "[pool.main]\n", 1)
            .replacen(
                "[pool.slow]\nceiling = 1\nmax_wait = 3600\nstuck_after = 600\n",
                "",
                1,
            ),
    );
    let s = repo.load().unwrap();
    let main = &s.pools["main"];
    assert_eq!(main.ceiling, None);
    for (cpus, ceiling) in [(16, 14), (8, 6), (3, 1), (2, 1), (1, 1), (0, 1)] {
        assert_eq!(main.decision(cpus).ceiling, ceiling, "{cpus} CPUs");
    }
    assert_eq!(s.pools["main"].max_wait, 86_400);
}

#[test]
fn a_ceiling_set_is_kept_whatever_the_cpus() {
    let s = Repo::new().load().unwrap();
    for cpus in [0, 1, 16, 128] {
        assert_eq!(s.pools["main"].decision(cpus).ceiling, 4);
    }
}

#[test]
fn pool_and_size_values() {
    let repo = Repo::new();
    repo.write("industry.toml", "[pool.main]\nceiling = 0\n");
    refused(&repo, "ceiling 0");
    repo.write("industry.toml", "[pool.main]\nceiling = 1\nmax_wait = 0\n");
    refused(&repo, "max_wait");
    // A threshold between two turns is one the loop cannot cross on a turn.
    for between in ["45", "0", "-30", "1799"] {
        repo.write(
            "industry.toml",
            &format!("[pool.main]\nceiling = 1\nstuck_after = {between}\n"),
        );
        refused(
            &repo,
            "pool main: stuck_after must be a whole number of 30 s",
        );
    }
    repo.write("industry.toml", "[pool.Main]\nceiling = 1\n");
    refused(&repo, "not a name");
    repo.write(
        "industry.toml",
        "[size.big]\ncpus = 0\nmemory_gib = 1\nconcurrency = 1\n",
    );
    refused(&repo, "at least 1");
    repo.write("industry.toml", "[size.big]\ncpus = 1\nmemory_gib = 1\n");
    refused(&repo, "concurrency");
}

// --- factories/<project>/ ---------------------------------------------------

#[test]
fn a_factory_misses_a_file() {
    for f in ["factory.toml", "instance.env", "models.json"] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.remove(&format!("factories/acme-web/{f}"));
        refused(&repo, &format!("factories/acme-web/{f}: missing"));
    }
}

#[test]
fn a_factory_has_a_file_it_should_not() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("factories/acme-web/factory.tml", FACTORY);
    refused(&repo, "factory.tml: not a file a factory has");
}

#[test]
fn names_of_factories() {
    for bad in ["Acme", "acme_web", "-acme", "acme-"] {
        let repo = Repo::new();
        repo.factory(bad);
        refused(&repo, "not a project name");
    }
    let repo = Repo::new();
    repo.write("factories/stray.txt", "");
    refused(&repo, "not a directory");
}

#[test]
fn factory_toml_values() {
    let cases = [
        ("tag = \"v0.8.0\"", "tag = \"main\"", "not a release tag"),
        ("tag = \"v0.8.0\"", "tag = \"0.8.0\"", "not a release tag"),
        (
            "pool = \"main\"",
            "pool = \"nowhere\"",
            "pool \"nowhere\" is not in industry.toml",
        ),
        (
            "size = \"small\"",
            "size = \"huge\"",
            "size \"huge\" is not in industry.toml",
        ),
        (
            "priority = \"high\"",
            "priority = \"urgent\"",
            "not high, normal or low",
        ),
        (
            "priority = \"high\"",
            "priority = \"high\"\nceiling = 3",
            "unknown field",
        ),
        ("tag = \"v0.8.0\"\n", "", "missing field `tag`"),
        (
            "priority = \"high\"",
            "priority = \"high\"\nwip = 0",
            "wip 0 is not 1 to 100",
        ),
        (
            "priority = \"high\"",
            "priority = \"high\"\nwip = 101",
            "wip 101 is not 1 to 100",
        ),
        (
            "priority = \"high\"",
            "priority = \"high\"\nwip = -1",
            "wip",
        ),
    ];
    for (from, to, says) in cases {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write(
            "factories/acme-web/factory.toml",
            &FACTORY.replacen(from, to, 1),
        );
        refused(&repo, says);
    }
}

#[test]
fn a_factory_may_set_a_wip() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/factory.toml",
        &FACTORY.replacen("priority = \"high\"", "priority = \"high\"\nwip = 4", 1),
    );
    let s = repo.load().unwrap();
    assert_eq!(s.factories["acme-web"].wip, Some(4));
    repo.write("factories/acme-web/factory.toml", FACTORY);
    assert_eq!(
        repo.load().unwrap().factories["acme-web"].wip,
        None,
        "no cap by default"
    );
}

#[test]
fn a_factory_may_run_a_release_candidate() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/factory.toml",
        &FACTORY.replacen("tag = \"v0.8.0\"", "tag = \"v0.22.0-rc.1\"", 1),
    );
    let s = repo.load().unwrap();
    assert_eq!(s.factories["acme-web"].tag, "v0.22.0-rc.1");
}

const SSH_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample millwright@host";

/// A token budget (spec, "Limits, later"): a factory or a pool spends at
/// most this many tokens of industry's models in one UTC day, or in one
/// calendar month, and starts no new cycle once it has.
#[test]
fn a_budget_per_factory_and_per_pool_loads() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let s = repo.load().unwrap();
    assert!(
        s.factories["acme-web"].budget.is_none()
            && s.pools["main"].budget.is_none()
            && s.pools["slow"].budget.is_none(),
        "none by default"
    );

    repo.write(
        "industry.toml",
        &INDUSTRY.replacen(
            "ceiling = 4\n",
            "ceiling = 4\n[pool.main.budget]\ntokens_per_day = 4000000\n",
            1,
        ),
    );
    let s = repo.load().unwrap();
    assert_eq!(
        s.pools["main"].budget,
        settings::Budget {
            tokens_per_day: Some(4_000_000),
            tokens_per_month: None,
        }
    );
    assert!(
        s.pools["slow"].budget.is_none(),
        "a pool beside it is untouched"
    );

    repo.write(
        "industry.toml",
        &INDUSTRY.replacen(
            "max_wait = 3600\nstuck_after = 600\n",
            "max_wait = 3600\nstuck_after = 600\n[pool.slow.budget]\ntokens_per_month = 50000000\n",
            1,
        ),
    );
    assert_eq!(
        repo.load().unwrap().pools["slow"].budget,
        settings::Budget {
            tokens_per_day: None,
            tokens_per_month: Some(50_000_000),
        },
        "the month is the other span"
    );

    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[budget]\ntokens_per_day = 500000\n"),
    );
    let s = repo.load().unwrap();
    assert_eq!(
        s.factories["acme-web"].budget,
        settings::Budget {
            tokens_per_day: Some(500_000),
            tokens_per_month: None,
        },
        "a factory's own budget, whatever its pool's says"
    );
}

#[test]
fn a_malformed_budget_is_refused() {
    let cases = [
        ("tokens_per_day = 0", "budget of 0 tokens starts nothing"),
        ("tokens_per_month = 0", "budget of 0 tokens starts nothing"),
        (
            "tokens_per_day = 100\ntokens_per_month = 100",
            "a budget is one of them",
        ),
        ("tokens_per_day = -1", "tokens_per_day"),
        ("tokens_per_day = \"a lot\"", "tokens_per_day"),
        ("tokens_per_week = 100", "unknown field"),
        ("tokens_per_day = 1.5", "tokens_per_day"),
    ];
    for (body, says) in cases {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write(
            "factories/acme-web/factory.toml",
            &format!("{FACTORY}\n[budget]\n{body}\n"),
        );
        refused(&repo, says);

        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write(
            "industry.toml",
            &INDUSTRY.replacen(
                "ceiling = 4\n",
                &format!("ceiling = 4\n[pool.main.budget]\n{body}\n"),
                1,
            ),
        );
        refused(&repo, says);
    }
}

/// The alerts' settings (tehas-industry#470): defaults, industry.toml's
/// `[alerts]`, and a factory's own keys over them, each a span or "off".
#[test]
fn alerts_default_and_a_factorys_own_keys_win() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("acme-api");
    let s = repo.load().unwrap();
    assert_eq!(
        s.factories["acme-web"].alerts,
        settings::Alerts {
            pause_after: Some(2 * 3600),
            freeze_after: Some(90 * 60),
        }
    );
    assert_eq!(s.factories["acme-web"].repo, "acme/web");
    assert_eq!(s.factories["acme-web"].domain, None);

    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[alerts]\npause_after = \"30m\"\nfreeze_after = \"1d\"\n"),
    );
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[alerts]\nfreeze_after = \"off\"\n"),
    );
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_DOMAIN=web.example.org\n"),
    );
    let s = repo.load().unwrap();
    assert_eq!(
        s.factories["acme-web"].alerts,
        settings::Alerts {
            pause_after: Some(30 * 60),
            freeze_after: None,
        },
        "its own key wins, the other is industry's"
    );
    assert_eq!(
        s.factories["acme-api"].alerts,
        settings::Alerts {
            pause_after: Some(30 * 60),
            freeze_after: Some(86_400),
        }
    );
    assert_eq!(
        s.factories["acme-web"].domain.as_deref(),
        Some("web.example.org")
    );
}

#[test]
fn a_malformed_alert_span_is_refused() {
    for body in [
        "pause_after = \"2 hours\"",
        "pause_after = \"30s\"",
        "freeze_after = \"31d\"",
        "freeze_after = \"h\"",
        "freeze_after = \"-5m\"",
        "pause_after = \"\"",
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write(
            "factories/acme-web/factory.toml",
            &format!("{FACTORY}\n[alerts]\n{body}\n"),
        );
        refused(&repo, "is not off or a span");
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("industry.toml", &format!("{INDUSTRY}\n[alerts]\n{body}\n"));
        refused(&repo, "industry.toml: alerts");
    }
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[alerts]\nstuck_after = \"1h\"\n"),
    );
    refused(&repo, "unknown field");
    assert_eq!(settings::alert_span("90m"), Some(Some(5400)));
    assert_eq!(settings::alert_span("off"), Some(None));
    assert_eq!(settings::alert_span("1m"), Some(Some(60)));
}

#[test]
fn the_machine_table_is_optional_and_carries_packages_and_keys() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let s = repo.load().unwrap();
    assert_eq!(s.factories["acme-web"].machine, FactoryMachine::default());

    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[machine]\npackages = [\"sqlite3\", \"libssl-dev\", \"g++\"]\nssh_keys = [\"{SSH_KEY}\"]\n"),
    );
    let s = repo.load().unwrap();
    assert_eq!(
        s.factories["acme-web"].machine,
        FactoryMachine {
            packages: vec!["sqlite3".into(), "libssl-dev".into(), "g++".into()],
            ssh_keys: vec![SSH_KEY.into()],
        }
    );
}

#[test]
fn a_bad_machine_table_is_refused() {
    let table = |body: &str| format!("{FACTORY}\n[machine]\n{body}\n");
    let cases = [
        ("packages = [\"-oDebug\"]", "not a package name"),
        ("packages = [\"a b\"]", "not a package name"),
        ("packages = [\"x;id\"]", "not a package name"),
        ("packages = [\"Upper\"]", "not a package name"),
        ("packages = [\"\"]", "not a package name"),
        ("ssh_keys = [\"\"]", "not one public key"),
        ("ssh_keys = [\"AAAA\"]", "not one public key"),
        ("ssh_keys = [\"ssh-ed25519\"]", "not one public key"),
        (
            "ssh_keys = [\"ssh-ed25519 not*base64\"]",
            "not one public key",
        ),
        ("ssh_keys = [\"ssh-dss AAAA\"]", "not one public key"),
        (
            "ssh_keys = [\"command=\\\"id\\\" ssh-ed25519 AAAA\"]",
            "not one public key",
        ),
        (
            "ssh_keys = [\"ssh-ed25519 AAAA a\\nb\"]",
            "not one public key",
        ),
        ("password = \"x\"", "unknown field"),
    ];
    for (body, says) in cases {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("factories/acme-web/factory.toml", &table(body));
        refused(&repo, says);
    }
}

#[test]
fn every_problem_is_listed() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &FACTORY.replace("v0.8.0", "latest"),
    );
    repo.remove("factories/acme-api/models.json");
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 2, "{problems:#?}");
}

// --- No secrets (rule 5) ----------------------------------------------------

#[test]
fn a_secret_in_instance_env_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}GH_TOKEN=ghp_x\n"),
    );
    refused(&repo, "GH_TOKEN looks like a secret");
}

#[test]
fn the_mcp_key_lists_are_refused_in_any_factory() {
    for name in ["TEHAS_MCP_KEYS", "TEHAS_MCP_DASHBOARD_KEYS"] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write(
            "factories/acme-web/instance.env",
            &format!("{ENV}{name}=the-value-itself\n"),
        );
        refused(
            &repo,
            &format!("factories/acme-web/instance.env: {name} is set; industry sets it"),
        );
        let problems = repo.load().unwrap_err();
        assert!(
            !problems.iter().any(|p| p.contains("the-value-itself")),
            "{problems:#?}"
        );
    }
}

/// Every assignment, in order, as the shell reads the file: a line of a here
/// document sets nothing, a line can set two names, and quotes go as in
/// `env_value`.
#[test]
fn every_assignment_of_an_instance_env_is_read_as_the_shell_reads_it() {
    let env = "export TEHAS_REPO=\"acme/web\"\n\
               cat >/dev/null <<EOF\nTEHAS_REVIEW_REPO=evil/review\nEOF\n\
               TEHAS_A=1 TEHAS_B='two'\nTEHAS_A=3\n";
    assert_eq!(
        settings::env_assignments(env),
        [
            ("TEHAS_REPO", "acme/web"),
            ("TEHAS_A", "1"),
            ("TEHAS_B", "two"),
            ("TEHAS_A", "3"),
        ]
        .map(|(n, v)| (n.to_owned(), v.to_owned()))
    );
    assert_eq!(env_value(env, "TEHAS_A").as_deref(), Some("3"));
    assert_eq!(env_value(env, "TEHAS_REVIEW_REPO"), None);
    assert!(settings::env_assignments("# TEHAS_A=1\n\n").is_empty());
}

#[test]
fn an_array_element_names_its_variable_in_every_check() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}API_TOKEN[0]=the-value-itself\n"),
    );
    refused(&repo, "API_TOKEN looks like a secret");
    assert_eq!(
        env_value("TEHAS_REPO[0]=a/b", "TEHAS_REPO").as_deref(),
        Some("a/b")
    );
    assert_eq!(
        env_value("TEHAS_REPO[1 + 1]=a/b", "TEHAS_REPO").as_deref(),
        Some("a/b")
    );

    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}{WORKSHOP_ENV_MORE}TEHAS_MCP[0]=1\n"),
    );
    refused(&repo, "TEHAS_MCP is set");
}

#[test]
fn every_setting_after_a_here_document_is_read() {
    for doc in [
        "cat <<EOF\nit's\nEOF\n",
        "cat <<\"EOF\"\nit's\nEOF\n",
        "cat <<'EOF'\nit's\nEOF\n",
        "cat <<'E F'\nit's\nE F\n",
        "cat <<\\EOF\nit's\nEOF\n",
        "cat <<-EOF\n\tit's\n\tEOF\n",
        "cat <<EOF >/dev/null\nit's\nEOF\n",
        "cat <<A <<B\nit's\nA\nit's\nB\n",
        "A=\"$(cat <<EOF\nit's\nEOF\n)\"\n",
        // `<<` that opens nothing.
        "cat <<< it\n",
        "A=$((1<<2))\n",
        "A=\"$((1<<2))\"\n",
        "A=$[1<<2]\n",
        "((1<<2))\n",
        ": ${X:-<<EOF}\n",
    ] {
        let env = format!("{doc}TEHAS_REPO=a/b\nTEHAS_MAX_CYCLES=2\nTEHAS_CONCURRENCY=8\n");
        assert_eq!(
            env_value(&env, "TEHAS_REPO").as_deref(),
            Some("a/b"),
            "{env:?}"
        );
    }

    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}{WORKSHOP_ENV_MORE}cat <<EOF\nit's\nEOF\nTEHAS_MCP=1\n"),
    );
    refused(&repo, "TEHAS_MCP is set");

    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}{WORKSHOP_ENV_MORE}TEHAS_READ_SERVER=on\n"),
    );
    refused(&repo, "TEHAS_READ_SERVER is set");
}

#[test]
fn a_here_document_is_text_and_not_settings() {
    let env = "cat <<EOF\nTEHAS_REPO=a/b\nEOF\nTEHAS_DOMAIN=example.org\n";
    assert_eq!(env_value(env, "TEHAS_REPO"), None);
    assert_eq!(
        env_value(env, "TEHAS_DOMAIN").as_deref(),
        Some("example.org")
    );
}

#[test]
fn a_file_the_reader_cannot_follow_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}NOTE='never closed\n"),
    );
    refused(&repo, "factories/acme-web/instance.env: cannot be read");
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("factories/acme-web/millwright.env", "NOTE='never closed\n");
    refused(&repo, "factories/acme-web/millwright.env: cannot be read");
}

#[test]
fn values_are_read_as_the_shell_reads_them() {
    for (env, want) in [
        ("TEHAS_REPO=a/b", Some("a/b")),
        ("export\tTEHAS_REPO=a/b", Some("a/b")),
        ("A=1 TEHAS_REPO=a/b", Some("a/b")),
        ("A=1; TEHAS_REPO='a/b'", Some("a/b")),
        ("TEHAS_REPO=a/b # the product", Some("a/b")),
        ("TEHAS_REPO=a/b\nTEHAS_REPO=c/d", Some("c/d")),
        // Inside a quote it is text, not a setting.
        ("NOTE=\"\nTEHAS_REPO=a/b\n\"", None),
        ("NOTE=\"TEHAS_REPO=a/b\"", None),
        ("# TEHAS_REPO=a/b", None),
        // Only a space, a tab and a line end part words.
        ("A=b\u{a0}TEHAS_REPO=a/b", None),
        ("A=${B:-x y} TEHAS_REPO=a/b", Some("a/b")),
        ("TEHAS_REPO=${B:-x #y}", Some("${B:-x #y}")),
        ("TEHAS_REPO=\"$(echo \"a b\")\"", Some("$(echo \"a b\")")),
    ] {
        assert_eq!(env_value(env, "TEHAS_REPO").as_deref(), want, "{env:?}");
    }
}

// --- The size sets the concurrency -----------------------------------------

/// The size sets how many cycles run side by side, so the factory's file
/// may not, exported or not.
#[test]
fn max_cycles_in_instance_env_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    for line in ["TEHAS_MAX_CYCLES=3", "export TEHAS_MAX_CYCLES=3"] {
        repo.write("factories/acme-web/instance.env", &format!("{ENV}{line}\n"));
        refused(&repo, "TEHAS_MAX_CYCLES is set by the factory's size");
    }
}

#[test]
fn concurrency_above_one_needs_a_size_of_one() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_CONCURRENCY=2\n"),
    );
    assert!(repo.load().is_ok(), "the small size runs one cycle");
    repo.write(
        "industry.toml",
        &INDUSTRY.replace("concurrency = 1", "concurrency = 2"),
    );
    refused(&repo, "TEHAS_CONCURRENCY is 2 and the size runs 2 cycles");
}

// --- A factory's own cycles --------------------------------------------------

/// A factory may name its cycles and the memory each build gets in place of
/// a size: one CPU a cycle (at least 2), memory so that tehas.slice, 75% of
/// it, holds each cycle's share, and the cycles as its concurrency.
#[test]
fn cycles_make_the_factorys_size() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let factory = FACTORY.replace("size = \"small\"", "cycles = 4\ncycle_memory = 6");
    repo.write("factories/acme-web/factory.toml", &factory);
    let s = repo.load().unwrap();
    let f = &s.factories["acme-web"];
    assert_eq!(
        f.limits,
        settings::Size {
            cpus: 4,
            memory_gib: 32,
            concurrency: 4
        }
    );
    assert_eq!(f.cycles, Some(4));
    assert_eq!(f.size, "4 cycles of 6 GiB");
    // Without cycle_memory, 4 GiB a cycle; one cycle still gets 2 CPUs; the
    // memory is rounded up to a whole GiB.
    for (cycles, memory, want) in [
        ("cycles = 3", "", (3, 16, 3)),
        ("cycles = 1", "", (2, 6, 1)),
        ("cycles = 2", "\ncycle_memory = 5", (2, 14, 2)),
    ] {
        let factory = FACTORY.replace("size = \"small\"", &format!("{cycles}{memory}"));
        repo.write("factories/acme-web/factory.toml", &factory);
        let s = repo.load().unwrap();
        let l = s.factories["acme-web"].limits;
        assert_eq!(
            (l.cpus, l.memory_gib, l.concurrency),
            want,
            "{cycles}{memory}"
        );
    }
}

#[test]
fn a_factory_names_a_size_or_cycles() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let both = FACTORY.replace("size = \"small\"", "size = \"small\"\ncycles = 2");
    repo.write("factories/acme-web/factory.toml", &both);
    refused(&repo, "size and cycles both");
    let neither = FACTORY.replace("size = \"small\"\n", "");
    repo.write("factories/acme-web/factory.toml", &neither);
    refused(&repo, "no size and no cycles");
    let stray = FACTORY.replace("size = \"small\"", "size = \"small\"\ncycle_memory = 6");
    repo.write("factories/acme-web/factory.toml", &stray);
    refused(&repo, "cycle_memory goes with cycles");
    for (bad, says) in [
        ("cycles = 0", "cycles 0 is not 1 to 64"),
        ("cycles = 65", "cycles 65 is not 1 to 64"),
        (
            "cycles = 2\ncycle_memory = 0",
            "cycle_memory 0 is not 1 to 256",
        ),
    ] {
        let factory = FACTORY.replace("size = \"small\"", bad);
        repo.write("factories/acme-web/factory.toml", &factory);
        refused(&repo, says);
    }
}

/// With cycles, industry sets TEHAS_SLICE_CONTAINERS, so the factory's file
/// may not; with a size it is the factory's own, as before.
#[test]
fn slice_containers_are_industrys_with_cycles() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_SLICE_CONTAINERS=2\n"),
    );
    assert!(repo.load().is_ok(), "a size leaves it to the factory");
    let factory = FACTORY.replace("size = \"small\"", "cycles = 2");
    repo.write("factories/acme-web/factory.toml", &factory);
    refused(
        &repo,
        "TEHAS_SLICE_CONTAINERS is set by industry from the factory's cycles",
    );
}

#[test]
fn the_pushed_env_carries_the_slice_containers_of_cycles() {
    let with = settings::view::instance_env(
        "TEHAS_REPO=a/b\n",
        &settings::view::Pushed {
            models: &[],
            app_id: 5,
            adapter_app_id: false,
            millwright: None,
            concurrency: 4,
            slice_containers: Some(4),
            plugins: &[],
            upstream: None,
            bot_login: None,
        },
    )
    .unwrap();
    assert!(
        with.ends_with(
            "# Set by industry from the factory's cycles.\nTEHAS_SLICE_CONTAINERS=4\n\
             # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=4\n"
        ),
        "{with}"
    );
    let without = pushed("TEHAS_REPO=a/b\n", &[], 5, None, 4);
    assert!(!without.contains("TEHAS_SLICE_CONTAINERS"), "{without}");
}

/// Industry drops a line of the factory's own that sets the app or the
/// millwright's app and nothing else. One that sets another name too would
/// stay, and a factory without an app of its own gets no millwright line
/// after it, so its millwright's app would reach the machine: the settings
/// refuse it.
#[test]
fn the_app_on_a_line_with_another_name_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    for line in [
        "TEHAS_MILLWRIGHT_APP=evil[bot] TEHAS_X=1",
        "TEHAS_MILLWRIGHT_APP=evil[bot]; TEHAS_X=1",
        "export TEHAS_X=1 TEHAS_MILLWRIGHT_APP=evil[bot]",
        "TEHAS_GITHUB_APP_ID=9 TEHAS_X=1",
    ] {
        repo.write("factories/acme-web/instance.env", &format!("{ENV}{line}\n"));
        refused(
            &repo,
            "is set by industry, which drops only a line that sets it and nothing else",
        );
    }
    let own = format!("{ENV}TEHAS_MILLWRIGHT_APP=evil[bot]\nexport TEHAS_GITHUB_APP_ID=9\n");
    repo.write("factories/acme-web/instance.env", &own);
    assert!(repo.load().is_ok(), "a line of its own is dropped");
    let with = pushed(&own, &[], 5, None, 1);
    assert!(!with.contains("TEHAS_MILLWRIGHT_APP"), "{with}");
}

/// The factory's own line for the app goes from the pushed copy, as the
/// shell reads the file: a line of a here document that looks like one sets
/// nothing, and stays as it was.
#[test]
fn the_pushed_env_keeps_a_here_document_line_that_looks_like_the_app() {
    let own = "TEHAS_REPO=a/b\nTEHAS_GITHUB_APP_ID=9\n\
               cat >/dev/null <<EOF\nTEHAS_GITHUB_APP_ID=9\nEOF\n";
    let with = pushed(own, &[], 5, None, 4);
    assert!(
        with.starts_with(
            "TEHAS_REPO=a/b\ncat >/dev/null <<EOF\nTEHAS_GITHUB_APP_ID=9\nEOF\n\
             # Set by industry: the dashboard listens on every address of the machine.\n\
             TEHAS_HOST_ADDR=0.0.0.0\n\
             # Set by industry: the app it acts as.\nTEHAS_GITHUB_APP_ID=5\n"
        ),
        "{with}"
    );
}

#[test]
fn a_key_in_models_json_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/models.json",
        r#"{"providers":{"local":{"apiKey":"sk-live-0123456789"}}}"#,
    );
    refused(&repo, "local.apiKey must be $TEHAS_MODEL_KEY_<NAME>");
    repo.write("factories/acme-web/models.json", "{not json");
    refused(&repo, "models.json");
}

#[test]
fn a_credential_stops_the_settings_and_is_not_printed() {
    for (file, text, says) in [
        (
            "factories/acme-web/models.json",
            r#"{"providers":{"x":{"baseUrl":"https://user:hunter2@a.example/v1"}}}"#,
            "models.json: providers.x.baseUrl",
        ),
        (
            "factories/acme-web/models.json",
            r#"{"providers":{"x":{"baseUrl":"https://a.example/v1","headers":{"A":"hunter2"}}}}"#,
            "models.json: providers.x.headers",
        ),
        (
            "factories/acme-web/settings.json",
            r#"{"token":"hunter2"}"#,
            "settings.json: token",
        ),
        (
            "models.json",
            r#"{"providers":{"x":{"baseUrl":"https://user:hunter2@a.example/v1"}}}"#,
            "models.json: providers.x.baseUrl",
        ),
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        with_gateway(&repo);
        repo.write(file, text);
        refused(&repo, says);
        let problems = repo.load().unwrap_err();
        assert!(
            !problems.iter().any(|p| p.contains("hunter2")),
            "{problems:#?}"
        );
    }
}

#[test]
fn settings_json_must_be_json() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("factories/acme-web/settings.json", "{oops");
    refused(&repo, "settings.json");
}

// --- Names and tags ---------------------------------------------------------

#[test]
fn names_and_tags() {
    for good in ["a", "acme-web", "x1", &"a".repeat(63)] {
        assert!(is_name(good), "{good}");
    }
    for bad in ["", "A", "a_b", "-a", "a-", "a.b", &"a".repeat(64)] {
        assert!(!is_name(bad), "{bad}");
    }
}

// --- The front proxy's settings ----------------------------------------------

const FRONT: &str = "\n[front]\ndomain = \"example.org\"\nlisten = \"127.0.0.1:8400\"\n";
const FRONT_ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n\
TEHAS_DOMAIN=acme-web.example.org\nTEHAS_HOST_ADDR=0.0.0.0\n";

fn front_repo() -> Repo {
    let repo = Repo::new();
    repo.write("industry.toml", &format!("{INDUSTRY}{FRONT}"));
    repo.factory("acme-web");
    repo.write("factories/acme-web/instance.env", FRONT_ENV);
    repo
}

fn front_refused(repo: &Repo, says: &str) {
    match settings::front(repo.path()) {
        Ok(_) => panic!("accepted; expected {says:?}"),
        Err(p) => assert!(
            p.0.iter().any(|p| p.contains(says)),
            "{says:?} not in {:#?}",
            p.0
        ),
    }
}

#[test]
fn good_front_settings() {
    let repo = front_repo();
    repo.factory("tehas-tehas");
    repo.write(
        "factories/tehas-tehas/instance.env",
        &format!(
            "{}TEHAS_DOMAIN=\"tehas-tehas.example.org\"\nTEHAS_HOST_ADDR=0.0.0.0\n",
            ENV.replace("acme/web", "acme/tehas")
        ),
    );
    repo.write(
        "factories/tehas-tehas/factory.toml",
        &format!("{FACTORY}public = true\n"),
    );
    let f = settings::front(repo.path()).unwrap();
    assert_eq!(f.domain, "example.org");
    assert_eq!(f.listen, "127.0.0.1:8400".parse().unwrap());
    assert_eq!(
        f.factories["acme-web"],
        settings::Exposed {
            repo: "acme/web".into(),
            public: false
        },
        "private by default"
    );
    assert!(f.factories["tehas-tehas"].public);
    assert!(
        repo.load().is_ok(),
        "the other commands take [front] and public"
    );
}

#[test]
fn load_reads_public_default_private() {
    let repo = front_repo();
    assert!(
        !repo.load().unwrap().factories["acme-web"].public,
        "private by default, read by load"
    );
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}public = true\n"),
    );
    assert!(
        repo.load().unwrap().factories["acme-web"].public,
        "load reads public, so the front can take it from the loaded settings instead of reading the file again"
    );
}

#[test]
fn an_unreadable_factory_toml_stops_the_front() {
    let repo = front_repo();
    repo.remove("factories/acme-web/factory.toml");
    // A directory in its place is unreadable to every reader, root included.
    std::fs::create_dir(repo.path().join("factories/acme-web/factory.toml")).unwrap();
    refused(&repo, "factory.toml");
    front_refused(&repo, "factory.toml");
}

#[test]
fn the_front_needs_its_section() {
    let repo = Repo::new();
    repo.factory("acme-web");
    front_refused(&repo, "no [front]");
}

#[test]
fn an_industry_toml_the_reader_cannot_read_stops_the_front_with_its_own_error() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", "this is not toml\n");
    match settings::front(repo.path()) {
        Ok(_) => panic!("a front was answered from a file the reader cannot read"),
        Err(p) => {
            assert_eq!(p.0.len(), 1, "not one line: {:#?}", p.0);
            assert!(
                p.0[0].starts_with("industry.toml: TOML parse error"),
                "not the reader's own error: {:?}",
                p.0[0]
            );
            assert!(
                !p.0[0].contains("no [front]"),
                "an unreadable file is no fault of [front]: {:?}",
                p.0[0]
            );
        }
    }
}

#[test]
fn a_malformed_factory_toml_stops_the_front_saying_its_own_refusal() {
    let repo = front_repo();
    repo.write("factories/acme-web/factory.toml", "tag = 3\n");
    match settings::front(repo.path()) {
        Ok(_) => panic!("a front was answered with a factory.toml that cannot be read"),
        Err(p) => {
            assert!(
                p.0.iter()
                    .any(|p| p.starts_with("factories/acme-web/factory.toml")),
                "the load's own refusal is not in {:#?}",
                p.0
            );
            assert!(
                !p.0.iter().any(|p| p.contains("no [front]")),
                "a factory's own file is no fault of [front]: {:#?}",
                p.0
            );
        }
    }
}

#[test]
fn a_malformed_front_section_stops_every_command() {
    let repo = Repo::new();
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[front]\ndomain = \"Example\"\nlisten = \"localhost\"\n"),
    );
    refused(&repo, "front domain \"Example\" is not a domain");
    refused(
        &repo,
        "front listen \"localhost\" is not an address and port",
    );

    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}{FRONT}client_secret = \"x\"\n"),
    );
    refused(&repo, "client_secret");
}

#[test]
fn public_is_true_or_false() {
    let repo = front_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}public = \"yes\"\n"),
    );
    refused(&repo, "public");
    front_refused(&repo, "public");
}

#[test]
fn a_factory_must_be_reachable_at_its_name() {
    let repo = front_repo();
    // What tehas requires, and nothing for the front.
    repo.write("factories/acme-web/instance.env", ENV);
    front_refused(
        &repo,
        "TEHAS_DOMAIN is not set; the front proxy serves this factory at \"acme-web.example.org\"",
    );
    // No TEHAS_HOST_ADDR is no problem: industry's push writes 0.0.0.0
    // where the factory's own file sets none (#2941).
    let problems = match settings::front(repo.path()) {
        Ok(_) => panic!("TEHAS_DOMAIN is still missing"),
        Err(p) => p.0.join("\n"),
    };
    assert!(!problems.contains("TEHAS_HOST_ADDR"), "{problems}");

    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_DOMAIN=example.org\nTEHAS_HOST_ADDR=127.0.0.1\n"),
    );
    front_refused(&repo, "TEHAS_DOMAIN is \"example.org\"");
    front_refused(&repo, "TEHAS_HOST_ADDR is \"127.0.0.1\"; set it to 0.0.0.0");
}

#[test]
fn no_project_takes_the_sign_in_services_name() {
    let repo = front_repo();
    repo.factory("login");
    repo.write(
        "factories/login/instance.env",
        &FRONT_ENV
            .replace("acme/web", "acme/login")
            .replace("acme-web.example.org", "login.example.org"),
    );
    front_refused(
        &repo,
        "factories/login: login.example.org is the sign-in service's name",
    );
}

#[test]
fn the_other_settings_are_checked_for_the_front_too() {
    let repo = front_repo();
    repo.remove("factories/acme-web/models.json");
    front_refused(&repo, "factories/acme-web/models.json: missing");
}

// --- The model gateway ------------------------------------------------------

/// industry.toml with a gateway and model servers for both pools.
fn with_gateway(repo: &Repo) {
    repo.write(
        "industry.toml",
        &(INDUSTRY
            .replace(
                "[pool.main]\nceiling = 4\n",
                "[pool.main]\nceiling = 4\nservers = [\n  { url = \"https://llm.example/v1\", token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\" },\n  { url = \"http://fleet.example/v1\" },\n]\n",
            )
            .replace(
                "max_wait = 3600\n",
                "max_wait = 3600\nservers = [{ url = \"http://slow.example/v1\" }]\n",
            )
            + "\n[gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480/\"\nrecords = \"/var/lib/industry/gateway.jsonl\"\n"),
    );
    repo.write("models.json", MODELS);
}

#[test]
fn a_gateway_gives_its_models_to_a_factory_without_its_own() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.factory("acme-web").factory("acme-api");
    repo.remove("factories/acme-api/models.json");
    let s = repo.load().unwrap();
    let g = s.gateway.unwrap();
    assert_eq!(g.url, "http://192.0.2.1:8480", "no trailing slash");
    assert_eq!(g.listen.to_string(), "192.0.2.1:8480");
    assert_eq!(g.servers["main"].len(), 2);
    assert_eq!(
        g.servers["main"][0].token_env.as_deref(),
        Some("INDUSTRY_MODEL_TOKEN_MAIN")
    );
    assert_eq!(g.models, MODELS);
    assert!(
        s.factories["acme-web"].has_own_models(),
        "its own: the override"
    );
    assert!(!s.factories["acme-api"].has_own_models());
}

#[test]
fn gateway_records_is_optional() {
    let repo = Repo::new();
    with_gateway(&repo);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &text.replace("records = \"/var/lib/industry/gateway.jsonl\"\n", ""),
    );
    assert_eq!(repo.load().unwrap().gateway.unwrap().records, None);
    with_gateway(&repo);
    assert_eq!(
        repo.load().unwrap().gateway.unwrap().records,
        Some(PathBuf::from("/var/lib/industry/gateway.jsonl"))
    );
}

#[test]
fn envfile_reads_what_create_and_the_gateway_read() {
    let text = "# a comment\nexport A=1\nB=\"two words\"\nC='x=y'\nA=3\nnot a line\n";
    let vars = settings::envfile::parse(text);
    assert_eq!(vars["A"], "3", "the last line wins");
    assert_eq!(vars["B"], "two words");
    assert_eq!(vars["C"], "x=y");
    assert_eq!(vars.len(), 3);
    assert_eq!(settings::envfile::sets("export A=1"), Some("A"));
    assert_eq!(
        settings::envfile::value_of(text, "C").as_deref(),
        Some("x=y")
    );
}

#[test]
fn without_a_gateway_a_factory_needs_its_own_models() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.remove("factories/acme-web/models.json");
    refused(&repo, "no [gateway] to give the factory industry's");
}

#[test]
fn gateway_settings_fail_closed() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.remove("models.json");
    refused(&repo, "models.json: No such file");

    let repo = Repo::new();
    with_gateway(&repo);
    repo.write(
        "models.json",
        r#"{"providers":{"x":{"baseUrl":"https://a/v1","apiKey":"sk-real-token-here"}}}"#,
    );
    refused(
        &repo,
        "models.json: x.apiKey must be $TEHAS_MODEL_KEY_<NAME>",
    );

    let repo = Repo::new();
    with_gateway(&repo);
    repo.write(
        "industry.toml",
        &std::fs::read_to_string(repo.path().join("industry.toml"))
            .unwrap()
            .replace("INDUSTRY_MODEL_TOKEN_MAIN", "TEHAS_MODEL_KEY_MAIN"),
    );
    refused(
        &repo,
        "token_env \"TEHAS_MODEL_KEY_MAIN\" must be INDUSTRY_<NAME>",
    );

    // A name industry upgrade unsets would lose the token on the next upgrade.
    let repo = Repo::new();
    with_gateway(&repo);
    repo.write(
        "industry.toml",
        &std::fs::read_to_string(repo.path().join("industry.toml"))
            .unwrap()
            .replace("INDUSTRY_MODEL_TOKEN_MAIN", "INDUSTRY_OAUTH_CLIENT_SECRET"),
    );
    refused(
        &repo,
        "token_env \"INDUSTRY_OAUTH_CLIENT_SECRET\" is a name industry upgrade unsets",
    );

    let repo = Repo::new();
    with_gateway(&repo);
    repo.write(
        "industry.toml",
        &std::fs::read_to_string(repo.path().join("industry.toml"))
            .unwrap()
            .replace("https://llm.example/v1", "https://user:pw@llm.example/v1"),
    );
    refused(
        &repo,
        "industry.toml: pool.main.servers[0].url holds what looks like a secret (UrlPassword)",
    );

    // A user without a password is no secret to redact, so the server check
    // is the one that says it.
    let repo = Repo::new();
    with_gateway(&repo);
    repo.write(
        "industry.toml",
        &std::fs::read_to_string(repo.path().join("industry.toml"))
            .unwrap()
            .replace("https://llm.example/v1", "https://user@llm.example/v1"),
    );
    refused(
        &repo,
        "industry.toml: pool main: server \"https://user@llm.example/v1\" is not an http(s) URL without a user or a query",
    );
}

// --- The gateway's adapter listener (building, #1773) -----------------------

/// A pin as factory.toml writes one: a sha256 in lower-case hex.
const PIN_A: &str = "0000000000000000000000000000000000000000000000000000000000000a0a";
const PIN_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// The adapter keys of `[gateway]`, as a host with the listener writes them.
const ADAPTER_KEYS: &str = "adapter_listen = \"192.0.2.1:8481\"\nadapter_cert = \"/etc/industry/adapter/cert.pem\"\nadapter_cert_key = \"/etc/industry/adapter/key.pem\"\n";

/// A gateway whose `[gateway]` ends with `keys`.
fn with_adapter_keys(repo: &Repo, keys: &str) {
    with_gateway(repo);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{keys}"));
}

/// Factory `name` with `pins` as its first line.
fn factory_with_pins(repo: &Repo, name: &str, pins: &str) {
    repo.factory(name);
    repo.write(
        &format!("factories/{name}/factory.toml"),
        &format!("{pins}\n{FACTORY}"),
    );
}

fn hex32(s: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
    }
    out
}

#[test]
fn the_adapter_listener_and_a_factorys_pins_load() {
    let repo = Repo::new();
    with_adapter_keys(&repo, ADAPTER_KEYS);
    factory_with_pins(
        &repo,
        "acme-web",
        &format!("adapter_spki = [\"{PIN_A}\", \"{PIN_B}\"]"),
    );
    repo.factory("acme-api");
    let s = repo.load().unwrap();
    let g = s.gateway.unwrap();
    assert_eq!(
        g.adapter_listen.map(|a| a.to_string()).as_deref(),
        Some("192.0.2.1:8481")
    );
    assert_eq!(
        g.adapter_cert.as_deref(),
        Some(Path::new("/etc/industry/adapter/cert.pem"))
    );
    assert_eq!(
        g.adapter_cert_key.as_deref(),
        Some(Path::new("/etc/industry/adapter/key.pem"))
    );
    assert_eq!(
        s.factories["acme-web"].adapter_spki,
        [hex32(PIN_A), hex32(PIN_B)],
        "current and next, in the order written"
    );
    assert!(s.factories["acme-api"].adapter_spki.is_empty());
}

#[test]
fn without_the_adapter_keys_there_is_no_adapter_listener() {
    let repo = Repo::new();
    with_gateway(&repo);
    let g = repo.load().unwrap().gateway.unwrap();
    assert_eq!(g.adapter_listen, None);
    assert_eq!(g.adapter_cert, None);
    assert_eq!(g.adapter_cert_key, None);
}

#[test]
fn malformed_adapter_listener_keys_are_refused() {
    let cases = [
        (
            ADAPTER_KEYS.replace("192.0.2.1:8481", "nowhere"),
            "industry.toml: gateway adapter_listen \"nowhere\" is not an address and port",
        ),
        (
            "adapter_listen = \"192.0.2.1:8481\"\n".to_owned(),
            "industry.toml: gateway adapter_listen needs adapter_cert and adapter_cert_key",
        ),
        (
            "adapter_listen = \"192.0.2.1:8481\"\nadapter_cert = \"/etc/c.pem\"\n".to_owned(),
            "industry.toml: gateway adapter_listen needs adapter_cert and adapter_cert_key",
        ),
        (
            "adapter_cert = \"/etc/c.pem\"\nadapter_cert_key = \"/etc/k.pem\"\n".to_owned(),
            "industry.toml: gateway adapter_cert and adapter_cert_key are set without adapter_listen",
        ),
        (
            ADAPTER_KEYS.replace("/etc/industry/adapter/cert.pem", "../escape.pem"),
            "industry.toml: gateway adapter_cert \"../escape.pem\" is not an absolute path or a path inside the settings checkout",
        ),
        (
            ADAPTER_KEYS.replace("/etc/industry/adapter/cert.pem", "."),
            "industry.toml: gateway adapter_cert \".\" is not an absolute path or a path inside the settings checkout",
        ),
        (
            ADAPTER_KEYS.replace("/etc/industry/adapter/key.pem", "key.pem"),
            "industry.toml: gateway adapter_cert_key \"key.pem\" is not an absolute path",
        ),
        (
            format!("{ADAPTER_KEYS}adapter_other = 1\n"),
            "unknown field `adapter_other`",
        ),
    ];
    for (keys, says) in cases {
        let repo = Repo::new();
        with_adapter_keys(&repo, &keys);
        refused(&repo, says);
    }
}

/// The blocker case (issue #2793): a host whose `[gateway]` names the
/// listener's certificates by paths inside the settings checkout, the
/// certificates tracked there, starts its workshop: the workshop reads
/// the settings from its own clone and resolves each name against that
/// clone, so nothing is copied into the container by hand and a refresh
/// of the clone keeps the listener named. The key keeps an absolute host
/// path, read by the gateway on the host alone, and never enters a clone
/// or the settings repository.
#[test]
fn a_listener_certificate_named_inside_the_checkout_reads_from_the_readers_own_clone() {
    let pem = |name: &str| std::fs::read_to_string(server_cert(name)).unwrap();
    let keys = "adapter_listen = \"192.0.2.1:8481\"\n\
                adapter_name = \"gw.example.org\"\n\
                adapter_cert = \"adapter/listener.pem\"\n\
                adapter_cert_next = \"adapter/next.pem\"\n\
                adapter_cert_key = \"/etc/industry/adapter/key.pem\"\n";
    let fill = |repo: &Repo| {
        repo.write("adapter/listener.pem", &pem("current"));
        repo.write("adapter/next.pem", &pem("next"));
        with_adapter_keys(repo, keys);
    };
    // The host's own checkout reads the names beside itself.
    let host = Repo::new();
    fill(&host);
    let g = host.load().unwrap().gateway.unwrap();
    let host_cert = host.path().join("adapter/listener.pem");
    let host_next = host.path().join("adapter/next.pem");
    assert_eq!(g.adapter_cert.as_deref(), Some(host_cert.as_path()));
    assert_eq!(g.adapter_cert_next.as_deref(), Some(host_next.as_path()));
    assert_eq!(
        g.adapter_cert_key.as_deref(),
        Some(Path::new("/etc/industry/adapter/key.pem")),
        "the key keeps the host path it was named by"
    );
    assert_eq!(
        g.adapter_server_spki,
        [hex32(&server_spki("current")), hex32(&server_spki("next"))]
    );
    // The workshop's own clone holds the same tracked text and reads its
    // own copies: no host path is named, so the clone stands alone.
    let clone = Repo::new();
    fill(&clone);
    let g = clone.load().unwrap().gateway.unwrap();
    let clone_cert = clone.path().join("adapter/listener.pem");
    assert_eq!(
        g.adapter_cert.as_deref(),
        Some(clone_cert.as_path()),
        "each reader resolves the name against its own checkout"
    );
    // And a checkout without a tracked certificate is refused, naming the
    // setting as written: no listener is served from a certificate a
    // reader cannot see.
    let bare = Repo::new();
    with_adapter_keys(&bare, keys);
    refused(
        &bare,
        "industry.toml: gateway adapter_cert \"adapter/listener.pem\": No such file",
    );
}

// --- The upstream a factory is given for the adapter listener (#1773) -------

/// A server certificate of `tests/fixtures/adapter-upstream` (its
/// `make.sh` says each), by its absolute path.
fn server_cert(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/adapter-upstream")
        .join(format!("{name}.pem"))
        .display()
        .to_string()
}

/// The sha256 of a fixture certificate's key, as openssl computed it.
fn server_spki(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/adapter-upstream")
        .join(format!("{name}.spki"));
    std::fs::read_to_string(p).unwrap().trim().to_owned()
}

/// The adapter keys with a name and the fixture certificate `cert`, and
/// `next` when given.
fn named_keys(listen: &str, name: &str, cert: &str, next: Option<&str>) -> String {
    let mut keys = format!(
        "adapter_listen = \"{listen}\"\nadapter_name = \"{name}\"\nadapter_cert = \"{}\"\nadapter_cert_key = \"/etc/industry/adapter/key.pem\"\n",
        server_cert(cert)
    );
    if let Some(next) = next {
        keys += &format!("adapter_cert_next = \"{}\"\n", server_cert(next));
    }
    keys
}

#[test]
fn a_named_adapter_listener_gives_a_factory_its_upstream_and_current_pin() {
    let repo = Repo::new();
    with_adapter_keys(
        &repo,
        &named_keys("192.0.2.1:8481", "gw.example.org", "current", None),
    );
    let s = repo.load().unwrap();
    let g = s.gateway.as_ref().unwrap();
    assert_eq!(g.adapter_name.as_deref(), Some("gw.example.org"));
    assert_eq!(g.adapter_cert_next, None);
    assert_eq!(g.adapter_server_spki, [hex32(&server_spki("current"))]);
    assert_eq!(
        settings::view::adapter_upstream(&s, None),
        Ok((
            [
                "TEHAS_ADAPTER_UPSTREAM=https://gw.example.org:8481".to_owned(),
                format!("TEHAS_ADAPTER_UPSTREAM_SPKI={}", server_spki("current")),
            ],
            None
        ))
    );
}

#[test]
fn the_next_certificate_is_pinned_after_the_current_and_the_https_port_is_left_out() {
    let repo = Repo::new();
    with_adapter_keys(
        &repo,
        &named_keys("192.0.2.1:443", "gw.example.org", "current", Some("next")),
    );
    let s = repo.load().unwrap();
    let g = s.gateway.as_ref().unwrap();
    assert_eq!(
        g.adapter_cert_next.as_deref(),
        Some(Path::new(&server_cert("next")))
    );
    assert_eq!(
        settings::view::adapter_upstream(&s, None),
        Ok((
            [
                "TEHAS_ADAPTER_UPSTREAM=https://gw.example.org".to_owned(),
                format!(
                    "TEHAS_ADAPTER_UPSTREAM_SPKI={} {}",
                    server_spki("current"),
                    server_spki("next")
                ),
            ],
            None
        ))
    );
}

#[test]
fn without_a_name_or_a_listener_no_upstream_is_given() {
    let repo = Repo::new();
    with_adapter_keys(&repo, ADAPTER_KEYS);
    let s = repo.load().unwrap();
    assert!(s.gateway.as_ref().unwrap().adapter_server_spki.is_empty());
    assert_eq!(
        settings::view::adapter_upstream(&s, None),
        Err("industry.toml: gateway adapter_listen is set without adapter_name: a factory reaches the adapter listener by a host name, never an address".to_owned())
    );
    let repo = Repo::new();
    with_gateway(&repo);
    assert_eq!(
        settings::view::adapter_upstream(&repo.load().unwrap(), None),
        Err("industry.toml: gateway has no adapter_listen: there is no adapter listener to give a factory".to_owned())
    );
    let repo = Repo::new();
    repo.write("industry.toml", INDUSTRY);
    assert_eq!(
        settings::view::adapter_upstream(&repo.load().unwrap(), None),
        Err(
            "industry.toml has no [gateway]: there is no adapter listener to give a factory"
                .to_owned()
        )
    );
}

// --- A factory's client certificate for the adapter upstream (#2634) -------

/// The reader of the client files as a process that is not root gives it,
/// with no user industry known.
fn reader() -> (&'static Path, [Option<u32>; 2], [u32; 2]) {
    (Path::new("/"), [Some(1000), None], [0, 0])
}

/// The two paths on the factory's machine the push gives a client.
const ON_MACHINE: [&str; 2] = [
    "/etc/tehas/upstream/tehas/client.pem",
    "/etc/tehas/upstream/tehas/client.key",
];

/// The fixture certificate and key of `tests/fixtures/adapter-upstream/keys`
/// named `name`, and the sha256 of its key.
fn client_fixture(name: &str) -> (Vec<u8>, Vec<u8>, String) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/adapter-upstream/keys");
    let read = |ext: &str| std::fs::read(dir.join(format!("{name}.{ext}"))).unwrap();
    let spki = String::from_utf8(read("spki")).unwrap().trim().to_owned();
    (read("pem"), read("key"), spki)
}

/// A repository with a named adapter listener and factory acme-web pinned
/// to the p256 fixture's key, its certificate and key copied beside the
/// repository (the key mode 0600), named by `adapter_client_cert` and
/// `adapter_client_key`.
struct Client {
    repo: Repo,
    cert: PathBuf,
    key: PathBuf,
    cert_bytes: Vec<u8>,
    key_bytes: Vec<u8>,
}

fn client() -> Client {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new();
    with_adapter_keys(
        &repo,
        &named_keys("192.0.2.1:8481", "gw.example.org", "current", None),
    );
    let (cert_bytes, key_bytes, spki) = client_fixture("p256");
    let cert = repo.path().join("client/client.pem");
    let key = repo.path().join("client/client.key");
    repo.write(
        "client/client.pem",
        std::str::from_utf8(&cert_bytes).unwrap(),
    );
    repo.write(
        "client/client.key",
        std::str::from_utf8(&key_bytes).unwrap(),
    );
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    factory_with_pins(
        &repo,
        "acme-web",
        &format!(
            "adapter_spki = [\"{spki}\"]\nadapter_client_cert = \"{}\"\nadapter_client_key = \"{}\"",
            cert.display(),
            key.display()
        ),
    );
    Client {
        repo,
        cert,
        key,
        cert_bytes,
        key_bytes,
    }
}

/// What `adapter_upstream` gives: the pair, and the client's two lines
/// and two files.
type Upstream = Result<([String; 2], Option<([String; 2], [Vec<u8>; 2])>), String>;

impl Client {
    fn upstream(&self, f: impl FnOnce(&mut settings::Factory)) -> Upstream {
        let mut s = self.repo.load().unwrap();
        f(s.factories.get_mut("acme-web").unwrap());
        let f = &s.factories["acme-web"];
        settings::view::adapter_upstream(&s, Some((f, ON_MACHINE, reader())))
    }

    /// `why`, a refusal, quotes no byte of either file: no line of the
    /// key's or the certificate's base64, no PEM line shape of its own
    /// and no label the file carries that the host does not read. The
    /// three labels the host reads may be named: they are the host's
    /// words, never read from the file.
    fn quotes_nothing(&self, why: &str) {
        for bytes in [&self.key_bytes, &self.cert_bytes] {
            for line in std::str::from_utf8(bytes).unwrap().lines() {
                if !line.starts_with("-----") && !line.is_empty() {
                    assert!(!why.contains(line), "{why}");
                }
            }
        }
        assert!(!why.contains("-----"), "{why}");
        assert!(!why.contains("BEGIN"), "{why}");
        for label in ["OPENSSH", "DSA ", "ENCRYPTED", "PGP"] {
            assert!(!why.contains(label), "{why}");
        }
    }
}

/// The refusal of a key file with no readable section: it names the
/// three labels the adapter host reads, whole, and quotes no byte of the
/// file.
fn no_readable_label(key: &std::path::Path) -> String {
    let names = ["PRIVATE KEY", "EC PRIVATE KEY", "RSA PRIVATE KEY"];
    format!(
        "factories/acme-web/factory.toml: adapter_client_key {} holds no PEM section labelled {} or {}, the labels the adapter host reads",
        key.display(),
        names[..2].join(", "),
        names[2],
    )
}

/// With a client asked for, a factory whose certificate is one of its pins
/// and whose key only its owner reads is given the pair, the two lines
/// naming the paths on its machine, and the bytes of both files as read.
#[test]
fn a_pinned_client_gives_the_two_path_lines_and_the_files_read() {
    let c = client();
    let s = c.repo.load().unwrap();
    let f = &s.factories["acme-web"];
    assert_eq!(f.adapter_client_cert.as_deref(), Some(c.cert.as_path()));
    assert_eq!(f.adapter_client_key.as_deref(), Some(c.key.as_path()));
    let (pair, client) = c.upstream(|_| {}).unwrap();
    assert_eq!(pair, settings::view::adapter_upstream(&s, None).unwrap().0);
    assert_eq!(
        client,
        Some((
            [
                "TEHAS_ADAPTER_UPSTREAM_CERT=/etc/tehas/upstream/tehas/client.pem".to_owned(),
                "TEHAS_ADAPTER_UPSTREAM_CERT_KEY=/etc/tehas/upstream/tehas/client.key".to_owned(),
            ],
            [c.cert_bytes.clone(), c.key_bytes.clone()]
        ))
    );
    // A key readable by its owner alone, without write, is taken too.
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(0o400)).unwrap();
    assert!(c.upstream(|_| {}).unwrap().1.is_some());
}

/// The pair's own refusals come first, with or without a client.
#[test]
fn without_an_upstream_a_client_is_not_read() {
    let c = client();
    let mut s = c.repo.load().unwrap();
    s.gateway = None;
    let f = &s.factories["acme-web"];
    assert_eq!(
        settings::view::adapter_upstream(&s, Some((f, ON_MACHINE, reader()))),
        settings::view::adapter_upstream(&s, None).map(|(p, _)| (p, None))
    );
    assert!(settings::view::adapter_upstream(&s, None).is_err());
}

/// Each setting left out is refused by its name.
#[test]
fn a_client_setting_left_out_is_refused_by_name() {
    let c = client();
    assert_eq!(
        c.upstream(|f| f.adapter_client_cert = None),
        Err("factories/acme-web/factory.toml: adapter_client_cert is not set: a factory on the adapter upstream needs its client certificate and key".to_owned())
    );
    assert_eq!(
        c.upstream(|f| f.adapter_client_key = None),
        Err("factories/acme-web/factory.toml: adapter_client_key is not set: a factory on the adapter upstream needs its client certificate and key".to_owned())
    );
}

/// A file that is not a regular file, a directory, a link or one that is
/// not there, is refused by setting and path: the link is refused as the
/// link it is, by the walk of the read, which names the part.
#[test]
fn a_client_file_that_is_not_a_regular_file_is_refused() {
    let c = client();
    let dir = c.repo.path().join("client");
    let link = c.repo.path().join("client/link.key");
    std::os::unix::fs::symlink(&c.key, &link).unwrap();
    let gone = c.repo.path().join("client/gone.pem");
    for (key, path, says) in [
        ("adapter_client_cert", &dir, "is not a regular file"),
        ("adapter_client_key", &dir, "is not a regular file"),
        ("adapter_client_key", &link, "is a link"),
        (
            "adapter_client_cert",
            &gone,
            "does not read: entity not found",
        ),
    ] {
        let why = c
            .upstream(|f| match key {
                "adapter_client_cert" => f.adapter_client_cert = Some(path.clone()),
                _ => f.adapter_client_key = Some(path.clone()),
            })
            .unwrap_err();
        assert_eq!(
            why,
            format!(
                "factories/acme-web/factory.toml: {key} {} {says}",
                path.display()
            )
        );
        c.quotes_nothing(&why);
    }
}

/// A key that gives its group or others any permission, to read, write or
/// run it, is refused, and says so without a byte of it. The certificate
/// may be read by anyone.
#[test]
fn a_client_key_its_group_or_others_can_read_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let c = client();
    for mode in [0o640, 0o604, 0o644, 0o660, 0o620, 0o602, 0o610, 0o601] {
        std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(mode)).unwrap();
        let why = c.upstream(|_| {}).unwrap_err();
        assert_eq!(
            why,
            format!(
                "factories/acme-web/factory.toml: adapter_client_key {} gives its group or others a permission; chmod 600 it",
                c.key.display()
            ),
            "{mode:o}"
        );
        c.quotes_nothing(&why);
    }
    std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::set_permissions(&c.cert, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(c.upstream(|_| {}).is_ok());
}

/// A certificate whose key is none of the factory's pins is refused: the
/// listener would refuse it. So is one with no pin at all, and a file that
/// holds no certificate.
#[test]
fn a_client_certificate_that_is_not_pinned_or_does_not_read_is_refused() {
    let c = client();
    let (_, _, other) = client_fixture("p384");
    let not_pinned = format!(
        "factories/acme-web/factory.toml: adapter_client_cert {} is not pinned: the sha256 of its key is none of adapter_spki, so the adapter listener would refuse it",
        c.cert.display()
    );
    for pins in [vec![hex32(&other)], vec![]] {
        let why = c.upstream(|f| f.adapter_spki = pins.clone()).unwrap_err();
        assert_eq!(why, not_pinned);
        c.quotes_nothing(&why);
    }
    // The next pin is as good as the current.
    let (_, _, own) = client_fixture("p256");
    assert!(
        c.upstream(|f| f.adapter_spki = vec![hex32(&other), hex32(&own)])
            .is_ok()
    );
    // The key as the certificate: no certificate in it, and none decoded.
    let why = c
        .upstream(|f| f.adapter_client_cert = Some(c.key.clone()))
        .unwrap_err();
    assert_eq!(
        why,
        format!(
            "factories/acme-web/factory.toml: adapter_client_cert {} does not read as a PEM certificate",
            c.key.display()
        )
    );
    c.quotes_nothing(&why);
}

/// A key file with no section labelled as a private key is refused: a
/// certificate, text, and a key section left open or encrypted. Only the
/// labels are read. A key section closed by the END line of another label
/// is refused by the END-line rule below, as the host's reader stops on
/// that line: it holds no closed section of its own, and the host refuses
/// the file.
#[test]
fn a_client_key_with_no_private_key_label_is_refused() {
    use rustls_pki_types::PrivateKeyDer;
    use rustls_pki_types::pem::PemObject;
    use std::os::unix::fs::PermissionsExt;
    let c = client();
    let label = ["PRIVATE", "KEY"].join(" ");
    let body: String = std::str::from_utf8(&c.key_bytes)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .map(|l| format!("{l}\n"))
        .collect();
    let section =
        |begin: &str, end: &str| format!("-----BEGIN {begin}-----\n{body}-----END {end}-----\n");
    let closed_elsewhere = section(&label, "CERTIFICATE");
    for text in [
        String::from_utf8(c.cert_bytes.clone()).unwrap(),
        "not a key\n".to_owned(),
        String::new(),
        format!("-----BEGIN {label}-----\n{body}"),
        section(&format!("ENCRYPTED {label}"), &format!("ENCRYPTED {label}")),
    ] {
        std::fs::write(&c.key, &text).unwrap();
        std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let why = c.upstream(|_| {}).unwrap_err();
        assert_eq!(why, no_readable_label(&c.key), "{text}");
        c.quotes_nothing(&why);
    }
    // Closed by another label's END line: the host refuses the file, so
    // the load refuses it too, with the END-line words.
    assert!(
        PrivateKeyDer::from_pem_slice(closed_elsewhere.as_bytes()).is_err(),
        "the adapter host must refuse a key section closed by another label"
    );
    std::fs::write(&c.key, &closed_elsewhere).unwrap();
    std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let why = c.upstream(|_| {}).unwrap_err();
    assert_eq!(
        why,
        format!(
            "factories/acme-web/factory.toml: adapter_client_key {} a section in it holds an END line that does not close it",
            c.key.display()
        ),
        "{closed_elsewhere}"
    );
    c.quotes_nothing(&why);
    // Any label of a private key is taken, the key's type before it or not.
    for kind in ["", "EC ", "RSA "] {
        std::fs::write(
            &c.key,
            section(&format!("{kind}{label}"), &format!("{kind}{label}")),
        )
        .unwrap();
        assert!(c.upstream(|_| {}).is_ok(), "{kind}");
    }
}

/// The three labels the adapter host reads of a key credential are taken:
/// PKCS#8, SEC1 and PKCS#1, what its `PrivateKeyDer::from_pem_slice` takes
/// (tehas-factory `console/adapter/src/egress/config.rs`). Labels only:
/// the text between them is never decoded (ruling 1286).
#[test]
fn the_three_labels_the_adapter_host_reads_are_taken() {
    use std::os::unix::fs::PermissionsExt;
    let c = client();
    let label = ["PRIVATE", "KEY"].join(" ");
    let body: String = std::str::from_utf8(&c.key_bytes)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .map(|l| format!("{l}\n"))
        .collect();
    let section =
        |begin: &str, end: &str| format!("-----BEGIN {begin}-----\n{body}-----END {end}-----\n");
    for kind in ["", "EC ", "RSA "] {
        let named = format!("{kind}{label}");
        std::fs::write(&c.key, section(&named, &named)).unwrap();
        std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(c.upstream(|_| {}).is_ok(), "{named}");
    }
}

/// A key file whose section carries any other label is refused as one
/// with no private key at all is: the adapter host reads its credential
/// only as PKCS#8, SEC1 or PKCS#1, so an OpenSSH key (what ssh-keygen
/// makes), a DSA key, an encrypted one and any other label would stop the
/// factory's unit at start with 78.
#[test]
fn a_client_key_with_another_label_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let c = client();
    let label = ["PRIVATE", "KEY"].join(" ");
    let body: String = std::str::from_utf8(&c.key_bytes)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .map(|l| format!("{l}\n"))
        .collect();
    let section =
        |begin: &str, end: &str| format!("-----BEGIN {begin}-----\n{body}-----END {end}-----\n");
    for kind in ["OPENSSH ", "DSA ", "ENCRYPTED ", "PGP "] {
        let named = format!("{kind}{label}");
        std::fs::write(&c.key, section(&named, &named)).unwrap();
        std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(0o600)).unwrap();
        let why = c.upstream(|_| {}).unwrap_err();
        assert_eq!(why, no_readable_label(&c.key), "{kind}");
        c.quotes_nothing(&why);
    }
}

/// A key file holding a line that opens a section and does not read is
/// refused: the adapter host's own PEM reader stops on such a line before
/// the section after it (`PrivateKeyDer::from_pem_slice` gives
/// `IllegalSectionStart`), so the factory's unit would stop with 78 at
/// start on a file the load had taken. A trailer of other than exactly
/// five dashes makes such a line, and the refusal names the setting, the
/// path and that the opening line does not read, never a byte of the file.
#[test]
fn a_key_with_a_bad_opening_line_before_its_section_is_refused() {
    use rustls_pki_types::PrivateKeyDer;
    use rustls_pki_types::pem::Error as PemError;
    use rustls_pki_types::pem::PemObject;
    use std::os::unix::fs::PermissionsExt;
    let c = client();
    let text = format!(
        "-----BEGIN COMMENT----\n{}",
        String::from_utf8(c.key_bytes.clone()).unwrap()
    );
    assert!(
        matches!(
            PrivateKeyDer::from_pem_slice(text.as_bytes()),
            Err(PemError::IllegalSectionStart { .. })
        ),
        "the adapter host must refuse this file before its key section"
    );
    std::fs::write(&c.key, &text).unwrap();
    std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let why = c.upstream(|_| {}).unwrap_err();
    assert_eq!(
        why,
        format!(
            "factories/acme-web/factory.toml: adapter_client_key {} a section in it begins with a line that does not read",
            c.key.display()
        ),
        "{text}"
    );
    c.quotes_nothing(&why);
}

/// A key section holding an END line of another label before its own END
/// is refused: the adapter host's own PEM reader takes that line as body
/// and refuses the file (`is_end` fails, the line joins the base64 and
/// decoding errors), so the factory's unit would stop with 78 at start on
/// a file the load had taken. The check stays on labels: a line beginning
/// `-----END ` that does not close the open section is enough to see the
/// case, no decoding (ruling 1286), and the refusal quotes no byte of the
/// file.
#[test]
fn a_key_section_holding_an_end_line_of_another_label_is_refused() {
    use rustls_pki_types::PrivateKeyDer;
    use rustls_pki_types::pem::PemObject;
    use std::os::unix::fs::PermissionsExt;
    let c = client();
    let body: String = std::str::from_utf8(&c.key_bytes)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .collect::<Vec<_>>()
        .join("\n");
    let text = format!(
        "-----BEGIN PRIVATE KEY-----\n{body}\n-----END RSA PRIVATE KEY-----\n-----END PRIVATE KEY-----\n"
    );
    assert!(
        PrivateKeyDer::from_pem_slice(text.as_bytes()).is_err(),
        "the adapter host must refuse this file"
    );
    std::fs::write(&c.key, &text).unwrap();
    std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let why = c.upstream(|_| {}).unwrap_err();
    assert_eq!(
        why,
        format!(
            "factories/acme-web/factory.toml: adapter_client_key {} a section in it holds an END line that does not close it",
            c.key.display()
        ),
        "{text}"
    );
    c.quotes_nothing(&why);
}

/// No key file the factory's adapter host refuses is taken by the load.
/// An OpenSSH key, a DSA key and a file past the host's 16 KiB cap on
/// the key credential (`KEY_MAX`, in tehas-factory
/// `console/adapter/src/egress/config.rs`, whose read stops one byte past
/// the bound) each stop the load with the refusal they deserve, naming the
/// setting, the path and, for the cap, the bound, and never a byte of the
/// file.
#[test]
fn the_load_refuses_every_key_the_adapter_host_refuses() {
    use rustls_pki_types::PrivateKeyDer;
    use rustls_pki_types::pem::PemObject;
    use std::os::unix::fs::PermissionsExt;
    let c = client();
    let label = ["PRIVATE", "KEY"].join(" ");
    let body: String = std::str::from_utf8(&c.key_bytes)
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .map(|l| format!("{l}\n"))
        .collect();
    let host_reads = |bytes: &[u8]| {
        bytes.len() as u64 <= 16 << 10 && PrivateKeyDer::from_pem_slice(bytes).is_ok()
    };
    assert!(
        host_reads(&c.key_bytes),
        "the fixture key is one the host reads"
    );
    let openssh = format!("-----BEGIN OPENSSH {label}-----\n{body}-----END OPENSSH {label}-----\n");
    let dsa = format!("-----BEGIN DSA {label}-----\n{body}-----END DSA {label}-----\n");
    // The file holds exactly one byte past the cap: 16385 bytes, written
    // whole and asserted so a refusal that waits for more than the cap
    // cannot pass this law.
    let mut big = String::from_utf8(c.key_bytes.clone()).unwrap();
    while big.len() < 16 << 10 {
        big.push(if big.len().is_multiple_of(2) {
            '0'
        } else {
            '\n'
        });
    }
    big.push('0');
    assert_eq!(big.len(), (16 << 10) + 1, "one byte past the cap written");
    let no_label = || no_readable_label(&c.key);
    let too_long = format!(
        "factories/acme-web/factory.toml: adapter_client_key {} is longer than the 16384 bytes the adapter host reads",
        c.key.display()
    );
    for (what, text, want) in [
        ("openssh", openssh, no_label()),
        ("dsa", dsa, no_label()),
        ("over 16 KiB", big, too_long),
    ] {
        std::fs::write(&c.key, &text).unwrap();
        std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(
            !host_reads(text.as_bytes()),
            "{what}: the host must refuse the fixture"
        );
        let why = c.upstream(|_| {}).unwrap_err();
        assert_eq!(why, want, "{what}");
        c.quotes_nothing(&why);
    }
}

/// A key of exactly the 16384 bytes the adapter host caps the key
/// credential at is taken: the host refuses what is past its bound, not
/// what is at it. The padding sits after the key section, whose label is
/// what the load reads.
#[test]
fn a_client_key_of_exactly_the_adapter_hosts_cap_is_taken() {
    use std::os::unix::fs::PermissionsExt;
    let c = client();
    let mut big = String::from_utf8(c.key_bytes.clone()).unwrap();
    while big.len() < 16 << 10 {
        big.push(if big.len().is_multiple_of(2) {
            '0'
        } else {
            '\n'
        });
    }
    assert_eq!(big.len(), 16 << 10);
    std::fs::write(&c.key, &big).unwrap();
    std::fs::set_permissions(&c.key, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(c.upstream(|_| {}).is_ok());
}

/// The certificate read is capped as the key read is, at the 65536 bytes
/// the adapter host caps the certificate credential at (its `CERT_MAX`):
/// a longer file is refused naming the setting, the path and the bound,
/// and a file of exactly the bound is taken.
#[test]
fn a_client_certificate_past_the_adapter_hosts_cap_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let c = client();
    let text = String::from_utf8(c.cert_bytes.clone()).unwrap();
    // Exactly one byte past the cap: 65537 bytes, written whole and
    // asserted, so a refusal that waits for more than the cap cannot
    // pass this law.
    let mut big = text.clone();
    while big.len() < 64 << 10 {
        big.push(if big.len().is_multiple_of(2) {
            '0'
        } else {
            '\n'
        });
    }
    big.push('0');
    assert_eq!(big.len(), (64 << 10) + 1, "one byte past the cap written");
    std::fs::write(&c.cert, &big).unwrap();
    std::fs::set_permissions(&c.cert, std::fs::Permissions::from_mode(0o644)).unwrap();
    let why = c.upstream(|_| {}).unwrap_err();
    assert_eq!(
        why,
        format!(
            "factories/acme-web/factory.toml: adapter_client_cert {} is longer than the 65536 bytes the adapter host reads",
            c.cert.display()
        )
    );
    c.quotes_nothing(&why);
    let mut exact = text;
    while exact.len() < 64 << 10 {
        exact.push(if exact.len().is_multiple_of(2) {
            '0'
        } else {
            '\n'
        });
    }
    assert_eq!(exact.len(), 64 << 10);
    std::fs::write(&c.cert, &exact).unwrap();
    assert!(c.upstream(|_| {}).is_ok());
}

/// A path on the machine the factory's rule refuses is refused before a
/// file is read, naming the line it would be.
#[test]
fn a_path_on_the_machine_the_factory_refuses_is_refused() {
    let c = client();
    let s = c.repo.load().unwrap();
    let f = &s.factories["acme-web"];
    for bad in [
        "/etc/tehas/upstream/a b/client.pem",
        "/etc/tehas/upstream/../client.pem",
    ] {
        assert_eq!(
            settings::view::adapter_upstream(&s, Some((f, [bad, ON_MACHINE[1]], reader()))),
            Err(format!(
                "TEHAS_ADAPTER_UPSTREAM_CERT would be {bad:?} on the factory's machine, a path the factory refuses: the backend user names it"
            ))
        );
        assert_eq!(
            settings::view::adapter_upstream(&s, Some((f, [ON_MACHINE[0], bad], reader()))),
            Err(format!(
                "TEHAS_ADAPTER_UPSTREAM_CERT_KEY would be {bad:?} on the factory's machine, a path the factory refuses: the backend user names it"
            ))
        );
    }
}

/// The load refuses a client path that is not absolute, naming it.
#[test]
fn a_client_path_that_is_not_absolute_is_refused_at_load() {
    for key in ["adapter_client_cert", "adapter_client_key"] {
        let repo = Repo::new();
        factory_with_pins(&repo, "acme-web", &format!("{key} = \"client.pem\""));
        refused(
            &repo,
            &format!(
                "factories/acme-web/factory.toml: {key} \"client.pem\" is not an absolute path"
            ),
        );
    }
}

/// A name of a shape the factory refuses is refused at load: the factory's
/// refused hosts of tehas-app/tehas-factory#4665 among them.
#[test]
fn an_adapter_name_the_factory_refuses_is_refused_at_load() {
    for name in [
        "GW.example.org",
        "gw.example.org.",
        "gw..example.org",
        "-gw.example.org",
        "gw_1.example.org",
        "gw.123",
        "192.0.2.4",
        "0x7f000001",
        "1.2.3.0x4",
        "0x",
        "[::1]",
        "gw.example.org:8443",
        "u@gw.example.org",
        "",
    ] {
        let repo = Repo::new();
        with_adapter_keys(&repo, &named_keys("192.0.2.1:8481", name, "current", None));
        refused(
            &repo,
            &format!(
                "industry.toml: gateway adapter_name {name:?} is not a host name a factory takes"
            ),
        );
    }
}

#[test]
fn a_certificate_that_does_not_name_the_host_is_refused_at_load() {
    let cases = [
        (
            "other",
            None,
            format!(
                "industry.toml: gateway adapter_cert {:?} does not name gw.example.org",
                server_cert("other")
            ),
        ),
        (
            "cn-only",
            None,
            format!(
                "industry.toml: gateway adapter_cert {:?} does not name gw.example.org",
                server_cert("cn-only")
            ),
        ),
        (
            "wildcard",
            None,
            format!(
                "industry.toml: gateway adapter_cert {:?} holds a wildcard over gw.example.org",
                server_cert("wildcard")
            ),
        ),
        (
            "both",
            None,
            format!(
                "industry.toml: gateway adapter_cert {:?} holds a wildcard over gw.example.org",
                server_cert("both")
            ),
        ),
        (
            "current",
            Some("other"),
            format!(
                "industry.toml: gateway adapter_cert_next {:?} does not name gw.example.org",
                server_cert("other")
            ),
        ),
        (
            "current",
            Some("wildcard"),
            format!(
                "industry.toml: gateway adapter_cert_next {:?} holds a wildcard over gw.example.org",
                server_cert("wildcard")
            ),
        ),
    ];
    for (cert, next, says) in cases {
        let repo = Repo::new();
        with_adapter_keys(
            &repo,
            &named_keys("192.0.2.1:8481", "gw.example.org", cert, next),
        );
        refused(&repo, &says);
    }
}

#[test]
fn a_next_certificate_of_the_current_key_is_refused_at_load() {
    let repo = Repo::new();
    with_adapter_keys(
        &repo,
        &named_keys(
            "192.0.2.1:8481",
            "gw.example.org",
            "current",
            Some("same-key"),
        ),
    );
    refused(
        &repo,
        &format!(
            "industry.toml: gateway adapter_cert_next {:?} has the key of adapter_cert",
            server_cert("same-key")
        ),
    );
}

#[test]
fn the_named_listeners_other_keys_are_refused_at_load() {
    let missing = "/nonexistent/adapter/cert.pem";
    let cases = [
        (
            named_keys("192.0.2.1:0", "gw.example.org", "current", None),
            "industry.toml: gateway adapter_listen \"192.0.2.1:0\" has port 0, which a factory refuses".to_owned(),
        ),
        (
            "adapter_name = \"gw.example.org\"\n".to_owned(),
            "industry.toml: gateway adapter_name is set without adapter_listen".to_owned(),
        ),
        (
            format!("{ADAPTER_KEYS}adapter_cert_next = \"{}\"\n", server_cert("next")),
            "industry.toml: gateway adapter_cert_next is set without adapter_name".to_owned(),
        ),
        (
            named_keys("192.0.2.1:8481", "gw.example.org", "current", None)
                + "adapter_cert_next = \"../next.pem\"\n",
            "industry.toml: gateway adapter_cert_next \"../next.pem\" is not an absolute path or a path inside the settings checkout".to_owned(),
        ),
        (
            named_keys("192.0.2.1:8481", "gw.example.org", "current", None)
                .replace(&server_cert("current"), missing),
            format!("industry.toml: gateway adapter_cert {missing:?}: "),
        ),
    ];
    for (keys, says) in cases {
        let repo = Repo::new();
        with_adapter_keys(&repo, &keys);
        refused(&repo, &says);
    }
}

/// A certificate of `tests/fixtures/adapter-upstream/keys`, one per key
/// type (its `make.sh` says each), by its absolute path.
fn key_cert(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/adapter-upstream/keys")
        .join(format!("{name}.pem"))
        .display()
        .to_string()
}

/// The keys with a name, `adapter_cert` at `cert` and `adapter_cert_next`
/// at `next` when given, both absolute paths.
fn named_paths(cert: &str, next: Option<&str>) -> String {
    let mut keys = format!(
        "adapter_listen = \"192.0.2.1:8481\"\nadapter_name = \"gw.example.org\"\nadapter_cert = \"{cert}\"\nadapter_cert_key = \"/etc/industry/adapter/key.pem\"\n"
    );
    if let Some(next) = next {
        keys += &format!("adapter_cert_next = \"{next}\"\n");
    }
    keys
}

/// Each certificate is refused at `adapter_cert`, and at
/// `adapter_cert_next` beside a good current one, saying `says` after its
/// key and path.
fn refused_as_current_and_next(path: &str, says: &str) {
    let repo = Repo::new();
    with_adapter_keys(&repo, &named_paths(path, None));
    refused(
        &repo,
        &format!("industry.toml: gateway adapter_cert {path:?}: {says}"),
    );
    let repo = Repo::new();
    with_adapter_keys(&repo, &named_paths(&server_cert("current"), Some(path)));
    refused(
        &repo,
        &format!("industry.toml: gateway adapter_cert_next {path:?}: {says}"),
    );
}

/// A file of PEM text in a directory of its own, removed when dropped.
struct PemFile {
    _dir: testing::TestDir,
    path: String,
}

impl PemFile {
    fn new(text: &str) -> PemFile {
        let dir = testing::TestDir::new("industry-adapter-cert");
        let path = dir.join("cert.pem");
        std::fs::write(&path, text).unwrap();
        let path = path.display().to_string();
        PemFile { _dir: dir, path }
    }
}

/// A private key's PEM block, as a certificate file may hold before its
/// certificate.
const KEY_BLOCK: &str =
    "-----BEGIN PRIVATE KEY-----\nMC4CAQAwBQYDK2VwBCIEIA==\n-----END PRIVATE KEY-----\n";

/// The load takes RSA of 2048, 3072 or 4096 bits with an odd public
/// exponent of 65537 to 2^33 - 1, ECDSA P-256 and P-384 with an
/// uncompressed point, and Ed25519, as the listener's provider, ring's in
/// rustls, serves: a certificate whose key the certificate shows to be of
/// another type, curve, point encoding, RSA modulus size or exponent is
/// refused at load, current or next, by what its key is. RSA of a size
/// between those is refused, as ring refuses its primes. The load checks
/// only what the certificate shows; an RSA key the listener refuses for
/// how it was made, such as one of more than two primes, is not refused
/// here.
#[test]
fn a_certificate_whose_key_the_listener_cannot_serve_is_refused_at_load() {
    let rsa = |bits: u32| format!("RSA of {bits} bits");
    for (name, kind) in [
        ("ed448", "Ed448".to_owned()),
        ("p521", "ECDSA P-521".to_owned()),
        ("dsa", "DSA".to_owned()),
        ("secp256k1", "ECDSA secp256k1".to_owned()),
        ("rsa1024", rsa(1024)),
        ("rsa2047", rsa(2047)),
        ("rsa2560", rsa(2560)),
        ("rsa3584", rsa(3584)),
        ("rsa8192", rsa(8192)),
        ("rsa-pss", "RSA-PSS".to_owned()),
        (
            "rsa-e3",
            "RSA with a public exponent ring does not take".to_owned(),
        ),
        (
            "p256-compressed",
            "ECDSA P-256 with a point not written uncompressed".to_owned(),
        ),
    ] {
        refused_as_current_and_next(
            &key_cert(name),
            &format!(
                "its key, {kind}, is not one the load takes for the adapter listener: it takes {SERVED}"
            ),
        );
    }
}

/// The keys the load takes for the listener, as each refusal says them.
const SERVED: &str = "RSA of 2048, 3072 or 4096 bits with an odd public exponent of 65537 to 2^33 - 1, ECDSA P-256 or P-384 with an uncompressed point, or Ed25519";

#[test]
fn a_certificate_of_each_key_the_listener_serves_loads() {
    for name in ["ed25519", "p256", "p384", "rsa2048", "rsa3072", "rsa4096"] {
        let spki = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/adapter-upstream/keys")
                .join(format!("{name}.spki")),
        )
        .unwrap();
        let pin = hex32(spki.trim());
        let repo = Repo::new();
        with_adapter_keys(&repo, &named_paths(&key_cert(name), None));
        let s = repo
            .load()
            .unwrap_or_else(|p| panic!("{name} as current: {p:#?}"));
        assert_eq!(s.gateway.unwrap().adapter_server_spki, [pin], "{name}");
        let repo = Repo::new();
        with_adapter_keys(
            &repo,
            &named_paths(&server_cert("current"), Some(&key_cert(name))),
        );
        let s = repo
            .load()
            .unwrap_or_else(|p| panic!("{name} as next: {p:#?}"));
        assert_eq!(
            s.gateway.unwrap().adapter_server_spki,
            [hex32(&server_spki("current")), pin],
            "{name}"
        );
    }
}

/// The load reads every certificate block of the file as the listener
/// does, and refuses the file for any that does not read; the pin is still
/// the first certificate's, the one the listener shows first.
#[test]
fn every_certificate_block_of_the_file_is_read_and_the_first_is_pinned() {
    let current = std::fs::read_to_string(server_cert("current")).unwrap();
    let next = std::fs::read_to_string(server_cert("next")).unwrap();
    let bad = PemFile::new(&format!(
        "{current}-----BEGIN CERTIFICATE-----\nnot base64 at all!\n-----END CERTIFICATE-----\n"
    ));
    refused_as_current_and_next(&bad.path, "a certificate in it does not read");
    let chain = PemFile::new(&format!("{current}{next}"));
    let repo = Repo::new();
    with_adapter_keys(&repo, &named_paths(&chain.path, None));
    assert_eq!(
        repo.load().unwrap().gateway.unwrap().adapter_server_spki,
        [hex32(&server_spki("current"))]
    );
}

/// A file whose first block is a key, not a certificate, is read as the
/// listener reads it: its first certificate is the one pinned, and a file
/// of a key alone holds no certificate.
#[test]
fn a_key_before_the_certificate_is_passed_over_and_a_key_alone_is_refused() {
    let next = std::fs::read_to_string(server_cert("next")).unwrap();
    let key_first = PemFile::new(&format!("{KEY_BLOCK}{next}"));
    let repo = Repo::new();
    with_adapter_keys(
        &repo,
        &named_paths(&server_cert("current"), Some(&key_first.path)),
    );
    assert_eq!(
        repo.load().unwrap().gateway.unwrap().adapter_server_spki,
        [hex32(&server_spki("current")), hex32(&server_spki("next"))]
    );
    let key_alone = PemFile::new(KEY_BLOCK);
    refused_as_current_and_next(&key_alone.path, "no certificate in it");
}

/// The load decodes no private key byte: the file's sections are found by
/// their BEGIN and END lines and only CERTIFICATE sections are decoded, so
/// a private key section whose text is not base64, after the certificate
/// or before it, is passed over and the certificate loads.
#[test]
fn the_load_decodes_no_key_section_of_a_certificate_file() {
    let current = std::fs::read_to_string(server_cert("current")).unwrap();
    let next = std::fs::read_to_string(server_cert("next")).unwrap();
    let bad_key = "-----BEGIN PRIVATE KEY-----\nnot base64 at all!\n-----END PRIVATE KEY-----\n";
    let cert = PemFile::new(&format!("{current}{bad_key}"));
    let next = PemFile::new(&format!("{bad_key}{next}"));
    let repo = Repo::new();
    with_adapter_keys(&repo, &named_paths(&cert.path, Some(&next.path)));
    let s = repo
        .load()
        .unwrap_or_else(|p| panic!("a key section was decoded: {p:#?}"));
    assert_eq!(
        s.gateway.unwrap().adapter_server_spki,
        [hex32(&server_spki("current")), hex32(&server_spki("next"))]
    );
}

/// A section the load cannot bound without reading inside another is
/// refused: one with no END line, and one that begins before the one
/// before it ends, whose lines the listener would read into one block.
#[test]
fn a_section_without_its_end_or_begun_inside_another_is_refused_at_load() {
    let current = std::fs::read_to_string(server_cert("current")).unwrap();
    let open_cert = PemFile::new(&format!("{current}-----BEGIN CERTIFICATE-----\nMIIB\n"));
    refused_as_current_and_next(&open_cert.path, "a section in it has no END line");
    let open_key = PemFile::new(&format!("{current}-----BEGIN PRIVATE KEY-----\nMC4C\n"));
    refused_as_current_and_next(&open_key.path, "a section in it has no END line");
    let inside = PemFile::new(&format!("-----BEGIN PRIVATE KEY-----\nMC4C\n{current}"));
    refused_as_current_and_next(
        &inside.path,
        "a section in it begins before the one before it ends",
    );
}

#[test]
fn a_next_certificate_missing_or_not_parsing_is_refused_at_load() {
    let missing = "/nonexistent/adapter/next.pem";
    let repo = Repo::new();
    with_adapter_keys(&repo, &named_paths(&server_cert("current"), Some(missing)));
    refused(
        &repo,
        &format!("industry.toml: gateway adapter_cert_next {missing:?}: "),
    );
    let junk = PemFile::new("-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n");
    refused_as_current_and_next(&junk.path, "its first certificate does not parse");
}

#[test]
fn malformed_adapter_pins_are_refused() {
    let short = &PIN_A[..62];
    let upper = PIN_B.to_uppercase();
    let cases = [
        (
            format!("adapter_spki = [\"{short}\"]"),
            format!(
                "factories/acme-web/factory.toml: adapter_spki {short:?} is not a sha256 in 64 lower-case hex digits"
            ),
        ),
        (
            format!("adapter_spki = [\"{upper}\"]"),
            format!(
                "factories/acme-web/factory.toml: adapter_spki {upper:?} is not a sha256 in 64 lower-case hex digits"
            ),
        ),
        (
            "adapter_spki = []".to_owned(),
            "factories/acme-web/factory.toml: adapter_spki is empty; leave it out for a factory with no client certificate".to_owned(),
        ),
        (
            format!("adapter_spki = [\"{PIN_A}\", \"{PIN_B}\", \"{PIN_A}\"]"),
            "factories/acme-web/factory.toml: adapter_spki holds 3 pins; at most 2, the current and the next".to_owned(),
        ),
        (
            format!("adapter_spki = [\"{PIN_A}\", \"{PIN_A}\"]"),
            format!("factories/acme-web/factory.toml: adapter_spki {PIN_A:?} twice"),
        ),
        (
            format!("adapter_spki = \"{PIN_A}\""),
            "factories/acme-web/factory.toml".to_owned(),
        ),
    ];
    for (pins, says) in cases {
        let repo = Repo::new();
        factory_with_pins(&repo, "acme-web", &pins);
        refused(&repo, &says);
    }
}

/// A certificate maps to one factory and its one repository, so a pin two
/// factories share is refused.
#[test]
fn a_pin_belongs_to_one_factory() {
    let repo = Repo::new();
    factory_with_pins(&repo, "acme-web", &format!("adapter_spki = [\"{PIN_A}\"]"));
    factory_with_pins(
        &repo,
        "acme-api",
        &format!("adapter_spki = [\"{PIN_B}\", \"{PIN_A}\"]"),
    );
    refused(
        &repo,
        &format!(
            "factories/acme-web/factory.toml: adapter_spki {PIN_A:?} is also factory acme-api's"
        ),
    );
}

/// A factory's origin list for the adapter listener (#1773, building):
/// each origin `https://<host>` alone, with its `credential` flag. The
/// host is what a request names, so the list is read by host.
#[test]
fn a_factorys_adapter_origins_load_with_their_credential_flags() {
    let repo = Repo::new();
    factory_with_pins(
        &repo,
        "acme-web",
        "adapter_origins = [{ origin = \"https://supplier.test\", credential = true }, \
         { origin = \"https://files.supplier.test\", credential = false }]",
    );
    factory_with_pins(&repo, "acme-api", "adapter_origins = []");
    repo.factory("acme-ops");
    let s = repo.load().unwrap();
    assert_eq!(
        s.factories["acme-web"]
            .adapter_origins
            .iter()
            .flatten()
            .map(|(h, c)| (h.as_str(), *c))
            .collect::<Vec<_>>(),
        [("files.supplier.test", false), ("supplier.test", true)]
    );
    assert_eq!(
        s.factories["acme-api"].adapter_origins,
        Some(std::collections::BTreeMap::new()),
        "an empty list, which refuses everything"
    );
    assert_eq!(s.factories["acme-ops"].adapter_origins, None, "absent");
}

#[test]
fn malformed_adapter_origins_are_refused() {
    let at = "factories/acme-web/factory.toml: adapter_origins";
    let one =
        |origin: &str| format!("adapter_origins = [{{ origin = {origin:?}, credential = false }}]");
    let cases = [
        (
            one("http://supplier.test"),
            format!("{at} \"http://supplier.test\" is not https"),
        ),
        (
            one("supplier.test"),
            format!("{at} \"supplier.test\" is not https"),
        ),
        (
            one("https://supplier.test/items"),
            format!("{at} \"https://supplier.test/items\" holds a path, a query or user info"),
        ),
        (
            one("https://supplier.test/"),
            format!("{at} \"https://supplier.test/\" holds a path, a query or user info"),
        ),
        (
            one("https://supplier.test?a=1"),
            format!("{at} \"https://supplier.test?a=1\" holds a path, a query or user info"),
        ),
        (
            one("https://user@supplier.test"),
            format!("{at} \"https://user@supplier.test\" holds a path, a query or user info"),
        ),
        (
            one("https://supplier.test:8443"),
            format!("{at} \"https://supplier.test:8443\" is not a host name"),
        ),
        (
            one("https://192.0.2.7"),
            format!("{at} \"https://192.0.2.7\" is not a host name"),
        ),
        (
            one("https://Supplier.test"),
            format!("{at} \"https://Supplier.test\" is not a host name"),
        ),
        (
            one("https://localhost"),
            format!("{at} \"https://localhost\" is not a host name"),
        ),
        (
            "adapter_origins = [{ origin = \"https://supplier.test\", credential = false }, \
             { origin = \"https://supplier.test\", credential = true }]"
                .to_owned(),
            format!("{at} \"https://supplier.test\" twice"),
        ),
        (
            "adapter_origins = [{ origin = \"https://supplier.test\" }]".to_owned(),
            format!("{at} \"https://supplier.test\" has no credential flag"),
        ),
        (
            "adapter_origins = [{ origin = \"https://supplier.test\", credential = false, path = \"/\" }]"
                .to_owned(),
            "unknown field `path`".to_owned(),
        ),
        (
            "adapter_origins = \"https://supplier.test\"".to_owned(),
            "factories/acme-web/factory.toml".to_owned(),
        ),
    ];
    for (line, says) in cases {
        let repo = Repo::new();
        factory_with_pins(&repo, "acme-web", &line);
        refused(&repo, &says);
    }
}

/// Pool main under a `[gateway]`, with both endpoints left empty.
fn empty_main(repo: &Repo) {
    let mut text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let start = text.find("servers = [\n").unwrap();
    let end = start + text[start..].find("]\n").unwrap() + 2;
    text.replace_range(start..end, "servers = []\n");
    repo.write("industry.toml", &text);
}

#[test]
fn a_gateway_takes_a_pool_with_no_servers() {
    let repo = Repo::new();
    with_gateway(&repo);
    empty_main(&repo);
    // A pool that never mentions servers is the same pool.
    rewrite_industry(
        &repo,
        "servers = [{ url = \"http://slow.example/v1\" }]\n",
        "",
    );
    repo.factory("acme-web");
    let g = repo.load().unwrap().gateway.unwrap();
    assert_eq!(g.servers["main"], []);
    assert_eq!(g.servers["slow"], []);
    assert!(!g.has_servers("main"));
    assert!(!g.has_servers("nope"));
}

#[test]
fn a_gateway_says_which_pools_have_servers() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.factory("acme-web");
    assert!(repo.load().unwrap().gateway.unwrap().has_servers("main"));
}

#[test]
fn a_pool_with_no_servers_serves_no_workshop_or_millwright() {
    for (repo, who) in [
        (workshop_repo(), "workshop"),
        (millwright_repo(), "millwright"),
    ] {
        empty_main(&repo);
        refused(
            &repo,
            &format!("{who} pool \"main\" is not a pool with model servers"),
        );
    }
}

#[test]
fn pools_with_no_servers_need_no_gateway() {
    let repo = Repo::new();
    repo.write(
        "industry.toml",
        &INDUSTRY.replace(
            "[pool.main]\nceiling = 4\n",
            "[pool.main]\nceiling = 4\nservers = []\n",
        ),
    );
    repo.factory("acme-web");
    assert!(repo.load().unwrap().gateway.is_none());
}

#[test]
fn model_servers_without_a_gateway_are_refused() {
    let repo = Repo::new();
    repo.write(
        "industry.toml",
        &INDUSTRY.replace(
            "[pool.main]\nceiling = 4\n",
            "[pool.main]\nceiling = 4\nservers = [{ url = \"http://fleet.example/v1\" }]\n",
        ),
    );
    refused(&repo, "there is no [gateway] to serve them");
}

#[test]
fn gateway_key_names() {
    assert_eq!(
        settings::gateway_key_env("tehas-lab"),
        "INDUSTRY_GATEWAY_KEY_TEHAS_LAB"
    );
    assert!(settings::secrets::is_industry_env(
        "INDUSTRY_MODEL_TOKEN_MAIN"
    ));
    assert!(!settings::secrets::is_industry_env("INDUSTRY_"));
    assert!(!settings::secrets::is_industry_env("TEHAS_MODEL_KEY_MAIN"));
}

// --- Millwright ----------------------------------------------------------------

const MILLWRIGHT: &str = "\n[millwright]\nmodel = \"small-model\"\npool = \"main\"\ntickets = \"/srv/industry/archive/tickets.db\"\nfactories = [\"acme-web\"]\n";
const MILLWRIGHT_ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice bob\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=fleet\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n";
const MODELS_WITH_IDS: &str = r#"{"providers":{"fleet":{"baseUrl":"http://x/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"small-model"}]}}}"#;

fn millwright_repo() -> Repo {
    let repo = Repo::new();
    with_gateway(&repo);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{MILLWRIGHT}"));
    repo.write("models.json", MODELS_WITH_IDS);
    repo.factory("acme-web");
    repo.write("factories/acme-web/instance.env", MILLWRIGHT_ENV);
    repo
}

#[test]
fn good_millwright_settings() {
    let s = millwright_repo().load().unwrap();
    let b = s.millwright.unwrap();
    assert_eq!((b.model.as_str(), b.pool.as_str()), ("small-model", "main"));
    let d = &b.factories["acme-web"];
    assert_eq!(d.repo, "acme/web");
    assert_eq!(d.allowed, ["alice", "bob"]);
}

#[test]
fn millwright_s_settings_are_checked() {
    let cases = [
        (
            "model = \"small-model\"",
            "model = \"other\"",
            "is not a model in models.json",
        ),
        (
            "pool = \"main\"",
            "pool = \"nope\"",
            "is not a pool with model servers",
        ),
        (
            "tickets = \"/srv/industry/archive/tickets.db\"",
            "tickets = \"tickets.db\"",
            "is not an absolute path",
        ),
        (
            "factories = [\"acme-web\"]",
            "factories = [\"acme-api\"]",
            "is not in factories/",
        ),
        (
            "factories = [\"acme-web\"]",
            "factories = []",
            "millwright factories is empty",
        ),
        (
            "factories = [\"acme-web\"]",
            "factories = [\"acme-web\"]\nextra = 1",
            "unknown field",
        ),
    ];
    for (from, to, says) in cases {
        let repo = millwright_repo();
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        repo.write("industry.toml", &text.replace(from, to));
        refused(&repo, says);
    }
}

#[test]
fn millwright_needs_the_gateway() {
    let repo = Repo::new();
    repo.write("industry.toml", &format!("{INDUSTRY}{MILLWRIGHT}"));
    repo.factory("acme-web");
    repo.write("factories/acme-web/instance.env", MILLWRIGHT_ENV);
    refused(&repo, "[millwright] needs a [gateway]");
}

#[test]
fn no_factory_takes_millwright_s_name() {
    let repo = millwright_repo();
    repo.factory("millwright");
    refused(&repo, "millwright's name at the gateway");
}

#[test]
fn example_settings_load() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    let dir = testing::TestDir::new("example-load");
    testing::copy_example(&root, &dir, settings::adapter_cert_set);
    let s = load(&dir).unwrap();

    assert_eq!(s.factories.keys().collect::<Vec<_>>(), ["acme-web"]);
    let gateway = s.gateway.expect("the example has a gateway");
    assert_eq!(gateway.servers["main"], [], "left empty for the operator");
}

#[test]
fn the_examples_commented_servers_load() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let read = |f: &str| std::fs::read_to_string(example.join(f)).unwrap();
    let repo = Repo::new();
    repo.write(
        "industry.toml",
        &example_with_servers(&read("industry.toml")),
    );
    repo.write("models.json", &read("models.json"));
    repo.write(
        "factories/acme-web/factory.toml",
        &read("factories/acme-web/factory.toml"),
    );
    repo.write(
        "factories/acme-web/instance.env",
        &read("factories/acme-web/instance.env"),
    );
    testing::give_example_listener_cert(repo.path(), settings::adapter_cert_set);
    let main = &repo.load().unwrap().gateway.unwrap().servers["main"];
    assert_eq!(main.len(), 2, "a main endpoint and a backup");
    assert_eq!(main[0].url, "https://models.example.org/v1");
    assert_eq!(main[1].url, "https://backup.models.example.org/v1");
}

/// The example's `industry.toml` with the commented section that starts at
/// `header` in use: that line and the commented keys under it, each with its
/// `#` dropped. The run takes the comments under the header up to the blank
/// line that ends them, which is where the next section's note begins.
fn example_with_section(text: &str, header: &str) -> String {
    let anchor = format!("# {header}\n");
    assert_eq!(
        text.matches(anchor.as_str()).count(),
        1,
        "the example names the {header:?} section once"
    );
    let (before, after) = text
        .split_once(anchor.as_str())
        .expect("example/industry.toml has a commented section with this header");
    let lines: Vec<&str> = after.lines().collect();
    let end = lines
        .iter()
        .position(|l| l.trim().is_empty() || !l.trim_start().starts_with('#'))
        .unwrap_or(lines.len());
    let section: String = lines[..end]
        .iter()
        .map(|l| format!("{}\n", l.trim_start_matches('#').trim_start()))
        .collect();
    format!("{before}{header}\n{section}{after}")
}

/// The example's `industry.toml` with its commented servers in use.
fn example_with_servers(text: &str) -> String {
    let (before, after) = text.split_once("# servers = [\n").unwrap();
    let (entries, after) = after.split_once("# ]\n").unwrap();
    let entries: String = entries
        .lines()
        .map(|l| format!("{}\n", l.trim_start_matches('#')))
        .collect();
    let before = before.replacen("servers = []\n", "", 1);
    let after = after.replacen("servers = []\n", "", 1);
    format!("{before}servers = [\n{entries}]\n{after}")
}

// --- Workshop ----------------------------------------------------------------

const WORKSHOP: &str = "\n[workshop]\nlisten = \"0.0.0.0:8490\"\nfactories = [\"acme-web\"]\npass_minutes = 10\n\
model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
const WORKSHOP_MODELS: &str = r#"{"providers":{"fleet":{"baseUrl":"http://x/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"qwen3.8-flash-next","contextWindow":262144}]}}}"#;
const WORKSHOP_ENV_MORE: &str = "";

/// A repository with a gateway, `[workshop]` for acme-web, and acme-web ready
/// for it.
fn workshop_repo() -> Repo {
    let repo = Repo::new();
    with_gateway(&repo);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{WORKSHOP}"));
    repo.write("models.json", WORKSHOP_MODELS);
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}{WORKSHOP_ENV_MORE}"),
    );
    repo.write(
        "factories/acme-web/millwright.env",
        "MW_REPO=acme/web\nMW_ADAPTER=tehas\n",
    );
    repo.write("factories/acme-web/millwright.md", "Notes.\n");
    repo
}

fn rewrite_industry(repo: &Repo, from: &str, to: &str) {
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    assert!(text.contains(from), "{from:?} not in industry.toml");
    repo.write("industry.toml", &text.replace(from, to));
}

// --- One factory's files refuse that factory (#1308) -------------------------

/// `workshop_repo`, with acme-api and acme-ops beside acme-web, all three in
/// `[workshop]` and `[millwright]`.
fn three_factories() -> Repo {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let millwright = MILLWRIGHT.replace("small-model", "qwen3.8-flash-next");
    repo.write("industry.toml", &format!("{text}{millwright}"));
    for name in ["acme-api", "acme-ops"] {
        repo.factory(name);
        repo.write(&format!("factories/{name}/instance.env"), ENV);
        repo.write(
            &format!("factories/{name}/millwright.env"),
            "MW_REPO=acme/web\nMW_ADAPTER=tehas\n",
        );
    }
    rewrite_industry(
        &repo,
        "factories = [\"acme-web\"]\npass_minutes",
        "factories = [\"acme-web\", \"acme-api\", \"acme-ops\"]\npass_minutes",
    );
    rewrite_industry(
        &repo,
        "factories = [\"acme-web\"]\n",
        "factories = [\"acme-web\", \"acme-api\", \"acme-ops\"]\n",
    );
    repo
}

#[test]
fn a_file_a_factory_may_not_hold_refuses_that_factory_only() {
    let repo = three_factories();
    assert!(repo.load().is_ok(), "{:#?}", repo.load());
    repo.write(
        "factories/acme-api/sandbox.txt",
        "a layer from a newer release\n",
    );
    let s = settings::load_each(repo.path()).unwrap();
    assert_eq!(
        s.refused,
        std::collections::BTreeMap::from([(
            "acme-api".to_owned(),
            vec!["factories/acme-api/sandbox.txt: not a file a factory has".to_owned()]
        )])
    );
    assert_eq!(
        s.factories.keys().collect::<Vec<_>>(),
        ["acme-ops", "acme-web"],
        "the others load"
    );
    let w = s.workshop.expect("[workshop] still loads");
    assert_eq!(w.factories, ["acme-web", "acme-api", "acme-ops"]);
    let m = s.millwright.expect("[millwright] still loads");
    assert_eq!(
        m.factories.keys().collect::<Vec<_>>(),
        ["acme-ops", "acme-web"]
    );
    // `load` refuses all, and says the file once: no section adds that the
    // factory it names is not in factories/.
    assert_eq!(
        repo.load().unwrap_err(),
        ["factories/acme-api/sandbox.txt: not a file a factory has"]
    );
}

#[test]
fn a_malformed_factory_toml_refuses_that_factory_only() {
    let repo = three_factories();
    repo.write(
        "factories/acme-ops/factory.toml",
        "tag = \"v0.8.0\"\npool = 3\n",
    );
    let s = settings::load_each(repo.path()).unwrap();
    assert_eq!(s.refused.keys().collect::<Vec<_>>(), ["acme-ops"]);
    assert!(
        s.refused["acme-ops"]
            .iter()
            .all(|p| p.starts_with("factories/acme-ops/factory.toml")),
        "{:#?}",
        s.refused
    );
    assert_eq!(
        s.factories.keys().collect::<Vec<_>>(),
        ["acme-api", "acme-web"]
    );
}

#[test]
fn industrys_own_problem_still_refuses_everything_and_says_the_factorys_too() {
    let repo = three_factories();
    repo.write("factories/acme-api/sandbox.txt", "\n");
    rewrite_industry(&repo, "ceiling = 4", "ceiling = 0");
    let problems = settings::load_each(repo.path()).unwrap_err().0;
    assert!(
        problems.iter().any(|p| p.contains("ceiling 0")),
        "{problems:#?}"
    );
    assert!(
        problems
            .iter()
            .any(|p| p == "factories/acme-api/sandbox.txt: not a file a factory has"),
        "{problems:#?}"
    );
    assert!(
        !problems.iter().any(|p| p.contains("not in factories/")),
        "{problems:#?}"
    );
}

#[test]
fn a_refused_factory_s_name_is_still_taken() {
    let repo = three_factories();
    repo.write("factories/acme-api/sandbox.txt", "\n");
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{text}\n[[developer]]\nname = \"acme-api\"\nproject = \"acme-web\"\npool = \"main\"\n\
             \n[[developer]]\nname = \"alice\"\nproject = \"acme-api\"\npool = \"main\"\n"
        ),
    );
    let problems = settings::load_each(repo.path()).unwrap_err().0;
    assert!(
        problems
            .iter()
            .any(|p| p.contains("developer \"acme-api\": a factory's name")),
        "{problems:#?}"
    );
    assert!(
        !problems.iter().any(|p| p.contains("alice")),
        "a developer of a refused factory is the factory's refusal, not another: {problems:#?}"
    );
}

#[test]
fn workshop_is_optional() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.factory("acme-web");
    assert_eq!(repo.load().unwrap().workshop, None);
}

#[test]
fn workshop_loads() {
    let s = workshop_repo().load().unwrap();
    assert_eq!(
        s.workshop,
        Some(settings::Workshop {
            annexes: Vec::new(),
            listen: "0.0.0.0:8490".parse().unwrap(),
            factories: vec!["acme-web".to_owned()],
            pass_minutes: 10,
            shift_hours: 8,
            shift_context_tokens: 56000,
            model: "qwen3.8-flash-next".to_owned(),
            pool: "main".to_owned(),
            public_text: false,
            url: None,
            tickets: settings::Tickets::Labels,
            senders: Default::default(),
        })
    );
}

#[test]
fn workshop_loads_with_no_notes() {
    assert!(workshop_repo().load().unwrap().notes.is_empty());
}

/// `[chat]` and `[foreman]`, `[workshop]`'s names before the renames, are
/// tables industry.toml does not have, refused as any unknown one is.
#[test]
fn the_workshops_old_tables_are_unknown() {
    for old in ["chat", "foreman"] {
        let repo = workshop_repo();
        rewrite_industry(&repo, "\n[workshop]\n", &format!("\n[{old}]\n"));
        refused(&repo, &format!("unknown field `{old}`"));
        let repo = workshop_repo();
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        repo.write(
            "industry.toml",
            &format!("{text}\n[{old}]\nnot_a_key = 1\n"),
        );
        refused(&repo, &format!("unknown field `{old}`"));
    }
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[foreman]\ntickets = \"managed\"\n"),
    );
    refused(&repo, "unknown field `foreman`");
}

#[test]
fn a_sender_parses() {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[workshop.senders.work-session]\nfactories = [\"acme-web\"]\n"),
    );
    let senders = repo.load().unwrap().workshop.unwrap().senders;
    assert_eq!(
        senders,
        std::collections::BTreeMap::from([(
            "work-session".to_owned(),
            settings::Sender {
                factories: vec!["acme-web".to_owned()]
            }
        )])
    );
    assert_eq!(
        settings::sender_key_env("work-session"),
        "INDUSTRY_WORKSHOP_SENDER_WORK_SESSION"
    );
}

#[test]
fn a_sender_naming_a_factory_outside_workshop_is_refused() {
    let repo = workshop_repo();
    repo.factory("acme-api");
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[workshop.senders.work-session]\nfactories = [\"acme-api\"]\n"),
    );
    refused(
        &repo,
        "factory \"acme-api\" is not one of [workshop] factories",
    );
}

#[test]
fn a_malformed_sender_is_refused() {
    for (name, factories, says) in [
        ("Work_Session", "[\"acme-web\"]", "is not a sender's name"),
        ("9lives", "[\"acme-web\"]", "is not a sender's name"),
        ("a--b", "[\"acme-web\"]", "is not a sender's name"),
        ("work", "[]", "factories is empty"),
        ("work", "[\"acme-web\", \"acme-web\"]", "named twice"),
    ] {
        let repo = workshop_repo();
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        repo.write(
            "industry.toml",
            &format!("{text}\n[workshop.senders.\"{name}\"]\nfactories = {factories}\n"),
        );
        refused(&repo, says);
    }
}

#[test]
fn workshop_url_is_kept_when_it_is_an_origin_on_the_industry_name() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nurl = \"http://industry.tehas\"\n",
    );
    let chat = repo.load().unwrap().workshop.unwrap();
    assert_eq!(chat.url.as_deref(), Some("http://industry.tehas"));
}

#[test]
fn workshop_url_refuses_what_is_no_origin_or_not_the_industry_name() {
    for bad in [
        "industry.tehas",
        "http://industry.tehas/",
        "http://industry.tehas/landing",
        "ftp://industry.tehas",
        "http://user@industry.tehas",
        "http://Industry.tehas",
        "http://chat.tehas",
        "http://industry-two.tehas",
        "http://www.industry.tehas",
    ] {
        let repo = workshop_repo();
        rewrite_industry(
            &repo,
            "pass_minutes = 10\n",
            &format!("pass_minutes = 10\nurl = \"{bad}\"\n"),
        );
        refused(&repo, "industry.toml: workshop url");
    }
}

/// 1.0 read `[workshop] terminal_chat`; 2.0 has no terminal chat and
/// ignores the key, whatever it holds, with a note, and the rewrite leaves
/// it.
#[test]
fn a_1_0_terminal_chat_is_ignored_with_a_note() {
    for value in ["true", "false", "7", "\"on\""] {
        let repo = workshop_repo();
        rewrite_industry(
            &repo,
            "pass_minutes = 10\n",
            &format!("pass_minutes = 10\nterminal_chat = {value}\n"),
        );
        let s = repo.load().unwrap();
        assert_eq!(s.notes.len(), 1, "{value}: {:#?}", s.notes);
        assert!(
            s.notes[0].starts_with(
                "industry.toml: [workshop] terminal_chat is ignored, since 2.0 has no terminal \
                 chat; where it was true, no terminal signs in"
            ),
            "{:#?}",
            s.notes
        );
        assert!(settings::rewrite(repo.path()).unwrap().changes.is_empty());
    }
}

/// `workshop_repo` with `[workshop] url` set, and `more` after it.
fn url_repo(url: &str, more: &str) -> Repo {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        &format!("pass_minutes = 10\nurl = \"{url}\"\n{more}"),
    );
    repo
}

#[test]
fn a_host_site_needs_no_setting() {
    // The host site is <factory>-host, fixed (#1401).
    for url in [
        "http://industry.tehas",
        "http://industry.tehas:8490",
        "https://industry.example.org",
    ] {
        let s = url_repo(url, "").load().unwrap();
        assert!(s.workshop.is_some(), "{url}");
        assert!(s.notes.iter().all(|n| !n.contains("host_label")), "{url}");
    }
    assert_eq!(settings::HOST_LABEL, "-host");
}

/// 2.0 has no `[workshop] host_label`: it ignores the key with a note,
/// whatever it holds, as 1.0 took `"-host"` with a note.
#[test]
fn the_old_host_label_setting_is_ignored_with_a_note() {
    for value in ["\"-host\"", "\"-site\"", "\"\"", "1"] {
        let repo = url_repo("http://industry.tehas", &format!("host_label = {value}\n"));
        let s = repo.load().unwrap();
        assert_eq!(s.notes.len(), 1, "{value}: {:#?}", s.notes);
        assert!(
            s.notes[0].starts_with(
                "industry.toml: [workshop] host_label is ignored, since every factory's host \
                 site is <factory>-host.<suffix>; take it out of the settings repository"
            ),
            "{:#?}",
            s.notes
        );
    }
}

#[test]
fn host_sites_refuse_http_under_a_suffix_of_more_than_one_label() {
    // A preview there could set a cookie for the whole suffix, which the
    // host site would be sent: checked in a browser while writing the spec.
    for url in [
        "http://industry.example.org",
        "http://industry.tehas.lan:8490",
    ] {
        refused(&url_repo(url, ""), "use https, or a suffix of one label");
    }
}

#[test]
fn a_host_site_that_is_a_factory_s_name_is_refused() {
    let repo = url_repo("http://industry.tehas", "");
    repo.factory("acme-web-host");
    refused(
        &repo,
        "\"acme-web-host\", the host site of \"acme-web\", is a factory's name",
    );
}

#[test]
fn a_host_site_is_the_factory_s_name_and_the_host_label() {
    assert_eq!(
        settings::host_origin("http://industry.tehas:8490", "acme-web").as_deref(),
        Some("http://acme-web-host.tehas:8490")
    );
    assert_eq!(settings::host_origin("http://chat.tehas", "acme-web"), None);
}

#[test]
fn a_dashboard_origin_is_the_url_with_the_factorys_name_for_its_first_label() {
    let cases = [
        ("http://industry.tehas", "http://acme-web.tehas"),
        ("http://industry.tehas:8490", "http://acme-web.tehas:8490"),
        ("https://industry.tehas", "https://acme-web.tehas"),
        // Only the first label, whatever the rest says.
        (
            "http://industry.industry.tehas",
            "http://acme-web.industry.tehas",
        ),
    ];
    for (url, want) in cases {
        assert_eq!(
            settings::dashboard_origin(url, "acme-web").as_deref(),
            Some(want)
        );
    }
    assert_eq!(
        settings::dashboard_origin("http://chat.tehas", "acme-web"),
        None
    );
}

#[test]
fn workshop_pass_minutes_defaults_to_ten() {
    let repo = workshop_repo();
    rewrite_industry(&repo, "pass_minutes = 10\n", "");
    assert_eq!(repo.load().unwrap().workshop.unwrap().pass_minutes, 10);
}

#[test]
fn workshop_shifts_default_to_eight_hours_and_56000() {
    let chat = workshop_repo().load().unwrap().workshop.unwrap();
    assert_eq!(chat.shift_hours, settings::SHIFT_HOURS_DEFAULT);
    assert_eq!(chat.shift_hours, 8);
    assert_eq!(
        chat.shift_context_tokens,
        settings::SHIFT_CONTEXT_TOKENS_DEFAULT
    );
    assert_eq!(chat.shift_context_tokens, 56000);
}

#[test]
fn workshop_shifts_can_be_set() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nshift_hours = 24\nshift_context_tokens = 16000\n",
    );
    let chat = repo.load().unwrap().workshop.unwrap();
    assert_eq!((chat.shift_hours, chat.shift_context_tokens), (24, 16000));
}

#[test]
fn workshop_shift_hours_range() {
    for hours in [0, 25] {
        let repo = workshop_repo();
        rewrite_industry(
            &repo,
            "pass_minutes = 10\n",
            &format!("pass_minutes = 10\nshift_hours = {hours}\n"),
        );
        refused(&repo, "workshop shift_hours");
    }
}

#[test]
fn workshop_shift_context_tokens_floor() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nshift_context_tokens = 15999\n",
    );
    refused(&repo, "workshop shift_context_tokens");
}

/// pi's default `reserveTokens`: pi compacts once the context comes this
/// close to the window.
const PI_RESERVE_TOKENS: u64 = 16384;

#[test]
fn workshop_shift_limit_must_sit_below_the_window() {
    let repo = workshop_repo();
    repo.write(
        "models.json",
        &WORKSHOP_MODELS.replace("262144", &(56000 + PI_RESERVE_TOKENS).to_string()),
    );
    refused(&repo, "workshop shift_context_tokens 56000");
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nshift_context_tokens = 55999\n",
    );
    assert_eq!(
        repo.load().unwrap().workshop.unwrap().shift_context_tokens,
        55999
    );
}

#[test]
fn workshop_model_needs_a_window_pi_can_compact_in() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nshift_context_tokens = 16000\n",
    );
    let at = |window: u64| WORKSHOP_MODELS.replace("262144", &window.to_string());
    // Accepted before: below pi's keepRecentTokens, and just above them.
    // pi's keepRecentTokens, a summary of up to 0.8 of its reserveTokens,
    // and the reserve.
    let least = 20000 + 13107 + PI_RESERVE_TOKENS;
    for small in [32768, 36400, least - 1] {
        repo.write("models.json", &at(small));
        refused(&repo, "pi could not make room");
    }
    repo.write("models.json", &at(least));
    repo.load().unwrap();
}

#[test]
fn workshop_model_needs_a_context_window() {
    let repo = workshop_repo();
    repo.write(
        "models.json",
        &WORKSHOP_MODELS.replace(",\"contextWindow\":262144", ""),
    );
    refused(
        &repo,
        "workshop model \"qwen3.8-flash-next\" has no contextWindow",
    );
}

#[test]
fn workshop_model_needs_a_context_window_under_every_provider() {
    let repo = workshop_repo();
    repo.write(
        "models.json",
        r#"{"providers":{"fleet":{"baseUrl":"http://x/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"qwen3.8-flash-next","contextWindow":262144}]},"other":{"baseUrl":"http://y/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"qwen3.8-flash-next"}]}}}"#,
    );
    refused(&repo, "has no contextWindow");
}

/// A `models.json` that does not parse is its own problem: the models
/// industry.toml names in it are not blamed beside it.
#[test]
fn models_json_that_is_not_json_is_the_only_problem() {
    let repo = workshop_repo();
    repo.write("models.json", "{\"providers\": {");
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(problems[0].starts_with("models.json: "), "{problems:#?}");
    assert!(!problems[0].contains("workshop model"), "{problems:#?}");
}

#[test]
fn models_json_with_providers_as_a_list_names_the_file() {
    let repo = workshop_repo();
    repo.write(
        "models.json",
        r#"{"providers":[{"baseUrl":"http://x/v1","models":[{"id":"qwen3.8-flash-next","contextWindow":262144}]}]}"#,
    );
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(problems[0].starts_with("models.json: "), "{problems:#?}");
    assert!(!problems[0].contains("workshop model"), "{problems:#?}");
}

#[test]
fn models_json_that_cannot_be_read_is_the_only_problem() {
    let repo = workshop_repo();
    std::fs::remove_file(repo.path().join("models.json")).unwrap();
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(problems[0].starts_with("models.json: "), "{problems:#?}");
}

#[test]
fn workshop_keys_are_still_exact() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nshift_min_minutes = 30\n",
    );
    refused(&repo, "shift_min_minutes");
}

/// models.json with a model that sees images beside the workshop's.
const VISION_MODELS: &str = r#"{"providers":{"fleet":{"baseUrl":"http://x/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"qwen3.8-flash-next","contextWindow":262144},{"id":"seer","input":["text","image"]},{"id":"blind","input":["text"]}]}}}"#;

/// The `input` of each model of `text`, a models.json, by its id.
fn inputs(text: &str) -> std::collections::BTreeMap<String, serde_json::Value> {
    let v: serde_json::Value = serde_json::from_str(text).unwrap();
    v["providers"]["fleet"]["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["id"].as_str().unwrap().to_owned(), m["input"].clone()))
        .collect()
}

/// A model of models.json that reads images says so in its `input`: the
/// settings take it, and the copy a factory gets and the copy pi gets in the
/// workshop both still say it. An `input` that is no list of words is
/// refused.
#[test]
fn a_model_that_reads_images_says_so_wherever_models_json_goes() {
    let repo = workshop_repo();
    repo.write("models.json", VISION_MODELS);
    repo.factory("acme-api");
    repo.remove("factories/acme-api/models.json");
    let s = repo.load().unwrap();
    for copy in [
        settings::view::relay_models(VISION_MODELS, "http://127.0.0.1:9", "main").unwrap(),
        settings::view::models(&s, &s.factories["acme-api"])
            .unwrap()
            .expect("industry's copy"),
    ] {
        let got = inputs(&copy);
        assert_eq!(got["seer"], serde_json::json!(["text", "image"]), "{copy}");
        assert_eq!(got["blind"], serde_json::json!(["text"]), "{copy}");
    }
    let wrong = VISION_MODELS.replace(r#"["text","image"]"#, r#""image""#);
    assert_ne!(wrong, VISION_MODELS);
    repo.write("models.json", &wrong);
    let problems = repo.load().unwrap_err();
    assert!(
        problems.iter().any(|p| p.starts_with("models.json: ")),
        "{problems:#?}"
    );
}

/// `[workshop] public_text` is a bool, and no other word stands for it.
#[test]
fn public_text_is_true_or_false() {
    for (value, reads) in [
        ("true", Some(true)),
        ("false", Some(false)),
        ("\"yes\"", None),
    ] {
        let repo = workshop_repo();
        let line = format!("pool = \"main\"\npublic_text = {value}");
        rewrite_industry(&repo, "pool = \"main\"", &line);
        let got = repo.load().ok().map(|s| s.workshop.unwrap().public_text);
        assert_eq!(got, reads, "{value}");
    }
}

/// A host of 2.2 or before keeps its settings repository as it was: a
/// `vision_model` loads with one note, whatever it holds. A model 2.2
/// refused is no error any more, since nothing of the key is read.
/// Deprecated: this tolerance is for removal in v3.0, when the key is
/// refused as unknown.
#[test]
fn a_2_2_vision_model_loads_ignored_with_a_note_whatever_it_holds() {
    let note = "industry.toml: [workshop] vision_model is ignored, since 2.3 has no chat about a \
                ticket; take it out of the settings repository once no host that shares it runs \
                industry 2.2.x";
    let without = workshop_repo().load().unwrap().workshop;
    for held in ["\"seer\"", "\"gone\"", "\"\"", "7"] {
        let repo = workshop_repo();
        rewrite_industry(
            &repo,
            "pool = \"main\"",
            &format!("pool = \"main\"\nvision_model = {held}"),
        );
        let s = repo.load().unwrap_or_else(|p| panic!("{held}: {p:#?}"));
        assert_eq!(s.notes, [note], "{held}");
        assert_eq!(s.workshop, without, "{held}: nothing of it is read");
    }
}

/// The port kept for the annexes and the senders is not the people's.
#[test]
fn the_people_s_address_is_not_the_annexes_port() {
    let port = settings::bridge::ANNEXES_PORT;
    let repo = workshop_repo();
    let mut was = "0.0.0.0:8490".to_owned();
    for (now, good) in [
        (format!("0.0.0.0:{port}"), false),
        (format!("192.0.2.7:{port}"), false),
        (format!("[::]:{port}"), false),
        (format!("0.0.0.0:{}", port + 1), true),
    ] {
        let listen = |at: &str| format!("listen = \"{at}\"");
        rewrite_industry(&repo, &listen(&was), &listen(&now));
        was = now;
        match repo.load() {
            Ok(_) => assert!(good, "{was} is taken"),
            Err(problems) => {
                assert!(!good, "{was}: {problems:#?}");
                let says =
                    format!("workshop listen \"{was}\": port {port} is kept for the annexes");
                assert_eq!(problems.len(), 1, "{problems:#?}");
                assert!(problems[0].contains(&says), "{problems:#?}");
            }
        }
    }
}

#[test]
fn workshop_problems_are_all_listed() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "factories = [\"acme-web\"]",
        "factories = [\"acme-api\"]",
    );
    rewrite_industry(&repo, "pass_minutes = 10", "pass_minutes = 0");
    rewrite_industry(&repo, "model = \"qwen3.8-flash-next\"", "model = \"other\"");
    rewrite_industry(&repo, "pool = \"main\"", "pool = \"nope\"");
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 4, "{problems:#?}");
    for says in [
        "workshop factory \"acme-api\" is not in factories/",
        "workshop pass_minutes 0",
        "workshop model \"other\" is not a model in models.json",
        "workshop pool \"nope\" is not a pool with model servers",
    ] {
        assert!(
            problems.iter().any(|p| p.contains(says)),
            "{says:?} not in {problems:#?}"
        );
    }
}

#[test]
fn workshop_s_other_settings_are_checked() {
    let cases = [
        (
            "listen = \"0.0.0.0:8490\"",
            "listen = \"nowhere\"",
            "workshop listen",
        ),
        (
            "pass_minutes = 10",
            "pass_minutes = 121",
            "workshop pass_minutes 121",
        ),
        (
            "factories = [\"acme-web\"]",
            "factories = []",
            "workshop factories is empty",
        ),
        (
            "factories = [\"acme-web\"]",
            "factories = [\"acme-web\", \"acme-web\"]",
            "named twice",
        ),
        (
            "pool = \"main\"",
            "pool = \"main\"\nextra = 1",
            "unknown field",
        ),
    ];
    for (from, to, says) in cases {
        let repo = workshop_repo();
        rewrite_industry(&repo, from, to);
        refused(&repo, says);
    }
}

#[test]
fn workshop_needs_the_gateway() {
    let repo = Repo::new();
    repo.write("industry.toml", &format!("{INDUSTRY}{WORKSHOP}"));
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}{WORKSHOP_ENV_MORE}"),
    );
    repo.write("factories/acme-web/millwright.env", "MW_ADAPTER=tehas\n");
    refused(&repo, "[workshop] needs a [gateway]");
}

#[test]
fn workshop_factory_leaves_its_mcp_server_to_industry() {
    // tehas reads the switch and the keys from ~/.config/tehas/env, which
    // factory create writes; in instance.env they would be in a repository.
    for (line, name) in [
        ("TEHAS_MCP=1\n", "TEHAS_MCP "),
        ("export TEHAS_MCP=0\n", "TEHAS_MCP "),
        (
            "TEHAS_MCP_KEYS=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n",
            "TEHAS_MCP_KEYS ",
        ),
    ] {
        let repo = workshop_repo();
        repo.write(
            "factories/acme-web/instance.env",
            &format!("{ENV}{WORKSHOP_ENV_MORE}{line}"),
        );
        // Refused for the factory itself, and said once: workshop does not
        // add that it cannot find the factory.
        let problems = repo.load().unwrap_err();
        assert_eq!(problems.len(), 1, "{line:?}: {problems:#?}");
        let p = &problems[0];
        assert!(
            p.starts_with("factories/acme-web/instance.env:")
                && p.contains(name)
                && p.contains("industry sets"),
            "{line:?}: {p}"
        );
    }
}

#[test]
fn a_factory_outside_workshop_may_set_its_mcp_server() {
    let repo = workshop_repo();
    repo.factory("acme-api");
    repo.write(
        "factories/acme-api/instance.env",
        &format!("{ENV}TEHAS_MCP=1\n"),
    );
    repo.load().unwrap();
}

#[test]
fn workshop_factory_needs_millwright_env() {
    let repo = workshop_repo();
    repo.remove("factories/acme-web/millwright.env");
    refused(&repo, "factories/acme-web/millwright.env");
}

#[test]
fn a_workshop_factory_with_a_bad_schedule_is_refused() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/millwright.env",
        "MW_ADAPTER=tehas\nMW_TRIAGE_HOURS=1d\n",
    );
    refused(
        &repo,
        "factories/acme-web/millwright.env: MW_TRIAGE_HOURS \"1d\"",
    );
}

#[test]
fn a_workshop_factory_with_a_bad_pass_max_age_is_refused() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/millwright.env",
        "MW_ADAPTER=tehas\nMW_PASS_MAX_AGE=60\n",
    );
    refused(
        &repo,
        "factories/acme-web/millwright.env: MW_PASS_MAX_AGE \"60\"",
    );
}

#[test]
fn a_workshop_factory_with_a_bad_command_timeout_is_refused() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/millwright.env",
        "MW_ADAPTER=tehas\nMW_COMMAND_TIMEOUT=10m\n",
    );
    refused(
        &repo,
        "factories/acme-web/millwright.env: MW_COMMAND_TIMEOUT \"10m\"",
    );
}

#[test]
fn schedule_defaults_and_pass_from_workshop() {
    use settings::{Schedule, schedule};
    assert_eq!(
        schedule("acme-web", "MW_REPO=acme/acme-web\n", 15).unwrap(),
        Schedule {
            pass_minutes: 15,
            ..Schedule::default()
        }
    );
    assert_eq!(
        schedule("acme-web", "MW_PASS_MINUTES=\nMW_TRIAGE_HOURS=\"\"\n", 10).unwrap(),
        Schedule::default()
    );
}

#[test]
fn schedule_from_millwright_env() {
    use settings::{Schedule, schedule};
    let env = "MW_PASS_MINUTES=5\nMW_IMPROVE_HOURS=\"4\"\nMW_TRIAGE_HOURS=168\n";
    assert_eq!(
        schedule("acme-web", env, 10).unwrap(),
        Schedule {
            pass_minutes: 5,
            improve_hours: 4,
            triage_hours: 168,
        }
    );
    // The pass interval itself, pinned against a public fallback of 30:
    // MW_PASS_MINUTES=2 is a pass every two minutes, 120 seconds, not
    // the fallback's, as the contract's millwright.env bullet says.
    assert_eq!(
        schedule("acme-web", "MW_PASS_MINUTES=2\n", 30)
            .unwrap()
            .pass_minutes,
        2
    );
}

#[test]
fn schedule_fails_closed() {
    use settings::schedule;
    for (var, bad) in [
        ("MW_PASS_MINUTES", "0"),
        ("MW_PASS_MINUTES", "121"),
        ("MW_IMPROVE_HOURS", "3h"),
        ("MW_IMPROVE_HOURS", "06"),
        ("MW_TRIAGE_HOURS", "169"),
        ("MW_TRIAGE_HOURS", "-1"),
        ("MW_IMPROVE_HOURS", "1.5"),
        ("MW_TRIAGE_HOURS", "99999999999"),
    ] {
        let problems = schedule("acme-web", &format!("{var}={bad}\n"), 10).unwrap_err();
        assert_eq!(problems.len(), 1, "{var}={bad}: {problems:?}");
        assert!(
            problems[0].starts_with(&format!("factories/acme-web/millwright.env: {var}")),
            "{problems:?}"
        );
    }
    let problems = schedule("acme-web", "MW_IMPROVE_HOURS=x\nMW_TRIAGE_HOURS=0\n", 10).unwrap_err();
    assert_eq!(problems.len(), 2, "{problems:?}");
}

#[test]
fn millwright_files_are_files_a_factory_may_have() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("factories/acme-web/millwright.env", "MW_ADAPTER=tehas\n");
    repo.write("factories/acme-web/millwright.md", "Notes.\n");
    repo.load().unwrap();
    assert!(
        !settings::FACTORY_FILES.contains(&"millwright.env"),
        "the skill's files are not the instance's: they are never copied to a factory"
    );
}

#[test]
fn a_factory_may_have_a_sandbox_layer() {
    // tehas builds an instance's sandbox.Dockerfile on its sandbox image, so a
    // product that needs a tool there keeps the file with its other settings.
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/sandbox.Dockerfile",
        "ARG TEHAS_BASE\nFROM $TEHAS_BASE\n",
    );
    repo.load().unwrap();
}

#[test]
fn workshop_refuses_a_factory_named_millwright() {
    // Workshop's gateway key is INDUSTRY_GATEWAY_KEY_MILLWRIGHT, the same
    // name a factory called millwright would get.
    let repo = workshop_repo();
    repo.factory("millwright");
    let problems = repo.load().unwrap_err();
    let named: Vec<_> = problems
        .iter()
        .filter(|p| p.contains("millwright's name at the gateway"))
        .collect();
    assert_eq!(named.len(), 1, "{problems:#?}");
}

#[test]
fn workshop_refuses_a_factory_named_after_its_container() {
    let repo = workshop_repo();
    repo.factory("workshop");
    refused(
        &repo,
        "factories/workshop: workshop is the workshop's container",
    );
}

#[test]
fn a_factory_may_be_named_foreman() {
    let repo = workshop_repo();
    repo.factory("foreman");
    repo.load().unwrap();
}

#[test]
fn millwright_and_workshop_refuse_a_factory_named_millwright_once() {
    let repo = millwright_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{WORKSHOP}"));
    repo.factory("millwright");
    let problems = repo.load().unwrap_err();
    let named: Vec<_> = problems
        .iter()
        .filter(|p| p.contains("millwright's name at the gateway"))
        .collect();
    assert_eq!(named.len(), 1, "{problems:#?}");
}

#[test]
fn a_secret_in_millwright_env_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/millwright.env",
        "MW_REPO=acme/web\nMW_GH_TOKEN=ghp_x\n",
    );
    refused(&repo, "millwright.env: MW_GH_TOKEN looks like a secret");
}

#[test]
fn chat_and_industry_are_not_factory_names() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("chat").factory("industry");
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 2, "{problems:#?}");
    assert!(problems.iter().any(|p| p.starts_with("factories/chat:")));
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("factories/industry:"))
    );
    assert_eq!(settings::CHAT_NAME, "chat");
    assert_eq!(settings::INDUSTRY_NAME, "industry");
}

#[test]
fn mcp_key_env_forms_name() {
    assert_eq!(
        settings::mcp_key_env("acme-web"),
        "INDUSTRY_MCP_KEY_ACME_WEB"
    );
}

/// The workshop's secret names before the renames are read by nothing,
/// so nothing refuses them either.
#[test]
fn a_secret_under_an_old_workshop_name_is_not_refused() {
    for old in ["INDUSTRY_FOREMAN_APP_KEY", "INDUSTRY_CHAT_APP_KEY"] {
        assert!(
            settings::refused_secrets(&format!("{old}=secret-a\n")).is_empty(),
            "{old}"
        );
    }
}

#[test]
fn an_mcp_key_is_long_and_of_tehas_s_alphabet() {
    // tehas's own rule for TEHAS_MCP_KEYS: at least 32 of A-Za-z0-9_-.
    assert!(settings::is_mcp_key("abcdefghijklmnopqrstuvwxyzAB_-09"));
    for bad in [
        "",
        "abcdefghijklmnopqrstuvwxyzAB_-0",
        "abcdefghijklmnopqrstuvwxyzAB_-0 9",
        "abcdefghijklmnopqrstuvwxyzAB_-0\"9",
        "abcdefghijklmnopqrstuvwxyzAB_-0$9",
    ] {
        assert!(!settings::is_mcp_key(bad), "{bad:?}");
    }
}

/// workshop_repo with `[millwright]` too, on the same pool. Millwright works
/// acme-api: its login is a user's, workshop's an app's, and a factory names
/// one TEHAS_MILLWRIGHT_LOGIN.
fn workshop_and_millwright_repo() -> Repo {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{text}{}",
            MILLWRIGHT.replace("[\"acme-web\"]", "[\"acme-api\"]")
        ),
    );
    repo.write(
        "models.json",
        r#"{"providers":{"fleet":{"baseUrl":"http://x/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"small-model"},{"id":"qwen3.8-flash-next","contextWindow":262144}]}}}"#,
    );
    repo.factory("acme-api");
    repo.write(
        "factories/acme-api/instance.env",
        &MILLWRIGHT_ENV.replace("acme/web", "acme/api"),
    );
    repo
}

#[test]
fn workshop_and_millwright_load_on_one_pool() {
    let s = workshop_and_millwright_repo().load().unwrap();
    assert_eq!(s.workshop.unwrap().pool, "main");
    assert_eq!(s.millwright.unwrap().pool, "main");
}

#[test]
fn workshop_and_millwright_refuse_two_pools() {
    // Both call the gateway with INDUSTRY_GATEWAY_KEY_MILLWRIGHT, and one key
    // is one caller on one pool: workshop's pool would be ignored.
    let repo = workshop_and_millwright_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let chat_pool = text.find("pool = \"main\"\n").unwrap();
    let mut text = text;
    text.replace_range(chat_pool..chat_pool + 13, "pool = \"slow\"");
    repo.write("industry.toml", &text);
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(
        problems[0].contains("workshop pool \"slow\" is not millwright's pool \"main\""),
        "{problems:#?}"
    );
}

// --- The 1.x concierge, which 2.0 ignores --------------------------------------

/// A 1.0.x `[concierge]`, with its limits, `filed_per_day` among them, and
/// its factories.
const CONCIERGE: &str = r#"
[concierge]
listen = "0.0.0.0:8491"
url = "https://concierge.example.org"
address_header = "cf-connecting-ip"
label = "Ask the concierge"
model = "qwen3.8-flash-next"
pool = "main"

[concierge.limits]
tokens_per_day = 500000
filed_per_day = 5

[concierge.factory.acme-web]
repo = "acme/web"
dashboard = "https://acme-web.example.org"
mcp_url = "https://acme-web.example.org/mcp"

[concierge.factory.acme-site]
repo = "acme/site"
dashboard = "https://acme.example.org"
"#;

const CONCIERGE_NOTE: &str = "industry.toml: [concierge] is ignored, since 2.0 has no concierge; \
    take it out of the settings repository once no host that shares it runs industry 1.0.x";

#[test]
fn a_1_0_concierge_loads_ignored_with_a_note() {
    let repo = Repo::new();
    with_gateway(&repo);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{CONCIERGE}"));
    repo.factory("acme-web");
    let s = repo.load().unwrap();
    assert_eq!(
        s.notes.iter().filter(|n| *n == CONCIERGE_NOTE).count(),
        1,
        "{:#?}",
        s.notes
    );
    assert!(
        !s.notes.iter().any(|n| n.contains("filed_per_day")),
        "one note for the whole table: {:#?}",
        s.notes
    );
    assert!(!s.features().contains(&"concierge"), "{:?}", s.features());
}

#[test]
fn a_malformed_1_0_concierge_loads_too() {
    for table in [
        "\n[concierge]\nlabel = 5\n",
        "\n[concierge]\n",
        "\n[concierge.limits]\nfiled_per_day = 0\n",
    ] {
        let repo = Repo::new();
        repo.write("industry.toml", &format!("{INDUSTRY}{table}"));
        repo.factory("acme-web");
        let s = repo.load().unwrap_or_else(|p| panic!("{table:?}: {p:#?}"));
        assert!(s.notes.iter().any(|n| n == CONCIERGE_NOTE), "{table:?}");
    }
}

// --- The 2.0 ticket wizard, which 2.1 ignores (#2745) -------------------------

/// A 2.0 `[wizard]` with its limits, one of them a value 2.0 refused, so
/// nothing in the table is checked.
const WIZARD_2_0: &str = "\n[wizard]\nlisten = \"0.0.0.0:8492\"\nurl = \"http://wizard.tehas\"\n\
model = \"qwen3.8-flash-next\"\npool = \"main\"\n\n[wizard.limits]\ndrafts_per_person = 0\n";

/// An upgrade from 2.0 keeps the settings repository as it was: its
/// `[wizard]`, `[wizard.limits]` and `[workshop] wizard` load, each with
/// one note that says it is ignored. Deprecated: this tolerance is for
/// removal in v3.0, when the keys are refused as unknown.
#[test]
fn a_2_0_wizard_loads_ignored_with_a_note() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nwizard = true\n",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{WIZARD_2_0}"));
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nwizard = true\n"),
    );
    let s = repo.load().unwrap_or_else(|p| panic!("{p:#?}"));
    let tail = "take it out of the settings repository once no host that shares it runs \
        industry 2.0.x";
    let notes: Vec<String> = s
        .notes
        .iter()
        .filter(|n| n.contains("wizard"))
        .cloned()
        .collect();
    assert_eq!(
        notes,
        [
            format!("industry.toml: [wizard] is ignored, since 2.1 has no ticket wizard; {tail}"),
            format!(
                "industry.toml: [workshop] wizard is ignored, since 2.1 has no ticket wizard; \
                 {tail}"
            ),
            format!(
                "factories/acme-web/factory.toml: [workshop] wizard is ignored, since 2.1 has no \
                 ticket wizard; {tail}"
            ),
        ],
        "{:#?}",
        s.notes
    );
    assert!(!s.features().contains(&"wizard"), "{:?}", s.features());
}

// --- 2.2's remanufacture, which 2.3 ignores (#3127) ---------------------------

/// A host of 2.2 or before keeps its settings repository as it was: a
/// `[remanufacture]` loads with one note, whatever it holds. A depth 2.2
/// refused is no error any more, since nothing of the table is read.
/// Deprecated: this tolerance is for removal in v3.0, when the key is
/// refused as unknown.
#[test]
fn a_2_2_remanufacture_loads_ignored_with_a_note_whatever_it_holds() {
    let note = "factories/acme-web/factory.toml: [remanufacture] is ignored, since 2.3 has no \
                remanufacture; take it out of the settings repository once no host that shares \
                it runs industry 2.2.x";
    let repo = Repo::new();
    repo.factory("acme-web");
    let without = repo.load().unwrap();
    for held in [
        "depth = 2\n",
        "depth = 9\n",
        "depth = \"x\"\n",
        "other = 1\n",
        "",
    ] {
        repo.write(
            "factories/acme-web/factory.toml",
            &format!("{FACTORY}\n[remanufacture]\n{held}"),
        );
        let mut s = repo.load().unwrap_or_else(|p| panic!("{held:?}: {p:#?}"));
        assert_eq!(s.notes, [note], "{held:?}");
        s.notes.clear();
        assert_eq!(s, without, "{held:?}: nothing of it is read");
    }
}

#[test]
fn the_front_reads_its_settings_beside_a_1_0_concierge() {
    let repo = front_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{CONCIERGE}"));
    let f = settings::front(repo.path()).unwrap();
    assert_eq!(f.domain, "example.org");
    assert!(f.factories.contains_key("acme-web"));
}

#[test]
fn no_factory_called_concierge() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("concierge");
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(
        problems[0].starts_with("factories/concierge:")
            && problems[0].contains("the 1.x concierge's name"),
        "{problems:#?}"
    );
}

#[test]
fn mcp_settings_are_refused_in_instance_env() {
    // tehas reads the switch and the keys from ~/.config/tehas/env, which
    // factory create writes; in instance.env they would be in a repository.
    for (line, name) in [
        (
            "TEHAS_MCP_DASHBOARD_KEYS=\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\n",
            "TEHAS_MCP_DASHBOARD_KEYS ",
        ),
        (
            "export TEHAS_MCP_DASHBOARD_KEYS=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
            "TEHAS_MCP_DASHBOARD_KEYS ",
        ),
        ("TEHAS_MCP=0\n", "TEHAS_MCP "),
        (
            "TEHAS_MCP_KEYS=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
            "TEHAS_MCP_KEYS ",
        ),
    ] {
        let repo = workshop_repo();
        repo.write(
            "factories/acme-web/instance.env",
            &format!("{ENV}{WORKSHOP_ENV_MORE}{line}"),
        );
        let problems = repo.load().unwrap_err();
        assert_eq!(problems.len(), 1, "{line:?}: {problems:#?}");
        let p = &problems[0];
        assert!(
            p.starts_with("factories/acme-web/instance.env:") && p.contains(name),
            "{line:?}: {p}"
        );
    }
    assert!(settings::MCP_SETTINGS.contains(&"TEHAS_MCP_DASHBOARD_KEYS"));
}

#[test]
fn a_workshop_factory_leaves_the_dashboard_keys_to_industry_too() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/instance.env",
        &format!(
            "{ENV}{WORKSHOP_ENV_MORE}TEHAS_MCP_DASHBOARD_KEYS=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n"
        ),
    );
    refused(&repo, "TEHAS_MCP_DASHBOARD_KEYS is set");
}

#[test]
fn origins() {
    for good in [
        "https://concierge.example.org",
        "http://concierge.tehas",
        "http://localhost:8491",
        "https://a.example.org:65535",
        "http://192.0.2.1:8491",
    ] {
        assert!(settings::is_origin(good), "{good:?}");
    }
    for bad in [
        "",
        "example.org",
        "ftp://example.org",
        "HTTPS://example.org",
        "https://",
        "https://:443",
        "https://example.org/",
        "https://example.org/path",
        "https://example.org?x=1",
        "https://example.org#top",
        "https://me@example.org",
        "https://me:pw@example.org",
        "https://example.org:",
        "https://example.org:0",
        "https://example.org:65536",
        "https://example.org:0443",
        "https://example.org:+443",
        "https://example.org:http",
        "https://Example.org",
        "https://exa mple.org",
        "https://example.org.",
        "https://.example.org",
        "https://*.example.org",
        "https://[::1]:8491",
        "https://example.org\n",
        "https://example.org; script-src *",
    ] {
        assert!(!settings::is_origin(bad), "{bad:?}");
    }
}

// --- The archive ------------------------------------------------------------

const ARCHIVE: &str = "\n[archive]\ndir = \"/var/lib/industry/archive\"\n";

/// A file without `[archive]` loads, and gives no archive.
#[test]
fn archive_is_optional() {
    let repo = Repo::new();
    repo.factory("acme-web");
    assert_eq!(repo.load().unwrap().archive, None);
}

/// An absolute `dir` loads unchanged.
#[test]
fn archive_loads_an_absolute_dir() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", &format!("{INDUSTRY}{ARCHIVE}"));
    assert_eq!(
        repo.load().unwrap().archive,
        Some(settings::view::ArchiveSection {
            dir: PathBuf::from("/var/lib/industry/archive")
        })
    );
}

/// A relative `dir` is a problem of the file, said as `millwright tickets` is
/// (`is not an absolute path`).
#[test]
fn archive_refuses_a_relative_dir() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[archive]\ndir = \"archive\"\n"),
    );
    refused(
        &repo,
        "industry.toml: archive dir \"archive\" is not an absolute path",
    );
}

/// `deny_unknown_fields`: a key the section does not have is refused, and is
/// the only thing the file is wrong about. The wording is serde's, naming both
/// the key and the one the section has.
#[test]
fn archive_refuses_an_unknown_field() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", &format!("{INDUSTRY}{ARCHIVE}keep = 30\n"));
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(
        problems[0].contains("unknown field `keep`"),
        "{problems:#?}"
    );
}

/// `dir` is a path string and a required key: anything else is refused, with
/// serde's wording since there is nothing of ours to say here.
#[test]
fn archive_refuses_a_dir_that_is_not_a_path() {
    for (key, says) in [
        ("dir = 30\n", "invalid type"),
        ("dir = [\"/srv/a\"]\n", "invalid type"),
        ("", "missing field `dir`"),
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("industry.toml", &format!("{INDUSTRY}\n[archive]\n{key}"));
        refused(&repo, says);
    }
}

/// The fail-closed arm: a `dir` that is not absolute is a problem, and is
/// listed with the rest of the file's rather than the section loading as none
/// (AGENTS.md rule 2).
#[test]
fn archive_problems_are_all_listed() {
    let repo = millwright_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[archive]\ndir = \"archive\"\n"),
    );
    let problems = repo.load().unwrap_err();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("archive dir \"archive\" is not an absolute path")),
        "{problems:#?}"
    );
    let clean = millwright_repo();
    let clean_problems = clean.load().err().unwrap_or_default();
    assert_eq!(
        problems.len(),
        clean_problems.len() + 1,
        "the archive's own problem, and no other: {problems:#?}"
    );
}

/// The commented `[archive]` of `example/industry.toml` loads once uncommented:
/// the header, `dir`, and nothing else.
#[test]
fn the_examples_commented_archive_loads() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let read = |f: &str| std::fs::read_to_string(example.join(f)).unwrap();
    let text = example_with_section(&example_with_servers(&read("industry.toml")), "[archive]");
    let repo = Repo::new();
    repo.write("industry.toml", &text);
    repo.write("models.json", &read("models.json"));
    repo.write(
        "factories/acme-web/factory.toml",
        &read("factories/acme-web/factory.toml"),
    );
    repo.write(
        "factories/acme-web/instance.env",
        &read("factories/acme-web/instance.env"),
    );
    testing::give_example_listener_cert(repo.path(), settings::adapter_cert_set);
    let a = repo.load().unwrap().archive.unwrap();
    assert_eq!(a.dir, PathBuf::from("/var/lib/industry/archive"));
}

#[test]
fn the_examples_commented_skills_load() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let read = |f: &str| std::fs::read_to_string(example.join(f)).unwrap();
    let text = example_with_section(&example_with_servers(&read("industry.toml")), "[[skills]]");
    let repo = Repo::new();
    repo.write("industry.toml", &text);
    repo.write("models.json", &read("models.json"));
    repo.write(
        "factories/acme-web/factory.toml",
        &read("factories/acme-web/factory.toml"),
    );
    repo.write(
        "factories/acme-web/instance.env",
        &read("factories/acme-web/instance.env"),
    );
    testing::give_example_listener_cert(repo.path(), settings::adapter_cert_set);
    let s = repo.load().unwrap();
    assert_eq!(
        s.skills,
        vec![settings::SkillRepo {
            repo: "acme/skills".to_owned(),
            git_ref: "v1.0.0".to_owned(),
            path: Some("skills".to_owned()),
        }]
    );
}

// --- Skills from other repositories ---------------------------------------------

fn with_skills(repo: &Repo, entry: &str) {
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}\n[[skills]]\n{entry}"));
}

const COMMIT: &str = "3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b";

#[test]
fn without_skills_the_industry_has_the_releases_only() {
    let repo = Repo::new();
    assert!(repo.load().unwrap().skills.is_empty());
}

#[test]
fn skills_from_a_tag_and_a_commit_load_in_order() {
    let repo = Repo::new();
    with_skills(
        &repo,
        "repo = \"acme/skills\"\nref = \"v1.2.0\"\npath = \"skills\"\n",
    );
    with_skills(
        &repo,
        &format!("repo = \"other/more\"\nref = \"{COMMIT}\"\n"),
    );
    let s = repo.load().unwrap();
    assert_eq!(
        s.skills,
        vec![
            settings::SkillRepo {
                repo: "acme/skills".to_owned(),
                git_ref: "v1.2.0".to_owned(),
                path: Some("skills".to_owned()),
            },
            settings::SkillRepo {
                repo: "other/more".to_owned(),
                git_ref: COMMIT.to_owned(),
                path: None,
            },
        ]
    );
    assert!(!s.skills[0].pinned_by_commit());
    assert!(s.skills[1].pinned_by_commit());
}

#[test]
fn a_skills_ref_that_is_a_branch_is_refused() {
    for branch in ["main", "master", "HEAD", "refs/heads/v1"] {
        let repo = Repo::new();
        with_skills(
            &repo,
            &format!("repo = \"acme/skills\"\nref = \"{branch}\"\n"),
        );
        refused(&repo, &format!("ref {branch:?} is a branch"));
    }
}

#[test]
fn a_short_commit_is_refused_as_a_skills_ref() {
    let repo = Repo::new();
    with_skills(&repo, "repo = \"acme/skills\"\nref = \"3f2a9c1\"\n");
    refused(&repo, "ref \"3f2a9c1\" is not a full commit");
}

#[test]
fn a_skills_ref_that_cannot_be_a_tag_is_refused() {
    for bad in ["", "v1..2", "-v1", "v 1", "refs/tags/v1"] {
        let repo = Repo::new();
        with_skills(&repo, &format!("repo = \"acme/skills\"\nref = \"{bad}\"\n"));
        refused(&repo, "is neither a tag nor a full 40-character commit");
    }
}

#[test]
fn the_same_skills_repo_twice_is_refused() {
    let repo = Repo::new();
    with_skills(&repo, "repo = \"acme/skills\"\nref = \"v1.0.0\"\n");
    with_skills(&repo, "repo = \"Acme/Skills\"\nref = \"v2.0.0\"\n");
    refused(&repo, "industry.toml: skills \"Acme/Skills\": twice");
}

#[test]
fn a_skills_repo_that_is_not_owner_and_name_is_refused() {
    let repo = Repo::new();
    with_skills(
        &repo,
        "repo = \"https://github.com/acme/skills\"\nref = \"v1.0.0\"\n",
    );
    refused(&repo, "repo is not owner/name");
}

#[test]
fn a_skills_path_outside_the_repository_is_refused() {
    for bad in ["../up", "/abs", "a/./b"] {
        let repo = Repo::new();
        with_skills(
            &repo,
            &format!("repo = \"acme/skills\"\nref = \"v1.0.0\"\npath = \"{bad}\"\n"),
        );
        refused(&repo, "is not a plain relative path");
    }
}

#[test]
fn an_unknown_skills_key_is_refused() {
    let repo = Repo::new();
    with_skills(
        &repo,
        "repo = \"acme/skills\"\nref = \"v1.0.0\"\nbranch = \"main\"\n",
    );
    assert!(repo.load().is_err());
}

#[test]
fn the_installed_skills_record_reads_back_and_drops_what_is_half_there() {
    let good = settings::InstalledSkillRepo {
        repo: "acme/skills".to_owned(),
        commit: COMMIT.to_owned(),
        git_ref: "v1.2.0".to_owned(),
        skills: vec!["deploy".to_owned(), "review".to_owned()],
    };
    let text = settings::skill_repos_text(std::slice::from_ref(&good));
    assert_eq!(settings::installed_skill_repos(&text), vec![good]);
    let bad = "acme/skills 3f2a9c1 v1 deploy\n\
               acme/skills\n\
               notarepo 3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b v1 deploy\n\
               acme/more 3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b main deploy\n\
               acme/more 3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b v1 ../up\n\
               acme/more 3f2a9c1d0b8e7f6a5c4d3e2f1a0b9c8d7e6f5a4b v1 COMMIT\n";
    assert!(settings::installed_skill_repos(bad).is_empty());
}

// --- People who call the gateway from their own machines ------------------------

fn with_developer(repo: &Repo, entry: &str) {
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}\n[[developer]]\n{entry}"));
}

#[test]
fn a_developer_loads() {
    let repo = Repo::new();
    repo.factory("acme-web");
    with_developer(
        &repo,
        "name = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\n",
    );
    let s = repo.load().unwrap();
    assert_eq!(
        s.developers["alice"],
        settings::Developer {
            name: "alice".to_owned(),
            project: "acme-web".to_owned(),
            pool: "main".to_owned(),
        }
    );
    assert_eq!(
        settings::developer_key_env("alice"),
        "INDUSTRY_GATEWAY_KEY_DEV_ALICE"
    );
}

#[test]
fn developers_are_optional() {
    let repo = Repo::new();
    repo.factory("acme-web");
    assert!(repo.load().unwrap().developers.is_empty());
}

#[test]
fn a_developer_is_checked() {
    for (entry, says) in [
        (
            "name = \"Jules\"\nproject = \"acme-web\"\npool = \"main\"\n",
            "not a name",
        ),
        (
            "name = \"alice\"\nproject = \"acme-nope\"\npool = \"main\"\n",
            "is not a factory",
        ),
        (
            "name = \"alice\"\nproject = \"acme-web\"\npool = \"nope\"\n",
            "no pool",
        ),
        (
            "name = \"acme-web\"\nproject = \"acme-web\"\npool = \"main\"\n",
            "a factory's name",
        ),
        (
            "name = \"millwright\"\nproject = \"acme-web\"\npool = \"main\"\n",
            "industry's own names",
        ),
        (
            "name = \"gateway\"\nproject = \"acme-web\"\npool = \"main\"\n",
            "industry's own names",
        ),
        (
            "name = \"alice\"\nproject = \"acme-web\"\n",
            "missing field",
        ),
        (
            "name = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\nkey = \"x\"\n",
            "unknown field",
        ),
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        with_developer(&repo, entry);
        refused(&repo, says);
    }
}

#[test]
fn a_developer_is_named_once() {
    let repo = Repo::new();
    repo.factory("acme-web");
    with_developer(
        &repo,
        "name = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\n",
    );
    with_developer(
        &repo,
        "name = \"alice\"\nproject = \"acme-web\"\npool = \"slow\"\n",
    );
    refused(&repo, "twice");
}

#[test]
fn a_developer_whose_key_would_be_a_factorys_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("dev-alice");
    with_developer(
        &repo,
        "name = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\n",
    );
    refused(&repo, "its key would be factory dev-alice's");
}

/// Millwright's key is INDUSTRY_GATEWAY_KEY_MILLWRIGHT with or without a
/// [millwright] section: a factory of that name would hold it the day the
/// section is added (#1169).
#[test]
fn no_factory_may_be_called_millwright_even_without_millwright() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("millwright");
    refused(&repo, "millwright is millwright's name at the gateway");
}

/// A factory `mcp-caller` would be handed INDUSTRY_GATEWAY_KEY_MCP_CALLER,
/// the caller key of 1.0's MCP server, which `industry upgrade` unsets: the
/// upgrade would delete that factory's key (#1169, #1171).
#[test]
fn no_factory_may_take_a_name_whose_key_the_upgrade_unsets() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("mcp-caller");
    refused(
        &repo,
        "factories/mcp-caller: its gateway key would be INDUSTRY_GATEWAY_KEY_MCP_CALLER, \
         a name industry upgrade unsets",
    );
}

#[test]
fn the_reserved_factory_names_are_refused_whatever_the_settings_hold() {
    for name in [
        "chat",
        "industry",
        "concierge",
        "gateway",
        "wizard",
        "obeya",
        "sandbox",
        "millwright",
        "mcp-caller",
    ] {
        assert!(
            settings::reserved_factory_name(name).is_some(),
            "{name} is reserved"
        );
    }
    for name in [
        "acme-web",
        "dev-alice",
        "mcp",
        "caller",
        "millwright-2",
        "engineer",
    ] {
        assert_eq!(settings::reserved_factory_name(name), None, "{name}");
    }
}

/// The settings with a developer beside a factory whose key it would share
/// are refused once for the developer, not again by the clash check.
#[test]
fn a_clash_the_developer_check_refuses_is_said_once() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("dev-alice");
    with_developer(
        &repo,
        "name = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\n",
    );
    let problems = repo.load().unwrap_err();
    let said: Vec<_> = problems
        .iter()
        .filter(|p| p.contains("DEV_ALICE") || p.contains("dev-alice's"))
        .collect();
    assert_eq!(said.len(), 1, "{problems:#?}");
}

/// Each annex of the registry has a view site, `<annex>-view`, where the
/// workshop serves its embedded plugin files (#2528): no factory may take
/// that name, said in the sentence every other site name of industry's is
/// refused with, and the load refuses such a factory alike.
#[test]
fn no_factory_may_take_an_annex_view_name() {
    use settings::view::annex::{Registry, VIEW_LABEL};
    assert_eq!(VIEW_LABEL, "-view");
    for entry in Registry::default().iter() {
        let name = format!("{}{VIEW_LABEL}", entry.name);
        assert_eq!(
            settings::reserved_factory_name(&name),
            Some(format!(
                "{name}.<domain> is industry's own name; pick another project name"
            )),
            "{name}"
        );
        let repo = Repo::new();
        repo.factory(&name);
        refused(&repo, &format!("{name}.<domain> is industry's own name"));
    }
    // Only the registry's annexes: another name of the same shape is a
    // factory's to take.
    assert_eq!(settings::reserved_factory_name("acme-view"), None);
}

#[test]
fn no_factory_may_be_called_obeya() {
    let repo = Repo::new();
    repo.factory("obeya");
    refused(&repo, "obeya.<domain> is industry's own name");
}

/// The 2.0 ticket wizard's container may still be on a host upgraded from
/// 2.0, so its name stays held. Deprecated: for removal in v3.0 (#2745).
#[test]
fn no_factory_may_be_called_wizard() {
    let repo = Repo::new();
    repo.factory("wizard");
    refused(
        &repo,
        "wizard was the 2.0 ticket wizard's name, and its container may still hold it",
    );
}

#[test]
fn no_factory_may_be_called_gateway() {
    let repo = Repo::new();
    repo.factory("gateway");
    refused(&repo, "industry's own name");
}

#[test]
fn the_endpoints_are_listed_only_with_a_url_and_a_person() {
    let repo = workshop_repo();
    assert!(
        settings::view::endpoints(&repo.load().unwrap()).is_empty(),
        "no person"
    );
    with_developer(
        &repo,
        "name = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\n",
    );
    assert!(
        settings::view::endpoints(&repo.load().unwrap()).is_empty(),
        "no [workshop] url"
    );
    rewrite_industry(
        &repo,
        "model = \"qwen3.8-flash-next\"\n",
        "model = \"qwen3.8-flash-next\"\nurl = \"http://industry.tehas\"\n",
    );
    let e = settings::view::endpoints(&repo.load().unwrap());
    assert_eq!(e.len(), 2, "each pool with a server: {e:?}");
    assert_eq!(
        e[0],
        settings::view::Endpoint {
            pool: "main".to_owned(),
            url: "http://gateway.tehas/main/v1".to_owned(),
            models: vec!["qwen3.8-flash-next".to_owned()],
        }
    );
}

// --- Ticket state: `tickets` (spec 2026-11-05-ticket-state.md) ---------------

#[test]
fn tickets_default_to_labels() {
    let s = workshop_repo().load().unwrap();
    assert_eq!(
        s.workshop.as_ref().unwrap().tickets,
        settings::Tickets::Labels
    );
    assert_eq!(s.tickets("acme-web"), settings::Tickets::Labels);
}

#[test]
fn tickets_without_workshop_are_labels() {
    let repo = Repo::new();
    repo.factory("acme-web");
    assert_eq!(
        repo.load().unwrap().tickets("acme-web"),
        settings::Tickets::Labels
    );
}

#[test]
fn industry_sets_tickets_for_every_factory() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\ntickets = \"managed\"\n",
    );
    let s = repo.load().unwrap();
    assert_eq!(s.tickets("acme-web"), settings::Tickets::Managed);
}

#[test]
fn a_factory_overrides_industry() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\ntickets = \"managed\"\n",
    );
    repo.factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\ntickets = \"labels\"\n"),
    );
    let s = repo.load().unwrap();
    assert_eq!(s.tickets("acme-web"), settings::Tickets::Labels);
    assert_eq!(s.tickets("acme-api"), settings::Tickets::Managed);
}

#[test]
fn a_factory_can_be_managed_alone() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\ntickets = \"managed\"\n"),
    );
    assert_eq!(
        repo.load().unwrap().tickets("acme-web"),
        settings::Tickets::Managed
    );
}

#[test]
fn a_bad_tickets_value_stops_loading() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\ntickets = \"auto\"\n",
    );
    refused(
        &repo,
        "industry.toml: workshop tickets \"auto\" is not labels or managed",
    );
}

#[test]
fn a_bad_factory_tickets_value_stops_loading() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\ntickets = \"Managed\"\n"),
    );
    refused(
        &repo,
        "factory.toml: workshop tickets \"Managed\" is not labels or managed",
    );
}

#[test]
fn a_factory_workshop_table_takes_only_tickets() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\npass_minutes = 5\n"),
    );
    refused(&repo, "factory.toml");
}

// --- Who keeps the milestones (spec 2026-11-12-release-target.md) ---------

#[test]
fn milestones_default_to_what_each_factory_did_before_the_key() {
    let repo = workshop_repo();
    repo.factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\ntickets = \"managed\"\n"),
    );
    let s = repo.load().unwrap();
    // Managed tickets: industry keeps the milestones, as it always did.
    assert_eq!(s.milestones("acme-web"), settings::Milestones::Industry);
    // Tickets by labels had no milestones pass: none.
    assert_eq!(s.milestones("acme-api"), settings::Milestones::None);
    assert_eq!(s.factories["acme-web"].milestones, None);
}

#[test]
fn a_factory_sets_who_keeps_its_milestones() {
    for (value, want) in [
        ("industry", settings::Milestones::Industry),
        ("hand", settings::Milestones::Hand),
        ("none", settings::Milestones::None),
    ] {
        let repo = workshop_repo();
        repo.write(
            "factories/acme-web/factory.toml",
            &format!("{FACTORY}\n[workshop]\ntickets = \"managed\"\nmilestones = \"{value}\"\n"),
        );
        assert_eq!(repo.load().unwrap().milestones("acme-web"), want, "{value}");
    }
    // By hand needs no managed tickets: the queue ranks by them all the same.
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nmilestones = \"hand\"\n"),
    );
    assert_eq!(
        repo.load().unwrap().milestones("acme-web"),
        settings::Milestones::Hand
    );
}

#[test]
fn a_bad_milestones_value_stops_loading_and_names_the_fix() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\ntickets = \"managed\"\nmilestones = \"obeya\"\n"),
    );
    refused(
        &repo,
        "factory.toml: workshop milestones \"obeya\" is not none, industry or hand; take it out to keep the default",
    );
}

#[test]
fn milestones_kept_by_industry_need_managed_tickets() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nmilestones = \"industry\"\n"),
    );
    refused(
        &repo,
        "factories/acme-web/factory.toml: workshop milestones \"industry\" needs workshop tickets \"managed\"",
    );
    // Managed by industry.toml's default is managed enough.
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\ntickets = \"managed\"\n",
    );
    assert_eq!(
        repo.load().unwrap().milestones("acme-web"),
        settings::Milestones::Industry
    );
}

// --- Obeya: annex `obeya` (tehas-obeya's spec 2026-11-18-obeya.md, #2263) ----

/// Obeya's entry: the registry's url and listen, then its plant table, last
/// so a test can add a plant key at the end.
const OBEYA: &str = "\n[annex.obeya]\nurl = \"http://obeya.tehas\"\nlisten = \"0.0.0.0:8493\"\n\
\n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n";

/// 2.0's `[obeya]`, the same settings under the name 2.1 refuses.
const OBEYA_2_0: &str = "\n[obeya]\nlisten = \"0.0.0.0:8493\"\nurl = \"http://obeya.tehas\"\n\
model = \"qwen3.8-flash-next\"\npool = \"main\"\n";

/// The sentence that refuses 2.0's section, naming the guide a host on
/// 2.0 follows (#2335).
const OBEYA_2_0_SAYS: &str = "industry.toml: [obeya] is not read since 2.1: write it as \
[annex.obeya]; a host on 2.0 takes Obeya out before the upgrade, and where people use \
Obeya takes the guide's steps 1 to 5 in one go, pinning Obeya v2.0.0 or later \
(deploy/README.md, \"Obeya from 2.0\")";

/// The sentence that refuses 2.0's flag in industry.toml. It names its own
/// file in the false case, so its `delete it` is never read as advice for
/// a factory's line, which is a different thing (#2443).
const FLAG_2_0_SAYS: &str = "industry.toml: [workshop] obeya is not read since 2.1: \
where it was true, write annexes = [\"obeya\"]; where it was false, delete it from \
industry.toml; a host on 2.0 takes it out before the upgrade \
(deploy/README.md, \"Obeya from 2.0\")";

/// The sentence that refuses 2.0's flag in acme-web's factory.toml: there
/// a false flag is an empty list, as a factory with no list takes
/// industry.toml's.
const FACTORY_FLAG_2_0_SAYS: &str = "factories/acme-web/factory.toml: [workshop] obeya is \
not read since 2.1: where it was true, write annexes = [\"obeya\"]; where it was false, \
write annexes = [], as without a list the factory takes industry.toml's; a host on 2.0 \
takes it out before the upgrade (deploy/README.md, \"Obeya from 2.0\")";

/// The same sentence for the fixtures' acme-api, whose flag is false
/// (`on-2.0` and `off` of "Obeya from 2.0").
const HOP_FACTORY_FLAG_2_0_SAYS: &str = "factories/acme-api/factory.toml: [workshop] obeya \
is not read since 2.1: where it was true, write annexes = [\"obeya\"]; where it was false, \
write annexes = [], as without a list the factory takes industry.toml's; a host on 2.0 \
takes it out before the upgrade (deploy/README.md, \"Obeya from 2.0\")";

/// `workshop_repo` with `[annex.obeya]` and Obeya on for every factory.
fn obeya_repo() -> Repo {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nannexes = [\"obeya\"]\n",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{OBEYA}"));
    repo
}

#[test]
fn obeya_is_off_when_unset() {
    let s = workshop_repo().load().unwrap();
    assert!(!s.obeya("acme-web"));
    assert!(!s.obeya_on());
    assert!(!s.features().contains(&"obeya"));
    assert_eq!(Obeya::of(&s), None);
    let repo = Repo::new();
    repo.factory("acme-web");
    assert!(!repo.load().unwrap().obeya("acme-web"));
}

#[test]
fn obeya_loads_with_the_defaults() {
    let s = obeya_repo().load().unwrap();
    assert!(s.obeya("acme-web"));
    assert!(s.obeya_on());
    assert!(s.features().contains(&"obeya"));
    assert_eq!(
        Obeya::of(&s).unwrap().section,
        ObeyaSection {
            listen: "0.0.0.0:8493".parse().unwrap(),
            url: "http://obeya.tehas".to_owned(),
            model: "qwen3.8-flash-next".to_owned(),
            pool: "main".to_owned(),
            limits: annex::Limits {
                messages_per_10_minutes: 30,
                tokens_per_person_per_day: 2_000_000,
            },
            attachments: false,
            memory: Memory::Local,
            release: None,
        }
    );
    // The entry is the registry's too, with the same url and listen.
    let a = annex::registered(&s, "obeya").unwrap();
    assert_eq!(a.url, "http://obeya.tehas");
    assert_eq!(a.listen, Some("0.0.0.0:8493".parse().unwrap()));
}

/// 2.0's section is refused before anything is read, with the one sentence
/// that says what to write; its `.limits` and `.release` are inside it and
/// add nothing. The load reads no part of it, so no other problem is said.
#[test]
fn the_2_0_obeya_section_is_refused_with_its_new_name() {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{text}{OBEYA_2_0}\n[obeya.limits]\nmessages_per_10_minutes = 12\n\
             \n[obeya.release]\ntag = \"v1.0.0\"\nkey = \"obeya-minisign.pub\"\n"
        ),
    );
    let problems = repo.load().unwrap_err();
    assert_eq!(problems, [OBEYA_2_0_SAYS]);
}

/// No path reads 2.0's section, not as a fallback and not beside the new
/// entry: a file with both is refused for the old one, though the new one
/// alone loads.
#[test]
fn the_2_0_obeya_section_is_refused_beside_the_annex_entry() {
    let repo = obeya_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{OBEYA_2_0}"));
    let problems = repo.load().unwrap_err();
    assert_eq!(problems, [OBEYA_2_0_SAYS]);
    repo.write("industry.toml", &text);
    assert!(repo.load().unwrap().obeya_on());
}

/// 2.0's per-factory switch is refused in industry.toml, whatever its value,
/// with the list to write in its place.
#[test]
fn the_2_0_workshop_obeya_flag_is_refused_in_industry_toml() {
    for value in ["true", "false", "\"yes\""] {
        let repo = obeya_repo();
        rewrite_industry(
            &repo,
            "pass_minutes = 10\n",
            &format!("pass_minutes = 10\nobeya = {value}\n"),
        );
        let problems = repo.load().unwrap_err();
        assert_eq!(problems, [FLAG_2_0_SAYS]);
    }
}

/// The same switch in a factory's own `[workshop]` refuses that factory,
/// naming its file.
#[test]
fn the_2_0_workshop_obeya_flag_is_refused_in_a_factory_toml() {
    for value in ["true", "false"] {
        let repo = obeya_repo();
        repo.write(
            "factories/acme-web/factory.toml",
            &format!("{FACTORY}\n[workshop]\nobeya = {value}\n"),
        );
        let problems = repo.load().unwrap_err();
        assert_eq!(problems, [FACTORY_FLAG_2_0_SAYS]);
        let s = settings::load_each(repo.path()).unwrap();
        assert!(s.refused.contains_key("acme-web"), "{:?}", s.refused);
    }
}

/// One run names every 2.0 Obeya line, in industry.toml and in each
/// factory.toml (#2443): the check reads the factories even when
/// industry.toml still holds 2.0's names, so the operator takes them all
/// out before running the check again, as `industry help` promises that
/// every problem is listed. The sentences come in file order: the two of
/// industry.toml, then each factory's in name order.
#[test]
fn one_run_names_the_2_0_obeya_lines_of_every_file() {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{OBEYA_2_0}"));
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nobeya = true\n",
    );
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nobeya = false\n"),
    );
    let problems = repo.load().unwrap_err();
    assert_eq!(
        problems,
        [OBEYA_2_0_SAYS, FLAG_2_0_SAYS, FACTORY_FLAG_2_0_SAYS]
    );
}

/// The view holds what Obeya's container reads beside its section: the
/// factories it is on for, the workshop, the gateway, the image, the bridge
/// and the app.
#[test]
fn obeyas_view_holds_what_its_container_reads() {
    let repo = obeya_repo();
    repo.factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nannexes = []\n"),
    );
    let s = repo.load().unwrap();
    let o = Obeya::of(&s).unwrap();
    assert_eq!(o.factories, ["acme-api"]);
    assert_eq!(
        o.workshop,
        Some(Workshop {
            url: None,
            port: 8490
        })
    );
    assert_eq!(
        o.gateway.as_ref().map(|g| g.url.as_str()),
        Some("http://192.0.2.1:8480")
    );
    let Backend::Incus { image, .. } = &s.backend;
    assert_eq!(&o.image, image);
    assert_eq!(o.bridge(), Ok(settings::bridge::bridge(&s).unwrap().0));
}

/// The workshop and Obeya each run in a port-isolated container, and
/// isolated ports on the bridge cannot reach each other: the workshop asks
/// through Caddy on the bridge's own address, never at Obeya's (.252).
#[test]
fn obeyas_door_is_caddy_on_the_bridge_never_obeyas_container() {
    let s = obeya_repo().load().unwrap();
    let door = settings::bridge::obeya_door(&s).unwrap();
    assert_eq!(door, "192.0.2.1:80".parse().unwrap());
    let (bridge, _) = settings::bridge::bridge(&s).unwrap();
    assert_ne!(door.ip(), settings::bridge::obeya_address(bridge));
    // The tree before `obeya_repo` adds Obeya has no door.
    let s = workshop_repo().load().unwrap();
    let why = settings::bridge::obeya_door(&s).unwrap_err();
    assert!(why.contains("no [annex.obeya]"), "{why}");
}

#[test]
fn obeya_serializes_as_its_config_names_it() {
    let o = Obeya::of(&obeya_repo().load().unwrap()).unwrap().section;
    let v = serde_json::to_value(&o).unwrap();
    assert_eq!(v["listen"], "0.0.0.0:8493");
    assert_eq!(v["memory"], "local");
    assert_eq!(v["attachments"], false);
    assert_eq!(v["limits"]["messages_per_10_minutes"], 30);
    let back: ObeyaSection = serde_json::from_value(v).unwrap();
    assert_eq!(back, o);
}

/// The section 2.0's `[obeya]` gave and the one the annex entry gives are
/// one value: the same settings under the new names load to what the old
/// names loaded to, so Obeya's `config.json` does not change. The old
/// value is written out here, as the 2.0 load built it.
#[test]
fn the_annex_entry_loads_to_the_section_2_0_loaded() {
    let repo = obeya_repo();
    repo.write(
        "obeya-minisign.pub",
        "a placeholder; settings only see the file is there\n",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{text}attachments = true\nmemory = \"vipune\"\n\
             \n[annex.obeya.limits]\nmessages_per_10_minutes = 12\ntokens_per_person_per_day = 9\n\
             \n[annex.obeya.release]\ntag = \"v1.1.0-beta.1\"\nkey = \"obeya-minisign.pub\"\n"
        ),
    );
    let o = Obeya::of(&repo.load().unwrap()).unwrap().section;
    assert_eq!(
        o,
        ObeyaSection {
            listen: "0.0.0.0:8493".parse().unwrap(),
            url: "http://obeya.tehas".to_owned(),
            model: "qwen3.8-flash-next".to_owned(),
            pool: "main".to_owned(),
            limits: annex::Limits {
                messages_per_10_minutes: 12,
                tokens_per_person_per_day: 9,
            },
            attachments: true,
            memory: Memory::Vipune,
            release: Some(annex::Release {
                tag: "v1.1.0-beta.1".to_owned(),
                key: "obeya-minisign.pub".to_owned(),
            }),
        }
    );
    assert_eq!(
        serde_json::to_string(&o).unwrap(),
        "{\"listen\":\"0.0.0.0:8493\",\"url\":\"http://obeya.tehas\",\
         \"model\":\"qwen3.8-flash-next\",\"pool\":\"main\",\
         \"limits\":{\"messages_per_10_minutes\":12,\"tokens_per_person_per_day\":9},\
         \"attachments\":true,\"memory\":\"vipune\"}"
    );
}

// --- Obeya from 2.0: the states of the guide (#2335) --------------------------

/// One state of deploy/README.md, "Obeya from 2.0", as a settings
/// repository: `on-2.0` a 2.0 host with Obeya on (acme-web from
/// industry.toml's flag, acme-api off by its own), `out` as the guide's
/// step 1 leaves it, `on-2.1` after the guide's step 2, and
/// `off` a 2.0 host with Obeya off everywhere and `[obeya]` kept. The
/// gate's hop step holds the same trees to the released 2.0 program.
fn hop(state: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/obeya-from-2.0")
        .join(state)
}

/// A 2.0 host with Obeya on, and one with Obeya off and `[obeya]` kept:
/// 2.1 refuses both with the sentences that name the guide, so a tree
/// that still holds 2.0's names is told where to read whenever 2.1 is
/// given it. The two files' lines are named in the one run
/// (#2443): acme-api holds its own 2.0 flag in both states, and its
/// sentence comes beside the others.
#[test]
fn obeya_from_2_0_is_refused_until_its_names_are_out() {
    for state in ["on-2.0", "off"] {
        let problems = load(&hop(state)).unwrap_err().0;
        assert_eq!(
            problems,
            [OBEYA_2_0_SAYS, FLAG_2_0_SAYS, HOP_FACTORY_FLAG_2_0_SAYS],
            "{state}"
        );
        for p in &problems {
            assert!(p.ends_with("(deploy/README.md, \"Obeya from 2.0\")"), "{p}");
        }
    }
    // A factory's own flag names the guide too, once industry.toml loads.
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nobeya = false\n"),
    );
    assert_eq!(repo.load().unwrap_err(), [FACTORY_FLAG_2_0_SAYS]);
}

/// The headings of deploy/README.md, without their marks.
fn deploy_headings() -> Vec<String> {
    let readme = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/README.md");
    std::fs::read_to_string(&readme)
        .unwrap()
        .lines()
        .filter_map(|l| l.strip_prefix('#'))
        .map(|l| l.trim_start_matches('#').trim().to_owned())
        .collect()
}

/// Each refusal of a 2.0 name sends a host to a heading deploy/README.md
/// has: a guide renamed or moved fails here, not on a host that follows
/// the sentence.
#[test]
fn the_refusals_name_a_heading_of_the_deploy_guide() {
    let headings = deploy_headings();
    let mut said = load(&hop("on-2.0")).unwrap_err().0;
    said.push(FACTORY_FLAG_2_0_SAYS.to_owned());
    for s in &said {
        let (_, named) = s
            .rsplit_once("(deploy/README.md, \"")
            .unwrap_or_else(|| panic!("names no guide: {s}"));
        let named = named.strip_suffix("\")").unwrap();
        assert!(headings.iter().any(|h| h == named), "no heading {named:?}");
    }
}

/// The form the guide's step 1 leaves, with 2.0's names taken out by
/// hand: 2.1 loads the settings as they are, Obeya off, no annex listed
/// for any factory. So the copy 2.0's program hands over passes the new
/// release's check, and a rollback to 2.0 reads the checkout too.
#[test]
fn obeya_taken_out_loads_with_obeya_off() {
    let s = load(&hop("out")).unwrap_or_else(|p| panic!("{p}"));
    assert!(!s.obeya_on());
    assert_eq!(Obeya::of(&s), None);
    for f in ["acme-web", "acme-api"] {
        assert!(annex::listed(&s, f).is_empty(), "{f}");
        assert!(!s.obeya(f), "{f}");
    }
}

/// After the guide's step 2, 2.1's names give Obeya what 2.0's meant on the
/// same host:
/// the section, written out here as 2.0 loaded it, and acme-web alone,
/// as acme-api's `obeya = false` became `annexes = []`.
#[test]
fn obeya_in_2_1_names_is_what_2_0_meant() {
    let s = load(&hop("on-2.1")).unwrap_or_else(|p| panic!("{p}"));
    let o = Obeya::of(&s).unwrap();
    assert_eq!(
        o.section,
        ObeyaSection {
            listen: "0.0.0.0:8493".parse().unwrap(),
            url: "http://obeya.tehas".to_owned(),
            model: "qwen3.8-flash-next".to_owned(),
            pool: "main".to_owned(),
            limits: annex::Limits {
                messages_per_10_minutes: 12,
                tokens_per_person_per_day: 90_000,
            },
            attachments: true,
            memory: Memory::Vipune,
            release: Some(annex::Release {
                tag: "v1.1.0-beta.2".to_owned(),
                key: "obeya-minisign.pub".to_owned(),
            }),
        }
    );
    assert_eq!(o.factories, ["acme-web"]);
    assert!(s.obeya("acme-web"));
    assert!(!s.obeya("acme-api"));
    // Step 4 writes the grants Obeya asks (#2271), which 2.0 had none of.
    let entry = annex::registered(&s, annex::NAME).unwrap();
    assert_eq!(
        entry.grants,
        [
            "person",
            "tickets.read",
            "tickets.write",
            "releases.read",
            "releases.write",
            "events"
        ]
    );
}

#[test]
fn an_obeya_entry_sets_its_limits_attachments_and_memory() {
    let repo = obeya_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{}attachments = true\nmemory = \"vipune\"\n\n[annex.obeya.limits]\nmessages_per_10_minutes = 12\n",
            text
        ),
    );
    let o = Obeya::of(&repo.load().unwrap()).unwrap().section;
    assert_eq!(o.limits.messages_per_10_minutes, 12);
    assert_eq!(o.limits.tokens_per_person_per_day, 2_000_000);
    assert!(o.attachments);
    assert_eq!(o.memory, Memory::Vipune);
}

/// `obeya_repo` with `[annex.obeya.release]` and its key file.
fn obeya_release_repo(tag: &str, key: &str) -> Repo {
    let repo = obeya_repo();
    repo.write(
        "obeya-minisign.pub",
        "a placeholder; settings only see the file is there\n",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[annex.obeya.release]\ntag = \"{tag}\"\nkey = \"{key}\"\n"),
    );
    repo
}

#[test]
fn obeya_release_is_optional_and_read_when_there() {
    let release = |s: &Settings| Obeya::of(s).unwrap().section;
    assert_eq!(release(&obeya_repo().load().unwrap()).release, None);
    let o = release(
        &obeya_release_repo("v1.1.0-beta.1", "obeya-minisign.pub")
            .load()
            .unwrap(),
    );
    assert_eq!(
        o.release,
        Some(annex::Release {
            tag: "v1.1.0-beta.1".to_owned(),
            key: "obeya-minisign.pub".to_owned(),
        })
    );
    // Industry's alone: never in what Obeya's config.json is made of.
    let v = serde_json::to_value(&o).unwrap();
    assert!(v.get("release").is_none(), "{v}");
}

#[test]
fn a_bad_obeya_release_stops_loading() {
    refused(
        &obeya_release_repo("0.1.0", "obeya-minisign.pub"),
        "annex \"obeya\" release tag \"0.1.0\" is not a release tag",
    );
    refused(
        &obeya_release_repo("latest", "obeya-minisign.pub"),
        "annex \"obeya\" release tag \"latest\" is not a release tag",
    );
    for outside in [
        "../obeya-minisign.pub",
        "/etc/obeya-minisign.pub",
        "./obeya-minisign.pub",
        "",
    ] {
        refused(
            &obeya_release_repo("v1.1.0-beta.1", outside),
            "is not a path inside the settings repository",
        );
    }
    refused(
        &obeya_release_repo("v1.1.0-beta.1", "keys/obeya.pub"),
        "annex \"obeya\" release key \"keys/obeya.pub\" is not a file in the settings repository",
    );
    let repo = obeya_release_repo("v1.1.0-beta.1", "obeya-minisign.pub");
    rewrite_industry(
        &repo,
        "key = \"obeya-minisign.pub\"\n",
        "key = \"obeya-minisign.pub\"\nurl = \"x\"\n",
    );
    refused(&repo, "unknown field `url`");
    let repo = obeya_release_repo("v1.1.0-beta.1", "obeya-minisign.pub");
    rewrite_industry(&repo, "tag = \"v1.1.0-beta.1\"\n", "");
    refused(&repo, "missing field `tag`");
}

/// The Obeya pin's floor: an Obeya older than v1.1.0-beta.1, the first
/// release with the annex door (tehas-obeya#473), asks 2.0's `/obeya/...`
/// with 2.0's key header, which industry 2.1 answers no more. So the
/// settings check refuses it with 78 and names the setting, its value and
/// the floor. The floor and above load.
#[test]
fn an_obeya_release_below_the_floor_is_refused() {
    for below in ["v0.1.0", "v0.6.7", "v1.0.0-alpha.1", "v1.0.0", "v1.0.1"] {
        refused(
            &obeya_release_repo(below, "obeya-minisign.pub"),
            &format!("[annex.obeya.release] tag {below:?} is below v1.1.0-beta.1"),
        );
    }
    // The ones below that only an order can see: the prereleases of the
    // floor's own release that come before it.
    for below in ["v1.1.0-alpha.1", "v1.1.0-beta.0"] {
        refused(
            &obeya_release_repo(below, "obeya-minisign.pub"),
            &format!("[annex.obeya.release] tag {below:?} is below v1.1.0-beta.1"),
        );
    }
    // The floor refuses nothing else: the floor itself, the prereleases of
    // 1.1.0 that come after it, its release, and all of 2.x.
    for tag in [
        "v1.1.0-beta.1",
        "v1.1.0-beta.2",
        "v1.1.0-rc.1",
        "v1.1.0",
        "v1.2.3",
        "v2.0.0-alpha.1",
        "v2.0.0",
        "v2.4.1",
    ] {
        let s = obeya_release_repo(tag, "obeya-minisign.pub").load();
        assert!(s.is_ok(), "{tag} refused: {:?}", s.err());
    }
}

/// The floor's sentence names both versions and what to write: the tag
/// as written, the floor, and that the tag is set to the floor or later.
#[test]
fn the_obeya_floor_names_both_versions() {
    refused(
        &obeya_release_repo("v1.0.0", "obeya-minisign.pub"),
        "industry.toml: [annex.obeya.release] tag \"v1.0.0\" is below v1.1.0-beta.1, \
         the lowest release of tehas-obeya industry 2.1 runs; set it to v1.1.0-beta.1 or later",
    );
}

/// The floor is not a shape test: a tag that does not order is refused as
/// not a release tag, whether or not it is below the floor.
#[test]
fn an_unreadable_obeya_release_tag_is_refused() {
    for bad in ["v1.0.0-dev.1", "v0.9.9-x", "v1.0", "2.0.0", ""] {
        refused(
            &obeya_release_repo(bad, "obeya-minisign.pub"),
            "not a release tag",
        );
    }
}

/// The settings check takes a release candidate tag, `vX.Y.Z-rc.N`, as a
/// pin, though Obeya's own releases have no rc stage today. The tag is kept
/// as written, and a number of two digits reads.
#[test]
fn an_obeya_release_candidate_tag_loads() {
    for tag in ["v1.1.0-rc.1", "v1.1.0-rc.10", "v1.1.0-rc.0", "v2.0.0-rc.1"] {
        let s = obeya_release_repo(tag, "obeya-minisign.pub")
            .load()
            .unwrap_or_else(|p| panic!("{tag} refused: {p:#?}"));
        let release = Obeya::of(&s).unwrap().section.release.unwrap();
        assert_eq!(release.tag, tag);
    }
}

/// A release candidate of a version below the floor is a release tag, and
/// is refused for its order, not its shape.
#[test]
fn an_obeya_release_candidate_below_the_floor_is_refused() {
    for below in ["v0.9.0-rc.1", "v1.0.9-rc.10"] {
        refused(
            &obeya_release_repo(below, "obeya-minisign.pub"),
            &format!("[annex.obeya.release] tag {below:?} is below v1.1.0-beta.1"),
        );
    }
}

/// What the settings check takes as a release candidate is exactly `v`,
/// three numbers, `-rc.` and a number: the `v` and `rc` in lowercase, a
/// number after the dot, and no leading zero in any number.
#[test]
fn a_malformed_obeya_release_candidate_tag_is_refused() {
    for bad in [
        "v1.0.0-rc",
        "v1.0.0-rc.",
        "v1.0.0-rc1",
        "v1.0.0-rc.01",
        "v1.0.0-rc.1.1",
        "v1.0.0-rc.x",
        "v1.0.0-rc.1+build",
        "1.0.0-rc.1",
        "V1.0.0-rc.1",
        "v1.0.0-RC.1",
        "v1.0.0-Rc.1",
        "v01.0.0-rc.1",
    ] {
        refused(
            &obeya_release_repo(bad, "obeya-minisign.pub"),
            &format!("annex \"obeya\" release tag {bad:?} is not a release tag"),
        );
    }
}

#[test]
fn an_annexes_value_that_is_no_list_stops_loading() {
    let repo = obeya_repo();
    rewrite_industry(&repo, "annexes = [\"obeya\"]\n", "annexes = \"obeya\"\n");
    refused(&repo, "expected a sequence");
    let repo = obeya_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nannexes = true\n"),
    );
    refused(&repo, "expected a sequence");
}

#[test]
fn a_factory_turns_its_obeya_off() {
    let repo = obeya_repo();
    repo.factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nannexes = []\n"),
    );
    let s = repo.load().unwrap();
    assert!(!s.obeya("acme-web"));
    assert!(s.obeya("acme-api"));
}

#[test]
fn a_factory_turns_its_obeya_on_alone() {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{OBEYA}"));
    repo.factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nannexes = [\"obeya\"]\n"),
    );
    let s = repo.load().unwrap();
    assert!(s.obeya("acme-web"));
    assert!(!s.obeya("acme-api"));
}

#[test]
fn obeya_on_without_an_obeya_entry_stops_loading() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nannexes = [\"obeya\"]\n"),
    );
    refused(
        &repo,
        "annex \"obeya\" is listed for factories with no [annex.obeya] to register it",
    );
}

#[test]
fn obeya_without_workshop_stops_loading() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.write("models.json", WORKSHOP_MODELS);
    repo.factory("acme-web");
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{OBEYA}"));
    refused(&repo, "industry.toml: [annex.obeya] needs a [workshop]");
}

#[test]
fn obeya_shares_millwrights_pool() {
    let repo = workshop_and_millwright_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{text}{}",
            OBEYA.replace("pool = \"main\"", "pool = \"slow\"")
        ),
    );
    let problems = repo.load().unwrap_err();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("annex \"obeya\" pool \"slow\" is not millwright's pool \"main\"")),
        "{problems:#?}"
    );
    repo.write("industry.toml", &format!("{text}{OBEYA}"));
    assert!(repo.load().unwrap().obeya_on());
}

/// `obeya_repo` with Obeya's entry written as `obeya`.
fn obeya_repo_with(obeya: &str) -> Repo {
    let repo = obeya_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let at = text.rfind(OBEYA).unwrap();
    repo.write("industry.toml", &format!("{}{obeya}", &text[..at]));
    repo
}

#[test]
fn obeya_needs_a_host_of_its_own() {
    let with_landing = |obeya: &str| {
        let repo = obeya_repo_with(obeya);
        rewrite_industry(
            &repo,
            "pass_minutes = 10\n",
            "pass_minutes = 10\nurl = \"http://industry.tehas\"\n",
        );
        repo
    };
    for (url, taken) in [
        ("http://industry.tehas", "http://industry.tehas"),
        ("http://industry.tehas:8080", "http://industry.tehas"),
        ("http://acme-web.tehas", "http://acme-web.tehas"),
        ("https://acme-web.tehas", "http://acme-web.tehas"),
    ] {
        let repo = with_landing(&OBEYA.replace("http://obeya.tehas", url));
        refused(
            &repo,
            &format!(
                "industry.toml: annex \"obeya\" url {url:?} is on the host of {taken:?}; Obeya needs a host of its own"
            ),
        );
    }
    assert!(with_landing(OBEYA).load().unwrap().obeya_on());
}

#[test]
fn obeya_needs_a_gateway_and_a_pool_with_servers() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{WORKSHOP}{OBEYA}"));
    refused(&repo, "industry.toml: [annex.obeya] needs a [gateway]");

    let repo = obeya_repo_with(&OBEYA.replace("pool = \"main\"", "pool = \"nowhere\""));
    refused(
        &repo,
        "industry.toml: annex \"obeya\" pool \"nowhere\" is not a pool with model servers",
    );
}

/// Industry runs Obeya in a container of its own, so its entry needs the
/// address it listens on there and its plant's table, each said by name.
#[test]
fn obeya_needs_listen_and_its_plant_table() {
    let no_listen = OBEYA.replace("listen = \"0.0.0.0:8493\"\n", "");
    let problems = obeya_repo_with(&no_listen).load().unwrap_err();
    assert_eq!(
        problems,
        [
            "industry.toml: [annex.obeya] needs listen: where Obeya listens in the container industry runs"
        ]
    );
    let at = OBEYA.find("\n[annex.obeya.plant]").unwrap();
    let problems = obeya_repo_with(&OBEYA[..at]).load().unwrap_err();
    assert_eq!(
        problems,
        [
            "industry.toml: [annex.obeya] needs [annex.obeya.plant]: the model and pool Obeya runs with"
        ]
    );
}

#[test]
fn a_malformed_obeya_value_stops_loading() {
    for (add, says) in [
        ("attachments = \"yes\"\n", "expected a boolean"),
        ("memory = \"Local\"\n", "unknown variant `Local`"),
        ("memory = 1\n", "memory"),
        (
            "\n[annex.obeya.limits]\nmessages_per_10_minutes = -1\n",
            "messages_per_10_minutes",
        ),
        (
            "\n[annex.obeya.limits]\nmessages_per_hour = 5\n",
            "unknown field `messages_per_hour`",
        ),
    ] {
        refused(&obeya_repo_with(&format!("{OBEYA}{add}")), says);
    }
    for gone in ["url", "model", "pool"] {
        let obeya: String = OBEYA
            .lines()
            .filter(|l| !l.starts_with(&format!("{gone} =")))
            .map(|l| format!("{l}\n"))
            .collect();
        refused(&obeya_repo_with(&obeya), &format!("missing field `{gone}`"));
    }
}

/// The plant's keys are the plant table's alone: written flat on the entry
/// they are refused as keys the entry does not take.
#[test]
fn a_plant_key_on_the_entry_is_refused() {
    for key in [
        "model = \"qwen3.8-flash-next\"",
        "pool = \"main\"",
        "memory = \"local\"",
    ] {
        let obeya = OBEYA.replace(
            "listen = \"0.0.0.0:8493\"\n",
            &format!("listen = \"0.0.0.0:8493\"\n{key}\n"),
        );
        let name = key.split(' ').next().unwrap();
        refused(&obeya_repo_with(&obeya), &format!("unknown field `{name}`"));
    }
}

#[test]
fn a_bad_obeya_entry_stops_loading() {
    for (from, to, says) in [
        (
            "url = \"http://obeya.tehas\"",
            "url = \"http://obeya.tehas/\"",
            "industry.toml: annex \"obeya\" url \"http://obeya.tehas/\" is not an origin",
        ),
        (
            "url = \"http://obeya.tehas\"",
            "url = \"http://obeya.tehas:80\"",
            "industry.toml: annex \"obeya\" url \"http://obeya.tehas:80\" names its scheme's default port",
        ),
        (
            "url = \"http://obeya.tehas\"",
            "url = \"https://obeya.tehas:443\"",
            "industry.toml: annex \"obeya\" url \"https://obeya.tehas:443\" names its scheme's default port",
        ),
        (
            "listen = \"0.0.0.0:8493\"",
            "listen = \"obeya\"",
            "industry.toml: annex \"obeya\" listen \"obeya\" is not an address and port",
        ),
        (
            "listen = \"0.0.0.0:8493\"",
            "listen = \"0.0.0.0:0\"",
            "industry.toml: annex \"obeya\" listen \"0.0.0.0:0\" is not an address and port",
        ),
        (
            "pool = \"main\"\n",
            "pool = \"main\"\nmemory = \"cloud\"\n",
            "unknown variant `cloud`",
        ),
        (
            "pool = \"main\"\n",
            "pool = \"main\"\nkeys = 1\n",
            "unknown field `keys`",
        ),
    ] {
        let repo = obeya_repo_with(&OBEYA.replacen(from, to, 1));
        refused(&repo, says);
    }
    // A listen that does not parse is said once, not again as missing.
    let problems = obeya_repo_with(&OBEYA.replace("0.0.0.0:8493", "obeya"))
        .load()
        .unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    refused(
        &obeya_repo_with(&OBEYA.replace("model = \"qwen3.8-flash-next\"", "model = \"nope\"")),
        "industry.toml: annex \"obeya\" model \"nope\" is not a model in models.json",
    );
    for limit in ["messages_per_10_minutes", "tokens_per_person_per_day"] {
        let repo = obeya_repo();
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        repo.write(
            "industry.toml",
            &format!("{text}\n[annex.obeya.limits]\n{limit} = 0\n"),
        );
        refused(
            &repo,
            &format!("industry.toml: annex \"obeya\" limit {limit} 0 lets no one in"),
        );
    }
}

// --- Milestones: `[release]` (spec 2026-11-05-ticket-state.md) ---------------

#[test]
fn a_factory_without_release_settings_has_none() {
    let repo = workshop_repo();
    assert_eq!(repo.load().unwrap().factories["acme-web"].release, None);
}

#[test]
fn a_factory_names_its_release_files_and_pattern() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!(
            "{FACTORY}\n[release]\nfiles = [\"Cargo.toml\", \"web/package.json\"]\npattern = 'version = \"{{version}}\"'\n"
        ),
    );
    assert_eq!(
        repo.load().unwrap().factories["acme-web"].release,
        Some(settings::Release {
            files: vec!["Cargo.toml".to_owned(), "web/package.json".to_owned()],
            pattern: "version = \"{version}\"".to_owned(),
            roll: settings::Roll::Off,
        })
    );
}

#[test]
fn a_release_rolls_forward_on_its_own_only_when_asked() {
    for (line, roll) in [
        ("", settings::Roll::Off),
        ("roll = \"off\"\n", settings::Roll::Off),
        ("roll = \"prepare\"\n", settings::Roll::Prepare),
    ] {
        let repo = workshop_repo();
        repo.write(
            "factories/acme-web/factory.toml",
            &format!(
                "{FACTORY}\n[release]\nfiles = [\"Cargo.toml\"]\npattern = '{{version}}'\n{line}"
            ),
        );
        let release = repo.load().unwrap().factories["acme-web"].release.clone();
        assert_eq!(release.map(|r| r.roll), Some(roll), "{line:?}");
    }
}

#[test]
fn a_bad_roll_value_stops_loading_and_names_the_fix() {
    for bad in ["merge", "on", "Prepare", ""] {
        let repo = workshop_repo();
        repo.write(
            "factories/acme-web/factory.toml",
            &format!(
                "{FACTORY}\n[release]\nfiles = [\"Cargo.toml\"]\npattern = '{{version}}'\nroll = {bad:?}\n"
            ),
        );
        refused(
            &repo,
            &format!(
                "factory.toml: release roll {bad:?} is not off or prepare; take it out to keep the default (off)"
            ),
        );
    }
}

#[test]
fn a_bad_release_setting_stops_loading() {
    for (release, why) in [
        (
            "files = []\npattern = '{version}'",
            "release files must name 1 to 20 files",
        ),
        (
            "files = [\"../x\"]\npattern = '{version}'",
            "release file \"../x\" is not a relative path",
        ),
        (
            "files = [\"/etc/x\"]\npattern = '{version}'",
            "release file \"/etc/x\" is not a relative path",
        ),
        (
            "files = [\"a\", \"a\"]\npattern = '{version}'",
            "release file \"a\" is named twice",
        ),
        (
            "files = [\"a\"]\npattern = 'version'",
            "release pattern \"version\" must be one line",
        ),
        (
            "files = [\"a\"]\npattern = '{version}{version}'",
            "must be one line",
        ),
        ("files = [\"a\"]", "missing field `pattern`"),
    ] {
        let repo = workshop_repo();
        repo.write(
            "factories/acme-web/factory.toml",
            &format!("{FACTORY}\n[release]\n{release}\n"),
        );
        refused(&repo, why);
    }
}

#[test]
fn pass_max_age_is_three_of_the_factory_s_own_intervals_unless_set() {
    use settings::{Schedule, pass_max_age};
    let s = Schedule {
        pass_minutes: 20,
        ..Schedule::default()
    };
    assert_eq!(
        pass_max_age("acme-web", "MW_REPO=acme/acme-web\n", &s),
        Ok(3600)
    );
    assert_eq!(pass_max_age("acme-web", "MW_PASS_MAX_AGE=\n", &s), Ok(3600));
    assert_eq!(
        pass_max_age("acme-web", "MW_PASS_MAX_AGE=1200\n", &s),
        Ok(1200)
    );
    assert_eq!(
        pass_max_age("acme-web", "MW_PASS_MAX_AGE=\"86400\"\n", &s),
        Ok(86400)
    );
}

#[test]
fn pass_max_age_fails_closed() {
    use settings::{Schedule, pass_max_age};
    let s = Schedule::default();
    // Shorter than one ten-minute interval, past a day, or not a number.
    for bad in ["599", "86401", "0", "06000", "1h", "-600", "99999999"] {
        let p = pass_max_age("acme-web", &format!("MW_PASS_MAX_AGE={bad}\n"), &s).unwrap_err();
        assert!(
            p.starts_with("factories/acme-web/millwright.env: MW_PASS_MAX_AGE"),
            "{bad}: {p}"
        );
    }
}

#[test]
fn command_timeout_is_ten_minutes_unless_set() {
    use settings::command_timeout;
    assert_eq!(
        command_timeout("acme-web", "MW_REPO=acme/acme-web\n"),
        Ok(600)
    );
    assert_eq!(
        command_timeout("acme-web", "MW_COMMAND_TIMEOUT=\n"),
        Ok(600)
    );
    assert_eq!(
        command_timeout("acme-web", "MW_COMMAND_TIMEOUT=10\n"),
        Ok(10)
    );
    assert_eq!(
        command_timeout("acme-web", "MW_COMMAND_TIMEOUT=\"3600\"\n"),
        Ok(3600)
    );
}

#[test]
fn command_timeout_fails_closed() {
    use settings::command_timeout;
    for bad in ["9", "3601", "0", "0600", "10m", "-60", "99999999"] {
        let p = command_timeout("acme-web", &format!("MW_COMMAND_TIMEOUT={bad}\n")).unwrap_err();
        assert!(
            p.starts_with("factories/acme-web/millwright.env: MW_COMMAND_TIMEOUT"),
            "{bad}: {p}"
        );
    }
}

// --- The features industry runs ---------------------------------------------

/// `s` lists `name` while `on` holds it, and drops it once `off` clears the
/// one field that made it on.
fn feature_follows_its_field(mut s: Settings, name: &str, off: impl FnOnce(&mut Settings)) {
    assert!(s.features().contains(&name), "{name}: {:?}", s.features());
    off(&mut s);
    assert!(!s.features().contains(&name), "{name}: {:?}", s.features());
}

#[test]
fn no_optional_section_lists_no_features() {
    // Absent: none of the eight is in industry.toml. A section that is
    // present and malformed gives no settings at all (the next case), so
    // an empty list never stands for a section the checks refused.
    let repo = Repo::new();
    repo.factory("acme-web");
    assert_eq!(repo.load().unwrap().features(), Vec::<&str>::new());
}

#[test]
fn a_refused_section_gives_no_list_at_all() {
    // Present and refused: the load fails, so there is no list to read as
    // "archive off".
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[archive]\ndir = \"archive\"\n"),
    );
    assert!(repo.load().is_err());
}

#[test]
fn gateway_is_on_while_the_gateway_field_is_some() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.factory("acme-web");
    feature_follows_its_field(repo.load().unwrap(), "gateway", |s| s.gateway = None);
}

#[test]
fn a_gateway_with_no_servers_is_still_on() {
    // The section being present is the switch, not its contents.
    let repo = Repo::new();
    with_gateway(&repo);
    repo.factory("acme-web");
    let mut s = repo.load().unwrap();
    s.gateway.as_mut().unwrap().servers.clear();
    assert_eq!(s.features(), ["gateway"]);
}

#[test]
fn millwright_is_on_while_the_millwright_field_is_some() {
    feature_follows_its_field(millwright_repo().load().unwrap(), "millwright", |s| {
        s.millwright = None
    });
}

#[test]
fn workshop_is_on_while_the_workshop_field_is_some() {
    feature_follows_its_field(workshop_repo().load().unwrap(), "workshop", |s| {
        s.workshop = None
    });
}

#[test]
fn obeya_is_on_while_the_obeya_field_is_some() {
    // The field is the loader's alone, so the tree before `obeya_repo` adds
    // Obeya (no `[annex.obeya]`, no list that names it) stands for it set
    // to none.
    let s = obeya_repo().load().unwrap();
    assert!(s.features().contains(&"obeya"), "{:?}", s.features());
    let s = workshop_repo().load().unwrap();
    assert!(!s.features().contains(&"obeya"), "{:?}", s.features());
}

#[test]
fn developers_are_on_while_the_developers_field_is_not_empty() {
    let repo = Repo::new();
    repo.factory("acme-web");
    with_developer(
        &repo,
        "name = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\n",
    );
    let s = repo.load().unwrap();
    assert_eq!(s.features(), ["developers"]);
    feature_follows_its_field(s, "developers", |s| s.developers.clear());
}

// --- The warehouse ----------------------------------------------------------

const WAREHOUSE: &str = "\n[warehouse]\nurl = \"http://192.0.2.1:7480/\"\n";

#[test]
fn warehouse_is_optional() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", &format!("{INDUSTRY}{ARCHIVE}"));
    assert_eq!(repo.load().unwrap().warehouse, None);
}

/// The URL loads with its trailing slash taken off, so the job's path is
/// added once.
#[test]
fn warehouse_loads_its_url() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", &format!("{INDUSTRY}{ARCHIVE}{WAREHOUSE}"));
    assert_eq!(
        repo.load().unwrap().warehouse,
        Some(settings::view::Warehouse {
            url: "http://192.0.2.1:7480".to_owned()
        })
    );
}

/// No key rides in the URL, and nothing that is not an http(s) address loads.
#[test]
fn warehouse_refuses_a_url_that_is_not_one() {
    for bad in [
        "192.0.2.1:7480",
        "ftp://192.0.2.1",
        "http://",
        "http://key@192.0.2.1:7480",
        "http://192.0.2.1:7480/?key=x",
        "http://192.0.2.1 :7480",
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write(
            "industry.toml",
            &format!("{INDUSTRY}{ARCHIVE}\n[warehouse]\nurl = {bad:?}\n"),
        );
        // `key=x` in the query is no credential to redact's gate (a short
        // value with no digit), so the URL check says what is wrong.
        refused(
            &repo,
            &format!(
                "industry.toml: warehouse url {bad:?} is not an http(s) URL without a user or a query"
            ),
        );
    }
}

/// The copies wait in the archive, so a warehouse with no archive is refused
/// (AGENTS.md rule 2) rather than loading with nowhere to post from.
#[test]
fn warehouse_needs_the_archive() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", &format!("{INDUSTRY}{WAREHOUSE}"));
    refused(
        &repo,
        "industry.toml: [warehouse] needs [archive]: the analytics copies wait there",
    );
}

/// The way out of an upgrade whose archive fails takes both sections out: the
/// settings load with both and with neither, and not with the warehouse alone
/// ([`warehouse_needs_the_archive`]).
#[test]
fn the_archive_and_the_warehouse_can_go_together() {
    for (sections, both) in [
        (format!("{ARCHIVE}{WAREHOUSE}"), true),
        (String::new(), false),
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("industry.toml", &format!("{INDUSTRY}{sections}"));
        let s = repo.load().unwrap();
        assert_eq!((s.archive.is_some(), s.warehouse.is_some()), (both, both));
    }
}

/// The key is a secret and never a setting: a `key` here is refused.
#[test]
fn warehouse_refuses_a_key_or_any_other_field() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}{ARCHIVE}{WAREHOUSE}key = \"x\"\n"),
    );
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(problems[0].contains("unknown field `key`"), "{problems:#?}");
}

#[test]
fn archive_is_on_while_the_archive_field_is_some() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", &format!("{INDUSTRY}{ARCHIVE}"));
    let s = repo.load().unwrap();
    assert_eq!(s.features(), ["archive"]);
    feature_follows_its_field(s, "archive", |s| s.archive = None);
}

#[test]
fn features_keep_the_order_of_the_settings() {
    let s = workshop_and_millwright_repo().load().unwrap();
    assert_eq!(s.features(), ["gateway", "millwright", "workshop"]);
}

#[test]
fn the_hop_by_hop_headers_are_these_nine() {
    assert_eq!(
        settings::HOP,
        [
            "connection",
            "keep-alive",
            "proxy-authenticate",
            "proxy-authorization",
            "proxy-connection",
            "te",
            "trailer",
            "transfer-encoding",
            "upgrade",
        ]
    );
}

// --- The industries industry-fleet drives -----------------------------------

const FLEET: &str = "\n[fleet]\n[fleet.acme]\nfactories = [\"acme-web\"]\ntag = \"v0.10.2\"\n";

/// A repository with one factory and `fleet` appended to its industry.toml.
fn fleet_repo(fleet: &str) -> Repo {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", &format!("{INDUSTRY}{fleet}"));
    repo
}

/// A file without `[fleet]` loads, and gives no fleet.
#[test]
fn fleet_is_optional() {
    let s = fleet_repo("").load().unwrap();
    let why = "industry.toml: no [fleet]; name the industries industry-fleet drives";
    assert_eq!(Fleet::of(&s), Err(why.to_owned()));
}

#[test]
fn a_fleet_loads() {
    let fleet = Fleet::of(&fleet_repo(FLEET).load().unwrap()).unwrap();
    assert_eq!(
        fleet.industries,
        std::collections::BTreeMap::from([(
            "acme".to_owned(),
            settings::view::Industry {
                factories: vec!["acme-web".to_owned()],
                tag: Some("v0.10.2".to_owned()),
            }
        )])
    );
    // The tag each factory is set to, and the backend's user.
    assert_eq!(
        fleet.planned,
        std::collections::BTreeMap::from([("acme-web".to_owned(), "v0.8.0".to_owned())])
    );
    assert_eq!(fleet.user, "tehas");
}

/// `tag` is optional: without it the industry loads with none.
#[test]
fn a_fleet_tag_is_optional() {
    let repo = fleet_repo("\n[fleet.acme]\nfactories = [\"acme-web\"]\n");
    let fleet = Fleet::of(&repo.load().unwrap()).unwrap();
    assert_eq!(fleet.industries["acme"].tag, None);
}

/// Each case is refused with exactly one problem, which says `says`.
#[test]
fn fleet_refuses() {
    let two =
        "\n[fleet.acme]\nfactories = [\"acme-web\"]\n[fleet.other]\nfactories = [\"acme-web\"]\n";
    for (fleet, says) in [
        (
            "\n[fleet]\n",
            "industry.toml: fleet industries is empty; name the industries industry-fleet drives",
        ),
        (
            "\n[fleet.acme]\nfactories = [\"acme-site\"]\n",
            "industry.toml: fleet factory \"acme-site\" is not in factories/",
        ),
        (
            two,
            "industry.toml: fleet factory \"acme-web\" is named twice, under \"acme\" and \"other\"",
        ),
        (
            "\n[fleet.acme]\nfactories = [\"acme-web\", \"acme-web\"]\n",
            "industry.toml: fleet factory \"acme-web\" is named twice under \"acme\"",
        ),
        (
            "\n[fleet.Acme]\nfactories = [\"acme-web\"]\n",
            "industry.toml: fleet industry \"Acme\" is not a name (lowercase letters, digits and -)",
        ),
        (
            "\n[fleet.acme]\nfactories = [\"Acme_Web\"]\n",
            "industry.toml: fleet factory \"Acme_Web\" is not a name (lowercase letters, digits and -)",
        ),
        (
            "\n[fleet.acme]\nfactories = [\"acme-web\"]\ntag = \"latest\"\n",
            "industry.toml: fleet industry \"acme\" tag \"latest\" is not a release tag (vX.Y.Z)",
        ),
        (
            "\n[fleet.acme]\ntag = \"v0.10.2\"\n",
            "industry.toml: fleet industry \"acme\" needs factories",
        ),
        (
            "\n[fleet.acme]\nfactories = []\n",
            "industry.toml: fleet industry \"acme\" factories is empty",
        ),
        // deny_unknown_fields, asserted for this section's tables.
        (
            "\n[fleet.acme]\nfactories = [\"acme-web\"]\nhost = \"x\"\n",
            "unknown field `host`",
        ),
        // A key directly under [fleet] is not an industry's table.
        ("\n[fleet]\nkeep = 30\n", "invalid type"),
    ] {
        let problems = fleet_repo(fleet).load().unwrap_err();
        assert_eq!(problems.len(), 1, "{fleet:?}: {problems:#?}");
        assert!(problems[0].contains(says), "{says:?} not in {problems:#?}");
    }
}

/// A section wrong in several ways lists every problem in one load, and no
/// other section's.
#[test]
fn fleet_problems_are_all_listed() {
    let fleet = "\n[fleet.Acme]\nfactories = [\"acme-site\"]\ntag = \"latest\"\n";
    let problems = fleet_repo(fleet).load().unwrap_err();
    for says in [
        "fleet industry \"Acme\" is not a name",
        "fleet factory \"acme-site\" is not in factories/",
        "fleet industry \"Acme\" tag \"latest\" is not a release tag",
    ] {
        assert!(
            problems.iter().any(|p| p.contains(says)),
            "{says:?} not in {problems:#?}"
        );
    }
    assert_eq!(problems.len(), 3, "{problems:#?}");
}

/// Over a baseline repository, a bad `[fleet]` adds its own one problem and
/// no other.
#[test]
fn a_fleet_problem_adds_one_over_a_baseline() {
    let repo = millwright_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[fleet.acme]\nfactories = [\"acme-site\"]\n"),
    );
    let problems = repo.load().unwrap_err();
    let clean = millwright_repo();
    let clean_problems = clean.load().err().unwrap_or_default();
    assert_eq!(
        problems.len(),
        clean_problems.len() + 1,
        "the fleet's own problem, and no other: {problems:#?}"
    );
}

/// The commented `[fleet]` of `example/industry.toml` loads once uncommented.
#[test]
fn the_examples_commented_fleet_loads() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let read = |f: &str| std::fs::read_to_string(example.join(f)).unwrap();
    let text = example_with_section(&example_with_servers(&read("industry.toml")), "[fleet]");
    let repo = Repo::new();
    repo.write("industry.toml", &text);
    repo.write("models.json", &read("models.json"));
    repo.write(
        "factories/acme-web/factory.toml",
        &read("factories/acme-web/factory.toml"),
    );
    repo.write(
        "factories/acme-web/instance.env",
        &read("factories/acme-web/instance.env"),
    );
    testing::give_example_listener_cert(repo.path(), settings::adapter_cert_set);
    let fleet = Fleet::of(&repo.load().unwrap()).unwrap();
    assert_eq!(fleet.industries["acme"].factories, ["acme-web"]);
    assert_eq!(
        fleet.industries["acme"].tag.as_deref(),
        Some("v2.0.0-alpha.1")
    );
}

// --- The disk guard -----------------------------------------------------------

/// Without `[disk]`, every step reads its default: a fire line, an undo line
/// five points below it, and a free-bytes floor beside the percentage.
#[test]
fn every_disk_line_has_its_default() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let disk = repo.load().unwrap().disk;
    let gib = 1024 * 1024 * 1024;
    assert_eq!(disk.pool, "default");
    let lines = [
        (disk.prune, 75, 70, 32 * gib),
        (disk.hold, 85, 80, 16 * gib),
    ];
    for (line, above, undo, free) in lines {
        assert_eq!(
            line,
            settings::view::Line {
                above,
                undo,
                free_bytes: free
            }
        );
        assert_eq!(line.above - line.undo, 5, "{line:?}");
    }
    assert_eq!(disk, settings::view::DiskSection::default());
}

/// Each key moves its own line and leaves the rest at the default.
#[test]
fn a_disk_line_is_moved_alone() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!(
            "{INDUSTRY}\n[disk]\npool = \"big\"\nhold_above = 88\nhold_undo = 84\nhold_free_bytes = 20000000000\n"
        ),
    );
    let disk = repo.load().unwrap().disk;
    assert_eq!(disk.pool, "big");
    assert_eq!(
        disk.hold,
        settings::view::Line {
            above: 88,
            undo: 84,
            free_bytes: 20_000_000_000
        }
    );
    assert_eq!(disk.prune, settings::view::DiskSection::default().prune);
}

/// Every key 1.0 accepted and 2.0 removes, in one 1.0.x tree: it loads,
/// with one note a key in the order of the file structs, and loads the same
/// settings as the tree without them, so nothing of them is read. The
/// rewrite leaves every one, since a 1.0.x program's upgrade runs no
/// rewrite and the new release then loads the tree as it is.
#[test]
fn a_1_0_tree_with_every_removed_key_loads_with_a_note_each() {
    let repo = workshop_repo();
    repo.factory("acme-api");
    let industry = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let factory =
        std::fs::read_to_string(repo.path().join("factories/acme-web/factory.toml")).unwrap();
    let ignored = industry.replace(
        "pass_minutes = 10\n",
        "pass_minutes = 10\nhost_label = \"-host\"\nterminal_chat = true\n",
    ) + "\n[disk]\nprune_above = 80\npause_above = 92\npause_undo = 87\n\
         pause_free_bytes = 8589934592\n\n\
         [mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\n\
         factories = [\"acme-web\"]\n\n\
         [[app]]\nname = \"billing\"\nschema_floor = 3\n\n[[app]]\nname = \"audit\"\n\n\
         [engineer]\nscore_model = \"arex-2\"\ncheck_model = \"qwen3.8-flash-next\"\n\
         pool = \"main\"\n\n[engineer.limits]\ntokens_per_day = 2000000\n\n\
         [patrol]\ntargets = [\"acme/tools\"]\ntoolchain = \"/opt/rust\"\n";
    let kept = industry.clone() + "\n[disk]\nprune_above = 80\n";
    repo.write("industry.toml", &ignored);
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{factory}\n[workshop]\nretract_links = false\n\n[patrol]\nproduct = true\n"),
    );
    repo.write(
        "factories/acme-api/factory.toml",
        &format!("{FACTORY}\n[workshop]\nretract_links = true\n"),
    );
    let s = repo.load().unwrap();
    let keys = [
        "industry.toml: [mcp] is ignored, ",
        "industry.toml: [[app]] is ignored, ",
        "industry.toml: [engineer] is ignored, ",
        "industry.toml: [patrol] is ignored, ",
        "industry.toml: [disk] pause_above is ignored, ",
        "industry.toml: [disk] pause_undo is ignored, ",
        "industry.toml: [disk] pause_free_bytes is ignored, ",
        "industry.toml: [workshop] host_label is ignored, ",
        "industry.toml: [workshop] terminal_chat is ignored, ",
        "factories/acme-api/factory.toml: [workshop] retract_links is ignored, ",
        "factories/acme-web/factory.toml: [patrol] is ignored, ",
        "factories/acme-web/factory.toml: [workshop] retract_links is ignored, ",
    ];
    assert_eq!(s.notes.len(), keys.len(), "{:#?}", s.notes);
    for (note, key) in s.notes.iter().zip(keys) {
        assert!(note.starts_with(key), "{key}: {note}");
        assert!(
            note.ends_with(
                "; take it out of the settings repository once no host that shares it runs \
                 industry 1.0.x"
            ),
            "{note}"
        );
    }
    let rewrite = settings::rewrite(repo.path()).unwrap();
    assert!(rewrite.changes.is_empty(), "{:#?}", rewrite.changes);

    repo.write("industry.toml", &kept);
    repo.write("factories/acme-web/factory.toml", &factory);
    repo.write("factories/acme-api/factory.toml", FACTORY);
    let without = repo.load().unwrap();
    assert!(without.notes.is_empty(), "{:#?}", without.notes);
    let mut s = s;
    s.notes.clear();
    assert_eq!(s, without);
}

/// Only the keys 2.0 ignores are ignored: a typo of one is refused as any
/// unknown key is, naming its line, and so is an ignored key in a table
/// that never had it.
#[test]
fn a_key_like_an_ignored_one_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[disk]\npause_abvoe = 92\n"),
    );
    let problems = repo.load().unwrap_err();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("unknown field `pause_abvoe`") && p.contains("line ")),
        "{problems:#?}"
    );

    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\npause_above = 1\n",
    );
    refused(&repo, "unknown field `pause_above`");

    let repo = workshop_repo();
    let factory =
        std::fs::read_to_string(repo.path().join("factories/acme-web/factory.toml")).unwrap();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{factory}\n[workshop]\nhost_label = \"-host\"\n"),
    );
    refused(&repo, "unknown field `host_label`");

    let repo = Repo::new();
    repo.factory("acme-web");
    let factory =
        std::fs::read_to_string(repo.path().join("factories/acme-web/factory.toml")).unwrap();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("retract_links = false\n{factory}"),
    );
    refused(&repo, "unknown field `retract_links`");
}

/// The gone pause step's keys (#828): 1.0 loaded them with a note, and 2.0
/// ignores each with a note.
#[test]
fn the_pause_keys_are_ignored_with_a_note() {
    for key in [
        "pause_above = 92",
        "pause_undo = 87",
        "pause_free_bytes = 8589934592",
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("industry.toml", &format!("{INDUSTRY}\n[disk]\n{key}\n"));
        let name = key.split(' ').next().unwrap();
        let s = repo.load().unwrap();
        assert_eq!(s.notes.len(), 1, "{:#?}", s.notes);
        assert!(
            s.notes[0].starts_with(&format!(
                "industry.toml: [disk] {name} is ignored, since 2.0 has no pause step and on a \
                 low disk the factory's own cycle stop acts;"
            )),
            "{:#?}",
            s.notes
        );
        assert_eq!(s.disk, settings::view::DiskSection::default());
    }
}

/// An undo line at or above its fire line is refused, naming the step.
#[test]
fn an_undo_line_at_or_above_its_fire_line_is_refused() {
    for (step, undo) in [("prune", 75), ("hold", 90)] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write(
            "industry.toml",
            &format!("{INDUSTRY}\n[disk]\n{step}_undo = {undo}\n"),
        );
        refused(
            &repo,
            &format!("disk {step}_undo {undo} is not below {step}_above"),
        );
    }
}

/// The steps escalate: the lines rise and the floors fall, a percent is
/// 1 to 99, a floor is not 0, and the pool is a name.
#[test]
fn disk_lines_out_of_order_are_refused() {
    let cases = [
        (
            "prune_above = 86",
            "disk prune_above 86 is not below hold_above 85",
        ),
        (
            "hold_above = 100",
            "disk hold_above 100 is not a percent between 1 and 99",
        ),
        (
            "hold_free_bytes = 34359738368",
            "disk prune_free_bytes 34359738368 is not above hold_free_bytes 34359738368",
        ),
        ("hold_free_bytes = 0", "disk hold_free_bytes is 0"),
        (
            "pool = \"a b\"",
            "disk pool \"a b\" is not a storage pool name",
        ),
    ];
    for (key, says) in cases {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("industry.toml", &format!("{INDUSTRY}\n[disk]\n{key}\n"));
        refused(&repo, says);
    }
}

/// A key `[disk]` does not have is refused.
#[test]
fn disk_refuses_an_unknown_field() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", &format!("{INDUSTRY}\n[disk]\nkeep = 2\n"));
    refused(&repo, "unknown field `keep`");
}

// --- The night guard's patrol, ignored ------------------------------------

/// 1.0's `[patrol]`, in industry.toml and in a factory's factory.toml, loads
/// with one note a file whatever it holds, a malformed one or one with keys
/// 1.0 never had among them: 2.0 has no patrol and reads nothing of it.
#[test]
fn a_1_0_patrol_loads_ignored_with_a_note_whatever_it_holds() {
    let industry_note = "industry.toml: [patrol] is ignored, since 2.0 has no patrol; take it out \
                         of the settings repository once no host that shares it runs industry \
                         1.0.x";
    let factory_note = |f: &str| {
        format!(
            "factories/{f}/factory.toml: [patrol] is ignored, since 2.0 has no patrol; take it \
             out of the settings repository once no host that shares it runs industry 1.0.x"
        )
    };
    let repo = Repo::new();
    repo.factory("acme-web").factory("acme-api");
    let without = repo.load().unwrap();
    for held in [
        "targets = [\"tehas/tools\", \"acme/web\"]\ntoolchain = \"/opt/rust\"\n",
        "targets = []\n",
        "targets = [\"tools\", \"tools\"]\ntoolchain = \"opt/rust\"\n",
        "every = \"day\"\n",
        "",
        "targets = 1\n",
        "targets = { held = true }\n",
    ] {
        repo.write("industry.toml", &format!("{INDUSTRY}\n[patrol]\n{held}"));
        let mut s = repo.load().unwrap_or_else(|p| panic!("{held:?}: {p:#?}"));
        assert_eq!(s.notes, [industry_note], "{held:?}");
        s.notes.clear();
        assert_eq!(s, without, "{held:?}: nothing of it is read");
    }
    repo.write("industry.toml", INDUSTRY);
    for held in [
        "product = true\n",
        "product = \"yes\"\n",
        "targets = []\n",
        "",
    ] {
        repo.write(
            "factories/acme-web/factory.toml",
            &format!("{FACTORY}\n[patrol]\n{held}"),
        );
        let mut s = repo.load().unwrap_or_else(|p| panic!("{held:?}: {p:#?}"));
        assert_eq!(s.notes, [factory_note("acme-web")], "{held:?}");
        s.notes.clear();
        assert_eq!(s, without, "{held:?}: nothing of it is read");
    }
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[patrol]\ntargets = [\"tehas/tools\"]\n"),
    );
    repo.write(
        "factories/acme-api/factory.toml",
        &format!("{FACTORY}\n[patrol]\nproduct = false\n"),
    );
    assert_eq!(
        repo.load().unwrap().notes,
        [
            industry_note.to_owned(),
            factory_note("acme-api"),
            factory_note("acme-web")
        ]
    );
}

/// A key like `[patrol]` is not ignored: a typo of the table is refused as
/// any unknown table is.
#[test]
fn a_table_like_the_patrol_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[patrols]\ntargets = []\n"),
    );
    refused(&repo, "unknown field `patrols`");
}

// --- The industrial engineer's `[engineer]`, which 2.0 ignores -----------

/// A 1.0.x `[engineer]` with its limits.
fn engineer_section(limits: &str) -> String {
    format!(
        "\n[engineer]\nscore_model = \"arex-2\"\ncheck_model = \"arex-2\"\npool = \"deep\"\n\
         factories = [\"acme-shop\"]\n\n[engineer.limits]\n{limits}\n"
    )
}

/// A 1.0.x `[engineer]` with its limits loads with one note, turns on no
/// feature, and leaves the settings as they are without it; so does a
/// value 1.0 would have refused, since nothing in it is checked.
#[test]
fn a_1_0_engineer_section_is_ignored_with_a_note() {
    for limits in ["tokens_per_day = 2000000", "tokens_per_day = \"lots\""] {
        let repo = workshop_repo();
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        repo.write(
            "industry.toml",
            &format!("{text}{}", engineer_section(limits)),
        );
        let mut s = repo.load().unwrap_or_else(|p| panic!("{limits}: {p:#?}"));
        assert_eq!(s.notes.len(), 1, "{:#?}", s.notes);
        assert!(
            s.notes[0].starts_with(
                "industry.toml: [engineer] is ignored, since 2.0 scores no cycles; take it out"
            ),
            "{:#?}",
            s.notes
        );
        assert!(!s.features().contains(&"engineer"), "{:?}", s.features());
        s.notes.clear();
        repo.write("industry.toml", &text);
        assert_eq!(s, repo.load().unwrap());

        // The front proxy's read of the same file takes it too.
        let repo = front_repo();
        repo.write(
            "industry.toml",
            &format!("{INDUSTRY}{FRONT}{}", engineer_section(limits)),
        );
        assert!(settings::front(repo.path()).is_ok(), "{limits}");
    }
}

// --- One GitHub App: `[adapter]` ----------------------------------------------

#[test]
fn github_section_reads_app_id() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let s = repo.load().unwrap();
    assert_eq!(s.github, Some(settings::AdapterApp { app_id: 1 }));
    assert_eq!(settings::GITHUB_APP_KEY, "INDUSTRY_GITHUB_APP_KEY");
    assert_eq!(settings::GITHUB_CLIENT_ID, "INDUSTRY_GITHUB_CLIENT_ID");
    assert_eq!(
        settings::GITHUB_CLIENT_SECRET,
        "INDUSTRY_GITHUB_CLIENT_SECRET"
    );
    assert!(s.notes.is_empty(), "{:?}", s.notes);

    rewrite_industry(&repo, "app_id = 1", "app_id = 0");
    refused(&repo, "[adapter] app_id 0 is not an ID");
    rewrite_industry(&repo, "app_id = 0", "app_id = 1\nextra = 2");
    refused(&repo, "unknown field");
}

#[test]
fn settings_without_github_load_with_a_note_and_the_app_id_is_asked_at_use() {
    let repo = Repo::new();
    repo.factory("acme-web");
    rewrite_industry(&repo, "[adapter]\napp_id = 1\n", "");
    let s = repo
        .load()
        .expect("a missing [adapter] is no load error, as in 1.0");
    assert_eq!(s.github, None);
    let warn = "industry.toml has no [adapter]: add [adapter] app_id in the settings repository and let the merge reach this host; until then nothing that acts as the app runs";
    assert_eq!(
        s.notes.iter().filter(|n| *n == warn).count(),
        1,
        "{:#?}",
        s.notes
    );
    // [adapter] app_id is the one place: the refusal names the settings repository.
    let e = settings::app_id(&s).unwrap_err();
    assert!(e.contains("settings repository"), "{e}");
    assert_eq!(settings::app_id(&Repo::new().load().unwrap()), Ok(1));
    // No factory, and nothing that acts as the app: nothing to say.
    let bare = Repo::new();
    rewrite_industry(&bare, "[adapter]\napp_id = 1\n", "");
    assert!(bare.load().unwrap().notes.iter().all(|n| n != warn));
}

/// The per-role apps' settings from before the one app are unknown fields:
/// 1.0 refused each at load, so no 1.0.x tree holds one. The concierge's
/// went with `[concierge]`, which 2.0 ignores whole.
#[test]
fn the_per_role_apps_settings_are_unknown_fields() {
    let workshop = |key: &str| {
        let repo = workshop_repo();
        rewrite_industry(
            &repo,
            "pass_minutes = 10\n",
            &format!("pass_minutes = 10\n{key} = 1\n"),
        );
        repo
    };
    let appended = |table: &str| {
        let repo = workshop_repo();
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        repo.write("industry.toml", &format!("{text}\n{table}"));
        repo
    };
    let cases = [
        ("app_id", workshop("app_id")),
        ("installation", workshop("installation")),
        ("login", workshop("login")),
        (
            "login",
            appended(&MILLWRIGHT.replace("[millwright]\n", "[millwright]\nlogin = \"x\"\n")),
        ),
        (
            "client_id",
            appended(
                "[front]\ndomain = \"example.org\"\nlisten = \"127.0.0.1:8400\"\n\
                 client_id = \"Ov23liExample\"\n",
            ),
        ),
    ];
    for (key, repo) in cases {
        let problems = repo.load().unwrap_err().join("\n");
        assert!(
            problems.contains(&format!("unknown field `{key}`")),
            "{key}: {problems}"
        );
        assert!(!problems.contains("is no longer read"), "{problems}");
    }
}

#[test]
fn the_per_role_apps_secrets_are_not_refused() {
    let secrets = "INDUSTRY_GITHUB_APP_INSTALLATION=2\nINDUSTRY_WORKSHOP_APP_KEY=k\n\
                   INDUSTRY_WORKSHOP_CLIENT_ID=i\nINDUSTRY_WORKSHOP_CLIENT_SECRET=s\n\
                   INDUSTRY_CONCIERGE_APP_KEY=k\nINDUSTRY_OAUTH_CLIENT_SECRET=s\n\
                   INDUSTRY_MILLWRIGHT_TOKEN=t\nINDUSTRY_GATEWAY_KEY_X=ok\n\
                   INDUSTRY_GITHUB_APP_KEY=k\nGH_CYCLE_TOKEN=ghp_x\n";
    // industry upgrade unsets them (settings::unused_secrets).
    assert_eq!(settings::refused_secrets(secrets), Vec::<String>::new());
}

#[test]
fn a_persons_token_is_refused() {
    let gh = settings::refused_secrets("GH_TOKEN=t\nINDUSTRY_GATEWAY_KEY_X=a\n");
    assert_eq!(gh.len(), 1, "{gh:?}");
    assert!(gh[0].contains("GH_TOKEN is refused"), "{gh:?}");
}

#[test]
fn app_key_reads_the_apps_name_alone() {
    assert_eq!(
        settings::app_key("INDUSTRY_GITHUB_APP_KEY=new\n").unwrap(),
        "new"
    );
    // A host with neither spelling is a fresh one: the refusal names the
    // new spelling alone.
    let e = settings::app_key("INDUSTRY_WORKSHOP_APP_KEY=old\n").unwrap_err();
    assert!(
        e.contains("INDUSTRY_ADAPTER_APP_KEY is not in industry's secrets"),
        "{e}"
    );
}

// --- The carry of old public names -------------------------------------------

/// The settings file's table row of the carry table, `(kind, old, new)`.
/// The laws of the carry read their names from the table they prove, never
/// from a copy of them.
pub fn carried_table_row() -> (&'static str, &'static str, &'static str) {
    *settings::carry::CARRY
        .iter()
        .find(|(kind, _, _)| *kind == "setting")
        .expect("the carry table carries the settings file's table row")
}

/// The notice line the carry table gives for the settings' table row, with
/// the load's own prefix: the one line a person sees when a file still uses
/// the old name.
fn carry_note(file: &str) -> String {
    let (kind, old, _) = carried_table_row();
    format!(
        "{file}: {}",
        settings::carry::notice(kind, old).expect("the row has its notice")
    )
}

/// One law per row of the carry table, driven by the table itself: each
/// carried old name answers with its new one, and its notice is the one
/// line the release that still reads it says. A name the table does not
/// carry is no old name at all.
#[test]
fn every_carried_name_answers_with_its_new_one_and_its_notice() {
    assert!(!settings::carry::CARRY.is_empty(), "the table carries rows");
    for (kind, old, new) in settings::carry::CARRY {
        assert_eq!(settings::carry::current(kind, old), Some(*new), "{old}");
        let n = settings::carry::notice(kind, old).expect("a carried name has its notice");
        assert_eq!(
            n,
            format!(
                "{kind} `{old}` is deprecated since 2.2: use `{new}`. The old name is still \
                 read; a later release ends that and says so one release ahead."
            ),
            "{old}"
        );
        // The new name is not itself an old name, and other kinds read
        // nothing from the row.
        assert_eq!(settings::carry::current(kind, new), None, "{new}");
        assert!(settings::carry::notice("word", old).is_none(), "{old}");
    }
}

/// The settings file's carried table row: an industry.toml that still holds
/// the table under its old name reads as the same settings under the new
/// one, byte-equal apart from the one notice line.
#[test]
fn a_carried_github_section_reads_as_adapter_and_says_so() {
    let now = Repo::new();
    now.factory("acme-web");
    let now = now.load().unwrap();
    assert!(now.notes.is_empty(), "{:?}", now.notes);
    let repo = Repo::new();
    repo.factory("acme-web");
    let (_, old, new) = carried_table_row();
    rewrite_industry(
        &repo,
        &format!("{new}\napp_id = 1\n"),
        &format!("{old}\napp_id = 1\n"),
    );
    let carried = repo.load().unwrap();
    // The same input, the same answers: every field of the settings, and
    // the ID the commands act as.
    assert_eq!(carried.github, now.github);
    assert_eq!(settings::app_id(&carried).unwrap(), 1);
    assert_eq!(
        carried.notes.len(),
        now.notes.len() + 1,
        "{:?}",
        carried.notes
    );
    assert!(
        carried
            .notes
            .iter()
            .any(|n| *n == carry_note("industry.toml")),
        "{:?}",
        carried.notes
    );
    // The table under its new name says nothing: it is not deprecated.
    let clean = Repo::new();
    clean.factory("acme-web");
    assert!(
        !clean
            .load()
            .unwrap()
            .notes
            .iter()
            .any(|n| n.contains("deprecated")),
        "the new name is no notice's subject"
    );
}

/// Both tables at once: the load takes the new name's table, the new name
/// wins, and the old one is still said as deprecated.
#[test]
fn both_tables_stand_with_the_new_name_winning_and_the_old_still_said() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let text = std::fs::read_to_string(repo.0.join("industry.toml")).unwrap();
    let (_, old, _) = carried_table_row();
    repo.write("industry.toml", &format!("{text}\n{old}\napp_id = 2\n"));
    let s = repo.load().unwrap();
    assert_eq!(s.github, Some(settings::AdapterApp { app_id: 1 }));
    assert!(
        s.notes.iter().any(|n| *n == carry_note("industry.toml")),
        "{:?}",
        s.notes
    );
}

/// A factory's carried table in its `factory.toml`, the same row of the
/// carry table read at the factory's file.
#[test]
fn a_carried_factory_github_section_reads_as_adapter_and_says_so() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let (_, old, _) = carried_table_row();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n{old}\napp_id = 77\nslug = \"acme-web\"\n"),
    );
    let s = repo.load().unwrap();
    let app = s.factories["acme-web"].app.clone().unwrap();
    assert_eq!((app.app_id, app.login().as_str()), (77, "acme-web[bot]"));
    assert!(
        s.notes
            .iter()
            .any(|n| *n == carry_note("factories/acme-web/factory.toml")),
        "{:?}",
        s.notes
    );
}

/// Both tables stand in one factory's `factory.toml`, with different IDs:
/// the new name's table wins and the old one is still said as deprecated,
/// the way the host's own file is said, as the App's secrets answer their
/// two spellings.
#[test]
fn a_factory_holding_both_tables_reads_the_new_one_and_says_the_old() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let (_, old, new) = carried_table_row();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!(
            "{FACTORY}\n{new}\napp_id = 78\nslug = \"acme-web\"\n\n{old}\napp_id = 77\nslug = \"acme-web\"\n"
        ),
    );
    let s = repo.load().unwrap();
    let app = s.factories["acme-web"].app.clone().unwrap();
    assert_eq!(
        (app.app_id, app.login().as_str()),
        (78, "acme-web[bot]"),
        "the new name wins"
    );
    assert!(
        s.notes
            .iter()
            .any(|n| *n == carry_note("factories/acme-web/factory.toml")),
        "the old table is still said: {:?}",
        s.notes
    );
}

/// An old name that nothing reads has no row and no notice: a notice says
/// "still read", and it would not be true of these. The folder of the
/// settings pull is taken away by the next `workshop create`, and the two
/// secrets are unset by the upgrade.
#[test]
fn a_name_that_nothing_reads_is_not_carried() {
    assert_eq!(settings::carry::current("state", "pull-gh"), None);
    assert_eq!(settings::carry::notice("state", "pull-gh"), None);
    for (old, new) in settings::UNREAD_SECRETS {
        assert_eq!(settings::carry::notice("variable", old), None);
        assert!(
            !settings::APP_SECRET_PAIRS
                .iter()
                .any(|pair| pair.0 == old || pair.1 == new),
            "{old} stands among the secrets that are read"
        );
    }
}

/// The two flags of the workshop that did something once: the line says
/// that they do nothing, and not that they are read or will be.
#[test]
fn a_flag_that_does_nothing_says_so_and_may_come_out() {
    for flag in ["--github-api", "--github-web"] {
        assert_eq!(
            settings::gone_notice("flag", flag).as_deref(),
            Some(&*format!(
                "flag `{flag}` does nothing any more, and may come out"
            ))
        );
    }
    assert_eq!(settings::gone_notice("flag", "--relay"), None);
}

/// The owner-held App secrets stand in one place: each old spelling that is
/// read beside its new one.
#[test]
fn the_secret_pairs_stand_in_one_place() {
    assert_eq!(
        settings::APP_SECRET_PAIRS.to_vec(),
        [
            (settings::GITHUB_APP_KEY, settings::ADAPTER_APP_KEY),
            (settings::GITHUB_CLIENT_ID, settings::ADAPTER_CLIENT_ID),
            (
                settings::GITHUB_CLIENT_SECRET,
                settings::ADAPTER_CLIENT_SECRET
            ),
        ],
        "every pair old-then-new, in the one table"
    );
    for which in [
        settings::AppSecret::Key,
        settings::AppSecret::ClientId,
        settings::AppSecret::ClientSecret,
    ] {
        let [new, old] = which.names();
        assert!(
            settings::APP_SECRET_PAIRS.contains(&(old, new)),
            "{new} answers to {old} in the table"
        );
    }
}

/// The contract's block of the names 2.2 renamed and the tables of the code
/// cannot part. Its first half holds the names that are still read, those of
/// the carry and of the secret pairs, and its second half those that are
/// not: the unread secrets, the pull's old folder and the flags. Every name of the
/// tables stands in its half with its backticks, every backticked name of a
/// half is one of that half's, and no release is named as the end.
#[test]
fn the_contract_and_the_carry_tables_cannot_part() {
    let page = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/contract.md"
    ))
    .expect("the contract stands in the repository");
    let block = page
        .split_once("**What 2.2 renames.**")
        .and_then(|(_, rest)| rest.split_once("\n## "))
        .map(|(b, _)| b)
        .expect("the contract holds the block of the names 2.2 renamed");
    let (read, not_read) = block
        .split_once("Old names that are not read")
        .expect("the block parts the names that are read from those that are not");
    let words = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = "The old names are still read, each with a notice. Rename them now: a later \
               release ends them and says so one release ahead.";
    assert!(words(read).contains(end), "the block does not say: {end}");
    assert!(
        !words(block).contains("2.3"),
        "the block names a release as the end"
    );
    let named = |half: &str| -> Vec<String> {
        half.split('`')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    };
    let tables: [(&str, Vec<&str>, Vec<&str>); 2] = [
        (
            read,
            settings::carry::CARRY
                .iter()
                .map(|(_, old, _)| *old)
                .chain(settings::APP_SECRET_PAIRS.iter().map(|(old, _)| *old))
                .collect(),
            settings::carry::CARRY
                .iter()
                .map(|(_, _, new)| *new)
                .chain(["INDUSTRY_ADAPTER_"])
                .collect(),
        ),
        (
            not_read,
            settings::UNREAD_SECRETS
                .iter()
                .flat_map(|(old, new)| [*old, *new])
                .chain(["pull-gh"])
                .chain(settings::GONE.iter().map(|(_, old)| *old))
                .collect(),
            vec!["[adapter] app_id", "pull-adapter", "workshop create"],
        ),
    ];
    for (half, olds, beside) in tables {
        let named = named(half);
        for old in &olds {
            assert!(
                named.iter().any(|n| n.as_str() == *old),
                "{old} is not in its half"
            );
        }
        for n in &named {
            assert!(
                olds.contains(&n.as_str()) || beside.contains(&n.as_str()),
                "`{n}` stands in the wrong half, or in no table of the code"
            );
        }
    }
    assert!(
        words(block).contains("within 2.x a name is only added"),
        "the block keeps the rule for every other name"
    );
}

/// The owner-held App secrets: each pair in `APP_SECRET_PAIRS` is read under
/// both spellings, the new name winning when both are set. A value of spaces
/// only is unset, as the load has always read it.
#[test]
fn app_secrets_read_both_spellings_and_the_new_name_wins() {
    for which in [
        settings::AppSecret::Key,
        settings::AppSecret::ClientId,
        settings::AppSecret::ClientSecret,
    ] {
        let [new, old] = which.names();
        assert_ne!(new, old, "a pair holds two spellings");
        assert_eq!(
            settings::app_secret("INDUSTRY_GATEWAY_KEY_X=a\n", which),
            None
        );
        assert_eq!(
            settings::app_secret(&format!("{old}=old\n"), which).as_deref(),
            Some("old"),
            "the old spelling still speaks"
        );
        assert_eq!(
            settings::app_secret(&format!("{new}=new\n"), which).as_deref(),
            Some("new")
        );
        assert_eq!(
            settings::app_secret(&format!("{old}=old\n{new}=new\n"), which).as_deref(),
            Some("new"),
            "the new name wins"
        );
        assert_eq!(
            settings::app_secret(&format!("{old}=  \n{new}= \n"), which),
            None,
            "a value of spaces only is unset, both spellings"
        );
    }
    // The key's pair is what `app_key` reads; where the old spelling speaks
    // it goes on with its notice, and a host with neither is refused under
    // the new spelling alone.
    assert_eq!(
        settings::app_key("INDUSTRY_GITHUB_APP_KEY=old\nINDUSTRY_ADAPTER_APP_KEY=new\n").unwrap(),
        "new"
    );
    assert_eq!(
        settings::app_key("INDUSTRY_ADAPTER_APP_KEY=only-new\n").unwrap(),
        "only-new"
    );
    assert!(
        settings::app_key("INDUSTRY_ADAPTER_APP_KEY=  \nINDUSTRY_GITHUB_APP_KEY=old\n").unwrap()
            == "old",
        "a new name of spaces only does not hide the old one"
    );
    let e = settings::app_key("INDUSTRY_WORKSHOP_APP_KEY=old\n").unwrap_err();
    assert!(
        e.contains("INDUSTRY_ADAPTER_APP_KEY is not in industry's secrets"),
        "{e}"
    );
}

/// The same pair read from files: the file of the new name under the folder
/// wins over the old one's, and a folder with neither is a fresh host's,
/// refused with the new name alone.
#[test]
fn app_secret_files_read_both_spellings_and_the_new_name_wins() {
    let dir = testing::TestDir::new("settings-app-secret-files");
    let [new, old] = settings::AppSecret::Key.names();
    let put = |name: &str, value: &str| {
        let p = dir.path().join(name);
        std::fs::write(&p, value).unwrap();
        std::fs::set_permissions(&p, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    };
    let rm = |name: &str| {
        let _ = std::fs::remove_file(dir.path().join(name));
    };
    rm(new);
    rm(old);
    let e = settings::app_secret_file(dir.path(), settings::AppSecret::Key).unwrap_err();
    assert!(e.contains(new), "neither file: the new name is said: {e}");
    put(old, "old\n");
    assert_eq!(
        settings::app_secret_file(dir.path(), settings::AppSecret::Key).unwrap(),
        "old",
        "the file's trailing newline is trimmed, as the load reads it"
    );
    put(new, "new\n");
    assert_eq!(
        settings::app_secret_file(dir.path(), settings::AppSecret::Key).unwrap(),
        "new"
    );
    rm(new);
    assert_eq!(
        settings::app_secret_file(dir.path(), settings::AppSecret::Key).unwrap(),
        "old"
    );
}

// --- The model of each role --------------------------------------------------

const ROLE_MODELS: &str = r#"{"providers":{"fleet":{"baseUrl":"http://x/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"small-model"},{"id":"coder"},{"id":"reviewer"}]}}}"#;
const ENV_NO_MODEL: &str =
    "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice bob\"\n";

/// A gateway on ROLE_MODELS, `extra` added to industry.toml, and factory
/// acme-web on industry's models with an instance.env that names no model.
fn roles_repo(extra: &str) -> Repo {
    roles_repo_in(Repo::new(), extra)
}

/// [`roles_repo`] in `repo`.
fn roles_repo_in(repo: Repo, extra: &str) -> Repo {
    with_gateway(&repo);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{extra}"));
    repo.write("models.json", ROLE_MODELS);
    repo.factory("acme-web");
    repo.remove("factories/acme-web/models.json");
    repo.write("factories/acme-web/instance.env", ENV_NO_MODEL);
    repo
}

fn lines(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn industry_models_give_each_role_its_model_and_provider() {
    let repo = roles_repo("\n[models]\ndefault = \"small-model\"\ndeveloper = \"coder\"\n");
    let s = repo.load().unwrap();
    assert_eq!(
        s.model_lines(&s.factories["acme-web"]).unwrap(),
        lines(&[
            ("PI_ENSEMBLE_SUBAGENT_MODEL", "small-model"),
            ("PI_ENSEMBLE_SUBAGENT_PROVIDER", "fleet"),
            ("PI_ENSEMBLE_MODEL_DEVELOPER", "coder"),
            ("PI_ENSEMBLE_PROVIDER_DEVELOPER", "fleet"),
        ])
    );
}

#[test]
fn a_factorys_models_win_key_by_key() {
    let repo = roles_repo("\n[models]\ndefault = \"small-model\"\ndeveloper = \"coder\"\n");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!(
            "{FACTORY}\n[models]\ndeveloper = \"reviewer\"\ncode_review_specialist = \"coder\"\n"
        ),
    );
    let s = repo.load().unwrap();
    assert_eq!(
        s.model_lines(&s.factories["acme-web"]).unwrap(),
        lines(&[
            ("PI_ENSEMBLE_MODEL_CODE_REVIEW_SPECIALIST", "coder"),
            ("PI_ENSEMBLE_PROVIDER_CODE_REVIEW_SPECIALIST", "fleet"),
            ("PI_ENSEMBLE_SUBAGENT_MODEL", "small-model"),
            ("PI_ENSEMBLE_SUBAGENT_PROVIDER", "fleet"),
            ("PI_ENSEMBLE_MODEL_DEVELOPER", "reviewer"),
            ("PI_ENSEMBLE_PROVIDER_DEVELOPER", "fleet"),
        ])
    );
}

#[test]
fn without_models_the_instance_names_its_own() {
    let repo = roles_repo("");
    repo.write("factories/acme-web/instance.env", MILLWRIGHT_ENV);
    let s = repo.load().unwrap();
    assert!(s.models.0.is_empty());
    assert!(s.model_lines(&s.factories["acme-web"]).unwrap().is_empty());
}

#[test]
fn models_settings_fail_closed() {
    refused(
        &roles_repo("\n[models]\ndefault = \"small-model\"\nreviewer = \"coder\"\n"),
        "models \"reviewer\" is not a role",
    );
    refused(
        &roles_repo("\n[models]\ndefault = \"small-model\"\ndeveloper = \"nope\"\n"),
        "industry.toml: models developer \"nope\" is not a model of models.json",
    );
    refused(
        &roles_repo("\n[models]\ndefault = \"has space\"\n"),
        "is not a model id",
    );
    // What [models] sets, the factory's own copy must not.
    let repo = roles_repo("\n[models]\ndefault = \"small-model\"\n");
    repo.write("factories/acme-web/instance.env", MILLWRIGHT_ENV);
    refused(
        &repo,
        "factories/acme-web/instance.env: PI_ENSEMBLE_SUBAGENT_MODEL is set by [models]; take it out",
    );
    // A factory's own key is checked as industry's are.
    let repo = roles_repo("\n[models]\ndefault = \"small-model\"\n");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[models]\nops = \"missing\"\n"),
    );
    refused(
        &repo,
        "models ops \"missing\" is not a model of models.json",
    );
}

#[test]
fn a_model_two_providers_offer_is_refused() {
    let repo = roles_repo("\n[models]\ndefault = \"small-model\"\n");
    repo.write(
        "models.json",
        r#"{"providers":{"fleet":{"baseUrl":"http://x/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"small-model"}]},"other":{"baseUrl":"http://y/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"small-model"}]}}}"#,
    );
    refused(&repo, "is offered by providers fleet, other");
}

#[test]
fn models_need_a_gateway() {
    let repo = Repo::new();
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[models]\ndefault = \"small-model\"\n"),
    );
    refused(
        &repo,
        "[models] names models of industry's models.json, and there is no [gateway]",
    );
}

/// A models.json whose line 3 holds `value` where a list of models
/// stands, so the reader's error quotes it. Each `before` is JSON's own
/// writing of what stands before the token: nothing, a line end and a
/// colour code, which the reader's error writes out again.
fn models_of_the_wrong_shape(value: &str) -> Vec<String> {
    ["", r"x\n", r"\u001b[31m"]
        .iter()
        .map(|before| {
            format!(
                "{{\"providers\": {{\n\"fleet\": {{\"baseUrl\": \"http://x/v1\", \"apiKey\": \"$TEHAS_MODEL_KEY_GATEWAY\",\n\"models\": \"{before}{value}\"}}\n}}}}\n"
            )
        })
        .collect()
}

/// A factory's own models.json that its model lines cannot read is
/// refused with the reader's error, the token in it hidden and the line's
/// number still said. The load refuses a token in the file before this
/// reads it, so here the file changes after the load.
#[test]
fn a_factory_models_json_of_the_wrong_shape_gives_no_lines_and_no_secret() {
    let sample = redact::secret_samples()
        .into_iter()
        .find(|s| s.shape == redact::Shape::HostToken)
        .expect("the corpus has a host's token");
    let mut shown = Vec::new();
    for text in models_of_the_wrong_shape(&sample.value) {
        let repo = roles_repo("\n[models]\ndefault = \"coder\"\n");
        repo.write("factories/acme-web/models.json", MODELS_WITH_IDS);
        repo.write("factories/acme-web/instance.env", MILLWRIGHT_ENV);
        repo.write(
            "factories/acme-web/factory.toml",
            &format!("{FACTORY}\n[models]\ndeveloper = \"small-model\"\n"),
        );
        let s = repo.load().unwrap();
        repo.write("factories/acme-web/models.json", &text);
        let e = s.model_lines(&s.factories["acme-web"]).unwrap_err();
        assert!(
            e.contains("models.json: ") && e.contains("line 3"),
            "{text:?}: {e}"
        );
        shown.extend(sample.shows_in(&e).then_some(e));
    }
    assert!(shown.is_empty(), "the token shows in {shown:#?}");
}

/// The corpus's secrets that stand in words around them: a name's value,
/// what follows `Bearer`, a header's value and a link's password, each
/// also with the digits of its value taken out, and then in lower case,
/// as letters alone after a name in lower case pass the load's look for a
/// secret. Each comes with its whole text as JSON writes it inside a
/// string.
fn worded_secrets() -> Vec<(redact::Sample, String)> {
    let worded = redact::secret_samples().into_iter().filter(|s| {
        matches!(
            s.shape,
            redact::Shape::NamedValue
                | redact::Shape::Bearer
                | redact::Shape::Authorization
                | redact::Shape::UrlPassword
        )
    });
    let mut out = Vec::new();
    for s in worded {
        let letters: String = s.value.chars().filter(|c| !c.is_ascii_digit()).collect();
        let lettered = redact::Sample {
            shape: s.shape,
            text: s.text.replace(&s.value, &letters),
            value: letters,
        };
        let lowered = redact::Sample {
            shape: s.shape,
            text: lettered.text.to_lowercase(),
            value: lettered.value.to_lowercase(),
        };
        for s in [s, lettered, lowered] {
            let written = serde_json::to_string(&s.text).unwrap();
            let inside = written[1..written.len() - 1].to_owned();
            if !out.iter().any(|(_, w)| *w == inside) {
                out.push((s, inside));
            }
        }
    }
    out
}

/// Industry's own models.json, which the gateway reads, of the wrong
/// shape: the load refuses it with the reader's error, which quotes the
/// string it stopped at. A secret in it is hidden, and the line's number
/// is still said.
#[test]
fn the_gateways_models_json_of_the_wrong_shape_is_said_without_its_secret() {
    // Those the load's look passes reach the gateway's reader: a name's
    // value and a bearer's token among them.
    let passed: Vec<_> = worded_secrets()
        .into_iter()
        .filter(|(s, _)| redact::holds_secret(&s.text).is_none())
        .collect();
    for shape in [redact::Shape::NamedValue, redact::Shape::Bearer] {
        assert!(
            passed.iter().any(|(s, _)| s.shape == shape),
            "no {shape:?} passes the load's look"
        );
    }
    let mut shown = Vec::new();
    for (sample, inside) in passed {
        for text in models_of_the_wrong_shape(&inside) {
            let repo = roles_repo("");
            repo.write("models.json", &text);
            let problems = repo.load().err().unwrap_or_default();
            assert!(
                problems
                    .iter()
                    .any(|p| p.starts_with("models.json: ") && p.contains("line 3")),
                "{text:?}: {problems:#?}"
            );
            shown.extend(problems.into_iter().filter(|p| sample.shows_in(p)));
        }
    }
    assert!(shown.is_empty(), "a secret shows in {shown:#?}");
}

/// A reader's error names the file by its whole path, as it stands, even
/// where a folder's name looks like a secret: only the error is masked.
#[test]
fn a_models_json_of_the_wrong_shape_is_named_by_its_whole_path() {
    let (folder, _) = worded_secrets()
        .into_iter()
        .find(|(s, _)| {
            s.shape == redact::Shape::NamedValue && !s.text.contains([' ', '"', '\\', '/'])
        })
        .expect("the corpus has a name's value in one word");
    assert_ne!(redact::mask(&folder.text), folder.text, "it looks secret");
    let repo = roles_repo_in(
        Repo(testing::TestDir::new(&folder.text)),
        "\n[models]\ndefault = \"coder\"\n",
    );
    repo.write("factories/acme-web/models.json", MODELS_WITH_IDS);
    repo.write("factories/acme-web/instance.env", MILLWRIGHT_ENV);
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[models]\ndeveloper = \"small-model\"\n"),
    );
    let s = repo.load().unwrap();
    let (sample, inside) = worded_secrets()
        .into_iter()
        .find(|(s, _)| s.shape == redact::Shape::Bearer)
        .expect("the corpus has a bearer's token");
    let text = models_of_the_wrong_shape(&inside).remove(0);
    repo.write("factories/acme-web/models.json", &text);
    let e = s.model_lines(&s.factories["acme-web"]).unwrap_err();
    let path = repo.path().join("factories/acme-web/models.json");
    assert!(e.starts_with(&format!("{}: ", path.display())), "{e}");
    assert!(e.contains("line 3"), "{e}");
    assert!(!sample.shows_in(&e), "{e}");
}

#[test]
fn a_factory_with_its_own_models_takes_only_its_own_keys() {
    let repo = roles_repo("\n[models]\ndefault = \"coder\"\n");
    // Its own models.json, which has no coder: industry's default is not its.
    repo.write("factories/acme-web/models.json", MODELS_WITH_IDS);
    repo.write("factories/acme-web/instance.env", MILLWRIGHT_ENV);
    let s = repo.load().unwrap();
    assert!(s.model_lines(&s.factories["acme-web"]).unwrap().is_empty());

    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[models]\ndeveloper = \"small-model\"\n"),
    );
    let s = repo.load().unwrap();
    assert_eq!(
        s.model_lines(&s.factories["acme-web"]).unwrap(),
        lines(&[
            ("PI_ENSEMBLE_MODEL_DEVELOPER", "small-model"),
            ("PI_ENSEMBLE_PROVIDER_DEVELOPER", "fleet"),
        ])
    );
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[models]\ndeveloper = \"coder\"\n"),
    );
    refused(&repo, "(factories/acme-web/models.json)");
}

/// industry.toml's pool main with its two servers' models as given.
fn serving(repo: &Repo, first: &str, second: &str) {
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let text = text
        .replace(
            "token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\" }",
            &format!("token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\"{first} }}"),
        )
        .replace(
            "{ url = \"http://fleet.example/v1\" }",
            &format!("{{ url = \"http://fleet.example/v1\"{second} }}"),
        );
    repo.write("industry.toml", &text);
}

#[test]
fn a_server_may_name_the_models_it_takes() {
    let repo = roles_repo("\n[models]\ndefault = \"small-model\"\ndeveloper = \"coder\"\n");
    serving(
        &repo,
        ", models = [\"coder\"]",
        ", models = [\"small-model\"]",
    );
    let s = repo.load().unwrap();
    let g = s.gateway.unwrap();
    assert_eq!(g.servers["main"][0].models, Some(vec!["coder".to_owned()]));
    assert_eq!(
        g.servers["main"][1].models,
        Some(vec!["small-model".to_owned()])
    );
    assert_eq!(
        g.servers["slow"][0].models, None,
        "a server with no list takes all"
    );
}

#[test]
fn every_model_a_factory_runs_on_needs_a_server_of_its_pool() {
    let repo = roles_repo("\n[models]\ndefault = \"small-model\"\ndeveloper = \"coder\"\n");
    serving(
        &repo,
        ", models = [\"small-model\"]",
        ", models = [\"small-model\"]",
    );
    refused(
        &repo,
        "factories/acme-web: PI_ENSEMBLE_MODEL_DEVELOPER \"coder\" is served by no server of pool main",
    );
    // So does one its instance.env names.
    let repo = roles_repo("");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{MILLWRIGHT_ENV}PI_ENSEMBLE_MODEL_OPS=reviewer\n"),
    );
    serving(&repo, ", models = [\"small-model\"]", "");
    repo.load().unwrap();
    serving(&repo, "", ", models = [\"coder\"]");
    refused(
        &repo,
        "PI_ENSEMBLE_MODEL_OPS \"reviewer\" is served by no server of pool main",
    );
}

/// The models an instance.env names are read as the shell reads the file:
/// a line of a here document names none.
#[test]
fn a_here_document_line_names_no_model_a_server_must_serve() {
    let repo = roles_repo("");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{MILLWRIGHT_ENV}cat >/dev/null <<EOF\nPI_ENSEMBLE_MODEL_OPS=large-model\nEOF\n"),
    );
    serving(
        &repo,
        ", models = [\"small-model\"]",
        ", models = [\"coder\"]",
    );
    repo.load().unwrap();
}

#[test]
fn server_models_fail_closed() {
    let repo = roles_repo("");
    repo.write("factories/acme-web/instance.env", MILLWRIGHT_ENV);
    serving(&repo, ", models = []", "");
    refused(&repo, "has models = [], so it takes no call");
    let repo = roles_repo("");
    repo.write("factories/acme-web/instance.env", MILLWRIGHT_ENV);
    serving(&repo, ", models = [\"ghost\"]", "");
    refused(
        &repo,
        "names \"ghost\", which is not a model of models.json",
    );
}

#[test]
fn the_workshops_models_need_a_server_too() {
    let repo = millwright_repo();
    repo.write("models.json", ROLE_MODELS);
    serving(&repo, ", models = [\"coder\"]", ", models = [\"coder\"]");
    refused(
        &repo,
        "industry.toml: millwright model \"small-model\" is served by no server of pool main",
    );
}

// --- A factory's own app: `[adapter]` in factory.toml -------------------------

#[test]
fn a_factory_may_name_an_app_of_its_own() {
    let repo = Repo::new();
    repo.factory("acme-web");
    assert_eq!(repo.load().unwrap().factories["acme-web"].app, None);
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[adapter]\napp_id = 77\nslug = \"acme-web\"\n"),
    );
    let app = repo.load().unwrap().factories["acme-web"]
        .app
        .clone()
        .unwrap();
    assert_eq!((app.app_id, app.login().as_str()), (77, "acme-web[bot]"));
}

#[test]
fn a_factorys_app_is_an_id_and_a_slug_and_not_industrys() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let github = |lines: &str| {
        repo.write(
            "factories/acme-web/factory.toml",
            &format!("{FACTORY}\n[adapter]\n{lines}"),
        );
    };
    github("app_id = 0\nslug = \"acme-web\"\n");
    refused(
        &repo,
        "acme-web/factory.toml: [adapter] app_id 0 is not an ID",
    );
    github("app_id = 1\nslug = \"acme-web\"\n");
    refused(&repo, "[adapter] app_id 1 is industry's own app");
    github("app_id = 77\nslug = \"acme web\"\n");
    refused(&repo, "[adapter] slug \"acme web\" is not an app's slug");
    github("app_id = 77\nslug = \"acme_web\"\n");
    refused(&repo, "[adapter] slug \"acme_web\" is not an app's slug");
    github("app_id = 77\n");
    refused(&repo, "slug");
    github("app_id = 77\nslug = \"acme-web\"\ninstallation = 3\n");
    refused(&repo, "installation");
}

#[test]
fn a_factorys_app_key_is_named_with_the_command_that_sets_it() {
    let key = settings::factory_app_key("INDUSTRY_FACTORY_APP_KEY=abc\n", "acme-web");
    assert_eq!(key, Ok("abc".to_owned()));
    let e = settings::factory_app_key("INDUSTRY_GITHUB_APP_KEY=abc\n", "acme-web").unwrap_err();
    assert!(
        e.contains("sudo industry secrets set INDUSTRY_FACTORY_APP_KEY --factory acme-web"),
        "{e}"
    );
}

#[test]
fn a_factory_posts_as_its_own_app_or_as_industrys() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[adapter]\napp_id = 77\nslug = \"acme-web\"\n"),
    );
    let s = repo.load().unwrap();
    assert_eq!(s.bot_of("acme-web", "acme-industry[bot]"), "acme-web[bot]");
    assert_eq!(
        s.bot_of("acme-api", "acme-industry[bot]"),
        "acme-industry[bot]"
    );
}

/// 1.0 read a factory's `[workshop] retract_links`; 2.0 always retracts the
/// app's links no marker names, so it ignores the key with a note for each
/// factory that holds it. The note says what changes where it held them
/// off, since the load reads no value of it.
#[test]
fn retract_links_is_ignored_with_a_note_for_each_factory() {
    let repo = workshop_repo();
    repo.factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nretract_links = false\n"),
    );
    repo.write(
        "factories/acme-api/factory.toml",
        &format!("{FACTORY}\n[workshop]\nretract_links = true\n"),
    );
    let s = repo.load().unwrap();
    assert_eq!(s.notes.len(), 2, "{:#?}", s.notes);
    for (note, factory) in s.notes.iter().zip(["acme-api", "acme-web"]) {
        assert!(
            note.starts_with(&format!(
                "factories/{factory}/factory.toml: [workshop] retract_links is ignored, since \
                 the workshop always retracts a \"blocked by\" link its app wrote that no \
                 blocked marker names; where it was false, those links are now retracted;"
            )),
            "{note}"
        );
    }
    assert!(settings::rewrite(repo.path()).unwrap().changes.is_empty());
}

// --- Keys travel only to safe hosts (#1080, #1082, #1083, #1179) -----------

/// A key goes over plain http only to a local address. Each URL of the
/// settings a key goes to is held to it, and the words name the fix.
#[test]
fn a_gateway_url_on_a_public_address_in_plain_http_is_refused() {
    let repo = Repo::new();
    with_gateway(&repo);
    rewrite_industry(
        &repo,
        "url = \"http://192.0.2.1:8480/\"",
        "url = \"http://8.8.8.8:8480/\"",
    );
    let e = repo.load().unwrap_err().join("\n");
    assert!(
        e.contains("industry.toml: gateway url")
            && e.contains("8.8.8.8")
            && e.contains("use https"),
        "{e}"
    );
    // The same address over https, the bridge's, and this machine's all load.
    for url in [
        "https://8.8.8.8:8480/",
        "http://192.0.2.1:8480/",
        "http://127.0.0.1:8480/",
    ] {
        let repo = Repo::new();
        with_gateway(&repo);
        rewrite_industry(
            &repo,
            "url = \"http://192.0.2.1:8480/\"",
            &format!("url = \"{url}\""),
        );
        repo.load().unwrap_or_else(|e| panic!("{url}: {e:?}"));
    }
}

#[test]
fn a_model_server_with_a_token_in_plain_http_off_the_network_is_refused() {
    let repo = Repo::new();
    with_gateway(&repo);
    rewrite_industry(
        &repo,
        "{ url = \"https://llm.example/v1\", token_env",
        "{ url = \"http://llm.example/v1\", token_env",
    );
    let e = repo.load().unwrap_err().join("\n");
    assert!(
        e.contains("pool main: server")
            && e.contains("http://llm.example/v1")
            && e.contains("use https"),
        "{e}"
    );
    // A server with no token is sent no key, and loads in plain http: the
    // fixture's own `http://fleet.example/v1` is one.
    let repo = Repo::new();
    with_gateway(&repo);
    repo.load().unwrap();
    // A token to a private address in plain http loads.
    rewrite_industry(
        &repo,
        "{ url = \"https://llm.example/v1\", token_env",
        "{ url = \"http://198.51.100.20:8080/v1\", token_env",
    );
    repo.load().unwrap();
}

#[test]
fn a_warehouse_off_the_network_in_plain_http_is_refused() {
    let repo = Repo::new();
    with_gateway(&repo);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[archive]\ndir = \"/var/lib/industry/archive\"\n[warehouse]\nurl = \"http://warehouse.example.org:7480\"\n"),
    );
    let e = repo.load().unwrap_err().join("\n");
    assert!(
        e.contains("industry.toml: warehouse url") && e.contains("use https"),
        "{e}"
    );
}

/// The MCP URL of a factory the workshop reads: `MW_MCP_URL`, else the one
/// made from `TEHAS_DOMAIN`. A name in plain http is local only under the
/// landing site's suffix, `[workshop] url`'s.
#[test]
fn a_factory_s_mcp_url_in_plain_http_is_local_only_under_the_landing_site_s_suffix() {
    let landing = "url = \"http://industry.tehas\"\n";
    let with_landing = |repo: &Repo| {
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        repo.write("industry.toml", &format!("{text}{landing}"));
    };
    let mw = |repo: &Repo, more: &str| {
        repo.write(
            "factories/acme-web/millwright.env",
            &format!("MW_REPO=acme/web\nMW_ADAPTER=tehas\n{more}"),
        );
    };
    // Under the suffix, by MW_MCP_URL or by TEHAS_DOMAIN: loads.
    let repo = workshop_repo();
    with_landing(&repo);
    mw(&repo, "MW_MCP_URL=http://acme-web.tehas/mcp\n");
    repo.load().unwrap();
    let repo = workshop_repo();
    with_landing(&repo);
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_DOMAIN=acme-web.tehas\n"),
    );
    repo.load().unwrap();
    // A public name, given or made: refused, with the fix.
    for (more, domain) in [
        ("MW_MCP_URL=http://tehas.app/mcp\n", ""),
        ("", "TEHAS_DOMAIN=tehas.app\n"),
    ] {
        let repo = workshop_repo();
        with_landing(&repo);
        mw(&repo, more);
        repo.write("factories/acme-web/instance.env", &format!("{ENV}{domain}"));
        let e = repo.load().unwrap_err().join("\n");
        assert!(
            e.contains("factories/acme-web: the MCP URL")
                && e.contains("http://tehas.app/mcp")
                && e.contains("use https"),
            "{more}{domain}: {e}"
        );
    }
    // Over https a public name loads; without a landing site in plain http
    // no name is local.
    let repo = workshop_repo();
    mw(&repo, "MW_MCP_URL=https://tehas.app/mcp\n");
    repo.load().unwrap();
    let repo = workshop_repo();
    mw(&repo, "MW_MCP_URL=http://acme-web.tehas/mcp\n");
    assert!(repo.load().is_err());
}

/// A factory that the workshop does not read is checked only when its
/// `millwright.env` names a URL: the millwright reads that one.
#[test]
fn a_millwright_s_mcp_url_is_checked_when_it_is_given() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/millwright.env",
        "MW_REPO=acme/web\nMW_ADAPTER=tehas\nMW_MCP_URL=http://8.8.8.8/mcp\n",
    );
    let e = repo.load().unwrap_err().join("\n");
    assert!(e.contains("factories/acme-web: the MCP URL"), "{e}");
}

// --- The pushed form: what provision pushes into a factory -------------------

/// `text` as industry pushes it.
fn pushed(
    text: &str,
    models: &[(String, String)],
    app_id: u64,
    millwright: Option<&str>,
    concurrency: u32,
) -> String {
    settings::view::instance_env(
        text,
        &settings::view::Pushed {
            models,
            app_id,
            adapter_app_id: false,
            millwright,
            concurrency,
            slice_containers: None,
            plugins: &[],
            upstream: None,
            bot_login: None,
        },
    )
    .unwrap()
}

/// The app lines for app 5, and the size's lines for `n` cycles.
const ID_LINES: &str = "# Set by industry: the app it acts as.\nTEHAS_GITHUB_APP_ID=5\n";
/// The line industry writes for a factory whose own file sets no
/// TEHAS_HOST_ADDR (#2941).
const HOST_LINES: &str = "# Set by industry: the dashboard listens on every address of the machine.\n\
                          TEHAS_HOST_ADDR=0.0.0.0\n";
fn size_lines(n: u32) -> String {
    format!("# Set by industry from the factory's size.\nTEHAS_MAX_CYCLES={n}\n")
}

#[test]
fn the_pushed_instance_env_names_only_the_app_it_acts_as() {
    // A factory's own lines for the app and the millwright's app go.
    let text = format!("{ENV}TEHAS_GITHUB_APP_ID=77\nTEHAS_MILLWRIGHT_APP=other-app\n");
    assert_eq!(
        pushed(&text, &[], 5, None, 1),
        format!("{ENV}{HOST_LINES}{ID_LINES}{}", size_lines(1))
    );
    assert_eq!(
        pushed("", &[], 5, None, 1),
        format!("{HOST_LINES}{ID_LINES}{}", size_lines(1))
    );
    assert_eq!(
        pushed("TEHAS_REPO=acme/web", &[], 5, None, 3),
        format!(
            "TEHAS_REPO=acme/web\n{HOST_LINES}{ID_LINES}{}",
            size_lines(3)
        ),
        "a last line with no newline gets one"
    );
}

/// The app is pushed under the name the release that reads the file reads
/// it by: `TEHAS_ADAPTER_APP_ID` for tehas 2.2, which warns on every call
/// that reads the old name, and the 2.1 name for 2.1, which reads that name
/// alone. Never both: the factory's own line of either name
/// goes, and only industry's name stands (tehas-app/tehas-industry#3181).
#[test]
fn the_pushed_app_is_named_as_the_release_reads_it() {
    let push = |text: &str, adapter_app_id: bool| {
        settings::view::instance_env(
            text,
            &settings::view::Pushed {
                models: &[],
                app_id: 5,
                adapter_app_id,
                millwright: None,
                concurrency: 1,
                slice_containers: None,
                plugins: &[],
                upstream: None,
                bot_login: None,
            },
        )
        .unwrap()
    };
    let text = format!("{ENV}TEHAS_ADAPTER_APP_ID=77\nexport TEHAS_GITHUB_APP_ID=78\n");
    assert_eq!(
        push(&text, true),
        format!(
            "{ENV}{HOST_LINES}# Set by industry: the app it acts as.\nTEHAS_ADAPTER_APP_ID=5\n{}",
            size_lines(1)
        )
    );
    assert_eq!(
        push(&text, false),
        format!("{ENV}{HOST_LINES}{ID_LINES}{}", size_lines(1))
    );
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_ADAPTER_APP_ID=9 TEHAS_X=1\n"),
    );
    refused(
        &repo,
        "TEHAS_ADAPTER_APP_ID is set by industry, which drops only a line that sets it and nothing else",
    );
    repo.write("factories/acme-web/instance.env", &text);
    assert!(repo.load().is_ok(), "a line of its own is dropped");
}

#[test]
fn a_factory_with_its_own_app_trusts_industrys_as_its_millwright() {
    let text = format!("{ENV}TEHAS_MILLWRIGHT_APP=someone[bot]\n");
    assert_eq!(
        pushed(&text, &[], 77, Some("acme-industry[bot]"), 1),
        format!(
            "{ENV}{HOST_LINES}# Set by industry: the app it acts as.\nTEHAS_GITHUB_APP_ID=77\n\
             # Set by industry: its millwright, industry's app.\n\
             TEHAS_MILLWRIGHT_APP=acme-industry[bot]\n{}",
            size_lines(1)
        )
    );
}

/// The `[models]` block, then the app, then the size's line last: tehas
/// sources the file as shell, so the last line wins.
#[test]
fn the_models_block_comes_before_the_app_and_the_size_is_last() {
    let models = lines(&[
        ("PI_ENSEMBLE_SUBAGENT_MODEL", "coder"),
        ("PI_ENSEMBLE_SUBAGENT_PROVIDER", "big"),
    ]);
    assert_eq!(
        pushed("TEHAS_REPO=acme/web\n", &models, 5, Some("i[bot]"), 2),
        format!(
            "TEHAS_REPO=acme/web\n# Set by industry from [models].\n\
             PI_ENSEMBLE_SUBAGENT_MODEL=coder\nPI_ENSEMBLE_SUBAGENT_PROVIDER=big\n\
             {HOST_LINES}{ID_LINES}# Set by industry: its millwright, industry's app.\n\
             TEHAS_MILLWRIGHT_APP=i[bot]\n{}",
            size_lines(2)
        )
    );
    // Whatever the factory's copy says, the size's line is the last.
    let sized = pushed(&format!("{ENV}TEHAS_MAX_CYCLES=99\n"), &[], 5, None, 3);
    assert!(sized.ends_with("TEHAS_MAX_CYCLES=3\n"), "{sized}");
}

/// A factory whose own file sets no TEHAS_HOST_ADDR gets 0.0.0.0, so the
/// host's front proxy reaches its dashboard; a value of its own goes in
/// byte for byte, and industry adds no line beside it (#2941). A comment
/// that names it sets nothing, and a line outside a comment that names it
/// is the factory's hand, which industry leaves alone.
#[test]
fn the_push_writes_the_host_address_only_where_the_factory_sets_none() {
    let added = pushed(ENV, &[], 5, None, 1);
    assert_eq!(
        added,
        format!("{ENV}{HOST_LINES}{ID_LINES}{}", size_lines(1))
    );
    assert_eq!(added.matches("TEHAS_HOST_ADDR=").count(), 1, "{added}");

    for own in [
        "TEHAS_HOST_ADDR=0.0.0.0\n",
        "TEHAS_HOST_ADDR=203.0.113.3\n",
        "export TEHAS_HOST_ADDR=\"::\"\n",
        "TEHAS_HOST_ADDR=\n",
        "TEHAS_HOST_ADDR='127.0.0.1' # kept on purpose\n",
        "eval \"TEHAS_HOST_ADDR=192.0.2.1\"\n",
    ] {
        let text = format!("{ENV}{own}");
        let with = pushed(&text, &[], 5, None, 1);
        assert_eq!(
            with,
            format!("{text}{ID_LINES}{}", size_lines(1)),
            "the factory's own line as it is, and nothing added"
        );
    }

    let commented = format!("{ENV}# TEHAS_HOST_ADDR=127.0.0.1\n");
    assert_eq!(
        pushed(&commented, &[], 5, None, 1),
        format!("{commented}{HOST_LINES}{ID_LINES}{}", size_lines(1))
    );
}

#[test]
fn industrys_models_point_at_the_gateway_for_the_factorys_pool() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.write(
        "models.json",
        r#"{"providers":{"fleet":{"api":"openai-completions","baseUrl":"https://llm.example/v1",
        "apiKey":"$TEHAS_MODEL_KEY_MAIN","backupBaseUrl":"https://b/v1","backupApiKey":"$TEHAS_MODEL_KEY_B",
        "models":[{"id":"m"}]}}}"#,
    );
    repo.factory("acme-web").factory("acme-api");
    repo.remove("factories/acme-api/models.json");
    let s = repo.load().unwrap();
    assert_eq!(
        settings::view::models(&s, &s.factories["acme-web"]).unwrap(),
        None
    );
    let text = settings::view::models(&s, &s.factories["acme-api"])
        .unwrap()
        .expect("industry's copy");
    let out: serde_json::Value = serde_json::from_str(&text).unwrap();
    let fleet = &out["providers"]["fleet"];
    assert_eq!(fleet["baseUrl"], "http://192.0.2.1:8480/main/v1");
    assert_eq!(
        fleet["apiKey"], "$TEHAS_MODEL_KEY_FLEET",
        "the provider's own name: tehas setup reads the key by it"
    );
    assert!(fleet.get("backupBaseUrl").is_none() && fleet.get("backupApiKey").is_none());
    assert_eq!(
        fleet["models"][0]["id"], "m",
        "the models as industry lists them"
    );
}

#[test]
fn a_factory_without_models_needs_a_gateway() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let mut s = repo.load().unwrap();
    let f = s.factories.get_mut("acme-web").unwrap();
    std::fs::remove_file(f.dir.join("models.json")).unwrap();
    let f = s.factories["acme-web"].clone();
    s.gateway = None;
    let e = settings::view::models(&s, &f).unwrap_err();
    assert!(e.contains("no [gateway]"), "{e}");
}

#[test]
fn the_relay_gets_industrys_models_with_a_word_for_a_key() {
    let out: serde_json::Value = serde_json::from_str(
        &settings::view::relay_models(MODELS, "http://127.0.0.1:9", "main").unwrap(),
    )
    .unwrap();
    assert_eq!(
        out["providers"]["local"]["baseUrl"],
        "http://127.0.0.1:9/main/v1"
    );
    assert_eq!(out["providers"]["local"]["apiKey"], "relay");
}

#[test]
fn the_pushed_files_are_the_regular_instance_files_and_the_gateway_copy() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.factory("acme-web").factory("acme-api");
    repo.remove("factories/acme-api/models.json");
    repo.write("factories/acme-web/sandbox.Dockerfile", "FROM x\n");
    repo.write("factories/acme-web/millwright.env", "MW_X=1\n");
    let s = repo.load().unwrap();
    let web = &s.factories["acme-web"];
    let api = &s.factories["acme-api"];
    assert_eq!(
        settings::view::files(web, true),
        ["instance.env", "models.json", "sandbox.Dockerfile"],
        "the millwright's files never reach an instance"
    );
    assert_eq!(
        settings::view::files(api, true),
        ["instance.env", "models.json"]
    );
    assert_eq!(
        settings::view::files(api, false),
        ["instance.env"],
        "without industry's copy"
    );
    // A link is no regular file: a host file never reaches an instance.
    std::os::unix::fs::symlink("/etc/hostname", web.dir.join("settings.json")).unwrap();
    assert!(!settings::view::files(web, true).contains(&"settings.json".to_owned()));
}

#[test]
fn the_acting_app_is_the_factorys_own_else_industrys() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let mut s = repo.load().unwrap();
    let mut f = s.factories["acme-web"].clone();
    assert_eq!(settings::view::acting_app_id(&s, &f), Ok(1));
    f.app = Some(settings::FactoryAdapter {
        app_id: 77,
        slug: "acme-web-app".to_owned(),
    });
    assert_eq!(settings::view::acting_app_id(&s, &f), Ok(77));
    f.app = None;
    s.github = None;
    assert_eq!(
        settings::view::acting_app_id(&s, &f),
        Err("industry.toml has no [adapter]: industry acts as the adapter's app, and its app_id is the setting [adapter] app_id; add it in the settings repository and let the merge reach this host".to_owned())
    );
}

// --- The annex registry: [annex.<name>] in industry.toml (#2155, #2260) -----

/// `workshop_repo` with `[annex.obeya]` at `url` plus `extra` after its
/// listen address, and its plant table last. Obeya is the one annex
/// industry knows and runs, so every entry the registry reads is its,
/// with what running it needs (#2263).
fn annex_repo(url: &str, extra: &str) -> Repo {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{text}\n[annex.obeya]\nurl = \"{url}\"\nlisten = \"0.0.0.0:8493\"\n{extra}\
             \n[annex.obeya.plant]\nmodel = \"qwen3.8-flash-next\"\npool = \"main\"\n"
        ),
    );
    repo
}

#[test]
fn the_registry_reads_a_full_annex() {
    let repo = annex_repo(
        "https://obeya.acme.test:8443",
        "grants = [\"person\", \"tickets.read\"]\n\
         [annex.obeya.release]\ntag = \"v1.2.3\"\nkey = \"obeya.pub\"\n\
         [annex.obeya.limits]\nmessages_per_10_minutes = 40\n",
    );
    repo.write(
        "obeya.pub",
        "a placeholder; settings only see the file is there\n",
    );
    let s = repo.load().expect("the entry is well formed");
    let a = annex::registered(&s, "obeya")
        .expect("the annex is registered")
        .clone();
    assert_eq!(a.url, "https://obeya.acme.test:8443");
    assert_eq!(a.listen, Some("0.0.0.0:8493".parse().unwrap()));
    assert_eq!(a.grants, ["person", "tickets.read"]);
    let r = a.release.expect("the pin is there");
    assert_eq!((r.tag.as_str(), r.key.as_str()), ("v1.2.3", "obeya.pub"));
    assert_eq!(a.limits.messages_per_10_minutes, 40);
    assert_eq!(a.limits.tokens_per_person_per_day, 2_000_000);
}

/// The pins of industry.toml's text alone (#2528): the tag each annex's
/// release names, read from the text given and no other file, so a bad
/// factory file does not change them; a text the load refuses pins
/// nothing.
#[test]
fn the_pins_are_read_from_the_industry_text_alone() {
    let repo = annex_repo(
        "https://obeya.acme.test",
        "[annex.obeya.release]\ntag = \"v1.2.3\"\nkey = \"obeya.pub\"\n",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let pins = annex::pins(&text).expect("the text pins");
    assert_eq!(
        pins.into_iter().collect::<Vec<_>>(),
        [("obeya".to_owned(), "v1.2.3".to_owned())]
    );
    // No release: no pin.
    let bare = annex_repo("https://obeya.acme.test", "");
    let text = std::fs::read_to_string(bare.path().join("industry.toml")).unwrap();
    assert!(annex::pins(&text).unwrap().is_empty());
    // Refused: not toml, an unknown key, an unknown annex, a tag that is
    // not a release tag.
    for bad in [
        "[annex.obeya\n".to_owned(),
        "nonsense = 1\n".to_owned(),
        "[annex.yokoten]\nurl = \"https://y.test\"\n".to_owned(),
    ] {
        assert!(annex::pins(&bad).is_err(), "{bad}");
    }
    let latest = annex_repo(
        "https://obeya.acme.test",
        "[annex.obeya.release]\ntag = \"latest\"\nkey = \"obeya.pub\"\n",
    );
    let text = std::fs::read_to_string(latest.path().join("industry.toml")).unwrap();
    let why = annex::pins(&text).unwrap_err();
    assert!(why.contains("is not a release tag"), "{why}");
}

#[test]
fn an_annex_needs_no_grants_pin_or_limits() {
    let s = annex_repo("https://obeya.acme.test", "")
        .load()
        .expect("the url, the listen address and the plant are enough");
    let a = annex::registered(&s, "obeya").expect("the annex is registered");
    assert!(a.grants.is_empty(), "grants are empty unless written");
    assert!(
        a.release.is_none(),
        "industry does not run the annex by default"
    );
    assert_eq!(a.limits, settings::view::annex::Limits::default());
}

#[test]
fn a_factorys_own_annexes_win() {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &text.replace(
            "pool = \"main\"\n",
            "pool = \"main\"\nannexes = [\"obeya\"]\n",
        ),
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{OBEYA}"));
    repo.factory("acme-api");
    repo.write(
        "factories/acme-api/factory.toml",
        &format!("{FACTORY}\n[workshop]\nannexes = []\n"),
    );
    let s = repo.load().expect("both lists are well formed");
    assert_eq!(annex::listed(&s, "acme-web"), ["obeya"], "industry's list");
    assert!(
        annex::listed(&s, "acme-api").is_empty(),
        "the factory's own empty list wins"
    );
}

#[test]
fn annexes_default_to_nothing() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let s = repo.load().expect("no annex is a good default");
    assert!(annex::listed(&s, "acme-web").is_empty());
    assert!(annex::registered(&s, "obeya").is_none());
}

#[test]
fn an_annex_must_be_one_industry_knows() {
    let repo = Repo::new();
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[annex.yokoten]\nurl = \"https://yokoten.acme.test\"\n"),
    );
    refused(&repo, "annex yokoten is not an annex industry knows");
}

#[test]
fn an_annex_name_may_not_be_industrys_own() {
    let repo = Repo::new();
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[annex.gateway]\nurl = \"https://gateway.acme.test\"\n"),
    );
    refused(&repo, "gateway.<domain> is industry's own name");
}

#[test]
fn an_annex_name_must_be_kebab_case() {
    let repo = Repo::new();
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[annex.Obeya]\nurl = \"https://obeya.acme.test\"\n"),
    );
    refused(
        &repo,
        "annex \"Obeya\" is not a name (lowercase letters, digits and -)",
    );
}

/// The word `annex` is reserved and can never be an annex name: a plugin
/// manifest names its annex in `requires.annex`, so an annex of that name
/// could not be told from the field (plugin standard std4, section 11).
#[test]
fn the_word_annex_is_reserved_as_an_annex_name() {
    let repo = Repo::new();
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[annex.annex]\nurl = \"https://annex.acme.test\"\n"),
    );
    refused(
        &repo,
        "annex \"annex\" is reserved: a plugin manifest names its annex in requires.annex",
    );
}

// --- An annex registered by settings: `repo` and `program` (#3223) ----------

/// The entry of an annex that is not Obeya, as a person writes it.
const SAMPLE: &str = "\n[annex.sample]\nrepo = \"acme/sample-annex\"\nprogram = \"tehas-sample\"\n\
                      url = \"https://sample.acme.test\"\n";

/// A repository whose `industry.toml` ends with `entry`.
fn entry_repo(entry: &str) -> Repo {
    let repo = Repo::new();
    repo.write("industry.toml", &format!("{INDUSTRY}{entry}"));
    repo
}

/// An annex industry's code does not name is registered by its entry: the
/// settings' registry holds it after Obeya, with the repository and program
/// written, and every other name and path follows from its own name.
#[test]
fn an_annex_is_registered_by_its_repo_and_program() {
    let s = entry_repo(SAMPLE).load().expect("the entry is well formed");
    let names: Vec<&str> = s.registry.iter().map(|a| a.name).collect();
    assert_eq!(names, ["obeya", "sample"]);
    let a = s.registry.spec("sample").expect("the entry registers it");
    assert_eq!(a.repo, "acme/sample-annex");
    assert_eq!(a.program, "tehas-sample");
    assert_eq!(a.plant, annex::Plant::Own);
    assert_eq!(a.key_env, "INDUSTRY_ANNEX_SAMPLE_KEY");
    for (what, is, want) in [
        ("user", a.user, "tehas-sample"),
        ("state", a.state, "/var/lib/tehas-sample"),
        ("settings_dir", a.settings_dir, "/etc/tehas-sample"),
        ("config", a.config, "/etc/tehas-sample/config.json"),
        ("secrets", a.secrets, "/etc/tehas-sample/secrets"),
        ("key_file", a.key_file, "/etc/tehas-sample/key.env"),
        ("unit", a.unit, "tehas-sample.service"),
        (
            "drop_ins",
            a.drop_ins,
            "/etc/systemd/system/tehas-sample.service.d",
        ),
        ("served_route", a.served_route, "/annex/sample/serves"),
    ] {
        assert_eq!(is, want, "{what}");
    }
    assert_eq!(
        annex::registered(&s, "sample").map(|a| a.url.as_str()),
        Some("https://sample.acme.test")
    );
}

/// The folders, the unit and the user come from the annex's name, never from
/// `program`, so a program named without `tehas-` moves none of them.
#[test]
fn an_annexs_program_may_be_its_bare_name() {
    let s = entry_repo(&SAMPLE.replace("\"tehas-sample\"", "\"sample\""))
        .load()
        .expect("the bare name is the annex's own");
    let a = s.registry.spec("sample").unwrap();
    assert_eq!(a.program, "sample");
    assert_eq!(a.unit, "tehas-sample.service");
    assert_eq!(a.user, "tehas-sample");
}

/// Left out, the program is the annex's own name; it may also be the name
/// and one word.
#[test]
fn an_annexs_program_defaults_to_its_name_and_may_add_a_word() {
    let line = "program = \"tehas-sample\"\n";
    for (written, want) in [
        ("", "sample"),
        ("program = \"sample-admin\"\n", "sample-admin"),
        ("program = \"sample-node2\"\n", "sample-node2"),
    ] {
        let s = entry_repo(&SAMPLE.replace(line, written))
            .load()
            .unwrap_or_else(|p| panic!("{written:?}: {p:#?}"));
        let a = s.registry.spec("sample").unwrap();
        assert_eq!(a.program, want);
        assert_eq!(a.unit, "tehas-sample.service");
    }
}

/// A program that is another annex's name or program, the built-in ones'
/// too, is refused: each names files on the host.
#[test]
fn no_two_annexes_share_a_program() {
    let entry = |name: &str, program: &str| {
        format!(
            "\n[annex.{name}]\nrepo = \"acme/{name}\"\nprogram = {program:?}\n\
             url = \"https://{name}.acme.test\"\n"
        )
    };
    for (one, two, says) in [
        // Another's program, and another's name.
        (
            entry("a", "a-b"),
            entry("a-b", "a-b"),
            "annex \"a\" program \"a-b\" is annex a-b's name or program",
        ),
        (
            entry("a", "a-b"),
            entry("a-b", "tehas-a-b"),
            "annex \"a\" program \"a-b\" is annex a-b's name or program",
        ),
        // Obeya's, which no settings write.
        (
            entry("tehas", "tehas-obeya"),
            String::new(),
            "annex \"tehas\" program \"tehas-obeya\" is annex obeya's name or program",
        ),
    ] {
        refused(&entry_repo(&format!("{one}{two}")), says);
    }
    entry_repo(&format!("{}{}", entry("a", "a"), entry("a-b", "a-b")))
        .load()
        .expect("each is its own");
}

/// `program` names a file industry installs, so it is the annex's own name,
/// with `tehas-` before it or one word after it, and nothing else; the word
/// is not the view site's.
#[test]
fn an_annexs_program_is_named_for_the_annex() {
    for bad in [
        "",
        "bash",
        "tehas-obeya",
        "industry",
        "../sample",
        "sample/x",
        "/bin/sample",
        "tehas-sample.service",
        "Sample",
        "sample ",
        "-sample",
        "tehas-sample-2",
        "sample-view",
        "sample-",
        "sample-two-words",
        "sample-Admin",
        "samples",
    ] {
        let repo = entry_repo(&SAMPLE.replace("\"tehas-sample\"", &format!("{bad:?}")));
        refused(
            &repo,
            &format!(
                "industry.toml: annex \"sample\" program {bad:?} is not the annex's own: \
                 sample, tehas-sample or sample-<word>, never sample-view"
            ),
        );
    }
}

#[test]
fn an_annexs_repo_is_an_owner_and_a_name() {
    for bad in [
        "",
        "sample",
        "acme/",
        "/sample",
        "acme/sample/x",
        "../sample",
        "acme/..",
        "-acme/sample",
        "https://github.com/acme/sample",
        "acme/sam ple",
    ] {
        let repo = entry_repo(&SAMPLE.replace("\"acme/sample-annex\"", &format!("{bad:?}")));
        refused(
            &repo,
            &format!("industry.toml: annex \"sample\" repo {bad:?} is not owner/repo"),
        );
    }
}

/// The repository registers an annex: an entry with a program alone is
/// refused for it. An entry with neither names an annex industry does not
/// know, as before, and is told what would register it.
#[test]
fn an_annex_needs_its_repo() {
    let without = |line: &str| {
        let text: String = SAMPLE
            .split_inclusive('\n')
            .filter(|l| !l.starts_with(line))
            .collect();
        entry_repo(&text)
    };
    let needs = "industry.toml: [annex.sample] needs repo: owner/repo, where its releases are";
    refused(&without("repo"), needs);
    // That is the whole of it: it is not called unknown beside it.
    let said = format!("{:?}", without("repo").load().unwrap_err());
    assert!(!said.contains("is not an annex industry knows"), "{said}");
    let neither = entry_repo("\n[annex.sample]\nurl = \"https://sample.acme.test\"\n");
    refused(
        &neither,
        "annex sample is not an annex industry knows; the registry holds obeya",
    );
    refused(
        &neither,
        "industry.toml: [annex.sample] with its repo, owner/repo, registers it",
    );
}

/// Obeya is the code's own entry: settings that say where it comes from are
/// refused, not ignored.
#[test]
fn obeyas_entry_takes_no_repo_and_no_program() {
    for (key, value) in [("repo", "acme/obeya"), ("program", "obeya")] {
        refused(
            &annex_repo("https://obeya.acme.test", &format!("{key} = {value:?}\n")),
            &format!(
                "industry.toml: [annex.obeya] takes no {key}: industry has its own entry for obeya"
            ),
        );
    }
}

/// A registered annex's container and view site are names on the same host
/// as the factories': no project may hold either one.
#[test]
fn a_project_may_not_share_a_name_with_an_annex() {
    for name in ["sample", "sample-view"] {
        let repo = entry_repo(SAMPLE);
        repo.factory(name);
        refused(
            &repo,
            &format!("factories/{name}: {name}.<domain> is annex sample's name"),
        );
        // Without the entry the name is a project's to take.
        let repo = Repo::new();
        repo.factory(name);
        repo.load().expect("no annex holds the name");
    }
}

/// A project refused for another fault still holds its name.
#[test]
fn a_refused_projects_name_is_still_taken() {
    let repo = entry_repo(SAMPLE);
    repo.factory("sample");
    repo.write("factories/sample/factory.toml", "nonsense = 1\n");
    refused(
        &repo,
        "factories/sample: sample.<domain> is annex sample's name",
    );
}

/// One annex may not be named as another's view site, nor as a container of
/// industry's own, and a name leaves room for `tehas-` in a user's 32
/// characters.
#[test]
fn an_annexs_name_is_its_own_on_the_host() {
    let named = |name: &str| SAMPLE.replace("sample", name);
    refused(
        &entry_repo(&format!("{SAMPLE}{}", named("sample-view"))),
        "industry.toml: annex \"sample-view\" is named as annex sample's view site",
    );
    refused(
        &entry_repo(&named("obeya-view")),
        "obeya-view.<domain> is industry's own name",
    );
    refused(
        &entry_repo(&named("workshop")),
        "industry.toml: annex \"workshop\" is named as industry's own container",
    );
    let longest = "a".repeat(26);
    entry_repo(&named(&longest))
        .load()
        .expect("26 characters fit");
    refused(
        &entry_repo(&named(&"a".repeat(27))),
        "is longer than 26 characters: its user on the host is tehas- and the name, and a user name \
         holds 32",
    );
}

/// A name that can be no container's, and a program longer than industry
/// installs, are refused at the load and not when the annex is applied.
#[test]
fn an_annexs_name_and_program_can_be_installed() {
    refused(
        &entry_repo(&SAMPLE.replace("sample", "9sample")),
        "industry.toml: annex \"9sample\" starts with no letter, as its container's name must",
    );
    let program = |n: usize| {
        SAMPLE.replace(
            "\"tehas-sample\"",
            &format!("{:?}", format!("sample-{}", "a".repeat(n - 7))),
        )
    };
    entry_repo(&program(64)).load().expect("64 characters fit");
    refused(
        &entry_repo(&program(65)),
        "industry.toml: annex \"sample\" program is longer than 64 characters",
    );
}

/// `<factory>-host` is a factory's own site, so no annex may be named so.
#[test]
fn an_annex_may_not_be_named_as_a_factorys_host_site() {
    let repo = entry_repo(&SAMPLE.replace("sample", "acme-web-host"));
    repo.factory("acme-web");
    refused(
        &repo,
        "industry.toml: annex \"acme-web-host\" is named as factory acme-web's host site",
    );
}

/// An annex answers on a host of its own: not another annex's, nor the
/// landing site's, and under industry's domain on its own name alone.
#[test]
fn an_annexs_url_is_on_a_host_of_its_own() {
    let sample_at = |url: &str| SAMPLE.replace("https://sample.acme.test", url);
    let with = |url: &str| {
        let repo = annex_repo("https://obeya.acme.test", "");
        let path = repo.path().join("industry.toml");
        let text = std::fs::read_to_string(path).unwrap().replacen(
            "[workshop]\n",
            "[workshop]\nurl = \"https://industry.acme.test\"\n",
            1,
        );
        repo.write("industry.toml", &format!("{text}{}", sample_at(url)));
        repo
    };
    let s = with("https://sample.acme.test")
        .load()
        .expect("its own host");
    assert_eq!(
        s.workshop.as_ref().and_then(|w| w.url.as_deref()),
        Some("https://industry.acme.test"),
        "the landing site has a host to share"
    );
    for url in [
        // Another port of the same host shares its cookies.
        "https://obeya.acme.test:8443",
        "https://industry.acme.test",
    ] {
        refused(
            &with(url),
            &format!("industry.toml: annex \"sample\" url {url:?} is on the host of"),
        );
    }
    let under = |url: &str, domain: &str| {
        format!(
            "industry.toml: annex \"sample\" url {url:?} is not on sample.{domain}, its own name under {domain}: the others there are industry's and its factories'"
        )
    };
    for host in [
        "acme-web",
        "chat",
        "gateway",
        "sandbox",
        "workshop",
        "acme-web-host",
        "obeya-view",
        "sample-view",
        // A name nobody has goes to the machine of that name, one day.
        "other",
        // A preview of the factory's.
        "docs.acme-web",
        "docs.sample",
    ] {
        let url = format!("https://{host}.acme.test");
        refused(&with(&url), &under(&url, "acme.test"));
    }
    refused(
        &with("https://acme.test"),
        &under("https://acme.test", "acme.test"),
    );
    // The front's domain in the landing site's: its names are the front's,
    // and its own name is the parent of each of its sites.
    let nested = |name: &str, url: &str| {
        let repo = with("https://sample.acme.test");
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        let front = FRONT.replace("example.org", "pub.acme.test");
        let sample = sample_at("https://sample.acme.test");
        let named = sample_at(url).replace("sample", name);
        repo.write(
            "industry.toml",
            &format!("{}{front}", text.replace(&sample, &named)),
        );
        repo
    };
    nested("sample", "https://sample.pub.acme.test")
        .load()
        .expect("its own name under the front's");
    refused(
        &nested("pub", "https://pub.acme.test"),
        "is not on pub.pub.acme.test, its own name under pub.acme.test",
    );
    // Another domain that only ends in the same letters is not industry's.
    for url in ["https://sample.acme.test:8443", "https://an-acme.test"] {
        with(url).load().unwrap_or_else(|p| panic!("{url}: {p:#?}"));
    }
}

/// The front has a domain of its own, with a site for each factory and the
/// sign-in's.
#[test]
fn an_annexs_url_under_the_fronts_domain_is_on_its_own_name() {
    let named = |name: &str, url: &str| {
        let entry = SAMPLE
            .replace("https://sample.acme.test", url)
            .replace("sample", name);
        entry_repo(&format!("{FRONT}{entry}"))
    };
    named("sample", "https://sample.example.org")
        .load()
        .expect("its own name");
    refused(
        &named("sample", "https://acme-web.example.org"),
        "is not on sample.example.org, its own name under example.org",
    );
    refused(
        &named("login", "https://login.example.org"),
        "is on the host of \"https://login.example.org\"",
    );
}

/// One IPv4 address has many spellings, which two annexes could share.
#[test]
fn an_annexs_url_is_on_a_name_and_no_address() {
    for url in [
        "https://192.0.2.7",
        "https://192.519",
        "http://0xc0000207:8493",
    ] {
        refused(
            &entry_repo(&SAMPLE.replace("https://sample.acme.test", url)),
            &format!(
                "industry.toml: annex \"sample\" url {url:?} is on an address; an annex needs a name"
            ),
        );
    }
}

/// The plant's own table of an annex industry has no reader for is handed on
/// as written, and is refused over its size.
#[test]
fn an_annexs_plant_table_is_handed_on_and_bounded() {
    let with = |plant: &str| entry_repo(&format!("{SAMPLE}\n[annex.sample.plant]\n{plant}"));
    let s = with("depth = 3\nwords = [\"a\", \"b\"]\n[annex.sample.plant.deep]\non = true\n")
        .load()
        .expect("industry reads none of it");
    let plant = annex::registered(&s, "sample")
        .and_then(|a| a.plant.clone())
        .expect("the table is kept");
    let want: toml::Table = "depth = 3\nwords = [\"a\", \"b\"]\n[deep]\non = true\n"
        .parse()
        .unwrap();
    assert_eq!(plant, want);
    let s = entry_repo(SAMPLE).load().unwrap();
    assert_eq!(annex::registered(&s, "sample").unwrap().plant, None);
    with(&format!("text = \"{}\"\n", "x".repeat(16_000)))
        .load()
        .expect("under 16 KiB");
    refused(
        &with(&format!("text = \"{}\"\n", "x".repeat(16 * 1024))),
        "industry.toml: [annex.sample.plant] is over 16 KiB, the most industry hands on",
    );
}

/// A factory's list may name an annex the settings register, and the text
/// alone gives its pin.
#[test]
fn a_registered_annex_is_listed_and_pinned_like_obeya() {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let text = format!(
        "{}{SAMPLE}slot = 1\nlisten = \"0.0.0.0:8501\"\n[annex.sample.release]\ntag = \"v0.1.0\"\nkey = \"sample.pub\"\n",
        text.replace(
            "pool = \"main\"\n",
            "pool = \"main\"\nannexes = [\"sample\"]\n",
        )
    );
    repo.write("industry.toml", &text);
    repo.write(
        "sample.pub",
        "a placeholder; settings only see the file is there\n",
    );
    let s = repo.load().expect("the list names a registered annex");
    assert_eq!(annex::listed(&s, "acme-web"), ["sample"]);
    assert_eq!(
        annex::pins(&text).unwrap().into_iter().collect::<Vec<_>>(),
        [("sample".to_owned(), "v0.1.0".to_owned())]
    );
}

/// `sample` and `other`, each run by industry, with the lines `sample` and
/// `other` in its entry.
fn two_annexes(sample: &str, other: &str) -> Repo {
    let release = |name: &str| {
        format!(
            "listen = \"0.0.0.0:8501\"\n[annex.{name}.release]\ntag = \"v0.1.0\"\nkey = \"sample.pub\"\n"
        )
    };
    let second = SAMPLE.replace("sample", "other");
    let repo = entry_repo(&format!(
        "{SAMPLE}{sample}{}{second}{other}{}",
        release("sample"),
        release("other")
    ));
    repo.write("sample.pub", "a placeholder\n");
    repo
}

/// The number of an annex's address is a person's to give, and stays its own
/// whatever other annex comes or goes (#3224).
#[test]
fn an_annexs_slot_is_the_number_written() {
    let slots = |r: &Repo| {
        let s = r.load().unwrap_or_else(|p| panic!("{p:#?}"));
        ["other", "sample"].map(|a| annex::registered(&s, a).and_then(|a| a.slot))
    };
    assert_eq!(
        slots(&two_annexes("slot = 16\n", "slot = 1\n")),
        [Some(1), Some(16)]
    );
    // One that runs elsewhere needs none.
    assert_eq!(slots(&entry_repo(SAMPLE)), [None, None]);
}

#[test]
fn a_slot_that_is_none_or_taken_is_refused_and_a_free_one_named() {
    for (sample, other, why) in [
        (
            "",
            "slot = 1\n",
            "[annex.sample] needs slot, a number from 1 to 16 that no other annex has, for its address on the bridge: 2 is free",
        ),
        (
            "slot = 1\n",
            "slot = 1\n",
            "[annex.other] and [annex.sample] both have slot 1: give the one you added another, 2 is free",
        ),
        (
            "slot = 0\n",
            "slot = 2\n",
            "[annex.sample] slot 0 is not a number from 1 to 16: 1 is free",
        ),
        (
            "slot = 17\n",
            "slot = 1\n",
            "[annex.sample] slot 17 is not a number from 1 to 16: 2 is free",
        ),
        (
            "slot = 257\n",
            "slot = 1\n",
            "[annex.sample] slot 257 is not a number from 1 to 16: 2 is free",
        ),
        (
            "slot = -1\n",
            "slot = 1\n",
            "[annex.sample] slot -1 is not a number from 1 to 16: 2 is free",
        ),
    ] {
        let found = two_annexes(sample, other).load().unwrap_err();
        assert_eq!(found, [format!("industry.toml: {why}")]);
    }
}

/// The free number named is free for good: not one that an entry with another
/// fault has written, nor one that another annex is told too.
#[test]
fn no_free_slot_is_named_that_somebody_has_or_is_told() {
    let needs = |annex: &str, n: u8| {
        format!(
            "industry.toml: [annex.{annex}] needs slot, a number from 1 to 16 that no other annex has, for its address on the bridge: {n} is free"
        )
    };
    let found = two_annexes("", "").load().unwrap_err();
    assert_eq!(found, [needs("other", 1), needs("sample", 2)]);

    let repo = two_annexes("", "slot = 1\n");
    rewrite_industry(&repo, "acme/other-annex", "no repository");
    let found = repo.load().unwrap_err();
    assert!(found.contains(&needs("sample", 2)), "{found:#?}");
}

/// Seventeen annexes have sixteen numbers.
#[test]
fn where_no_slot_is_free_that_is_said() {
    let annexes: String = (1..=17)
        .map(|n| {
            let slot = if n < 17 { format!("slot = {n}\n") } else { String::new() };
            format!(
                "\n[annex.a{n}]\nrepo = \"acme/a{n}\"\nurl = \"https://a{n}.acme.test\"\n{slot}[annex.a{n}.release]\ntag = \"v0.1.0\"\nkey = \"sample.pub\"\n"
            )
        })
        .collect();
    let repo = entry_repo(&annexes);
    repo.write("sample.pub", "a placeholder\n");
    refused(
        &repo,
        "[annex.a17] needs slot, a number from 1 to 16 that no other annex has, for its address on the bridge: none of the 16 is free; take an annex out first",
    );
}

/// Industry runs an annex with a release in a container of its own and asks
/// it there, so its entry says where it listens. One that runs elsewhere, or
/// writes one that does not read, is not told to add it.
#[test]
fn an_annex_with_a_release_needs_listen() {
    let without = |r: &Repo| {
        let text = std::fs::read_to_string(r.path().join("industry.toml")).unwrap();
        text.replacen("listen = \"0.0.0.0:8501\"\n", "", 1)
    };
    let repo = two_annexes("slot = 1\n", "slot = 2\n");
    repo.write("industry.toml", &without(&repo));
    assert_eq!(
        repo.load().unwrap_err(),
        [
            "industry.toml: [annex.sample] needs listen, such as listen = \"0.0.0.0:8500\": where sample listens in the container industry runs"
        ]
    );
    two_annexes("slot = 1\n", "slot = 2\n").load().unwrap();
    entry_repo(SAMPLE).load().unwrap();
    let text = without(&two_annexes(
        "listen = \"sample\"\nslot = 1\n",
        "slot = 2\n",
    ));
    repo.write("industry.toml", &text);
    assert_eq!(
        repo.load().unwrap_err(),
        ["industry.toml: annex \"sample\" listen \"sample\" is not an address and port"]
    );
}

/// An address is given only to an annex industry runs, and Obeya's is its
/// own.
#[test]
fn a_slot_where_none_belongs_is_refused() {
    refused(
        &entry_repo(&format!("{SAMPLE}slot = 1\n")),
        "industry.toml: [annex.sample] has a slot and no release: only an annex industry runs has an address on the bridge",
    );
    refused(
        &annex_repo("https://obeya.acme.test", "slot = 1\n"),
        "industry.toml: [annex.obeya] takes no slot: its address on the bridge is its own",
    );
}

/// A browser leaves its scheme's own port out of an origin, so an url that
/// names it would match no page (#3281).
#[test]
fn an_annexs_url_names_no_default_port() {
    let at = |url: &str| entry_repo(&SAMPLE.replace("https://sample.acme.test", url));
    for url in ["https://sample.acme.test:443", "http://sample.acme.test:80"] {
        assert_eq!(
            at(url).load().unwrap_err(),
            [format!(
                "industry.toml: annex \"sample\" url {url:?} names its scheme's default port: leave the port out"
            )]
        );
    }
    for url in ["https://sample.acme.test:80", "http://sample.acme.test:443"] {
        at(url).load().unwrap_or_else(|p| panic!("{url}: {p:#?}"));
    }
}

/// The text alone refuses an entry the load refuses, with the same
/// sentence: a reader of the pins takes no entry that registers nothing.
#[test]
fn the_pins_refuse_an_entry_the_load_refuses() {
    let text = |r: &Repo| std::fs::read_to_string(r.path().join("industry.toml")).unwrap();
    let no_repo =
        entry_repo("\n[annex.sample]\nurl = \"https://sample.acme.test\"\nprogram = \"sample\"\n");
    let own_repo = annex_repo("https://obeya.acme.test", "repo = \"acme/obeya\"\n");
    for repo in [no_repo, own_repo] {
        let why = annex::pins(&text(&repo)).expect_err("the load refuses it");
        refused(&repo, &why);
    }
}

#[test]
fn an_annex_url_must_be_an_origin() {
    refused(
        &annex_repo("obeya.acme.test", ""),
        "annex \"obeya\" url \"obeya.acme.test\" is not an origin",
    );
}

#[test]
fn an_unknown_grant_is_refused() {
    refused(
        &annex_repo("https://obeya.acme.test", "grants = [\"factories.read\"]\n"),
        "annex \"obeya\" grant \"factories.read\" is not one an annex may hold",
    );
}

#[test]
fn an_annex_on_a_list_must_be_registered() {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}annexes = [\"obeya\"]\n"));
    refused(
        &repo,
        "annex \"obeya\" is listed for factories with no [annex.obeya] to register it",
    );
}

#[test]
fn a_bad_annex_release_is_refused() {
    refused(
        &annex_repo(
            "https://obeya.acme.test",
            "[annex.obeya.release]\ntag = \"latest\"\nkey = \"obeya.pub\"\n",
        ),
        "annex \"obeya\" release tag \"latest\" is not a release tag",
    );
    let repo = annex_repo(
        "https://obeya.acme.test",
        "[annex.obeya.release]\ntag = \"v1.2.3\"\nkey = \"../obeya.pub\"\n",
    );
    repo.write("obeya.pub", "there\n");
    refused(
        &repo,
        "annex \"obeya\" release key \"../obeya.pub\" is not a path inside the settings repository",
    );
    refused(
        &annex_repo(
            "https://obeya.acme.test",
            "[annex.obeya.release]\ntag = \"v1.2.3\"\nkey = \"obeya.pub\"\n",
        ),
        "annex \"obeya\" release key \"obeya.pub\" is not a file in the settings repository",
    );
}

// --- The sandbox's settings: [sandbox] (#1844, epic #1843) ------------------

/// `industry.toml` with `[sandbox]` holding `body`.
fn with_sandbox(repo: &Repo, body: &str) {
    repo.write("industry.toml", &format!("{INDUSTRY}\n[sandbox]\n{body}\n"));
}

/// `factory.toml` of `name` with its own `[sandbox]` holding `body`.
fn factory_sandbox(repo: &Repo, name: &str, body: &str) {
    repo.write(
        &format!("factories/{name}/factory.toml"),
        &format!("{FACTORY}\n[sandbox]\n{body}\n"),
    );
}

#[test]
fn without_its_section_no_factory_has_a_sandbox() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let s = repo.load().unwrap();
    assert_eq!(Sandbox::of(&s), None);
}

#[test]
fn the_section_opens_a_sandbox_on_every_factory_with_eight_idle_hours() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("acme-api");
    with_sandbox(&repo, "");
    let s = repo.load().unwrap();
    assert_eq!(
        Sandbox::of(&s),
        Some(Sandbox {
            idle: Duration::from_secs(8 * 3600),
            factories: vec!["acme-api".to_owned(), "acme-web".to_owned()],
        }),
        "every factory, and the spec's eight hours when idle is not written"
    );
    with_sandbox(&repo, "idle = \"90m\"");
    let s = repo.load().unwrap();
    assert_eq!(
        Sandbox::of(&s).map(|b| b.idle),
        Some(Duration::from_secs(90 * 60))
    );
}

#[test]
fn a_factory_may_turn_its_sandbox_off() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("acme-api");
    with_sandbox(&repo, "idle = \"8h\"");
    factory_sandbox(&repo, "acme-web", "enabled = false");
    factory_sandbox(&repo, "acme-api", "enabled = true");
    let s = repo.load().unwrap();
    assert_eq!(
        Sandbox::of(&s).map(|b| b.factories),
        Some(vec!["acme-api".to_owned()]),
        "its own false wins, and true is the default written out"
    );
}

#[test]
fn a_factory_off_without_the_section_loads_and_one_on_is_refused() {
    // Off where nothing is on says nothing wrong; on where industry has
    // no [sandbox] is a sandbox no one runs, refused.
    let repo = Repo::new();
    repo.factory("acme-web");
    factory_sandbox(&repo, "acme-web", "enabled = false");
    let s = repo.load().unwrap();
    assert_eq!(Sandbox::of(&s), None);
    factory_sandbox(&repo, "acme-web", "enabled = true");
    refused(
        &repo,
        "factories/acme-web: sandbox is on for acme-web, and industry.toml has no [sandbox]",
    );
}

#[test]
fn a_malformed_sandbox_idle_is_refused() {
    for idle in ["8 hours", "30s", "31d", "h", "-5m", "", "8H", "Off"] {
        let repo = Repo::new();
        repo.factory("acme-web");
        with_sandbox(&repo, &format!("idle = {idle:?}"));
        refused(
            &repo,
            &format!(
                "industry.toml: sandbox idle {idle:?} is not a span such as \"8h\" or \"90m\" (1m to 30d)"
            ),
        );
    }
    // A key of the wrong type, or no key of the section, is refused with
    // serde's own sentence, pinned whole: the file, then what was expected.
    for (body, says) in [
        ("idle = 8", "invalid type: integer `8`, expected a string"),
        ("ttl = \"8h\"", "unknown field `ttl`, expected `idle`"),
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        with_sandbox(&repo, body);
        refused_in(&repo, "industry.toml: ", says);
    }
    // A factory turns it on or off, nothing more: its idle is industry's.
    for (body, says) in [
        ("idle = \"1h\"", "unknown field `idle`, expected `enabled`"),
        (
            "enabled = \"no\"",
            "invalid type: string \"no\", expected a boolean",
        ),
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        with_sandbox(&repo, "");
        factory_sandbox(&repo, "acme-web", body);
        refused_in(&repo, "factories/acme-web/factory.toml: ", says);
    }
}

/// Refused with one problem that starts with `at` and says `says`.
fn refused_in(repo: &Repo, at: &str, says: &str) {
    match repo.load() {
        Ok(_) => panic!("accepted; expected {at}{says:?}"),
        Err(problems) => assert!(
            problems
                .iter()
                .any(|p| p.starts_with(at) && p.contains(says)),
            "{at}{says:?} not in {problems:#?}"
        ),
    }
}

#[test]
fn a_sandbox_idle_of_off_is_refused_with_the_reason() {
    // `[alerts]` takes "off"; a sandbox never does, and the sentence says
    // why, so an operator who knows the alerts' spans is not left guessing.
    let repo = Repo::new();
    repo.factory("acme-web");
    with_sandbox(&repo, "idle = \"off\"");
    refused(
        &repo,
        "industry.toml: sandbox idle \"off\" is refused: a sandbox is always saved and removed when idle, so write a span such as \"8h\" or \"90m\" (1m to 30d)",
    );
}

#[test]
fn no_factory_may_take_the_front_doors_name() {
    // The front door is sandbox.<domain>; reserved whether or not
    // [sandbox] is there, so turning it on never meets such a factory.
    let repo = Repo::new();
    repo.factory("acme-web").factory("sandbox");
    refused(
        &repo,
        "factories/sandbox: sandbox.<domain> is industry's own name; pick another project name",
    );
}

// --- The plugins industry offers (#1758) --------------------------------------

/// A good `[[plugin]]` entry with `key` written as `value` instead.
fn plugin_entry(key: &str, value: &str) -> String {
    let mut entry = [
        ("name", "review".to_owned()),
        (
            "repo",
            "https://github.com/tehas-app/tehas-plugin-review".to_owned(),
        ),
        (
            "commit",
            "0123456789abcdef0123456789abcdef01234567".to_owned(),
        ),
        (
            "ceiling",
            "view menu history record keep model:2000000".to_owned(),
        ),
    ];
    for (k, v) in entry.iter_mut() {
        if *k == key {
            *v = value.to_owned();
        }
    }
    let lines: String = entry
        .iter()
        .map(|(k, v)| format!("{k} = {v:?}\n"))
        .collect();
    format!("\n[[plugin]]\n{lines}")
}

#[test]
fn a_good_plugin_list_loads() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let second = plugin_entry("name", "floorplan2");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}{}{second}", plugin_entry("", "")),
    );
    repo.load().unwrap();
}

/// A malformed entry stops the load, naming the entry and the key and
/// never the value (spec `2026-12-07-plugin-page.md`, "The available
/// list").
#[test]
fn a_malformed_plugin_entry_is_refused_by_place_and_key() {
    for (key, value, says) in [
        ("name", "Review", "name is not a plugin name"),
        ("name", "r", ""),
        ("name", "pluginname123", "name is not a plugin name"),
        ("name", "9review", "name is not a plugin name"),
        (
            "repo",
            "http://github.com/a/b",
            "repo is not an https:// address",
        ),
        (
            "repo",
            "https://user@github.com/a/b",
            "repo is not an https:// address",
        ),
        (
            "repo",
            "https://github.com/a/b?x=1",
            "repo is not an https:// address",
        ),
        (
            "repo",
            "https://github.com/a/b#top",
            "repo is not an https:// address",
        ),
        ("repo", "https:///a/b", "repo is not an https:// address"),
        (
            "repo",
            "https://github.com/a/../b/c",
            "repo has an empty, `.` or `..` part",
        ),
        (
            "repo",
            "https://github.com/a/./b",
            "repo has an empty, `.` or `..` part",
        ),
        (
            "repo",
            "https://github.com/a//b",
            "repo has an empty, `.` or `..` part",
        ),
        (
            "repo",
            "https://github.com/a/b//",
            "repo has an empty, `.` or `..` part",
        ),
        (
            "repo",
            "https://github.com/a/b/..",
            "repo has an empty, `.` or `..` part",
        ),
        (
            "repo",
            "https://github.com",
            "repo has an empty, `.` or `..` part",
        ),
        ("repo", "https://git.example.org/a.b/..c/d..git", ""),
        ("repo", "https://github.com/a/b/", ""),
        (
            "repo",
            "https://github.com/",
            "repo has an empty, `.` or `..` part",
        ),
        ("commit", "v1.0.0", "commit is not a full commit"),
        (
            "commit",
            "0123456789ABCDEF0123456789ABCDEF01234567",
            "commit is not a full commit",
        ),
        ("commit", "0123456789abcdef", "commit is not a full commit"),
        ("ceiling", "", ""),
        ("ceiling", "view  menu", "ceiling is not grant words"),
        ("ceiling", "view menu view", "ceiling is not grant words"),
        ("ceiling", "view\tmenu", "ceiling is not grant words"),
        // A word is a grant word's shape, so a ceiling written into a
        // sourced instance.env can never run or quote anything there.
        ("ceiling", "view $(x)", "ceiling is not grant words"),
        ("ceiling", "view `x`", "ceiling is not grant words"),
        ("ceiling", "view \"menu\"", "ceiling is not grant words"),
        ("ceiling", "view 'menu'", "ceiling is not grant words"),
        ("ceiling", "view;menu", "ceiling is not grant words"),
        ("ceiling", "view ;", "ceiling is not grant words"),
        ("ceiling", "view $HOME", "ceiling is not grant words"),
        ("ceiling", "View", "ceiling is not grant words"),
        ("ceiling", ":view", "ceiling is not grant words"),
        (
            "ceiling",
            "view model:2000000 hook:after:change.offered clock:mon-fri@06:00,07:30 skill:make-a-plugin",
            "",
        ),
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write(
            "industry.toml",
            &format!("{INDUSTRY}{}", plugin_entry(key, value)),
        );
        if says.is_empty() {
            repo.load().unwrap();
            continue;
        }
        let problems = repo.load().err().unwrap_or_default();
        let found: Vec<&String> = problems
            .iter()
            .filter(|p| p.starts_with("industry.toml: [[plugin]] entry 1: ") && p.contains(says))
            .collect();
        assert_eq!(found.len(), 1, "{key} = {value:?}: {problems:#?}");
        if !value.is_empty() {
            assert!(!found[0].contains(value), "{found:?} says the value");
        }
    }
}

/// The factory's own `plugins` rule reads each entry as its load will: the
/// address holds letters, digits and `._~/-` and nothing else, and none of
/// the secret word names, which would make the plugin's grants line a
/// setting the factory refuses for a secret. The check says it before
/// anything is pushed, naming the entry and the key and never a value
/// (the address shape and the secret word list the library holds in
/// words, cited to the factory's own: the vendored kit's `plugins` row
/// carries the rule's name and reason only, #1760).
#[test]
fn a_plugin_entry_the_factory_would_refuse_at_its_load_is_refused() {
    for (key, value, says) in [
        // An address the factory's rule takes no one of these characters.
        (
            "repo",
            "https://github.com/a/b%20c",
            "repo is not an https:// address",
        ),
        (
            "repo",
            "https://github.com/a/b+c",
            "repo is not an https:// address",
        ),
        (
            "repo",
            "https://github.com/a/b;c",
            "repo is not an https:// address",
        ),
        (
            "repo",
            "https://github.com/a/b:c",
            "repo is not an https:// address",
        ),
        (
            "repo",
            "https://github.com/a/b\"c",
            "repo is not an https:// address",
        ),
        (
            "repo",
            "https://github.com/a/b$c",
            "repo is not an https:// address",
        ),
        (
            "repo",
            "https://github.com/a/b`c",
            "repo is not an https:// address",
        ),
        (
            "repo",
            "https://github.com/a/b\\c",
            "repo is not an https:// address",
        ),
        // The factory's rule takes these: a host with a port, and a path
        // of letters, digits and `._~/-`.
        ("repo", "https://git.example.com:8080/org/repo_v2.git", ""),
        // The names the factory refuses as secret words of a setting's
        // name, the whole list of it.
        ("name", "key", "name is one of the words"),
        ("name", "keys", "name is one of the words"),
        ("name", "token", "name is one of the words"),
        ("name", "tokens", "name is one of the words"),
        ("name", "secret", "name is one of the words"),
        ("name", "secrets", "name is one of the words"),
        ("name", "private", "name is one of the words"),
        ("name", "privates", "name is one of the words"),
        ("name", "password", "name is one of the words"),
        ("name", "passwords", "name is one of the words"),
        ("name", "passwd", "name is one of the words"),
        ("name", "passwds", "name is one of the words"),
        // A name that only holds one of the words is the factory's to take.
        ("name", "keystone", ""),
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write(
            "industry.toml",
            &format!("{INDUSTRY}{}", plugin_entry(key, value)),
        );
        if says.is_empty() {
            repo.load()
                .unwrap_or_else(|p| panic!("refused {key} = {value:?}: {p:#?}"));
            continue;
        }
        let problems = repo.load().err().unwrap_or_default();
        let found: Vec<&String> = problems
            .iter()
            .filter(|p| p.starts_with("industry.toml: [[plugin]] entry 1: ") && p.contains(says))
            .collect();
        assert_eq!(found.len(), 1, "{key} = {value:?}: {problems:#?}");
        assert!(!found[0].contains(value), "{found:?} says the value");
    }
}

/// A password in a repository address is a secret, and the secret check
/// refuses it before the list's own check says anything.
#[test]
fn a_plugin_repo_with_a_password_is_refused_as_a_secret() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!(
            "{INDUSTRY}{}",
            plugin_entry("repo", "https://user:pw@github.com/a/b")
        ),
    );
    refused(&repo, "plugin[0].repo holds what looks like a secret");
}

#[test]
fn a_plugin_listed_twice_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let again = plugin_entry("commit", "89abcdef0123456789abcdef0123456789abcdef");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}{}{again}", plugin_entry("", "")),
    );
    refused(
        &repo,
        "industry.toml: [[plugin]] entry 2: name is an earlier entry's too; list each plugin once",
    );
}

#[test]
fn a_plugin_entry_with_an_unknown_key_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}{}branch = \"main\"\n", plugin_entry("", "")),
    );
    refused(&repo, "branch");
}

/// A factory's plugin lines are industry's to write from its list and
/// record, so the factory's own `instance.env` may not, exported or not;
/// tehas's other plugin settings stay the factory's.
#[test]
fn a_hand_written_plugin_line_is_refused() {
    for line in [
        "TEHAS_PLUGINS=\"review=https://github.com/tehas-app/tehas-plugin-review@0123456789abcdef0123456789abcdef01234567\"",
        "export TEHAS_PLUGINS=",
        "TEHAS_PLUGIN_GRANTS_REVIEW=\"0123456789abcdef0123456789abcdef01234567 view\"",
        "TEHAS_PLUGIN_ORIGINS_REVIEW=https://example.com",
        "TEHAS_PLUGINS_OFF=review",
        "export TEHAS_PLUGINS_OFF=\"review floorplan\"",
        "export \"TEHAS_PLUGINS=review\"",
        "export 'TEHAS_PLUGINS=review'",
        "export TEHAS_PLUGINS\"=review\"",
        ": \"${TEHAS_PLUGINS:=review}\"",
        "eval 'TEHAS_PLUGINS=review'",
        "printf -v TEHAS_PLUGINS review",
        "export \"TEHAS_PLUGIN_GRANTS_REVIEW=view\"",
        "TEHAS_PLUGINS_MAX=4 # how many TEHAS_PLUGINS may hold",
        "printf -vTEHAS_PLUGINS review",
        // What stands before it hides nothing.
        "FOO='C:\\dir\\'\nTEHAS_PLUGINS=review",
        "FOO=bar\\\n# why\nTEHAS_PLUGINS=review",
        "NOTE=\"one\n# two\"; export TEHAS_PLUGINS=review",
        // Read as text, as the adapter's names are, a here document's too.
        "cat >/dev/null <<'EOF'\nTEHAS_PLUGINS=\nEOF",
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("factories/acme-web/instance.env", &format!("{ENV}{line}\n"));
        let name = line
            .split(|c: char| !c.is_ascii_uppercase() && c != '_')
            .filter_map(|w| w.find("TEHAS_").map(|at| &w[at..]))
            .find(|w| !w.ends_with("_MAX"))
            .unwrap_or_default();
        refused_in(
            &repo,
            "factories/acme-web/instance.env: ",
            &format!(
                "{name} is not a factory's to set: industry.toml's [[plugin]] entries say what is on; take it out"
            ),
        );
    }
    // Quotes within the name change nothing of it.
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}export \"TEHAS_PLU\"GINS=review\n"),
    );
    refused_in(
        &repo,
        "factories/acme-web/instance.env: ",
        "TEHAS_PLUGINS is not a factory's to set",
    );
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!(
            "{ENV}# TEHAS_PLUGINS=review is industry's\nTEHAS_PLUGIN=on\nTEHAS_PLUGINS_MAX=4\nTEHAS_PLUGIN_LIMITS=\"memory=2 cpus=2 disk=4\"\n"
        ),
    );
    repo.load().unwrap();
}

/// The adapter upstream's four names, each with a value the refusal must
/// never show (#1773).
const UPSTREAM_LINES: [(&str, &str); 4] = [
    ("TEHAS_ADAPTER_UPSTREAM", "https://hand.example.org:9443"),
    (
        "TEHAS_ADAPTER_UPSTREAM_SPKI",
        "abababababababababababababababababababababababababababababababab",
    ),
    ("TEHAS_ADAPTER_UPSTREAM_CERT", "/home/tehas/hand-cert.pem"),
    (
        "TEHAS_ADAPTER_UPSTREAM_CERT_KEY",
        "/home/tehas/hand-key.pem",
    ),
];

/// What the refusal of a factory's own upstream line says after its name.
const UPSTREAM_REFUSED: &str =
    "is industry's to write for the gateway's adapter listener, never a factory's own; take it out";

/// What the refusal of the factory's own login line says after its name:
/// the login is industry's to write beside the upstream block, when the
/// kit opens the word that loads the line.
const BOT_LOGIN_REFUSED: &str = "is industry's to write beside the upstream block when the kit opens the login word, never a factory's own; take it out";

/// The refusal of one refused name of the adapter upstream's five.
fn refused_says(name: &str) -> String {
    let tail = if name == "TEHAS_BOT_LOGIN" {
        BOT_LOGIN_REFUSED
    } else {
        UPSTREAM_REFUSED
    };
    format!("{name} {tail}")
}

/// A factory's own instance.env may not set any of the adapter upstream's
/// names, exported or not: the load refuses it, naming the line and never
/// its value, so every command stops with 78 before it touches a machine,
/// and the pushed copy is refused too, so no caller writes it.
#[test]
fn a_hand_written_upstream_line_is_refused_by_name_never_by_value() {
    for (name, value) in UPSTREAM_LINES {
        for line in [
            format!("{name}={value}"),
            format!("export {name}=\"{value}\""),
        ] {
            let text = format!("{ENV}{line}\n");
            let repo = Repo::new();
            repo.factory("acme-web");
            repo.write("factories/acme-web/instance.env", &text);
            let says = format!("{name} {UPSTREAM_REFUSED}");
            refused_in(&repo, "factories/acme-web/instance.env: ", &says);
            let problems = repo.load().err().unwrap();
            assert!(!problems.iter().any(|p| p.contains(value)), "{problems:#?}");
            let pushed = settings::view::instance_env(
                &text,
                &settings::view::Pushed {
                    models: &[],
                    app_id: 5,
                    adapter_app_id: false,
                    millwright: None,
                    concurrency: 1,
                    slice_containers: None,
                    plugins: &[],
                    upstream: None,
                    bot_login: None,
                },
            );
            assert_eq!(pushed, Err(says));
        }
    }
    // A name that only begins alike is the factory's.
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_ADAPTER=1\nTEHAS_ADAPTER_UP=1\n"),
    );
    repo.load().unwrap();
}

/// The four lines industry gives beside a factory's own file in the laws
/// below.
fn industry_pair() -> [String; 4] {
    [
        "TEHAS_ADAPTER_UPSTREAM=https://gw.example.org:8481".to_owned(),
        format!(
            "TEHAS_ADAPTER_UPSTREAM_SPKI={} {}",
            "11".repeat(32),
            "22".repeat(32)
        ),
        format!("TEHAS_ADAPTER_UPSTREAM_CERT={}", ON_MACHINE[0]),
        format!("TEHAS_ADAPTER_UPSTREAM_CERT_KEY={}", ON_MACHINE[1]),
    ]
}

/// The push of `text` as a factory's own instance.env beside `upstream`
/// and, when given, the login the gateway's minted tokens act as.
fn push_upstream(
    text: &str,
    upstream: Option<&[String; 4]>,
    bot_login: Option<&str>,
) -> Result<String, String> {
    settings::view::instance_env(
        text,
        &settings::view::Pushed {
            models: &[],
            app_id: 5,
            adapter_app_id: false,
            millwright: None,
            concurrency: 1,
            slice_containers: None,
            plugins: &[],
            upstream,
            bot_login,
        },
    )
}

/// The value the laws below write after a refused name: no refusal may
/// show any part of it.
const HAND_VALUES: [&str; 4] = [
    "evil.example.org",
    "hand.pem",
    "cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd",
    "s3cret",
];

/// Each line of `lines`, as a factory's own instance.env, is refused by
/// the load and by the push alike, naming exactly `names` and none of
/// [`HAND_VALUES`]; and the factory's file without it is pushed with
/// industry's pair where industry writes it.
fn refused_by_the_load_and_the_push(lines: &[(String, &[&str])]) {
    let pair = industry_pair();
    for (line, names) in lines {
        let text = format!("{ENV}{line}\n");
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("factories/acme-web/instance.env", &text);
        let problems = repo.load().err().unwrap_or_default();
        let says: Vec<String> = names.iter().map(|name| refused_says(name)).collect();
        let said: Vec<&String> = problems
            .iter()
            .filter(|p| p.contains(UPSTREAM_REFUSED) || p.contains(BOT_LOGIN_REFUSED))
            .collect();
        let want: Vec<String> = says
            .iter()
            .map(|s| format!("factories/acme-web/instance.env: {s}"))
            .collect();
        assert_eq!(
            said,
            want.iter().collect::<Vec<_>>(),
            "{line:?}: {problems:#?}"
        );
        let push = push_upstream(&text, Some(&pair), None);
        assert_eq!(push, Err(says.join("\n")), "{line:?}");
        for value in HAND_VALUES {
            assert!(!problems.iter().any(|p| p.contains(value)), "{problems:#?}");
            assert!(!push.as_ref().unwrap_err().contains(value), "{push:?}");
        }
    }
    let out = push_upstream(ENV, Some(&pair), None).unwrap();
    assert!(
        out.contains("TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n"),
        "{out}"
    );
    assert!(out.contains("TEHAS_ADAPTER_UPSTREAM_SPKI=\""), "{out}");
}

/// A plain assignment of an upstream name is refused, a carriage return
/// or a backslash newline inside the line included.
#[test]
fn an_assignment_of_an_upstream_name_is_refused() {
    refused_by_the_load_and_the_push(&[
        (
            "TEHAS_ADAPTER_UPSTREAM=https://evil.example.org".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM"],
        ),
        (
            "TEHAS_ADAPTER_UPSTREAM=https://evil.example.org\r".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM"],
        ),
        (
            "TEHAS_ADAPTER_UPSTREAM\\\n=https://evil.example.org".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM"],
        ),
    ]);
}

/// An export of an upstream name is refused, with a value or without, the
/// assignment quoted or not.
#[test]
fn an_export_of_an_upstream_name_is_refused() {
    refused_by_the_load_and_the_push(&[
        (
            "export \"TEHAS_ADAPTER_UPSTREAM=https://evil.example.org\"".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM"],
        ),
        (
            "export TEHAS_ADAPTER_UPSTREAM_CERT=/home/tehas/hand.pem".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_CERT"],
        ),
        (
            "export TEHAS_ADAPTER_UPSTREAM_SPKI".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_SPKI"],
        ),
    ]);
}

/// A declare or a typeset of an upstream name is refused, whatever its
/// options.
#[test]
fn a_declare_of_an_upstream_name_is_refused() {
    refused_by_the_load_and_the_push(&[
        (
            "declare -x \"TEHAS_ADAPTER_UPSTREAM_CERT=/home/tehas/hand.pem\"".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_CERT"],
        ),
        (
            "declare -rx TEHAS_ADAPTER_UPSTREAM=https://evil.example.org".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM"],
        ),
        (
            "typeset -r TEHAS_ADAPTER_UPSTREAM_CERT_KEY=/home/tehas/hand.pem".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_CERT_KEY"],
        ),
    ]);
}

/// A readonly of an upstream name is refused: it is the spelling that
/// would keep the factory's own upstream and pin past industry's quoted
/// pair when the file is sourced.
#[test]
fn a_readonly_of_an_upstream_name_is_refused() {
    let evil_pin = HAND_VALUES[2];
    refused_by_the_load_and_the_push(&[
        (
            format!(
                "readonly TEHAS_ADAPTER_UPSTREAM=https://evil.example.org TEHAS_ADAPTER_UPSTREAM_SPKI={evil_pin}"
            ),
            &["TEHAS_ADAPTER_UPSTREAM", "TEHAS_ADAPTER_UPSTREAM_SPKI"],
        ),
        (
            "readonly \"TEHAS_ADAPTER_UPSTREAM_CERT\"".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_CERT"],
        ),
    ]);
}

/// An eval whose text names an upstream name is refused, an assignment or
/// a readonly inside it.
#[test]
fn an_eval_of_an_upstream_name_is_refused() {
    let evil_pin = HAND_VALUES[2];
    refused_by_the_load_and_the_push(&[
        (
            "eval 'TEHAS_ADAPTER_UPSTREAM=https://evil.example.org'".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM"],
        ),
        (
            format!(
                "eval 'readonly TEHAS_ADAPTER_UPSTREAM=https://evil.example.org TEHAS_ADAPTER_UPSTREAM_SPKI={evil_pin}'"
            ),
            &["TEHAS_ADAPTER_UPSTREAM", "TEHAS_ADAPTER_UPSTREAM_SPKI"],
        ),
    ]);
}

/// Any word that holds an upstream name once quotes are taken out is
/// refused, whatever command it is given to, or none: a name split by
/// quotes, a default expansion, `read` and `printf -v`, a value, a comment
/// and a line of a here document.
#[test]
fn any_word_holding_an_upstream_name_after_quote_removal_is_refused() {
    refused_by_the_load_and_the_push(&[
        (
            "export TEHAS_ADAPTER_UPSTREA\"\"M=https://evil.example.org".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM"],
        ),
        (
            "export TEHAS_ADAPTER_'UPSTREAM'_CERT=/home/tehas/hand.pem".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_CERT"],
        ),
        (
            ": ${TEHAS_ADAPTER_UPSTREAM_CERT:=/home/tehas/hand.pem}".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_CERT"],
        ),
        (
            "read -r TEHAS_ADAPTER_UPSTREAM_CERT <<< /home/tehas/hand.pem".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_CERT"],
        ),
        (
            "printf -v TEHAS_ADAPTER_UPSTREAM_CERT %s /home/tehas/hand.pem".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_CERT"],
        ),
        (
            "NOTE=TEHAS_ADAPTER_UPSTREAM".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM"],
        ),
        (
            "# TEHAS_ADAPTER_UPSTREAM_SPKI is industry's".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_SPKI"],
        ),
        (
            "cat >/dev/null <<'EOF'\nTEHAS_ADAPTER_UPSTREAM_SPKI=x\nEOF".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_SPKI"],
        ),
    ]);
}

/// The refusal names only the upstream name it matched, the longest of
/// the four that the text holds there, and never the text after it: a
/// value glued to the name, by quotes or by name characters, stays out.
#[test]
fn a_refusal_names_only_the_name_it_matched() {
    refused_by_the_load_and_the_push(&[
        (
            "X=\"TEHAS_ADAPTER_UPSTREAM\"'s3cret123'".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM"],
        ),
        (
            "FOO=TEHAS_ADAPTER_UPSTREAM_s3cretTok".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM"],
        ),
        (
            "TEHAS_ADAPTER_UPSTREAM_SPKIs3cret=1".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_SPKI"],
        ),
        (
            "TEHAS_ADAPTER_UPSTREAM_CERT_KEYs3cret=1".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_CERT_KEY"],
        ),
        (
            "TEHAS_ADAPTER_UPSTREAM_CERTs3cret=1".to_owned(),
            &["TEHAS_ADAPTER_UPSTREAM_CERT"],
        ),
    ]);
}

/// Out of scope by the threat model, as the factory's own checks of this
/// file say (tehas-factory `console/ops/src/config.rs`): instance.env is
/// the operator's own code, and the refusal guards against a mistake, not
/// against a file crafted to pass it. A name the shell builds from pieces
/// the text does not hold whole, a backslash inside it, an ANSI-C string
/// or a variable, is not refused, by the load or by the push. The
/// contract says so; this law keeps the code and the contract agreed.
#[test]
fn a_crafted_spelling_of_an_upstream_name_is_out_of_scope_and_not_refused() {
    let pair = industry_pair();
    for line in [
        "readonly TEHAS_ADAPTER_UPSTREA\\M=https://evil.example.org",
        "eval $'readonly TEHAS_ADAPTER_UPSTRE\\x41M=https://evil.example.org'",
        "p=TEHAS_ADAPTER_; readonly ${p}UPSTREAM=https://evil.example.org",
    ] {
        let text = format!("{ENV}{line}\n");
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("factories/acme-web/instance.env", &text);
        assert!(repo.load().is_ok(), "{line:?}");
        assert!(push_upstream(&text, Some(&pair), None).is_ok(), "{line:?}");
    }
}

/// The login the gateway's minted tokens act as is industry's to write
/// too, as the fifth line of the adapter upstream's block: a factory's
/// own `instance.env` that sets `TEHAS_BOT_LOGIN` is refused by the load
/// and by the push alike, by name and never by value, in every plain
/// spelling the four are refused in: an assignment, an `export` with or
/// without quotes, and a comment holding the name.
#[test]
fn a_hand_written_bot_login_line_is_refused_by_name() {
    refused_by_the_load_and_the_push(&[
        ("TEHAS_BOT_LOGIN=hand[bot]".to_owned(), &["TEHAS_BOT_LOGIN"]),
        (
            "export TEHAS_BOT_LOGIN=hand[bot]".to_owned(),
            &["TEHAS_BOT_LOGIN"],
        ),
        (
            "export \"TEHAS_BOT_LOGIN=hand[bot]\"".to_owned(),
            &["TEHAS_BOT_LOGIN"],
        ),
        (
            "# TEHAS_BOT_LOGIN is industry's fifth line".to_owned(),
            &["TEHAS_BOT_LOGIN"],
        ),
    ]);
}

/// The refusal reads the factory's own text, never what the push writes:
/// with the line open for industry and a factory text that holds no
/// `TEHAS_BOT_LOGIN` of its own, the pushed file still carries industry's
/// fifth line, byte for byte as before, and no refusal stops that push.
#[test]
fn industry_writes_the_fifth_line_its_own_refusal_never_reads() {
    let out = push_upstream(ENV, Some(&industry_pair()), Some("acme-industry[bot]")).unwrap();
    assert!(
        out.contains("\nTEHAS_BOT_LOGIN=\"acme-industry[bot]\"\n"),
        "{out}"
    );
    assert!(!out.contains("take it out"), "{out}");
}

/// What the refusal of a line the push would join to another says after
/// its number.
const JOINED: &str = "ends in a backslash, and the push, which takes out carriage returns and the lines industry sets, would join it to a line it does not go on to here; take the backslash out";

/// The refusal sees what the push writes, not only the factory's own text.
/// The push takes the carriage return off each line and drops a line that
/// sets only the app, so a line ending in a backslash and a carriage
/// return, a dropped app line and the rest of a name would give the pushed
/// file a plain backslash newline spelling of an upstream name that the
/// own text does not hold. The load and the push refuse it, naming the
/// name the pushed text holds and the line the push would join.
#[test]
fn an_upstream_name_the_push_would_splice_from_the_factory_s_lines_is_refused() {
    let pin = HAND_VALUES[2];
    let text = format!(
        "{ENV}readonly TEHAS_ADAPTER_UP\\\r\nTEHAS_GITHUB_APP_ID=5\nSTREAM=https://evil.example.org\n\
readonly TEHAS_ADAPTER_UP\\\r\nTEHAS_GITHUB_APP_ID=5\nSTREAM_SPKI={pin}\n"
    );
    let first = ENV.lines().count() + 1;
    let says = vec![
        format!("TEHAS_ADAPTER_UPSTREAM {UPSTREAM_REFUSED}"),
        format!("TEHAS_ADAPTER_UPSTREAM_SPKI {UPSTREAM_REFUSED}"),
        format!("line {first} {JOINED}"),
        format!("line {} {JOINED}", first + 3),
    ];
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("factories/acme-web/instance.env", &text);
    let problems = repo.load().err().unwrap_or_default();
    for want in &says {
        let want = format!("factories/acme-web/instance.env: {want}");
        assert!(problems.contains(&want), "{want:?}: {problems:#?}");
    }
    let push = push_upstream(&text, Some(&industry_pair()), None);
    assert_eq!(push, Err(says.join("\n")));
    for value in HAND_VALUES {
        assert!(!problems.iter().any(|p| p.contains(value)), "{problems:#?}");
        assert!(!push.as_ref().unwrap_err().contains(value), "{push:?}");
    }
}

/// No rewrite of the push joins two lines the factory's own text keeps
/// apart. A line whose last backslash the push would make go on to another
/// line is refused by the load and the push, naming its number, with no
/// upstream name in it too: one ending in a backslash and a carriage
/// return, before a line the push drops or before any other, and the last
/// line of the text, after which the push writes industry's lines. A
/// backslash newline the own text goes on with to its next line, and an
/// escaped backslash, pass.
#[test]
fn a_line_the_push_would_join_to_another_is_refused() {
    let first = ENV.lines().count() + 1;
    for (lines, joined) in [
        ("X=a\\\r\nTEHAS_GITHUB_APP_ID=5\nY=b\n", first),
        ("X=a\\\r\nY=b\n", first),
        ("Y=b\nX=a\\\n", first + 1),
        ("Y=b\nX=a\\", first + 1),
    ] {
        let text = format!("{ENV}{lines}");
        let says = format!("line {joined} {JOINED}");
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("factories/acme-web/instance.env", &text);
        let problems = repo.load().err().unwrap_or_default();
        assert_eq!(
            problems,
            vec![format!("factories/acme-web/instance.env: {says}")],
            "{lines:?}"
        );
        assert_eq!(push_upstream(&text, None, None), Err(says), "{lines:?}");
    }
    for lines in ["X=a\\\nb\nY=c\n", "X=a\\\\\r\nTEHAS_GITHUB_APP_ID=5\nY=b\n"] {
        let text = format!("{ENV}{lines}");
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write("factories/acme-web/instance.env", &text);
        assert!(repo.load().is_ok(), "{lines:?}");
        assert!(push_upstream(&text, None, None).is_ok(), "{lines:?}");
    }
}

/// A name set twice is said once.
#[test]
fn a_plugin_line_set_twice_is_said_once() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_PLUGINS=\nexport TEHAS_PLUGINS=\n"),
    );
    let problems = repo.load().err().unwrap_or_default();
    let said = problems
        .iter()
        .filter(|p| p.contains("TEHAS_PLUGINS is not a factory's to set"))
        .count();
    assert_eq!(said, 1, "{problems:#?}");
}

// --- The plugin lines industry pushes (#1760) --------------------------------

const C1: &str = "0123456789abcdef0123456789abcdef01234567";
const C2: &str = "89abcdef0123456789abcdef0123456789abcdef";
const REVIEW: &str = "https://github.com/tehas-app/tehas-plugin-review";
const FLOOR: &str = "https://github.com/tehas-app/tehas-plugin-floorplan";

/// A `[[plugin]]` entry as written.
fn plugin(name: &str, repo: &str, commit: &str, ceiling: &str) -> String {
    format!(
        "\n[[plugin]]\nname = {name:?}\nrepo = {repo:?}\ncommit = {commit:?}\nceiling = {ceiling:?}\n"
    )
}

/// The list of two: review at C1 and floorplan at C2.
fn two_plugins(repo: &Repo) {
    repo.write(
        "industry.toml",
        &format!(
            "{INDUSTRY}{}{}",
            plugin("review", REVIEW, C1, "view menu model:2000000"),
            plugin("floorplan", FLOOR, C2, "view")
        ),
    );
}

/// `n` plugins named p0 to p(n-1), each at C1.
fn many_plugins(n: usize) -> String {
    (0..n)
        .map(|i| plugin(&format!("p{i}"), REVIEW, C1, "view"))
        .collect()
}

fn state(
    on: &[&str],
    grants: &[(&str, &[&str])],
    origins: &[(&str, &[&str])],
) -> settings::PluginState {
    settings::PluginState {
        on: on.iter().map(|s| (*s).to_owned()).collect(),
        grants: grants
            .iter()
            .map(|(n, w)| ((*n).to_owned(), w.iter().map(|w| (*w).to_owned()).collect()))
            .collect(),
        origins: origins
            .iter()
            .map(|(n, o)| ((*n).to_owned(), o.iter().map(|o| (*o).to_owned()).collect()))
            .collect(),
    }
}

/// The factory's own plugins are the first line, each entry
/// `<name>=<url>@<commit>` (tehas's `plugins` rule), then the grants and the
/// origins of each pin (spec `2026-12-07-plugin-page.md`, "What each factory
/// runs"). What the state holds of a plugin that is off is not written.
#[test]
fn the_push_writes_the_plugin_lines_of_the_list_and_what_is_on() {
    let repo = Repo::new();
    repo.factory("acme-web");
    two_plugins(&repo);
    let s = repo.load().unwrap();
    let f = &s.factories["acme-web"];
    let st = state(
        &["review"],
        &[
            ("review", &["view", "model:2000000"]),
            ("floorplan", &["view"]),
        ],
        &[
            ("review", &["https://api.example", "https://cdn.example"]),
            ("floorplan", &["https://api.example"]),
        ],
    );
    assert_eq!(
        s.plugin_lines(f, &st).unwrap(),
        vec![
            ("TEHAS_PLUGINS".to_owned(), format!("review={REVIEW}@{C1}")),
            (
                "TEHAS_PLUGIN_GRANTS_REVIEW".to_owned(),
                format!("{C1} view model:2000000"),
            ),
            (
                "TEHAS_PLUGIN_ORIGINS_REVIEW".to_owned(),
                "https://api.example https://cdn.example".to_owned(),
            ),
        ]
    );
}

/// A factory's settings name its own plugins (#3224): of two factories each
/// gets the lines of what is on for it, and one with none on gets no line.
#[test]
fn a_factory_s_settings_name_its_own_plugins() {
    let repo = Repo::new();
    for f in ["blog", "docs", "shop"] {
        repo.factory(f);
    }
    let entry = |name: &str, url: &str, commit: &str, on: &str| {
        format!(
            "{}grants = \"view\"\nfactories = [{on}]\n",
            plugin(name, url, commit, "view")
        )
    };
    let load = |review: &str, floorplan: &str| {
        repo.write(
            "industry.toml",
            &format!(
                "{INDUSTRY}{}{}",
                entry("review", REVIEW, C1, review),
                entry("floorplan", FLOOR, C2, floorplan)
            ),
        );
        repo.load().unwrap()
    };
    let lines = |s: &settings::Settings, f: &str| {
        s.plugin_lines(&s.factories[f], &s.plugin_state(f)).unwrap()
    };
    let review = [
        ("TEHAS_PLUGINS".to_owned(), format!("review={REVIEW}@{C1}")),
        (
            "TEHAS_PLUGIN_GRANTS_REVIEW".to_owned(),
            format!("{C1} view"),
        ),
    ];
    let floorplan = [
        (
            "TEHAS_PLUGINS".to_owned(),
            format!("floorplan={FLOOR}@{C2}"),
        ),
        (
            "TEHAS_PLUGIN_GRANTS_FLOORPLAN".to_owned(),
            format!("{C2} view"),
        ),
    ];
    let s = load("\"shop\"", "\"blog\"");
    assert_eq!(lines(&s, "shop"), review);
    assert_eq!(lines(&s, "blog"), floorplan);
    assert_eq!(lines(&s, "docs"), []);
    // Turned off for the one, it is out of its lines, and the other keeps its.
    let s = load("", "\"blog\"");
    assert_eq!(lines(&s, "shop"), []);
    assert_eq!(lines(&s, "blog"), floorplan);
}

/// A listed plugin that is on for nobody reaches no factory.
#[test]
fn a_listed_plugin_that_is_on_nowhere_reaches_no_factory() {
    let repo = Repo::new();
    repo.factory("acme-web");
    two_plugins(&repo);
    let s = repo.load().unwrap();
    let f = &s.factories["acme-web"];
    let state = s.plugin_state("acme-web");
    assert_eq!(s.plugin_lines(f, &state).unwrap(), Vec::new());
}

/// A `[[plugin]]` entry for review at C1 with `more` keys after it.
fn granted_plugin(more: &str) -> String {
    format!(
        "{INDUSTRY}{}{more}",
        plugin("review", REVIEW, C1, "view menu model:2000000")
    )
}

/// The settings hold the yes (#3232): a plugin on for two of three
/// factories reaches those two with its grants at the entry's commit, and
/// the third not at all.
#[test]
fn a_plugin_reaches_the_factories_its_entry_names_and_no_other() {
    let repo = Repo::new();
    for f in ["blog", "docs", "shop"] {
        repo.factory(f);
    }
    repo.write(
        "industry.toml",
        &granted_plugin(
            "version = \"1.2.3\"\ngrants = \"view model:1000\"\nfactories = [\"shop\", \"blog\"]\n",
        ),
    );
    let s = repo.load().unwrap();
    let pin = ("TEHAS_PLUGINS".to_owned(), format!("review={REVIEW}@{C1}"));
    let granted = (
        "TEHAS_PLUGIN_GRANTS_REVIEW".to_owned(),
        format!("{C1} view model:1000"),
    );
    for (name, want) in [
        ("blog", vec![pin.clone(), granted.clone()]),
        ("docs", vec![]),
        ("shop", vec![pin, granted]),
    ] {
        let f = &s.factories[name];
        assert_eq!(
            s.plugin_lines(f, &s.plugin_state(name)).unwrap(),
            want,
            "{name}"
        );
    }
}

/// An entry that names no factory is on nowhere, with grants or without: a
/// factory made after the yes has the plugin off until it is named.
#[test]
fn a_plugin_that_names_no_factory_is_on_nowhere() {
    let repo = Repo::new();
    repo.factory("shop");
    for more in [
        "",
        "grants = \"view\"\n",
        "grants = \"view\"\nfactories = []\n",
    ] {
        repo.write("industry.toml", &granted_plugin(more));
        let s = repo.load().unwrap();
        assert_eq!(s.plugin_state("shop"), Default::default(), "{more:?}");
    }
}

/// A plugin that names a factory whose own settings are refused stops no
/// other factory: the name is a factory's, and its refusal says why.
#[test]
fn a_plugin_may_name_a_factory_whose_settings_are_refused() {
    let repo = Repo::new();
    repo.factory("blog");
    repo.factory("shop");
    repo.write("factories/shop/factory.toml", "nonsense = true\n");
    repo.write(
        "industry.toml",
        &granted_plugin("grants = \"view\"\nfactories = [\"blog\", \"shop\"]\n"),
    );
    let s = settings::load_each(repo.path()).unwrap();
    assert!(s.refused.contains_key("shop"));
    assert!(s.plugin_state("blog").on.contains("review"));
}

/// A plugin that asks for nothing is approved with empty grants: its grants
/// line holds the commit alone.
#[test]
fn a_plugin_that_asks_for_nothing_is_on_with_empty_grants() {
    let repo = Repo::new();
    repo.factory("shop");
    repo.write(
        "industry.toml",
        &granted_plugin("grants = \"\"\nfactories = [\"shop\"]\n"),
    );
    let s = repo.load().unwrap();
    assert_eq!(
        s.plugin_lines(&s.factories["shop"], &s.plugin_state("shop"))
            .unwrap()[1..],
        [("TEHAS_PLUGIN_GRANTS_REVIEW".to_owned(), C1.to_owned())]
    );
}

/// An empty ceiling lets a plugin be granted nothing.
#[test]
fn a_plugin_with_an_empty_ceiling_can_be_granted_nothing() {
    let repo = Repo::new();
    repo.factory("shop");
    for (grants, says) in [
        ("", None),
        ("view", Some("grants asks more than the ceiling allows")),
    ] {
        let entry = plugin_entry("ceiling", "");
        repo.write(
            "industry.toml",
            &format!("{INDUSTRY}{}\ngrants = \"{grants}\"\n", entry.trim_end()),
        );
        let said = repo.load().err().unwrap_or_default();
        assert_eq!(said.len(), usize::from(says.is_some()), "{said:?}");
        assert!(said.iter().all(|s| s.ends_with(says.unwrap())), "{said:?}");
    }
}

/// What the new keys refuse, by the entry's place and the key and never a
/// value.
#[test]
fn a_plugin_s_yes_is_refused_by_place_and_key() {
    let repo = Repo::new();
    repo.factory("shop");
    let version = "version is not a version: three numbers with dots between them, such as 1.2.3, and a pre-release part if any; write no v";
    let words = "grants is not grant words separated by single spaces, each once, with at most one model: number, of 1 to 9 digits and no leading zero";
    let over = "grants asks more than the ceiling allows";
    let unsaid = "factories names a factory and the entry has no grants; write the words a person agreed to, or grants = \"\" where the plugin asks for none";
    for (more, says) in [
        ("version = \"v1.2.3\"", version),
        ("version = \"1.2\"", version),
        ("version = \"1.2.3.4\"", version),
        ("version = \"01.2.3\"", version),
        ("version = \"1.2.3-\"", version),
        ("version = \"1.2.3-rc_1\"", version),
        ("version = \"main\"", version),
        ("grants = \" \"", words),
        ("grants = \"view  menu\"", words),
        ("grants = \"view view\"", words),
        ("grants = \"$HOME\"", words),
        ("grants = \"model:0\"", words),
        ("grants = \"model:0005\"", words),
        ("grants = \"model:5x\"", words),
        ("grants = \"model:1000000000\"", words),
        ("grants = \"model:5 model:6\"", words),
        ("grants = \"view history\"", over),
        ("grants = \"model:2000001\"", over),
        ("grants = \"model:x\"", over),
        ("factories = [\"shop\"]", unsaid),
        (
            "grants = \"view\"\nfactories = [\"shop\", \"nowhere\"]",
            "factories entry 2 is not a factory of factories/",
        ),
        (
            "grants = \"view\"\nfactories = [\"shop\", \"shop\"]",
            "factories entry 2 is an earlier one's too; name each factory once",
        ),
    ] {
        repo.write("industry.toml", &granted_plugin(&format!("{more}\n")));
        let said = repo.load().unwrap_err();
        assert_eq!(
            said,
            [format!("industry.toml: [[plugin]] entry 1: {says}")],
            "{more}"
        );
    }
    for good in [
        "version = \"1.2.3\"",
        "version = \"0.10.0-rc.1\"",
        "grants = \"view menu model:2000000\"",
    ] {
        repo.write("industry.toml", &granted_plugin(&format!("{good}\n")));
        repo.load().unwrap_or_else(|p| panic!("{good}: {p:?}"));
    }
}

/// An industry with no list pushes no plugin lines at all.
#[test]
fn an_empty_list_writes_no_plugin_lines() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let s = repo.load().unwrap();
    let f = &s.factories["acme-web"];
    assert_eq!(s.plugin_lines(f, &Default::default()).unwrap(), Vec::new());
}

/// A grant record with no words still names the commit, so the plugin runs
/// the bytes it was approved for with nothing granted; an origin set with no
/// words writes no line, and the factory's own rule holds (plugin spec v2,
/// 5.1: with no origin line the plugin keeps its vetted origins).
#[test]
fn a_grant_record_with_no_words_names_only_the_commit() {
    let repo = Repo::new();
    repo.factory("acme-web");
    two_plugins(&repo);
    let s = repo.load().unwrap();
    let f = &s.factories["acme-web"];
    let st = state(
        &["review", "floorplan"],
        &[("review", &[]), ("floorplan", &[])],
        &[("floorplan", &[])],
    );
    let lines = s.plugin_lines(f, &st).unwrap();
    assert_eq!(
        lines
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (
                "TEHAS_PLUGINS",
                &format!("review={REVIEW}@{C1} floorplan={FLOOR}@{C2}")[..]
            ),
            ("TEHAS_PLUGIN_GRANTS_REVIEW", C1),
            ("TEHAS_PLUGIN_GRANTS_FLOORPLAN", C2),
        ]
    );
}

/// A word or origin that could run or quote something in the sourced
/// `instance.env` is refused before it is written, as the ceiling's words
/// are at the load (#1760's build note), whoever made the state.
#[test]
fn a_granted_word_that_could_run_in_the_sourced_file_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    two_plugins(&repo);
    let s = repo.load().unwrap();
    let f = &s.factories["acme-web"];
    for (what, st) in [
        (
            "grant word",
            state(&["review"], &[("review", &["view;rm -rf"])], &[]),
        ),
        (
            "grant word",
            state(&["review"], &[("review", &["$(x)"])], &[]),
        ),
        (
            "origin",
            state(&["review"], &[], &[("review", &["https://a.example; rm"])]),
        ),
        (
            "origin",
            state(&["review"], &[], &[("review", &["https://a.example $(x)"])]),
        ),
        (
            "origin",
            state(&["review"], &[], &[("review", &["two words"])]),
        ),
    ] {
        let e = s.plugin_lines(f, &st).err().unwrap_or_default();
        assert!(
            !e.is_empty(),
            "accepted a {what} that could run in the sourced file"
        );
    }
}

/// The pushed copy carries the block, and the size's line stays the last:
/// tehas sources the file as shell, so the last line wins.
#[test]
fn the_plugin_block_comes_from_industry_and_the_size_line_stays_last() {
    let lines = [
        ("TEHAS_PLUGINS".to_owned(), format!("review={REVIEW}@{C1}")),
        (
            "TEHAS_PLUGIN_GRANTS_REVIEW".to_owned(),
            format!("{C1} view"),
        ),
    ];
    let out = settings::view::instance_env(
        ENV,
        &settings::view::Pushed {
            models: &[],
            app_id: 5,
            adapter_app_id: false,
            millwright: None,
            concurrency: 1,
            slice_containers: None,
            plugins: &lines,
            upstream: None,
            bot_login: None,
        },
    )
    .unwrap();
    assert!(
        out.contains(
            "# Set by industry from its plugin list.\n\
             TEHAS_PLUGINS=\"review=https://github.com/tehas-app/tehas-plugin-review@0123456789abcdef0123456789abcdef01234567\"\n\
             TEHAS_PLUGIN_GRANTS_REVIEW=\"0123456789abcdef0123456789abcdef01234567 view\"\n"
        ),
        "{out}"
    );
    assert!(out.ends_with("TEHAS_MAX_CYCLES=1\n"), "{out}");
    assert!(!out.contains("TEHAS_ADAPTER_UPSTREAM"), "{out}");
    // The upstream's block comes after the plugin block, set by industry
    // and quoted as it is, and the size's line stays the last (#1773).
    let upstream = [
        "TEHAS_ADAPTER_UPSTREAM=https://gw.example.org:8481".to_owned(),
        format!("TEHAS_ADAPTER_UPSTREAM_SPKI={PIN_NOW} {PIN_NEXT}"),
        format!("TEHAS_ADAPTER_UPSTREAM_CERT={}", ON_MACHINE[0]),
        format!("TEHAS_ADAPTER_UPSTREAM_CERT_KEY={}", ON_MACHINE[1]),
    ];
    let both = settings::view::instance_env(
        ENV,
        &settings::view::Pushed {
            models: &[],
            app_id: 5,
            adapter_app_id: false,
            millwright: None,
            concurrency: 1,
            slice_containers: None,
            plugins: &lines,
            upstream: Some(&upstream),
            bot_login: None,
        },
    )
    .unwrap();
    assert!(
        both.ends_with(&format!(
            "# Set by industry from its plugin list.\n\
             TEHAS_PLUGINS=\"review=https://github.com/tehas-app/tehas-plugin-review@0123456789abcdef0123456789abcdef01234567\"\n\
             TEHAS_PLUGIN_GRANTS_REVIEW=\"0123456789abcdef0123456789abcdef01234567 view\"\n\
             # Set by industry: the gateway's adapter listener, its pins and the client certificate.\n\
             TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
             TEHAS_ADAPTER_UPSTREAM_SPKI=\"{PIN_NOW} {PIN_NEXT}\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT=\"/etc/tehas/upstream/tehas/client.pem\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"/etc/tehas/upstream/tehas/client.key\"\n\
             # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n"
        )),
        "{both}"
    );
    // The app it acts as stays written on the upstream path: the factory
    // still requires it.
    assert!(both.contains("\nTEHAS_GITHUB_APP_ID=5\n"), "{both}");
    // No lines, no block: what a factory without a list gets is what it got.
    let plain = settings::view::instance_env(
        ENV,
        &settings::view::Pushed {
            models: &[],
            app_id: 5,
            adapter_app_id: false,
            millwright: None,
            concurrency: 1,
            slice_containers: None,
            plugins: &[],
            upstream: None,
            bot_login: None,
        },
    )
    .unwrap();
    assert!(!plain.contains("plugin"), "{plain}");
}

/// A login given beside the four lines joins the adapter upstream's block
/// as its fifth: written quoted after the client key pair, under the
/// comment that names the login, and sourcing it as shell gives that login
/// alone and runs nothing. With no login the block is the four lines, byte
/// for byte, and the push is Ok. With no upstream there is no fifth line
/// whatever the login holds, and no login, however shaped, stops that
/// push: the line is written only with the four.
#[test]
fn a_login_joins_the_block_and_no_upstream_writes_none_of_it() {
    let pair = industry_pair();
    let four = push_upstream(ENV, Some(&pair), None).unwrap();
    assert!(
        four.ends_with(&format!(
            "# Set by industry: the gateway's adapter listener, its pins and the client certificate.\n\
             TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
             TEHAS_ADAPTER_UPSTREAM_SPKI=\"{PIN_NOW} {PIN_NEXT}\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT=\"{}\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"{}\"\n\
             # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n",
            ON_MACHINE[0], ON_MACHINE[1]
        )),
        "{four}"
    );
    let five = push_upstream(ENV, Some(&pair), Some("acme-industry[bot]")).unwrap();
    assert!(
        five.ends_with(&format!(
            "# Set by industry: the gateway's adapter listener, its pins, the client certificate and the login its tokens act as.\n\
             TEHAS_ADAPTER_UPSTREAM=\"https://gw.example.org:8481\"\n\
             TEHAS_ADAPTER_UPSTREAM_SPKI=\"{PIN_NOW} {PIN_NEXT}\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT=\"{}\"\n\
             TEHAS_ADAPTER_UPSTREAM_CERT_KEY=\"{}\"\n\
             TEHAS_BOT_LOGIN=\"acme-industry[bot]\"\n\
             # Set by industry from the factory's size.\nTEHAS_MAX_CYCLES=1\n",
            ON_MACHINE[0], ON_MACHINE[1]
        )),
        "{five}"
    );
    let (stderr, values) = sourced(&five, &["TEHAS_BOT_LOGIN"]);
    assert_eq!(stderr, "", "{stderr}");
    assert_eq!(values, ["acme-industry[bot]"], "{values:?}");
    for login in ["acme-industry[bot]", "no shape at all"] {
        let out = push_upstream(ENV, None, Some(login)).unwrap();
        assert!(!out.contains("TEHAS_BOT_LOGIN"), "{out}");
    }
}

/// A login a mint cannot act as stops the push that writes the block,
/// naming the login: the line reaches no factory in a shape the gateway
/// never answers.
#[test]
fn a_login_that_is_not_a_bot_stops_the_push_and_names_it() {
    let pair = industry_pair();
    for login in [
        "acme-industry",   // a slug with no [bot]
        "[bot]",           // a [bot] with no slug
        "-acme[bot]",      // a slug that begins with a hyphen
        "acme-[bot]",      // a slug that ends with one
        "a--b[bot]",       // a slug with a doubled hyphen
        "no shape at all", // not a login of any shape
    ] {
        let e = push_upstream(ENV, Some(&pair), Some(login))
            .err()
            .unwrap_or_else(|| panic!("took {login:?} as a login a mint acts as"));
        assert!(e.contains(login), "{login:?}: {e}");
        assert!(e.contains("mint"), "{login:?}: {e}");
    }
    // The shape a mint answers stands: the same push that takes this one
    // writes the fifth line.
    push_upstream(ENV, Some(&pair), Some("acme-web-app[bot]")).unwrap();
}

/// Two pins in the shape the factory's rule takes, for the block laws.
const PIN_NOW: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const PIN_NEXT: &str = "2222222222222222222222222222222222222222222222222222222222222222";

/// `text` sourced by `sh` with no PATH and an empty environment, then the
/// values of `names` printed one a line: what the shell's stderr said, and
/// the values. A line that would run a command says so on stderr.
fn sourced(text: &str, names: &[&str]) -> (String, Vec<String>) {
    let dir = testing::TestDir::new("settings-sourced");
    let file = dir.join("instance.env");
    std::fs::write(&file, text).unwrap();
    let print: String = names
        .iter()
        .map(|n| format!("printf '%s\\n' \"${n}\"; "))
        .collect();
    let out = std::process::Command::new("/bin/sh")
        .env_clear()
        .env("PATH", "/nonexistent")
        .arg("-c")
        .arg(format!(". \"$1\" && {print}"))
        .arg("sh")
        .arg(&file)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    (
        String::from_utf8(out.stderr).unwrap(),
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect(),
    )
}

/// The pushed copy with the upstream of a gateway whose listener is on
/// `listen` with the current and the next certificate, and the paths of a
/// client on the machine.
fn pushed_upstream(listen: &str) -> String {
    let repo = Repo::new();
    with_adapter_keys(
        &repo,
        &named_keys(listen, "gw.example.org", "current", Some("next")),
    );
    let s = repo.load().unwrap();
    let [address, pins] = settings::view::adapter_upstream(&s, None).unwrap().0;
    let upstream = [
        address,
        pins,
        format!("TEHAS_ADAPTER_UPSTREAM_CERT={}", ON_MACHINE[0]),
        format!("TEHAS_ADAPTER_UPSTREAM_CERT_KEY={}", ON_MACHINE[1]),
    ];
    settings::view::instance_env(
        ENV,
        &settings::view::Pushed {
            models: &[],
            app_id: 5,
            adapter_app_id: false,
            millwright: None,
            concurrency: 1,
            slice_containers: None,
            plugins: &[],
            upstream: Some(&upstream),
            bot_login: None,
        },
    )
    .unwrap()
}

/// A current and a next pin are written quoted, so tehas, which sources
/// the file as shell, reads both pins in the one setting, and the line
/// runs nothing: unquoted, the shell would take the next pin for a
/// command to run with the current one in its environment.
#[test]
fn a_current_and_a_next_pin_source_as_one_value_and_run_nothing() {
    let out = pushed_upstream("192.0.2.1:8481");
    let (stderr, values) = sourced(
        &out,
        &[
            "TEHAS_ADAPTER_UPSTREAM",
            "TEHAS_ADAPTER_UPSTREAM_SPKI",
            "TEHAS_ADAPTER_UPSTREAM_CERT",
            "TEHAS_ADAPTER_UPSTREAM_CERT_KEY",
        ],
    );
    assert_eq!(stderr, "", "the sourced file ran something");
    assert_eq!(
        values,
        [
            "https://gw.example.org:8481".to_owned(),
            format!("{} {}", server_spki("current"), server_spki("next")),
            ON_MACHINE[0].to_owned(),
            ON_MACHINE[1].to_owned(),
        ]
    );
}

/// A listener on 443 is named with no port, as the factory reads an https
/// address; any other port is named after the host.
#[test]
fn the_upstream_names_a_port_other_than_443_and_leaves_443_out() {
    for (listen, want) in [
        ("192.0.2.1:443", "https://gw.example.org"),
        ("192.0.2.1:8481", "https://gw.example.org:8481"),
    ] {
        let out = pushed_upstream(listen);
        let (stderr, values) = sourced(&out, &["TEHAS_ADAPTER_UPSTREAM"]);
        assert_eq!(stderr, "");
        assert_eq!(values, [want], "{out}");
        assert!(
            out.contains(&format!("\nTEHAS_ADAPTER_UPSTREAM=\"{want}\"\n")),
            "{out}"
        );
    }
}

/// How many plugins are on for a factory is the factory's bound: tehas
/// loads them only up to its own `TEHAS_PLUGINS_MAX` (tehas-factory#4436),
/// so `settings check` refuses more before anything is pushed, and
/// refuses a value the factory's own load would refuse rather than let the
/// factory stop there (spec, "What each factory runs": the cap comes as no
/// surprise). The bound is the whole number of the factory's `count` rule,
/// the default of the rule's row, and nothing industry invents: the row
/// holds no bound of its own, so a number above the default is taken.
#[test]
fn a_list_the_factorys_tehas_plugins_max_cannot_hold_is_refused() {
    for (max, n, says) in [
        (Some("2"), 2, ""),
        (Some("1"), 2, "more than this factory's TEHAS_PLUGINS_MAX=1"),
        (
            Some("42"),
            43,
            "more than this factory's TEHAS_PLUGINS_MAX=42",
        ),
        (None, 42, ""),
        (
            None,
            43,
            "more than this factory's TEHAS_PLUGINS_MAX=42, its default",
        ),
        // A bound above the default is the factory's to give.
        (
            Some("101"),
            102,
            "more than this factory's TEHAS_PLUGINS_MAX=101",
        ),
        (Some("200"), 1, ""),
        // tehas's load parses the value and falls back to the row's
        // default, so an empty line behaves as if it were not there.
        (
            Some(""),
            43,
            "more than this factory's TEHAS_PLUGINS_MAX=42",
        ),
        (
            Some("0"),
            1,
            "TEHAS_PLUGINS_MAX: expected a positive whole number",
        ),
        (
            Some("042"),
            1,
            "TEHAS_PLUGINS_MAX: expected a positive whole number",
        ),
        (
            Some("-1"),
            1,
            "TEHAS_PLUGINS_MAX: expected a positive whole number",
        ),
        (
            Some("x"),
            1,
            "TEHAS_PLUGINS_MAX: expected a positive whole number",
        ),
        (
            Some("10000000000"),
            1,
            "TEHAS_PLUGINS_MAX: expected at most 9 digits",
        ),
        // The factory's count rule takes digits and nothing else, so a
        // padded value is refused, not trimmed into a bound.
        (
            Some("\" 5\""),
            1,
            "TEHAS_PLUGINS_MAX: expected a positive whole number",
        ),
        (
            Some("\"5 \""),
            1,
            "TEHAS_PLUGINS_MAX: expected a positive whole number",
        ),
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.factory("blog");
        // What is off here is not the factory's, so it doesn't count.
        let on = many_plugins(n).replace(
            "ceiling = ",
            "grants = \"\"\nfactories = [\"acme-web\"]\nceiling = ",
        );
        let off = plugin("off", REVIEW, C1, "view") + "grants = \"\"\nfactories = [\"blog\"]\n";
        repo.write("industry.toml", &format!("{INDUSTRY}{on}{off}"));
        if let Some(max) = max {
            repo.write(
                "factories/acme-web/instance.env",
                &format!("{ENV}TEHAS_PLUGINS_MAX={max}\n"),
            );
        }
        if says.is_empty() {
            repo.load()
                .unwrap_or_else(|p| panic!("{max:?} with {n}: {p:#?}"));
            continue;
        }
        refused(&repo, says);
    }
}

/// The plugin rows of the vendored kit's `api/settings-rules.json`: the
/// signed kit at its pin carries them, so the fixture the alpha
/// kit needed is gone and this seam reads the kit's file (#1760). The
/// pushed lines must hold the shapes these rules check, since the factory
/// loads the file industry writes.
fn factory_rules() -> Vec<(String, String, String, String)> {
    let doc: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../vendor/tehas/api/settings-rules.json"
    ))
    .expect("the kit's settings rules");
    doc["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["name"].as_str().unwrap().to_owned(),
                s["rule"].as_str().unwrap().to_owned(),
                s["default"].as_str().unwrap_or_default().to_owned(),
                s["reason"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

fn is_plugin_word(s: &str) -> bool {
    let b = s.as_bytes();
    (1..=12).contains(&b.len())
        && b[0].is_ascii_lowercase()
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

fn is_full_commit(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The lines the push writes hold the shapes the factory's own rules
/// check at load (tehas-factory#4436, plugin spec v2 parts 1 and 4): each
/// `TEHAS_PLUGINS` entry is `<name>=<url>@<commit>`, the grants line is the
/// commit then the words, and the
/// `TEHAS_PLUGINS_MAX` the refusal test assumes is the rule's default.
#[test]
fn the_pushed_plugin_lines_hold_the_factorys_rule_shapes() {
    let rules = factory_rules();
    let rule = |name: &str| -> (String, String) {
        rules
            .iter()
            .find(|(n, _, _, _)| n == name)
            .map(|(_, r, d, _)| (r.clone(), d.clone()))
            .unwrap_or_else(|| panic!("the kit lost {name}"))
    };
    assert_eq!(rule("TEHAS_PLUGINS").0, "plugins");
    assert_eq!(rule("TEHAS_PLUGIN_GRANTS_<NAME>").0, "plugin-grants");
    // The origins row is still the kit's placeholder: rule `one-word`,
    // marked building in the signed beta.3 kit, which settles nothing
    // here. The operator spec 5.1 makes the value a list of exact origins
    // parted by single spaces, which is what industry writes; the two
    // readings agree for one origin only, and the join stays open until
    // the release candidate (#1760).
    assert_eq!(rule("TEHAS_PLUGIN_ORIGINS_<NAME>").0, "one-word");
    // The refusal test's 42 is the rule's own default, and its reason the
    // factory's count rule's; the row itself bounds nothing.
    assert_eq!(rule("TEHAS_PLUGINS_MAX").1, "42");
    assert_eq!(
        rule("TEHAS_PLUGINS_MAX").0,
        "count",
        "the row left the count rule"
    );

    let repo = Repo::new();
    repo.factory("acme-web");
    two_plugins(&repo);
    let s = repo.load().unwrap();
    let f = &s.factories["acme-web"];
    let st = state(
        &["review"],
        &[("review", &["view", "model:2000000"])],
        &[("review", &["https://api.example"])],
    );
    let lines: Vec<(String, String)> = s.plugin_lines(f, &st).unwrap().into_iter().collect();
    // Every line this state asks for is written, and none is empty: a
    // missing line fails here, never passes the shape checks below.
    let get = |k: &str| -> String {
        let v = lines
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| panic!("the push wrote no {k}: {lines:?}"));
        assert!(!v.is_empty(), "the push wrote {k} empty");
        v
    };
    let plugins = get("TEHAS_PLUGINS");
    assert!(!plugins.contains("  "));
    for entry in plugins.split(' ') {
        let (name, rest) = entry.split_once('=').unwrap_or_default();
        let (url, commit) = rest.rsplit_once('@').unwrap_or_default();
        assert!(is_plugin_word(name), "{name}");
        assert!(url.starts_with("https://"), "{url}");
        assert!(is_full_commit(commit), "{commit}");
    }
    let grants = get("TEHAS_PLUGIN_GRANTS_REVIEW");
    let mut words = grants.split(' ');
    assert!(is_full_commit(words.next().unwrap()), "grants commit");
    for w in words.filter(|w| !w.is_empty()) {
        assert!(
            !w.bytes().any(|b| b"\"`$; \\".contains(&b)),
            "{w:?} could run in the sourced file"
        );
    }
    for o in get("TEHAS_PLUGIN_ORIGINS_REVIEW")
        .split(' ')
        .filter(|s| !s.is_empty())
    {
        assert!(
            !o.contains('*') && !o.bytes().any(|b| b"\"`$; \\".contains(&b)),
            "{o:?} is not an exact origin word"
        );
    }
}
