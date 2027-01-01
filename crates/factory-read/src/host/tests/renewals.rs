//! The renewals: whole, cut off at each step, twice at once.

use std::sync::atomic::Ordering::SeqCst;
use std::time::Duration;

use chrono::TimeDelta;

use super::*;
use crate::commands::{KeyId, Place};
use crate::host::pass::TIME;
use crate::host::{Mark, PlaceFault};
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
    assert_eq!((after.pin, after.keys), (before.pin, before.keys));
    assert_eq!(after.waiting, None);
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
    did.push(Did::CertRenewed(after.pin.as_ref().unwrap().pin().clone()));
    assert_eq!(passed, only(&did, &[]));
    assert_ne!(before.pin, after.pin);
    bench.is_settled("a whole renewal").await;
    let again = bench.host().pass(&bench.asked()).await;
    assert_eq!(again, only(&[Did::Compared], &[]));
}

/// Each reader's new key may read what that reader asks for, and nothing else.
#[tokio::test]
async fn a_new_key_has_its_readers_rights_alone() {
    let bench = Bench::new().await;
    bench.all_due();
    for key in &mut bench.world().state().keys {
        key.rights = "status".to_owned();
    }
    assert_eq!(bench.host().pass(&bench.asked()).await.faults, []);
    let road = bench.road();
    for (reader, rights) in [
        (Reader::Watch, "status,events"),
        (Reader::Console, "status,runs,logs"),
        (Reader::Session, "status,events,runs"),
    ] {
        let id = road.keys.of(reader).as_str();
        let state = bench.world().state();
        let key = state.keys.iter().find(|k| k.id == id).unwrap();
        assert_eq!(key.rights, rights, "{reader:?}");
    }
}

/// Seven days left are due, whatever the whole life was; before that, a third.
#[tokio::test]
async fn a_certificate_is_due_at_a_third_of_its_life_or_at_seven_days() {
    let day = TimeDelta::days(1);
    for (life, left, due) in [
        (day * 90, day * 30 - TimeDelta::hours(1), true),
        (day * 90, day * 30 + TimeDelta::hours(1), false),
        (day * 14, day * 7, true),
        (day * 14, day * 7 + TimeDelta::hours(1), false),
    ] {
        let bench = Bench::new().await;
        {
            let mut state = bench.world().state();
            state.certs[0].ends = real_now() + left;
            state.certs[0].made = state.certs[0].ends - life;
        }
        bench.record_as_it_is(bench.world());
        bench.host().pass(&bench.asked()).await;
        let made = bench.world().count("read-cert make");
        assert_eq!(made, usize::from(due), "{life} {left}");
    }
}

/// The end of a pin is put off by no word of the factory, nor by a `make` that
/// gives the waiting one again.
#[tokio::test]
async fn an_end_is_never_put_off() {
    let day = TimeDelta::days(1);
    let bench = Bench::new().await;
    let end = bench.pins()[0].ends();
    for (said, held) in [
        (end + day * 200, end),
        (end - day, end - day),
        (end, end - day),
    ] {
        bench.world().state().certs[0].ends = said;
        bench.host().pass(&bench.asked()).await;
        assert_eq!(bench.pins()[0].ends(), held);
    }

    let bench = Bench::new().await;
    bench.all_due();
    bench.world().state().lies = vec![("read-cert switch", Lie::Exits(1))];
    bench.host().pass(&bench.asked()).await;
    let near = real_now() + day * 5;
    bench.world().state().certs[1].ends = near;
    bench.host().pass(&bench.asked()).await;
    assert_eq!(bench.road().waiting.unwrap().ends(), near);
    bench.world().state().certs[1].ends = near + day * 300;
    let passed = bench.host().pass(&bench.asked()).await;
    let soon = Fault::CertNotTaken(NotTaken::EndsSoon);
    assert_eq!(passed.faults, [soon]);
    assert_eq!(bench.road().waiting.unwrap().ends(), near);
    assert_eq!(bench.world().state().current, Some(0));
}

/// The host was off until the served certificate ended. A renewal that it had
/// begun goes on: the waiting pin was taken while all was good. With none begun
/// it is told, and a person comes.
#[tokio::test]
async fn an_ended_certificate_is_followed_only_by_one_that_waited() {
    const DAYS: i64 = 21 * 24 * 60 * 60;
    for begun in [true, false] {
        let bench = Bench::new().await;
        bench.all_due();
        if begun {
            bench.world().state().lies = vec![("read-cert switch", Lie::Exits(1))];
            bench.host().pass(&bench.asked()).await;
            bench.world().state().lies.clear();
            assert_eq!(bench.pins().len(), 2);
        }
        let before = bench.written(NAME);
        bench.ahead.store(DAYS, SeqCst);
        bench.world().state().ahead = DAYS;
        let passed = bench.host().pass(&bench.asked()).await;
        if begun {
            let new = bench.world().state().certs[1].pin();
            assert_eq!(passed, only(&[Did::CertRenewed(new.clone())], &[]));
            assert_eq!(bench.pins().len(), 1);
            assert_eq!(*bench.pins()[0].pin(), new);
        } else {
            assert_eq!(passed, only(&[], &[Fault::Probe(ProbeFault::Ended)]));
            assert_eq!(bench.written(NAME), before);
            assert_eq!(bench.world().count("read-cert make"), 0);
        }
    }
}

/// A key that the factory listed and does not remove, and one that it says is
/// good for longer than any.
#[tokio::test]
async fn a_factory_that_keeps_a_key_or_makes_it_endless_is_told() {
    let bench = Bench::new().await;
    bench.world().state().keys[1].ends = real_now() + TimeDelta::days(367);
    let passed = bench.host().pass(&bench.asked()).await;
    let endless = Fault::KeyEnd(Reader::Console);
    assert_eq!(passed, only(&[Did::Compared], &[endless]));
    assert_eq!(bench.host().facts(NAME).keys[1].ends, None);

    let bench = Bench::new().await;
    bench.all_due();
    let none = r#"{"api": 1, "removed": []}"#.to_owned();
    bench.world().state().lies = vec![("read-key remove", Lie::Prints(none))];
    let kept: Vec<_> = Reader::ALL.into_iter().map(Fault::KeyNotRemoved).collect();
    for _ in 0..3 {
        let passed = bench.host().pass(&bench.asked()).await;
        assert_eq!(passed.faults, kept);
    }
    assert_eq!(bench.world().state().keys.len(), 6, "keys pile up");
    bench.readers_read("the old keys stay").await;
    bench.world().state().lies.clear();
    assert_eq!(bench.host().pass(&bench.asked()).await.faults, []);
    bench.is_settled("the old keys went").await;
}

/// A second host with a copy of the records has keys of its own names. It
/// clears none of the first one's but the one that its record named.
#[tokio::test]
async fn a_second_host_leaves_the_keys_of_the_first() {
    let bench = Bench::new().await;
    let copy = bench.written(NAME);
    let asked = bench.asked();
    assert_eq!(bench.host().renew_keys(&asked).await.faults, []);
    let first = bench.road().keys;
    let file = bench.records().join(NAME).join("record.json");
    files::write_atomic(&file, &copy, 0o644).unwrap();
    let second = Mark::of(&"1".repeat(32)).unwrap();
    assert_ne!(second, world::mark());
    let passed = bench.host_of(&bench, second).renew_keys(&asked).await;
    assert_eq!(passed.faults, []);
    let state = bench.world().state();
    for reader in Reader::ALL {
        let id = first.of(reader).as_str();
        assert!(state.keys.iter().any(|k| k.id == id), "{reader:?}");
    }
    let mut names: Vec<_> = state.keys.iter().map(|k| k.name.clone()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 6, "{names:?}");
}

/// The mark comes from the system's own id alone, and does not show it.
#[test]
fn a_mark_is_short_and_shows_no_id() {
    let id = "0123456789abcdef".repeat(2);
    let mark = Mark::of(&format!("{id}\n")).unwrap();
    assert_eq!(Some(&mark), Mark::of(&id).as_ref());
    assert!(mark.as_str().len() == 8 && !id.contains(mark.as_str()));
    for bad in ["", "uninitialized", &id[1..], &format!("{id}0")] {
        assert_eq!(Mark::of(bad), None, "{bad:?}");
    }
}

/// Every step at the keys' place hangs, and so does each command that makes or
/// removes: each is left in its time, and another factory waits for nothing.
#[tokio::test(start_paused = true)]
async fn a_pass_with_steps_that_never_end_is_bounded() {
    let bench = Bench::of(&[(NAME, REPO), ("beta", "example/beta")]).await;
    bench.all_due();
    bench.world().state().lies = vec![
        ("read-key make", Lie::Never),
        ("read-key remove", Lie::Never),
        ("read-cert make", Lie::Never),
    ];
    let host = bench.host();
    let (one, two) = (bench.asked(), bench.asked_of(1));
    let start = tokio::time::Instant::now();
    let (slow, (other, took)) = tokio::join!(host.pass(&one), async {
        let other = host.pass(&two).await;
        (other, start.elapsed())
    });
    // One for each key. The certificate's says the same and is told once.
    assert_eq!(slow.faults, vec![Fault::Unasked(Unasked::Slow); 3]);
    let minutes = start.elapsed().as_secs() / 60;
    assert_eq!(minutes, 4, "each of four commands has a minute");
    assert_eq!(other, only(&[Did::Compared], &[]));
    assert!(took < Duration::from_secs(30), "{took:?}");

    bench.world().state().lies.clear();
    bench.stuck.store(true, SeqCst);
    let start = tokio::time::Instant::now();
    let passed = host.pass(&one).await;
    let slow = |reader| Fault::KeyFile(reader, PlaceFault::Slow);
    assert_eq!(passed.faults, Reader::ALL.map(slow));
    assert!(start.elapsed() < Duration::from_secs(5 * 60));
}

/// All of a pass has an end too, however many steps it has.
#[tokio::test(start_paused = true)]
async fn a_whole_pass_is_cut_off_in_its_time() {
    let bench = Bench::new().await;
    bench.all_due();
    // Each step ends just within its own time.
    bench.slow.store(55, SeqCst);
    let start = tokio::time::Instant::now();
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed.faults.last(), Some(&Fault::TooLong));
    assert!(start.elapsed() < TIME + Duration::from_secs(60));
}

/// The make of a renewal gives no answer, and its key lands after the pass or the
/// person's command has ended. The next pass removes it.
#[tokio::test]
async fn a_key_that_lands_after_a_renewal_goes_with_the_next_pass() {
    for is_person in [false, true] {
        let bench = Bench::new().await;
        bench.all_due();
        bench.world().state().lies = vec![("read-key make", Lie::NotRun)];
        let (host, asked) = (bench.host(), bench.asked());
        let passed = match is_person {
            true => host.renew_keys(&asked).await,
            false => host.pass(&asked).await,
        };
        let unheard = Fault::Unasked(Unasked::NotRun);
        assert!(passed.faults.contains(&unheard), "{passed:?}");
        assert!(step_word(&bench).exists(), "nothing tells of the late key");
        bench.world().lands_late(Reader::Console);
        bench.world().state().lies.clear();
        // At once another may still land, and the word stays.
        assert_eq!(host.renew_keys(&asked).await.faults, [], "{is_person}");
        assert!(step_word(&bench).exists(), "it is ended too soon");
        an_hour_later(&bench);
        assert_eq!(host.pass(&asked).await.faults, [], "{is_person}");
        bench.is_settled("the next pass").await;
        assert!(!step_word(&bench).exists(), "the word stays for ever");
    }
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
        // Once a make has begun there is the word that a way back goes by.
        let has_begun = bench.world().count("read-key make") > 0;
        if whole.is_none() && has_begun {
            assert!(step_word(&bench).exists(), "{when}: nothing tells of a key");
        }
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
    // and the switch, before the two reads with the watch's key, and for each
    // reader ten: its folder looked at, its key made, placed in three, and the
    // old one removed in two places.
    assert_eq!(cuts, 8 + 2 + 3 * 10);
}

/// The first pass ended behind the switch, so the trusted pin is the one that
/// the factory has no more. The next pass is cut off at each step too: the
/// readers go over from one pin to the other and are stopped at none.
#[tokio::test]
async fn a_pass_cut_off_behind_a_cut_switch_stops_no_reader() {
    let mut cuts = 0;
    for at in 1.. {
        let bench = Bench::new().await;
        bench.all_due();
        let (host, asked) = (bench.host(), bench.asked());
        bench.world().state().shows = Some(0);
        host.pass(&asked).await;
        bench.world().state().shows = None;
        let old = bench.road().pin.unwrap().pin().clone();
        assert!(bench.road().waiting.is_some());

        let whole = bench.cut.at(at, host.pass(&asked)).await;
        let when = format!("cut at step {at}");
        bench.readers_read(&when).await;
        if let Some(whole) = whole {
            assert_eq!(whole, only(&[Did::PinDropped(old), Did::Compared], &[]));
            break;
        }
        cuts += 1;
        assert_eq!(host.pass(&asked).await.faults, [], "{when}");
        bench.is_settled(&when).await;
    }
    // Before and after the two looks, before the two reads, and each reader's
    // folder looked at.
    assert_eq!(cuts, 4 + 2 + 3);
}

/// The same, and the read behind the switch is not good. The factory's word
/// alone makes the waiting pin the trusted one no more than a yes does: the
/// readers stop, and the next good pass lets them go on with no person.
#[tokio::test]
async fn a_failed_read_behind_a_cut_switch_trusts_no_waiting_pin() {
    for says in [
        None,
        Some(("401 Unauthorized", "{}".to_owned())),
        Some(("200 OK", status_of("example/other"))),
    ] {
        let bench = Bench::new().await;
        bench.all_due();
        let (host, asked) = (bench.host(), bench.asked());
        bench.world().state().shows = Some(0);
        host.pass(&asked).await;
        let new = bench.road().waiting.unwrap();

        // The old certificate is shown still, or the answer is a bad one.
        if says.is_some() {
            bench.world().state().shows = None;
        }
        bench.world().state().says = says.clone();
        let passed = host.pass(&asked).await;
        assert!(!passed.faults.is_empty(), "{says:?}");
        let road = bench.road();
        assert_eq!((road.pin, road.waiting), (None, Some(new)), "{says:?}");
        for reader in Reader::ALL {
            let stopped = bench.reader(reader).reads().unwrap_err();
            assert_eq!(stopped, crate::reads::ReadError::NoPin, "{says:?}");
        }

        bench.world().state().shows = None;
        bench.world().state().says = None;
        assert_eq!(host.pass(&asked).await.faults, [], "{says:?}");
        bench.is_settled("the next good pass").await;
    }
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

/// The port shows the old certificate after the switch. That pass keeps both
/// pins. The next one finds the old pin disowned by the factory's own word and
/// drops it, though its server still shows it and the readers read nothing.
#[tokio::test]
async fn the_old_pin_goes_with_the_read_or_with_the_next_word() {
    let bench = Bench::new().await;
    bench.all_due();
    bench.world().state().shows = Some(0);
    let passed = bench.host().pass(&bench.asked()).await;
    let old = bench.world().state().certs[0].pin();
    let wrong = Fault::Probe(ProbeFault::WrongPin {
        seen: Some(old.clone()),
    });
    assert_eq!(passed.faults, std::slice::from_ref(&wrong));
    assert_eq!(bench.pins().len(), 2);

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
    assert_eq!(bench.pins().len(), 2);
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
    assert_eq!(bench.pins().len(), 1);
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
        assert_eq!(*bench.pins()[0].pin(), served, "{command}");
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
    assert_eq!(bench.pins().len(), 1);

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
        state.keys[1].name = world::names()[0].clone();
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
    // What the factory made for the order, if anything, is not known.
    assert!(step_word(&bench).exists());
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
