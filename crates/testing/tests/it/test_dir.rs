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

/// A kept directory is there until its thread ends, past the helper that
/// made it, and goes then, on a panic too.
#[test]
fn a_kept_dir_goes_with_its_thread() {
    for fails in [false, true] {
        let (tx, rx) = std::sync::mpsc::channel();
        let r = std::thread::spawn(move || {
            let made = || {
                let dir = TestDir::new("industry-testing-kept-dir");
                let path = dir.to_path_buf();
                testing::keep(dir);
                path
            };
            let (a, b) = (made(), made());
            tx.send((a.is_dir() && b.is_dir(), a, b)).unwrap();
            assert!(!fails, "the test fails");
        })
        .join();
        assert_eq!(r.is_err(), fails);
        let (were, a, b) = rx.recv().unwrap();
        assert!(were, "a kept directory was gone before its thread");
        assert!(!a.exists() && !b.exists(), "{} is left", a.display());
    }
}

/// Somebody writes on in the directory while it goes, as a program does that hears of the
/// test's end a moment later.
#[test]
fn it_goes_though_somebody_still_writes_in_it() {
    let dir = TestDir::new("test-dir-written");
    let path = dir.path().to_owned();
    let (begun, begins) = std::sync::mpsc::channel();
    let writes = std::thread::spawn({
        let path = path.clone();
        move || {
            let mut n = 0;
            let mut write = || {
                // Fails once the directory is gone, which nobody makes anew.
                let _ = std::fs::write(path.join(n.to_string()), "");
                n += 1;
            };
            (0..500).for_each(|_| write());
            begun.send(()).unwrap();
            // Counted from here, so a slow disk cannot use it up before. It ends before the
            // removal gives up, for one that never ends can keep the directory for good.
            let until = std::time::Instant::now() + std::time::Duration::from_millis(200);
            while std::time::Instant::now() < until {
                write();
            }
        }
    });
    begins.recv().unwrap();
    drop(dir);
    writes.join().unwrap();
    assert!(!path.exists(), "{}", path.display());
}
