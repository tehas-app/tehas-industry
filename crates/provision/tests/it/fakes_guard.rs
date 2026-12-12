//! The `fakes` feature is a test seam: under it the fetch of a release
//! also trusts the seeded fixture key whose private half stands in the
//! source, so nothing that ships may turn it on. Only
//! `[dev-dependencies]`, at the top or under a `[target.*]`, may ask a
//! `provision` dependency for it.
//!
//! The law reads the manifest of every crate and the workspace root, and
//! refuses four ways a shipped build could still get the feature:
//!
//! - a `provision` entry of `[dependencies]` or `[build-dependencies]`,
//!   at the top or under a `[target.*]`, whose `features` list holds
//!   `fakes`;
//! - the same for the root manifest's `[workspace.dependencies]`: a crate
//!   that inherits the entry with `workspace = true` asks for `fakes`
//!   with it, and an inheriting entry that adds the feature itself is one
//!   of the first;
//! - a `[features]` entry of any manifest that forwards the feature,
//!   written `provision/fakes` or `provision?/fakes`;
//! - in provision's own `[features]`, a bare `fakes` under any name other
//!   than `fakes` itself: that is how `default = ["fakes"]` would turn
//!   the feature on.
//!
//! A dependency renamed to provision (`x = { package = "provision" }`)
//! is provision for the law, in the entries and in the forwards alike.
//! The dev tables are read only to learn the keys a renamed dependency
//! goes by; they may still ask for `fakes` themselves.

use std::collections::BTreeSet;
use std::path::Path;

/// Whether `spec` names `provision`, by its key or by its `package`.
fn names_provision(name: &str, spec: &toml::Value) -> bool {
    match spec {
        toml::Value::String(text) => text == "provision",
        toml::Value::Table(table) => {
            name == "provision"
                || table
                    .get("package")
                    .is_some_and(|p| p.as_str() == Some("provision"))
        }
        _ => false,
    }
}

/// Whether `spec` is a provision entry that asks for `fakes` among its
/// features.
fn asks_fakes(name: &str, spec: &toml::Value) -> bool {
    names_provision(name, spec)
        && spec
            .get("features")
            .and_then(toml::Value::as_array)
            .is_some_and(|features| {
                features
                    .iter()
                    .any(|f| f.as_str().is_some_and(|f| f == "fakes"))
            })
}

/// The dependency tables of `doc` that name their kind in `kinds`: at the
/// top and under every `[target.*]`. `with_dev` takes `dev-dependencies`
/// in as well: the law reads those only to learn the keys a renamed
/// dependency goes by. The root manifest's `[workspace.dependencies]` is
/// one of them, as the table every entry with `workspace = true`
/// inherits.
fn dependency_tables<'a>(
    doc: &'a toml::Value,
    kinds: &[&str],
    with_dev: bool,
) -> Vec<(String, &'a toml::map::Map<String, toml::Value>)> {
    let mut wanted: Vec<&str> = kinds.to_vec();
    if with_dev {
        wanted.push("dev-dependencies");
    }
    let mut tables = Vec::new();
    for kind in wanted.iter().copied() {
        if let Some(table) = doc.get(kind).and_then(toml::Value::as_table) {
            tables.push((format!("[{kind}]"), table));
        }
    }
    if let Some(targets) = doc.get("target").and_then(toml::Value::as_table) {
        for (target, body) in targets {
            for kind in wanted.iter().copied() {
                if let Some(table) = body.get(kind).and_then(toml::Value::as_table) {
                    tables.push((format!("[target.{target}.{kind}]"), table));
                }
            }
        }
    }
    if let Some(table) = doc
        .get("workspace")
        .and_then(|ws| ws.get("dependencies"))
        .and_then(toml::Value::as_table)
    {
        tables.push(("[workspace.dependencies]".to_string(), table));
    }
    tables
}

/// The keys a provision dependency may go by in `doc`: the key of every
/// entry of any dependency table, dev ones included, that names
/// provision. A `[features]` forward names the dependency by that key.
fn provision_keys(doc: &toml::Value) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for (_, table) in dependency_tables(doc, &["dependencies", "build-dependencies"], true) {
        for (name, spec) in table {
            if names_provision(name, spec) {
                keys.insert(name.clone());
            }
        }
    }
    keys
}

/// The `[features]` entries of `doc` that forward provision's `fakes`
/// feature: `provision/fakes` or `provision?/fakes` for any key the
/// dependency tables give provision, and, in provision's own manifest, a
/// bare `fakes` under any name other than `fakes` itself. Each is
/// returned as `name = ["asked"]`, the way it would stand in the
/// manifest.
fn forwarded_fakes(
    doc: &toml::Value,
    package: Option<&str>,
    keys: &BTreeSet<String>,
) -> Vec<String> {
    let mut forwards = Vec::new();
    let Some(features) = doc.get("features").and_then(toml::Value::as_table) else {
        return forwards;
    };
    for (name, value) in features {
        let Some(list) = value.as_array() else {
            continue;
        };
        for asked in list.iter().filter_map(toml::Value::as_str) {
            let names_provision = keys
                .iter()
                .any(|key| asked == format!("{key}/fakes") || asked == format!("{key}?/fakes"));
            let own = package == Some("provision") && name != "fakes" && asked == "fakes";
            if names_provision || own {
                forwards.push(format!("{name} = [\"{asked}\"]"));
            }
        }
    }
    forwards
}

/// No normal or build dependency of any crate turns on the `fakes` feature
/// of provision: with it the fetch would trust the fixture key beside the
/// vendored one, and that key's private half is written in the source.
/// The root manifest is read as well, for its `[workspace.dependencies]`
/// and its `[features]`, and every `[features]` table for a forward.
#[test]
fn no_shipped_dependency_turns_on_the_fakes_feature_of_provision() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crates folder of the workspace");
    let root = crates
        .parent()
        .expect("the workspace root above the crates folder");
    let mut manifests: Vec<(String, std::path::PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(crates).expect("the crates folder can be read") {
        let folder = entry.expect("a crate folder");
        let manifest = folder.path().join("Cargo.toml");
        if manifest.is_file() {
            let label = format!("crates/{}/Cargo.toml", folder.file_name().to_string_lossy());
            manifests.push((label, manifest));
        }
    }
    manifests.push(("Cargo.toml".to_string(), root.join("Cargo.toml")));
    let mut offenders = Vec::new();
    let mut read = 0;
    for (label, manifest) in manifests {
        read += 1;
        let text = std::fs::read_to_string(&manifest).expect("the manifest can be read");
        let doc: toml::Value = toml::from_str(&text).expect("the manifest is a TOML document");
        let package = doc
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(toml::Value::as_str);
        let keys = provision_keys(&doc);
        for (kind, table) in dependency_tables(&doc, &["dependencies", "build-dependencies"], false)
        {
            for (name, spec) in table {
                if asks_fakes(name, spec) {
                    offenders.push(format!("{label}: {kind} {name} asks fakes"));
                }
            }
        }
        for forward in forwarded_fakes(&doc, package, &keys) {
            offenders.push(format!("{label}: [features] {forward} forwards fakes"));
        }
    }
    assert!(read > 20, "the walk found {read} manifests: none to guard");
    assert!(
        offenders.is_empty(),
        "a shipped build would hold the fixture key: {offenders:?}"
    );
}
