//! The candidate samples stand only until the vendored files of a tehas
//! release have the interface's own.

use std::path::Path;

use crate::samples::{candidates, root};
use crate::schemas::schemas;

/// The files under `api`, tehas's vendored folder, that show it has samples
/// or a document of the read interface: one named for it, one that holds a
/// refusal's `type`, or a list of feature words with the interface's.
fn own_samples(api: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![api.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                folders.push(path);
                continue;
            }
            let name = entry.file_name().into_string().unwrap();
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            let word = name == "features.txt"
                && text
                    .split_whitespace()
                    .any(|w| w == factory_api::READ_INTERFACE);
            if word
                || name.starts_with("read-")
                || name.starts_with("read.")
                || name.starts_with("openapi.")
                || text.contains("urn:tehas:factory:")
            {
                found.push(name);
            }
        }
    }
    found.sort();
    found
}

#[test]
fn no_candidate_remains_beside_the_factorys_own_samples() {
    let api = root().join("vendor/tehas/api");
    assert!(
        api.join("features.txt").is_file(),
        "the list of words moved"
    );
    let own = own_samples(&api);
    let left: Vec<String> = candidates()
        .into_keys()
        .chain(schemas().into_keys())
        .collect();
    assert!(
        own.is_empty() || left.is_empty(),
        "vendor/tehas has the read interface's own files ({}): read those and delete the \
         candidates in crates/testing/fixtures/read and read-schemas ({})",
        own.join(", "),
        left.join(", ")
    );
    assert!(
        !own.is_empty() || !left.is_empty(),
        "no sample of the read interface is read"
    );
}

/// Each sign alone is enough, as the names of the factory's files are its
/// own to choose.
#[test]
fn each_sign_of_the_factorys_own_samples_is_seen() {
    for (name, text, seen) in [
        ("features.txt", "limit\nread-interface\n", true),
        ("features.txt", "limit\nread-interfaces\n", false),
        ("read-status.schema.json", "{}", true),
        ("openapi.yaml", "openapi: 3.1.0\n", true),
        (
            "web/problem.json",
            r#"{"type": "urn:tehas:factory:busy"}"#,
            true,
        ),
        ("refresh.asked.json", r#"{"api": 1}"#, false),
    ] {
        let dir = testing::TestDir::new("read-own-samples");
        let file = dir.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, text).unwrap();
        assert_eq!(!own_samples(&dir).is_empty(), seen, "{name}: {text}");
    }
}
