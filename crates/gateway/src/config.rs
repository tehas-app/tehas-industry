//! The gateway's settings: a TOML file with no secret in it, and the
//! secrets it names, read from the environment. Anything missing or
//! malformed stops the gateway before it listens (AGENTS.md rule 2). A pool
//! with no servers is neither: a fresh industry starts that way, and calls to
//! it are refused until the servers are filled in.
//!
//! ```toml
//! listen = "127.0.0.1:8480"
//! records = "/var/lib/industry/gateway/records.jsonl"
//!
//! [[pool]]
//! name = "main"
//! servers = [
//!   { url = "https://llm.example/v1", token_env = "INDUSTRY_MODEL_TOKEN_MAIN" },
//!   { url = "http://192.0.2.7:8080/v1", token_env = "INDUSTRY_MODEL_TOKEN_LAN" },
//! ]
//!
//! [[caller]]                 # a factory, millwright or the concierge
//! name = "acme-web"
//! pool = "main"
//! key_env = "INDUSTRY_GATEWAY_KEY_ACME_WEB"
//!
//! [[caller]]                 # a person on their own machine
//! name = "alice"
//! project = "acme-web"       # what they use counts toward it
//! pool = "main"
//! key_env = "INDUSTRY_GATEWAY_KEY_DEV_ALICE"
//! ```
//!
//! A server's token goes over `https://` to any host and over plain
//! `http://` only to a local address (`settings::safe_hosts`): an address is
//! checked here, and a name where the gateway connects. A server with no
//! token is sent no key, so it is taken in plain http to any host.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// A caller's key is at least this long, so it cannot be guessed.
pub const KEY_MIN: usize = settings::GATEWAY_KEY_MIN;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    listen: String,
    records: PathBuf,
    #[serde(rename = "pool")]
    pools: Vec<PoolFile>,
    #[serde(rename = "caller", default)]
    callers: Vec<CallerFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PoolFile {
    name: String,
    servers: Vec<ServerFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ServerFile {
    url: String,
    token_env: Option<String>,
    #[serde(default)]
    models: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallerFile {
    name: String,
    #[serde(default)]
    project: Option<String>,
    pool: String,
    key_env: String,
    /// A missing key leaves the caller out instead of stopping the gateway.
    #[serde(skip)]
    may_wait: bool,
}

#[derive(Debug)]
pub struct Config {
    pub listen: SocketAddr,
    pub records: PathBuf,
    pub pools: BTreeMap<String, Pool>,
    /// By the SHA-256 of the key, so a lookup takes the same time whatever
    /// part of a wrong key matches.
    callers: HashMap<[u8; 32], Caller>,
    /// The callers that have no key yet, each with why. Without a key in
    /// `callers` no request gets in as one of them.
    pub left_out: Vec<String>,
}

#[derive(Debug)]
pub struct Pool {
    pub name: String,
    /// In order: the first that can be reached answers.
    pub servers: Vec<Server>,
}

#[derive(Debug)]
pub struct Server {
    /// The base URL, ending in the path the requests go under (`/v1`),
    /// without a trailing slash.
    pub url: String,
    pub token: Option<Secret>,
    /// The models it takes calls for; `None` takes every model.
    pub models: Option<Vec<String>>,
}

impl Server {
    /// Whether a call for `model` may go here. A call whose model is not
    /// known goes to every server, as it did before servers named models.
    pub fn serves(&self, model: Option<&str>) -> bool {
        match (&self.models, model) {
            (Some(list), Some(m)) => list.iter().any(|x| x == m),
            _ => true,
        }
    }
}

impl Pool {
    /// Some server of the pool names the models it takes.
    pub fn routes_by_model(&self) -> bool {
        self.servers.iter().any(|s| s.models.is_some())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caller {
    pub name: String,
    /// The project a person's calls count toward. None for a factory,
    /// millwright and the concierge, whose name says it.
    pub project: Option<String>,
    pub pool: String,
}

/// A value that never prints.
pub struct Secret(String);

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

fn digest(key: &str) -> [u8; 32] {
    Sha256::digest(key.as_bytes()).into()
}

fn is_env_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// A value that can go in a header as it is.
fn is_token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_graphic())
}

/// The variables of `<dir>/industry.env`, the gateway's own secrets when it
/// is given `--secrets`. A file that is not there is refused: no secrets is
/// not the same as secrets that are all unset. So is one with a line the
/// secrets file's grammar does not take (`settings::envfile`).
pub fn secrets_file(dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let path = dir.join("industry.env");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    settings::envfile::checked(&path.display().to_string(), &text).map(settings::envfile::parse)
}

impl Config {
    /// Parse the file's text, reading each secret it names with `env`.
    pub fn parse(text: &str, env: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
        let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
        Config::build(file, env)
    }

    /// The gateway industry's settings describe: `[gateway]`, each pool's
    /// model servers, and as callers the factories that use industry's
    /// models, each with its key in `INDUSTRY_GATEWAY_KEY_<PROJECT>`, and
    /// millwright when industry runs it or the workshop, with
    /// `INDUSTRY_GATEWAY_KEY_MILLWRIGHT`, and the concierge when industry
    /// runs it, with `INDUSTRY_GATEWAY_KEY_CONCIERGE`.
    ///
    /// The concierge alone may wait for its key. `[concierge]` arrives by the
    /// settings pull, and `init` makes the key after it. Until then no
    /// concierge can be running, so a restart in between leaves it out and
    /// does not stop the factories' models. Every other caller's key is
    /// required, and so is a concierge key that is there being a good one.
    pub fn from_settings(
        settings: &settings::Settings,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<Config, String> {
        let g = settings
            .gateway
            .as_ref()
            .ok_or("industry.toml has no [gateway]")?;
        let file = File {
            listen: g.listen.to_string(),
            records: g
                .records
                .clone()
                .ok_or("no records file: give the gateway --records or set [gateway] records")?,
            pools: g
                .servers
                .iter()
                .map(|(name, servers)| PoolFile {
                    name: name.clone(),
                    servers: servers
                        .iter()
                        .map(|s| ServerFile {
                            url: s.url.clone(),
                            token_env: s.token_env.clone(),
                            models: s.models.clone(),
                        })
                        .collect(),
                })
                .collect(),
            callers: settings
                .factories
                .values()
                .filter(|f| !f.has_own_models())
                .map(|f| CallerFile {
                    name: f.name.clone(),
                    project: None,
                    pool: f.pool.clone(),
                    key_env: settings::gateway_key_env(&f.name),
                    may_wait: false,
                })
                // The workshop shares millwright's key, and settings refuse a
                // chat pool unlike millwright's, so either names the pool.
                .chain(
                    settings
                        .millwright
                        .as_ref()
                        .map(|m| &m.pool)
                        .or(settings.workshop.as_ref().map(|c| &c.pool))
                        .map(|pool| CallerFile {
                            name: settings::MILLWRIGHT.to_owned(),
                            project: None,
                            pool: pool.clone(),
                            key_env: settings::gateway_key_env(settings::MILLWRIGHT),
                            may_wait: false,
                        }),
                )
                .chain(settings.concierge.as_ref().map(|c| CallerFile {
                    name: settings::CONCIERGE.to_owned(),
                    project: None,
                    pool: c.pool.clone(),
                    key_env: settings::gateway_key_env(settings::CONCIERGE),
                    may_wait: true,
                }))
                // A person's key is made by `industry developer key`, so
                // one not made yet waits rather than stop the factories.
                .chain(settings.developers.values().map(|d| CallerFile {
                    name: d.name.clone(),
                    project: Some(d.project.clone()),
                    pool: d.pool.clone(),
                    key_env: settings::developer_key_env(&d.name),
                    may_wait: true,
                }))
                .collect(),
        };
        Config::build(file, env)
    }

    fn build(file: File, env: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
        let listen = file
            .listen
            .parse()
            .map_err(|_| format!("listen: {:?} is not an address and port", file.listen))?;

        let secret = |var: &str, what: &str| -> Result<String, String> {
            if !is_env_name(var) {
                return Err(format!("{what}: {var:?} is not a variable name"));
            }
            match env(var) {
                Some(v) if is_token(&v) => Ok(v),
                Some(_) => Err(format!("{what}: {var} is empty or has spaces")),
                None => Err(format!("{what}: {var} is not set")),
            }
        };

        if file.pools.is_empty() {
            return Err("no pool".into());
        }
        let mut pools = BTreeMap::new();
        for p in file.pools {
            if !settings::is_name(&p.name) {
                return Err(format!("pool {:?}: not a name", p.name));
            }
            let mut servers = Vec::new();
            for s in p.servers {
                let url = s.url.trim_end_matches('/').to_owned();
                if !settings::is_server_url(&url) {
                    return Err(format!(
                        "pool {}: server {:?} is not an http(s) URL without a query or a user",
                        p.name, s.url
                    ));
                }
                // The token goes there: https, or plain http to a local
                // address, which the connector checks again for a name.
                if s.token_env.is_some()
                    && let Some(why) =
                        settings::safe_hosts::problem(&url, settings::safe_hosts::Names::AtConnect)
                {
                    return Err(format!("pool {}: server {why}", p.name));
                }
                let token = match &s.token_env {
                    Some(var) => Some(Secret(secret(var, &format!("pool {}", p.name))?)),
                    None => None,
                };
                if s.models.as_ref().is_some_and(|m| m.is_empty()) {
                    return Err(format!(
                        "pool {}: server {:?} has models = [] and takes no call",
                        p.name, s.url
                    ));
                }
                servers.push(Server {
                    url,
                    token,
                    models: s.models,
                });
            }
            let name = p.name.clone();
            if pools.insert(name.clone(), Pool { name, servers }).is_some() {
                return Err(format!("pool {}: twice", p.name));
            }
        }

        let mut callers = HashMap::new();
        let mut names = std::collections::BTreeSet::new();
        let mut left_out = Vec::new();
        for c in file.callers {
            if !settings::is_name(&c.name) {
                return Err(format!("caller {:?}: not a name", c.name));
            }
            if !names.insert(c.name.clone()) {
                return Err(format!("caller {}: twice", c.name));
            }
            if !pools.contains_key(&c.pool) {
                return Err(format!("caller {}: no pool {:?}", c.name, c.pool));
            }
            if let Some(p) = &c.project
                && !settings::is_name(p)
            {
                return Err(format!("caller {}: project {p:?} is not a name", c.name));
            }
            if c.may_wait && env(&c.key_env).is_none() {
                left_out.push(format!("caller {}: {} is not set", c.name, c.key_env));
                continue;
            }
            let key = secret(&c.key_env, &format!("caller {}", c.name))?;
            if key.len() < KEY_MIN {
                return Err(format!(
                    "caller {}: {} is shorter than {KEY_MIN} characters",
                    c.name, c.key_env
                ));
            }
            let caller = Caller {
                name: c.name.clone(),
                project: c.project,
                pool: c.pool,
            };
            if callers.insert(digest(&key), caller).is_some() {
                return Err(format!("caller {}: its key is another caller's", c.name));
            }
        }

        Ok(Config {
            listen,
            records: file.records,
            pools,
            callers,
            left_out,
        })
    }

    /// Who a key belongs to.
    pub fn caller(&self, key: &str) -> Option<&Caller> {
        self.callers.get(&digest(key))
    }
}
