//! The host disk guard's decision (issue #449, [`industry::guard`]): the
//! percent two numbers make, which cycle grew most, and which step follows.
//!
//! No files, no clock, no factories: the caller brings them and this decides.
//! The thresholds are the settings' defaults unless a test moves a line.

use industry::guard::{self, Cycle, Held, Reading, parse_cycle, parse_df, percent};
use settings::Disk;

const HOST: &str = "tehas-tehas";
const T: i64 = 1_763_000_000;

/// A reading `used_percent` full, on `/`. The total is a multiple of 100 so
/// the percent is exact: `percent` rounds down, and a test that meant 80 and
/// read 79 would test the line, not the step.
fn used(used_percent: u8, total: u64) -> Reading {
    assert_eq!(
        total % 100,
        0,
        "the total must divide by 100 for an exact percent"
    );
    Reading {
        host: HOST.to_owned(),
        mount: "/".to_owned(),
        total,
        free: total * u64::from(100u8 - used_percent) / 100,
    }
}

fn cycle(factory: &str, issue: u64, container: &str, bytes: u64) -> Cycle {
    Cycle {
        factory: factory.to_owned(),
        issue,
        container: container.to_owned(),
        bytes,
    }
}

/// The probe's own line, as the fixture has it: 158G at 67%, which is under
/// every line, so the guard says nothing and does nothing.
#[test]
fn the_fixture_reads_the_host_after_the_prune() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/disk-probe.txt"
    ))
    .unwrap();
    let lines: Vec<_> = text.lines().filter_map(parse_df).collect();
    // The host of 2026-11-05 has one file system: `/`, which is where Docker's
    // root is too, so the probe printed one line and the guard read one disk.
    assert_eq!(lines.len(), 1, "{lines:?}");
    let (free, total, mount) = lines[0].clone();
    assert_eq!(mount, "/");
    assert_eq!(percent(total, free), 67);
    assert_eq!(total, 158 * 1024u64.pow(3));
}

#[test]
fn a_line_that_is_not_a_reading_is_none() {
    // Not the probe's shape at all, and a number where a number must be.
    for line in [
        "",
        "df: /nope: No such file",
        "fs /",
        "fs / not-a-number 1000 /",
        "fs / 1000 not-a-number /",
        "place 1000 /home/tehas/tehas/work",
        "fs / 1000 2000",
    ] {
        assert_eq!(parse_df(line), None, "{line} is not a reading");
    }
}

/// The one file system a turn is decided and reported by, when the probe read
/// more than one. On 2026-11-05 the probe printed `/` at 82% and Docker's root
/// at 97% of the same pool: the fuller line is the one that stops everything,
/// and a guard that took the first would have watched the wrong number while
/// the disk holding every image, container and the build cache filled.
#[test]
fn the_fullest_reading_is_the_one_the_guard_acts_on() {
    let root = Reading {
        host: HOST.to_owned(),
        mount: "/".to_owned(),
        total: 169_651_208_192,
        free: 30_537_217_474,
    };
    let docker = Reading {
        host: HOST.to_owned(),
        mount: "/var/lib/docker".to_owned(),
        total: 169_651_208_192,
        free: 5_033_164_800,
    };
    assert_eq!(root.percent(), 82);
    assert_eq!(docker.percent(), 97);
    // The order the probe printed them does not decide: the fuller wins either
    // way, because `df` has changed the order it prints in between releases.
    assert_eq!(
        guard::fullest(&[root.clone(), docker.clone()]),
        Some(&docker)
    );
    assert_eq!(
        guard::fullest(&[docker.clone(), root.clone()]),
        Some(&docker)
    );
    assert_eq!(guard::fullest(std::slice::from_ref(&docker)), Some(&docker));
    // Nothing read is not an empty disk: the turn says so and does nothing.
    assert_eq!(guard::fullest(&[]), None);
}

/// A tie goes to the later line, which is the probe's read of Docker's root:
/// the one that holds what the host cannot make again, and the one worth naming
/// on a page when `/` and the pool read the same.
#[test]
fn an_even_reading_is_the_probe_s_second_line() {
    let a = Reading {
        host: HOST.to_owned(),
        mount: "/".to_owned(),
        total: 1000,
        free: 200,
    };
    let b = Reading {
        host: HOST.to_owned(),
        mount: "/var/lib/docker".to_owned(),
        total: 1000,
        free: 200,
    };
    assert_eq!(guard::fullest(&[a.clone(), b.clone()]), Some(&b));
    assert_eq!(guard::fullest(&[b.clone(), a.clone()]), Some(&a));
}

/// The plan reports the reading it decided on, so what the page says and what
/// was acted on are the same file system by construction, not by luck.
#[test]
fn the_plan_names_the_reading_it_decided_on() {
    let quiet = used(50, 1000);
    let full = used(95, 1000);
    let plan = guard::plan(
        &Disk::default(),
        &[quiet, full.clone()],
        &["acme-web"],
        &[],
        &Held::default(),
        T,
    );
    assert_eq!(
        plan.reading,
        Some(full),
        "the plan decides on the fuller one"
    );
    // And on nothing read there is nothing to name: the turn says the disk
    // could not be read and does nothing that would need undoing.
    let none = guard::plan(
        &Disk::default(),
        &[],
        &["acme-web"],
        &[],
        &Held::default(),
        T,
    );
    assert_eq!(none.reading, None);
    assert!(none.acts.is_empty(), "{:?}", none.acts);
    assert!(none.lines.is_empty(), "{:?}", none.lines);
}

#[test]
fn the_percent_of_a_disk_that_cannot_be_read_is_full() {
    // Fail closed: a guard that read nothing must not call the host empty and
    // say all is well while it fills (AGENTS.md rule 2).
    assert_eq!(percent(0, 0), 100);
    assert_eq!(percent(1000, 1000), 0);
    assert_eq!(percent(1000, 0), 100);
    assert_eq!(percent(1000, 250), 75);
    // Free above total is a file system with room in it, not a negative one.
    assert_eq!(percent(1000, 2000), 0);
}

#[test]
fn a_cycle_line_that_is_not_one_is_none() {
    for line in [
        "",
        "cycle acme-web 12",
        "cycle acme-web not-an-issue pi-1 100",
        "cycle acme-web 12 pi-1 not-a-number",
        "cycle acme-web 12 pi-1 100 extra",
        // A name that could not be a container's never reaches the journal.
        "cycle acme-web 12 pi;rm -rf / 100",
        "cycle acme-web 12  100",
    ] {
        assert_eq!(parse_cycle(line), None, "{line} is not a cycle");
    }
    assert_eq!(
        parse_cycle("cycle acme-web 12 pi-1 100"),
        Some(cycle("acme-web", 12, "pi-1", 100))
    );
}

#[test]
fn a_disk_under_every_line_does_nothing() {
    let plan = guard::plan(
        &Disk::default(),
        &[used(67, 1000)],
        &[],
        &[],
        &Held::default(),
        T,
    );
    assert!(plan.acts.is_empty(), "{:?}", plan.acts);
    assert!(plan.lines.is_empty(), "{:?}", plan.lines);
    // The turn's clock is all that changes: nothing outstanding, nothing said.
    assert_eq!(
        plan.next,
        Held {
            at: Some(T),
            ..Held::default()
        }
    );
}

/// Above prune_above the guard prunes in every factory, and nowhere else: one
/// act per machine, so a machine that will not answer is said by itself and
/// does not stop the others being pruned.
#[test]
fn above_the_prune_line_every_factory_is_pruned() {
    let plan = guard::plan(
        &Disk::default(),
        &[used(80, 1000)],
        &["acme-web", "acme-api"],
        &[],
        &Held::default(),
        T,
    );
    let prunes: Vec<&str> = plan
        .acts
        .iter()
        .filter_map(|a| match a {
            guard::Act::Prune { factory, .. } => Some(factory.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(prunes, ["acme-web", "acme-api"]);
    // Two lines above hold_above, so the factories are held too, and the hold
    // is said once rather than every minute.
    assert!(plan.acts.contains(&guard::Act::Hold), "{:?}", plan.acts);
    assert!(plan.next.holding);
    assert!(
        plan.lines
            .iter()
            .any(|l| l.contains("80%") && l.contains("no factory starts a new cycle")),
        "{:?}",
        plan.lines
    );
}

/// The default keeps the current image and the one before it: 11.5G each on a
/// 158G pool, so the number is the rule that matters most.
#[test]
fn pruning_keeps_the_settings_number_of_images() {
    let plan = guard::plan(
        &Disk::default(),
        &[used(80, 1000)],
        &["acme-web"],
        &[],
        &Held::default(),
        T,
    );
    assert_eq!(
        plan.acts[0],
        guard::Act::Prune {
            factory: "acme-web".to_owned(),
            keep: 2,
        }
    );
    let moved = Disk {
        keep_images: 4,
        ..Disk::default()
    };
    let plan = guard::plan(
        &moved,
        &[used(80, 1000)],
        &["acme-web"],
        &[],
        &Held::default(),
        T,
    );
    assert_eq!(
        plan.acts[0],
        guard::Act::Prune {
            factory: "acme-web".to_owned(),
            keep: 4,
        }
    );
}

/// The hold is said the turn it begins and not again while it lasts, so a
/// minute's timer does not fill the journal with one fact.
#[test]
fn the_hold_is_said_once_while_it_lasts() {
    let first = guard::plan(
        &Disk::default(),
        &[used(90, 1000)],
        &[],
        &[],
        &Held::default(),
        T,
    );
    assert!(first.acts.contains(&guard::Act::Hold));
    assert_eq!(first.lines.len(), 1, "{:?}", first.lines);

    let again = guard::plan(
        &Disk::default(),
        &[used(90, 1000)],
        &[],
        &[],
        &first.next,
        T + 60,
    );
    assert!(!again.acts.contains(&guard::Act::Hold));
    assert!(again.lines.is_empty(), "{:?}", again.lines);
    assert!(again.next.holding);
}

/// Nothing grows: there is no cycle to pause, and pausing one anyway would
/// lose work and free nothing. The guard says the finding instead, once.
#[test]
fn a_full_disk_with_nothing_growing_pauses_nothing_and_says_so_once() {
    let cycles = [cycle("acme-web", 7, "pi-7", 1000)];
    let held = Held {
        cycles: cycles.to_vec(),
        ..Held::default()
    };
    let at = used(95, 1000);
    let first = guard::plan(
        &Disk::default(),
        std::slice::from_ref(&at),
        &["acme-web"],
        &cycles,
        &held,
        T,
    );
    assert!(
        !first
            .acts
            .iter()
            .any(|a| matches!(a, guard::Act::Pause { .. })),
        "{:?}",
        first.acts
    );
    assert_eq!(first.lines.len(), 2, "{:?}", first.lines);
    assert!(
        first.lines[1].contains("no cycle grew"),
        "{:?}",
        first.lines
    );

    // The same finding the next minute is not said again.
    let next = guard::plan(
        &Disk::default(),
        &[at],
        &["acme-web"],
        &cycles,
        &first.next,
        T + 60,
    );
    assert!(next.lines.is_empty(), "{:?}", next.lines);
}

/// The pause takes the cycle whose bytes rose by the most, and only one: the
/// guard pauses the biggest grower and gives it a minute, rather than stopping
/// a whole pool's work at once.
#[test]
fn the_cycle_that_grew_most_is_the_one_frozen() {
    let before = vec![
        cycle("acme-web", 1, "pi-1", 1_000),
        cycle("nessie", 2, "pi-2", 5_000),
    ];
    let held = Held {
        cycles: before.clone(),
        ..Held::default()
    };
    let now = vec![
        cycle("acme-web", 1, "pi-1", 1_100),
        // 34.7G of scratch in a few minutes: the shape of the incident.
        cycle("nessie", 2, "pi-2", 34 * 1024 * 1024 * 1024),
    ];
    let plan = guard::plan(
        &Disk::default(),
        &[used(95, 1000)],
        &["nessie"],
        &now,
        &held,
        T,
    );
    let paused: Vec<&Cycle> = plan
        .acts
        .iter()
        .filter_map(|a| match a {
            guard::Act::Pause { cycle } => Some(cycle),
            _ => None,
        })
        .collect();
    assert_eq!(paused.len(), 1, "{:?}", plan.acts);
    assert_eq!(
        paused[0],
        &cycle("nessie", 2, "pi-2", 34 * 1024 * 1024 * 1024)
    );
    assert!(
        plan.lines
            .iter()
            .any(|l| l.contains("nessie") && l.contains("issue 2") && l.contains("grew the most")),
        "{:?}",
        plan.lines
    );
    assert_eq!(
        plan.next.paused,
        Some(cycle("nessie", 2, "pi-2", 34 * 1024 * 1024 * 1024))
    );
}

/// A cycle that started since the last minute grew from nothing, and is a
/// candidate exactly as one that grew from something is.
#[test]
fn a_cycle_that_just_started_counts_as_having_grown() {
    let now = [cycle("nessie", 9, "pi-9", 500)];
    assert_eq!(
        guard::grew_most(&[], &now),
        Some(&cycle("nessie", 9, "pi-9", 500))
    );
    // A cycle that shrank is not the cause of a full disk.
    let shrank = [cycle("nessie", 9, "pi-9", 100)];
    let before = [cycle("nessie", 9, "pi-9", 900)];
    assert_eq!(guard::grew_most(&before, &shrank), None);
    assert_eq!(guard::grew_most(&[], &[]), None);
}

/// Two cycles grew by the same amount: the same disk gives the same answer
/// twice, so a guard restarted mid-episode pauses the cycle it had named.
#[test]
fn a_tie_goes_the_same_way_every_time() {
    let now = [
        cycle("acme-web", 1, "pi-a", 2_000),
        cycle("nessie", 2, "pi-b", 2_000),
    ];
    for _ in 0..5 {
        assert_eq!(
            guard::grew_most(&[], &now).map(|c| c.container.as_str()),
            Some("pi-b")
        );
    }
}

/// Undo on its own: back under the hold line the guard thaws what it froze and
/// says the cycles are given back. A guard that only tightened would need a
/// person, which is what the issue asks not to have to do.
#[test]
fn the_guard_lifts_its_own_hold_and_its_own_freeze() {
    let froze = Held {
        at: Some(T),
        paused: Some(cycle("nessie", 2, "pi-2", 1000)),
        holding: true,
        cycles: vec![cycle("nessie", 2, "pi-2", 1000)],
        said: None,
    };
    let plan = guard::plan(
        &Disk::default(),
        &[used(50, 1000)],
        &["nessie"],
        &[],
        &froze,
        T + 60,
    );
    assert_eq!(
        plan.acts,
        vec![guard::Act::Resume {
            cycle: cycle("nessie", 2, "pi-2", 1000)
        }]
    );
    assert!(
        plan.lines
            .iter()
            .any(|l| l.contains("under the guard's lines") && l.contains("given back")),
        "{:?}",
        plan.lines
    );
    assert_eq!(
        plan.next,
        Held {
            at: Some(T + 60),
            ..Held::default()
        },
        "nothing is outstanding, and the clock says when"
    );
}

/// Coming back under the pause line, and staying above the hold line, thaws
/// the cycle and keeps the hold: the two steps have their own line.
#[test]
fn under_the_pause_line_the_cycle_runs_and_the_hold_stays() {
    let froze = Held {
        at: Some(T),
        paused: Some(cycle("nessie", 2, "pi-2", 1000)),
        holding: true,
        cycles: vec![cycle("nessie", 2, "pi-2", 1000)],
        said: None,
    };
    let plan = guard::plan(
        &Disk::default(),
        &[used(88, 1000)],
        &["nessie"],
        &[],
        &froze,
        T + 60,
    );
    // The prune of this minute, then the thaw: 88% is above the prune line, so
    // room is still being made. The hold stays because it was already said, and
    // saying it again every minute is noise.
    assert_eq!(
        plan.acts,
        vec![
            guard::Act::Prune {
                factory: "nessie".to_owned(),
                keep: 2,
            },
            guard::Act::Resume {
                cycle: cycle("nessie", 2, "pi-2", 1000)
            },
        ]
    );
    assert!(plan.next.paused.is_none());
    assert!(plan.next.holding, "still above the hold line");
    assert!(
        plan.lines
            .iter()
            .any(|l| l.contains("under the pause line") && l.contains("runs again")),
        "{:?}",
        plan.lines
    );
}

/// A freeze is one container, so a second turn above the pause line while the
/// first is still frozen pauses nothing more.
#[test]
fn only_one_cycle_is_frozen_at_a_time() {
    let froze = Held {
        at: Some(T),
        paused: Some(cycle("nessie", 2, "pi-2", 1000)),
        holding: true,
        cycles: vec![cycle("nessie", 2, "pi-2", 1000)],
        said: None,
    };
    let now = [
        cycle("nessie", 2, "pi-2", 1000),
        cycle("acme-web", 1, "pi-1", 9 * 1024 * 1024 * 1024),
    ];
    let plan = guard::plan(
        &Disk::default(),
        &[used(95, 1000)],
        &[],
        &now,
        &froze,
        T + 60,
    );
    assert!(
        !plan
            .acts
            .iter()
            .any(|a| matches!(a, guard::Act::Pause { .. })),
        "the cycle already frozen stays the guard's one: {:?}",
        plan.acts
    );
}

/// The thresholds are settings: a line moved is a step that happens sooner,
/// and nothing else changes.
#[test]
fn the_lines_are_the_settings() {
    let moved = Disk {
        prune_above: 50,
        hold_above: 60,
        pause_above: 70,
        keep_images: 3,
        min_free_bytes: Disk::default().min_free_bytes,
    };
    // 65%: above the moved prune and hold, under the moved pause.
    let plan = guard::plan(
        &moved,
        &[used(65, 1000)],
        &["acme-web"],
        &[],
        &Held::default(),
        T,
    );
    assert!(plan.acts.contains(&guard::Act::Hold), "{:?}", plan.acts);
    assert!(
        !plan
            .acts
            .iter()
            .any(|a| matches!(a, guard::Act::Pause { .. })),
        "65% is under this host's pause line"
    );
    // The same disk under the defaults does nothing at all.
    let quiet = guard::plan(
        &Disk::default(),
        &[used(65, 1000)],
        &["acme-web"],
        &[],
        &Held::default(),
        T,
    );
    assert!(quiet.acts.is_empty(), "{:?}", quiet.acts);
}

/// The acts are taken in the order that costs least: prune everywhere, then
/// hold, then one freeze. A guard that froze before it pruned stopped work
/// that pruning alone would have made room for.
#[test]
fn the_cheap_steps_come_first() {
    let now = [cycle("nessie", 2, "pi-2", 30 * 1024 * 1024 * 1024)];
    let plan = guard::plan(
        &Disk::default(),
        &[used(95, 1000)],
        &["nessie", "acme-web"],
        &now,
        &Held::default(),
        T,
    );
    let kinds: Vec<&str> = plan
        .acts
        .iter()
        .map(|a| match a {
            guard::Act::Prune { .. } => "prune",
            guard::Act::Hold => "hold",
            guard::Act::Unhold => "unhold",
            guard::Act::Pause { .. } => "pause",
            guard::Act::Resume { .. } => "resume",
        })
        .collect();
    assert_eq!(kinds, ["prune", "prune", "hold", "pause"]);
}

/// The reading's own numbers, kept for the finding a person reads: what the
/// guard saw, not what it guessed.
#[test]
fn a_reading_says_which_host_and_which_file_system() {
    let at = Reading {
        host: HOST.to_owned(),
        mount: "/var/lib/docker".to_owned(),
        total: 1000,
        free: 100,
    };
    assert_eq!(at.percent(), 90);
    assert!(at.above(75));
    assert!(!at.above(90), "the line is at 90, not above it");
}
