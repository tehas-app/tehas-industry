//! Which report of the workshop still counts, and its exit code (#1410).

use std::collections::{BTreeMap, BTreeSet};

use queue::{By, MOST, Pair, Report, Verdict, Why, plan, report};
use queue::{OLDEST_REPORT, checked, code, report_file};

use crate::plan::by;

const NOW: i64 = 1_800_000_000;

/// The report on a queue that moves, read at `at`, as its file has it.
fn moving(at: i64) -> String {
    let r = report("shop", at, &BTreeSet::new(), Ok(Default::default()));
    serde_json::to_string(&r).unwrap()
}

/// Why the report in `text` does not count, which its exit code says too.
fn refused(text: Option<&str>) -> String {
    let r = checked("shop", text, NOW);
    assert_eq!((r.verdict, code(&r)), (Verdict::NotRead, 2), "{text:?}");
    assert_eq!(r.factory, "shop");
    r.not_read.unwrap()
}

/// Only a file that was not written here says both.
#[test]
fn a_report_that_moves_and_was_not_read_was_not_read() {
    let mut r: Report = serde_json::from_str(&moving(NOW)).unwrap();
    assert_eq!(code(&r), 0);
    r.not_read = Some("a test".into());
    assert_eq!((r.verdict, code(&r)), (Verdict::Moving, 2));
}

#[test]
fn a_report_counts_for_ten_minutes_either_way() {
    let oldest = OLDEST_REPORT as i64;
    for at in [NOW, NOW - oldest, NOW + oldest] {
        let r = checked("shop", Some(&moving(at)), NOW);
        assert_eq!((r.verdict, code(&r), r.read_at), (Verdict::Moving, 0, at));
    }
    let old = refused(Some(&moving(NOW - oldest - 1)));
    assert_eq!(old, "the report is 601 seconds old, and 600 is the most");
    let ahead = refused(Some(&moving(NOW + oldest + 1)));
    let want = "the report is 601 seconds ahead of the clock, and 600 is the most";
    assert_eq!(ahead, want);
    refused(Some(&moving(i64::MIN)));
}

#[test]
fn a_report_that_is_cut_or_of_another_factory_is_not_read() {
    let good = moving(NOW);
    let none = refused(None);
    assert!(none.starts_with("there is no report"), "{none}");
    let other = good.replace("\"shop\"", "\"mill\"");
    assert_eq!(refused(Some(&other)), "the report is on mill");
    let newer = good.replace("\"moving\"", "\"resting\"");
    assert_ne!(newer, good);
    for text in ["", "{}", &good[..good.len() / 2], &newer] {
        let why = refused(Some(text));
        assert!(why.starts_with("the report does not read"), "{why}");
    }
}

/// No arm takes the rest, so a new verdict has to be given its code.
#[test]
fn each_verdict_has_one_exit_code() {
    let mut r = report("shop", NOW, &BTreeSet::new(), Ok(Default::default()));
    let mut codes = BTreeSet::new();
    for verdict in [Verdict::Moving, Verdict::DeadEnds, Verdict::NotRead] {
        r.verdict = verdict;
        let want = match verdict {
            Verdict::Moving => 0,
            Verdict::DeadEnds => 1,
            Verdict::NotRead => 2,
        };
        assert_eq!(code(&r), want, "{verdict:?}");
        codes.insert(want);
    }
    assert_eq!(codes.len(), 3);
    // Dead ends that were found stand, whatever did not read beside them.
    let held: BTreeMap<u64, Why> = [(5, Why::Approval)].into();
    let plan = plan(&by(By::Marker, &[(6, 5)]), &held, &BTreeSet::new()).unwrap();
    assert_eq!(code(&report("shop", NOW, &[9].into(), Ok(plan))), 1);
}

/// The host reads at most 1 MiB of a file. This is the report with the
/// longest lists of who waits: as many issues as the graph takes, all held
/// and all in one circle, so each holds all others, under numbers longer than
/// any that GitHub gave so far. It bounds no report: the links to take back
/// grow with the links and not with the issues, and none is here.
#[test]
fn the_longest_lists_of_who_waits_fit_what_the_host_reads() {
    let first = 1_000_000_000;
    let last = first + MOST as u64 - 1;
    let mut ring: Vec<(u64, u64)> = (first..last).map(|n| (n, n + 1)).collect();
    ring.push((last, first));
    let held: BTreeMap<u64, Why> = (first..=last).map(|n| (n, Why::Unreadable)).collect();
    let plan = plan(&by(By::UnknownLink, &ring), &held, &BTreeSet::new()).unwrap();
    let unread: BTreeSet<u64> = (first..=last).collect();
    let mut r: Report = report("shop", NOW, &unread, Ok(plan));
    r.stays = ring.iter().map(|&(from, on)| Pair { from, on }).collect();
    let fewest = r.roots.iter().map(|r| r.holds.len()).min();
    assert_eq!(fewest, Some(MOST - 1));
    let text = serde_json::to_string(&r).unwrap();
    assert!(text.len() < 1 << 20, "{} bytes", text.len());
    assert_eq!(checked("shop", Some(&text), NOW), r);
}

#[test]
fn each_factory_has_its_own_file() {
    assert_eq!(report_file("shop"), "queue/shop.json");
}
