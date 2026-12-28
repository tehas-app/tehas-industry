//! How long an analytics copy is kept: `provision::past_bound`, a pure function
//! over the names in the folder and the time. What the job deletes by it is in
//! `archive.rs`.

use chrono::{TimeZone, Utc};
use provision::{copy_name, past_bound};

const DAY: u64 = 24 * 60 * 60;

/// Noon of a day, in Unix seconds.
fn noon(year: i32, month: u32, day: u32) -> u64 {
    let at = Utc.with_ymd_and_hms(year, month, day, 12, 0, 0).unwrap();
    u64::try_from(at.timestamp()).unwrap()
}

/// The times of `project`'s copies that go at `now`.
fn gone(project: &str, copies: &[u64], now: u64) -> Vec<u64> {
    let names: Vec<String> = copies.iter().map(|at| copy_name(project, *at)).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let gone = past_bound(&names, now);
    let time = |name: &&str| provision::copy_at(project, name).unwrap();
    gone.iter().map(time).collect()
}

/// Fourteen days old is kept, and one second more is not, nor fifteen days.
#[test]
fn day_14_is_kept_and_day_15_goes() {
    let now = noon(2026, 10, 28);
    let days: Vec<u64> = (0..=16).rev().map(|d| now - d * DAY).collect();
    assert_eq!(gone("acme", &days, now), [now - 16 * DAY, now - 15 * DAY]);
    let edge = [now - 14 * DAY - 1, now - 14 * DAY, now];
    assert_eq!(gone("acme", &edge, now), [edge[0]]);
}

/// Every day a copy, for a year and more: what stays is the last of each month
/// and the last fourteen days, over the end of a month and of a year.
#[test]
fn the_last_copy_of_each_month_is_kept() {
    let now = noon(2027, 1, 10);
    let from = noon(2025, 11, 20);
    let daily: Vec<u64> = (from..=now).step_by(DAY as usize).collect();
    let gone = gone("acme", &daily, now);
    let kept: Vec<u64> = daily.into_iter().filter(|t| !gone.contains(t)).collect();
    let mut want: Vec<u64> = [
        (2025, 11, 30),
        (2025, 12, 31),
        (2026, 1, 31),
        (2026, 2, 28),
        (2026, 3, 31),
        (2026, 4, 30),
        (2026, 5, 31),
        (2026, 6, 30),
        (2026, 7, 31),
        (2026, 8, 31),
        (2026, 9, 30),
        (2026, 10, 31),
        (2026, 11, 30),
    ]
    .map(|(y, m, d)| noon(y, m, d))
    .into();
    want.extend((27..=31).map(|d| noon(2026, 12, d)));
    want.extend((1..=10).map(|d| noon(2027, 1, d)));
    assert_eq!(kept, want);
}

/// The month is the calendar's in UTC: its last second and the first of the next
/// are of two months, and so are the same months of two years.
#[test]
fn a_month_ends_at_midnight_utc() {
    let now = noon(2027, 6, 1);
    let turn = noon(2027, 1, 1) - DAY / 2;
    assert_eq!(gone("acme", &[turn - 1, turn], now), [0; 0]);
    assert_eq!(gone("acme", &[turn, turn + 1], now), [turn]);
    assert_eq!(
        gone("acme", &[noon(2026, 3, 5), noon(2027, 3, 4)], now),
        [0; 0]
    );
}

/// The newest copy of a project stays whatever its age.
#[test]
fn the_one_old_copy_of_a_project_is_kept() {
    let now = noon(2027, 1, 10);
    let old = copy_name("acme", noon(2020, 2, 3));
    assert_eq!(past_bound(&[&old], now), [""; 0]);
}

/// So does it beside later copies, of its month and of today, of a project whose
/// name begins the same, whichever of the two names is the longer.
#[test]
fn the_one_old_copy_is_kept_beside_a_project_whose_name_begins_the_same() {
    let now = noon(2027, 1, 10);
    for (project, other) in [("acme", "acme-web"), ("acme-web", "acme")] {
        let old = copy_name(project, noon(2020, 2, 3));
        let of_other = [copy_name(other, noon(2020, 2, 20)), copy_name(other, now)];
        let all = [&old, &of_other[0], &of_other[1]].map(String::as_str);
        assert_eq!(past_bound(&all, now), [""; 0], "{project} beside {other}");
    }
}

/// After a clock that went back copies lie in the time to come: they are kept,
/// and so is every copy that the clock of now calls young.
#[test]
fn copies_in_the_time_to_come_are_kept() {
    let now = noon(2026, 10, 28);
    let ahead = [now + DAY, now + 40 * DAY, now + 41 * DAY, now + 4000 * DAY];
    let young = [now - 13 * DAY, now - DAY];
    let old = [noon(2026, 9, 1), noon(2026, 9, 2)];
    let all = [&old[..], &young, &ahead].concat();
    assert_eq!(gone("acme", &all, now), [old[0]]);
    assert_eq!(gone("acme", &all, 0), [0; 0], "a clock at the beginning");
}

/// A project's name may hold dashes and digits and begin another's: each has a
/// month of its own.
#[test]
fn a_project_is_known_by_its_whole_name() {
    let now = noon(2027, 1, 10);
    let [early, late] = [noon(2026, 6, 1), noon(2026, 6, 2)];
    let projects = ["acme", "acme-web", "acme-web-2", "acme-1780315200", "2"];
    let one_each: Vec<String> = projects
        .iter()
        .zip(0..)
        .map(|(p, n)| copy_name(p, early + n))
        .collect();
    let names: Vec<&str> = one_each.iter().map(String::as_str).collect();
    assert_eq!(past_bound(&names, now), [""; 0]);
    let two_each: Vec<String> = projects
        .iter()
        .flat_map(|p| [copy_name(p, early), copy_name(p, late)])
        .collect();
    let names: Vec<&str> = two_each.iter().map(String::as_str).collect();
    let firsts: Vec<String> = projects.iter().map(|p| copy_name(p, early)).collect();
    assert_eq!(past_bound(&names, now), firsts);
}

/// Of two copies in one day the later one is the last of the month, in whatever
/// order the names come.
#[test]
fn of_two_copies_in_one_day_the_later_is_the_last() {
    let now = noon(2026, 10, 28);
    let [morning, evening] = [noon(2026, 8, 31) - 3600, noon(2026, 8, 31) + 3600];
    assert_eq!(gone("acme", &[morning, evening], now), [morning]);
    assert_eq!(gone("acme", &[evening, morning], now), [morning]);
    assert_eq!(gone("acme", &[now - 60, now - 30, now], now), [0; 0]);
}

/// A name that no copy has is never answered, and is not the last of a month.
#[test]
fn a_name_that_is_no_copys_is_not_counted() {
    let now = noon(2026, 10, 28);
    let old = copy_name("acme", noon(2026, 8, 1));
    let part = format!("{}.part", copy_name("acme", noon(2026, 8, 2)));
    let names = [
        &old,
        &part,
        "acme-1.db",
        "acme-17882208000.db",
        "acme-178822080x.db",
        "acme_1788220800.db",
        "-1788220800.db",
        "Acme-1788220800.db",
        "1788220800.db",
        "../acme-1788220800.db",
        "",
    ];
    assert_eq!(past_bound(&names, now), [""; 0]);
}
