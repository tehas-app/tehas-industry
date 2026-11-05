use std::collections::BTreeSet;

use queue::milestone::{Name, Version, WINDOW, adjectives, animals, next_name, title, to_make};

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
