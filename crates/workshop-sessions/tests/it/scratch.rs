use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use testing::TestDir;
use workshop_sessions::{Reading, TMP_WARN, Watch};

fn dir() -> TestDir {
    TestDir::new("workshop-scratch")
}

#[test]
fn a_sessions_scratch_is_under_the_state_directory() {
    let state = PathBuf::from("/var/lib/industry-workshop");
    assert_eq!(
        workshop_sessions::dir(&state, "tehas"),
        PathBuf::from("/var/lib/industry-workshop/tmp/tehas")
    );
}

#[test]
fn empty_removes_everything_keeps_the_directory_and_says_how_much() {
    let d = dir();
    let s = d.path().join("tmp/tehas");
    workshop_sessions::make(&s).unwrap();
    std::fs::create_dir_all(s.join("clone/.git")).unwrap();
    std::fs::write(s.join("clone/.git/pack"), vec![1u8; 100_000]).unwrap();
    std::fs::write(s.join("dump.json"), "{}").unwrap();
    let held = workshop_sessions::empty(&s).unwrap();
    assert!(held >= 100_000, "{held}");
    assert!(s.is_dir());
    assert_eq!(std::fs::read_dir(&s).unwrap().count(), 0);
    assert_eq!(workshop_sessions::empty(&s).unwrap(), 0);
}

#[test]
fn empty_of_a_missing_directory_held_nothing() {
    let d = dir();
    assert_eq!(workshop_sessions::empty(&d.path().join("none")).unwrap(), 0);
}

#[test]
fn empty_removes_a_link_and_not_what_it_names() {
    let d = dir();
    let outside = d.path().join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("kept"), "kept").unwrap();
    let s = d.path().join("tmp/tehas");
    workshop_sessions::make(&s).unwrap();
    std::os::unix::fs::symlink(&outside, s.join("link")).unwrap();
    workshop_sessions::empty(&s).unwrap();
    assert!(!s.join("link").exists());
    assert!(outside.join("kept").is_file());
}

#[test]
fn clear_stale_removes_only_the_scratch_of_factories_not_running() {
    let d = dir();
    let root = d.path().join("tmp");
    for f in ["tehas", "gone"] {
        workshop_sessions::make(&root.join(f)).unwrap();
        std::fs::write(root.join(f).join("file"), "x").unwrap();
    }
    std::fs::write(root.join("loose"), "x").unwrap();
    let removed = workshop_sessions::clear_stale(&root, &["tehas".to_owned()]);
    assert_eq!(removed.len(), 2, "{removed:?}");
    assert!(removed.iter().all(Result::is_ok), "{removed:?}");
    assert!(root.join("tehas/file").is_file());
    assert!(!root.join("gone").exists());
    assert!(!root.join("loose").exists());
}

#[test]
fn clear_stale_of_no_root_does_nothing() {
    let d = dir();
    assert!(workshop_sessions::clear_stale(&d.path().join("none"), &[]).is_empty());
}

#[test]
fn size_counts_what_the_files_take() {
    let d = dir();
    std::fs::create_dir_all(d.path().join("a/b")).unwrap();
    std::fs::write(d.path().join("a/b/f"), vec![1u8; 50_000]).unwrap();
    assert!(workshop_sessions::size(d.path()) >= 50_000);
    assert_eq!(workshop_sessions::size(&d.path().join("none")), 0);
}

/// A reading gives both sizes, and none at all once it is told to stop: a
/// half figure would read as a `/tmp` that shrank.
#[test]
fn a_reading_told_to_stop_gives_no_figure() {
    let d = dir();
    let (tmp, root) = (d.path().join("tmp"), d.path().join("root"));
    for (at, bytes) in [(&tmp, 50_000), (&root, 90_000)] {
        std::fs::create_dir_all(at).unwrap();
        std::fs::write(at.join("f"), vec![1u8; bytes]).unwrap();
    }
    let r = Reading::take(&tmp, &root, &AtomicBool::new(false)).unwrap();
    assert!(r.tmp >= 50_000 && r.scratch >= 90_000, "{r:?}");
    assert_eq!(Reading::take(&tmp, &root, &AtomicBool::new(true)), None);
}

fn reading(tmp: u64) -> Reading {
    Reading {
        tmp,
        scratch: 2_500_000_000,
    }
}

#[test]
fn the_watch_says_once_when_tmp_passes_the_line_and_once_when_it_is_back() {
    let mut w = Watch::default();
    assert_eq!(w.on(reading(TMP_WARN - 1)), None);
    let over = w.on(reading(3_400_000_000)).unwrap();
    assert!(over.contains("3.4 GB"), "{over}");
    assert!(over.contains("2.5 GB"), "{over}");
    assert!(over.contains("memory"), "{over}");
    assert_eq!(w.on(reading(3_500_000_000)), None);
    let back = w.on(reading(191_000_000)).unwrap();
    assert!(back.contains("191 MB"), "{back}");
    assert_eq!(w.on(reading(191_000_000)), None);
}

#[test]
fn human_sizes() {
    assert_eq!(workshop_sessions::human(0), "0 MB");
    assert_eq!(workshop_sessions::human(1), "1 MB");
    assert_eq!(workshop_sessions::human(320_000_000), "320 MB");
    assert_eq!(workshop_sessions::human(2_549_000_000), "2.5 GB");
}
