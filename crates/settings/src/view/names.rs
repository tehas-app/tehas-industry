//! What service-containers reads of the settings for its names: the sites
//! Caddy serves besides the factories' wildcards (its `names` module), one
//! list for every writer of the Caddyfile, built from `[workshop]`,
//! `[wizard]`, `[annex.obeya]`, `[gateway]` and the developers.
//! Callers build it with [`Sites::of`].
//!
//! The names of the sites (`CHAT_NAME`, `GATEWAY_NAME`, `WIZARD_NAME` and
//! the like) stay at the crate's root: the loader refuses a project or a
//! developer that takes one.

use std::net::Ipv4Addr;

use super::obeya::Obeya;
use crate::bridge::{obeya_address, wizard_address};
use crate::{Settings, Wizard, Workshop};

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

/// What the names need of Obeya's `[annex.obeya]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObeyaNames {
    /// The container's fixed address on the bridge.
    pub address: Ipv4Addr,
    /// The port of `[annex.obeya] listen`, in Obeya's container.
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
    /// The gateway's `[gateway] listen`, for its tailnet name: only when the
    /// settings name a person and run a gateway.
    pub gateway: Option<std::net::SocketAddr>,
    pub wizard: Option<WizardNames>,
    pub obeya: Option<ObeyaNames>,
    /// The annexes of the registry the settings register with a release,
    /// in the registry's order: each has a view site,
    /// `<annex>-view.<suffix>` ([`super::annex::VIEW_LABEL`]), where the
    /// workshop serves its embedded plugin files (#2528).
    pub annex_views: Vec<String>,
}

impl Sites {
    /// The sites the settings `s` name, on the bridge at `bridge`. One list
    /// for every writer of the Caddyfile, so none drops a site another wrote.
    pub fn of(s: &Settings, bridge: Ipv4Addr) -> Self {
        Self {
            chat: s.workshop.as_ref().map(WorkshopNames::from),
            gateway: gateway_site(s),
            wizard: s.wizard.as_ref().map(|w| WizardNames::new(w, bridge)),
            obeya: Obeya::of(s).map(|o| ObeyaNames::new(&o, bridge)),
            annex_views: super::annex::REGISTRY
                .iter()
                .filter(|a| {
                    super::annex::registered(s, a.name).is_some_and(|r| r.release.is_some())
                })
                .map(|a| a.name.to_owned())
                .collect(),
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
