//! The poll of the view lists the annex parts publish
//! ([`crate::view_list`]), beside the bridge-fragment poll it follows as
//! the precedent (docs/specs/2026-12-01-ui-layer.md, section 7.2). It asks
//! in the background and keeps each part's last good list while the part
//! is down or slow, as [`super::fragments`] does for fragments, for at
//! most [`view_list::MAX_AGE`] past its last good read. A list that is
//! refused, a list larger than [`view_list::BODY_MAX`], and a part that
//! stops serving its list, leave that part's views out at once, as the
//! spec's rule 3 says; a body that breaks mid-read is a transport failure,
//! and keeps its list until the age. What the poll keeps it writes whole
//! to [`wire::view_list::FILE`] under the workshop's own state, and the
//! host's `industry status` reads that file read-only through the machine
//! port: the name, the path and the typed entries are `wire`'s
//! `view_list` module, so the writer and the reader cannot part.
//!
//! The parts industry asks are the registered annexes (#2262): each
//! `[annex.<name>]` entry's `url`, at `GET /view-list`, over the bridge's
//! own door with the `Host` its site is served under, as the fragment
//! poll asks Obeya: the workshop's container and the annexes' are port
//! isolated and cannot reach each other directly. The door is the
//! bridge's whatever the url says; the url gives only the `Host`. The
//! list is a public document and no key is sent with the ask. Each
//! annex's list is kept, aged and said under its own name, so one that
//! fails leaves the others' views as they are. Obeya runs from its
//! `[annex.obeya]` entry alone since 2.1 (#2263), so it is asked at its
//! entry's url as any annex is.

use super::ask::{self, Asker};
use super::*;
use crate::view_list;

/// One annex the list poll asks: its registered name, and the origin its
/// `[annex.<name>] url` gives, None when nothing registers one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Annex {
    pub(crate) name: String,
    pub(crate) origin: Option<String>,
}

/// The annexes the list poll asks, by the registry: every annex industry
/// knows that has an `[annex.<name>]` entry, at its url.
pub(crate) fn annexes(s: &settings::Settings) -> Vec<Annex> {
    let known: Vec<&str> = s.registry.iter().map(|a| a.name).collect();
    annexes_of(&known, |name| {
        settings::view::annex::registered(s, name).map(|a| a.url.clone())
    })
}

/// [annexes] over its two answers, so the rule is tested without a
/// settings repository: `known` in its order, each at what `url` answers
/// for it, and none that nothing registers.
fn annexes_of(known: &[&str], url: impl Fn(&str) -> Option<String>) -> Vec<Annex> {
    known
        .iter()
        .filter_map(|name| {
            url(name).map(|origin| Annex {
                name: (*name).to_owned(),
                origin: Some(origin),
            })
        })
        .collect()
}

/// The `Host` an ask of `origin`'s site names: its authority, the name
/// and port the site is served under. None when `origin` is not an
/// origin by the settings' one rule ([`settings::is_origin`]): the load
/// refuses such a url, so this is the poll failing closed on a value
/// made by hand, never a guess at the host.
fn authority(origin: &str) -> Option<&str> {
    if !settings::is_origin(origin) {
        return None;
    }
    origin.split_once("://").map(|(_, rest)| rest)
}

/// One view of an annex's embedded plugin (#2528): read from the plugin's
/// manifest in the copy industry vouched for, never from the plant's
/// list, so a plant cannot claim a plugin view. The shell's bar frames it
/// on the annex's view site, read only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginView {
    /// The annex whose package embeds the plugin.
    pub(crate) annex: String,
    /// The plugin's name, which the element names its frame by.
    pub(crate) plugin: String,
    /// The view's id in the manifest.
    pub(crate) id: String,
    /// The view's entry in the manifest, a plain path under `dist/view/`
    /// that the view site serves ([`entry_path`]).
    pub(crate) entry: String,
    /// The plugin's label in the manifest, or its name.
    pub(crate) label: String,
    /// The view's place in the menu, smaller first; one with none goes
    /// after every numbered item.
    pub(crate) order: u64,
    /// The annex's view site, where the frame loads the view.
    pub(crate) origin: String,
    /// The version the view site serves the plugin's files under, from
    /// the set beside the copy at this read.
    pub(crate) version: String,
    /// Whether the manifest opens the view as a page, `"open": "page"`,
    /// which has its own route, `/v/<annex>/<view>` (#2587).
    pub(crate) page: bool,
}

impl PluginView {
    /// The address the frame loads: the view's entry in its plugin's
    /// folder on its annex's view site, the path that site serves and
    /// checks against the vouched set on every load. The plugin's name in
    /// the path keeps two plugins' views apart whatever their ids.
    pub(crate) fn src(&self) -> String {
        format!(
            "{}{}",
            super::annex_view::scope(&self.origin, &self.version, &self.plugin),
            self.entry
        )
    }
}

/// What [`vouched`] read of an annex's copy: the views the bar may frame,
/// and a line for each plugin or view it left out by a rule of its own,
/// for the keeper to say once ([`Kept::say_refused`]).
#[derive(Debug, Default)]
pub(crate) struct Vouched {
    pub(crate) views: Vec<PluginView>,
    pub(crate) refused: Vec<String>,
}

/// The file of a plugin folder that is its manifest (plugin standard).
pub(super) const MANIFEST: &str = "tehas-plugin.json";

/// The most views a manifest holds, as the vendored
/// `api/plugin-manifest.schema.json` caps `views` (`maxItems` 4): a
/// manifest with more is refused whole, never cut.
const VIEWS_MAX: usize = 4;

/// The longest label a manifest holds, in characters, as the vendored
/// schema bounds `label` (`maxLength` 24, `minLength` 1).
const LABEL_MAX: usize = 24;

/// A plugin's manifest as the bar reads it: its label and its views,
/// taken only once [`schema_refuses`] has found nothing in them. The bar
/// holds to the vendored `api/plugin-manifest.schema.json` the fields it
/// reads, and only those: the manifest object, `label`, `views` and each
/// view's `id`, `entry` and `order`. A view's `open` is read only for
/// whether it is `"page"` ([`opens_page`]), and never refuses a manifest.
/// The rest of the manifest (`area`, `group`, an unknown field and every
/// other field) is the factory's plugin reader's, and the bar leaves it
/// aside. The typed read after the check also refuses a field the bar
/// reads given twice.
#[derive(serde::Deserialize)]
struct Manifest {
    #[serde(default, deserialize_with = "not_null")]
    label: Option<String>,
    #[serde(default, deserialize_with = "not_null")]
    views: Option<Vec<ManifestView>>,
}

/// A field that is there, read as `T`: serde reads a null into an
/// `Option` as None, the same as a field left out, so a field with
/// `#[serde(default)]` reads through this to refuse an explicit null.
fn not_null<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

/// A view's order that is there, as [`whole`] reads it.
fn order<'de, D>(d: D) -> Result<Option<u64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct Whole;
    impl serde::de::Visitor<'_> for Whole {
        type Value = u64;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a whole number of 0 or more")
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<u64, E> {
            Ok(v)
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<u64, E> {
            u64::try_from(v).map_err(|_| E::invalid_value(serde::de::Unexpected::Signed(v), &self))
        }
        fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<u64, E> {
            whole_float(v).ok_or_else(|| E::invalid_value(serde::de::Unexpected::Float(v), &self))
        }
    }
    d.deserialize_any(Whole).map(Some)
}

/// A view's order as the schema types it (`"type": "integer"`,
/// `minimum` 0, `maximum` 18446744073709551615), or None: a number
/// written as an integer of 0 to `u64::MAX`, or as a float that is whole,
/// as JSON Schema reads `450.0` against `"type": "integer"`. A float is
/// first read as the nearest f64, so it is judged after that rounding: a
/// fraction an f64 cannot tell from a whole number (`450.00000000000001`,
/// `1e-400`) reads as that whole number, and a float the rounding takes
/// to 2^64 or past (`18446744073709551615.0`) is refused, though the
/// schema's exact maximum would take it. Written as an integer, every
/// value of 0 to `u64::MAX` is exact.
fn whole(n: &serde_json::Number) -> Option<u64> {
    match n.as_u64() {
        Some(v) => Some(v),
        None if n.is_f64() => n.as_f64().and_then(whole_float),
        // A negative integer.
        None => None,
    }
}

/// [`whole`] of a number read as a float.
fn whole_float(v: f64) -> Option<u64> {
    // 2^64, the first whole float past u64.
    const PAST: f64 = 18_446_744_073_709_551_616.0;
    // Whole and inside u64, so the cast is exact.
    (v.fract() == 0.0 && (0.0..PAST).contains(&v)).then_some(v as u64)
}

/// Why the manifest in `body` is not JSON, or the vendored
/// `api/plugin-manifest.schema.json` refuses it in the fields the bar
/// reads ([`Manifest`]), or None. The manifest is an
/// object (`type`), never an array read by position; `label` is required,
/// a string of 1 to [`LABEL_MAX`] characters with no control character
/// (its `description`); `views`, when there, is an array of 1 to
/// [`VIEWS_MAX`] views, each an object with `id` and `entry` required,
/// `id` of `^[a-z-]{1,16}$` ([`view_id`]), `entry` of the schema's
/// pattern with no `..` part ([`schema_entry`]), and `order`, when there,
/// [`whole`]. No null is taken: the schema allows none in these fields.
/// Each view id is there once, the reader's rule of its invalid fixture
/// `view-twice`.
fn schema_refuses(body: &[u8]) -> Option<String> {
    use serde_json::Value;
    let Ok(m) = serde_json::from_slice::<Value>(body) else {
        return Some("it is not JSON".into());
    };
    let Value::Object(m) = m else {
        return Some("it is not a JSON object".into());
    };
    match m.get("label") {
        None => return Some("it has no label".into()),
        Some(Value::String(l)) if l.is_empty() || l.chars().count() > LABEL_MAX => {
            return Some("its label is not 1 to 24 characters".into());
        }
        Some(Value::String(l)) if l.chars().any(char::is_control) => {
            return Some("its label holds a control character".into());
        }
        Some(Value::String(_)) => {}
        Some(_) => return Some("its label is not a string".into()),
    }
    let views = match m.get("views") {
        None => return None,
        Some(Value::Array(views)) => views,
        Some(_) => return Some("its views are not an array".into()),
    };
    if !(1..=VIEWS_MAX).contains(&views.len()) {
        return Some("it lists not 1 to 4 views".into());
    }
    let mut ids = BTreeSet::new();
    for (i, v) in views.iter().enumerate() {
        let Value::Object(v) = v else {
            return Some(format!("its view {i} is not a JSON object"));
        };
        let Some(Value::String(id)) = v.get("id") else {
            return Some(format!("its view {i} has no id that is a string"));
        };
        if !view_id(id) {
            return Some(format!(
                "its view {i} has an id that is not 1 to 16 of a-z and -"
            ));
        }
        if !ids.insert(id.as_str()) {
            return Some("it lists one view id twice".into());
        }
        let Some(Value::String(entry)) = v.get("entry") else {
            return Some(format!("its view {i} has no entry that is a string"));
        };
        if !schema_entry(entry) {
            return Some(format!("its view {i} has an entry the schema refuses"));
        }
        match v.get("order") {
            None => {}
            Some(Value::Number(n)) if whole(n).is_some() => {}
            Some(_) => {
                return Some(format!(
                    "its view {i} has an order that is not a whole number of 0 to 18446744073709551615"
                ));
            }
        }
    }
    None
}

/// The manifest in `body` as the bar reads it, or why it is refused: not
/// JSON, refused by the schema in a field the bar reads
/// ([`schema_refuses`]), or a field the bar reads given twice.
fn read_manifest(body: &[u8]) -> Result<Manifest, String> {
    if let Some(why) = schema_refuses(body) {
        return Err(why);
    }
    serde_json::from_slice::<Manifest>(body)
        .map_err(|_| "it is not JSON of a manifest's shape".into())
}

/// A view of a manifest as the bar reads it: its id, its entry, its
/// place, and whether it opens as a page.
#[derive(serde::Deserialize)]
struct ManifestView {
    id: String,
    entry: String,
    #[serde(default, deserialize_with = "order")]
    order: Option<u64>,
    #[serde(default, rename = "open", deserialize_with = "opens_page")]
    page: bool,
}

/// Whether a view's `open` is `"page"`. Any other value is the factory's
/// plugin reader's to judge, so it reads as not a page and never refuses
/// the manifest here (#2587).
fn opens_page<'de, D>(d: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct Page;
    impl<'v> serde::de::Visitor<'v> for Page {
        type Value = bool;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("any value")
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<bool, E> {
            Ok(v == "page")
        }
        fn visit_bool<E: serde::de::Error>(self, _: bool) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_u64<E: serde::de::Error>(self, _: u64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_i64<E: serde::de::Error>(self, _: i64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_f64<E: serde::de::Error>(self, _: f64) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_unit<E: serde::de::Error>(self) -> Result<bool, E> {
            Ok(false)
        }
        fn visit_seq<A: serde::de::SeqAccess<'v>>(self, mut a: A) -> Result<bool, A::Error> {
            while a.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(false)
        }
        fn visit_map<A: serde::de::MapAccess<'v>>(self, mut a: A) -> Result<bool, A::Error> {
            while a
                .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                .is_some()
            {}
            Ok(false)
        }
    }
    d.deserialize_any(Page)
}

/// Whether `entry` is a view's entry as the manifest's schema has it:
/// `^dist/view(?:/[A-Za-z0-9._-]+)+$` and no part that is `..`.
fn schema_entry(entry: &str) -> bool {
    let Some(rest) = entry.strip_prefix("dist/view/") else {
        return false;
    };
    rest.split('/').all(|p| {
        !p.is_empty()
            && p != ".."
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    })
}

/// Whether `entry` is a view's entry the bar frames: one the schema
/// takes ([`schema_entry`]) with no part that is `.` either. So nothing
/// absolute, no backslash, no percent (no encoded dot or slash) and no
/// way out of the folder reaches the frame's address.
fn entry_path(entry: &str) -> bool {
    schema_entry(entry) && !entry.split('/').any(|p| p == ".")
}

/// Whether `name` is a plugin's name as the element takes it:
/// `^[a-z][a-z0-9]{0,11}$`.
fn plugin_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && name.len() <= 12
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// Whether `id` is a view's id as the manifest and the channel take it:
/// `^[a-z-]{1,16}$`.
fn view_id(id: &str) -> bool {
    (1..=16).contains(&id.len()) && id.chars().all(|c| c.is_ascii_lowercase() || c == '-')
}

/// The views of `annex`'s embedded plugins, from its copy in `views`
/// vouched at `pinned`, on its view site `origin` (#2528). Each plugin's
/// manifest is read through the view site's own answer, so it is the
/// file the set beside the copy vouches for, checked against the plugin's
/// index and package digest at this very read, or it is not read: a
/// folder the set does not name, a changed byte, a link or a copy of
/// another tag than the pin gives no view. Only a folder's name is taken
/// from the listing, and only to ask for its manifest. A plugin whose
/// name the element would refuse and a manifest that is not JSON, that
/// the vendored plugin schema refuses in a field the bar reads (the
/// manifest object, `label`, `views` and each view's `id`, `entry` and
/// `order`: [`schema_refuses`]) or that gives one of those fields twice
/// are left out whole, each with one line that says so. A view's `open`
/// says only whether it is a page. The schema's other fields (`area`,
/// `group`, an unknown field and the rest) are the factory's plugin
/// reader's, and the bar does not hold a manifest to them. A view whose entry the schema takes but is not a
/// plain path under `dist/view/` ([`entry_path`]), or is not served by
/// the view site, checked the same way, is left out with a line.
pub(crate) fn vouched(views: &std::path::Path, pinned: &str, annex: &str, origin: &str) -> Vouched {
    let mut out = Vouched::default();
    let Ok(folders) = std::fs::read_dir(views.join(annex).join("plugin")) else {
        return out;
    };
    let mut plugins: Vec<String> = folders
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    plugins.sort();
    let ask = |path: &str| {
        super::annex_view::answer(
            Some((views, pinned)),
            annex,
            &super::annex_view::Ask::get(path),
            super::annex_view::Named::default(),
            None,
        )
    };
    let mut said = |line: String| out.refused.push(said_line(annex, &line));
    let mut found = Vec::new();
    for plugin in plugins {
        if !plugin_name(&plugin) {
            said(format!("{plugin}: a plugin name the frame refuses"));
            continue;
        }
        let r = ask(&format!("/plugin/{plugin}/{MANIFEST}"));
        // The view site answers 404 for any manifest it does not serve at
        // this read: a folder the set does not name, and also a plugin the
        // set names whose manifest is missing from its index, has a
        // changed byte or cannot be read. Each gives no view, as the doc
        // above says of a folder the set does not name and of a changed
        // byte; the bar says no line of its own for it.
        if r.status() != StatusCode::OK {
            continue;
        }
        let Some(body) = body_now(r) else {
            said(format!(
                "{plugin}: the manifest is refused: the view site did not give it at once"
            ));
            continue;
        };
        let m = match read_manifest(&body) {
            Ok(m) => m,
            Err(why) => {
                said(format!("{plugin}: the manifest is refused: {why}"));
                continue;
            }
        };
        // A label that would hide text shows the plugin's name instead.
        let label = m
            .label
            .filter(|l| !l.chars().any(wire::view_list::hides_char))
            .unwrap_or_else(|| plugin.clone());
        // The manifest was served, so the set names the plugin and the
        // pin: the version is there.
        let Some(version) = super::annex_view::version(views, pinned, annex, &plugin) else {
            continue;
        };
        for v in m.views.unwrap_or_default() {
            if !entry_path(&v.entry) {
                said(format!(
                    "{plugin}: the view {} is not framed: its entry {} is not a plain path under dist/view/",
                    v.id, v.entry
                ));
                continue;
            }
            let at = super::annex_view::scope("", &version, &plugin);
            if ask(&format!("{at}{}", v.entry)).status() != StatusCode::OK {
                said(format!(
                    "{plugin}: the view {} is not framed: the view site does not serve its entry {}",
                    v.id, v.entry
                ));
                continue;
            }
            found.push(PluginView {
                annex: annex.to_owned(),
                plugin: plugin.clone(),
                id: v.id,
                entry: v.entry,
                label: label.clone(),
                order: v.order.unwrap_or(u64::MAX),
                origin: origin.to_owned(),
                version: version.clone(),
                page: v.page,
            });
        }
    }
    out.views = found;
    out
}

/// The whole body of `r` when it is there already, as a served file's
/// is; None for one that would have to wait, which a served file never
/// does.
fn body_now(r: Response<Out>) -> Option<Bytes> {
    use std::future::Future as _;
    let mut collect = std::pin::pin!(r.into_body().collect());
    match collect
        .as_mut()
        .poll(&mut Context::from_waker(std::task::Waker::noop()))
    {
        Poll::Ready(Ok(c)) => Some(c.to_bytes()),
        _ => None,
    }
}

impl App {
    /// The views of every annex's embedded plugins the bar may frame now
    /// (#2528): for each annex whose view site this workshop serves, on
    /// for a factory with a release, while the settings clone pins it at a
    /// tag, the views of its copy vouched at that tag, on its view site
    /// beside the landing site. None with no sign-in set up, as there is
    /// then no landing site.
    pub(super) fn plugin_views(&self) -> Vec<PluginView> {
        let Some((on, pins)) = self.view_annexes.get() else {
            return Vec::new();
        };
        let dir = self
            .view_dir
            .get()
            .map_or(std::path::Path::new(super::annex_view::FOLDER), |d| {
                d.as_path()
            });
        let mut out = Vec::new();
        for annex in on {
            let Some(pinned) = pins.now(annex) else {
                continue;
            };
            let Some(origin) = self.view_site(annex) else {
                continue;
            };
            let read = vouched(dir, &pinned, annex, &origin);
            self.view_lists.say_refused(annex, &read.refused);
            out.extend(read.views);
        }
        out
    }

    /// The origin of `annex`'s view site beside the landing site, whether
    /// it is served or not. None with no sign-in set up, as there is then
    /// no landing site.
    pub(crate) fn view_site(&self, annex: &str) -> Option<String> {
        let site = format!("{annex}{}", settings::view::annex::VIEW_LABEL);
        settings::dashboard_origin(&self.landing_site()?, &site).filter(|o| settings::is_origin(o))
    }
}

/// What the list poll keeps: each part's last good list and when it was
/// read, and each part's last failed ask by kind, so a poll that stays
/// broken says so once.
#[derive(Default)]
pub(crate) struct Kept {
    /// Each part's last good list and the second of its last good read,
    /// by the part's name.
    lists: Mutex<BTreeMap<String, KeptList>>,
    /// Each part's last failed ask, by its kind.
    faults: Mutex<BTreeMap<String, String>>,
    /// The views each part's last read left out and the second they were
    /// last said, so a list that keeps leaving the same view out says it
    /// once and not every round, and a list whose left-out views keep
    /// changing is said at most once in [`SAY_EVERY`].
    said: Mutex<BTreeMap<String, Said>>,
    /// Where the poll's file goes, once `serve` names the state
    /// directory. None means no file is written, as before a workshop
    /// was told where its state is.
    dir: OnceLock<std::path::PathBuf>,
    /// The last failed write of the file, said once while it lasts.
    write_fault: Mutex<Option<String>>,
    /// The plugin views each part's list names that no vouched manifest
    /// of that part holds, as last said (#2528).
    unvouched: Mutex<BTreeMap<String, Vec<String>>>,
    /// The plugins and views each annex's vouched copy holds that the bar
    /// does not frame, as last said (#2528).
    refused: Mutex<BTreeMap<String, Vec<String>>>,
    /// The annexes the poll asks, as `serve` read them from the registry
    /// once. None given, none asked.
    annexes: OnceLock<Vec<Annex>>,
}

/// A kept list with the second of its last good read, so age can end the
/// keeping the way [`crate::fragment`]'s `at` ends a fragment's.
struct KeptList {
    read: view_list::Read,
    at: i64,
}

/// Whether a list read at `at` is past its keeping at `now`: too old, or
/// read from the future, as [`crate::fragment`] ages its kept.
fn aged_out(at: i64, now: i64) -> bool {
    !(0..=view_list::MAX_AGE).contains(&(now - at))
}

impl Kept {
    /// The part's last good list, as the poll kept it, while it is fresh:
    /// older than [`view_list::MAX_AGE`] past its last good read it is
    /// gone and said, as [`crate::fragment`] ages a kept fragment. The
    /// check and the drop are one taking of the lock, so a `get` cannot
    /// drop what the poll just refreshed.
    /// The kept list of `part`, if one is held and young: the tests' look
    /// at one part, where the shell's bar reads them all ([`Kept::fresh`]).
    #[cfg(test)]
    pub(crate) fn get(&self, part: &str, now: i64) -> Option<view_list::Read> {
        let mut lists = lock(&self.lists);
        match lists.get(part) {
            Some(kept) if !aged_out(kept.at, now) => Some(kept.read.clone()),
            Some(_) => {
                lists.remove(part);
                drop(lists);
                self.fault(part, Some("aged out".to_owned()));
                None
            }
            None => None,
        }
    }

    /// Every part's kept list that is young at `now`, by the part's name:
    /// what the shell's bar draws its menu from, every registered annex's
    /// list and not one named part's (#2098, spec 7.2). An aged list is
    /// dropped and said first, as [`Kept::get`] drops one.
    pub(crate) fn fresh(&self, now: i64) -> Vec<(String, view_list::Read)> {
        self.prune(now);
        lock(&self.lists)
            .iter()
            .map(|(part, kept)| (part.clone(), kept.read.clone()))
            .collect()
    }

    /// Drops every kept list past its keeping and says each once, under
    /// the fault's saying rule: a part that stays unreachable loses its
    /// views at the age, not forever after. The taking and the dropping
    /// are one lock, so no `get` in between can leave an aged list kept.
    fn prune(&self, now: i64) {
        let aged: Vec<String> = {
            let mut lists = lock(&self.lists);
            let aged: Vec<String> = lists
                .iter()
                .filter(|(_, kept)| aged_out(kept.at, now))
                .map(|(part, _)| part.clone())
                .collect();
            for part in &aged {
                lists.remove(part);
            }
            aged
        };
        for part in aged {
            self.fault(&part, Some("aged out".to_owned()));
        }
    }

    /// Where the poll's file goes: the state directory that `serve`
    /// names, once.
    pub(crate) fn set_dir(&self, dir: std::path::PathBuf) {
        let _ = self.dir.set(dir);
    }

    /// The annexes the poll asks: what `serve` read of the registry,
    /// once.
    pub(crate) fn set_annexes(&self, annexes: Vec<Annex>) {
        let _ = self.annexes.set(annexes);
    }

    /// The file's entries as the keeper holds them at `now`: every part
    /// with a kept list or a fault, by name. An aged list is dropped
    /// first, so the file never shows views the keeper would not answer
    /// with, and a part whose list was refused is the entry of no views
    /// and its fault: never stale views next to a fault.
    fn entries(&self, now: i64) -> Vec<wire::view_list::Entry> {
        self.prune(now);
        let lists = lock(&self.lists);
        let faults = lock(&self.faults);
        let parts: std::collections::BTreeSet<&String> =
            lists.keys().chain(faults.keys()).collect();
        parts
            .into_iter()
            .map(|part| wire::view_list::Entry {
                part: part.clone(),
                views: lists
                    .get(part)
                    .map(|kept| kept.read.list.views.clone())
                    .unwrap_or_default(),
                at: lists.get(part).map(|kept| kept.at),
                fault: faults.get(part).cloned(),
            })
            .collect()
    }

    /// What the poll keeps, written to [`wire::view_list::FILE`] under
    /// the state directory with [`settings::write_atomic`], the one way
    /// this workspace replaces a file, so the status command reads either
    /// the previous whole file or the new one, never a half. The sync
    /// write is an effect at the edge: it runs on a blocking task, as
    /// [`super::App`]'s other file writes do, so a slow disk never holds
    /// the poll's loop. A write that fails is said once, like a failed
    /// ask; the old file stays while it lasts. No directory, no write: a
    /// workshop not told its state keeps no file.
    async fn write(&self, now: i64) {
        let Some(dir) = self.dir.get() else {
            return;
        };
        let body = serde_json::to_vec(&self.entries(now)).expect("the entries are JSON");
        let path = dir.join(wire::view_list::FILE);
        let said = path.clone();
        let done = tokio::task::spawn_blocking(move || settings::write_atomic(&path, &body, 0o666))
            .await
            .map_err(|_| format!("{}: the write task died", said.display()))
            .and_then(|w| w.map_err(|e| format!("{}: {e}", said.display())));
        self.wrote(done.err());
    }

    /// Says a failed write of the file once, and its ending once, as
    /// [`Kept::fault`] does an ask's.
    fn wrote(&self, fault: Option<String>) {
        let mut last = lock(&self.write_fault);
        if *last == fault {
            return;
        }
        match &fault {
            Some(why) => eprintln!("industry-workshop: the view lists file: {why}"),
            None => {
                if last.is_some() {
                    eprintln!("industry-workshop: the view lists file is written again");
                }
            }
        }
        *last = fault;
    }

    /// One answer of the ask. A read list is kept and its left-out views
    /// said. A part that stops serving its list, or whose list fails to
    /// read whole, loses its views at once: the spec's rule that a list
    /// that fails to read leaves that part's views out. A transport
    /// failure keeps the last good list, as the fragment poll does, until
    /// the list ages out at [`view_list::MAX_AGE`].
    fn apply(&self, part: &str, ask: Ask, at: i64) {
        match ask {
            Ask::Read(read) => {
                self.say(part, &read.left_out, at);
                lock(&self.lists).insert(part.to_owned(), KeptList { read, at });
                self.fault(part, None);
            }
            Ask::NotServed => {
                lock(&self.lists).remove(part);
                self.fault(part, Some("not served".to_owned()));
            }
            Ask::Refused(why) => {
                lock(&self.lists).remove(part);
                self.fault(part, Some(why));
            }
            Ask::Failed(kind) => self.fault(part, Some(kind)),
        }
        self.prune(at);
    }

    /// Logs a failed ask by its kind only, and only when the kind changes.
    fn fault(&self, part: &str, fault: Option<String>) {
        ask::fault_said(
            &self.faults,
            part,
            fault,
            |part, kind| format!("industry-workshop: {part}'s view list: {kind}"),
            |part| format!("industry-workshop: {part}'s view list is read again"),
        );
    }

    /// Says each plugin view a part's list names that no vouched manifest
    /// of that part holds (#2528), when the part's set of them is not the
    /// one said last time, and answers the lines said. A plant's list
    /// keeps its surfaces only: the bar draws an annex's plugin views from
    /// `vouched` alone, so every plugin view of a list is left out, and
    /// one the set lacks is said. A part with none lacking is forgotten,
    /// so a lack that comes back is said again.
    pub(crate) fn say_unvouched(
        &self,
        kept: &[(String, wire::view_list::View)],
        vouched: &[PluginView],
    ) -> Vec<String> {
        let mut lacking: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for (part, v) in kept {
            if v.source.kind == wire::view_list::SourceKind::Plugin
                && !vouched.iter().any(|p| p.annex == *part && p.id == v.id)
            {
                lacking.entry(part).or_default().push(v.id.clone());
            }
        }
        let mut said = lock(&self.unvouched);
        said.retain(|part, _| lacking.contains_key(part.as_str()));
        let mut lines = Vec::new();
        for (part, ids) in lacking {
            if said.get(part).is_some_and(|was| *was == ids) {
                continue;
            }
            for id in &ids {
                let line = said_line(
                    part,
                    &format!("{id}: a plugin view the vouched set does not hold"),
                );
                eprintln!("{line}");
                lines.push(line);
            }
            said.insert(part.to_owned(), ids);
        }
        lines
    }

    /// Says the lines of the plugins and views of `annex`'s vouched copy
    /// the bar does not frame ([`vouched`]), when they are not the lines
    /// said last time, and answers the lines said. None now forgets the
    /// last, so the same lines coming back are said again.
    pub(crate) fn say_refused(&self, annex: &str, lines: &[String]) -> Vec<String> {
        let mut said = lock(&self.refused);
        if lines.is_empty() {
            said.remove(annex);
            return Vec::new();
        }
        if said.get(annex).is_some_and(|was| was == lines) {
            return Vec::new();
        }
        for line in lines {
            eprintln!("{line}");
        }
        said.insert(annex.to_owned(), lines.to_vec());
        lines.to_vec()
    }

    /// Logs the views this read left out, when they are not the set said
    /// last time and the part said none in the last [`SAY_EVERY`]
    /// seconds, and answers the lines said. Only the first [`SAY_FIRST`]
    /// views get a line each; one more line gives the count of the rest,
    /// so one list writes a few lines however many views it leaves out
    /// (#2862). A set held back by the interval is said at the first read
    /// after it, if it still differs from the one said. A read that leaves
    /// nothing out is noted unsaid, so the same views coming back are said
    /// again, still no sooner than the interval allows.
    fn say(&self, part: &str, left_out: &[String], now: i64) -> Vec<String> {
        let mut said = lock(&self.said);
        let was = said.get(part);
        if was.is_some_and(|was| was.views == left_out) {
            return Vec::new();
        }
        let last = was.and_then(|was| was.at);
        if left_out.is_empty() {
            said.insert(
                part.to_owned(),
                Said {
                    views: Vec::new(),
                    at: last,
                },
            );
            return Vec::new();
        }
        if last.is_some_and(|at| (0..SAY_EVERY).contains(&(now - at))) {
            return Vec::new();
        }
        let mut lines: Vec<String> = left_out
            .iter()
            .take(SAY_FIRST)
            .map(|line| said_line(part, line))
            .collect();
        if left_out.len() > SAY_FIRST {
            lines.push(format!(
                "industry-workshop: {part}'s view list leaves out {} more views",
                left_out.len() - SAY_FIRST
            ));
        }
        for line in &lines {
            eprintln!("{line}");
        }
        said.insert(
            part.to_owned(),
            Said {
                views: left_out.to_vec(),
                at: Some(now),
            },
        );
        lines
    }
}

/// A part's left-out views as last noted, and the second they were last
/// said: None while the part has said none.
struct Said {
    views: Vec<String>,
    at: Option<i64>,
}

/// The most left-out views of one read that get a line each; the rest are
/// said as a count.
const SAY_FIRST: usize = 5;

/// The fewest seconds between two reports of one part's left-out views:
/// ten minutes. A list is read every [`view_list::POLL`], so a part whose
/// left-out views change at every read writes one report in twenty
/// rounds, not one every round.
const SAY_EVERY: i64 = 600;

/// The longest a left-out view is said at, in characters of the line the
/// reader made. An id and a message from a bad list are not trusted to be
/// short.
const LINE_MAX: usize = 200;

/// One left-out line as it is logged. A bad view names itself, so the
/// log shows one line, never more: whitespace and controls, the line and
/// paragraph separators, the bidi controls, and the zero-width, joining,
/// annotation and tag characters are each escaped as `\u(n)`, and the
/// line is capped at [`LINE_MAX`] characters without splitting an escape:
/// a line of plain text reaches exactly the cap. The log keeps its
/// promise of one line per view, whatever a part answers.
fn said_line(part: &str, line: &str) -> String {
    // Escaped pieces first, so the cap can stop at a piece's end and
    // never cut one in half.
    let mut pieces = Vec::new();
    for ch in line.chars() {
        let plain = matches!(ch, ' '..='~') || {
            // Everything above ASCII passes except what can break a line,
            // hide text or end a format run: whitespace of any width, and
            // every character the one hides check in `wire::view_list`
            // refuses in kept text. The check has one owner, so what the
            // log escapes and what the reader refuses cannot part.
            ch > '\u{7f}' && !ch.is_whitespace() && !wire::view_list::hides_char(ch)
        };
        if plain {
            pieces.push(ch.to_string());
        } else {
            pieces.push(format!("\\u({})", ch as u32));
        }
    }
    // A line that fits goes whole; a longer one is capped at the last
    // whole pieces that leave room for the ellipsis, so a line of plain
    // text of exactly the cap reaches it uncut.
    let mut kept: Vec<String> = Vec::new();
    let mut len = 0;
    let mut cut = false;
    for piece in pieces {
        let n = piece.chars().count();
        if len + n > LINE_MAX {
            cut = true;
            break;
        }
        len += n;
        kept.push(piece);
    }
    if cut {
        while len > LINE_MAX - 1 {
            len -= kept.pop().map_or(0, |p| p.chars().count());
        }
        kept.push("…".to_owned());
    }
    format!(
        "industry-workshop: {part}'s view list leaves out {}",
        kept.concat()
    )
}

enum Ask {
    /// A list that read: kept, with its left-out views said.
    Read(view_list::Read),
    /// The part answers 404: it serves no list, so its views go.
    NotServed,
    /// The whole body refused: by the typed reader (`version <n>`,
    /// `malformed`, `unreadable` for kept text that hides) or by the cap
    /// (`too large`). Its views go and the fault names the kind.
    Refused(String),
    /// The ask itself failed: `timeout`, `refused`, `status <n>`,
    /// `broken body`, `cannot ask` or `no door`. The last good list stays
    /// until it ages out.
    Failed(String),
}

impl App {
    /// Asks each registered annex for its view list now, and every
    /// [`view_list::POLL`] after, for as long as the workshop runs.
    /// Without Obeya's access, which holds the bridge's door, it returns
    /// at once, as [`App::keep_fragments`] does.
    pub async fn keep_view_lists(self: Arc<Self>) {
        if self.obeya.get().is_none() {
            return;
        }
        let client = asker();
        loop {
            self.view_lists_round(&client).await;
            tokio::time::sleep(view_list::POLL).await;
        }
    }

    async fn view_lists_round(&self, client: &Asker) {
        let Some(o) = self.obeya.get() else {
            return;
        };
        self.view_lists.round(client, o.door(), now).await;
    }
}

impl Kept {
    /// Every annex the settings register, as the start read them.
    pub(crate) fn annexes(&self) -> &[Annex] {
        self.annexes.get().map(Vec::as_slice).unwrap_or_default()
    }

    /// One round of the poll: each annex asked in turn, each answer kept
    /// under its own name, then one write of the file. `clock` is read
    /// once, after the asks, for the keeping and the writing, so the file
    /// says what the keeper said at one instant.
    async fn round(&self, client: &Asker, door: Option<SocketAddr>, clock: impl Fn() -> i64) {
        let annexes = self.annexes();
        let mut asked = Vec::with_capacity(annexes.len());
        for annex in annexes {
            asked.push((annex.name.as_str(), ask_annex(client, door, annex).await));
        }
        let at = clock();
        for (name, ask) in asked {
            self.apply(name, ask, at);
        }
        self.write(at).await;
    }
}

/// Asks one annex for its list. An annex with no registered url, or one
/// that is not an origin, is not asked: its entry is refused whole as
/// `unreadable`, its views out and the other annexes' untouched.
async fn ask_annex(client: &Asker, door: Option<SocketAddr>, annex: &Annex) -> Ask {
    match annex.origin.as_deref().and_then(authority) {
        Some(host) => ask_view_list(client, door, host).await,
        None => Ask::Refused("unreadable".to_owned()),
    }
}

async fn ask_view_list(client: &Asker, door: Option<SocketAddr>, host: &str) -> Ask {
    // The list is a public document: no key goes with the ask.
    let raw = ask::ask_door(
        client,
        door,
        host,
        None,
        "/view-list",
        view_list::BODY_MAX,
        view_list::TIMEOUT,
    )
    .await;
    ask_of(raw)
}

/// What the poll makes of one ask's raw answer: the fault words the
/// status command reads back (`wire::view_list::reached`, #2272), so a
/// test ties each way an ask ends to that reading.
fn ask_of(raw: ask::Raw) -> Ask {
    let failed = |kind: &str| Ask::Failed(kind.to_owned());
    // Each way the ask itself fails carries its Ask already, with a word
    // of its own, so no two ways that treat the kept list differently
    // can say the same kind and go unsaid.
    match raw {
        ask::Raw::Ok(body) => match view_list::read(&body) {
            Ok(read) => Ask::Read(read),
            // The fault names the kind only, never the body, as the
            // fragment poll logs its kind only: a body that changes each
            // poll says the same thing once.
            Err(view_list::Refused::Version(v)) => Ask::Refused(format!("version {v}")),
            Err(view_list::Refused::Malformed(_)) => Ask::Refused("malformed".to_owned()),
            Err(view_list::Refused::Text) => Ask::Refused("unreadable".to_owned()),
        },
        ask::Raw::NotFound => Ask::NotServed,
        // A body over the cap is the part serving what no reader can
        // hold: a refusal of the whole body, like a malformed one, so
        // its views go. A body that breaks mid-read is the ask
        // failing, and the last good list stays.
        ask::Raw::TooLarge => Ask::Refused("too large".to_owned()),
        ask::Raw::BrokenBody => failed("broken body"),
        ask::Raw::CannotAsk => failed("cannot ask"),
        ask::Raw::Timeout => failed("timeout"),
        ask::Raw::Refused => failed("refused"),
        ask::Raw::NoDoor => failed("no door"),
        ask::Raw::Status(status) => failed(&format!("status {status}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::asker;
    use hyper_util::rt::TokioIo;
    use std::net::SocketAddr;
    use tokio::net::TcpListener;

    const SAMPLE: &str = include_str!("../../../../api/view-list.sample.json");

    /// The part the single-annex tests ask: the one annex industry knows.
    const PART: &str = settings::view::annex::NAME;

    /// The `Host` the single-annex tests ask under; the fakes answer any.
    const HOST: &str = "annex.example.org";

    /// The clock the tests answer the ask with: one fixed second, so the
    /// age of a kept list is what a test sets and never the wall.
    const NOW: i64 = 1_700_000_000;

    /// What the fake Obeya answers, changed as a test goes on.
    #[derive(Clone)]
    struct Says {
        status: u16,
        body: Option<String>,
        delay: std::time::Duration,
    }

    impl Default for Says {
        fn default() -> Self {
            Says {
                status: 200,
                body: Some(SAMPLE.to_owned()),
                delay: std::time::Duration::ZERO,
            }
        }
    }

    /// A fake Obeya at the returned door, answering `/view-list` with what
    /// `says` holds; anything else it answers 404.
    async fn fake_obeya() -> (SocketAddr, Arc<Mutex<Says>>) {
        let says = Arc::new(Mutex::new(Says::default()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let door = listener.local_addr().unwrap();
        let s = Arc::clone(&says);
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let s = Arc::clone(&s);
                tokio::spawn(async move {
                    let service =
                        hyper::service::service_fn(move |req: Request<hyper::body::Incoming>| {
                            let s = Arc::clone(&s);
                            async move {
                                let says = s.lock().unwrap().clone();
                                tokio::time::sleep(says.delay).await;
                                let asked = req.uri().path() == "/view-list";
                                let (status, body) = if asked {
                                    (says.status, says.body.unwrap_or_default())
                                } else {
                                    (404, String::new())
                                };
                                Ok::<_, std::convert::Infallible>(
                                    hyper::Response::builder()
                                        .status(status)
                                        .body(Full::new(Bytes::from(body)))
                                        .unwrap(),
                                )
                            }
                        });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        (door, says)
    }

    #[tokio::test]
    async fn a_good_list_is_kept() {
        let (door, _says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        let read = kept
            .get(settings::view::annex::NAME, NOW)
            .expect("the sample list is kept");
        assert_eq!(read.list.part, settings::view::annex::NAME);
        assert_eq!(read.list.views.len(), 1);
        assert!(read.left_out.is_empty());
    }

    #[tokio::test]
    async fn a_part_that_stops_serving_its_list_loses_it() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert!(kept.get(settings::view::annex::NAME, NOW).is_some());
        *says.lock().unwrap() = Says {
            status: 404,
            body: None,
            delay: std::time::Duration::ZERO,
        };
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert!(
            kept.get(settings::view::annex::NAME, NOW).is_none(),
            "a part that serves no list keeps one"
        );
    }

    /// A transport failure keeps the last good list: a part that is down
    /// or answers in error keeps its views, as the fragment poll keeps a
    /// fragment.
    #[tokio::test]
    async fn a_failed_ask_keeps_the_last_good_list() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        let good = kept
            .get(settings::view::annex::NAME, NOW)
            .expect("the sample list is kept");
        *says.lock().unwrap() = Says {
            status: 500,
            body: None,
            delay: std::time::Duration::ZERO,
        };
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert_eq!(
            kept.get(settings::view::annex::NAME, NOW)
                .expect("the last good list"),
            good,
            "a 500 replaced it"
        );
    }

    /// An error status over the body cap is still an error status: the
    /// ask says its kind before the body is read, so a proxy error page
    /// of any size fails the ask and keeps the list, as the same status
    /// with a small body does (#2866).
    #[tokio::test]
    async fn an_error_answer_with_a_large_body_keeps_the_list() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        let good = kept
            .get(settings::view::annex::NAME, NOW)
            .expect("the sample list is kept");
        *says.lock().unwrap() = Says {
            status: 502,
            body: Some("x".repeat(view_list::BODY_MAX + 6 * 1024)),
            delay: std::time::Duration::ZERO,
        };
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert_eq!(
            kept.get(settings::view::annex::NAME, NOW)
                .expect("the last good list"),
            good,
            "a 502 with a body over the cap replaced it"
        );
    }

    /// The spec's rule 3 of the list: a list that fails to read whole
    /// leaves that part's views out, not keeps them stale. A body that is
    /// not a list, and a list of another version, each clear the kept
    /// list, whatever the last good one held.
    #[tokio::test]
    async fn a_list_that_fails_to_read_loses_its_views() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert!(kept.get(settings::view::annex::NAME, NOW).is_some());
        let refused_bodies = [
            "not json".to_owned(),
            format!(
                "{{\"list\": 2, \"part\": \"{}\", \"version\": \"1\", \"views\": []}}",
                PART
            ),
        ];
        for body in refused_bodies {
            *says.lock().unwrap() = Says {
                status: 200,
                body: Some(body.to_owned()),
                delay: std::time::Duration::ZERO,
            };
            kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
            assert!(
                kept.get(settings::view::annex::NAME, NOW).is_none(),
                "{body} left a stale list kept"
            );
        }
    }

    /// The age ends the keeping: a part whose transport keeps failing
    /// keeps its last good list at most [`view_list::MAX_AGE`] past the
    /// read, then its views go the way of a list that fails to read.
    #[tokio::test]
    async fn a_list_that_ages_out_loses_its_views() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert!(
            kept.get(settings::view::annex::NAME, NOW).is_some(),
            "the good read was not kept"
        );
        *says.lock().unwrap() = Says {
            status: 500,
            body: None,
            delay: std::time::Duration::ZERO,
        };
        let later = NOW + view_list::MAX_AGE + 1;
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, later);
        assert!(
            kept.get(PART, later).is_none(),
            "a list past its age kept its views",
        );
    }

    /// A 200 whose body is over the cap is a refusal of the whole body,
    /// not a transport failure: it leaves the views out instead of
    /// keeping the last good list. The padding is spaces, so the body
    /// stays valid JSON and only the cap can be the reason.
    #[tokio::test]
    async fn an_over_cap_list_is_refused() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert!(
            kept.get(settings::view::annex::NAME, NOW).is_some(),
            "the good read was not kept"
        );
        *says.lock().unwrap() = Says {
            status: 200,
            body: Some(format!("{SAMPLE}{}", " ".repeat(view_list::BODY_MAX))),
            delay: std::time::Duration::ZERO,
        };
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert!(
            kept.get(settings::view::annex::NAME, NOW).is_none(),
            "an over-cap body kept the last good list",
        );
        *says.lock().unwrap() = Says {
            status: 200,
            body: Some(format!(
                "{SAMPLE}{}",
                " ".repeat(view_list::BODY_MAX - SAMPLE.len() - 16)
            )),
            delay: std::time::Duration::ZERO,
        };
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert!(
            kept.get(settings::view::annex::NAME, NOW).is_some(),
            "a valid body under the cap was refused",
        );
    }

    #[tokio::test]
    async fn a_slow_answer_keeps_the_last_good_list() {
        let (door, says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        let good = kept
            .get(settings::view::annex::NAME, NOW)
            .expect("the sample list is kept");
        *says.lock().unwrap() = Says {
            status: 200,
            body: Some(SAMPLE.to_owned()),
            delay: view_list::TIMEOUT * 3,
        };
        let started = std::time::Instant::now();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert!(
            started.elapsed() < view_list::TIMEOUT * 2,
            "the ask outlived its timeout"
        );
        assert_eq!(
            kept.get(settings::view::annex::NAME, NOW)
                .expect("the last good list"),
            good
        );
    }

    #[tokio::test]
    async fn no_door_is_said_and_nothing_is_asked() {
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), None, HOST).await, NOW);
        assert!(kept.get(settings::view::annex::NAME, NOW).is_none());
    }

    /// A view this reader does not know is left out and said, and the
    /// poller keeps the list the rest makes.
    #[tokio::test]
    async fn a_list_with_a_bad_view_is_kept_with_the_rest() {
        let (door, says) = fake_obeya().await;
        let mut v: serde_json::Value = serde_json::from_str(SAMPLE).expect("sample");
        let good = v["views"][0].clone();
        let mut bad = good.clone();
        bad["id"] = "bad".into();
        bad["for"] = "everyone signed in".into();
        v["views"] = serde_json::json!([bad, good]);
        *says.lock().unwrap() = Says {
            status: 200,
            body: Some(v.to_string()),
            delay: std::time::Duration::ZERO,
        };
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        let read = kept
            .get(settings::view::annex::NAME, NOW)
            .expect("the list is kept");
        assert_eq!(read.list.views.len(), 1);
        assert_eq!(read.list.views[0].id, "room");
        assert_eq!(read.left_out.len(), 1);
        assert!(read.left_out[0].starts_with("bad"), "{}", read.left_out[0]);
    }

    /// An id and a message come from a bad list and are said as they
    /// came, so each class a name can hide behind is caught: a newline,
    /// a control, a line or paragraph separator, a bidi control, and the
    /// format and tag characters the escaper names; the capped line of
    /// plain text is exactly the cap.
    #[test]
    fn a_said_line_is_escaped_and_capped() {
        let sneaky = format!(
            "a\nb\u{7}\u{2028}\u{202e}\u{61c}\u{180e}\u{2060}\u{206a}\u{fff9}\u{e0040}{}",
            "x".repeat(LINE_MAX * 2)
        );
        let line = said_line(PART, &sneaky);
        assert!(!line.contains('\n'), "the said line broke into two");
        for (what, ch) in [
            ("newline", '\n'),
            ("bell", '\u{7}'),
            ("separator", '\u{2028}'),
            ("bidi", '\u{202e}'),
            ("arabic mark", '\u{61c}'),
            ("mongolian separator", '\u{180e}'),
            ("word joiner", '\u{2060}'),
            ("format toggle", '\u{206a}'),
            ("annotation control", '\u{fff9}'),
            ("tag character", '\u{e0040}'),
        ] {
            assert!(!line.contains(ch), "a {what} reached the log");
            assert!(
                line.contains(&format!("\\u({})", ch as u32)),
                "the {what} was not escaped: {line}"
            );
        }
        let said = line
            .strip_prefix("industry-workshop: obeya's view list leaves out ")
            .expect("the said line lost its head");
        assert_eq!(said.chars().count(), LINE_MAX, "the cap: {said}");
        assert!(said.ends_with('…'), "the capped line: {said}");
    }

    /// The cap lands between whole escaped pieces, never inside one: a
    /// long line whose tail would have been cut mid-escape ends short of
    /// the cap with no half escape, and every escape that remains is
    /// closed.
    #[test]
    fn the_cap_never_splits_an_escape() {
        let line = format!("{}{}", "x".repeat(LINE_MAX - 5), '\u{2028}');
        let said = said_line(PART, &line)
            .strip_prefix("industry-workshop: obeya's view list leaves out ")
            .expect("the said line lost its head")
            .to_owned();
        assert!(said.chars().count() <= LINE_MAX, "the cap was overrun");
        assert!(said.ends_with('…'), "the capped line: {said}");
        assert!(
            !said.contains(&format!("\\u({})", '\u{2028}' as u32)),
            "the escape at the cut was not left whole or left out: {said}"
        );
        assert_eq!(
            said.matches("\\u(").count(),
            said.matches(')').count(),
            "an escape was split: {said}"
        );
    }

    /// A plain line of exactly the cap reaches it whole, without the
    /// ellipsis: the cap cuts longer lines, not lines of its own length.
    fn left_out(n: usize, tag: &str) -> Vec<String> {
        (0..n).map(|i| format!("{tag}{i}: a bad view")).collect()
    }

    /// A list that leaves out many views says the first few, a line each,
    /// and the count of the rest in one more line: a list at the cap
    /// writes a few lines, not one for each view (#2862).
    #[test]
    fn many_left_out_views_say_the_first_few_and_a_count() {
        let kept = Kept::default();
        let views = left_out(32_741, "v");
        let lines = kept.say(PART, &views, NOW);
        assert_eq!(lines.len(), SAY_FIRST + 1, "{lines:?}");
        for (line, view) in lines[..SAY_FIRST].iter().zip(&views) {
            assert_eq!(*line, said_line(PART, view));
        }
        assert_eq!(
            lines[SAY_FIRST],
            format!(
                "industry-workshop: obeya's view list leaves out {} more views",
                32_741 - SAY_FIRST
            )
        );
        let few = left_out(SAY_FIRST, "w");
        let lines = kept.say("other", &few, NOW);
        assert_eq!(
            lines.len(),
            SAY_FIRST,
            "no count line for none more: {lines:?}"
        );
    }

    /// The same left-out views are said once. Views that change within
    /// [`SAY_EVERY`] of the last report are held back, and the first read
    /// at or past the interval says the set it leaves out then; each part
    /// keeps its own interval.
    #[test]
    fn left_out_views_are_said_at_most_once_an_interval() {
        let kept = Kept::default();
        let a = left_out(3, "a");
        let b = left_out(3, "b");
        let c = left_out(3, "c");
        assert_eq!(kept.say(PART, &a, NOW).len(), 3);
        assert!(
            kept.say(PART, &a, NOW + 30).is_empty(),
            "the same set twice"
        );
        assert!(kept.say(PART, &b, NOW + 60).is_empty(), "a change too soon");
        assert!(
            kept.say(PART, &c, NOW + SAY_EVERY - 1).is_empty(),
            "a change one second too soon"
        );
        assert_eq!(kept.say("other", &b, NOW + 60).len(), 3, "another part");
        let lines = kept.say(PART, &c, NOW + SAY_EVERY);
        assert_eq!(
            lines,
            c.iter().map(|v| said_line(PART, v)).collect::<Vec<_>>()
        );
        assert!(
            kept.say(PART, &c, NOW + SAY_EVERY + 10).is_empty(),
            "said already"
        );
        // The set held back at the change is said once the interval is up,
        // though the read then leaves the same views out as the held one.
        assert!(kept.say(PART, &a, NOW + SAY_EVERY + 30).is_empty());
        assert_eq!(kept.say(PART, &a, NOW + 2 * SAY_EVERY).len(), 3);
    }

    /// A read that leaves nothing out says nothing and is noted, so the
    /// same views coming back are said again, once the interval allows;
    /// and the round-by-round churn of a faulty list writes one report an
    /// interval at most.
    #[test]
    fn views_left_out_again_are_said_again_after_the_interval() {
        let kept = Kept::default();
        let a = left_out(2, "a");
        assert_eq!(kept.say(PART, &a, NOW).len(), 2);
        assert!(kept.say(PART, &[], NOW + 30).is_empty());
        assert!(kept.say(PART, &a, NOW + 60).is_empty(), "back too soon");
        assert_eq!(kept.say(PART, &a, NOW + SAY_EVERY).len(), 2);
        let mut said = 0;
        for round in 0..2880 {
            let views = left_out(SAY_FIRST * 4, &format!("r{round}_"));
            said += kept
                .say(PART, &views, NOW + 2 * SAY_EVERY + round * 30)
                .len();
        }
        // A day of 30 s rounds, each with a new set: one report of six
        // lines every ten minutes, 144 reports.
        assert_eq!(said, 144 * (SAY_FIRST + 1));
    }

    #[test]
    fn the_cap_fits_a_plain_line_exactly() {
        let plain = "x".repeat(LINE_MAX);
        let said = said_line(PART, &plain)
            .strip_prefix("industry-workshop: obeya's view list leaves out ")
            .expect("the said line lost its head")
            .to_owned();
        assert_eq!(said, plain, "a plain line of the cap was cut");
        let long = "x".repeat(LINE_MAX + 1);
        let said = said_line(PART, &long)
            .strip_prefix("industry-workshop: obeya's view list leaves out ")
            .expect("the said line lost its head")
            .to_owned();
        assert_eq!(said.chars().count(), LINE_MAX, "the cap was overrun");
        assert!(said.ends_with('…'), "the capped line: {said}");
    }

    /// A part that only ever answered in error has no list to keep: the
    /// entry says no views with its fault from the first round.
    #[tokio::test]
    async fn a_part_that_never_answered_says_no_views_and_its_fault() {
        let (door, says) = fake_obeya().await;
        *says.lock().unwrap() = Says {
            status: 500,
            body: None,
            delay: std::time::Duration::ZERO,
        };
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        let entries = kept.entries(NOW);
        assert_eq!(entries.len(), 1, "the asked part is in: {entries:?}");
        assert_eq!(entries[0].part, PART);
        assert!(entries[0].views.is_empty());
        assert_eq!(entries[0].at, None);
        assert_eq!(entries[0].fault.as_deref(), Some("status 500"));
    }

    /// What the poll keeps reaches the state directory as
    /// [`wire::view_list::FILE`], and the typed entries say the kept
    /// views, the second of the good read, and no fault.
    #[tokio::test]
    async fn the_written_file_holds_the_kept_list() {
        let (door, _says) = fake_obeya().await;
        let d = testing::TestDir::new("workshop-view-lists-write");
        let kept = Kept::default();
        kept.set_dir(d.to_path_buf());
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        kept.write(NOW).await;
        let body = std::fs::read(d.join(wire::view_list::FILE)).expect("the poll wrote its file");
        let entries = wire::view_list::from_bytes(&body);
        let good = view_list::read(SAMPLE.as_bytes()).expect("the sample reads");
        assert_eq!(
            entries,
            vec![wire::view_list::Entry {
                part: PART.to_owned(),
                views: good.list.views,
                at: Some(NOW),
                fault: None,
            }]
        );
    }

    /// The status view's rule, from the spec and the PM: a part whose
    /// list was refused keeps no views to show. The written file says so
    /// from the round that refused it: no views with the fault, never
    /// stale views next to a fault.
    #[tokio::test]
    async fn a_refused_list_is_written_as_no_views_with_its_fault() {
        let (door, says) = fake_obeya().await;
        let d = testing::TestDir::new("workshop-view-lists-refused");
        let kept = Kept::default();
        kept.set_dir(d.to_path_buf());
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        *says.lock().unwrap() = Says {
            status: 200,
            body: Some("not json".to_owned()),
            delay: std::time::Duration::ZERO,
        };
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        kept.write(NOW).await;
        let body = std::fs::read(d.join(wire::view_list::FILE)).expect("the poll wrote its file");
        let entries = wire::view_list::from_bytes(&body);
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_eq!(entries[0].part, PART);
        assert!(
            entries[0].views.is_empty(),
            "the refused list stayed in the file: {:?}",
            entries[0]
        );
        assert_eq!(entries[0].fault.as_deref(), Some("malformed"));
    }

    /// Kept text that hides is `unreadable` for the whole part, the
    /// status view's rule beside a refused list's: the written file of
    /// the refusing round says no views with that fault, never stale
    /// views whose words hide.
    #[tokio::test]
    async fn a_list_whose_text_hides_is_written_as_no_views_unreadable() {
        let (door, says) = fake_obeya().await;
        let d = testing::TestDir::new("workshop-view-lists-hides");
        let kept = Kept::default();
        kept.set_dir(d.to_path_buf());
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        let mut hiding =
            serde_json::from_str::<serde_json::Value>(SAMPLE).expect("the sample reads");
        hiding["views"][0]["title"] = "Roo\u{202e}m".into();
        *says.lock().unwrap() = Says {
            status: 200,
            body: Some(serde_json::to_string(&hiding).expect("the list is JSON")),
            delay: std::time::Duration::ZERO,
        };
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        kept.write(NOW).await;
        let body = std::fs::read(d.join(wire::view_list::FILE)).expect("the poll wrote its file");
        let entries = wire::view_list::from_bytes(&body);
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert!(
            entries[0].views.is_empty(),
            "views whose text hides stayed in the file: {:?}",
            entries[0]
        );
        assert_eq!(entries[0].fault.as_deref(), Some("unreadable"));
    }

    /// A transport failure is said as one: the entry keeps its last good
    /// views and names the fault kind, and the file says both, so the
    /// status view is what the keeper is.
    #[tokio::test]
    async fn a_transport_failure_writes_views_and_their_fault() {
        let (door, says) = fake_obeya().await;
        let d = testing::TestDir::new("workshop-view-lists-transport");
        let kept = Kept::default();
        kept.set_dir(d.to_path_buf());
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        *says.lock().unwrap() = Says {
            status: 500,
            body: None,
            delay: std::time::Duration::ZERO,
        };
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        kept.write(NOW).await;
        let body = std::fs::read(d.join(wire::view_list::FILE)).expect("the poll wrote its file");
        let entries = wire::view_list::from_bytes(&body);
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert_eq!(entries[0].views.len(), 1, "the last good list went missing");
        assert_eq!(entries[0].at, Some(NOW));
        assert_eq!(entries[0].fault.as_deref(), Some("status 500"));
    }

    /// The age ends the keeping in the file too: a part whose transport
    /// kept failing past the age is gone from the next write, not kept
    /// as views of an age it no longer holds.
    #[tokio::test]
    async fn the_written_file_drops_an_aged_list() {
        let (door, says) = fake_obeya().await;
        let d = testing::TestDir::new("workshop-view-lists-aged");
        let kept = Kept::default();
        kept.set_dir(d.to_path_buf());
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        *says.lock().unwrap() = Says {
            status: 500,
            body: None,
            delay: std::time::Duration::ZERO,
        };
        let later = NOW + view_list::MAX_AGE + 1;
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, later);
        kept.write(later).await;
        let body = std::fs::read(d.join(wire::view_list::FILE)).expect("the poll wrote its file");
        // The aged part is still known and says its fault, but with no
        // views and no good read to check: the age emptied the entry.
        let entries = wire::view_list::from_bytes(&body);
        assert_eq!(entries.len(), 1, "{entries:?}");
        assert!(entries[0].views.is_empty(), "aged views reached the file");
        assert_eq!(entries[0].at, None);
    }

    /// A poll with no state directory keeps its lists and writes no
    /// file: the status view of a workshop not told its state is the
    /// empty list, not a half-written promise.
    #[tokio::test]
    async fn no_state_directory_writes_no_file() {
        let (door, _says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        kept.write(NOW).await; // no directory: nothing is written, nothing is said
    }

    /// The keeper alone ages a list out between the polls: a `get` past
    /// the age drops it and says it, without an ask in between.
    #[tokio::test]
    async fn get_alone_drops_an_aged_list() {
        let (door, _says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        assert!(
            kept.get(settings::view::annex::NAME, NOW).is_some(),
            "the good read was not kept"
        );
        assert!(
            kept.get(PART, NOW + view_list::MAX_AGE + 1).is_none(),
            "a getter waited for a poll that would never come"
        );
    }

    /// A clock that goes backwards ends the keeping too: an entry from
    /// ahead is as little trusted as one from far behind, as
    /// [`crate::fragment`] ages its kept.
    #[tokio::test]
    async fn a_clock_going_backwards_drops_the_list() {
        let (door, _says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(
            PART,
            ask_view_list(&asker(), Some(door), HOST).await,
            NOW + 10,
        );
        assert!(
            kept.get(PART, NOW + 10).is_some(),
            "the good read was not kept"
        );
        assert!(
            kept.get(settings::view::annex::NAME, NOW).is_none(),
            "a list from ahead of the clock kept its views"
        );
    }

    /// A body that breaks mid-read is the ask failing, not the list
    /// refusing: the last good list stays until the age, as the spec's
    /// transport rule says, where a list refused whole would clear it.
    #[tokio::test]
    async fn a_body_that_breaks_mid_read_keeps_the_list() {
        let (door, _says) = fake_obeya().await;
        let kept = Kept::default();
        kept.apply(PART, ask_view_list(&asker(), Some(door), HOST).await, NOW);
        let good = kept
            .get(settings::view::annex::NAME, NOW)
            .expect("the sample list is kept");
        let broken = fake_obeya_broken_body().await;
        kept.apply(PART, ask_view_list(&asker(), Some(broken), HOST).await, NOW);
        assert_eq!(
            kept.get(settings::view::annex::NAME, NOW)
                .expect("the last good list"),
            good,
            "a body that broke mid-read cleared the kept list"
        );
    }

    /// The sample list as annex `part` writes it.
    fn list_of(part: &str) -> String {
        let mut v: serde_json::Value = serde_json::from_str(SAMPLE).expect("sample");
        v["part"] = part.into();
        v.to_string()
    }

    /// A fake bridge door, as Caddy serves the annexes' sites on it: it
    /// answers `/view-list` with the body `lists` holds for the ask's
    /// `Host`, and 404 for a `Host` it does not serve, so an ask only
    /// reaches a list under the name its own annex is served by.
    async fn fake_door(lists: BTreeMap<String, String>) -> SocketAddr {
        let lists = Arc::new(lists);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let door = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let lists = Arc::clone(&lists);
                tokio::spawn(async move {
                    let service =
                        hyper::service::service_fn(move |req: Request<hyper::body::Incoming>| {
                            let lists = Arc::clone(&lists);
                            async move {
                                let host = req
                                    .headers()
                                    .get(header::HOST)
                                    .and_then(|h| h.to_str().ok())
                                    .unwrap_or_default();
                                let body = (req.uri().path() == "/view-list")
                                    .then(|| lists.get(host).cloned())
                                    .flatten();
                                let (status, body) = match body {
                                    Some(body) => (200, body),
                                    None => (404, String::new()),
                                };
                                Ok::<_, std::convert::Infallible>(
                                    hyper::Response::builder()
                                        .status(status)
                                        .body(Full::new(Bytes::from(body)))
                                        .unwrap(),
                                )
                            }
                        });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        door
    }

    fn annex(name: &str, origin: Option<&str>) -> Annex {
        Annex {
            name: name.to_owned(),
            origin: origin.map(str::to_owned),
        }
    }

    /// #2262: two registered annexes, each served under its own url's
    /// name at the bridge's door, and both lists reach the poll's file,
    /// each under its annex's name. One round asks both.
    #[tokio::test]
    async fn two_registered_annexes_both_reach_the_file() {
        let door = fake_door(BTreeMap::from([
            ("plant-a.example.org".to_owned(), list_of("plant-a")),
            ("plant-b.example.org:8443".to_owned(), list_of("plant-b")),
        ]))
        .await;
        let d = testing::TestDir::new("workshop-view-lists-two-annexes");
        let kept = Kept::default();
        kept.set_dir(d.to_path_buf());
        kept.set_annexes(vec![
            annex("plant-a", Some("https://plant-a.example.org")),
            annex("plant-b", Some("https://plant-b.example.org:8443")),
        ]);
        kept.round(&asker(), Some(door), || NOW).await;
        let body = std::fs::read(d.join(wire::view_list::FILE)).expect("the poll wrote its file");
        let entries = wire::view_list::from_bytes(&body);
        let good = view_list::read(SAMPLE.as_bytes()).expect("the sample reads");
        let entry = |part: &str| wire::view_list::Entry {
            part: part.to_owned(),
            views: good.list.views.clone(),
            at: Some(NOW),
            fault: None,
        };
        assert_eq!(entries, vec![entry("plant-a"), entry("plant-b")]);
    }

    /// #2098: the shell's bar reads every registered annex's kept list,
    /// each under its annex's name, not one named part's; past the age
    /// both are gone, as one part's list goes.
    #[tokio::test]
    async fn fresh_answers_every_annexs_kept_list() {
        let door = fake_door(BTreeMap::from([
            ("plant-a.example.org".to_owned(), list_of("plant-a")),
            ("plant-b.example.org".to_owned(), list_of("plant-b")),
        ]))
        .await;
        let kept = Kept::default();
        kept.set_annexes(vec![
            annex("plant-a", Some("https://plant-a.example.org")),
            annex("plant-b", Some("https://plant-b.example.org")),
        ]);
        kept.round(&asker(), Some(door), || NOW).await;
        let parts: Vec<String> = kept.fresh(NOW).into_iter().map(|(p, _)| p).collect();
        assert_eq!(parts, ["plant-a", "plant-b"]);
        assert!(
            kept.fresh(NOW + view_list::MAX_AGE + 1).is_empty(),
            "an aged list stayed in the bar"
        );
    }

    /// #2262: an annex with no registered url, and one whose url is not
    /// an origin, are each the `unreadable` entry with no views, and are
    /// never asked; the registered annex beside them still shows its list.
    #[tokio::test]
    async fn an_annex_without_a_readable_url_is_unreadable_alone() {
        let door = fake_door(BTreeMap::from([(
            "plant-a.example.org".to_owned(),
            list_of("plant-a"),
        )]))
        .await;
        let d = testing::TestDir::new("workshop-view-lists-unreadable-url");
        let kept = Kept::default();
        kept.set_dir(d.to_path_buf());
        kept.set_annexes(vec![
            annex("plant-a", Some("https://plant-a.example.org")),
            annex("plant-b", None),
            annex("plant-c", Some("plant-c.example.org")),
            annex("plant-d", Some("https://plant-d.example.org/path")),
        ]);
        // A list kept under a name before is not kept past a round that
        // cannot read its url: the refusal clears it, as a refused list
        // does, never stale views next to the fault.
        let good = view_list::read(SAMPLE.as_bytes()).expect("the sample reads");
        kept.apply("plant-b", Ask::Read(good), NOW);
        kept.round(&asker(), Some(door), || NOW).await;
        let body = std::fs::read(d.join(wire::view_list::FILE)).expect("the poll wrote its file");
        let entries = wire::view_list::from_bytes(&body);
        assert_eq!(entries.len(), 4, "{entries:?}");
        assert_eq!(entries[0].part, "plant-a");
        assert_eq!(
            entries[0].views.len(),
            1,
            "the readable annex lost its list"
        );
        assert_eq!(entries[0].fault, None);
        for e in &entries[1..] {
            assert!(e.views.is_empty(), "{e:?}");
            assert_eq!(e.at, None, "{e:?}");
            assert_eq!(e.fault.as_deref(), Some("unreadable"), "{e:?}");
        }
    }

    /// #2262: with Obeya the one registered annex, the file the poll
    /// writes is byte for byte the one it wrote while it asked under
    /// the 2.0 section's url (the snapshot below is that file).
    #[tokio::test]
    async fn one_registered_annex_writes_todays_file() {
        let door = fake_door(BTreeMap::from([(HOST.to_owned(), SAMPLE.to_owned())])).await;
        let d = testing::TestDir::new("workshop-view-lists-snapshot");
        let kept = Kept::default();
        kept.set_dir(d.to_path_buf());
        kept.set_annexes(vec![annex(PART, Some(&format!("https://{HOST}")))]);
        kept.round(&asker(), Some(door), || NOW).await;
        let body = std::fs::read(d.join(wire::view_list::FILE)).expect("the poll wrote its file");
        assert_eq!(String::from_utf8(body).expect("the file is text"), SNAPSHOT);
    }

    /// The file one round over the sample writes at [`NOW`], as the poll
    /// wrote it before the registry was read.
    const SNAPSHOT: &str = "[{\"part\":\"obeya\",\"views\":[{\"id\":\"room\",\"title\":\"Room\",\"place\":{\"kind\":\"factory-tab\",\"order\":10},\"source\":{\"kind\":\"surface\",\"path\":\"/obeya/{factory}/room\"},\"for\":\"repository-readers\"}],\"at\":1700000000,\"fault\":null}]";

    /// No annexes given, none asked: a round writes the empty list.
    #[tokio::test]
    async fn no_annexes_ask_nothing() {
        let d = testing::TestDir::new("workshop-view-lists-none");
        let kept = Kept::default();
        kept.set_dir(d.to_path_buf());
        kept.round(&asker(), None, || NOW).await;
        let body = std::fs::read(d.join(wire::view_list::FILE)).expect("the poll wrote its file");
        assert!(wire::view_list::from_bytes(&body).is_empty());
    }

    /// The registry's rule: each known annex with an entry is asked at its
    /// url, in the registry's order; a known annex nothing registers is
    /// not asked, Obeya's name among them (#2263: no 2.0 section stands in
    /// for its entry).
    #[test]
    fn the_registry_names_the_annexes_asked() {
        let name = settings::view::annex::NAME;
        let url = |n: &str| (n == "plant-a").then(|| "https://plant-a.example.org".to_owned());
        assert_eq!(
            annexes_of(&["plant-a", name], url),
            vec![annex("plant-a", Some("https://plant-a.example.org"))]
        );
        let registered = |_: &str| Some("https://annex.example.org".to_owned());
        assert_eq!(
            annexes_of(&["plant-a", name], registered),
            vec![
                annex("plant-a", Some("https://annex.example.org")),
                annex(name, Some("https://annex.example.org"))
            ]
        );
    }

    /// The `Host` is the origin's authority, port and all, and a value
    /// that is not an origin gives none.
    #[test]
    fn the_host_is_the_origins_authority() {
        assert_eq!(
            authority("https://plant-a.example.org"),
            Some("plant-a.example.org")
        );
        assert_eq!(
            authority("http://plant-a.example.org:8080"),
            Some("plant-a.example.org:8080")
        );
        for bad in [
            "",
            "plant-a.example.org",
            "https://plant-a.example.org/",
            "https://plant-a.example.org/x",
            "ftp://plant-a.example.org",
            "https://user@plant-a.example.org",
        ] {
            assert_eq!(authority(bad), None, "{bad:?}");
        }
    }

    /// A fake Obeya that promises a body and dies before it ends: the
    /// answer breaks mid-read, which is the ask failing.
    async fn fake_obeya_broken_body() -> SocketAddr {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let door = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut asked = [0u8; 1024];
                    let _ = stream.read(&mut asked).await;
                    let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 100000\r\n\r\n";
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(b"{\"list\": 1").await;
                    // The connection ends here: the promised body does not.
                });
            }
        });
        door
    }

    /// Each way an ask ends, as the poll words its fault, reads in the
    /// status command as whether the part answered (#2272): a list read,
    /// a 404, any other status, a body refused by the reader or the cap
    /// say it answered; a timeout, a refused connection, a body that
    /// broke and a gateway status (502, 503, 504: the door answered for
    /// a part that did not) say it did not; an ask never made, and kept
    /// text that hides, cannot say. A new way an ask ends fails the match below until it
    /// is placed.
    #[test]
    fn each_way_an_ask_ends_reads_as_whether_the_part_answered() {
        fn expected(raw: &ask::Raw) -> Option<bool> {
            match raw {
                ask::Raw::Status(502..=504) => Some(false),
                ask::Raw::Ok(_) | ask::Raw::NotFound | ask::Raw::Status(_) | ask::Raw::TooLarge => {
                    Some(true)
                }
                ask::Raw::Timeout | ask::Raw::Refused | ask::Raw::BrokenBody => Some(false),
                ask::Raw::NoDoor | ask::Raw::CannotAsk => None,
            }
        }
        let hides = SAMPLE.replacen("\"Room\"", "\"Ro\u{200b}om\"", 1);
        let cases = [
            (ask::Raw::Ok(SAMPLE.into()), Some(true)),
            (ask::Raw::Ok("not json".into()), Some(true)),
            (
                ask::Raw::Ok(SAMPLE.replacen("\"list\": 1", "\"list\": 9", 1).into()),
                Some(true),
            ),
            (ask::Raw::NotFound, Some(true)),
            (ask::Raw::Status(500), Some(true)),
            (ask::Raw::Status(501), Some(true)),
            (ask::Raw::Status(502), Some(false)),
            (ask::Raw::Status(503), Some(false)),
            (ask::Raw::Status(504), Some(false)),
            (ask::Raw::Status(505), Some(true)),
            (ask::Raw::TooLarge, Some(true)),
            (ask::Raw::Timeout, Some(false)),
            (ask::Raw::Refused, Some(false)),
            (ask::Raw::BrokenBody, Some(false)),
            (ask::Raw::NoDoor, None),
            (ask::Raw::CannotAsk, None),
        ];
        for (raw, want) in cases {
            let said = format!("{raw:?}");
            if !matches!(raw, ask::Raw::Ok(_)) {
                assert_eq!(expected(&raw), want, "{said}");
            }
            let kept = Kept::default();
            kept.apply(PART, ask_of(raw), NOW);
            let entries = kept.entries(NOW);
            assert_eq!(entries.len(), 1, "{said}: {entries:?}");
            assert_eq!(
                wire::view_list::reached(&entries[0]),
                want,
                "{said}: {entries:?}"
            );
        }
        let kept = Kept::default();
        kept.apply(PART, ask_of(ask::Raw::Ok(hides.clone().into())), NOW);
        let entries = kept.entries(NOW);
        assert_eq!(entries[0].fault.as_deref(), Some("unreadable"), "{hides}");
        assert_eq!(wire::view_list::reached(&entries[0]), None);
    }
}

/// The views of an annex's embedded plugins, read from the copy industry
/// vouched for and never from the plant's list (#2528).
#[cfg(test)]
mod vouched_tests {
    use super::*;
    use std::path::{Path, PathBuf};

    /// The factories of these tests, each with a repository that jules reads.
    /// Returns their sign-in.
    fn read_by_jules(app: &App) -> auth::Person {
        let jules = auth::Person::new("jules".into(), "gho_secret".into());
        let factories = ["acme-web", "acme-api", "acme-ops"].map(str::to_owned);
        for f in &factories {
            app.obeya_kept.let_in(f, jules.key());
        }
        app.set_known(Known {
            repos: factories
                .iter()
                .map(|f| (f.clone(), format!("acme/{f}")))
                .collect(),
            factories: factories.into(),
            endpoints: Vec::new(),
        });
        jules
    }

    /// Somebody signed in who reads every factory of these tests.
    fn jules() -> Reader {
        reads(&["acme-web", "acme-api", "acme-ops"])
    }

    /// Somebody signed in who reads `factories`.
    fn reads(factories: &[&str]) -> Reader {
        Reader {
            login: Some("jules".to_owned()),
            account: None,
            may: super::super::readable::Readable::of(factories, false),
        }
    }

    const ANNEX: &str = settings::view::annex::NAME;
    /// The tag the copies of these tests are vouched at and pinned at.
    const PINNED: &str = "v1.1.0-beta.2";
    /// The view site's origin beside the landing site of these tests.
    const ORIGIN: &str = "http://obeya-view.tehas";
    /// A manifest with one view in the menu's place 450.
    const ONE_VIEW: &str = r#"{"name": "room", "label": "Room", "views": [{"id": "room", "entry": "dist/view/index.html", "open": "page", "order": 450}]}"#;
    /// [`ONE_VIEW`] with its view opened in the dock, not as a page: the
    /// bar frames it inline.
    const DOCK_VIEW: &str = r#"{"name": "room", "label": "Room", "views": [{"id": "room", "entry": "dist/view/index.html", "open": "dock", "order": 450}]}"#;

    use settings::view::annex::sha256sum_of as hex;

    /// The folder of the view copies under `dir`, holding the annex's copy
    /// as the apply writes it: the plugin `room` with `manifest`, a view
    /// script and an index naming both, and the set beside the copy
    /// naming the plugin's package digest and `tag`.
    fn views_with(dir: &Path, manifest: &str, tag: &str) -> PathBuf {
        views_of(dir, &[("room", manifest)], tag)
    }

    /// [`views_with`] for each of `plugins`, by name and manifest, each
    /// folder with the view files `dist/view/room.js` and
    /// `dist/view/index.html` in its index.
    fn views_of(dir: &Path, plugins: &[(&str, &str)], tag: &str) -> PathBuf {
        views_serving(
            dir,
            plugins,
            tag,
            &["dist/view/index.html", "dist/view/room.js"],
        )
    }

    /// [`views_of`] with the view files `files` in each folder and its
    /// index, for a manifest whose entries are other files.
    fn views_serving(dir: &Path, plugins: &[(&str, &str)], tag: &str, files: &[&str]) -> PathBuf {
        let views = dir.join("views");
        let mut set = Vec::new();
        for (name, manifest) in plugins {
            let folder = views.join(ANNEX).join("plugin").join(name);
            std::fs::create_dir_all(folder.join("dist/view")).unwrap();
            std::fs::write(folder.join("tehas-plugin.json"), manifest).unwrap();
            for f in files {
                std::fs::create_dir_all(folder.join(f).parent().unwrap()).unwrap();
                let body: &[u8] = if f.ends_with(".js") {
                    b"export {};\n"
                } else {
                    b"<!doctype html>\n"
                };
                std::fs::write(folder.join(f), body).unwrap();
            }
            let mut index = String::new();
            let mut paths: Vec<&str> = files.to_vec();
            paths.push("tehas-plugin.json");
            paths.sort_unstable();
            for p in paths {
                index.push_str(&format!(
                    "{}  {p}\n",
                    hex(&std::fs::read(folder.join(p)).unwrap())
                ));
            }
            std::fs::write(folder.join("tehas-package.sha256"), &index).unwrap();
            set.push(json!({"name": name, "package_sha256": hex(index.as_bytes())}));
        }
        let set = json!({
            "annex": ANNEX,
            "tag": tag,
            "annex_release": "1.1",
            "plugins": set,
        });
        std::fs::write(views.join(format!("{ANNEX}.set.json")), set.to_string()).unwrap();
        views
    }

    fn room(order: u64) -> PluginView {
        PluginView {
            annex: ANNEX.to_owned(),
            plugin: "room".to_owned(),
            id: "room".to_owned(),
            entry: "dist/view/index.html".to_owned(),
            label: "Room".to_owned(),
            order,
            origin: ORIGIN.to_owned(),
            version: String::new(),
            page: true,
        }
    }

    /// The version the view site serves `plugin` of the copy in `views`
    /// under, from the set beside it.
    fn plugin_version(views: &Path, plugin: &str) -> String {
        super::super::annex_view::version(views, PINNED, ANNEX, plugin).unwrap()
    }

    /// `v` with the version its plugin has in the copy in `views`.
    fn served_in(views: &Path, v: PluginView) -> PluginView {
        PluginView {
            version: plugin_version(views, &v.plugin),
            ..v
        }
    }

    /// A view the vouched manifest names is read, with its label, its
    /// place and its frame's address on the view site.
    #[test]
    fn a_view_the_vouched_manifest_names_is_read() {
        let d = testing::TestDir::new("workshop-vouched-in");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        let got = vouched(&views, PINNED, ANNEX, ORIGIN);
        assert_eq!(got.views, [served_in(&views, room(450))]);
        assert!(got.refused.is_empty(), "{:?}", got.refused);
        // The frame loads the view's entry where the view site serves and
        // checks it: under the plugin's version, its folder, then the
        // entry (#2582).
        let v = plugin_version(&views, "room");
        assert_eq!(v.len(), 16);
        assert_eq!(
            got.views[0].src(),
            format!("http://obeya-view.tehas/_v/{v}/plugin/room/dist/view/index.html")
        );
    }

    /// Nothing the set does not vouch for gives a view: a tampered
    /// manifest, a copy of another tag than the pin, a plugin the set does
    /// not name, a name the element would refuse, and a manifest that is
    /// a link.
    #[test]
    fn nothing_the_set_does_not_vouch_for_gives_a_view() {
        let d = testing::TestDir::new("workshop-vouched-out");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        assert!(
            vouched(&views, "v1.2.0", ANNEX, ORIGIN).views.is_empty(),
            "pin moved"
        );
        let manifest = views.join(ANNEX).join("plugin/room/tehas-plugin.json");
        std::fs::write(&manifest, ONE_VIEW.replace("450", "45")).unwrap();
        assert!(
            vouched(&views, PINNED, ANNEX, ORIGIN).views.is_empty(),
            "tampered"
        );

        let d = testing::TestDir::new("workshop-vouched-unnamed");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        let plugin = views.join(ANNEX).join("plugin");
        std::fs::rename(plugin.join("room"), plugin.join("shop")).unwrap();
        assert!(
            vouched(&views, PINNED, ANNEX, ORIGIN).views.is_empty(),
            "not in the set"
        );
        std::fs::rename(plugin.join("shop"), plugin.join("Room")).unwrap();
        assert!(
            vouched(&views, PINNED, ANNEX, ORIGIN).views.is_empty(),
            "a bad name"
        );

        let d = testing::TestDir::new("workshop-vouched-link");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        let manifest = views.join(ANNEX).join("plugin/room/tehas-plugin.json");
        let aside = d.path().join("aside.json");
        std::fs::rename(&manifest, &aside).unwrap();
        std::os::unix::fs::symlink(&aside, &manifest).unwrap();
        assert!(
            vouched(&views, PINNED, ANNEX, ORIGIN).views.is_empty(),
            "a link"
        );
    }

    /// A view with no place goes after every numbered one, and each of a
    /// plugin's views is read.
    #[test]
    fn each_view_of_the_manifest_is_read_by_the_elements_rules() {
        let d = testing::TestDir::new("workshop-vouched-many");
        let manifest = r#"{"label": "Room", "views": [
            {"id": "room", "entry": "dist/view/index.html", "open": "page", "order": 450},
            {"id": "wall", "entry": "dist/view/index.html", "open": "dock"}]}"#;
        let views = views_with(d.path(), manifest, PINNED);
        let got = vouched(&views, PINNED, ANNEX, ORIGIN).views;
        let wall = PluginView {
            id: "wall".to_owned(),
            order: u64::MAX,
            page: false,
            ..room(0)
        };
        assert_eq!(got, [served_in(&views, room(450)), served_in(&views, wall)]);
    }

    /// Two plugins that name a view by one id get two frames, each at its
    /// own plugin's folder (#2528).
    #[test]
    fn two_plugins_with_one_view_id_get_two_frames() {
        let d = testing::TestDir::new("workshop-vouched-twins");
        let manifest = |label: &str| {
            format!(
                r#"{{"label": "{label}", "views": [{{"id": "main", "entry": "dist/view/index.html", "open": "page", "order": 450}}]}}"#
            )
        };
        let (room, wall) = (manifest("Room"), manifest("Wall"));
        let views = views_of(d.path(), &[("room", &room), ("wall", &wall)], PINNED);
        let got = vouched(&views, PINNED, ANNEX, ORIGIN);
        let srcs: Vec<String> = got.views.iter().map(PluginView::src).collect();
        let (r, w) = (
            plugin_version(&views, "room"),
            plugin_version(&views, "wall"),
        );
        assert_eq!(
            srcs,
            [
                format!("http://obeya-view.tehas/_v/{r}/plugin/room/dist/view/index.html"),
                format!("http://obeya-view.tehas/_v/{w}/plugin/wall/dist/view/index.html"),
            ]
        );
    }

    /// An entry that is not a plain path under `dist/view/`, or that the
    /// view site does not serve, is never framed; nor is a view whose id
    /// or a plugin whose name the element would refuse. Each is said: an
    /// entry the schema refuses refuses its manifest whole, and one the
    /// schema takes that the bar does not frame leaves out its view.
    #[test]
    fn a_bad_entry_or_name_is_never_framed_and_is_said() {
        for entry in [
            "../dist/view/index.html",
            "/dist/view/index.html",
            "dist\\view\\index.html",
            "dist/view/%2e%2e/index.html",
            "dist/view%2findex.html",
            "dist/view/../view/index.html",
            "dist/view/./index.html",
            "dist/view/",
            "dist/other/index.html",
            "https://elsewhere.example/x.html",
            "dist/view/missing.html",
        ] {
            assert!(
                !entry_path(entry) || entry == "dist/view/missing.html",
                "{entry}"
            );
            let d = testing::TestDir::new("workshop-vouched-entry");
            let manifest = json!({"label": "Room", "views": [
                {"id": "room", "entry": entry, "open": "page", "order": 450}]})
            .to_string();
            let views = views_with(d.path(), &manifest, PINNED);
            let got = vouched(&views, PINNED, ANNEX, ORIGIN);
            assert!(got.views.is_empty(), "{entry}: {:?}", got.views);
            assert_eq!(got.refused.len(), 1, "{entry}: {:?}", got.refused);
            let said = if schema_entry(entry) {
                "room: the view room"
            } else {
                "room: the manifest is refused"
            };
            assert!(got.refused[0].contains(said), "{:?}", got.refused);
        }
        assert!(schema_entry("dist/view/./index.html") && schema_entry("dist/view/missing.html"));
        assert!(entry_path("dist/view/index.html"));
        assert!(entry_path("dist/view/a/b-c_d.1.js"));
        let d = testing::TestDir::new("workshop-vouched-names");
        let manifest = r#"{"label": "Room", "views": [{"id": "Bad Id", "entry": "dist/view/index.html", "open": "page"}]}"#;
        let views = views_of(d.path(), &[("room", manifest), ("Room", ONE_VIEW)], PINNED);
        let got = vouched(&views, PINNED, ANNEX, ORIGIN);
        assert!(got.views.is_empty(), "{:?}", got.views);
        assert_eq!(got.refused.len(), 2, "{:?}", got.refused);
        // Said once through the keeper, and again only when it changes.
        let k = Kept::default();
        assert_eq!(k.say_refused(ANNEX, &got.refused).len(), 2);
        assert!(k.say_refused(ANNEX, &got.refused).is_empty());
        assert!(k.say_refused(ANNEX, &[]).is_empty());
        assert_eq!(k.say_refused(ANNEX, &got.refused).len(), 2);
    }

    /// A manifest the vendored plugin manifest schema refuses gives no
    /// view and is said (plugin-manifest.schema.json: `label` required,
    /// 1 to 24 characters; `views` 1 to 4; each id once): the vendored
    /// invalid fixtures, read as a plugin's manifest (#2528).
    #[test]
    fn a_manifest_the_plugin_schema_refuses_gives_no_view_and_is_said() {
        let fixtures = [
            (
                "view-twice",
                include_str!(
                    "../../../../vendor/tehas/api/fixtures/manifest/invalid/view-twice.json"
                ),
            ),
            (
                "views-over",
                include_str!(
                    "../../../../vendor/tehas/api/fixtures/manifest/invalid/views-over.json"
                ),
            ),
            (
                "views-empty",
                include_str!(
                    "../../../../vendor/tehas/api/fixtures/manifest/invalid/views-empty.json"
                ),
            ),
            (
                "label-over",
                include_str!(
                    "../../../../vendor/tehas/api/fixtures/manifest/invalid/label-over.json"
                ),
            ),
            (
                "missing-label",
                include_str!(
                    "../../../../vendor/tehas/api/fixtures/manifest/invalid/missing-label.json"
                ),
            ),
        ];
        for (name, manifest) in fixtures {
            let d = testing::TestDir::new("workshop-vouched-schema");
            let views = views_with(d.path(), manifest, PINNED);
            let got = vouched(&views, PINNED, ANNEX, ORIGIN);
            assert!(got.views.is_empty(), "{name}: {:?}", got.views);
            assert_eq!(got.refused.len(), 1, "{name}: {:?}", got.refused);
            assert!(
                got.refused[0].contains("room: the manifest is refused"),
                "{name}: {:?}",
                got.refused
            );
        }
        // Five views of good shape are refused whole, never cut to four.
        let five: Vec<serde_json::Value> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|id| json!({"id": id, "entry": "dist/view/index.html", "open": "page"}))
            .collect();
        let d = testing::TestDir::new("workshop-vouched-five");
        let views = views_with(
            d.path(),
            &json!({"label": "Room", "views": five}).to_string(),
            PINNED,
        );
        assert!(vouched(&views, PINNED, ANNEX, ORIGIN).views.is_empty());
        // A label of exactly 24 characters is taken.
        let d = testing::TestDir::new("workshop-vouched-label");
        let label = "L".repeat(24);
        let manifest = ONE_VIEW.replace("\"Room\"", &format!("\"{label}\""));
        let views = views_with(d.path(), &manifest, PINNED);
        let got = vouched(&views, PINNED, ANNEX, ORIGIN);
        assert_eq!(got.views.len(), 1, "{:?}", got.refused);
        assert_eq!(got.views[0].label, label);
    }

    /// A manifest the bar cannot read gives no view of its plugin and is
    /// said in one line, as one the schema refuses is: one that is not
    /// JSON, and one whose JSON is not of the manifest's shape (#2528).
    #[test]
    fn a_manifest_the_bar_cannot_read_gives_no_view_and_is_said() {
        let cases = [
            (
                "a view without entry",
                r#"{"label": "Room", "views": [{"id": "room", "open": "page"}]}"#,
            ),
            (
                "an entry that is an array",
                r#"{"label": "Room", "views": [{"id": "room", "entry": ["dist/view/index.html"], "open": "page"}]}"#,
            ),
            (
                "a label that is a number",
                r#"{"label": 7, "views": [{"id": "room", "entry": "dist/view/index.html", "open": "page"}]}"#,
            ),
            (
                "views that is not an array",
                r#"{"label": "Room", "views": {"id": "room", "entry": "dist/view/index.html"}}"#,
            ),
            (
                "a negative order",
                r#"{"label": "Room", "views": [{"id": "room", "entry": "dist/view/index.html", "open": "page", "order": -1}]}"#,
            ),
            (
                "an order that is a fraction",
                r#"{"label": "Room", "views": [{"id": "room", "entry": "dist/view/index.html", "open": "page", "order": 4.5}]}"#,
            ),
            ("views that are null", r#"{"label": "Room", "views": null}"#),
            (
                "an order that is null",
                r#"{"label": "Room", "views": [{"id": "room", "entry": "dist/view/index.html", "open": "page", "order": null}]}"#,
            ),
            (
                "a label that is null",
                r#"{"label": null, "views": [{"id": "room", "entry": "dist/view/index.html", "open": "page"}]}"#,
            ),
            ("not JSON", "label: Room\n"),
            (
                "a label given twice, the last good",
                r#"{"label": null, "label": "Room", "views": [{"id": "room", "entry": "dist/view/index.html", "open": "page"}]}"#,
            ),
            (
                "an order given twice, the last good",
                r#"{"label": "Room", "views": [{"id": "room", "entry": "dist/view/index.html", "open": "page", "order": null, "order": 2}]}"#,
            ),
        ];
        for (name, manifest) in cases {
            let d = testing::TestDir::new("workshop-vouched-unread");
            let views = views_with(d.path(), manifest, PINNED);
            let got = vouched(&views, PINNED, ANNEX, ORIGIN);
            assert!(got.views.is_empty(), "{name}: {:?}", got.views);
            assert_eq!(got.refused.len(), 1, "{name}: {:?}", got.refused);
            assert!(
                got.refused[0].contains("room: the manifest is refused"),
                "{name}: {:?}",
                got.refused
            );
            // Said once through the keeper.
            let k = Kept::default();
            assert_eq!(k.say_refused(ANNEX, &got.refused).len(), 1, "{name}");
            assert!(k.say_refused(ANNEX, &got.refused).is_empty(), "{name}");
        }
    }

    /// An order written as a whole float is that integer, as JSON Schema
    /// reads `450.0` against `"type": "integer"` (#2528).
    #[test]
    fn an_order_written_as_a_whole_float_is_its_integer() {
        let d = testing::TestDir::new("workshop-vouched-float");
        let manifest = r#"{"label": "Room", "views": [{"id": "room", "entry": "dist/view/index.html", "open": "page", "order": 450.0}]}"#;
        let views = views_with(d.path(), manifest, PINNED);
        let got = vouched(&views, PINNED, ANNEX, ORIGIN);
        assert!(got.refused.is_empty(), "{:?}", got.refused);
        assert_eq!(got.views.len(), 1);
        assert_eq!(got.views[0].order, 450);
    }

    /// The one law of the fields the bar reads (#2528): it refuses what
    /// the vendored `api/plugin-manifest.schema.json` refuses in the
    /// manifest object, `label`, `views` and each view's `id`, `entry` and
    /// `order`, with no frame and one line, and frames what the schema
    /// allows there. Each case names the schema path it comes from. The
    /// fields the bar does not read are the plugin reader's.
    #[test]
    fn the_bar_holds_the_fields_it_reads_to_the_plugin_schema() {
        use serde_json::Value;
        let view = || json!({"id": "room", "entry": "dist/view/index.html", "open": "page"});
        let set = |key: &str, v: Option<Value>| {
            let mut o = view();
            match v {
                Some(v) => o[key] = v,
                None => drop(o.as_object_mut().unwrap().remove(key)),
            }
            json!({"label": "Room", "views": [o]}).to_string()
        };
        let label = |v: Option<Value>| {
            let mut m = json!({"label": "Room", "views": [view()]});
            match v {
                Some(v) => m["label"] = v,
                None => drop(m.as_object_mut().unwrap().remove("label")),
            }
            m.to_string()
        };
        let views = |v: Value| json!({"label": "Room", "views": v}).to_string();
        // One value of each JSON type, for the type a field is not.
        let kinds = [
            ("null", Value::Null),
            ("a boolean", json!(true)),
            ("an integer", json!(7)),
            ("a fraction", json!(7.5)),
            ("a string", json!("room")),
            ("an array", json!([])),
            ("an object", json!({})),
        ];
        let wrong = |is: &[&str]| -> Vec<(&str, Value)> {
            kinds
                .iter()
                .filter(|(k, _)| !is.contains(k))
                .map(|(k, v)| (*k, v.clone()))
                .collect()
        };
        let mut refused: Vec<(String, &str, String)> = Vec::new();
        let mut no = |name: String, source: &'static str, manifest: String| {
            refused.push((name, source, manifest));
        };
        for (k, v) in wrong(&["an object"]) {
            no(format!("a manifest that is {k}"), "#/type", v.to_string());
        }
        // Round 4's positional arrays.
        for m in [
            r#"["Room", [{"id": "room", "entry": "dist/view/index.html", "open": "page"}]]"#,
            r#"{"label": "Room", "views": [["room", "dist/view/index.html", 7]]}"#,
            r#"["Room", [["room", "dist/view/index.html"]]]"#,
        ] {
            no(
                format!("fields by position: {m}"),
                "#/type, #/properties/views/items/type",
                m.to_owned(),
            );
        }
        no("no label".into(), "#/required", label(None));
        for (k, v) in wrong(&["a string"]) {
            no(
                format!("a label that is {k}"),
                "#/properties/label/type",
                label(Some(v)),
            );
        }
        no(
            "a label of 0 characters".into(),
            "#/properties/label/minLength",
            label(Some(json!(""))),
        );
        no(
            "a label of 25 characters".into(),
            "#/properties/label/maxLength",
            label(Some(json!("L".repeat(25)))),
        );
        no(
            "a label with a control character".into(),
            "#/properties/label/description (control characters refused)",
            label(Some(json!("Ro\u{7}om"))),
        );
        for (k, v) in wrong(&["an array"]) {
            no(
                format!("views that are {k}"),
                "#/properties/views/type",
                views(v),
            );
        }
        no(
            "no view".into(),
            "#/properties/views/minItems",
            views(json!([])),
        );
        let five: Vec<Value> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|id| json!({"id": id, "entry": "dist/view/index.html", "open": "page"}))
            .collect();
        no(
            "five views".into(),
            "#/properties/views/maxItems",
            views(json!(five)),
        );
        for (k, v) in wrong(&["an object"]) {
            no(
                format!("a view that is {k}"),
                "#/properties/views/items/type",
                views(json!([v])),
            );
        }
        no(
            "a view that is an array of its fields".into(),
            "#/properties/views/items/type",
            views(json!([["room", "dist/view/index.html", "page"]])),
        );
        for field in ["id", "entry"] {
            no(
                format!("a view with no {field}"),
                "#/properties/views/items/required",
                set(field, None),
            );
        }
        for (k, v) in wrong(&["a string"]) {
            no(
                format!("an id that is {k}"),
                "#/properties/views/items/properties/id/type",
                set("id", Some(v.clone())),
            );
            no(
                format!("an entry that is {k}"),
                "#/properties/views/items/properties/entry/type",
                set("entry", Some(v)),
            );
        }
        for id in ["", "abcdefghijklmnopq", "Room", "ro_om", "room1", "room\n"] {
            no(
                format!("the id {id:?}"),
                "#/properties/views/items/properties/id/pattern",
                set("id", Some(json!(id))),
            );
        }
        for entry in [
            "dist/view/",
            "dist/view",
            "dist/other/index.html",
            "/dist/view/index.html",
            "dist/view//index.html",
            "dist/view/a b.html",
            "dist/view/%2e%2e/index.html",
            "dist\\view\\index.html",
            "dist/view/index.html\n",
        ] {
            no(
                format!("the entry {entry:?}"),
                "#/properties/views/items/properties/entry/allOf/0/pattern",
                set("entry", Some(json!(entry))),
            );
        }
        for entry in ["dist/view/../view/index.html", "dist/view/.."] {
            no(
                format!("the entry {entry:?}"),
                "#/properties/views/items/properties/entry/allOf/1/not",
                set("entry", Some(json!(entry))),
            );
        }
        for (k, v) in wrong(&["an integer"]) {
            no(
                format!("an order that is {k}"),
                "#/properties/views/items/properties/order/type",
                set("order", Some(v)),
            );
        }
        no(
            "the order -1".into(),
            "#/properties/views/items/properties/order/minimum",
            set("order", Some(json!(-1))),
        );
        no(
            "the order -1.0".into(),
            "#/properties/views/items/properties/order/minimum",
            set("order", Some(json!(-1.0))),
        );
        no(
            "the order 18446744073709551616".into(),
            "#/properties/views/items/properties/order/maximum",
            set("order", Some(json!(0))).replace("\"order\":0", "\"order\":18446744073709551616"),
        );
        no(
            "a view id twice".into(),
            "the reader's rule, invalid fixture view-twice (the schema states no uniqueness)",
            views(json!([view(), view()])),
        );

        let full = include_str!("../../../../vendor/tehas/api/fixtures/manifest/valid/full.json");
        let versioned =
            include_str!("../../../../vendor/tehas/api/fixtures/manifest/valid/versioned.json");
        let four: Vec<Value> = ["a", "b", "c", "d"]
            .iter()
            .map(|id| json!({"id": id, "entry": "dist/view/index.html", "open": "page"}))
            .collect();
        let taken: Vec<(String, &str, String)> = vec![
            (
                "the valid fixture full".into(),
                "fixtures/manifest/valid/full.json",
                full.into(),
            ),
            (
                "the valid fixture versioned".into(),
                "fixtures/manifest/valid/versioned.json",
                versioned.into(),
            ),
            (
                "the order 0".into(),
                "#/properties/views/items/properties/order/minimum",
                set("order", Some(json!(0))),
            ),
            (
                "the order 450.0".into(),
                "#/properties/views/items/properties/order/type",
                set("order", Some(json!(450.0))),
            ),
            (
                "the order 18446744073709551615".into(),
                "#/properties/views/items/properties/order/maximum",
                set("order", Some(json!(u64::MAX))),
            ),
            (
                "a label of 1 character".into(),
                "#/properties/label/minLength",
                label(Some(json!("R"))),
            ),
            (
                "a label of 24 characters".into(),
                "#/properties/label/maxLength",
                label(Some(json!("L".repeat(24)))),
            ),
            (
                "four views".into(),
                "#/properties/views/maxItems",
                views(json!(four)),
            ),
            (
                "the id of 16 characters".into(),
                "#/properties/views/items/properties/id/pattern",
                set("id", Some(json!("abcdefghijklmno-"))),
            ),
            (
                "the entry in a folder".into(),
                "#/properties/views/items/properties/entry/allOf/0/pattern",
                set("entry", Some(json!("dist/view/a/b-c_d.1.js"))),
            ),
        ];
        let files = [
            "dist/view/index.html",
            "dist/view/room.js",
            "dist/view/map.html",
            "dist/view/health.html",
            "dist/view/notes.html",
            "dist/view/a/b-c_d.1.js",
        ];
        let read = |manifest: &str| {
            let d = testing::TestDir::new("workshop-vouched-law");
            let views = views_serving(d.path(), &[("room", manifest)], PINNED, &files);
            vouched(&views, PINNED, ANNEX, ORIGIN)
        };
        let mut broken = Vec::new();
        for (name, source, manifest) in &refused {
            let got = read(manifest);
            let one =
                got.refused.len() == 1 && got.refused[0].contains("room: the manifest is refused");
            if !got.views.is_empty() || !one {
                broken.push(format!(
                    "REFUSE {name} ({source}): framed {} lines {:?}",
                    got.views.len(),
                    got.refused
                ));
            }
        }
        for (name, source, manifest) in &taken {
            let want = serde_json::from_str::<Value>(manifest).unwrap()["views"]
                .as_array()
                .unwrap()
                .len();
            let got = read(manifest);
            if got.views.len() != want || !got.refused.is_empty() {
                broken.push(format!(
                    "TAKE {name} ({source}): framed {} of {want} lines {:?}",
                    got.views.len(),
                    got.refused
                ));
            }
        }
        assert!(
            broken.is_empty(),
            "{} of {} cases break the law:\n{}",
            broken.len(),
            refused.len() + taken.len(),
            broken.join("\n")
        );
    }

    /// What a refusal line reads from a vouched copy is printed escaped: a
    /// folder name holding a newline gives one line, so a copy cannot add
    /// a line of its own to the log. An entry or a view id holding one is
    /// refused by the schema and its line names neither.
    #[test]
    fn a_newline_in_what_a_refusal_reads_gives_one_line() {
        let fake = "\nindustry-workshop: obeya's view list leaves out nothing";
        let d = testing::TestDir::new("workshop-vouched-newline");
        let manifest = json!({"label": "Room", "views": [
            {"id": "room", "entry": format!("dist/view/index.html{fake}"), "open": "page"},
            {"id": format!("wall{fake}"), "entry": "dist/view/index.html", "open": "page"}]})
        .to_string();
        let views = views_of(
            d.path(),
            &[("room", &manifest), (&format!("bad{fake}"), ONE_VIEW)],
            PINNED,
        );
        let got = vouched(&views, PINNED, ANNEX, ORIGIN);
        assert!(got.views.is_empty(), "{:?}", got.views);
        assert_eq!(got.refused.len(), 2, "{:?}", got.refused);
        for line in &got.refused {
            assert!(!line.contains('\n'), "{line:?}");
            assert_eq!(line.lines().count(), 1, "{line:?}");
        }
        assert!(
            got.refused.iter().any(|l| l.contains("bad\\u(10)")),
            "{:?}",
            got.refused
        );
    }

    /// An annex with no UI plugin, or one whose plugin has no view, shows
    /// no plugin view: its surfaces only, as before.
    #[test]
    fn no_plugin_and_no_view_give_no_view() {
        let d = testing::TestDir::new("workshop-vouched-none");
        assert!(
            vouched(&d.path().join("views"), PINNED, ANNEX, ORIGIN)
                .views
                .is_empty()
        );
        let views = views_with(d.path(), r#"{"label": "Room"}"#, PINNED);
        assert!(vouched(&views, PINNED, ANNEX, ORIGIN).views.is_empty());
    }

    /// The workshop's own reading: an annex it serves gives its vouched
    /// views on its view site beside the landing site; an annex off, the
    /// oracle's fixture, which serves no view site, and a workshop with no
    /// sign-in give none.
    #[test]
    fn the_workshop_reads_the_views_of_the_annexes_it_serves() {
        let d = testing::TestDir::new("workshop-vouched-app");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        let app = |annexes: ViewListAnnexes, signed: bool| {
            let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
            let (notify, _) = broadcast::channel(16);
            let app = App::new(store, notify, Vec::new());
            app.annex_views_in(views.clone());
            app.view_list_annexes(annexes);
            if signed {
                app.sign_in_with(Arc::new(Auth::new(auth::Sites {
                    origin: "http://industry.tehas".to_owned(),
                })));
            }
            app
        };
        let on = app(ViewListAnnexes::serving(&[(ANNEX, PINNED)]), true);
        assert_eq!(on.plugin_views(), [served_in(&views, room(450))]);
        let off = app(ViewListAnnexes::serving(&[]), true);
        assert!(off.plugin_views().is_empty());
        let oracle = app(
            ViewListAnnexes::one_at("http://plant.tehas".to_owned()),
            true,
        );
        assert!(oracle.plugin_views().is_empty());
        let unsigned = app(ViewListAnnexes::serving(&[(ANNEX, PINNED)]), false);
        assert!(unsigned.plugin_views().is_empty());
    }

    /// A plugin view the plant's list names that no vouched manifest of
    /// that part holds is left out and said once; one the set holds is
    /// left out of the plant's list unsaid, as the set's own is drawn; a
    /// change of what is lacking is said again (#2528).
    #[test]
    fn a_plants_plugin_view_the_set_lacks_is_said_once() {
        let plugin = |id: &str| -> wire::view_list::View {
            serde_json::from_value(json!({
                "id": id,
                "title": id,
                "place": {"kind": "menu", "order": 1},
                "source": {"kind": "plugin", "path": "/plugin/x"},
                "for": "signed-in",
            }))
            .unwrap()
        };
        let surface: wire::view_list::View = serde_json::from_value(json!({
            "id": "board",
            "title": "Board",
            "place": {"kind": "menu", "order": 1},
            "source": {"kind": "surface", "path": "/board"},
            "for": "signed-in",
        }))
        .unwrap();
        let kept: Vec<(String, wire::view_list::View)> = [surface, plugin("room"), plugin("ghost")]
            .into_iter()
            .map(|v| (ANNEX.to_owned(), v))
            .collect();
        let k = Kept::default();
        let said = k.say_unvouched(&kept, &[room(450)]);
        assert_eq!(
            said,
            [format!(
                "industry-workshop: {ANNEX}'s view list leaves out ghost: a plugin view the vouched set does not hold"
            )]
        );
        assert!(k.say_unvouched(&kept, &[room(450)]).is_empty(), "said once");
        let said = k.say_unvouched(&kept, &[]);
        assert_eq!(said.len(), 2, "{said:?}");
    }

    /// What the page of a view says of the factory its address names is that
    /// name, which the bar gives to whoever is signed in: with another name
    /// that the person may read it is the same page, and one they may not
    /// read is refused. A factory that is not known, one with no chat and one
    /// with no name are the same 404, and with no `factory` the page names
    /// none.
    #[tokio::test]
    async fn the_page_of_a_view_says_the_name_of_its_factory_and_no_more() {
        use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        struct Quiet;
        impl workshop_sessions::Sink for Quiet {
            fn input(&self, _: workshop_sessions::Input) {}
        }
        let d = testing::TestDir::new("workshop-view-page");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        let store = Arc::new(Store::open(&d.path().join("chat.db")).unwrap());
        let on = ["acme-open", "acme-shut", "acme-held"].map(str::to_owned);
        let tabs = on.clone().map(|f| (f, Arc::new(Quiet) as _));
        let app = App::new(store, broadcast::channel(16).0, tabs.into());
        app.annex_views_in(views);
        app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        let auth = Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        }));
        app.sign_in_with(Arc::clone(&auth));
        app.obeya_with(
            workshop_sync::obeya::ObeyaAccess::new("http://obeya.tehas".into(), "key".into())
                .with_factories(on.clone()),
        );
        app.set_known(Known {
            factories: [&on[..], &["acme-alone".to_owned()]]
                .concat()
                .into_iter()
                .collect(),
            repos: on
                .iter()
                .map(|f| (f.clone(), "acme/kissa".to_owned()))
                .collect(),
            endpoints: Vec::new(),
        });
        let mut view = queue::View::default();
        let state = queue::State::CanStart;
        let title = "kissa".to_owned();
        view.loose.insert(
            1,
            queue::Item {
                issue: 1,
                title,
                state,
            },
        );
        for f in ["acme-shut", "acme-held"] {
            app.synced(f, view.clone(), vec![1]).await.unwrap();
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(Arc::clone(&app).serve(listener));
        let stranger = auth::Person::new("mallory".into(), "gho_mallory".into());
        let world = World::new().person(stranger.key(), "mallory");
        let facts = Op::CodeHost(CodeHostOp::Facts);
        let held = Faulty::new(FakeSite::new(&world)).on(facts, Fault::Forbidden);
        let site = |f: &String| match f.as_str() {
            "acme-held" => Arc::new(held.clone()) as Arc<dyn tehas_ports::Site>,
            _ => Arc::new(FakeSite::new(&world)),
        };
        app.keep_tickets(
            Vec::new(),
            on.iter().map(|f| (f.clone(), site(f))).collect(),
        );
        let id = auth.session_for(stranger, now()).unwrap();
        let get = async |query: &str, cookie: &str| {
            let mut c = tokio::net::TcpStream::connect(at).await.unwrap();
            let head = format!(
                "GET /v/{ANNEX}/room{query} HTTP/1.1\r\nhost: industry.tehas\r\n\
                 cookie: {cookie}\r\nconnection: close\r\n\r\n"
            );
            c.write_all(head.as_bytes()).await.unwrap();
            let mut all = String::new();
            c.read_to_string(&mut all).await.unwrap();
            assert!(!all.contains("kissa"), "{query}: {all}");
            let (head, body) = all.split_once("\r\n\r\n").unwrap();
            (head[9..12].to_owned(), body.to_owned())
        };
        let mine = format!("industry_session={id}");
        let (own, foreign) = (
            get("?factory=acme-open", &mine).await,
            get("?factory=acme-shut", &mine).await,
        );
        assert_eq!((own.0.as_str(), foreign.0.as_str()), ("200", "200"));
        let swapped = |s: &str| {
            let s = s
                .replace("acme-open", "acme-x")
                .replace("acme-shut", "acme-open");
            s.replace("acme-x", "acme-shut")
        };
        let after_the_bar = |s: &str| s.split_once("</header>").unwrap().1.to_owned();
        assert_eq!(after_the_bar(&own.1), after_the_bar(&swapped(&foreign.1)));
        assert!(
            after_the_bar(&foreign.1).contains("acme-shut"),
            "the frame is told"
        );
        let none = get("", &mine).await;
        assert_eq!(none.0, "200");
        assert!(!after_the_bar(&none.1).contains("acme-"), "{}", none.1);
        let unknown = get("?factory=acme-none", &mine).await;
        assert_eq!(unknown.0, "404");
        for query in ["?factory=acme-alone", "?factory=", "?factory=a%2fb"] {
            assert_eq!(get(query, &mine).await, unknown, "{query}");
        }
        // One whose repository they may not read answers as its own page does.
        let held = get("?factory=acme-held", &mine).await;
        assert_eq!(held.0, "403", "{}", held.1);
        // Somebody not signed in gets the sign-in, whatever the address names.
        for f in ["acme-shut", "acme-none"] {
            let (_, body) = get(&format!("?factory={f}"), "").await;
            assert!(!body.contains("tehas-plugin-view"), "{f}: {body}");
        }
        // Its bar says that something may be missing while it is asked.
        for asking in [true, false] {
            let mut who = jules();
            who.may = super::super::readable::Readable::of(&["acme-open"], asking);
            let page = app.view_page(ANNEX, "room", "factory=acme-open", &who);
            assert_eq!(page.status(), StatusCode::OK);
            let page = http_body_util::BodyExt::collect(page.into_body()).await;
            let page = String::from_utf8(page.unwrap().to_bytes().to_vec()).unwrap();
            assert_eq!(page.contains("class=\"shell-few\""), asking, "{page}");
        }
    }

    /// Through the workshop's own bar: an annex it serves has its vouched
    /// view framed for a person signed in, with the page's `frame-src`
    /// naming its plugin's path on its view site; an annex off has none, and its page's policy
    /// has no `frame-src` (#2528).
    #[test]
    fn the_bar_frames_a_served_annexs_view_and_an_annex_off_has_none() {
        let d = testing::TestDir::new("workshop-vouched-bar");
        let views = views_with(d.path(), DOCK_VIEW, PINNED);
        let app = |annexes: ViewListAnnexes| {
            let store = Arc::new(Store::open(&d.path().join("bar.db")).unwrap());
            let (notify, _) = broadcast::channel(16);
            let tab: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
            let app = App::new(store, notify, vec![("acme-web".to_owned(), tab)]);
            app.annex_views_in(views.clone());
            app.view_list_annexes(annexes);
            app.sign_in_with(Arc::new(Auth::new(auth::Sites {
                origin: "http://industry.tehas".to_owned(),
            })));
            app
        };
        let on = app(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        let bar = on.shell_bar("/", &jules(), "");
        let framed: Vec<&pages::PluginFrame> =
            bar.entries.iter().filter_map(|e| e.view.as_ref()).collect();
        assert_eq!(framed.len(), 1, "{bar:?}");
        let v = plugin_version(&views, "room");
        assert_eq!(
            framed[0].src,
            format!("{ORIGIN}/_v/{v}/plugin/room/dist/view/index.html")
        );
        assert_eq!(
            shell_policy(&bar),
            format!("{POLICY}; frame-src {ORIGIN}/_v/{v}/plugin/room/")
        );
        assert!(
            on.shell_bar("/", &Reader::default(), "")
                .entries
                .iter()
                .all(|e| e.view.is_none())
        );
        // On for one factory, it is for those who may read that.
        on.obeya_with(
            workshop_sync::obeya::ObeyaAccess::new(
                "http://obeya.tehas".to_owned(),
                "key-not-real".to_owned(),
            )
            .with_factories(["acme-web".to_owned()]),
        );
        for (factories, frames) in [(&["acme-web"], 1), (&["acme-api"], 0)] {
            let bar = on.shell_bar("/", &reads(factories), "");
            let framed = bar.entries.iter().filter(|e| e.view.is_some());
            assert_eq!(framed.count(), frames, "{factories:?}: {bar:?}");
            assert!(!bar.waiting, "{factories:?}");
        }
        // While it is asked whether they may read that one, the bar has all else
        // and says that something may be missing.
        let known = on.shell_bar("/room", &reads(&["acme-api"]), "");
        let mut who = reads(&["acme-api"]);
        who.may = super::super::readable::Readable::of(&["acme-api"], true);
        let bar = on.shell_bar("/room", &who, "");
        assert_eq!(format!("{:?}", bar.entries), format!("{:?}", known.entries));
        assert!(bar.waiting && !known.waiting, "{bar:?}");
        let off = app(ViewListAnnexes::serving(&[]));
        let bar = off.shell_bar("/", &jules(), "");
        assert!(bar.entries.iter().all(|e| e.view.is_none()), "{bar:?}");
        assert_eq!(shell_policy(&bar), POLICY);
    }

    /// The bar reads the version from the set at each render: once an
    /// apply swaps in a copy with other bytes, the next render frames the
    /// new version and its page's `frame-src` names that path, so the
    /// first load needs no redirect (#2582).
    #[test]
    fn a_render_after_an_apply_frames_the_new_version() {
        let d = testing::TestDir::new("workshop-vouched-version");
        let views = views_with(d.path(), DOCK_VIEW, PINNED);
        let store = Arc::new(Store::open(&d.path().join("bar.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        app.annex_views_in(views.clone());
        app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        app.sign_in_with(Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        })));
        let framed = |app: &App| {
            let bar = app.shell_bar("/", &jules(), "");
            let src = bar
                .entries
                .iter()
                .find_map(|e| e.view.as_ref())
                .unwrap()
                .src
                .clone();
            (src, shell_policy(&bar))
        };
        let old = plugin_version(&views, "room");
        assert_eq!(
            framed(&app),
            (
                format!("{ORIGIN}/_v/{old}/plugin/room/dist/view/index.html"),
                format!("{POLICY}; frame-src {ORIGIN}/_v/{old}/plugin/room/")
            )
        );
        // The apply of a release whose view changed: the same tag in these
        // tests, other bytes and so another digest in the set.
        let manifest = DOCK_VIEW.replace("\"Room\"", "\"Room two\"");
        std::fs::remove_dir_all(&views).unwrap();
        let again = views_with(d.path(), &manifest, PINNED);
        assert_eq!(again, views);
        let new = plugin_version(&views, "room");
        assert_ne!(new, old);
        assert_eq!(
            framed(&app),
            (
                format!("{ORIGIN}/_v/{new}/plugin/room/dist/view/index.html"),
                format!("{POLICY}; frame-src {ORIGIN}/_v/{new}/plugin/room/")
            )
        );
    }

    /// A view is a page view only when its manifest opens it as one,
    /// `"open": "page"`; any other value, or none, is not, and the
    /// manifest is read all the same, as the factory's reader holds it to
    /// the rest (#2587).
    #[test]
    fn a_view_is_a_page_only_when_its_manifest_opens_it_as_one() {
        let d = testing::TestDir::new("workshop-vouched-open");
        for (open, page) in [
            (r#""open": "page","#, true),
            (r#""open": "dock","#, false),
            (r#""open": "bar","#, false),
            (r#""open": 7,"#, false),
            ("", false),
        ] {
            let manifest = format!(
                r#"{{"label": "Room", "views": [{{"id": "room", "entry": "dist/view/index.html", {open} "order": 450}}]}}"#
            );
            let views = views_with(d.path(), &manifest, PINNED);
            let got = vouched(&views, PINNED, ANNEX, ORIGIN);
            assert!(got.refused.is_empty(), "{open}: {:?}", got.refused);
            assert_eq!(got.views.len(), 1, "{open}");
            assert_eq!(got.views[0].page, page, "{open}");
        }
    }

    /// A stand-in for a factory's session: the page route reads no line.
    struct Still;
    impl workshop_sessions::Sink for Still {
        fn input(&self, _: workshop_sessions::Input) {}
    }

    /// The page route (#2587, spec section 5): a view the vouched manifest
    /// opens as a page has its own address, `/v/<part>/<view>`, the part
    /// being the annex, with one frame the size of the page, told the
    /// factory it was opened for when the annex is on for it, and none
    /// otherwise. The element gets its view, theme and locale, the annex
    /// its relay names, and nothing of the person.
    #[tokio::test]
    async fn a_page_view_has_its_own_route_with_one_frame_told_its_factory() {
        let d = testing::TestDir::new("workshop-vouched-page");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        let store = Arc::new(Store::open(&d.path().join("page.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let sink: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
        let app = App::new(
            store,
            notify,
            vec![
                ("acme-web".to_owned(), Arc::clone(&sink)),
                ("acme-api".to_owned(), sink),
            ],
        );
        app.annex_views_in(views.clone());
        app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        let auth = Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        }));
        app.sign_in_with(Arc::clone(&auth));
        let jules_signed_in = read_by_jules(&app);
        app.obeya_with(
            workshop_sync::obeya::ObeyaAccess::new(
                "http://obeya.tehas".to_owned(),
                "key-not-real".to_owned(),
            )
            .with_factories(["acme-web".to_owned()]),
        );
        let id = auth.session_for(jules_signed_in, now()).unwrap();
        let cookie = format!("{}={id}", auth::COOKIE);
        let get = |path: &str, cookie: Option<&str>| {
            let mut b = Request::builder()
                .uri(path)
                .header(header::HOST, "industry.tehas");
            if let Some(c) = cookie {
                b = b.header(header::COOKIE, c);
            }
            b.body(Out::empty()).unwrap()
        };
        let page = |r: Response<Out>| async move {
            let policy = r
                .headers()
                .get(header::CONTENT_SECURITY_POLICY)
                .map(|v| v.to_str().unwrap().to_owned());
            let body = r.into_body().collect().await.unwrap().to_bytes();
            (policy, String::from_utf8(body.to_vec()).unwrap())
        };
        let version = plugin_version(&views, "room");
        let r = Arc::clone(&app)
            .ask_door(get("/v/obeya/room?factory=acme-web", Some(&cookie)))
            .await;
        assert_eq!(r.status(), StatusCode::OK);
        let (policy, html) = page(r).await;
        assert_eq!(
            policy.as_deref(),
            Some(format!("{POLICY}; frame-src {ORIGIN}/_v/{version}/plugin/room/").as_str())
        );
        let element = format!(
            "<tehas-plugin-view class=\"plugin-page-view\" name=\"room\" \
             src=\"{ORIGIN}/_v/{version}/plugin/room/dist/view/index.html\" data-annex=\"{ANNEX}\" \
             view=\"room\" theme=\"{}\" locale=\"{}\" part=\"acme-web\" \
             aria-label=\"Room\"></tehas-plugin-view>",
            pages::VIEW_THEME,
            pages::VIEW_LOCALE
        );
        assert_eq!(html.matches(&element).count(), 1, "{html}");
        assert_eq!(html.matches("plugin-page-view").count(), 1, "{html}");
        for script in [
            crate::ui::assets::PLUGIN_VIEW_JS,
            crate::ui::assets::SHELL_RELAY_WIRE_JS,
        ] {
            assert!(html.contains(script), "{script}: {html}");
        }
        // Nothing of the person's session goes to the element or its frame.
        assert!(!html.contains(id.as_str()), "{html}");
        assert!(!html.contains("gho_secret"), "{html}");
        // With no factory named, the element is told none.
        let (_, html) = page(
            Arc::clone(&app)
                .ask_door(get("/v/obeya/room", Some(&cookie)))
                .await,
        )
        .await;
        assert!(html.contains("class=\"plugin-page-view\""), "{html}");
        assert!(!html.contains(" part="), "{html}");
        // A factory the annex is not on for, or one not known, an annex
        // or a view not served, and a page asked twice: nothing here.
        for path in [
            "/v/obeya/room?factory=acme-api",
            "/v/obeya/room?factory=ghost",
            "/v/obeya/room?factory=",
            "/v/obeya/wall",
            "/v/other/room",
            "/v/obeya/room/more",
        ] {
            let r = Arc::clone(&app).ask_door(get(path, Some(&cookie))).await;
            assert_eq!(r.status(), StatusCode::NOT_FOUND, "{path}");
        }
        // Signed out, the page is the sign-in's, with no frame.
        let (_, html) = page(
            Arc::clone(&app)
                .ask_door(get("/v/obeya/room?factory=acme-web", None))
                .await,
        )
        .await;
        assert!(!html.contains("plugin-page-view"), "{html}");
        assert!(html.contains("/auth/signin"), "{html}");
    }

    /// The landing page links Obeya's room for a factory where the room opens
    /// for it, and has no link to it in any other state: Obeya not run, its view
    /// not given yet or of another tag, the view not opened as a page, and a
    /// factory Obeya is not on for or the person may not read.
    #[tokio::test]
    async fn a_factorys_row_links_obeyas_room_where_it_opens() {
        let d = testing::TestDir::new("workshop-row-room");
        let page = views_with(&d.path().join("page"), ONE_VIEW, PINNED);
        let dock = views_with(&d.path().join("dock"), DOCK_VIEW, PINNED);
        let both = ["acme-web", "acme-api"];
        let web = ["acme-web"].as_slice();
        for (at, views, pin, on, linked) in [
            ("open", Some(&page), PINNED, Some(web), web),
            ("open for two", Some(&page), PINNED, Some(&both[..]), &both),
            ("not run", Some(&page), PINNED, None, &[]),
            ("not given", None, PINNED, Some(web), &[]),
            ("another tag", Some(&page), "v9.9.9", Some(web), &[]),
            ("in the dock", Some(&dock), PINNED, Some(web), &[]),
            ("off", Some(&page), PINNED, Some(&["acme-ops"]), &[]),
        ] {
            let store = Arc::new(Store::open(&d.path().join(format!("{at}.db"))).unwrap());
            let (notify, _) = broadcast::channel(16);
            let sink: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
            let tabs = both.map(|f| (f.to_owned(), Arc::clone(&sink)));
            let app = App::new(store, notify, tabs.to_vec());
            app.annex_views_in(views.map_or_else(|| d.path().join("none"), PathBuf::clone));
            app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, pin)]));
            let auth = Arc::new(Auth::new(auth::Sites {
                origin: "http://industry.tehas".to_owned(),
            }));
            app.sign_in_with(Arc::clone(&auth));
            let jules_signed_in = read_by_jules(&app);
            let row = |f: &str| {
                json!({"name": f, "priority": "normal", "tag": "v1.0.0", "installed": "v1.0.0",
                    "running": 0, "cycles": null, "plan": null, "why": null, "held": 0,
                    "problem": null, "limit_at": null})
            };
            let pool = json!({"name": "main", "ceiling": 2, "max_wait": 3600,
                "factories": both.map(row)});
            let status = json!({"api": 2, "at": now(), "pools": [pool]});
            app.set_status(serde_json::from_value(status).unwrap());
            if let Some(on) = on {
                let url = "http://obeya.tehas".to_owned();
                let access = workshop_sync::obeya::ObeyaAccess::new(url, "not-real".to_owned());
                app.obeya_with(access.with_factories(on.iter().map(|f| (*f).to_owned())));
            }
            let person = jules_signed_in;
            let id = auth.session_for(person, now()).unwrap();
            let ask = async |path: &str| {
                let req = Request::builder()
                    .uri(path)
                    .header(header::HOST, "industry.tehas")
                    .header(header::COOKIE, format!("{}={id}", auth::COOKIE))
                    .body(Out::empty())
                    .unwrap();
                let r = Arc::clone(&app).ask_door(req).await;
                let status = r.status();
                let body = r.into_body().collect().await.unwrap().to_bytes();
                (status, String::from_utf8(body.to_vec()).unwrap())
            };
            let (_, html) = ask("/").await;
            assert!(html.contains("<b>acme-api</b>"), "{at}: {html}");
            for f in both {
                let room = format!("/v/obeya/room?factory={f}");
                let link = format!("<a href=\"{room}\">Obeya</a>");
                let there = linked.contains(&f);
                let links = html.matches(&link).count();
                assert_eq!(links, usize::from(there), "{at} {f}: {html}");
                let (status, _) = ask(&room).await;
                assert_eq!(status == StatusCode::OK, there, "{at} {f}");
            }
            // None but those, and none on Obeya's own origin.
            let all = html.matches(">Obeya").count();
            assert_eq!(all, linked.len(), "{at}: {html}");
            assert!(!html.contains("//obeya.tehas/"), "{at}: {html}");
            // Nobody hears of a factory they may not read.
            let theirs = app.obeya_rooms(&reads(&["acme-api"]));
            assert!(!theirs.contains("acme-web"), "{at}");
        }
    }

    /// A second annex's page view has all that Obeya's has (#3226): its page
    /// for a factory the annex is on for and no other, its link in the bar,
    /// and its files at its own view site, by a name that only the settings
    /// register. With its door shut it has neither page nor link.
    #[tokio::test]
    async fn a_second_annexs_page_view_opens_for_the_factories_it_is_on_for() {
        const OTHER: &str = "plant-b";
        let d = testing::TestDir::new("workshop-second-page-view");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        std::fs::rename(views.join(ANNEX), views.join(OTHER)).unwrap();
        let set = std::fs::read_to_string(views.join(format!("{ANNEX}.set.json"))).unwrap();
        let mut set: Value = serde_json::from_str(&set).unwrap();
        set["annex"] = OTHER.into();
        std::fs::write(views.join(format!("{OTHER}.set.json")), set.to_string()).unwrap();
        let app = |open: bool, db: &str| {
            let store = Arc::new(Store::open(&d.path().join(db)).unwrap());
            let (notify, _) = broadcast::channel(16);
            let sink: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
            let tabs = ["acme-web", "acme-api"].map(|f| (f.to_owned(), Arc::clone(&sink)));
            let app = App::new(store, notify, tabs.to_vec());
            app.annex_views_in(views.clone());
            app.view_list_annexes(ViewListAnnexes::serving(&[(OTHER, PINNED)]));
            let auth = Arc::new(Auth::new(auth::Sites {
                origin: "http://industry.tehas".to_owned(),
            }));
            app.sign_in_with(Arc::clone(&auth));
            let jules_signed_in = read_by_jules(&app);
            if open {
                let url = "http://b.example.org".to_owned();
                // On for one the settings name and this workshop does not run.
                let on = ["acme-web", "acme-ops"].map(str::to_owned);
                let access = crate::AnnexAccess::new(url, on);
                app.annexes_with(BTreeMap::from([(OTHER.to_owned(), access)]));
            }
            let person = jules_signed_in;
            let id = auth.session_for(person, now()).unwrap();
            (app, format!("{}={id}", auth::COOKIE))
        };
        let ask = async |app: &Arc<App>, host: &str, path: &str, cookie: &str| {
            let req = Request::builder()
                .uri(path)
                .header(header::HOST, host)
                .header(header::COOKIE, cookie)
                .body(Out::empty())
                .unwrap();
            let r = Arc::clone(app).ask_door(req).await;
            let status = r.status();
            let body = r.into_body().collect().await.unwrap().to_bytes();
            (status, String::from_utf8(body.to_vec()).unwrap())
        };
        let page = "/v/plant-b/room?factory=acme-web";
        let linked = |app: &App, who: &Reader| -> Vec<String> {
            let bar = app.shell_bar("/", who, "");
            let hrefs = bar.entries.into_iter().map(|e| e.href);
            hrefs.filter(|h| h.starts_with("/v/")).collect()
        };
        let (on, cookie) = app(true, "on.db");
        let (status, html) = ask(&on, "industry.tehas", page, &cookie).await;
        assert_eq!(status, StatusCode::OK, "{html}");
        for its in ["data-annex=\"plant-b\"", " part=\"acme-web\""] {
            assert!(html.contains(its), "{its}: {html}");
        }
        assert_eq!(linked(&on, &jules()), [page]);
        assert_eq!(linked(&on, &reads(&["acme-api"])), [""; 0]);
        for gone in [
            "/v/plant-b/room?factory=acme-api",
            "/v/plant-b/room?factory=ghost",
            "/v/plant-b/room?factory=acme-ops",
        ] {
            let (status, _) = ask(&on, "industry.tehas", gone, &cookie).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{gone}");
        }
        let file = "/plugin/room/dist/view/room.js";
        let (status, js) = ask(&on, "plant-b-view.tehas", file, &cookie).await;
        assert_eq!((status, js.as_str()), (StatusCode::OK, "export {};\n"));
        // One they may not read is not there either.
        let known = lock(&on.board.known).clone();
        on.set_known(Known::default());
        let (status, _) = ask(&on, "industry.tehas", page, &cookie).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        on.set_known(known);
        let (shut, cookie) = app(false, "shut.db");
        for gone in [page, "/v/plant-b/room"] {
            let (status, _) = ask(&shut, "industry.tehas", gone, &cookie).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{gone}");
        }
        assert_eq!(linked(&shut, &jules()), [""; 0]);
    }

    /// The bar never frames a page view: it links to the view's own
    /// route once for each factory the annex is on for, naming the
    /// factory, so the page tells the view its factory (#2587). With no
    /// factory on, the view has no entry at all.
    #[test]
    fn the_bar_links_a_page_view_to_its_route_for_each_factory_it_is_on_for() {
        let d = testing::TestDir::new("workshop-vouched-links");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        let store = Arc::new(Store::open(&d.path().join("links.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let sink: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
        let app = App::new(
            store,
            notify,
            vec![
                ("acme-web".to_owned(), Arc::clone(&sink)),
                ("acme-api".to_owned(), Arc::clone(&sink)),
                ("acme-ops".to_owned(), sink),
            ],
        );
        app.annex_views_in(views);
        app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        app.sign_in_with(Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        })));
        let links = |app: &App, who: &Reader| -> Vec<(String, String, bool)> {
            let bar = app.shell_bar("/", who, "");
            assert!(bar.entries.iter().all(|e| e.view.is_none()), "{bar:?}");
            assert_eq!(shell_policy(&bar), POLICY);
            bar.entries
                .into_iter()
                .filter(|e| e.href.starts_with("/v/"))
                .map(|e| (e.label, e.href, e.current))
                .collect()
        };
        // No factory the annex is on for: no entry, and no frame.
        assert_eq!(links(&app, &jules()), []);
        app.obeya_with(
            workshop_sync::obeya::ObeyaAccess::new(
                "http://obeya.tehas".to_owned(),
                "key-not-real".to_owned(),
            )
            .with_factories(["acme-web".to_owned(), "acme-ops".to_owned()]),
        );
        assert_eq!(
            links(&app, &jules()),
            [
                (
                    "acme-ops · Room".to_owned(),
                    "/v/obeya/room?factory=acme-ops".to_owned(),
                    false
                ),
                (
                    "acme-web · Room".to_owned(),
                    "/v/obeya/room?factory=acme-web".to_owned(),
                    false
                ),
            ]
        );
        let one = ("Room", "/v/obeya/room?factory=acme-web", false);
        let one = (one.0.to_owned(), one.1.to_owned(), one.2);
        assert_eq!(links(&app, &reads(&["acme-web", "acme-api"])), [one]);
    }

    /// One factory on: the link has the view's own label, and is the
    /// current entry on the view's page.
    #[test]
    fn the_bar_links_a_page_view_for_its_one_factory_by_its_own_label() {
        let d = testing::TestDir::new("workshop-vouched-link");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        let store = Arc::new(Store::open(&d.path().join("link.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let sink: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
        let app = App::new(
            store,
            notify,
            vec![
                ("acme-web".to_owned(), Arc::clone(&sink)),
                ("acme-api".to_owned(), sink),
            ],
        );
        app.annex_views_in(views);
        app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        app.sign_in_with(Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        })));
        app.obeya_with(
            workshop_sync::obeya::ObeyaAccess::new(
                "http://obeya.tehas".to_owned(),
                "key-not-real".to_owned(),
            )
            .with_factories(["acme-web".to_owned()]),
        );
        for (path, current) in [("/", false), ("/v/obeya/room", true)] {
            let bar = app.shell_bar(path, &jules(), "");
            let room: Vec<_> = bar
                .entries
                .iter()
                .filter(|e| e.href.starts_with("/v/"))
                .map(|e| (e.label.as_str(), e.href.as_str(), e.current))
                .collect();
            assert_eq!(
                room,
                [("Room", "/v/obeya/room?factory=acme-web", current)],
                "{path}"
            );
        }
    }

    /// A view the manifest does not open as a page has no page route.
    #[tokio::test]
    async fn a_view_that_is_not_a_page_has_no_route() {
        let d = testing::TestDir::new("workshop-vouched-dock");
        let views = views_with(
            d.path(),
            r#"{"label": "Room", "views": [{"id": "room", "entry": "dist/view/index.html", "open": "dock"}]}"#,
            PINNED,
        );
        let store = Arc::new(Store::open(&d.path().join("dock.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let app = App::new(store, notify, Vec::new());
        app.annex_views_in(views);
        app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        let auth = Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        }));
        app.sign_in_with(Arc::clone(&auth));
        let id = auth
            .session_for(
                auth::Person::new("jules".into(), "gho_secret".into()),
                now(),
            )
            .unwrap();
        let r = app
            .ask_door(
                Request::builder()
                    .uri("/v/obeya/room")
                    .header(header::HOST, "industry.tehas")
                    .header(header::COOKIE, format!("{}={id}", auth::COOKIE))
                    .body(Out::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
    }

    /// The page of a view opened for a factory follows the factory's
    /// repository, with the answer of the factory's own page.
    #[tokio::test]
    async fn a_page_view_told_a_factory_answers_that_factorys_readers() {
        use tehas_ports::fake::{CodeHostOp, FakeSite, Fault, Faulty, Op, World};
        let d = testing::TestDir::new("workshop-vouched-reader");
        let views = views_with(d.path(), ONE_VIEW, PINNED);
        let store = Arc::new(Store::open(&d.path().join("reader.db")).unwrap());
        let (notify, _) = broadcast::channel(16);
        let sink: Arc<dyn workshop_sessions::Sink> = Arc::new(Still);
        let app = App::new(store, notify, vec![("acme-web".to_owned(), sink)]);
        app.annex_views_in(views);
        app.view_list_annexes(ViewListAnnexes::serving(&[(ANNEX, PINNED)]));
        let auth = Arc::new(Auth::new(auth::Sites {
            origin: "http://industry.tehas".to_owned(),
        }));
        app.sign_in_with(Arc::clone(&auth));
        app.obeya_with(
            workshop_sync::obeya::ObeyaAccess::new(
                "http://obeya.tehas".to_owned(),
                "key-not-real".to_owned(),
            )
            .with_factories(["acme-web".to_owned()]),
        );
        app.set_known(workshop_sync::Known {
            factories: ["acme-web".to_owned()].into(),
            repos: BTreeMap::from([("acme-web".to_owned(), "acme/acme-web".to_owned())]),
            endpoints: Vec::new(),
        });
        // The code host lets the person read nothing of the repository.
        let person = auth::Person::new("jules".into(), "gho_secret".into());
        let world = World::new().private().person(person.key(), "jules");
        let site: Arc<dyn tehas_ports::Site> = Arc::new(
            Faulty::new(FakeSite::new(&world))
                .on(Op::CodeHost(CodeHostOp::Facts), Fault::Forbidden),
        );
        app.keep_tickets(Vec::new(), BTreeMap::from([("acme-web".to_owned(), site)]));
        let id = auth.session_for(person, now()).unwrap();
        let ask = |path: &str| {
            let req = Request::builder()
                .uri(path)
                .header(header::HOST, "industry.tehas")
                .header(header::COOKIE, format!("{}={id}", auth::COOKIE))
                .body(Out::empty())
                .unwrap();
            Arc::clone(&app).ask_door(req)
        };
        let title = async |path: &str| {
            let r = ask(path).await;
            let status = r.status();
            let body = r.into_body().collect().await.unwrap().to_bytes();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
            (status, body["title"].clone())
        };
        // The answer is the factory's own page's.
        let refused = title("/factory/acme-web").await;
        assert!(!refused.0.is_success(), "{refused:?}");
        assert_eq!(title("/v/obeya/room?factory=acme-web").await, refused);
        let twice = "/v/obeya/room?x=1&factory=acme-web&factory=ghost";
        assert_eq!(title(twice).await, refused);
        // So is the answer for a name that is no factory.
        let none = title("/factory/ghost").await;
        assert_eq!(none.0, StatusCode::NOT_FOUND);
        assert_eq!(title("/v/obeya/room?factory=ghost").await, none);
        // Told no factory, the page is every signed-in person's.
        assert_eq!(title("/v/obeya/room").await.0, StatusCode::OK);
    }
}
