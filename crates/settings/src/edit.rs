//! `industry factory add`, `industry factory set` and `industry pool set`
//! (spec, "Commands"): they change this repository's settings files and
//! nothing else. The change is then reviewed and merged like any other, so
//! no command here touches a machine.
//!
//! Each edit keeps the file's comments and layout, and is checked by loading
//! the settings again: a change that leaves them malformed is put back.
//!
//! [`Retag`] moves a factory's tag in a settings checkout: fleet's commit of
//! the tags a rollout moved.

use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, Table, TableLike, Value};

/// What `add` and `set` write to a factory's `factory.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FactoryChange {
    pub tag: Option<String>,
    pub pool: Option<String>,
    pub size: Option<String>,
    pub priority: Option<String>,
    /// The factory's token budget, written as `[budget]`. `Some(None)` clears
    /// it: a factory with no budget is not held by the loop (spec, "Limits,
    /// later").
    pub budget: Option<Option<crate::Budget>>,
    /// The factory's own app, written as `[github]` with its `app_id` and
    /// `slug`. `Some(None)` takes it out: the factory acts as industry's app
    /// again.
    pub app: Option<Option<crate::FactoryGithub>>,
}

impl FactoryChange {
    fn is_empty(&self) -> bool {
        *self == FactoryChange::default()
    }
}

fn parse(text: &str, what: &str) -> Result<DocumentMut, String> {
    text.parse::<DocumentMut>()
        .map_err(|e| format!("{what}: {e}"))
}

/// Set `key` to `v`, keeping the comments around the key and the old value.
fn put(table: &mut dyn TableLike, key: &str, v: impl Into<Value>) {
    let mut v = v.into();
    match table.get_mut(key) {
        Some(item) => {
            if let Some(old) = item.as_value() {
                *v.decor_mut() = old.decor().clone();
            }
            *item = Item::Value(v);
        }
        None => {
            table.insert(key, Item::Value(v));
        }
    }
}

/// `factory.toml` with `change` applied.
pub fn edit_factory(text: &str, change: &FactoryChange) -> Result<String, String> {
    let mut doc = parse(text, "factory.toml")?;
    for (key, v) in [
        ("tag", &change.tag),
        ("pool", &change.pool),
        ("size", &change.size),
        ("priority", &change.priority),
    ] {
        if let Some(v) = v {
            put(doc.as_table_mut(), key, v.as_str());
        }
    }
    if let Some(budget) = &change.budget {
        match budget {
            None => {
                doc.as_table_mut().remove("budget");
            }
            Some(b) => {
                let table = doc
                    .as_table_mut()
                    .entry("budget")
                    .or_insert_with(|| Item::Table(Table::new()))
                    .as_table_mut()
                    .ok_or("factory.toml: budget is not a table")?;
                put_budget(table, b)?;
            }
        }
    }
    if let Some(app) = &change.app {
        match app {
            None => {
                doc.as_table_mut().remove("github");
            }
            Some(g) => {
                let id = i64::try_from(g.app_id)
                    .map_err(|_| format!("app_id: {} is too large", g.app_id))?;
                let table = doc
                    .as_table_mut()
                    .entry("github")
                    .or_insert_with(|| Item::Table(Table::new()))
                    .as_table_mut()
                    .ok_or("factory.toml: github is not a table")?;
                put(table, "app_id", id);
                put(table, "slug", g.slug.as_str());
            }
        }
    }
    Ok(doc.to_string())
}

/// A `[budget]` table with the budget's one span, and the other gone. A
/// budget is one span or the other; settings refuses the pair, and a change
/// that left it would be put back by the load `set` and `pool_set` do.
fn put_budget(table: &mut dyn TableLike, b: &crate::Budget) -> Result<(), String> {
    for (key, value) in [
        ("tokens_per_day", b.tokens_per_day),
        ("tokens_per_month", b.tokens_per_month),
    ] {
        match value {
            Some(n) => {
                let n = i64::try_from(n).map_err(|_| format!("{key}: {n} is too large"))?;
                put(table, key, n);
            }
            None => {
                table.remove(key);
            }
        }
    }
    Ok(())
}

/// `industry.toml` with pool `name` set. A new pool needs its ceiling.
pub fn edit_pool(
    text: &str,
    name: &str,
    ceiling: Option<u32>,
    max_wait: Option<i64>,
    budget: Option<Option<crate::Budget>>,
) -> Result<String, String> {
    let mut doc = parse(text, "industry.toml")?;
    let pools = doc
        .entry("pool")
        .or_insert_with(|| {
            let mut t = Table::new();
            t.set_implicit(true);
            Item::Table(t)
        })
        .as_table_mut()
        .ok_or("industry.toml: pool is not a table")?;
    if !pools.contains_key(name) && ceiling.is_none() {
        return Err(format!("no pool {name}; a new pool needs --ceiling"));
    }
    let pool = pools
        .entry(name)
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_mut()
        .ok_or_else(|| format!("industry.toml: pool.{name} is not a table"))?;
    if let Some(c) = ceiling {
        put(pool, "ceiling", i64::from(c));
    }
    if let Some(w) = max_wait {
        put(pool, "max_wait", w);
    }
    if let Some(b) = budget {
        match b {
            None => {
                pool.remove("budget");
            }
            Some(b) => {
                let table = pool
                    .entry("budget")
                    .or_insert_with(|| Item::Table(Table::new()))
                    .as_table_mut()
                    .ok_or(format!("industry.toml: pool.{name}.budget is not a table"))?;
                put_budget(table, &b)?;
            }
        }
    }
    Ok(doc.to_string())
}

/// The settings must load before a change, so a change is never blamed for
/// a problem that was there already.
fn load_before(repo: &Path) -> Result<(), String> {
    crate::load(repo)
        .map(|_| ())
        .map_err(|p| format!("the settings are malformed already; fix these first:\n{p}"))
}

/// Write `text` to `path` and load the settings; put the old text back if
/// they no longer load.
fn write_checked(repo: &Path, path: &Path, text: &str) -> Result<(), String> {
    let old = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    if let Err(p) = crate::load(repo) {
        std::fs::write(path, old).map_err(|e| {
            format!(
                "{}: {e}; and the change left the settings malformed",
                path.display()
            )
        })?;
        return Err(format!("not changed; it would leave:\n{p}"));
    }
    Ok(())
}

/// Change factory `name`'s `factory.toml`.
pub fn set(repo: &Path, name: &str, change: &FactoryChange) -> Result<PathBuf, String> {
    if change.is_empty() {
        return Err("nothing to set: --tag, --pool, --size, --priority or a budget".to_owned());
    }
    load_before(repo)?;
    if !crate::is_name(name) {
        return Err(format!("{name:?} is not a project name"));
    }
    let path = repo.join(crate::factory_file(name));
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    write_checked(repo, &path, &edit_factory(&text, change)?)?;
    Ok(path)
}

/// Make `factories/<name>/` from a tehas instance directory and a new
/// `factory.toml`. Returns the files it did not copy.
pub fn add(
    repo: &Path,
    name: &str,
    instance: &Path,
    change: &FactoryChange,
) -> Result<Vec<String>, String> {
    if change.tag.is_none() || change.pool.is_none() || change.size.is_none() {
        return Err("a new factory needs --tag, --pool and --size".to_owned());
    }
    load_before(repo)?;
    if !crate::is_name(name) {
        return Err(format!(
            "{name:?} is not a project name (lowercase letters, digits and -)"
        ));
    }
    let dir = repo.join("factories").join(name);
    if dir.exists() {
        return Err(format!("{} is there already", dir.display()));
    }
    let entries =
        std::fs::read_dir(instance).map_err(|e| format!("{}: {e}", instance.display()))?;
    let mut copy = Vec::new();
    let mut left = Vec::new();
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", instance.display()))?;
        let file = e.file_name().to_string_lossy().into_owned();
        if crate::instance_files().any(|f| f == file) && e.path().is_file() {
            copy.push(file);
        } else {
            left.push(file);
        }
    }
    left.sort();

    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let made = (|| {
        for file in &copy {
            std::fs::copy(instance.join(file), dir.join(file))
                .map_err(|e| format!("{file}: {e}"))?;
        }
        std::fs::write(dir.join("factory.toml"), edit_factory("", change)?)
            .map_err(|e| format!("factory.toml: {e}"))?;
        crate::load(repo).map_err(|p| format!("not added; it would leave:\n{p}"))
    })();
    if let Err(e) = made {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(left)
}

/// Set pool `name` in `industry.toml`, or add it.
pub fn pool_set(
    repo: &Path,
    name: &str,
    ceiling: Option<u32>,
    max_wait: Option<i64>,
    budget: Option<Option<crate::Budget>>,
) -> Result<PathBuf, String> {
    if ceiling.is_none() && max_wait.is_none() && budget.is_none() {
        return Err("nothing to set: --ceiling, --max-wait or a budget".to_owned());
    }
    load_before(repo)?;
    if !crate::is_name(name) {
        return Err(format!("{name:?} is not a pool name"));
    }
    let path = repo.join("industry.toml");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    write_checked(
        repo,
        &path,
        &edit_pool(&text, name, ceiling, max_wait, budget)?,
    )?;
    Ok(path)
}

/// `text` with its top-level `tag = "<from>"` set to `to`. Fails unless
/// exactly one such line names `from`, so a record that does not match the
/// file never changes it.
pub fn retag(text: &str, from: &str, to: &str) -> Result<String, String> {
    let mut out = String::with_capacity(text.len() + to.len());
    let mut found = 0;
    let mut top = true;
    for line in text.split_inclusive('\n') {
        let bare = line.trim();
        if bare.starts_with('[') {
            top = false;
        }
        let tag = top && bare.split_once('=').is_some_and(|(k, _)| k.trim() == "tag");
        if !tag {
            out.push_str(line);
            continue;
        }
        let value = bare.split_once('=').map(|(_, v)| v.trim()).unwrap_or("");
        if value != format!("\"{from}\"") {
            return Err(format!("it says tag = {value}, not {from:?}"));
        }
        found += 1;
        let end = if line.ends_with('\n') { "\n" } else { "" };
        out.push_str(&format!("tag = \"{to}\"{end}"));
    }
    match found {
        1 => Ok(out),
        0 => Err("it names no tag".to_owned()),
        _ => Err("it names the tag more than once".to_owned()),
    }
}

/// A factory's `factory.toml` in a settings checkout, read and retagged but
/// not written, so that every file of a change is checked before any is.
pub struct Retag {
    path: PathBuf,
    text: String,
}

impl Retag {
    /// Read `factories/<name>/factory.toml` in `checkout` and move its tag
    /// from `from` to `to` ([`retag`]). The error names the file.
    pub fn read(checkout: &Path, name: &str, from: &str, to: &str) -> Result<Retag, String> {
        let file = crate::factory_file(name);
        let path = checkout.join(&file);
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))?;
        let text = retag(&text, from, to).map_err(|e| format!("{file}: {e}"))?;
        Ok(Retag { path, text })
    }

    /// Write the retagged file.
    pub fn write(&self) -> Result<(), String> {
        std::fs::write(&self.path, &self.text).map_err(|e| format!("{}: {e}", self.path.display()))
    }
}
