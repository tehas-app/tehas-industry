//! `TestDir` makes a fresh directory and takes it, and all it holds, away
//! when it drops, on a panic too.

use testing::TestDir;

#[test]
fn a_test_dir_is_empty_and_gone_after_drop() {
    let dir = TestDir::new("industry-testing-test-dir");
    let path = dir.to_path_buf();
    assert!(path.is_dir());
    assert_eq!(std::fs::read_dir(&path).unwrap().count(), 0);
    std::fs::create_dir_all(dir.join("a/b")).unwrap();
    std::fs::write(dir.join("a/b/c"), "x").unwrap();
    drop(dir);
    assert!(!path.exists(), "{} is left", path.display());
}

#[test]
fn two_test_dirs_of_one_prefix_differ() {
    let a = TestDir::new("industry-testing-test-dir");
    let b = TestDir::new("industry-testing-test-dir");
    assert_ne!(a.path(), b.path());
}

#[test]
fn a_test_dir_goes_when_its_test_panics() {
    let (tx, rx) = std::sync::mpsc::channel();
    let r = std::thread::spawn(move || {
        let dir = TestDir::new("industry-testing-test-dir");
        tx.send(dir.to_path_buf()).unwrap();
        panic!("the test fails");
    })
    .join();
    assert!(r.is_err());
    let path = rx.recv().unwrap();
    assert!(!path.exists(), "{} is left", path.display());
}
