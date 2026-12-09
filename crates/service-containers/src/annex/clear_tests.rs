//! [`clear_kept`]: only a missing releases folder is nothing kept. A
//! folder that cannot be read is a failure that refuses the run, as its
//! doc says, and so is a link at either level: the kept folders are root's
//! alone, this runs as root, and nothing is ever deleted through a link.
//! A plain file under the releases folder is no kept release: it holds no
//! set, is skipped, and stops no run (#2527 A2).

use settings::view::annex::OBEYA;

use super::{VIEW, VIEW_NEW, clear_kept, releases, vouch};
use provision::layout::Layout;

/// A host under a folder of the test's, with Obeya's releases folder under
/// `var/lib` of it, as [`Layout`] draws a host.
fn host(name: &str) -> (testing::TestDir, Layout) {
    let dir = testing::TestDir::new(name);
    let l = Layout::under(&dir);
    (dir, l)
}

/// Nothing kept yet: a missing releases folder is nothing to clear, and no
/// failure.
#[test]
fn a_missing_releases_folder_is_nothing_kept() {
    let (_dir, l) = host("industry-annex-clear-missing");
    clear_kept(&l, &OBEYA).expect("a missing releases folder refused the run");
}

/// A file where the releases folder should be is a folder that cannot be
/// read: a failure, not nothing kept, as the doc of [`clear_kept`] says.
#[test]
fn a_file_where_the_folder_should_be_is_a_failure() {
    let (_dir, l) = host("industry-annex-clear-file");
    let at = releases(&l, &OBEYA);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(&at, "not a folder").unwrap();
    let e = clear_kept(&l, &OBEYA).expect_err("a file where the folder should be passed");
    assert!(e.contains(&at.display().to_string()), "{e}");
}

/// The releases folder is a link: refused, and nothing of what it points
/// at is deleted (#2527 A2).
#[test]
fn a_link_for_the_releases_folder_is_refused() {
    let (_dir, l) = host("industry-annex-clear-folder-link");
    let at = releases(&l, &OBEYA);
    let target = _dir.join("elsewhere");
    std::fs::create_dir_all(target.join("v1.1.0-beta.1")).unwrap();
    let kept = target.join("v1.1.0-beta.1").join(vouch::VOUCHED);
    std::fs::write(&kept, "{}").unwrap();
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&target, &at).unwrap();
    let e = clear_kept(&l, &OBEYA).expect_err("a link for the releases folder passed");
    assert!(e.contains("link"), "{e}");
    assert!(kept.exists(), "a set behind the link was deleted as root");
}

/// A per-tag entry under the releases folder is a link: refused, and its
/// set behind the link stands: nothing is deleted through it (#2527 A2,
/// the same class at the second level, where the old clear stopped).
#[test]
fn a_link_for_a_kept_tag_is_refused() {
    let (_dir, l) = host("industry-annex-clear-tag-link");
    let at = releases(&l, &OBEYA);
    std::fs::create_dir_all(&at).unwrap();
    let target = _dir.join("elsewhere");
    std::fs::create_dir_all(&target).unwrap();
    let kept = target.join(vouch::VOUCHED);
    std::fs::write(&kept, "{}").unwrap();
    std::os::unix::fs::symlink(&target, at.join("v1.0.0")).unwrap();
    let e = clear_kept(&l, &OBEYA).expect_err("a link for a kept tag passed");
    assert!(e.contains("link"), "{e}");
    assert!(kept.exists(), "a set behind the link was deleted as root");
}

/// The good path beside the refusals: real per-tag folders each lose their
/// kept set and nothing else of them goes.
#[test]
fn every_kept_set_of_a_real_host_goes() {
    let (_dir, l) = host("industry-annex-clear-kept");
    let at = releases(&l, &OBEYA);
    for tag in ["v1.0.0", "v1.1.0-beta.1"] {
        let kept = at.join(tag);
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join(vouch::VOUCHED), "{}").unwrap();
        std::fs::write(kept.join("tehas-obeya-v1.0.0-x86_64.tar.gz"), "kept").unwrap();
    }
    clear_kept(&l, &OBEYA).expect("a real host refused");
    for tag in ["v1.0.0", "v1.1.0-beta.1"] {
        let kept = at.join(tag);
        assert!(!kept.join(vouch::VOUCHED).exists(), "{tag} kept a set");
        assert!(
            kept.join("tehas-obeya-v1.0.0-x86_64.tar.gz").exists(),
            "{tag} lost more than the set"
        );
    }
}

/// The copy of the view files the apply keeps beside a kept release, the
/// one it pushes into the workshop's container, goes in the same clear as
/// the kept set, and its half-written neighbour too (#2528): a run that
/// is refused later keeps no copy to push.
#[test]
fn the_kept_view_copy_goes_with_the_kept_set() {
    let (_dir, l) = host("industry-annex-clear-view");
    let kept = releases(&l, &OBEYA).join("v1.1.0-beta.1");
    for folder in [VIEW, VIEW_NEW] {
        std::fs::create_dir_all(kept.join(folder).join(OBEYA.name)).unwrap();
        std::fs::write(
            kept.join(folder).join(OBEYA.name).join(vouch::VOUCHED),
            "{}",
        )
        .unwrap();
    }
    clear_kept(&l, &OBEYA).expect("a real host refused");
    assert!(!kept.join(VIEW).exists(), "the view copy stayed");
    assert!(
        !kept.join(VIEW_NEW).exists(),
        "the half-written copy stayed"
    );
}

/// A link stands in the releases folder where a kept tag should be, and
/// real kept folders beside it: the walk goes over the whole folder
/// before it refuses, so every real folder loses its set and the run is
/// refused at the link after the walk. Read_dir answers in no promised
/// order: the real folders are made on both sides of the link in creation
/// order, so where the listing follows creation (tmpfs, xfs) some are
/// reached after the link and the test fails without the walk; where it
/// follows a hash, it still holds that every set goes (#2527 A2).
#[test]
fn a_refused_link_still_clears_every_real_set() {
    let (_dir, l) = host("industry-annex-clear-link-and-real");
    let at = releases(&l, &OBEYA);
    std::fs::create_dir_all(&at).unwrap();
    let target = _dir.join("elsewhere");
    std::fs::create_dir_all(&target).unwrap();
    let kept = target.join(vouch::VOUCHED);
    std::fs::write(&kept, "{}").unwrap();
    // Real folders are made both before and after the link, so a listing
    // in creation order puts some of them after it.
    let tags: Vec<String> = (0..20).map(|i| format!("v1.0.{i}")).collect();
    for (i, tag) in tags.iter().enumerate() {
        if i == 10 {
            std::os::unix::fs::symlink(&target, at.join("a-link")).unwrap();
        }
        std::fs::create_dir_all(at.join(tag)).unwrap();
        std::fs::write(at.join(tag).join(vouch::VOUCHED), "{}").unwrap();
    }
    let e = clear_kept(&l, &OBEYA).expect_err("the link passed");
    assert!(e.contains("link"), "{e}");
    assert!(kept.exists(), "a set behind the link was deleted as root");
    let standing: Vec<&String> = tags
        .iter()
        .filter(|tag| at.join(tag).join(vouch::VOUCHED).exists())
        .collect();
    assert!(
        standing.is_empty(),
        "the run was refused at the link and {} real kept sets still stand: {standing:?}",
        standing.len(),
    );
}

/// A plain file beside the per-tag folders, a stray download left by
/// someone: it is no kept release folder and holds no set, so the clear
/// skips it and the run goes on; only a link refuses (#2527 A2).
#[test]
fn a_plain_file_in_the_releases_folder_holds_no_set() {
    let (_dir, l) = host("industry-annex-clear-plain-file");
    let at = releases(&l, &OBEYA);
    std::fs::create_dir_all(at.join("v1.0.0")).unwrap();
    std::fs::write(at.join("v1.0.0").join(vouch::VOUCHED), "{}").unwrap();
    std::fs::write(at.join("notes.txt"), "a plain file").unwrap();
    let got = clear_kept(&l, &OBEYA);
    assert!(
        got.is_ok(),
        "a plain file beside the kept tags refused every run: {got:?}"
    );
    assert!(
        !at.join("v1.0.0").join(vouch::VOUCHED).exists(),
        "the kept set stood"
    );
    assert!(
        at.join("notes.txt").exists(),
        "the clear took the stray file too"
    );
}
