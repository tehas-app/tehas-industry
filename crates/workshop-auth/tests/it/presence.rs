use workshop_auth::Person;
use workshop_auth::presence::{Act, GONE, Presence, Window};

#[test]
fn names_count_up_per_factory() {
    let mut a = Presence::new();
    let mut b = Presence::new();
    assert_eq!(a.join("w1", 0), "Viewer 1");
    assert_eq!(a.join("w2", 0), "Viewer 2");
    // Another factory counts on its own.
    assert_eq!(b.join("w2", 0), "Viewer 1");
}

#[test]
fn same_viewer_keeps_its_name() {
    let mut p = Presence::new();
    assert_eq!(p.join("w1", 0), "Viewer 1");
    assert_eq!(p.join("w2", 0), "Viewer 2");
    p.leave("w1", 5);
    assert_eq!(p.join("w1", 10), "Viewer 1");
}

#[test]
fn first_act_takes_free_control() {
    let mut p = Presence::new();
    p.join("w1", 0);
    assert_eq!(p.holder(0), None);
    assert_eq!(p.act("w1", 1), Act::Ok { took: true });
    assert_eq!(p.holder(1), Some("Viewer 1".to_string()));
}

#[test]
fn holder_acts_freely() {
    let mut p = Presence::new();
    p.join("w1", 0);
    p.act("w1", 1);
    assert_eq!(p.act("w1", 2), Act::Ok { took: false });
    assert_eq!(p.act("w1", 3), Act::Ok { took: false });
}

#[test]
fn other_is_locked() {
    let mut p = Presence::new();
    p.join("w1", 0);
    p.join("w2", 0);
    p.act("w1", 1);
    assert_eq!(
        p.act("w2", 2),
        Act::Locked {
            holder: "Viewer 1".to_string()
        }
    );
    assert_eq!(p.holder(2), Some("Viewer 1".to_string()));
}

#[test]
fn take_moves_control_and_names_loser() {
    let mut p = Presence::new();
    p.join("w1", 0);
    p.join("w2", 0);
    p.act("w1", 1);
    assert_eq!(p.take("w2", 2), Some("Viewer 1".to_string()));
    assert_eq!(p.holder(2), Some("Viewer 2".to_string()));
    assert_eq!(
        p.act("w1", 3),
        Act::Locked {
            holder: "Viewer 2".to_string()
        }
    );
    // Taking free control, or one's own, makes no loser.
    assert_eq!(p.take("w2", 4), None);
    let mut q = Presence::new();
    q.join("w1", 0);
    assert_eq!(q.take("w1", 1), None);
}

#[test]
fn holder_gone_a_minute_frees_control() {
    let t = 1000;
    let mut p = Presence::new();
    p.join("w1", 0);
    p.join("w2", 0);
    p.act("w1", 1);
    p.leave("w1", t);
    assert_eq!(
        p.act("w2", t + 59),
        Act::Locked {
            holder: "Viewer 1".to_string()
        }
    );
    assert_eq!(p.holder(t + 61), None);
    assert_eq!(p.act("w2", t + 61), Act::Ok { took: true });
    assert_eq!(p.holder(t + 61), Some("Viewer 2".to_string()));
}

#[test]
fn holder_back_in_time_keeps_control() {
    let mut p = Presence::new();
    p.join("w1", 0);
    p.join("w2", 0);
    p.act("w1", 1);
    p.leave("w1", 10);
    p.join("w1", 50);
    assert_eq!(p.holder(500), Some("Viewer 1".to_string()));
}

#[test]
fn here_counts_open_windows() {
    let mut p = Presence::new();
    assert_eq!(p.here(0), 0);
    p.join("w1", 0);
    p.join("w2", 0);
    // A window with two streams, as when it reconnects before the old one
    // closed, is one window.
    p.join("w2", 1);
    assert_eq!(p.here(1), 2);
    p.leave("w2", 2);
    assert_eq!(p.here(2), 2);
    p.leave("w2", 3);
    assert_eq!(p.here(3), 1);
    p.leave("w1", 4);
    assert_eq!(p.here(4), 0);
    // A leave with no stream open changes nothing.
    p.leave("w1", 5);
    assert_eq!(p.here(5), 0);
}

/// One window of two people is two viewers: the second one's stream keeps
/// nothing of the first one's control, which goes as that of any holder who is
/// gone.
#[test]
fn a_window_is_known_by_its_person_too() {
    let of = |login: &str, number: &str| {
        let p = Person::signed_in(login.into(), number.into(), "made-up".into(), i64::MAX);
        Window::of("w1", Some(&p))
    };
    let (a, b) = (of("person-1", "1"), of("person-2", "2"));
    let mut p = Presence::new();
    p.join(a.as_str(), 0);
    p.take(a.as_str(), 0);
    p.leave(a.as_str(), 5);
    p.join(b.as_str(), 6);
    let holder = Some("Viewer 1".to_owned());
    let locked = Act::Locked {
        holder: "Viewer 1".to_owned(),
    };
    assert_eq!(p.act(b.as_str(), 5 + GONE), locked);
    assert_eq!(p.holder(5 + GONE), holder);
    assert_eq!(p.holder(6 + GONE), None);
    assert_eq!(p.act(b.as_str(), 6 + GONE), Act::Ok { took: true });

    // The number is the account's, whatever its login is now. Without one the
    // login says it, and is never taken for a number.
    assert_eq!(of("person-1", "1"), of("renamed", "1"));
    assert_eq!(of("person-1", ""), of("Person-1", ""));
    assert_ne!(of("1", ""), of("person-1", "1"));
    assert_ne!(of("person-1", ""), Window::of("w1", None));
}
