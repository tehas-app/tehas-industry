//! The system units, from `deploy/system/`, with the layout's paths in them,
//! and the units inside the workshop's container, from `deploy/workshop/`, and the
//! concierge's, from `deploy/concierge/`, and the wizard's, from
//! `deploy/wizard/`.

use std::path::Path;

use super::layout::Layout;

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

const WORKSHOP: [(&str, &str); 4] = [
    (
        "industry-workshop.service",
        include_str!("../../../../deploy/workshop/industry-workshop.service"),
    ),
    (
        "industry-workshop-relay.service",
        include_str!("../../../../deploy/workshop/industry-workshop-relay.service"),
    ),
    (
        "industry-workshop-pull.service",
        include_str!("../../../../deploy/workshop/industry-workshop-pull.service"),
    ),
    (
        "industry-workshop-pull.timer",
        include_str!("../../../../deploy/workshop/industry-workshop-pull.timer"),
    ),
];

/// The units inside the workshop's container, from `deploy/workshop/`, as (file
/// name, contents). `settings` is the directory with `industry.toml` in the
/// container's clone, the clone itself or a directory in it. `gateway` is
/// the gateway's URL, which the relay forwards to.
pub fn workshop_units(settings: &str, gateway: &str) -> Vec<(String, String)> {
    let fill = |text: &str| {
        text.replace("@SETTINGS@", settings)
            .replace("@CLONE@", crate::workshop::CLONE)
            .replace("@STATE@", crate::workshop::STATE)
            .replace("@RELAY_USER@", crate::workshop::RELAY_USER)
            .replace("@RELAY_LISTEN@", crate::workshop::RELAY_LISTEN)
            .replace("@RELAY_KEY@", crate::workshop::RELAY_KEY)
            .replace("@GATEWAY@", gateway)
    };
    WORKSHOP
        .iter()
        .map(|(name, text)| ((*name).to_owned(), fill(text)))
        .collect()
}

const CONCIERGE: [(&str, &str); 2] = [
    (
        "industry-concierge.service",
        include_str!("../../../../deploy/concierge/industry-concierge.service"),
    ),
    (
        "industry-concierge.service.d/zzzz-sandbox.conf",
        include_str!("../../../../deploy/concierge/zzzz-sandbox.conf"),
    ),
];

/// The units inside the concierge's container, from `deploy/concierge/`, as
/// (file name under `/etc/systemd/system`, contents).
pub fn concierge_units() -> Vec<(String, String)> {
    let fill = |text: &str| {
        text.replace("@STATE@", crate::concierge::STATE)
            .replace("@CONFIG@", crate::concierge::CONFIG)
            .replace("@SECRETS@", crate::concierge::SECRETS)
    };
    CONCIERGE
        .iter()
        .map(|(name, text)| ((*name).to_owned(), fill(text)))
        .collect()
}

const WIZARD: [(&str, &str); 2] = [
    (
        "industry-wizard.service",
        include_str!("../../../../deploy/wizard/industry-wizard.service"),
    ),
    (
        "industry-wizard.service.d/zzzz-sandbox.conf",
        include_str!("../../../../deploy/wizard/zzzz-sandbox.conf"),
    ),
];

/// The units inside the wizard's container, from `deploy/wizard/`, as
/// (file name under `/etc/systemd/system`, contents).
pub fn wizard_units() -> Vec<(String, String)> {
    let fill = |text: &str| {
        text.replace("@STATE@", crate::wizard::STATE)
            .replace("@CONFIG@", crate::wizard::CONFIG)
            .replace("@SECRETS@", crate::wizard::SECRETS)
            .replace("@KEY_FILE@", crate::wizard::KEY_FILE)
    };
    WIZARD
        .iter()
        .map(|(name, text)| ((*name).to_owned(), fill(text)))
        .collect()
}

const OBEYA: [(&str, &str); 2] = [
    (
        "tehas-obeya.service",
        include_str!("../../../../deploy/obeya/tehas-obeya.service"),
    ),
    (
        "tehas-obeya.service.d/zzzz-sandbox.conf",
        include_str!("../../../../deploy/obeya/zzzz-sandbox.conf"),
    ),
];

/// The units inside Obeya's container, from `deploy/obeya/`, as (file name
/// under `/etc/systemd/system`, contents).
pub fn obeya_units() -> Vec<(String, String)> {
    let fill = |text: &str| {
        text.replace("@STATE@", crate::obeya::STATE)
            .replace("@CONFIG@", crate::obeya::CONFIG)
            .replace("@SECRETS@", crate::obeya::SECRETS)
            .replace("@KEY_FILE@", crate::obeya::KEY_FILE)
    };
    OBEYA
        .iter()
        .map(|(name, text)| ((*name).to_owned(), fill(text)))
        .collect()
}
