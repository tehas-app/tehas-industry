//! The gate client against a shell standing in for the gate.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gate_client::{
    ANNEXES, By, FACTORY, Gate, NoPlace, ONE, OWN, PEOPLE, Place, Places, THERE, WAITING,
};
use testing::TestDir;

const BUSY: &str = include_str!("../../../../vendor/tehas/api/status.busy.json");

fn gate_running(script: &str) -> Gate {
    Gate::new("/bin/sh", vec!["-c".into(), script.to_owned(), "sh".into()])
}

fn place() -> Place {
    Arc::<Places>::default().take(&By::Own, None).ok().unwrap()
}

#[test]
fn a_command_line_splits_into_the_program_and_its_words() {
    assert!(Gate::command("ssh -i key  gate").is_some());
    assert!(Gate::command("  ").is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn a_failing_factory_s_status_is_still_an_answer() {
    let dir = TestDir::new("gate-client-status");
    let file = dir.path().join("status.json");
    std::fs::write(&file, BUSY).unwrap();
    // The shell checks the request is the whole form the gate matches.
    let script = format!(
        r#"[ "$*" = "factory status tehas" ] || exit 77; cat '{}'; exit 3"#,
        file.display()
    );
    let s = gate_client::factory_status(&gate_running(&script), "tehas", place()).await;
    assert!(s.is_ok(), "{s:?}");
    // 1 is tehas 1.x's failed command, not the answer no, whatever it printed.
    let failed = gate_client::factory_status(
        &gate_running(&script.replace("exit 3", "exit 1")),
        "tehas",
        place(),
    )
    .await
    .unwrap_err();
    assert_eq!(failed, "the gate's factory status tehas exited 1");
    let other = gate_client::factory_status(&gate_running("exit 2"), "tehas", place())
        .await
        .unwrap_err();
    assert_eq!(other, "the gate's factory status tehas exited 2");
}

#[tokio::test(flavor = "current_thread")]
async fn plugin_skills_reads_the_gate_s_answer_for_its_chat_host() {
    use factory_api::ChatHost;
    let script = r#"[ "$*" = "factory plugin-skills tehas --chat wizard" ] || exit 77; echo '{"api":1,"chat":"wizard","skills":[]}'"#;
    let s = gate_client::plugin_skills(&gate_running(script), "tehas", ChatHost::Wizard, place())
        .await
        .unwrap();
    assert!(s.skills.is_empty());
    // The gate settles the factory's 78 and 64; its own are failures.
    for code in [1, 64, 77, 78] {
        let r = gate_client::plugin_skills(
            &gate_running(&format!("exit {code}")),
            "tehas",
            ChatHost::Wizard,
            place(),
        )
        .await;
        assert!(r.is_err(), "{code}: {r:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_answer_goes_as_the_gate_s_words_and_reads_its_outcome() {
    use factory_api::factory::{AnswerAsk, AnswerOutcome, Choice};
    use gate_client::AnswerFault;
    let script = r#"[ "$*" = "factory answer tehas 12 option:2 --by alice" ] || exit 77; echo '{"outcome":"recorded","replaced":true}'"#;
    let ask = AnswerAsk::new(12, Choice::Option(2), "alice").unwrap();
    assert_eq!(
        gate_client::factory_answer(&gate_running(script), "tehas", &ask, place()).await,
        Ok(AnswerOutcome::Recorded { replaced: true })
    );
    let nothing = gate_running(r#"echo '{"outcome":"nothing-waits"}'"#);
    assert_eq!(
        gate_client::factory_answer(&nothing, "tehas", &ask, place()).await,
        Ok(AnswerOutcome::NothingWaits)
    );
    // An outcome it does not know, and every failure of the gate, recorded
    // nothing that reads.
    for script in [
        r#"echo '{"outcome":"later"}'"#.to_owned(),
        r#"echo '{"outcome":"recorded"}'"#.to_owned(),
        "exit 1".to_owned(),
        "exit 64".to_owned(),
        "exit 77".to_owned(),
        "exit 78".to_owned(),
    ] {
        let r = gate_client::factory_answer(&gate_running(&script), "tehas", &ask, place()).await;
        assert!(matches!(r, Err(AnswerFault::Failed(_))), "{script}: {r:?}");
    }
}

/// Words go on the gate's standard input, and the request names only
/// `--text -`.
#[tokio::test(flavor = "current_thread")]
async fn an_answer_in_words_goes_on_the_gate_s_standard_input() {
    use factory_api::factory::{AnswerAsk, AnswerOutcome, Choice};
    let script = r#"[ "$*" = "factory answer tehas 12 --text - --by alice" ] || exit 77; [ "$(cat)" = "Yes, both." ] || exit 76; echo '{"outcome":"recorded","replaced":false}'"#;
    let ask = AnswerAsk::new(12, Choice::Text("Yes, both.".to_owned()), "alice").unwrap();
    assert_eq!(
        gate_client::factory_answer(&gate_running(script), "tehas", &ask, place()).await,
        Ok(AnswerOutcome::Recorded { replaced: false })
    );
}

/// The question goes as the gate's words and reads its outcome; an outcome
/// it does not know, a choice that is not a word, and every failure of the
/// gate are errors.
#[tokio::test(flavor = "current_thread")]
async fn a_question_goes_as_the_gate_s_words_and_reads_its_outcome() {
    use factory_api::factory::{Choice, QuestionOutcome};
    let waits = r#"{"outcome":"waits","question":{"issue":12,"id":4001,"kind":"park","askedAt":"2026-10-17T14:00:20Z","choices":[{"label":"Leave it parked","choice":"park"}]}}"#;
    let script = format!(r#"[ "$*" = "factory question tehas 12" ] || exit 77; echo '{waits}'"#);
    let Ok(QuestionOutcome::Waits { question }) =
        gate_client::factory_question(&gate_running(&script), "tehas", 12, place()).await
    else {
        panic!("the question reads");
    };
    assert_eq!(*question.choices()[0].choice(), Choice::Park);
    let nothing = gate_running(r#"echo '{"outcome":"nothing-waits"}'"#);
    assert_eq!(
        gate_client::factory_question(&nothing, "tehas", 12, place()).await,
        Ok(QuestionOutcome::NothingWaits)
    );
    let label = waits.replace(r#""choice":"park""#, r#""choice":"Leave it parked""#);
    for script in [
        r#"echo '{"outcome":"later"}'"#.to_owned(),
        format!("echo '{label}'"),
        "exit 1".to_owned(),
        "exit 77".to_owned(),
    ] {
        let r = gate_client::factory_question(&gate_running(&script), "tehas", 12, place()).await;
        assert!(r.is_err(), "{script}: {r:?}");
    }
    assert!(
        gate_client::factory_question(&gate_running("exit 0"), "tehas", 0, place())
            .await
            .is_err()
    );
}

/// Industry's status is asked for as `status --json`. JSON that is not a
/// status, a refused request and a body that is not JSON are failed reads,
/// not an empty page.
#[tokio::test(flavor = "current_thread")]
async fn industry_s_status_is_asked_for_as_json() {
    let gate = gate_running(
        r#"[ "$*" = "status --json" ] || exit 77; echo '{"api":2,"at":1793280000,"pools":[]}'"#,
    );
    let v = gate_client::industry_status(&gate).await.unwrap();
    assert_eq!(v.at, 1_793_280_000);
    for script in [
        r#"echo '{"asked":"status --json"}'"#,
        "exit 77",
        "echo hello",
    ] {
        let got = gate_client::industry_status(&gate_running(script)).await;
        assert!(got.is_err(), "{script}");
    }
    // A body that is not JSON says which of the gate's answers it was, and
    // none of the body.
    let why = gate_client::industry_status(&gate_running("echo hello"))
        .await
        .unwrap_err();
    assert_eq!(why, "the gate's status --json is not JSON");
}

/// The least answer `usage --json` gives: nothing read yet.
const USAGE: &str = r#"{"at":"2026-11-01T12:00:07Z","behind_bytes":0,"last_5m":[],"hours":[],"days":[],"unreadable":0}"#;

/// A factory's token use is asked for by its name, as three arguments and
/// nothing after them: the gate splits the request on single spaces and
/// matches it whole, so `usage --json acme-web --json` is refused with 77
/// (tehas-industry#450). JSON that is not an answer, and a gate that does not
/// know the form, as an older gate, are failed reads, and which of the two
/// it was is told.
#[tokio::test(flavor = "current_thread")]
async fn a_factory_s_usage_is_asked_for_of_that_factory() {
    let gate = gate_running(&format!(
        r#"[ $# = 3 ] && [ "$1" = usage ] && [ "$2" = --json ] && [ "$3" = acme-web ] || exit 77; echo '{USAGE}'"#
    ));
    let v = gate_client::industry_usage(&gate, "acme-web")
        .await
        .unwrap();
    assert_eq!(v.at, "2026-11-01T12:00:07Z");
    for (script, no_answer) in [
        (r#"echo '{"n":3}'"#, false),
        ("echo no JSON at all", false),
        ("exit 77", true),
        ("kill $", true),
        ("echo", true),
    ] {
        let got = gate_client::industry_usage(&gate_running(script), "acme-web").await;
        let nothing = match got.unwrap_err() {
            gate_client::UsageFault::NoAnswer(_) => true,
            gate_client::UsageFault::Unreadable(_) => false,
        };
        assert_eq!(nothing, no_answer, "{script}");
    }
}

/// A number outside the range tehas would refuse is answered before the gate
/// is asked: the guard answers, and a gate that would fail any command is
/// never run.
#[tokio::test(flavor = "current_thread")]
async fn an_issue_number_outside_the_range_is_refused_without_running_the_gate() {
    for n in [0, 1_000_000_000_u64] {
        let err =
            gate_client::factory_history_issue(&gate_running("exit 77"), "acme-web", n, place())
                .await
                .unwrap_err();
        assert_eq!(err, format!("#{n} is not an issue number"));
    }
}

/// The factory's name for the `n`th read of a flood.
fn factory(n: usize) -> String {
    format!("factory-{}", n / 2)
}

/// Every place `by` gets, one after the other, each two for another factory.
fn all_of(places: &Arc<Places>, by: impl Fn(usize) -> By) -> Vec<Place> {
    let some = (0..100).map(|n| places.take(&by(n), Some(&factory(n))));
    some.filter_map(Result::ok).collect()
}

/// Each share has its places, and a full one takes none of another's.
#[test]
fn no_more_run_at_once_than_there_are_places() {
    let places = Arc::<Places>::default();
    let people = all_of(&places, |n| By::person(format!("person-{n}")));
    let annexes = all_of(&places, |n| By::annex(Some(format!("person-{n}"))));
    let own = all_of(&places, |_| By::Own);
    let have = [people.len(), annexes.len(), own.len()];
    assert_eq!(have, [PEOPLE, ANNEXES, OWN]);
    drop(people);
    assert!(
        places
            .take(&By::person("person-1".to_owned()), Some("a"))
            .is_ok()
    );
    assert!(places.take(&By::annex(None), Some("a")).is_err());
}

/// One person has a part of the places, and one factory too.
#[test]
fn one_person_and_one_factory_have_a_part_of_them() {
    let places = Arc::<Places>::default();
    let one = all_of(&places, |_| By::person("person-1".to_owned()));
    assert_eq!(one.len(), ONE);
    assert!(
        places
            .take(&By::person("person-2".to_owned()), Some("z"))
            .is_ok()
    );

    let places = Arc::<Places>::default();
    let person = |n: usize| By::person(format!("person-{n}"));
    let of_one: Vec<_> = (0..FACTORY)
        .map(|n| places.take(&person(n), Some("a")).ok().unwrap())
        .collect();
    let more = places.take(&person(9), Some("a")).err();
    assert_eq!(more, Some(NoPlace::Factory));
    assert!(places.take(&person(9), Some("b")).is_ok());
    drop(of_one);
    assert!(places.take(&person(9), Some("a")).is_ok());
}

/// One person has a part of a factory's places, so that another finds one there.
/// The workshop itself asks one thing of a factory at a time.
#[tokio::test(start_paused = true)]
async fn nobody_has_all_the_places_of_a_factory() {
    let places = Arc::<Places>::default();
    for by in [By::person, |who| By::annex(Some(who))] {
        let (one, other) = (by("person-1".to_owned()), by("person-2".to_owned()));
        let take = |by: &By| places.take(by, Some("a"));
        let mut mine: Vec<_> = (0..THERE).map(|_| take(&one).ok().unwrap()).collect();
        assert_eq!(take(&one).err(), Some(NoPlace::Factory));
        let theirs = take(&other);
        assert!(theirs.is_ok(), "{other:?}");
        assert_eq!(take(&other).err(), Some(NoPlace::Factory));
        mine.pop();
        assert!(take(&one).is_ok());
    }
    let own = places.turn(Some("a")).await;
    assert_eq!(
        places.take(&By::Own, Some("a")).err(),
        Some(NoPlace::Factory)
    );
    assert!(places.take(&By::Own, Some("b")).is_ok());
    let mut next = std::pin::pin!(places.turn(Some("a")));
    let soon = Duration::from_secs(60);
    assert!(tokio::time::timeout(soon, &mut next).await.is_err());
    drop(own);
    assert!(tokio::time::timeout(soon, next).await.is_ok());
}

/// Where the places of one factory are taken, the next goes to who has the
/// fewest there, however many they have elsewhere.
#[tokio::test(start_paused = true)]
async fn whoever_has_the_fewest_at_a_full_factory_is_next() {
    let places = Arc::<Places>::default();
    let take = |who: &str, f: &str| {
        places
            .take(&By::person(who.to_owned()), Some(f))
            .ok()
            .unwrap()
    };
    let _one = take("person-1", "a");
    let mut two = vec![take("person-2", "a"), take("person-2", "a")];
    two.push(take("person-3", "a"));
    // The one with none there has four elsewhere.
    let _elsewhere = ["b", "b", "c", "c"].map(|f| take("person-4", f));
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    for (who, n) in [("person-1", 10), ("person-4", 1)] {
        for _ in 0..n {
            let (places, tell) = (Arc::clone(&places), tell.clone());
            tokio::spawn(async move {
                let bound = Duration::from_secs(5);
                if let Ok(place) = places.wait(&By::person(who.to_owned()), "a", bound).await {
                    tell.send((who, place)).unwrap();
                }
            });
        }
    }
    tokio::time::sleep(Duration::from_millis(10)).await;
    two.pop();
    let given = tokio::time::Instant::now();
    let (who, _place) = told.recv().await.unwrap();
    assert_eq!(who, "person-4");
    assert!(given.elapsed() < Duration::from_millis(100));
    // And then the next, who was in nobody's way.
    two.pop();
    assert_eq!(told.recv().await.unwrap().0, "person-1");
}

/// Who waited for a share and now waits for a factory keeps nobody back who
/// asks another factory.
#[tokio::test(start_paused = true)]
async fn who_waits_for_one_factory_holds_up_no_other() {
    let places = Arc::<Places>::default();
    let _at_a: Vec<_> = (0..FACTORY)
        .map(|n| {
            let by = By::person(format!("other-{n}"));
            places.take(&by, Some("a")).ok().unwrap()
        })
        .collect();
    let mut full = all_of(&places, |n| By::person(format!("person-{n}")));
    assert_eq!(full.len(), PEOPLE - FACTORY);
    let waits = tokio::spawn({
        let places = Arc::clone(&places);
        async move {
            let bound = Duration::from_secs(5);
            places
                .wait(&By::person("me".to_owned()), "a", bound)
                .await
                .err()
        }
    });
    tokio::time::sleep(Duration::from_millis(10)).await;
    full.pop();
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(
        places
            .take(&By::person("person-0".to_owned()), Some("z"))
            .is_ok()
    );
    assert_eq!(waits.await.unwrap(), Some(NoPlace::Factory));
}

/// Where the places are full, the next goes to who has the fewest: a person
/// with many windows does not keep one with a single window out.
#[tokio::test(start_paused = true)]
async fn whoever_has_the_fewest_places_is_next() {
    let places = Arc::<Places>::default();
    let mut full = Vec::new();
    for who in ["person-1", "person-2", "person-3"] {
        let mine =
            (0..ONE).map(|n| places.take(&By::person(who.to_owned()), Some(&format!("{who}-{n}"))));
        full.extend(mine.filter_map(Result::ok));
    }
    assert_eq!(full.len(), PEOPLE);
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    // The third has four of six, so more of theirs wait for the share too.
    for (who, n) in [("person-3", 10), ("person-4", 1)] {
        for i in 0..n {
            let (places, tell) = (Arc::clone(&places), tell.clone());
            tokio::spawn(async move {
                let bound = Duration::from_secs(5);
                let got = places
                    .wait(&By::person(who.to_owned()), &format!("w-{i}"), bound)
                    .await;
                if let Ok(place) = got {
                    tell.send((who, place)).unwrap();
                }
            });
        }
    }
    tokio::time::sleep(Duration::from_millis(10)).await;
    // One of the third's own, so they too could have it.
    full.pop();
    let given = tokio::time::Instant::now();
    assert_eq!(told.recv().await.unwrap().0, "person-4");
    assert!(given.elapsed() < Duration::from_millis(100));
}

/// A caller that waits is told after two seconds, and one that finds as many
/// of its own waiting already at once.
#[tokio::test(start_paused = true)]
async fn the_queue_has_an_end() {
    let places = Arc::<Places>::default();
    let _full = all_of(&places, |n| By::person(format!("person-{n}")));
    let ask = |places: Arc<Places>| async move {
        let begun = tokio::time::Instant::now();
        let me = By::person("person-x".to_owned());
        let got = places.wait(&me, "a", Duration::from_secs(5)).await;
        (got.err(), begun.elapsed())
    };
    let all: Vec<_> = (0..=WAITING)
        .map(|_| tokio::spawn(ask(Arc::clone(&places))))
        .collect();
    let mut at_once = 0;
    for one in all {
        let (why, waited) = one.await.unwrap();
        assert_eq!(why, Some(NoPlace::Full));
        if waited < Duration::from_millis(100) {
            at_once += 1;
        } else {
            assert_eq!(waited.as_secs(), 2);
        }
    }
    assert_eq!(at_once, 1);
    // None of them is counted any more.
    assert_eq!(ask(Arc::clone(&places)).await.1.as_secs(), 2);
}

/// The waits for a factory that is full count as those for a share do, and
/// with them: one person has so many in all.
#[tokio::test(start_paused = true)]
async fn the_waits_of_one_person_are_counted_wherever_they_wait() {
    let places = Arc::<Places>::default();
    let me = By::person("person-1".to_owned());
    let ask = |f: &str| {
        let (places, me, f) = (Arc::clone(&places), me.clone(), f.to_owned());
        async move {
            let begun = tokio::time::Instant::now();
            let got = places.wait(&me, &f, Duration::from_secs(5)).await;
            (got.err(), begun.elapsed().as_secs())
        }
    };
    let _at_a: Vec<_> = (0..THERE)
        .map(|_| places.take(&me, Some("a")).ok().unwrap())
        .collect();
    let waits: Vec<_> = (0..WAITING).map(|_| tokio::spawn(ask("a"))).collect();
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(ask("a").await, (Some(NoPlace::Factory), 0));
    let _of_all: Vec<_> = (0..ONE - THERE)
        .map(|n| places.take(&me, Some(&format!("b-{n}"))).ok().unwrap())
        .collect();
    assert_eq!(ask("c").await, (Some(NoPlace::Full), 0));
    for one in waits {
        assert_eq!(one.await.unwrap().1, 2);
    }
    assert_eq!(ask("c").await, (Some(NoPlace::Full), 2));
}

/// A place and a wait come back also where who has them leaves or panics.
#[tokio::test(start_paused = true)]
async fn whoever_leaves_or_panics_gives_back_what_they_had() {
    let places = Arc::<Places>::default();
    let me = By::person("person-1".to_owned());
    let mine = || (0..THERE).map(|_| places.take(&me, Some("a")));
    for place in mine() {
        let place = place.ok().unwrap();
        let read = tokio::spawn(async move {
            let _place = place;
            panic!("a read that panics");
        });
        assert!(read.await.unwrap_err().is_panic());
    }
    let _full: Vec<_> = mine().map(|place| place.ok().unwrap()).collect();
    let bound = Duration::from_secs(5);
    for panics in [false, true] {
        let waits: Vec<_> = (0..WAITING)
            .map(|_| {
                let (places, me) = (Arc::clone(&places), me.clone());
                let mut looks = 0;
                let get = move || {
                    looks += 1;
                    assert!(looks < 2, "a wait that panics");
                    Err::<(), _>(NoPlace::Factory)
                };
                tokio::spawn(async move { places.wait_for(&me, "a", bound, get).await })
            })
            .collect();
        tokio::time::sleep(Duration::from_millis(10)).await;
        let begun = tokio::time::Instant::now();
        assert!(places.wait(&me, "a", bound).await.is_err());
        assert_eq!(begun.elapsed().as_secs(), 0, "all of theirs wait");
        match panics {
            true => places.look_again(),
            false => waits.iter().for_each(|wait| wait.abort()),
        }
        for wait in waits {
            assert_eq!(wait.await.unwrap_err().is_panic(), panics);
        }
        let begun = tokio::time::Instant::now();
        assert!(places.wait(&me, "a", bound).await.is_err());
        assert_eq!(begun.elapsed().as_secs(), 2, "{panics}");
    }
}

/// Whether a place of the one factory is free again.
fn is_free(places: &Arc<Places>) -> bool {
    places
        .take(&By::person("person-2".to_owned()), Some("tehas"))
        .is_ok()
}

/// A place comes back when its program has ended, and not when its caller
/// goes away: the program goes on, and what it does on the host with it.
#[tokio::test]
async fn a_place_is_held_until_the_program_has_ended() {
    let dir = TestDir::new("gate-client-held");
    let done = dir.path().join("done");
    let gate = gate_running(&format!("sleep 1; echo x > '{}'; echo x", done.display()));
    let places = gate.places();
    let me = By::person("person-1".to_owned());
    let mut held: Vec<_> = (0..FACTORY)
        .map(|n| match n < THERE {
            true => places.take(&me, Some("tehas")),
            false => places.take(&By::person("person-3".to_owned()), Some("tehas")),
        })
        .map(|got| got.ok().unwrap())
        .collect();
    let read = gate_client::factory_status(&gate, "tehas", held.pop().unwrap());
    let left = tokio::time::timeout(Duration::from_millis(100), read).await;
    assert!(left.is_err());
    assert!(!is_free(places), "the program still runs");
    let end = Instant::now() + Duration::from_secs(20);
    while !is_free(places) {
        assert!(Instant::now() < end, "it never came back");
        assert!(!done.exists() || Instant::now() < end);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(done.exists(), "it ran to its end");
}

/// No more than eight connections begin within a quarter of a second, the
/// live stream's among them.
#[tokio::test]
async fn connections_begin_a_few_at_a_time() {
    let gate = gate_running("date +%s%N");
    let begun = Instant::now();
    let mut all = tokio::task::JoinSet::new();
    for n in 0..PEOPLE {
        let gate = gate.clone();
        let by = By::person(format!("person-{n}"));
        let place = gate.places().take(&by, Some(&factory(n))).ok().unwrap();
        all.spawn(async move {
            let _ = gate_client::factory_status(&gate, "tehas", place).await;
            begun.elapsed()
        });
    }
    let mut ends = all.join_all().await;
    ends.sort();
    assert!(ends[8] >= Duration::from_millis(250), "{ends:?}");
    gate_client::live(&gate).await.unwrap();
    assert!(begun.elapsed() >= Duration::from_millis(500));
}

/// An answer without an end is not taken into memory.
#[tokio::test]
async fn an_answer_that_is_too_long_is_none() {
    let gate = gate_running("exec yes");
    let got = gate_client::factory_status(&gate, "tehas", place()).await;
    let why = got.unwrap_err();
    assert!(why.ends_with("its answer is too long"), "{why}");
}
