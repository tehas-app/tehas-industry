//! The system units, from `deploy/system/`, with the layout's paths in them.
//! The units inside the containers are each container's own (`workshop`,
//! `concierge`, `wizard`, `obeya`), so the layout names no container.

use std::path::Path;

use super::Layout;

/// The units `init` enables on every host.
pub const ENABLE: [&str; 4] = [
    "industry-gateway.service",
    "industry-loop.service",
    "industry-pull.timer",
    "industry-disk.timer",
];

/// Every host has the archive job's units and the field-report intake's,
/// but `init` enables none: the archive's are templates, one instance per
/// project, and the intake runs only where tehas-om does; both are enabled
/// by hand (`deploy/README.md`, "Archiving a factory's history" and "Field
/// reports from tehas-om").
const ALWAYS: [(&str, &str); 10] = [
    (
        "industry-gateway.service",
        include_str!("../../../../deploy/system/industry-gateway.service"),
    ),
    (
        "industry-loop.service",
        include_str!("../../../../deploy/system/industry-loop.service"),
    ),
    (
        "industry-disk.service",
        include_str!("../../../../deploy/system/industry-disk.service"),
    ),
    (
        "industry-disk.timer",
        include_str!("../../../../deploy/system/industry-disk.timer"),
    ),
    (
        "industry-pull.service",
        include_str!("../../../../deploy/system/industry-pull.service"),
    ),
    (
        "industry-pull.timer",
        include_str!("../../../../deploy/system/industry-pull.timer"),
    ),
    (
        "industry-archive@.service",
        include_str!("../../../../deploy/system/industry-archive@.service"),
    ),
    (
        "industry-archive@.timer",
        include_str!("../../../../deploy/system/industry-archive@.timer"),
    ),
    (
        "industry-om.service",
        include_str!("../../../../deploy/system/industry-om.service"),
    ),
    (
        "industry-om.timer",
        include_str!("../../../../deploy/system/industry-om.timer"),
    ),
];

const MILLWRIGHT: [(&str, &str); 2] = [
    (
        "industry-millwright.service",
        include_str!("../../../../deploy/system/industry-millwright.service"),
    ),
    (
        "industry-millwright.timer",
        include_str!("../../../../deploy/system/industry-millwright.timer"),
    ),
];

/// Every unit as (file name, contents). `settings` is the directory with
/// `industry.toml`, inside the checkout or the checkout itself. With
/// `millwright`, its factories, whose own layers its unit still loads.
pub fn units(l: &Layout, settings: &Path, millwright: Option<&[String]>) -> Vec<(String, String)> {
    // Millwright acts as the industry's app and reads no factory layer, but
    // the release before this one checks its unit for these lines after it
    // swaps in this one's units, and rolls the upgrade back without them.
    // Dropped in the next release.
    let layers: String = millwright
        .unwrap_or_default()
        .iter()
        .map(|f| format!("LoadCredentialEncrypted={f}.env\n"))
        .collect();
    let state = l.state("").display().to_string();
    let state = state.trim_end_matches('/');
    let fill = |text: &str| {
        text.replace("@BIN@", &l.bin().display().to_string())
            .replace("@SETTINGS@", &settings.display().to_string())
            .replace("@CHECKOUT@", &l.settings().display().to_string())
            .replace("@STATE@", state)
            .replace("@LAYERS@", &layers)
    };
    let extra: &[(&str, &str)] = if millwright.is_some() {
        &MILLWRIGHT
    } else {
        &[]
    };
    ALWAYS
        .iter()
        .chain(extra)
        .map(|(name, text)| ((*name).to_owned(), fill(text)))
        .collect()
}
