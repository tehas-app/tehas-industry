//! Obeya's own half of `industry annex apply obeya`, the words its plant
//! reads and the files its container holds (tehas-obeya's spec
//! `2026-11-18-obeya.md`, "How industry runs it"). The recipe is the
//! registry's: one generic apply ([`crate::annex`]) reads Obeya's entry of
//! it (#2527 A2), so this file holds only what Obeya's own program asks for:
//! its `config.json`, the page its menu item opens, the plant setting no
//! release of it builds yet, and its units. The container's names, its
//! paths and its words are the entry's, in `settings::view::annex`.
//!
//! The Obeya item in each factory's menu comes from the host bridge, which
//! the workshop answers for each factory it serves Obeya for, so no factory
//! is touched here.

use serde_json::json;
use settings::Settings;
use settings::view::Obeya;

use crate::annex;
use crate::workshop::Stop;

/// Obeya's page of `factory`, which its menu item opens.
pub fn page(o: &Obeya, factory: &str) -> String {
    format!("{}/f/{factory}", o.section.url)
}

/// `config.json`: what `tehas-obeya serve` reads, for the factories Obeya is
/// on for (the spec's section 2). No secret is in it, and nothing of
/// `[annex.obeya.release]`, which is industry's. Each factory's dashboard is the
/// one origin that may frame its pages. The workshop is reached through Caddy
/// on the bridge, as the landing site. From `pair`: `industry_version`, the
/// release industry runs, the binary's, and `industry_apis`, the APIs
/// industry serves and the version of each, in the table's order, which
/// Obeya checks at start (docs/specs/2026-12-01-ui-layer.md, section 11.3).
pub fn config_json(o: &Obeya, pair: annex::Pair<'_>) -> Result<String, Stop> {
    let setting = |e: &str| Stop::Settings(e.to_owned());
    let f = o.workshop.as_ref().ok_or_else(|| {
        setting(&format!(
            "industry.toml: {} needs a [workshop]",
            settings::view::annex::section(settings::view::annex::NAME, None)
        ))
    })?;
    let landing = f.url.as_deref().ok_or_else(|| {
        setting(
            "industry.toml: [workshop] url is needed for Obeya: it is the landing site \
             Obeya signs people in through",
        )
    })?;
    let g = o
        .gateway
        .as_ref()
        .ok_or_else(|| setting("industry.toml has no [gateway]"))?;
    let bridge = o.bridge().map_err(Stop::Settings)?;
    let factories: serde_json::Map<String, serde_json::Value> = o
        .factories
        .iter()
        .map(|name| {
            // None frames no page: Obeya then serves the factory in a full
            // page alone.
            let dashboard = settings::dashboard_origin(landing, name);
            (name.clone(), json!({ "dashboard": dashboard }))
        })
        .collect();
    // The map is built by hand, not with the json! macro, so the annex's
    // key can come from the annex module (#2259). The insertion order is
    // the file's order: serde_json keeps it (preserve_order).
    let mut object = serde_json::Map::new();
    object.insert(settings::view::annex::NAME.to_owned(), json!(o.section));
    object.insert("gateway_url".to_owned(), json!(g.url));
    object.insert(
        "workshop".to_owned(),
        json!({"url": format!("http://{bridge}"), "landing": landing}),
    );
    object.insert("industry_version".to_owned(), json!(pair.industry_version));
    let apis: serde_json::Map<_, _> = pair
        .served_apis
        .iter()
        .map(|(api, v)| ((*api).to_owned(), json!(v)))
        .collect();
    object.insert("industry_apis".to_owned(), json!(apis));
    object.insert("factories".to_owned(), json!(factories));
    let v = serde_json::Value::Object(object);
    let mut text =
        serde_json::to_string_pretty(&v).map_err(|e| Stop::Failed(format!("config.json: {e}")))?;
    text.push('\n');
    Ok(text)
}

/// What `industry settings check` and `annex apply` say of
/// `[annex.obeya.plant] memory = "vipune"`: no Obeya release builds the
/// vipune memory yet, and each stops at start with it, so it is refused up
/// front until an Obeya that builds it (tehas-app/tehas-annex-obeya#571,
/// tehas-industry#2479). None for any other memory, or with no
/// `[annex.obeya]`.
pub(crate) fn memory_refused(s: &Settings) -> Option<String> {
    let o = Obeya::of(s)?;
    (o.section.memory == settings::view::Memory::Vipune).then(|| {
        format!(
            "industry.toml: {} memory \"vipune\" is refused: no Obeya release starts with \
             it yet, and vipune waits on an Obeya that builds it \
             (tehas-app/tehas-annex-obeya#571); set memory = \"local\" or leave it out",
            settings::view::annex::section(settings::view::annex::NAME, Some("plant")),
        )
    })
}

/// Obeya's unit texts, from `deploy/obeya/`. Their `include_str!` paths
/// must stay literal, so only the texts are spelled in this module: the
/// names the units go under are built from the registry entry below
/// (#2527 A2).
const UNIT_TEXT: &str = include_str!("../../../deploy/obeya/tehas-obeya.service");
const SANDBOX_TEXT: &str = include_str!("../../../deploy/obeya/zzzz-sandbox.conf");

/// Obeya's container's units: its own texts, named by its registry entry.
/// The unit goes under the entry's own name, and the sandbox drop-in hangs
/// under its `.d` folder with the file name `deploy/obeya/` ships: the
/// entry's unit, and its drop-ins folder, are named once, in the registry
/// (#2527 A2).
pub fn obeya_units() -> Result<Vec<(String, String)>, String> {
    let e = &settings::view::annex::OBEYA;
    let drop_in = format!("{}.d/zzzz-sandbox.conf", e.unit);
    annex::units(e, &[(e.unit, UNIT_TEXT), (drop_in.as_str(), SANDBOX_TEXT)])
}
