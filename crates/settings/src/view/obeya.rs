//! What Obeya's two consumers read of the settings: Obeya's container
//! in service-containers (tehas-obeya's spec `2026-11-18-obeya.md`, "How
//! industry runs it") and the workshop, which serves Obeya's calls. That is
//! its section whole, the factories it is on for, the workshop it signs
//! people in through, the gateway its model calls go through, the image its
//! container starts from and the app its releases are read as. The view is
//! named for the annex, since two crates read it.
//!
//! The section is built by the load from Obeya's `[annex.obeya]` entry and
//! its `[annex.obeya.plant]` table (#2263); both are documented with
//! industry.toml, at the crate's root. 2.0's `[obeya]` is read no more.

use std::net::{Ipv4Addr, SocketAddr};

use serde::{Deserialize, Serialize};

use crate::{AdapterApp, Backend, Settings};

// Obeya's name, `obeya.<domain>`, and its container's. No project may take
// it. The name is the annex module's (#2259), and its readers name it
// there. The pin and the limits are the annex module's too (#2260): Obeya's
// `[annex.obeya.release]` and `[annex.obeya.limits]` are an annex's pin
// and limits, as every other annex writes them.
use crate::view::annex::{Limits, Release};

/// Obeya's section, as loaded from its `[annex.obeya]` entry (`url`,
/// `listen`, the limits and the pin) and its `[annex.obeya.plant]` table
/// (`model`, `pool`, `attachments`, `memory`). Industry writes it into
/// Obeya's `config.json` as it is, in the order and under the names 2.0
/// wrote it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub listen: SocketAddr,
    /// How people's browsers reach it: an origin, see
    /// [`is_origin`](crate::is_origin).
    pub url: String,
    pub model: String,
    pub pool: String,
    pub limits: Limits,
    /// Whether a person may attach files to a message.
    #[serde(default)]
    pub attachments: bool,
    #[serde(default)]
    pub memory: Memory,
    /// The release industry installs. Industry's alone: Obeya's
    /// `config.json` never carries it, so it is never serialized.
    #[serde(default, skip_serializing)]
    pub release: Option<Release>,
}

/// Where Obeya keeps each person's memory: its own store, or vipune with a
/// store root per person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Memory {
    #[default]
    Local,
    Vipune,
}

/// What Obeya reads of `[workshop]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workshop {
    /// `[workshop] url`, the landing site Obeya signs people in through,
    /// when set.
    pub url: Option<String>,
    /// The port of `[workshop] listen`, in the workshop's container.
    pub port: u16,
}

/// What Obeya reads of `[gateway]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gateway {
    /// `[gateway] url`, where its model calls go.
    pub url: String,
    /// `[gateway] listen`, the factories' bridge's address.
    listen: SocketAddr,
}

/// Obeya's settings.
///
/// The workshop and the gateway are optional here, though load refuses
/// `[annex.obeya]` without either: what needs them says so, as before the view,
/// so settings made by hand meet the same refusals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obeya {
    /// Its section, from `[annex.obeya]`.
    pub section: Section,
    /// The factories Obeya is on for, by name.
    pub factories: Vec<String>,
    pub workshop: Option<Workshop>,
    pub gateway: Option<Gateway>,
    /// `[backend] image`, the Incus image its container starts from.
    pub image: String,
    /// `[adapter]`, when industry.toml has it.
    github: Option<AdapterApp>,
}

impl Obeya {
    /// Obeya's settings in `s`, or none when it has no `[annex.obeya]`. Whether it
    /// has one alone is [`Settings::obeya_on`].
    pub fn of(s: &Settings) -> Option<Obeya> {
        let section = s.obeya.clone()?;
        let Backend::Incus { image, .. } = &s.backend;
        Some(Obeya {
            section,
            factories: s.factories.keys().filter(|f| s.obeya(f)).cloned().collect(),
            workshop: s.workshop.as_ref().map(|w| Workshop {
                url: w.url.clone(),
                port: w.listen.port(),
            }),
            gateway: s.gateway.as_ref().map(|g| Gateway {
                url: g.url.clone(),
                listen: g.listen,
            }),
            image: image.clone(),
            github: s.github,
        })
    }

    /// The factories' bridge, as [`bridge::bridge`](crate::bridge::bridge)
    /// finds it.
    pub fn bridge(&self) -> Result<Ipv4Addr, String> {
        crate::bridge::bridge_at(self.gateway.as_ref().map(|g| g.listen)).map(|(ip, _)| ip)
    }

    /// The ID of the app industry acts as, found as
    /// [`app_id`](crate::app_id) finds it.
    pub fn app_id(&self) -> Result<u64, String> {
        crate::adapter_app_id(self.github)
    }
}
