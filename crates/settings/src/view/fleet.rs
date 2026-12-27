//! The fleet's part of the settings: the industries of `[fleet]`,
//! the factories of each with the release each is set to, and the
//! factories' user on their machines.
//!
//! `[fleet]` in industry.toml names the industries industry-fleet drives,
//! and the factories of each, in one table per industry.
//!
//! ```toml
//! [fleet]
//! [fleet.acme]                 # an industry, by name
//! factories = ["acme-web"]     # each one a project under factories/
//! tag = "v0.10.2"              # optional: the release the rollout moves to
//! ```
//!
//! An industry is a name and nothing more: every factory of this settings
//! tree is under one `factories/`, so there is no directory to check an
//! industry against. Each factory is checked against `factories/`, and a
//! factory is under one industry only, since two rollouts of one factory are
//! what the rollout lock exists to prevent. An industry named twice is a toml
//! error, a table defined twice. Without the section nothing reads it and
//! nothing else changes.

use std::collections::BTreeMap;

use crate::{Backend, Settings};

/// What every fleet command says without `[fleet]`.
const NO_FLEET: &str = "industry.toml: no [fleet]; name the industries industry-fleet drives";

/// One industry of `[fleet]`, as loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Industry {
    /// Its factories, in the order written. Never empty, each a project of
    /// `factories/`, and none under another industry.
    pub factories: Vec<String>,
    /// The release its rollout moves to, when set. A release tag.
    pub tag: Option<String>,
}

/// The fleet, as the settings give it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fleet {
    /// The industries, by name. Never empty.
    pub industries: BTreeMap<String, Industry>,
    /// The tag each factory of an industry is set to in its `factory.toml`,
    /// by factory.
    pub planned: BTreeMap<String, String>,
    /// The factories' user on their machines, `[backend] user`.
    pub user: String,
}

impl Fleet {
    /// The fleet of `s`, or what every fleet command says when
    /// it has no `[fleet]`.
    pub fn of(s: &Settings) -> Result<Fleet, String> {
        let industries = s.fleet.clone().ok_or_else(|| NO_FLEET.to_owned())?;
        let planned = industries
            .values()
            .flat_map(|i| &i.factories)
            .filter_map(|f| Some((f.clone(), s.factories.get(f)?.tag.clone())))
            .collect();
        let Backend::Incus { user, .. } = &s.backend;
        Ok(Fleet {
            industries,
            planned,
            user: user.clone(),
        })
    }
}
