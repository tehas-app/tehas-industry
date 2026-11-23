//! What service-containers reads of the settings for its names: the sites
//! Caddy serves besides the factories' wildcards (its `names` module), one
//! list for every writer of the Caddyfile, built from `[workshop]`,
//! `[concierge]`, `[wizard]`, `[obeya]`, `[gateway]` and the developers.
//! Callers build it with [`Sites::of`].
//!
//! The names of the sites (`CHAT_NAME`, `GATEWAY_NAME`, `WIZARD_NAME` and
//! the like) stay at the crate's root: the loader refuses a project or a
//! developer that takes one.

use std::net::Ipv4Addr;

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
    fn new(c: &Concierge, bridge: Ipv4Addr) -> Self {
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
    fn new(o: &Obeya, bridge: Ipv4Addr) -> Self {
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
