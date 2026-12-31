//! An upgrade that was cut after its `industry` was in place: the same
//! command goes on, the doctor names what is left, and the adapter hosts
//! keep the program they run until the new one is here.

use std::path::Path;

use industry_host::upgrade::{run, unfinished};
use provision::layout::Layout;

use crate::common::Host;
use crate::host_upgrade::{
    host, nftables_ends, pinned_package, release_package_bytes, replay, signed, stand_host_files,
    stand_unpack, with_workshop_settings, work, work_of_roots,
};

/// The release whose upgrade was cut, and the one before it.
const TAG: &str = "v9.0.0";
const NEW: &str = "9.0.0";
const BEFORE: &str = "v1.2.3";

/// The bytes of each program of the release, as `release_members` has them.
const RELEASED: &str = "the release's program";

/// A host that ran [`BEFORE`] and whose upgrade to [`TAG`] was cut right
/// after the first program: the new `industry`, the other programs and the
/// skills of before, a kept copy of each, and the unpacked release.
fn cut() -> (testing::TestDir, Layout, Host) {
    let (d, l, h) = host();
    release_package_bytes(&h, TAG, &pinned_package(TAG));
    h.2.put("latest", format!("{TAG}\n").as_bytes());
    stand_host_files(&l);
    for p in industry_host::host_programs().unwrap() {
        let at = l.bin().join(p);
        std::fs::copy(&at, l.bin().join(format!("{p}.prev"))).unwrap();
    }
    let kept = format!("{}.prev", l.skills().display());
    std::fs::create_dir_all(format!("{kept}/millwright")).unwrap();
    std::fs::write(format!("{kept}/millwright/SKILL.md"), "old").unwrap();
    std::fs::write(l.bin().join("industry"), RELEASED).unwrap();
    stand_unpack(&l, TAG);
    let asked = format!("{}/industry.prev version", l.bin().display());
    h.answer(&asked, 0, &format!("{BEFORE}\n"));
    (d, l, h)
}

/// The upgrade by the program in place, which is [`TAG`]'s, and what it
/// said. The fake runs no `rm`, so the record goes here, where the run
/// clears it.
fn again(h: &Host, l: &Layout, wanted: Option<&str>, force: bool) -> (Result<(), String>, String) {
    let mut said = Vec::new();
    let done = run(h, l, NEW, wanted, force, signed, &mut |s| {
        if s.starts_with("download ") {
            std::fs::remove_dir_all(work(l).join("new")).unwrap();
            work_of_roots(l);
        }
        said.push(s.to_owned());
    });
    (done, said.join("\n"))
}

/// A kept file as a record names it.
fn stamp(m: &std::fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;
    format!("{}.{}.{}.{}", m.ino(), m.size(), m.ctime(), m.ctime_nsec())
}

/// The kept `industry` written once more, the same bytes in a new file.
fn kept_anew(l: &Layout) {
    std::fs::write(l.bin().join("the-copy"), "old").unwrap();
    std::fs::rename(l.bin().join("the-copy"), l.bin().join("industry.prev")).unwrap();
}

/// Where a run keeps what it has begun.
fn record(l: &Layout) -> std::path::PathBuf {
    l.upgrade().join("cut")
}

/// The run's command lines on the host's files, from the swap on.
fn played(h: &Host, l: &Layout) {
    let calls = h.calls.borrow().clone();
    let judged = |c: &String| c.contains("settings check");
    replay(l, &calls[calls.iter().position(judged).unwrap() + 1..]);
}

/// Each program of the host and its skill hold `text`.
fn every_program_is(l: &Layout, text: &str) {
    for p in industry_host::host_programs().unwrap() {
        assert_eq!(
            std::fs::read_to_string(l.bin().join(p)).unwrap(),
            text,
            "{p}"
        );
    }
}

fn skill(l: &Layout) -> String {
    std::fs::read_to_string(l.skills().join("millwright/SKILL.md")).unwrap()
}

#[test]
fn a_cut_upgrade_goes_on_with_the_same_command() {
    for wanted in [Some(TAG), None] {
        let (_d, l, h) = cut();
        let (done, said) = again(&h, &l, wanted, false);
        done.unwrap();
        assert!(
            said.contains("the upgrade to v9.0.0 did not finish"),
            "{said}"
        );
        assert!(said.contains("upgraded to v9.0.0"), "{said}");
        played(&h, &l);
        every_program_is(&l, RELEASED);
        assert_ne!(skill(&l), "old");
    }
}

/// The run that goes on asks for nftables too, before it replaces a program:
/// where it fails, the host is as cut as it was.
#[test]
fn a_cut_upgrade_that_goes_on_has_nftables_first() {
    for code in [100, 0] {
        let (_d, l, h) = cut();
        with_workshop_settings(&l);
        nftables_ends(&h, code);
        let (done, said) = again(&h, &l, Some(TAG), false);
        assert!(said.contains("going on with it"), "{said}");
        let placed = h
            .calls
            .borrow()
            .iter()
            .any(|c| c.starts_with("install -m 0755"));
        assert_eq!(placed, code == 0, "{:#?}", h.calls.borrow());
        assert_eq!(unfinished(&l, TAG).is_some(), code == 100);
        if code == 100 {
            let e = done.unwrap_err();
            assert!(
                e.contains("nftables") && e.contains("this run changed nothing"),
                "{e}"
            );
        }
    }
}

/// From a cut upgrade back to a release that does not read `public_text`:
/// the line is named before anything is fetched, as on a whole host.
#[test]
fn a_way_back_from_a_cut_upgrade_names_the_public_text_line_first() {
    let (_d, l, h) = cut();
    with_workshop_settings(&l);
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let with = text.replacen("\n[workshop]\n", "\n[workshop]\npublic_text = true\n", 1);
    std::fs::write(&toml, with).unwrap();
    release_package_bytes(&h, "v2.2.2", &pinned_package("v2.2.2"));
    let e = again(&h, &l, Some("v2.2.2"), true).0.unwrap_err();
    assert!(
        e.contains("take out the line public_text under [workshop]"),
        "{e}"
    );
    assert_eq!(h.2.asked(), Vec::<String>::new(), "nothing was downloaded");
    assert!(record(&l).exists() && unfinished(&l, TAG).is_some());
}

/// The copies kept before the cut are the only ones of the release before:
/// the run that goes on writes nothing over them, with `--force` or without,
/// and a check that fails puts that release back, whole and by its name.
#[test]
fn a_cut_upgrade_that_fails_its_check_puts_the_release_before_back() {
    for force in [false, true] {
        let (_d, l, h) = cut();
        h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
        let (done, said) = again(&h, &l, Some(TAG), force);
        let e = done.unwrap_err();
        assert!(e.contains("v1.2.3 is back in place"), "{e}");
        assert!(said.contains("putting v1.2.3 back"), "{said}");
        played(&h, &l);
        every_program_is(&l, "old");
        assert_eq!(skill(&l), "old");
    }
}

/// Cut later still, with the release's adapter folder in place: the folder
/// that stood before is the kept one, and it comes back.
#[test]
fn a_cut_upgrade_puts_the_adapter_folder_of_before_back() {
    for (stood, fails) in [(true, true), (true, false), (false, true), (false, false)] {
        let (_d, l, h) = cut();
        let at = industry_host::adapter::program_dir(&l, TAG);
        let aside = format!("{}.prev", at.display());
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("of-the-cut-run"), "new").unwrap();
        if stood {
            std::fs::create_dir_all(&aside).unwrap();
            std::fs::write(Path::new(&aside).join("the-old-one"), "old").unwrap();
        }
        if fails {
            h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
        }
        assert_eq!(again(&h, &l, Some(TAG), false).0.is_err(), fails);
        played(&h, &l);
        assert!(!at.join("of-the-cut-run").exists());
        assert_eq!(at.join("the-old-one").exists(), stood && fails);
        assert_eq!(at.exists(), stood || !fails);
        assert!(!Path::new(&aside).exists(), "the kept folder stays aside");
    }
}

/// Without a record of this very program, a host is asked for `--force` as
/// before, and nothing is downloaded: another build of the same version in
/// place, no unpacked release, a kept `industry` that gives no version, a
/// run that keeps a record and swapped nothing, and a record of another
/// `industry`, which a way back by an older release leaves.
#[test]
fn a_program_that_is_not_the_unpacked_one_needs_force() {
    type Other = fn(&Layout, &Host);
    let others: [(&str, Other); 5] = [
        ("another build", |l, _| {
            std::fs::write(l.bin().join("industry"), "a build of one's own").unwrap();
        }),
        ("no record", |l, _| {
            std::fs::remove_dir_all(work(l)).unwrap();
        }),
        ("nothing swapped", |l, _| {
            std::fs::write(work(l).join("records-its-swap"), "").unwrap();
        }),
        ("an old record", |l, _| {
            std::fs::remove_dir_all(work(l)).unwrap();
            let kept = std::fs::metadata(l.bin().join("industry.prev")).unwrap();
            let (sum, kept) = ("0".repeat(64), stamp(&kept));
            std::fs::write(record(l), format!("v9.0.0 1.2.3 {sum} {kept}\n")).unwrap();
        }),
        ("no version", |l, h| {
            h.answer(
                &format!("{}/industry.prev version", l.bin().display()),
                64,
                "",
            );
        }),
    ];
    for (what, other) in others {
        let (_d, l, h) = cut();
        other(&l, &h);
        let (done, _) = again(&h, &l, Some(TAG), false);
        let e = done.unwrap_err();
        assert!(e.contains("--force to move to it anyway"), "{what}: {e}");
        assert_eq!(h.2.asked(), Vec::<String>::new(), "{what}");
        assert_eq!(unfinished(&l, TAG).is_some(), what == "no version");
    }
}

/// The doctor's line: the programs that are not the release's and the
/// command. A cut after the last program names none, and a host with no
/// record, or with another build in place, has no line.
#[test]
fn an_unfinished_upgrade_is_named_with_its_command() {
    let (_d, l, _h) = cut();
    let line = unfinished(&l, TAG).unwrap();
    assert!(
        line.contains("the upgrade to v9.0.0 did not finish"),
        "{line}"
    );
    assert!(line.contains("industry-gateway"), "{line}");
    assert!(line.contains("industry-workshop"), "{line}");
    assert!(
        line.contains("sudo industry upgrade --version v9.0.0"),
        "{line}"
    );
    for p in industry_host::host_programs().unwrap() {
        std::fs::write(l.bin().join(p), RELEASED).unwrap();
    }
    let line = unfinished(&l, TAG).unwrap();
    assert!(!line.contains("industry-gateway"), "{line}");
    assert!(line.contains("sudo industry upgrade"), "{line}");
    std::fs::write(l.bin().join("industry"), "a build of one's own").unwrap();
    assert_eq!(unfinished(&l, TAG), None);
    std::fs::write(l.bin().join("industry"), RELEASED).unwrap();
    std::fs::remove_dir_all(work(&l)).unwrap();
    assert_eq!(unfinished(&l, TAG), None);
}

/// A run that goes on and is stopped in its download, or refused after it,
/// leaves the host as cut as it was: the doctor still names it, the same
/// command still goes on, and the copies are still the release before.
#[test]
fn a_second_run_stopped_in_its_download_leaves_the_way_back() {
    for force in [false, true] {
        let (_d, l, h) = cut();
        let unsigned = |_: &Path, _: &str, _: &str| Err("the line went".to_owned());
        let cleared = &mut |s: &str| {
            if s.starts_with("download ") {
                std::fs::remove_dir_all(work(&l).join("new")).unwrap();
                work_of_roots(&l);
            }
        };
        let e = run(&h, &l, NEW, Some(TAG), force, unsigned, cleared).unwrap_err();
        assert!(e.contains("the line went"), "{e}");
        assert!(unfinished(&l, TAG).is_some());
        h.calls.borrow_mut().clear();
        h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
        let e = again(&h, &l, Some(TAG), force).0.unwrap_err();
        assert!(e.contains("v1.2.3 is back in place"), "{e}");
        played(&h, &l);
        every_program_is(&l, "old");
        assert!(!record(&l).exists(), "the way back is whole");
    }
}

/// From a cut state to another release, a newer one or one before: a check
/// that fails puts back what the host had before the cut, and the adapter
/// folder that stood under that release's own tag.
#[test]
fn another_release_from_a_cut_state_leaves_the_way_back() {
    for (other, force) in [("v9.1.0", false), ("v8.0.0", true)] {
        let (_d, l, h) = cut();
        release_package_bytes(&h, other, &pinned_package(other));
        let folder = industry_host::adapter::program_dir(&l, other);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("the-old-one"), "old").unwrap();
        h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
        let e = again(&h, &l, Some(other), force).0.unwrap_err();
        assert!(e.contains("v1.2.3 is back in place"), "{other}: {e}");
        played(&h, &l);
        every_program_is(&l, "old");
        assert!(folder.join("the-old-one").exists(), "{other}");
    }
}

/// A whole host whose release is asked for once more and refused before its
/// swap was not cut: the doctor says nothing, and a later check that fails
/// puts the release in place back and not the one before it.
#[test]
fn a_reinstall_refused_before_its_swap_is_no_cut() {
    let (_d, l, h) = cut();
    for p in industry_host::host_programs().unwrap() {
        std::fs::write(l.bin().join(p), RELEASED).unwrap();
    }
    std::fs::remove_dir_all(work(&l).join("new")).unwrap();
    work_of_roots(&l);
    h.answer_containing("settings check", 1, "refused");
    again(&h, &l, Some(TAG), true).0.unwrap_err();
    assert!(
        work(&l)
            .join("new/tehas-industry-v9.0.0/bin/industry")
            .exists()
    );
    assert_eq!(unfinished(&l, TAG), None);
    h.answer_containing("settings check", 0, "");
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    h.calls.borrow_mut().clear();
    let e = again(&h, &l, Some(TAG), true).0.unwrap_err();
    assert!(e.contains("v9.0.0 is back in place"), "{e}");
    played(&h, &l);
    every_program_is(&l, RELEASED);
}

/// A way back that stops half-way leaves the record, by which the next run
/// writes over no copy; a run that ends well takes it away.
#[test]
fn a_way_back_that_stops_half_way_leaves_the_record() {
    let (_d, l, h) = host();
    release_package_bytes(&h, TAG, &pinned_package(TAG));
    stand_host_files(&l);
    let bin = l.bin().display().to_string();
    // The copy, which the played run does not make.
    std::fs::copy(l.bin().join("industry"), l.bin().join("industry.prev")).unwrap();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    h.answer(
        &format!("install -m 0755 {bin}/industry-gateway.prev"),
        1,
        "",
    );
    let kept = format!("mv -f {bin}/industry.prev.new {bin}/industry.prev");
    let mut first = None;
    let e = run(&h, &l, "1.2.3", Some(TAG), false, signed, &mut |_| {
        if first.is_none() && record(&l).exists() {
            first = Some(h.calls.borrow().clone());
        }
    })
    .unwrap_err();
    assert!(e.contains("and putting it back"), "{e}");
    // Written after the last copy went to the disk, before any program.
    let first = first.expect("a record while the programs are replaced");
    assert!(first.contains(&kept), "{first:?}");
    assert_eq!(first.last(), Some(&format!("sync -f {bin}")));
    let text = std::fs::read_to_string(record(&l)).unwrap();
    assert!(text.starts_with("v9.0.0 1.2.3 "), "{text}");
    assert!(unfinished(&l, BEFORE).unwrap().contains("--version v9.0.0"));
    h.calls.borrow_mut().clear();
    h.answer("systemctl is-active --quiet industry-loop.service", 0, "");
    let cleared = &mut |s: &str| {
        if s.starts_with("download ") {
            std::fs::remove_dir_all(work(&l).join("new")).unwrap();
            work_of_roots(&l);
        }
    };
    run(&h, &l, "1.2.3", Some(TAG), false, signed, cleared).unwrap();
    assert!(!h.ran(&kept));
    assert!(!record(&l).exists());
}

/// A copy from an earlier upgrade of a program the host no longer has is not
/// put back as if the release before had it.
#[test]
fn an_old_copy_of_a_program_the_host_has_not_stays_away() {
    let (_d, l, h) = host();
    release_package_bytes(&h, TAG, &pinned_package(TAG));
    stand_host_files(&l);
    let program = l.bin().join("industry-mcp");
    let copy = l.bin().join("industry-mcp.prev");
    std::fs::rename(&program, &copy).unwrap();
    h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
    run(&h, &l, "1.2.3", Some(TAG), false, signed, &mut |_| {}).unwrap_err();
    played(&h, &l);
    assert!(!program.exists() && !copy.exists());
}

/// A way back by a release that knows no record leaves it, and that release
/// then moves up to the same one again: its kept copy is another than the
/// recorded one, so the host, whole, is not called cut.
#[test]
fn an_old_record_is_no_cut_when_the_same_release_comes_again() {
    let (_d, l, h) = cut();
    let unsigned = |_: &Path, _: &str, _: &str| Err("stopped".to_owned());
    run(&h, &l, NEW, Some(TAG), false, unsigned, &mut |_| {}).unwrap_err();
    std::fs::remove_dir_all(work(&l)).unwrap();
    assert!(unfinished(&l, TAG).is_some(), "the record alone names it");
    kept_anew(&l);
    for p in industry_host::host_programs().unwrap() {
        std::fs::write(l.bin().join(p), RELEASED).unwrap();
    }
    assert_eq!(unfinished(&l, TAG), None);
    let e = run(&h, &l, NEW, Some(TAG), false, unsigned, &mut |_| {}).unwrap_err();
    assert!(e.contains("--force"), "{e}");
}

/// Only the kept `industry` was changed since the record, and a program is
/// still the old one: the doctor does not keep silent, and says to save the
/// copies before `--force` writes over them.
#[test]
fn a_changed_copy_leaves_the_doctor_in_doubt_and_not_silent() {
    let (_d, l, h) = cut();
    let unsigned = |_: &Path, _: &str, _: &str| Err("stopped".to_owned());
    run(&h, &l, NEW, Some(TAG), false, unsigned, &mut |_| {}).unwrap_err();
    std::fs::remove_dir_all(work(&l)).unwrap();
    kept_anew(&l);
    let said = unfinished(&l, TAG).expect("a line of the doctor");
    for part in [
        "may not have finished",
        "industry-gateway",
        "copy the .prev files",
        "--force",
    ] {
        assert!(said.contains(part), "{said}");
    }
}

/// Cut after the adapter folder went aside and before the record: the copy
/// is the only one, and a next run whose check fails has it back in place.
#[test]
fn an_adapter_folder_left_aside_without_a_record_comes_back() {
    for (from_cut, tag) in [(false, TAG), (true, "v9.1.0")] {
        let (_d, l, h) = if from_cut { cut() } else { host() };
        release_package_bytes(&h, tag, &pinned_package(tag));
        if !from_cut {
            stand_host_files(&l);
        }
        let folder = industry_host::adapter::program_dir(&l, tag);
        let aside = format!("{}.prev", folder.display());
        std::fs::create_dir_all(&aside).unwrap();
        std::fs::write(Path::new(&aside).join("the-old-one"), "old").unwrap();
        h.answer("systemctl is-active --quiet industry-loop.service", 3, "");
        if from_cut {
            again(&h, &l, Some(tag), false).0.unwrap_err();
        } else {
            run(&h, &l, "1.2.3", Some(tag), false, signed, &mut |_| {}).unwrap_err();
        }
        played(&h, &l);
        assert!(folder.join("the-old-one").exists(), "{tag}");
    }
}
