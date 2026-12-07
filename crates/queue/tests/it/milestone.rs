use std::collections::BTreeSet;

use queue::milestone::{
    Closed, NO_VERSION, Name, PreStage, Standing, Tag, Version, WINDOW, adjectives, animals, bump,
    hand_rank, hand_version, history as history_of, is_tag, joins, latest, newest_final, next_name,
    owned, parse_title, release_tag, standing, title, to_close, to_make, version_in,
};

use super::support::v;

/// Released at `s`.
fn at(s: &str) -> Standing {
    Standing::Released(v(s))
}

fn tags(list: &[&str]) -> Vec<String> {
    list.iter().map(|t| t.to_string()).collect()
}

fn history(n: usize) -> Vec<Name> {
    let mut h = Vec::new();
    for i in 0..n {
        let name = next_name(
            &h,
            Version {
                major: 0,
                minor: i as u64,
                patch: 0,
            },
        );
        h.push(name);
    }
    h
}

#[test]
fn the_lists_hold_200_each_without_repeats() {
    for list in [animals(), adjectives()] {
        assert_eq!(list.len(), 200);
        let set: BTreeSet<_> = list.iter().collect();
        assert_eq!(set.len(), 200, "a word repeats");
        for w in &list {
            assert!(
                w.chars().all(|c| c.is_lowercase() || c == '-'),
                "{w:?} is not one lower-case word"
            );
        }
    }
}

#[test]
fn no_word_repeats_within_50() {
    let h = history(400);
    for (i, name) in h.iter().enumerate() {
        let before = &h[i.saturating_sub(WINDOW)..i];
        assert!(
            !before.iter().any(|n| n.adjective == name.adjective),
            "adjective {i}"
        );
        assert!(
            !before.iter().any(|n| n.animal == name.animal),
            "animal {i}"
        );
    }
}

#[test]
fn the_same_history_gives_the_same_name() {
    let h = history(30);
    let v9 = v("0.30.0");
    assert_eq!(next_name(&h, v9), next_name(&h, v9));
    assert_eq!(history(30), h);
}

#[test]
fn a_name_is_from_the_lists() {
    let n = next_name(&[], v("0.9.0"));
    assert!(adjectives().contains(&n.adjective.as_str()));
    assert!(animals().contains(&n.animal.as_str()));
}

#[test]
fn a_title_is_the_minor_and_two_capitalised_words() {
    let n = Name {
        adjective: "ripeä".into(),
        animal: "ilves".into(),
    };
    assert_eq!(title(v("0.9.0"), &n), "0.9 Ripeä Ilves");
    let n = Name {
        adjective: "äkäinen".into(),
        animal: "liito-orava".into(),
    };
    assert_eq!(title(v("1.2.0"), &n), "1.2 Äkäinen Liito-orava");
}

#[test]
fn a_patch_keeps_the_minor_s_name() {
    let p = v("0.9.0").next_patch();
    assert_eq!(p.to_string(), "0.9.1");
    assert_eq!(p.milestone(), v("0.9.0"));
    assert_eq!(p.next_patch().milestone(), v("0.9.0"));
    assert_eq!(p.tag(), "v0.9.1");
}

#[test]
fn industry_never_makes_a_major() {
    // Industry's own next is always a minor, however high the minor goes.
    assert_eq!(v("0.99.3").next_minor(), v("0.100.0"));
    assert_eq!(
        to_make(&[], at("0.99.3")),
        vec![v("0.99.0"), v("0.100.0"), v("0.101.0")]
    );
    // A major a person made is not industry's: it is neither next nor the
    // backlog, and the minors are made beside it.
    assert!(!owned(v("1.0.0"), v("0.9.2")));
    assert!(owned(v("0.10.0"), v("0.9.2")));
    assert_eq!(
        to_make(&[v("0.9.0"), v("1.0.0")], at("0.9.2")),
        vec![v("0.10.0"), v("0.11.0")]
    );
    // Once that major is released, it is the current one.
    assert!(owned(v("1.0.0"), v("1.0.0")));
    assert_eq!(
        to_make(&[v("1.0.0")], at("1.0.0")),
        vec![v("1.1.0"), v("1.2.0")]
    );
}

#[test]
fn there_are_always_a_current_a_next_and_a_backlog() {
    assert_eq!(
        to_make(&[], at("0.9.0")),
        vec![v("0.9.0"), v("0.10.0"), v("0.11.0")]
    );
    assert_eq!(
        to_make(&[v("0.9.0")], at("0.9.1")),
        vec![v("0.10.0"), v("0.11.0")]
    );
    // Today's two, current and next: the backlog joins them.
    assert_eq!(
        to_make(&[v("0.9.0"), v("0.10.0")], at("0.9.4")),
        vec![v("0.11.0")]
    );
    assert!(to_make(&[v("0.9.0"), v("0.10.0"), v("0.11.0")], at("0.9.4")).is_empty());
    // An extra one between next and the backlog makes nothing more.
    assert!(
        to_make(
            &[v("0.9.0"), v("0.10.0"), v("0.11.0"), v("0.12.0")],
            at("0.9.4")
        )
        .is_empty()
    );
}

#[test]
fn a_version_is_three_numbers() {
    assert_eq!(Version::parse("v0.8.7"), Some(v("0.8.7")));
    for bad in [
        "0.8",
        "0.8.7.1",
        "v0.8.x",
        "0.08.1",
        "",
        "v",
        "0..1",
        "-1.0.0",
        "0.8.7-rc1",
    ] {
        assert_eq!(Version::parse(bad), None, "{bad}");
    }
}

#[test]
fn a_title_reads_back_as_its_version_and_name() {
    let n = next_name(&[], v("0.9.0"));
    let t = title(v("0.9.0"), &n);
    assert_eq!(parse_title(&t), Some((v("0.9.0"), n)));
    for bad in [
        "0.9",
        "0.9 Ripeä",
        "v0.9 Ripeä Ilves",
        "0.9 Ripeä Ilves 2",
        "0.9 Kova Kissa",
    ] {
        assert_eq!(parse_title(bad), None, "{bad}");
    }
}

#[test]
fn the_history_is_the_names_before_the_version_oldest_first() {
    let h = history(3);
    let titles: Vec<String> = vec![
        title(v("0.2.0"), &h[2]),
        "Backlog".to_owned(),
        title(v("0.0.0"), &h[0]),
        title(v("0.1.0"), &h[1]),
    ];
    assert_eq!(history_of(&titles, v("0.2.0")), h[..2].to_vec());
    assert_eq!(history_of(&titles, v("0.3.0")), h);
}

#[test]
fn the_latest_release_is_the_highest_tag() {
    let tags: Vec<String> = ["v0.9.0", "v0.10.1", "v0.10.0", "nightly", "v0.9.12"]
        .map(str::to_owned)
        .to_vec();
    assert_eq!(latest(&tags), Some(v("0.10.1")));
    assert_eq!(latest(&["nightly".to_owned()]), None);
}

#[test]
fn a_release_closes_the_milestones_behind_it() {
    assert_eq!(
        to_close(&[v("0.9.0"), v("0.10.0")], v("0.10.0")),
        vec![v("0.9.0")]
    );
    assert_eq!(to_close(&[v("0.9.0"), v("0.10.0")], v("0.9.3")), vec![]);
}

fn closed(number: u64, title: &str) -> Closed {
    Closed {
        number,
        title: title.to_owned(),
        completed: true,
        closed_at: 100,
        ..Closed::default()
    }
}

#[test]
fn a_closed_bug_joins_the_current_milestone() {
    let typed = Closed {
        issue_type: Some("Bug".to_owned()),
        ..closed(5, "Some title")
    };
    let all = [
        closed(1, "fix: a crash"),
        closed(2, "chore: tidy"),
        closed(3, "feat: a page"),
        Closed {
            completed: false,
            ..closed(4, "fix: not planned")
        },
        typed,
        Closed {
            in_milestone: true,
            ..closed(6, "fix: held already")
        },
        Closed {
            is_epic: true,
            ..closed(7, "chore: an epic")
        },
        Closed {
            closed_at: 99,
            ..closed(8, "fix: before industry kept milestones")
        },
        Closed {
            issue_type: Some("Feature".to_owned()),
            ..closed(9, "fix: typed by a person")
        },
    ];
    assert_eq!(joins(&all, 100), vec![1, 2, 5]);
}

fn file(path: &str, text: &str) -> (String, String) {
    (path.to_owned(), text.to_owned())
}

#[test]
fn a_bump_sets_the_one_version_line_of_each_file() {
    let files = [
        file(
            "Cargo.toml",
            "[workspace.package]\nversion = \"0.9.4\"\n\n[dependencies]\nserde = { version = \"1.0.0\" }\n",
        ),
        file("app/VERSION.txt", "version = \"0.9.4\"\r\n"),
    ];
    let out = bump(&files, "version = \"{version}\"", "0.10.0").unwrap();
    assert_eq!(
        out[0].1,
        "[workspace.package]\nversion = \"0.10.0\"\n\n[dependencies]\nserde = { version = \"1.0.0\" }\n"
    );
    assert_eq!(out[1], file("app/VERSION.txt", "version = \"0.10.0\"\r\n"));
}

#[test]
fn a_bump_without_exactly_one_line_changes_nothing() {
    let none = [file("a.toml", "name = \"x\"\n")];
    let two = [file("b.toml", "version = \"0.1.0\"\nversion = \"0.2.0\"\n")];
    let p = "version = \"{version}\"";
    assert!(bump(&none, p, "0.2.0").unwrap_err().contains("a.toml"));
    assert!(bump(&two, p, "0.2.0").unwrap_err().contains("b.toml"));
    let ok = [file("c.toml", "version = \"0.1.0\"\n")];
    assert!(bump(&ok, "version = 1", "0.2.0").is_err());
    assert!(bump(&ok, "{version}{version}", "0.2.0").is_err());
    assert!(bump(&ok, p, "v0.2.0").is_err());
    assert!(bump(&ok, p, "0.2").is_err());
}

#[test]
fn a_milestone_kept_by_hand_counts_by_the_version_its_title_starts_with() {
    assert_eq!(hand_version("1.2"), Some(v("1.2.0")));
    assert_eq!(hand_version("v1.2"), Some(v("1.2.0")));
    assert_eq!(hand_version("v1.2.0"), Some(v("1.2.0")));
    assert_eq!(hand_version("1.2.3"), Some(v("1.2.3")));
    assert_eq!(hand_version("1.2 Ripeä Ilves"), Some(v("1.2.0")));
    assert_eq!(hand_version("v1.1.0 webhooks"), Some(v("1.1.0")));
    assert_eq!(hand_version("1.3.0-rc.1"), Some(v("1.3.0")));
    for none in [
        "Someday",
        "",
        "1",
        "v",
        "1.2.3.4",
        "1.x",
        "release 1.2",
        "01.2",
    ] {
        assert_eq!(hand_version(none), None, "{none:?}");
    }
}

#[test]
fn milestones_kept_by_hand_rank_by_version_then_due_date_then_number() {
    let day = 86_400;
    let mut ranked = [
        ("Someday", None, 9),
        ("Soon", Some(20 * day), 8),
        ("Sooner", Some(10 * day), 12),
        ("v1.10.0", None, 4),
        ("1.2 Ripeä Ilves", None, 3),
        ("1.2.1", None, 7),
        ("Later", None, 5),
    ]
    .map(|(t, due, n)| (hand_rank(t, due, n), t));
    ranked.sort();
    let titles: Vec<&str> = ranked.iter().map(|(_, t)| *t).collect();
    assert_eq!(
        titles,
        [
            "1.2 Ripeä Ilves",
            "1.2.1",
            "v1.10.0",
            "Sooner",
            "Soon",
            "Later",
            "Someday"
        ]
    );
    // Past any real version, and exact in a JavaScript number.
    let none = hand_rank("Someday", None, 9);
    assert_eq!(none.major, NO_VERSION);
    assert!(NO_VERSION < 1 << 53 && none.minor < 1 << 53);
}

#[test]
fn a_prerelease_tag_is_its_version_and_a_stage() {
    assert_eq!(
        Tag::parse("v1.0.0-beta.9"),
        Some(Tag {
            version: v("1.0.0"),
            pre: Some((PreStage::Beta, 9)),
        })
    );
    assert_eq!(Tag::parse("v1.2.3-rc.1").unwrap().to_string(), "1.2.3-rc.1");
    assert_eq!(
        Tag::parse("0.3.0-alpha.0").unwrap().pre,
        Some((PreStage::Alpha, 0))
    );
    assert_eq!(Tag::parse("v0.9.2").unwrap().pre, None);
    for bad in [
        "v1.0.0-beta",
        "v1.0.0-beta.",
        "v1.0.0-beta.01",
        "v1.0.0-beta.1.2",
        "v1.0.0-dev.1",
        "v1.0.0-Beta.1",
        "v1.0.0+build.1",
        "v1.0.0-rc1",
        "v1.0-beta.1",
        "-beta.1",
        "nightly",
    ] {
        assert_eq!(Tag::parse(bad), None, "{bad}");
    }
    // A Version itself stays three numbers.
    assert_eq!(Version::parse("1.0.0-beta.9"), None);
}

#[test]
fn a_final_release_comes_after_its_own_prereleases() {
    let t = |s| Tag::parse(s).unwrap();
    assert!(t("v1.0.0-alpha.3") < t("v1.0.0-beta.1"));
    assert!(t("v1.0.0-beta.2") < t("v1.0.0-beta.10"));
    assert!(t("v1.0.0-beta.10") < t("v1.0.0-rc.1"));
    assert!(t("v1.0.0-rc.1") < t("v1.0.0"));
    assert!(t("v1.0.0") < t("v1.0.1-beta.1"));
    assert!(t("v0.32.0") < t("v1.0.0-alpha.1"));
}

#[test]
fn a_release_tag_wants_the_v() {
    assert_eq!(release_tag("v1.0.0-rc.2"), Tag::parse("1.0.0-rc.2"));
    assert_eq!(release_tag("v0.25.6"), Tag::parse("0.25.6"));
    for bad in [
        "0.25.6",
        "vv0.25.6",
        "v0.25",
        "v0.25.6-pre.1",
        "v01.2.3",
        "main",
    ] {
        assert_eq!(release_tag(bad), None, "{bad}");
    }
}

#[test]
fn the_newest_final_is_by_tag_order_as_written() {
    assert_eq!(
        newest_final(["v0.9.0", "v0.10.0", "v1.0.0-rc.1", "0.11.0"]),
        Some("v0.10.0")
    );
    assert_eq!(newest_final(["v1.0.0-beta.1", "release"]), None);
}

#[test]
fn the_first_version_in_a_text_is_a_v_and_three_numbers() {
    assert_eq!(
        version_in("Release v1.3.0-rc.1, then v1.3.1"),
        Some(("v1.3.0", v("1.3.0")))
    );
    assert_eq!(
        version_in("vnext, v1.2, then v2.0.0.1"),
        Some(("v2.0.0", v("2.0.0")))
    );
    assert_eq!(version_in("v01.2.3 and 1.2.3"), None);
    assert_eq!(version_in("ends in v1.2"), None);
}

#[test]
fn a_prerelease_above_the_last_final_is_the_minor_under_way() {
    let s = standing(&tags(&[
        "v0.31.0",
        "v0.32.0",
        "v1.0.0-beta.8",
        "v1.0.0-beta.9",
    ]));
    assert_eq!(s, Standing::Pre(v("1.0.0")));
    assert_eq!(s.live(), Some(v("1.0.0")));
    assert_eq!(s.base(), v("1.0.0"));
    // The patch press releases the final, never 1.0.1 past it.
    assert_eq!(s.patch(), Some(v("1.0.0")));
    // 1.0 takes the fixes and 1.1 comes next, not 0.32 and 0.33.
    assert_eq!(to_make(&[], s), vec![v("1.0.0"), v("1.1.0"), v("1.2.0")]);
    assert_eq!(
        latest(&tags(&["v0.32.0", "v1.0.0-beta.9"])),
        Some(v("1.0.0"))
    );
    // Milestones left behind at 0.32 and 0.33 close.
    assert_eq!(
        to_close(&[v("0.32.0"), v("0.33.0"), v("1.0.0")], s.base()),
        vec![v("0.32.0"), v("0.33.0")]
    );
}

#[test]
fn a_final_release_beats_its_prereleases_and_a_lower_prerelease_is_passed() {
    let s = standing(&tags(&["v1.0.0-beta.9", "v1.0.0", "v1.0.0-rc.2"]));
    assert_eq!(s, Standing::Released(v("1.0.0")));
    assert_eq!(s.patch(), Some(v("1.0.1")));
    // A prerelease below the highest final changes nothing.
    let s = standing(&tags(&["v0.9.1", "v0.9.0-rc.1", "v0.8.0-beta.3"]));
    assert_eq!(s, at("0.9.1"));
    // A patch's prerelease keeps its minor live.
    let s = standing(&tags(&["v1.0.0", "v1.0.1-rc.1"]));
    assert_eq!(s, Standing::Pre(v("1.0.1")));
    assert_eq!(s.live(), Some(v("1.0.0")));
    assert_eq!(s.patch(), Some(v("1.0.1")));
}

#[test]
fn a_project_without_a_release_tag_starts_at_0_1() {
    for t in [tags(&[]), tags(&["nightly", "v1.0.0-dev.1", "release-3"])] {
        let s = standing(&t);
        assert_eq!(s, Standing::Untagged);
        assert_eq!(s.live(), None);
        assert_eq!(s.base(), v("0.0.0"));
        // No patch before the first release: 0.1.0 is the next one's.
        assert_eq!(s.patch(), None);
        assert_eq!(latest(&t), None);
    }
    let s = Standing::Untagged;
    // No current one, 0.1 under way and 0.2 the backlog.
    assert_eq!(to_make(&[], s), vec![v("0.1.0"), v("0.2.0")]);
    assert_eq!(to_make(&[v("0.1.0")], s), vec![v("0.2.0")]);
    assert!(to_make(&[v("0.1.0"), v("0.2.0")], s).is_empty());
    // Nothing is behind 0.0, so nothing closes.
    assert!(to_close(&[v("0.1.0"), v("0.2.0")], s.base()).is_empty());
    // The first release, 0.1.0, makes 0.1 current: 0.2 is next, and a
    // backlog after it is made (the roll keeps the backlog's name).
    assert_eq!(
        to_make(&[v("0.1.0"), v("0.2.0")], at("0.1.0")),
        vec![v("0.3.0")]
    );
}

#[test]
fn a_bump_replaces_a_prerelease_with_the_final() {
    let files = vec![(
        "Cargo.toml".to_owned(),
        "[package]\nversion = \"1.0.0-beta.9\"\n".to_owned(),
    )];
    let out = bump(&files, "version = \"{version}\"", "1.0.0").unwrap();
    assert_eq!(out[0].1, "[package]\nversion = \"1.0.0\"\n");
    // Industry never bumps to a prerelease.
    assert!(bump(&files, "version = \"{version}\"", "1.0.0-beta.10").is_err());
}

#[test]
fn tags_as_settings_name_them() {
    for good in [
        "v0.8.0",
        "v10.20.30",
        "v1.0.0-rc.1",
        "v0.22.0-rc.10",
        "v1.0.0-beta-2",
        "v1.0.0-beta.1",
        "v1.0.0-rc.2",
    ] {
        assert!(is_tag(good), "{good}");
    }
    for bad in [
        "0.8.0",
        "v0.8",
        "v0.8.0.1",
        "v0.x.0",
        "v0.8.0-",
        "v0.8.0-a b",
        "main",
        "",
    ] {
        assert!(!is_tag(bad), "{bad}");
    }
}
