//! The gateway's settings: a TOML file with no secret in it, and the
//! secrets it names, read from the environment. Anything missing or
//! malformed stops the gateway before it listens (AGENTS.md rule 2). A pool
//! with no servers is neither: a fresh industry starts that way, and calls to
//! it are refused until the servers are filled in. Nor is a caller whose key
//! is missing, cannot be one or is another caller's too: it is left out, no
//! request gets in as it, and the others are served (#3318, #3363).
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
//! [[caller]]                 # a factory or millwright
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
//! `http://` only to a local address (`net::safe_hosts`): an address is
//! checked here, and a name where the gateway connects. A server with no
//! token is sent no key, so it is taken in plain http to any host.

use std::collections::{BTreeMap, HashMap};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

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
}

#[derive(Debug)]
pub struct Config {
    pub listen: SocketAddr,
    pub records: PathBuf,
    pub pools: BTreeMap<String, Pool>,
    /// By the SHA-256 of the key, so a lookup takes the same time whatever
    /// part of a wrong key matches.
    callers: HashMap<[u8; 32], Caller>,
    /// The callers with no usable key of their own, each with why. Without a
    /// key in `callers` no request gets in as one of them.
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
    /// The project a person's calls count toward. None for a factory and
    /// millwright, whose name says it.
    pub project: Option<String>,
    pub pool: String,
}

/// A value that never prints: redact's.
pub use redact::Secret;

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
    /// `INDUSTRY_GATEWAY_KEY_MILLWRIGHT`, and each person of the settings.
    ///
    /// Any caller's key may wait: the settings may name a factory or a person
    /// before the key is made.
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
                        }),
                )
                .chain(settings.developers.values().map(|d| CallerFile {
                    name: d.name.clone(),
                    project: Some(d.project.clone()),
                    pool: d.pool.clone(),
                    key_env: settings::developer_key_env(&d.name),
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
                if !net::safe_hosts::is_server_url(&url) {
                    return Err(format!(
                        "pool {}: server {:?} is not an http(s) URL without a query or a user",
                        p.name, s.url
                    ));
                }
                // hyper refuses such a URL when it builds the call, so
                // every forwarded request would answer the 400 backstop
                // in the proxy: refuse it here, where the why is said.
                if url.parse::<hyper::Uri>().is_err() {
                    return Err(format!(
                        "pool {}: server {:?} is not a URL a request can be made with",
                        p.name, s.url
                    ));
                }
                // The token goes there: https, or plain http to a local
                // address, which the connector checks again for a name.
                if s.token_env.is_some()
                    && let Some(why) =
                        net::safe_hosts::problem(&url, net::safe_hosts::Names::AtConnect)
                {
                    return Err(format!("pool {}: server {why}", p.name));
                }
                let token = match &s.token_env {
                    Some(var) => Some(Secret::new(secret(var, &format!("pool {}", p.name))?)),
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

        let mut keyed: Vec<([u8; 32], Caller)> = Vec::new();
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
            let (who, var) = (format!("caller {}", c.name), &c.key_env);
            if !is_env_name(var) {
                return Err(format!("{who}: {var:?} is not a variable name"));
            }
            let key = env(var).ok_or_else(|| "is not set".to_owned());
            let key = key.and_then(|k| settings::gateway_key_fault(&k).map_or(Ok(digest(&k)), Err));
            let key = match key {
                Ok(key) => key,
                Err(why) => {
                    left_out.push(format!("{who}: {var} {why}"));
                    continue;
                }
            };
            let caller = Caller {
                name: c.name.clone(),
                project: c.project,
                pool: c.pool,
            };
            keyed.push((key, caller));
        }
        // Whose a key is that callers share cannot be told: none of them has it.
        let mut callers = HashMap::new();
        for (key, caller) in &keyed {
            let twins = keyed.iter().filter(|(k, c)| k == key && c != caller);
            let twins: Vec<_> = twins
                .map(|(_, c)| format!("of caller {}", c.name))
                .collect();
            if twins.is_empty() {
                callers.insert(*key, caller.clone());
            } else {
                let (name, twins) = (&caller.name, twins.join(" and "));
                left_out.push(format!("caller {name}: its key is also that {twins}"));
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

    /// Whether callers were left out and none is there to serve.
    pub fn serves_nobody(&self) -> bool {
        self.callers.is_empty() && !self.left_out.is_empty()
    }

    /// Who a key belongs to.
    pub fn caller(&self, key: &str) -> Option<&Caller> {
        self.callers.get(&digest(key))
    }
}
