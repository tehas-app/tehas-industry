//! `industry remanufacture count <factory>` (issue #658, part 1): the
//! inventory of a factory's product, from a local clone, read only.

use std::path::Path;

use remanufacture::read::{Product, Stop};
use remanufacture::{Report, Rule, Seconds, WINDOW_DAYS};
use settings::Settings;

/// The inventory of `factory`'s product, read from the clone at `clone` and
/// ranked as at `now`. Everything that can be refused is refused before the
/// product is read: a factory the settings do not name, one whose
/// `TEHAS_REPO` does not read, and a clone that is not that repository's or
/// is not whole are [`Stop::Refused`].
pub fn count(s: &Settings, factory: &str, clone: &Path, now: Seconds) -> Result<Report, Stop> {
    let f = s
        .factories
        .get(factory)
        .ok_or_else(|| Stop::Refused(format!("{factory}: no such factory")))?;
    let env = f.dir.join("instance.env");
    let text = std::fs::read_to_string(&env)
        .map_err(|e| Stop::Refused(format!("{}: {e}", env.display())))?;
    let repo = settings::env_value(&text, "TEHAS_REPO")
        .filter(|r| settings::is_repo(r))
        .ok_or_else(|| Stop::Refused(format!("{}: TEHAS_REPO is not owner/name", env.display())))?;
    let product = Product::open(clone, &repo)?;
    let depth = f.remanufacture.depth;
    let modules = product.modules(depth, now - WINDOW_DAYS * 86_400)?;
    Ok(Report {
        factory: factory.to_owned(),
        repo,
        at: product.at,
        depth,
        now,
        modules: remanufacture::rank(&modules, now, Rule::default()),
    })
}
