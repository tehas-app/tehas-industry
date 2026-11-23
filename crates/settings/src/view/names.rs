//! What service-containers reads of the settings for its names: the sites
//! Caddy serves besides the factories' wildcards (its `names` module), one
//! list for every writer of the Caddyfile, built from `[workshop]`,
//! `[concierge]`, `[wizard]`, `[obeya]`, `[gateway]` and the developers;
//! and the files of the settings repository the workshop's container
//! starts with, which no other crate reads by this list. Plan
//! `2026-11-21-coding-standard-v2.md`, I7 step 16, names both
//! service-containers' names.
//!
//! The names of the sites (`CHAT_NAME`, `GATEWAY_NAME`, `WIZARD_NAME` and
//! the like) stay at the crate's root: the loader refuses a project or a
//! developer that takes one.

use std::net::Ipv4Addr;
use std::path::Path;

use super::obeya::Obeya;
use crate::bridge::{concierge_address, obeya_address, wizard_address};
use crate::{Concierge, Settings, Wizard, Workshop};

/// What the names need of `[workshop]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkshopNames {
    /// The port of `[workshop] listen`, in the workshop's container.
    pub port: u16,
    /// The factories with a session, whose MCP server the workshop reads.
    pub factories: Vec<String>,
    /// Whether each factory has a host site, `<factory>-host`: with
    /// `[workshop] url`, where the sign-in sends people back.
    pub host_sites: bool,
}

impl From<&Workshop> for WorkshopNames {
    fn from(c: &Workshop) -> Self {
        Self {
            port: c.listen.port(),
            factories: c.factories.clone(),
            host_sites: c.url.is_some(),
        }
    }
}

/// What the names need of `[concierge]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConciergeNames {
    /// The container's fixed address on the bridge.
    pub address: Ipv4Addr,
    /// The header the service reads a visitor's address from.
    pub address_header: String,
    /// The port of `[concierge] listen`, in the concierge's container.
    pub port: u16,
    /// The managed factories, whose MCP server the concierge reads here. One
    /// that is not managed is served on a host of its own.
    pub factories: Vec<String>,
}

impl ConciergeNames {
    /// `c`'s names on the bridge at `bridge`.
    pub fn new(c: &Concierge, bridge: Ipv4Addr) -> Self {
        Self {
            address: concierge_address(bridge),
            address_header: c.address_header.clone(),
            port: c.listen.port(),
            factories: c
                .factories
                .iter()
                .filter(|(_, f)| f.managed)
                .map(|(name, _)| name.clone())
                .collect(),
        }
    }
}

/// What the names need of `[wizard]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WizardNames {
    /// The container's fixed address on the bridge.
    pub address: Ipv4Addr,
    /// The port of `[wizard] listen`, in the wizard's container.
    pub port: u16,
}

impl WizardNames {
    /// `w`'s names on the bridge at `bridge`.
    fn new(w: &Wizard, bridge: Ipv4Addr) -> Self {
        Self {
            address: wizard_address(bridge),
            port: w.listen.port(),
        }
    }
}

/// What the names need of `[obeya]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObeyaNames {
    /// The container's fixed address on the bridge.
    pub address: Ipv4Addr,
    /// The port of `[obeya] listen`, in Obeya's container.
    pub port: u16,
}

impl ObeyaNames {
    /// `o`'s names on the bridge at `bridge`.
    pub fn new(o: &Obeya, bridge: Ipv4Addr) -> Self {
        Self {
            address: obeya_address(bridge),
            port: o.section.listen.port(),
        }
    }
}

/// The sites besides the factories' wildcards.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sites {
    pub chat: Option<WorkshopNames>,
    pub concierge: Option<ConciergeNames>,
    /// The gateway's `[gateway] listen`, for its tailnet name: only when the
    /// settings name a person and run a gateway.
    pub gateway: Option<std::net::SocketAddr>,
    pub wizard: Option<WizardNames>,
    pub obeya: Option<ObeyaNames>,
}

impl Sites {
    /// The sites the settings `s` name, on the bridge at `bridge`. One list
    /// for every writer of the Caddyfile, so none drops a site another wrote.
    pub fn of(s: &Settings, bridge: Ipv4Addr) -> Self {
        Self {
            chat: s.workshop.as_ref().map(WorkshopNames::from),
            concierge: s.concierge.as_ref().map(|c| ConciergeNames::new(c, bridge)),
            gateway: gateway_site(s),
            wizard: s.wizard.as_ref().map(|w| WizardNames::new(w, bridge)),
            obeya: Obeya::of(s).map(|o| ObeyaNames::new(&o, bridge)),
        }
    }
}

/// The gateway's address for its tailnet name: there is one only when the
/// settings name a person and run a gateway.
fn gateway_site(s: &Settings) -> Option<std::net::SocketAddr> {
    if s.developers.is_empty() {
        return None;
    }
    s.gateway.as_ref().map(|g| g.listen)
}

/// A factory's files the workshop reads when it starts, and whether the
/// factory may leave each out.
const WORKSHOP_FILES: &[(&str, bool)] = &[
    ("factory.toml", false),
    ("instance.env", false),
    ("millwright.env", true),
];

/// The files of the settings `repo` the workshop reads when it starts, by
/// their path in it: `industry.toml` and, for each of `factories`, the
/// factory's `factory.toml`, `instance.env` and `millwright.env`. A file a
/// factory may leave out is named as missing; one that cannot be read stops
/// the caller.
pub fn workshop_files<'a>(
    repo: &Path,
    factories: impl IntoIterator<Item = (&'a str, &'a Path)>,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let read = |path: &Path, optional: bool| match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if optional && e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    };
    let mut out = Vec::new();
    let industry = read(&repo.join("industry.toml"), false)?.unwrap_or_default();
    out.push(("industry.toml".to_owned(), industry));
    for (name, dir) in factories {
        for (file, optional) in WORKSHOP_FILES {
            let at = format!("factories/{name}/{file}");
            match read(&dir.join(file), *optional)? {
                Some(bytes) => out.push((at, bytes)),
                None => out.push((format!("{at} (none)"), Vec::new())),
            }
        }
    }
    Ok(out)
}
