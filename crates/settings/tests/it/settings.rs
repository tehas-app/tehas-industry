//! Industry's settings fail closed: each malformed or missing setting is a
//! problem, and every problem is listed.

use std::path::{Path, PathBuf};

use decision::Priority;
use settings::{
    Backend, FactoryMachine, FleetIndustry, Instance, Settings, Source, concurrency_in_env,
    credentials_in_models, credentials_in_settings, env_is_readable, env_value, instance_in_env,
    is_name, is_platform, is_tag, is_user, load, model_key_env, secrets_in_env, secrets_in_models,
};

const INDUSTRY: &str = r#"
[github]
app_id = 1

[backend]
kind = "incus"
user = "tehas"
platform = "git@github.com:janit/tehas.git"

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
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n# TEHAS_SECRET=commented out\n";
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
                platform: "git@github.com:janit/tehas.git".to_owned(),
            },
        }
    );
    assert_eq!(s.pools["main"].ceiling, 4);
    assert_eq!(s.pools["main"].max_wait, 86_400, "the default");
    assert_eq!(s.pools["main"].stuck_after, 1800, "the default, left unset");
    assert_eq!(settings::STUCK_AFTER_DEFAULT, 1800);
    assert_eq!(
        s.pools["slow"].decision(),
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
    repo.write("industry.toml", "[pool.main]\nmax_wait = 10\n");
    refused(&repo, "ceiling");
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
        "[backend]\nkind = \"incus\"\nuser = \"tehas\"\nplatform = \"https://bot:ghp_x@github.com/janit/tehas.git\"\n",
    );
    refused(&repo, "without a password");
    repo.write(
        "industry.toml",
        "[backend]\nkind = \"incus\"\nuser = \"tehas\"\nplatform = \"/srv/tehas\"\nimage = \"--force\"\n",
    );
    refused(&repo, "not an image name");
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
            repo: "tehas-app/tehas".to_owned()
        },
        "the default: tehas's own releases"
    );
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
fn millwright_does_not_decide_for_a_factory_without_its_repository() {
    let e =
        settings::decides_in_env(&ENV.replace("TEHAS_REPO=acme/web", "TEHAS_REPO=")).unwrap_err();
    assert!(e.iter().any(|p| p == "TEHAS_REPO is not set"), "{e:#?}");
    assert!(settings::decides_in_env(ENV).is_ok());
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

const SSH_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample millwright@teddy";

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
fn which_variables_look_like_secrets() {
    let env = "TEHAS_REPO=a/b\nGH_TOKEN=x\nexport TEHAS_MODEL_KEY_MAIN=k\n  DB_PASSWORD=p\n\
               #COMMENTED_TOKEN=x\nTEHAS_KEYBOARD=1\nNOT A VAR=1\nAPI_SECRET =s\n";
    assert_eq!(
        secrets_in_env(env),
        [
            "GH_TOKEN",
            "TEHAS_MODEL_KEY_MAIN",
            "DB_PASSWORD",
            "API_SECRET"
        ]
    );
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

#[test]
fn every_way_the_shell_sets_a_variable_is_seen() {
    for env in [
        "TEHAS_MCP_KEYS=k",
        "  TEHAS_MCP_KEYS=k",
        "export TEHAS_MCP_KEYS=k",
        "export   TEHAS_MCP_KEYS=k",
        "export\tTEHAS_MCP_KEYS=k",
        "\texport\t\tTEHAS_MCP_KEYS=k",
        "export \\\n  TEHAS_MCP_KEYS=k",
        "TEHAS_MCP_\\\nKEYS=k",
        "TEHAS_MCP_KEYS+=k",
        "A=1 TEHAS_MCP_KEYS=k",
        "A=\"1 2\" TEHAS_MCP_KEYS=k",
        "export A=1 TEHAS_MCP_KEYS=k",
        "A=1; TEHAS_MCP_KEYS=k",
        "true && TEHAS_MCP_KEYS=k",
        "(TEHAS_MCP_KEYS=k)",
        "if true; then TEHAS_MCP_KEYS=k; fi",
        "declare -x TEHAS_MCP_KEYS=k",
        "readonly TEHAS_MCP_KEYS=k",
        "typeset -x TEHAS_MCP_KEYS=k",
        "eval \"TEHAS_MCP_KEYS=k\"",
        "eval 'TEHAS_MCP_KEYS=k'",
        ": ${TEHAS_MCP_KEYS:=k}",
        "A=\"$(TEHAS_MCP_KEYS=k true)\"",
        "read TEHAS_MCP_KEYS <<< k",
        "printf -v TEHAS_MCP_KEYS k",
        // A quote that opens on one line and closes on the next: the second
        // line looks like a comment to a reader of lines.
        "A=\"x\n#\"; TEHAS_MCP_KEYS=k",
        "A='x\n#'; TEHAS_MCP_KEYS=k",
        // $'' takes a backslash, so its quote ends later than a plain one.
        "A=$'\\'' TEHAS_MCP_KEYS=k",
        // A comment does not continue on the next line.
        "# note \\\nTEHAS_MCP_KEYS=k",
        // An element of an array named like a secret.
        "TEHAS_MCP_KEYS[0]=k",
        "TEHAS_MCP_KEYS[1+1]+=k",
        "TEHAS_MCP_KEYS[1 + 1]=k",
        // A name in quotes, whole or in part.
        "export TEHAS_MCP_KEY\"S\"=k",
        "printf -v 'TEHAS_MCP_KEYS' k",
        "read \"TEHAS_MCP_KEYS\" <<< k",
        "read TEHAS'_MCP_KEYS' <<< k",
        "read \\TEHAS_MCP_KEYS <<< k",
        "read $'TEHAS_MCP_KEYS' <<< k",
        // A name stuck to its option.
        "printf -vTEHAS_MCP_KEYS k",
        "read -aTEHAS_MCP_KEYS <<< k",
        "read -raTEHAS_MCP_KEYS <<< k",
        // A name a reference points at.
        "declare -n R=TEHAS_MCP_KEYS; R=k",
        // A command in a quoted string.
        "eval 'read TEHAS_MCP_KEYS <<< k'",
        "eval 'printf -v TEHAS_MCP_KEYS k'",
        "eval $'A=1\\nTEHAS_MCP_KEYS=k'",
        // Commands that take a name without a `=`.
        "for TEHAS_MCP_KEYS in k; do :; done",
        "mapfile -t TEHAS_MCP_KEYS <<< k",
        // A `#` that opens no comment: a reader that takes it for one stops
        // reading the line.
        ": ${X:-a #}; TEHAS_MCP_KEYS=k",
        "X=a\u{a0}#;TEHAS_MCP_KEYS=k",
        "X=a\u{c}#;TEHAS_MCP_KEYS=k",
        "X=a\u{b}#;TEHAS_MCP_KEYS=k",
        "(( # )); TEHAS_MCP_KEYS=k",
        ": `echo #`; TEHAS_MCP_KEYS=k",
        // A quote nested in a command in a quote is not the end of either.
        ": \"$(echo \"a'b\")\"; TEHAS_MCP_KEYS=k",
        // After a here document, and from inside one.
        "cat <<EOF\nit's\nEOF\nTEHAS_MCP_KEYS=k",
        ": <<EOF\n${TEHAS_MCP_KEYS:=k}\nEOF",
        "eval \"$(cat <<'EOF'\nTEHAS_MCP_KEYS=k\nEOF\n)\"",
        "eval \"$(cat <<'EOF'\nread TEHAS_MCP_KEYS\nEOF\n)\"",
    ] {
        assert_eq!(secrets_in_env(env), ["TEHAS_MCP_KEYS"], "{env:?}");
    }
}

#[test]
fn a_lower_case_name_counts_where_a_command_takes_a_name() {
    for env in [
        "read api_token <<< k",
        "read -r \"api_token\" <<< k",
        "printf -v api_token k",
        "printf -vapi_token k",
        "read -akey <<< k",
        "mapfile api_token <<< k",
        "for api_token in k; do :; done",
        "declare -n r=api_token",
        "eval 'read api_token <<< k'",
    ] {
        assert_eq!(secrets_in_env(env).len(), 1, "{env:?}");
    }
    assert_eq!(secrets_in_env("read API_TOKENS <<< k"), ["API_TOKENS"]);
    for env in [
        // The name ends with its command.
        "read a; echo the key",
        "read a\necho secret",
        "read a && echo private",
        // Lower case with no such command is a word, not a name.
        "echo the key",
        "echo -n secret",
    ] {
        assert!(secrets_in_env(env).is_empty(), "{env:?}");
    }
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
        concurrency_in_env("TEHAS_TICKET_CONCURRENCY[0]=2", 1).len(),
        1
    );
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
        let env = format!("{doc}TEHAS_REPO=a/b\nTEHAS_TICKET_CONCURRENCY=2\nTEHAS_CONCURRENCY=8\n");
        assert_eq!(
            env_value(&env, "TEHAS_REPO").as_deref(),
            Some("a/b"),
            "{env:?}"
        );
        assert_eq!(concurrency_in_env(&env, 2).len(), 2, "{env:?}");
        assert!(env_is_readable(&env), "{env:?}");
    }

    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}{WORKSHOP_ENV_MORE}cat <<EOF\nit's\nEOF\nTEHAS_MCP=1\n"),
    );
    refused(&repo, "TEHAS_MCP is set");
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
    for env in [
        "A='x\nTEHAS_REPO=a/b\n",
        "A=\"x\nTEHAS_REPO=a/b\n",
        "A=$(x\nTEHAS_REPO=a/b\n",
        "A=${x\nTEHAS_REPO=a/b\n",
        "A=`x\nTEHAS_REPO=a/b\n",
        // A here document that never ends: the shell warns and takes the
        // rest of the file as text.
        "cat <<EOF\nTEHAS_REPO=a/b\n",
    ] {
        assert!(!env_is_readable(env), "{env:?}");
    }
    assert!(env_is_readable("A='x'\n# it's\nTEHAS_REPO=a/b\n"));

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
fn nesting_without_end_stops_the_reader_and_not_the_process() {
    let deep = "$(".repeat(20_000);
    assert!(!env_is_readable(&deep));
    assert!(!env_is_readable(&"\"${".repeat(20_000)));
    assert!(secrets_in_env(&deep).is_empty());
}

#[test]
fn what_only_looks_like_a_secret_is_left_alone() {
    for env in [
        "# TEHAS_MCP_KEYS=k",
        "   # TEHAS_MCP_KEYS=k",
        "A=1 # TEHAS_MCP_KEYS=k",
        "A=1; # TEHAS_MCP_KEYS=k",
        "A='# x' # TEHAS_MCP_KEYS=k",
        "TEHAS_ALLOWED_LABELERS=\"alice bob\"",
        "MW_TRAITS=\"lang=rust ui=no\"",
        "TEHAS_REPO=acme/private_key_store",
        "TEHAS_REPO=acme/secret",
        // The count of tokens a model keeps free, not a list of them.
        "PI_RESERVE_TOKENS=16384",
        "PI_RESERVE_TOKENS=\"16384\"",
        // tehas's own instance reads a file outside the repository this way.
        "if [ -r \"$HOME/.config/tehas/private.env\" ]; then\n  \
         . \"$HOME/.config/tehas/private.env\"\nfi\n",
        "if [ \"$GH_TOKEN\" = x ]; then A=1; fi",
        "PI_RESERVE_TOKENS=16384\nexport PI_RESERVE_TOKENS",
        "A=\"$GH_TOKEN\"",
    ] {
        assert!(secrets_in_env(env).is_empty(), "{env:?}");
    }
    assert_eq!(secrets_in_env("A_TOKENS=abc"), ["A_TOKENS"]);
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

#[test]
fn ticket_concurrency_in_instance_env_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}export TEHAS_TICKET_CONCURRENCY=3\n"),
    );
    refused(
        &repo,
        "TEHAS_TICKET_CONCURRENCY is set by the factory's size",
    );
}

/// tehas v0.31.0's name for the same setting is the size's too.
#[test]
fn max_cycles_in_instance_env_is_refused() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_MAX_CYCLES=3\n"),
    );
    refused(&repo, "TEHAS_MAX_CYCLES is set by the factory's size");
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

#[test]
fn which_concurrency_settings_are_refused() {
    let env = "TEHAS_CONCURRENCY=\"1\"\n# TEHAS_TICKET_CONCURRENCY=2\n";
    assert!(concurrency_in_env(env, 4).is_empty());
    assert_eq!(concurrency_in_env("TEHAS_CONCURRENCY=3\n", 2).len(), 1);
    assert!(concurrency_in_env("TEHAS_CONCURRENCY=3\n", 1).is_empty());
    assert_eq!(
        concurrency_in_env(" TEHAS_TICKET_CONCURRENCY=1\n", 1).len(),
        1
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
fn which_api_keys_are_allowed() {
    let models = r#"{"providers":{
        "a":{"apiKey":"$TEHAS_MODEL_KEY_MAIN","backupApiKey":"${TEHAS_MODEL_KEY_FLEET}"},
        "b":{"apiKey":"unused"},
        "c":{"apiKey":"$OTHER_VAR"},
        "d":{"apiKey":"abcdefghijklmnopq"},
        "e":{"apiKey":"sk-1"},
        "f":{"backupApiKey":7},
        "g":{}
    }}"#;
    assert_eq!(
        secrets_in_models(models).unwrap(),
        ["c.apiKey", "d.apiKey", "e.apiKey", "f.backupApiKey"]
    );
    assert!(secrets_in_models("{}").unwrap().is_empty());
}

#[test]
fn a_credential_in_models_json_is_found() {
    let models = r#"{"providers":{
        "a":{"baseUrl":"https://user:hunter2@models.example/v1"},
        "b":{"baseUrl":"https://user@models.example/v1"},
        "c":{"baseUrl":"https://models.example/v1?api_key=hunter2"},
        "d":{"baseUrl":"https://models.example/v1#hunter2"},
        "e":{"backupBaseUrl":"https://user:hunter2@fleet.example/v1"},
        "f":{"baseUrl":"https://models.example/v1","headers":{"Authorization":"Bearer hunter2"}},
        "g":{"baseUrl":"https://models.example/v1","headers":{"X-Api-Key":"hunter2"}},
        "h":{"baseUrl":"https://models.example/v1","models":[{"id":"m","headers":{"X":"y"}}]},
        "i":{"baseUrl":"https://models.example/v1","models":[{"id":"m","apiKey":"hunter2"}]},
        "j":{"baseUrl":"https://models.example/v1","token":"hunter2"},
        "k":{"baseUrl":"https://models.example/v1","note":"Bearer hunter2"}
    }}"#;
    assert_eq!(
        credentials_in_models(models).unwrap(),
        [
            "providers.a.baseUrl",
            "providers.b.baseUrl",
            "providers.c.baseUrl",
            "providers.d.baseUrl",
            "providers.e.backupBaseUrl",
            "providers.f.headers",
            "providers.g.headers",
            "providers.h.models[0].headers",
            "providers.i.models[0].apiKey",
            "providers.j.token",
            "providers.k.note",
        ]
    );
}

#[test]
fn a_clean_models_json_has_no_credential() {
    let models = r#"{"providers":{"fleet":{
        "api":"openai-completions",
        "baseUrl":"http://models.example:8080/v1",
        "backupBaseUrl":"https://fleet.example/v1",
        "apiKey":"$TEHAS_MODEL_KEY_MAIN",
        "backupApiKey":"unused",
        "authHeader":true,
        "headers":{},
        "models":[{"id":"m","contextWindow":262144,"maxTokens":32768,
                   "compat":{"maxTokensField":"max_tokens"}}]
    }}}"#;
    assert!(credentials_in_models(models).unwrap().is_empty());
    assert!(credentials_in_models("{}").unwrap().is_empty());
    assert!(credentials_in_models("{not json").is_err());
}

#[test]
fn a_credential_in_settings_json_is_found() {
    let settings = r#"{
        "token":"hunter2",
        "provider":{"clientSecret":"hunter2"},
        "packages":["git+https://user:hunter2@git.example/pack"],
        "extra":{"url":"https://models.example/v1?token=hunter2"},
        "login":{"credentials":{"user":"u"}},
        "apiKey":"sk-hunter2",
        "providers":{"x":{"apiKey":"sk-hunter2"}}
    }"#;
    assert_eq!(
        credentials_in_settings(settings).unwrap(),
        [
            "apiKey",
            "extra.url",
            "login.credentials",
            "packages[0]",
            "provider.clientSecret",
            "providers.x.apiKey",
            "token",
        ]
    );
}

#[test]
fn a_clean_settings_json_has_no_credential() {
    let settings = r#"{
        "retry":{"maxRetries":10,"provider":{"timeoutMs":600000}},
        "defaultProvider":"fleet",
        "defaultModel":"qwen3.8-flash-next",
        "compaction":{"reserveTokens":16384,"keepRecentTokens":20000},
        "packages":["git+ssh://git@github.com/acme/pack","https://acme.example/pack?v=1"],
        "hideThinkingBlock":true
    }"#;
    assert!(credentials_in_settings(settings).unwrap().is_empty());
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
    for good in [
        "git@github.com:janit/tehas.git",
        "https://github.com/janit/tehas.git",
        "ssh://git@github.com/janit/tehas.git",
        "/srv/git/tehas",
    ] {
        assert!(is_platform(good), "{good}");
    }
    for bad in [
        "",
        "--upload-pack=x",
        "https://bot:ghp_x@github.com/janit/tehas.git",
        "/srv/a b",
    ] {
        assert!(!is_platform(bad), "{bad}");
    }
    for good in ["tehas", "_t", "a-1"] {
        assert!(is_user(good), "{good}");
    }
    for bad in ["", "Tehas", "1a", "-a", "a b", "a;b", &"a".repeat(33)] {
        assert!(!is_user(bad), "{bad}");
    }
    for good in [
        "v0.8.0",
        "v10.20.30",
        "v1.0.0-rc.1",
        "v0.22.0-rc.10",
        "v1.0.0-beta-2",
        "v1.0.0-beta.1",
        "v1.0.0-rc.2",
    ] {
        assert!(is_tag(good), "{good}");
    }
    for bad in [
        "0.8.0",
        "v0.8",
        "v0.8.0.1",
        "v0.x.0",
        "v0.8.0-",
        "v0.8.0-a b",
        "main",
        "",
    ] {
        assert!(!is_tag(bad), "{bad}");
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
            ENV.replace("acme/web", "janit/tehas")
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
fn the_front_needs_its_section() {
    let repo = Repo::new();
    repo.factory("acme-web");
    front_refused(&repo, "no [front]");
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
    front_refused(&repo, "TEHAS_HOST_ADDR is not set");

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

    let repo = Repo::new();
    with_gateway(&repo);
    repo.write(
        "industry.toml",
        &std::fs::read_to_string(repo.path().join("industry.toml"))
            .unwrap()
            .replace("https://llm.example/v1", "https://user:pw@llm.example/v1"),
    );
    refused(&repo, "is not an http(s) URL without a user or a query");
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
fn a_pool_with_no_servers_serves_no_workshop_millwright_or_concierge() {
    for (repo, who) in [
        (workshop_repo(), "workshop"),
        (millwright_repo(), "millwright"),
        (concierge_repo(), "concierge"),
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
    assert!(settings::is_industry_env("INDUSTRY_MODEL_TOKEN_MAIN"));
    assert!(!settings::is_industry_env("INDUSTRY_"));
    assert!(!settings::is_industry_env("TEHAS_MODEL_KEY_MAIN"));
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
    assert_eq!(d.control, 1);
    assert_eq!(d.allowed, ["alice", "bob"]);
    assert_eq!(d.max_starts, 2, "tehas's default");
    assert!(
        !d.gives_files,
        "off unless the instance gives images or files"
    );
}

#[test]
fn millwright_reads_the_grant_from_the_instance() {
    let repo = millwright_repo();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{MILLWRIGHT_ENV}TEHAS_MILLWRIGHT_MAX_RETRIES=3\nTEHAS_WORK_FILES=1\n"),
    );
    let b = repo.load().unwrap().millwright.unwrap();
    assert_eq!(b.factories["acme-web"].max_starts, 3);
    assert!(b.factories["acme-web"].gives_files);
}

#[test]
fn the_old_fixer_names_are_refused() {
    let repo = millwright_repo();
    for old in [
        "TEHAS_FIXER_LOGIN=acme-millwright",
        "TEHAS_FIXER_MAX_RETRIES=3",
        "TEHAS_FIXER_MAX_PLAN_ANSWERS=1",
    ] {
        repo.write(
            "factories/acme-web/instance.env",
            &format!("{MILLWRIGHT_ENV}{old}\n"),
        );
        let name = old.split('=').next().unwrap();
        refused(
            &repo,
            &format!(
                "{name} is no longer read; rename it TEHAS_MILLWRIGHT_{}",
                name.strip_prefix("TEHAS_FIXER_").unwrap()
            ),
        );
    }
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
    let s = load(&root).unwrap();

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
            listen: "0.0.0.0:8490".parse().unwrap(),
            factories: vec!["acme-web".to_owned()],
            pass_minutes: 10,
            shift_hours: 8,
            shift_context_tokens: 56000,
            model: "qwen3.8-flash-next".to_owned(),
            pool: "main".to_owned(),
            vision_model: None,
            url: None,
            host_label: None,
            tickets: settings::Tickets::Labels,
            wizard: false,
            obeya: false,
            terminal_chat: false,
            senders: Default::default(),
        })
    );
}

#[test]
fn workshop_loads_with_no_notes() {
    assert!(workshop_repo().load().unwrap().notes.is_empty());
}

#[test]
fn chat_is_refused_with_the_way_on() {
    let repo = workshop_repo();
    rewrite_industry(&repo, "\n[workshop]\n", "\n[chat]\n");
    refused(
        &repo,
        "[chat] is [workshop]'s chat-era name and is no longer read",
    );
    refused(
        &repo,
        "upgrade to v0.13.1 first and finish its foreman migration",
    );
    refused(&repo, "\"From the chat to foreman\"");
}

#[test]
fn chat_is_refused_whatever_it_holds() {
    for table in [
        "\n[chat]\n",
        "\n[chat]\nlisten = 7\n",
        "\n[chat]\nnot_a_key = 1\n",
    ] {
        let repo = workshop_repo();
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        repo.write("industry.toml", &format!("{text}{table}"));
        refused(&repo, "upgrade to v0.13.1 first");
    }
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
fn chat_beside_workshop_is_refused_as_chat() {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}{}", WORKSHOP.replace("[workshop]", "[chat]")),
    );
    refused(&repo, "upgrade to v0.13.1 first");
}

#[test]
fn workshop_url_is_kept_when_it_is_an_origin_on_the_industry_name() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nurl = \"http://industry.tehas\"\nhost_label = \"-host\"\n",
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

#[test]
fn workshop_terminal_chat_is_off_unless_turned_on() {
    let chat = workshop_repo().load().unwrap().workshop.unwrap();
    assert!(!chat.terminal_chat);
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nterminal_chat = true\n",
    );
    assert!(repo.load().unwrap().workshop.unwrap().terminal_chat);
}

/// `workshop_repo` with `[workshop] url` and `host_label` set.
fn host_label_repo(url: &str, label: &str) -> Repo {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        &format!("pass_minutes = 10\nurl = \"{url}\"\nhost_label = \"{label}\"\n"),
    );
    repo
}

#[test]
fn workshop_host_label_is_needed_with_url_and_factories() {
    // A factory's own site holds no session (#816), so without a host site
    // its ticket pages would have no home: the settings stop the command.
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nurl = \"http://industry.tehas\"\n",
    );
    refused(&repo, "[workshop] host_label is needed");
    refused(&repo, "sudo industry workshop create");
    // Without a url there is no sign-in: no label is needed.
    let chat = workshop_repo().load().unwrap().workshop.unwrap();
    assert_eq!(chat.host_label, None);
    for url in [
        "http://industry.tehas",
        "http://industry.tehas:8490",
        "https://industry.example.org",
    ] {
        let chat = host_label_repo(url, "-host")
            .load()
            .unwrap()
            .workshop
            .unwrap();
        assert_eq!(chat.host_label.as_deref(), Some("-host"), "{url}");
    }
}

#[test]
fn workshop_host_label_refuses_what_is_no_label_end() {
    for bad in ["host", "-", "--", "-Host", "-host-", "-ho.st", "-ho_st", ""] {
        let repo = host_label_repo("http://industry.tehas", bad);
        refused(&repo, "is not a label's end");
    }
}

#[test]
fn workshop_host_label_needs_the_url() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nhost_label = \"-host\"\n",
    );
    refused(&repo, "needs workshop url");
}

#[test]
fn workshop_host_label_refuses_http_under_a_suffix_of_more_than_one_label() {
    // A preview there could set a cookie for the whole suffix, which the
    // host site would be sent: checked in a browser while writing the spec.
    for url in [
        "http://industry.example.org",
        "http://industry.tehas.lan:8490",
    ] {
        let repo = host_label_repo(url, "-host");
        refused(&repo, "use https, or a suffix of one label");
    }
}

#[test]
fn workshop_host_label_refuses_a_host_site_that_is_a_factory_s_name() {
    let repo = host_label_repo("http://industry.tehas", "-host");
    repo.factory("acme-web-host");
    refused(
        &repo,
        "\"acme-web-host\", the host site of \"acme-web\", is a factory's name",
    );
    let repo = host_label_repo("http://industry.tehas", &format!("-{}", "x".repeat(60)));
    refused(&repo, "is not a DNS label of at most 63");
}

#[test]
fn host_sites_are_apart_on_https_or_under_one_label() {
    for (url, apart) in [
        ("https://industry.example.org", true),
        ("https://industry.tehas", true),
        ("http://industry.tehas", true),
        ("http://industry.tehas:8490", true),
        ("http://industry.example.org", false),
        ("http://industry", false),
        ("http://chat.tehas", false),
    ] {
        assert_eq!(settings::host_sites_apart(url), apart, "{url}");
    }
    assert_eq!(
        settings::host_origin("http://industry.tehas:8490", "acme-web", "-host").as_deref(),
        Some("http://acme-web-host.tehas:8490")
    );
    assert_eq!(
        settings::host_origin("http://chat.tehas", "acme-web", "-host"),
        None
    );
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
    assert_eq!(chat.shift_hours, settings::SHIFT_HOURS_MAX);
    assert_eq!(
        chat.shift_context_tokens,
        settings::SHIFT_CONTEXT_TOKENS_MIN
    );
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

#[test]
fn workshop_shift_limit_must_sit_below_the_window() {
    let repo = workshop_repo();
    repo.write(
        "models.json",
        &WORKSHOP_MODELS.replace("262144", &(56000 + settings::PI_RESERVE_TOKENS).to_string()),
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
    for small in [32768, 36400, settings::PI_COMPACT_WINDOW_MIN - 1] {
        repo.write("models.json", &at(small));
        refused(&repo, "pi could not make room");
    }
    repo.write("models.json", &at(settings::PI_COMPACT_WINDOW_MIN));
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

#[test]
fn a_vision_model_must_see_images() {
    let repo = workshop_repo();
    repo.write("models.json", VISION_MODELS);
    rewrite_industry(
        &repo,
        "pool = \"main\"",
        "pool = \"main\"\nvision_model = \"seer\"",
    );
    let w = repo.load().unwrap().workshop.unwrap();
    assert_eq!(w.vision_model.as_deref(), Some("seer"));

    rewrite_industry(&repo, "vision_model = \"seer\"", "vision_model = \"blind\"");
    let problems = repo.load().unwrap_err();
    assert_eq!(
        problems,
        vec!["industry.toml: workshop vision_model \"blind\" has no \"image\" in its input in models.json".to_owned()]
    );

    rewrite_industry(&repo, "vision_model = \"blind\"", "vision_model = \"gone\"");
    let problems = repo.load().unwrap_err();
    assert_eq!(
        problems,
        vec![
            "industry.toml: workshop vision_model \"gone\" is not a model in models.json"
                .to_owned()
        ]
    );
}

#[test]
fn a_vision_model_is_optional() {
    assert_eq!(
        workshop_repo()
            .load()
            .unwrap()
            .workshop
            .unwrap()
            .vision_model,
        None
    );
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
    for name in ["workshop", "foreman"] {
        let repo = workshop_repo();
        repo.factory(name);
        refused(
            &repo,
            &format!("factories/{name}: {name} is the workshop's container"),
        );
    }
}

#[test]
fn a_factory_may_be_named_foreman_without_the_workshop() {
    let repo = Repo::new();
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
    assert_eq!(settings::WORKSHOP_APP_KEY, "INDUSTRY_WORKSHOP_APP_KEY");
    assert_eq!(settings::OLD_APP_KEY, "INDUSTRY_FOREMAN_APP_KEY");
    assert_eq!(settings::OLD_CLIENT_ID, "INDUSTRY_FOREMAN_CLIENT_ID");
    assert_eq!(
        settings::OLD_CLIENT_SECRET,
        "INDUSTRY_FOREMAN_CLIENT_SECRET"
    );
}

#[test]
fn each_workshop_secret_has_its_foreman_name() {
    for (new, old) in [
        (settings::WORKSHOP_APP_KEY, settings::OLD_APP_KEY),
        (settings::WORKSHOP_CLIENT_ID, settings::OLD_CLIENT_ID),
        (
            settings::WORKSHOP_CLIENT_SECRET,
            settings::OLD_CLIENT_SECRET,
        ),
        ("INDUSTRY_WORKSHOP_GATE_KEY", "INDUSTRY_FOREMAN_GATE_KEY"),
        ("INDUSTRY_WORKSHOP_LISTEN", "INDUSTRY_FOREMAN_LISTEN"),
    ] {
        assert_eq!(settings::old_secret_name(new).as_deref(), Some(old));
    }
    assert_eq!(
        settings::old_secret_name(&settings::sender_key_env("work-session")),
        Some(settings::old_sender_key_env("work-session"))
    );
    assert_eq!(
        settings::old_sender_key_env("work-session"),
        "INDUSTRY_FOREMAN_SENDER_WORK_SESSION"
    );
}

#[test]
fn only_workshop_secrets_have_an_old_name() {
    for name in [
        "INDUSTRY_WORKSHOP_",
        "INDUSTRY_MILLWRIGHT_TOKEN",
        "INDUSTRY_CHAT_APP_KEY",
        "INDUSTRY_FOREMAN_APP_KEY",
        "WORKSHOP_APP_KEY",
    ] {
        assert_eq!(settings::old_secret_name(name), None, "{name}");
    }
}

fn some(s: &str) -> Option<String> {
    Some(s.to_owned())
}

#[test]
fn a_workshop_secret_under_its_new_name_is_read_with_no_note() {
    assert_eq!(
        settings::renamed_secret(settings::WORKSHOP_APP_KEY, some("k"), None),
        Ok(settings::Renamed {
            value: some("k"),
            note: None
        })
    );
}

#[test]
fn a_workshop_secret_under_its_old_name_is_read_with_a_note() {
    let r = settings::renamed_secret("INDUSTRY_WORKSHOP_GATE_KEY", None, some("k")).unwrap();
    assert_eq!(r.value, some("k"));
    let note = r.note.unwrap();
    assert!(
        note.contains("INDUSTRY_FOREMAN_GATE_KEY is INDUSTRY_WORKSHOP_GATE_KEY's old name")
            && note.contains("docs/plans/2026-11-07-workshop-rename.md"),
        "{note}"
    );
}

#[test]
fn a_workshop_secret_under_both_names_alike_is_read_with_a_note() {
    let r = settings::renamed_secret(settings::WORKSHOP_CLIENT_ID, some("k"), some("k")).unwrap();
    assert_eq!(r.value, some("k"));
    assert!(r.note.unwrap().contains("take it out"));
}

#[test]
fn a_workshop_secret_under_both_names_differing_is_refused() {
    let e = settings::renamed_secret(
        &settings::sender_key_env("work-session"),
        some("secret-a"),
        some("secret-b"),
    )
    .unwrap_err();
    assert!(
        e.contains("INDUSTRY_WORKSHOP_SENDER_WORK_SESSION and INDUSTRY_FOREMAN_SENDER_WORK_SESSION are both set and differ"),
        "{e}"
    );
    assert!(!e.contains("secret-"), "names only, never values: {e}");
}

#[test]
fn a_workshop_secret_under_neither_name_is_none() {
    assert_eq!(
        settings::renamed_secret(settings::WORKSHOP_APP_KEY, None, None),
        Ok(settings::Renamed {
            value: None,
            note: None
        })
    );
}

#[test]
fn a_chat_era_secret_is_refused_with_the_way_on() {
    let e = settings::chat_era_secret("INDUSTRY_CHAT_APP_KEY").unwrap();
    assert!(
        e.contains("INDUSTRY_CHAT_APP_KEY is a chat-era name")
            && e.contains("upgrade to v0.13.1 first and finish its foreman migration"),
        "{e}"
    );
    assert_eq!(settings::chat_era_secret("INDUSTRY_FOREMAN_APP_KEY"), None);
    assert_eq!(settings::chat_era_secret(settings::WORKSHOP_APP_KEY), None);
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

#[test]
fn the_wizard_shares_millwrights_pool() {
    // The wizard calls the gateway with millwright's key, as workshop does.
    let repo = workshop_and_millwright_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{text}{}",
            WIZARD.replace("pool = \"main\"", "pool = \"slow\"")
        ),
    );
    let problems = repo.load().unwrap_err();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("wizard pool \"slow\" is not millwright's pool \"main\"")),
        "{problems:#?}"
    );
    repo.write("industry.toml", &format!("{text}{WIZARD}"));
    assert!(repo.load().unwrap().wizard.is_some());
}

// --- The concierge ----------------------------------------------------------

const CONCIERGE: &str = r#"
[concierge]
listen = "0.0.0.0:8491"
url = "https://concierge.example.org"
address_header = "cf-connecting-ip"
model = "qwen3.8-flash-next"
pool = "main"

[concierge.factory.acme-web]
repo = "acme/web"
dashboard = "https://acme-web.example.org"
mcp_url = "https://acme-web.example.org/mcp"

[concierge.factory.acme-site]
repo = "acme/site"
dashboard = "https://acme.example.org"
mcp_url = "https://acme.example.org/mcp"
"#;
const CONCIERGE_ENV_MORE: &str = "TEHAS_DOMAIN=acme-web.example.org\n";

/// A repository with a gateway and `[concierge]` for acme-web, which is in
/// factories/, and acme-site, which is not.
fn concierge_repo() -> Repo {
    let repo = Repo::new();
    with_gateway(&repo);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{CONCIERGE}"));
    repo.write("models.json", WORKSHOP_MODELS);
    repo.factory("acme-web");
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}{CONCIERGE_ENV_MORE}"),
    );
    repo
}

fn concierge_env(repo: &Repo, more: &str) {
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}{CONCIERGE_ENV_MORE}{more}"),
    );
}

#[test]
fn the_examples_commented_concierge_loads() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let read = |f: &str| std::fs::read_to_string(example.join(f)).unwrap();
    let text = example_with_section(&example_with_servers(&read("industry.toml")), "[concierge]");
    let repo = Repo::new();
    repo.write("industry.toml", &text);
    repo.write("models.json", &read("models.json"));
    repo.write(
        "factories/acme-web/factory.toml",
        &read("factories/acme-web/factory.toml"),
    );
    repo.write(
        "factories/acme-web/instance.env",
        &format!(
            "{}TEHAS_DOMAIN=acme-web.example.org\n",
            read("factories/acme-web/instance.env")
        ),
    );
    let c = repo.load().unwrap().concierge.unwrap();
    assert_eq!(c.limits, settings::Limits::default());
    assert!(c.factories["acme-web"].managed && !c.factories["acme-site"].managed);
}

#[test]
fn concierge_is_optional() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.factory("acme-web");
    assert_eq!(repo.load().unwrap().concierge, None);
}

#[test]
fn concierge_loads_with_defaults() {
    let c = concierge_repo().load().unwrap().concierge.unwrap();
    assert_eq!(c.listen, "0.0.0.0:8491".parse().unwrap());
    assert_eq!(c.url, "https://concierge.example.org");
    assert_eq!(c.address_header, "cf-connecting-ip");
    assert_eq!(c.label, settings::CONCIERGE_LABEL_DEFAULT);
    assert_eq!(c.model, "qwen3.8-flash-next");
    assert_eq!(c.pool, "main");
    assert_eq!(c.limits, settings::Limits::default());
    assert_eq!(
        c.limits,
        settings::Limits {
            tokens_per_day: 500_000,
            conversations_per_day: 100,
            filed_per_day: 5,
            messages_per_conversation: 12,
        }
    );
    assert_eq!(
        c.factories.keys().collect::<Vec<_>>(),
        ["acme-site", "acme-web"]
    );
}

#[test]
fn concierge_takes_what_it_is_given() {
    let repo = concierge_repo();
    rewrite_industry(
        &repo,
        "address_header = \"cf-connecting-ip\"\n",
        "address_header = \"X-Real-IP\"\nlabel = \"Ask us\"\n",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[concierge.limits]\ntokens_per_day = 1000\n"),
    );
    let c = repo.load().unwrap().concierge.unwrap();
    assert_eq!(c.address_header, "X-Real-IP");
    assert_eq!(c.label, "Ask us");
    assert_eq!(
        c.limits,
        settings::Limits {
            tokens_per_day: 1000,
            ..settings::Limits::default()
        }
    );
}

#[test]
fn concierge_managed_defaults_its_mcp_url() {
    // The default is plain http on the factory's dashboard name, which is a
    // local name only under the landing site's suffix.
    let repo = concierge_repo();
    rewrite_industry(
        &repo,
        "mcp_url = \"https://acme-web.example.org/mcp\"\n",
        "",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}{WORKSHOP}url = \"http://industry.tehas\"\nhost_label = \"-host\"\n"),
    );
    concierge_env_domain(&repo, "acme-web.tehas");
    repo.write(
        "factories/acme-web/millwright.env",
        "MW_REPO=acme/web\nMW_ADAPTER=tehas\n",
    );
    repo.write("factories/acme-web/millwright.md", "Notes.\n");
    let c = repo.load().unwrap().concierge.unwrap();
    assert_eq!(
        c.factories["acme-web"],
        settings::ConciergeFactory {
            repo: "acme/web".to_owned(),
            dashboard: "https://acme-web.example.org".to_owned(),
            mcp_url: "http://acme-web.tehas/mcp".to_owned(),
            managed: true,
        }
    );
}

#[test]
fn concierge_refuses_a_default_mcp_url_on_a_public_name() {
    // TEHAS_DOMAIN under a public domain would send the concierge's MCP key
    // over the internet in plain http (#1082).
    let repo = concierge_repo();
    rewrite_industry(
        &repo,
        "mcp_url = \"https://acme-web.example.org/mcp\"\n",
        "",
    );
    let e = repo.load().unwrap_err().join("\n");
    assert!(
        e.contains("concierge factory acme-web: mcp_url")
            && e.contains("http://acme-web.example.org/mcp")
            && e.contains("use https"),
        "{e}"
    );
}

/// acme-web's `instance.env` with `TEHAS_DOMAIN` set to `domain`.
fn concierge_env_domain(repo: &Repo, domain: &str) {
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_DOMAIN={domain}\n"),
    );
}

#[test]
fn concierge_managed_keeps_an_mcp_url_it_is_given() {
    let repo = concierge_repo();
    rewrite_industry(
        &repo,
        "mcp_url = \"https://acme-web.example.org/mcp\"\n",
        "mcp_url = \"https://web.example.org/mcp\"\n",
    );
    let c = repo.load().unwrap().concierge.unwrap();
    assert_eq!(
        c.factories["acme-web"].mcp_url,
        "https://web.example.org/mcp"
    );
    assert!(c.factories["acme-web"].managed);
}

#[test]
fn concierge_managed_needs_a_domain_for_its_mcp_url() {
    for (env, says) in [
        ("", "TEHAS_DOMAIN is not set"),
        // The domain's shape is the factory's to check; the address made
        // of it is industry's.
        (
            "TEHAS_DOMAIN=me@acme.example.org\n",
            "does not make an address",
        ),
        (
            "TEHAS_DOMAIN=acme.example.org/x\n",
            "does not make an address",
        ),
    ] {
        let repo = concierge_repo();
        rewrite_industry(
            &repo,
            "mcp_url = \"https://acme-web.example.org/mcp\"\n",
            "",
        );
        repo.write("factories/acme-web/instance.env", &format!("{ENV}{env}"));
        let problems = repo.load().unwrap_err();
        assert_eq!(problems.len(), 1, "{env:?}: {problems:#?}");
        assert!(problems[0].contains("acme-web"), "{problems:#?}");
        assert!(problems[0].contains(says), "{env:?}: {problems:#?}");
    }
}

#[test]
fn concierge_not_managed_needs_mcp_url() {
    let c = concierge_repo().load().unwrap().concierge.unwrap();
    assert_eq!(
        c.factories["acme-site"],
        settings::ConciergeFactory {
            repo: "acme/site".to_owned(),
            dashboard: "https://acme.example.org".to_owned(),
            mcp_url: "https://acme.example.org/mcp".to_owned(),
            managed: false,
        }
    );

    let repo = concierge_repo();
    rewrite_industry(&repo, "mcp_url = \"https://acme.example.org/mcp\"\n", "");
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(
        problems[0].contains("acme-site") && problems[0].contains("mcp_url"),
        "{problems:#?}"
    );
}

/// `from` becomes `to` in the settings, and that one change is one problem.
fn concierge_refuses_one(from: &str, to: &str, says: &str) {
    let repo = concierge_repo();
    rewrite_industry(&repo, from, to);
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{from:?} to {to:?}: {problems:#?}");
    assert!(problems[0].contains(says), "{to:?}: {problems:#?}");
}

#[test]
fn concierge_refuses() {
    for (from, to, says) in [
        (
            "listen = \"0.0.0.0:8491\"",
            "listen = \"0.0.0.0\"",
            "concierge listen",
        ),
        (
            "listen = \"0.0.0.0:8491\"",
            "listen = \"0.0.0.0:0\"",
            "concierge listen",
        ),
        (
            "url = \"https://concierge.example.org\"",
            "url = \"https://concierge.example.org/chat\"",
            "concierge url",
        ),
        (
            "url = \"https://concierge.example.org\"",
            "url = \"https://concierge.example.org/\"",
            "concierge url",
        ),
        (
            "dashboard = \"https://acme.example.org\"",
            "dashboard = \"https://me@acme.example.org\"",
            "dashboard",
        ),
        (
            "dashboard = \"https://acme.example.org\"",
            "dashboard = \"https://*.example.org\"",
            "dashboard",
        ),
        (
            "address_header = \"cf-connecting-ip\"",
            "address_header = \"cf connecting ip\"",
            "address_header",
        ),
        (
            "address_header = \"cf-connecting-ip\"",
            "address_header = \"\"",
            "address_header",
        ),
        (
            "address_header = \"cf-connecting-ip\"",
            "address_header = \"cf-connecting-ip: 1\"",
            "address_header",
        ),
        (
            "pool = \"main\"",
            "pool = \"nope\"",
            "concierge pool \"nope\"",
        ),
        (
            "model = \"qwen3.8-flash-next\"",
            "model = \"other\"",
            "concierge model \"other\"",
        ),
        ("repo = \"acme/web\"", "repo = \"acme/other\"", "TEHAS_REPO"),
        ("repo = \"acme/site\"", "repo = \"acme\"", "not owner/name"),
        (
            "mcp_url = \"https://acme.example.org/mcp\"",
            "mcp_url = \"https://me:pw@acme.example.org/mcp\"",
            "mcp_url",
        ),
        (
            "mcp_url = \"https://acme.example.org/mcp\"",
            "mcp_url = \"https://acme.example.org/mcp?key=x\"",
            "mcp_url",
        ),
        (
            "[concierge.factory.acme-site]",
            "[concierge.factory.Acme_Site]",
            "not a name",
        ),
        (
            "[concierge.factory.acme-site]",
            "[concierge.factory.concierge]",
            "the service's own name",
        ),
    ] {
        concierge_refuses_one(from, to, says);
    }
}

#[test]
fn concierge_refuses_a_limit_of_zero() {
    for limit in [
        "tokens_per_day",
        "conversations_per_day",
        "filed_per_day",
        "messages_per_conversation",
    ] {
        let repo = concierge_repo();
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        repo.write(
            "industry.toml",
            &format!("{text}\n[concierge.limits]\n{limit} = 0\n"),
        );
        let problems = repo.load().unwrap_err();
        assert_eq!(problems.len(), 1, "{limit}: {problems:#?}");
        assert!(problems[0].contains(limit), "{problems:#?}");
    }
}

#[test]
fn concierge_refuses_a_label_a_panel_would_not_take() {
    // `tehas panel set` takes one line of 1 to 24 characters, and the label
    // goes on its command line.
    for bad in [
        "",
        "  ",
        " Ask",
        "--evil",
        "a\\nb",
        "1234567890123456789012345",
    ] {
        let repo = concierge_repo();
        rewrite_industry(
            &repo,
            "address_header = \"cf-connecting-ip\"\n",
            &format!("address_header = \"cf-connecting-ip\"\nlabel = \"{bad}\"\n"),
        );
        let problems = repo.load().unwrap_err();
        assert_eq!(problems.len(), 1, "{bad:?}: {problems:#?}");
        assert!(problems[0].contains("concierge label"), "{problems:#?}");
    }
}

#[test]
fn concierge_needs_the_gateway() {
    let repo = concierge_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let start = text.find("[gateway]").unwrap();
    let end = text.find("[concierge]").unwrap();
    let mut text = text;
    text.replace_range(start..end, "");
    repo.write(
        "industry.toml",
        &text
            .replace("servers = [\n  { url = \"https://llm.example/v1\", token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\" },\n  { url = \"http://fleet.example/v1\" },\n]\n", "")
            .replace("servers = [{ url = \"http://slow.example/v1\" }]\n", ""),
    );
    refused(&repo, "[concierge] needs a [gateway]");
}

#[test]
fn concierge_needs_a_factory() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.write("models.json", WORKSHOP_MODELS);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let head = CONCIERGE.split("[concierge.factory.").next().unwrap();
    repo.write("industry.toml", &format!("{text}{head}"));
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(problems[0].contains("no factory"), "{problems:#?}");
}

#[test]
fn concierge_refuses_an_unknown_field() {
    for (from, to) in [
        ("pool = \"main\"\n", "pool = \"main\"\nsecret = \"x\"\n"),
        (
            "repo = \"acme/site\"\n",
            "repo = \"acme/site\"\nmanaged = true\n",
        ),
    ] {
        let repo = concierge_repo();
        rewrite_industry(&repo, from, to);
        refused(&repo, "unknown field");
    }
    let repo = concierge_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[concierge.limits]\ntokens_per_week = 1\n"),
    );
    refused(&repo, "unknown field");
}

#[test]
fn concierge_lists_every_problem() {
    let repo = concierge_repo();
    rewrite_industry(&repo, "https://concierge.example.org", "ftp://x");
    rewrite_industry(&repo, "cf-connecting-ip", "a b");
    rewrite_industry(&repo, "pool = \"main\"\n\n", "pool = \"nope\"\n\n");
    rewrite_industry(&repo, "qwen3.8-flash-next", "other");
    rewrite_industry(&repo, "repo = \"acme/web\"", "repo = \"acme/other\"");
    rewrite_industry(&repo, "https://acme.example.org\"", "acme\"");
    let problems = repo.load().unwrap_err();
    for says in [
        "concierge url",
        "concierge address_header",
        "concierge pool",
        "concierge model",
        "TEHAS_REPO",
        "acme-site: dashboard",
    ] {
        assert!(
            problems.iter().any(|p| p.contains(says)),
            "{says:?} not in {problems:#?}"
        );
    }
}

#[test]
fn concierge_is_on_another_host_than_each_dashboard() {
    // The panel's frame is given allow-same-origin, so tehas refuses a URL on
    // the factory's own domain and the page drops one on its own origin.
    concierge_refuses_one(
        "dashboard = \"https://acme.example.org\"",
        "dashboard = \"https://concierge.example.org:8443\"",
        "the concierge's own host",
    );
    let repo = concierge_repo();
    repo.write(
        "factories/acme-web/instance.env",
        &format!("{ENV}TEHAS_DOMAIN=concierge.example.org\n"),
    );
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(problems[0].contains("TEHAS_DOMAIN"), "{problems:#?}");
}

#[test]
fn concierge_outsider_check_gone() {
    // The concierge acts as the industry's app, so no login of its own is
    // compared with a factory's accounts.
    for line in [
        "TEHAS_BOT_LOGIN=acme-concierge[bot]\n",
        "TEHAS_MILLWRIGHT_LOGIN=acme-concierge\n",
    ] {
        let repo = concierge_repo();
        concierge_env(&repo, line);
        repo.load().unwrap();
    }
}

#[test]
fn no_factory_called_concierge() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("concierge");
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(
        problems[0].starts_with("factories/concierge:"),
        "{problems:#?}"
    );

    let repo = concierge_repo();
    repo.factory("concierge");
    refused(&repo, "factories/concierge:");
    assert_eq!(settings::CONCIERGE, "concierge");
}

#[test]
fn dashboard_keys_setting_refused_in_instance_env() {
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
        let repo = concierge_repo();
        concierge_env(&repo, line);
        // Refused for the factory itself, and said once: the concierge does
        // not add that the factory is not in factories/.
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
fn concierge_key_names() {
    assert_eq!(
        settings::concierge_mcp_key_env("acme-web"),
        "INDUSTRY_CONCIERGE_MCP_KEY_ACME_WEB"
    );
    assert_eq!(settings::CONCIERGE_APP_KEY, "INDUSTRY_CONCIERGE_APP_KEY");
    assert!(settings::is_industry_env(&settings::concierge_mcp_key_env(
        "acme-web"
    )));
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

#[test]
fn concierge_round_trips_as_json() {
    // `concierge create` writes this struct as the service's config.json.
    let repo = concierge_repo();
    let c = repo.load().unwrap().concierge.unwrap();
    let text = serde_json::to_string(&c).unwrap();
    assert_eq!(
        serde_json::from_str::<settings::Concierge>(&text).unwrap(),
        c
    );

    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["extra"] = serde_json::Value::Bool(true);
    assert!(serde_json::from_value::<settings::Concierge>(v).is_err());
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
        Some(settings::Archive {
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
    refused(&repo, "repo is not owner/name on GitHub");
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
            "name = \"Jani\"\nproject = \"acme-web\"\npool = \"main\"\n",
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
/// the key that opens industry's MCP server (#1169, #1171).
#[test]
fn no_factory_may_take_a_name_whose_key_is_industrys_own() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("mcp-caller");
    refused(
        &repo,
        "factories/mcp-caller: its gateway key would be INDUSTRY_GATEWAY_KEY_MCP_CALLER",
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
        "millwright",
        "engineer",
        "mcp-caller",
    ] {
        assert!(
            settings::reserved_factory_name(name).is_some(),
            "{name} is reserved"
        );
    }
    for name in ["acme-web", "dev-alice", "mcp", "caller", "millwright-2"] {
        assert_eq!(settings::reserved_factory_name(name), None, "{name}");
    }
}

/// Two owners of one variable are refused, whatever the names: the folding
/// of case and `-` into `_` is where two names become one secret (#1171).
#[test]
fn two_names_that_make_one_secret_are_refused() {
    let owners = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(v, w)| ((*v).to_owned(), (*w).to_owned()))
            .collect()
    };
    let clash = settings::secret_clashes(&owners(&[
        (&settings::gateway_key_env("dev-alice"), "factory dev-alice"),
        (&settings::developer_key_env("alice"), "developer alice"),
    ]));
    assert_eq!(clash.len(), 1, "{clash:?}");
    assert!(
        clash[0].contains("INDUSTRY_GATEWAY_KEY_DEV_ALICE")
            && clash[0].contains("factory dev-alice")
            && clash[0].contains("developer alice"),
        "{clash:?}"
    );
    let folded = settings::secret_clashes(&owners(&[
        (
            &settings::concierge_mcp_key_env("mcp-key-tehas"),
            "factory mcp-key-tehas",
        ),
        (
            &settings::concierge_mcp_key_env("mcp_key_tehas"),
            "factory mcp_key_tehas",
        ),
    ]));
    assert_eq!(folded.len(), 1, "{folded:?}");
    let caller = settings::secret_clashes(&owners(&[
        (
            &settings::mcp_caller_key_env(),
            "the industry MCP server's caller",
        ),
        (
            &settings::gateway_key_env("mcp-caller"),
            "factory mcp-caller",
        ),
    ]));
    assert_eq!(caller.len(), 1, "{caller:?}");
    assert!(
        settings::secret_clashes(&owners(&[
            ("INDUSTRY_MCP_KEY_ACME_WEB", "factory acme-web"),
            ("INDUSTRY_GATEWAY_KEY_ACME_WEB", "factory acme-web"),
            ("INDUSTRY_GATEWAY_KEY_ACME_WEB", "factory acme-web"),
            ("INDUSTRY_GATEWAY_KEY_DEV_BOB", "developer bob"),
        ]))
        .is_empty(),
        "one owner may hold a variable more than once"
    );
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

#[test]
fn no_factory_may_be_called_obeya() {
    let repo = Repo::new();
    repo.factory("obeya");
    refused(&repo, "obeya.<domain> is industry's own name");
}

#[test]
fn no_factory_may_be_called_wizard() {
    let repo = Repo::new();
    repo.factory("wizard");
    refused(&repo, "wizard.<domain> is industry's own name");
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
        settings::endpoints(&repo.load().unwrap()).is_empty(),
        "no person"
    );
    with_developer(
        &repo,
        "name = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\n",
    );
    assert!(
        settings::endpoints(&repo.load().unwrap()).is_empty(),
        "no [workshop] url"
    );
    rewrite_industry(
        &repo,
        "model = \"qwen3.8-flash-next\"\n",
        "model = \"qwen3.8-flash-next\"\nurl = \"http://industry.tehas\"\nhost_label = \"-host\"\n",
    );
    let e = settings::endpoints(&repo.load().unwrap());
    assert_eq!(e.len(), 2, "each pool with a server: {e:?}");
    assert_eq!(
        e[0],
        settings::Endpoint {
            pool: "main".to_owned(),
            url: "http://gateway.tehas/main/v1".to_owned(),
            models: vec!["qwen3.8-flash-next".to_owned()],
        }
    );
}

// --- The apps industry deploys: `[[app]]` ------------------------------------

fn with_app(repo: &Repo, entry: &str) {
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}\n[[app]]\n{entry}"));
}

/// The settings load, the app is left out, and `says` is a note of it.
fn app_dropped(repo: &Repo, app: &str, says: &str) -> settings::Settings {
    let s = match repo.load() {
        Ok(s) => s,
        Err(problems) => panic!("refused; expected a note {says:?}: {problems:#?}"),
    };
    assert!(!s.apps.contains_key(app), "{app:?} loaded: {:#?}", s.apps);
    let at = format!("industry.toml: app {app:?}: ");
    assert!(
        s.notes
            .iter()
            .any(|n| n.starts_with(&at) && n.contains(says)),
        "{says:?} not in {:#?}",
        s.notes
    );
    s
}

const APP: &str =
    "name = \"billing\"\nrepo = \"acme/billing\"\nfactory = \"acme-web\"\nschema_floor = 3\n";

#[test]
fn an_app_loads_beside_the_other_sections() {
    let repo = front_repo();
    with_developer(
        &repo,
        "name = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\n",
    );
    with_app(&repo, APP);
    let s = repo.load().unwrap();
    assert_eq!(
        s.apps["billing"],
        settings::App {
            name: "billing".to_owned(),
            repo: "acme/billing".to_owned(),
            factory: "acme-web".to_owned(),
            schema_floor: 3,
        }
    );
    assert_eq!(s.pools["main"].ceiling, 4);
    assert_eq!(s.developers["alice"].project, "acme-web");
    assert!(settings::front(repo.path()).is_ok(), "[front] still reads");
}

#[test]
fn apps_are_optional() {
    let repo = Repo::new();
    repo.factory("acme-web");
    assert!(repo.load().unwrap().apps.is_empty());
}

#[test]
fn an_app_is_checked() {
    let entry = |name: &str, repo: &str, factory: &str, floor: &str| {
        format!("name = {name:?}\nrepo = {repo:?}\nfactory = {factory:?}\n{floor}")
    };
    let floor = "schema_floor = 3\n";
    for (entry, name, says) in [
        (
            entry("Billing", "acme/billing", "acme-web", floor),
            "Billing",
            "not a name",
        ),
        (
            entry("billing", "acme", "acme-web", floor),
            "billing",
            "repo \"acme\" is not owner/name",
        ),
        (
            entry("billing", "acme/..", "acme-web", floor),
            "billing",
            "is not owner/name",
        ),
        (
            entry("billing", "acme/billing", "acme-nope", floor),
            "billing",
            "factory \"acme-nope\" is not a factory of factories/",
        ),
        (
            entry("billing", "acme/billing", "acme-web", ""),
            "billing",
            "no schema_floor",
        ),
        (
            entry(
                "billing",
                "acme/billing",
                "acme-web",
                "schema_floor = \"3\"\n",
            ),
            "billing",
            "is not a whole number",
        ),
        (
            entry("billing", "acme/billing", "acme-web", "schema_floor = -1\n"),
            "billing",
            "is not a whole number",
        ),
        (
            entry(
                "billing",
                "acme/billing",
                "acme-web",
                "schema_floor = 2.5\n",
            ),
            "billing",
            "is not a whole number",
        ),
        (
            entry("acme-web", "acme/billing", "acme-web", floor),
            "acme-web",
            "factory \"acme-web\"'s name",
        ),
        (
            entry("millwright", "acme/billing", "acme-web", floor),
            "millwright",
            "\"millwright\" is one of industry's own names",
        ),
        (
            entry("industry", "acme/billing", "acme-web", floor),
            "industry",
            "\"industry\" is one of industry's own names",
        ),
        (
            entry("chat", "acme/billing", "acme-web", floor),
            "chat",
            "\"chat\" is one of industry's own names",
        ),
        (format!("{APP}token = \"x\"\n"), "billing", "unknown field"),
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        with_app(&repo, &entry);
        app_dropped(&repo, name, says);
    }
}

#[test]
fn a_key_twice_in_an_app_is_not_toml() {
    let repo = Repo::new();
    repo.factory("acme-web");
    with_app(&repo, &format!("{APP}schema_floor = 4\n"));
    refused(&repo, "duplicate key");
}

#[test]
fn each_defect_of_an_app_is_its_own_note() {
    let repo = Repo::new();
    repo.factory("acme-web");
    with_app(
        &repo,
        "name = \"Billing\"\nrepo = \"acme\"\nfactory = \"acme-nope\"\nschema_floor = \"x\"\n",
    );
    for says in [
        "not a name",
        "repo \"acme\" is not owner/name",
        "factory \"acme-nope\" is not a factory",
        "schema_floor \"x\" is not a whole number",
    ] {
        app_dropped(&repo, "Billing", says);
    }
}

#[test]
fn a_bad_app_is_left_out_and_the_rest_loads() {
    let repo = front_repo();
    repo.factory("acme-api").factory("acme-ops");
    with_app(&repo, APP);
    with_app(
        &repo,
        "name = \"ledger\"\nrepo = \"acme/ledger\"\nfactory = \"acme-api\"\n",
    );
    with_app(
        &repo,
        "name = \"audit\"\nrepo = \"acme/audit\"\nfactory = \"acme-ops\"\nschema_floor = 0\n",
    );
    with_developer(
        &repo,
        "name = \"alice\"\nproject = \"acme-web\"\npool = \"main\"\n",
    );
    let s = app_dropped(
        &repo,
        "ledger",
        "no schema_floor; it has no default, so set it",
    );
    assert_eq!(
        s.apps.keys().collect::<Vec<_>>(),
        ["audit", "billing"],
        "the other apps load"
    );
    assert_eq!(s.pools["main"].ceiling, 4);
    assert_eq!(s.developers["alice"].project, "acme-web");
    assert!(s.factories.contains_key("acme-api"));
    assert!(
        !s.notes
            .iter()
            .any(|n| n.contains("app \"billing\"") || n.contains("app \"audit\"")),
        "the good apps have no note: {:#?}",
        s.notes
    );
}

#[test]
fn an_app_without_a_name_is_noted() {
    let repo = Repo::new();
    repo.factory("acme-web");
    with_app(
        &repo,
        "repo = \"acme/billing\"\nfactory = \"acme-web\"\nschema_floor = 3\n",
    );
    let s = repo.load().unwrap();
    assert!(s.apps.is_empty());
    assert!(
        s.notes
            .iter()
            .any(|n| n.starts_with("industry.toml: app: ") && n.contains("name")),
        "{:#?}",
        s.notes
    );
}

#[test]
fn an_app_is_named_once() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("acme-api");
    with_app(&repo, APP);
    with_app(&repo, &APP.replace("acme-web", "acme-api"));
    let s = repo.load().unwrap();
    assert_eq!(s.apps["billing"].factory, "acme-web", "the first one stays");
    assert!(
        s.notes
            .iter()
            .any(|n| n == "industry.toml: app \"billing\": twice"),
        "{:#?}",
        s.notes
    );
}

#[test]
fn a_factory_takes_one_app() {
    let repo = Repo::new();
    repo.factory("acme-web");
    with_app(&repo, APP);
    with_app(&repo, &APP.replace("billing", "ledger"));
    let s = app_dropped(
        &repo,
        "ledger",
        "factory \"acme-web\" is app \"billing\"'s already",
    );
    assert_eq!(s.apps["billing"].factory, "acme-web");
}

#[test]
fn the_examples_commented_app_loads() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let read = |f: &str| std::fs::read_to_string(example.join(f)).unwrap();
    let text = example_with_section(&example_with_servers(&read("industry.toml")), "[[app]]");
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
    let s = repo.load().unwrap();
    let app = &s.apps["billing"];
    assert_eq!(app.factory, "acme-web");
    assert_eq!(app.schema_floor, 3);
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

// --- Ticket wizard: `wizard` (spec 2026-11-06-ticket-wizard.md) --------------

const WIZARD: &str = "\n[wizard]\nlisten = \"0.0.0.0:8492\"\nurl = \"http://wizard.tehas\"\n\
model = \"qwen3.8-flash-next\"\npool = \"main\"\n";

/// `workshop_repo` with `[wizard]` and the wizard on for every factory.
fn wizard_repo() -> Repo {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nwizard = true\n",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{WIZARD}"));
    repo
}

#[test]
fn wizard_is_off_when_unset() {
    let s = workshop_repo().load().unwrap();
    assert!(!s.workshop.as_ref().unwrap().wizard);
    assert!(!s.wizard("acme-web"));
    assert_eq!(s.wizard, None);
    let repo = Repo::new();
    repo.factory("acme-web");
    assert!(!repo.load().unwrap().wizard("acme-web"));
}

#[test]
fn wizard_loads_with_the_default_limits() {
    let s = wizard_repo().load().unwrap();
    assert!(s.wizard("acme-web"));
    assert_eq!(
        s.wizard,
        Some(settings::Wizard {
            listen: "0.0.0.0:8492".parse().unwrap(),
            url: "http://wizard.tehas".to_owned(),
            model: "qwen3.8-flash-next".to_owned(),
            pool: "main".to_owned(),
            limits: settings::WizardLimits {
                messages_per_10_minutes: 20,
                drafts_per_person: 10,
                filed_per_person_per_day: 5,
                tokens_per_factory_per_day: 2_000_000,
                messages_per_draft: 80,
                tokens_per_draft: 200_000,
            },
        })
    );
}

// --- Obeya: `obeya` (tehas-obeya's spec 2026-11-18-obeya.md) ----------------

const OBEYA: &str = "\n[obeya]\nlisten = \"0.0.0.0:8493\"\nurl = \"http://obeya.tehas\"\n\
model = \"qwen3.8-flash-next\"\npool = \"main\"\n";

/// `workshop_repo` with `[obeya]` and Obeya on for every factory.
fn obeya_repo() -> Repo {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nobeya = true\n",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{OBEYA}"));
    repo
}

#[test]
fn obeya_is_off_when_unset() {
    let s = workshop_repo().load().unwrap();
    assert!(!s.workshop.as_ref().unwrap().obeya);
    assert!(!s.obeya("acme-web"));
    assert_eq!(s.obeya, None);
    let repo = Repo::new();
    repo.factory("acme-web");
    assert!(!repo.load().unwrap().obeya("acme-web"));
}

#[test]
fn obeya_loads_with_the_defaults() {
    let s = obeya_repo().load().unwrap();
    assert!(s.obeya("acme-web"));
    assert!(!s.wizard("acme-web"));
    assert_eq!(
        s.obeya,
        Some(settings::Obeya {
            listen: "0.0.0.0:8493".parse().unwrap(),
            url: "http://obeya.tehas".to_owned(),
            model: "qwen3.8-flash-next".to_owned(),
            pool: "main".to_owned(),
            limits: settings::ObeyaLimits {
                messages_per_10_minutes: 30,
                tokens_per_person_per_day: 2_000_000,
            },
            attachments: false,
            memory: settings::ObeyaMemory::Local,
            release: None,
        })
    );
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
    let mut s = s;
    s.obeya = None;
    assert!(settings::bridge::obeya_door(&s).is_err());
}

#[test]
fn obeya_serializes_as_its_config_names_it() {
    let o = obeya_repo().load().unwrap().obeya.unwrap();
    let v = serde_json::to_value(&o).unwrap();
    assert_eq!(v["listen"], "0.0.0.0:8493");
    assert_eq!(v["memory"], "local");
    assert_eq!(v["attachments"], false);
    assert_eq!(v["limits"]["messages_per_10_minutes"], 30);
    let back: settings::Obeya = serde_json::from_value(v).unwrap();
    assert_eq!(back, o);
}

#[test]
fn an_obeya_section_sets_its_limits_attachments_and_memory() {
    let repo = obeya_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{}attachments = true\nmemory = \"vipune\"\n\n[obeya.limits]\nmessages_per_10_minutes = 12\n",
            text
        ),
    );
    let o = repo.load().unwrap().obeya.unwrap();
    assert_eq!(o.limits.messages_per_10_minutes, 12);
    assert_eq!(o.limits.tokens_per_person_per_day, 2_000_000);
    assert!(o.attachments);
    assert_eq!(o.memory, settings::ObeyaMemory::Vipune);
}

/// `obeya_repo` with `[obeya.release]` and its key file.
fn obeya_release_repo(tag: &str, key: &str) -> Repo {
    let repo = obeya_repo();
    repo.write(
        "obeya-minisign.pub",
        "a placeholder; settings only see the file is there\n",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[obeya.release]\ntag = \"{tag}\"\nkey = \"{key}\"\n"),
    );
    repo
}

#[test]
fn obeya_release_is_optional_and_read_when_there() {
    assert_eq!(obeya_repo().load().unwrap().obeya.unwrap().release, None);
    let o = obeya_release_repo("v0.1.0", "obeya-minisign.pub")
        .load()
        .unwrap()
        .obeya
        .unwrap();
    assert_eq!(
        o.release,
        Some(settings::ObeyaRelease {
            tag: "v0.1.0".to_owned(),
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
        "obeya release tag \"0.1.0\" is not a release tag",
    );
    refused(
        &obeya_release_repo("latest", "obeya-minisign.pub"),
        "obeya release tag \"latest\" is not a release tag",
    );
    for outside in [
        "../obeya-minisign.pub",
        "/etc/obeya-minisign.pub",
        "./obeya-minisign.pub",
        "",
    ] {
        refused(
            &obeya_release_repo("v0.1.0", outside),
            "is not a path inside the settings repository",
        );
    }
    refused(
        &obeya_release_repo("v0.1.0", "keys/obeya.pub"),
        "obeya release key \"keys/obeya.pub\" is not a file in the settings repository",
    );
    let repo = obeya_release_repo("v0.1.0", "obeya-minisign.pub");
    rewrite_industry(
        &repo,
        "key = \"obeya-minisign.pub\"\n",
        "key = \"obeya-minisign.pub\"\nurl = \"x\"\n",
    );
    refused(&repo, "unknown field `url`");
    let repo = obeya_release_repo("v0.1.0", "obeya-minisign.pub");
    rewrite_industry(&repo, "tag = \"v0.1.0\"\n", "");
    refused(&repo, "missing field `tag`");
}

#[test]
fn an_obeya_value_of_yes_stops_loading() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nobeya = \"yes\"\n",
    );
    refused(&repo, "expected a boolean");
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nobeya = \"yes\"\n"),
    );
    refused(&repo, "expected a boolean");
}

#[test]
fn a_factory_turns_its_obeya_off() {
    let repo = obeya_repo();
    repo.factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nobeya = false\n"),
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
        &format!("{FACTORY}\n[workshop]\nobeya = true\n"),
    );
    let s = repo.load().unwrap();
    assert!(s.obeya("acme-web"));
    assert!(!s.obeya("acme-api"));
}

#[test]
fn obeya_on_without_an_obeya_section_stops_loading() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nobeya = true\n",
    );
    refused(
        &repo,
        "obeya is on for acme-web, and industry.toml has no [obeya]",
    );
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nobeya = true\n"),
    );
    refused(
        &repo,
        "obeya is on for acme-web, and industry.toml has no [obeya]",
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
    refused(&repo, "industry.toml: [obeya] needs a [workshop]");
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
            .any(|p| p.contains("obeya pool \"slow\" is not millwright's pool \"main\"")),
        "{problems:#?}"
    );
    repo.write("industry.toml", &format!("{text}{OBEYA}"));
    assert!(repo.load().unwrap().obeya.is_some());
}

#[test]
fn obeya_and_the_wizard_need_their_own_origins() {
    let repo = obeya_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{text}{}",
            WIZARD.replace("http://wizard.tehas", "http://obeya.tehas")
        ),
    );
    refused(
        &repo,
        "industry.toml: obeya url \"http://obeya.tehas\" is the wizard's",
    );
    repo.write("industry.toml", &format!("{text}{WIZARD}"));
    let s = repo.load().unwrap();
    assert!(s.obeya.is_some() && s.wizard.is_some());
    // The wizard's host on another port is still the wizard's host.
    repo.write(
        "industry.toml",
        &format!(
            "{text}{}",
            WIZARD.replace("http://wizard.tehas", "http://obeya.tehas:8080")
        ),
    );
    refused(
        &repo,
        "industry.toml: obeya url \"http://obeya.tehas\" is on the host of \"http://obeya.tehas:8080\"",
    );
}

/// `obeya_repo` with `[obeya]` written as `obeya`.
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
            "pass_minutes = 10\nurl = \"http://industry.tehas\"\nhost_label = \"-host\"\n",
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
                "industry.toml: obeya url {url:?} is on the host of {taken:?}; Obeya needs a host of its own"
            ),
        );
    }
    assert!(with_landing(OBEYA).load().unwrap().obeya.is_some());
}

#[test]
fn obeya_needs_a_gateway_and_a_pool_with_servers() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{WORKSHOP}{OBEYA}"));
    refused(&repo, "industry.toml: [obeya] needs a [gateway]");

    let repo = obeya_repo_with(&OBEYA.replace("pool = \"main\"", "pool = \"nowhere\""));
    refused(
        &repo,
        "industry.toml: obeya pool \"nowhere\" is not a pool with model servers",
    );
}

#[test]
fn a_malformed_obeya_value_stops_loading() {
    for (add, says) in [
        ("attachments = \"yes\"\n", "expected a boolean"),
        ("memory = \"Local\"\n", "unknown variant `Local`"),
        ("memory = 1\n", "memory"),
        (
            "\n[obeya.limits]\nmessages_per_10_minutes = -1\n",
            "messages_per_10_minutes",
        ),
        (
            "\n[obeya.limits]\nmessages_per_hour = 5\n",
            "unknown field `messages_per_hour`",
        ),
    ] {
        refused(&obeya_repo_with(&format!("{OBEYA}{add}")), says);
    }
    for gone in ["listen", "url", "model", "pool"] {
        let obeya: String = OBEYA
            .lines()
            .filter(|l| !l.starts_with(&format!("{gone} =")))
            .map(|l| format!("{l}\n"))
            .collect();
        refused(&obeya_repo_with(&obeya), &format!("missing field `{gone}`"));
    }
}

#[test]
fn a_bad_obeya_section_stops_loading() {
    for (from, to, says) in [
        (
            "url = \"http://obeya.tehas\"",
            "url = \"http://obeya.tehas/\"",
            "industry.toml: obeya url \"http://obeya.tehas/\" is not an origin",
        ),
        (
            "url = \"http://obeya.tehas\"",
            "url = \"http://obeya.tehas:80\"",
            "industry.toml: obeya url \"http://obeya.tehas:80\" names its scheme's default port",
        ),
        (
            "url = \"http://obeya.tehas\"",
            "url = \"https://obeya.tehas:443\"",
            "industry.toml: obeya url \"https://obeya.tehas:443\" names its scheme's default port",
        ),
        (
            "listen = \"0.0.0.0:8493\"",
            "listen = \"obeya\"",
            "industry.toml: obeya listen \"obeya\" is not an address and port",
        ),
        (
            "listen = \"0.0.0.0:8493\"",
            "listen = \"0.0.0.0:0\"",
            "industry.toml: obeya listen \"0.0.0.0:0\" is not an address and port",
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
        let repo = obeya_repo();
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        let at = text.rfind("[obeya]").unwrap();
        let mut text = text;
        let tail = text[at..].replacen(from, to, 1);
        text.replace_range(at.., &tail);
        repo.write("industry.toml", &text);
        refused(&repo, says);
    }
    let repo = obeya_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let at = text.rfind("model = \"qwen3.8-flash-next\"").unwrap();
    let mut text = text;
    text.replace_range(at.., "model = \"nope\"\npool = \"main\"\n");
    repo.write("industry.toml", &text);
    refused(
        &repo,
        "industry.toml: obeya model \"nope\" is not a model in models.json",
    );
    for limit in ["messages_per_10_minutes", "tokens_per_person_per_day"] {
        let repo = obeya_repo();
        let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
        repo.write(
            "industry.toml",
            &format!("{text}\n[obeya.limits]\n{limit} = 0\n"),
        );
        refused(
            &repo,
            &format!("industry.toml: obeya limit {limit} 0 lets no one in"),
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
        })
    );
}

#[test]
fn a_wizard_section_sets_its_limits() {
    let repo = wizard_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[wizard.limits]\nmessages_per_draft = 40\ntokens_per_draft = 100000\n"),
    );
    let limits = repo.load().unwrap().wizard.unwrap().limits;
    assert_eq!(limits.messages_per_draft, 40);
    assert_eq!(limits.tokens_per_draft, 100_000);
    assert_eq!(limits.drafts_per_person, 10);
}

#[test]
fn a_wizard_value_of_yes_stops_loading() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nwizard = \"yes\"\n",
    );
    refused(&repo, "expected a boolean");
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nwizard = \"yes\"\n"),
    );
    refused(&repo, "expected a boolean");
}

#[test]
fn a_factory_turns_its_wizard_off() {
    let repo = wizard_repo();
    repo.factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nwizard = false\n"),
    );
    let s = repo.load().unwrap();
    assert!(!s.wizard("acme-web"));
    assert!(s.wizard("acme-api"));
}

#[test]
fn a_factory_turns_its_wizard_on_alone() {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{WIZARD}"));
    repo.factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nwizard = true\n"),
    );
    let s = repo.load().unwrap();
    assert!(s.wizard("acme-web"));
    assert!(!s.wizard("acme-api"));
}

#[test]
fn wizard_on_without_a_wizard_section_stops_loading() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\nwizard = true\n",
    );
    refused(
        &repo,
        "wizard is on for acme-web, and industry.toml has no [wizard]",
    );
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nwizard = true\n"),
    );
    refused(
        &repo,
        "wizard is on for acme-web, and industry.toml has no [wizard]",
    );
}

#[test]
fn a_wizard_without_workshop_stops_loading() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.write("models.json", WORKSHOP_MODELS);
    repo.factory("acme-web");
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{WIZARD}"));
    refused(&repo, "industry.toml: [wizard] needs a [workshop]");
}

#[test]
fn a_bad_wizard_section_stops_loading() {
    for (from, to, says) in [
        (
            "url = \"http://wizard.tehas\"",
            "url = \"http://wizard.tehas/\"",
            "industry.toml: wizard url \"http://wizard.tehas/\" is not an origin",
        ),
        (
            "url = \"http://wizard.tehas\"",
            "url = \"http://wizard.tehas:80\"",
            "industry.toml: wizard url \"http://wizard.tehas:80\" names its scheme's default port",
        ),
        (
            "url = \"http://wizard.tehas\"",
            "url = \"https://wizard.tehas:443\"",
            "industry.toml: wizard url \"https://wizard.tehas:443\" names its scheme's default port",
        ),
        (
            "listen = \"0.0.0.0:8492\"",
            "listen = \"wizard\"",
            "industry.toml: wizard listen \"wizard\" is not an address and port",
        ),
    ] {
        let repo = wizard_repo();
        rewrite_industry(&repo, from, to);
        refused(&repo, says);
    }
    let repo = wizard_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    let at = text.rfind("model = \"qwen3.8-flash-next\"").unwrap();
    let mut text = text;
    text.replace_range(at.., "model = \"nope\"\npool = \"main\"\n");
    repo.write("industry.toml", &text);
    refused(
        &repo,
        "industry.toml: wizard model \"nope\" is not a model in models.json",
    );
    let repo = wizard_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[wizard.limits]\ndrafts_per_person = 0\n"),
    );
    refused(
        &repo,
        "industry.toml: wizard limit drafts_per_person 0 lets no one in",
    );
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
fn concierge_is_on_while_the_concierge_field_is_some() {
    feature_follows_its_field(concierge_repo().load().unwrap(), "concierge", |s| {
        s.concierge = None
    });
}

#[test]
fn wizard_is_on_while_the_wizard_field_is_some() {
    let s = wizard_repo().load().unwrap();
    assert!(s.features().contains(&"workshop"), "{:?}", s.features());
    feature_follows_its_field(s, "wizard", |s| s.wizard = None);
}

#[test]
fn obeya_is_on_while_the_obeya_field_is_some() {
    let s = obeya_repo().load().unwrap();
    feature_follows_its_field(s, "obeya", |s| s.obeya = None);
}

#[test]
fn mcp_is_on_while_the_mcp_field_is_some() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!(
            "{INDUSTRY}\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\nfactories = [\"acme-web\"]\n"
        ),
    );
    let s = repo.load().unwrap();
    assert_eq!(s.features(), ["mcp"]);
    feature_follows_its_field(s, "mcp", |s| s.mcp = None);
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
        Some(settings::Warehouse {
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
    assert_eq!(s.fleet, None);
}

#[test]
fn a_fleet_loads() {
    let fleet = fleet_repo(FLEET).load().unwrap().fleet.unwrap();
    assert_eq!(
        fleet.industries,
        std::collections::BTreeMap::from([(
            "acme".to_owned(),
            FleetIndustry {
                factories: vec!["acme-web".to_owned()],
                tag: Some("v0.10.2".to_owned()),
            }
        )])
    );
}

/// `tag` is optional: without it the industry loads with none.
#[test]
fn a_fleet_tag_is_optional() {
    let repo = fleet_repo("\n[fleet.acme]\nfactories = [\"acme-web\"]\n");
    let fleet = repo.load().unwrap().fleet.unwrap();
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
    let fleet = repo.load().unwrap().fleet.unwrap();
    assert_eq!(fleet.industries["acme"].factories, ["acme-web"]);
    assert_eq!(fleet.industries["acme"].tag.as_deref(), Some("v0.10.2"));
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
            settings::DiskLine {
                above,
                undo,
                free_bytes: free
            }
        );
        assert_eq!(line.above - line.undo, 5, "{line:?}");
    }
    assert_eq!(disk, settings::Disk::default());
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
        settings::DiskLine {
            above: 88,
            undo: 84,
            free_bytes: 20_000_000_000
        }
    );
    assert_eq!(disk.prune, settings::Disk::default().prune);
}

/// The gone pause step's keys still load, change nothing, and each is said
/// in a note (#828).
#[test]
fn the_pause_keys_load_and_are_said_as_no_longer_used() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!(
            "{INDUSTRY}\n[disk]\npause_above = 92\npause_undo = 87\npause_free_bytes = 8589934592\n"
        ),
    );
    let s = repo.load().unwrap();
    assert_eq!(s.disk, settings::Disk::default());
    for key in ["pause_above", "pause_undo", "pause_free_bytes"] {
        assert!(
            s.notes
                .iter()
                .any(|n| n.contains(&format!("disk {key} is no longer used"))),
            "{key}: {:#?}",
            s.notes
        );
    }
    let repo = Repo::new();
    repo.factory("acme-web");
    assert!(
        !repo
            .load()
            .unwrap()
            .notes
            .iter()
            .any(|n| n.contains("pause")),
    );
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

// --- The night guard's targets ----------------------------------------------

const PATROL: &str = "\n[patrol]\ntargets = [\"tehas/tools\", \"acme/web\"]\n";

#[test]
fn patrol_is_optional() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let s = repo.load().unwrap();
    assert_eq!(s.patrol, None);
    assert!(!s.factories["acme-web"].patrol_product);
}

#[test]
fn patrol_loads_its_targets_in_order() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", &format!("{INDUSTRY}{PATROL}"));
    assert_eq!(
        repo.load().unwrap().patrol,
        Some(settings::Patrol {
            targets: vec!["tehas/tools".to_owned(), "acme/web".to_owned()],
            toolchain: None,
        })
    );
}

#[test]
fn patrol_names_a_toolchain_by_absolute_path() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}{PATROL}toolchain = \"/opt/rust\"\n"),
    );
    let p = repo.load().unwrap().patrol.unwrap();
    assert_eq!(p.toolchain, Some(std::path::PathBuf::from("/opt/rust")));
    for bad in ["opt/rust", "", "/opt/a:/opt/b"] {
        repo.write(
            "industry.toml",
            &format!("{INDUSTRY}{PATROL}toolchain = {bad:?}\n"),
        );
        refused(
            &repo,
            &format!("industry.toml: patrol toolchain {bad:?} is not an absolute path"),
        );
    }
}

#[test]
fn patrol_refuses_a_target_that_is_not_owner_name() {
    for bad in [
        "tools",
        "tehas/",
        "/tools",
        "tehas/to ols",
        "a/b/c",
        "tehas/..",
    ] {
        let repo = Repo::new();
        repo.factory("acme-web");
        repo.write(
            "industry.toml",
            &format!("{INDUSTRY}\n[patrol]\ntargets = [{bad:?}]\n"),
        );
        refused(
            &repo,
            &format!("industry.toml: patrol target {bad:?} is not owner/name"),
        );
    }
}

#[test]
fn patrol_refuses_a_target_named_twice() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[patrol]\ntargets = [\"tehas/tools\", \"tehas/tools\"]\n"),
    );
    refused(
        &repo,
        "industry.toml: patrol target \"tehas/tools\" is named twice",
    );
}

#[test]
fn patrol_refuses_an_empty_list_and_unknown_keys() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}\n[patrol]\ntargets = []\n"),
    );
    refused(&repo, "industry.toml: patrol targets is empty");
    repo.write(
        "industry.toml",
        &format!("{INDUSTRY}{PATROL}every = \"day\"\n"),
    );
    refused(&repo, "unknown field `every`");
    repo.write("industry.toml", &format!("{INDUSTRY}\n[patrol]\n"));
    refused(&repo, "missing field `targets`");
}

#[test]
fn a_factory_allows_its_product_only_by_saying_so() {
    let repo = Repo::new();
    repo.factory("acme-web").factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[patrol]\nproduct = true\n"),
    );
    repo.write(
        "factories/acme-api/factory.toml",
        &format!("{FACTORY}\n[patrol]\n"),
    );
    let s = repo.load().unwrap();
    assert!(s.factories["acme-web"].patrol_product);
    assert!(!s.factories["acme-api"].patrol_product);
    repo.write(
        "factories/acme-api/factory.toml",
        &format!("{FACTORY}\n[patrol]\nproduct = \"yes\"\n"),
    );
    refused(&repo, "factories/acme-api/factory.toml");
    repo.write(
        "factories/acme-api/factory.toml",
        &format!("{FACTORY}\n[patrol]\ntargets = []\n"),
    );
    refused(&repo, "unknown field `targets`");
}

// --- The industrial engineer: `[engineer]` (spec 2026-11-09-cycle-scoring.md)

const ENGINEER: &str = "\n[engineer]\nscore_model = \"arex-2\"\ncheck_model = \"qwen3.8-flash-next\"\npool = \"main\"\n";
const ENGINEER_MODELS: &str = r#"{"providers":{"fleet":{"baseUrl":"http://x/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"qwen3.8-flash-next","contextWindow":262144},{"id":"arex-2"}]}}}"#;

/// `workshop_repo` with a second factory, both models, and `extra` after
/// `[engineer]`.
fn engineer_repo(extra: &str) -> Repo {
    let repo = workshop_repo();
    repo.factory("acme-api");
    repo.write("models.json", ENGINEER_MODELS);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{ENGINEER}{extra}"));
    repo
}

#[test]
fn engineer_is_off_when_unset() {
    let s = workshop_repo().load().unwrap();
    assert_eq!(s.engineer, None);
    assert!(!s.features().contains(&"engineer"));
}

#[test]
fn engineer_loads_every_factory_and_the_default_limit() {
    let s = engineer_repo("").load().unwrap();
    assert_eq!(
        s.engineer,
        Some(settings::Engineer {
            score_model: "arex-2".to_owned(),
            check_model: "qwen3.8-flash-next".to_owned(),
            pool: "main".to_owned(),
            factories: vec!["acme-api".to_owned(), "acme-web".to_owned()],
            limits: settings::EngineerLimits {
                tokens_per_day: 2_000_000
            },
        })
    );
    assert!(s.features().contains(&"engineer"));
}

#[test]
fn engineer_takes_its_factories_and_limit() {
    let s =
        engineer_repo("factories = [\"acme-web\"]\n\n[engineer.limits]\ntokens_per_day = 5000\n")
            .load()
            .unwrap();
    let e = s.engineer.unwrap();
    assert_eq!(e.factories, ["acme-web"]);
    assert_eq!(e.limits.tokens_per_day, 5000);
}

#[test]
fn engineer_refuses_a_model_missing_from_models_json() {
    let repo = engineer_repo("");
    rewrite_industry(
        &repo,
        "score_model = \"arex-2\"",
        "score_model = \"arex-3\"",
    );
    refused(
        &repo,
        "industry.toml: engineer score_model \"arex-3\" is not a model in models.json",
    );
    let repo = engineer_repo("");
    rewrite_industry(
        &repo,
        "check_model = \"qwen3.8-flash-next\"",
        "check_model = \"nothing\"",
    );
    refused(
        &repo,
        "industry.toml: engineer check_model \"nothing\" is not a model in models.json",
    );
}

#[test]
fn engineer_refuses_the_same_model_twice() {
    let repo = engineer_repo("");
    rewrite_industry(
        &repo,
        "check_model = \"qwen3.8-flash-next\"",
        "check_model = \"arex-2\"",
    );
    refused(&repo, "engineer check_model is score_model \"arex-2\"");
}

#[test]
fn engineer_refuses_an_unknown_pool() {
    let repo = engineer_repo("");
    rewrite_industry(
        &repo,
        "check_model = \"qwen3.8-flash-next\"\npool = \"main\"",
        "check_model = \"qwen3.8-flash-next\"\npool = \"deep\"",
    );
    refused(
        &repo,
        "industry.toml: engineer pool \"deep\" is not a pool with model servers",
    );
}

#[test]
fn engineer_refuses_an_unknown_or_repeated_factory() {
    refused(
        &engineer_repo("factories = [\"acme-shop\"]\n"),
        "industry.toml: engineer factory \"acme-shop\" is not a factory of factories/",
    );
    refused(
        &engineer_repo("factories = [\"acme-web\", \"acme-web\"]\n"),
        "industry.toml: engineer factories names \"acme-web\" twice",
    );
    refused(
        &engineer_repo("factories = []\n"),
        "industry.toml: engineer factories is empty",
    );
}

#[test]
fn engineer_refuses_a_bad_limit() {
    refused(
        &engineer_repo("\n[engineer.limits]\ntokens_per_day = 0\n"),
        "industry.toml: engineer limit tokens_per_day 0 scores nothing",
    );
    refused(
        &engineer_repo("\n[engineer.limits]\ntokens_per_day = -5\n"),
        "industry.toml",
    );
    refused(
        &engineer_repo("\n[engineer.limits]\ntokens_per_day = \"lots\"\n"),
        "industry.toml",
    );
    refused(
        &engineer_repo("\n[engineer.limits]\ntokens_per_hour = 5\n"),
        "unknown field",
    );
}

#[test]
fn engineer_refuses_a_missing_model_key() {
    let repo = engineer_repo("");
    rewrite_industry(&repo, "score_model = \"arex-2\"\n", "");
    refused(&repo, "missing field `score_model`");
}

#[test]
fn engineer_needs_the_workshop_and_the_gateway() {
    let repo = Repo::new();
    with_gateway(&repo);
    repo.factory("acme-web");
    repo.write("models.json", ENGINEER_MODELS);
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{ENGINEER}"));
    refused(&repo, "[engineer] needs a [workshop]");
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.write("industry.toml", &format!("{INDUSTRY}{ENGINEER}"));
    refused(&repo, "[engineer] needs a [gateway]");
}

#[test]
fn no_factory_may_be_called_engineer() {
    let repo = engineer_repo("");
    repo.factory("engineer");
    refused(
        &repo,
        "engineer is the industrial engineer's name at the gateway",
    );
    // Without [engineer] too: turning it on later must not meet a factory
    // that already holds the name.
    let repo = Repo::new();
    repo.factory("engineer");
    refused(
        &repo,
        "engineer is the industrial engineer's name at the gateway",
    );
}

// --- One GitHub App: `[github]` ----------------------------------------------

#[test]
fn github_section_reads_app_id() {
    let repo = Repo::new();
    repo.factory("acme-web");
    let s = repo.load().unwrap();
    assert_eq!(s.github, Some(settings::Github { app_id: 1 }));
    assert_eq!(settings::GITHUB_APP_KEY, "INDUSTRY_GITHUB_APP_KEY");
    assert_eq!(settings::GITHUB_CLIENT_ID, "INDUSTRY_GITHUB_CLIENT_ID");
    assert_eq!(
        settings::GITHUB_CLIENT_SECRET,
        "INDUSTRY_GITHUB_CLIENT_SECRET"
    );
    assert!(s.obsolete.is_empty() && s.notes.is_empty(), "{:?}", s.notes);

    rewrite_industry(&repo, "app_id = 1", "app_id = 0");
    refused(&repo, "github app_id 0 is not an ID");
    rewrite_industry(&repo, "app_id = 0", "app_id = 1\nextra = 2");
    refused(&repo, "unknown field");
}

#[test]
fn settings_without_github_load_with_a_warning_and_the_app_id_is_asked_at_use() {
    let repo = Repo::new();
    repo.factory("acme-web");
    rewrite_industry(&repo, "[github]\napp_id = 1\n", "");
    let s = repo.load().expect("a missing [github] is no load error");
    assert_eq!(s.github, None);
    let warn = "industry.toml has no [github]: add [github] app_id (industry github setup); falling back to INDUSTRY_GITHUB_APP_ID";
    assert_eq!(
        s.notes.iter().filter(|n| *n == warn).count(),
        1,
        "{:#?}",
        s.notes
    );
    // The old secret stands in; with neither, the refusal names the setup.
    assert_eq!(settings::app_id(&s, "INDUSTRY_GITHUB_APP_ID=77\n"), Ok(77));
    // The wizard keeps the ID there until [github] is merged: the warning
    // says what to add, not that the name is unused.
    assert_eq!(
        settings::obsolete(&s, "INDUSTRY_GITHUB_APP_ID=77\n"),
        [
            "INDUSTRY_GITHUB_APP_ID stands in until industry.toml has [github] app_id: add [github] app_id = 77 in a pull request"
        ]
    );
    for none in [
        "",
        "INDUSTRY_GITHUB_APP_ID=0\n",
        "INDUSTRY_GITHUB_APP_ID=x\n",
    ] {
        let e = settings::app_id(&s, none).unwrap_err();
        assert!(e.contains("industry github setup"), "{e}");
    }
    // [github] wins over the secret.
    let with = Repo::new();
    assert_eq!(
        settings::app_id(&with.load().unwrap(), "INDUSTRY_GITHUB_APP_ID=77\n"),
        Ok(1)
    );
    // No factory, and nothing that acts as the app: nothing to say.
    let bare = Repo::new();
    rewrite_industry(&bare, "[github]\napp_id = 1\n", "");
    assert!(bare.load().unwrap().notes.iter().all(|n| n != warn));
}

/// A deployed industry: the per-role apps' settings from before the one
/// app, a factory's triple, `[foreman]` and the front's client id.
#[test]
fn old_fields_warn_and_load() {
    let repo = workshop_repo();
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        "pass_minutes = 10\napp_id = 123456\ninstallation = 7890123\nlogin = \"acme-millwright[bot]\"\n",
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!(
            "{text}{}{}\n[front]\ndomain = \"example.org\"\nlisten = \"127.0.0.1:8400\"\nclient_id = \"Ov23liExample\"\n\
             \n",
            MILLWRIGHT.replace("[\"acme-web\"]", "[\"acme-api\"]").replace(
                "[millwright]\n",
                "[millwright]\nlogin = \"acme-millwright\"\n"
            ),
            CONCIERGE_WITH_APP,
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
    let triple = "TEHAS_GITHUB_APP_ID=1\nTEHAS_GITHUB_APP_INSTALLATION=2\n\
                  TEHAS_BOT_LOGIN=acme-bot[bot]\nTEHAS_MILLWRIGHT_LOGIN=acme-millwright[bot]\n";
    for f in ["acme-web", "acme-api"] {
        let env = std::fs::read_to_string(repo.path().join(format!("factories/{f}/instance.env")))
            .unwrap();
        repo.write(
            &format!("factories/{f}/instance.env"),
            &format!("{env}{triple}"),
        );
    }
    repo.write(
        "factories/acme-api/factory.toml",
        &format!("{FACTORY}\n[foreman]\ntickets = \"managed\"\n"),
    );
    // acme-api is millwright's, not the workshop's; the concierge names acme-web.
    let s = repo.load().unwrap_or_else(|p| panic!("{p:#?}"));
    assert!(s.workshop.is_some() && s.millwright.is_some() && s.concierge.is_some());
    assert_eq!(s.github, Some(settings::Github { app_id: 1 }));

    let secrets = "INDUSTRY_GITHUB_APP_ID=1\nINDUSTRY_GITHUB_APP_INSTALLATION=2\n\
                   INDUSTRY_WORKSHOP_APP_KEY=k\nINDUSTRY_WORKSHOP_CLIENT_ID=i\n\
                   INDUSTRY_WORKSHOP_CLIENT_SECRET=s\nINDUSTRY_FOREMAN_APP_KEY=k\n\
                   INDUSTRY_FOREMAN_CLIENT_ID=i\nINDUSTRY_CONCIERGE_APP_KEY=k\n\
                   INDUSTRY_OAUTH_CLIENT_SECRET=s\nINDUSTRY_GATEWAY_KEY_X=ok\nINDUSTRY_GITHUB_APP_KEY=k\n\
                   GH_CYCLE_TOKEN=ghp_x\n";
    let mut lines = settings::obsolete(&s, secrets);
    // The last line names every secret that can go now, for one call: one
    // call restarts the readers once.
    assert_eq!(
        lines.pop().unwrap(),
        "remove them in one call with industry secrets unset INDUSTRY_GITHUB_APP_ID \
         INDUSTRY_GITHUB_APP_INSTALLATION INDUSTRY_WORKSHOP_APP_KEY INDUSTRY_FOREMAN_APP_KEY \
         INDUSTRY_FOREMAN_CLIENT_ID INDUSTRY_CONCIERGE_APP_KEY INDUSTRY_OAUTH_CLIENT_SECRET \
         GH_CYCLE_TOKEN"
    );
    let names: Vec<&str> = lines
        .iter()
        .map(|l| {
            l.split_once(" is no longer used: industry acts as the app in [github]")
                .unwrap()
                .0
        })
        .collect();
    let mut expected = vec![
        "[workshop] app_id",
        "[workshop] installation",
        "[workshop] login",
        "[concierge] app_id",
        "[concierge] installation",
        "[concierge] login",
        "[millwright] login",
        "[front] client_id",
        "[foreman]",
        "TEHAS_GITHUB_APP_INSTALLATION",
        "TEHAS_BOT_LOGIN",
        "TEHAS_MILLWRIGHT_LOGIN",
        "INDUSTRY_GITHUB_APP_ID",
        "INDUSTRY_GITHUB_APP_INSTALLATION",
        "INDUSTRY_WORKSHOP_APP_KEY",
        "INDUSTRY_WORKSHOP_CLIENT_ID",
        "INDUSTRY_WORKSHOP_CLIENT_SECRET",
        "INDUSTRY_FOREMAN_APP_KEY",
        "INDUSTRY_FOREMAN_CLIENT_ID",
        "INDUSTRY_CONCIERGE_APP_KEY",
        "INDUSTRY_OAUTH_CLIENT_SECRET",
        "GH_CYCLE_TOKEN",
    ];
    let mut got = names.clone();
    got.sort();
    expected.sort();
    assert_eq!(got, expected, "each name once: {lines:#?}");
    // A secret's line says how to take it out; a setting's is a pull request's
    // to change, so its line names no command.
    let line = |name: &str| {
        lines
            .iter()
            .find(|l| l.starts_with(&format!("{name} is no longer used")))
            .unwrap()
            .as_str()
    };
    for name in [
        "GH_CYCLE_TOKEN",
        "INDUSTRY_GITHUB_APP_ID",
        "INDUSTRY_GITHUB_APP_INSTALLATION",
        "INDUSTRY_WORKSHOP_APP_KEY",
        "INDUSTRY_FOREMAN_APP_KEY",
        "INDUSTRY_FOREMAN_CLIENT_ID",
        "INDUSTRY_CONCIERGE_APP_KEY",
    ] {
        assert_eq!(
            line(name),
            format!(
                "{name} is no longer used: industry acts as the app in [github]; \
                 remove it with industry secrets unset {name}"
            )
        );
    }
    // An old name still read in place of a new one that is not set says to set
    // the new one first: taking the old one out would leave nothing to read.
    assert_eq!(
        line("INDUSTRY_WORKSHOP_CLIENT_ID"),
        "INDUSTRY_WORKSHOP_CLIENT_ID is no longer used: industry acts as the app in [github]; \
         read as INDUSTRY_GITHUB_CLIENT_ID until INDUSTRY_GITHUB_CLIENT_ID is set, then remove \
         it with industry secrets unset INDUSTRY_WORKSHOP_CLIENT_ID"
    );
    assert_eq!(
        line("[workshop] app_id"),
        "[workshop] app_id is no longer used: industry acts as the app in [github]"
    );
    // The load says the ones of industry.toml and instance.env itself.
    assert!(
        s.notes
            .iter()
            .any(|n| n
                == "[workshop] app_id is no longer used: industry acts as the app in [github]"),
        "{:?}",
        s.notes
    );
}

const CONCIERGE_WITH_APP: &str = r#"
[concierge]
listen = "0.0.0.0:8491"
url = "https://concierge.example.org"
address_header = "cf-connecting-ip"
model = "qwen3.8-flash-next"
pool = "main"
app_id = 123456
installation = 7890123
login = "acme-concierge[bot]"

[concierge.factory.acme-web]
repo = "acme/web"
dashboard = "https://acme-web.example.org"
mcp_url = "https://acme.example.org/mcp"
"#;

#[test]
fn millwright_token_refused() {
    assert_eq!(
        settings::refused_secrets("INDUSTRY_GATEWAY_KEY_X=a\n"),
        Vec::<String>::new()
    );
    let one = settings::refused_secrets("INDUSTRY_MILLWRIGHT_TOKEN=t\n");
    assert_eq!(one.len(), 1);
    assert!(
        one[0].contains("INDUSTRY_MILLWRIGHT_TOKEN is refused"),
        "{one:?}"
    );
    let gh = settings::refused_secrets("GH_TOKEN=t\nINDUSTRY_MILLWRIGHT_TOKEN=t\n");
    assert_eq!(gh.len(), 2, "{gh:?}");
    assert!(
        gh.iter().any(|l| l.contains("GH_TOKEN is refused")),
        "{gh:?}"
    );
}

#[test]
fn app_key_prefers_new_name() {
    let both = "INDUSTRY_WORKSHOP_APP_KEY=old\nINDUSTRY_GITHUB_APP_KEY=new\n";
    assert_eq!(settings::app_key(both).unwrap(), "new");
    let repo = Repo::new();
    let s = repo.load().unwrap();
    // The old name is left over: one warning to take it out.
    assert_eq!(
        settings::obsolete(&s, both),
        [
            "INDUSTRY_WORKSHOP_APP_KEY is no longer used: industry acts as the app in [github]; \
             remove it with industry secrets unset INDUSTRY_WORKSHOP_APP_KEY"
        ]
    );
    let only_new = "INDUSTRY_GITHUB_APP_KEY=new\n";
    assert_eq!(settings::app_key(only_new).unwrap(), "new");
    assert!(settings::obsolete(&s, only_new).is_empty());

    let old = "INDUSTRY_WORKSHOP_APP_KEY=old\n";
    assert_eq!(settings::app_key(old).unwrap(), "old");
    // It stands in: the new name is set first, then the old one taken out.
    assert_eq!(
        settings::obsolete(&s, old),
        [
            "INDUSTRY_WORKSHOP_APP_KEY is no longer used: industry acts as the app in [github]; \
             read as INDUSTRY_GITHUB_APP_KEY until INDUSTRY_GITHUB_APP_KEY is set, then remove \
             it with industry secrets unset INDUSTRY_WORKSHOP_APP_KEY"
        ]
    );

    let e = settings::app_key("INDUSTRY_GATEWAY_KEY_X=a\n").unwrap_err();
    assert!(
        e.contains("INDUSTRY_GITHUB_APP_KEY is not in industry's secrets"),
        "{e}"
    );
}

// --- [foreman] is still [workshop] ---------------------------------------------

const FOREMAN_APP: &str = "app_id = 1\ninstallation = 2\nlogin = \"acme-millwright[bot]\"\n";

#[test]
fn foreman_is_read_as_workshop_with_a_note() {
    let named = workshop_repo();
    let repo = workshop_repo();
    rewrite_industry(&repo, "\n[workshop]\n", "\n[foreman]\n");
    rewrite_industry(
        &repo,
        "pass_minutes = 10\n",
        &format!("pass_minutes = 10\n{FOREMAN_APP}"),
    );
    let s = repo.load().unwrap();
    assert_eq!(s.workshop, named.load().unwrap().workshop);
    assert!(s.workshop.is_some());
    // One line for [foreman]; its app fields are ignored, each once.
    let lines = settings::obsolete(&s, "");
    assert_eq!(
        lines.iter().filter(|l| l.starts_with("[foreman] ")).count(),
        1,
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("[workshop] app_id ")),
        "{lines:?}"
    );
    // A [foreman]-only industry without [github] loads, and says so.
    rewrite_industry(&repo, "[github]\napp_id = 1\n", "");
    let s = repo.load().unwrap();
    assert!(
        s.notes.iter().any(|n| n.contains("has no [github]")),
        "{:#?}",
        s.notes
    );
}

#[test]
fn foreman_senders_are_read_as_workshop_senders() {
    let repo = workshop_repo();
    rewrite_industry(&repo, "\n[workshop]\n", "\n[foreman]\n");
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[foreman.senders.work-session]\nfactories = [\"acme-web\"]\n"),
    );
    let senders = repo.load().unwrap().workshop.unwrap().senders;
    assert!(senders.contains_key("work-session"), "{senders:?}");
}

#[test]
fn a_malformed_foreman_is_refused_as_workshop_is() {
    let repo = workshop_repo();
    rewrite_industry(&repo, "\n[workshop]\n", "\n[foreman]\n");
    rewrite_industry(&repo, "pass_minutes = 10\n", "pass_minutes = 0\n");
    refused(&repo, "workshop pass_minutes 0 is not 1 to");
}

#[test]
fn foreman_and_workshop_together_are_refused() {
    let repo = workshop_repo();
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write(
        "industry.toml",
        &format!("{text}\n[foreman]\nnot_a_key = 1\n"),
    );
    refused(&repo, "both [workshop] and [foreman]");
}

#[test]
fn a_factory_foreman_table_is_read_as_workshop_with_a_note() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[foreman]\ntickets = \"managed\"\nwizard = true\n"),
    );
    let text = std::fs::read_to_string(repo.path().join("industry.toml")).unwrap();
    repo.write("industry.toml", &format!("{text}{WIZARD}"));
    let s = repo.load().unwrap();
    assert_eq!(s.tickets("acme-web"), settings::Tickets::Managed);
    assert!(s.wizard("acme-web"));
    assert!(
        settings::obsolete(&s, "")
            .iter()
            .any(|l| l.starts_with("[foreman] ")),
        "{:?}",
        s.notes
    );
}

#[test]
fn a_factory_with_foreman_and_workshop_tables_is_refused() {
    let repo = workshop_repo();
    repo.write(
        "factories/acme-web/factory.toml",
        &format!(
            "{FACTORY}\n[workshop]\ntickets = \"managed\"\n[foreman]\ntickets = \"managed\"\n"
        ),
    );
    refused(
        &repo,
        "factories/acme-web/factory.toml: both [workshop] and [foreman]",
    );
}

// --- The model of each role --------------------------------------------------

const ROLE_MODELS: &str = r#"{"providers":{"fleet":{"baseUrl":"http://x/v1","apiKey":"$TEHAS_MODEL_KEY_GATEWAY","models":[{"id":"small-model"},{"id":"coder"},{"id":"reviewer"}]}}}"#;
const ENV_NO_MODEL: &str =
    "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice bob\"\n";

/// A gateway on ROLE_MODELS, `extra` added to industry.toml, and factory
/// acme-web on industry's models with an instance.env that names no model.
fn roles_repo(extra: &str) -> Repo {
    let repo = Repo::new();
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
    assert!(s.models.is_empty());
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
    assert!(g.serves("main", "coder") && g.serves("main", "small-model"));
    assert!(!g.serves("main", "reviewer"));
    assert!(
        g.serves("slow", "reviewer"),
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

// --- A factory's own app: `[github]` in factory.toml -------------------------

#[test]
fn a_factory_may_name_an_app_of_its_own() {
    let repo = Repo::new();
    repo.factory("acme-web");
    assert_eq!(repo.load().unwrap().factories["acme-web"].app, None);
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[github]\napp_id = 77\nslug = \"acme-web\"\n"),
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
            &format!("{FACTORY}\n[github]\n{lines}"),
        );
    };
    github("app_id = 0\nslug = \"acme-web\"\n");
    refused(&repo, "acme-web/factory.toml: github app_id 0 is not an ID");
    github("app_id = 1\nslug = \"acme-web\"\n");
    refused(&repo, "github app_id 1 is industry's own app");
    github("app_id = 77\nslug = \"acme web\"\n");
    refused(&repo, "github slug \"acme web\" is not an app's slug");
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
        &format!("{FACTORY}\n[github]\napp_id = 77\nslug = \"acme-web\"\n"),
    );
    let s = repo.load().unwrap();
    assert_eq!(s.bot_of("acme-web", "acme-industry[bot]"), "acme-web[bot]");
    assert_eq!(
        s.bot_of("acme-api", "acme-industry[bot]"),
        "acme-industry[bot]"
    );
}

#[test]
fn the_app_s_links_are_retracted_unless_a_factory_holds_it_off() {
    let repo = workshop_repo();
    repo.factory("acme-api");
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nretract_links = false\n"),
    );
    let s = repo.load().unwrap();
    assert!(!s.retract_links("acme-web"));
    assert!(s.retract_links("acme-api"), "on by default");
    assert!(s.retract_links("no-such-factory"));
    repo.write(
        "factories/acme-web/factory.toml",
        &format!("{FACTORY}\n[workshop]\nretract_links = \"no\"\n"),
    );
    refused(&repo, "expected a boolean");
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
    let landing = "url = \"http://industry.tehas\"\nhost_label = \"-host\"\n";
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

/// A factory that neither the workshop nor the engineer reads is checked only
/// when its `millwright.env` names a URL: the millwright reads that one.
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
