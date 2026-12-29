//! `cargo xtask surface` writes the surface list of the line this tree is
//! on: `api/surface-2.4.txt` here, every public name of industry 2.4, one
//! per line with its kind first, sorted. The line is the `major.minor` of
//! the version in `crates/industry/Cargo.toml`, and [`file`] names each
//! line's list; a tree on a line the tool has no list for stops. Once a
//! line has released, its list stands as released: only a tree of that
//! line writes it. The list of 2.0,
//! `api/surface-2.0.txt`, is what industry 2.0 released, kept and never
//! written again; `api/surface-2.1-departures.txt` names, by hand, each of
//! its names 2.1 removes (#2263), and `api/surface-2.3-departures.txt` each
//! name of 2.2's list 2.3 removes (#3127). It reads them
//! from the code: the two usage texts, the settings crate's file structs,
//! the routes of the servers' handlers, the consts that name labels,
//! markers, secrets and feature words, the milestone name lists and the
//! public items of `factory-api`. The names that the Interface's program
//! answers people by come from its own list ([`interface`]). `docs/contract.md`
//! says what each kind means and why the names in [`NOT_PUBLIC`] are left out.
//!
//! Which handler or const holds a kind of name is chosen here, in
//! [`ROUTES`] and the functions below; the names themselves come from the
//! code. A source that moved stops the generator with its path, rather than
//! dropping its names from the list.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use syn::visit::Visit;
use syn::{Expr, Lit};

mod code;
mod factory_api;
mod interface;
mod routes;
mod settings;
mod usage;

// The reading modules are private; what the tests name from them is named
// here. `commands` is spelled with its module's word: this module has its own
// `commands`, the step that reads the usage texts.
pub use code::{Code, Function, fill};
pub use factory_api::{MODULES, lines};
pub use interface::checkout;
pub use routes::routes;
pub use usage::commands as usage_commands;

use code::{VisitNode, literals, matched_literals};

/// The surface list of the 2.1 line, from the repository's root: the list
/// 2.1 released, written only by a tree of that line.
pub const FILE_2_1: &str = "api/surface-2.1.txt";

/// The surface list of the 2.2 line.
pub const FILE_2_2: &str = "api/surface-2.2.txt";

/// The surface list of the 2.3 line.
pub const FILE_2_3: &str = "api/surface-2.3.txt";

/// The surface list of the 2.4 line.
pub const FILE_2_4: &str = "api/surface-2.4.txt";

/// The names that stand without effect until 3.0, from the repository's
/// root: one name a line, a tab, then what it did, since when it does
/// nothing and when it goes. Written by hand.
pub const FROZEN_2_X: &str = "api/frozen-2.x.txt";

/// The names of the text of [`FROZEN_2_X`], each with its words. A line with
/// no words, and a name written twice, are refused.
pub fn frozen(text: &str) -> Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let at = format!("{FROZEN_2_X}:{}", n + 1);
        match line.split_once('\t') {
            Some((name, why)) if !name.trim().is_empty() && !why.trim().is_empty() => {
                if out.insert(name.to_owned(), why.to_owned()).is_some() {
                    return Err(format!("{at}: {name} twice"));
                }
            }
            _ => return Err(format!("{at}: not a name, a tab and its words: {line:?}")),
        }
    }
    Ok(out)
}

/// Adds the names of [`FROZEN_2_X`]'s text to those the code has. A name the
/// code still has works, so it is no name without effect: it is refused.
pub fn with_frozen(names: &mut BTreeSet<String>, text: &str) -> Result<(), String> {
    for name in frozen(text)?.into_keys() {
        if !names.insert(name.clone()) {
            return Err(format!(
                "{FROZEN_2_X}: the code still has {name}: take its line out"
            ));
        }
    }
    Ok(())
}

/// The manifest whose version names the line this tree releases: the
/// version industry's releases carry.
const INDUSTRY_MANIFEST: &str = "crates/industry/Cargo.toml";

/// The released minor of this tree: the `major.minor` of the version in
/// [`INDUSTRY_MANIFEST`]. A version that is missing or malformed stops the
/// step: no list is written to a file the tree does not name.
pub fn released_minor(root: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(root.join(INDUSTRY_MANIFEST))
        .map_err(|e| format!("{INDUSTRY_MANIFEST}: {e}"))?;
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("version = \""))
        .ok_or_else(|| format!("{INDUSTRY_MANIFEST}: no version line"))?;
    let version = line
        .strip_prefix("version = \"")
        .and_then(|rest| rest.strip_suffix('"'))
        .ok_or_else(|| format!("{INDUSTRY_MANIFEST}: {line:?} is no version line"))?;
    let parts: Vec<&str> = version.split('.').collect();
    let ok = |w: &str| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit());
    match parts.as_slice() {
        [major, minor, patch, ..] if ok(major) && ok(minor) && !patch.is_empty() => {
            Ok(format!("{major}.{minor}"))
        }
        _ => Err(format!(
            "{INDUSTRY_MANIFEST}: {version:?} is no version like 2.2.0-alpha.8"
        )),
    }
}

/// The surface list of the line `minor`, or nothing when the tool has no
/// list for it: such a line adds its constant and its arm here, rather
/// than have a tree write a list no law reads.
pub fn file(minor: &str) -> Option<&'static str> {
    match minor {
        "2.1" => Some(FILE_2_1),
        "2.2" => Some(FILE_2_2),
        "2.3" => Some(FILE_2_3),
        "2.4" => Some(FILE_2_4),
        _ => None,
    }
}

/// The sentences tehas-obeya matches, each a string const.
const OBEYA_SAYS: &str = "crates/workshop-sync/src/obeya/says.rs";

/// What the file says first, before its names: its own sentence names the
/// line the file describes, the rest names the tool that writes the file
/// and the law that checks it.
fn header(minor: &str) -> String {
    let law = match minor {
        "2.1" | "2.2" => "from the code without its line in api/surface-2.1-departures.txt.",
        _ => {
            "from the code without its line in api/surface-2.1-departures.txt or in\n\
             # api/surface-2.3-departures.txt."
        }
    };
    format!(
        "\
# The public surface of industry {minor}: one name per line, its kind first.
# Written by `cargo xtask surface` from the code; do not edit it by hand.
# docs/contract.md says what each kind means, what is internal and what is
# building. crates/xtask/tests/it/surface.rs fails when this file is not
# what the generator writes, and when a name of api/surface-2.0.txt is gone
# {law}
#
# A placeholder is written <like-this>. ANY is a route that takes any method.
"
    )
}

/// Why a name the code has is not on the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Its feature is building: outside the contract until it ships.
    Building,
    /// Only industry's own parts use it, and they ship together.
    Internal,
}

/// Names the code has that the surface leaves out. A `*` matches any text.
/// Each entry must match a name the generator found, so the list cannot
/// keep an entry for a name that is gone.
pub const NOT_PUBLIC: [(&str, Why); 96] = [
    // What industry-pull.service runs: its checked pull, and the end of a
    // pull git stopped. The unit is written by the same release, and nobody
    // else calls them.
    ("command industry settings finish-pull", Why::Internal),
    (
        "flag industry settings finish-pull --checkout",
        Why::Internal,
    ),
    ("command industry settings pull", Why::Internal),
    ("flag industry settings pull --checkout", Why::Internal),
    ("flag industry settings pull --repo", Why::Internal),
    ("flag industry settings pull --state", Why::Internal),
    // What an upgrade asks of the release it puts in place.
    ("command industry workshop lock", Why::Internal),
    // What an upgrade to a release that does not know the factories' read
    // interface runs first, of the release in place, and what the unit
    // industry-read-pass.service runs.
    ("command industry read leave", Why::Internal),
    ("command industry read pass", Why::Internal),
    // The factories' reads over HTTPS (#3400): no factory's release has them
    // yet. Public with the first list of 2.4, and then these entries go.
    ("command industry read", Why::Building),
    ("command industry read on", Why::Building),
    ("command industry read first", Why::Building),
    ("command industry read learn", Why::Building),
    ("command industry read keys", Why::Building),
    ("command industry read confirm", Why::Building),
    ("flag industry read on --yes", Why::Building),
    ("flag industry read learn --yes", Why::Building),
    // Field reports from tehas-om (spec 2026-11-21-om-intake.md): deployed
    // nowhere yet.
    ("command industry om", Why::Building),
    ("command industry om intake", Why::Building),
    ("flag industry om intake *", Why::Building),
    // Plugins (#3232): no factory gets one until a vendored kit reads them.
    ("command industry plugin", Why::Building),
    ("command industry plugin disable", Why::Building),
    ("command industry plugin list", Why::Building),
    ("flag industry plugin *", Why::Building),
    ("section factory.toml [om]", Why::Building),
    ("setting factory.toml [om] *", Why::Building),
    // tehas's `tehas plugin skills --json` (api/plugin-skills.schema.json)
    // is a building feature outside tehas 2.0's frozen surface, and 2.1
    // reshapes it; a frozen type over it would force a 3.0. Building here
    // too, until tehas ships plugins.
    ("factory-api struct PluginSkills", Why::Building),
    ("factory-api field PluginSkills::*", Why::Building),
    ("factory-api method PluginSkills::*", Why::Building),
    ("factory-api struct Skill", Why::Building),
    ("factory-api field Skill::*", Why::Building),
    ("factory-api enum ChatHost", Why::Building),
    ("factory-api * ChatHost::*", Why::Building),
    // The shaping read is shaped from the skills, so it is building with
    // them (docs/contract.md, "What is building").
    ("factory-api struct Shaping", Why::Building),
    ("factory-api * Shaping::*", Why::Building),
    ("factory-api fn plugin_skills_args", Why::Building),
    (
        "factory-api method factory::Factory::plugin_skills",
        Why::Building,
    ),
    // The factory's adapter row, the plugin of kind `adapter` inside the
    // `plugins` array of `tehas plugin --json`; the top-level `adapter`,
    // a name, is not read (#2506): building with the plugins until the
    // tehas release that ships the row (docs/contract.md, "What is
    // building"). Industry only ever reads the row.
    ("factory-api fn plugin_args", Why::Building),
    ("factory-api struct AdapterRow", Why::Building),
    ("factory-api field AdapterRow::*", Why::Building),
    ("factory-api method AdapterRow::*", Why::Building),
    ("factory-api fn plugin_take_args", Why::Building),
    ("factory-api struct RunningPlugin", Why::Building),
    ("factory-api field RunningPlugin::*", Why::Building),
    ("factory-api method RunningPlugin::*", Why::Building),
    ("factory-api struct PluginStand", Why::Building),
    ("factory-api field PluginStand::*", Why::Building),
    ("factory-api method PluginStand::*", Why::Building),
    ("factory-api enum AdapterState", Why::Building),
    ("factory-api * AdapterState::*", Why::Building),
    (
        "factory-api method factory::Factory::plugin_read",
        Why::Building,
    ),
    // IND-G9 PR C: factory-api's argument builders, the shell quoter and
    // the three free mcp readers, which only industry's own crates use.
    // Their callers are host steps that run through `Runner`, beside or
    // before a `Backend` (provision, millwright, gate-client), and
    // the mcp binary. They stay `pub` in the code, so no retired.names
    // lines; 2.x drops them once the ports land. `refresh_pr_args` stays
    // on the surface: the end-to-end repository's refresh seam runs its words against a real
    // tehas. The plan, tehas-5b's ruling (2026-11-25).
    ("factory-api fn factory::api_args", Why::Internal),
    ("factory-api fn disk::disk_args", Why::Internal),
    ("factory-api fn history_after", Why::Internal),
    ("factory-api fn history_all", Why::Internal),
    ("factory-api fn start_args", Why::Internal),
    // The hop from 2.1 (xtask) runs the signed release's `status` on a
    // made-up host: a host step, like the rest of this group.
    ("factory-api fn status_args", Why::Internal),
    ("factory-api method OrderSet::args", Why::Internal),
    ("factory-api fn factory::update_args", Why::Internal),
    ("factory-api fn factory::update_check_args", Why::Internal),
    ("factory-api fn factory::update_check_failed", Why::Internal),
    ("factory-api fn factory::update_pending_args", Why::Internal),
    // The pins of a factory's labels: the builder of `tehas labels`, which
    // only provision's create and upgrade use, after the labels are made on
    // the upstream's path.
    ("factory-api fn factory::labels_args", Why::Internal),
    ("factory-api fn factory::state_pack_args", Why::Internal),
    ("factory-api fn factory::state_unpack_args", Why::Internal),
    ("factory-api fn disk_cycles_args", Why::Internal),
    ("factory-api fn settings_rules::rules_args", Why::Internal),
    ("factory-api fn settings_rules::valid_args", Why::Internal),
    ("factory-api fn factory::quote", Why::Internal),
    ("factory-api fn mcp::history_line", Why::Internal),
    ("factory-api fn mcp::session_ended", Why::Internal),
    ("factory-api fn mcp::status_of_health", Why::Internal),
    // Machine setup: the owner, 2026-11-25. Building in 2.x so it can move
    // to tehas-infra before 3.0 (docs/contract.md, "What is building").
    ("section industry.toml [backend]", Why::Building),
    ("setting industry.toml [backend] *", Why::Building),
    ("value industry.toml [backend] *", Why::Building),
    ("section factory.toml [machine]", Why::Building),
    ("setting factory.toml [machine] *", Why::Building),
    // The plugins industry offers, its list (#1758, spec
    // 2026-12-07-plugin-page.md): plugins are building until the release
    // that ships them (docs/contract.md, "What is building").
    ("section industry.toml [[plugin]]", Why::Building),
    ("setting industry.toml [[plugin]] *", Why::Building),
    // The plugin words' own list and the vendored kit's words the push is
    // held to (#1760): plugins are building until the release that ships
    // them (docs/contract.md, "What is building"). The words' feature-word
    // lines stay on the surface.
    ("factory-api const PLUGIN_FLEET", Why::Building),
    ("factory-api const PLUGIN_LIST", Why::Building),
    ("factory-api const PLUGIN_WORDS", Why::Building),
    ("factory-api fn kit_words", Why::Building),
    // The word the push of a factory's adapter upstream is held to
    // (#1773). The vendored kit lists it now, so the push writes the
    // four lines for a factory on a release that takes them;
    // the name stays building all the same, as the upstream may change
    // or go until the release that ships it (docs/contract.md, "What is
    // building"). It is in no list of words, so it has no feature-word
    // line.
    ("factory-api const ADAPTER_UPSTREAM", Why::Building),
    // The sandbox, a person's own session on a factory's line (epic
    // #1843): its settings come first, and nothing reads them until the
    // front door ships (docs/contract.md, "What is building").
    ("section industry.toml [sandbox]", Why::Building),
    ("setting industry.toml [sandbox] *", Why::Building),
    ("section factory.toml [sandbox]", Why::Building),
    ("setting factory.toml [sandbox] *", Why::Building),
    // The key a person's kept refresh tokens are sealed with (#1846),
    // which init makes with `[sandbox]`: the front door reads it.
    ("secret INDUSTRY_SANDBOX_TOKENS_KEY", Why::Building),
    // Its sessions on a factory, `tehas session` (tehas-factory #3427 and
    // #3428), building on tehas's side too: placed and swept by the
    // industry (#1848, #1849), called by nothing until the front door
    // ships.
    ("factory-api * session::*", Why::Building),
    ("factory-api field Status::sessions", Why::Building),
    (
        "factory-api method factory::Factory::session_*",
        Why::Building,
    ),
    // The fake factory the sandbox's tests use, behind its feature.
    ("factory-api * fake::*", Why::Internal),
    // The gateway's adapter listener, the factories' mutual TLS route to
    // their suppliers (#1773): its settings come first, and it serves
    // nothing until its forwarding ships (docs/contract.md, "What is
    // building"). Its routes are in a module the generator does not read
    // yet.
    ("setting industry.toml [gateway] adapter_*", Why::Building),
    // A factory's pins, and its client certificate and key on industry's
    // host, which the push puts on its machine for the adapter upstream
    // (#2634).
    ("setting factory.toml adapter_*", Why::Building),
    // Its interim origin list per factory, the section and its keys, which
    // the signed list takes over when the factory's plugins ship.
    ("* factory.toml [[adapter_origins]]*", Why::Building),
];

/// A handler whose routes are read, all of them public, and the prefix its
/// paths go under. The senders' two are read by [`senders`].
pub struct RouteSource {
    pub kind: &'static str,
    pub file: &'static str,
    pub func: &'static str,
    pub prefix: &'static str,
}

pub const ROUTES: [RouteSource; 3] = [
    RouteSource {
        kind: "route",
        file: "crates/workshop/src/web.rs",
        func: "obeya_route",
        prefix: "/annex/obeya/",
    },
    RouteSource {
        kind: "route",
        file: "crates/workshop/src/web/obeya.rs",
        func: "obeya_factory",
        prefix: "/annex/obeya/f/<factory>/",
    },
    RouteSource {
        kind: "route",
        file: "crates/workshop/src/web.rs",
        func: "factory_site",
        prefix: "/host/",
    },
];

const MAIN: &str = "crates/industry/src/main.rs";
const HOST_CLI: &str = "crates/industry/src/host/cli.rs";
const CREDS: &str = "crates/industry-host/src/creds.rs";
const WORKSHOP_RS: &str = "crates/service-containers/src/workshop.rs";
const GATEWAY_CONFIG: &str = "crates/gateway/src/config.rs";
/// The gateway's proxy, read for its routes, headers, statuses and
/// pass-through. Public for the surface tests.
pub const PROXY: &str = "crates/gateway/src/proxy.rs";
/// The relay loop, moved out of the proxy file. Its refusals are the
/// gateway's answers too, so the statuses are read from here as well.
/// Public for the surface tests.
pub const PROXY_RELAY: &str = "crates/gateway/src/proxy/relay.rs";
/// The body limit, the route's own layer. Its 413 is the gateway's
/// answer too, so the statuses are read from here as well.
const PROXY_LIMIT: &str = "crates/gateway/src/limit.rs";
/// The gateway's recorded answers, including the ones a model server made.
/// Public for the surface tests.
pub const GATEWAY_SAMPLES: &str = "crates/gateway/tests/samples";
const WEB: &str = "crates/workshop/src/web.rs";
/// What industry answers beside the people's address, read for the senders'
/// two routes.
const PASSED_ON: &str = "crates/workshop/src/web/passed_on.rs";
/// The relay of an annex's framed views, read for the header that tells an
/// annex the factory.
const RELAY: &str = "crates/workshop/src/web/relay.rs";
const FRAGMENT: &str = "crates/workshop/src/fragment.rs";
const OBEYA: &str = "crates/workshop-sync/src/obeya.rs";
const TICKET: &str = "crates/queue/src/ticket.rs";
const MILESTONE: &str = "crates/queue/src/milestone.rs";
const MARKER: &str = "crates/millwright/src/marker.rs";
/// tehas's table of markers, vendored: the millwright's decision is its
/// row, which the adapter writes (I4 slice 14).
const MARKERS_TSV: &str = "vendor/tehas/host/markers.tsv";
const RELEASE: &str = "crates/millwright/src/release.rs";

/// What the generator found, and the entries of [`NOT_PUBLIC`] that
/// matched nothing.
pub struct Surface {
    pub names: BTreeSet<String>,
    pub unused: Vec<&'static str>,
}

/// Whether `name` matches `pattern`, where `*` is any text.
pub fn glob(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !name.starts_with(first) || name.len() < first.len() + last.len() {
        return false;
    }
    let mut rest = &name[first.len()..];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(at) => rest = &rest[at + mid.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

/// The names of a surface file: its lines that are not comments or empty.
pub fn names(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// The file's text for `names`, describing the line `minor`.
pub fn text(minor: &str, names: &BTreeSet<String>) -> String {
    let mut out = header(minor);
    out.push('\n');
    for n in names {
        out.push_str(n);
        out.push('\n');
    }
    out
}

/// The Rust files under `dir`, from `root`, that hold `needle`.
fn files_with(root: &Path, dir: &str, needle: &str) -> Result<Vec<String>, String> {
    fn walk(path: &Path, out: &mut Vec<std::path::PathBuf>) -> std::io::Result<()> {
        for e in std::fs::read_dir(path)? {
            let p = e?.path();
            if p.is_dir() {
                walk(&p, out)?;
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
        Ok(())
    }
    let mut found = Vec::new();
    walk(&root.join(dir), &mut found).map_err(|e| format!("{dir}: {e}"))?;
    let mut out = Vec::new();
    for p in found {
        let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        if text.contains(needle) {
            let rel = p.strip_prefix(root).map_err(|e| e.to_string())?;
            out.push(rel.to_string_lossy().into_owned());
        }
    }
    out.sort();
    Ok(out)
}

/// Every public name, from the code under `root`, the list of the Interface it
/// is built with, and those of [`FROZEN_2_X`].
pub fn generate(root: &Path) -> Result<Surface, String> {
    generate_with(root, &interface::checkout(root)?)
}

/// [`generate`], with the Interface's folder.
fn generate_with(root: &Path, interface: &Path) -> Result<Surface, String> {
    let exits = files_with(root, "crates/industry/src", "ExitCode::")?;
    let mut files: Vec<&str> = vec![
        MAIN,
        HOST_CLI,
        CREDS,
        WORKSHOP_RS,
        GATEWAY_CONFIG,
        PROXY,
        PROXY_RELAY,
        PROXY_LIMIT,
        WEB,
        PASSED_ON,
        RELAY,
        FRAGMENT,
        OBEYA,
        OBEYA_SAYS,
        TICKET,
        MILESTONE,
        MARKER,
        RELEASE,
        settings::SOURCE,
        settings::OBEYA_VIEW,
        settings::ANNEX,
    ];
    files.extend(ROUTES.iter().map(|r| r.file));
    files.extend(factory_api::MODULES.iter().map(|(f, _)| *f));
    files.extend(exits.iter().map(String::as_str));
    let code = Code::load(root, &files)?;

    let mut all = BTreeSet::new();
    commands(&code, &mut all)?;
    exit_statuses(&code, &exits, &mut all)?;
    file_names(&code, &mut all)?;
    let settings = settings_lines(&code)?;
    values(&code, &settings, &mut all)?;
    all.extend(settings);
    secrets(&code, &mut all)?;
    for r in &ROUTES {
        for route in routes::routes(&code, r.file, r.func, r.prefix)? {
            all.insert(format!("{} {route}", r.kind));
        }
    }
    all.extend(senders(&code)?);
    all.extend(interface::names(interface)?);
    bridge(&code, &mut all)?;
    gateway(&code, root, &mut all)?;
    site_words(&code, root, &mut all)?;
    milestones(&code, &mut all)?;
    for w in code
        .str_list(factory_api::MODULES[0].0, "NEEDED")?
        .into_iter()
        .chain(code.str_list(factory_api::MODULES[0].0, "OPTIONAL")?)
        .chain(code.str_list(factory_api::MODULES[0].0, "PLUGIN_WORDS")?)
    {
        all.insert(format!("feature-word {w}"));
    }
    // The sentences tehas-obeya matches in a refusal's "title".
    for s in code.str_consts(OBEYA_SAYS)?.into_values() {
        all.insert(format!("obeya-sentence {s}"));
    }
    all.extend(factory_api::lines(&code)?);

    let mut used = vec![false; NOT_PUBLIC.len()];
    let mut names: BTreeSet<String> = all
        .into_iter()
        .filter(|n| {
            let mut keep = true;
            for (i, (p, _)) in NOT_PUBLIC.iter().enumerate() {
                if glob(p, n) {
                    used[i] = true;
                    keep = false;
                }
            }
            keep
        })
        .collect();
    let without_effect =
        std::fs::read_to_string(root.join(FROZEN_2_X)).map_err(|e| format!("{FROZEN_2_X}: {e}"))?;
    with_frozen(&mut names, &without_effect)?;
    let unused = NOT_PUBLIC
        .iter()
        .zip(used)
        .filter(|(_, u)| !u)
        .map(|((p, _), _)| *p)
        .collect();
    Ok(Surface { names, unused })
}

/// The senders' message routes: the calls that [`PASSED_ON`] lists as asked
/// with a key, which name the method, held to the paths it hands on.
fn senders(code: &Code) -> Result<BTreeSet<String>, String> {
    let listed = routes::routes(code, PASSED_ON, "asked_with_a_key", "/")?;
    let answered = routes::handed_on(code, PASSED_ON, "answered", "Chat", "/")?;
    let paths: BTreeSet<String> = listed
        .iter()
        .filter_map(|r| Some(r.split_once(' ')?.1.to_owned()))
        .collect();
    if let Some(path) = paths.symmetric_difference(&answered).next() {
        return Err(format!(
            "{PASSED_ON}: asked_with_a_key and answered do not both have {path}"
        ));
    }
    Ok(listed.iter().map(|r| format!("route {r}")).collect())
}

/// The const `name` of `rel` as a usage text, from its string literal.
fn usage_text(code: &Code, rel: &str) -> Result<String, String> {
    code.str_const(rel, "USAGE")
}

fn commands(code: &Code, all: &mut BTreeSet<String>) -> Result<(), String> {
    for rel in [MAIN, HOST_CLI] {
        let found = usage::commands("industry", &usage_text(code, rel)?);
        if found.is_empty() {
            return Err(format!("{rel}: USAGE names no command"));
        }
        for (command, flags) in found {
            for f in flags {
                all.insert(format!("flag {command} {f}"));
            }
            all.insert(format!("command {command}"));
        }
    }
    Ok(())
}

/// The statuses `industry` may end with: each `ExitCode::from` of an
/// integer or of an integer const, and `SUCCESS` and `FAILURE`. A status
/// passed through from another program is not a literal, and not listed.
fn exit_statuses(code: &Code, files: &[String], all: &mut BTreeSet<String>) -> Result<(), String> {
    let mut consts: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    for rel in files {
        for item in code.items(rel)? {
            if let syn::Item::Const(c) = item
                && let Ok(n) = code.int_const(rel, &c.ident.to_string())
            {
                consts.entry(c.ident.to_string()).or_default().insert(n);
            }
        }
    }
    #[derive(Default)]
    struct V {
        literal: BTreeSet<u64>,
        named: BTreeSet<String>,
    }
    impl<'a> Visit<'a> for V {
        fn visit_expr_call(&mut self, c: &'a syn::ExprCall) {
            if let Expr::Path(f) = &*c.func
                && f.path.segments.len() >= 2
                && f.path
                    .segments
                    .iter()
                    .rev()
                    .nth(1)
                    .is_some_and(|s| s.ident == "ExitCode")
                && f.path.segments.last().is_some_and(|s| s.ident == "from")
                && let Some(arg) = c.args.first()
            {
                match arg {
                    Expr::Lit(syn::ExprLit {
                        lit: Lit::Int(i), ..
                    }) => {
                        if let Ok(n) = i.base10_parse() {
                            self.literal.insert(n);
                        }
                    }
                    Expr::Path(p) => {
                        if let Some(last) = p.path.segments.last() {
                            self.named.insert(last.ident.to_string());
                        }
                    }
                    _ => {}
                }
            }
            syn::visit::visit_expr_call(self, c);
        }
        fn visit_expr_path(&mut self, p: &'a syn::ExprPath) {
            let segs: Vec<String> = p
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            match segs.as_slice() {
                [.., e, s] if e == "ExitCode" && s == "SUCCESS" => {
                    self.literal.insert(0);
                }
                [.., e, s] if e == "ExitCode" && s == "FAILURE" => {
                    self.literal.insert(1);
                }
                _ => {}
            }
        }
        fn visit_item_mod(&mut self, m: &'a syn::ItemMod) {
            if !code::is_test(&m.attrs) {
                syn::visit::visit_item_mod(self, m);
            }
        }
    }
    let mut v = V::default();
    for rel in files {
        code.file(rel)?.visit_with(&mut v);
    }
    let mut statuses = v.literal;
    for name in v.named {
        // A local binding such as `code` is no const: it passes a status on.
        if let Some(values) = consts.get(&name) {
            if values.len() > 1 {
                return Err(format!("the exit const {name} has more than one value"));
            }
            statuses.extend(values);
        }
    }
    for s in statuses {
        all.insert(format!("exit industry {s}"));
    }
    Ok(())
}

/// The files the settings directory and the secrets may hold.
fn file_names(code: &Code, all: &mut BTreeSet<String>) -> Result<(), String> {
    all.insert("file settings industry.toml".to_owned());
    all.insert(format!(
        "file settings {}",
        code.str_const(settings::SOURCE, "MODELS")?
    ));
    for list in ["FACTORY_FILES", "MILLWRIGHT_FILES"] {
        for f in code.str_list(settings::SOURCE, list)? {
            all.insert(format!("file settings factories/<project>/{f}"));
        }
    }
    // A layer of the secrets is `<name>.env`: industry's own, or a factory's.
    let layer = code.formats(CREDS, "layer")?;
    let consts = BTreeMap::new();
    for f in layer {
        let lits = literals(code.function(CREDS, "layer")?.block);
        for name in lits.iter().filter(|l| !l.contains('{')) {
            all.insert(format!(
                "file secrets {}",
                fill(&f, &consts, &[("", name.as_str())])?
            ));
        }
        all.insert(format!(
            "file secrets {}",
            fill(&f, &consts, &[("", "<project>")])?
        ));
        // A layer of a part's own, `layer(Some(settings::MILLWRIGHT))`.
        for c in layer_consts(code.file(HOST_CLI)?) {
            let name = code.str_const(settings::SOURCE, &c)?;
            all.insert(format!(
                "file secrets {}",
                fill(&f, &consts, &[("", &name)])?
            ));
        }
    }
    Ok(())
}

/// The consts `layer(Some(CONST))` names a secrets layer by.
fn layer_consts(file: &syn::File) -> BTreeSet<String> {
    struct V(BTreeSet<String>);
    impl<'a> Visit<'a> for V {
        fn visit_expr_call(&mut self, c: &'a syn::ExprCall) {
            if let Expr::Path(f) = &*c.func
                && f.path.segments.last().is_some_and(|s| s.ident == "layer")
                && let Some(Expr::Call(some)) = c.args.first()
                && matches!(&*some.func, Expr::Path(p) if p.path.is_ident("Some"))
                && let Some(Expr::Path(arg)) = some.args.first()
                && arg.path.segments.len() > 1
                && let Some(last) = arg.path.segments.last()
            {
                self.0.insert(last.ident.to_string());
            }
            syn::visit::visit_expr_call(self, c);
        }
    }
    let mut v = V(BTreeSet::new());
    v.visit_file(file);
    v.0
}

fn settings_lines(code: &Code) -> Result<BTreeSet<String>, String> {
    let out: BTreeSet<String> = settings::lines(code, "industry.toml", "IndustryFile")?
        .into_iter()
        .chain(settings::lines(code, "factory.toml", "FactoryFile")?)
        .collect();
    Ok(out)
}

/// The values a setting takes from a fixed set, each as `value <file>
/// <section> <key> <value>`, read from the function that parses it.
fn values(
    code: &Code,
    settings: &BTreeSet<String>,
    all: &mut BTreeSet<String>,
) -> Result<(), String> {
    let src = settings::SOURCE;
    let mut found: Vec<(Vec<&str>, BTreeSet<String>)> = vec![
        (
            vec!["factory.toml priority"],
            matched_literals(code.function(src, "priority")?.block),
        ),
        (
            vec![
                "industry.toml [workshop] tickets",
                "factory.toml [workshop] tickets",
            ],
            matched_literals(code.function(src, "tickets_of")?.block),
        ),
        (
            vec!["factory.toml [workshop] milestones"],
            matched_literals(code.function(src, "milestones_of")?.block),
        ),
        (
            vec![
                "industry.toml [alerts] pause_after",
                "industry.toml [alerts] freeze_after",
                "factory.toml [alerts] pause_after",
                "factory.toml [alerts] freeze_after",
            ],
            // A person writes "off" for no alert; a span such as "2h" is free
            // text in a grammar, not a value from a set.
            matched_literals(code.function(src, "alert_span")?.block)
                .into_iter()
                .filter(|v| v == "off")
                .collect(),
        ),
    ];
    found.push((
        // Obeya's plant table holds the one setting of an annex with
        // fixed values (#2263), spelled as the surface file has it.
        vec!["industry.toml [annex.<name>.plant] memory"],
        lowercase_variants(code, settings::OBEYA_VIEW, "Memory")?,
    ));
    found.push((
        vec!["factory.toml [release] roll"],
        lowercase_variants(code, src, "Roll")?,
    ));
    found.push((
        vec!["industry.toml [backend] kind"],
        compared_with(code.file(src)?, "kind"),
    ));
    for (keys, values) in found {
        if values.is_empty() {
            return Err(format!("{src}: no value read for {}", keys.join(", ")));
        }
        for key in keys {
            if !settings.contains(&format!("setting {key}")) {
                return Err(format!(
                    "the setting {key} is gone; its values have nowhere to go"
                ));
            }
            for v in &values {
                all.insert(format!("value {key} {v}"));
            }
        }
    }
    Ok(())
}

/// The words `enum_name` of `file` takes, each variant's ident lowercased:
/// the words serde's `rename_all = "lowercase"` writes for it. It stops
/// when the enum is not renamed lowercase, so the surface cannot list words
/// its parser would not take.
fn lowercase_variants(
    code: &Code,
    file: &str,
    enum_name: &str,
) -> Result<BTreeSet<String>, String> {
    let e = code.enumeration(file, enum_name)?;
    if code::serde_value(&e.attrs, "rename_all").as_deref() != Some("lowercase") {
        return Err(format!("{file}: {enum_name} is not renamed lowercase"));
    }
    Ok(e.variants
        .iter()
        .map(|v| v.ident.to_string().to_lowercase())
        .collect())
}

/// The string literals compared with a field `field` (`b.kind != "incus"`).
fn compared_with(file: &syn::File, field: &str) -> BTreeSet<String> {
    struct V<'f> {
        field: &'f str,
        out: BTreeSet<String>,
    }
    impl<'a> Visit<'a> for V<'_> {
        fn visit_expr_binary(&mut self, b: &'a syn::ExprBinary) {
            if matches!(b.op, syn::BinOp::Eq(_) | syn::BinOp::Ne(_)) {
                let is_field = |e: &Expr| matches!(e, Expr::Field(f) if matches!(&f.member, syn::Member::Named(m) if m == self.field));
                let lit = |e: &Expr| match e {
                    Expr::Lit(syn::ExprLit {
                        lit: Lit::Str(s), ..
                    }) => Some(s.value()),
                    _ => None,
                };
                if is_field(&b.left)
                    && let Some(v) = lit(&b.right)
                {
                    self.out.insert(v);
                }
                if is_field(&b.right)
                    && let Some(v) = lit(&b.left)
                {
                    self.out.insert(v);
                }
            }
            syn::visit::visit_expr_binary(self, b);
        }
        fn visit_item_mod(&mut self, m: &'a syn::ItemMod) {
            if !code::is_test(&m.attrs) {
                syn::visit::visit_item_mod(self, m);
            }
        }
    }
    let mut v = V {
        field,
        out: BTreeSet::new(),
    };
    v.visit_file(file);
    v.out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One file named `lib.rs` holding the given text, as the generator
    /// reads settings' lib.
    fn code_with(prefix: &str, body: &str) -> Code {
        let dir = testing::TestDir::new(prefix);
        std::fs::write(dir.join("lib.rs"), body).unwrap();
        Code::load(&dir, &["lib.rs"]).unwrap()
    }

    /// A name taken out of the Interface's list is gone from the surface, and
    /// so is all of the list but the headers that industry's own code has too.
    #[test]
    fn a_name_the_interface_does_not_list_is_missed() {
        use ::settings::view::annex::{FRAMED_HEADER, RELAY_HEADER};
        let root = crate::root();
        let checkout = interface::checkout(&root).unwrap();
        let whole = generate_with(&root, &checkout).unwrap().names;
        let theirs = interface::names(&checkout).unwrap();
        assert!(theirs.is_subset(&whole), "{theirs:?}");

        let dir = testing::TestDir::new("xtask-surface-interface");
        std::fs::create_dir_all(dir.join("api")).unwrap();
        let gone = |listed: &[&str]| -> BTreeSet<String> {
            std::fs::write(dir.join(interface::FILE), listed.join("\n")).unwrap();
            let names = generate_with(&root, &dir).unwrap().names;
            whole.difference(&names).cloned().collect()
        };
        let health = "route GET /health";
        let rest = theirs.iter().map(String::as_str);
        let rest: Vec<&str> = rest.filter(|n| *n != health).collect();
        assert_eq!(gone(&rest), [health.to_owned()].into());
        // The workshop's old web server has some of them too, until it leaves
        // industry (tehas-app/tehas-interface#186).
        let old = Code::load(&root, &[WEB]).unwrap();
        let old = literals(old.file(WEB).unwrap());
        let ours = [FRAMED_HEADER, RELAY_HEADER].map(str::to_owned);
        let ours = ours.into_iter().chain(old).map(|h| format!("header {h}"));
        let ours: BTreeSet<String> = ours.collect();
        let want = rest.iter().map(|n| (*n).to_owned());
        assert_eq!(
            gone(&[health]),
            want.filter(|n| !ours.contains(n)).collect()
        );

        std::fs::remove_file(dir.join(interface::FILE)).unwrap();
        let err = generate_with(&root, &dir)
            .err()
            .expect("no list is refused");
        assert!(err.contains(interface::FILE), "{err}");
    }

    /// The senders' routes are those the workshop lists and answers: one that
    /// is in one place alone stops the generator, and one in neither is gone.
    #[test]
    fn a_senders_route_that_is_not_answered_is_missed() {
        let text = std::fs::read_to_string(crate::root().join(PASSED_ON)).unwrap();
        let dir = testing::TestDir::new("xtask-surface-senders");
        let path = dir.join(PASSED_ON);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let read = |text: &str| {
            std::fs::write(&path, text).unwrap();
            senders(&Code::load(&dir, &[PASSED_ON]).unwrap())
        };
        let (post, get) = (
            "route POST /api/<factory>/messages",
            "route GET /api/<factory>/messages/<id>",
        );
        assert_eq!(read(&text).unwrap(), [post, get].map(str::to_owned).into());

        let without = |text: &str, part: &str| {
            let lines = text.lines().filter(|l| !l.contains(part));
            let less = lines.collect::<Vec<_>>().join("\n");
            assert!(less.len() < text.len(), "{part}");
            less
        };
        let answers = "=> self.message_answer(";
        let listed = "(&Method::GET, [\"api\", f, \"messages\", id])";
        let refused = text.replace("self.message_answer(f, id, &req)", "not_found()");
        assert_ne!(refused, text);
        for less in [without(&text, answers), without(&text, listed), refused] {
            let err = read(&less).unwrap_err();
            assert!(err.starts_with(PASSED_ON), "{err}");
            assert!(err.ends_with("/api/<factory>/messages/<id>"), "{err}");
        }
        let neither = without(&without(&text, answers), listed);
        assert_eq!(read(&neither).unwrap(), [post.to_owned()].into());

        let moved = text.replace("fn answered(", "fn elsewhere(");
        let err = read(&moved).unwrap_err();
        assert_eq!(err, format!("{PASSED_ON}: no fn answered"));
    }

    #[test]
    fn the_variants_of_a_lowercase_enum_are_its_words() {
        let code = code_with(
            "xtask-surface-lower",
            "#[derive(Deserialize)]\n#[serde(rename_all = \"lowercase\")]\npub enum Roll { Off, Prepare }\n",
        );
        let words = lowercase_variants(&code, "lib.rs", "Roll").unwrap();
        assert_eq!(
            words,
            ["off".to_owned(), "prepare".to_owned()]
                .into_iter()
                .collect::<BTreeSet<String>>()
        );
    }

    /// The parser and the list must agree on the words, so an enum that
    /// serde would not read lowercase stops the generator instead of
    /// listing words no file would load.
    #[test]
    fn an_enum_not_renamed_lowercase_is_refused() {
        for attrs in [
            "",
            "#[serde(rename_all = \"PascalCase\")]",
            "#[serde(rename_all = \"snake_case\")]",
        ] {
            let body =
                format!("#[derive(Deserialize)]\n{attrs}\npub enum Roll {{ Off, Prepare }}\n");
            let code = code_with("xtask-surface-notlower", &body);
            let err = lowercase_variants(&code, "lib.rs", "Roll").unwrap_err();
            assert_eq!(err, "lib.rs: Roll is not renamed lowercase", "{attrs:?}");
        }
    }
}

/// The secrets' names: each string const that names an `INDUSTRY_`
/// variable, each `*_key_env` of the settings crate as it names one, the
/// annex names as the annex module holds them (#2259), and the gateway keys
/// of the parts that are callers by a fixed name.
fn secrets(code: &Code, all: &mut BTreeSet<String>) -> Result<(), String> {
    let src = settings::SOURCE;
    for rel in [src, settings::ANNEX, WORKSHOP_RS, CREDS] {
        for (_, v) in code.str_consts(rel)? {
            let name = v.starts_with("INDUSTRY_")
                && !v.ends_with('_')
                && v.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
            if name {
                all.insert(format!("secret {v}"));
            }
        }
    }
    let consts = code.str_consts(src)?;
    let mut derived = 0;
    for item in code.items(src)? {
        let syn::Item::Fn(f) = item else { continue };
        let name = f.sig.ident.to_string();
        let string = matches!(&f.sig.output, syn::ReturnType::Type(_, t)
            if matches!(&**t, syn::Type::Path(p) if p.path.is_ident("String")));
        if !name.ends_with("_key_env") || !string || !matches!(f.vis, syn::Visibility::Public(_)) {
            continue;
        }
        let param = f.sig.inputs.iter().find_map(|i| match i {
            syn::FnArg::Typed(t) => match &*t.pat {
                syn::Pat::Ident(id) => Some(format!("<{}>", id.ident.to_string().to_uppercase())),
                _ => None,
            },
            syn::FnArg::Receiver(_) => None,
        });
        for f in code.formats(src, &name)? {
            let v = fill(&f, &consts, &[("", param.as_deref().unwrap_or(""))])?;
            if v.starts_with("INDUSTRY_") {
                all.insert(format!("secret {v}"));
                derived += 1;
            }
        }
    }
    if derived == 0 {
        return Err(format!("{src}: no *_key_env names a secret"));
    }
    // `gateway_key_env(settings::MILLWRIGHT)`: a part that calls the gateway
    // under its own name.
    let prefix = code.str_const(src, "GATEWAY_KEY_PREFIX")?;
    struct V(BTreeSet<String>);
    impl<'a> Visit<'a> for V {
        fn visit_expr_call(&mut self, c: &'a syn::ExprCall) {
            if let Expr::Path(f) = &*c.func
                && f.path
                    .segments
                    .last()
                    .is_some_and(|s| s.ident == "gateway_key_env")
                && let Some(Expr::Path(arg)) = c.args.first()
                && let Some(last) = arg.path.segments.last()
            {
                self.0.insert(last.ident.to_string());
            }
            syn::visit::visit_expr_call(self, c);
        }
    }
    let mut v = V(BTreeSet::new());
    v.visit_file(code.file(GATEWAY_CONFIG)?);
    if v.0.is_empty() {
        return Err(format!(
            "{GATEWAY_CONFIG}: no gateway_key_env of a fixed name"
        ));
    }
    for c in v.0 {
        let name = code.str_const(src, &c)?;
        all.insert(format!(
            "secret {prefix}{}",
            name.to_ascii_uppercase().replace('-', "_")
        ));
    }
    Ok(())
}

/// The host bridge's answer: its fields and its menu items.
fn bridge(code: &Code, all: &mut BTreeSet<String>) -> Result<(), String> {
    let at = "field GET /host/bridge.json";
    let answer = code.function(WEB, "bridge_answer")?;
    // Its fields: the keys of the object it starts from, and those it sets
    // with `v["key"] = ...`.
    for key in json_keys(answer.block) {
        all.insert(format!("{at} {key}"));
    }
    // A menu item's keys: the object each item of `menu` is made as.
    for key in let_json_keys(answer.block, "menu") {
        all.insert(format!("{at} menu[].{key}"));
    }
    // What Obeya's fragment adds: its notes on tickets, each an object
    // pushed onto `notes`.
    let merge = code.function(FRAGMENT, "merge_as")?;
    let added = assigned_keys(merge.block);
    if !added.contains("ticketNotes") {
        return Err(format!("{FRAGMENT}: merge_as no longer sets ticketNotes"));
    }
    for key in added {
        all.insert(format!("{at} {key}"));
    }
    for key in pushed_json_keys(merge.block, "notes") {
        all.insert(format!("{at} ticketNotes[].{key}"));
    }
    for (rel, name) in [(WEB, "RELEASES_ITEM"), (FRAGMENT, "ITEM")] {
        all.insert(format!("bridge-menu-item {}", code.str_const(rel, name)?));
    }
    for lit in literals(code.file(WEB)?) {
        if lit.starts_with("x-industry-") {
            all.insert(format!("header {lit}"));
        }
    }
    // The door reads an annex's key in the annex module's const (#2260,
    // #2263), so the header lives at its path, not in a web.rs literal:
    // the reader follows the module the way it follows the bridge menu
    // items.
    all.insert(format!(
        "header {}",
        code.str_const(settings::ANNEX, "ANNEX_KEY_HEADER")?
    ));
    // The door's name header (#2261) is the annex module's const too, and
    // so is the header each of its answers says the served APIs in (#2226).
    // The header a page's press names its person in is there too (#3129).
    for name in ["ANNEX_HEADER", "APIS_HEADER", "LOGIN_HEADER"] {
        all.insert(format!("header {}", code.str_const(settings::ANNEX, name)?));
    }
    // The relay of an annex's framed views (#2586): the framed version and
    // the relay's word are the annex module's, as the door's other words
    // are, and the factory an annex is told is the relay's own. The method a
    // write names is on the Interface's list.
    for name in ["FRAMED_HEADER", "RELAY_HEADER"] {
        all.insert(format!("header {}", code.str_const(settings::ANNEX, name)?));
    }
    all.insert(format!(
        "header {}",
        code.str_const(RELAY, "FACTORY_HEADER")?
    ));
    Ok(())
}

/// The keys of the first `json!({...})` object in `block`, the answer it
/// starts from, and each key set as `v["key"] = ...`.
fn json_keys(block: &syn::Block) -> BTreeSet<String> {
    let mut v = JsonObjects::default();
    block.visit_with(&mut v);
    let top: BTreeSet<String> =
        v.0.into_iter()
            .next()
            .unwrap_or_default()
            .into_iter()
            .collect();
    top.into_iter().chain(assigned_keys(block)).collect()
}

/// The keys of the `json!({...})` objects in the value of `let <name> = ...`.
fn let_json_keys(block: &syn::Block, name: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for stmt in &block.stmts {
        if let syn::Stmt::Local(l) = stmt
            && let Some(init) = &l.init
        {
            let named = match &l.pat {
                syn::Pat::Ident(i) => i.ident == name,
                syn::Pat::Type(t) => matches!(&*t.pat, syn::Pat::Ident(i) if i.ident == name),
                _ => false,
            };
            if named {
                let mut v = JsonObjects::default();
                v.visit_expr(&init.expr);
                out.extend(v.0.into_iter().flatten());
            }
        }
    }
    out
}

/// The keys of the `json!({...})` objects pushed with `<name>.push(...)`.
fn pushed_json_keys(block: &syn::Block, name: &str) -> BTreeSet<String> {
    struct V<'n>(&'n str, BTreeSet<String>);
    impl<'a> Visit<'a> for V<'_> {
        fn visit_expr_method_call(&mut self, c: &'a syn::ExprMethodCall) {
            if c.method == "push"
                && matches!(&*c.receiver, Expr::Path(p) if p.path.is_ident(self.0))
            {
                let mut v = JsonObjects::default();
                for a in &c.args {
                    v.visit_expr(a);
                }
                self.1.extend(v.0.into_iter().flatten());
            }
            syn::visit::visit_expr_method_call(self, c);
        }
    }
    let mut v = V(name, BTreeSet::new());
    block.visit_with(&mut v);
    v.1
}

/// The keys of each `json!({...})` object, in the order they come.
#[derive(Default)]
struct JsonObjects(Vec<Vec<String>>);

impl<'a> Visit<'a> for JsonObjects {
    fn visit_macro(&mut self, m: &'a syn::Macro) {
        if m.path.is_ident("json") {
            for t in m.tokens.clone() {
                if let proc_macro2::TokenTree::Group(g) = t
                    && g.delimiter() == proc_macro2::Delimiter::Brace
                {
                    self.0.push(object_keys(g.stream()));
                }
            }
        }
    }
}

/// The keys of one JSON object's tokens: each string literal before a `:`
/// at its own level.
fn object_keys(stream: proc_macro2::TokenStream) -> Vec<String> {
    let tokens: Vec<proc_macro2::TokenTree> = stream.into_iter().collect();
    let mut out = Vec::new();
    for pair in tokens.windows(2) {
        if let (proc_macro2::TokenTree::Literal(l), proc_macro2::TokenTree::Punct(p)) =
            (&pair[0], &pair[1])
            && p.as_char() == ':'
            && let Ok(Lit::Str(s)) = syn::parse_str::<Lit>(&l.to_string())
        {
            out.push(s.value());
        }
    }
    out
}

/// Each `x["key"] = ...` in `block`, at the top of the value.
fn assigned_keys(block: &syn::Block) -> BTreeSet<String> {
    #[derive(Default)]
    struct V(BTreeSet<String>);
    impl<'a> Visit<'a> for V {
        fn visit_expr_assign(&mut self, a: &'a syn::ExprAssign) {
            if let Expr::Index(i) = &*a.left
                && matches!(&*i.expr, Expr::Path(_))
                && let Expr::Lit(syn::ExprLit {
                    lit: Lit::Str(s), ..
                }) = &*i.index
            {
                self.0.insert(s.value());
            }
            syn::visit::visit_expr_assign(self, a);
        }
    }
    let mut v = V::default();
    block.visit_with(&mut v);
    v.0
}

/// The gateway: its routes under a pool, the headers it reads, the
/// statuses it answers with and its one pass-through line. Public for the
/// surface tests, which check the pass-through check of their own.
pub fn gateway(code: &Code, root: &Path, all: &mut BTreeSet<String>) -> Result<(), String> {
    let split = code.function(PROXY, "split")?;
    let v1 = literals(split.block)
        .into_iter()
        .find(|l| l.starts_with("v1"))
        .ok_or_else(|| format!("{PROXY}: split takes no v1/ path"))?;
    let prefix = format!("/<pool>/{v1}");
    all.insert(format!("gateway-route ANY {prefix}<path>"));
    // The route table's arm handler answers what `handle` did before the
    // move (#2091); the reader follows the answers to where they are.
    for r in routes::routes(code, PROXY, "h_forward", &prefix)? {
        all.insert(format!("gateway-route {r}"));
    }
    for (name, value) in code.str_consts(PROXY)? {
        if name.ends_with("_HEADER") {
            all.insert(format!("gateway-header {value}"));
        }
    }
    // The header line stands on the caller-key check itself: one match
    // that reads the key with `site::bearer` and hangs the
    // `config.caller` lookup off the read's own `and_then`, yields the
    // caller only to an arm guarded by the caller's pool matching the
    // request's, and refuses the forward with the check's own 401
    // answer. The check sits in `route_of`, the gate's read that the
    // table's layer and the handler ask alike (#2091): the reader
    // follows it there. Names mentioned in a function prove nothing:
    // the pool's server-key call shares `bearer`, a lookup not tied to
    // the read never asks about the read key, an unguarded accepting arm
    // accepts another pool's key, a lookup whose result goes nowhere
    // guards nothing, and a refusal that is not the check's answer
    // answers nothing. The guard compares against `pool`, so the name
    // must hold one meaning: where the gate binds `pool` at all it
    // binds it once, its initializer the pools lookup; a shadowed or
    // foreign `pool` leaves the comparison about a value the source
    // cannot name. Where the gate never binds the name, only the types
    // can say what the guard compares, and this reader says so instead
    // of seeing more than a source read can see.
    // The line stands on the table too: the check is
    // the call's gate only while `static_router` wires both #2091
    // layers over the arm, the gate's `h_gate` and the bound's
    // `limit::layer`, so a removed layer shows here and not only in
    // the gateway's own suite (#2208).
    let gate = code.function(PROXY, "route_of")?;
    let table = code.function(PROXY, "static_router")?;
    if caller_check(gate.block)
        && pool_bound_once(gate.sig, gate.block)
        && layer_wired(table.block, &["h_gate"])
        && layer_wired(table.block, &["limit", "layer"])
    {
        all.insert("gateway-header authorization".to_owned());
    }
    #[derive(Default)]
    struct V(BTreeSet<String>);
    impl<'a> Visit<'a> for V {
        fn visit_expr_path(&mut self, p: &'a syn::ExprPath) {
            let segs: Vec<String> = p
                .path
                .segments
                .iter()
                .map(|s| s.ident.to_string())
                .collect();
            if let [.., s, name] = segs.as_slice()
                && s == "StatusCode"
            {
                self.0.insert(name.clone());
            }
        }
        fn visit_item_mod(&mut self, m: &'a syn::ItemMod) {
            if !code::is_test(&m.attrs) {
                syn::visit::visit_item_mod(self, m);
            }
        }
    }
    let mut v = V::default();
    v.visit_file(code.file(PROXY)?);
    v.visit_file(code.file(PROXY_RELAY)?);
    // The 413 answers from the limit module, the route's own layer
    // (#2091): its refusal is the gateway's answer too.
    v.visit_file(code.file(PROXY_LIMIT)?);
    for name in v.0 {
        let n = status_number(&name).ok_or_else(|| {
            format!(
                "{PROXY}, {PROXY_RELAY} and {PROXY_LIMIT}: StatusCode::{name} has no number here; add it"
            )
        })?;
        if n >= 400 {
            all.insert(format!("gateway-status {n}"));
        }
    }
    // The two answer shapes of #2093 are pinned where they are built:
    // the answers under a pool's `/v1` keep the shape model clients and
    // SDKs read, and the one answer outside it, the route table's
    // fallback, is the problem shape.
    let refuse = code.function(PROXY, "refuse")?;
    if literals(refuse.block)
        .into_iter()
        .any(|l| l == "application/json")
    {
        all.insert("gateway-content-type application/json".to_owned());
    }
    if calls_path_in(table.block, &["refuse_problem"]) {
        all.insert("gateway-content-type application/problem+json".to_owned());
    }
    // The pass-through rule: a model server's status and body reach the
    // caller unchanged, the exceptions docs/contract.md names aside. The
    // relayed samples are its source: `samples.rs` asserts each one's
    // status is the fake server's and fails when the gateway makes one
    // up. A pass-through with no sample left has nothing that pins it.
    // The name holds `.relayed` and the generator trusts it alone: Obeya
    // copies these files, so none can be renamed to fit the rule.
    let mut relayed = 0;
    let dir = std::fs::read_dir(root.join(GATEWAY_SAMPLES))
        .map_err(|e| format!("{GATEWAY_SAMPLES}: {e}"))?;
    for e in dir {
        let name = e
            .map_err(|e| format!("{GATEWAY_SAMPLES}: {e}"))?
            .file_name()
            .to_string_lossy()
            .into_owned();
        if name.ends_with(".relayed.json") {
            relayed += 1;
        }
    }
    if relayed == 0 {
        return Err(format!(
            "{GATEWAY_SAMPLES}: no relayed sample: the pass-through has nothing that pins it"
        ));
    }
    all.insert("gateway-passthrough model-status".to_owned());
    Ok(())
}

/// The caller check the header line stands on: one `match` whose
/// scrutinee is an `.and_then` on the `site::bearer` read of the key
/// whose closure hands the read key to `.caller` on a receiver ending
/// in `config`; at least one arm yielding the caller, and every such
/// arm guarded against another pool's key, comparing the bound caller
/// at `.pool` with the request pool at `.name`; and an arm returning the
/// check's refusal, a `refuse` of `StatusCode::UNAUTHORIZED` with the
/// pinned answer. The proxy's caller-key check has this shape: Obeya
/// copies these files, so the shape and the answer words stay fixed.
fn caller_check(block: &syn::Block) -> bool {
    struct V(bool);
    impl<'a> Visit<'a> for V {
        fn visit_expr_match(&mut self, m: &'a syn::ExprMatch) {
            if !self.0
                && tied_caller_lookup(&m.expr)
                && m.arms.iter().any(|a| !returns_refusal(&a.body))
                && m.arms
                    .iter()
                    .all(|a| returns_refusal(&a.body) || guards_bound_pool(a))
                && m.arms.iter().any(|a| returns_refusal(&a.body))
            {
                self.0 = true;
            }
            syn::visit::visit_expr_match(self, m);
        }
    }
    let mut v = V(false);
    block.visit_with(&mut v);
    v.0
}

/// The caller check's 401 answer in [`PROXY`], pinned: the header line
/// stands on this refusal, the check's own answer to a key with no caller.
const CALLER_REFUSAL: &str = "no valid key for this pool";

/// Whether `e` is a path ending in `words`, like `site::bearer` or
/// `StatusCode::UNAUTHORIZED`.
fn path_ends_with(e: &Expr, words: &[&str]) -> bool {
    let Expr::Path(p) = e else {
        return false;
    };
    let n = words.len();
    p.path.segments.len() >= n
        && p.path
            .segments
            .iter()
            .skip(p.path.segments.len() - n)
            .zip(words)
            .all(|(s, w)| s.ident == *w)
}

/// Whether what it visits holds a call to a path ending in the words.
struct Calls(&'static [&'static str], bool);

impl<'a> Visit<'a> for Calls {
    fn visit_expr_call(&mut self, c: &'a syn::ExprCall) {
        if path_ends_with(&c.func, self.0) {
            self.1 = true;
        }
        syn::visit::visit_expr_call(self, c);
    }
}

/// Whether the subtree of `e` holds a call to a path ending in `words`.
fn calls_path(e: &Expr, words: &'static [&'static str]) -> bool {
    let mut v = Calls(words, false);
    v.visit_expr(e);
    v.1
}

/// The key read tied to the lookup: the scrutinee is a call to
/// `.and_then` on the `site::bearer` result whose closure hands the read
/// key to `.caller` on the config. A lookup `.and`-ed on as an eager
/// argument, one whose key is not the read's, or one whose closure drops
/// the key it was handed never asks about the read key: that is another
/// check, not the pool's.
fn tied_caller_lookup(e: &Expr) -> bool {
    struct V(bool);
    impl<'a> Visit<'a> for V {
        fn visit_expr_method_call(&mut self, c: &'a syn::ExprMethodCall) {
            if !self.0
                && c.method == "and_then"
                && calls_path(&c.receiver, &["site", "bearer"])
                && c.args
                    .iter()
                    .any(|a| matches!(a, Expr::Closure(cl) if closure_passes_the_key(cl)))
            {
                self.0 = true;
            }
            syn::visit::visit_expr_method_call(self, c);
        }
    }
    let mut v = V(false);
    v.visit_expr(e);
    v.0
}

/// Whether the closure takes one parameter and its body calls `.caller`
/// on a receiver ending in `config` passing that parameter as the key:
/// the pool's own lookup of the read key, not a lookup of a constant or
/// a call that only shares the name.
fn closure_passes_the_key(cl: &syn::ExprClosure) -> bool {
    let Some(syn::Pat::Ident(pid)) = cl.inputs.first() else {
        return false;
    };
    let key = pid.ident.to_string();
    struct V(String, bool);
    impl<'a> Visit<'a> for V {
        fn visit_expr_method_call(&mut self, c: &'a syn::ExprMethodCall) {
            let on_config = match &*c.receiver {
                Expr::Field(f) => matches!(&f.member, syn::Member::Named(n) if n == "config"),
                other => path_ends_with(other, &["config"]),
            };
            if c.method == "caller"
                && on_config
                && c.args.iter().any(|a| {
                    matches!(a, Expr::Path(p)
                        if p.path.segments.len() == 1 && p.path.segments[0].ident == self.0)
                })
            {
                self.1 = true;
            }
            syn::visit::visit_expr_method_call(self, c);
        }
    }
    let mut v = V(key, false);
    v.visit_expr(&cl.body);
    v.1
}

/// [`calls_path`] of everything a block holds, closures included.
fn calls_path_in(block: &syn::Block, words: &'static [&'static str]) -> bool {
    let mut v = Calls(words, false);
    syn::visit::visit_block(&mut v, block);
    v.1
}

/// Whether the block wires the named layer over the route: a
/// `route_layer` method call whose arguments hold the path `words`, as
/// the table builder hands `h_gate` and `limit::layer` to it (#2208).
/// A layer named only in a handler is not on the route, and neither is
/// one met on the call's receiver chain: what an earlier link of the
/// chain did to another router says nothing about this layer (#2219).
fn layer_wired(block: &syn::Block, words: &'static [&'static str]) -> bool {
    struct OnPath(&'static [&'static str], bool);
    impl<'a> Visit<'a> for OnPath {
        fn visit_expr_path(&mut self, p: &'a syn::ExprPath) {
            let e = syn::Expr::Path(p.clone());
            if path_ends_with(&e, self.0) {
                self.1 = true;
            }
            syn::visit::visit_expr_path(self, p);
        }
    }
    struct OnRoute(&'static [&'static str], bool);
    impl<'a> Visit<'a> for OnRoute {
        fn visit_expr_method_call(&mut self, c: &'a syn::ExprMethodCall) {
            if c.method == "route_layer" {
                let mut p = OnPath(self.0, false);
                for a in &c.args {
                    p.visit_expr(a);
                }
                if p.1 {
                    self.1 = true;
                }
            }
            syn::visit::visit_expr_method_call(self, c);
        }
    }
    let mut v = OnRoute(words, false);
    syn::visit::visit_block(&mut v, block);
    v.1
}

/// Whether `body` is the arm that returns the caller check's refusal: a
/// `return` of a `refuse` call carrying `StatusCode::UNAUTHORIZED` and
/// the pinned answer, standing at the arm body's top level - its
/// statement sequence or its tail. A refusal a nested `if`, loop or
/// `match` returns answers its own branch, not the arm: the arm that
/// yields the caller on the path that skips it is an accepting arm and
/// keeps the guard rule. A body that carries a value-bearing `break` is
/// not the arm's own refusal either: that break hands a caller to the
/// arm's value on a path the return does not answer (#2221).
fn returns_refusal(body: &Expr) -> bool {
    struct ValueBreak(usize);
    impl<'a> Visit<'a> for ValueBreak {
        fn visit_expr_break(&mut self, b: &'a syn::ExprBreak) {
            if b.expr.is_some() {
                self.0 += 1;
            }
            syn::visit::visit_expr_break(self, b);
        }
    }
    let mut vb = ValueBreak(0);
    vb.visit_expr(body);
    if vb.0 > 0 {
        return false;
    }
    match body {
        Expr::Return(r) => refusal_return(r),
        Expr::Block(b) => b.block.stmts.iter().any(|s| match s {
            syn::Stmt::Expr(e, _) => {
                matches!(e, Expr::Return(r) if refusal_return(r))
            }
            _ => false,
        }),
        _ => false,
    }
}

/// Whether `r` is a `return` of the caller check's refusal: a `refuse`
/// call carrying `StatusCode::UNAUTHORIZED` and the pinned answer. The
/// answer may travel carried by `Err` and boxed for the return
/// (#2091): peel those single-argument carriers to the refusal itself,
/// which still must be the check's own.
fn refusal_return(r: &syn::ExprReturn) -> bool {
    let mut e = r.expr.as_deref();
    while let Some(Expr::Call(c)) = e {
        if c.args.len() == 1
            && (path_ends_with(&c.func, &["Err"]) || path_ends_with(&c.func, &["Box", "new"]))
        {
            e = Some(&c.args[0]);
            continue;
        }
        return path_ends_with(&c.func, &["refuse"])
            && c.args
                .iter()
                .any(|a| path_ends_with(a, &["StatusCode", "UNAUTHORIZED"]))
            && c.args.iter().any(|a| {
                matches!(a, Expr::Lit(syn::ExprLit {
                    lit: Lit::Str(s), ..
                }) if s.value() == CALLER_REFUSAL)
            });
    }
    false
}

/// Whether an accepting arm is guarded against another pool's key: a
/// guard comparing the caller bound by the arm, `c` in `Some(c)`, at
/// `.pool` with the request pool, `pool`, at `.name`. Every accepting
/// arm must satisfy this; an arm list that only refuses has no
/// accepting arm to guard, and the caller check asks for one separately.
/// What `pool.name` really is stands outside this source read:
/// [`pool_bound_once`] pins the name to the pools lookup where the
/// gate binds it, and where it does not, only the types can tell.
fn guards_bound_pool(a: &syn::Arm) -> bool {
    let Some((_, guard)) = &a.guard else {
        return false;
    };
    let Expr::Binary(b) = &**guard else {
        return false;
    };
    if !matches!(b.op, syn::BinOp::Eq(_)) {
        return false;
    }
    let Some(bound) = bound_name(&a.pat) else {
        return false;
    };
    (field_on_named(&b.left, "pool", &bound) && field_on_named(&b.right, "name", "pool"))
        || (field_on_named(&b.right, "pool", &bound) && field_on_named(&b.left, "name", "pool"))
}

/// The single meaning of the name the guards compare against. Where the
/// gate binds `pool` at all - the signature or the body - it binds it
/// exactly once, never assigns it again, and that binding's initializer
/// is the pools lookup ([`pools_lookup`]). A second binding shadows the
/// lookup's value, a reassignment replaces it, and a lookup of another
/// map or of another key reads a value the request never named, each
/// leaving the guard's request-pool side comparing fields the source
/// cannot name. Where the gate never binds the name, only the types can
/// say what the guard compares, as [`guards_bound_pool`]'s doc says
/// (#2221).
///
/// The writes this reads are a plain assignment to the name (a
/// parenthesized place included) and the `mem::replace` and `mem::swap`
/// calls on a mutable borrow of it. The writes this does not see are the
/// named limit, each able to leave the guard on a stale binding: passing
/// `&mut pool` to another function, which needs dataflow to follow;
/// `std::mem::take(&mut pool)`, and a `replace` or `swap` called bare
/// after an import, the matcher asking for the `mem::` segment; a write
/// through an implicit mutable receiver, `pool.clone_from(&x)`; a write
/// through a cast like `&mut pool as &mut _`, or inside a macro. The
/// pools lookup takes any single-name key; whether that key is the name
/// the request gave stands outside this source read (#2228, #2236).
fn pool_bound_once(sig: &syn::Signature, block: &syn::Block) -> bool {
    struct Counter(usize);
    impl<'a> Visit<'a> for Counter {
        fn visit_pat_ident(&mut self, i: &'a syn::PatIdent) {
            if i.ident == "pool" {
                self.0 += 1;
            }
            syn::visit::visit_pat_ident(self, i);
        }
    }
    let mut c = Counter(0);
    for arg in &sig.inputs {
        c.visit_fn_arg(arg);
    }
    block.visit_with(&mut c);
    if c.0 == 0 {
        return true;
    }
    if c.0 != 1 {
        return false;
    }
    // A reassignment replaces what the one binding looked up, and a
    // plain assignment is not a binding the count would see (#2221).
    struct Assigned(usize);
    impl<'a> Visit<'a> for Assigned {
        fn visit_expr_assign(&mut self, a: &'a syn::ExprAssign) {
            // Only plain assignment comes here: syn parses `pool += x`
            // as a binary expression, so augmented forms are not seen.
            if assigns_name(&a.left, "pool") {
                self.0 += 1;
            }
            syn::visit::visit_expr_assign(self, a);
        }
    }
    let mut v = Assigned(0);
    block.visit_with(&mut v);
    if v.0 > 0 {
        return false;
    }
    // A call that writes through a mutable borrow replaces the binding
    // too (#2228).
    struct Calls(usize);
    impl<'a> Visit<'a> for Calls {
        fn visit_expr_call(&mut self, c: &'a syn::ExprCall) {
            if call_writes_pool(c) {
                self.0 += 1;
            }
            syn::visit::visit_expr_call(self, c);
        }
    }
    let mut calls = Calls(0);
    block.visit_with(&mut calls);
    if calls.0 > 0 {
        return false;
    }
    // The one binding must be a local whose initializer is the lookup.
    #[derive(Default)]
    struct Locals<'a>(Vec<&'a syn::Local>);
    impl<'a> Visit<'a> for Locals<'a> {
        fn visit_local(&mut self, l: &'a syn::Local) {
            let mut b = Counter(0);
            b.visit_pat(&l.pat);
            if b.0 > 0 {
                self.0.push(l);
            }
            syn::visit::visit_local(self, l);
        }
    }
    let mut locals = Locals::default();
    block.visit_with(&mut locals);
    let [one] = locals.0.as_slice() else {
        return false;
    };
    one.init.as_ref().is_some_and(|i| pools_lookup(&i.expr))
}

/// Whether `e` is the pools lookup: a `.get` of one single-name key on
/// the gate's own map, `.pools` on a `.config` receiver, like
/// `gw.config.pools.get(pool_name)`. Any other receiver ending in
/// `pools` is another map, and a key that is not a single name is not
/// the name the request gave (#2221).
fn pools_lookup(e: &Expr) -> bool {
    let Expr::MethodCall(m) = e else {
        return false;
    };
    if m.method != "get" || m.args.len() != 1 {
        return false;
    }
    let Expr::Field(f) = &*m.receiver else {
        return false;
    };
    if !matches!(&f.member, syn::Member::Named(n) if n == "pools") {
        return false;
    }
    if !matches!(&*f.base, Expr::Field(b)
        if matches!(&b.member, syn::Member::Named(n) if n == "config"))
    {
        return false;
    }
    matches!(&m.args[0], Expr::Path(p) if p.path.segments.len() == 1)
}

/// The single name a pattern binds, the `c` of `Some(c)`: the guard may
/// compare that caller, and nothing else.
fn bound_name(pat: &syn::Pat) -> Option<String> {
    struct V(Vec<String>);
    impl<'a> Visit<'a> for V {
        fn visit_pat_ident(&mut self, i: &'a syn::PatIdent) {
            self.0.push(i.ident.to_string());
        }
    }
    let mut v = V(Vec::new());
    v.visit_pat(pat);
    if v.0.len() == 1 {
        v.0.into_iter().next()
    } else {
        None
    }
}

/// Whether `e` is the plain single-name place `name`, the left side of
/// an assignment to that name rather than to one of its fields. A place
/// wrapped in parentheses is the same place (#2228).
fn assigns_name(e: &Expr, name: &str) -> bool {
    let mut e = e;
    while let Expr::Paren(p) = e {
        e = &p.expr;
    }
    let Expr::Path(p) = e else {
        return false;
    };
    p.path.segments.len() == 1 && p.path.segments[0].ident == name
}

/// Whether the call writes to `pool` through a mutable borrow of the
/// name: `mem::replace(&mut pool, x)` writes its first place, `mem::swap`
/// either one. Any other callee taking `&mut pool` is the named limit of
/// [`pool_bound_once`] (#2228).
fn call_writes_pool(c: &syn::ExprCall) -> bool {
    let borrow_pool = |a: &Expr| {
        matches!(a, Expr::Reference(r)
            if r.mutability.is_some() && assigns_name(&r.expr, "pool"))
    };
    if path_ends_with(&c.func, &["mem", "replace"]) {
        return c.args.first().is_some_and(borrow_pool);
    }
    path_ends_with(&c.func, &["mem", "swap"]) && c.args.iter().any(borrow_pool)
}

/// Whether `e` is a field access `.field` on a plain single-name base
/// equal to `base`, like `c.pool` with bound `c` or `pool.name`.
fn field_on_named(e: &Expr, field: &str, base: &str) -> bool {
    let Expr::Field(f) = e else {
        return false;
    };
    if !matches!(&f.member, syn::Member::Named(n) if n == field) {
        return false;
    }
    match &*f.base {
        Expr::Path(p) => p.path.segments.len() == 1 && p.path.segments[0].ident == base,
        _ => false,
    }
}

fn status_number(name: &str) -> Option<u16> {
    Some(match name {
        "OK" => 200,
        "BAD_REQUEST" => 400,
        "UNAUTHORIZED" => 401,
        "FORBIDDEN" => 403,
        "NOT_FOUND" => 404,
        "METHOD_NOT_ALLOWED" => 405,
        "PAYLOAD_TOO_LARGE" => 413,
        "TOO_MANY_REQUESTS" => 429,
        "INTERNAL_SERVER_ERROR" => 500,
        "BAD_GATEWAY" => 502,
        "SERVICE_UNAVAILABLE" => 503,
        "GATEWAY_TIMEOUT" => 504,
        _ => return None,
    })
}

/// The rows of a tehas table: its lines but the empty ones and the `#`
/// comments, split on their tabs, as the adapter's own words reader
/// reads them.
fn table_rows(table: &str) -> impl Iterator<Item = [&str; 4]> {
    table
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let cols: Vec<&str> = l.split('\t').collect();
            let [kind, open, close, fields] = cols[..] else {
                return None;
            };
            Some([kind, open, close, fields])
        })
}

/// A tehas table read from `root`, with its path in every error.
fn tehas_table(root: &Path, rel: &str) -> Result<String, String> {
    std::fs::read_to_string(root.join(rel)).map_err(|e| format!("{rel}: {e}"))
}

/// What industry writes on the code host: its label, its markers and how it
/// knows a release's tracking issue. tehas's marker words stand in its vendored table, read as the
/// adapter's words reader reads them; no word is parsed from an adapter's
/// crate. Its label is the queue's own word, as tehas's labels' table has
/// one reader by rule, the adapter's words table.
fn site_words(code: &Code, root: &Path, all: &mut BTreeSet<String>) -> Result<(), String> {
    // The millwright's escalation, named among tehas's labels.
    all.insert(format!(
        "label {}",
        code.str_const(TICKET, "label::ESCALATED")?
    ));
    let markers = tehas_table(root, MARKERS_TSV)?;
    let row = |kind: &str| -> Option<[&str; 4]> {
        table_rows(&markers).find(|[kind_of_row, ..]| *kind_of_row == kind)
    };
    // The adapter writes a marker in an HTML comment, a project's own with
    // its fields as `name=value` words; the hold's fields are queue's. The
    // comment's wrap is what every row of the table stands in: the text
    // before its first space and after its last.
    let blocked = row("Blocked").ok_or_else(|| format!("{MARKERS_TSV}: no Blocked row"))?;
    let at = blocked[1]
        .find(' ')
        .ok_or_else(|| format!("{MARKERS_TSV}: the Blocked row holds no space"))?;
    let (open, rest) = blocked[1].split_at(at + 1);
    let at = rest
        .rfind(' ')
        .ok_or_else(|| format!("{MARKERS_TSV}: the Blocked row does not close its comment"))?;
    let close = &rest[at..];
    let hold = format!(
        "{open}{} {}=<login>",
        code.str_const(TICKET, "HOLD")?,
        code.str_const(TICKET, "HOLD_BY")?
    );
    all.insert(format!("marker {hold}{close}"));
    all.insert(format!(
        "marker {hold} {}=<n>,<n>{close}",
        code.str_const(TICKET, "HOLD_WAITED_ON")?
    ));
    // The blocked marker as tehas's row writes it, its field standing for
    // the ticket numbers it lists.
    all.insert(format!("marker {}", blocked[1].replace("{by}", "<n>,<n>")));
    // The millwright's decision, as tehas's table writes it, and its
    // question's mark in the form 1.0 wrote it, under the same word.
    let millwright =
        row("Millwright").ok_or_else(|| format!("{MARKERS_TSV}: no Millwright row"))?;
    all.insert(format!(
        "marker {}",
        millwright[1]
            .replace("{issue}", "<n>")
            .replace("{action}", "<action>")
    ));
    let word = millwright[1]
        .strip_prefix(open)
        .and_then(|rest| rest.split(' ').next())
        .ok_or_else(|| format!("{MARKERS_TSV}: the Millwright row is not wrapped as {open:?}"))?;
    // The field of the 1.0 question's mark is the word the millwright's
    // own reader answers: tehas's table has no row for the form 1.0 wrote.
    all.insert(format!(
        "marker {open}{word} {}=<key>{close}",
        code.str_const(MARKER, "ASKED_FIELD")?
    ));
    for w in literals(code.function(MARKER, "word")?.block) {
        all.insert(format!("marker-action {w}"));
    }
    // A release's tracking issue: a title naming vX.Y.Z and a parts section.
    let tracker = code.function(OBEYA, "release_tracker")?;
    let parts = code.str_const(RELEASE, "PARTS")?;
    if !literals(tracker.block).contains(&parts) {
        return Err(format!(
            "{OBEYA}: release_tracker no longer reads {parts:?}"
        ));
    }
    all.insert(format!("release-tracker section {parts}"));
    all.insert("release-tracker title vX.Y.Z".to_owned());
    Ok(())
}

/// The milestone title's shape and its two name lists.
fn milestones(code: &Code, all: &mut BTreeSet<String>) -> Result<(), String> {
    code.function(MILESTONE, "parse_title")?;
    let title = code.formats(MILESTONE, "title")?;
    if title.first().map(String::as_str) != Some("{}.{} {} {}") {
        return Err(format!("{MILESTONE}: the title's shape changed: {title:?}"));
    }
    all.insert("milestone-title <major>.<minor> <Adjective> <Animal>".to_owned());
    for (name, kind) in [("ADJECTIVES", "adjective"), ("ANIMALS", "animal")] {
        let words = code.str_const(MILESTONE, name)?;
        for w in words.lines().map(str::trim).filter(|w| !w.is_empty()) {
            all.insert(format!("milestone-{kind} {w}"));
        }
    }
    Ok(())
}
