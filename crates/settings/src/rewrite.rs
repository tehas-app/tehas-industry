//! `industry upgrade`'s rewrite of a 1.0.x settings tree to the 2.0 form
//! (plan `docs/plans/2026-11-22-clean-house.md`, "The config check").
//!
//! 1.0 accepts some keys that 2.0 does not read: it loads them with a note,
//! or reads them as a toggle 2.0 drops. Deleting them from the loader
//! outright would refuse a tree that loads today, so the upgrade takes each
//! out and says so. A key the rewrite does not know is left as it is, for
//! the loader to judge.
//!
//! The keys, and 2.0's form for each:
//!
//! - `[disk] pause_above`, `pause_undo` and `pause_free_bytes` in
//!   industry.toml: dropped. The pause step went in #828.
//! - `[workshop] host_label = "-host"` in industry.toml: dropped. The host
//!   site is always `<factory>-host`. Any other value is left for the loader
//!   to refuse, as 1.0 refuses it.
//! - `[concierge.limits] filed_per_day` in industry.toml: dropped. The
//!   concierge files no issues.
//! - `[workshop] retract_links` in a factory's factory.toml: dropped. The
//!   workshop always retracts the "blocked by" links its app wrote that no
//!   blocked marker names any more. A factory that held it `false` is named,
//!   since its behaviour changes. A value that is not a bool is left for the
//!   loader to refuse.
//! - `GH_CYCLE_TOKEN` in industry's secrets: unset ([`unused_secrets`]).
//!
//! `[fleet]` lives in industry.toml, and no key here is in a fleet table or
//! a unit, so the rewrite reads industry.toml and each factory.toml only.
//!
//! The rewrites of a file's text are pure ([`rewrite_industry`],
//! [`rewrite_factory`]). [`rewrite`] reads a tree, and [`Rewrite::write`] is
//! the one place that writes it.

use std::fmt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item};

/// A file's text in the 2.0 form, and what changed, or why it is refused.
type Rewritten = Result<(String, Vec<String>), String>;

/// One change the rewrite made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The file, by its path in the settings tree.
    pub file: String,
    /// What was taken out, and what 2.0 does instead.
    pub what: String,
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.file, self.what)
    }
}

fn parse(text: &str) -> Result<DocumentMut, String> {
    text.parse::<DocumentMut>().map_err(|e| e.to_string())
}

/// Take `key` out of the table at `path`, a `[table]` or an inline one,
/// when `when` holds for its value. An inline table is laid out again, so
/// it keeps its spaces.
fn take(
    doc: &mut DocumentMut,
    path: &[&str],
    key: &str,
    when: impl Fn(&Item) -> bool,
) -> Option<Item> {
    let mut at = doc.as_item_mut();
    for p in path {
        at = at.as_table_like_mut()?.get_mut(p)?;
    }
    if !at.as_table_like()?.get(key).is_some_and(&when) {
        return None;
    }
    let taken = at.as_table_like_mut()?.remove(key);
    if let Some(t) = at.as_inline_table_mut() {
        t.fmt();
    }
    taken
}

fn any(_: &Item) -> bool {
    true
}

const PAUSE_KEYS: [&str; 3] = ["pause_above", "pause_undo", "pause_free_bytes"];

/// industry.toml in the 2.0 form, and what changed. The text comes back as
/// it was when nothing did. A file that is not TOML is refused.
pub fn rewrite_industry(text: &str) -> Rewritten {
    let mut doc = parse(text)?;
    let mut changes = Vec::new();
    for key in PAUSE_KEYS {
        if take(&mut doc, &["disk"], key, any).is_some() {
            changes.push(format!(
                "[disk] {key} dropped: the pause step is gone, and on a low disk the \
                 factory's own cycle stop acts"
            ));
        }
    }
    let fixed = |v: &Item| v.as_str() == Some(crate::HOST_LABEL);
    if take(&mut doc, &["workshop"], "host_label", fixed).is_some() {
        changes.push(format!(
            "[workshop] host_label dropped: every factory's host site is \
             <factory>{}.<suffix>, as the key said",
            crate::HOST_LABEL
        ));
    }
    if take(&mut doc, &["concierge", "limits"], "filed_per_day", any).is_some() {
        changes.push(
            "[concierge.limits] filed_per_day dropped: the concierge files no issues".to_owned(),
        );
    }
    Ok(done(text, &doc, changes))
}

/// A factory's factory.toml in the 2.0 form, and what changed, as
/// [`rewrite_industry`].
pub fn rewrite_factory(text: &str) -> Rewritten {
    let mut doc = parse(text)?;
    let mut changes = Vec::new();
    let taken = take(&mut doc, &["workshop"], "retract_links", |v| {
        v.as_bool().is_some()
    });
    if let Some(on) = taken.as_ref().and_then(Item::as_bool) {
        changes.push(if on {
            "[workshop] retract_links = true dropped: the workshop always retracts the \
             \"blocked by\" links its app wrote that no blocked marker names"
                .to_owned()
        } else {
            "[workshop] retract_links = false dropped: the workshop now retracts the \
             \"blocked by\" links its app wrote that no blocked marker names on this \
             factory's tickets too, which the key held off"
                .to_owned()
        });
    }
    Ok(done(text, &doc, changes))
}

fn done(text: &str, doc: &DocumentMut, changes: Vec<String>) -> (String, Vec<String>) {
    if changes.is_empty() {
        (text.to_owned(), changes)
    } else {
        (doc.to_string(), changes)
    }
}

/// The names in a layer of industry's secrets that 2.0 does not read, which
/// the upgrade unsets: `GH_CYCLE_TOKEN`, which tehas refuses since v0.27.0
/// and `factory create` keeps out of a factory's tokens. A commented line
/// sets nothing.
pub fn unused_secrets(text: &str) -> Vec<&'static str> {
    let set = text
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(crate::envfile::sets)
        .any(|n| n == crate::CYCLE_TOKEN);
    if set {
        vec![crate::CYCLE_TOKEN]
    } else {
        Vec::new()
    }
}

/// What [`unused_secrets`] says of a name it returns.
pub fn unused_secret_why(name: &str) -> String {
    format!("{name} unset: tehas no longer takes it, and 2.0 does not read it")
}

/// A settings tree rewritten to the 2.0 form, read but not written.
#[derive(Debug)]
pub struct Rewrite {
    files: Vec<(PathBuf, String)>,
    factories: Vec<String>,
    /// Every change, in file order: industry.toml first, then each factory
    /// by name.
    pub changes: Vec<Change>,
}

impl Rewrite {
    /// The factories of the tree, by the names of their directories.
    pub fn factories(&self) -> &[String] {
        &self.factories
    }

    /// Write each file that changed, atomically and with its mode kept.
    pub fn write(&self) -> Result<(), String> {
        for (path, text) in &self.files {
            let mode = std::fs::metadata(path)
                .map_err(|e| format!("{}: {e}", path.display()))?
                .permissions()
                .mode()
                & 0o7777;
            crate::write_atomic(path, text.as_bytes(), mode)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
        Ok(())
    }
}

fn read(root: &Path, file: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"))
}

/// The tree under `root` rewritten to the 2.0 form: industry.toml and each
/// `factories/<name>/factory.toml`. A file that cannot be read, or is not
/// TOML, stops it with the reason, before anything is written.
pub fn rewrite(root: &Path) -> Result<Rewrite, String> {
    let mut files = Vec::new();
    let mut changes = Vec::new();
    let mut take =
        |file: String, text: &str, rewrite: fn(&str) -> Rewritten| -> Result<(), String> {
            let (new, said) = rewrite(text).map_err(|e| format!("{file}: {e}"))?;
            if !said.is_empty() {
                files.push((root.join(&file), new));
            }
            changes.extend(said.into_iter().map(|what| Change {
                file: file.clone(),
                what,
            }));
            Ok(())
        };
    let industry = "industry.toml".to_owned();
    take(industry.clone(), &read(root, &industry)?, rewrite_industry)?;

    let factories_dir = root.join("factories");
    let mut factories = Vec::new();
    match std::fs::read_dir(&factories_dir) {
        Ok(entries) => {
            for e in entries {
                let e = e.map_err(|e| format!("factories: {e}"))?;
                let is_dir = e
                    .file_type()
                    .map_err(|err| format!("factories/{}: {err}", e.file_name().to_string_lossy()))?
                    .is_dir();
                if is_dir {
                    factories.push(e.file_name().to_string_lossy().into_owned());
                }
            }
        }
        // The loader takes a tree without factories/ as one without
        // factories.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("factories: {e}")),
    }
    factories.sort();
    for name in &factories {
        let file = crate::factory_file(name);
        take(file.clone(), &read(root, &file)?, rewrite_factory)?;
    }
    Ok(Rewrite {
        files,
        factories,
        changes,
    })
}
