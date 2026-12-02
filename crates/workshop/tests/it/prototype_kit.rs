//! The prototype's oracle kit is vendored byte for byte from tehas-standard
//! (`prototype/oracle/kit/`, with its list `kit.sha256`). The kit checks
//! itself when the oracle runs; this runs the same check in the gate, so a
//! hand edit to the kit fails here too.

use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::Path;

#[test]
fn the_prototypes_oracle_kit_is_its_hash_list_byte_for_byte() {
    let oracle = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../prototype/oracle");
    let list = std::fs::read_to_string(oracle.join("kit.sha256")).unwrap();
    let mut listed = BTreeSet::new();
    for line in list.lines().filter(|l| !l.trim().is_empty()) {
        let (want, name) = line
            .split_once("  kit/")
            .unwrap_or_else(|| panic!("not a kit line: {line}"));
        assert!(!name.contains('/'), "a kit file in a folder: {line}");
        let bytes = std::fs::read(oracle.join("kit").join(name))
            .unwrap_or_else(|e| panic!("kit/{name}: {e}"));
        let got = format!("{:x}", Sha256::digest(&bytes));
        assert_eq!(
            got, want,
            "kit/{name} differs from its hash in kit.sha256; take the kit again, byte for byte"
        );
        listed.insert(name.to_owned());
    }
    let present: BTreeSet<String> = std::fs::read_dir(oracle.join("kit"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(present, listed, "kit/ and kit.sha256 name different files");
}
