use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

use workshop::scratch::{self, Reading, TMP_WARN, Watch};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir() -> Dir {
    static N: AtomicU32 = AtomicU32::new(0);
    let d = std::env::temp_dir().join(format!(
        "workshop-scratch-{}-{}",
        process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

#[test]
fn a_sessions_scratch_is_under_the_state_directory() {
    let state = PathBuf::from("/var/lib/industry-workshop");
    assert_eq!(
        scratch::dir(&state, "tehas"),
        PathBuf::from("/var/lib/industry-workshop/tmp/tehas")
    );
}

#[test]
fn empty_removes_everything_keeps_the_directory_and_says_how_much() {
    let d = dir();
    let s = d.0.join("tmp/tehas");
    scratch::make(&s).unwrap();
    std::fs::create_dir_all(s.join("clone/.git")).unwrap();
    std::fs::write(s.join("clone/.git/pack"), vec![1u8; 100_000]).unwrap();
    std::fs::write(s.join("dump.json"), "{}").unwrap();
    let held = scratch::empty(&s).unwrap();
    assert!(held >= 100_000, "{held}");
    assert!(s.is_dir());
    assert_eq!(std::fs::read_dir(&s).unwrap().count(), 0);
    assert_eq!(scratch::empty(&s).unwrap(), 0);
}

#[test]
fn empty_of_a_missing_directory_held_nothing() {
    let d = dir();
    assert_eq!(scratch::empty(&d.0.join("none")).unwrap(), 0);
}

#[test]
fn empty_removes_a_link_and_not_what_it_names() {
    let d = dir();
    let outside = d.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("kept"), "kept").unwrap();
    let s = d.0.join("tmp/tehas");
    scratch::make(&s).unwrap();
    std::os::unix::fs::symlink(&outside, s.join("link")).unwrap();
    scratch::empty(&s).unwrap();
    assert!(!s.join("link").exists());
    assert!(outside.join("kept").is_file());
}

#[test]
fn clear_stale_removes_only_the_scratch_of_factories_not_running() {
    let d = dir();
    let root = d.0.join("tmp");
    for f in ["tehas", "gone"] {
        scratch::make(&root.join(f)).unwrap();
        std::fs::write(root.join(f).join("file"), "x").unwrap();
    }
    std::fs::write(root.join("loose"), "x").unwrap();
    let removed = scratch::clear_stale(&root, &["tehas".to_owned()]);
    assert_eq!(removed.len(), 2, "{removed:?}");
    assert!(removed.iter().all(Result::is_ok), "{removed:?}");
    assert!(root.join("tehas/file").is_file());
    assert!(!root.join("gone").exists());
    assert!(!root.join("loose").exists());
}

#[test]
fn clear_stale_of_no_root_does_nothing() {
    let d = dir();
    assert!(scratch::clear_stale(&d.0.join("none"), &[]).is_empty());
}

#[test]
fn size_counts_what_the_files_take() {
    let d = dir();
    std::fs::create_dir_all(d.0.join("a/b")).unwrap();
    std::fs::write(d.0.join("a/b/f"), vec![1u8; 50_000]).unwrap();
    assert!(scratch::size(&d.0) >= 50_000);
    assert_eq!(scratch::size(&d.0.join("none")), 0);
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
    assert_eq!(scratch::human(0), "0 MB");
    assert_eq!(scratch::human(1), "1 MB");
    assert_eq!(scratch::human(320_000_000), "320 MB");
    assert_eq!(scratch::human(2_549_000_000), "2.5 GB");
}
