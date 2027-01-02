//! The reader of `tehas-plugin.json`, a plugin's manifest: bytes in, a typed
//! manifest or every reason it is refused out. A field it does not know is
//! refused, so a manifest made for a later tehas never runs half read.
//!
//! The rules are the 2.2 table of
//! `docs/specs/2026-11-25-plugins-2.0.0-operator.md:415-433`, which is also
//! what `api/plugin-manifest.schema.json` holds for a plugin's author. The
//! tests hold the reader and the schema to one verdict, field by field and
//! bound by bound, so neither is the only one saying a rule.
//!
//! Some rules are the reader's alone, because a schema cannot say them: an
//! entry must be asked for by the name it carries, an ask must be a grant
//! 2.0 knows, and a view's or a group's `group` must be a group of the same
//! manifest, unique, two levels at most and in one area (#4145). Each is
//! named where it is read.

use super::grant::{self, Schedule};
use super::needs::Need;
use super::{is_action_id, is_ask_shape, is_key, is_name, is_skill_id, json_shown, params, shown};
use serde_json::{Map, Value};
use tehas_ports::Realm;

// The shapes of an adapter's declared fields, owned by the vetted
// entry's reader so the manifest and the entry hold them once.
use super::shapes::{git_host, is_container_host, is_docs, is_git_root, is_token_prefix};

/// The largest manifest read.
pub const BYTES_MAX: usize = 65536;
pub const LABEL_MAX: usize = 24;
/// The longest a path into the repository may be.
pub const PATH_MAX: usize = 255;
/// The most asks. The table is silent on a count, so 1.x's bound stands.
pub const ASKS_MAX: usize = 32;

/// Floating 1.6: the most `clock:` words. The most times a day over them
/// all is the grant module's.
const CLOCK_WORDS_MAX: usize = 4;
/// The most actions. The table is silent, so 1.x's bound stands.
pub const ACTIONS_MAX: usize = 2;
/// The most skills. The table is silent, so 1.x's bound stands.
pub const SKILLS_MAX: usize = 8;
/// The most views. The table is silent, so 1.x's bound stands.
pub const VIEWS_MAX: usize = 4;
/// The most groups. The table is silent; four views need no more.
const GROUPS_MAX: usize = 4;
/// The fixed parts a plugin's `requires` may name (#4145): the core and
/// industry. The rest are annex names, by the annex name grammar below
/// (#4479): tehas names no annex itself, and the word `annex` is reserved.
/// A part added here is an addition.
pub const PARTS: [&str; 2] = ["tehas", "industry"];
/// The word an embedded annex plugin's annex claim uses within `requires`
/// (plugin standard std4, §11). It is reserved: never a part name, never
/// an annex name (#4479).
const ANNEX: &str = "annex";
/// The longest an annex name may be, by the standard's grammar (std4 §11).
const ANNEX_NAME_MAX: usize = 64;
/// The most keys `requires` may hold (#4495): the fixed parts `tehas` and
/// `industry`, one need of an annex by name, and the [`ANNEX`] key of an
/// embedded plugin's claim. The object had a cap while the parts were a
/// closed list; naming annexes made it open, and this is the cap again, at
/// the most keys the contract can name at once.
const REQUIRES_KEYS_MAX: usize = 4;
/// The fields an embedded annex plugin's manifest adds (std4 §4), read
/// only by [`read_embedded`]: the plain read refuses them as unknown.
const EMBEDDED_FIELDS: [&str; 2] = ["repo_id", "commit"];
/// The longest a `repo_id` may be: one line, the bound of a word.
const REPO_ID_MAX: usize = WORD_MAX;
/// The most digits of a number of a version or a requirement, so each
/// fits 32 bits.
const DIGITS_MAX: usize = 9;
/// The most ports of an adapter.
pub const PORTS_MAX: usize = 16;
/// The roles an adapter may serve, as `adapter.realms` names them: the
/// closed list of the ports' `Realm` (plugin spec 2.0.0, 10.1).
const REALMS: [(&str, Realm); 3] = [
    ("code-host", Realm::CodeHost),
    ("issues", Realm::Issues),
    ("tickets", Realm::Tickets),
];
/// One run's seconds. The table gives 600 as the most and names no least,
/// so a run of no seconds is refused as surely as one over the most.
pub const TIMEOUT: (u64, u64) = (1, 600);
/// The longest a `solid` version may be. The table says only a version.
pub const SOLID_MAX: usize = 32;
/// The longest a grant name, a library's name or a module's name may be.
pub const WORD_MAX: usize = 64;
/// The longest a version may be, of a vendored library or of `solid`.
pub const VERSION_MAX: usize = 32;
/// The file of a skill that the manifest names by its folder.
pub const SKILL_FILE: &str = "SKILL.md";
/// The longest line a chat gets for a skill.
pub const ABOUT_MAX: usize = 120;
/// The chat hosts of the host's own parts a skill may go to. An annex's
/// chat is named by the annex's name, by [`is_chat`] (#4479).
pub const CHATS: [&str; 2] = ["assistant", "plugin"];
/// The chat of industry's ticket wizard, which 2.1 drops
/// (tehas-app/tehas-factory#4886). It names no chat and no annex: a skill
/// that still lists it is read with the name left out and a note that it
/// is ignored, and `tehas plugin skills --chat wizard` answers that the
/// chat is gone. Deprecated for removal in v3.0: from then the name is
/// refused as any word off the grammar is.
pub const GONE_CHAT: &str = "wizard";
/// The fields of version 2, in the order of the table they come from
/// (spec 2.2). A field outside this is refused.
pub const FIELDS: [&str; 22] = [
    "plugin",
    "spec",
    "name",
    "label",
    "version",
    "requires",
    "kind",
    "runtime",
    "timeout",
    "asks",
    "driver",
    "actions",
    "views",
    "groups",
    "skills",
    "hooks",
    "wasm",
    "view_wasm",
    "vendor",
    "solid",
    "origins",
    "adapter",
];
/// The fields every manifest has, in the order a missing one is named.
pub const REQUIRED: [&str; 5] = ["plugin", "spec", "name", "label", "asks"];

/// What a manifest is: an ordinary plugin, or part 10's adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Plugin,
    Adapter,
}

/// What runs the plugin (spec 2.2 :420, parts 1 and 10.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runtime {
    StarlingMonkey,
    /// Part 10.1: an adapter's one component, and an adapter's alone.
    Component,
}

/// Where a view opens from the plugins menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    /// In the dock, a frame at the side of the page.
    Dock,
    /// In a page of its own, a new tab.
    Page,
    /// Over the page.
    Full,
}

/// Where in industry's shell a view or a group is placed
/// (tehas-industry#2227): the main navigation or the secondary one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Top,
    Bottom,
}

impl Area {
    fn word(self) -> &'static str {
        match self {
            Area::Top => "top",
            Area::Bottom => "bottom",
        }
    }
}

/// One view of `views` (spec 2.2). `area`, `group` and `order` place it in
/// industry's navigation, as a view list does (#4145); each is optional.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub id: String,
    /// The view's entry: an HTML page in `dist/view/`, which the host
    /// frames as it is. A script entry is refused: a browser shows a
    /// script framed this way as source text, so the page loads the
    /// view's scripts (spec 2.2 table, revision 15).
    pub entry: String,
    pub open: Open,
    /// As written: a view in a group is in the group's area.
    pub area: Option<Area>,
    /// One of the plugin's own `groups`.
    pub group: Option<String>,
    /// Smaller first, among the items of its area or group.
    pub order: Option<u64>,
}

/// One group of `groups` (#4145): a menu of the plugin's own, which holds
/// its views and at most one more level of groups.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub id: String,
    pub title: String,
    pub area: Area,
    pub order: u64,
    /// The group it sits in, a group of this plugin that sits in none.
    pub group: Option<String>,
}

/// The plugin's own version line (#4145): `<major>.<minor>.<patch>`, the
/// release tag without its `v`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// One part a plugin needs, at the `<major>.<minor>` it needs (#4145).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Required {
    /// One of [`PARTS`], or an annex name.
    pub part: String,
    pub major: u32,
    pub minor: u32,
}

/// One press a view may send (spec 2.2 :424, 6.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub id: String,
    /// What a confirm names.
    pub label: String,
    /// The schema of the press's arguments, kept as its JSON text: the
    /// reader checks the shape with [`params::rules`] and nothing yet reads
    /// it as a tree.
    pub args: Option<String>,
}

/// One hook or gate point (spec 2.2 :427).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hook {
    /// `hook:<when>:<event>`.
    pub at: String,
    pub entry: String,
}

/// The point a plugin holds to stand before a cycle starts, asked as the
/// whole word of its `at`.
pub const CYCLE_STARTED: &str = "hook:before:cycle.started";

/// The hooks that stand before a cycle starts: the ones the poll's gate
/// asks the door of (part 1.2). The point is read by its whole word, so a
/// manifest that holds no hook at `hook:before:cycle.started` gates nothing.
pub fn cycle_started_hooks(m: &Manifest) -> Vec<Hook> {
    m.hooks
        .iter()
        .filter(|h| h.at == CYCLE_STARTED)
        .cloned()
        .collect()
}

/// The one listed module the door runs as a component: the `entry` of the
/// first hook at [`CYCLE_STARTED`], when it ends `.wasm` and the manifest
/// lists that path under `wasm`. None when the hook at the point is
/// JavaScript, names no listed module, or there is no hook at the point.
///
/// This is the one owner of the question, asked here by vetting and by
/// the poll's gate alike so the two never disagree about which module of
/// `wasm` is a component: vetting audits such a module with the audit's
/// component answer, the gate carries its bytes as the ask's component,
/// and the door compiles it as one. Every other listed module is a core
/// module: a component standing elsewhere is refused, as is a core module
/// standing at such an entry. The gate asks only of the hook at the front
/// of the list, so a later hook at the point names no component; an entry
/// the gate could not run holds its starts, never passes them.
pub fn gate_component(m: &Manifest) -> Option<&str> {
    // The same selection as [`cycle_started_hooks`], at its front: the
    // one hook the gate asks of.
    let hook = m.hooks.iter().find(|h| h.at == CYCLE_STARTED)?;
    if !hook.entry.ends_with(".wasm") {
        return None;
    }
    m.wasm
        .iter()
        .any(|mo| mo.path == hook.entry)
        .then_some(hook.entry.as_str())
}

/// One module of `wasm` or `view_wasm` (spec 2.2 :428-429, part 1.1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub name: String,
    pub path: String,
    /// The module's source, for the rebuild layer. Part 1.1 says the
    /// manifest `may` name it. A recipe compiles a folder, so the registry
    /// writes a source with its last slash, as `src/wasm/score/`: both are
    /// the same folder and both are read.
    pub source: Option<String>,
    /// The build recipe, kept as its JSON text: part 1.1 :322-324 gives its
    /// contents and no JSON shape, so the reader keeps the bytes and vetting
    /// shows them.
    pub recipe: Option<String>,
}

/// One verified library of `vendor` (spec 2.2 :430, part 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vendor {
    pub name: String,
    pub version: String,
    /// `npm:<name>@<version>` or `git:<host>/<owner>/<repo>@<commit>`. Which
    /// hosts a release fetches from is a setting (part 3 :489-490), not this
    /// file's to hold, so the form is checked here and the host by whoever
    /// fetches.
    pub upstream: String,
    /// A sha256 for each file.
    pub files: Vec<(String, String)>,
}

/// What an origin sends as its body (spec 5.1 :849-852).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    None,
    Bounded(u64),
}

/// One declared destination of `origins` (spec 2.2 :432, 5.1, 10.1). A
/// manifest only ever asks: nothing is granted from these bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Origin {
    pub id: String,
    /// An exact origin: `https`, a lowercase A-label host, no port, no path,
    /// no wildcard, no user info, no trailing dot and no address literal.
    pub url: String,
    pub credential: bool,
    pub methods: Vec<String>,
    pub body: Body,
}

/// Part 10.1's block, which an adapter alone carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adapter {
    /// Such as `tehas:adapter@2.0.0`.
    pub world: String,
    /// The one component, in `dist/wasm/`, in place of a driver.
    pub component: String,
    /// The roles it serves, each once.
    pub realms: Vec<Realm>,
    pub ports: Vec<String>,
    /// The kind of credential the adapter needs. Never a credential.
    pub credential: String,
    /// The provider knowledge, said once: the host refuses the whole
    /// reach when one law breaks. The vetted entry holds the same bytes.
    pub reach: Option<tehas_ports::Reach>,
    /// The address of the adapter's own manual page.
    pub docs: Option<String>,
    /// The one address git may reach. Its host is one of the manifest's
    /// origins.
    pub git_root: Option<String>,
    /// The hosts a container may reach, each a lowercase domain.
    pub container_hosts: Option<Vec<String>>,
    /// The kit file's hash and the kit's names: together or not at all,
    /// held to the shapes the kit reader holds and the vetted entry
    /// carries, one rule on all three sides.
    pub kit_sha256: Option<String>,
    /// The names of the kit's programs and tools, no more and no fewer.
    pub kit_names: Option<Vec<String>>,
    /// The shapes of the adapter's tokens.
    pub token_shapes: Option<Vec<crate::shapes::TokenShape>>,
    /// How long, in whole seconds from the end of a write's call, a write
    /// of the site may still land or stay out of its reads. None where the
    /// adapter does not say: a reader then takes
    /// [`crate::shapes::SETTLE_SECONDS_MOST`].
    pub settle_seconds: Option<u64>,
}

/// A tool: a run of the plugin's image the chats it names may call. 1.x
/// alone: the 2.2 table has no `tools` field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    pub id: String,
    pub about: String,
    /// The schema of a call's arguments, as [`params::rules`] took it.
    pub params: Value,
    /// A call's seconds.
    pub timeout: u64,
    pub chats: Vec<String>,
}

/// The fields of manifest version 1, which the 2.2 table no longer carries
/// and which this reader therefore never sets: each is refused as an unknown
/// field before anything is read from it.
///
/// They stay because the gate still reads them. `tehas plugin call` went
/// with the 1.x run path (#3312); taking the needs graph out is the
/// contract step that follows this reader (R9), not a part of it. Nothing
/// can reach these fields: a manifest that names one of them is refused for
/// naming it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct V1 {
    pub license: Option<String>,
    pub kit: bool,
    pub view: Option<String>,
    pub tools: Vec<Tool>,
    /// The plugins it needed, and what it wanted from each.
    pub needs: Vec<Need>,
}

/// The embedded fields of an annex plugin's manifest, read under its annex
/// by [`read_embedded`] (std4 §4): what the manifest says it was built
/// from, shape checked and carried, never trusted. The standard is clear
/// (§11): the host derives no standing from these; the vouching party's
/// vouched set and the package path decide that.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Embedded {
    /// The immutable id of the repository, as the manifest states it.
    pub repo_id: Option<String>,
    /// The commit, 40 lowercase hex digits, as the manifest states it.
    pub commit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub name: String,
    pub label: String,
    /// The spec revision it was built against, such as `2.0.0-r8`. An
    /// erratum is never a revision of its own: `2.0.0-r8` is revision 8 with
    /// its errata, and a change to an interface is a whole revision
    /// (spec 2.2 :416, #3381).
    pub spec: String,
    /// The plugin's own version line, when it names one.
    pub version: Option<Version>,
    /// The parts it needs: the fixed parts in the order of [`PARTS`],
    /// then the annexes, by name, sorted.
    pub requires: Vec<Required>,
    pub kind: Kind,
    pub runtime: Runtime,
    /// The asks as the manifest words them. A manifest asks, and is granted
    /// nothing by asking.
    pub asks: Vec<String>,
    pub driver: Option<String>,
    /// A run's seconds, with a driver.
    pub timeout: Option<u64>,
    pub actions: Vec<Action>,
    pub views: Vec<View>,
    pub groups: Vec<Group>,
    /// The skill files, each a path under `skills/`; one named by its
    /// folder is here as its [`SKILL_FILE`]. A skill's about and its
    /// chats are in the file's own frontmatter (#3371), read by
    /// tehas-core's `plugin::skill::read`.
    pub skills: Vec<String>,
    pub hooks: Vec<Hook>,
    pub wasm: Vec<Module>,
    pub view_wasm: Vec<Module>,
    pub vendor: Vec<Vendor>,
    pub solid: Option<String>,
    pub origins: Vec<Origin>,
    pub adapter: Option<Adapter>,
    /// What 2.2 no longer has, and so what no manifest can fill. See [`V1`].
    pub v1: V1,
}

/// The reasons are collected, so a plugin's author reads them all at once.
struct Refusals(Vec<String>);

impl Refusals {
    fn say(&mut self, why: impl Into<String>) {
        self.0.push(why.into());
    }
}

/// One line of 1 to `max` characters, no control character.
fn line(v: &Value, field: &str, max: usize, out: &mut Refusals) -> Option<String> {
    let Some(s) = v.as_str() else {
        out.say(format!("{field}: expected a string"));
        return None;
    };
    let control = s
        .chars()
        .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}');
    if control {
        out.say(format!("{field}: a control character or a line break"));
        return None;
    }
    if !(1..=max).contains(&s.chars().count()) {
        out.say(format!("{field}: expected 1 to {max} characters"));
        return None;
    }
    Some(s.to_string())
}

/// Whole seconds within `bounds`. A float is not whole seconds here:
/// `as_u64` reads only what the JSON holds as a whole number, so a float
/// is refused, not even a whole one, as the reader has always done.
fn seconds(v: &Value, field: &str, bounds: (u64, u64), out: &mut Refusals) -> Option<u64> {
    match v.as_u64() {
        Some(n) if (bounds.0..=bounds.1).contains(&n) => Some(n),
        _ => {
            out.say(format!(
                "{field} {}: out of the table's bounds, {} to {} whole seconds",
                json_shown(v.to_string()),
                bounds.0,
                bounds.1
            ));
            None
        }
    }
}

/// The keys of an object that are not `known`, each said.
fn closed(m: &Map<String, Value>, known: &[&str], field: &str, out: &mut Refusals) {
    for key in m.keys().filter(|k| !known.contains(&k.as_str())) {
        out.say(format!(
            "{field}{}: no field of manifest version 2",
            shown(key, is_key(key))
        ));
    }
}

/// The value of a required key, said when it has none.
fn need<'a>(
    m: &'a Map<String, Value>,
    key: &str,
    at: &str,
    out: &mut Refusals,
) -> Option<&'a Value> {
    let v = m.get(key);
    if v.is_none() {
        out.say(format!("{at}.{key} is missing"));
    }
    v
}

/// One part of a path: letters, digits and `._-`, and not `.` or `..`.
fn is_part(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// Parts joined by `/`, none empty.
fn is_parts(s: &str) -> bool {
    !s.is_empty() && s.split('/').all(is_part)
}

/// A path under `prefix`, of parts [`is_part`] accepts. `folder` is whether
/// the last part may be a folder named with its trailing slash, which is how
/// the registry writes a module's source.
fn path(s: &str, prefix: &str, folder: bool) -> bool {
    if s.len() > PATH_MAX {
        return false;
    }
    let Some(rest) = s.strip_prefix(prefix) else {
        return false;
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if !folder && s.ends_with('/') {
        return false;
    }
    is_parts(rest)
}

/// A path to a file under `prefix`, with why it is not one.
fn file_path(v: &Value, field: &str, prefix: &str, out: &mut Refusals) -> Option<String> {
    let Some(s) = v.as_str() else {
        out.say(format!("{field}: expected a path"));
        return None;
    };
    if path(s, prefix, false) {
        return Some(s.to_string());
    }
    out.say(format!(
        "{field} {}: expected a file under {prefix}, of letters, digits and ._-, with no . or .. and no trailing /", json_shown(v.to_string())
    ));
    None
}

/// A path to a file or a folder under `prefix`, with why it is not one.
fn folder_path(v: &Value, field: &str, prefix: &str, out: &mut Refusals) -> Option<String> {
    let Some(s) = v.as_str() else {
        out.say(format!("{field}: expected a path"));
        return None;
    };
    if path(s, prefix, true) {
        return Some(s.to_string());
    }
    out.say(format!(
        "{field} {}: expected a file or a folder under {prefix}, of letters, digits and ._-, with no . or ..", json_shown(v.to_string())
    ));
    None
}

/// The page end of a view's entry: the last name ends `.html` with
/// something beyond the extension. It runs only after [`file_path`], so
/// an entry that is not a file under the prefix is refused once, and a
/// script entry once more by this rule alone.
fn view_page(s: String, field: &str, out: &mut Refusals) -> Option<String> {
    let page = s.rsplit('/').next().is_some_and(|f| {
        f.strip_suffix(".html")
            .is_some_and(|stem| stem.chars().any(|c| c != '.'))
    });
    if page {
        return Some(s);
    }
    out.say(format!(
        "{field} {}: expected an HTML page under dist/view/, a .html file the host frames",
        shown(&s, false)
    ));
    None
}

/// A skill's file: the `SKILL.md` of the folder `skills/<name>` that std5
/// names a skill by, or a `.md` under `skills/`. Its id is its folder.
fn skill_path(v: &Value, field: &str, out: &mut Refusals) -> Option<String> {
    let s = file_path(v, field, "skills/", out)?;
    if s.rsplit('/')
        .next()
        .is_some_and(|f| f.len() > 3 && f.ends_with(".md"))
    {
        return Some(s);
    }
    if s.strip_prefix("skills/").is_some_and(is_skill_id) {
        return Some(format!("{s}/{SKILL_FILE}"));
    }
    out.say(format!(
        "{field} {}: expected a skill's folder, skills/<name>, or a .md file under skills/",
        json_shown(v.to_string())
    ));
    None
}

/// The id a skill's path names: the folder of `skills/<id>/<file>.md`.
/// A skill is asked and granted as `skill:<id>`.
pub fn skill_id(path: &str) -> Option<&str> {
    path.rsplit('/').nth(1)
}

/// `<major>.<minor>.<patch>-r<revision>`, each of digits. The grammar is the
/// table's (#3381): an erratum, whose number is dotted, is never a `spec`,
/// because an erratum changes no interface and a change to an interface is a
/// whole revision. So `2.0.0-r8.1` is refused, not read as revision 8.
fn is_spec(s: &str) -> bool {
    let Some((numbers, revision)) = s.split_once("-r") else {
        return false;
    };
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    digits(revision) && numbers.split('.').count() == 3 && numbers.split('.').all(digits)
}

/// `count` whole numbers joined by dots, each of 1 to [`DIGITS_MAX`] digits
/// with no leading zero: a version (#4145) is written one way only, so a
/// tag and the manifest compare as text.
pub(crate) fn numbers(s: &str, count: usize) -> Option<Vec<u32>> {
    let parts: Vec<&str> = s.split('.').collect();
    if parts.len() != count {
        return None;
    }
    parts
        .iter()
        .map(|p| {
            let whole = p.len() <= DIGITS_MAX
                && p.bytes().all(|b| b.is_ascii_digit())
                && (p.len() == 1 || !p.starts_with('0'));
            whole.then(|| p.parse().ok()).flatten()
        })
        .collect()
}

/// What [`numbers`] holds each number to, in a refusal's words.
fn numbers_rule() -> String {
    format!("each a whole number of at most {DIGITS_MAX} digits and no leading zero")
}

/// The annex name grammar (plugin standard std4, §11): 1 to 64 characters
/// of lowercase letters, digits and single hyphens, a letter first and no
/// hyphen last. The word [`ANNEX`] is reserved and names no annex. The
/// factory holds no list of annexes to check a name against: whether an
/// annex of a name is on the host is answered where the need runs, in
/// industry (#4479). The vetted module reads the annex names of industry's
/// vouched set with it, so the two hold one grammar.
pub fn is_annex_name(word: &str) -> bool {
    word != ANNEX
        && word.len() <= ANNEX_NAME_MAX
        && word.starts_with(|c: char| c.is_ascii_lowercase())
        && !word.ends_with('-')
        && !word.contains("--")
        && word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `word` names a chat host a skill may go to: one of [`CHATS`]
/// or the name of an annex, by [`is_annex_name`] (#4479), never
/// [`GONE_CHAT`]. Whether an annex of that name is on the host is what the
/// chat host asks, not this.
pub fn is_chat(word: &str) -> bool {
    word != GONE_CHAT && (CHATS.contains(&word) || is_annex_name(word))
}

/// `top` or `bottom`, an area of industry's shell (tehas-industry#2227).
fn area(s: &str) -> Option<Area> {
    match s {
        "top" => Some(Area::Top),
        "bottom" => Some(Area::Bottom),
        _ => None,
    }
}

/// The rule of 10.1's vetting an origin breaks, or None for an exact origin:
/// https, a lowercase A-label host, and nothing else (5.1). The first rule
/// broken is named, reading the URL from its scheme to its end.
pub fn origin_fault(s: &str) -> Option<&'static str> {
    let Some(rest) = s.strip_prefix("https://") else {
        return Some("not https");
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    match tail.chars().next() {
        Some('/') => return Some("a path"),
        Some('?') => return Some("a query"),
        Some('#') => return Some("a fragment"),
        _ => {}
    }
    if host.contains('@') {
        return Some("user information");
    }
    // An address literal is not a name: it has no label for a pattern to
    // match, and a person approves a name, not a number. A WHATWG parser
    // reads a host whose last label is a number as IPv4, so `0x7f.1` is one.
    if host.starts_with('[') || ends_in_a_number(host) {
        return Some("an IP literal");
    }
    if host.split(':').next().is_some_and(str::is_empty) {
        return Some("no host");
    }
    if host.contains(':') {
        return Some("a port");
    }
    if host.ends_with('.') {
        return Some("a trailing dot");
    }
    let a_label = |label: &str| {
        let b = label.as_bytes();
        !b.is_empty()
            && b.len() <= 63
            && b[0].is_ascii_lowercase()
            && b[b.len() - 1].is_ascii_alphanumeric()
            && b.iter()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
    };
    (!host.split('.').all(a_label)).then_some("not a lowercase A-label")
}

/// Whether a WHATWG parser reads `host` as IPv4: its last label, after one
/// trailing dot, is all digits, or `0x` or `0X` and hex digits or nothing.
fn ends_in_a_number(host: &str) -> bool {
    let name = host.split(':').next().unwrap_or(host);
    let name = name.strip_suffix('.').unwrap_or(name);
    let last = name.rsplit('.').next().unwrap_or(name);
    let hex = last
        .strip_prefix("0x")
        .or_else(|| last.strip_prefix("0X"))
        .is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
    hex || (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()))
}

/// A sha256, lower case, as part 3 writes one.
fn is_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A whole `major.minor.patch`, with the pre-release and build parts a
/// version may carry. Part 3 pins a version so a fetch is one thing.
fn is_version(s: &str) -> bool {
    if s.is_empty() || s.len() > VERSION_MAX {
        return false;
    }
    let (rest, build) = match s.split_once('+') {
        Some((rest, build)) => (rest, Some(build)),
        None => (s, None),
    };
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    // What stands after the numbers goes into an address as it is.
    let tail = |t: &str| {
        !t.is_empty()
            && t.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    };
    if ![pre, build].into_iter().flatten().all(tail) {
        return false;
    }
    let numbers: Vec<&str> = core.split('.').collect();
    numbers.len() == 3
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A library's upstream, part 3 :487-492's two forms and nothing else:
/// `npm:<name>@<version>` with an exact version, or
/// `git:<host>/<owner>/<repo>@<commit>` with a whole commit. A range, a tag,
/// a branch or a URL is refused, because the host builds the fetch URL from
/// the form and never from a manifest's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Upstream {
    /// `npm:<name>@<version>`: a tarball of the public npm registry, by
    /// name and exact version. `name` is the package name, scope included.
    Npm { name: String, version: String },
    /// `git:<host>/<owner>/<repo>@<commit>`: a whole commit on a host the
    /// release names. The parts are as written; the fetch holds `host` to
    /// the release's list.
    Git {
        host: String,
        owner: String,
        repo: String,
        commit: String,
    },
}

/// The two forms of [`Upstream`], read apart; None when the text is
/// neither. The host builds every fetch URL from these parts, never from
/// the manifest's text.
pub fn upstream(s: &str) -> Option<Upstream> {
    if let Some(rest) = s.strip_prefix("npm:") {
        let (name, version) = rest.rsplit_once('@')?;
        // `<name>`, or `@<scope>/<name>`, and no part a lone dot or a double
        // dot: the registry would read the address as another package's.
        let part = |p: &str| {
            !matches!(p, "" | "." | "..")
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        let named = match name.strip_prefix('@') {
            Some(scoped) => scoped
                .split_once('/')
                .is_some_and(|(scope, name)| part(scope) && part(name)),
            None => part(name),
        };
        if !named || !is_version(version) {
            return None;
        }
        return Some(Upstream::Npm {
            name: name.to_string(),
            version: version.to_string(),
        });
    }
    let rest = s.strip_prefix("git:")?;
    let (path, commit) = rest.rsplit_once('@')?;
    let parts: Vec<&str> = path.split('/').collect();
    let Ok([host, owner, repo]) = <[&str; 3]>::try_from(parts.as_slice()) else {
        return None;
    };
    let holds = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    // A lone dot and a double dot are no owner and no name: refused at
    // the reading, before any address is filled with them
    // (tehas-app/tehas-factory#5087).
    let dots = |p: &str| !matches!(p, "." | "..");
    let commit_holds = commit.len() == 40
        && commit
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase());
    if !commit_holds || !holds(host) || !holds(owner) || !holds(repo) || !dots(owner) || !dots(repo)
    {
        return None;
    }
    Some(Upstream::Git {
        host: host.to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        commit: commit.to_string(),
    })
}

/// Whether `s` is one of the two forms of [`Upstream`].
fn is_upstream(s: &str) -> bool {
    upstream(s).is_some()
}

/// The address one file of an upstream is read at, built only from the
/// parsed form: the public npm registry for a tarball, and the named git
/// host's own file line, of the file `hosts` reads, for a commit. Part 3:
/// the host builds the fetch URL from the form, never from text in the
/// manifest. `file` is the file's name as the manifest's vendor lists it.
/// Err: the file's name is not a plain path, which vetting of `dist/`
/// refuses too, or the host names no address to build.
pub fn upstream_url(
    u: &Upstream,
    file: &str,
    hosts: &super::hosts::Hosts,
) -> Result<String, String> {
    let plain = !file.is_empty()
        && !file.starts_with('/')
        && file
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
        && file.split('/').all(|p| !matches!(p, "" | "." | ".."));
    if !plain {
        return Err(format!("not a file name: {}", shown(file, false)));
    }
    match u {
        Upstream::Npm { name, version } => {
            let bare = name.strip_prefix('@').unwrap_or(name);
            let base = bare.rsplit('/').next().unwrap_or(bare);
            Ok(format!(
                "https://registry.npmjs.org/{name}/-/{base}-{version}.tgz#{file}"
            ))
        }
        Upstream::Git {
            host,
            owner,
            repo,
            commit,
        } => {
            // The address is the named host's own file line, filled from
            // the parsed parts alone. A host the file does not name has
            // no address to build, and vetting of `dist/` refuses the
            // library before anything asks.
            hosts
                .file_url(host, owner, repo, commit, file)
                .ok_or_else(|| format!("no address to build for the host {}", shown(host, true)))
        }
    }
}

/// The world id of the adapter, 10.1 :1339: a scheme, a local name and a
/// version after the `@`. The id is composed from these parts and read
/// apart by them, never compared to one string, so no fragment of a world
/// id is ever written as a whole.
const WORLD_SCHEME: &str = "tehas:";
const WORLD_LOCAL: &str = "adapter";

/// `tehas:adapter@<major>.<minor>.<patch>`, the world 10.1 :1339 names.
fn is_world(s: &str) -> bool {
    match s.split_once('@') {
        Some((name, version)) => {
            name == format!("{WORLD_SCHEME}{WORLD_LOCAL}") && is_version(version)
        }
        None => false,
    }
}

/// The adapter world at a version: what a manifest's `adapter.world`
/// names, and the package the world's WIT declares (`cargo xtask
/// adapter-wit`).
pub fn adapter_world(version: &str) -> String {
    format!("{WORLD_SCHEME}{WORLD_LOCAL}@{version}")
}

/// The adapter world at a version, for the tests of the read.
#[cfg(test)]
fn world(version: &str) -> String {
    adapter_world(version)
}

/// A realm's, a port's or a module's name: a letter, then letters, digits
/// and dashes. The examples 10.1 :1341-1343 give are of this shape.
fn is_word(s: &str) -> bool {
    let Some(first) = s.chars().next() else {
        return false;
    };
    s.len() <= WORD_MAX
        && first.is_ascii_lowercase()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `hook:<when>:<event>`, as the table :427 words it. The words of `<when>`
/// and `<event>` are part 5's list of points, which this reader does not
/// hold, so the shape is checked here and a point the host has no policy for
/// is refused where it would run.
fn is_hook_at(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("hook:") else {
        return false;
    };
    let parts: Vec<&str> = rest.splitn(2, ':').collect();
    parts.len() == 2
        && parts[0]
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !parts[0].is_empty()
        && parts[1]
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".-_".contains(&b))
        && !parts[1].is_empty()
}

/// `none`, or `bounded(<bytes>)`: the standard's bounded (§6) with this
/// host's byte count on it (5.1 :849-852).
fn body(s: &str) -> Option<Body> {
    match s {
        "none" => Some(Body::None),
        _ => {
            let rest = s.strip_prefix("bounded(")?.strip_suffix(')')?;
            (!rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
                .then(|| rest.parse().ok())
                .flatten()
                .map(Body::Bounded)
        }
    }
}

/// Read a manifest of the plugin `name`, the name TEHAS_PLUGINS gives it.
/// An embedded annex plugin's fields, `requires.annex`, `repo_id` and
/// `commit`, belong inside an annex package alone, and this read refuses a
/// manifest that names them (std4 §4, §11): only [`read_embedded`] opens
/// them, and its caller is the package reader.
pub fn read(bytes: &[u8], name: &str) -> Result<Manifest, Vec<String>> {
    read_at(bytes, name, None).map(|(m, _)| m)
}

/// Read the manifest of an embedded annex plugin of the plugin `name`,
/// under the annex `annex` at the release version `release`: the same
/// reader, with the embedded fields open (std4 §4). The caller is the
/// package reader, the one who checked the annex package against the
/// annex's release key and read the plugin from its own root in the
/// vouched package (std4 §11); this read gives that standing, it does not
/// take it from the manifest.
///
/// `requires.annex` is required under the annex: the annex release rides
/// in no other field (std4 §11). The claim is accepted only as a map with
/// exactly one key, the name `annex` itself, to a string equal to
/// `release`: zero keys, two, a key off the annex name grammar or naming
/// another annex or naming a fixed part, a value that is no string or off
/// the `<major>.<minor>` grammar, and a version unequal to the annex
/// release are all refused, each with its own reason. A `version`, when
/// the manifest gives one, is refused unless its major and minor are the
/// release's: the plugin has no version line of its own. `release` is held to
/// that grammar and `annex` to the annex name grammar as caller input:
/// off either, the read fails closed. `repo_id` and `commit` are shape
/// checked (`commit`: 40 lowercase hex digits) and carried in the returned
/// [`Embedded`], never trusted.
pub fn read_embedded(
    bytes: &[u8],
    name: &str,
    annex: &str,
    release: &str,
) -> Result<(Manifest, Embedded), Vec<String>> {
    read_at(bytes, name, Some((annex, release)))
}

/// The read, plain (`under` none) or under an annex: `under` names the
/// annex the manifest sits in and that annex's release version.
fn read_at(
    bytes: &[u8],
    name: &str,
    under: Option<(&str, &str)>,
) -> Result<(Manifest, Embedded), Vec<String>> {
    if bytes.len() > BYTES_MAX {
        return Err(vec![format!("the manifest is over {BYTES_MAX} bytes")]);
    }
    // The bytes first read as a value: a key given twice keeps its last
    // one, as a JSON reader has always done, which a derive over the
    // bytes would refuse. Any failure to parse is said with the
    // parser's own reason; a top that parses but is no object is the
    // other words, said below.
    let value: Value = match serde_json::from_slice(bytes) {
        Ok(v) => v,
        Err(e) => return Err(vec![format!("the manifest is not JSON: {e}")]),
    };
    let Some(m) = value.as_object() else {
        return Err(vec!["the manifest is not a JSON object".to_string()]);
    };
    let mut out = Refusals(Vec::new());
    for key in m.keys() {
        let known = FIELDS.contains(&key.as_str())
            || under.is_some() && EMBEDDED_FIELDS.contains(&key.as_str());
        if !known {
            out.say(format!(
                "{}: no field of manifest version 2",
                shown(key, is_key(key))
            ));
        }
    }
    for field in REQUIRED.iter().filter(|f| !m.contains_key(**f)) {
        out.say(format!("{field}: required and missing"));
    }
    let field = |key: &str| m.get(key);

    // The major is refused, never upgraded: a manifest of another major is
    // read by the tehas that knows it. The reason names the major so a
    // plugin's author can see which one the host reads.
    if let Some(v) = field("plugin") {
        if v.as_u64() != Some(2) {
            out.say(format!(
                "plugin is {}: this tehas reads manifest version 2",
                json_shown(v.to_string())
            ));
        }
    }
    let spec = match field("spec") {
        None => None,
        Some(v) if v.as_str().is_some_and(is_spec) => Some(v.as_str().unwrap().to_string()),
        Some(v) => {
            out.say(format!(
                "spec {}: not <major>.<minor>.<patch>-r<revision>",
                json_shown(v.to_string())
            ));
            None
        }
    };
    let kind = match field("kind") {
        None => Kind::Plugin,
        Some(Value::String(k)) if k == "plugin" => Kind::Plugin,
        Some(Value::String(k)) if k == "adapter" => Kind::Adapter,
        Some(v) => {
            out.say(format!(
                "kind {}: the table admits plugin or adapter",
                json_shown(v.to_string())
            ));
            Kind::Plugin
        }
    };
    let runtime = match field("runtime") {
        None => Runtime::StarlingMonkey,
        Some(Value::String(r)) if r == "starlingmonkey" => Runtime::StarlingMonkey,
        Some(Value::String(r)) if r == "component" => Runtime::Component,
        Some(v) => {
            out.say(format!(
                "runtime {}: the table admits starlingmonkey or component",
                json_shown(v.to_string())
            ));
            Runtime::StarlingMonkey
        }
    };
    let got_name = field("name").and_then(|v| match v.as_str() {
        Some(s) if is_name(s) && s == name => Some(s.to_string()),
        Some(s) if is_name(s) => {
            out.say(format!(
                "name is {}, and TEHAS_PLUGINS names it {name}",
                shown(s, true)
            ));
            None
        }
        _ => {
            out.say("name: expected 1 to 12 characters of a-z and 0-9, a letter first");
            None
        }
    });
    // The table says only "text", so the bound of a label is the reader's,
    // and the schema says it.
    let got_label = field("label").and_then(|v| line(v, "label", LABEL_MAX, &mut out));
    let version = field("version").and_then(|v| {
        let got = v.as_str().and_then(|s| numbers(s, 3));
        if got.is_none() {
            out.say(format!(
                "version {}: not <major>.<minor>.<patch>, {}",
                json_shown(v.to_string()),
                numbers_rule()
            ));
        }
        got.map(|n| Version {
            major: n[0],
            minor: n[1],
            patch: n[2],
        })
    });
    // The read under an annex takes the annex it reads for by name, as the
    // package reader found it, and that annex's release. Both are caller
    // input and both fail closed: a name off the grammar names no annex, a
    // fixed part is never one, and a release off the schema's
    // `<major>.<minor>` answers nothing a claim could be compared to.
    if let Some((annex, release)) = under {
        let named = shown(annex, is_annex_name(annex));
        if !is_annex_name(annex) {
            out.say(format!("read under {named}: not an annex name"));
        } else if PARTS.contains(&annex) {
            out.say(format!(
                "read under {named}: {named} is a part, not an annex"
            ));
        }
        match numbers(release, 2) {
            None => out.say(format!(
                "read under {named} at {}: not a release version, <major>.<minor>, {}",
                shown(release, false),
                numbers_rule()
            )),
            // #4479: the plugin has no version line of its own.
            Some(r) => {
                if let (Some(v), Some(got)) = (&version, field("version")) {
                    if [v.major, v.minor] != r[..] {
                        out.say(format!(
                            "version {}: not the annex release {}",
                            json_shown(got.to_string()),
                            shown(release, true)
                        ));
                    }
                }
            }
        }
    }
    // #4145: the parts a plugin needs, read in the order of PARTS and then
    // of the annex names. A part tehas cannot name is refused, so a need is
    // never passed over. #4479: an annex is named, not listed: the factory
    // holds no list of annexes, so a name is held to the grammar and its
    // annex is checked where the need runs, in industry. #4495: the object
    // is capped by a count again, as it was while the parts were closed.
    let mut requires: Vec<Required> = Vec::new();
    match field("requires").map(|v| v.as_object()) {
        None => {}
        Some(None) => out.say("requires: expected an object of part to <major>.<minor>"),
        Some(Some(o)) => {
            if o.is_empty() {
                out.say("requires: names no part, so it is left out");
            }
            if o.len() > REQUIRES_KEYS_MAX {
                out.say(format!(
                    "requires: at most {REQUIRES_KEYS_MAX} keys: the parts it needs, one annex need, and the annex claim"
                ));
            }
            // Under an annex the reserved word is the claim's key, checked
            // as the claim below; read plain it is refused as a part name.
            for part in o
                .keys()
                .filter(|k| !(under.is_some() && *k == ANNEX))
                .filter(|k| !PARTS.contains(&k.as_str()) && !is_annex_name(k))
            {
                out.say(if part == ANNEX {
                    format!(
                        "requires.{}: not a part tehas knows: the word {ANNEX} is reserved for an embedded plugin's annex claim",
                        shown(part, is_key(part))
                    )
                } else {
                    format!(
                        "requires.{}: not a part tehas knows: tehas, industry or an annex name",
                        shown(part, is_key(part))
                    )
                });
            }
            let parts: Vec<String> = PARTS
                .iter()
                .map(|p| p.to_string())
                .chain(
                    o.keys()
                        .filter(|k| !PARTS.contains(&k.as_str()) && is_annex_name(k))
                        .cloned(),
                )
                .collect();
            for part in parts {
                let Some(v) = o.get(&part) else {
                    continue;
                };
                match v.as_str().and_then(|s| numbers(s, 2)) {
                    Some(n) => requires.push(Required {
                        part,
                        major: n[0],
                        minor: n[1],
                    }),
                    None => out.say(format!(
                        "requires.{} {}: not <major>.<minor>, {}",
                        shown(&part, true),
                        json_shown(v.to_string()),
                        numbers_rule()
                    )),
                }
            }
            // std4 §11: an embedded plugin names its annex and the annex
            // release as a claim, one key to one string. A fixed part is
            // never an annex, to the key or to the reader, and the value is
            // held to the grammar the schema writes before any comparison:
            // two equal words off it are refused, not believed. It is the
            // shape that is checked here: standing follows the vouch,
            // never this.
            if let Some((annex, release)) = under {
                if let Some(claim) = o.get(ANNEX) {
                    match claim.as_object() {
                        None => out.say(format!(
                            "requires.{ANNEX}: expected one key, {}, to the release version",
                            shown(annex, is_annex_name(annex))
                        )),
                        Some(keys) => {
                            if keys.len() != 1 {
                                out.say(format!(
                                    "requires.{ANNEX}: expected exactly one key, {}, and there are {}",
                                    shown(annex, is_annex_name(annex)),
                                    keys.len()
                                ));
                            }
                            for (key, v) in keys {
                                let k = shown(key, is_annex_name(key));
                                if !is_annex_name(key) {
                                    out.say(format!("requires.{ANNEX}.{k}: not an annex name"));
                                } else if PARTS.contains(&key.as_str()) {
                                    out.say(format!(
                                        "requires.{ANNEX}.{k}: a fixed part names no annex"
                                    ));
                                } else if key != annex {
                                    out.say(format!(
                                        "requires.{ANNEX}.{k}: the plugin is read under the annex {}",
                                        shown(annex, is_annex_name(annex))
                                    ));
                                }
                                match v.as_str() {
                                    None => out.say(format!(
                                        "requires.{ANNEX}.{k}: expected the release version, a string"
                                    )),
                                    Some(s) if numbers(s, 2).is_none() => out.say(format!(
                                        "requires.{ANNEX}.{k}: not a release version, <major>.<minor>, {}",
                                        numbers_rule()
                                    )),
                                    Some(s) if s != release => out.say(format!(
                                        "requires.{ANNEX}.{k} {}: not the annex release {}", json_shown(v.to_string()),
                                        shown(release, numbers(release, 2).is_some())
                                    )),
                                    Some(_) => {}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // std4 §11: a manifest inside an annex package carries the claim, so
    // the read under an annex wants one: the annex release rides in no
    // other field, and a manifest that names none states nothing it could
    // be checked against. The shape of the claim, when it is there, is
    // said above.
    if under.is_some()
        && !field("requires")
            .and_then(Value::as_object)
            .is_some_and(|o| o.contains_key(ANNEX))
    {
        out.say(format!(
            "requires.{ANNEX}: missing: an embedded plugin names its annex release in its manifest"
        ));
    }
    // The embedded fields, opened by the read under an annex alone: shape
    // checked and carried as the manifest states them, never trusted
    // (std4 §4). Read plain they were refused above as unknown fields.
    let mut embedded = Embedded::default();
    if under.is_some() {
        embedded.repo_id = field("repo_id").and_then(|v| line(v, "repo_id", REPO_ID_MAX, &mut out));
        // The commit an embedded plugin claims it was built from: 40
        // lowercase hex digits (std4 §4). Shape only: what it was built
        // from is decided by the vouched set, not by this string.
        if let Some(v) = field("commit") {
            let hex = |b: u8| b.is_ascii_hexdigit() && !b.is_ascii_uppercase();
            let holds = v
                .as_str()
                .is_some_and(|s| s.len() == 40 && s.bytes().all(hex));
            if holds {
                embedded.commit = v.as_str().map(str::to_string);
            } else {
                out.say(format!(
                    "commit {}: expected 40 lowercase hex digits",
                    json_shown(v.to_string())
                ));
            }
        }
    }

    let mut asks: Vec<String> = Vec::new();
    match field("asks").map(|v| v.as_array()) {
        None => {}
        Some(None) => out.say("asks: the table wants an array of strings"),
        Some(Some(list)) => {
            if list.len() > ASKS_MAX {
                out.say(format!("asks: at most {ASKS_MAX}"));
            }
            for v in list {
                let Some(word) = v.as_str() else {
                    out.say("asks: the table wants an array of strings");
                    continue;
                };
                if asks.iter().any(|a| a == word) {
                    out.say(format!("asks: {} is asked twice", shown(word, true)));
                    continue;
                }
                match grant::check(word) {
                    Ok(()) => asks.push(word.to_string()),
                    Err(why) => {
                        out.say(format!("asks: {}: {why}", shown(word, is_ask_shape(word))))
                    }
                }
            }
        }
    }

    schedules(&asks, &mut out);

    let driver = field("driver").and_then(|v| file_path(v, "driver", "dist/", &mut out));
    let timeout = field("timeout").and_then(|v| seconds(v, "timeout", TIMEOUT, &mut out));
    // The table gives timeout "with a driver" and driver "with a driver":
    // each names the other, so one without the other is a manifest that
    // means something it cannot say. Only an absent key is missing: a key
    // that is there and refused has been said by its own rule already, and
    // calling it missing too misleads the author.
    if driver.is_some() && !m.contains_key("timeout") {
        out.say("timeout is missing: a driver runs, and a run has seconds");
    } else if timeout.is_some() && !m.contains_key("driver") {
        out.say("driver is missing: only a run has seconds to give");
    }

    let actions = field("actions")
        .map(|v| actions(v, &asks, &mut out))
        .unwrap_or_default();
    let groups = field("groups")
        .map(|v| groups(v, &mut out))
        .unwrap_or_default();
    let views = field("views")
        .map(|v| views(v, &groups, &asks, &mut out))
        .unwrap_or_default();
    let skills = field("skills")
        .map(|v| skills(v, &asks, &mut out))
        .unwrap_or_default();
    let hooks = field("hooks")
        .map(|v| hooks(v, &asks, &mut out))
        .unwrap_or_default();
    let wasm = field("wasm")
        .map(|v| modules(v, "wasm", "dist/wasm/", &mut out))
        .unwrap_or_default();
    let view_wasm = field("view_wasm")
        .map(|v| modules(v, "view_wasm", "dist/view/wasm/", &mut out))
        .unwrap_or_default();
    let vendor = field("vendor")
        .map(|v| vendor(v, &mut out))
        .unwrap_or_default();
    let solid = field("solid").and_then(|v| line(v, "solid", SOLID_MAX, &mut out));
    let origins = field("origins")
        .map(|v| origins(v, &mut out))
        .unwrap_or_default();
    let adapter = field("adapter").and_then(|v| adapter(v, &mut out));

    if solid.is_some() && views.is_empty() {
        out.say("solid: a solid-js version is for a compiled view, and there is none");
    }
    if !groups.is_empty() && views.is_empty() && kind == Kind::Plugin {
        out.say("groups: a group holds views, and there are none");
    }
    // Part 10.1: the block is an adapter's, and an adapter has no driver
    // entry, view, skill, hook, gate, tool or schedule (:1299). It keeps its
    // modules, its origins and, alone, the http ask.
    let with_driver = [
        ("driver", !driver.is_none()),
        ("views", !views.is_empty()),
        ("groups", !groups.is_empty()),
        ("actions", !actions.is_empty()),
        ("skills", !skills.is_empty()),
        ("hooks", !hooks.is_empty()),
        ("solid", solid.is_some()),
        ("view_wasm", !view_wasm.is_empty()),
    ];
    match (kind, adapter.is_some()) {
        (Kind::Adapter, false) => out.say("adapter is missing: kind adapter is part 10's adapter"),
        (Kind::Plugin, true) => out.say("adapter: the block is an adapter's, and this is a plugin"),
        (Kind::Adapter, true) => {
            for (name, there) in with_driver {
                if there {
                    out.say(format!("{name}: an adapter has no {name}"));
                }
            }
        }
        (Kind::Plugin, false) => {
            if runtime == Runtime::Component {
                out.say("runtime component: it is an adapter's runtime, and this is a plugin");
            }
            if asks.iter().any(|a| a == "http") {
                out.say("asks: http: only an adapter reaches the network");
            }
        }
    }
    // The git root reaches one of the origins the manifest already
    // names: no new door through a word in a block. The pages of the
    // reach are held to the same rule: a page is the entry's, so its
    // host is one of the manifest's own (H21), and a build cannot
    // carry a person, with their consent, to another site.
    if let Some(a) = &adapter {
        if let Some(g) = &a.git_root {
            let host = git_host(g).expect("the git root of a host");
            if !origins.iter().any(|o| {
                o.url
                    .strip_prefix("https://")
                    .is_some_and(|u| u.split('/').next().unwrap_or(u).eq_ignore_ascii_case(host))
            }) {
                out.say("adapter.git_root: its host names no origin of the manifest");
            }
        }
        if let Some(r) = &a.reach {
            for row in &r.exact {
                let Some(p) = &row.pages else {
                    continue;
                };
                for page in [
                    p.sign_in.as_ref(),
                    p.new_app.as_ref(),
                    p.new_app_group.as_ref(),
                    p.install.as_ref(),
                    p.app.as_ref(),
                    p.app_group.as_ref(),
                    p.home.as_ref(),
                ]
                .into_iter()
                .flatten()
                {
                    if !origins.iter().any(|o| {
                        o.url.strip_prefix("https://").is_some_and(|u| {
                            u.split('/')
                                .next()
                                .unwrap_or(u)
                                .eq_ignore_ascii_case(&page.origin)
                        })
                    }) {
                        out.say(format!(
                            "adapter.reach: the page of {} names no origin of the manifest",
                            page.origin
                        ));
                    }
                }
            }
        }
    }

    if !out.0.is_empty() {
        return Err(out.0);
    }
    // Every required field was read, or a refusal was said.
    match (got_name, got_label, spec) {
        (Some(name), Some(label), Some(spec)) => Ok((
            Manifest {
                name,
                label,
                spec,
                version,
                requires,
                kind,
                runtime,
                asks,
                driver,
                timeout,
                actions,
                views,
                groups,
                skills,
                hooks,
                wasm,
                view_wasm,
                vendor,
                solid,
                origins,
                adapter,
                v1: V1::default(),
            },
            embedded,
        )),
        _ => Err(vec!["the manifest could not be read".to_string()]),
    }
}

/// Floating 1.6's laws over all of a plugin's schedule asks: one kind
/// (law 13), at most 4 `clock:` words and 24 times a day, and a 1h floor
/// for `every:` with `model`. Each word's grammar is the grant module's.
fn schedules(asks: &[String], out: &mut Refusals) {
    let mut every = Vec::new();
    let mut clocks = Vec::new();
    for word in asks {
        match grant::schedule(word) {
            Some(Schedule::Every(minutes)) => every.push((word, minutes)),
            Some(Schedule::Clock { days, times }) => clocks.push((days, times)),
            None => {}
        }
    }
    if !every.is_empty() && !clocks.is_empty() {
        out.say("asks: every: and clock: together, and a plugin holds one schedule kind");
    }
    if clocks.len() > CLOCK_WORDS_MAX {
        out.say(format!("asks: clock: at most {CLOCK_WORDS_MAX} words"));
    }
    for (d, name) in grant::DAYS.iter().enumerate() {
        let mut times: Vec<u16> = clocks
            .iter()
            .filter(|(days, _)| days & (1 << d) != 0)
            .flat_map(|(_, times)| times.iter().copied())
            .collect();
        times.sort_unstable();
        times.dedup();
        if times.len() > grant::CLOCK_TIMES_MAX {
            out.say(format!(
                "asks: clock: at most {} times a day, and {name} has {}",
                grant::CLOCK_TIMES_MAX,
                times.len()
            ));
            break;
        }
    }
    if asks.iter().any(|a| grant::is_model_budget(a)) {
        for (word, minutes) in every {
            if minutes < 60 {
                out.say(format!(
                    "asks: {}: under the 1h floor of a plugin that asks model",
                    shown(word, true)
                ));
            }
        }
    }
}

/// `actions`: id to `{label, args}` (spec 2.2 :424). Each id is asked as
/// `action:<id>`, which is what makes a press something the host agreed to.
fn actions(v: &Value, asks: &[String], out: &mut Refusals) -> Vec<Action> {
    let Some(m) = v.as_object() else {
        out.say("actions: expected an object of id to {label, args}");
        return Vec::new();
    };
    if m.len() > ACTIONS_MAX {
        out.say(format!("actions: at most {ACTIONS_MAX}"));
    }
    let mut got: Vec<Action> = Vec::new();
    for (id, v) in m {
        let at = format!("actions[{}]", shown(id, is_action_id(id)));
        if !is_action_id(id) {
            out.say(format!("{at}: expected 1 to 16 characters of a-z and -"));
            continue;
        }
        let Some(a) = v.as_object() else {
            out.say(format!("{at}: expected an object"));
            continue;
        };
        closed(a, &["label", "args"], &format!("{at}."), out);
        let Some(label) = a
            .get("label")
            .and_then(|v| line(v, &format!("{at}.label"), LABEL_MAX, out))
        else {
            if !a.contains_key("label") {
                out.say(format!("{at}.label is missing"));
            }
            continue;
        };
        let args = match a.get("args") {
            None => None,
            Some(v) => {
                for w in params::rules(v) {
                    out.say(format!("{at}.args: {w}"));
                }
                Some(v.to_string())
            }
        };
        let ask = format!("action:{id}");
        if !asks.contains(&ask) {
            out.say(format!(
                "{at}: the action {} needs the ask {}",
                shown(id, true),
                shown(&ask, true)
            ));
        }
        got.push(Action {
            id: id.to_string(),
            label,
            args,
        });
    }
    got
}

/// `views`: each `{id, entry, open}` (spec 2.2 :425), placed in industry's
/// navigation by `area`, `group` and `order` (#4145). Each id is asked as
/// `view:<id>`, and a group named is one of `groups`.
fn views(v: &Value, groups: &[Group], asks: &[String], out: &mut Refusals) -> Vec<View> {
    let Some(list) = v.as_array() else {
        out.say("views: expected a list");
        return Vec::new();
    };
    if list.is_empty() || list.len() > VIEWS_MAX {
        out.say(format!("views: expected 1 to {VIEWS_MAX} views"));
    }
    let mut got: Vec<View> = Vec::new();
    for (i, v) in list.iter().enumerate() {
        let at = format!("views[{i}]");
        let Some(o) = v.as_object() else {
            out.say(format!("{at}: expected an object"));
            continue;
        };
        closed(
            o,
            &["id", "entry", "open", "area", "group", "order"],
            &format!("{at}."),
            out,
        );
        let id = need(o, "id", &at, out).and_then(|v| match v.as_str() {
            Some(id) if is_action_id(id) => Some(id.to_string()),
            _ => {
                out.say(format!("{at}.id: expected 1 to 16 characters of a-z and -"));
                None
            }
        });
        let area_ = o.get("area").and_then(|v| {
            let got = v.as_str().and_then(area);
            if got.is_none() {
                out.say(format!("{at}.area: expected top or bottom"));
            }
            got
        });
        let order = o.get("order").and_then(|v| {
            if v.as_u64().is_none() {
                out.say(format!(
                    "{at}.order {}: expected a whole number from 0",
                    json_shown(v.to_string())
                ));
            }
            v.as_u64()
        });
        let group = o.get("group").and_then(|v| {
            let found = v.as_str().and_then(|n| groups.iter().find(|g| g.id == n));
            let Some(g) = found else {
                let said = v
                    .as_str()
                    .map_or_else(|| json_shown(v.to_string()), |n| shown(n, is_action_id(n)));
                out.say(format!(
                    "{at}.group {said}: no group of this plugin's groups"
                ));
                return None;
            };
            if let Some(a) = area_.filter(|a| *a != g.area) {
                out.say(format!(
                    "{at}.area {}: the group {} is in {}",
                    a.word(),
                    shown(&g.id, true),
                    g.area.word()
                ));
            }
            Some(g.id.clone())
        });
        let entry = need(o, "entry", &at, out)
            .and_then(|v| file_path(v, &format!("{at}.entry"), "dist/view/", out))
            .and_then(|s| view_page(s, &format!("{at}.entry"), out));
        let open = need(o, "open", &at, out).and_then(|v| match v.as_str() {
            Some("dock") => Some(Open::Dock),
            Some("page") => Some(Open::Page),
            Some("full") => Some(Open::Full),
            _ => {
                out.say(format!("{at}.open: expected dock, page or full"));
                None
            }
        });
        let (Some(id), Some(entry), Some(open)) = (id, entry, open) else {
            continue;
        };
        if got.iter().any(|g| g.id == id) {
            out.say(format!(
                "{at}: the view {} is there twice",
                shown(&id, true)
            ));
        }
        if let Some(g) = got.iter().find(|g| g.entry == entry) {
            out.say(format!(
                "{at}: the entry {} is the view {}'s too",
                shown(&entry, true),
                shown(&g.id, true)
            ));
        }
        let ask = format!("view:{id}");
        if !asks.contains(&ask) {
            out.say(format!(
                "{at}: the view {} needs the ask {}",
                shown(&id, true),
                shown(&ask, true)
            ));
        }
        got.push(View {
            id,
            entry,
            open,
            area: area_,
            group,
            order,
        });
    }
    got
}

/// `groups`: each `{id, title, area, order}` with an optional parent
/// `group` (#4145). A group and all in it are the plugin's own: a parent is
/// a group of this list, and one that sits in no group, so a menu is two
/// levels at most (tehas-industry#2227).
fn groups(v: &Value, out: &mut Refusals) -> Vec<Group> {
    let Some(list) = v.as_array() else {
        out.say("groups: expected a list");
        return Vec::new();
    };
    if list.is_empty() || list.len() > GROUPS_MAX {
        out.say(format!("groups: expected 1 to {GROUPS_MAX} groups"));
    }
    let mut got: Vec<(String, Group)> = Vec::new();
    for (i, v) in list.iter().enumerate() {
        let at = format!("groups[{i}]");
        let Some(o) = v.as_object() else {
            out.say(format!("{at}: expected an object"));
            continue;
        };
        closed(
            o,
            &["id", "title", "area", "order", "group"],
            &format!("{at}."),
            out,
        );
        let id = need(o, "id", &at, out).and_then(|v| match v.as_str() {
            Some(id) if is_action_id(id) => Some(id.to_string()),
            _ => {
                out.say(format!("{at}.id: expected 1 to 16 characters of a-z and -"));
                None
            }
        });
        let title = need(o, "title", &at, out)
            .and_then(|v| line(v, &format!("{at}.title"), LABEL_MAX, out));
        let area_ = need(o, "area", &at, out).and_then(|v| {
            let got = v.as_str().and_then(area);
            if got.is_none() {
                out.say(format!("{at}.area: expected top or bottom"));
            }
            got
        });
        let order = need(o, "order", &at, out).and_then(|v| {
            if v.as_u64().is_none() {
                out.say(format!(
                    "{at}.order {}: expected a whole number from 0",
                    json_shown(v.to_string())
                ));
            }
            v.as_u64()
        });
        // A parent that is no name is said here; the group is kept, so a
        // view in it is not refused a second time for the same fault.
        let group = o.get("group").and_then(|v| {
            if v.as_str().is_none() {
                out.say(format!(
                    "{at}.group {}: no group of this plugin's groups",
                    json_shown(v.to_string())
                ));
            }
            v.as_str().map(str::to_string)
        });
        let (Some(id), Some(title), Some(area), Some(order)) = (id, title, area_, order) else {
            continue;
        };
        if got.iter().any(|(_, g)| g.id == id) {
            out.say(format!(
                "{at}: the group {} is there twice",
                shown(&id, true)
            ));
            continue;
        }
        got.push((
            at,
            Group {
                id,
                title,
                area,
                order,
                group,
            },
        ));
    }
    // A parent may come after its child, so each is looked up once the
    // whole list is read.
    for (at, g) in &got {
        let Some(name) = &g.group else {
            continue;
        };
        match got.iter().map(|(_, p)| p).find(|p| &p.id == name) {
            None => out.say(format!(
                "{at}.group {}: no group of this plugin's groups",
                shown(name, is_action_id(name))
            )),
            Some(p) if p.group.is_some() => out.say(format!(
                "{at}.group {}: a group in a group holds no group, two levels at most",
                shown(name, is_action_id(name))
            )),
            Some(p) if p.area != g.area => out.say(format!(
                "{at}.area {}: the group {} is in {}",
                g.area.word(),
                shown(&p.id, true),
                p.area.word()
            )),
            Some(_) => {}
        }
    }
    got.into_iter().map(|(_, g)| g).collect()
}

/// `skills`: each a folder of `skills/` (std5 §3c), or a `.md` under
/// `skills/` (spec 2.2 :426). Each is asked as
/// `skill:<id>`, by the folder the file is in.
fn skills(v: &Value, asks: &[String], out: &mut Refusals) -> Vec<String> {
    let Some(list) = v.as_array() else {
        out.say("skills: expected a list of paths under skills/");
        return Vec::new();
    };
    if list.len() > SKILLS_MAX {
        out.say(format!("skills: at most {SKILLS_MAX}"));
    }
    let mut got: Vec<String> = Vec::new();
    // The ids of the skills named by their folder, each then its only skill.
    let folder = |s: &&str| !s.ends_with(".md");
    let folders = list.iter().filter_map(Value::as_str).filter(folder);
    let folders: Vec<&str> = folders.filter_map(|s| s.strip_prefix("skills/")).collect();
    for (i, v) in list.iter().enumerate() {
        let at = format!("skills[{i}]");
        let Some(s) = skill_path(v, &at, out) else {
            continue;
        };
        let id = skill_id(&s);
        let mut same = got.iter().filter(|g| skill_id(g) == id);
        if got.contains(&s) {
            out.say(format!("{at}: {} is there twice", shown(&s, true)));
        } else if let Some(id) = id.filter(|id| folders.contains(id) && same.next().is_some()) {
            out.say(format!(
                "{at}: the skill {} is there twice",
                shown(id, true)
            ));
        }
        if let Some(id) = id {
            let ask = format!("skill:{id}");
            if !asks.contains(&ask) {
                out.say(format!(
                    "{at}: the skill {} needs the ask {}",
                    shown(id, true),
                    // An ask to copy is said whole.
                    if is_skill_id(id) {
                        ask.clone()
                    } else {
                        shown(&ask, true)
                    }
                ));
            }
        }
        got.push(s);
    }
    got
}

/// `hooks`: each `{at, entry}` (spec 2.2 :427). The table gives no count, and
/// the one point 1.x had is gone in 2.2, so there is no bound to carry over
/// (dropped: 1.x's cap of one held a single event; 2.2 names points freely).
/// Each `at` is also asked by name, as the same `hook:<when>:<event>` word:
/// an entry the host was never asked to run is refused, as with a view's or
/// an action's entry.
fn hooks(v: &Value, asks: &[String], out: &mut Refusals) -> Vec<Hook> {
    let Some(list) = v.as_array() else {
        out.say("hooks: expected a list");
        return Vec::new();
    };
    let mut got: Vec<Hook> = Vec::new();
    for (i, v) in list.iter().enumerate() {
        let at = format!("hooks[{i}]");
        let Some(o) = v.as_object() else {
            out.say(format!("{at}: expected an object"));
            continue;
        };
        closed(o, &["at", "entry"], &format!("{at}."), out);
        let at_ = need(o, "at", &at, out).and_then(|v| match v.as_str() {
            Some(s) if is_hook_at(s) => Some(s.to_string()),
            _ => {
                out.say(format!("{at}.at: expected hook:<when>:<event>"));
                None
            }
        });
        let entry = need(o, "entry", &at, out)
            .and_then(|v| file_path(v, &format!("{at}.entry"), "dist/", out));
        if let (Some(at_), Some(entry)) = (at_.clone(), entry) {
            if !asks.iter().any(|a| a == &at_) {
                let hook = shown(&at_, true);
                out.say(format!("{at}: the hook {hook} needs the ask {hook}"));
            } else {
                got.push(Hook { at: at_, entry });
            }
        }
    }
    got
}

/// `wasm` and `view_wasm`: name to `{path, source, recipe}` (spec 2.2
/// :428-429, part 1.1). `path` is the module; `source` and `recipe` are the
/// rebuild layer, which 1.1 :322 says the manifest `may` name.
fn modules(v: &Value, field: &str, prefix: &str, out: &mut Refusals) -> Vec<Module> {
    let Some(m) = v.as_object() else {
        out.say(format!(
            "{field}: expected an object of name to {{path, source, recipe}}"
        ));
        return Vec::new();
    };
    let mut got: Vec<Module> = Vec::new();
    for (name, v) in m {
        let at = format!("{field}[{}]", shown(name, is_word(name)));
        if !is_word(name) {
            out.say(format!(
                "{at}: expected a name of a letter, then a-z, 0-9 and -"
            ));
            continue;
        }
        let Some(o) = v.as_object() else {
            out.say(format!("{at}: expected an object"));
            continue;
        };
        closed(o, &["path", "source", "recipe"], &format!("{at}."), out);
        let path = need(o, "path", &at, out)
            .and_then(|v| file_path(v, &format!("{at}.path"), prefix, out));
        let source = match o.get("source") {
            None => None,
            Some(v) => folder_path(v, &format!("{at}.source"), "src/", out),
        };
        let recipe = o.get("recipe").map(Value::to_string);
        if let Some(path) = path {
            got.push(Module {
                name: name.to_string(),
                path,
                source,
                recipe,
            });
        }
    }
    got
}

/// `vendor`: library to `{version, upstream, files}` (spec 2.2 :430, part 3).
fn vendor(v: &Value, out: &mut Refusals) -> Vec<Vendor> {
    let Some(m) = v.as_object() else {
        out.say("vendor: expected an object of library to {version, upstream, files}");
        return Vec::new();
    };
    let mut got: Vec<Vendor> = Vec::new();
    for (name, v) in m {
        let at = format!("vendor[{}]", shown(name, is_word(name)));
        if !is_word(name) {
            out.say(format!(
                "{at}: expected a name of a letter, then a-z, 0-9 and -"
            ));
            continue;
        }
        let Some(o) = v.as_object() else {
            out.say(format!("{at}: expected an object"));
            continue;
        };
        closed(o, &["version", "upstream", "files"], &format!("{at}."), out);
        let version = need(o, "version", &at, out)
            .and_then(|v| line(v, &format!("{at}.version"), VERSION_MAX, out));
        let upstream = need(o, "upstream", &at, out).and_then(|v| match v.as_str() {
            Some(s) if is_upstream(s) => Some(s.to_string()),
            _ => {
                out.say(format!(
                    "{at}.upstream: expected npm:<name>@<version> or git:<host>/<owner>/<repo>@<commit>"
                ));
                None
            }
        });
        let files = need(o, "files", &at, out).and_then(|v| {
            let Some(f) = v.as_object() else {
                out.say(format!("{at}.files: expected an object of file to sha256"));
                return None;
            };
            let mut kept: Vec<(String, String)> = Vec::new();
            for (file, sha) in f {
                let Some(hex) = sha.as_str() else {
                    out.say(format!("{at}.files[{}]: expected a sha256", shown(file, is_parts(file))));
                    continue;
                };
                if !is_sha256(hex) {
                    out.say(format!("{at}.files[{}]: expected 64 hexadecimal characters, lower case", shown(file, is_parts(file))));
                    continue;
                }
                if !is_parts(file) {
                    out.say(format!("{at}.files[{}]: expected a path of letters, digits and ._-, with no . or ..", shown(file, is_parts(file))));
                    continue;
                }
                kept.push((file.to_string(), hex.to_string()));
            }
            Some(kept)
        });
        if let (Some(version), Some(upstream), Some(files)) = (version, upstream, files) {
            got.push(Vendor {
                name: name.to_string(),
                version,
                upstream,
                files,
            });
        }
    }
    got
}

/// `origins`: id to `{url, credential, methods, body}` (spec 2.2 :432, 5.1).
/// These are a request: the signed vetted entry or the person's approval by
/// name grants a destination, never these bytes.
fn origins(v: &Value, out: &mut Refusals) -> Vec<Origin> {
    let Some(m) = v.as_object() else {
        out.say("origins: expected an object of id to {url, credential, methods, body}");
        return Vec::new();
    };
    let mut got: Vec<Origin> = Vec::new();
    for (id, v) in m {
        let at = format!("origins[{}]", shown(id, is_word(id)));
        if !is_word(id) {
            out.say(format!(
                "{at}: expected a name of a letter, then a-z, 0-9 and -"
            ));
            continue;
        }
        let Some(o) = v.as_object() else {
            out.say(format!("{at}: expected an object"));
            continue;
        };
        closed(
            o,
            &["url", "credential", "methods", "body"],
            &format!("{at}."),
            out,
        );
        let url = need(o, "url", &at, out).and_then(|v| {
            let fault = v.as_str().map_or(Some("not a string"), origin_fault);
            let Some(rule) = fault else {
                return v.as_str().map(str::to_string);
            };
            out.say(format!(
                "{at}.url: {rule}: expected an exact origin, https, a lowercase host, no port, path, pattern, address or user info"
            ));
            None
        });
        let credential = need(o, "credential", &at, out).and_then(|v| {
            v.as_bool().or_else(|| {
                out.say(format!("{at}.credential: expected true or false"));
                None
            })
        });
        let methods = need(o, "methods", &at, out).and_then(|v| {
            let Some(list) = v.as_array() else {
                out.say(format!("{at}.methods: expected a list of methods"));
                return None;
            };
            if list.is_empty() {
                out.say(format!("{at}.methods: expected at least one method"));
                return None;
            }
            let kept: Option<Vec<String>> = list
                .iter()
                .map(|m| {
                    m.as_str()
                        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_uppercase()))
                })
                .map(|m| {
                    if m.is_none() {
                        out.say(format!(
                            "{at}.methods: expected a method in capitals, such as GET"
                        ));
                    }
                    m.map(str::to_string)
                })
                .collect();
            kept
        });
        let b = need(o, "body", &at, out).and_then(|v| match v.as_str().and_then(body) {
            Some(b) => Some(b),
            None => {
                out.say(format!("{at}.body: expected none or bounded(<bytes>)"));
                None
            }
        });
        if let (Some(url), Some(credential), Some(methods), Some(body)) =
            (url, credential, methods, b)
        {
            got.push(Origin {
                id: id.to_string(),
                url,
                credential,
                methods,
                body,
            });
        }
    }
    got
}

/// The `adapter` block (spec 2.2 :433, part 10.1).
fn adapter(v: &Value, out: &mut Refusals) -> Option<Adapter> {
    let at = "adapter";
    let Some(o) = v.as_object() else {
        // A block that is there but is no object, a null among them, is
        // refused as what it came as, never read as a missing block.
        out.say("adapter: expected an object of world, component, realms, ports and credential");
        return None;
    };
    closed(
        o,
        &[
            "world",
            "component",
            "realms",
            "ports",
            "credential",
            "reach",
            "docs",
            "git_root",
            "container_hosts",
            "kit_sha256",
            "kit_names",
            "token_shapes",
            "settle_seconds",
        ],
        "adapter.",
        out,
    );
    let world = need(o, "world", at, out).and_then(|v| match v.as_str() {
        Some(s) if is_world(s) => Some(s.to_string()),
        _ => {
            out.say(format!(
                "adapter.world: expected {WORLD_SCHEME}{WORLD_LOCAL}@<major>.<minor>.<patch>"
            ));
            None
        }
    });
    let component = need(o, "component", at, out)
        .and_then(|v| file_path(v, "adapter.component", "dist/wasm/", out));
    let realms = words(o.get("realms"), "adapter.realms", out).and_then(|w| realms(&w, out));
    let ports = words(o.get("ports"), "adapter.ports", out);
    if o.get("realms").is_none() {
        out.say("adapter.realms is missing");
    }
    if o.get("ports").is_none() {
        out.say("adapter.ports is missing");
    }
    let credential =
        need(o, "credential", at, out).and_then(|v| line(v, "adapter.credential", WORD_MAX, out));
    // The kind of a credential, never one: 10.1 :1355-1358. A path or a
    // space is a credential-shaped thing, so it is refused by name rather
    // than dropped, which would leave the block "missing".
    let credential = match credential {
        Some(c) if c.contains('/') || c.contains(' ') => {
            out.say("adapter.credential: a kind of credential, no path and no space");
            None
        }
        other => other,
    };
    // The declared fields, each optional here: the vetting tool copies
    // them to the entry, where the host requires what it runs by.
    let reach = match o.get("reach") {
        None => None,
        Some(v) => match serde_json::from_value::<tehas_ports::Reach>(v.clone()) {
            Err(e) => {
                out.say(format!(
                    "adapter.reach: it does not read: {}",
                    shown(&e.to_string(), false)
                ));
                None
            }
            Ok(r) => {
                if let Err(why) = r.check() {
                    out.say(format!("adapter.reach: {why}"));
                }
                Some(r)
            }
        },
    };
    let docs = match o.get("docs") {
        None => None,
        Some(v) => line(v, "adapter.docs", 256, out).filter(|s| {
            let ok = is_docs(s);
            if !ok {
                out.say(
                    "adapter.docs: expected an https address with no query, fragment or user info",
                );
            }
            ok
        }),
    };
    let git_root = match o.get("git_root") {
        None => None,
        Some(v) => line(v, "adapter.git_root", 128, out).filter(|s| {
            let ok = is_git_root(s);
            if !ok {
                out.say("adapter.git_root: expected an https host of a name and a trailing /");
            }
            ok
        }),
    };
    let container_hosts = match o.get("container_hosts") {
        None => None,
        Some(Value::Array(list)) => {
            let mut got: Vec<String> = Vec::new();
            let mut whole = true;
            if list.is_empty() {
                out.say("adapter.container_hosts: names at least one host");
                whole = false;
            }
            if list.len() > 8 {
                out.say("adapter.container_hosts: at most 8");
                whole = false;
            }
            for v in list {
                match v.as_str() {
                    Some(s) if is_container_host(s) => got.push(s.to_string()),
                    _ => {
                        out.say("adapter.container_hosts: expected a lower-case domain");
                        whole = false;
                    }
                }
            }
            if whole {
                Some(got)
            } else {
                None
            }
        }
        Some(_) => {
            out.say("adapter.container_hosts: expected a list of hosts");
            None
        }
    };
    let kit_sha256 = match o.get("kit_sha256") {
        None => None,
        Some(v) => line(v, "adapter.kit_sha256", 64, out).filter(|s| {
            let ok = is_sha256(s);
            if !ok {
                out.say("adapter.kit_sha256: expected the kit file's hash, 64 hex digits");
            }
            ok
        }),
    };
    let kit_names = match o.get("kit_names") {
        None => None,
        Some(Value::Array(list)) => {
            let mut got: Vec<String> = Vec::new();
            let mut whole = true;
            if list.is_empty() {
                out.say("adapter.kit_names: names at least one");
                whole = false;
            }
            if list.len() > 8 {
                out.say("adapter.kit_names: at most 8");
                whole = false;
            }
            for v in list {
                match v.as_str() {
                    Some(s) if crate::shapes::is_kit_name(s) => got.push(s.to_string()),
                    _ => {
                        out.say("adapter.kit_names: expected a kit name");
                        whole = false;
                    }
                }
            }
            for (i, n) in got.iter().enumerate() {
                if got[i + 1..].contains(n) {
                    out.say(format!(
                        "adapter.kit_names: {} is named twice",
                        shown(n, true)
                    ));
                    whole = false;
                }
            }
            if whole {
                Some(got)
            } else {
                None
            }
        }
        Some(_) => {
            out.say("adapter.kit_names: expected a list of names");
            None
        }
    };
    // The pair stands together or not at all: a manifest that ships one
    // half of the kit declaration says something it cannot mean.
    if kit_sha256.is_some() != kit_names.is_some() {
        out.say("adapter: kit_sha256 and kit_names stand together or neither stands");
    }
    let token_shapes = match o.get("token_shapes") {
        None => None,
        Some(v) => match serde_json::from_value::<Vec<crate::shapes::TokenShape>>(v.clone()) {
            Err(e) => {
                out.say(format!(
                    "adapter.token_shapes: they do not read: {}",
                    shown(&e.to_string(), false)
                ));
                None
            }
            Ok(shapes) => {
                let ok = !shapes.is_empty()
                    && shapes.len() <= 16
                    && shapes
                        .iter()
                        .all(|s| is_token_prefix(&s.prefix) && (10..=64).contains(&s.least));
                if !ok {
                    out.say("adapter.token_shapes: a shape is out of its bounds");
                }
                ok.then_some(shapes)
            }
        },
    };
    let settle_seconds = o.get("settle_seconds").and_then(|v| {
        let bounds = (1, crate::shapes::SETTLE_SECONDS_MOST);
        seconds(v, "adapter.settle_seconds", bounds, out)
    });
    Some(Adapter {
        world: world?,
        component: component?,
        realms: realms?,
        ports: ports?,
        credential: credential?,
        reach,
        docs,
        git_root,
        container_hosts,
        kit_sha256,
        kit_names,
        token_shapes,
        settle_seconds,
    })
}

/// The realms of `adapter.realms`, each a word of [`REALMS`] named once.
fn realms(words: &[String], out: &mut Refusals) -> Option<Vec<Realm>> {
    let mut got: Vec<Realm> = Vec::new();
    let mut whole = true;
    for w in words {
        match REALMS.iter().find(|(word, _)| word == w) {
            Some((_, r)) if got.contains(r) => {
                out.say(format!("adapter.realms: {} is named twice", shown(w, true)));
                whole = false;
            }
            Some((_, r)) => got.push(*r),
            None => {
                let (last, rest) = REALMS.split_last().expect("a realm");
                let rest: Vec<&str> = rest.iter().map(|(word, _)| *word).collect();
                out.say(format!(
                    "adapter.realms: {} is no realm: expected {} or {}",
                    shown(w, true),
                    rest.join(", "),
                    last.0
                ));
                whole = false;
            }
        }
    }
    whole.then_some(got)
}

/// A list of [`is_word`] names, of which there is at least one.
fn words(v: Option<&Value>, field: &str, out: &mut Refusals) -> Option<Vec<String>> {
    let v = v?;
    let Some(list) = v.as_array() else {
        // There but no list is said, not read as missing.
        out.say(format!("{field}: expected a list of names"));
        return None;
    };
    if list.is_empty() {
        out.say(format!("{field}: expected at least one name"));
        return None;
    }
    if list.len() > PORTS_MAX {
        out.say(format!("{field}: at most {PORTS_MAX}"));
        return None;
    }
    let mut got: Vec<String> = Vec::new();
    let mut whole = true;
    for v in list {
        match v.as_str() {
            Some(s) if is_word(s) => got.push(s.to_string()),
            _ => {
                out.say(format!(
                    "{field}: expected a name of a letter, then a-z, 0-9 and -"
                ));
                whole = false;
            }
        }
    }
    whole.then_some(got)
}

#[cfg(test)]
mod tests {
    use super::{read, read_embedded, world, WORLD_LOCAL, WORLD_SCHEME};
    use super::{Adapter, Body, Embedded, Kind, Manifest, Module, Open, Runtime, V1};
    use crate::schema::{api, fits};
    use serde_json::{json, Map, Value};
    use std::fmt::Display;
    use tehas_ports::Realm;

    fn value(m: &impl Display) -> Result<Manifest, Vec<String>> {
        read(m.to_string().as_bytes(), "demo")
    }

    /// Part 3 :487-492, read apart: the two forms and nothing else, and
    /// the fetch address built only from the parsed parts. A range, a tag,
    /// a branch, an address typed into the text or a host the release
    /// does not name answers no address to fetch at.
    #[test]
    fn an_upstream_is_read_apart_and_built_to_one_address() {
        let commit = "a".repeat(40);
        assert_eq!(
            super::upstream("npm:@tehas/pad@1.2.3"),
            Some(super::Upstream::Npm {
                name: "@tehas/pad".into(),
                version: "1.2.3".into()
            })
        );
        assert_eq!(
            super::upstream(&format!("git:github.com/tehas-app/pad@{commit}")),
            Some(super::Upstream::Git {
                host: "github.com".into(),
                owner: "tehas-app".into(),
                repo: "pad".into(),
                commit: commit.clone()
            })
        );
        assert_eq!(
            super::upstream_url(
                &super::upstream("npm:pad@1.0.0").unwrap(),
                "lib/pad.js",
                crate::hosts::shipped()
            )
            .unwrap(),
            "https://registry.npmjs.org/pad/-/pad-1.0.0.tgz#lib/pad.js"
        );
        assert_eq!(
            super::upstream_url(
                &super::upstream(&format!("git:github.com/o/r@{commit}")).unwrap(),
                "x.js",
                crate::hosts::shipped()
            )
            .unwrap(),
            format!("https://raw.githubusercontent.com/o/r/{commit}/x.js")
        );
        // None of these is a form the host reads.
        for bad in [
            "npm:pad",
            "npm:pad@^1.0.0",
            "npm:@scope/name",
            "git:github.com/o/r@main",
            "git:github.com/o/r/v1.2.3",
            &format!("git:github.com/o/r@{}", "A".repeat(40)),
            &format!("git:github.com/o/r/r@{commit}"),
            "https://github.com/o/r",
            "pad",
        ] {
            assert_eq!(super::upstream(bad), None, "{bad}");
            assert!(!super::is_upstream(bad), "{bad}");
        }
        // A file that is not a plain path, and a host the release does
        // not name, build no address.
        assert!(super::upstream_url(
            &super::upstream("npm:pad@1.0.0").unwrap(),
            "../x.js",
            crate::hosts::shipped()
        )
        .is_err());
        assert!(super::upstream_url(
            &super::upstream("npm:pad@1.0.0").unwrap(),
            "",
            crate::hosts::shipped()
        )
        .is_err());
        assert_eq!(
            super::upstream_url(
                &super::upstream(&format!("git:git.example/o/r@{commit}")).unwrap(),
                "x.js",
                crate::hosts::shipped()
            )
            .unwrap_err(),
            "no address to build for the host git.example"
        );
    }

    /// The fetch builds its address from the list it is given, never one
    /// it keeps: with a made up list of two hosts the second stands and
    /// github.com finds no address while the list does not name it
    /// (tehas-app/tehas-factory#5087).
    #[test]
    fn the_fetch_builds_from_the_list_it_is_given_and_not_one_it_keeps() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let two = crate::hosts::parse(
            br#"{"api":1,"git":[
                {"host":"example.org","file":"https://raw.example.org/{owner}/{repo}/{commit}/{file}"},
                {"host":"example.net","file":"https://raw.example.net/{owner}/{repo}/{commit}/{file}"}
            ]}"#,
        )
        .expect("the made up list of two hosts parses");
        assert_eq!(
            super::upstream_url(
                &super::upstream(&format!("git:example.net/o/r@{commit}")).unwrap(),
                "x.js",
                &two
            )
            .unwrap(),
            format!("https://raw.example.net/o/r/{commit}/x.js")
        );
        assert_eq!(
            super::upstream_url(
                &super::upstream(&format!("git:github.com/o/r@{commit}")).unwrap(),
                "x.js",
                &two
            )
            .unwrap_err(),
            "no address to build for the host github.com"
        );
    }

    /// The npm form as the schema's pattern has it, and no part a dot or a
    /// double dot: the address stays the one of the package that is named.
    #[test]
    fn an_npm_upstream_names_one_package_and_one_version() {
        for good in [
            "npm:pad@1.0.0",
            "npm:left.pad_2-x@1.0.0",
            "npm:@scope/pad@1.0.0",
            "npm:pad@1.0.0-rc.1",
            "npm:pad@1.0.0-rc-1.x",
            "npm:pad@1.0.0+build.5",
            "npm:pad@1.0.0-rc.1+build-5",
        ] {
            assert!(super::upstream(good).is_some(), "{good}");
        }
        for bad in [
            // A name with a part that walks, or with too many parts.
            "npm:..@1.0.0",
            "npm:.@1.0.0",
            "npm:../other@1.0.0",
            "npm:pad/../other@1.0.0",
            "npm:pad/..@1.0.0",
            "npm:@../pad@1.0.0",
            "npm:@./pad@1.0.0",
            "npm:@scope/..@1.0.0",
            "npm:@scope/.@1.0.0",
            "npm:@scope/../other@1.0.0",
            "npm:@scope/pad/other@1.0.0",
            "npm:scope/pad@1.0.0",
            // A part that is not there.
            "npm:@pad@1.0.0",
            "npm:@/pad@1.0.0",
            "npm:@scope/@1.0.0",
            "npm:/pad@1.0.0",
            "npm:pad/@1.0.0",
            "npm:pad//other@1.0.0",
            // A version that leaves its place in the address.
            "npm:pad@1.0.0-/../../o/-/o-2.0.0",
            "npm:pad@1.0.0+/../../o/-/o-2.0.0",
            "npm:pad@1.0.0-rc/x",
            "npm:pad@1.0.0-rc\\x",
            "npm:pad@1.0.0-%2e%2e%2fother",
            "npm:pad@1.0.0-rc?x",
            "npm:pad@1.0.0-rc#x",
            "npm:pad@1.0.0-rc x",
            "npm:pad@1.0.0-rc\nx",
            "npm:pad@1.0.0-r\u{e9}",
            "npm:pad@1.0.0-",
            "npm:pad@1.0.0+",
            "npm:pad@1.0.0-+x",
            "npm:pad@1.0.0+a+b",
        ] {
            assert_eq!(super::upstream(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn an_upstream_whose_owner_or_name_is_a_dot_or_a_double_dot_is_no_upstream() {
        let commit = "a".repeat(40);
        for bad in [
            &format!("git:github.com/./r@{commit}"),
            &format!("git:github.com/../r@{commit}"),
            &format!("git:github.com/o/.@{commit}"),
            &format!("git:github.com/o/..@{commit}"),
        ] {
            assert_eq!(super::upstream(bad), None, "{bad}");
            assert!(!super::is_upstream(bad), "{bad}");
        }
    }

    /// The manifest is read, or the test panics with every reason.
    fn reads(m: &impl Display) -> Manifest {
        value(m).unwrap_or_else(|why| panic!("{m}\nrefused: {why:?}"))
    }

    /// The manifest is refused, and one reason says `why`. A refusal is
    /// proven by reaching it, never by the absence of an error.
    fn refuses(m: &impl Display, why: &str) -> Vec<String> {
        let errs = value(m)
            .err()
            .unwrap_or_else(|| panic!("{m}\nwas accepted"));
        assert!(
            errs.iter().any(|e| e.contains(why)),
            "{m}\nno reason says {why:?} of {errs:?}"
        );
        errs
    }

    fn set(m: &impl Display, key: &str, v: impl Display) -> String {
        let mut m: Map<String, Value> = serde_json::from_str(&m.to_string()).unwrap();
        m.insert(key.into(), serde_json::from_str(&v.to_string()).unwrap());
        Value::Object(m).to_string()
    }

    fn without(m: &impl Display, key: &str) -> String {
        let mut m: Map<String, Value> = serde_json::from_str(&m.to_string()).unwrap();
        m.remove(key);
        Value::Object(m).to_string()
    }

    fn bare() -> String {
        json!({"plugin": 2, "spec": "2.0.0-r8", "name": "demo", "label": "Demo", "asks": ["product"]})
            .to_string()
    }

    fn sha() -> String {
        "a".repeat(64)
    }

    /// Every field of the table at once, with each entry asked by the name
    /// it carries. This is the shape the registry writes.
    fn full() -> String {
        (json!({
            "plugin": 2, "spec": "2.0.0-r8", "name": "demo", "label": "Demo",
            "asks": ["product", "action:refresh", "view:map", "view:notes",
                     "skill:grill", "hook:after:change.offered"],
            "driver": "dist/driver/main.js", "timeout": 600,
            "actions": {"refresh": {"label": "Refresh", "args": {
                "type": "object", "properties": {}, "additionalProperties": false}}},
            "views": [
                {"id": "map", "entry": "dist/view/map/index.html", "open": "dock"},
                {"id": "notes", "entry": "dist/view/notes.html", "open": "page"}],
            "skills": ["skills/grill/GRILL.md"],
            "hooks": [{"at": "hook:after:change.offered", "entry": "dist/hook/main.js"}],
            "wasm": {"score": {"path": "dist/wasm/score.wasm",
                               "source": "src/wasm/score/", "recipe": "cargo build"}},
            "view_wasm": {"panel": {"path": "dist/view/wasm/panel.wasm"}},
            "vendor": {"left-pad": {"version": "1.3.0", "upstream": "npm:left-pad@1.3.0",
                                    "files": {"index.js": sha()}}},
            "solid": "2.0.3",
            "origins": {"api": {"url": "https://api.example.com", "credential": false,
                                "methods": ["GET"], "body": "bounded(1024)"}}
        }))
        .to_string()
    }

    fn adapter_block() -> String {
        (json!({"world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
               "realms": ["code-host", "tickets"], "ports": ["status"], "credential": "github"}))
        .to_string()
    }

    fn adapter() -> String {
        (json!({
            "plugin": 2, "spec": "2.0.0-r8", "name": "demo", "label": "Demo",
            "kind": "adapter", "runtime": "component",
            "asks": ["http", "files"],
            "origins": {"api": {"url": "https://api.example.com", "credential": true,
                                "methods": ["GET", "POST"], "body": "bounded(2048)"}},
            "adapter": serde_json::from_str::<Value>(&adapter_block()).unwrap()
        }))
        .to_string()
    }

    /// The adapter manifest with its world at `version`.
    fn at_world(version: &str) -> String {
        let mut m: Value = serde_json::from_str(&adapter()).unwrap();
        m["adapter"]["world"] = json!(world(version));
        m.to_string()
    }

    /// The adapter manifest with `v` as the field `key` of its block.
    fn in_adapter(key: &str, v: impl serde::Serialize) -> String {
        let mut m: Value = serde_json::from_str(&adapter()).unwrap();
        m["adapter"][key] = json!(v);
        m.to_string()
    }

    /// The adapter manifest with its origin under the name `id`.
    fn origin_id(id: &str) -> String {
        let mut m: Value = serde_json::from_str(&adapter()).unwrap();
        let api = m["origins"]["api"].take();
        m["origins"] = json!({ id: api });
        m.to_string()
    }

    /// The adapter manifest with the origin `https://<host>`.
    fn at_origin(host: &str) -> String {
        let mut m: Value = serde_json::from_str(&adapter()).unwrap();
        m["origins"]["api"]["url"] = json!(format!("https://{host}"));
        m.to_string()
    }

    /// The adapter manifest with the kit fields stood as the pair asks:
    /// hash and names together, or one of them alone.
    fn kit(had_hash: bool, had_names: bool) -> String {
        let mut m: Map<String, Value> = serde_json::from_str(&adapter()).unwrap();
        if had_hash {
            m["adapter"]["kit_sha256"] = json!(sha());
        }
        if had_names {
            m["adapter"]["kit_names"] = json!(["build", "lint"]);
        }
        Value::Object(m).to_string()
    }

    /// The kit pair with the hash text given as stated.
    fn kit_hash(bad: &str) -> String {
        let mut m: Map<String, Value> = serde_json::from_str(&kit(true, true)).unwrap();
        m["adapter"]["kit_sha256"] = json!(bad);
        Value::Object(m).to_string()
    }

    /// The kit pair with the names list given as stated.
    fn kit_names(names: &[&str]) -> String {
        let mut m: Map<String, Value> = serde_json::from_str(&kit(true, true)).unwrap();
        m["adapter"]["kit_names"] = json!(names);
        Value::Object(m).to_string()
    }

    /// The manifest with one kit half stood as a bare null beside the
    /// other half whole.
    fn kit_null_one(field: &str) -> String {
        let mut m: Map<String, Value> = serde_json::from_str(&kit(true, true)).unwrap();
        m["adapter"][field] = Value::Null;
        Value::Object(m).to_string()
    }

    /// The kit pair with both halves stood as bare nulls.
    fn kit_null_both() -> String {
        let mut m: Map<String, Value> = serde_json::from_str(&kit(true, true)).unwrap();
        m["adapter"]["kit_sha256"] = Value::Null;
        m["adapter"]["kit_names"] = Value::Null;
        Value::Object(m).to_string()
    }

    /// The kit half stood as a bare null with the other absent.
    fn kit_null_alone(field: &str) -> String {
        let mut m: Map<String, Value> = serde_json::from_str(&adapter()).unwrap();
        m["adapter"][field] = Value::Null;
        Value::Object(m).to_string()
    }

    /// The adapter block with one optional field stood as a bare null.
    fn adapter_field_null(field: &str) -> String {
        let mut m: Map<String, Value> = serde_json::from_str(&adapter()).unwrap();
        m["adapter"][field] = Value::Null;
        Value::Object(m).to_string()
    }

    /// The kit pair with nine names, one past the kit list's bound.
    fn kit_names_nine() -> String {
        let names: Vec<String> = (0..9).map(|i| format!("n{i}")).collect();
        let mut m: Map<String, Value> = serde_json::from_str(&kit(true, true)).unwrap();
        m["adapter"]["kit_names"] = json!(names);
        Value::Object(m).to_string()
    }

    /// The sixteen names the standard's §5 gives plain, filled to a count
    /// with token budgets of their own.
    fn asks_of(n: usize) -> Vec<String> {
        let mut a: Vec<String> = [
            "product",
            "history",
            "files",
            "cycles",
            "issues",
            "pages",
            "keep",
            "model:images",
            "feed:advisories",
            "industry:logs",
            "view",
            "menu",
            "record",
            "issue:draft",
            "issue:advisory",
            "viewer:login",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut i = 0;
        while a.len() < n {
            i += 1;
            a.push(format!("model:{}", i));
        }
        a.truncate(n);
        a
    }

    #[test]
    fn the_bare_sample_is_read_with_the_tables_defaults() {
        let m = reads(&bare());
        assert_eq!(m.name, "demo");
        assert_eq!(m.label, "Demo");
        assert_eq!(m.spec, "2.0.0-r8");
        assert_eq!(m.kind, Kind::Plugin, "the table's default");
        assert_eq!(m.runtime, Runtime::StarlingMonkey, "the JavaScript path");
        assert_eq!(m.asks, ["product"]);
        assert!(m.driver.is_none() && m.timeout.is_none());
        assert!(m.actions.is_empty() && m.views.is_empty() && m.skills.is_empty());
        assert!(m.hooks.is_empty() && m.wasm.is_empty() && m.view_wasm.is_empty());
        assert!(m.vendor.is_empty() && m.solid.is_none() && m.origins.is_empty());
        assert!(m.adapter.is_none());
        assert_eq!(
            m.v1,
            V1::default(),
            "a 2.x reader never fills the 1.x block"
        );
    }

    #[test]
    fn the_full_sample_is_read_whole() {
        let m = reads(&full());
        assert_eq!(m.timeout, Some(600));
        assert_eq!(m.driver.as_deref(), Some("dist/driver/main.js"));
        assert_eq!(m.actions.len(), 1);
        assert_eq!(m.actions[0].id, "refresh");
        assert_eq!(m.actions[0].label, "Refresh");
        assert_eq!(m.views.len(), 2);
        assert_eq!(
            m.views[0],
            super::View {
                id: "map".into(),
                entry: "dist/view/map/index.html".into(),
                open: Open::Dock,
                area: None,
                group: None,
                order: None,
            }
        );
        assert_eq!(m.views[1].open, Open::Page);
        assert_eq!(m.skills, ["skills/grill/GRILL.md"]);
        assert_eq!(m.hooks[0].at, "hook:after:change.offered");
        assert_eq!(m.hooks[0].entry, "dist/hook/main.js");
        assert_eq!(
            m.wasm[0],
            Module {
                name: "score".into(),
                path: "dist/wasm/score.wasm".into(),
                source: Some("src/wasm/score/".into()),
                recipe: Some("\"cargo build\"".to_string()),
            }
        );
        assert_eq!(m.view_wasm[0].path, "dist/view/wasm/panel.wasm");
        assert_eq!(m.vendor[0].name, "left-pad");
        assert_eq!(m.vendor[0].upstream, "npm:left-pad@1.3.0");
        assert_eq!(m.vendor[0].files, [("index.js".to_string(), sha())]);
        assert_eq!(m.solid.as_deref(), Some("2.0.3"));
        assert_eq!(m.origins[0].url, "https://api.example.com");
        assert_eq!(m.origins[0].methods, ["GET"]);
        assert_eq!(m.origins[0].body, Body::Bounded(1024));
    }

    /// The schema's property names are the reader's `FIELDS`, in the order
    /// of the table, and every bound the reader carries is stated in the
    /// schema too. A single green assertion is not agreement: each bound is
    /// compared against the constant the reader refuses with.
    #[test]
    fn the_schema_names_the_readers_fields_and_bounds() {
        let s = api("plugin-manifest.schema.json");
        assert_eq!(s["$schema"], "https://json-schema.org/draft/2020-12/schema");
        // Object keys arrive sorted, so the set is compared; the table's
        // order is `FIELDS`'s own claim, the schema holding the same names.
        // The schema holds the embedded fields too: it describes the
        // manifest inside an annex package as well, where the plain read
        // would refuse them (std4 §4).
        let mut names: Vec<&String> = s["properties"].as_object().unwrap().keys().collect();
        names.sort();
        let mut fields: Vec<&str> = super::FIELDS.to_vec();
        fields.extend(super::EMBEDDED_FIELDS);
        fields.sort();
        assert_eq!(
            names, fields,
            "the fields of the table and the embedded two"
        );
        let req: Vec<&str> = s["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(Value::as_str)
            .map(Option::unwrap)
            .collect();
        assert_eq!(req, super::REQUIRED.to_vec());
        assert_eq!(s["properties"]["plugin"]["const"], json!(2));
        // #3381: the pattern is exact. A widening here would have to be a
        // revision of the table, never a quiet edit here.
        assert_eq!(
            s["properties"]["spec"]["pattern"],
            json!(r"^[0-9]+\.[0-9]+\.[0-9]+-r[0-9]+$")
        );
        assert_eq!(s["properties"]["label"]["minLength"], json!(1));
        assert_eq!(
            s["properties"]["label"]["maxLength"],
            json!(super::LABEL_MAX)
        );
        assert_eq!(s["properties"]["asks"]["maxItems"], json!(super::ASKS_MAX));
        assert_eq!(s["properties"]["asks"]["uniqueItems"], json!(true));
        assert_eq!(
            s["properties"]["timeout"]["minimum"],
            json!(super::TIMEOUT.0)
        );
        assert_eq!(
            s["properties"]["timeout"]["maximum"],
            json!(super::TIMEOUT.1)
        );
        assert_eq!(
            s["properties"]["actions"]["maxProperties"],
            json!(super::ACTIONS_MAX)
        );
        assert_eq!(s["properties"]["views"]["minItems"], json!(1));
        assert_eq!(
            s["properties"]["views"]["maxItems"],
            json!(super::VIEWS_MAX)
        );
        // A view's entry is an HTML page: the schema says `.html` with a
        // name beyond the extension, and its description says it plain.
        let entry = &s["properties"]["views"]["items"]["properties"]["entry"];
        assert!(
            entry["allOf"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["pattern"] == json!(r"[^/.][^/]*\.html$")),
            "no pattern of the entry's allOf ends the name at .html: {}",
            entry["allOf"]
        );
        assert!(
            entry["description"].as_str().unwrap().contains("HTML page"),
            "the entry's description does not say an HTML page: {}",
            entry["description"]
        );
        assert_eq!(
            s["properties"]["skills"]["maxItems"],
            json!(super::SKILLS_MAX)
        );
        assert_eq!(
            s["properties"]["solid"]["maxLength"],
            json!(super::SOLID_MAX)
        );
        let realms = &s["properties"]["adapter"]["properties"]["realms"];
        assert_eq!(
            realms["items"]["enum"],
            json!(super::REALMS.map(|(w, _)| w))
        );
        assert_eq!(realms["uniqueItems"], json!(true));
        assert_eq!(realms["maxItems"], json!(super::REALMS.len()));
        assert_eq!(
            s["properties"]["adapter"]["properties"]["ports"]["maxItems"],
            json!(super::PORTS_MAX)
        );
        // The world is its name and a version, so the schema's bound is of both.
        assert_eq!(
            s["properties"]["adapter"]["properties"]["world"]["maxLength"],
            json!(world("").len() + super::VERSION_MAX)
        );
        // #4145, #4479 and #4495: two shapes as a pair, one plain and one
        // with the embedded claim. Both name the reader's fixed parts, hold
        // the one grammar of `<major>.<minor>` for every need, and are
        // capped by a count. Only the claimed shape admits the reserved
        // word, as the claim's own key.
        let arms = s["properties"]["requires"]["anyOf"]
            .as_array()
            .unwrap()
            .clone();
        assert_eq!(arms.len(), 2, "the plain shape and the claimed one");
        let one = &arms[0]["properties"]["tehas"]["pattern"];
        let names = &arms[0]["propertyNames"];
        for arm in &arms {
            assert_eq!(
                arm["maxProperties"],
                json!(super::REQUIRES_KEYS_MAX),
                "the cap is the reader's"
            );
            assert_eq!(
                arm["not"],
                json!({"const": {}}),
                "empty requires is refused"
            );
            assert_eq!(
                arm["additionalProperties"]["pattern"], *one,
                "an annex's need is written as a fixed part's"
            );
            for part in super::PARTS {
                assert_eq!(arm["properties"][part]["pattern"], *one, "{part}");
            }
        }
        let mut plain: Vec<&String> = arms[0]["properties"].as_object().unwrap().keys().collect();
        plain.sort();
        let mut known = super::PARTS.to_vec();
        known.sort();
        assert_eq!(plain, known, "the fixed parts the plain shape names");
        let mut claimed: Vec<&String> = arms[1]["properties"].as_object().unwrap().keys().collect();
        claimed.sort();
        known.push(super::ANNEX);
        known.sort();
        assert_eq!(claimed, known, "the claim sits beside the needs");
        for annex in ["tehas", "industry", "obeya", "bodyshop", "annex-two"] {
            assert!(fits(&json!(annex), names), "{annex}");
        }
        for not in [
            "annex",
            "Obeya",
            "2obeya",
            "a--b",
            "a-",
            "",
            &"a".repeat(65),
        ] {
            assert!(!fits(&json!(not), names), "{not:?}");
        }
        // The claim, std4 §4 and §11: one key, an annex name to its release
        // version. The reserved word names no annex, so not even as the
        // claim's key, and the plain shape keeps the claim's key out.
        let claim = &arms[1]["properties"][super::ANNEX];
        assert_eq!(
            claim["not"],
            json!({"const": {}}),
            "the claim names its annex"
        );
        assert_eq!(
            claim["maxProperties"],
            json!(1),
            "one key: the annex's own name"
        );
        assert_eq!(
            claim["propertyNames"], *names,
            "the claim's key keeps to the annex grammar"
        );
        assert_eq!(claim["additionalProperties"]["pattern"], *one);
        assert!(
            arms[1]["propertyNames"].get("not").is_none(),
            "the claimed shape admits the claim's own key"
        );
        let claim_map = |v: Value| json!({"annex": v});
        assert!(
            fits(&claim_map(json!({"obeya": "2.1"})), &arms[1]),
            "a well-shaped claim fits the claimed shape"
        );
        assert!(
            !fits(&claim_map(json!({"obeya": "2.1"})), &arms[0]),
            "the plain shape refuses the claim's key"
        );
        for bad in [
            json!({}),
            json!({"obeya": "2.1", "bodyshop": "2.1"}),
            json!({"obeya": 21}),
            json!({"Obeya": "2.1"}),
            json!({"annex": "2.1"}),
            json!("2.1"),
        ] {
            assert!(!fits(&claim_map(bad.clone()), &arms[1]), "claim {bad}");
        }
        // std4 §4: the embedded fields, open to the read under an annex only.
        assert_eq!(s["properties"]["repo_id"]["minLength"], json!(1));
        assert_eq!(
            s["properties"]["repo_id"]["maxLength"],
            json!(super::REPO_ID_MAX)
        );
        assert_eq!(
            s["properties"]["commit"]["pattern"],
            json!("^[0-9a-f]{40}$")
        );
        assert_eq!(s["properties"]["groups"]["minItems"], json!(1));
        assert_eq!(
            s["properties"]["groups"]["maxItems"],
            json!(super::GROUPS_MAX)
        );
        let group = &s["properties"]["groups"]["items"]["properties"];
        assert_eq!(group["title"]["maxLength"], json!(super::LABEL_MAX));
        let view = &s["properties"]["views"]["items"]["properties"];
        assert_eq!(view["area"]["enum"], group["area"]["enum"]);
        assert_eq!(view["area"]["enum"], json!(["top", "bottom"]));
        assert_eq!(view["group"]["pattern"], group["id"]["pattern"]);
        assert_eq!(view["group"]["pattern"], group["group"]["pattern"]);
        for key in ["type", "minimum", "maximum"] {
            assert_eq!(view["order"][key], group["order"][key], "{key}");
        }
        assert_eq!(view["order"]["type"], json!("integer"));
        assert_eq!(view["order"]["minimum"], json!(0));
        // The reader keeps an order as a u64: the schema's maximum is its
        // largest, so a number the schema passes is one the reader keeps.
        assert_eq!(view["order"]["maximum"], json!(u64::MAX));
        assert_eq!(
            s["dependentSchemas"]["groups"],
            json!({"required": ["views"]})
        );
    }

    /// The manifest's word of each role. A match with no wildcard, so a
    /// realm added to the ports fails to build here until it has a word.
    fn word(r: Realm) -> &'static str {
        match r {
            Realm::CodeHost => "code-host",
            Realm::Issues => "issues",
            Realm::Tickets => "tickets",
        }
    }

    /// `adapter.realms` names roles from the closed list of the ports'
    /// `Realm` (plugin spec 2.0.0, 10.1, revision 12): each word reads as
    /// its realm, and a word outside the list or a realm named twice is
    /// refused by name.
    #[test]
    fn an_adapters_realms_are_the_closed_list_of_the_ports() {
        let every = [Realm::CodeHost, Realm::Issues, Realm::Tickets];
        assert_eq!(super::REALMS, every.map(|r| (word(r), r)));
        let a = reads(&set(
            &adapter(),
            "adapter",
            json!({
            "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
            "realms": ["tickets", "code-host", "issues"], "ports": ["p"], "credential": "github"}),
        ));
        assert_eq!(
            a.adapter.unwrap().realms,
            [Realm::Tickets, Realm::CodeHost, Realm::Issues]
        );
        // A word of the grammar that is no role, and the ports' own
        // spelling of one, are refused as no realm.
        for bad in ["forge", "blueprints", "codehost", "issue"] {
            refuses(
                &set(
                    &adapter(),
                    "adapter",
                    json!({
                    "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
                    "realms": ["code-host", bad], "ports": ["p"], "credential": "github"}),
                ),
                &format!(
                    "adapter.realms: {bad} is no realm: expected code-host, issues or tickets"
                ),
            );
        }
        refuses(
            &set(
                &adapter(),
                "adapter",
                json!({
                "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
                "realms": ["tickets", "issues", "tickets"], "ports": ["p"], "credential": "github"}),
            ),
            "adapter.realms: tickets is named twice",
        );
    }

    /// Each sample is judged by both, and both must give the same verdict:
    /// the field rules, the bounds and the pairings the schema can say are
    /// held to one verdict. The reader's two rules of its own, the grant
    /// vocabulary and an entry's ask, are proven apart, because the schema
    /// cannot say them.
    #[test]
    fn the_reader_and_the_schema_agree() {
        let s = api("plugin-manifest.schema.json");
        let views5 = |m: &str| {
            let names: Vec<String> = (b'a'..=b'e').map(|c| format!("v{}", c as char)).collect();
            let views: Vec<Value> = names
                .iter()
                .map(|n| json!({"id": n, "entry": format!("dist/view/{n}.html"), "open": "dock"}))
                .collect();
            let asks: Vec<String> = names.iter().map(|n| format!("view:{n}")).collect();
            let mut m: Map<String, Value> = serde_json::from_str(m).unwrap();
            m.insert("views".into(), json!(views));
            let mut a = m["asks"].as_array().unwrap().clone();
            a.extend(asks.iter().map(|w| json!(w)));
            m.insert("asks".into(), json!(a));
            Value::Object(m).to_string()
        };
        let skills_n = |m: &str, n: u8| {
            let list: Vec<String> = (b'a'..b'a' + n)
                .map(|c| format!("skills/s{}/S.md", c as char))
                .collect();
            let asks: Vec<String> = (b'a'..b'a' + n)
                .map(|c| format!("skill:s{}", c as char))
                .collect();
            let mut m: Map<String, Value> = serde_json::from_str(m).unwrap();
            m.insert("skills".into(), json!(list));
            let mut a = m["asks"].as_array().unwrap().clone();
            a.extend(asks.iter().map(|w| json!(w)));
            m.insert("asks".into(), json!(a));
            Value::Object(m).to_string()
        };
        let cases: Vec<(&str, String, bool)> = vec![
            ("every field", full(), true),
            ("the bare table row", bare(), true),
            ("an adapter", adapter(), true),
            (
                "an adapter without a runtime",
                without(&adapter(), "runtime"),
                true,
            ),
            ("a major of one", set(&bare(), "plugin", json!(1)), false),
            ("a major of three", set(&bare(), "plugin", json!(3)), false),
            ("a major spelled", set(&bare(), "plugin", json!("2")), false),
            (
                "an erratum as a spec",
                set(&bare(), "spec", json!("2.0.0-r8.1")),
                false,
            ),
            (
                "a spec of another major",
                set(&bare(), "spec", json!("1.9.9-r0")),
                true,
            ),
            (
                "a field it does not know",
                set(&bare(), "license", json!("MIT")),
                false,
            ),
            ("no asks", without(&bare(), "asks"), false),
            (
                "a label of no characters",
                set(&bare(), "label", json!("")),
                false,
            ),
            (
                "a label over 24",
                set(&bare(), "label", json!("L".repeat(25))),
                false,
            ),
            (
                "a driver with no seconds",
                set(&bare(), "driver", json!("dist/driver/main.js")),
                false,
            ),
            (
                "seconds with no driver",
                set(&bare(), "timeout", json!(60)),
                false,
            ),
            ("seconds of no", set(&full(), "timeout", json!(0)), false),
            (
                "seconds over the most",
                set(&full(), "timeout", json!(601)),
                false,
            ),
            (
                "a kind of its own",
                set(&bare(), "kind", json!("worker")),
                false,
            ),
            (
                "a runtime of its own",
                set(&bare(), "runtime", json!("wasmtime")),
                false,
            ),
            (
                "component on a plugin",
                set(&bare(), "runtime", json!("component")),
                false,
            ),
            (
                "a plugin reaching the network",
                set(&bare(), "asks", json!(["http"])),
                false,
            ),
            (
                "a block on a plugin",
                set(&bare(), "adapter", adapter_block()),
                false,
            ),
            (
                "an adapter with no block",
                without(&adapter(), "adapter"),
                false,
            ),
            (
                "an adapter with a driver",
                set(&adapter(), "driver", json!("dist/driver/main.js")),
                false,
            ),
            (
                "three actions",
                set(
                    &full(),
                    "actions",
                    json!({
                "refresh": {"label": "Refresh"}, "ping": {"label": "Ping"}, "send": {"label": "Send"}}),
                ),
                false,
            ),
            ("no views named", set(&full(), "views", json!([])), false),
            ("five views", views5(&full()), false),
            ("nine skills", skills_n(&full(), 9), false),
            ("eight skills", skills_n(&bare(), 8), true),
            (
                "thirty-three asks",
                set(&bare(), "asks", json!(asks_of(33))),
                false,
            ),
            (
                "an ask named twice",
                set(&bare(), "asks", json!(["product", "product"])),
                false,
            ),
            (
                "a module's path with a trailing slash",
                set(
                    &full(),
                    "wasm",
                    json!({
                "score": {"path": "dist/wasm/score.wasm/"}}),
                ),
                false,
            ),
            (
                "a module's source with its slash",
                set(
                    &full(),
                    "wasm",
                    json!({
                "score": {"path": "dist/wasm/score.wasm", "source": "src/wasm/score/"}}),
                ),
                true,
            ),
            (
                "a module's source without one",
                set(
                    &full(),
                    "wasm",
                    json!({
                "score": {"path": "dist/wasm/score.wasm", "source": "src/wasm/score"}}),
                ),
                true,
            ),
            (
                "a driver with a trailing slash",
                set(&full(), "driver", json!("dist/driver/")),
                false,
            ),
            (
                "an entry outside dist/view",
                set(
                    &full(),
                    "views",
                    json!([
                {"id": "map", "entry": "dist/other/index.html", "open": "dock"}]),
                ),
                false,
            ),
            (
                "a view whose entry is a script",
                set(
                    &full(),
                    "views",
                    json!([
                {"id": "map", "entry": "dist/view/map.js", "open": "dock"}]),
                ),
                false,
            ),
            (
                "a view entry that is only the extension",
                set(
                    &full(),
                    "views",
                    json!([
                {"id": "map", "entry": "dist/view/.html", "open": "dock"}]),
                ),
                false,
            ),
            (
                "a view entry in a folder, named only the extension",
                set(
                    &full(),
                    "views",
                    json!([
                {"id": "map", "entry": "dist/view/a/.html", "open": "dock"}]),
                ),
                false,
            ),
            (
                "a view entry that is a page in a folder",
                set(
                    &full(),
                    "views",
                    json!([
                {"id": "map", "entry": "dist/view/map/index.html", "open": "dock"}]),
                ),
                true,
            ),
            (
                "a view id with a capital",
                set(
                    &full(),
                    "views",
                    json!([
                {"id": "Map", "entry": "dist/view/index.html", "open": "dock"}]),
                ),
                false,
            ),
            (
                "a library of a range",
                set(
                    &full(),
                    "vendor",
                    json!({
                "left-pad": {"version": "1.3.0", "upstream": "npm:left-pad@^1.3.0",
                             "files": {"index.js": sha()}}}),
                ),
                false,
            ),
            (
                "a library with no sha256",
                set(
                    &full(),
                    "vendor",
                    json!({
                "left-pad": {"version": "1.3.0", "upstream": "npm:left-pad@1.3.0",
                             "files": {"index.js": "abc"}}}),
                ),
                false,
            ),
            (
                "an origin with a pattern",
                set(
                    &full(),
                    "origins",
                    json!({
                "api": {"url": "https://*.example.com", "credential": false,
                        "methods": ["GET"], "body": "none"}}),
                ),
                false,
            ),
            (
                "an origin over http",
                set(
                    &full(),
                    "origins",
                    json!({
                "api": {"url": "http://api.example.com", "credential": false,
                        "methods": ["GET"], "body": "none"}}),
                ),
                false,
            ),
            (
                "an origin with a path",
                set(
                    &full(),
                    "origins",
                    json!({
                "api": {"url": "https://api.example.com/x", "credential": false,
                        "methods": ["GET"], "body": "none"}}),
                ),
                false,
            ),
            (
                "a method in lower case",
                set(
                    &full(),
                    "origins",
                    json!({
                "api": {"url": "https://api.example.com", "credential": false,
                        "methods": ["get"], "body": "none"}}),
                ),
                false,
            ),
            (
                "an origin with no method",
                set(
                    &full(),
                    "origins",
                    json!({
                "api": {"url": "https://api.example.com", "credential": false,
                        "methods": [], "body": "none"}}),
                ),
                false,
            ),
            (
                "a body of unbounded",
                set(
                    &full(),
                    "origins",
                    json!({
                "api": {"url": "https://api.example.com", "credential": false,
                        "methods": ["GET"], "body": "unbounded"}}),
                ),
                false,
            ),
            (
                "a solid with no view",
                set(&bare(), "solid", json!("2.0.3")),
                false,
            ),
            (
                "an unknown realm",
                set(
                    &adapter(),
                    "adapter",
                    json!({
                "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
                "realms": ["code-host", "forge"], "ports": ["status"], "credential": "github"}),
                ),
                false,
            ),
            (
                "a realm twice",
                set(
                    &adapter(),
                    "adapter",
                    json!({
                "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
                "realms": ["tickets", "tickets"], "ports": ["status"], "credential": "github"}),
                ),
                false,
            ),
            (
                "the three realms",
                set(
                    &adapter(),
                    "adapter",
                    json!({
                "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
                "realms": ["code-host", "issues", "tickets"], "ports": ["status"], "credential": "github"}),
                ),
                true,
            ),
            (
                "seventeen ports",
                set(
                    &adapter(),
                    "adapter",
                    json!({
                "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
                "realms": ["issues"], "ports": (1..=17).map(|i| format!("p{i}")).collect::<Vec<_>>(), "credential": "github"}),
                ),
                false,
            ),
            (
                "sixteen ports",
                set(
                    &adapter(),
                    "adapter",
                    json!({
                "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
                "realms": ["issues"], "ports": (1..=16).map(|i| format!("p{i}")).collect::<Vec<_>>(), "credential": "github"}),
                ),
                true,
            ),
            // #4145: the version line, what it requires, and its place.
            ("a version", set(&bare(), "version", json!("1.2.3")), true),
            (
                "a version of two numbers",
                set(&bare(), "version", json!("1.2")),
                false,
            ),
            (
                "a version with its v",
                set(&bare(), "version", json!("v1.2.3")),
                false,
            ),
            (
                "a pre-release version",
                set(&bare(), "version", json!("1.2.3-rc.1")),
                false,
            ),
            (
                "a version with a leading zero",
                set(&bare(), "version", json!("1.02.3")),
                false,
            ),
            (
                "a version of nine digits",
                set(&bare(), "version", json!("999999999.0.0")),
                true,
            ),
            (
                "a version of ten digits",
                set(&bare(), "version", json!("1000000000.0.0")),
                false,
            ),
            (
                "a version as a number",
                set(&bare(), "version", json!(1)),
                false,
            ),
            (
                "every part required",
                set(
                    &bare(),
                    "requires",
                    json!({"tehas": "2.1", "industry": "2.1", "obeya": "1.1"}),
                ),
                true,
            ),
            (
                "an annex required by name",
                set(
                    &bare(),
                    "requires",
                    json!({"yokoten": "1.0", "bodyshop": "0.4"}),
                ),
                true,
            ),
            (
                "a part off the grammar",
                set(&bare(), "requires", json!({"Yokoten": "1.0"})),
                false,
            ),
            (
                "a part of two hyphens",
                set(&bare(), "requires", json!({"a--b": "1.0"})),
                false,
            ),
            (
                "the annex word as a part",
                set(&bare(), "requires", json!({"annex": "1.0"})),
                false,
            ),
            (
                "a range required",
                set(&bare(), "requires", json!({"tehas": ">=2.1"})),
                false,
            ),
            (
                "a patch required",
                set(&bare(), "requires", json!({"tehas": "2.1.0"})),
                false,
            ),
            (
                "a major alone required",
                set(&bare(), "requires", json!({"tehas": "2"})),
                false,
            ),
            (
                "ten digits required",
                set(&bare(), "requires", json!({"tehas": "1000000000.0"})),
                false,
            ),
            (
                "nothing required",
                set(&bare(), "requires", json!({})),
                false,
            ),
            (
                "requires as a list",
                set(&bare(), "requires", json!(["tehas"])),
                false,
            ),
            ("views in groups", placed(), true),
            (
                "a view of another area",
                set(
                    &full(),
                    "views",
                    json!([{"id": "map", "entry": "dist/view/m.html", "open": "dock", "area": "side"}]),
                ),
                false,
            ),
            (
                "a view of a negative order",
                set(
                    &full(),
                    "views",
                    json!([{"id": "map", "entry": "dist/view/m.html", "open": "dock", "order": -1}]),
                ),
                false,
            ),
            (
                "a view of a fractional order",
                set(
                    &full(),
                    "views",
                    json!([{"id": "map", "entry": "dist/view/m.html", "open": "dock", "order": 1.5}]),
                ),
                false,
            ),
            (
                "a view of the largest order",
                set(
                    &full(),
                    "views",
                    json!([{"id": "map", "entry": "dist/view/m.html", "open": "dock", "order": u64::MAX}]),
                ),
                true,
            ),
            (
                "a view's group of a capital",
                set(
                    &full(),
                    "views",
                    json!([{"id": "map", "entry": "dist/view/m.html", "open": "dock", "group": "Tools"}]),
                ),
                false,
            ),
            (
                "groups with no view",
                set(
                    &bare(),
                    "groups",
                    json!([{"id": "tools", "title": "Tools", "area": "top", "order": 1}]),
                ),
                false,
            ),
            (
                "no groups named",
                set(&placed(), "groups", json!([])),
                false,
            ),
            (
                "five groups",
                set(
                    &full(),
                    "groups",
                    json!(["a", "b", "c", "d", "e"]
                        .iter()
                        .map(|id| json!({"id": id, "title": id, "area": "top", "order": 1}))
                        .collect::<Vec<_>>()),
                ),
                false,
            ),
            (
                "four groups",
                set(
                    &full(),
                    "groups",
                    json!(["a", "b", "c", "d"]
                        .iter()
                        .map(|id| json!({"id": id, "title": id, "area": "top", "order": 1}))
                        .collect::<Vec<_>>()),
                ),
                true,
            ),
            (
                "a group with no order",
                set(
                    &full(),
                    "groups",
                    json!([{"id": "tools", "title": "Tools", "area": "top"}]),
                ),
                false,
            ),
            (
                "a group with no area",
                set(
                    &full(),
                    "groups",
                    json!([{"id": "tools", "title": "Tools", "order": 1}]),
                ),
                false,
            ),
            (
                "a group with a field of a view",
                set(
                    &full(),
                    "groups",
                    json!([{"id": "tools", "title": "Tools", "area": "top", "order": 1, "open": "dock"}]),
                ),
                false,
            ),
            (
                "a group's title over 24",
                set(
                    &full(),
                    "groups",
                    json!([{"id": "tools", "title": "T".repeat(25), "area": "top", "order": 1}]),
                ),
                false,
            ),
            (
                "an adapter with groups",
                set(
                    &adapter(),
                    "groups",
                    json!([{"id": "tools", "title": "Tools", "area": "top", "order": 1}]),
                ),
                false,
            ),
            (
                "an adapter with a version and requires",
                set(
                    &set(&adapter(), "version", json!("1.0.0")),
                    "requires",
                    json!({"tehas": "2.1"}),
                ),
                true,
            ),
            (
                "an adapter with its kit stood together",
                kit(true, true),
                true,
            ),
            (
                "an adapter with empty actions",
                set(&adapter(), "actions", json!({})),
                true,
            ),
            (
                "an adapter with empty skills",
                set(&adapter(), "skills", json!([])),
                true,
            ),
            (
                "an adapter with empty hooks",
                set(&adapter(), "hooks", json!([])),
                true,
            ),
            (
                "an adapter with empty view modules",
                set(&adapter(), "view_wasm", json!({})),
                true,
            ),
            (
                "a plugin with empty skills",
                set(&bare(), "skills", json!([])),
                true,
            ),
            ("a world of three numbers", at_world("3.1.0"), true),
            ("a world of a pre-release", at_world("3.1.0-rc.1"), true),
            ("a world of a build", at_world("3.1.0+1"), true),
            ("a world of both", at_world("3.1.0-rc.1+5"), true),
            ("a world of a bare dash", at_world("3.1.0-"), false),
            ("a world of a bare plus", at_world("3.1.0+"), false),
            ("a world of two builds", at_world("3.1.0+a+b"), false),
            ("a world with a slash", at_world("3.1.0-rc/x"), false),
            ("a world with a line break", at_world("3.1.0-rc\nx"), false),
            ("a world of four numbers", at_world("3.1.0.1"), false),
            ("a world of two numbers", at_world("3.1-rc.1"), false),
            (
                "a pre-release as long as a version may be",
                at_world(&format!("3.1.0-{}", "a".repeat(super::VERSION_MAX - 6))),
                true,
            ),
            (
                "a pre-release longer than a version may be",
                at_world(&format!("3.1.0-{}", "a".repeat(super::VERSION_MAX - 5))),
                false,
            ),
            (
                "an adapter with an action",
                set(&adapter(), "actions", json!({"refresh": {"label": "a"}})),
                false,
            ),
            (
                "an adapter with a skill",
                set(&adapter(), "skills", json!(["skills/a"])),
                false,
            ),
            (
                "a world as long as a version may be",
                at_world(&format!("3.1.{}", "1".repeat(super::VERSION_MAX - 4))),
                true,
            ),
            (
                "a world longer than a version may be",
                at_world(&format!("3.1.{}", "1".repeat(super::VERSION_MAX - 3))),
                false,
            ),
            ("an origin of a name", at_origin("api.example.com"), true),
            ("an origin of one label", at_origin("localhost"), true),
            (
                "an origin with a digit in its last label",
                at_origin("example.c0m"),
                true,
            ),
            (
                "an origin with a label of 63",
                at_origin(&format!("{}.example", "a".repeat(63))),
                true,
            ),
            (
                "an origin with a label of 64",
                at_origin(&format!("{}.example", "a".repeat(64))),
                false,
            ),
            ("an origin of an address", at_origin("192.0.2.1"), false),
            ("an origin of one number", at_origin("2130706433"), false),
            (
                "an origin that ends in hex",
                at_origin("example.0x1"),
                false,
            ),
            ("an origin that ends in 0x", at_origin("example.0x"), false),
            (
                "an origin with a label that starts with a digit",
                at_origin("1.example.com"),
                false,
            ),
            (
                "a credential with a slash",
                in_adapter("credential", json!("a/b")),
                false,
            ),
            (
                "a credential with a space",
                in_adapter("credential", json!("a b")),
                false,
            ),
            (
                "a credential with a line break",
                in_adapter("credential", json!("a\nb")),
                false,
            ),
            (
                "a credential of marks",
                in_adapter("credential", json!("git-hub_app.2")),
                true,
            ),
            (
                "a container host named twice",
                in_adapter("container_hosts", json!(["a.example", "a.example"])),
                true,
            ),
            ("an origin's id of a capital", origin_id("API"), false),
            ("an origin's id of 64", origin_id(&"a".repeat(64)), true),
            ("an origin's id of 65", origin_id(&"a".repeat(65)), false),
            (
                "a label with a line break",
                set(&bare(), "label", json!("a\nb")),
                false,
            ),
            (
                "a label with a line separator",
                set(&bare(), "label", json!("a\u{2028}b")),
                false,
            ),
            (
                "an action's label with a tab",
                set(&full(), "actions", json!({"refresh": {"label": "a\tb"}})),
                false,
            ),
            (
                "a group's title with a line break",
                set(
                    &full(),
                    "groups",
                    json!([{"id": "tools", "title": "a\nb", "area": "top", "order": 1}]),
                ),
                false,
            ),
            (
                "both kinds of schedule",
                asks(&["every:1h", "clock:daily@06:00"]),
                false,
            ),
            (
                "four clock words",
                asks(&[
                    "clock:mon@06:00",
                    "clock:tue@06:00",
                    "clock:wed@06:00",
                    "clock:thu@06:00",
                ]),
                true,
            ),
            (
                "five clock words",
                asks(&[
                    "clock:mon@06:00",
                    "clock:tue@06:00",
                    "clock:wed@06:00",
                    "clock:thu@06:00",
                    "clock:fri@06:00",
                ]),
                false,
            ),
            (
                "59 minutes with a model",
                asks(&["model:1000", "every:59m"]),
                false,
            ),
            (
                "90 minutes with a model",
                asks(&["model:1000", "every:90m"]),
                true,
            ),
            (
                "an hour with a model",
                asks(&["model:1000", "every:1h"]),
                true,
            ),
            (
                "5 minutes with no budget",
                asks(&["model:images", "every:5m"]),
                true,
            ),
            ("a kit hash with no names", kit(true, false), false),
            ("kit names with no hash", kit(false, true), false),
            ("a kit hash of capitals", kit_hash(&"A".repeat(64)), false),
            (
                "a kit hash short of its length",
                kit_hash(&"a".repeat(63)),
                false,
            ),
            ("no kit names", kit_names(&[]), false),
            ("a ninth kit name", kit_names_nine(), false),
            ("a kit name of capitals", kit_names(&["Build"]), false),
            (
                "a kit name named twice",
                kit_names(&["build", "build"]),
                false,
            ),
            (
                "a kit hash with its names stood null",
                kit_null_one("kit_names"),
                false,
            ),
            (
                "kit names with their hash stood null",
                kit_null_one("kit_sha256"),
                false,
            ),
            ("a kit pair both stood null", kit_null_both(), false),
            (
                "a kit hash stood null alone",
                kit_null_alone("kit_sha256"),
                false,
            ),
            (
                "an adapter docs stood null",
                adapter_field_null("docs"),
                false,
            ),
            (
                "an adapter git root stood null",
                adapter_field_null("git_root"),
                false,
            ),
            (
                "adapter container hosts stood null",
                adapter_field_null("container_hosts"),
                false,
            ),
            (
                "adapter token shapes stood null",
                adapter_field_null("token_shapes"),
                false,
            ),
            (
                "an adapter settle time stood null",
                adapter_field_null("settle_seconds"),
                false,
            ),
            ("a settle time of 1", settle_seconds("1"), true),
            ("a settle time of 600", settle_seconds("600"), true),
            ("a settle time of 0", settle_seconds("0"), false),
            ("a settle time of 601", settle_seconds("601"), false),
            ("a settle time of 1.5", settle_seconds("1.5"), false),
            (
                "a settle time in a string",
                settle_seconds(r#""60""#),
                false,
            ),
        ];
        let mut wrong = Vec::new();
        for (what, m, accepts) in cases {
            let m: Value = serde_json::from_str(&m).unwrap();
            for (who, took) in [("schema", fits(&m, &s)), ("reader", value(&m).is_ok())] {
                if took != accepts {
                    wrong.push(format!("{what}: the {who} says {took}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A field outside the table is refused naming it. The 1.x names are the
    /// ones an author will reach for, so each is said; the decision was that
    /// the block is not silently upgraded, and nothing can reach it.
    #[test]
    fn a_field_it_does_not_know_is_refused() {
        for key in [
            "license", "build", "kit", "view", "tools", "needs", "skilz", "PLUGIN",
        ] {
            let m = set(&bare(), key, json!("x"));
            refuses(&m, &format!("{key}: no field of manifest version 2"));
        }
        reads(&bare());
    }

    /// Each missing required field is named, all five at once.
    #[test]
    fn every_required_field_is_named_when_missing() {
        for key in super::REQUIRED {
            let errs = refuses(&without(&bare(), key), "required and missing");
            assert!(
                errs.iter().any(|e| e.starts_with(&format!("{key}:"))),
                "{key}: {errs:?}"
            );
        }
    }

    /// The major is refused, never upgraded, and the reason names it so the
    /// author sees which manifest the host reads. `plugin: 1` is the case
    /// that matters: an old manifest stays an old manifest.
    #[test]
    fn the_major_is_refused_naming_the_major() {
        let errs = refuses(&set(&bare(), "plugin", json!(1)), "plugin is 1");
        assert!(
            errs.iter()
                .any(|e| e.contains("this tehas reads manifest version 2")),
            "{errs:?}"
        );
        refuses(&set(&bare(), "plugin", json!(3)), "plugin is 3");
        refuses(&set(&bare(), "plugin", json!("2")), "plugin is \"2\"");
        reads(&set(&bare(), "plugin", json!(2)));
    }

    /// The version is `<major>.<minor>.<patch>-r<revision>` exactly. An
    /// erratum's dotted number is never a spec value (#3381), so
    /// `2.0.0-r8.1` is refused and `2.0.0-r8` is read, errata included.
    #[test]
    fn the_version_names_its_revision_and_no_erratum() {
        refuses(
            &set(&bare(), "spec", json!("2.0.0-r8.1")),
            "spec \"2.0.0-r8.1\": not <major>.<minor>.<patch>-r<revision>",
        );
        refuses(&set(&bare(), "spec", json!("2.0.0")), "-r<revision>");
        refuses(&set(&bare(), "spec", json!("2.0-r8")), "-r<revision>");
        reads(&set(&bare(), "spec", json!("2.0.0-r8")));
        reads(&set(&bare(), "spec", json!("2.0.0-r0")));
    }

    /// `kind` admits the table's two words; `runtime component` belongs to
    /// an adapter alone, and the adapter block belongs to an adapter alone.
    #[test]
    fn kind_and_runtime_admit_only_the_tables_words() {
        refuses(&set(&bare(), "kind", json!("worker")), "kind \"worker\"");
        refuses(
            &set(&bare(), "runtime", json!("wasmtime")),
            "runtime \"wasmtime\"",
        );
        reads(&set(&bare(), "kind", json!("plugin")));
        reads(&set(&bare(), "runtime", json!("starlingmonkey")));
        let a = reads(&adapter());
        assert_eq!(a.kind, Kind::Adapter);
        assert_eq!(a.runtime, Runtime::Component);
        assert!(a.adapter.is_some());
        // An adapter's block, and none of the driver's parts.
        refuses(
            &set(
                &adapter(),
                "views",
                json!([{"id": "map", "entry": "dist/view/index.html", "open": "dock"}]),
            ),
            "views: an adapter has no views",
        );
        refuses(&without(&adapter(), "adapter"), "adapter is missing");
        refuses(
            &set(&bare(), "adapter", adapter_block()),
            "the block is an adapter's",
        );
    }

    /// A driver and its seconds name each other: one without the other means
    /// something the manifest cannot say.
    #[test]
    fn a_driver_and_its_seconds_come_together() {
        refuses(
            &set(&bare(), "driver", json!("dist/driver/main.js")),
            "timeout is missing",
        );
        refuses(&set(&bare(), "timeout", json!(60)), "driver is missing");
        let mut both: Map<String, Value> =
            serde_json::from_str(&set(&bare(), "driver", json!("dist/driver/main.js"))).unwrap();
        both.insert("timeout".into(), json!(60));
        let both = Value::Object(both).to_string();
        let m = reads(&both);
        assert_eq!(
            (m.driver.as_deref(), m.timeout),
            (Some("dist/driver/main.js"), Some(60))
        );
    }

    /// A key of the pair given `null` is said once, by its own rule: the
    /// key is there, so the pair rule stays silent. An absent key is
    /// still said as missing.
    #[test]
    fn a_null_of_the_pair_is_said_once_and_an_absent_one_is_missing() {
        let out = refuses(
            &set(&full(), "timeout", json!(null)),
            "timeout null: out of the table's bounds, 1 to 600 whole seconds",
        );
        assert!(!out.iter().any(|r| r.contains("is missing")), "{out:?}");
        let out = refuses(
            &set(&full(), "driver", json!(null)),
            "driver: expected a path",
        );
        assert!(!out.iter().any(|r| r.contains("is missing")), "{out:?}");
        refuses(
            &without(&full(), "timeout"),
            "timeout is missing: a driver runs, and a run has seconds",
        );
        refuses(
            &without(&full(), "driver"),
            "driver is missing: only a run has seconds to give",
        );
    }

    /// The seconds of a run, within the table's bounds both ways.
    #[test]
    fn the_seconds_are_within_the_tables_bounds() {
        refuses(
            &set(&full(), "timeout", json!(0)),
            "out of the table's bounds",
        );
        refuses(
            &set(&full(), "timeout", json!(601)),
            "out of the table's bounds",
        );
        refuses(
            &set(&full(), "timeout", json!("600")),
            "out of the table's bounds",
        );
        // A float is not whole seconds, not even one that is whole: the
        // rule 2.0's differential held and named.
        refuses(
            &set(&full(), "timeout", json!(600.0)),
            "out of the table's bounds",
        );
        assert_eq!(
            reads(&set(&full(), "timeout", json!(600))).timeout,
            Some(600)
        );
        assert_eq!(reads(&set(&full(), "timeout", json!(1))).timeout, Some(1));
    }

    /// A label is one line of 1 to 24 characters. The near miss at the
    /// bound is the point: 24 read, 25 refused.
    #[test]
    fn the_label_is_one_line_of_its_bound() {
        refuses(
            &set(&bare(), "label", json!("L".repeat(25))),
            "expected 1 to 24 characters",
        );
        refuses(
            &set(&bare(), "label", json!("a\nb")),
            "a control character or a line break",
        );
        assert_eq!(
            reads(&set(&bare(), "label", json!("L".repeat(24)))).label,
            "L".repeat(24)
        );
    }

    /// Each action's id is asked as `action:<id>`; the pairing is what makes
    /// a press a thing the host agreed to. The counter-assertion adds the
    /// ask to the same manifest and reads it.
    #[test]
    fn an_action_is_asked_by_name_and_keeps_the_cap() {
        let asks = |m: &str| {
            serde_json::from_str::<Map<String, Value>>(m).unwrap()["asks"]
                .as_array()
                .unwrap()
                .clone()
        };
        let one = json!({"refresh": {"label": "Refresh"}});
        refuses(
            &set(
                &set(&full(), "actions", one.clone()),
                "asks",
                json!(["product"]),
            ),
            "the action refresh needs the ask action:refresh",
        );
        reads(&set(&full(), "actions", one));
        let three = json!({
            "refresh": {"label": "Refresh"},
            "ping": {"label": "Ping"},
            "send": {"label": "Send"}
        });
        let mut k = asks(&full());
        k.push(json!("action:ping"));
        k.push(json!("action:send"));
        refuses(
            &set(&set(&full(), "actions", three), "asks", json!(k)),
            "actions: at most 2",
        );
        let two = json!({"refresh": {"label": "Refresh"}, "ping": {"label": "Ping"}});
        let mut k = asks(&full());
        k.push(json!("action:ping"));
        reads(&set(&set(&full(), "actions", two), "asks", json!(k)));
        refuses(
            &set(&full(), "actions", json!({"Refresh": {"label": "Refresh"}})),
            "expected 1 to 16 characters of a-z and -",
        );
        let mut k = asks(&full());
        k.push(json!("action:re-fresh"));
        refuses(
            &set(
                &set(
                    &full(),
                    "actions",
                    json!({"re-fresh": {"label": "L".repeat(25)}}),
                ),
                "asks",
                json!(k.clone()),
            ),
            "label: expected 1 to 24 characters",
        );
        reads(&set(
            &set(&full(), "actions", json!({"re-fresh": {"label": "Again"}})),
            "asks",
            json!(k),
        ));
    }

    /// Each view's id is asked as `view:<id>`; the counter-assertion is the
    /// same manifest with the ask. The bound is held from both sides: four
    /// read, five refused, none named.
    #[test]
    fn a_view_is_asked_by_name_and_keeps_the_cap() {
        let one = json!([{"id": "map", "entry": "dist/view/map.html", "open": "dock"}]);
        refuses(
            &set(
                &set(&full(), "views", one.clone()),
                "asks",
                json!(["product"]),
            ),
            "the view map needs the ask view:map",
        );
        reads(&set(&full(), "views", one.clone()));
        refuses(
            &set(&full(), "views", json!([])),
            "views: expected 1 to 4 views",
        );
        let five: Vec<Value> = (b'a'..=b'e')
            .map(|c| {
                let n = format!("v{}", c as char);
                json!({"id": n, "entry": format!("dist/view/{n}.html"), "open": "dock"})
            })
            .collect();
        let mut k: Vec<String> = (b'a'..=b'e')
            .map(|c| format!("view:v{}", c as char))
            .collect();
        let mut asks = serde_json::from_str::<Value>(&full()).unwrap()["asks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect::<Vec<_>>();
        asks.append(&mut k);
        refuses(
            &set(&set(&full(), "views", json!(five)), "asks", json!(asks)),
            "views: expected 1 to 4",
        );
        let four: Vec<Value> = (b'a'..=b'd')
            .map(|c| {
                let n = format!("v{}", c as char);
                json!({"id": n, "entry": format!("dist/view/{n}.html"), "open": "full"})
            })
            .collect();
        let mut asks: Vec<String> = (b'a'..=b'd')
            .map(|c| format!("view:v{}", c as char))
            .collect();
        let mut base: Vec<String> = serde_json::from_str::<Value>(&full()).unwrap()["asks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .filter(|w| !w.starts_with("view:"))
            .collect();
        base.append(&mut asks);
        let m = reads(&set(
            &set(&full(), "views", json!(four)),
            "asks",
            json!(base),
        ));
        assert_eq!(m.views[3].open, Open::Full);
        // The same id twice, and the same entry twice, are said.
        refuses(
            &set(
                &full(),
                "views",
                json!([
                {"id": "map", "entry": "dist/view/a.html", "open": "dock"},
                {"id": "map", "entry": "dist/view/b.html", "open": "dock"}]),
            ),
            "the view map is there twice",
        );
        refuses(
            &set(
                &full(),
                "views",
                json!([
                {"id": "map", "entry": "dist/view/a.html", "open": "dock"},
                {"id": "notes", "entry": "dist/view/a.html", "open": "dock"}]),
            ),
            "dist/view/a.html is the view map's too",
        );
        // A trailing slash is a folder, and a view's entry is a file.
        refuses(
            &set(
                &full(),
                "views",
                json!([
                {"id": "map", "entry": "dist/view/", "open": "dock"}]),
            ),
            "no trailing /",
        );
        let _ = one;
    }

    /// A view's entry is an HTML page the host frames: a `.html` file
    /// under `dist/view/` whose name is more than the extension. The page
    /// check runs only after the path check, so each refusal is one line.
    #[test]
    fn a_view_entry_is_an_html_page_the_host_frames() {
        // solid left out: with no view read it would say its own line.
        let refused = |entry: &str| {
            refuses(
                &set(
                    &without(&full(), "solid"),
                    "views",
                    json!([{"id": "map", "entry": entry, "open": "dock"}]),
                ),
                "expected an HTML page under dist/view/",
            )
        };
        for entry in [
            "dist/view/map.js",
            "dist/view/.html",
            "dist/view/a/.html",
            "dist/view/map.htm",
            "dist/view/map.xhtml",
        ] {
            let errs = refused(entry);
            assert_eq!(errs.len(), 1, "{entry}: {errs:?}");
        }
        reads(&set(
            &full(),
            "views",
            json!([
                {"id": "map", "entry": "dist/view/map/index.html", "open": "dock"}]),
        ));
        reads(&set(
            &full(),
            "views",
            json!([
                {"id": "map", "entry": "dist/view/.map.html", "open": "dock"}]),
        ));
        // An entry outside dist/view/ stays the path check's: one line,
        // not the page check's too.
        let errs = refuses(
            &set(
                &without(&full(), "solid"),
                "views",
                json!([
                    {"id": "map", "entry": "dist/other/map.js", "open": "dock"}]),
            ),
            "expected a file under dist/view/",
        );
        assert_eq!(errs.len(), 1, "{errs:?}");
    }

    /// A skill is a `.md` under `skills/`, in a folder of its own, asked as
    /// `skill:<id>` by the folder's name. Eight read, nine are refused.
    #[test]
    fn a_skill_is_a_dot_md_in_its_folder_and_needs_its_ask() {
        refuses(
            &set(
                &set(&full(), "skills", json!(["skills/grill/GRILL.md"])),
                "asks",
                json!(["product"]),
            ),
            "the skill grill needs the ask skill:grill",
        );
        reads(&set(&full(), "skills", json!(["skills/grill/GRILL.md"])));
        refuses(
            &set(&full(), "skills", json!(["skills/grill/GRILL.txt"])),
            "or a .md file under skills/",
        );
        // std5 names a skill by its folder: the same skill, read as its file.
        let asked = |id: &str, skills: Value| {
            let m = set(&full(), "skills", skills);
            set(
                &m,
                "asks",
                json!([
                    format!("skill:{id}"),
                    "action:refresh",
                    "view:map",
                    "view:notes"
                ]),
            )
        };
        for id in ["grill", "greet2", "a-name-of-more-than-16"] {
            let m = asked(id, json!([format!("skills/{id}")]));
            let m = reads(&set(&m, "hooks", json!([])));
            assert_eq!(m.skills, [format!("skills/{id}/SKILL.md")]);
        }
        for other in ["skills/grill/SKILL.md", "skills/grill/GRILL.md"] {
            refuses(
                &asked("grill", json!(["skills/grill", other])),
                "is there twice",
            );
            refuses(
                &asked("grill", json!([other, "skills/grill"])),
                "is there twice",
            );
        }
        let long = "a".repeat(64);
        let ask = format!("needs the ask skill:{long}");
        refuses(&asked("grill", json!([format!("skills/{long}")])), &ask);
        refuses(
            &asked("grill", json!(["skills/greet2"])),
            "needs the ask skill:greet2",
        );
        for not in [
            "skills/Grill",
            "skills/a/b",
            "skills/grill.txt",
            "skills/a_b",
        ] {
            refuses(&asked("grill", json!([not])), "expected a skill's folder");
        }
        // The id is the folder the file is in: a file straight under
        // skills/ would be the skill "skills", and must be asked as that.
        refuses(
            &set(&full(), "skills", json!(["skills/GRILL.md"])),
            "the skill skills needs the ask skill:skills",
        );
        let nine: Vec<String> = (b'a'..b'a' + 9)
            .map(|c| format!("skills/s{}/S.md", c as char))
            .collect();
        let nine_asks: Vec<String> = (b'a'..b'a' + 9)
            .map(|c| format!("skill:s{}", c as char))
            .collect();
        refuses(
            &set(
                &set(&full(), "skills", json!(nine)),
                "asks",
                json!(nine_asks),
            ),
            "skills: at most 8",
        );
        let eight: Vec<String> = (b'a'..b'a' + 8)
            .map(|c| format!("skills/s{}/S.md", c as char))
            .collect();
        let mut asks: Vec<String> = serde_json::from_str::<Value>(&full()).unwrap()["asks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        asks.extend((b'a'..b'a' + 8).map(|c| format!("skill:s{}", c as char)));
        reads(&set(
            &set(&full(), "skills", json!(eight)),
            "asks",
            json!(asks),
        ));
    }

    /// A hook's point is asked by the same word it carries, and 1.x's cap of
    /// one is gone (dropped: it held a single event, and 2.2 names points
    /// freely), so two asked points are read.
    #[test]
    fn a_hook_is_asked_by_name_and_no_longer_capped() {
        let one = json!([{"at": "hook:after:change.offered", "entry": "dist/hook/main.js"}]);
        refuses(
            &set(
                &set(&full(), "hooks", one.clone()),
                "asks",
                json!(["product"]),
            ),
            "the hook hook:after:change.offered needs the ask hook:after:change.offered",
        );
        reads(&set(&full(), "hooks", one.clone()));
        // The table writes the point as hook:<when>:<event>; the bare form is
        // refused, the prefixed one read — the counter-assertion in the pair.
        refuses(
            &set(
                &full(),
                "hooks",
                json!([{"at": "after:change.offered", "entry": "dist/hook/main.js"}]),
            ),
            "expected hook:<when>:<event>",
        );
        let two = json!([
            {"at": "hook:after:change.offered", "entry": "dist/hook/after.js"},
            {"at": "hook:before:cycle.started", "entry": "dist/hook/before.js"}]);
        let mut asks: Vec<String> = serde_json::from_str::<Value>(&full()).unwrap()["asks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        asks.push("hook:before:cycle.started".to_string());
        reads(&set(&set(&full(), "hooks", two), "asks", json!(asks)));
        // An entry it does not ask for is refused naming the ask.
        refuses(
            &set(
                &full(),
                "hooks",
                json!([{"at": "hook:before:cycle.started", "entry": "dist/hook/before.js"}]),
            ),
            "needs the ask hook:before:cycle.started",
        );
        let _ = one;
    }

    /// The gate of a cycle start: of a manifest's hooks the poll's gate
    /// step selects the ones that stand before a cycle starts, by the
    /// point's whole word, and nothing else.
    #[test]
    fn the_gate_of_a_manifest_selects_the_cycle_started_hooks() {
        use super::{cycle_started_hooks, Hook};
        let two = json!([
            {"at": "hook:after:change.offered", "entry": "dist/hook/after.js"},
            {"at": "hook:before:cycle.started", "entry": "dist/hook/before.js"}]);
        let mut asks: Vec<String> = serde_json::from_str::<Value>(&full()).unwrap()["asks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        asks.push("hook:before:cycle.started".to_string());
        let m = reads(&set(&set(&full(), "hooks", two), "asks", json!(asks)));
        let gate = cycle_started_hooks(&m);
        assert_eq!(gate.len(), 1, "one gate hook of two hooks");
        assert_eq!(
            gate[0],
            Hook {
                at: "hook:before:cycle.started".to_string(),
                entry: "dist/hook/before.js".to_string(),
            }
        );
        // The full manifest's one hook is the change-offered one: the gate
        // selects nothing of it, so a plugin without the point never meets
        // the door.
        let plain = reads(&full());
        assert!(
            cycle_started_hooks(&plain).is_empty(),
            "the plain manifest has no gate hook"
        );
    }

    /// The one module the door runs as a component: the `entry` of the
    /// first hook at the point, when the `wasm` list holds that path. A
    /// JavaScript entry, an entry the list does not hold, a hook at no
    /// point, and a later hook at the point all name none: vetting and
    /// the gate ask this one question, so they cannot disagree about
    /// which listed module is a component.
    #[test]
    fn the_gate_component_is_the_gate_hooks_listed_wasm_entry() {
        use super::gate_component;
        let mut asks: Vec<String> = serde_json::from_str::<Value>(&full()).unwrap()["asks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        asks.push("hook:before:cycle.started".to_string());
        let gated = |hooks: Value, wasm: Value| {
            reads(&set(
                &set(&set(&full(), "hooks", hooks), "asks", json!(asks.clone())),
                "wasm",
                wasm,
            ))
        };
        let point = "hook:before:cycle.started";
        let listed = json!({"gate": {"path": "dist/wasm/gate.wasm"}});
        // The point, its entry listed under wasm: the component.
        let m = gated(
            json!([{"at": point, "entry": "dist/wasm/gate.wasm"}]),
            listed.clone(),
        );
        assert_eq!(gate_component(&m), Some("dist/wasm/gate.wasm"));
        // A JavaScript entry: the gate runs a script, no component.
        let m = gated(
            json!([{"at": point, "entry": "dist/hook/before.js"}]),
            listed.clone(),
        );
        assert_eq!(gate_component(&m), None);
        // An entry the wasm list does not hold: nothing to run.
        let m = gated(
            json!([{"at": point, "entry": "dist/wasm/gate.wasm"}]),
            json!({"score": {"path": "dist/wasm/score.wasm"}}),
        );
        assert_eq!(gate_component(&m), None);
        // A hook at another point names nothing the gate runs, even when
        // its entry is a listed module.
        let m = gated(
            json!([{"at": "hook:after:change.offered", "entry": "dist/wasm/gate.wasm"}]),
            listed.clone(),
        );
        assert_eq!(gate_component(&m), None);
        // Only the hook at the front: the gate asks of it alone, so a
        // second hook's listed component is no component of the gate.
        let m = gated(
            json!([
                {"at": point, "entry": "dist/hook/before.js"},
                {"at": point, "entry": "dist/wasm/gate.wasm"}
            ]),
            json!({"gate": {"path": "dist/wasm/gate.wasm"},
                   "score": {"path": "dist/wasm/score.wasm"}}),
        );
        assert_eq!(gate_component(&m), None);
        // No hook at the point at all.
        let plain = reads(&full());
        assert_eq!(gate_component(&plain), None);
    }

    /// `source` names a folder, so a trailing slash is one spelling of it;
    /// every other path is a file and refuses one. The class is the point:
    /// the boundary is proven at each of the four file-shaped fields.
    #[test]
    fn a_source_is_a_folder_and_a_path_is_a_file() {
        reads(&set(
            &full(),
            "wasm",
            json!({"score": {"path": "dist/wasm/score.wasm", "source": "src/wasm/score"}}),
        ));
        reads(&set(
            &full(),
            "wasm",
            json!({"score": {"path": "dist/wasm/score.wasm", "source": "src/wasm/score/"}}),
        ));
        refuses(
            &set(
                &full(),
                "wasm",
                json!({"score": {"path": "dist/wasm/score.wasm/"}}),
            ),
            "no trailing /",
        );
        refuses(
            &set(
                &full(),
                "view_wasm",
                json!({"panel": {"path": "dist/view/wasm/panel.wasm/"}}),
            ),
            "no trailing /",
        );
        refuses(
            &set(&full(), "driver", json!("dist/driver/")),
            "no trailing /",
        );
        refuses(
            &set(
                &full(),
                "views",
                json!([{"id": "map", "entry": "dist/view/map/", "open": "dock"}]),
            ),
            "no trailing /",
        );
        refuses(
            &set(
                &adapter(),
                "adapter",
                json!({
                "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm/",
                "realms": ["issues"], "ports": ["p"], "credential": "github"}),
            ),
            "no trailing /",
        );
        // And each of those reads without the slash.
        reads(&set(&full(), "driver", json!("dist/driver/main.js")));
        let a = reads(&set(
            &adapter(),
            "adapter",
            json!({
            "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
            "realms": ["issues"], "ports": ["p"], "credential": "github"}),
        ));
        assert_eq!(
            a.adapter,
            Some(Adapter {
                world: world("2.0.0"),
                component: "dist/wasm/adapter.wasm".into(),
                realms: [Realm::Issues].to_vec(),
                ports: ["p".into()].to_vec(),
                credential: "github".into(),
                reach: None,
                docs: None,
                git_root: None,
                container_hosts: None,
                kit_sha256: None,
                kit_names: None,
                token_shapes: None,
                settle_seconds: None,
            })
        );
    }

    /// The kit fields as the reader holds them: together or not at all,
    /// the hash sixty-four hex digits, one to eight names of the kit
    /// shape, no name named twice. The schema agrees case for case in
    /// the agree law above.
    #[test]
    fn an_adapters_kit_fields_stand_together_in_their_shapes() {
        let a = reads(&kit(true, true)).adapter.expect("the kit pair");
        assert_eq!(a.kit_sha256.as_deref(), Some(sha().as_str()));
        assert_eq!(a.kit_names.as_deref().expect("names"), ["build", "lint"]);
        refuses(&kit(true, false), "kit_sha256 and kit_names stand together");
        refuses(&kit(false, true), "kit_sha256 and kit_names stand together");
        refuses(&kit_hash(&"a".repeat(63)), "adapter.kit_sha256: expected");
        refuses(&kit_names(&[]), "adapter.kit_names: names at least one");
        refuses(&kit_names_nine(), "adapter.kit_names: at most 8");
        refuses(
            &kit_names(&["Build"]),
            "adapter.kit_names: expected a kit name",
        );
        refuses(
            &kit_names(&["build", "build"]),
            "adapter.kit_names: build is named twice",
        );
    }

    /// The reach, one shape for the manifest and the entry, in the
    /// words of a fixture depot of yards and sheds.
    const ADAPTER_REACH: &str = r#"{"roots":[{"origin":"depot","path":"/v9/yards/{owner}/sheds/{name}","barred":["yards"]}],"exact":[{"origin":"depot","method":"GET","path":"/v9/seek","vars":{},"keys":{"q":"text(2000)"},"body":null,"credential":"person","search":true,"methods":["depot.seek"]}],"persisted":{"origin":"depot","path":"/v9/ask"},"search":{"scope":"shed","plain":["is"],"dated":["closed"],"refused":["org"],"key":"q"},"answers":{"data":"note","roots":{"note":"own"},"identity":{"at":["at"],"number":"no","name":"who"},"references":[],"accounts":[],"account_keys":[],"self_keys":[],"stub_keys":[],"bare_keys":[],"connection":[],"items":"nodes","linked":[]}}"#;

    /// An adapter's block that declares every field it may declare, as
    /// its own JSON text.
    fn declared_block() -> String {
        let mut b: Map<String, Value> = serde_json::from_str(&adapter_block()).unwrap();
        b.insert("reach".into(), serde_json::from_str(ADAPTER_REACH).unwrap());
        b.insert("docs".into(), json!("https://docs.example/adapter"));
        b.insert("git_root".into(), json!("https://api.example.com/"));
        b.insert("container_hosts".into(), json!(["depot.example"]));
        b.insert(
            "token_shapes".into(),
            json!([{"prefix": "fix_", "rest": "base64url", "least": 20}]),
        );
        b.insert("settle_seconds".into(), json!(60));
        Value::Object(b).to_string()
    }

    /// An adapter's manifest whose block says this settle time.
    fn settle_seconds(n: &str) -> String {
        let mut b: Map<String, Value> = serde_json::from_str(&adapter_block()).unwrap();
        b.insert("settle_seconds".into(), serde_json::from_str(n).unwrap());
        set(&adapter(), "adapter", Value::Object(b))
    }

    /// The settle time is whole seconds, 1 to 600, and a block that does
    /// not say it reads as one that does not.
    #[test]
    fn an_adapters_settle_time_is_whole_seconds_within_its_bounds() {
        let read = |m: &String| reads(m).adapter.expect("the block").settle_seconds;
        for n in [1, 60, 600] {
            assert_eq!(read(&settle_seconds(&n.to_string())), Some(n));
        }
        assert_eq!(read(&adapter()), None);
        for bad in ["0", "601", r#""60""#, "1.5", "-1"] {
            refuses(&settle_seconds(bad), "adapter.settle_seconds");
        }
    }

    fn declared() -> String {
        set(&adapter(), "adapter", declared_block())
    }

    /// The declared fields read, and read as none when the block names
    /// none.
    #[test]
    fn the_adapter_declares_its_reach_and_its_words() {
        let m = reads(&declared());
        let a = m.adapter.expect("the block");
        let reach = a.reach.expect("the reach");
        assert_eq!(reach.roots[0].path, "/v9/yards/{owner}/sheds/{name}");
        assert_eq!(a.docs.as_deref(), Some("https://docs.example/adapter"));
        assert_eq!(a.git_root.as_deref(), Some("https://api.example.com/"));
        assert_eq!(a.container_hosts, Some(vec!["depot.example".to_string()]));
        assert_eq!(
            a.token_shapes,
            Some(vec![crate::shapes::TokenShape {
                prefix: "fix_".to_string(),
                rest: crate::shapes::TokenRest::Base64Url,
                least: 20,
                person: false,
            }])
        );
        let plain = reads(&adapter());
        assert_eq!(plain.adapter.expect("the block").reach, None);
    }

    /// An exact row's variable may carry an identity value type: the
    /// shipped schema admits `bigid`, `login` and `tag` beside the old
    /// words, and now the git objects `sha` and `ref` beside them, the
    /// reader reads such a row whole, and the pattern still refuses what
    /// only looks like the words.
    #[test]
    fn an_exact_line_admits_the_identity_value_types() {
        let s = api("plugin-manifest.schema.json");
        let with_ty = |ty: &str| {
            let mut r: Value = serde_json::from_str(ADAPTER_REACH).unwrap();
            r["exact"].as_array_mut().unwrap().push(json!({
                "origin": "depot", "method": "GET", "path": "/v9/cards/{id}",
                "vars": {"id": {"ty": ty, "source": "argument"}},
                "keys": {}, "body": null, "credential": "person",
                "methods": ["depot.read"]
            }));
            let mut b: Map<String, Value> = serde_json::from_str(&adapter_block()).unwrap();
            b.insert("reach".into(), r);
            set(&adapter(), "adapter", Value::Object(b))
        };
        for word in ["bigid", "login", "tag", "sha", "ref"] {
            let m = with_ty(word);
            let v: Value = serde_json::from_str(&m).unwrap();
            assert!(fits(&v, &s), "{word}: the shipped schema admits the kind");
            let reach = reads(&m)
                .adapter
                .expect("the block")
                .reach
                .expect("the reach");
            assert_eq!(
                reach.exact[1].vars["id"].ty, word,
                "{word}: the reader answers the kind"
            );
        }
        for bad in ["nonsense", "Text", "bigidx", "logins", ""] {
            let v: Value = serde_json::from_str(&with_ty(bad)).unwrap();
            assert!(!fits(&v, &s), "{bad}: not a kind the pattern admits");
        }
    }

    /// A row of a `tag` reads, vets and loads whole: the manifest schema
    /// admits the kind, the vetted list admits it for its rows as the
    /// manifest does, and the reader keeps the row whole. `ref` and `sha`
    /// name the git objects and stand beside the tag.
    #[test]
    fn a_tag_row_reads_vets_and_loads_whole() {
        let mut r: Value = serde_json::from_str(ADAPTER_REACH).unwrap();
        r["exact"].as_array_mut().unwrap().push(json!({
            "origin": "depot", "method": "GET", "path": "/v9/yards/{mark}",
            "vars": {"mark": {"ty": "tag", "source": "argument"}},
            "keys": {}, "body": null, "credential": "person",
            "methods": ["depot.mark"]
        }));
        let mut b: Map<String, Value> = serde_json::from_str(&adapter_block()).unwrap();
        b.insert("reach".into(), r);
        let m = set(&adapter(), "adapter", Value::Object(b));
        let v: Value = serde_json::from_str(&m).unwrap();
        assert!(
            fits(&v, &api("plugin-manifest.schema.json")),
            "the manifest admits a row of a tag"
        );
        let list = api("vetted-list.schema.json");
        let ty_at_list = &list["properties"]["plugins"]["items"]["properties"]["vetted"]
            ["properties"]["reach"]["properties"]["exact"]["items"]["properties"]["vars"]
            ["additionalProperties"]["properties"]["ty"];
        assert!(
            fits(&json!("tag"), ty_at_list),
            "the vetted list admits a row of a tag"
        );
        assert!(
            fits(&json!("ref"), ty_at_list),
            "the vetted list leaves out a row naming a ref"
        );
        assert!(
            fits(&json!("sha"), ty_at_list),
            "the vetted list leaves out a row naming a sha"
        );
        let reach = reads(&m)
            .adapter
            .expect("the block")
            .reach
            .expect("the reach");
        let row = &reach.exact[1];
        assert_eq!(row.path, "/v9/yards/{mark}");
        assert_eq!(row.vars["mark"].ty, "tag");
        assert_eq!(row.vars["mark"].source, tehas_ports::Source::Argument);
    }

    /// The pages of the reach are held to the manifest's origins, as
    /// the git root is (H21): a page is the entry's, so a build cannot
    /// carry a person, with their consent, to another site.
    #[test]
    fn a_page_is_the_entrys_own_host() {
        let with = |host: &str| {
            let mut b: Map<String, Value> = serde_json::from_str(&declared_block()).unwrap();
            let mut r: Value = serde_json::from_str(ADAPTER_REACH).unwrap();
            r["exact"][0]["pages"] = json!({"sign-in": {
                "origin": host,
                "path": "/login",
                "query": {"state": "{state}"}
            }});
            b.insert("reach".into(), r);
            set(&adapter(), "adapter", Value::Object(b))
        };
        let m = reads(&with("api.example.com"));
        assert!(
            m.adapter
                .expect("the block")
                .reach
                .expect("the reach")
                .exact[0]
                .pages
                .is_some(),
            "the entry's own host is held"
        );
        let why = refuses(&with("other.example"), "names no origin");
        assert!(
            why.iter().any(|w| w.starts_with("adapter.reach:")),
            "{why:?}"
        );
    }

    /// Each declared field is refused by its own name when it breaks
    /// its own bounds, and a reach that breaks a law is refused whole.
    #[test]
    fn a_broken_declaration_is_refused() {
        let with = |key: &str, v: Value| {
            let mut b: Map<String, Value> = serde_json::from_str(&declared_block()).unwrap();
            b.insert(key.into(), v);
            set(&adapter(), "adapter", Value::Object(b))
        };
        refuses(&with("reach", json!({"roots": []})), "adapter.reach");
        refuses(
            &with(
                "reach",
                json!({"roots": [{"origin": "depot", "path": "/v9/yards/{owner}", "barred": []}]}),
            ),
            "adapter.reach",
        );
        refuses(
            &with(
                "reach",
                json!({"roots": [{"origin": "depot", "path": "/v9/yards/{owner}/sheds/{name}", "barred": []}], "extra": 1}),
            ),
            "adapter.reach",
        );
        refuses(&with("docs", json!("http://docs.example/")), "adapter.docs");
        refuses(
            &with("docs", json!("https://docs.example/?q=1")),
            "adapter.docs",
        );
        for bad in [
            "https://api.example.com/; rm -rf /tmp",
            "https://api.example.com",
            "https://api.example.com/$(id)",
        ] {
            refuses(&with("git_root", json!(bad)), "adapter.git_root");
        }
        refuses(
            &with("git_root", json!("https://evil.example/")),
            "adapter.git_root",
        );
        refuses(
            &with("container_hosts", json!(["localhost"])),
            "adapter.container_hosts",
        );
        refuses(
            &with("container_hosts", json!(["Depot.example"])),
            "adapter.container_hosts",
        );
        refuses(
            &with(
                "token_shapes",
                json!([{"prefix": "fi", "rest": "base64url", "least": 20}]),
            ),
            "adapter.token_shapes",
        );
        refuses(
            &with(
                "token_shapes",
                json!([{"prefix": "fix_", "rest": "hex", "least": 20}]),
            ),
            "adapter.token_shapes",
        );
        refuses(
            &with(
                "token_shapes",
                json!([{"prefix": "fix_", "rest": "base64url", "least": 9}]),
            ),
            "adapter.token_shapes",
        );
    }

    /// The `http` ask belongs to an adapter alone; a plugin that reaches for
    /// it is refused naming the reason.
    #[test]
    fn the_network_is_an_adapters_alone() {
        refuses(
            &set(&bare(), "asks", json!(["http"])),
            "asks: http: only an adapter reaches the network",
        );
        let a = reads(&adapter());
        assert!(a.asks.contains(&"http".to_string()));
        assert!(a.origins[0].credential);
    }

    /// An origin is an exact name. Each refusal 10.1 lists is its own case,
    /// and each names the field and the rule it broke, so no case passes on
    /// another rule. The names a person meant are read.
    #[test]
    fn an_origin_is_an_exact_name() {
        let origin = |url: &str| {
            set(
                &full(),
                "origins",
                json!({"api": {"url": url, "credential": false, "methods": ["GET"], "body": "none"}}),
            )
        };
        let cases = [
            ("http://api.example.com", "not https"),
            ("api.example.com", "not https"),
            ("HTTPS://api.example.com", "not https"),
            ("https://api.example.com:443", "a port"),
            ("https://user@api.example.com", "user information"),
            ("https://user:pw@api.example.com", "user information"),
            ("https://api.example.com/", "a path"),
            ("https://api.example.com/x", "a path"),
            ("https://api.example.com./", "a path"),
            ("https://api.example.com?x=1", "a query"),
            ("https://api.example.com#x", "a fragment"),
            ("https://1.2.3.4", "an IP literal"),
            ("https://[::1]", "an IP literal"),
            // A WHATWG parser reads a host whose last label is a number
            // as an IPv4 address: 0x7f000001 is 127.0.0.1.
            ("https://0x7f000001", "an IP literal"),
            ("https://0x7f.1", "an IP literal"),
            ("https://example.0x1", "an IP literal"),
            // Octal and a single decimal number are IPv4 to a WHATWG parser.
            ("https://0177.0.0.1", "an IP literal"),
            ("https://2130706433", "an IP literal"),
            ("https://example.0X", "an IP literal"),
            ("https://example.1.", "an IP literal"),
            ("https://:443", "no host"),
            ("https://api.example.com.", "a trailing dot"),
            ("https://", "no host"),
            ("https://API.example.com", "not a lowercase A-label"),
            ("https://bücher.example", "not a lowercase A-label"),
            ("https://*.example.com", "not a lowercase A-label"),
            ("https://api_x.example.com", "not a lowercase A-label"),
            ("https://-api.example.com", "not a lowercase A-label"),
            ("https://api..example.com", "not a lowercase A-label"),
        ];
        for (url, rule) in cases {
            let errs = refuses(&origin(url), &format!("origins[api].url: {rule}"));
            assert_eq!(errs.len(), 1, "{url}: {errs:?}");
        }
        let m = reads(&origin("https://xn--bcher-kva.example"));
        assert_eq!(m.origins[0].url, "https://xn--bcher-kva.example");
        let m = reads(&origin("https://api.example.com"));
        assert_eq!(m.origins[0].body, Body::None);
        let m = reads(&origin("https://api.example.gov.uk"));
        assert_eq!(m.origins[0].url, "https://api.example.gov.uk");
    }

    /// A vendored library is named whole: one of the two forms, a version
    /// the reader can hold, and a sha256 for each file.
    #[test]
    fn a_vendor_library_is_named_whole() {
        let lib = |upstream: &str| {
            set(
                &full(),
                "vendor",
                json!({"left-pad": {"version": "1.3.0", "upstream": upstream, "files": {"index.js": sha()}}}),
            )
        };
        reads(&lib("npm:left-pad@1.3.0"));
        reads(&lib("npm:@scope/pad@1.3.0"));
        reads(&lib(&format!(
            "git:github.com/owner/repo@{}",
            "ab".repeat(20)
        )));
        refuses(
            &lib("npm:left-pad@1"),
            "expected npm:<name>@<version> or git:<host>/<owner>/<repo>@<commit>",
        );
        refuses(
            &lib("https://github.com/owner/repo"),
            "expected npm:<name>@<version>",
        );
        let m = reads(&lib(
            "git:github.com/owner/repo@0000000000000000000000000000000000000000",
        ));
        assert_eq!(m.vendor.len(), 1);
    }

    /// An ask must be a grant 2.0 knows, and each name is given once. The
    /// counter-assertion is the near miss: `feed:notes` is a grant where the
    /// bare front `feed:` is not, and `history` is read where `weather` is
    /// refused.
    #[test]
    fn the_asks_are_grants_each_given_once() {
        refuses(
            &set(&bare(), "asks", json!(["weather"])),
            "asks: weather: is not a grant",
        );
        refuses(
            &set(&bare(), "asks", json!(["feed:"])),
            "feed: wants a value",
        );
        refuses(
            &set(&bare(), "asks", json!(["product", "product"])),
            "product is asked twice",
        );
        reads(&set(&bare(), "asks", json!(["feed:notes", "history"])));
        reads(&set(&bare(), "asks", json!(asks_of(32))));
        refuses(
            &set(&bare(), "asks", json!(asks_of(33))),
            "asks: at most 32",
        );
        refuses(
            &set(&bare(), "asks", json!(["product", 2])),
            "an array of strings",
        );
    }

    /// The bytes before the rules: too many, not JSON, or not an object.
    #[test]
    fn the_manifest_is_bytes_of_one_object() {
        let why = read(&vec![b'x'; 65537], "demo").err().unwrap();
        assert!(why[0].contains("over 65536"), "{why:?}");
        assert_eq!(
            read(b"[]", "demo").err().unwrap(),
            vec!["the manifest is not a JSON object"]
        );
        assert!(read(b"nope", "demo").err().unwrap()[0].starts_with("the manifest is not JSON"));
        // Trailing data is a parse failure, said with the parser's own
        // reason after the fixed words.
        assert!(
            read(b"{} {}", "demo").err().unwrap()[0].starts_with("the manifest is not JSON"),
            "{:?}",
            read(b"{} {}", "demo")
        );
        // A top that parses but is no object: a number and a string are
        // the other words, the same as the array above.
        assert_eq!(
            read(b"42", "demo").err().unwrap(),
            vec!["the manifest is not a JSON object"]
        );
        assert_eq!(
            read(b"\"demo\"", "demo").err().unwrap(),
            vec!["the manifest is not a JSON object"]
        );
    }

    /// A field given `null` is a field of the wrong shape, never a
    /// missing one: the bytes read into a value first, so a null is a
    /// value that is there and fails its rule. 2.0's typed wire kept
    /// this rule in its `Field`, whose derive had let a present null
    /// read as missing; the reader says it in its own words.
    #[test]
    fn a_null_field_is_a_field_of_the_wrong_shape_not_a_missing_one() {
        for (field, want) in [
            (
                "plugin",
                "plugin is null: this tehas reads manifest version 2",
            ),
            ("spec", "spec null: not <major>.<minor>.<patch>-r<revision>"),
            (
                "name",
                "name: expected 1 to 12 characters of a-z and 0-9, a letter first",
            ),
            ("label", "label: expected a string"),
            ("kind", "kind null: the table admits plugin or adapter"),
            (
                "runtime",
                "runtime null: the table admits starlingmonkey or component",
            ),
            (
                "timeout",
                "timeout null: out of the table's bounds, 1 to 600 whole seconds",
            ),
            ("asks", "asks: the table wants an array of strings"),
            ("driver", "driver: expected a path"),
            (
                "actions",
                "actions: expected an object of id to {label, args}",
            ),
            ("views", "views: expected a list"),
            ("skills", "skills: expected a list of paths under skills/"),
            ("hooks", "hooks: expected a list"),
            (
                "wasm",
                "wasm: expected an object of name to {path, source, recipe}",
            ),
            (
                "view_wasm",
                "view_wasm: expected an object of name to {path, source, recipe}",
            ),
            (
                "vendor",
                "vendor: expected an object of library to {version, upstream, files}",
            ),
            ("solid", "solid: expected a string"),
            (
                "origins",
                "origins: expected an object of id to {url, credential, methods, body}",
            ),
            (
                "adapter",
                "adapter: expected an object of world, component, realms, ports and credential",
            ),
            (
                "version",
                "version null: not <major>.<minor>.<patch>, each a whole number of at most 9 digits and no leading zero",
            ),
            (
                "requires",
                "requires: expected an object of part to <major>.<minor>",
            ),
            ("groups", "groups: expected a list"),
        ] {
            let out = refuses(&set(&full(), field, json!(null)), want);
            assert!(
                !out.iter().any(|r| r.ends_with(": required and missing")),
                "{field}: {out:?}"
            );
        }
        // The required fields given `null` together: none of them reads
        // as missing.
        let mut m: Map<String, Value> = serde_json::from_str(&full()).unwrap();
        for field in super::REQUIRED {
            m.insert(field.into(), Value::Null);
        }
        let out = value(&Value::Object(m)).unwrap_err();
        assert!(
            !out.iter().any(|r| r.ends_with(": required and missing")),
            "{out:?}"
        );
        // Several optional fields given `null` together: each still
        // fails its own rule, in the order the reader says them.
        let mut m: Map<String, Value> = serde_json::from_str(&full()).unwrap();
        for field in ["timeout", "skills", "hooks", "solid"] {
            m.insert(field.into(), Value::Null);
        }
        let out = value(&Value::Object(m)).unwrap_err();
        assert_eq!(
            out,
            [
                "timeout null: out of the table's bounds, 1 to 600 whole seconds",
                "skills: expected a list of paths under skills/",
                "hooks: expected a list",
                "solid: expected a string",
            ]
        );
        // Unknown keys are said in the order the map walks them: the
        // sorted order of a serde_json Map, no preserve_order feature,
        // so insertion order does not steer it.
        let mut m: Map<String, Value> = serde_json::from_str(&bare()).unwrap();
        m.insert("zeta".into(), json!(1));
        m.insert("alpha".into(), json!(2));
        let out = value(&Value::Object(m)).unwrap_err();
        assert_eq!(
            out,
            [
                "alpha: no field of manifest version 2",
                "zeta: no field of manifest version 2",
            ]
        );
    }

    /// The same for a field of a closed object, one per object: the
    /// null is there and its rule says it, it is not the block missing.
    #[test]
    fn a_null_field_of_a_closed_object_is_refused_too() {
        let mut m: Map<String, Value> = serde_json::from_str(&full()).unwrap();
        m["actions"]["refresh"]["label"] = Value::Null;
        refuses(
            &Value::Object(m),
            "actions[refresh].label: expected a string",
        );
        let mut m: Map<String, Value> = serde_json::from_str(&full()).unwrap();
        m["views"][0]["id"] = Value::Null;
        refuses(
            &Value::Object(m),
            "views[0].id: expected 1 to 16 characters of a-z and -",
        );
        let mut m: Map<String, Value> = serde_json::from_str(&full()).unwrap();
        m["hooks"][0]["at"] = Value::Null;
        refuses(
            &Value::Object(m),
            "hooks[0].at: expected hook:<when>:<event>",
        );
        let mut m: Map<String, Value> = serde_json::from_str(&full()).unwrap();
        m["wasm"]["score"]["path"] = Value::Null;
        refuses(&Value::Object(m), "wasm[score].path: expected a path");
        let mut m: Map<String, Value> = serde_json::from_str(&full()).unwrap();
        m["vendor"]["left-pad"]["files"]["index.js"] = Value::Null;
        refuses(
            &Value::Object(m),
            "vendor[left-pad].files[index.js]: expected a sha256",
        );
        let mut m: Map<String, Value> = serde_json::from_str(&full()).unwrap();
        m["origins"]["api"]["credential"] = Value::Null;
        refuses(
            &Value::Object(m),
            "origins[api].credential: expected true or false",
        );
        let mut m: Map<String, Value> = serde_json::from_str(&full()).unwrap();
        m["origins"]["api"]["url"] = Value::Null;
        refuses(
            &Value::Object(m),
            "origins[api].url: not a string: expected an exact origin",
        );
        // The world of either minor of the adapter's 3.x reads: the host
        // loads a component of 3.0.0 under 3.1.0.
        for version in ["3.0.0", "3.1.0"] {
            let mut m: Map<String, Value> = serde_json::from_str(&adapter()).unwrap();
            m["adapter"]["world"] = json!(world(version));
            let read = value(&Value::Object(m)).expect("the world reads");
            assert_eq!(
                read.adapter.expect("an adapter").world,
                format!("{WORLD_SCHEME}{WORLD_LOCAL}@{version}")
            );
        }
        let mut m: Map<String, Value> = serde_json::from_str(&adapter()).unwrap();
        m["adapter"]["world"] = json!(format!("{WORLD_SCHEME}{WORLD_LOCAL}@3.1"));
        refuses(
            &Value::Object(m),
            &format!("adapter.world: expected {WORLD_SCHEME}{WORLD_LOCAL}@<major>.<minor>.<patch>"),
        );
        let mut m: Map<String, Value> = serde_json::from_str(&adapter()).unwrap();
        m["adapter"]["world"] = Value::Null;
        refuses(
            &Value::Object(m),
            &format!("adapter.world: expected {WORLD_SCHEME}{WORLD_LOCAL}@<major>.<minor>.<patch>"),
        );
        // A realm list given `null` is said as the wrong shape, not as
        // the key missing.
        let mut m: Map<String, Value> = serde_json::from_str(&adapter()).unwrap();
        m["adapter"]["realms"] = Value::Null;
        let out = value(&Value::Object(m)).unwrap_err();
        assert!(
            out.iter()
                .any(|e| e.contains("adapter.realms: expected a list of names")),
            "{out:?}"
        );
        assert!(
            !out.iter().any(|e| e == "adapter.realms is missing"),
            "{out:?}"
        );
    }

    /// A key given twice keeps its last value, as a JSON reader has
    /// always done: the bytes read into one value, so the last of a
    /// pair wins and the pair is not refused.
    #[test]
    fn a_key_given_twice_keeps_its_last_value() {
        let ok = read(
            br#"{"plugin":2,"plugin":2,"spec":"2.0.0-r8","name":"demo","label":"Demo","asks":["product"]}"#,
            "demo",
        );
        assert!(ok.is_ok(), "{ok:?}");
        let out = read(
            br#"{"plugin":2,"plugin":3,"spec":"2.0.0-r8","name":"demo","label":"Demo","asks":["product"]}"#,
            "demo",
        )
        .unwrap_err();
        assert_eq!(out, ["plugin is 3: this tehas reads manifest version 2"]);
        let out = read(
            br#"{"plugin":2,"spec":"2.0.0-r8","name":"demo","label":"Demo","asks":["product"],"foo":1,"foo":2}"#,
            "demo",
        )
        .unwrap_err();
        assert_eq!(out, ["foo: no field of manifest version 2"]);
        // The same three semantics inside a closed object, the view
        // block: a known key given twice with one value reads, a pair
        // is judged by its last value, and a repeated unknown key is
        // said once.
        let ok = read(
            br#"{"plugin":2,"spec":"2.0.0-r8","name":"demo","label":"Demo","asks":["product","view:map"],"views":[{"id":"map","entry":"dist/view/map/index.html","open":"dock","open":"dock"}]}"#,
            "demo",
        );
        assert!(ok.is_ok(), "{ok:?}");
        let out = read(
            br#"{"plugin":2,"spec":"2.0.0-r8","name":"demo","label":"Demo","asks":["product","view:map"],"views":[{"id":"map","entry":"dist/view/map/index.html","open":"dock","open":"nope"}]}"#,
            "demo",
        )
        .unwrap_err();
        assert_eq!(out, ["views[0].open: expected dock, page or full"]);
        let out = read(
            br#"{"plugin":2,"spec":"2.0.0-r8","name":"demo","label":"Demo","asks":["product","view:map"],"views":[{"id":"map","entry":"dist/view/map/index.html","open":"dock","zeta":1,"zeta":2}]}"#,
            "demo",
        )
        .unwrap_err();
        assert_eq!(out, ["views[0].zeta: no field of manifest version 2"]);
    }

    /// The manifest is the settings' plugin: its name must be the one
    /// TEHAS_PLUGINS gives, so two pins cannot mean two plugins.
    #[test]
    fn the_manifest_names_the_plugin_the_settings_give() {
        let errs = read(
            set(&bare(), "name", json!("other")).to_string().as_bytes(),
            "demo",
        )
        .err()
        .unwrap();
        assert!(
            errs.iter()
                .any(|e| e == "name is other, and TEHAS_PLUGINS names it demo"),
            "{errs:?}"
        );
        refuses(
            &set(&bare(), "name", json!("Demo!")),
            "expected 1 to 12 characters",
        );
        reads(&bare());
    }

    fn asks(words: &[&str]) -> String {
        set(&bare(), "asks", json!(words))
    }

    /// Floating 5.5: at most 4 `live:` names, which the closed list of four
    /// and each ask given once make so. A fifth name is not a name.
    #[test]
    fn live_asks_at_most_the_four_names() {
        let four = [
            "live:status",
            "live:running",
            "live:analytics",
            "live:plugins",
        ];
        assert_eq!(reads(&asks(&four)).asks, four);
        let mut five = four.to_vec();
        five.push("live:cycles");
        refuses(
            &asks(&five),
            "asks: live:cycles: live: cycles is not one of",
        );
    }

    /// Floating 1.6, law 13: a plugin holds `every:` or `clock:`, never
    /// both.
    #[test]
    fn a_plugin_holds_one_schedule_kind() {
        refuses(
            &asks(&["every:1h", "clock:daily@06:00"]),
            "asks: every: and clock: together, and a plugin holds one schedule kind",
        );
        reads(&asks(&["every:1h"]));
        reads(&asks(&["clock:daily@06:00"]));
    }

    /// Floating 1.6: at most 4 `clock:` words.
    #[test]
    fn a_plugin_holds_at_most_4_clock_words() {
        let four = [
            "clock:mon@06:00",
            "clock:tue@06:00",
            "clock:wed@06:00",
            "clock:thu@06:00",
        ];
        reads(&asks(&four));
        let mut five = four.to_vec();
        five.push("clock:fri@06:00");
        refuses(&asks(&five), "asks: clock: at most 4 words");
    }

    /// Floating 1.6: at most 24 times a day, counted over every `clock:`
    /// word that runs on that day. A time two words share is one time.
    #[test]
    fn a_plugin_runs_at_most_24_times_a_day() {
        let hours = |from: u16, to: u16| -> String {
            (from..to)
                .map(|h| format!("{h:02}:00"))
                .collect::<Vec<_>>()
                .join(",")
        };
        let day = [
            format!("clock:daily@{}", hours(0, 8)),
            format!("clock:daily@{}", hours(8, 16)),
            format!("clock:mon-fri@{}", hours(16, 24)),
        ];
        let words: Vec<&str> = day.iter().map(String::as_str).collect();
        reads(&asks(&words));
        let mut more = words.clone();
        more.push("clock:sat,mon@00:30,08:00");
        refuses(
            &asks(&more),
            "asks: clock: at most 24 times a day, and mon has 25",
        );
        let mut shared = words.clone();
        shared.push("clock:mon@00:00");
        reads(&asks(&shared));
    }

    /// Floating 1.6: a 1h floor for `every:` when the plugin asks `model`,
    /// and 1m without it. `model:images` is no token budget.
    #[test]
    fn every_has_a_1h_floor_with_model() {
        refuses(
            &asks(&["model:1000", "every:30m"]),
            "asks: every:30m: under the 1h floor of a plugin that asks model",
        );
        refuses(
            &asks(&["every:59m", "model:1"]),
            "asks: every:59m: under the 1h floor",
        );
        reads(&asks(&["model:1000", "every:1h"]));
        reads(&asks(&["model:1000", "every:90m"]));
        reads(&asks(&["every:1m"]));
        reads(&asks(&["model:images", "every:1m"]));
        reads(&asks(&["model:1000", "clock:daily@06:00"]));
    }

    /// A plugin with two groups, one inside the other, and its two views
    /// placed in them: the shape #4145 adds for industry's shell.
    fn placed() -> String {
        set(
            &set(
                &full(),
                "groups",
                json!([
                    {"id": "tools", "title": "Tools", "area": "top", "order": 350},
                    {"id": "reports", "title": "Reports", "area": "top", "order": 10,
                     "group": "tools"}]),
            ),
            "views",
            json!([
                {"id": "map", "entry": "dist/view/map/index.html", "open": "dock",
                 "group": "reports", "order": 20},
                {"id": "notes", "entry": "dist/view/notes.html", "open": "page",
                 "area": "bottom", "order": 950}]),
        )
    }

    /// #4145: a plugin's own version line, `<major>.<minor>.<patch>`, the
    /// tag `v<major>.<minor>.<patch>` without its `v`. It is optional, an
    /// addition within `"plugin": 2`.
    #[test]
    fn a_version_is_the_plugins_own_release_line() {
        for ok in ["0.0.0", "1.2.3", "10.20.30", "999999999.0.1"] {
            let m = reads(&set(&bare(), "version", json!(ok)));
            assert_eq!(m.version.map(|v| v.to_string()).as_deref(), Some(ok));
        }
        assert_eq!(
            reads(&set(&bare(), "version", json!("2.10.4"))).version,
            Some(super::Version {
                major: 2,
                minor: 10,
                patch: 4
            })
        );
        assert!(reads(&bare()).version.is_none(), "it is optional");
        for bad in [
            "1.2",
            "+1.2.3",
            "1.-2.3",
            "v1.2.3",
            "1.2.3-beta.1",
            "1.2.3+build",
            "01.2.3",
            "1.02.3",
            "1.2.03",
            "1.2.3.4",
            "1..3",
            "1000000000.0.0",
            "",
        ] {
            let out = refuses(
                &set(&bare(), "version", json!(bad)),
                "not <major>.<minor>.<patch>",
            );
            assert_eq!(
                out,
                [format!(
                    "version \"{bad}\": not <major>.<minor>.<patch>, each a whole number of at most 9 digits and no leading zero"
                )]
            );
        }
        refuses(
            &set(&bare(), "version", json!(1)),
            "version 1: not <major>.<minor>.<patch>",
        );
    }

    /// The manifest is read under the annex `obeya` at release `2.1`, or
    /// the test panics with every reason.
    fn reads_under(m: &impl Display) -> (Manifest, Embedded) {
        read_embedded(m.to_string().as_bytes(), "demo", "obeya", "2.1")
            .unwrap_or_else(|why| panic!("{m}\nrefused: {why:?}"))
    }

    /// The manifest is refused under that annex, and one reason says `why`.
    fn refuses_under(m: &impl Display, why: &str) -> Vec<String> {
        let errs = read_embedded(m.to_string().as_bytes(), "demo", "obeya", "2.1")
            .err()
            .unwrap_or_else(|| panic!("{m}\nwas accepted"));
        assert!(
            errs.iter().any(|e| e.contains(why)),
            "{m}\nno reason says {why:?} of {errs:?}"
        );
        errs
    }

    /// std4 §4 and §11, #4479: the embedded fields belong inside an annex
    /// package alone. A manifest outside one is refused for naming any of
    /// them, so its claim can never read as standing.
    #[test]
    fn the_plain_read_refuses_the_embedded_fields() {
        refuses(
            &set(&bare(), "requires", json!({"annex": {"obeya": "2.1"}})),
            "requires.annex: not a part tehas knows: the word annex is reserved for an embedded plugin's annex claim",
        );
        refuses(
            &set(&bare(), "repo_id", json!("R_kgDOH3xk7c")),
            "repo_id: no field of manifest version 2",
        );
        refuses(
            &set(&bare(), "commit", json!("a".repeat(40))),
            "commit: no field of manifest version 2",
        );
    }

    /// std4 §4: under its annex the claim reads beside a part need, and the
    /// two built-from fields are carried apart from the manifest, shape
    /// checked as the manifest states them.
    #[test]
    fn the_embedded_read_accepts_the_claim_and_carries_the_fields() {
        let commit = "0123456789abcdef0123456789abcdef01234567";
        let m = set(
            &set(
                &set(
                    &bare(),
                    "requires",
                    json!({"tehas": "2.1", "annex": {"obeya": "2.1"}}),
                ),
                "repo_id",
                json!("R_kgDOH3xk7c"),
            ),
            "commit",
            json!(commit),
        );
        let (m, e) = reads_under(&m);
        let parts: Vec<&str> = m.requires.iter().map(|r| r.part.as_str()).collect();
        assert_eq!(parts, ["tehas"], "the claim is no part need");
        assert_eq!(
            e,
            Embedded {
                repo_id: Some("R_kgDOH3xk7c".into()),
                commit: Some(commit.into()),
            }
        );
    }

    /// std4 §11: the manifest under an annex carries the claim. The annex
    /// release rides in `requires.annex` alone, so a manifest that names
    /// none is refused, beside any part need or with no `requires` at all.
    #[test]
    fn the_embedded_read_refuses_a_manifest_without_the_claim() {
        let why =
            "requires.annex: missing: an embedded plugin names its annex release in its manifest";
        refuses_under(&bare(), why);
        refuses_under(&set(&bare(), "requires", json!({"tehas": "2.1"})), why);
    }

    /// std4 §11: the claim is one key, the annex's own name, to
    /// that release version. Every other shape is refused, each with its
    /// own reason, and a name off the grammar is refused as surely as a
    /// name of another annex.
    #[test]
    fn the_embedded_read_refuses_every_other_claim_shape() {
        let claim = |v: Value| set(&bare(), "requires", json!({"annex": v}));
        refuses_under(
            &claim(json!({})),
            "requires.annex: expected exactly one key",
        );
        refuses_under(
            &claim(json!({"obeya": "2.1", "bodyshop": "2.1"})),
            "requires.annex: expected exactly one key",
        );
        refuses_under(
            &claim(json!({"obeya": 21})),
            "requires.annex.obeya: expected the release version, a string",
        );
        refuses_under(
            &claim(json!({"Obeya": "2.1"})),
            "requires.annex.\"Obeya\": not an annex name",
        );
        refuses_under(
            &claim(json!({"a--b": "2.1"})),
            "requires.annex.\"a--b\": not an annex name",
        );
        refuses_under(
            &claim(json!({"bodyshop": "2.1"})),
            "requires.annex.bodyshop: the plugin is read under the annex obeya",
        );
        refuses_under(
            &claim(json!({"obeya": "3.0"})),
            "requires.annex.obeya \"3.0\": not the annex release 2.1",
        );
        refuses_under(&claim(json!("2.1")), "requires.annex: expected one key");
        refuses_under(
            &claim(json!({"annex": "2.1"})),
            "requires.annex.\"annex\": not an annex name",
        );
    }

    /// #4479: an embedded plugin has no version line of its own. A manifest
    /// version off the annex release is refused; one of that release, or
    /// none, reads.
    #[test]
    fn the_embedded_read_refuses_a_version_off_the_annex_release() {
        let claimed = set(&bare(), "requires", json!({"annex": {"obeya": "2.1"}}));
        for v in ["9.9.9", "2.2.0", "3.1.0", "1.1.0"] {
            refuses_under(
                &set(&claimed, "version", json!(v)),
                &format!("version \"{v}\": not the annex release 2.1"),
            );
        }
        for v in ["2.1.0", "2.1.7"] {
            let (m, _) = reads_under(&set(&claimed, "version", json!(v)));
            assert!(m.version.is_some());
        }
        assert!(reads_under(&claimed).0.version.is_none());
    }

    /// std4 §4: the built-from fields are shape checked. A claim may be
    /// malformed, and the shape check is where that is caught.
    #[test]
    fn the_embedded_read_shape_checks_the_built_from_fields() {
        refuses_under(
            &set(&bare(), "repo_id", json!("")),
            "repo_id: expected 1 to",
        );
        refuses_under(
            &set(&bare(), "repo_id", json!("a\nb")),
            "repo_id: a control character",
        );
        refuses_under(
            &set(&bare(), "repo_id", json!("x".repeat(65))),
            "repo_id: expected 1 to",
        );
        refuses_under(
            &set(&bare(), "repo_id", json!(7)),
            "repo_id: expected a string",
        );
        for bad in [
            "A".repeat(40),
            "a".repeat(39),
            "a".repeat(41),
            "g".repeat(40),
            "ab".into(),
            "0123456789abcdef0123456789abcdef0123456 ".into(),
        ] {
            refuses_under(
                &set(&bare(), "commit", json!(bad)),
                "expected 40 lowercase hex digits",
            );
        }
        refuses_under(
            &set(&bare(), "commit", json!(7)),
            "expected 40 lowercase hex digits",
        );
    }

    /// The read under an annex fails closed over an annex name off the
    /// grammar: the caller's input is no freer than the manifest's.
    #[test]
    fn the_embedded_read_fails_closed_on_the_annex_name_it_is_given() {
        let m = set(&bare(), "requires", json!({"annex": {"obeya": "2.1"}}));
        let errs = read_embedded(m.as_bytes(), "demo", "Obeya", "2.1")
            .expect_err("read under a name off the grammar");
        assert!(
            errs.iter()
                .any(|e| e.contains("read under \"Obeya\": not an annex name")),
            "{errs:?}"
        );
    }

    /// Caller input off its grammar is quoted, escaped and cut in every
    /// refusal that shows it, so a control character, a line feed or a
    /// long text can never shape the reason.
    #[test]
    fn a_refusal_shows_caller_input_quoted_and_cut() {
        let long = format!("1.1\n\u{1b}[31m{}", "x".repeat(200));
        let wide = format!("ob\u{9b}eya{}", "y".repeat(200));
        let one = set(&bare(), "requires", json!({"annex": {"obeya": "1.1"}}));
        let none = set(&bare(), "requires", json!({"annex": {}}));
        let two = set(
            &bare(),
            "requires",
            json!({"annex": {"obeya": "1.1", "b": "1.1"}}),
        );
        let text = set(&bare(), "requires", json!({"annex": "obeya"}));
        let odd = [
            "1.1\u{7f}",
            "1.1\u{85}x",
            "1.1\u{9b}31m",
            "1.1\u{2028}",
            "1.1\u{2029}",
            "1.1\u{202e}",
        ];
        let mut cases = vec![
            (&one, "obeya", long.as_str()),
            (&one, wide.as_str(), "1.1"),
            (&one, "ob\u{1b}eya\n", "1.1"),
            (&none, "ob\u{1b}eya\n", "1.1"),
            (&two, "ob\u{1b}eya\n", "1.1"),
            (&text, "ob\u{1b}eya\n", "1.1"),
        ];
        for r in odd {
            cases.push((&one, "obeya", r));
            cases.push((&one, "ob\u{9b}eya", "1.1"));
        }
        for (m, annex, release) in cases {
            let errs = read_embedded(m.as_bytes(), "demo", annex, release)
                .expect_err("caller input off its grammar");
            for e in &errs {
                assert!(
                    !e.chars().any(
                        |c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202e}')
                    ),
                    "a character that does not print in {e:?}"
                );
                // The cut: no run of the long text past 64 characters.
                assert!(!e.contains(&"x".repeat(65)), "an uncut release {e:?}");
                assert!(!e.contains(&"y".repeat(65)), "an uncut annex {e:?}");
            }
        }
    }

    /// std4 §11: the release the caller gives is its input, held to the
    /// grammar of the schema's `<major>.<minor>` before any manifest is
    /// believed. A release of `1.1.0`, no characters or a leading zero
    /// stops the read, and a name of a fixed part is no annex name.
    #[test]
    fn the_embedded_read_fails_closed_on_the_release_it_is_given() {
        let claim = |v: &str| set(&bare(), "requires", json!({"annex": {"obeya": v}}));
        for (release, why) in [
            (
                "1.1.0",
                "read under obeya at \"1.1.0\": not a release version",
            ),
            ("", "read under obeya at \"\": not a release version"),
            (
                "01.1",
                "read under obeya at \"01.1\": not a release version",
            ),
        ] {
            let errs = read_embedded(claim(release).as_bytes(), "demo", "obeya", release)
                .expect_err("read at a release off the grammar");
            assert!(
                errs.iter().any(|e| e.contains(why)),
                "release {release:?}: {errs:?}"
            );
        }
        for part in ["tehas", "industry"] {
            let m = set(&bare(), "requires", json!({"annex": {part: "2.1"}}));
            let errs = read_embedded(m.as_bytes(), "demo", part, "2.1")
                .expect_err("read under a fixed part");
            assert!(
                errs.iter().any(|e| e.contains(&format!(
                    "read under {part}: {part} is a part, not an annex"
                ))),
                "{errs:?}"
            );
        }
    }

    /// std4 §11, #4479: a claim value off the `<major>.<minor>` grammar is
    /// refused with its own reason, never only as a version unequal to the
    /// release: `1.1.0` is no release version even where the caller gives
    /// that same text as the annex release.
    #[test]
    fn the_embedded_read_refuses_a_claim_value_off_the_grammar() {
        let claim = |v: &str| set(&bare(), "requires", json!({"annex": {"obeya": v}}));
        let errs = read_embedded(claim("1.1.0").as_bytes(), "demo", "obeya", "1.1.0")
            .expect_err("a claim of three numbers is no release version");
        assert!(
            errs.iter()
                .any(|e| e.contains("requires.annex.obeya: not a release version")),
            "{errs:?}"
        );
        refuses_under(
            &claim("01.1"),
            "requires.annex.obeya: not a release version",
        );
        refuses_under(&claim("2"), "requires.annex.obeya: not a release version");
    }

    /// std4 §11: the word `annex` is never an annex and neither is a fixed
    /// part, so neither names the claim's one key.
    #[test]
    fn the_embedded_read_refuses_a_fixed_part_as_the_claims_key() {
        for part in ["tehas", "industry"] {
            let m = set(&bare(), "requires", json!({"annex": {part: "2.1"}}));
            refuses_under(
                &m,
                &format!("requires.annex.{part}: a fixed part names no annex"),
            );
        }
    }

    /// The embedded fixture of `api/fixtures/manifest/embedded/` is the
    /// manifest of an embedded annex plugin as its annex's release
    /// workflow writes it: it reads under its annex with its claim, its
    /// `repo_id` and its `commit`, and it fits the schema's claimed arm.
    /// Its one counter-fixture, a manifest with no claim, is refused.
    #[test]
    fn the_embedded_fixture_reads_under_its_annex() {
        let dir = format!(
            "{}/../../api/fixtures/manifest/embedded",
            env!("CARGO_MANIFEST_DIR")
        );
        let bytes = std::fs::read(format!("{dir}/valid.json")).expect("valid.json");
        let (m, e) = read_embedded(&bytes, "obeyapanel", "obeya", "1.1")
            .unwrap_or_else(|w| panic!("valid.json refused: {w:?}"));
        assert_eq!(m.name, "obeyapanel");
        let parts: Vec<&str> = m.requires.iter().map(|r| r.part.as_str()).collect();
        assert_eq!(parts, ["tehas"], "the claim is no part need");
        assert_eq!(e.repo_id.as_deref(), Some("R_kgDOH3xk7c"));
        assert_eq!(
            e.commit.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        // The claimed arm of the schema's `requires` is the fixture's shape.
        let s = api("plugin-manifest.schema.json");
        let arms = s["properties"]["requires"]["anyOf"]
            .as_array()
            .unwrap()
            .clone();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert!(
            fits(&v["requires"], &arms[1]),
            "valid.json {}",
            v["requires"]
        );
        // The schema's one line rule for `repo_id`, under the regex the
        // reader's laws use: the fixture's id fits, a control and a line
        // separator do not.
        // The rule is a search for one forbidden character, so no anchor
        // means one thing in one engine and another in the next.
        let bad = regex::Regex::new(
            s["properties"]["repo_id"]["not"]["pattern"]
                .as_str()
                .unwrap(),
        )
        .expect("the repo_id pattern compiles");
        assert!(
            !bad.is_match(v["repo_id"].as_str().unwrap()),
            "valid.json repo_id"
        );
        assert!(bad.is_match("R_kg\u{7}DOH3xk7c"), "a control character");
        assert!(bad.is_match("R_kg\u{2028}DOH3xk7c"), "a line separator");
        assert!(bad.is_match("R_kg\u{85}DOH3xk7c"), "a C1 control");
        assert!(bad.is_match("R_kgDOH3xk7c\n"), "a line feed at the end");
        // The counter-fixture: the same manifest with the claim left out.
        let bytes = std::fs::read(format!("{dir}/no-claim.json")).expect("no-claim.json");
        let errs = read_embedded(&bytes, "obeyapanel", "obeya", "1.1").expect_err("no-claim.json");
        assert!(
            errs.iter()
                .any(|e| e.starts_with("requires.annex: missing")),
            "{errs:?}"
        );
    }

    /// #4495: `requires` is capped by a count again, as it was while the
    /// parts were a closed list. Four keys is the most the contract names
    /// at once: the two fixed parts, one need of an annex by name, and the
    /// embedded claim. A fifth key is refused by both reads.
    #[test]
    fn requires_is_capped_by_a_count() {
        reads(&set(
            &bare(),
            "requires",
            json!({"tehas": "2.1", "industry": "2.1", "obeya": "1.1", "bodyshop": "0.4"}),
        ));
        refuses(
            &set(
                &bare(),
                "requires",
                json!({"tehas": "2.1", "industry": "2.1", "obeya": "1.1", "bodyshop": "0.4", "annex-two": "1.0"}),
            ),
            "requires: at most 4 keys",
        );
        reads_under(&set(
            &bare(),
            "requires",
            json!({"tehas": "2.1", "industry": "2.1", "obeya": "1.1", "annex": {"obeya": "2.1"}}),
        ));
        refuses_under(
            &set(
                &bare(),
                "requires",
                json!({"tehas": "2.1", "industry": "2.1", "obeya": "1.1", "bodyshop": "0.4", "annex": {"obeya": "2.1"}}),
            ),
            "requires: at most 4 keys",
        );
    }

    /// #4145 and #4479: `requires` names the parts a plugin needs, each
    /// at the `<major>.<minor>` it needs: the fixed parts and any annex by
    /// its name. A name off the grammar is refused, and so is the reserved
    /// word `annex`.
    #[test]
    fn requires_names_known_parts_at_a_major_and_minor() {
        let m = reads(&set(
            &bare(),
            "requires",
            json!({"obeya": "1.1", "tehas": "2.1", "industry": "2.10", "bodyshop": "0.4"}),
        ));
        let got: Vec<(String, u32, u32)> = m
            .requires
            .iter()
            .map(|r| (r.part.clone(), r.major, r.minor))
            .collect();
        assert_eq!(
            got,
            [
                ("tehas".to_string(), 2, 1),
                ("industry".to_string(), 2, 10),
                ("bodyshop".to_string(), 0, 4),
                ("obeya".to_string(), 1, 1)
            ],
            "the fixed parts first, the annexes by name after them"
        );
        assert!(reads(&bare()).requires.is_empty(), "it is optional");
        reads(&set(&bare(), "requires", json!({"tehas": "0.0"})));
        // A name the factory has never heard of reads on its grammar alone:
        // the factory holds no annex list, and the need is checked where it
        // runs, in industry.
        reads(&set(&bare(), "requires", json!({"bodyshop": "0.1"})));
        let out = refuses(
            &set(
                &bare(),
                "requires",
                json!({"Yokoten": "1.0", "tehas": "2.1"}),
            ),
            "requires.Yokoten",
        );
        assert_eq!(
            out,
            ["requires.Yokoten: not a part tehas knows: tehas, industry or an annex name"]
        );
        for bad in [
            "a--b",
            "-obeya",
            "obeya-",
            "obeya_2",
            "2obeya",
            &"a".repeat(65),
        ] {
            let mut needs = Map::new();
            needs.insert(bad.to_string(), json!("1.0"));
            // Off a key's shape, or over 48 characters, a name is shown
            // quoted, and cut to 48 with the mark of a cut.
            let said = match bad {
                "-obeya" | "2obeya" => format!("\"{bad}\""),
                b if b.len() > 48 => format!("\"{}…\"", &b[..47]),
                b => b.to_string(),
            };
            refuses(
                &set(&bare(), "requires", Value::Object(needs)),
                &format!(
                    "requires.{said}: not a part tehas knows: tehas, industry or an annex name"
                ),
            );
        }
        let out = refuses(
            &set(&bare(), "requires", json!({"annex": "1.0"})),
            "requires.annex",
        );
        assert_eq!(
            out,
            ["requires.annex: not a part tehas knows: the word annex is reserved for an embedded plugin's annex claim"]
        );
        for bad in [
            ">=2.1",
            "2",
            "2.1.0",
            "^2.1",
            "02.1",
            "2.01",
            "1000000000.1",
            "v2.1",
        ] {
            let out = refuses(
                &set(&bare(), "requires", json!({"tehas": bad})),
                "requires.tehas",
            );
            assert_eq!(
                out,
                [format!(
                    "requires.tehas \"{bad}\": not <major>.<minor>, each a whole number of at most 9 digits and no leading zero"
                )]
            );
        }
        refuses(
            &set(&bare(), "requires", json!({"tehas": 2.1})),
            "requires.tehas 2.1: not <major>.<minor>",
        );
        refuses(
            &set(&bare(), "requires", json!({})),
            "requires: names no part, so it is left out",
        );
        refuses(
            &set(&bare(), "requires", json!(["tehas"])),
            "requires: expected an object of part to <major>.<minor>",
        );
    }

    /// #4479: the chat hosts are the host's own parts and any annex by its
    /// name. The name is held to the standard's grammar (std4 §11) and the
    /// word `annex` is reserved: it is no annex name and no chat.
    #[test]
    fn an_annex_names_a_chat_and_the_word_annex_is_reserved() {
        for annex in [
            "a",
            "obeya",
            "bodyshop",
            "annex-two",
            "plant2",
            &"a".repeat(64),
        ] {
            assert!(super::is_annex_name(annex), "{annex}");
            assert!(super::is_chat(annex), "{annex}");
        }
        for fixed in super::CHATS {
            assert!(super::is_chat(fixed), "{fixed}");
        }
        for not in [
            "",
            "annex",
            "Annex",
            "2obeya",
            "-a",
            "a-",
            "a--b",
            "a_b",
            "a.b",
            &"a".repeat(65),
        ] {
            assert!(!super::is_annex_name(not), "{not:?}");
            assert!(!super::is_chat(not), "{not:?} is no chat");
        }
        assert_eq!(super::CHATS, ["assistant", "plugin"]);
        // 2.1 drops industry's ticket wizard (tehas-app/tehas-factory#4886):
        // its name is no chat.
        assert!(!super::is_chat(super::GONE_CHAT));
    }

    /// #4145 and industry's view list (tehas-industry#2227): a view takes
    /// the navigation fields `area`, `group` and `order`, each optional.
    #[test]
    fn a_view_takes_its_place_in_the_navigation() {
        let m = reads(&placed());
        assert_eq!(m.views[0].group.as_deref(), Some("reports"));
        assert_eq!(m.views[0].area, None, "the group's area is the view's");
        assert_eq!(m.views[0].order, Some(20));
        assert_eq!(m.views[1].area, Some(super::Area::Bottom));
        assert_eq!(m.views[1].group, None);
        assert_eq!(m.views[1].order, Some(950));
        // None of them is needed.
        let m = reads(&full());
        assert_eq!(
            (m.views[0].area, m.views[0].group.clone(), m.views[0].order),
            (None, None, None)
        );
        let view = |extra: Value| {
            let mut v = json!({"id": "map", "entry": "dist/view/map/index.html", "open": "dock"});
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            set(&full(), "views", json!([v]))
        };
        reads(&view(json!({"area": "top", "order": 0})));
        reads(&view(json!({"order": u64::MAX})));
        refuses(
            &view(json!({"area": "side"})),
            "views[0].area: expected top or bottom",
        );
        for bad in [json!(-1), json!(1.5), json!("350"), json!(null)] {
            refuses(
                &view(json!({"order": bad})),
                &format!("views[0].order {bad}: expected a whole number from 0"),
            );
        }
        refuses(
            &view(json!({"group": "tools"})),
            "views[0].group tools: no group of this plugin's groups",
        );
        // A view in a group is in the group's area: one that says another
        // area contradicts it.
        let mut m: Map<String, Value> = serde_json::from_str(&placed()).unwrap();
        m["views"][0]["area"] = json!("bottom");
        let out = value(&Value::Object(m)).unwrap_err();
        assert_eq!(out, ["views[0].area bottom: the group reports is in top"]);
        let mut m: Map<String, Value> = serde_json::from_str(&placed()).unwrap();
        m["views"][0]["area"] = json!("top");
        reads(&Value::Object(m));
    }

    /// #4145: a group is the plugin's own, `{id, title, area, order}` with
    /// a parent `group` of the same plugin, two levels at most
    /// (tehas-industry#2227: a nested menu always comes from one part).
    #[test]
    fn a_group_is_the_plugins_own_and_two_levels_at_most() {
        let m = reads(&placed());
        assert_eq!(
            m.groups,
            [
                super::Group {
                    id: "tools".into(),
                    title: "Tools".into(),
                    area: super::Area::Top,
                    order: 350,
                    group: None,
                },
                super::Group {
                    id: "reports".into(),
                    title: "Reports".into(),
                    area: super::Area::Top,
                    order: 10,
                    group: Some("tools".into()),
                },
            ]
        );
        let groups = |g: Value| {
            let mut m: Map<String, Value> = serde_json::from_str(&placed()).unwrap();
            m["groups"] = g;
            Value::Object(m)
        };
        let tools = json!({"id": "tools", "title": "Tools", "area": "top", "order": 350});
        let reports = json!({"id": "reports", "title": "Reports", "area": "top", "order": 10,
                             "group": "tools"});
        // A parent named after its child reads: the list is read whole
        // before a parent is looked up.
        reads(&groups(json!([reports.clone(), tools.clone()])));
        let out = value(&groups(json!([
            tools.clone(),
            reports.clone(),
            tools.clone()
        ])))
        .unwrap_err();
        assert_eq!(out, ["groups[2]: the group tools is there twice"]);
        let mut deep = json!({"id": "deep", "title": "Deep", "area": "top", "order": 1,
                              "group": "reports"});
        let out = value(&groups(json!([
            tools.clone(),
            reports.clone(),
            deep.clone()
        ])))
        .unwrap_err();
        assert_eq!(
            out,
            ["groups[2].group reports: a group in a group holds no group, two levels at most"]
        );
        deep["group"] = json!("deep");
        let out = value(&groups(json!([
            tools.clone(),
            reports.clone(),
            deep.clone()
        ])))
        .unwrap_err();
        assert_eq!(
            out,
            ["groups[2].group deep: a group in a group holds no group, two levels at most"]
        );
        deep["group"] = json!("nowhere");
        let out = value(&groups(json!([
            tools.clone(),
            reports.clone(),
            deep.clone()
        ])))
        .unwrap_err();
        assert_eq!(
            out,
            ["groups[2].group nowhere: no group of this plugin's groups"]
        );
        let mut low = reports.clone();
        low["area"] = json!("bottom");
        let out = value(&groups(json!([tools.clone(), low]))).unwrap_err();
        assert_eq!(out, ["groups[1].area bottom: the group tools is in top"]);
        // Each of id, title, area and order is needed, and no other key.
        for key in ["id", "title", "area", "order"] {
            let mut t = tools.clone();
            t.as_object_mut().unwrap().remove(key);
            let out = value(&groups(json!([t, reports.clone()]))).unwrap_err();
            assert!(
                out.iter()
                    .any(|w| w == &format!("groups[0].{key} is missing")),
                "{key}: {out:?}"
            );
        }
        let mut t = tools.clone();
        t["open"] = json!("dock");
        refuses(
            &groups(json!([t, reports.clone()])),
            "groups[0].open: no field of manifest version 2",
        );
        let mut t = tools.clone();
        t["id"] = json!("Tools");
        refuses(
            &groups(json!([t])),
            "groups[0].id: expected 1 to 16 characters of a-z and -",
        );
        let mut t = tools.clone();
        t["title"] = json!("T".repeat(25));
        refuses(
            &groups(json!([t])),
            "groups[0].title: expected 1 to 24 characters",
        );
        let mut t = tools.clone();
        t["area"] = json!("side");
        refuses(
            &groups(json!([t])),
            "groups[0].area: expected top or bottom",
        );
        let mut t = tools.clone();
        t["order"] = json!(-5);
        refuses(
            &groups(json!([t])),
            "groups[0].order -5: expected a whole number from 0",
        );
        // One to four groups.
        refuses(&groups(json!([])), "groups: expected 1 to 4 groups");
        let five: Vec<Value> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|id| json!({"id": id, "title": id, "area": "top", "order": 1}))
            .collect();
        refuses(&groups(json!(five)), "groups: expected 1 to 4 groups");
        let mut four = five.clone();
        four.pop();
        four[0] = tools.clone();
        four[1] = reports.clone();
        reads(&groups(json!(four)));
        refuses(&groups(json!({"tools": tools})), "groups: expected a list");
        refuses(&groups(json!([1])), "groups[0]: expected an object");
        // Groups hold views: with none there is nothing to hold.
        refuses(
            &set(&bare(), "groups", json!([tools])),
            "groups: a group holds views, and there are none",
        );
        // An adapter draws nothing, so it has no groups.
        let out = value(&set(
            &adapter(),
            "groups",
            json!([{"id": "x", "title": "X", "area": "top", "order": 1}]),
        ))
        .unwrap_err();
        assert_eq!(out, ["groups: an adapter has no groups"]);
        // A parent that is not a name is refused as no group of the list.
        let mut low = reports.clone();
        low["group"] = json!(7);
        let out = value(&groups(json!([tools.clone(), low]))).unwrap_err();
        assert_eq!(out, ["groups[1].group 7: no group of this plugin's groups"]);
        let mut low = reports.clone();
        low["group"] = json!("Tools");
        let out = value(&groups(json!([tools.clone(), low]))).unwrap_err();
        assert_eq!(
            out,
            ["groups[1].group \"Tools\": no group of this plugin's groups"]
        );
    }

    /// #4145: the three additions are fields of version 2: a manifest of a
    /// plugin built before them reads as it did, and one that carries them
    /// all reads whole.
    #[test]
    fn the_version_line_fields_are_additions_only() {
        let m = reads(&set(
            &set(&placed(), "version", json!("0.3.1")),
            "requires",
            json!({"tehas": "2.1", "industry": "2.1"}),
        ));
        assert_eq!(m.version.map(|v| v.to_string()).as_deref(), Some("0.3.1"));
        assert_eq!(m.requires.len(), 2);
        assert_eq!(m.groups.len(), 2);
        let m = reads(&full());
        assert!(m.version.is_none() && m.requires.is_empty() && m.groups.is_empty());
        let m = reads(&set(
            &set(&adapter(), "version", json!("1.0.0")),
            "requires",
            json!({"tehas": "2.1"}),
        ));
        assert_eq!(m.kind, Kind::Adapter);
        assert_eq!(m.requires.len(), 1);
    }

    /// The longest value a law of the cut can give: the manifest is at most
    /// 65536 bytes, and the rest of it needs room.
    const LONG: usize = 60000;
    /// A value that would move the cursor and turn the text if it printed.
    const HOSTILE: &str = "a\u{1b}[2J\u{202e}b";

    /// A manifest with `v` put at `key` of the object or the list at the
    /// JSON pointer `parent`.
    fn put(m: &impl Display, parent: &str, key: &str, v: impl Display) -> String {
        let mut doc: Value = serde_json::from_str(&m.to_string()).unwrap();
        let v: Value = serde_json::from_str(&v.to_string()).unwrap();
        match doc.pointer_mut(parent).unwrap() {
            Value::Object(o) => drop(o.insert(key.into(), v)),
            Value::Array(a) => a[key.parse::<usize>().unwrap()] = v,
            other => panic!("{parent} is {other}"),
        }
        doc.to_string()
    }

    /// The reasons of a manifest read plain, or none when it is read.
    fn plain_errs(m: &str) -> Vec<String> {
        read(m.as_bytes(), "demo").err().unwrap_or_default()
    }

    /// The reasons of a manifest read under the annex `obeya` at `2.1`.
    fn under_errs(m: &str) -> Vec<String> {
        read_embedded(m.as_bytes(), "demo", "obeya", "2.1")
            .err()
            .unwrap_or_default()
    }

    /// What is wrong with the reasons that say `needle`: none there, one of
    /// 200 characters or more, one unquoted, or one with ESC or U+202E raw.
    fn fault(errs: &[String], needle: &str) -> Option<String> {
        let hits: Vec<&String> = errs.iter().filter(|e| e.contains(needle)).collect();
        if hits.is_empty() {
            let some: Vec<String> = errs.iter().map(|e| e.chars().take(80).collect()).collect();
            return Some(format!("{needle}: no reason, of {some:?}"));
        }
        for e in hits {
            let n = e.chars().count();
            if n >= 200 {
                return Some(format!("{needle}: {n} characters"));
            }
            if e.contains(['\u{1b}', '\u{202e}']) {
                return Some(format!("{needle}: raw {}", e.escape_debug()));
            }
            if !e.contains('"') {
                return Some(format!("{needle}: unquoted {e}"));
            }
        }
        None
    }

    /// Runs each case on a long value and, where `hostile` says it reaches
    /// the same reason, on [`HOSTILE`], and gives every fault.
    fn faults(cases: &[Case]) -> Vec<String> {
        let long = "a".repeat(LONG);
        let mut got = Vec::new();
        for (needle, hostile, errs) in cases {
            got.extend(fault(&errs(&long), needle));
            if *hostile {
                got.extend(fault(&errs(HOSTILE), needle).map(|f| format!("hostile {f}")));
            }
        }
        got
    }

    /// A needle, whether the hostile value reaches it, and the reasons a
    /// manifest holding the value gives.
    type Case = (&'static str, bool, Box<dyn Fn(&str) -> Vec<String>>);

    /// Every value a refusal copies as JSON is shown cut, quoted and
    /// escaped: the operator spec 2.2's sentence holds for the manifest.
    #[test]
    fn a_long_value_in_the_manifest_is_shown_cut_and_quoted() {
        let cases: Vec<Case> = vec![
            (
                "out of the table's bounds",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "timeout", json!(t)))),
            ),
            (
                "expected a file under dist/,",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "driver", json!(format!("dist/{t}"))))),
            ),
            (
                "expected a file or a folder under src/",
                true,
                Box::new(|t| {
                    plain_errs(&put(
                        &full(),
                        "/wasm/score",
                        "source",
                        json!(format!("src/{t}")),
                    ))
                }),
            ),
            (
                "or a .md file under skills/",
                false,
                Box::new(|t| {
                    let p = format!("skills/x/{}", &t[..200]);
                    plain_errs(&set(&full(), "skills", json!([p])))
                }),
            ),
            (
                "reads manifest version 2",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "plugin", json!(t)))),
            ),
            (
                "-r<revision>",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "spec", json!(t)))),
            ),
            (
                "admits plugin or adapter",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "kind", json!(t)))),
            ),
            (
                "admits starlingmonkey or component",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "runtime", json!(t)))),
            ),
            (
                "version \"",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "version", json!(t)))),
            ),
            (
                "requires.tehas",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "requires", json!({"tehas": t})))),
            ),
            (
                "expected 40 lowercase hex digits",
                true,
                Box::new(|t| {
                    under_errs(&set(
                        &set(&bare(), "requires", json!({"annex": {"obeya": "2.1"}})),
                        "commit",
                        json!(t),
                    ))
                }),
            ),
            (
                "views[0].order",
                true,
                Box::new(|t| plain_errs(&put(&full(), "/views/0", "order", json!(t)))),
            ),
            (
                "groups[0].order",
                true,
                Box::new(|t| {
                    plain_errs(&set(
                        &full(),
                        "groups",
                        json!([{"id": "g", "title": "G", "area": "top", "order": t}]),
                    ))
                }),
            ),
            (
                "groups[0].group",
                true,
                Box::new(|t| {
                    plain_errs(&set(
                        &full(),
                        "groups",
                        json!([{"id": "g", "title": "G", "area": "top", "order": 1, "group": [t]}]),
                    ))
                }),
            ),
        ];
        let got = faults(&cases);
        assert!(got.is_empty(), "{got:?}");
    }

    /// Every key, id, ask, path and name a refusal copies from the
    /// manifest is shown cut, quoted and escaped when it is long or does
    /// not print.
    #[test]
    fn a_long_key_or_word_in_the_manifest_is_shown_cut_and_quoted() {
        let sha = sha();
        let commit = "a".repeat(40);
        let cases: Vec<Case> = vec![
            (
                "no field of manifest version 2",
                true,
                Box::new(|t| plain_errs(&set(&bare(), t, 1))),
            ),
            (
                "actions[refresh].",
                true,
                Box::new(|t| plain_errs(&put(&full(), "/actions/refresh", t, 1))),
            ),
            (
                "not a part tehas knows",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "requires", json!({t: "1.0"})))),
            ),
            (
                "requires.annex.",
                true,
                Box::new(|t| under_errs(&set(&bare(), "requires", json!({"annex": {t: 1}})))),
            ),
            (
                "is asked twice",
                false,
                Box::new(|_| {
                    let times: Vec<String> = (0..24).map(|h| format!("{h:02}:00")).collect();
                    let word = format!("clock:daily@{}", times.join(","));
                    plain_errs(&set(&bare(), "asks", json!(["product", word, word])))
                }),
            ),
            (
                "expected 1 to 16 characters",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "actions", json!({t: {"label": "X"}})))),
            ),
            (
                "views[0].group",
                true,
                Box::new(|t| plain_errs(&put(&full(), "/views/0", "group", json!(t)))),
            ),
            (
                "groups[0].group",
                true,
                Box::new(|t| {
                    plain_errs(&set(
                        &full(),
                        "groups",
                        json!([{"id": "g", "title": "G", "area": "top", "order": 1, "group": t}]),
                    ))
                }),
            ),
            (
                "is there twice",
                false,
                Box::new(|t| {
                    let p = format!("skills/{}/a.md", &t[..240]);
                    plain_errs(&set(&full(), "skills", json!([p, p])))
                }),
            ),
            (
                "the skill \"",
                false,
                Box::new(|t| {
                    let p = format!("skills/{}/a.md", &t[..240]);
                    plain_errs(&set(&full(), "skills", json!([p])))
                }),
            ),
            (
                "is the view",
                false,
                Box::new(|t| {
                    let p = format!("dist/view/{}.html", &t[..240]);
                    let one = put(&full(), "/views/0", "entry", json!(p));
                    plain_errs(&put(&one, "/views/1", "entry", json!(p)))
                }),
            ),
            (
                "the hook \"",
                false,
                Box::new(|t| {
                    let hooks = json!([{"at": format!("hook:a:{t}"), "entry": "dist/h.js"}]);
                    plain_errs(&set(&full(), "hooks", hooks))
                }),
            ),
            (
                "wasm[",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "wasm", json!({t: 1})))),
            ),
            (
                "vendor[",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "vendor", json!({t: 1})))),
            ),
            (
                "origins[",
                true,
                Box::new(|t| plain_errs(&set(&bare(), "origins", json!({t: 1})))),
            ),
            (
                ".files[",
                true,
                Box::new(move |t| {
                    let files = json!({format!("{t} x"): sha.clone()});
                    let lib = json!({"lib": {"version": "1.0.0", "upstream": "npm:lib@1.0.0", "files": files}});
                    plain_errs(&set(&bare(), "vendor", lib))
                }),
            ),
            (
                "not a file name",
                true,
                Box::new(|t| {
                    let npm = super::upstream("npm:pad@1.0.0").unwrap();
                    vec![
                        super::upstream_url(&npm, &format!("{t}/.."), crate::hosts::shipped())
                            .unwrap_err(),
                    ]
                }),
            ),
            (
                "no address to build",
                false,
                Box::new(move |t| {
                    let git = super::upstream(&format!("git:{t}/o/r@{commit}")).unwrap();
                    vec![super::upstream_url(&git, "x.js", crate::hosts::shipped()).unwrap_err()]
                }),
            ),
        ];
        let got = faults(&cases);
        assert!(got.is_empty(), "{got:?}");
    }

    /// An ask a refusal copies, and what the grant module says of it, is
    /// shown cut, quoted and escaped, the long skill id among them.
    #[test]
    fn a_long_ask_is_shown_cut_and_quoted() {
        let asks = |word: String| plain_errs(&set(&bare(), "asks", json!(["product", word])));
        let cases: Vec<Case> = vec![
            (
                "asks: ",
                true,
                Box::new(move |t| asks(format!("skill:{t}"))),
            ),
            ("asks: ", true, Box::new(move |t| asks(t.to_string()))),
            (
                "wants a value",
                true,
                Box::new(move |t| asks(format!("{t}:"))),
            ),
            (
                "its value is over",
                true,
                Box::new(move |t| asks(format!("{t}:{}", "a".repeat(70)))),
            ),
            (
                "is not daily",
                true,
                Box::new(move |t| asks(format!("clock:{t}@06:00"))),
            ),
            (
                "is not a time",
                true,
                Box::new(move |t| asks(format!("clock:daily@{t}"))),
            ),
            (
                "asks: ",
                true,
                Box::new(move |t| asks(format!("every:5{t}"))),
            ),
            ("asks: ", true, Box::new(move |t| asks(format!("live:{t}")))),
        ];
        let got = faults(&cases);
        assert!(got.is_empty(), "{got:?}");
    }

    /// What the schema rules say of an action's `args` is shown cut, quoted
    /// and escaped where it copies a key or a property's path.
    #[test]
    fn a_long_key_in_an_actions_args_is_shown_cut_and_quoted() {
        let args = |a: Value| plain_errs(&put(&full(), "/actions/refresh", "args", a));
        // The schema is at most 4096 bytes.
        let cut = |t: &str| t[..t.len().min(4000)].to_string();
        let cases: Vec<Case> = vec![
            (
                "is not allowed",
                true,
                Box::new(move |t| args(json!({"type": "object", cut(t): 1}))),
            ),
            (
                "needs maxLength",
                true,
                Box::new(move |t| {
                    args(json!({"type": "object", "properties": {cut(t): {"type": "string"}}}))
                }),
            ),
            (
                "nested deeper",
                false,
                Box::new(move |t| {
                    let mut s = json!({"type": "string"});
                    for _ in 0..6 {
                        s = json!({"type": "object", "properties": {&t[..600]: s}});
                    }
                    args(s)
                }),
            ),
        ];
        let got = faults(&cases);
        assert!(got.is_empty(), "{got:?}");
    }

    /// Whether every place `t` stands in `why` is between quotes.
    fn quoted_in(why: &str, t: &str) -> bool {
        let mut inside = Vec::with_capacity(why.len());
        let (mut open, mut escaped) = (false, false);
        for b in why.bytes() {
            if b == b'"' && !escaped {
                open = !open;
            }
            escaped = b == b'\\' && !escaped;
            inside.push(open);
        }
        why.match_indices(t).all(|(i, _)| inside[i])
    }

    /// A key, an id, an ask, a name or a path a refusal copies is shown
    /// bare only when it has passed its field's own grammar; off it, it is
    /// quoted, so no reason reads as two.
    #[test]
    fn a_text_off_its_grammar_is_shown_quoted() {
        const T: &str = "driver:dist/a.js;asks:";
        const U: &str = "x;actions[y]:ok";
        let sha = sha();
        let asks = |word: String| plain_errs(&set(&bare(), "asks", json!(["product", word])));
        let args = |a: Value| plain_errs(&put(&full(), "/actions/refresh", "args", a));
        let lib =
            json!({"lib": {"version": "1.0.0", "upstream": "npm:lib@1.0.0", "files": {U: sha}}});
        let cases: Vec<(&str, &str, Vec<String>)> = vec![
            ("a top level key", T, plain_errs(&set(&bare(), T, 1))),
            (
                "a top level key under an annex",
                U,
                under_errs(&set(&bare(), U, 1)),
            ),
            (
                "a key of a closed object",
                U,
                plain_errs(&put(&full(), "/views/0", U, 1)),
            ),
            (
                "a part of requires",
                U,
                plain_errs(&set(&bare(), "requires", json!({U: "1.0"}))),
            ),
            (
                "a key of requires.annex",
                U,
                under_errs(&set(&bare(), "requires", json!({"annex": {U: 1}}))),
            ),
            ("an ask", U, asks(U.to_string())),
            ("the front of an ask", "x;y", asks("x;y:".to_string())),
            ("a live name", U, asks(format!("live:{U}"))),
            ("a day of clock", U, asks(format!("clock:{U}@06:00"))),
            ("a time of clock", U, asks(format!("clock:daily@{U}"))),
            ("a unit of every", U, asks(format!("every:5{U}"))),
            (
                "an action id",
                U,
                plain_errs(&set(&bare(), "actions", json!({U: {"label": "X"}}))),
            ),
            (
                "a view's group",
                U,
                plain_errs(&put(&full(), "/views/0", "group", json!(U))),
            ),
            (
                "a group's group",
                U,
                plain_errs(&set(
                    &full(),
                    "groups",
                    json!([{"id": "g", "title": "G", "area": "top", "order": 1, "group": U}]),
                )),
            ),
            (
                "a wasm name",
                U,
                plain_errs(&set(&bare(), "wasm", json!({U: 1}))),
            ),
            (
                "a vendor name",
                U,
                plain_errs(&set(&bare(), "vendor", json!({U: 1}))),
            ),
            ("a vendor file", U, plain_errs(&set(&bare(), "vendor", lib))),
            (
                "an origin id",
                U,
                plain_errs(&set(&bare(), "origins", json!({U: 1}))),
            ),
            ("a schema key", U, args(json!({"type": "object", U: 1}))),
            (
                "a schema path",
                U,
                args(json!({"type": "object", "properties": {U: {"type": "string"}}})),
            ),
            (
                "a JSON value",
                "[1]",
                plain_errs(&set(&bare(), "timeout", json!([1]))),
            ),
        ];
        let mut got = Vec::new();
        for (what, t, why) in &cases {
            let hits: Vec<&String> = why.iter().filter(|e| e.contains(t)).collect();
            if hits.is_empty() {
                got.push(format!("{what}: no reason, of {why:?}"));
            }
            for e in hits.into_iter().filter(|e| !quoted_in(e, t)) {
                got.push(format!("{what}: {e}"));
            }
        }
        assert!(got.is_empty(), "{got:#?}");
    }

    /// One bound for every copy: a value that prints long once escaped is
    /// cut by its printed length, and a reason that copies a value twice
    /// still fits.
    #[test]
    fn a_value_that_escapes_long_is_cut_by_its_printed_length() {
        let bidi = "\u{202e}".repeat(60);
        let asks = |word: String| plain_errs(&set(&bare(), "asks", json!(["product", word])));
        let cases: Vec<(&str, &str, Vec<String>)> = vec![
            (
                "60 U+202E as a key",
                "no field",
                plain_errs(&set(&bare(), &bidi, 1)),
            ),
            (
                "60 U+202E as a day",
                "is not daily",
                asks(format!("clock:{bidi}@06:00")),
            ),
            (
                "60 U+202E as a time",
                "is not a time",
                asks(format!("clock:daily@{bidi}")),
            ),
            (
                "every: and 64 digits",
                "has no unit",
                asks(format!("every:{}", "9".repeat(64))),
            ),
        ];
        let mut got = Vec::new();
        for (what, needle, why) in &cases {
            match why.iter().find(|e| e.contains(needle)) {
                None => got.push(format!("{what}: no reason, of {why:?}")),
                Some(e) if e.chars().count() >= 200 => {
                    got.push(format!("{what}: {} characters", e.chars().count()))
                }
                Some(e) if !e.contains("…\"") => {
                    got.push(format!("{what}: no mark of a cut: {e}"))
                }
                Some(_) => {}
            }
        }
        assert!(got.is_empty(), "{got:#?}");
    }

    /// A value that passed its grammar but is longer than the cut is
    /// quoted and cut too, so no copy prints past the bound.
    #[test]
    fn a_checked_value_longer_than_the_cut_is_quoted_and_cut() {
        let realm = "a".repeat(64);
        let cases = [
            (
                "every: 62 zeros and 5m",
                "is written",
                plain_errs(&set(
                    &bare(),
                    "asks",
                    json!(["product", format!("every:{}5m", "0".repeat(62))]),
                )),
            ),
            (
                "a realm of 64 letters",
                "is no realm",
                plain_errs(&set(
                    &adapter(),
                    "adapter",
                    json!({
                    "world": world("2.0.0"), "component": "dist/wasm/adapter.wasm",
                    "realms": ["code-host", realm], "ports": ["p"], "credential": "github"}),
                )),
            ),
        ];
        let mut got = Vec::new();
        for (what, needle, why) in &cases {
            let Some(e) = why.iter().find(|e| e.contains(needle)) else {
                got.push(format!("{what}: no reason, of {why:?}"));
                continue;
            };
            let longest = e
                .split(|c: char| !c.is_ascii_alphanumeric())
                .map(str::len)
                .max()
                .unwrap_or(0);
            if longest > super::super::SHOWN_MAX || !e.contains("…\"") {
                got.push(format!("{what}: {e}"));
            }
        }
        assert!(got.is_empty(), "{got:#?}");
    }
}
