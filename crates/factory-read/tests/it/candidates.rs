//! The factory's own samples of the interface, and its schemas, are the vendored ones,
//! and no copy of them is kept. Ours hold what those do not.

use std::collections::BTreeSet;
use std::path::Path;

use crate::samples::root;

fn names(folder: &Path) -> BTreeSet<String> {
    let Ok(files) = std::fs::read_dir(folder) else {
        return BTreeSet::new();
    };
    let names = files.map(|f| f.unwrap().file_name().into_string().unwrap());
    names.collect()
}

/// A sample of ours with no answer of the MCP server beside it, for the tool gives none:
/// the factory has no sample of its own for a status whose cycles it could not read.
const ALONE: [&str; 1] = ["status.unknown.json"];

/// Ours hold the answer of the factory's MCP server to the same question, which the
/// factory's samples do not. They stay as long as industry reads by that server too.
#[test]
fn each_sample_of_ours_holds_what_the_factorys_do_not() {
    let api = root().join("vendor/tehas/api");
    let folder = root().join("crates/testing/fixtures/read");
    let (own, ours) = (names(&api), names(&folder));
    for begin in ["read-status.", "read-problem.", "read-cert-show."] {
        assert!(
            own.iter().any(|n| n.starts_with(begin)),
            "no {begin}* there"
        );
    }
    let twice: Vec<&String> = own.intersection(&ours).collect();
    assert!(twice.is_empty(), "the factory has its own: {twice:?}");
    assert!(
        !root().join("crates/testing/fixtures/read-schemas").exists(),
        "a copy of the factory's schemas"
    );
    let features = std::fs::read_to_string(api.join("features.txt")).unwrap();
    assert!(
        features.lines().any(|l| l == factory_read::FEATURE),
        "the vendored tehas does not offer the interface"
    );
    let alone: Vec<&String> = ours
        .iter()
        .filter(|name| {
            let sample = std::fs::read(folder.join(name)).unwrap();
            let sample: serde_json::Value = serde_json::from_slice(&sample).unwrap();
            sample["mcp"].is_null()
        })
        .collect();
    assert_eq!(alone, ALONE, "read the factory's own sample in its place");
}
