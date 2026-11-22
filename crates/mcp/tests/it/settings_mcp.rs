//! `[mcp]`: the industry MCP server's own section of industry.toml
//! (docs/mcp.md). It holds one caller key's name and the factories that key
//! may read, so it fails closed like every other section: a key the section
//! does not have is refused, and a section that is malformed gives nothing
//! back.

use std::path::Path;

use settings::{McpOptions, Settings, load};

const INDUSTRY: &str = r#"
[github]
app_id = 123456

[backend]
kind = "incus"
user = "tehas"
platform = "git@github.com:janit/tehas.git"

[pool.main]
ceiling = 4

[size.small]
cpus = 4
memory_gib = 8
concurrency = 1
"#;

const FACTORY: &str = "tag = \"v0.8.0\"\npool = \"main\"\nsize = \"small\"\n";
const ENV: &str = "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice bob\"\n\
PI_ENSEMBLE_SUBAGENT_PROVIDER=local\nPI_ENSEMBLE_SUBAGENT_MODEL=small-model\n";
const MODELS: &str = r#"{"providers":{"local":{"baseUrl":"https://models.example/main/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#;

/// The section, in the form the server starts from.
const MCP: &str = "\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\nfactories = [\"acme-web\", \"acme-api\"]\n";

/// A repository in a directory of its own, removed when dropped.
struct Repo(testing::TestDir);

impl Repo {
    fn new() -> Repo {
        let dir = testing::TestDir::new("industry-mcp-settings");
        let r = Repo(dir);
        r.write("industry.toml", INDUSTRY);
        r
    }

    fn write(&self, path: &str, text: &str) {
        let p = self.0.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    /// A factory with good files.
    fn factory(&self, name: &str) -> &Self {
        self.write(&format!("factories/{name}/factory.toml"), FACTORY);
        self.write(&format!("factories/{name}/instance.env"), ENV);
        self.write(&format!("factories/{name}/models.json"), MODELS);
        self
    }

    /// The two factories `[mcp]` names.
    fn factories(&self) -> &Self {
        self.factory("acme-web").factory("acme-api")
    }

    /// `industry.toml` set to `text` of the whole file.
    fn industry(&self, text: &str) -> &Self {
        self.write("industry.toml", text);
        self
    }

    fn load(&self) -> Result<Settings, Vec<String>> {
        load(&self.0).map_err(|p| p.0)
    }
}

/// The load fails, and one problem says `says`.
fn refused(repo: &Repo, says: &str) {
    match repo.load() {
        Ok(s) => panic!("accepted {:?}; expected {says:?}", s.mcp),
        Err(problems) => assert!(
            problems.iter().any(|p| p.contains(says)),
            "{says:?} not in {problems:#?}"
        ),
    }
}

// --- What the section gives -------------------------------------------------

#[test]
fn mcp_parses_its_three_keys() {
    let repo = Repo::new();
    repo.factories().industry(&format!("{INDUSTRY}{MCP}"));
    let s = repo.load().unwrap();
    assert_eq!(
        s.mcp,
        Some(McpOptions {
            listen: "127.0.0.1:8492".parse().unwrap(),
            key_env: "INDUSTRY_GATEWAY_KEY_MCP_CALLER".to_owned(),
            factories: vec!["acme-web".to_owned(), "acme-api".to_owned()],
        })
    );
}

/// The section is optional: without it the field is `None` and the file
/// loads, which is what keeps every `settings::Settings` of the workspace
/// compiling and every industry without a server running.
#[test]
fn no_section_leaves_the_field_none() {
    let repo = Repo::new();
    repo.factories();
    let s = repo.load().unwrap();
    assert_eq!(s.mcp, None);
}

/// A section that names nothing is not a server with no factories: it is a
/// mistake, and it is refused rather than taken as a server that answers
/// nothing.
#[test]
fn mcp_refuses_no_factory() {
    let repo = Repo::new();
    repo.factories();
    repo.industry(&format!(
        "{INDUSTRY}\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\nfactories = []\n"
    ));
    refused(&repo, "mcp factories is empty");
}

#[test]
fn mcp_refuses_a_factory_that_is_not_in_factories() {
    let repo = Repo::new();
    repo.factories();
    repo.industry(&format!(
        "{INDUSTRY}\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\nfactories = [\"nowhere\"]\n"
    ));
    refused(&repo, "mcp factory \"nowhere\" is not in factories/");
}

#[test]
fn mcp_refuses_a_factory_named_twice() {
    let repo = Repo::new();
    repo.factories();
    repo.industry(&format!(
        "{INDUSTRY}\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\nfactories = [\"acme-web\", \"acme-web\"]\n"
    ));
    refused(&repo, "mcp factory \"acme-web\" is named twice");
}

#[test]
fn mcp_refuses_a_listen_that_is_not_an_address_and_port() {
    let repo = Repo::new();
    repo.factories();
    for listen in ["\"127.0.0.1\"", "\"0.0.0.0:0:0\"", "\"\""] {
        repo.industry(&format!(
            "{INDUSTRY}\n[mcp]\nlisten = {listen}\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\nfactories = [\"acme-web\"]\n"
        ));
        refused(&repo, "mcp listen");
    }
}

/// Port 0 is not "the address and port it serves": the operator's fixed port
/// would silently become a random one, and every other listener of industry
/// refuses it (`concierge/src/config.rs`, `settings`' own `endpoints`).
#[test]
fn mcp_refuses_a_listen_with_no_port() {
    let repo = Repo::new();
    repo.factories();
    for listen in ["\"127.0.0.1:0\"", "\"0.0.0.0:0\""] {
        repo.industry(&format!(
            "{INDUSTRY}\n[mcp]\nlisten = {listen}\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\nfactories = [\"acme-web\"]\n"
        ));
        refused(&repo, "mcp listen");
    }
}

/// The name of a key of the MCP server itself is not a name for the caller's
/// key: `INDUSTRY_MCP_KEY_<FACTORY>` holds what industry uses to *read* that
/// factory, and one variable cannot both open this server and read a factory
/// through it. `mcp_caller_key_env` is the name that is taken.
#[test]
fn mcp_refuses_a_key_env_that_holds_a_key_of_the_server() {
    let repo = Repo::new();
    repo.factories();
    for var in [
        &settings::mcp_key_env("acme-web"),
        &settings::mcp_key_env("acme-api"),
        // A name of the same shape as a factory's, though no factory has it.
        "INDUSTRY_MCP_KEY_CALLER",
        "INDUSTRY_MCP_KEY_MCP",
    ] {
        repo.industry(&format!(
            "{INDUSTRY}\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"{var}\"\nfactories = [\"acme-web\"]\n"
        ));
        refused(&repo, "mcp key_env");
    }
    // The name the server asks for is an `INDUSTRY_` variable, is not one of
    // those, and loads.
    assert!(settings::is_industry_env(&settings::mcp_caller_key_env()));
    assert!(!settings::is_mcp_key_env(&settings::mcp_caller_key_env()));
    repo.industry(&format!(
        "{INDUSTRY}\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = {:?}\nfactories = [\"acme-web\"]\n",
        settings::mcp_caller_key_env()
    ));
    let s = repo.load().unwrap();
    assert_eq!(s.mcp.unwrap().key_env, settings::mcp_caller_key_env());
}

/// The rule asks industry's own names, not a shape (#1196): the concierge's
/// key for a factory's MCP server, a factory's gateway key, millwright's, any
/// other caller of the gateway and a model server's token each hold a key
/// with another use, and the caller's key must be one of its own. The words
/// name the variable that is taken.
#[test]
fn mcp_refuses_a_key_env_that_holds_any_other_key() {
    let repo = Repo::new();
    repo.factories();
    for var in [
        settings::concierge_mcp_key_env("acme-web"),
        settings::gateway_key_env("acme-web"),
        settings::gateway_key_env(settings::MILLWRIGHT),
        settings::gateway_key_env(settings::CONCIERGE),
        settings::developer_key_env("alice"),
        "INDUSTRY_GATEWAY_KEY_SOMEONE".to_owned(),
        settings::sender_key_env("obeya"),
        settings::GITHUB_APP_KEY.to_owned(),
        settings::WIZARD_KEY.to_owned(),
    ] {
        repo.industry(&format!(
            "{INDUSTRY}\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"{var}\"\nfactories = [\"acme-web\"]\n"
        ));
        refused(&repo, &format!("mcp key_env \"{var}\" holds"));
        refused(&repo, &settings::mcp_caller_key_env());
    }
    // A model server's token, by the pool that names it.
    let pools = INDUSTRY.replace(
        "[pool.main]\nceiling = 4\n",
        "[pool.main]\nceiling = 4\nservers = [{ url = \"https://llm.example/v1\", token_env = \"INDUSTRY_MODEL_TOKEN_MAIN\" }]\n",
    );
    repo.industry(&format!(
        "{pools}\n[gateway]\nlisten = \"192.0.2.1:8480\"\nurl = \"http://192.0.2.1:8480\"\n\
         \n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"INDUSTRY_MODEL_TOKEN_MAIN\"\nfactories = [\"acme-web\"]\n"
    ));
    refused(&repo, "a model server's token");
}

/// A name `industry upgrade` unsets would lose its value on the next
/// upgrade, so the caller's key may not live there.
#[test]
fn mcp_refuses_a_key_env_the_upgrade_unsets() {
    let repo = Repo::new();
    repo.factories();
    for var in ["INDUSTRY_WORKSHOP_APP_KEY", "INDUSTRY_MILLWRIGHT_TOKEN"] {
        repo.industry(&format!(
            "{INDUSTRY}\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = \"{var}\"\nfactories = [\"acme-web\"]\n"
        ));
        refused(
            &repo,
            &format!("mcp key_env \"{var}\" holds a name industry upgrade unsets"),
        );
    }
}

/// The key is a secret, so the section holds a variable name and nothing
/// else: a name of a factory's variable would push it to a factory.
#[test]
fn mcp_refuses_a_key_env_that_is_not_industry_s() {
    let repo = Repo::new();
    repo.factories();
    for var in ["\"TEHAS_MCP_KEY\"", "\"industry_mcp_key\"", "\"INDUSTRY_\""] {
        repo.industry(&format!(
            "{INDUSTRY}\n[mcp]\nlisten = \"127.0.0.1:8492\"\nkey_env = {var}\nfactories = [\"acme-web\"]\n"
        ));
        refused(&repo, "mcp key_env");
    }
}

/// The fail-closed arm: a missing key is a problem, not a section that loads
/// as `None`.
#[test]
fn mcp_refuses_a_missing_key() {
    let repo = Repo::new();
    repo.factories();
    repo.industry(&format!("{INDUSTRY}\n[mcp]\nlisten = \"127.0.0.1:8492\"\n"));
    refused(&repo, "[mcp] needs key_env");
    repo.industry(&format!(
        "{INDUSTRY}\n[mcp]\nkey_env = \"INDUSTRY_GATEWAY_KEY_MCP_CALLER\"\nfactories = [\"acme-web\"]\n"
    ));
    refused(&repo, "[mcp] needs listen");
}

/// `deny_unknown_fields`: a key the section does not have is refused, and is
/// the only thing the file is wrong about.
#[test]
fn mcp_refuses_an_unknown_field() {
    let repo = Repo::new();
    repo.factories();
    repo.industry(&format!("{INDUSTRY}{MCP}port = 8492\n"));
    let problems = repo.load().unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:#?}");
    assert!(
        problems[0].contains("unknown field `port`"),
        "{problems:#?}"
    );
}

/// Every problem of the section is listed at once, as every other section's
/// are, so one run of `industry settings check` says all of it.
#[test]
fn mcp_problems_are_all_listed() {
    let repo = Repo::new();
    repo.factory("acme-web");
    repo.industry(&format!(
        "{INDUSTRY}\n[mcp]\nlisten = \"nowhere\"\nkey_env = \"TEHAS_MCP_KEY\"\nfactories = [\"acme-web\", \"nowhere\"]\n"
    ));
    let problems = repo.load().unwrap_err();
    for says in ["mcp listen", "mcp key_env", "mcp factory \"nowhere\""] {
        assert!(
            problems.iter().any(|p| p.contains(says)),
            "{says:?} not in {problems:#?}"
        );
    }
}

/// The path on the way to the load: a section is a table of the file, so a
/// `[mcp]` written twice is a parse error and nothing else is read.
#[test]
fn a_second_mcp_section_is_a_parse_error() {
    let repo = Repo::new();
    repo.factories();
    repo.industry(&format!("{INDUSTRY}{MCP}{MCP}"));
    refused(&repo, "invalid table header");
}

/// Where the load went, and what the field is when the section is there:
/// `Some`, whatever else the file holds.
#[test]
fn loads_from_the_repository_top() {
    let repo = Repo::new();
    repo.factories();
    repo.industry(&format!("{INDUSTRY}{MCP}"));
    fn top_of(r: &Repo) -> &Path {
        &r.0
    }
    assert!(load(top_of(&repo)).unwrap().mcp.is_some());
}
