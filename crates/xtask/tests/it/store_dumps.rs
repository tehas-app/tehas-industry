//! `cargo xtask store-dumps`: the dumps of what v1.0.0 left on disk. Making
//! them builds the tag's code, so the gate does not run it; these hold the
//! committed fixtures to what it writes around sqlite3's dump.

use xtask::root;
use xtask::store_dumps::{DUMPS, PROGRAMS, fixture_text};

#[test]
fn every_fixture_starts_as_store_dumps_writes_it() {
    for d in &DUMPS {
        let have = std::fs::read_to_string(root().join(d.fixture)).unwrap();
        let start = fixture_text(d.header, "", 0);
        assert!(have.starts_with(&start), "{}", d.fixture);
        assert!(
            have[start.len()..].starts_with("PRAGMA foreign_keys=OFF;\nBEGIN TRANSACTION;\n"),
            "{}: sqlite3's dump follows the header",
            d.fixture
        );
    }
}

#[test]
fn the_user_version_follows_the_dump_only_when_it_is_not_0() {
    assert_eq!(fixture_text("-- h\n", "D\n", 0).lines().last(), Some("D"));
    assert!(fixture_text("-- h\n", "D\n", 4).ends_with("D\nPRAGMA user_version=4;\n"));
}

#[test]
fn every_program_is_a_unique_example() {
    let mut names: Vec<&str> = PROGRAMS.iter().map(|p| p.example).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), PROGRAMS.len());
    for p in &PROGRAMS {
        assert!(p.source.contains("fn main()"), "{}", p.example);
    }
}
