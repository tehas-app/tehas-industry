//! `industry upgrade`'s rewrite of a 1.0.x tree to the 2.0 form, on the
//! cleaned fixtures in tests/fixtures/rewrite: each case is a file before,
//! the file after and the changes said, one a line.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rewrite")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn each_fixture_gives_its_2_0_text_and_its_changes() {
    let mut cases: Vec<_> = std::fs::read_dir(fixtures())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    cases.sort();
    assert!(cases.len() >= 9, "{cases:#?}");
    for case in cases {
        let name = case.file_name().unwrap().to_string_lossy().into_owned();
        let rewrite = if name.starts_with("industry-") {
            settings::rewrite_industry
        } else if name.starts_with("factory-") {
            settings::rewrite_factory
        } else {
            panic!("{name}: a case is industry-* or factory-*");
        };
        let before = read(&case.join("before.toml"));
        let (text, changes) = rewrite(&before).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(text, read(&case.join("after.toml")), "{name}");
        let want: Vec<String> = read(&case.join("changes.txt"))
            .lines()
            .map(str::to_owned)
            .collect();
        assert_eq!(changes, want, "{name}");
        // The 2.0 form is a fixed point.
        let (again, more) = rewrite(&text).unwrap();
        assert_eq!((again.as_str(), more.len()), (text.as_str(), 0), "{name}");
    }
}

#[test]
fn a_file_that_is_not_toml_is_refused() {
    assert!(settings::rewrite_industry("[disk\npause_above = 1\n").is_err());
    assert!(settings::rewrite_factory("tag = \n").is_err());
}

/// A loadable 1.0.x tree holding every key the rewrite takes out.
fn old_tree() -> testing::TestDir {
    let dir = testing::TestDir::new("settings-rewrite");
    let write = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "industry.toml",
        "[github]\napp_id = 1\n\n[backend]\nkind = \"incus\"\nuser = \"tehas\"\n\n\
         [pool.main]\nceiling = 1\n\n[size.small]\ncpus = 2\nmemory_gib = 4\nconcurrency = 1\n\n\
         [disk]\npause_above = 92\npause_undo = 87\n",
    );
    write(
        "factories/acme-web/factory.toml",
        "tag = \"v1.0.0\"\npool = \"main\"\nsize = \"small\"\n\n[workshop]\nretract_links = false\n",
    );
    write(
        "factories/acme-web/instance.env",
        "TEHAS_REPO=acme/web\nTEHAS_CONTROL_ISSUE=1\nTEHAS_ALLOWED_LABELERS=\"alice\"\n",
    );
    write(
        "factories/acme-web/models.json",
        r#"{"providers":{"local":{"baseUrl":"https://models.example.org/v1","apiKey":"$TEHAS_MODEL_KEY_MAIN"}}}"#,
    );
    dir
}

#[test]
fn a_rewritten_tree_loads_and_says_nothing_of_the_old_keys() {
    let dir = old_tree();
    let before = settings::load(&dir).unwrap();
    assert!(before.notes.iter().any(|n| n.contains("pause_above")));
    assert!(!before.retract_links("acme-web"));
    let factory = dir.join("factories/acme-web/factory.toml");
    std::fs::set_permissions(&factory, std::fs::Permissions::from_mode(0o640)).unwrap();

    let rewrite = settings::rewrite(&dir).unwrap();
    assert_eq!(rewrite.factories(), ["acme-web".to_owned()]);
    let said: Vec<String> = rewrite.changes.iter().map(ToString::to_string).collect();
    assert_eq!(said.len(), 3, "{said:#?}");
    assert!(said[0].starts_with("industry.toml: [disk] pause_above dropped"));
    assert!(said[1].starts_with("industry.toml: [disk] pause_undo dropped"));
    assert!(
        said[2].starts_with(
            "factories/acme-web/factory.toml: [workshop] retract_links = false dropped"
        )
    );
    rewrite.write().unwrap();

    let after = settings::load(&dir).unwrap();
    assert!(
        after.notes.iter().all(|n| !n.contains("pause_")),
        "{:#?}",
        after.notes
    );
    assert!(after.retract_links("acme-web"));
    let mode = std::fs::metadata(&factory).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o640, "the mode is kept");
    assert!(settings::rewrite(&dir).unwrap().changes.is_empty());
}

#[test]
fn a_tree_that_loads_as_it_is_is_left_as_it_is() {
    let dir = old_tree();
    let text = "tag = \"v1.0.0\"\npool = \"main\"\nsize = \"small\"\n";
    std::fs::write(dir.join("factories/acme-web/factory.toml"), text).unwrap();
    let industry = read(&dir.join("industry.toml"))
        .replace("\n[disk]\npause_above = 92\npause_undo = 87\n", "");
    std::fs::write(dir.join("industry.toml"), &industry).unwrap();
    let rewrite = settings::rewrite(&dir).unwrap();
    assert!(rewrite.changes.is_empty(), "{:#?}", rewrite.changes);
    rewrite.write().unwrap();
    assert_eq!(read(&dir.join("industry.toml")), industry);
    assert_eq!(read(&dir.join("factories/acme-web/factory.toml")), text);
}

#[test]
fn a_file_it_cannot_read_stops_it_with_the_reason() {
    let dir = old_tree();
    let industry = read(&dir.join("industry.toml"));
    std::fs::remove_file(dir.join("factories/acme-web/factory.toml")).unwrap();
    let e = settings::rewrite(&dir).unwrap_err();
    assert!(e.starts_with("factories/acme-web/factory.toml: "), "{e}");
    // Nothing was written before it stopped.
    assert_eq!(read(&dir.join("industry.toml")), industry);

    let dir = old_tree();
    std::fs::remove_file(dir.join("industry.toml")).unwrap();
    std::fs::create_dir(dir.join("industry.toml")).unwrap();
    let e = settings::rewrite(&dir).unwrap_err();
    assert!(e.starts_with("industry.toml: "), "{e}");

    let dir = old_tree();
    std::fs::write(dir.join("factories/acme-web/factory.toml"), "tag = [\n").unwrap();
    let e = settings::rewrite(&dir).unwrap_err();
    assert!(e.starts_with("factories/acme-web/factory.toml: "), "{e}");
}

#[test]
fn the_cycle_token_is_the_one_secret_to_unset() {
    assert_eq!(
        settings::unused_secrets("A=1\nGH_CYCLE_TOKEN=old\nB=2\n"),
        ["GH_CYCLE_TOKEN"]
    );
    assert_eq!(
        settings::unused_secrets("export GH_CYCLE_TOKEN='old'\n"),
        ["GH_CYCLE_TOKEN"]
    );
    assert!(settings::unused_secrets("# GH_CYCLE_TOKEN=old\nGH_TOKEN_X=1\n").is_empty());
    assert!(settings::unused_secret_why("GH_CYCLE_TOKEN").starts_with("GH_CYCLE_TOKEN unset: "));
}
