use queue::fields::{Changes, Fields, Link, Options, Place, retract, type_of};
use queue::graph::{Graph, would_cycle};

/// `queue::fields::fields` for ticket 1, with no other links.
fn fields(title: &str, place: &Place, now: &Fields, o: &Options) -> Changes {
    queue::fields::fields(1, title, place, now, o, &mut Graph::default())
}

fn options() -> Options {
    Options {
        types: vec!["Task".into(), "Bug".into(), "Feature".into()],
        retract: true,
    }
}

/// An open link, the App's when `by_app`.
fn link(number: u64, by_app: bool) -> Link {
    Link {
        number,
        open: true,
        by_app,
    }
}

#[test]
fn feat_is_feature_fix_is_bug_the_rest_task() {
    let t = options().types;
    for (title, want) in [
        ("feat: a page", "Feature"),
        ("feat(ticket): a page", "Feature"),
        ("feat!: a break", "Feature"),
        ("Feat: a page", "Feature"),
        ("fix(dispatch): a crash", "Bug"),
        ("chore: tidy", "Task"),
        ("docs: words", "Task"),
        ("refactor: x", "Task"),
        ("A plain title", "Task"),
        ("Ticket view page + chat with history", "Task"),
    ] {
        assert_eq!(type_of(title, false, &t), want, "{title}");
    }
}

#[test]
fn an_epic_is_epic_only_when_the_organisation_has_it() {
    assert_eq!(type_of("Epic: x", true, &options().types), "Feature");
    let mut t = options().types;
    t.push("Epic".into());
    assert_eq!(type_of("Epic: x", true, &t), "Epic");
}

#[test]
fn a_type_set_by_hand_is_kept() {
    let now = Fields {
        issue_type: Some("Bug".into()),
        type_by_person: true,
        ..Fields::default()
    };
    assert_eq!(
        fields("feat: x", &Place::default(), &now, &options()).issue_type,
        None
    );
    let now = Fields {
        issue_type: Some("Bug".into()),
        ..Fields::default()
    };
    assert_eq!(
        fields("feat: x", &Place::default(), &now, &options())
            .issue_type
            .as_deref(),
        Some("Feature")
    );
}

#[test]
fn a_type_the_organisation_lacks_changes_nothing() {
    let o = Options {
        types: vec!["Task".into()],
        ..Options::default()
    };
    assert_eq!(
        fields("fix: x", &Place::default(), &Fields::default(), &o).issue_type,
        None
    );
}

#[test]
fn what_the_ticket_waits_on_becomes_blocked_by() {
    let place = Place {
        waits_on: vec![423, 424],
        ..Place::default()
    };
    let now = Fields {
        blocked_by: vec![link(423, false), link(7, false)],
        ..Fields::default()
    };
    let c = fields("x", &place, &now, &options());
    assert_eq!(
        c.add_blocked_by,
        vec![424],
        "a link a person made stays, one there is not added twice"
    );
}

#[test]
fn a_ticket_in_step_changes_nothing() {
    let place = Place::default();
    let now = Fields {
        issue_type: Some("Feature".into()),
        ..Fields::default()
    };
    assert_eq!(
        fields("feat: x", &place, &now, &options()),
        Changes::default()
    );
    assert!(fields("feat: x", &place, &now, &options()).is_empty());
}

// --- retracting the App's links ---

#[test]
fn only_an_app_link_no_marker_names_is_retracted() {
    let now = Fields {
        blocked_by: vec![
            link(10, true),  // the App's, named: stays
            link(11, true),  // the App's, named by nothing: goes
            link(12, false), // a person's, named by nothing: stays
            Link {
                number: 13,
                open: false,
                by_app: true,
            }, // the App's to a closed issue: holds nothing, stays
        ],
        ..Fields::default()
    };
    let place = Place {
        waits_on: vec![10, 11, 12],
        named: Some(vec![10]),
        ..Place::default()
    };
    let c = fields("chore: x", &place, &now, &options());
    assert_eq!(c.remove_blocked_by, [11]);
    assert!(c.add_blocked_by.is_empty(), "{c:?}");
}

#[test]
fn nothing_is_retracted_unless_on_and_every_marker_reads() {
    let now = Fields {
        blocked_by: vec![link(11, true)],
        ..Fields::default()
    };
    let unread = Place {
        named: None,
        ..Place::default()
    };
    assert!(retract(&unread, &now, &options()).is_empty());
    let read = Place {
        named: Some(vec![]),
        ..Place::default()
    };
    assert_eq!(retract(&read, &now, &options()), [11]);
    let off = Options {
        retract: false,
        ..options()
    };
    assert!(retract(&read, &now, &off).is_empty());
    let c = fields("chore: x", &read, &now, &off);
    assert!(c.remove_blocked_by.is_empty(), "{c:?}");
}

#[test]
fn a_person_s_link_is_never_retracted() {
    // Whatever names it or not, and whatever the setting.
    for named in [None, Some(vec![]), Some(vec![5])] {
        let now = Fields {
            blocked_by: vec![link(11, false)],
            ..Fields::default()
        };
        let place = Place {
            named,
            ..Place::default()
        };
        assert!(retract(&place, &now, &options()).is_empty());
    }
}

// --- cycles ---

#[test]
fn a_link_that_would_close_a_cycle_is_not_added_and_says_the_cycle() {
    // 2 waits on 3, 3 on 4: a link of 4 to 2 would close 4 -> 2 -> 3 -> 4.
    let mut g = Graph::default();
    g.add(2, 3);
    g.add(3, 4);
    let place = Place {
        waits_on: vec![2, 9],
        ..Place::default()
    };
    let c = queue::fields::fields(
        4,
        "chore: x",
        &place,
        &Fields::default(),
        &options(),
        &mut g,
    );
    assert_eq!(c.add_blocked_by, [9]);
    assert_eq!(c.cycles, [vec![4, 2, 3, 4]]);
    assert!(g.has(4, 9), "the link added joins the graph");
    assert!(!g.has(4, 2));
    // A cycle alone writes nothing.
    let only = Place {
        waits_on: vec![2],
        ..Place::default()
    };
    let typed = Fields {
        issue_type: Some("Task".into()),
        ..Fields::default()
    };
    let c = queue::fields::fields(4, "chore: x", &only, &typed, &options(), &mut g);
    assert!(c.is_empty() && c.cycles.len() == 1, "{c:?}");
}

#[test]
fn two_adds_in_one_pass_cannot_make_a_cycle_between_them() {
    let mut g = Graph::default();
    let waits = |on| Place {
        waits_on: vec![on],
        ..Place::default()
    };
    let none = Fields::default();
    let a = queue::fields::fields(5, "x", &waits(6), &none, &options(), &mut g);
    let b = queue::fields::fields(6, "x", &waits(5), &none, &options(), &mut g);
    assert_eq!(a.add_blocked_by, [6]);
    assert!(b.add_blocked_by.is_empty());
    assert_eq!(b.cycles, [vec![6, 5, 6]]);
}

#[test]
fn would_cycle_finds_only_a_path_back() {
    let mut g = Graph::default();
    assert_eq!(would_cycle(&g, 1, 1), Some(vec![1, 1]));
    assert_eq!(would_cycle(&g, 1, 2), None);
    g.add(2, 3);
    g.add(3, 1);
    g.add(2, 7);
    assert_eq!(would_cycle(&g, 1, 2), Some(vec![1, 2, 3, 1]));
    assert_eq!(would_cycle(&g, 2, 1), None, "1 waits on nothing");
    g.remove(3, 1);
    assert_eq!(would_cycle(&g, 1, 2), None);
}

#[test]
fn a_cycle_is_said_once_while_it_stands() {
    let mut r = Refused::default();
    let c = vec![4, 2, 3, 4];
    assert_eq!(r.cycles(std::slice::from_ref(&c)), std::slice::from_ref(&c));
    assert!(r.cycles(std::slice::from_ref(&c)).is_empty());
    // Another way round is news.
    let other = vec![4, 2, 5, 4];
    assert_eq!(
        r.cycles(std::slice::from_ref(&other)),
        std::slice::from_ref(&other)
    );
    // Gone, then back: news again.
    assert!(r.cycles(&[]).is_empty());
    assert!(r.is_empty());
    assert_eq!(r.cycles(std::slice::from_ref(&other)), [other]);
}

// --- refused links ---

use queue::fields::{REFUSED_HOLD_SECS, Refused};

const NOW: i64 = 1_800_000_000;

#[test]
fn a_refused_link_is_held_while_nothing_changes() {
    let mut r = Refused::default();
    assert!(!r.holds(72, 70, "a", NOW));
    assert!(
        r.refused(72, 70, "a".into(), NOW),
        "the first refusal is news"
    );
    assert!(r.holds(72, 70, "a", NOW + 1));
    assert!(r.holds(72, 70, "a", NOW + REFUSED_HOLD_SECS - 1));
    assert!(!r.holds(72, 70, "a", NOW + REFUSED_HOLD_SECS));
    // Only that pair.
    assert!(!r.holds(72, 71, "a", NOW));
    assert!(!r.holds(70, 72, "a", NOW));
}

#[test]
fn a_change_to_either_issue_lets_the_link_be_tried_again() {
    let mut r = Refused::default();
    r.refused(72, 70, "a".into(), NOW);
    assert!(!r.holds(72, 70, "b", NOW + 1));
    assert!(
        r.refused(72, 70, "b".into(), NOW + 1),
        "refused again after a change is news"
    );
    assert!(
        !r.refused(72, 70, "b".into(), NOW + 2),
        "the same refusal is not news"
    );
}

#[test]
fn a_clock_that_went_back_still_holds() {
    let mut r = Refused::default();
    r.refused(72, 70, "a".into(), NOW);
    assert!(r.holds(72, 70, "a", NOW - 600));
}

#[test]
fn what_is_not_wanted_or_held_any_more_is_forgotten() {
    let mut r = Refused::default();
    r.refused(72, 70, "a".into(), NOW);
    r.refused(73, 70, "a".into(), NOW);
    r.forget(|issue, _| issue == 72, NOW + 1);
    assert_eq!(r.len(), 1);
    assert!(r.holds(72, 70, "a", NOW + 1));
    r.forget(|_, _| true, NOW + REFUSED_HOLD_SECS);
    assert!(r.is_empty());
}

// --- what the markers name ---

#[test]
fn every_marker_of_every_comment_and_the_body_is_named() {
    let issue = serde_json::json!({
        "body": "Needs the parser. tehas:blocked by=7",
        "comments": {"nodes": [
            {"body": "<!-- tehas:blocked by=3,4 --> and later <!-- tehas:blocked by=5 -->"},
            {"body": "The tehas:blocked marker, in prose, names nothing."},
            {"author": {"login": "someone"}, "body": "<!-- tehas:blocked by=4 -->"},
        ]},
    });
    assert_eq!(queue::blocked::named(&issue), Some(vec![3, 4, 5, 7]));
    assert_eq!(
        queue::blocked::named(&serde_json::json!({})),
        Some(vec![]),
        "no marker names nothing"
    );
}

#[test]
fn a_marker_that_does_not_read_names_nothing_for_sure() {
    for bad in [
        "<!-- tehas:blocked by=012 -->",
        "<!-- tehas:blocked -->",
        "<!-- tehas:blocked by=3 --> then <!-- tehas:blocked by=x -->",
    ] {
        let issue = serde_json::json!({"comments": {"nodes": [{"body": bad}]}});
        assert_eq!(queue::blocked::named(&issue), None, "{bad}");
    }
}
