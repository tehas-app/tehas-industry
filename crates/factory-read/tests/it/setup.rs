//! What the commands print that set a reader up, and the running cycle's id.

use factory_read::{
    Body, CertPin, Key, KeyId, KeyName, KeyRow, KeyState, Place, PortWord, running_id,
};
use serde_json::{Value, json};

use crate::samples::{MOST, answer};

#[test]
fn the_certificates_are_read_with_the_factorys_time() {
    let bytes = answer("read-cert-show.sample");
    let show = Body::new(&bytes, MOST).unwrap().cert_show().unwrap();
    assert_eq!(show.state.word, PortWord::Good);
    assert!(show.state.written.unwrap() <= show.now);
    let (current, next) = (show.current.unwrap(), show.next.unwrap());
    assert!(current.made <= show.now && show.now < current.ends);
    assert_ne!(current.pin, next.pin);
    let own = "3b7edf8e096ccdc1250774bdc9aba87581ee2d7578be55c9e46350e5771898cb";
    assert_eq!(current.pin.as_str(), own);

    let bytes = answer("read-cert-show.none");
    let show = Body::new(&bytes, MOST).unwrap().cert_show().unwrap();
    assert_eq!((show.current, show.next), (None, None));
    assert_eq!((show.state.word, show.state.written), (PortWord::New, None));

    let bytes = answer("read-cert-show.old");
    let show = Body::new(&bytes, MOST).unwrap().cert_show().unwrap();
    assert_eq!(show.state.word, PortWord::Old);
    assert_eq!((show.now - show.state.written.unwrap()).num_minutes(), 120);

    let bytes = answer("read-cert-make.sample");
    let made = Body::new(&bytes, MOST).unwrap().cert_made().unwrap();
    assert!(made.new);
    assert_eq!((made.place, &made.cert), (Place::Next, &next));

    let bytes = answer("read-cert-switch.sample");
    let to = Body::new(&bytes, MOST).unwrap().cert_switched().unwrap();
    assert!(to.switched && to.pin == next.pin);
}

#[test]
fn the_keys_are_listed_and_removed_by_their_ids() {
    let bytes = answer("read-key-list.sample");
    let list = Body::new(&bytes, MOST).unwrap().key_list().unwrap();
    let states: Vec<_> = list.keys.iter().map(|k| k.state).collect();
    assert_eq!(states, [KeyState::Good, KeyState::Ended, KeyState::Unknown]);
    assert_eq!(list.keys[0].id, KeyId::new("0a1b2c3d"));
    assert_eq!(list.keys[2].name, KeyName::new("industry-1"));
    assert!(list.keys[1].ends < list.keys[0].ends && list.keys[2].ends.is_none());
    let life = |k: &KeyRow| Some((k.ends? - k.made?).num_days());
    let lives: Vec<_> = list.keys.iter().map(life).collect();
    assert_eq!(lives, [Some(90), Some(90), None]);

    // Those of a closed store, and a list that lacks a key: neither is taken for good.
    let bytes = answer("read-key-list.closed");
    let list = Body::new(&bytes, MOST).unwrap().key_list().unwrap();
    let states: Vec<_> = list.keys.iter().map(|k| k.state).collect();
    assert_eq!(
        states,
        [KeyState::Removed, KeyState::Closed, KeyState::Ended]
    );
    assert!(list.closed.is_some() && list.standing().count() == 2);
    let bytes = answer("read-key-list.short");
    let list = Body::new(&bytes, MOST).unwrap().key_list().unwrap();
    assert!(list.closed.is_none() && list.keys[0].state == KeyState::Good);

    let bytes = answer("read-key-remove.unreadable");
    let gone = Body::new(&bytes, MOST).unwrap().keys_removed().unwrap();
    assert!(gone.unreadable);
    let ids: Vec<_> = gone.removed.iter().map(|k| k.id.clone()).collect();
    assert_eq!(ids, [KeyId::new("4e4e4e4e"), KeyId::new("5f5f5f5f")]);
    let bytes = answer("read-key-remove.sample");
    assert!(
        !Body::new(&bytes, MOST)
            .unwrap()
            .keys_removed()
            .unwrap()
            .unreadable
    );

    // A key whose id and name could not be read.
    let bytes = br#"{"api": 1, "removed": [{}], "keys": [{"state": "unknown"}]}"#;
    let body = Body::new(bytes, MOST).unwrap();
    let (gone, list) = (body.keys_removed().unwrap(), body.key_list().unwrap());
    assert_eq!((&gone.removed[0].id, &gone.removed[0].name), (&None, &None));
    assert_eq!((&list.keys[0].id, &list.keys[0].name), (&None, &None));
}

/// The port is open under the two words that are known to open it, and a
/// word of a later release keeps it shut.
#[test]
fn a_word_of_the_ports_state_that_is_not_known_is_shut() {
    let mut show: Value = serde_json::from_slice(&answer("read-cert-show.sample")).unwrap();
    for (word, is, shut) in [
        ("good", PortWord::Good, false),
        ("new", PortWord::New, false),
        ("old", PortWord::Old, true),
        ("ahead", PortWord::Ahead, true),
        ("missing", PortWord::Missing, true),
        ("clock", PortWord::Clock, true),
        ("Good", PortWord::Unknown, true),
        ("later", PortWord::Unknown, true),
    ] {
        show["state"] = json!({"word": word});
        let bytes = show.to_string().into_bytes();
        let state = Body::new(&bytes, MOST).unwrap().cert_show().unwrap().state;
        assert_eq!((state.word, state.word.is_shut()), (is, shut), "{word}");
        assert_eq!(state.written, None);
    }
}

/// An id goes into a later command, so none reads that is another word there.
#[test]
fn a_keys_id_and_name_have_the_schemas_form() {
    for bad in ["", "--all", "0A1b2c3d", "0a1b2c3", "0a1b2c3d\n", "0a1b2c3g"] {
        assert_eq!(KeyId::new(bad), None, "{bad:?}");
    }
    let long = "n".repeat(65);
    assert!(KeyName::new(&long[1..]).is_some() && KeyName::new("a.b_c-9").is_some());
    for bad in ["", "Watch", "a b", "a\u{9b}", "é", &long] {
        assert_eq!(KeyName::new(bad), None, "{bad:?}");
    }
    for (sample, list) in [
        ("read-key-list.sample", "keys"),
        ("read-key-remove.sample", "removed"),
    ] {
        for (field, bad) in [("id", "--all"), ("name", "a\u{1b}[2J")] {
            let mut answer: Value = serde_json::from_slice(&answer(sample)).unwrap();
            answer[list][0][field] = json!(bad);
            let bytes = answer.to_string().into_bytes();
            let body = Body::new(&bytes, MOST).unwrap();
            let read = body.key_list().is_ok() || body.keys_removed().is_ok();
            assert!(!read, "{sample}: {field} {bad:?} was read");
        }
    }
}

#[test]
fn a_made_key_has_the_id_it_is_removed_by() {
    let mut made: Value = serde_json::from_slice(&answer("read-key-make.sample")).unwrap();
    for (id, good) in [
        (json!("0a1b2c3d"), true),
        (json!("0a1b2c3e"), false),
        (json!(null), false),
    ] {
        made["id"] = id.clone();
        let bytes = made.to_string().into_bytes();
        let read = Body::new(&bytes, MOST).unwrap().key_made();
        assert_eq!(read.is_ok(), good, "{id}");
    }
}

#[test]
fn a_damaged_pin_or_time_fails_the_answer() {
    let good: Value = serde_json::from_slice(&answer("read-cert-show.sample")).unwrap();
    for (at, bad) in [
        ("/current/pin", json!("A".repeat(64))),
        ("/current/pin", json!("a".repeat(63))),
        ("/current/ends", json!("2026-12-30T06:00:00+00:00")),
        ("/current/ends", json!("2026-12-30T06:00:00.5Z")),
        ("/current/ends", json!(1_798_600_000)),
        ("/now", json!("2026-02-30T06:00:00Z")),
        ("/now", json!("+026-12-27T06:00:00Z")),
        ("/now", json!(" 026-12-27T06:00:00Z")),
        ("/now", json!("2026-12-27T 6:00:00Z")),
        ("/now", json!("2026-12-27T06:00:+1Z")),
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
    let bytes = answer("read-key-make.sample");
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
    let mut other: Value = serde_json::from_slice(&answer("read-cert-switch.sample")).unwrap();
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
    assert!(CertPin::new(&"0f".repeat(32)).is_some());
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
