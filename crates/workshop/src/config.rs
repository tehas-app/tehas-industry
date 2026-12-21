//! What `industry-workshop serve` reads before it starts anything: each
//! factory's part of the settings, and the secrets as files. Anything
//! missing or malformed is refused here (AGENTS rule 2).

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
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
    /// `MW_BACKLOG` and `MW_COMPONENTS` as they are written, where they are
    /// set: the verb that reads them judges them.
    pub backlog: Option<String>,
    pub components: Option<String>,
}

/// `MW_RESERVED` expanded, as the skill reads it: one parser for the chat
/// and `industry-millwright reserved`.
pub use settings::reserved;

/// One factory's settings for the chat, from its `instance.env` and
/// `millwright.env`, with every problem listed. The MCP URL is
/// [`settings::factory_mcp_url`]: `MW_MCP_URL` from `millwright.env` when it
/// sets one, else the factory's dashboard name, where tehas serves `/mcp`.
/// That name is plain http: the host's Caddy file
/// (`service_containers::names`) has `auto_https off` and nothing on 443. It
/// is a local name, on the bridge (`net::safe_hosts`).
pub fn factory_config(
    name: &str,
    instance_env: &str,
    millwright_env: &str,
    lanes: u32,
) -> Result<FactoryConfig, Vec<String>> {
    let mut problems = Vec::new();
    let repo = env_value(instance_env, "TEHAS_REPO").unwrap_or_default();
    if !queue::login::is_repo(&repo) {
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
    let domain = env_value(instance_env, "TEHAS_DOMAIN");
    let mcp_url = match settings::factory_mcp_url(millwright_env, domain.as_deref()) {
        Some(u) => {
            // The factory's MCP key goes there. A name is judged where the
            // connection is made: `net` sends plain http only to a local
            // address.
            if let Some(p) = net::safe_hosts::problem(&u, net::safe_hosts::Names::AtConnect) {
                problems.push(format!("the MCP URL: {p}"));
            }
            u
        }
        None => {
            problems.push(
                "no MCP URL: set MW_MCP_URL in millwright.env or TEHAS_DOMAIN in instance.env"
                    .to_owned(),
            );
            String::new()
        }
    };
    let set = |name: &str| env_value(millwright_env, name).filter(|v| !v.trim().is_empty());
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
        backlog: set("MW_BACKLOG"),
        components: set("MW_COMPONENTS"),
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

/// A secret from its file: readable by its owner only, and not empty.
pub use settings::secrets::secret;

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

/// Obeya's part of the boot (#2263): its key, read from the annex's own
/// file in `secrets` and from no other, the access the workshop's own asks
/// of Obeya go with, and the door's key table with the entry's grants. The one value goes to both,
/// so a 2.0 key file left beside the annex's own changes neither what the
/// door admits nor what the asks send.
pub struct ObeyaBoot {
    /// The key as read, whether or not the annex is on, for the
    /// known-values guard.
    pub key: Option<String>,
    /// With `[annex.obeya]` set, its key read and the bridge known.
    pub access: Option<workshop_sync::obeya::ObeyaAccess>,
    /// Obeya's entry, its key and its grants, when `access` is there;
    /// else empty.
    pub keys: workshop_sync::obeya::AnnexKeys,
}

/// [`ObeyaBoot`] for the settings `s` and the secrets in `secrets`. With
/// `[annex.obeya]` set and no key or no bridge, `problems` names why (the
/// key's sentence names the one file read, never its value) and there is
/// no access.
pub fn obeya_boot(s: &settings::Settings, secrets: &Path, problems: &mut Vec<String>) -> ObeyaBoot {
    let fresh = settings::view::annex::key_env(settings::view::annex::NAME);
    let key = secret(&secrets.join(&fresh)).ok();
    let access = settings::view::Obeya::of(s).and_then(|o| {
        let door = settings::bridge::obeya_door(s)
            .map_err(|e| {
                problems.push(format!(
                    "{}: Obeya's address on the bridge: {e}",
                    settings::view::annex::section(settings::view::annex::NAME, None)
                ))
            })
            .ok();
        if key.is_none() {
            problems.push(format!(
                "{fresh}: the annex needs its key in {}",
                secrets.display()
            ));
        }
        let sent = key.clone()?;
        Some(
            workshop_sync::obeya::ObeyaAccess::new(o.section.url, sent)
                .with_door(door?)
                .with_factories(o.factories),
        )
    });
    // The entry's grants go with its key: the door asks them of every
    // route but the key's own (#2271).
    let grants = settings::view::annex::registered(s, settings::view::annex::NAME)
        .map(|a| workshop_sync::obeya::Grants::of_words(&a.grants))
        .unwrap_or_default();
    let keys = match (&access, &key) {
        (Some(_), Some(k)) => workshop_sync::obeya::AnnexKeys::new()
            .with_key(settings::view::annex::NAME.to_owned(), k.clone())
            .with_grants(settings::view::annex::NAME.to_owned(), grants),
        _ => workshop_sync::obeya::AnnexKeys::new(),
    };
    ObeyaBoot { key, access, keys }
}
