//! The renewals: whole, cut off at each step, twice at once.

use std::time::Duration;

use chrono::TimeDelta;

use super::*;
use crate::commands::{KeyId, Place};
use crate::pin::NotTaken;
use crate::record::Reader;

#[tokio::test]
async fn a_pass_with_nothing_due_stamps_the_comparison_alone() {
    let bench = Bench::new().await;
    let before = bench.road();
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed, only(&[Did::Compared], &[]));
    let after = bench.road();
    assert!(after.compared > before.compared);
    assert_eq!((after.pins, after.keys), (before.pins, before.keys));
    assert_eq!(bench.world().count("read-cert make"), 0);
    assert_eq!(bench.world().count("read-key make"), 0);
    bench.is_settled("a quiet pass").await;
}

#[tokio::test]
async fn what_is_due_is_renewed_and_the_old_is_removed() {
    let bench = Bench::new().await;
    bench.all_due();
    let before = bench.road();
    let passed = bench.host().pass(&bench.asked()).await;
    let after = bench.road();
    let mut did = vec![Did::Compared];
    for reader in Reader::ALL {
        let id = after.keys.of(reader).clone();
        assert_ne!(id, *before.keys.of(reader));
        did.push(Did::KeyRenewed(reader, id));
    }
    did.push(Did::CertRenewed(after.pins[0].pin().clone()));
    assert_eq!(passed, only(&did, &[]));
    assert_ne!(before.pins, after.pins);
    bench.is_settled("a whole renewal").await;
    let again = bench.host().pass(&bench.asked()).await;
    assert_eq!(again, only(&[Did::Compared], &[]));
}

/// Cut off before and after each command and each step at the keys' place, the
/// readers read on, and one more pass leaves one pin and one key for each.
#[tokio::test]
async fn a_renewal_cut_off_anywhere_is_ended_by_the_next_pass() {
    let mut cuts = 0;
    for at in 1.. {
        let bench = Bench::new().await;
        bench.all_due();
        let (host, asked) = (bench.host(), bench.asked());
        let whole = bench.cut.at(at, host.pass(&asked)).await;
        let when = format!("cut at step {at}");
        bench.readers_read(&when).await;
        if let Some(whole) = whole {
            assert_eq!(whole.faults, [], "{when}");
            break;
        }
        cuts += 1;
        let next = host.pass(&asked).await;
        assert_eq!(next.faults, [], "{when}");
        bench.is_settled(&when).await;
    }
    // Before and after the looks at the certificates and at the keys, the make
    // and the switch, and for each reader ten: its folder looked at, its key
    // made, placed in three, and the old one removed in two places.
    assert_eq!(cuts, 8 + 3 * 10);
}

#[tokio::test]
async fn two_passes_at_once_renew_once() {
    let bench = Bench::new().await;
    bench.all_due();
    let (host, asked) = (bench.host(), bench.asked());
    let (one, two) = tokio::join!(host.pass(&asked), host.pass(&asked));
    assert_eq!((one.faults, two.faults), (vec![], vec![]));
    assert_eq!(bench.world().count("read-cert make"), 1);
    assert_eq!(bench.world().count("read-key make"), 3);
    bench.is_settled("two passes at once").await;
}

/// A pass that another writer keeps waiting ends, and asked nothing.
#[tokio::test(start_paused = true)]
async fn a_pass_waits_for_another_writer_for_a_bounded_time() {
    let bench = Bench::new().await;
    let held = crate::writing::Writing::take_now(&bench.records(), NAME).unwrap();
    let start = tokio::time::Instant::now();
    let passed = bench.host().pass(&bench.asked()).await;
    let busy = Fault::Record(crate::record::RecordError::Busy);
    assert_eq!(passed, only(&[], &[busy]));
    assert!(start.elapsed() < Duration::from_secs(32));
    assert_eq!(bench.world().count(""), 0);
    // Who only looks waits for nobody.
    assert!(bench.host().facts(NAME).road.is_ok());
    drop(held);
}

/// The port shows the old certificate after the switch: the record keeps both
/// pins, and the old one goes when the factory's word is next held against it.
#[tokio::test]
async fn the_old_pin_goes_only_after_the_new_certificate_was_seen() {
    let bench = Bench::new().await;
    bench.all_due();
    bench.world().state().shows = Some(0);
    let passed = bench.host().pass(&bench.asked()).await;
    let old = bench.world().state().certs[0].pin();
    let wrong = Fault::Probe(ProbeFault::WrongPin {
        seen: Some(old.clone()),
    });
    assert_eq!(passed.faults, std::slice::from_ref(&wrong));
    assert_eq!(bench.road().pins.len(), 2);

    let compared = bench.road().compared;
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed, only(&[Did::PinDropped(old)], &[wrong]));
    assert_eq!(bench.road().compared, compared);

    bench.world().state().shows = None;
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed, only(&[Did::Compared], &[]));
    bench.is_settled("the new certificate is shown").await;
}

/// Between the hold and the switch both pins are in the record. Only the one
/// that the factory says it serves is good then: a port that shows the waiting
/// one does not agree with that word.
#[tokio::test]
async fn a_waiting_certificate_that_is_shown_already_is_no_agreement() {
    let bench = Bench::new().await;
    bench.all_due();
    bench.world().state().lies = vec![("read-cert switch", Lie::Exits(1))];
    bench.host().pass(&bench.asked()).await;
    assert_eq!(bench.road().pins.len(), 2);
    let waits = bench.world().state().certs[1].pin();
    bench.world().state().shows = Some(1);
    let before = bench.written(NAME);
    let passed = bench.host().pass(&bench.asked()).await;
    let seen = Some(waits);
    let wrong = Fault::Probe(ProbeFault::WrongPin { seen });
    assert_eq!(passed, only(&[], &[wrong]));
    assert_eq!(bench.written(NAME), before);
}

/// A certificate for a renewal that ends too soon, or that is the served one
/// again, and a switch to another: none of them comes into the record alone.
#[tokio::test]
async fn a_renewal_that_does_not_fit_changes_no_pin() {
    let bench = Bench::new().await;
    bench.all_due();
    bench.world().state().life = 6;
    let passed = bench.host().pass(&bench.asked()).await;
    let mut faults: Vec<_> = Reader::ALL
        .into_iter()
        .map(|r| Fault::KeyNotTaken(r, NotTaken::EndsSoon))
        .collect();
    faults.push(Fault::CertNotTaken(NotTaken::EndsSoon));
    assert_eq!(passed, only(&[Did::Compared], &faults));
    assert_eq!(bench.road().pins.len(), 1);
    assert_eq!(bench.world().state().keys.len(), 3);
    assert_eq!(names_in(&bench.keys()).len(), 3);
    assert_eq!(bench.world().count("read-cert switch"), 0);
    bench.readers_read("what is made ends too soon").await;

    let bench = Bench::new().await;
    bench.all_due();
    let served = bench.world().state().certs[0].pin();
    for (command, field) in [("read-cert make", "current"), ("read-cert switch", "next")] {
        let made = format!(
            r#"{{"api": 1, "as": "{field}", "new": true, "switched": true, "pin": "{}",
                "made": "2026-12-27T22:30:00Z", "ends": "2099-03-27T22:30:00Z",
                "certificate": ""}}"#,
            served.as_str()
        );
        bench.world().state().lies = vec![(command, Lie::Prints(made))];
        let passed = bench.host().pass(&bench.asked()).await;
        assert_eq!(passed.faults, [Fault::Contradicts], "{command}");
        assert_eq!(*bench.road().pins[0].pin(), served, "{command}");
    }
    bench.world().state().lies.clear();
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed.faults, []);
    bench.is_settled("the factory tells the truth again").await;
}

/// A certificate that waits and that no renewal of this host asked for is
/// told and not taken, until a renewal is due and the factory gives it again.
#[tokio::test]
async fn a_waiting_certificate_is_taken_only_by_a_renewal_that_is_due() {
    let bench = Bench::new().await;
    let args = ["read-cert", "make", "--json"].map(str::to_owned);
    factory_api::factory::Backend::run(&bench, NAME, &args)
        .await
        .unwrap();
    let waits = bench.world().state().certs[1].pin();
    let passed = bench.host().pass(&bench.asked()).await;
    let strange = Fault::StrangePin {
        pin: waits.clone(),
        place: Place::Next,
    };
    assert_eq!(passed, only(&[Did::Compared], &[strange]));
    assert_eq!(bench.road().pins.len(), 1);

    bench.all_due();
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed.faults, []);
    assert_eq!(passed.did.last(), Some(&Did::CertRenewed(waits)));
    bench.is_settled("the waiting one was given again").await;
}

/// An ended key is renewed, though the read with it was refused. One that the
/// factory has not, or does not know all of, is told and gets no successor.
#[tokio::test]
async fn a_key_that_was_removed_gets_no_new_one_by_itself() {
    let bench = Bench::new().await;
    bench.world().state().keys[0].state = "ended";
    let passed = bench.host().pass(&bench.asked()).await;
    let new = bench.road().keys.watch;
    assert_eq!(
        passed,
        only(&[Did::KeyRenewed(Reader::Watch, new), Did::Compared], &[])
    );
    bench.is_settled("an ended key").await;

    let bench = Bench::new().await;
    bench.all_due();
    let before = bench.written(NAME);
    let all = std::mem::take(&mut bench.world().state().keys);
    let passed = bench.host().pass(&bench.asked()).await;
    let gone: Vec<_> = Reader::ALL.into_iter().map(Fault::KeyGone).collect();
    assert_eq!(passed, only(&[], &gone));
    assert_eq!(bench.written(NAME), before);
    assert_eq!(bench.world().count("read-key make"), 0);
    assert_eq!(bench.world().count("read-cert make"), 0);

    // The same by a person's word.
    let passed = bench.host().renew_keys(&bench.asked()).await;
    assert_eq!(passed.faults, []);
    bench.is_settled("a person gave new keys").await;
    drop(all);

    let bench = Bench::new().await;
    bench.world().state().keys[1].state = "later";
    let passed = bench.host().pass(&bench.asked()).await;
    let unknown = Fault::KeyUnknown(Reader::Console);
    assert_eq!(passed, only(&[Did::Compared], &[unknown]));
    assert_eq!(bench.world().count("read-key make"), 0);
}

/// A new key that the port refuses is taken back, and the old one goes on.
#[tokio::test]
async fn a_new_key_that_does_not_read_is_taken_back() {
    let bench = Bench::new().await;
    {
        let mut state = bench.world().state();
        let ends = real_now() + TimeDelta::days(1);
        state.keys[2].ends = ends;
        // Made, and not kept.
        let lost = format!(
            r#"{{"api": 1, "id": "0dd0dd00", "key": "{}", "made": "2026-12-27T22:30:00Z",
                "ends": "{}"}}"#,
            key("0dd0dd00"),
            crate::time::text(real_now() + TimeDelta::days(90)),
        );
        state.lies = vec![("read-key make", Lie::Prints(lost))];
    }
    let before = bench.road();
    let passed = bench.host().pass(&bench.asked()).await;
    let refused = Fault::Probe(ProbeFault::KeyRefused(401));
    assert_eq!(passed, only(&[Did::Compared], &[refused]));
    assert_eq!(bench.road().keys, before.keys);
    assert_eq!(bench.world().count("read-key remove 0dd0dd00"), 1);
    assert_eq!(names_in(&bench.keys()).len(), 3);
    bench.readers_read("a key that was not kept").await;
}

/// A list that calls another reader's key a left one of this reader does not
/// get it removed, and a made key with an id that is in use is none.
#[tokio::test]
async fn a_key_that_the_record_names_is_never_cleared() {
    let bench = Bench::new().await;
    let console = bench.road().keys.console;
    {
        let mut state = bench.world().state();
        state.keys[1].name = NAMES[0].to_owned();
        state.keys[2].ends = real_now() + TimeDelta::days(1);
        let again = format!(
            r#"{{"api": 1, "id": "{0}", "key": "{1}", "made": "2026-12-27T22:30:00Z",
                "ends": "2027-03-27T22:30:00Z"}}"#,
            console.as_str(),
            key(console.as_str()),
        );
        state.lies = vec![("read-key make", Lie::Prints(again))];
    }
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed, only(&[Did::Compared], &[Fault::Contradicts]));
    assert_eq!(bench.world().count("read-key remove"), 0);
    bench.readers_read("a list that lies").await;
}

/// No key is in an argument, a text, a debug form, or a file but its own, in a
/// whole renewal and in one whose answers hold the key in the wrong place.
#[tokio::test]
async fn a_key_is_nowhere_but_in_its_file() {
    let secret = "made-up_made-up_";
    for lie in [
        None,
        Some(format!(r#"{{"api": 1, "id": "{}"}}"#, key("0dd0dd00"))),
        Some(key("0dd0dd00")),
    ] {
        let bench = Bench::new().await;
        bench.all_due();
        let lies = lie.map(|text| ("read-key make", Lie::Prints(text)));
        bench.world().state().lies = lies.into_iter().collect();
        let passed = bench.host().pass(&bench.asked()).await;
        let mut said = format!("{passed:?} {:?}", bench.host().facts(NAME));
        for fault in &passed.faults {
            said += &fault.to_string();
        }
        said += &bench.world().state().ran.join("\n");
        assert!(!said.contains(secret), "{said}");
        for folder in [bench.records(), bench.dir().to_owned()] {
            for name in names_in(&folder) {
                let text = std::fs::read_to_string(folder.join(&name)).unwrap_or_default();
                assert!(!text.contains(secret), "{name}");
            }
        }
        for name in names_in(&bench.keys()) {
            let (_, id) = name.rsplit_once('.').unwrap();
            assert!(KeyId::new(id).is_some(), "{name} is no key's file");
        }
    }
}
