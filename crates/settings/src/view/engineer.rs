//! What the industrial engineer reads of the settings (spec
//! `2026-11-09-cycle-scoring.md`, "Settings"): `[engineer]`, the gateway
//! its model calls go through, the app it reads pull requests as, and each
//! factory it scores.

use std::path::{Path, PathBuf};

use crate::{FactoryGithub, Github, Settings};

/// What a reader of the engineer's settings says without `[engineer]`.
pub const NO_ENGINEER: &str = "industry.toml: no [engineer]; nothing is scored";

/// The tokens scoring may spend in a UTC day when `[engineer.limits]` sets
/// none.
const TOKENS_PER_DAY_DEFAULT: u64 = 2_000_000;

/// `[engineer]` in industry.toml, as loaded. Crate-private: only the
/// loader and [`Engineer::of`] name it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Section {
    /// The model that labels a cycle against a rubric.
    pub score_model: String,
    /// The model that checks the evidence of a label; never `score_model`.
    pub check_model: String,
    pub pool: String,
    /// The factories it scores, each one of `factories/`. Every factory
    /// when the section names none.
    pub factories: Vec<String>,
    pub limits: Limits,
}

/// What scoring may spend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// The tokens scoring may spend in a UTC day, both models together.
    pub tokens_per_day: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            tokens_per_day: TOKENS_PER_DAY_DEFAULT,
        }
    }
}

/// One factory the engineer scores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Factory {
    pub name: String,
    /// Its tehas instance directory, which holds its `instance.env` and
    /// `millwright.env`.
    pub dir: PathBuf,
    /// `TEHAS_REPO`, `owner/name`.
    pub repo: String,
    /// `TEHAS_DOMAIN`, when it sets one.
    pub domain: Option<String>,
    /// The login its cycles open pull requests as when it has an app of its
    /// own; none when it acts as industry's.
    pub login: Option<String>,
}

/// The engineer's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Engineer {
    pub score_model: String,
    pub check_model: String,
    /// The gateway pool of its model calls.
    pub pool: String,
    pub limits: Limits,
    /// The factories it scores, in the order `[engineer]` names them.
    pub factories: Vec<Factory>,
    /// The gateway as the engineer reaches it, without the pool.
    pub gateway: String,
    /// `[github]`, when industry.toml has it.
    github: Option<Github>,
}

impl Engineer {
    /// The engineer's settings in `s`, or why nothing is scored: no
    /// `[engineer]`, no `[workshop]` or `[gateway]` beside it, or a factory
    /// it names that `s` does not hold. Load refuses the last three, so they
    /// come only from settings made by hand.
    pub fn of(s: &Settings) -> Result<Engineer, String> {
        let Some(e) = &s.engineer else {
            return Err(NO_ENGINEER.to_owned());
        };
        if s.workshop.is_none() {
            return Err("industry.toml: [engineer] needs a [workshop]".to_owned());
        }
        let Some(gateway) = &s.gateway else {
            return Err("industry.toml: [engineer] needs a [gateway]".to_owned());
        };
        let factories = e
            .factories
            .iter()
            .map(|name| {
                let f = s
                    .factories
                    .get(name)
                    .ok_or_else(|| format!("factories/{name}: missing"))?;
                Ok(Factory {
                    name: name.clone(),
                    dir: f.dir.clone(),
                    repo: f.repo.clone(),
                    domain: f.domain.clone(),
                    login: f.app.as_ref().map(FactoryGithub::login),
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Engineer {
            score_model: e.score_model.clone(),
            check_model: e.check_model.clone(),
            pool: e.pool.clone(),
            limits: e.limits,
            factories,
            gateway: gateway.url.clone(),
            github: s.github,
        })
    }

    /// The ID of the app the engineer acts as, found as every command finds
    /// it: see [`app_id_in`](crate::app_id_in).
    pub fn app_id(
        &self,
        secrets: &Path,
        secret: impl FnOnce(&Path) -> Result<String, String>,
    ) -> Result<u64, String> {
        crate::app_id_of(self.github, secrets, secret)
    }
}
