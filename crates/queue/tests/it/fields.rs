use queue::fields::{Changes, Fields, Options, Place, fields, type_of};

fn options() -> Options {
    Options {
        types: vec!["Task".into(), "Bug".into(), "Feature".into()],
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
    };
    assert_eq!(
        fields("fix: x", &Place::default(), &Fields::default(), &o).issue_type,
        None
    );
}

#[test]
fn an_epic_s_order_becomes_blocked_by() {
    let place = Place {
        waits_on: vec![423, 424],
        ..Place::default()
    };
    let now = Fields {
        blocked_by: vec![423, 7],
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
