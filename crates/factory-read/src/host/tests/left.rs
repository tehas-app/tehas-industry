//! Keys of this host's that are left at a factory, in each state that it lists: what
//! a way back, a first step and a pass ask of it.

use super::*;
use crate::host::{Command, remove_keys};
use crate::record::{Reader, Record};
use crate::writing::Writing;
use world::mark;

const FIRST: &str = "0a0a0a0a";
const BEHIND: [&str; 2] = ["0b0b0b0b", "0c0c0c0c"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum By {
    WayBack,
    FirstStep,
    Pass,
}

/// One key in the state `first` and two good ones behind it, and what is done `by`.
/// Gives the faults.
async fn cleared(bench: &Bench, by: By, first: &'static str) -> Vec<Fault> {
    if by == By::FirstStep {
        bench.world().state().keys.clear();
        std::fs::remove_file(bench.records().join(NAME).join("record.json")).unwrap();
        let held = Writing::take_now(&bench.records(), NAME).unwrap();
        Record::first_mcp(&held, crate::Before::NoKey, real_now()).unwrap();
        for file in names_in(&bench.keys()) {
            std::fs::remove_file(bench.keys().join(file)).unwrap();
        }
    }
    bench.world().has_key(Reader::Watch, FIRST, first);
    for id in BEHIND {
        bench.world().has_key(Reader::Watch, id, "good");
    }
    match by {
        By::WayBack => {
            let left = remove_keys(bench, &[NAME.to_owned()], &mark()).await;
            left.into_iter().map(|(_, why)| why).collect()
        }
        // A look would be the one list that shows a removed key.
        By::FirstStep => {
            let host = bench.host();
            let (keys, going) = {
                let mut state = bench.world().state();
                (state.keys.clone(), std::mem::take(&mut state.going))
            };
            let yes = host.first_offer(NAME).await.unwrap();
            {
                let mut state = bench.world().state();
                (state.keys, state.going) = (keys, going);
            }
            let at = bench.world().at;
            host.begin_https(&bench.asked(), &yes, at).await.faults
        }
        By::Pass => bench.host().pass(&bench.asked()).await.faults,
    }
}

fn is_there(bench: &Bench, id: &str) -> bool {
    bench.world().state().keys.iter().any(|k| k.id == id)
}

/// The good keys behind the first are asked to go whatever that one is, and whatever
/// comes of it. One that was taken out before is asked nothing; each other one stands in
/// the store and is.
#[tokio::test]
async fn no_state_of_one_key_keeps_the_good_ones_behind_it() {
    for by in [By::WayBack, By::FirstStep, By::Pass] {
        for first in ["removed", "ended", "closed", "unknown", "a-later-word"] {
            for is_refused in [false, true] {
                let when = format!("{by:?}, {first}, refused: {is_refused}");
                let bench = Bench::new().await;
                if is_refused {
                    let lie = ("read-key remove 0a0a0a0a", Lie::Exits(1));
                    bench.world().state().lies = vec![lie];
                }
                let faults = cleared(&bench, by, first).await;
                for id in BEHIND {
                    assert!(!is_there(&bench, id), "{when}: {id} stays, {faults:?}");
                }
                let asked = bench.world().count("read-key remove 0a0a0a0a");
                let is_gone = first == "removed";
                assert_eq!(asked > 0, !is_gone, "{when}");
                let refused =
                    Fault::KeyMayStay(Reader::Watch, Unasked::Refused(Command::KeyRemove));
                match is_refused && !is_gone {
                    true => assert_eq!(faults, [refused], "{when}"),
                    false => assert_eq!(faults, [], "{when}"),
                }
            }
        }
    }
}

/// Somebody else removed the first key since the list: the factory removes none, and
/// says so with an exit of 0. It is gone, as was wanted. One that still stands is not.
#[tokio::test]
async fn a_key_that_is_not_there_any_more_is_removed() {
    for by in [By::WayBack, By::FirstStep, By::Pass] {
        for is_gone in [true, false] {
            let when = format!("{by:?}, gone: {is_gone}");
            let bench = Bench::new().await;
            match is_gone {
                true => bench.world().state().going = vec![FIRST.to_owned()],
                false => {
                    let none = r#"{"api": 1, "removed": []}"#.to_owned();
                    let lie = ("read-key remove 0a0a0a0a", Lie::Prints(none));
                    bench.world().state().lies = vec![lie];
                }
            }
            let faults = cleared(&bench, by, "good").await;
            for id in BEHIND {
                assert!(!is_there(&bench, id), "{when}: {id} stays, {faults:?}");
            }
            match is_gone {
                true => assert_eq!(faults, [], "{when}"),
                false => assert_eq!(faults, [Fault::KeyNotRemoved(Reader::Watch)], "{when}"),
            }
        }
    }
}

/// The factory names no key in the answer to a removal, and its store of keys is lost by
/// then: a list without the key is no word that it is gone.
#[tokio::test]
async fn a_store_that_is_lost_meanwhile_shows_no_key_gone() {
    for by in [By::WayBack, By::FirstStep, By::Pass] {
        let bench = Bench::new().await;
        bench.world().state().loses = true;
        let faults = cleared(&bench, by, "good").await;
        let lost = Fault::Unlisted(crate::UnlistedWord::ListLost);
        assert!(faults.contains(&lost), "{by:?}: {faults:?}");
    }
}

/// The record names a key that the factory took out: it is gone, and nobody gets
/// another without a person.
#[tokio::test]
async fn a_removed_key_of_the_record_is_gone() {
    let bench = Bench::new().await;
    bench.world().state().keys[1].state = "removed";
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed.faults, [Fault::KeyGone(Reader::Console)]);
    assert_eq!(bench.world().count("read-key make"), 0);
    let passed = bench.host().renew_keys(&bench.asked()).await;
    assert_eq!(passed.faults, []);
    bench.is_settled("a person's word").await;
}

/// The pass of an hour after a cut renewal is refused from its first question. It
/// cleared nothing, so the word stays, and the next one that is answered ends it.
#[tokio::test]
async fn a_pass_that_cleared_nothing_does_not_end_the_word() {
    for lie in [Lie::Exits(1), Lie::NotRun, Lie::Prints("junk".to_owned())] {
        let bench = Bench::new().await;
        let held = Writing::take_now(&bench.records(), NAME).unwrap();
        Record::first_step(&held).unwrap();
        drop(held);
        an_hour_later(&bench);
        bench.world().lands_late(Reader::Console);
        bench.world().state().lies = vec![("read-", lie)];
        assert_eq!(bench.host().pass(&bench.asked()).await.faults.len(), 1);
        assert!(
            step_word(&bench).exists(),
            "nothing was cleared, and the word went"
        );
        bench.world().state().lies.clear();
        assert_eq!(bench.host().pass(&bench.asked()).await.faults, []);
        bench.is_settled("the next pass").await;
        assert!(!step_word(&bench).exists());
    }
}

/// Each way in which a removal can end while the key goes on opening the port. Whoever
/// ordered it, the host has a word of the key for as long as the factory lists it, and
/// what comes next takes it away.
#[tokio::test]
async fn a_key_stays_named_until_the_factorys_list_shows_it_gone() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Order {
        Pass,
        Keys,
        /// A new key that its reader could not read with.
        KeysNotRead,
        FirstStep,
    }
    use Order::*;
    let refused = Unasked::Refused(Command::KeyRemove);
    for order in [Pass, Keys, KeysNotRead, FirstStep] {
        for (lie, why) in [
            (Lie::TimedOut, Unasked::Slow),
            (Lie::NotRun, Unasked::NotRun),
            (Lie::Exits(1), refused),
            (Lie::Exits(75), Unasked::Busy),
        ] {
            let when = format!("{order:?}, {why:?}");
            let bench = Bench::new().await;
            bench.all_due();
            if order == FirstStep {
                let held = Writing::take_now(&bench.records(), NAME).unwrap();
                let without = crate::road::Features::Without;
                Record::back_to_mcp(&held, without, real_now()).unwrap();
            }
            bench.world().state().lies = vec![("read-key remove", lie)];
            if order == KeysNotRead {
                bench.world().state().says = Some(("503 Service Unavailable", "{}".into()));
            }
            let run = async || {
                let (host, asked) = (bench.host(), bench.asked());
                match order {
                    Pass => host.pass(&asked).await,
                    Keys | KeysNotRead => host.renew_keys(&asked).await,
                    FirstStep => {
                        let yes = host.first_offer(NAME).await.unwrap();
                        host.begin_https(&asked, &yes, bench.world().at).await
                    }
                }
            };
            let faults = run().await.faults;
            let told = Fault::KeyMayStay(Reader::Watch, why);
            assert!(faults.contains(&told), "{when}: {faults:?}");
            // More than the record names, or any where it names none.
            let own = if order == FirstStep { 0 } else { 3 };
            assert!(bench.world().state().keys.len() > own, "{when}");
            let is_named = || Record::may_have_keys(&bench.records(), NAME, real_now());
            let has_word = || step_word(&bench).exists() || !names_in(&bench.keys()).is_empty();
            assert!(is_named() && has_word(), "{when}: nothing names the key");
            assert!(
                order == FirstStep || step_word(&bench).exists(),
                "{when}: the word is gone"
            );

            (bench.world().state().says, bench.world().state().lies) = (None, Vec::new());
            assert_eq!(run().await.faults, [], "{when}");
            if step_word(&bench).exists() {
                an_hour_later(&bench);
                assert_eq!(bench.host().pass(&bench.asked()).await.faults, [], "{when}");
            }
            bench.is_settled(&when).await;
            assert!(!step_word(&bench).exists(), "{when}: named for ever");
        }
    }
}

/// More keys than one pass clears: the word stays until the factory's list has none of them.
#[tokio::test]
async fn the_word_stays_while_a_pass_leaves_keys_for_the_next() {
    const MANY: [&str; 10] = [
        "0a0a0a00", "0a0a0a01", "0a0a0a02", "0a0a0a03", "0a0a0a04", "0a0a0a05", "0a0a0a06",
        "0a0a0a07", "0a0a0a08", "0a0a0a09",
    ];
    let bench = Bench::new().await;
    for id in MANY {
        bench.world().has_key(Reader::Watch, id, "good");
    }
    assert_eq!(bench.host().pass(&bench.asked()).await.faults, []);
    assert_eq!(bench.world().state().keys.len(), 3 + 2);
    assert!(
        step_word(&bench).exists(),
        "two are left, and the word went"
    );
    assert_eq!(bench.host().pass(&bench.asked()).await.faults, []);
    bench.is_settled("the next pass").await;
    assert!(!step_word(&bench).exists());
}

/// A key that neither the record nor a word names, as where the host's files were put
/// back: the first list that shows it brings the word, whatever stops the pass after it.
#[tokio::test]
async fn a_key_that_nothing_names_gets_the_word_with_the_first_list() {
    let bench = Bench::new().await;
    bench.world().has_key(Reader::Session, FIRST, "good");
    bench.world().state().says = Some(("503 Service Unavailable", "{}".into()));
    assert_eq!(bench.host().pass(&bench.asked()).await.faults.len(), 1);
    assert!(is_there(&bench, FIRST) && step_word(&bench).exists());
    let may_land = Record::may_land(&bench.records(), NAME, real_now());
    assert!(!may_land, "it is there already");
    bench.world().state().says = None;
    assert_eq!(bench.host().pass(&bench.asked()).await.faults, []);
    bench.is_settled("the next pass").await;
    assert!(!step_word(&bench).exists());
}
