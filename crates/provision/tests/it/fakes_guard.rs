//! The `fakes` feature is a test seam: under it the fetch of a release
//! also trusts the seeded fixture key whose private half stands in the
//! source, so nothing that ships may turn it on. Only
//! `[dev-dependencies]`, at the top or under a `[target.*]`, may ask a
//! `provision` dependency for it.
//!
//! The law reads the root manifest and the manifest of every path of the
//! root's `[workspace] members`: a plain path stands for itself, a path
//! whose last component is `*` for every folder under the rest that
//! holds a manifest, and any other glob is refused by name. It refuses
//! four ways a shipped build could still get the feature:
//!
//! - a `provision` entry of `[dependencies]` or `[build-dependencies]`,
//!   at the top or under a `[target.*]`, whose `features` list holds
//!   `fakes`;
//! - the same for the root manifest's `[workspace.dependencies]`, the
//!   table every entry with `workspace = true` inherits: a crate that
//!   inherits an entry asks for `fakes` with it, and an inheriting entry
//!   that adds the feature itself is one of the first;
//! - a `[features]` entry of any manifest that forwards the feature,
//!   written `provision/fakes` or `provision?/fakes`;
//! - in provision's own `[features]`, a bare `fakes` under any name other
//!   than `fakes` itself: that is how `default = ["fakes"]` would turn
//!   the feature on.
//!
//! An entry is provision when the package it builds against is
//! provision. An entry names that package with its own `package` or,
//! with `workspace = true` and no `package` of its own, with the
//! `package` of the root `[workspace.dependencies]` entry of the same
//! key, or with that entry's key when it holds no `package`; otherwise
//! its key is the package's name. A plain string spec is a version, so
//! the key alone names the crate. A `[features]` forward is matched
//! against the keys of the manifest's own provision entries, the same
//! resolution the entry check uses. The dev tables are read only to
//! learn those keys; they may still ask for `fakes` themselves.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The package an entry of a dependency table builds against: its own
/// `package`, or for an entry with `workspace = true` and no `package` of
/// its own the `package` of the root `[workspace.dependencies]` entry of
/// the same key (`inherited`), or that entry's key when it holds no
/// `package`; otherwise its key. A plain string spec is a version, so its
/// key is the crate's name. `None` when an inheriting entry names no
/// root entry, which cargo itself refuses.
fn entry_package<'a>(
    name: &'a str,
    spec: &'a toml::Value,
    inherited: Option<&'a toml::map::Map<String, toml::Value>>,
) -> Option<&'a str> {
    let table = match spec {
        toml::Value::String(_) => return Some(name),
        toml::Value::Table(table) => table,
        _ => return None,
    };
    if let Some(package) = table.get("package").and_then(toml::Value::as_str) {
        return Some(package);
    }
    if table.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
        return inherited
            .and_then(|root| root.get(name))
            .and_then(|entry| match entry {
                toml::Value::String(_) => Some(name),
                toml::Value::Table(root_table) => Some(
                    root_table
                        .get("package")
                        .and_then(toml::Value::as_str)
                        .unwrap_or(name),
                ),
                _ => None,
            });
    }
    Some(name)
}

/// Whether `spec` names `provision`, by the package it builds against.
fn names_provision(
    name: &str,
    spec: &toml::Value,
    inherited: Option<&toml::map::Map<String, toml::Value>>,
) -> bool {
    entry_package(name, spec, inherited) == Some("provision")
}

/// Whether `spec` is a provision entry that asks for `fakes` among its
/// features.
fn asks_fakes(
    name: &str,
    spec: &toml::Value,
    inherited: Option<&toml::map::Map<String, toml::Value>>,
) -> bool {
    names_provision(name, spec, inherited)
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
/// dependency goes by. `workspace_dependencies` is the root manifest's
/// `[workspace.dependencies]`, the table every entry with
/// `workspace = true` inherits; the law passes it for the root manifest
/// alone.
fn dependency_tables<'a>(
    doc: &'a toml::Value,
    kinds: &[&str],
    with_dev: bool,
    workspace_dependencies: Option<&'a toml::map::Map<String, toml::Value>>,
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
    if let Some(table) = workspace_dependencies {
        tables.push(("[workspace.dependencies]".to_string(), table));
    }
    tables
}

/// The keys a provision dependency may go by in `doc`: the key of every
/// entry of any dependency table, dev ones included, that is provision.
/// A `[features]` forward names the dependency by that key.
fn provision_keys(
    doc: &toml::Value,
    inherited: Option<&toml::map::Map<String, toml::Value>>,
    workspace_dependencies: Option<&toml::map::Map<String, toml::Value>>,
) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    for (_, table) in dependency_tables(
        doc,
        &["dependencies", "build-dependencies"],
        true,
        workspace_dependencies,
    ) {
        for (name, spec) in table {
            if names_provision(name, spec, inherited) {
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

/// The folders a `[workspace]` member path names: a plain path stands for
/// itself, and a path whose last component is exactly `*` for every
/// folder under the rest that holds a manifest, the way cargo expands
/// one. Any other glob is refused by name, for the law would read too
/// little to guard.
fn member_dirs(root: &Path, member: &str) -> Vec<PathBuf> {
    let globs = |text: &str| {
        text.chars()
            .any(|c| matches!(c, '*' | '?' | '[' | ']' | '{' | '}'))
    };
    let components: Vec<&str> = member.split('/').collect();
    if !components.iter().any(|c| globs(c)) {
        return vec![root.join(member)];
    }
    let (last, rest) = components
        .split_last()
        .expect("a member path has a component");
    if last == &"*" && !rest.iter().any(|c| globs(c)) {
        let mut parent = root.to_path_buf();
        for component in rest {
            parent.push(component);
        }
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&parent)
            .expect("the folder of a member glob can be read")
            .map(|entry| entry.expect("a folder of a member glob").path())
            .filter(|dir| dir.is_dir() && dir.join("Cargo.toml").is_file())
            .collect();
        dirs.sort();
        return dirs;
    }
    panic!("the law cannot expand the [workspace] member path {member:?}");
}

/// No normal or build dependency of any member turns on the `fakes`
/// feature of provision: with it the fetch would trust the fixture key
/// beside the vendored one, and that key's private half is written in
/// the source. The law reads the root manifest and the manifest of every
/// path of the root's `[workspace] members`, and every `[features]`
/// table of those manifests for a forward.
#[test]
fn no_shipped_dependency_turns_on_the_fakes_feature_of_provision() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crates folder of the workspace");
    let root = crates
        .parent()
        .expect("the workspace root above the crates folder");
    let root_manifest = root.join("Cargo.toml");
    let root_text = std::fs::read_to_string(&root_manifest).expect("the root manifest can be read");
    let root_doc: toml::Value =
        toml::from_str(&root_text).expect("the root manifest is a TOML document");
    let inherited = root_doc
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table);
    let members = root_doc
        .get("workspace")
        .and_then(|w| w.get("members"))
        .and_then(toml::Value::as_array)
        .expect("[workspace] members of the root manifest");
    let mut manifests: Vec<(String, std::path::PathBuf)> = Vec::new();
    for member in members {
        let member = member
            .as_str()
            .expect("a member path of [workspace] members");
        for dir in member_dirs(root, member) {
            let label = format!(
                "{}/Cargo.toml",
                dir.strip_prefix(root)
                    .expect("the member lies under the workspace root")
                    .to_string_lossy()
            );
            manifests.push((label, dir.join("Cargo.toml")));
        }
    }
    manifests.push(("Cargo.toml".to_string(), root_manifest));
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
        let workspace_dependencies = if label == "Cargo.toml" {
            inherited
        } else {
            None
        };
        let keys = provision_keys(&doc, inherited, workspace_dependencies);
        for (kind, table) in dependency_tables(
            &doc,
            &["dependencies", "build-dependencies"],
            false,
            workspace_dependencies,
        ) {
            for (name, spec) in table {
                if asks_fakes(name, spec, inherited) {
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
