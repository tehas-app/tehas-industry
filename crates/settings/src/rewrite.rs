//! `industry upgrade`'s rewrite of a 1.0.x settings tree to the 2.0 form
//! (plan `docs/plans/2026-11-22-clean-house.md`, "The config check").
//!
//! 1.0 accepts some keys that 2.0 does not read. Deleting them from the
//! loader outright would refuse a tree that loads today, so the upgrade
//! takes each out and says so. A key the rewrite does not know is left as
//! it is, for the loader to judge.
//!
//! The rewrite holds only keys that no release reads for what it does: 1.0
//! loads each to say it is no longer used, so taking it out changes
//! nothing that runs. A key that is still read gets its rewrite in the pull
//! request that removes it.
//!
//! - `[disk] pause_above`, `pause_undo` and `pause_free_bytes` in
//!   industry.toml: dropped. The pause step went in #828.
//! - `[workshop] host_label` set to `-host` in industry.toml: dropped. The
//!   host site is always `<factory>-host`. Any other value is left for the
//!   loader to refuse, as 1.0 refuses it; 2.0 refuses the key as unknown.
//!
//! 2.0's loader no longer knows these two: it refuses each as an unknown
//! key, so the rewrite is the one way a 1.0.x tree that sets them loads.
//! - `GH_CYCLE_TOKEN` in any layer of industry's secrets: unset
//!   ([`unused_secrets`]).
//!   `factory create` already keeps it out of a factory's tokens.
//! - A secret under the workshop's names before the renames, foreman's or
//!   the chat era's, in any layer: unset ([`unused_secrets`]). Nothing reads
//!   one.
//! - `[mcp]` in industry.toml: dropped. Industry's own MCP server was
//!   building and no release started it, and 2.0 removes it. Its caller key,
//!   `INDUSTRY_GATEWAY_KEY_MCP_CALLER`, in any layer: unset
//!   ([`unused_secrets`]). 1.0 let `[mcp] key_env` name another variable, so
//!   the change names that one for the operator to unset.
//! - `[concierge.limits] filed_per_day` in industry.toml: dropped. The concierge files no
//!   issues: the ticket wizard took filing over, and 1.0 read the key only to
//!   refuse a 0.
//! - `TEHAS_ENERGY`, `TEHAS_ENERGY_URL` and `TEHAS_ENERGY_SOURCE_URL` in a
//!   factory's `instance.env`: dropped ([`rewrite_instance_env`]). Energy use
//!   left tehas core in 2.0 (tehas#2864): a 2.0 factory loads such a line with
//!   a warning and drops it, and its rules no longer name the settings.
//! - `TEHAS_WORK_DESCRIBE`, `TEHAS_WORK_FILES`, `TEHAS_WORK_ZIPS`,
//!   `TEHAS_WORK_COMMENTS`, `TEHAS_REVIEW` and `TEHAS_REVIEW_REPO` in a
//!   factory's `instance.env`: dropped ([`rewrite_instance_env`]). A cycle's
//!   describe, text files, zips and comment links (tehas#2875) and the review
//!   loop (tehas#2857) left tehas core in 2.0 the same way. A cycle is given
//!   images only, so `TEHAS_WORK_IMAGES` stays.
//! - `TEHAS_WIKI` in a factory's `instance.env`: dropped. The product wiki
//!   left tehas core at the pull of #1593, and tehas 2.0 ignores the line.
//! - `TEHAS_PROTOLAB_URL`, `TEHAS_PROTOLAB_ZIP_URL`,
//!   `TEHAS_PROTOLAB_ZIP_HOSTS` and `TEHAS_PROTOTYPE_FILE` in a factory's
//!   `instance.env`: dropped ([`rewrite_instance_env`]). tehas 2.0 parked
//!   the prototype lab (tehas#2877) and loads such a line the same way.
//! - `TEHAS_MILLWRIGHT_FEED`, `TEHAS_MILLWRIGHT_MAX_FEEDS` and
//!   `TEHAS_MILLWRIGHT_MAX_RETRIES` in a factory's `instance.env`: dropped
//!   ([`rewrite_instance_env`]). tehas 2.0 dropped the millwright's grant
//!   (tehas#2894) and loads such a line the same way. Millwright's start
//!   limit is its own now. `TEHAS_MILLWRIGHT_APP` was not the grant's and
//!   stays.
//! - `TEHAS_TOP` in a factory's `instance.env`: dropped
//!   ([`rewrite_instance_env`]). The host panel left tehas core in 2.0
//!   (tehas#2898) and tehas loads such a line the same way. `tehas top`
//!   stays.
//! - A setting under millwright's name before the rename
//!   ([`OLD_MILLWRIGHT_NAME`]) in a factory's `instance.env`: dropped
//!   ([`rewrite_instance_env`]). 1.0 refused one only in a factory
//!   millwright decides for, so another factory may still hold one, which
//!   nothing reads.
//! - `[workshop] retract_links` in a factory's factory.toml: dropped
//!   ([`rewrite_factory`]). The workshop always retracts a "blocked by" link
//!   its app wrote that no blocked marker names any more. 1.0 read the key,
//!   true by default, so a factory that held it `false` is named in the
//!   change: its behaviour changes. A value that is not a bool is left for
//!   the loader, as 1.0 refused it.
//! - `[[app]]` in industry.toml, each with its `schema_floor`: dropped, each
//!   app by name, and an empty `app = []` too. Epic #415's deploy and
//!   rollback were never built, and 1.0 loaded a malformed app with a note,
//!   so every `[[app]]` goes whatever it holds. Its deploy token,
//!   `INDUSTRY_DEPLOY_TOKEN`, in any layer: unset ([`unused_secrets`]). 1.0
//!   kept it in the app's own layer, `<app>.env`, which is no factory's, so
//!   the upgrade reads each app's layer too ([`Rewrite::app_layers`]) while
//!   industry.toml still holds `[[app]]`. Each app's change line names the
//!   command that unsets the token by hand, for a tree whose `[[app]]` was
//!   merged away before the upgrade.
//! - `[workshop] terminal_chat` in industry.toml: dropped. The terminal
//!   chat experiment (`tehas chat <n>` signing in to the workshop) is gone.
//!   1.0 read the key, false by default, so when it was `true` the change
//!   names each factory of `[workshop]`, where a terminal no longer signs
//!   in. A value that is not a bool is left for the loader, as 1.0 refused
//!   it.
//! - A secret of the per-role apps before the one app in `[github]`, and
//!   millwright's own token, in any layer: unset ([`unused_secrets`]). 1.0
//!   refused each in the shared layer at upgrade and in a factory's tokens
//!   at create, but `industry secrets set` took one and an upgrade read no
//!   factory's layer, so a 1.0.x layer may still hold one.
//! - `INDUSTRY_GITHUB_APP_ID`, the secret 1.0 read the app's ID from while
//!   industry.toml had no `[github]`: moved into `[github] app_id` in
//!   industry.toml when that is absent ([`Rewrite::move_app_id`]), then unset
//!   from every layer ([`unused_secrets`]). 1.0 chose `[github] app_id`
//!   whenever it was set, and the secret only without it, so with both set
//!   the setting stays and each layer whose secret held another value says
//!   so as it is unset. Without `[github]`, 1.0 read the shared layer's
//!   value for the upgrade and every part, but a part's own layer over it, so
//!   a part's layer that held another value, or a value only outside the
//!   shared layer, stops the upgrade: 2.0 acts as one app.
//!
//! `[fleet]` lives in industry.toml, and no key here is in a fleet table or a
//! unit, so the rewrite reads industry.toml and each factory's
//! `factory.toml` and `instance.env`.
//!
//! The rewrite of a file's text is pure ([`rewrite_industry`],
//! [`rewrite_factory`], [`rewrite_instance_env`], [`move_app_id`]). [`rewrite`]
//! reads a tree, and [`Rewrite::write`] and [`rewritten_copy`] are the
//! places that write.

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

const PAUSE_KEYS: [&str; 3] = ["pause_above", "pause_undo", "pause_free_bytes"];

/// The table of industry's own MCP server, which 2.0 removes.
const MCP_TABLE: &str = "mcp";

/// The variable 1.0 named for the caller's key of industry's own MCP server.
/// An operator set it by hand, so a 1.0.x layer may hold it.
const MCP_CALLER_KEY: &str = "INDUSTRY_GATEWAY_KEY_MCP_CALLER";

/// The array of tables of the apps epic #415 would deploy, which 2.0
/// removes with `schema_floor`, a key of each app.
const APP_TABLE: &str = "app";

/// The variable 1.0 named for an app's deploy token, in the app's own layer.
/// An operator set it by hand, so a 1.0.x layer may hold it.
const DEPLOY_TOKEN: &str = "INDUSTRY_DEPLOY_TOKEN";

/// An app of industry.toml's `[[app]]`, as the rewrite reports it.
struct App {
    /// Its `name`, as written, when it is a string.
    name: Option<String>,
    /// Whether it set `schema_floor`.
    floor: bool,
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
/// name, or with one that is no project name, is still an app the rewrite
/// drops.
fn apps_of(doc: &DocumentMut) -> Vec<App> {
    let Some(apps) = doc.get(APP_TABLE) else {
        return Vec::new();
    };
    let app = |t: Option<&dyn toml_edit::TableLike>| App {
        name: t
            .and_then(|t| t.get("name"))
            .and_then(Item::as_str)
            .map(str::to_owned),
        floor: t.is_some_and(|t| t.contains_key("schema_floor")),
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

/// The change line for one dropped app. An app whose layer 1.0 could read
/// names the command that unsets its deploy token: once the operator merges
/// the drop into the settings repository, the upgrade no longer finds that
/// layer from `[[app]]`.
fn app_dropped(app: &App) -> String {
    let who = app.name.as_ref().map_or_else(
        || "an app without a name".to_owned(),
        |n| format!("app {n:?}"),
    );
    let floor = if app.floor {
        ", with its schema_floor"
    } else {
        ""
    };
    let mut what = format!(
        "[[{APP_TABLE}]] {who} dropped{floor}: industry deploys no apps, \
         and 2.0 does not read [[{APP_TABLE}]]"
    );
    if let Some(layer) = app.layer() {
        what.push_str(&format!(
            "; if {layer}.env holds {DEPLOY_TOKEN}, unset it with \
             industry secrets unset {DEPLOY_TOKEN} --factory {layer}"
        ));
    }
    what
}

/// The concierge's limit of filings a day, which 2.0 removes: the concierge
/// files no issues. The rewrite names the key to take it out, so it stays off
/// retired.names, as `[mcp]` and the instance.env settings below do.
const FILED_PER_DAY: &str = "filed_per_day";

/// The key of industry.toml's `[workshop]` that let a terminal on a factory
/// sign in and chat about its tickets, which 2.0 removes. The rewrite names
/// the key to take it out, so it stays off retired.names, as `[mcp]` does.
const TERMINAL_CHAT: &str = "terminal_chat";

/// What is said of a `[workshop] terminal_chat` the rewrite took out, from
/// its value and the factories of `[workshop]`.
fn terminal_chat_dropped(on: bool, factories: &[String]) -> String {
    if !on {
        return format!(
            "[workshop] {TERMINAL_CHAT} = false dropped: the terminal chat experiment is gone, \
             and the key held it off"
        );
    }
    let covered = if factories.is_empty() {
        "no factory, as [workshop] names none".to_owned()
    } else {
        factories.join(", ")
    };
    format!(
        "[workshop] {TERMINAL_CHAT} = true dropped: the terminal chat experiment is gone; \
         it covered {covered}; the ticket page still holds each person's chat"
    )
}

/// industry.toml in the 2.0 form, and what changed. The text comes back as
/// it was when nothing did. A file that is not TOML is refused.
pub(crate) fn rewrite_industry(text: &str) -> Rewritten {
    let mut doc = text.parse::<DocumentMut>().map_err(|e| e.to_string())?;
    let mut changes = Vec::new();
    for key in PAUSE_KEYS {
        if take(&mut doc, &["disk"], key, |_| true).is_some() {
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
    let factories: Vec<String> = doc
        .get("workshop")
        .and_then(|w| w.get("factories"))
        .and_then(Item::as_array)
        .into_iter()
        .flatten()
        .filter_map(|f| f.as_str().map(str::to_owned))
        .collect();
    let chat = take(&mut doc, &["workshop"], TERMINAL_CHAT, |v| {
        v.as_bool().is_some()
    });
    if let Some(on) = chat.as_ref().and_then(Item::as_bool) {
        changes.push(terminal_chat_dropped(on, &factories));
    }
    if let Some(mcp) = doc.remove(MCP_TABLE) {
        let mut what = format!(
            "[{MCP_TABLE}] dropped: industry's own MCP server is gone, and no release started it"
        );
        let named = mcp.get("key_env").and_then(Item::as_str);
        if let Some(var) = named.filter(|v| !is_unused_secret(v)) {
            what.push_str(&format!(
                "; its key_env named {var}, which nothing reads now: unset it with \
                 industry secrets unset {var}"
            ));
        }
        changes.push(what);
    }
    // 1.0 read `app` as a list of any values, so an `[[app]]` or an inline
    // array; anything else it refused, and the loader still does.
    let apps = apps_of(&doc);
    let listed = doc
        .get(APP_TABLE)
        .is_some_and(|a| a.is_array_of_tables() || a.is_array());
    if listed {
        doc.remove(APP_TABLE);
        changes.extend(apps.iter().map(app_dropped));
        // 1.0 loaded `app = []` with no apps; 2.0 refuses the key all the same.
        if apps.is_empty() {
            changes.push(format!(
                "[[{APP_TABLE}]] dropped: an empty list of apps; industry deploys no apps, \
                 and 2.0 does not read [[{APP_TABLE}]]"
            ));
        }
    }
    if take(&mut doc, &["concierge", "limits"], FILED_PER_DAY, |_| true).is_some() {
        changes.push(format!(
            "[concierge.limits] {FILED_PER_DAY} dropped: the concierge files no issues, \
             and the ticket wizard that files them has [wizard.limits] of its own"
        ));
    }
    if changes.is_empty() {
        Ok((text.to_owned(), changes))
    } else {
        Ok((doc.to_string(), changes))
    }
}

/// The key of a factory's `[workshop]` that held off the retraction of its
/// app's "blocked by" links, which 2.0 removes. The rewrite names the key to
/// take it out, so it stays off retired.names, as `[mcp]` and the
/// instance.env settings do.
const RETRACT_LINKS: &str = "retract_links";

/// Factory `name`'s factory.toml in the 2.0 form, and what changed, as
/// [`rewrite_industry`]. A `[workshop] retract_links` that is a bool goes;
/// when it was `false`, the change names the factory, whose links the
/// workshop now retracts.
fn rewrite_factory(name: &str, text: &str) -> Rewritten {
    let mut doc = text.parse::<DocumentMut>().map_err(|e| e.to_string())?;
    let mut changes = Vec::new();
    let taken = take(&mut doc, &["workshop"], RETRACT_LINKS, |v| {
        v.as_bool().is_some()
    });
    match taken.as_ref().and_then(Item::as_bool) {
        Some(true) => changes.push(format!(
            "[workshop] {RETRACT_LINKS} dropped: the workshop always retracts a \"blocked by\" \
             link its app wrote that no blocked marker names any more, as the key said"
        )),
        Some(false) => changes.push(format!(
            "[workshop] {RETRACT_LINKS} = false dropped: on {name}'s tickets the workshop now \
             retracts each \"blocked by\" link its app wrote that no blocked marker names any \
             more, which the key held off; a person's link still stands"
        )),
        None => {}
    }
    if changes.is_empty() {
        Ok((text.to_owned(), changes))
    } else {
        Ok((doc.to_string(), changes))
    }
}

/// The settings of energy use, which left tehas core in 2.0.
const ENERGY_SETTINGS: [&str; 3] = [
    "TEHAS_ENERGY",
    "TEHAS_ENERGY_URL",
    "TEHAS_ENERGY_SOURCE_URL",
];

/// The settings of the features that left tehas core in 2.0, besides energy
/// use: for a plugin, parked as the prototype lab (tehas's T14), or dropped
/// as outsource (tehas#2886), the millwright's grant (tehas#2894) and the
/// host panel (tehas#2898). Each comes with the feature as the change names
/// it.
const PLUGIN_SETTINGS: [(&str, &str); 26] = [
    ("TEHAS_WORK_DESCRIBE", "a cycle's describe"),
    ("TEHAS_WORK_FILES", "a cycle's text files"),
    ("TEHAS_WORK_ZIPS", "a cycle's zips"),
    ("TEHAS_WORK_COMMENTS", "a cycle's comment links"),
    ("TEHAS_REVIEW", "the review loop"),
    ("TEHAS_REVIEW_REPO", "the review loop"),
    ("TEHAS_WIKI", "the product wiki"),
    ("TEHAS_PROTOLAB_URL", PARKED_LAB),
    ("TEHAS_PROTOLAB_ZIP_URL", PARKED_LAB),
    ("TEHAS_PROTOLAB_ZIP_HOSTS", PARKED_LAB),
    ("TEHAS_PROTOTYPE_FILE", PARKED_LAB),
    ("TEHAS_OUTSOURCE", OUTSOURCE),
    ("TEHAS_OUTSOURCE_TIMEOUT", OUTSOURCE),
    ("TEHAS_OUTSOURCE_GRACE", OUTSOURCE),
    ("TEHAS_OUTSOURCE_RETRIES", OUTSOURCE),
    ("TEHAS_OUTSOURCE_REST", OUTSOURCE),
    ("TEHAS_OUTSOURCE_REPOS", OUTSOURCE),
    ("TEHAS_OUTSOURCE_CONTRACTORS", OUTSOURCE),
    ("TEHAS_OUTSOURCE_JOIN_TTL", OUTSOURCE),
    ("TEHAS_OUTSOURCE_PROXY_ADDR", OUTSOURCE),
    ("TEHAS_OUTSOURCE_PROXY_IDLE", OUTSOURCE),
    ("TEHAS_MILLWRIGHT_FEED", GRANT),
    ("TEHAS_MILLWRIGHT_MAX_FEEDS", GRANT),
    ("TEHAS_MILLWRIGHT_MAX_RETRIES", GRANT),
    ("TEHAS_TOP", "the host panel"),
    ("TEHAS_SPEC_PIPE", "the spec mark"),
];

/// The prototype lab, as a change names it.
const PARKED_LAB: &str = "the prototype lab";

/// Outsource, with its model proxy and contractors (tehas#2886), as a
/// change names it.
const OUTSOURCE: &str = "outsource";

/// The millwright's grant (tehas#2894), as a change names it.
/// `TEHAS_MILLWRIGHT_APP` was not the grant's and stays.
const GRANT: &str = "the millwright's grant";

/// What is said of a line that sets one of [`PLUGIN_SETTINGS`], or None.
fn dropped_plugin_setting(name: &str) -> Option<String> {
    let (_, feature) = PLUGIN_SETTINGS.iter().find(|(n, _)| *n == name)?;
    Some(format!(
        "{name} dropped: {feature} left tehas core in 2.0, and tehas no longer reads it"
    ))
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
    if ENERGY_SETTINGS.contains(&name) {
        Some(format!(
            "{name} dropped: energy use left tehas core in 2.0, and tehas no longer reads it"
        ))
    } else if under_old_millwright_name(name) {
        Some(format!(
            "{name} dropped: millwright's name before the rename, which nothing reads"
        ))
    } else {
        dropped_plugin_setting(name)
    }
}

/// A factory's `instance.env` in the 2.0 form, and what changed: every line
/// that sets one of [`ENERGY_SETTINGS`] or [`PLUGIN_SETTINGS`], or a name
/// under [`OLD_MILLWRIGHT_NAME`], goes, and every other line stays as it
/// was. A commented line sets nothing and stays.
pub(crate) fn rewrite_instance_env(text: &str) -> (String, Vec<String>) {
    let mut changes: Vec<String> = Vec::new();
    let mut kept = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        match crate::envfile::sets(line).and_then(dropped_from_instance_env) {
            Some(what) => {
                if !changes.contains(&what) {
                    changes.push(what);
                }
            }
            None => kept.push_str(line),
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
/// key of industry's own MCP server ([`MCP_CALLER_KEY`]) and an app's deploy
/// token ([`DEPLOY_TOKEN`]). A commented line sets nothing.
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
    } else if name == DEPLOY_TOKEN {
        Some(format!(
            "{name} unset: the deploy token of an app of [[{APP_TABLE}]], which 2.0 removes"
        ))
    } else if name == OLD_APP_ID {
        Some(app_id_unset())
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
/// shared one. 2.0 reads the ID from `[github] app_id` alone. The rewrite
/// names the secret to move it, so it stays off retired.names.
const OLD_APP_ID: &str = "INDUSTRY_GITHUB_APP_ID";

/// What the upgrade says as it unsets [`OLD_APP_ID`] from a layer whose
/// value was the app's ID, or that nothing read.
fn app_id_unset() -> String {
    format!(
        "{OLD_APP_ID} unset: the app's ID is [github] app_id in industry.toml, and 2.0 reads it only there"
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
    /// industry.toml with `[github] app_id` added, and the change said, when
    /// the ID moved there.
    pub(crate) industry: Option<(String, String)>,
    /// For each layer, in the order given, the secret's name and what its
    /// unset says: None for a layer that does not hold it.
    pub(crate) unset: Vec<Option<(String, String)>>,
}

/// Move [`OLD_APP_ID`] into industry.toml's `[github] app_id`, keeping 1.0's
/// choice. `layers` are the layers 1.0 read the ID from, each by its file name
/// with its text, the shared layer (`industry.env`) first.
///
/// With `[github]` set, 1.0 acted as its `app_id` and never read the secret,
/// so industry.toml stays, and a layer whose secret held another value, or no
/// app ID, says so as it is unset. Without `[github]`, 1.0 acted as the shared
/// layer's value, and as a part's own layer's for that part: the shared value
/// goes into `[github] app_id` when every other layer that holds the secret
/// agrees. A shared value that is no app ID, a value found only outside the
/// shared layer, or two values that differ, is refused, since 2.0 acts as one
/// app and the rewrite never picks one.
pub(crate) fn move_app_id(industry: &str, layers: &[(String, String)]) -> Result<Moved, String> {
    let mut doc = industry.parse::<DocumentMut>().map_err(|e| e.to_string())?;
    let held: Vec<Option<String>> = layers
        .iter()
        .map(|(_, text)| crate::envfile::value_of(text, OLD_APP_ID))
        .collect();
    let named = |why: String| (OLD_APP_ID.to_owned(), why);
    let plain = |h: &Option<String>| h.as_ref().map(|_| named(app_id_unset()));
    if held.iter().all(Option::is_none) {
        return Ok(Moved {
            industry: None,
            unset: held.iter().map(plain).collect(),
        });
    }
    if let Some(github) = doc.get("github") {
        // A `[github]` the loader refuses is its to judge; 1.0 refused it too.
        let set = github
            .get("app_id")
            .and_then(Item::as_integer)
            .and_then(|i| u64::try_from(i).ok());
        let unset = held
            .iter()
            .zip(layers)
            .map(|(h, (layer, _))| {
                let v = h.as_deref()?;
                Some(named(match set {
                    Some(id) if app_id_value(v) != Some(id) => format!(
                        "{OLD_APP_ID} unset: {layer} held {}, and 1.0 acted as [github] app_id = \
                         {id} instead, as 2.0 does",
                        shown(v)
                    ),
                    _ => app_id_unset(),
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
            "industry.toml has no [github], and {OLD_APP_ID} is in {layer} but not in {shared}: \
             1.0 read the app's ID from {shared} for the upgrade and every part but {layer}'s, \
             and 2.0 acts as one app; add [github] app_id in a pull request, or {}",
            unset_command(layer)
        ));
    };
    let Some(id) = app_id_value(&value) else {
        return Err(format!(
            "industry.toml has no [github], and {OLD_APP_ID} in {shared} is not an app ID: \
             add [github] app_id = <the app's ID> in a pull request"
        ));
    };
    for (h, (layer, _)) in held.iter().zip(layers).skip(1) {
        if let Some(v) = h
            && app_id_value(v) != Some(id)
        {
            return Err(format!(
                "industry.toml has no [github], and {OLD_APP_ID} is {id} in {shared} but {} in \
                 {layer}: 1.0 acted as {layer}'s value for its part and as {id} for the rest, \
                 and 2.0 acts as one app; {} if {id} is the app, or add [github] app_id in a \
                 pull request",
                shown(v),
                unset_command(layer)
            ));
        }
    }
    let mut github = toml_edit::Table::new();
    github.insert(
        "app_id",
        toml_edit::value(i64::try_from(id).map_err(|_| format!("{id} is too large"))?),
    );
    doc.insert("github", Item::Table(github));
    let what = format!(
        "[github] app_id = {id} added: the app's ID, from {OLD_APP_ID} in {shared}, which 1.0 \
         read while industry.toml had no [github]; 2.0 reads it only here, and the workshop, \
         which reads its own clone of the settings repository, waits until a pull request adds \
         it there"
    );
    Ok(Moved {
        industry: Some((doc.to_string(), what)),
        unset: held.iter().map(plain).collect(),
    })
}

/// What [`Rewrite::move_app_id`] gives: `[github] app_id` as industry.toml
/// writes it, and each layer's unset of [`OLD_APP_ID`].
type AppIdMoved = (Option<u64>, Vec<Option<(String, String)>>);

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
}

impl Rewrite {
    /// The factories of the tree, checked as the loader checks them: each
    /// a project name, and none of industry's own.
    pub fn factories(&self) -> &[String] {
        &self.factories
    }

    /// The apps of 1.0's `[[app]]` whose own layer of the secrets may hold
    /// a deploy token: each a project name that is no factory's and none of
    /// industry's own, as 1.0 checked them, in file order. Empty once the
    /// rewrite is written.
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
        write_files(&self.files)
    }

    /// Copy the tree under `root`, the one this rewrite read, to `copy`, all
    /// but `.git`, and write each file that changed there: what this release
    /// loads and the new release's check judges. `root` is only read.
    pub fn copy_to(&self, root: &Path, copy: &Path) -> Result<(), String> {
        if copy.starts_with(root) {
            return Err(format!(
                "{} is inside the settings it copies",
                copy.display()
            ));
        }
        copy_tree(root, copy).map_err(|e| format!("cannot copy the settings: {e}"))?;
        let files: Vec<(String, PathBuf, String)> = self
            .files
            .iter()
            .map(|(file, _, text)| (file.clone(), copy.join(file), text.clone()))
            .collect();
        write_files(&files)
    }

    /// Move [`OLD_APP_ID`] from the secrets into industry.toml's `[github]
    /// app_id`, as [`move_app_id`] decides from `layers`, each layer 1.0
    /// read the app's ID from by its file name with its text, the shared
    /// one first. It gives `[github] app_id` as industry.toml then writes
    /// it, read as plain TOML for settings the loader cannot read, and, for
    /// each layer, the secret's name and what its unset says, None where it
    /// holds none: [`unused_secrets`] lists the secret with a plain line, and
    /// a layer whose value 1.0 did not act as says so instead. A refusal
    /// changes nothing.
    pub fn move_app_id(&mut self, layers: &[(String, String)]) -> Result<AppIdMoved, String> {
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
        let written = self
            .industry
            .1
            .parse::<DocumentMut>()
            .ok()
            .and_then(|d| d.get("github")?.get("app_id")?.as_integer())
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
/// atomically and with its mode kept, as [`Rewrite::write`] says.
fn write_files(files: &[(String, PathBuf, String)]) -> Result<(), String> {
    for (i, (file, path, text)) in files.iter().enumerate() {
        let written = std::fs::metadata(path)
            .and_then(|m| {
                crate::write_atomic(path, text.as_bytes(), m.permissions().mode() & 0o7777)
            })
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
    let file = "industry.toml";
    let text = std::fs::read_to_string(root.join(file)).map_err(|e| format!("{file}: {e}"))?;
    let (new, said) = rewrite_industry(&text).map_err(|e| format!("{file}: {e}"))?;
    let (dirs, problems) = crate::factory_dirs(root);
    if !problems.is_empty() {
        return Err(problems.join("; "));
    }
    let mut out = Rewrite {
        files: Vec::new(),
        industry: (root.join(file), new.clone()),
        factories: Vec::new(),
        app_layers: Vec::new(),
        changes: Vec::new(),
    };
    out.add(file.to_owned(), root.join(file), new, said);
    for (name, dir) in dirs {
        let file = format!("factories/{name}/factory.toml");
        let path = dir.join("factory.toml");
        // A factory with no factory.toml, or one that is not TOML, is the
        // loader's to judge, so a settings check keeps its full list.
        if path.is_file() {
            let text = std::fs::read_to_string(&path).map_err(|e| format!("{file}: {e}"))?;
            if let Ok((new, said)) = rewrite_factory(&name, &text) {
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
    let doc = text
        .parse::<DocumentMut>()
        .map_err(|e| format!("{file}: {e}"))?;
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

/// Copy the tree under `root` to `copy`, all but `.git`, and rewrite the
/// copy: what `industry settings check`, the upgrade's check of a new
/// release and `cargo xtask config-check` load. `root` is only read.
pub fn rewritten_copy(root: &Path, copy: &Path) -> Result<Vec<Change>, String> {
    if copy.starts_with(root) {
        return Err(format!(
            "{} is inside the settings it copies",
            copy.display()
        ));
    }
    let rewrite = rewrite(root)?;
    rewrite.copy_to(root, copy)?;
    Ok(rewrite.changes)
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?;
    for e in entries {
        let e = e.map_err(|e| format!("{}: {e}", from.display()))?;
        if e.file_name() == ".git" {
            continue;
        }
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if src.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! The rewrite of each file, on the cleaned fixtures in
    //! tests/fixtures/rewrite: each case is an industry.toml (`before.toml`),
    //! a factory's factory.toml (`before.toml` in a case named `factory-*`,
    //! of the factory [`FACTORY`]) or a factory's instance.env (`before.env`)
    //! before, the file after and the changes said, one a line.

    use super::*;

    /// The factory a `factory-*` case is the factory.toml of.
    const FACTORY: &str = "acme-web";

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rewrite")
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    #[test]
    fn each_fixture_gives_its_2_0_text_and_its_changes() {
        let mut cases: Vec<_> = std::fs::read_dir(fixtures())
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        cases.sort();
        assert!(cases.len() >= 8, "{cases:#?}");
        fn env(text: &str) -> Rewritten {
            Ok(rewrite_instance_env(text))
        }
        fn factory(text: &str) -> Rewritten {
            rewrite_factory(FACTORY, text)
        }
        for case in cases {
            let name = case.file_name().unwrap().to_string_lossy().into_owned();
            let (rewrite, ext): (fn(&str) -> Rewritten, _) = if case.join("before.env").is_file() {
                (env, "env")
            } else if name.starts_with("factory-") {
                (factory, "toml")
            } else {
                (rewrite_industry, "toml")
            };
            let before = read(&case.join(format!("before.{ext}")));
            let (text, changes) = rewrite(&before).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!(text, read(&case.join(format!("after.{ext}"))), "{name}");
            let want: Vec<String> = read(&case.join("changes.txt"))
                .lines()
                .map(str::to_owned)
                .collect();
            assert_eq!(changes, want, "{name}");
            // The 2.0 form is a fixed point.
            let (again, more) = rewrite(&text).unwrap();
            assert_eq!((again.as_str(), more.len()), (text.as_str(), 0), "{name}");
        }
    }

    #[test]
    fn a_file_that_is_not_toml_is_refused() {
        assert!(rewrite_industry("[disk\npause_above = 1\n").is_err());
    }
}
