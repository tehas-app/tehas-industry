//! `industry upgrade`'s rewrite of a 1.0.x settings tree to the 2.0 form
//! (plan `docs/plans/2026-11-22-clean-house.md`, "The config check").
//!
//! Through 2.x a key that 1.0 accepted and 2.0 removes is ignored, not
//! refused (owner, 2026-11-25): the loader takes it with a note and reads
//! nothing of it, so the rewrite leaves industry.toml and factory.toml as
//! they are. A 1.0.x program's upgrade runs no rewrite at all, only the new
//! release's settings check, and then the new release loads the tree as it
//! is: a key the rewrite took out would load in the check and be refused
//! after the swap. So the rewrite changes a file only where 2.0 reads the
//! new form and 1.0.x reads it too, or nothing reads the old one:
//!
//! - A setting under millwright's name before the rename
//!   ([`OLD_MILLWRIGHT_NAME`]) in a factory's `instance.env`: dropped
//!   ([`rewrite_instance_env`]). tehas 2.0 refuses one. 1.0 refused one
//!   only in a factory millwright decides for, so another factory may still
//!   hold one, which nothing reads. Every other line a 1.0.x factory may
//!   hold that tehas 2.0 no longer reads (energy use, the cycle's
//!   attachments, the review loop, the wiki, the prototype lab, outsource,
//!   the millwright's grant, the host panel, the spec mark) stays: tehas 2.0
//!   loads it with a warning, and tehas 1.x still reads it.
//! - `INDUSTRY_GITHUB_APP_ID`, the secret 1.0 read the app's ID from while
//!   industry.toml had no table for the app: moved into that table in
//!   industry.toml when the file holds it under neither name
//!   ([`Rewrite::move_app_id`]), then unset from every layer
//!   ([`unused_secrets`]). The move edits the table a file already has,
//!   under the old name or the new, and never moves or renames it: only a
//!   file with neither gets a table, and that one takes the new name the
//!   carry table keeps. 1.0 chose `[github] app_id`
//!   whenever it was set, and the secret only without it, so with both set
//!   the setting stays and each layer whose secret held another value says
//!   so as it is unset. Without `[github]`, 1.0 read the shared layer's
//!   value for the upgrade and every part, but a part's own layer over it, so
//!   a part's layer that held another value, or a value only outside the
//!   shared layer, stops the upgrade: 2.0 acts as one app.
//!
//! The upgrade also carries ([`copy_carried`]): 2.1 refuses 2.0's names for
//! Obeya's settings and 2.0 refuses 2.1's, so a host running Obeya on 2.0
//! loads nothing under either release while both are written (#2335). The
//! carry takes 2.0's names out of the copy the upgrade makes, and of the
//! checkout through [`Rewrite::write_in`], quoting the lines it took so the
//! person writes them in 2.1's names afterwards: the carried settings are
//! ones 2.0 reads and 2.1 reads, which is the doctrine above, since nothing
//! reads the old form once the swap is done. The plain [`copy`] and
//! [`rewrite`] carry nothing: a check of settings someone was given judges
//! them as they are.
//!
//! The secrets 2.0 reads none of are unset from every layer of industry's
//! secrets ([`unused_secrets`]):
//!
//! - `GH_CYCLE_TOKEN`. `factory create` already keeps it out of a factory's
//!   tokens.
//! - A secret under the workshop's names before the renames, foreman's or
//!   the chat era's. Nothing reads one.
//! - `INDUSTRY_GATEWAY_KEY_MCP_CALLER`, the caller key of industry's own MCP
//!   server, which 2.0 removes with `[mcp]`.
//! - `INDUSTRY_DEPLOY_TOKEN`, the deploy token of an app of `[[app]]`, which
//!   2.0 removes. 1.0 kept it in the app's own layer, `<app>.env`, which is
//!   no factory's, so the upgrade reads each app's layer too
//!   ([`Rewrite::app_layers`]) while industry.toml holds `[[app]]`.
//! - The concierge's gateway key and its keys to the factories' MCP
//!   servers ([`GONE_CONCIERGE_KEY`], [`GONE_CONCIERGE_MCP_KEYS`]), which
//!   2.0 removes with the concierge.
//! - A secret of the per-role apps before the one app in `[github]`, and
//!   millwright's own token. 1.0 refused each in the shared layer at upgrade
//!   and in a factory's tokens at create, but `industry secrets set` took
//!   one and an upgrade read no factory's layer, so a 1.0.x layer may still
//!   hold one.
//!
//! The rewrite of a file's text is pure ([`rewrite_instance_env`],
//! [`move_app_id`]). [`rewrite`] reads a tree, and [`Rewrite::write`] and
//! [`copy`] are the places that write.

use std::collections::BTreeMap;
use std::fmt;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item};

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

/// The variable 1.0 named for the caller's key of industry's own MCP server.
/// An operator set it by hand, so a 1.0.x layer may hold it.
const MCP_CALLER_KEY: &str = "INDUSTRY_GATEWAY_KEY_MCP_CALLER";

/// The array of tables of the apps epic #415 would deploy, which 2.0
/// ignores.
const APP_TABLE: &str = "app";

/// The variable 1.0 named for an app's deploy token, in the app's own layer.
/// An operator set it by hand, so a 1.0.x layer may hold it.
const DEPLOY_TOKEN: &str = "INDUSTRY_DEPLOY_TOKEN";

/// An app of industry.toml's `[[app]]`, as the rewrite reports it.
struct App {
    /// Its `name`, as written, when it is a string.
    name: Option<String>,
}

impl App {
    /// The name of the layer 1.0 read its deploy token from: a project name
    /// that is none of industry's own, as 1.0's project_layer checked it.
    fn layer(&self) -> Option<&str> {
        self.name
            .as_deref()
            .filter(|n| crate::is_name(n) && crate::reserved_factory_name(n).is_none())
    }
}

/// The apps in industry.toml's `[[app]]`, in file order. An entry without a
/// name, or with one that is no project name, is still an app, with no
/// layer.
fn apps_of(doc: &DocumentMut) -> Vec<App> {
    let Some(apps) = doc.get(APP_TABLE) else {
        return Vec::new();
    };
    let app = |t: Option<&dyn toml_edit::TableLike>| App {
        name: t
            .and_then(|t| t.get("name"))
            .and_then(Item::as_str)
            .map(str::to_owned),
    };
    if let Some(a) = apps.as_array_of_tables() {
        a.iter()
            .map(|t| app(Some(t as &dyn toml_edit::TableLike)))
            .collect()
    } else if let Some(a) = apps.as_array() {
        a.iter()
            .map(|v| app(v.as_inline_table().map(|t| t as &dyn toml_edit::TableLike)))
            .collect()
    } else {
        Vec::new()
    }
}

/// millwright's name before the rename, as a factory's setting carries it:
/// `TEHAS_<old>_<rest>`. Spelled apart so that retired.names, which lists
/// the whole prefix, does not match it.
const OLD_MILLWRIGHT_NAME: &str = "FIXER";

/// Whether `name` is a factory's setting under [`OLD_MILLWRIGHT_NAME`].
fn under_old_millwright_name(name: &str) -> bool {
    name.strip_prefix("TEHAS_")
        .and_then(|r| r.split_once('_'))
        .is_some_and(|(old, rest)| old == OLD_MILLWRIGHT_NAME && !rest.is_empty())
}

/// What is said of a line of a factory's `instance.env` that 2.0 drops, or
/// None for a line that stays.
fn dropped_from_instance_env(name: &str) -> Option<String> {
    under_old_millwright_name(name).then(|| {
        format!("{name} dropped: millwright's name before the rename, which nothing reads")
    })
}

/// A factory's `instance.env` in the 2.0 form, and what changed: every line
/// that sets names under [`OLD_MILLWRIGHT_NAME`] and nothing else goes, as
/// the shell reads the file (`env_lines`), and every other line stays as it
/// was. A commented line and a line of a here document set nothing and
/// stay.
pub(crate) fn rewrite_instance_env(text: &str) -> (String, Vec<String>) {
    let mut changes: Vec<String> = Vec::new();
    let mut kept = String::with_capacity(text.len());
    for (line, names) in crate::env_lines(text) {
        if names.is_empty() || !names.iter().all(|n| under_old_millwright_name(n)) {
            kept.push_str(line);
            continue;
        }
        for what in names.iter().filter_map(|n| dropped_from_instance_env(n)) {
            if !changes.contains(&what) {
                changes.push(what);
            }
        }
    }
    (kept, changes)
}

/// The secrets of the per-role apps before the one app in `[github]`, and
/// millwright's own token: industry acts as the app, never as a user.
const ROLE_APP_SECRETS: [&str; 7] = [
    "INDUSTRY_GITHUB_APP_INSTALLATION",
    "INDUSTRY_WORKSHOP_APP_KEY",
    "INDUSTRY_WORKSHOP_CLIENT_ID",
    "INDUSTRY_WORKSHOP_CLIENT_SECRET",
    "INDUSTRY_CONCIERGE_APP_KEY",
    "INDUSTRY_OAUTH_CLIENT_SECRET",
    "INDUSTRY_MILLWRIGHT_TOKEN",
];

/// The concierge's key at the gateway, under its caller name.
const GONE_CONCIERGE_KEY: &str = "INDUSTRY_GATEWAY_KEY_CONCIERGE";
/// What each of the concierge's keys to a factory's MCP server was named
/// with, the factory's name after it.
const GONE_CONCIERGE_MCP_KEYS: &str = "INDUSTRY_CONCIERGE_MCP_KEY_";

/// The workshop's names before the renames, as a secret's name carries them:
/// `INDUSTRY_<old>_<rest>`. 1.0 refused such a secret with a workshop but not
/// without one, so a 1.0.x layer may still hold one.
const OLD_WORKSHOP_NAMES: [&str; 2] = ["FOREMAN", "CHAT"];

/// Whether `name` is a secret under one of [`OLD_WORKSHOP_NAMES`].
fn under_old_workshop_name(name: &str) -> bool {
    name.strip_prefix("INDUSTRY_")
        .and_then(|r| r.split_once('_'))
        .is_some_and(|(old, rest)| OLD_WORKSHOP_NAMES.contains(&old) && !rest.is_empty())
}

/// The names in a layer of industry's secrets that 2.0 does not read, each
/// with what the upgrade says as it unsets it: `GH_CYCLE_TOKEN`, which tehas
/// refuses since v0.27.0, every secret under the workshop's names before
/// the renames, which no release since 0.37.x reads, and the secrets of the
/// per-role apps ([`ROLE_APP_SECRETS`]), which 1.0 refused, the caller
/// key of industry's own MCP server ([`MCP_CALLER_KEY`]), an app's deploy
/// token ([`DEPLOY_TOKEN`]) and the concierge's keys. A commented line sets
/// nothing.
pub fn unused_secrets(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let set = text
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(crate::envfile::sets);
    for name in set {
        if out.iter().any(|(n, _)| n == name) {
            continue;
        }
        if let Some(why) = why_unused(name) {
            out.push((name.to_owned(), why));
        }
    }
    out
}

/// What the upgrade says as it unsets `name`, or None for a name it keeps.
fn why_unused(name: &str) -> Option<String> {
    if name == crate::CYCLE_TOKEN {
        Some(format!(
            "{name} unset: tehas no longer takes it, and 2.0 does not read it"
        ))
    } else if under_old_workshop_name(name) {
        Some(format!(
            "{name} unset: the workshop's name before the renames, which 2.0 does not read"
        ))
    } else if ROLE_APP_SECRETS.contains(&name) {
        Some(format!(
            "{name} unset: industry acts as the one app in [github], and 2.0 does not read it"
        ))
    } else if name == MCP_CALLER_KEY {
        Some(format!(
            "{name} unset: the caller key of industry's own MCP server, which 2.0 removes"
        ))
    } else if name == GONE_CONCIERGE_KEY
        || name
            .strip_prefix(GONE_CONCIERGE_MCP_KEYS)
            .is_some_and(|f| !f.is_empty())
    {
        Some(format!(
            "{name} unset: a key of the concierge, which 2.0 removes"
        ))
    } else if name == DEPLOY_TOKEN {
        Some(format!(
            "{name} unset: the deploy token of an app of [[{APP_TABLE}]], which 2.0 removes"
        ))
    } else if name == OLD_APP_ID {
        // No file is in sight to name: the line speaks the era's own name,
        // as the rest of the unset's words do.
        Some(app_id_unset(table_names().0))
    } else {
        None
    }
}

/// Whether `industry upgrade` unsets a secret named `name` ([`unused_secrets`]).
/// No setting may name one for a live key: the upgrade would delete it.
pub(crate) fn is_unused_secret(name: &str) -> bool {
    why_unused(name).is_some()
}

/// The secret 1.0 read the app's ID from while industry.toml had no
/// `[github]`: `industry github setup` wrote it in the shared layer, and a
/// command read it from the layers it was given, a part's own over the
/// shared one. 2.0 reads the ID from the App's table alone. The rewrite
/// names the secret to move it, so it stays off retired.names.
const OLD_APP_ID: &str = "INDUSTRY_GITHUB_APP_ID";

/// The App's table under both of its names, the old one first, as the
/// carry row keeps the pair: a file holding the table under either name
/// holds the table, and a command that moves the app's ID edits it there.
/// The rewrite never moves or renames a table; only a file with neither
/// name gets one, and that one takes the new name.
fn table_names() -> (&'static str, &'static str) {
    crate::carry::CARRY
        .iter()
        .find(|(kind, _, _)| *kind == "setting")
        .map_or(("[github]", "[adapter]"), |(_, old, new)| (old, new))
}

/// A carried table name as the TOML file writes it, without its brackets:
/// `[adapter]` is the table `adapter`.
fn table_key(name: &str) -> &str {
    name.trim_matches(&['[', ']'][..])
}

/// The run that reads the app's ID out of the old-named secret says the
/// carry's notice for it, once per run whatever the number of layers and
/// reads. The line names the variable, never any value it holds.
fn notice_app_id(layers: &[(String, String)]) {
    if layers
        .iter()
        .any(|(_, text)| crate::envfile::value_of(text, OLD_APP_ID).is_some())
    {
        crate::secret_notice(crate::AppSecret::Id);
    }
}

/// What the upgrade says as it unsets [`OLD_APP_ID`] from a layer whose
/// value was the app's ID, or that nothing read: the ID lives in the table
/// named, under the name that file holds it. Where no file is in sight, as
/// in [`unused_secrets`], the name is the era's own.
fn app_id_unset(table: &str) -> String {
    format!(
        "{OLD_APP_ID} unset: the app's ID is {table} app_id in industry.toml, and 2.0 reads it only there"
    )
}

/// An app's ID as 1.0 read it from [`OLD_APP_ID`]: the value trimmed, a
/// whole number above 0.
fn app_id_value(v: &str) -> Option<u64> {
    v.trim().parse::<u64>().ok().filter(|id| *id > 0)
}

/// A value of [`OLD_APP_ID`] as a message shows it: the ID, or that it is
/// none, never the text itself.
fn shown(v: &str) -> String {
    app_id_value(v).map_or_else(|| "no app ID".to_owned(), |id| id.to_string())
}

/// The command that unsets [`OLD_APP_ID`] from the layer named `layer`
/// (`industry.env`, or `<name>.env`).
fn unset_command(layer: &str) -> String {
    match layer.strip_suffix(".env") {
        Some(name) if name != "industry" => {
            format!("industry secrets unset {OLD_APP_ID} --factory {name}")
        }
        _ => format!("industry secrets unset {OLD_APP_ID}"),
    }
}

/// What the move of [`OLD_APP_ID`] makes of industry.toml, and what each
/// layer's unset of it says.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Moved {
    /// industry.toml with the app's ID added to the App table under its new
    /// name, and the change said, when the ID moved there.
    pub(crate) industry: Option<(String, String)>,
    /// For each layer, in the order given, the secret's name and what its
    /// unset says: None for a layer that does not hold it.
    pub(crate) unset: Vec<Option<(String, String)>>,
}

/// Move [`OLD_APP_ID`] into industry.toml's App table, keeping 1.0's
/// choice. `layers` are the layers 1.0 read the ID from, each by its file name
/// with its text, the shared layer (`industry.env`) first.
///
/// With the table in the file under either name, the ID is already read
/// from it, so industry.toml stays, and a layer whose secret held another
/// value, or no app ID, says so as it is unset; what is said names the
/// table the file holds, under the name the file holds it. With the table
/// under neither name, 1.0 acted as the shared layer's value, and as a
/// part's own layer's for that part: the shared value goes into the table's
/// `app_id` under the new name, which only such a file then holds, when
/// every other layer that holds the secret agrees. A shared value that is
/// no app ID, a value found only outside the shared layer, or two values
/// that differ, is refused, since 2.0 acts as one app and the rewrite
/// never picks one.
pub(crate) fn move_app_id(industry: &str, layers: &[(String, String)]) -> Result<Moved, String> {
    let mut doc = industry.parse::<DocumentMut>().map_err(|e| e.to_string())?;
    let held: Vec<Option<String>> = layers
        .iter()
        .map(|(_, text)| crate::envfile::value_of(text, OLD_APP_ID))
        .collect();
    let named = |why: String| (OLD_APP_ID.to_owned(), why);
    let plain = |h: &Option<String>, table: &str| h.as_ref().map(|_| named(app_id_unset(table)));
    let (old_table, new_table) = table_names();
    if held.iter().all(Option::is_none) {
        return Ok(Moved {
            industry: None,
            unset: held.iter().map(|h| plain(h, old_table)).collect(),
        });
    }
    // The loader takes the table of the new name when a file holds both,
    // so the new name answers for the app first. A file holding the table
    // under either name holds the table: the move edits that table alone,
    // and no table is ever moved or renamed.
    let table_held = [
        (new_table, table_key(new_table)),
        (old_table, table_key(old_table)),
    ]
    .into_iter()
    .find(|(_, key)| doc.get(key).is_some());
    if let Some((table, key)) = table_held {
        // A table the loader refuses is its to judge; 1.0 refused it too.
        let set = doc
            .get(key)
            .and_then(|t| t.get("app_id"))
            .and_then(Item::as_integer)
            .and_then(|i| u64::try_from(i).ok());
        // A file under the new name was written after the rename, which
        // 1.0 never read: what is said of a differing layer then names
        // what 2.0 acts as, not what 1.0 acted as.
        let acted = |id| {
            if key == table_key(new_table) {
                format!("industry.toml holds {table} app_id = {id}, and 2.0 acts as it")
            } else {
                format!("1.0 acted as {table} app_id = {id} instead, as 2.0 does")
            }
        };
        let unset = held
            .iter()
            .zip(layers)
            .map(|(h, (layer, _))| {
                let v = h.as_deref()?;
                Some(named(match set {
                    Some(id) if app_id_value(v) != Some(id) => format!(
                        "{OLD_APP_ID} unset: {layer} held {}, and {}",
                        shown(v),
                        acted(id)
                    ),
                    _ => app_id_unset(table),
                }))
            })
            .collect();
        return Ok(Moved {
            industry: None,
            unset,
        });
    }
    let shared = layers.first().map_or("industry.env", |(n, _)| n.as_str());
    let Some(value) = held.first().cloned().flatten() else {
        let layer = held
            .iter()
            .zip(layers)
            .find(|(h, _)| h.is_some())
            .map_or(shared, |(_, (n, _))| n.as_str());
        return Err(format!(
            "industry.toml has no {new_table}, and {OLD_APP_ID} is in {layer} but not in {shared}: \
             1.0 read the app's ID from {shared} for the upgrade and every part but {layer}'s, \
             and 2.0 acts as one app; add {new_table} app_id in a pull request, or {}",
            unset_command(layer)
        ));
    };
    let Some(id) = app_id_value(&value) else {
        return Err(format!(
            "industry.toml has no {new_table}, and {OLD_APP_ID} in {shared} is not an app ID: \
             add {new_table} app_id = <the app's ID> in a pull request"
        ));
    };
    for (h, (layer, _)) in held.iter().zip(layers).skip(1) {
        if let Some(v) = h
            && app_id_value(v) != Some(id)
        {
            return Err(format!(
                "industry.toml has no {new_table}, and {OLD_APP_ID} is {id} in {shared} but {} in \
                 {layer}: 1.0 acted as {layer}'s value for its part and as {id} for the rest, \
                 and 2.0 acts as one app; {} if {id} is the app, or add {new_table} app_id in a \
                 pull request",
                shown(v),
                unset_command(layer)
            ));
        }
    }
    // Only here, where the file holds the table under neither name, is a
    // table made: and it takes the new name alone, never the era's old one.
    let mut adapter = toml_edit::Table::new();
    adapter.insert(
        "app_id",
        toml_edit::value(i64::try_from(id).map_err(|_| format!("{id} is too large"))?),
    );
    doc.insert(table_key(new_table), Item::Table(adapter));
    let what = format!(
        "{new_table} app_id = {id} added: the app's ID, from {OLD_APP_ID} in {shared}, which 1.0 \
         read while industry.toml had no {new_table}; 2.0 reads it only here, and the workshop, \
         which reads its own clone of the settings repository, waits until a pull request adds \
         it there"
    );
    Ok(Moved {
        industry: Some((doc.to_string(), what)),
        unset: held.iter().map(|h| plain(h, new_table)).collect(),
    })
}

/// What [`Rewrite::move_app_id`] gives: the app's ID as industry.toml
/// writes it in the App table, and each layer's unset of [`OLD_APP_ID`].
type AppIdMoved = (Option<u64>, Vec<Option<(String, String)>>);

/// 2.0's names for Obeya's settings taken out of `text`, and what each
/// taking says ([`copy_carried`], #2335): the `[obeya]` table with its
/// tables, and the `obeya` line under `[workshop]`, whose value the saying
/// quotes so the person knows what to write in 2.1's names. `top_level` is
/// as the refusals have it: industry.toml may hold `[obeya]`, a
/// factory.toml may not, and its line is left where a factory's own list
/// belongs. None when the file holds neither name, and for a file that is
/// no TOML: the loader judges what it cannot parse. A carried file is a
/// fixed point: it holds no 2.0 name for Obeya after the carry.
pub(crate) fn carry_obeya_out(text: &str, top_level: bool) -> Option<(String, Vec<String>)> {
    use crate::view::annex::{GUIDE_FROM_2_0, NAME, PLANT, section};
    let mut doc = text.parse::<DocumentMut>().ok()?;
    let guide = format!("deploy/README.md, {GUIDE_FROM_2_0:?}");
    let mut said: Vec<String> = Vec::new();
    if top_level && doc.get(NAME).is_some() {
        let held = doc
            .remove(NAME)
            .map_or(String::new(), |item| quote_obeya(text, &item));
        said.push(format!(
            "[{NAME}] taken out: 2.1 reads none of it, and 2.0 reads none of 2.1's names, so \
             what is left is what both releases read. Write these lines in 2.1's names in a \
             pull request on the settings repository ({guide}): the entry as {}, the plant's \
             settings under {}, the limits under {} and the release under {}. The lines \
             were:\n{held}",
            section(NAME, None),
            section(NAME, Some(PLANT)),
            section(NAME, Some("limits")),
            section(NAME, Some("release")),
        ));
    }
    let mut workshop = false;
    if let Some(w) = doc.get_mut("workshop").and_then(Item::as_table_mut)
        && let Some(v) = w.remove(NAME)
    {
        workshop = true;
        let on = v.as_bool().unwrap_or(false);
        let write = match (on, top_level) {
            (true, _) => format!("write annexes = [{NAME:?}] under [workshop]"),
            (false, true) => "nothing to write in its place".to_owned(),
            (false, false) => "write annexes = [] under [workshop], as without a list the \
                 factory takes industry.toml's"
                .to_owned(),
        };
        let was = v
            .as_bool()
            .map_or_else(|| v.to_string().trim().to_owned(), |b| b.to_string());
        said.push(format!(
            "[workshop] {NAME} = {was} taken out: 2.1 reads none of it. {write}, in the \
             same pull request ({guide})."
        ));
    }
    if workshop
        && doc
            .get("workshop")
            .and_then(Item::as_table)
            .is_some_and(|w| w.is_empty() && !w.is_dotted())
    {
        doc.remove("workshop");
    }
    (!said.is_empty()).then(|| (doc.to_string(), said))
}

/// The lines of the file that held 2.0's `[obeya]`, as the person wrote
/// them: from its header to the next header that is not one of its tables.
/// The item's own rendering, when the section was written another way
/// (dotted keys, an inline table) and no header names it.
fn quote_obeya(text: &str, item: &Item) -> String {
    use crate::view::annex::NAME;
    let mut held: Vec<&str> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        let header = line.trim_start();
        let mine = header == format!("[{NAME}]") || header.starts_with(&format!("[{NAME}."));
        if header.starts_with('[') {
            inside = mine;
        }
        if inside {
            held.push(line);
        }
    }
    if held.is_empty() {
        return format!("[{NAME}]\n{item}");
    }
    held.join("\n")
}

/// A settings tree rewritten to the 2.0 form, read but not written.
#[derive(Debug)]
pub struct Rewrite {
    files: Vec<(String, PathBuf, String)>,
    /// industry.toml's path and its text in the 2.0 form, changed or not.
    industry: (PathBuf, String),
    factories: Vec<String>,
    app_layers: Vec<String>,
    /// Every change, in file order.
    pub changes: Vec<Change>,
    /// What the copy read, when the rewrite is a copy's
    /// ([`copy`]): what [`Rewrite::write_in`] writes through.
    copied: Option<Copied>,
}

/// Each folder and file the copy read, by its path in the tree (the tree
/// itself as ""), as the device and the inode it was read from.
type Seen = BTreeMap<String, (u64, u64)>;

/// What the copy read: each folder it opened on the way from `/` down to
/// the tree ([`walked`]), the tree's own last, and what it read in the
/// tree, each as the device and the inode it was read from.
#[derive(Debug)]
struct Copied {
    way: Vec<(u64, u64)>,
    seen: Seen,
}

impl Rewrite {
    /// The factories of the tree, checked as the loader checks them: each
    /// a project name, and none of industry's own.
    pub fn factories(&self) -> &[String] {
        &self.factories
    }

    /// The apps of 1.0's `[[app]]` whose own layer of the secrets may hold
    /// a deploy token: each a project name that is no factory's and none of
    /// industry's own, as 1.0 checked them, in file order. 2.0 ignores
    /// `[[app]]` and the rewrite leaves it, so the upgrade reads these
    /// layers until it is taken out of the settings repository.
    pub fn app_layers(&self) -> &[String] {
        &self.app_layers
    }

    /// The files that change, by their paths in the tree.
    pub fn files(&self) -> Vec<&str> {
        self.files.iter().map(|(f, _, _)| f.as_str()).collect()
    }

    /// Write each file that changed, atomically and with its mode kept. A
    /// write that fails says which files were written before it and which
    /// were not.
    pub fn write(&self) -> Result<(), String> {
        write_files(&self.files, |_, path| {
            std::fs::metadata(path).map(|m| Kept {
                mode: m.permissions().mode() & 0o7777,
                owner: None,
            })
        })
    }

    /// Write each file that changed in the tree under `root` instead, at
    /// its path there: the rewrite of a copy ([`copy`]) applied
    /// to the tree it was copied from. As [`Rewrite::write`] otherwise, but
    /// each file is written through the folders as they are opened: each
    /// folder from `/` down to `root` as the copy walked it ([`walked`]),
    /// each folder from `root` down, and the file, opened without following
    /// a link and seen to be the one the copy read, the new text written to
    /// a name made new in that folder, given the owner and the group of the
    /// file it replaces, and moved over the file there. A folder or a file
    /// put in another's place since the copy, a link or not, stops it
    /// before any file is written. The file keeps its read and run bits and
    /// its owner's write bit, and no other.
    pub fn write_in(&self, root: &Path) -> Result<(), String> {
        let copied = self.copied.as_ref().ok_or_else(|| {
            "the rewrite was not read from a copy of the tree, so it is not written \
             there; no file was written"
                .to_owned()
        })?;
        let mut folders = Vec::new();
        let mut files = Vec::new();
        let mut kept = Vec::new();
        for (file, _, text) in &self.files {
            let (folder, at, keep) =
                as_copied(root, file, copied).map_err(|e| format!("{e}; no file was written"))?;
            files.push((file.clone(), at, text.clone()));
            kept.push(keep);
            folders.push(folder);
        }
        write_files(&files, |i, _| Ok(kept[i]))
    }

    /// Move [`OLD_APP_ID`] from the secrets into industry.toml's App table,
    /// as [`move_app_id`] decides from `layers`, each layer 1.0 read the
    /// app's ID from by its file name with its text, the shared one first.
    /// The table a file already has, under either name, keeps its name: the
    /// move edits that table alone and never moves or renames it, and only
    /// a file with neither gets the new name. It gives the app's ID as
    /// industry.toml then writes it, read as plain TOML for settings the
    /// loader cannot read, and, for each layer, the secret's name and what
    /// its unset says, None where it holds none: [`unused_secrets`] lists
    /// the secret with a plain line, and a layer whose value 1.0 did not
    /// act as says so instead. A refusal changes nothing. The run that
    /// reads the old-named secret says its notice once.
    pub fn move_app_id(&mut self, layers: &[(String, String)]) -> Result<AppIdMoved, String> {
        notice_app_id(layers);
        let moved =
            move_app_id(&self.industry.1, layers).map_err(|e| format!("industry.toml: {e}"))?;
        if let Some((text, what)) = moved.industry {
            let file = "industry.toml";
            match self.files.iter_mut().find(|f| f.0 == file) {
                Some(f) => f.2.clone_from(&text),
                None => self
                    .files
                    .insert(0, (file.to_owned(), self.industry.0.clone(), text.clone())),
            }
            let after = self
                .changes
                .iter()
                .rposition(|c| c.file == file)
                .map_or(0, |i| i + 1);
            self.changes.insert(
                after,
                Change {
                    file: file.to_owned(),
                    what,
                },
            );
            self.industry.1 = text;
        }
        // The ID is read from the table the file holds it under, the new
        // name answering when it holds both, as the loader reads it.
        let (old_table, new_table) = table_names();
        let written = self
            .industry
            .1
            .parse::<DocumentMut>()
            .ok()
            .and_then(|d| {
                let key = [table_key(new_table), table_key(old_table)]
                    .into_iter()
                    .find(|k| d.get(k).is_some())?;
                d.get(key)?.get("app_id")?.as_integer()
            })
            .and_then(|i| u64::try_from(i).ok())
            .filter(|id| *id > 0);
        Ok((written, moved.unset))
    }

    /// Why a release that runs no rewrite must not take this tree while
    /// `shared`, the text of the shared layer of the secrets
    /// (`industry.env`), holds [`OLD_APP_ID`]: the move this release's
    /// upgrade would make into industry.toml, or why it cannot make it.
    /// None when nothing would move. 1.0.x's upgrade runs only the new
    /// release's settings check, so the ID would reach 2.0 in no setting.
    /// It decides from the move's own answer, and changes nothing.
    pub fn unmoved_app_id(&self, shared: &str) -> Option<String> {
        let layers = [("industry.env".to_owned(), shared.to_owned())];
        notice_app_id(&layers);
        match move_app_id(&self.industry.1, &layers) {
            Err(e) => Some(format!("industry.toml: {e}")),
            Ok(moved) => moved.industry.map(|(_, what)| {
                format!(
                    "industry.toml: {what}; industry upgrade makes this change only from 2.0 \
                     on: make it in a pull request on the settings repository first"
                )
            }),
        }
    }
}

/// Write each of `files`, a path in the tree, where it is and its text,
/// atomically and with the mode, and the owner and the group when given,
/// that `keep` gives for its place in `files` and its path, as
/// [`Rewrite::write`] says.
fn write_files(
    files: &[(String, PathBuf, String)],
    keep: impl Fn(usize, &Path) -> std::io::Result<Kept>,
) -> Result<(), String> {
    for (i, (file, path, text)) in files.iter().enumerate() {
        let written = keep(i, path)
            .and_then(|k| written(path, text.as_bytes(), k))
            .map_err(|e| format!("{file}: {e}"));
        if let Err(e) = written {
            let done: Vec<&str> = files[..i].iter().map(|f| f.0.as_str()).collect();
            let left: Vec<&str> = files[i..].iter().map(|f| f.0.as_str()).collect();
            return Err(if done.is_empty() {
                format!("{e}; no file was written")
            } else {
                format!(
                    "{e}; written: {}; not written: {}",
                    done.join(", "),
                    left.join(", ")
                )
            });
        }
    }
    Ok(())
}

/// The tree under `root` rewritten to the 2.0 form. A file that cannot be
/// read, or is not TOML, or a factory directory the loader would refuse,
/// stops it with the reason. It writes nothing.
pub fn rewrite(root: &Path) -> Result<Rewrite, String> {
    rewrite_with(root, false)
}

/// [`rewrite`], and, when `carry`, 2.0's names for Obeya taken out of the
/// tree's files too ([`carry_obeya_out`], #2335).
fn rewrite_with(root: &Path, carry: bool) -> Result<Rewrite, String> {
    let file = "industry.toml";
    let text = std::fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"))?;
    let doc = text
        .parse::<DocumentMut>()
        .map_err(|e| format!("{file}: {e}"))?;
    let (dirs, problems) = crate::factory_dirs(root);
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    let mut out = Rewrite {
        files: Vec::new(),
        industry: (root.join(file), text),
        factories: Vec::new(),
        app_layers: Vec::new(),
        changes: Vec::new(),
        copied: None,
    };
    if carry && let Some((new, said)) = carry_obeya_out(&out.industry.1, true) {
        out.add(file.to_owned(), root.join(file), new.clone(), said);
        out.industry.1 = new;
    }
    for (name, dir) in dirs {
        if carry {
            let file = format!("factories/{name}/factory.toml");
            let path = dir.join("factory.toml");
            // A factory.toml that cannot be read, or is no TOML, is the loader's to judge.
            if let Ok(text) = std::fs::read_to_string(&path)
                && let Some((new, said)) = carry_obeya_out(&text, false)
            {
                out.add(file, path, new, said);
            }
        }
        let file = format!("factories/{name}/instance.env");
        let path = dir.join("instance.env");
        // A factory with no instance.env of its own is the loader's to judge.
        if path.is_file() {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))?;
            let (new, said) = rewrite_instance_env(&text);
            out.add(file, path, new, said);
        }
        out.factories.push(name);
    }
    for app in apps_of(&doc) {
        let Some(layer) = app.layer() else { continue };
        let known = out
            .factories
            .iter()
            .chain(&out.app_layers)
            .any(|n| n == layer);
        if !known {
            out.app_layers.push(layer.to_owned());
        }
    }
    Ok(out)
}

impl Rewrite {
    /// A file's rewrite, kept only when it changed something.
    fn add(&mut self, file: String, path: PathBuf, text: String, said: Vec<String>) {
        if said.is_empty() {
            return;
        }
        self.changes.extend(said.into_iter().map(|what| Change {
            file: file.clone(),
            what,
        }));
        self.files.push((file, path, text));
    }
}

/// Whether `dir` is an instance of industry's settings: it holds
/// industry.toml.
pub fn is_instance(dir: &Path) -> bool {
    dir.join("industry.toml").is_file()
}

/// Copy the tree under `root` to `copy`, a folder that must not be there
/// yet, all but `.git`, and, when `rewritten`, rewrite the copy and give
/// the rewrite. Rewritten, it is what `industry settings check`, the
/// upgrade's check of a new release and `cargo xtask config-check` load:
/// the rewrite is read from the copy alone, and its files are the copy's:
/// its [`Rewrite::write`] writes the copy again, and [`Rewrite::write_in`]
/// the tree under `root`, which this only reads. Not rewritten, it is
/// what root loads the settings from (`provision::layout::load_settings`): the
/// tree as it is, and None.
///
/// The copy follows no symbolic link: a link anywhere in the tree, or at
/// `root` itself or in any folder above it that another than root can
/// change ([`walked`]), and anything that is neither a file nor a folder,
/// stops it with the path. Root copies a tree the `industry` user can
/// change (the settings checkout is in that user's home), so a link there
/// could point it at a file only root may read, or at a folder of root's;
/// root reads the tree only through this copy, in a folder of its own. Each
/// folder is opened once and read through what was opened, and each file
/// is read only once it is seen to be the one that was looked at. Every
/// open follows no link and waits for nothing, and what it opened is seen
/// to be a file or a folder before a byte is read, so a name swapped for a
/// link, a pipe or a device meanwhile is refused, not followed or waited
/// on. A file with more than one name, a hard link, is refused too: its
/// other name may be outside the tree. A copied file keeps its read and
/// run bits and its owner's write bit, and no other.
pub fn copy(root: &Path, copy: &Path, rewritten: bool) -> Result<Option<Rewrite>, String> {
    let copied = copied(root, copy)?;
    if !rewritten {
        return Ok(None);
    }
    let mut rewrite = rewrite(copy)?;
    rewrite.copied = Some(copied);
    rewrite.write()?;
    Ok(Some(rewrite))
}

/// The tree under `root` copied to `copy`, a folder that must not be there
/// yet, all but `.git`, and carried to the form 2.0 and 2.1 both read: the
/// [`copy`] rewrite, and 2.0's names for Obeya taken out of the copy
/// ([`carry_obeya_out`], #2335). `industry upgrade` is the one carrier of
/// the host's settings: the returned rewrite, applied with
/// [`Rewrite::write_in`] once the upgrade's gates have passed, is what
/// takes 2.0's names out of the checkout before the swap, and the same
/// carried tree is what the new release's check judges. As [`copy`]
/// otherwise: the tree under `root` is only read, and the copy's rewrite
/// says every change.
pub fn copy_carried(root: &Path, copy: &Path) -> Result<Rewrite, String> {
    let copied = copied(root, copy)?;
    let mut rewrite = rewrite_with(copy, true)?;
    rewrite.copied = Some(copied);
    rewrite.write()?;
    Ok(rewrite)
}

/// The copy [`copy`] makes, and what it read.
fn copied(root: &Path, copy: &Path) -> Result<Copied, String> {
    if copy.starts_with(root) {
        return Err(format!(
            "{} is inside the settings it copies",
            copy.display()
        ));
    }
    copy_tree(root, copy).map_err(|e| format!("cannot copy the settings: {e}"))
}

/// What the copy found at a path of the tree, from a look that does not
/// follow a link.
enum Kind {
    Folder,
    File,
}

/// The tree under `from` copied to `to`, as [`copy`] says, and
/// what it read.
fn copy_tree(from: &Path, to: &Path) -> Result<Copied, String> {
    let (dir, top, way) = walked(Path::new("/"), from, ROOT)?;
    if let Some(above) = to.parent() {
        std::fs::create_dir_all(above).map_err(|e| format!("{}: {e}", above.display()))?;
    }
    std::fs::create_dir(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut seen = Seen::new();
    seen.insert(String::new(), (top.dev(), top.ino()));
    copy_folder(&dir, "", to, &mut seen)?;
    Ok(Copied { way, seen })
}

/// Root's number: the owner a folder must have for a link in it to be
/// followed on the way to the tree ([`walked`]).
pub(crate) const ROOT: u32 = 0;

/// The most links [`walked`] follows, as the kernel's own walk.
const LINKS: usize = 40;

/// What [`walked`] gives: the folder open, what it is, and the device and
/// the inode of each folder on the way to it, its own last.
type Walked = (std::fs::File, std::fs::Metadata, Vec<(u64, u64)>);

/// The folder `path` opened by every name from `from`, a folder of
/// `owner`'s, down, with what it is and the device and the inode of each
/// folder on the way, `path`'s own last. Each name is opened as
/// [`UNFOLLOWED`] says, through the folder above it ([`through`]), and
/// seen to be what a look that did not follow a link saw there. A link is
/// followed only while every folder on the way so far is `owner`'s and
/// written by no one else, as only `owner` could have put it there; a link
/// in or below a folder another can change, the tree itself included, is
/// refused with its path. On the host `from` is `/` and `owner` root, so a
/// link the industry user could put anywhere on the way, the settings
/// checkout in that user's home included, is never followed. The settings'
/// own edits reach a file of the checkout the same way
/// ([`crate::checkout`]).
pub(crate) fn walked(from: &Path, path: &Path, owner: u32) -> Result<Walked, String> {
    use std::collections::VecDeque;
    use std::ffi::OsString;
    use std::path::Component;
    let names = |p: &Path| -> VecDeque<OsString> {
        p.components()
            .filter_map(|c| match c {
                Component::Normal(n) => Some(n.to_owned()),
                Component::ParentDir => Some(OsString::from("..")),
                _ => None,
            })
            .collect()
    };
    let start = || -> Result<(std::fs::File, std::fs::Metadata), String> {
        let shown = from.display().to_string();
        let (f, m) = unfollowed(from, &shown)?;
        if m.is_dir() {
            Ok((f, m))
        } else {
            Err(format!("{shown}: not a folder"))
        }
    };
    let whole = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let below = whole
        .strip_prefix(from)
        .map_err(|_| format!("{} is not under {}", whole.display(), from.display()))?;
    let mut left = names(below);
    // Each folder held, with its path as it is shown, `from`'s first.
    let mut held = vec![(start()?, from.to_owned())];
    let mut links = 0;
    while let Some(name) = left.pop_front() {
        if name == ".." {
            if held.len() > 1 {
                held.pop();
            }
            continue;
        }
        let ((dir, _), above) = held.last().expect("from is held");
        let at = above.join(&name);
        let shown = at.display().to_string();
        let look =
            std::fs::symlink_metadata(through(dir, &name)).map_err(|e| format!("{shown}: {e}"))?;
        if look.file_type().is_symlink() {
            let owners_alone = held
                .iter()
                .all(|((_, m), _)| m.uid() == owner && m.mode() & 0o022 == 0);
            if !owners_alone {
                return Err(link_refused(&shown));
            }
            links += 1;
            if links > LINKS {
                return Err(format!("{shown}: more than {LINKS} links on the way"));
            }
            let to =
                std::fs::read_link(through(dir, &name)).map_err(|e| format!("{shown}: {e}"))?;
            let mut next = if to.has_root() {
                let below = to
                    .strip_prefix(from)
                    .map_err(|_| format!("{shown} leads out of {}", from.display()))?;
                held = vec![(start()?, from.to_owned())];
                names(below)
            } else {
                names(&to)
            };
            next.extend(left);
            left = next;
            continue;
        }
        let (sub, m) = opened(&through(dir, &name), &look, &shown)?;
        if !m.is_dir() {
            return Err(format!("{shown}: not a folder"));
        }
        held.push(((sub, m), at));
    }
    let way = held.iter().map(|((_, m), _)| (m.dev(), m.ino())).collect();
    let ((dir, m), _) = held.pop().expect("from is held");
    Ok((dir, m, way))
}

/// A file or a folder, or why the copy refuses what is at `shown`.
fn kind(m: &std::fs::Metadata, shown: &str) -> Result<Kind, String> {
    let t = m.file_type();
    if t.is_symlink() {
        Err(link_refused(shown))
    } else if t.is_dir() {
        Ok(Kind::Folder)
    } else if t.is_file() {
        Ok(Kind::File)
    } else {
        Err(format!("{shown} is neither a file nor a folder"))
    }
}

/// Why the copy refuses a link at `shown`.
fn link_refused(shown: &str) -> String {
    format!(
        "{shown} is a symbolic link: the settings are copied without following one; \
         put the file or the folder itself in its place"
    )
}

/// How every open of the tree is made: a link in the last place is not
/// followed, and a pipe or a device does not hold the open up.
const UNFOLLOWED: i32 = libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY;

/// `at` opened for reading as [`UNFOLLOWED`] says, with what it is, once
/// that is seen to be a file or a folder.
pub(crate) fn unfollowed(
    at: &Path,
    shown: &str,
) -> Result<(std::fs::File, std::fs::Metadata), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(UNFOLLOWED)
        .open(at)
        .map_err(|e| match e.raw_os_error() {
            Some(libc::ELOOP) => link_refused(shown),
            _ => format!("{shown}: {e}"),
        })?;
    let m = f.metadata().map_err(|e| format!("{shown}: {e}"))?;
    kind(&m, shown)?;
    Ok((f, m))
}

/// `at` opened, once it is shown to be what `seen`, the look that did not
/// follow a link, saw there: the same file on the same device. A link put
/// in its place after the look is not followed, and anything else put
/// there is refused. `what` names the look, so the error says which read
/// the file changed under.
pub(crate) fn held_open(
    at: &Path,
    seen: &std::fs::Metadata,
    shown: &str,
    what: &str,
) -> Result<(std::fs::File, std::fs::Metadata), String> {
    let (f, m) = unfollowed(at, shown)?;
    if (m.dev(), m.ino()) != (seen.dev(), seen.ino()) {
        return Err(format!("{shown} changed while it was {what}"));
    }
    Ok((f, m))
}

/// [`held_open`] for the copy's own look.
fn opened(
    at: &Path,
    seen: &std::fs::Metadata,
    shown: &str,
) -> Result<(std::fs::File, std::fs::Metadata), String> {
    held_open(at, seen, shown, "copied")
}

/// `name` in the open folder `dir`, by the folder's descriptor under
/// `/proc/self/fd`, never by a path a folder above could be swapped in.
pub(crate) fn through(dir: &std::fs::File, name: impl AsRef<Path>) -> PathBuf {
    use std::os::fd::AsRawFd;
    PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd())).join(name)
}

/// The folder `dir`, open, at `rel` in the tree, copied into `to`, which
/// is made, and what it read put in `seen`. Its entries are read through
/// `dir` itself ([`through`]).
fn copy_folder(dir: &std::fs::File, rel: &str, to: &Path, seen: &mut Seen) -> Result<(), String> {
    let shown_dir = if rel.is_empty() { "." } else { rel };
    let mut names: Vec<std::ffi::OsString> = std::fs::read_dir(through(dir, ""))
        .and_then(|it| it.map(|e| e.map(|e| e.file_name())).collect())
        .map_err(|e| format!("{shown_dir}: {e}"))?;
    names.sort();
    for name in names {
        if name == ".git" {
            continue;
        }
        let shown = if rel.is_empty() {
            name.to_string_lossy().into_owned()
        } else {
            format!("{rel}/{}", name.to_string_lossy())
        };
        let (at, dst) = (through(dir, &name), to.join(&name));
        let look = std::fs::symlink_metadata(&at).map_err(|e| format!("{shown}: {e}"))?;
        match kind(&look, &shown)? {
            Kind::Folder => {
                let (sub, m) = opened(&at, &look, &shown)?;
                seen.insert(shown.clone(), (m.dev(), m.ino()));
                std::fs::create_dir(&dst).map_err(|e| format!("{}: {e}", dst.display()))?;
                copy_folder(&sub, &shown, &dst, seen)?;
            }
            Kind::File => {
                let (mut src, m) = opened(&at, &look, &shown)?;
                if m.nlink() > 1 {
                    return Err(format!(
                        "{shown} has more than one name (a hard link): the settings are \
                         copied only from a file with one name, as the other may be \
                         outside them; put a copy of the file in its place"
                    ));
                }
                seen.insert(shown.clone(), (m.dev(), m.ino()));
                copy_file(&mut src, &m, &dst).map_err(|e| format!("{shown}: {e}"))?;
            }
        }
    }
    Ok(())
}

/// The bytes of the open file `src` into `dst`, made new, with the read
/// and run bits `m` gave the file and its owner's write bit, and no other.
fn copy_file(src: &mut std::fs::File, m: &std::fs::Metadata, dst: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mode = m.permissions().mode() & 0o755;
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(dst)?;
    std::io::copy(src, &mut out)?;
    out.set_permissions(std::fs::Permissions::from_mode(mode))
}

/// How a written file is kept: its mode, and the owner and the group, by
/// their numbers, of the file it replaces when it is written back
/// ([`Rewrite::write_in`]).
#[derive(Debug, Clone, Copy)]
struct Kept {
    mode: u32,
    owner: Option<(u32, u32)>,
}

/// `bytes` written at `path` atomically, kept as `k` says.
fn written(path: &Path, bytes: &[u8], k: Kept) -> std::io::Result<()> {
    match k.owner {
        Some(owner) => files::write_atomic_owned(path, bytes, k.mode, owner),
        None => crate::write_atomic(path, bytes, k.mode),
    }
}

/// The open folder that holds `file`, a path in the tree under `root`,
/// the file's path through it ([`through`]) and how to keep it: the way
/// from `/` down to `root` walked again ([`walked`]) and seen to be the
/// way the copy walked, each folder from `root` down and the file opened
/// as [`UNFOLLOWED`] says and seen to be the one the copy read, as
/// `copied` holds it.
fn as_copied(
    root: &Path,
    file: &str,
    copied: &Copied,
) -> Result<(std::fs::File, PathBuf, Kept), String> {
    let seen = &copied.seen;
    let copied_at = |rel: &str| {
        seen.get(rel)
            .copied()
            .ok_or_else(|| format!("{rel} was not copied"))
    };
    let mut parts: Vec<&str> = file.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    let (mut folder, m, way) = walked(Path::new("/"), root, ROOT)?;
    if way[..way.len() - 1] != copied.way[..copied.way.len().saturating_sub(1)] {
        return Err(format!(
            "a folder above {} changed since it was copied",
            root.display()
        ));
    }
    if (m.dev(), m.ino()) != copied_at("")? {
        return Err(format!("{} changed since it was copied", root.display()));
    }
    let mut rel = String::new();
    for part in parts {
        if !rel.is_empty() {
            rel.push('/');
        }
        rel.push_str(part);
        let (sub, m) = unfollowed(&through(&folder, part), &rel)?;
        if (m.dev(), m.ino()) != copied_at(&rel)? {
            return Err(format!("{rel} changed since it was copied"));
        }
        folder = sub;
    }
    let at = through(&folder, name);
    let (_, fm) = unfollowed(&at, file)?;
    if (fm.dev(), fm.ino()) != copied_at(file)? {
        return Err(format!("{file} changed since it was copied"));
    }
    let keep = Kept {
        mode: fm.mode() & 0o755,
        owner: Some((fm.uid(), fm.gid())),
    };
    Ok((folder, at, keep))
}

#[cfg(test)]
mod tests {
    //! The rewrite of a factory's instance.env, on the cleaned fixtures in
    //! tests/fixtures/rewrite: each case is the file before (`before.env`),
    //! the file after and the changes said, one a line.

    use super::*;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rewrite")
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// A name swapped for a link between the look at it and its open is
    /// refused: what was opened is not what was looked at.
    #[test]
    fn a_name_swapped_for_a_link_after_the_look_is_refused() {
        let dir = testing::TestDir::new("settings-copy-swap");
        let (at, other) = (dir.join("instance.env"), dir.join("other"));
        std::fs::write(&at, "A=1\n").unwrap();
        std::fs::write(&other, "B=2\n").unwrap();
        let seen = std::fs::symlink_metadata(&at).unwrap();
        assert!(opened(&at, &seen, "instance.env").is_ok());
        // Kept under another name, so no file made below takes its inode.
        std::fs::hard_link(&at, dir.join("kept")).unwrap();
        std::fs::remove_file(&at).unwrap();
        std::os::unix::fs::symlink(&other, &at).unwrap();
        let e = opened(&at, &seen, "instance.env").unwrap_err();
        assert_eq!(e, link_refused("instance.env"));
        // Another file in its place is not the one looked at.
        std::fs::remove_file(&at).unwrap();
        std::fs::write(&at, "A=1\n").unwrap();
        let e = opened(&at, &seen, "instance.env").unwrap_err();
        assert_eq!(e, "instance.env changed while it was copied");
    }

    /// The open of `at` as the copy makes it, on a thread, given at most
    /// 30 seconds: an open that waits for a pipe's writer never returns.
    fn opened_in_time(at: &Path, seen: std::fs::Metadata) -> Result<(), String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let at = at.to_owned();
        std::thread::spawn(move || {
            let _ = tx.send(opened(&at, &seen, "instance.env").map(|_| ()));
        });
        rx.recv_timeout(std::time::Duration::from_secs(30))
            .expect("the open waited for a writer of the pipe")
    }

    /// A pipe put in a file's place after the look, itself or behind a
    /// link, is refused at once: the open neither follows the link nor
    /// waits for a writer, and what it opened is no file.
    #[test]
    fn a_pipe_swapped_in_after_the_look_is_refused_without_waiting() {
        let dir = testing::TestDir::new("settings-copy-pipe");
        let (at, pipe) = (dir.join("instance.env"), dir.join("pipe"));
        std::fs::write(&at, "A=1\n").unwrap();
        let seen = std::fs::symlink_metadata(&at).unwrap();
        let made = std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap();
        assert!(made.success());
        std::fs::remove_file(&at).unwrap();
        std::os::unix::fs::symlink(&pipe, &at).unwrap();
        let e = opened_in_time(&at, seen.clone()).unwrap_err();
        assert_eq!(e, link_refused("instance.env"));
        std::fs::remove_file(&at).unwrap();
        std::fs::rename(&pipe, &at).unwrap();
        let e = opened_in_time(&at, seen).unwrap_err();
        assert_eq!(e, "instance.env is neither a file nor a folder");
    }

    /// A link on the way to the tree is followed while every folder above
    /// it is the owner's and written by no one else, as only the owner
    /// could have put it there: on a host, root's system folders, such as
    /// `/bin` made a link to `/usr/bin`. Here the owner is this test's
    /// user, and the way starts at a folder of its own. The same link in
    /// a folder others may write is refused.
    #[test]
    fn a_link_in_folders_of_the_owners_alone_is_followed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = testing::TestDir::new("settings-walk-owner");
        let from = dir.join("from");
        std::fs::create_dir_all(from.join("usr/tree")).unwrap();
        std::fs::create_dir_all(from.join("other/tree")).unwrap();
        std::os::unix::fs::symlink("usr", from.join("lib")).unwrap();
        std::os::unix::fs::symlink(from.join("usr"), from.join("whole")).unwrap();
        let owner = std::fs::metadata(&from).unwrap().uid();
        let tree = std::fs::metadata(from.join("usr/tree")).unwrap();
        for p in ["usr", "lib", "other"] {
            std::fs::set_permissions(from.join(p), std::fs::Permissions::from_mode(0o755)).ok();
        }
        std::fs::set_permissions(&from, std::fs::Permissions::from_mode(0o755)).unwrap();
        for at in [
            "lib/tree",
            "whole/tree",
            "other/../lib/tree",
            "lib/../whole/tree",
        ] {
            let (_, m, way) = walked(&from, &from.join(at), owner).unwrap();
            assert_eq!((m.dev(), m.ino()), (tree.dev(), tree.ino()), "{at}");
            assert_eq!(way.last(), Some(&(tree.dev(), tree.ino())), "{at}");
        }
        // A link that names its folder from the host's root starts the way
        // again from `from`, and one that leads out of it is refused.
        std::os::unix::fs::symlink(&*dir, from.join("out")).unwrap();
        let e = walked(&from, &from.join("out/from"), owner).unwrap_err();
        assert!(e.contains("out leads out of"), "{e}");

        std::fs::set_permissions(&from, std::fs::Permissions::from_mode(0o775)).unwrap();
        let e = walked(&from, &from.join("lib/tree"), owner).unwrap_err();
        assert_eq!(e, link_refused(&from.join("lib").display().to_string()));
    }

    #[test]
    fn each_fixture_gives_its_2_0_text_and_its_changes() {
        let mut cases: Vec<_> = std::fs::read_dir(fixtures())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        cases.sort();
        assert!(cases.len() >= 9, "{cases:#?}");
        for case in cases {
            let name = case.file_name().unwrap().to_string_lossy().into_owned();
            let before = read(&case.join("before.env"));
            let (text, changes) = rewrite_instance_env(&before);
            assert_eq!(text, read(&case.join("after.env")), "{name}");
            let want: Vec<String> = read(&case.join("changes.txt"))
                .lines()
                .map(str::to_owned)
                .collect();
            assert_eq!(changes, want, "{name}");
            // The 2.0 form is a fixed point.
            let (again, more) = rewrite_instance_env(&text);
            assert_eq!((again.as_str(), more.len()), (text.as_str(), 0), "{name}");
        }
    }

    /// 2.0's industry.toml with Obeya on: its own `[obeya]` with the
    /// tables, and the `obeya` line under `[workshop]`, beside names both
    /// releases read.
    const ON_2_0: &str = "\
timezone = \"Europe/Berlin\"

[obeya]
url = \"http://obeya.tehas\"
listen = \"127.0.0.1:9090\"
model = \"vipassin\"

[obeya.limits]
tokens = 100

[obeya.release]
tag = \"v1.0.0\"
key = \"obeya-minisign.pub\"

[workshop]
listen = \"127.0.0.1:9091\"
url = \"http://workshop.tehas\"
obeya = true
";

    /// The carry takes 2.0's Obeya names out of industry.toml, quotes the
    /// lines it took with their headers, and says the 2.1 names to write,
    /// beside the guide that holds the way.
    #[test]
    fn the_carry_takes_obeya_out_of_industry_toml_and_says_the_lines() {
        let (text, said) = carry_obeya_out(ON_2_0, true).expect("the names are there");
        let doc: toml::Table = text.parse().expect("the carried file is TOML");
        assert!(!doc.contains_key("obeya"), "{text}");
        let workshop = doc["workshop"].as_table().expect("kept");
        assert!(!workshop.contains_key("obeya"), "{text}");
        assert!(workshop.contains_key("listen"), "{text}");
        assert_eq!(said.len(), 2, "{said:#?}");
        assert!(
            said[0].contains("url = \"http://obeya.tehas\""),
            "{}",
            said[0]
        );
        assert!(said[0].contains("[obeya.limits]"), "{}", said[0]);
        assert!(
            said[0].contains("key = \"obeya-minisign.pub\""),
            "{}",
            said[0]
        );
        assert!(said[0].contains("[annex.obeya]"), "{}", said[0]);
        assert!(said[0].contains("[annex.obeya.plant]"), "{}", said[0]);
        assert!(said[0].contains("Obeya from 2.0"), "{}", said[0]);
        assert!(said[1].contains("[workshop] obeya = true"), "{}", said[1]);
        assert!(said[1].contains("annexes = [\"obeya\"]"), "{}", said[1]);
        // What the carry left holds no 2.0 name: a fixed point.
        assert!(carry_obeya_out(&text, true).is_none());
        // The tree's other names and the lines before [obeya] stay.
        assert!(text.contains("timezone"), "{text}");
        assert!(text.contains("listen = \"127.0.0.1:9091\""), "{text}");
    }

    /// A factory's `obeya = false` becomes `annexes = []` in what the carry
    /// says, as the refusal says it too: without a list the factory takes
    /// industry.toml's. An emptied `[workshop]` goes with the line.
    #[test]
    fn the_carry_takes_the_factory_line_out_and_the_empty_table_with_it() {
        let (text, said) =
            carry_obeya_out("name = \"acme/api\"\n\n[workshop]\nobeya = false\n", false)
                .expect("the line is there");
        let doc: toml::Table = text.parse().expect("the carried file is TOML");
        assert!(!doc.contains_key("workshop"), "{text}");
        assert!(doc.contains_key("name"), "{text}");
        assert_eq!(said.len(), 1, "{said:#?}");
        assert!(said[0].contains("[workshop] obeya = false"), "{}", said[0]);
        assert!(said[0].contains("annexes = []"), "{}", said[0]);
        // A [workshop] with other names keeps them and the table.
        let (text, _) =
            carry_obeya_out("[workshop]\nobeya = true\nlabel = \"acme\"\n", false).expect("there");
        let doc: toml::Table = text.parse().expect("TOML");
        assert_eq!(
            doc["workshop"].as_table().expect("kept")["label"].as_str(),
            Some("acme")
        );
        // A factory holds no [obeya] of its own: the carry leaves one for the loader.
        let factory = "[obeya]\nurl = \"http://obeya.tehas\"\n";
        assert!(carry_obeya_out(factory, false).is_none());
    }

    /// A file that holds neither name is no change, and a file that is no
    /// TOML is the loader's to judge, not the carry's.
    #[test]
    fn the_carry_changes_nothing_it_holds_nothing_to_take() {
        assert!(carry_obeya_out("[mcp]\nport = 1\n", true).is_none());
        assert!(carry_obeya_out("[annex.obeya]\nurl = \"http://obeya.tehas\"\n", true).is_none());
        assert!(carry_obeya_out("this is = = no toml", true).is_none());
    }

    /// The carry of a whole tree: industry.toml and each factory file that
    /// holds a name, the tree itself untouched, and the changes said per
    /// file.
    #[test]
    fn the_carry_of_a_tree_changes_its_files_and_leaves_the_tree() {
        let dir = testing::TestDir::new("settings-carry");
        std::fs::write(dir.join("industry.toml"), ON_2_0).unwrap();
        let api = dir.join("factories/acme-api");
        let web = dir.join("factories/acme-web");
        std::fs::create_dir_all(&api).unwrap();
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(api.join("factory.toml"), "[workshop]\nobeya = true\n").unwrap();
        std::fs::write(web.join("factory.toml"), "name = \"acme/web\"\n").unwrap();
        let out = rewrite_with(&dir, true).expect("the tree reads");
        assert_eq!(
            out.files(),
            ["industry.toml", "factories/acme-api/factory.toml"]
        );
        assert_eq!(out.changes.len(), 3, "{:#?}", out.changes);
        assert!(
            std::fs::read_to_string(dir.join("industry.toml"))
                .unwrap()
                .contains("[obeya]")
        );
        // The plain rewrite carries nothing.
        let plain = rewrite_with(&dir, false).expect("the tree reads");
        assert!(plain.files().is_empty(), "{:?}", plain.files());
    }

    /// The file is read as the shell reads it: a line of a here document
    /// that looks like an old name sets nothing and stays, so the document
    /// keeps its lines, and a line that sets another name too stays whole.
    #[test]
    fn a_here_document_line_that_looks_like_an_old_name_stays() {
        let before = "TEHAS_REPO=acme/web\nTEHAS_FIXER_LOGIN=acme-millwright\n\
                      cat >/dev/null <<EOF\nTEHAS_FIXER_LOGIN=acme-millwright\nEOF\n\
                      TEHAS_FIXER_MODE=on TEHAS_ENERGY=on\n";
        let (text, changes) = rewrite_instance_env(before);
        assert_eq!(
            text,
            "TEHAS_REPO=acme/web\n\
             cat >/dev/null <<EOF\nTEHAS_FIXER_LOGIN=acme-millwright\nEOF\n\
             TEHAS_FIXER_MODE=on TEHAS_ENERGY=on\n"
        );
        assert_eq!(
            changes,
            ["TEHAS_FIXER_LOGIN dropped: millwright's name before the rename, which nothing reads"]
        );
    }
}
