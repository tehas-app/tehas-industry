//! The `fakes` feature is a test seam: under it the fetch of a release
//! also trusts the seeded fixture key whose private half stands in the
//! source, so nothing that ships may turn it on. Only
//! `[dev-dependencies]`, at the top or under a `[target.*]`, may ask a
//! `provision` dependency for it.

use std::path::Path;

/// Whether `spec` names `provision` (by its key or its `package`) and asks
/// for `fakes` among its features.
fn asks_fakes(name: &str, spec: &toml::Value) -> bool {
    let provision = match spec {
        toml::Value::String(text) => text == "provision",
        toml::Value::Table(table) => {
            name == "provision"
                || table
                    .get("package")
                    .is_some_and(|p| p.as_str() == Some("provision"))
        }
        _ => false,
    };
    if !provision {
        return false;
    }
    spec.get("features")
        .and_then(toml::Value::as_array)
        .is_some_and(|features| {
            features
                .iter()
                .any(|f| f.as_str().is_some_and(|f| f == "fakes"))
        })
}

/// The dependency tables of `doc` whose entries ship: `dependencies` and
/// `build-dependencies`, at the top and under every `[target.*]`. The dev
/// ones, anywhere, are left out: they belong to the tests alone.
fn shipping_tables<'a>(
    doc: &'a toml::Value,
) -> Vec<(&'static str, &'a toml::map::Map<String, toml::Value>)> {
    const SHIP: [&str; 2] = ["dependencies", "build-dependencies"];
    let mut tables: Vec<(&'static str, &'a toml::map::Map<String, toml::Value>)> = Vec::new();
    for kind in SHIP.iter().copied() {
        if let Some(table) = doc.get(kind).and_then(toml::Value::as_table) {
            tables.push((kind, table));
        }
    }
    if let Some(targets) = doc.get("target").and_then(toml::Value::as_table) {
        for target in targets.values() {
            for kind in SHIP {
                if let Some(table) = target.get(kind).and_then(toml::Value::as_table) {
                    tables.push((kind, table));
                }
            }
        }
    }
    tables
}

/// No normal or build dependency of any crate turns on the `fakes` feature
/// of provision: with it the fetch would trust the fixture key beside the
/// vendored one, and that key's private half is written in the source.
#[test]
fn no_shipped_dependency_turns_on_the_fakes_feature_of_provision() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the crates folder of the workspace");
    let mut offenders = Vec::new();
    let mut read = 0;
    for entry in std::fs::read_dir(crates).expect("the crates folder can be read") {
        let folder = entry.expect("a crate folder");
        let manifest = folder.path().join("Cargo.toml");
        if !manifest.is_file() {
            continue;
        }
        read += 1;
        let text = std::fs::read_to_string(&manifest).expect("the manifest can be read");
        let doc: toml::Value = toml::from_str(&text).expect("the manifest is a TOML document");
        for (kind, table) in shipping_tables(&doc) {
            for (name, spec) in table {
                if asks_fakes(name, spec) {
                    offenders.push(format!(
                        "crates/{}/Cargo.toml: [{kind}] {name} asks fakes",
                        folder.file_name().to_string_lossy()
                    ));
                }
            }
        }
    }
    assert!(read > 20, "the walk found {read} manifests: none to guard");
    assert!(
        offenders.is_empty(),
        "a shipped build would hold the fixture key: {offenders:?}"
    );
}
