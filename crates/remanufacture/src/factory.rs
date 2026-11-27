//! `industry remanufacture count <factory>` (issue #658, part 1): the
//! inventory of a factory's product, from a local clone, read only.
//!
//! `industry remanufacture sent <factory> <module> <backlog#>` (part 2):
//! the record of the modules a work order went out for, one file per
//! factory in the `--state` directory, so a module is not sent again until
//! it changes.
//!
//! A factory of the settings, its clone and its record: the command's edge,
//! where the rest of the crate is pure.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use crate::read::{Product, Stop};
use crate::sent::{self, Record, Sent};
use crate::{DAY, Report, Rule, Seconds, WINDOW_DAYS};
use settings::{Factory, Settings};

/// The record file of `factory` in the state directory.
pub fn record_name(factory: &str) -> String {
    format!("remanufacture-{factory}.json")
}

fn lock_name(factory: &str) -> String {
    format!("remanufacture-{factory}.lock")
}

/// The inventory of `factory`'s product, read from the clone at `clone` and
/// ranked as at `now`. Everything that can be refused is refused before the
/// product is read: a factory the settings do not name, one whose
/// `TEHAS_REPO` does not read, a clone that is not that repository's or is
/// not whole, and, with `state`, a record that does not read are
/// [`Stop::Refused`]. With `state`, a module sent and unchanged since is
/// marked with its backlog issue.
pub fn count(
    s: &Settings,
    factory: &str,
    clone: &Path,
    state: Option<&Path>,
    now: Seconds,
) -> Result<Report, Stop> {
    let f = factory_of(s, factory)?;
    let record = state.map(|d| load(d, factory)).transpose()?;
    let (product, repo) = open(f, clone)?;
    let depth = f.remanufacture.depth;
    let modules = product.modules(depth, now - WINDOW_DAYS * DAY)?;
    let mut ranked = crate::rank(&modules, now, Rule::default());
    if let Some(record) = record {
        let mut trees = BTreeMap::new();
        for path in record.modules.keys() {
            if let Some(t) = product.tree(path)? {
                trees.insert(path.clone(), t);
            }
        }
        sent::mark(&mut ranked, &record, &trees);
    }
    Ok(Report {
        factory: factory.to_owned(),
        repo,
        at: product.at,
        depth,
        now,
        modules: ranked,
    })
}

/// Why `sent` recorded nothing.
#[derive(Debug, PartialEq, Eq)]
pub enum NotSent {
    /// Refused or failed before anything was written, as [`count`] stops.
    Stop(Stop),
    /// The module was sent before and has not changed since.
    Already(Sent),
}

impl From<Stop> for NotSent {
    fn from(s: Stop) -> Self {
        NotSent::Stop(s)
    }
}

/// What a work order went out for: `module` of `factory`'s product, as
/// backlog issue `backlog`.
#[derive(Clone, Copy, Debug)]
pub struct Order<'a> {
    pub factory: &'a str,
    pub module: &'a str,
    pub backlog: u64,
}

/// Record that `order`'s module went out as its backlog issue, with the
/// module's tree at the commit the clone is read at.
/// Refused before anything is written: an unknown factory, a record that
/// does not read, a clone [`count`] would refuse, and a module that is not
/// one of the product's modules at that commit. A module sent before and
/// unchanged since is [`NotSent::Already`]. `lock` takes the lock of a name
/// in the state directory, held while it lives, or says why it was not
/// taken: the caller's, as one sent at a time is the command's rule.
pub fn record_sent<L>(
    s: &Settings,
    order: Order<'_>,
    clone: &Path,
    state: &Path,
    now: Seconds,
    lock: impl FnOnce(&Path, &str) -> Result<L, String>,
) -> Result<Sent, NotSent> {
    let Order {
        factory,
        module,
        backlog,
    } = order;
    let f = factory_of(s, factory)?;
    // Checked before the lock, which makes a file in the directory.
    load(state, factory)?;
    let _lock = lock(state, &lock_name(factory)).map_err(Stop::Refused)?;
    // Read again under the lock: another sent may have written it.
    let mut record = load(state, factory)?;
    let (product, _) = open(f, clone)?;
    let depth = f.remanufacture.depth;
    let modules = product.modules(depth, now)?;
    if !modules.iter().any(|m| m.path == module) {
        return Err(Stop::Refused(format!(
            "{module}: not a module of {factory} at {} {}, {} levels deep",
            product.at.kind, product.at.name, depth
        ))
        .into());
    }
    let tree = product.tree(module)?.ok_or_else(|| {
        Stop::Failed(format!(
            "{module}: no tree at {} {}",
            product.at.kind, product.at.name
        ))
    })?;
    if let Some(was) = sent::unchanged(&record, module, &tree) {
        return Err(NotSent::Already(was.clone()));
    }
    let entry = Sent {
        tree,
        commit: product.at.commit.clone(),
        at: format!("{} {}", product.at.kind, product.at.name),
        backlog,
        time: now,
    };
    record.modules.insert(module.to_owned(), entry.clone());
    serde_json::to_vec_pretty(&record)
        .map_err(io::Error::from)
        .and_then(|text| settings::write_atomic(&state.join(record_name(factory)), &text, 0o666))
        .map_err(|e| Stop::Failed(format!("{}: {e}", state.display())))?;
    Ok(entry)
}

fn factory_of<'a>(s: &'a Settings, factory: &str) -> Result<&'a Factory, Stop> {
    s.factories
        .get(factory)
        .ok_or_else(|| Stop::Refused(format!("{factory}: no such factory")))
}

fn open(f: &Factory, clone: &Path) -> Result<(Product, String), Stop> {
    let env = f.dir.join("instance.env");
    let text = std::fs::read_to_string(&env)
        .map_err(|e| Stop::Refused(format!("{}: {e}", env.display())))?;
    let repo = settings::env_value(&text, "TEHAS_REPO")
        .filter(|r| queue::login::is_repo(r))
        .ok_or_else(|| Stop::Refused(format!("{}: TEHAS_REPO is not owner/name", env.display())))?;
    Ok((Product::open(clone, &repo)?, repo))
}

/// `factory`'s record in `state`. The directory must be there: a state
/// directory that is missing is refused, not taken as nothing sent. A file
/// not yet written there is an empty record, as the loop's own state is; a
/// file that does not read, or is another factory's, is refused rather than
/// replaced.
pub fn load(state: &Path, factory: &str) -> Result<Record, Stop> {
    if !state.is_dir() {
        return Err(Stop::Refused(format!(
            "{}: no such state directory",
            state.display()
        )));
    }
    let path = state.join(record_name(factory));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Ok(Record {
                factory: factory.to_owned(),
                ..Record::default()
            });
        }
        Err(e) => return Err(Stop::Refused(format!("{}: {e}", path.display()))),
    };
    let record: Record = serde_json::from_str(&text).map_err(|e| {
        Stop::Refused(format!(
            "{}: {e}; it is not replaced, so nothing is sent twice",
            path.display()
        ))
    })?;
    if record.factory != factory {
        return Err(Stop::Refused(format!(
            "{}: the record of {:?}, not of {factory}",
            path.display(),
            record.factory
        )));
    }
    if let Some((m, _)) = record
        .modules
        .iter()
        .find(|(m, s)| !sent::is_module_path(m) || s.backlog == 0)
    {
        return Err(Stop::Refused(format!(
            "{}: {m:?} does not read as a module sent",
            path.display()
        )));
    }
    Ok(record)
}
