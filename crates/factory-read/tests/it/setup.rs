//! What the commands print that set a reader up, and the running cycle's id.

use factory_read::{Body, Key, KeyRow, KeyState, Pin, Place, running_id};
use serde_json::{Value, json};

use crate::samples::{MOST, answer};

#[test]
fn the_certificates_are_read_with_the_factorys_time() {
    let bytes = answer("read-cert-show.full");
    let show = Body::new(&bytes, MOST).unwrap().cert_show().unwrap();
    let (current, next) = (show.current.unwrap(), show.next.unwrap());
    assert!(current.made < show.now && show.now < current.ends);
    assert_ne!(current.pin, next.pin);
    assert_eq!(current.pin.as_str(), "a".repeat(64));

    let bytes = answer("read-cert-show.empty");
    let show = Body::new(&bytes, MOST).unwrap().cert_show().unwrap();
    assert_eq!((show.current, show.next), (None, None));

    let bytes = answer("read-cert-make.full");
    let made = Body::new(&bytes, MOST).unwrap().cert_made().unwrap();
    assert!(made.new);
    assert_eq!((made.place, &made.cert), (Place::Next, &next));

    let bytes = answer("read-cert-switch.full");
    let to = Body::new(&bytes, MOST).unwrap().cert_switched().unwrap();
    assert!(to.switched && to.pin == next.pin);
}

#[test]
fn the_keys_are_listed_and_removed_by_their_ids() {
    let bytes = answer("read-key-list.full");
    let list = Body::new(&bytes, MOST).unwrap().key_list().unwrap();
    let states: Vec<_> = list.keys.iter().map(|k| k.state).collect();
    assert_eq!(states, [KeyState::Ended, KeyState::Good, KeyState::Unknown]);
    assert_eq!(list.keys[1].id.as_deref(), Some("0a1b2c3d"));
    assert!(list.keys[0].ends < list.keys[1].ends && list.keys[2].ends.is_none());
    let life = |k: &KeyRow| Some((k.ends? - k.made?).num_days());
    let lives: Vec<_> = list.keys.iter().map(life).collect();
    assert_eq!(lives, [Some(90), Some(90), None]);

    let bytes = answer("read-key-remove.full");
    let gone = Body::new(&bytes, MOST).unwrap().keys_removed().unwrap();
    assert!(gone.unreadable);
    assert_eq!(gone.removed[0].id.as_deref(), Some("0a1b2c3d"));
    assert_eq!(gone.removed[1].id, None);
}

#[test]
fn a_damaged_pin_or_time_fails_the_answer() {
    let good: Value = serde_json::from_slice(&answer("read-cert-show.full")).unwrap();
    for (at, bad) in [
        ("/current/pin", json!("A".repeat(64))),
        ("/current/pin", json!("a".repeat(63))),
        ("/current/ends", json!("2026-12-30T06:00:00+00:00")),
        ("/current/ends", json!("2026-12-30T06:00:00.5Z")),
        ("/current/ends", json!(1_798_600_000)),
        ("/now", json!("2026-02-30T06:00:00Z")),
        ("/now", json!(null)),
        ("/next", json!({})),
    ] {
        let mut answer = good.clone();
        *answer.pointer_mut(at).unwrap() = bad.clone();
        let bytes = answer.to_string().into_bytes();
        let read = Body::new(&bytes, MOST).unwrap().cert_show();
        assert!(read.is_err(), "{at} {bad} was read");
    }
}

#[test]
fn a_key_is_in_no_text_but_its_own() {
    let bytes = answer("read-key-make.full");
    let body = Body::new(&bytes, MOST).unwrap();
    let made = body.key_made().unwrap();
    let secret = "SAMPLE-";
    assert!(made.key.secret().contains(secret));
    assert_eq!(made.key.id(), "0a1b2c3d");
    assert_eq!((made.ends - made.made).num_days(), 90);
    assert!(!format!("{made:?} {body:?}").contains(secret));

    // The same answer with the key where another field is, or cut.
    let good: Value = serde_json::from_slice(&bytes).unwrap();
    let key = good["key"].as_str().unwrap();
    for (field, bad) in [("ends", key), ("key", &key[..key.len() - 1])] {
        let mut answer = good.clone();
        answer[field] = json!(bad);
        let bytes = answer.to_string().into_bytes();
        let error = Body::new(&bytes, MOST).unwrap().key_made().unwrap_err();
        assert!(!format!("{error} {error:?}").contains(secret), "{error:?}");
    }
    let mut other: Value = serde_json::from_slice(&answer("read-cert-switch.full")).unwrap();
    other["switched"] = json!(key);
    let bytes = other.to_string().into_bytes();
    let error = Body::new(&bytes, MOST)
        .unwrap()
        .cert_switched()
        .unwrap_err();
    assert!(!format!("{error} {error:?}").contains(secret), "{error:?}");
}

#[test]
fn a_pin_and_a_key_have_one_form() {
    assert!(Pin::new(&"0f".repeat(32)).is_some());
    let secret = "a-_Z".repeat(10) + "abc";
    assert!(Key::new(&format!("tehasr_0a1b2c3d_{secret}")).is_some());
    for bad in [
        String::new(),
        secret.clone(),
        format!("tehas_0a1b2c3d_{secret}"),
        format!("tehasr_0A1b2c3d_{secret}"),
        format!("tehasr_0a1b2c3_{secret}"),
        format!("tehasr_0a1b2c3d_{secret}a"),
        format!("tehasr_0a1b2c3d_{}\n", &secret[1..]),
        format!("tehasr_éééé_{secret}"),
    ] {
        assert!(Key::new(&bad).is_none(), "{bad:?}");
    }
}

#[test]
fn a_running_cycles_id_holds_its_start_in_seconds() {
    assert_eq!(
        running_id(12, "2026-10-20T08:46:07Z").as_deref(),
        Some("work-12-1792485967")
    );
    for (issue, start) in [
        (0, "2026-10-20T08:46:07Z"),
        (1_000_000_000, "2026-10-20T08:46:07Z"),
        (12, "1792485967"),
        (12, "2026-10-2T8:46:07Z"),
        (12, "2026-10-20 08:46:07Z"),
        (12, "2026-10-20T08:46:07.5Z"),
        (12, "1969-12-31T23:59:59Z"),
        (12, ""),
    ] {
        assert_eq!(running_id(issue, start), None, "{issue} {start}");
    }
}
