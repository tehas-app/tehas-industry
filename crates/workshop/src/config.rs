//! What `industry-workshop serve` reads before it starts anything: each
//! factory's part of the settings, and the secrets as files. Anything
//! missing or malformed is refused here (AGENTS rule 2).

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use settings::env_value;

/// What the chat needs of one factory beside `[workshop]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactoryConfig {
    pub name: String,
    pub repo: String,
    pub lanes: u32,
    pub reserved: BTreeSet<u64>,
    pub markers: BTreeSet<String>,
    pub mcp_url: String,
}

/// `MW_RESERVED` expanded, as the skill reads it: one parser for the chat
/// and `industry-millwright reserved`.
pub use settings::reserved;

/// One factory's settings for the chat, from its `instance.env` and
/// `millwright.env`, with every problem listed. The MCP URL is
/// `MW_MCP_URL` from `millwright.env` when it sets one, else the factory's
/// dashboard name, where tehas serves `/mcp`. That name is plain http: the
/// host's Caddy file (`host/names.rs`) has `auto_https off` and nothing on 443.
pub fn factory_config(
    name: &str,
    instance_env: &str,
    millwright_env: &str,
    lanes: u32,
) -> Result<FactoryConfig, Vec<String>> {
    let mut problems = Vec::new();
    let repo = env_value(instance_env, "TEHAS_REPO").unwrap_or_default();
    if !settings::is_repo(&repo) {
        problems.push(format!(
            "instance.env: TEHAS_REPO {repo:?} is not owner/name"
        ));
    }
    let markers: BTreeSet<String> = env_value(instance_env, "TEHAS_ALLOWED_LABELERS")
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    let reserved = reserved(&env_value(millwright_env, "MW_RESERVED").unwrap_or_default())
        .unwrap_or_else(|e| {
            problems.push(format!("millwright.env: {e}"));
            BTreeSet::new()
        });
    let mcp_url = match (
        env_value(millwright_env, "MW_MCP_URL").filter(|u| !u.is_empty()),
        env_value(instance_env, "TEHAS_DOMAIN").filter(|d| settings::is_domain(d)),
    ) {
        (Some(u), _) => u,
        (None, Some(d)) => format!("http://{d}/mcp"),
        (None, None) => {
            problems.push(
                "no MCP URL: set MW_MCP_URL in millwright.env or TEHAS_DOMAIN in instance.env"
                    .to_owned(),
            );
            String::new()
        }
    };
    if lanes == 0 {
        problems.push("its size's concurrency is 0".to_owned());
    }
    if !problems.is_empty() {
        return Err(problems
            .into_iter()
            .map(|p| format!("factories/{name}/{p}"))
            .collect());
    }
    Ok(FactoryConfig {
        name: name.to_owned(),
        repo,
        lanes,
        reserved,
        markers,
        mcp_url,
    })
}

/// Where a command on this machine reaches a server listening on `listen`.
pub fn loopback(listen: SocketAddr) -> SocketAddr {
    match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), listen.port())
        }
        IpAddr::V6(ip) if ip.is_unspecified() => {
            SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), listen.port())
        }
        _ => listen,
    }
}

/// A secret from its file: readable by its owner only, and not empty. The
/// error names the file, never what is in it.
pub fn secret(path: &Path) -> Result<String, String> {
    let at = path.display();
    let meta = std::fs::metadata(path).map_err(|e| format!("{at}: {e}"))?;
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(format!("{at}: a secret's file must be mode 600"));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{at}: {e}"))?;
    let value = text.trim();
    if value.is_empty() {
        return Err(format!("{at}: empty"));
    }
    Ok(value.to_owned())
}

/// The app's ID, found as every command finds it: `[github] app_id`, else
/// the old `INDUSTRY_GITHUB_APP_ID`, which `industry workshop create` puts
/// in `secrets` beside the key while the settings have no `[github]`.
/// Without either it is [`settings::NO_GITHUB`]. Load has already said that
/// the old ID stands in.
pub fn app_id(s: &settings::Settings, secrets: &Path) -> Result<u64, String> {
    if let Some(g) = s.github {
        return Ok(g.app_id);
    }
    let file = secrets.join(settings::GITHUB_APP_ID);
    if std::fs::symlink_metadata(&file).is_err() {
        return Err(settings::NO_GITHUB.to_owned());
    }
    let text = secret(&file)?;
    text.parse::<u64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| format!("{}: not an app ID", file.display()))
}

/// The file in `secrets` the app's key is in: [`settings::GITHUB_APP_KEY`],
/// else the workshop's old name when only that one is there, which is said
/// once (`warn`). With neither, the new name, so what is missing is named
/// as it should be set.
pub fn app_key_file(secrets: &Path, warn: impl FnOnce(&str)) -> &'static str {
    let here = |n: &str| std::fs::symlink_metadata(secrets.join(n)).is_ok();
    if !here(settings::GITHUB_APP_KEY) && here(settings::WORKSHOP_APP_KEY) {
        warn(&format!(
            "{} is no longer used: industry acts as the app in [github]; read as {}",
            settings::WORKSHOP_APP_KEY,
            settings::GITHUB_APP_KEY
        ));
        return settings::WORKSHOP_APP_KEY;
    }
    settings::GITHUB_APP_KEY
}

/// Each sender's key from `secrets`, by the sender's name. A sender with
/// no file, or with a file anyone but its owner can read, stops the start
/// as a missing setting does (AGENTS rule 2). Each problem names the file,
/// never what is in it.
pub fn sender_keys<'a>(
    secrets: &Path,
    senders: impl IntoIterator<Item = &'a String>,
) -> Result<BTreeMap<String, String>, Vec<String>> {
    let mut keys = BTreeMap::new();
    let mut problems = Vec::new();
    for name in senders {
        match secret(&secrets.join(settings::sender_key_env(name))) {
            Ok(k) => {
                keys.insert(name.clone(), k);
            }
            Err(e) => problems.push(format!("workshop sender {name:?}: {e}")),
        }
    }
    if problems.is_empty() {
        Ok(keys)
    } else {
        Err(problems)
    }
}
