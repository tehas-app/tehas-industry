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

/// The largest range `MW_RESERVED` may hold, as the skill's `mw-env.sh`
/// allows: a typo should fail, not reserve millions.
const RANGE_MAX: u64 = 10_000;

fn number(w: &str) -> Option<u64> {
    let ok =
        (1..=9).contains(&w.len()) && !w.starts_with('0') && w.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| w.parse().ok()).flatten()
}

/// `MW_RESERVED` expanded: numbers and ranges `a-b`, space separated, read
/// as the skill's `mw_reserved_expand` reads them.
pub fn reserved(words: &str) -> Result<BTreeSet<u64>, String> {
    let mut out = BTreeSet::new();
    for w in words.split_whitespace() {
        if let Some(n) = number(w) {
            out.insert(n);
            continue;
        }
        let range = w
            .split_once('-')
            .and_then(|(a, b)| Some((number(a)?, number(b)?)))
            .filter(|(a, b)| a <= b && b - a < RANGE_MAX);
        match range {
            Some((a, b)) => out.extend(a..=b),
            None => return Err(format!("MW_RESERVED: {w:?} is not a number or a range a-b")),
        }
    }
    Ok(out)
}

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
    login: &str,
) -> Result<FactoryConfig, Vec<String>> {
    let mut problems = Vec::new();
    let repo = env_value(instance_env, "TEHAS_REPO").unwrap_or_default();
    if !settings::is_repo(&repo) {
        problems.push(format!(
            "instance.env: TEHAS_REPO {repo:?} is not owner/name"
        ));
    }
    let mut markers: BTreeSet<String> = env_value(instance_env, "TEHAS_ALLOWED_LABELERS")
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    markers.insert(login.to_owned());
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
