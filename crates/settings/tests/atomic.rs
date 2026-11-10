//! `write_atomic` replaces a file whole, at the mode asked for, and leaves no
//! staging file behind whether it works or not.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use settings::write_atomic;
use testing::TestDir;

fn dir() -> TestDir {
    TestDir::new("settings-atomic")
}

fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn a_write_replaces_the_file_and_leaves_no_temporary() {
    let d = dir();
    let path = d.join("state.json");
    write_atomic(&path, b"first, and longer", 0o600).unwrap();
    write_atomic(&path, b"second", 0o600).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
    assert_eq!(names(&d), ["state.json"]);
}

#[test]
fn the_file_gets_the_mode_asked_for() {
    let d = dir();
    let path = d.join("secret");
    write_atomic(&path, b"x", 0o600).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_name_already_taken_is_not_written_through() {
    let d = dir();
    let path = d.join("state.json");
    // A leftover under the first staging name this process picks is left
    // alone, and the write goes on under another.
    let planted =
        d.join(format!(".state.json.tmp.{}.0", std::process::id()));
    std::fs::write(&planted, "not mine").unwrap();
    write_atomic(&path, b"mine", 0o600).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
    assert_eq!(std::fs::read_to_string(&planted).unwrap(), "not mine");
}

#[test]
fn concurrent_writers_never_leave_a_torn_file() {
    let d = dir();
    let path = d.join("shared");
    let a = "a".repeat(64 * 1024);
    let b = "b".repeat(64 * 1024);
    std::thread::scope(|s| {
        for text in [&a, &b] {
            let path = &path;
            s.spawn(move || {
                for _ in 0..50 {
                    write_atomic(path, text.as_bytes(), 0o600).unwrap();
                }
            });
        }
    });
    let left = std::fs::read_to_string(&path).unwrap();
    assert!(left == a || left == b, "a torn file");
    assert_eq!(names(&d), ["shared"]);
}

#[test]
fn a_write_that_fails_says_so_and_leaves_the_last_file() {
    let d = dir();
    let path = d.join("state.json");
    write_atomic(&path, b"last", 0o600).unwrap();
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o500)).unwrap();
    // A user who can write anyway (root) cannot see this fail.
    let probe = std::fs::write(d.join("probe"), "");
    let result = write_atomic(&path, b"next", 0o600);
    // Writable again, so the directory can go however the test ends.
    std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700)).unwrap();
    if probe.is_ok() {
        return;
    }
    assert!(result.is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "last");
    assert_eq!(names(&d), ["state.json"]);
}

#[test]
fn a_rename_that_fails_removes_its_staging_file() {
    let d = dir();
    // A directory where the file should be: the staging write works, the
    // rename does not.
    let path = d.join("state.json");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("inside"), "").unwrap();
    assert!(write_atomic(&path, b"next", 0o600).is_err());
    assert_eq!(names(&d), ["state.json"]);
}

#[test]
fn a_path_with_no_file_name_is_refused() {
    let e = write_atomic(Path::new("/"), b"x", 0o600).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
}
