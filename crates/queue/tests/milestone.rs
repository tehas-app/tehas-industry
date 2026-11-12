use std::collections::BTreeSet;

use queue::milestone::{
    Closed, Name, Version, WINDOW, adjectives, animals, bump, history as history_of, joins, later,
    latest, majors, next_name, parse_title, title, to_close, to_make,
};

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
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
fn a_major_only_on_a_persons_press() {
    // Industry's own next is always a minor, however high the minor goes.
    assert_eq!(v("0.99.3").next_minor(), v("0.100.0"));
    assert_eq!(to_make(&[], v("0.99.3")), vec![v("0.99.0"), v("0.100.0")]);
    // A person made the next one a major: it counts as the next.
    assert_eq!(v("0.9.2").next_major(), v("1.0.0"));
    assert_eq!(to_make(&[v("0.9.0"), v("1.0.0")], v("0.9.2")), vec![]);
}

#[test]
fn there_is_always_a_current_and_a_next() {
    assert_eq!(to_make(&[], v("0.9.0")), vec![v("0.9.0"), v("0.10.0")]);
    assert_eq!(to_make(&[v("0.9.0")], v("0.9.1")), vec![v("0.10.0")]);
    assert_eq!(to_make(&[v("0.9.0"), v("0.10.0")], v("0.9.4")), vec![]);
    // 0.10 was released: it is the current one now, and 0.11 comes next.
    assert_eq!(to_make(&[v("0.10.0")], v("0.10.0")), vec![v("0.11.0")]);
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
fn a_later_milestone_follows_the_last_open_one() {
    let latest = v("0.9.2");
    assert_eq!(later(&[v("0.9.0"), v("0.10.0")], latest), v("0.11.0"));
    assert_eq!(
        later(&[v("0.9.0"), v("0.10.0"), v("0.11.0")], latest),
        v("0.12.0")
    );
    // Nothing past the current one yet: the plan is the next one.
    assert_eq!(later(&[v("0.9.0")], latest), v("0.10.0"));
    assert_eq!(later(&[], latest), v("0.10.0"));
    // An old milestone left open counts for nothing.
    assert_eq!(later(&[v("0.7.0"), v("0.9.0")], latest), v("0.10.0"));
    // After a major the plan is its next minor.
    assert_eq!(later(&[v("0.9.0"), v("1.0.0")], latest), v("1.1.0"));
}

#[test]
fn a_major_moves_the_later_milestones_with_it_in_order() {
    let latest = v("0.9.2");
    assert_eq!(
        majors(&[v("0.9.0"), v("0.11.0"), v("0.10.0"), v("0.13.0")], latest),
        vec![
            (v("0.10.0"), v("1.0.0")),
            (v("0.11.0"), v("1.1.0")),
            (v("0.13.0"), v("1.2.0")),
        ]
    );
    assert_eq!(
        majors(&[v("0.9.0"), v("0.10.0")], latest),
        vec![(v("0.10.0"), v("1.0.0"))]
    );
    assert!(majors(&[v("0.9.0")], latest).is_empty(), "no next one");
    assert!(
        majors(&[v("0.9.0"), v("1.0.0"), v("1.1.0")], latest).is_empty(),
        "a major already"
    );
}
