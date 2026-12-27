//! `industry factory add`, `industry factory set`, `industry pool set`
//! (spec, "Commands") and `industry plugin enable`, `update` and `disable`
//! (#3232): they change this repository's settings files and
//! nothing else. The change is then reviewed and merged like any other, so
//! no command here touches a machine.
//!
//! Each edit keeps the file's comments and layout, and is checked by loading
//! the settings again: a change that leaves them malformed is put back.
//!
//! A person runs these commands as root on a host, over a checkout the
//! `industry` user can change. They therefore read and write the checkout
//! only as [`crate::checkout`] says: no link is followed into it, and a
//! file another user owns, one another hand can write, or one with a second
//! name stops the command with its path. The settings themselves are read
//! from a copy of the reader's own, as root's loads read them
//! (`provision::layout::load_settings`).

use std::collections::BTreeMap;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use toml_edit::{Array, Decor, DocumentMut, Item, RawString, Table, TableLike, Value};

use crate::checkout;
use crate::rewrite::unfollowed;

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
    /// The factory's own app, written as `[adapter]` with its `app_id` and
    /// `slug`. `Some(None)` takes it out: the factory acts as industry's app
    /// again.
    pub app: Option<Option<crate::FactoryAdapter>>,
}

impl FactoryChange {
    fn is_empty(&self) -> bool {
        *self == FactoryChange::default()
    }
}

fn parse(text: &str, what: &str) -> Result<DocumentMut, String> {
    text.parse::<DocumentMut>()
        .map_err(|e| crate::parse_error(what, e))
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

/// Whether the `factory.toml` `now` is what [`set`] writes for `tag` over
/// `last`, to the byte.
pub fn only_the_tag(last: &[u8], now: &[u8], tag: &str) -> bool {
    let change = FactoryChange {
        tag: Some(tag.to_owned()),
        ..FactoryChange::default()
    };
    std::str::from_utf8(last)
        .is_ok_and(|last| edit_factory(last, &change).is_ok_and(|to| to.as_bytes() == now))
}

/// `factory.toml` with `change` applied.
pub(crate) fn edit_factory(text: &str, change: &FactoryChange) -> Result<String, String> {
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
        // The write names the table by its new name only, and takes the
        // carried table under its old name out with it: an edit that meant
        // to set or take out the app must not leave the carried table
        // behind.
        match app {
            None => {
                doc.as_table_mut().remove("adapter");
                doc.as_table_mut().remove("github");
            }
            Some(g) => {
                let id = i64::try_from(g.app_id)
                    .map_err(|_| format!("app_id: {} is too large", g.app_id))?;
                doc.as_table_mut().remove("github");
                let table = doc
                    .as_table_mut()
                    .entry("adapter")
                    .or_insert_with(|| Item::Table(Table::new()))
                    .as_table_mut()
                    .ok_or("factory.toml: adapter is not a table")?;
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
pub(crate) fn edit_pool(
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

/// Why a read of the copy refused: the tree itself, a link or a file with
/// two names among them, or the settings it holds.
enum Refused {
    Tree(String),
    Settings(String),
}

/// A private folder under the system's temp folder, for the copy an edit
/// reads the settings from: made new under a name of this process alone, at
/// mode 700, and taken away when the read is done. A name another hand took
/// meanwhile, a link among them, is passed over as a taken staging name is.
/// Its lock is held as long as it is ([`files::hold_folder`]).
struct Scratch(PathBuf, Option<std::fs::File>);

/// What the name of each [`Scratch`] begins with.
const SCRATCH: &str = "industry-settings.";

/// The process id in `name`, if it is the name of a [`Scratch`].
fn scratch_pid(name: &str) -> Option<u32> {
    let (pid, n) = name.strip_prefix(SCRATCH)?.split_once('.')?;
    let (pid, n): (u32, u64) = (pid.parse().ok()?, n.parse().ok()?);
    // Written again, so that `+7` and `007` are no numbers of ours.
    (name == format!("{SCRATCH}{pid}.{n}")).then_some(pid)
}

/// The count that makes each scratch folder of this process new.
static SCRATCHES: AtomicU64 = AtomicU64::new(0);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir();
        let mut last = String::from("the temp folder");
        for _ in 0..files::TRIES {
            let n = SCRATCHES.fetch_add(1, Ordering::Relaxed);
            let at = base.join(format!("{SCRATCH}{}.{}", std::process::id(), n));
            match std::fs::create_dir(&at) {
                Ok(()) => {
                    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o700))
                        .map_err(|e| format!("{}: {e}", at.display()))?;
                    let lock = files::hold_folder(&at);
                    return Ok(Scratch(at, lock));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    last = format!("{}: {e}", at.display());
                }
                Err(e) => return Err(format!("{}: {e}", at.display())),
            }
        }
        Err(format!("no name of this process is free: {last}"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        drop(self.1.take());
    }
}

/// The settings read from a copy of the checkout in a folder of the reader's
/// own: the copy [`crate::copy`] makes, which follows no link, takes each
/// file as the look saw it, and refuses a tree with a link, a pipe or a
/// file with two names in it. It is what `industry settings check` and
/// root's loads read; the edit of a single file goes through the held
/// folders of [`crate::checkout`] instead.
fn read_copy(repo: &Path) -> Result<crate::Settings, Refused> {
    let scratch = Scratch::new().map_err(Refused::Tree)?;
    let copy = scratch.0.join("settings");
    crate::copy(repo, &copy, false).map_err(Refused::Tree)?;
    crate::load(&copy).map_err(|p| Refused::Settings(p.to_string()))
}

/// The settings must load before a change, so a change is never blamed for
/// a problem that was there already. Each edit begins here, so here goes
/// what an earlier one left: a person asks for an edit, no page and no loop.
fn load_before(repo: &Path) -> Result<crate::Settings, String> {
    files::clear_left(scratch_pid, &mut |line| {
        bounded::tell(std::io::stderr(), &format!("industry: {line}\n"));
    });
    read_copy(repo).map_err(|r| match r {
        Refused::Tree(e) => e,
        Refused::Settings(p) => {
            format!("the settings are malformed already; fix these first:\n{p}")
        }
    })
}

/// Write `text` at `name` of the held `folder`, and load the settings from a
/// fresh copy; put the old text back if they no longer load.
#[allow(clippy::too_many_arguments)]
fn write_checked(
    repo: &Path,
    folder: &checkout::Folder,
    name: &str,
    kept: &checkout::Kept,
    old: &str,
    text: &str,
) -> Result<(), String> {
    folder.write(name, text, kept)?;
    if let Err(p) = read_copy(repo) {
        folder.write(name, old, kept).map_err(|e| {
            format!("{e}; and the change left the settings as they could not be read")
        })?;
        return Err(match p {
            Refused::Tree(e) => format!("not changed; {e}"),
            Refused::Settings(p) => format!("not changed; it would leave:\n{p}"),
        });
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
    let file = crate::factory_file(name);
    let (folder, file_name) = checkout::folder(repo, &file)?;
    let (text, kept) = folder.read(&file_name)?;
    write_checked(
        repo,
        &folder,
        &file_name,
        &kept,
        &text,
        &edit_factory(&text, change)?,
    )?;
    Ok(repo.join(file))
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
    let entries =
        std::fs::read_dir(instance).map_err(|e| format!("{}: {e}", instance.display()))?;
    let mut copy = Vec::new();
    let mut left = Vec::new();
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", instance.display()))?;
        let file = e.file_name().to_string_lossy().into_owned();
        // An entry that is not a plain file is left out, never copied
        // through a link: the instance comes from outside the checkout.
        let plain = e.file_type().map_err(|e| format!("{file}: {e}"))?.is_file();
        if crate::instance_files().any(|f| f == file) && plain {
            copy.push(file);
        } else {
            left.push(file);
        }
    }
    left.sort();

    // The new factory's folder, made in the checkout's own `factories`,
    // which an empty checkout gets made beside it. The name is looked at
    // unfollowed first: a name that is there already, a link, or one in
    // another hand stops here, before an instance file is read and before
    // anything is staged, and the factory that is there is left alone.
    let (top, factories_name) = checkout::folder(repo, "factories")?;
    let factories = top.dir(&factories_name)?;
    let dir = factories.mkdir(name)?;
    let made = (|| -> Result<(), String> {
        for file in &copy {
            // Read as the copy reads: the name opened with O_NOFOLLOW and
            // the mode taken from the opened file, so an instance file
            // swapped for a link after the look is refused, not read.
            let (mut f, m) = unfollowed(&instance.join(file), file)?;
            if !m.is_file() {
                return Err(format!("{file}: not a plain file"));
            }
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes)
                .map_err(|e| format!("{file}: {e}"))?;
            dir.write_new(file, &bytes, m.mode() & 0o755)?;
        }
        dir.write_new("factory.toml", edit_factory("", change)?.as_bytes(), 0o644)?;
        match read_copy(repo) {
            Ok(_) => Ok(()),
            Err(Refused::Tree(e)) => Err(e),
            Err(Refused::Settings(p)) => Err(format!("not added; it would leave:\n{p}")),
        }
    })();
    if let Err(e) = made {
        // Take back only the folder this call made, through the descriptors
        // held open: never a path resolved again, which a link at an
        // earlier name could lead root to remove. A name swapped after the
        // make is refused and left in place, and the person is told.
        factories
            .remove_made(name, &dir)
            .map_err(|c| format!("{e}; and its clean-up was refused: {c}"))?;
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
    let (folder, file_name) = checkout::folder(repo, "industry.toml")?;
    let (text, kept) = folder.read(&file_name)?;
    write_checked(
        repo,
        &folder,
        &file_name,
        &kept,
        &text,
        &edit_pool(&text, name, ceiling, max_wait, budget)?,
    )?;
    Ok(repo.join("industry.toml"))
}

/// One line of a list as it is written: what stands above its values, the
/// values with the text before each but the first, and what stands behind.
#[derive(Default)]
struct Line {
    above: String,
    values: Vec<(String, Value)>,
    behind: String,
}

/// Takes the values `gone` names out of `list`. A comment belongs to the
/// line it stands above or behind, and goes when every value of that line
/// goes; the layout around the list stays.
fn take_out(list: &mut Array, gone: impl Fn(&str) -> bool) {
    let said = |r: Option<&RawString>| r.and_then(RawString::as_str).unwrap_or("").to_owned();
    // The text between two values, the comma left out. Its part up to the
    // line's end belongs to the line before it, the rest to the one after.
    let mut head = String::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut gap = String::new();
    for v in list.iter() {
        gap += &said(v.decor().prefix());
        let value = (gap.clone(), v.clone());
        match (gap.find('\n'), lines.last_mut()) {
            (None, Some(line)) => line.values.push(value),
            (at, last) => {
                let (behind, above) = gap.split_at(at.unwrap_or(gap.len()));
                *last.map_or(&mut head, |l| &mut l.behind) = behind.to_owned();
                lines.push(Line {
                    above: above.to_owned(),
                    values: vec![value],
                    ..Line::default()
                });
            }
        }
        gap = said(v.decor().suffix());
    }
    gap += &said(Some(list.trailing()));
    let (behind, below) = gap.split_at(gap.find('\n').unwrap_or(gap.len()));
    if let Some(last) = lines.last_mut() {
        last.behind = behind.to_owned();
    }

    let mut kept = Array::new();
    // What stands behind the last line written, or behind the bracket.
    let mut after = head;
    for mut line in lines {
        line.values.retain(|(_, v)| !v.as_str().is_some_and(&gone));
        if line.values.is_empty() {
            continue;
        }
        let mut before = Some(after + &line.above);
        for (space, mut v) in line.values {
            *v.decor_mut() = Decor::new(before.take().unwrap_or(space), "");
            kept.push_formatted(v);
        }
        after = line.behind;
    }
    // A comment ends its line, also when the last line of the list went.
    let ends = if below.is_empty() && after.contains('#') {
        "\n"
    } else {
        below
    };
    kept.set_trailing(after + ends);
    kept.set_trailing_comma(list.trailing_comma() && !kept.is_empty());
    *kept.decor_mut() = list.decor().clone();
    *list = kept;
}

/// `industry.toml` with plugin `name` taken off the factories `off`. The
/// rest of the entry stays, an empty list among it: the yes to its commit is
/// not taken back.
fn edit_plugin_off(text: &str, name: &str, off: &[String]) -> Result<String, String> {
    let mut doc = parse(text, "industry.toml")?;
    let entry = doc
        .get_mut("plugin")
        .and_then(Item::as_array_of_tables_mut)
        .and_then(|all| {
            all.iter_mut()
                .find(|p| p.get("name").and_then(Item::as_str) == Some(name))
        })
        .ok_or_else(|| {
            format!("industry.toml: no [[plugin]] table is {name}; change it by hand")
        })?;
    let on = entry
        .get_mut("factories")
        .and_then(Item::as_array_mut)
        .ok_or_else(|| format!("industry.toml: plugin {name}: factories is not a list"))?;
    take_out(on, |f| off.iter().any(|o| o == f));
    Ok(doc.to_string())
}

/// Turn plugin `name` off for `factories`, or for every one it is on for.
/// Returns those it was on for; with none the file is not written.
pub fn plugin_off(
    repo: &Path,
    name: &str,
    factories: Option<&[String]>,
) -> Result<Vec<String>, String> {
    let s = load_before(repo)?;
    let plugin = s.plugins.iter().find(|p| p.name == name).ok_or_else(|| {
        let listed: Vec<&str> = s.plugins.iter().map(|p| p.name.as_str()).collect();
        match listed.as_slice() {
            [] => format!("industry.toml has no [[plugin]] {name}; it lists none"),
            all => format!(
                "industry.toml has no [[plugin]] {name}; it lists {}",
                all.join(", ")
            ),
        }
    })?;
    if let Some(f) = factories
        .unwrap_or_default()
        .iter()
        .find(|f| !s.factories.contains_key(*f))
    {
        return Err(format!("no factory {f} in the settings"));
    }
    let off: Vec<String> = plugin
        .factories
        .iter()
        .filter(|f| factories.is_none_or(|named| named.contains(f)))
        .cloned()
        .collect();
    if off.is_empty() {
        return Ok(off);
    }
    let (folder, file_name) = checkout::folder(repo, crate::INDUSTRY_FILE)?;
    let (text, kept) = folder.read(&file_name)?;
    let changed = edit_plugin_off(&text, name, &off)?;
    write_checked(repo, &folder, &file_name, &kept, &text, &changed)?;
    Ok(off)
}

/// The settings as a command shows them to a person, and the text of
/// `industry.toml` they were read from, for a change that is written after a
/// yes ([`plugin_put`]). With them the text of each factory's `instance.env`,
/// by the factory's name.
pub fn look(repo: &Path) -> Result<(crate::Settings, String, BTreeMap<String, String>), String> {
    let read = |file: &str| {
        let (folder, name) = checkout::folder(repo, file)?;
        Ok::<_, String>(folder.read(&name)?.0)
    };
    // Read before the load, so a change in between is one the write sees.
    let text = read(crate::INDUSTRY_FILE)?;
    let settings = load_before(repo)?;
    let mut envs = BTreeMap::new();
    for f in settings.factories.keys() {
        envs.insert(f.clone(), read(&format!("factories/{f}/instance.env"))?);
    }
    Ok((settings, text, envs))
}

/// Err unless a [`crate::Plugin`] may have the version and a `new` one the
/// name and the address, by the load's own rules. A new address with a
/// capital in its host is refused too: it leads to the same host, and one
/// letter can stand for another in it.
pub fn plugin_words(new: Option<(&str, &str)>, version: &str) -> Result<(), String> {
    if !crate::is_plugin_version(version) {
        return Err(
            "the version is not three numbers with dots between them, such as 1.2.3, and a pre-release part if any; write no v"
                .to_owned(),
        );
    }
    let Some((name, repo)) = new else {
        return Ok(());
    };
    if crate::PLUGIN_SECRET_WORDS.contains(&name) {
        return Err(format!(
            "the factory reads {name} in a setting's name as a credential, so no plugin has it for a name"
        ));
    }
    if !crate::is_plugin_name(name) {
        return Err(
            "the name is not a plugin's: a lower-case letter, then up to 11 lower-case letters or digits"
                .to_owned(),
        );
    }
    if !crate::is_plugin_repo(repo) || !crate::is_whole_path(repo) {
        return Err(
            "the address is not https:// with a host and a path, and no user, password, query, fragment or empty, `.` or `..` part"
                .to_owned(),
        );
    }
    let host = repo.split('/').nth(2).unwrap_or_default();
    if host.bytes().any(|b| b.is_ascii_uppercase()) {
        return Err(
            "the address has a capital letter in its host; write it in small ones".to_owned(),
        );
    }
    Ok(())
}

const CHANGED: &str =
    "industry.toml changed while this command ran; nothing is written, run it again";

/// `industry.toml` with `want` in its `[[plugin]]` table, a new one at the
/// end when none has the name. What an entry has already stays as it is written:
/// its address and its ceiling, and each key whose value is `want`'s.
fn edit_plugin_put(text: &str, want: &crate::Plugin) -> Result<String, String> {
    let mut doc = parse(text, "industry.toml")?;
    let name = &want.name;
    let all = match doc.get_mut("plugin") {
        None => None,
        Some(all) => Some(all.as_array_of_tables_mut().ok_or(
            "industry.toml: plugin is not a list of [[plugin]] tables; change it by hand",
        )?),
    };
    let is_it = |p: &&mut Table| p.get("name").and_then(Item::as_str) == Some(name);
    let Some(entry) = all.and_then(|all| all.iter_mut().find(is_it)) else {
        return Ok(with_new_plugin(text, want));
    };
    for (key, v) in [
        ("version", want.version.as_ref()),
        ("commit", Some(&want.commit)),
        ("grants", want.grants.as_ref()),
    ] {
        if let Some(v) = v
            && entry.get(key).and_then(Item::as_str) != Some(v)
        {
            put(entry, key, v);
        }
    }
    let on = entry
        .entry("factories")
        .or_insert_with(|| Item::Value(Array::new().into()))
        .as_array_mut()
        .ok_or_else(|| format!("industry.toml: plugin {name}: factories is not a list"))?;
    for f in &want.factories {
        if !on.iter().any(|v| v.as_str() == Some(f)) {
            put_in(on, f);
        }
    }
    Ok(doc.to_string())
}

/// `text` with the entry of `want` behind all of it: a table put among the
/// others would take the comments below it for its own.
fn with_new_plugin(text: &str, want: &crate::Plugin) -> String {
    let mut entry = Table::new();
    for (key, v) in [
        ("name", Some(&want.name)),
        ("repo", Some(&want.repo)),
        ("ceiling", Some(&want.ceiling)),
        ("version", want.version.as_ref()),
        ("commit", Some(&want.commit)),
        ("grants", want.grants.as_ref()),
    ] {
        if let Some(v) = v {
            entry.insert(key, Item::Value(v.into()));
        }
    }
    let on: Array = want.factories.iter().map(String::as_str).collect();
    entry.insert("factories", Item::Value(on.into()));
    let end = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{text}{end}\n[[plugin]]\n{entry}")
}

/// Adds `value` at the end of `list`, on a line of its own where the last one
/// is or a comment ends the line. A comment stays behind what it stood
/// behind.
fn put_in(list: &mut Array, value: &str) {
    let said = |r: Option<&RawString>| r.and_then(RawString::as_str).unwrap_or("").to_owned();
    let trailing = said(Some(list.trailing()));
    let last = list.len().checked_sub(1).and_then(|at| list.get_mut(at));
    let mut after = String::new();
    let mut before = trailing.clone();
    if let Some(last) = last {
        before = said(last.decor().prefix());
        after = said(last.decor().suffix());
        last.decor_mut().set_suffix("");
    }
    after += &trailing;
    let (behind, below) = after.split_at(after.find('\n').unwrap_or(after.len()));
    let own_line = before.contains('\n') || below.contains('\n') || behind.contains('#');
    let mut v = Value::from(value);
    if own_line {
        let indent = match before.rsplit_once('\n') {
            Some((_, indent)) if !list.is_empty() => indent,
            _ => "    ",
        };
        *v.decor_mut() = Decor::new(format!("{}\n{indent}", behind.trim_end()), "");
        let below = if below.is_empty() { "\n" } else { below }.to_owned();
        list.push_formatted(v);
        list.set_trailing(below);
    } else {
        let space = if list.is_empty() { "" } else { " " };
        *v.decor_mut() = Decor::new(space, "");
        list.push_formatted(v);
        list.set_trailing(behind);
    }
}

/// Writes the plugin `want` into `industry.toml`, whose text was `shown`, all of
/// it or nothing, when `agreed` is Ok: it is asked once the new text stands.
/// Err when the file is no longer the text a person was shown.
pub fn plugin_put(
    repo: &Path,
    shown: &str,
    want: &crate::Plugin,
    agreed: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let (folder, file_name) = checkout::folder(repo, crate::INDUSTRY_FILE)?;
    let changed = edit_plugin_put(shown, want)?;
    agreed()?;
    let (text, kept) = folder.read(&file_name)?;
    if text != shown {
        return Err(CHANGED.to_owned());
    }
    write_checked(repo, &folder, &file_name, &kept, &text, &changed)
}

/// `industry.toml` with the gateway's `adapter_cert` set to `cert`, keeping
/// the comments and layout around the line. Fails unless the key is there
/// to set: an edit never gives a new name to a setting the file does not
/// hold.
pub(crate) fn edit_adapter_cert(text: &str, cert: &str) -> Result<String, String> {
    let mut doc = parse(text, "industry.toml")?;
    let gateway = doc
        .as_table_mut()
        .get_mut("gateway")
        .ok_or("industry.toml: no [gateway] table")?
        .as_table_mut()
        .ok_or("industry.toml: gateway is not a table")?;
    if gateway.get("adapter_cert").is_none() {
        return Err("industry.toml: gateway adapter_cert is not set".to_owned());
    }
    put(gateway, "adapter_cert", cert);
    Ok(doc.to_string())
}

/// Set the gateway's `adapter_cert` in the instance's `industry.toml` to
/// `cert`, and return the file's path. For tests and setup tooling working
/// over a copy, never for a command: a command edits through the checked
/// edits, which load the settings and refuse what they cannot use. This
/// writes without loading the settings to check the change, as the copy it
/// serves is the shipped example whose named certificate is the very file
/// missing until the caller writes it: the settings do not load before the
/// edit, so the load's refusal would stop the one change that lets them.
/// The copy of a shipped example that tries the adapter upstream asks for
/// it first: the commented lines the opt in of tehas-app/tehas-industry#2834
/// left out ([`ask_the_copy`]) come back plain, and only then does the
/// certificate line take its path.
pub fn adapter_cert_set(repo: &Path, cert: &Path) -> Result<PathBuf, String> {
    ask_the_copy(repo)?;
    let (folder, file_name) = checkout::folder(repo, "industry.toml")?;
    let (text, kept) = folder.read(&file_name)?;
    let text = edit_adapter_cert(&text, &cert.display().to_string())?;
    folder.write(&file_name, &text, &kept)?;
    Ok(repo.join("industry.toml"))
}

/// The copy asks for the adapter upstream: the lines the shipped example
/// leaves commented (tehas-app/tehas-industry#2834) come back plain, the
/// gateway's four listener lines in `industry.toml` and acme-web's client
/// pair in its `factory.toml`, so a copy served by [`adapter_cert_set`] is
/// a settings tree that asked for the path and loads. Never for a command:
/// the opt in is the factory's own setting, asked of it by its words,
/// never written by industry. Writes as [`adapter_cert_set`] does, without
/// loading, for its reason: the copy's load stands on the very lines these
/// put back. A key the copy holds in neither form stays missing, to be
/// refused there, by the settings' own words. A tree that holds one of the
/// two files or neither, as the certificate line alone was served before
/// the ask, is served so still: what is not there is left out.
fn ask_the_copy(repo: &Path) -> Result<(), String> {
    for (name, keys) in [
        (
            "industry.toml",
            [
                "adapter_listen",
                "adapter_name",
                "adapter_cert",
                "adapter_cert_key",
            ]
            .as_slice(),
        ),
        (
            "factories/acme-web/factory.toml",
            ["adapter_client_cert", "adapter_client_key"].as_slice(),
        ),
    ] {
        let Ok((folder, file_name)) = checkout::folder(repo, name) else {
            continue;
        };
        let Ok((text, kept)) = folder.read(&file_name) else {
            continue;
        };
        let mut asked = String::with_capacity(text.len());
        for line in text.split_inclusive('\n') {
            let bare = line.trim_start().strip_prefix('#').map(str::trim_start);
            match bare {
                Some(b) if keys.iter().any(|k| b.starts_with(&format!("{k} ="))) => {
                    let at = line.find(b).expect("the plain text stands in its own line");
                    asked.push_str(&line[at..]);
                }
                _ => asked.push_str(line),
            }
        }
        folder.write(&file_name, &asked, &kept)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! The text edits under factory add, factory set and pool set: that
    //! they keep comments and other keys.

    use super::*;

    /// Not a law: the process that the next law runs and kills. It does
    /// nothing in a run of the tests.
    #[test]
    fn helper_keeps_a_copy_s_folder_until_it_ends() {
        use std::io::Write;
        if std::env::var_os("INDUSTRY_SCRATCH_HELPER").is_none() {
            return;
        }
        let kept = Scratch::new().unwrap();
        std::fs::write(kept.0.join("file"), "text").unwrap();
        // Straight to the pipe: the test harness captures `println!`.
        let mut out = std::io::stdout().lock();
        writeln!(out, "\nkept {}", kept.0.display()).unwrap();
        out.flush().unwrap();
        drop(out);
        let _ = std::io::stdin().read_line(&mut String::new());
    }

    #[test]
    fn an_edit_s_folder_stays_while_its_run_lives_and_goes_once_it_was_killed() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        let tmp = testing::TestDir::new("industry-clear-edit");
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        let cleared = || {
            let mut lines = Vec::new();
            let me = files::effective_uid(&status);
            files::clear_left_in(&tmp, me, scratch_pid, &mut |l| lines.push(l.to_owned()));
            lines
        };
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "edit::tests::helper_keeps_a_copy_s_folder_until_it_ends",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("INDUSTRY_SCRATCH_HELPER", "1")
            .env("TMPDIR", tmp.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let kept = std::io::BufReader::new(child.stdout.take().unwrap())
            .lines()
            .find_map(|l| l.unwrap().strip_prefix("kept ").map(PathBuf::from))
            .expect("the helper made its folder");
        let while_it_lives = cleared();
        let stayed = kept.join("file").exists();
        let locked = files::hold_folder(&kept).is_none();
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(stayed, "the folder of a run that lives was removed");
        assert!(locked, "no lock is on the folder");
        assert_eq!(while_it_lives, [""; 0]);
        assert!(kept.join("file").exists(), "a killed run leaves its folder");
        let lines = cleared();
        assert!(
            !kept.exists(),
            "the folder of a killed run stays: {lines:?}"
        );
        assert_eq!(
            lines,
            [format!(
                "removed from {} the temporary folders that an earlier run left: {}",
                tmp.display(),
                kept.file_name().unwrap().to_str().unwrap()
            )]
        );
    }

    #[test]
    fn only_the_name_an_edit_gives_its_folder_is_read_as_one() {
        assert_eq!(scratch_pid("industry-settings.12.3"), Some(12));
        for other in [
            "industry-settings.12",
            "industry-settings.12.",
            "industry-settings.+12.3",
            "industry-settings.012.3",
            "industry-settings.12.03",
            "industry-settings.12.3.4",
            "industry-settings.12.3-old",
            "industry-settings-12-3",
            "industry-settings-check-12",
            "my-industry-settings.12.3",
        ] {
            assert_eq!(scratch_pid(other), None, "{other}");
        }
    }

    const INDUSTRY: &str = r#"# The pools and the sizes.
[adapter]
app_id = 123456

[backend]
kind = "incus"
user = "tehas"
platform = "/srv/tehas"

[pool.main]
ceiling = 4 # model servers allow four

[size.small]
cpus = 4
memory_gib = 8
concurrency = 1
"#;

    const FACTORY: &str =
        "# acme's web shop\ntag = \"v0.8.0\"\npool = \"main\"\nsize = \"small\"\n";

    #[test]
    fn a_factory_edit_keeps_comments_and_other_keys() {
        let out = edit_factory(
            FACTORY,
            &FactoryChange {
                tag: Some("v0.9.0".to_owned()),
                priority: Some("low".to_owned()),
                ..FactoryChange::default()
            },
        )
        .unwrap();
        assert_eq!(
            out,
            "# acme's web shop\ntag = \"v0.9.0\"\npool = \"main\"\nsize = \"small\"\npriority = \"low\"\n"
        );
    }

    #[test]
    fn a_pool_edit_keeps_comments_and_a_new_pool_needs_a_ceiling() {
        let out = edit_pool(INDUSTRY, "main", None, Some(3600), None).unwrap();
        assert!(
            out.contains("ceiling = 4 # model servers allow four\nmax_wait = 3600"),
            "{out}"
        );
        assert!(out.starts_with("# The pools and the sizes."));
        assert!(
            edit_pool(INDUSTRY, "slow", None, Some(60), None)
                .unwrap_err()
                .contains("--ceiling")
        );
        let out = edit_pool(INDUSTRY, "slow", Some(1), None, None).unwrap();
        assert!(out.contains("[pool.slow]\nceiling = 1"), "{out}");
    }

    /// A budget set on a pool keeps the comments and the other keys, and the
    /// span it does not name is not written: settings refuses a budget with both.
    #[test]
    fn a_pool_budget_edit_writes_one_span_and_loads() {
        let out = edit_pool(
            INDUSTRY,
            "main",
            None,
            None,
            Some(Some(crate::Budget {
                tokens_per_day: Some(4_000_000),
                tokens_per_month: None,
            })),
        )
        .unwrap();
        assert!(
            out.contains("ceiling = 4 # model servers allow four"),
            "{out}"
        );
        assert!(
            out.contains("[pool.main.budget]\ntokens_per_day = 4000000"),
            "{out}"
        );
        assert!(!out.contains("tokens_per_month"), "{out}");
    }

    #[test]
    fn a_factory_app_is_set_and_taken_out_as_github_app_id_and_slug() {
        let with = |app: Option<(u64, &str)>| FactoryChange {
            app: Some(app.map(|(app_id, slug)| crate::FactoryAdapter {
                app_id,
                slug: slug.to_owned(),
            })),
            ..FactoryChange::default()
        };
        let out = edit_factory(FACTORY, &with(Some((77, "acme-web")))).unwrap();
        assert_eq!(
            out,
            format!("{FACTORY}\n[adapter]\napp_id = 77\nslug = \"acme-web\"\n")
        );
        let out = edit_factory(&out, &with(Some((78, "acme-web-2")))).unwrap();
        assert!(
            out.ends_with("[adapter]\napp_id = 78\nslug = \"acme-web-2\"\n"),
            "{out}"
        );
        assert_eq!(edit_factory(&out, &with(None)).unwrap(), FACTORY);
    }

    /// A line the edit cannot parse is refused with the parser's error,
    /// which quotes the line: a token on it is hidden, plain, behind a
    /// written line end or behind a colour code, and the line's number is
    /// still said.
    #[test]
    fn a_broken_line_is_refused_without_its_secret() {
        let sample = redact::secret_samples()
            .into_iter()
            .find(|s| s.shape == redact::Shape::HostToken)
            .expect("the corpus has a host's token");
        let mut shown = Vec::new();
        for before in ["", r"x\n", "\u{1b}[31m"] {
            let broken = format!("# a note\n[adapter]\nnote = {before}{}\n", sample.value);
            for e in [
                edit_factory(&broken, &FactoryChange::default()).unwrap_err(),
                edit_pool(&broken, "main", Some(4), None, None).unwrap_err(),
                edit_adapter_cert(&broken, "/etc/cert.pem").unwrap_err(),
            ] {
                assert!(e.contains("line 3"), "{before:?}: {e}");
                shown.extend(sample.shows_in(&e).then_some(e));
            }
        }
        assert!(shown.is_empty(), "the token shows in {shown:#?}");
    }

    /// A rename replaces a link, never follows one: a link put in the
    /// file's place after the read is taken away, and what it named is left
    /// alone.
    #[test]
    fn a_link_put_in_its_place_after_the_read_is_replaced_not_followed() {
        let root = testing::TestDir::new("settings-edit-link");
        let file = root.join("industry.toml");
        std::fs::write(&file, INDUSTRY).unwrap();
        let (folder, name) = checkout::folder(&root, "industry.toml").unwrap();
        let (_, kept) = folder.read(&name).unwrap();
        let elsewhere = testing::TestDir::new("settings-edit-link-outside");
        let outside = elsewhere.join("file");
        std::fs::write(&outside, "never written\n").unwrap();
        std::fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&outside, &file).unwrap();
        folder.write(&name, "changed\n", &kept).unwrap();
        assert_eq!(
            std::fs::read_to_string(&outside).unwrap(),
            "never written\n"
        );
        assert!(!std::fs::symlink_metadata(&file).unwrap().is_symlink());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "changed\n");
    }
}
