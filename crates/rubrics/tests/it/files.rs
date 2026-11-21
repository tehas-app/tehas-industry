//! The rubric files in the repository, loaded as the engineer loads them,
//! so the gate fails on a malformed one.

use std::path::{Path, PathBuf};

use rubrics::{RubricSet, SHAPES, is_rubric_file, parse_traits};
use testing::{TestDir, read_files};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A rubric directory read as a caller reads it, then handed to the set.
fn load_dir(dir: &Path) -> Result<RubricSet, rubrics::Error> {
    let files = read_files(dir, is_rubric_file).map_err(|e| rubrics::Error {
        file: e.file,
        reason: e.reason,
    })?;
    RubricSet::from_files(files)
}

fn rubric_dir() -> PathBuf {
    repo().join("skills/industrial-engineer/rubrics")
}

#[test]
fn every_rubric_in_the_repository_loads() {
    let set = load_dir(&rubric_dir()).unwrap_or_else(|e| panic!("{e}"));
    let got: Vec<(&str, &str, f64)> = set
        .rubrics()
        .iter()
        .map(|(f, r)| (f.as_str(), r.name.as_str(), r.pass))
        .collect();
    assert_eq!(
        got,
        [
            ("efficiency.md", "Efficiency", 0.8),
            ("redundant-tests.md", "Redundant tests", 0.8),
            ("verbosity.md", "Verbosity", 1.0),
        ]
    );
    let all = set
        .select(&parse_traits("lang=rust ui=no").unwrap())
        .unwrap();
    assert_eq!(all.len(), 3);
}

#[test]
fn adapted_rubrics_keep_the_licence_notice() {
    let dir = rubric_dir();
    let licence = std::fs::read_to_string(dir.join("LICENSE.warp")).unwrap();
    assert!(licence.starts_with("MIT License"), "{licence}");
    let notice = licence
        .lines()
        .find(|l| l.starts_with("Copyright (c)"))
        .unwrap();
    for file in ["efficiency.md", "verbosity.md"] {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        assert!(text.contains(notice), "{file} lacks {notice:?}");
        assert!(
            text.contains("LICENSE.warp"),
            "{file} does not point at the licence"
        );
    }
}

#[test]
fn a_malformed_rubric_refuses_the_set() {
    let dir = TestDir::new("rubrics-bad");
    for e in std::fs::read_dir(rubric_dir()).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), dir.join(e.file_name())).unwrap();
    }
    assert!(load_dir(&dir).is_ok());
    let text = std::fs::read_to_string(dir.join("verbosity.md")).unwrap();
    std::fs::write(
        dir.join("verbosity.md"),
        text.replace("pass: 1", "pass: 0.5"),
    )
    .unwrap();
    let e = load_dir(&dir).unwrap_err();
    assert_eq!(e.file.as_deref(), Some("verbosity.md"), "{e}");
    assert_eq!(
        e.to_string(),
        "verbosity.md: pass 0.5 is not the score of any label"
    );
}

#[test]
fn a_rubric_that_cannot_be_read_is_named() {
    let dir = TestDir::new("rubrics-unreadable");
    for e in std::fs::read_dir(rubric_dir()).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), dir.join(e.file_name())).unwrap();
    }
    // Not UTF-8, so the read fails the same way on any host and as any user.
    std::fs::write(dir.join("broken.md"), [0xff, 0xfe, 0x00]).unwrap();
    let e = load_dir(&dir).unwrap_err();
    assert_eq!(e.file.as_deref(), Some("broken.md"), "{e}");
    assert!(e.to_string().starts_with("broken.md: cannot read: "), "{e}");
}

#[test]
fn a_directory_without_rubrics_is_refused() {
    let dir = TestDir::new("rubrics-empty");
    std::fs::write(dir.join("README.md"), "# Not a rubric\n").unwrap();
    assert!(load_dir(&dir).is_err());
    assert!(load_dir(&dir.join("missing")).is_err());
}

#[test]
fn the_shapes_match_the_millwright_scripts() {
    let env = std::fs::read_to_string(repo().join("skills/millwright/scripts/mw-env.sh")).unwrap();
    let line = env
        .lines()
        .find_map(|l| l.strip_prefix("mw_trait_shapes=\""))
        .and_then(|l| l.strip_suffix('"'))
        .expect("mw_trait_shapes in mw-env.sh");
    assert_eq!(line.split(' ').collect::<Vec<_>>(), SHAPES);
}
