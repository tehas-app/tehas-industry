//! Where industry-patrol finds `industry.toml` when no `--settings` is
//! given: the folder `workshop create` wrote, else the clone's top.

use std::path::PathBuf;

use patrol::{SETTINGS, default_settings};
use testing::TestDir;

#[test]
fn the_folder_workshop_create_wrote_is_used() {
    let d = TestDir::new("patrol-settings-dir");
    let file = d.join("settings-dir");
    std::fs::write(&file, "/var/lib/industry-workshop/settings/industry\n").unwrap();
    assert_eq!(
        default_settings(&file),
        PathBuf::from("/var/lib/industry-workshop/settings/industry")
    );
}

#[test]
fn without_the_file_the_clone_is_used() {
    let d = TestDir::new("patrol-settings-dir");
    assert_eq!(
        default_settings(&d.join("settings-dir")),
        PathBuf::from(SETTINGS)
    );
}

#[test]
fn a_file_that_names_no_absolute_path_is_not_used() {
    let d = TestDir::new("patrol-settings-dir");
    let file = d.join("settings-dir");
    for text in ["", "\n", "settings/industry\n", "  \n/elsewhere\n"] {
        std::fs::write(&file, text).unwrap();
        assert_eq!(default_settings(&file), PathBuf::from(SETTINGS), "{text:?}");
    }
}
