//! Which repositories a patrol may scan (spec, "Settings"): those named in
//! `[patrol] targets`, and a factory's product only when its own
//! `[patrol] product = true` allows it. Pure: the settings are loaded
//! outside.

use std::path::PathBuf;

use settings::{Patrol, Settings};

/// What every patrol command says without `[patrol]`.
pub const NO_PATROL: &str = "no [patrol] in industry.toml";

/// The `[patrol]` section, or why every patrol command stops.
pub fn patrol(s: &Settings) -> Result<&Patrol, String> {
    s.patrol.as_ref().ok_or_else(|| NO_PATROL.to_owned())
}

/// Whether `target` may be scanned, or why not.
pub fn check(s: &Settings, target: &str) -> Result<(), String> {
    let p = patrol(s)?;
    if !p.targets.iter().any(|t| t == target) {
        return Err(format!(
            "{target} is not in [patrol] targets in industry.toml"
        ));
    }
    // A factory's product waits for the trial and the owner's approval
    // (spec, "The targets and their lockfiles"); settings holds the rule.
    if s.patrolled().is_some_and(|t| t.iter().any(|t| t == target)) {
        return Ok(());
    }
    if let Some(f) = s
        .factories
        .values()
        .find(|f| f.repo == target && !f.patrol_product)
    {
        return Err(format!(
            "{target} is factory {}'s product; it is patrolled only once factories/{}/factory.toml says [patrol] product = true",
            f.name, f.name
        ));
    }
    Err(format!("{target} may not be patrolled"))
}

/// The targets a patrol may scan now ([`Settings::patrolled`]), or why
/// every patrol command stops.
pub fn patrolled(s: &Settings) -> Result<Vec<String>, String> {
    patrol(s)?;
    Ok(s.patrolled().unwrap_or_default())
}

/// The Rust toolchain a patrol builds with, `[patrol] toolchain`: none
/// without `[patrol]` or the key. The one answer, for the crate fetch and
/// for the scan's options.
pub fn toolchain(s: &Settings) -> Option<PathBuf> {
    s.patrol.as_ref().and_then(|p| p.toolchain.clone())
}
