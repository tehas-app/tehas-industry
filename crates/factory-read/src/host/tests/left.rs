//! Keys of this host's that are left at a factory, in each state that it lists: what
//! a way back, a first step and a pass ask of it.

use super::*;
use crate::host::remove_keys;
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
        Record::first_mcp(&held, real_now()).unwrap();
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
                let refused = Fault::Unasked(Unasked::Ended(Some(1)));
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
