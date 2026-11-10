//! `write_atomic` replaces a file whole, at the mode asked for, and leaves no
//! staging file behind whether it works or not.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use settings::write_atomic;

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "settings-atomic-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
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
    let path = d.0.join("state.json");
    write_atomic(&path, b"first, and longer", 0o600).unwrap();
    write_atomic(&path, b"second", 0o600).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "second");
    assert_eq!(names(&d.0), ["state.json"]);
}

#[test]
fn the_file_gets_the_mode_asked_for() {
    let d = dir();
    let path = d.0.join("secret");
    write_atomic(&path, b"x", 0o600).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_name_already_taken_is_not_written_through() {
    let d = dir();
    let path = d.0.join("state.json");
    // A leftover under the first staging name this process picks is left
    // alone, and the write goes on under another.
    let planted =
        d.0.join(format!(".state.json.tmp.{}.0", std::process::id()));
    std::fs::write(&planted, "not mine").unwrap();
    write_atomic(&path, b"mine", 0o600).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
    assert_eq!(std::fs::read_to_string(&planted).unwrap(), "not mine");
}

#[test]
fn concurrent_writers_never_leave_a_torn_file() {
    let d = dir();
    let path = d.0.join("shared");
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
    assert_eq!(names(&d.0), ["shared"]);
}

#[test]
fn a_write_that_fails_says_so_and_leaves_the_last_file() {
    let d = dir();
    let path = d.0.join("state.json");
    write_atomic(&path, b"last", 0o600).unwrap();
    std::fs::set_permissions(&d.0, std::fs::Permissions::from_mode(0o500)).unwrap();
    // A user who can write anyway (root) cannot see this fail.
    if std::fs::write(d.0.join("probe"), "").is_ok() {
        return;
    }
    assert!(write_atomic(&path, b"next", 0o600).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "last");
    assert_eq!(names(&d.0), ["state.json"]);
}

#[test]
fn a_rename_that_fails_removes_its_staging_file() {
    let d = dir();
    // A directory where the file should be: the staging write works, the
    // rename does not.
    let path = d.0.join("state.json");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("inside"), "").unwrap();
    assert!(write_atomic(&path, b"next", 0o600).is_err());
    assert_eq!(names(&d.0), ["state.json"]);
}

#[test]
fn a_path_with_no_file_name_is_refused() {
    let e = write_atomic(Path::new("/"), b"x", 0o600).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
}
