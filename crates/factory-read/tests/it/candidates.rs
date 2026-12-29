//! Our own samples of the interface stand beside the factory's only while it
//! is being built there. The factory's own, and its schemas, are the vendored
//! ones, and no copy of them is kept.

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

/// Whether the list of feature words `features` offers the interface.
fn is_offered(features: &str) -> bool {
    features
        .split_whitespace()
        .any(|word| word == factory_read::FEATURE)
}

/// Ours hold what the factory's do not: the answer of its MCP server to the same
/// question, and answers that our tests change. Once a release offers the
/// interface the factory's own are enough, and ours go.
#[test]
fn no_sample_of_ours_outlives_the_building() {
    let api = root().join("vendor/tehas/api");
    let (own, ours) = (
        names(&api),
        names(&root().join("crates/testing/fixtures/read")),
    );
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
        !is_offered(&features) || ours.is_empty(),
        "the vendored tehas offers the interface: read its own samples and delete ours in \
         crates/testing/fixtures/read: {ours:?}"
    );
}

#[test]
fn the_interfaces_whole_word_alone_offers_it() {
    assert!(is_offered("limit\nread-interface\n"));
    assert!(!is_offered("limit\nread-interfaces\nread\n"));
}
