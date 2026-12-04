//! Loading the settings as root (`provision::layout::load_settings`). The host is
//! in a folder of the test's, whose owner stands in for root: a test cannot
//! be root, and the load takes the owner of the host's folder as root.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use provision::layout::Layout;
use provision::layout::{load_settings as load, load_settings_each as load_each};

/// A host under a folder of the test's, its settings checkout a copy of
/// `example/`.
fn host() -> (testing::TestDir, Layout, PathBuf) {
    let root = testing::TestDir::new("industry-root-settings");
    let l = Layout::under(&root);
    let repo = l.settings();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example"),
        &repo,
    );
    (root, l, repo)
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let at = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy(&e.path(), &at);
        } else {
            std::fs::copy(e.path(), &at).unwrap();
        }
    }
}

/// What root's folder holds: none of the copies is left once each load
/// is done with.
fn left(l: &Layout) -> Vec<std::ffi::OsString> {
    std::fs::read_dir(l.upgrade())
        .map(|it| it.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default()
}

#[test]
fn root_loads_the_settings_from_a_copy_of_its_own_kept_while_they_are() {
    let (_root, l, repo) = host();
    let loaded = load(&l, &repo).unwrap_or_else(|p| panic!("{p}"));
    let dir = loaded.dir().to_owned();
    assert_eq!(loaded.checkout(), repo);
    assert!(dir.starts_with(l.upgrade()), "{}", dir.display());
    assert!(dir.join("industry.toml").is_file());
    // What a command reads of a factory's folder afterwards is the copy's.
    assert!(!loaded.settings.factories.is_empty());
    for f in loaded.settings.factories.values() {
        assert!(f.dir.starts_with(&dir), "{}", f.dir.display());
    }
    let mode = std::fs::metadata(l.upgrade()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "root's alone");
    // Two loads at once have a copy each.
    let again = load_each(&l, &repo).unwrap_or_else(|p| panic!("{p}"));
    assert_ne!(again.dir(), dir);
    drop(again);
    drop(loaded);
    assert!(!dir.exists(), "the copy goes with the settings");
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}

#[test]
fn a_link_in_the_checkout_is_refused_and_no_copy_is_left() {
    let (root, l, repo) = host();
    let outside = root.join("elsewhere.toml");
    std::fs::rename(repo.join("industry.toml"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, repo.join("industry.toml")).unwrap();
    for e in [
        load(&l, &repo).unwrap_err(),
        load_each(&l, &repo).unwrap_err(),
    ] {
        let e = e.to_string();
        assert!(
            e.contains("cannot copy the settings: industry.toml is a symbolic link"),
            "{e}"
        );
    }
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}

#[test]
fn a_link_to_a_folder_in_place_of_a_factory_is_refused() {
    let (root, l, repo) = host();
    let factories = repo.join("factories");
    let name = std::fs::read_dir(&factories)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name();
    let outside = root.join("elsewhere");
    std::fs::rename(factories.join(&name), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, factories.join(&name)).unwrap();
    let e = load(&l, &repo).unwrap_err().to_string();
    assert!(e.contains("is a symbolic link"), "{e}");
    assert!(e.contains(&*name.to_string_lossy()), "{e}");
    assert!(left(&l).is_empty(), "{:?}", left(&l));
}

#[test]
fn the_checkout_itself_as_a_link_is_refused() {
    let (root, l, repo) = host();
    let outside = root.join("elsewhere");
    std::fs::rename(&repo, &outside).unwrap();
    std::os::unix::fs::symlink(&outside, &repo).unwrap();
    let e = load(&l, &repo).unwrap_err().to_string();
    assert!(e.contains("is a symbolic link"), "{e}");
}

/// Another user than root loads the checkout itself: it reads nothing
/// there its user could not. On the host, `/` is root's, and the tests are
/// not root.
#[test]
fn another_user_loads_the_checkout_itself() {
    let (root, _, repo) = host();
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    if provision::layout::effective_uid(&status) == Some(0) {
        eprintln!("run as root: nothing to show");
        return;
    }
    let outside = root.join("elsewhere.toml");
    std::fs::rename(repo.join("industry.toml"), &outside).unwrap();
    std::os::unix::fs::symlink(&outside, repo.join("industry.toml")).unwrap();
    let loaded = load(&Layout::system(), &repo).unwrap_or_else(|p| panic!("{p}"));
    assert_eq!(loaded.dir(), repo);
}
