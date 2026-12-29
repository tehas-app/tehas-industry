//! The system units, from `deploy/system/`, with the layout's paths in them.
//! The units inside the containers are each container's own (`workshop`,
//! `obeya`), so the layout names no container.

use std::net::Ipv4Addr;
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
/// reports from tehas-om"). Those of [`READ_PASS`] are there too, off until a
/// person says yes to a factory's reads over HTTPS.
const ALWAYS: [(&str, &str); 12] = [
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
    (
        READ_PASS[0],
        include_str!("../../../../deploy/system/industry-read-pass.timer"),
    ),
    (
        READ_PASS[1],
        include_str!("../../../../deploy/system/industry-read-pass.service"),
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

/// The adapter host's unit, one instance per row, as `deploy/system/`
/// holds it with its `@…@` marks. `init --units-only` renders it once per
/// row; nothing else reads the template.
pub const ADAPTER_TEMPLATE: &str =
    include_str!("../../../../deploy/system/industry-adapter@.service");

/// The unit name of the adapter host of one row.
pub fn adapter_unit_name(id: &str) -> String {
    format!("industry-adapter@{id}.service")
}

/// The unit of the workshop's way to the factories' read interface.
pub const READ_FORWARD: &str = "industry-read-forward.service";

/// The units of the hourly pass over the factories' reads, the timer first.
pub const READ_PASS: [&str; 2] = ["industry-read-pass.timer", "industry-read-pass.service"];

/// The port it listens on, on the bridge's address.
pub const READ_FORWARD_PORT: u16 = 8483;

/// [`READ_FORWARD`]'s text on a host whose bridge has the address `bridge`,
/// for the workshop's container at `workshop`.
pub fn read_forward_unit(l: &Layout, bridge: Ipv4Addr, workshop: Ipv4Addr) -> String {
    let prefix = settings::bridge::PREFIX;
    include_str!("../../../../deploy/system/industry-read-forward.service")
        .replace("@BIN@", &l.bin().display().to_string())
        .replace("@BRIDGE@", &bridge.to_string())
        .replace("@PORT@", &READ_FORWARD_PORT.to_string())
        .replace("@WORKSHOP@", &workshop.to_string())
        .replace("@LIST@", &l.read_factories().display().to_string())
        .replace("@NETWORK@", &format!("{bridge}/{prefix}"))
}

/// The files of `deploy/system/` that `units` does not give: the adapter
/// host's unit reaches a host as one rendered instance per row
/// (`adapter_unit`), and the read interface's way needs the addresses of the
/// bridge and the workshop (`read_forward_unit`), so their names stand in
/// `deploy/system/` and in this list and not in the list of `units`. The
/// law in `tests/it/units.rs` reads the two lists as one: a file in neither
/// would sit in the repository and never be installed, and a name in one
/// list alone stops the law.
pub const INSTANCE_ONLY: [&str; 2] = ["industry-adapter@.service", READ_FORWARD];

/// The drop-in that says again, after a container image's own drop-in,
/// what the image's generator undoes for every service. Its name sorts
/// after `zzz-lxc-service.conf`.
pub const ADAPTER_DROPIN_NAME: &str = "zzzz-tehas.conf";

/// What the adapter host's drop-in says: its two credentials and the four
/// protections a container image's drop-in turns off.
pub fn adapter_dropin(id: &str) -> String {
    format!(
        "# Written by industry init --units-only, beside the unit: the generator \
         # of a container image writes service.d/zzz-lxc-service.conf for every \
         # service and undoes these lines, and a line in the unit loses to it. \
         # This name sorts after that one, and on a plain host it says what the \
         # unit says. An edit here is lost.\n\
         [Service]\n\
         LoadCredential=upstream-cert:/etc/industry/adapter/{id}/client.pem\n\
         LoadCredential=upstream-key:/etc/industry/adapter/{id}/client.key\n\
         NoNewPrivileges=yes\n\
         ProtectProc=invisible\n\
         ProtectKernelTunables=yes\n\
         ProtectControlGroups=yes\n"
    )
}

/// What one row's adapter unit is rendered from: the row and its host, the
/// pinned program it runs, and the listener it reaches.
#[derive(Clone, Copy, Debug)]
pub struct AdapterSpec<'a> {
    pub id: &'a str,
    pub repo: &'a str,
    pub lib: &'a str,
    pub tag: &'a str,
    pub login_uid: u32,
    pub listener: &'a str,
    pub pins: &'a [String],
    pub listener_addresses: &'a [String],
    pub extra_env: &'a [String],
    pub extra_paths: &'a [String],
}

/// One row's adapter unit as `init --units-only` renders it: the template
/// with its marks filled, and the lines root adds for the settings
/// repository's row and a container row. Returns the unit's file name, its
/// text, and the drop-in's file name and text.
pub fn adapter_unit(spec: &AdapterSpec<'_>) -> Vec<(String, String)> {
    let AdapterSpec {
        id,
        repo,
        lib,
        tag,
        login_uid,
        listener,
        pins,
        listener_addresses,
        extra_env,
        extra_paths,
    } = *spec;
    let env: String = extra_env
        .iter()
        .map(|l| format!("{l}\n"))
        .collect::<Vec<_>>()
        .join("");
    let paths: String = extra_paths
        .iter()
        .map(|p| format!("ReadWritePaths={p}\n"))
        .collect::<Vec<_>>()
        .join("");
    let text = ADAPTER_TEMPLATE
        .replace("@REPO@", repo)
        .replace("@ID@", id)
        .replace("@LIB@", lib)
        .replace("@TAG@", tag)
        .replace("@UID@", &login_uid.to_string())
        .replace("@LISTENER@", listener)
        .replace("@PINS@", &pins.join(" "))
        .replace("@LISTENER_ADDRESSES@", &listener_addresses.join(" "))
        .replace("@EXTRA_ENV@\n", &env)
        .replace("@EXTRA_PATHS@\n", &paths);
    // The credential host is no repository's host: it stands without the
    // repository its host would speak for.
    let text = if repo.is_empty() {
        text.replace("Environment=TEHAS_REPO=\n", "")
    } else {
        text
    };
    vec![
        (adapter_unit_name(id), text),
        (
            format!("{}.d/{}", adapter_unit_name(id), ADAPTER_DROPIN_NAME),
            adapter_dropin(id),
        ),
    ]
}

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
