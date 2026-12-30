//! The first step to HTTPS, whole and cut off, and a factory whose store of
//! keys is closed.

use super::*;
use crate::commands::{ClosedWord, KeyId};
use crate::host::Command;
use crate::host::First;
use crate::record::{Reader, Record, RecordError};
use crate::writing::Writing;

/// Factories as they are before anybody made a key: their records say MCP.
async fn before(factories: &[(&str, &str)]) -> Bench {
    let bench = Bench::of(factories).await;
    for world in &bench.worlds {
        world.state().keys.clear();
        lead_back(&bench, &world.name);
    }
    for file in names_in(&bench.keys()) {
        std::fs::remove_file(bench.keys().join(file)).unwrap();
    }
    bench
}

/// The record of `name` is a first one, of MCP.
fn lead_back(bench: &Bench, name: &str) {
    std::fs::remove_file(bench.records().join(name).join("record.json")).unwrap();
    let held = Writing::take_now(&bench.records(), name).unwrap();
    Record::first_mcp(&held, crate::Before::NoKey, real_now()).unwrap();
}

async fn offered(bench: &Bench) -> First {
    bench.host().first_offer(NAME).await.unwrap()
}

async fn begun(bench: &Bench, yes: &First) -> Passed {
    let at = bench.world().at;
    bench.host().begin_https(&bench.asked(), yes, at).await
}

/// Nothing is at the factory or in the folder of the keys, and the record is
/// `record`.
fn as_before(bench: &Bench, record: &[u8], when: &str) {
    assert_eq!(bench.written(NAME), record, "{when}");
    assert!(bench.world().state().keys.is_empty(), "{when}");
    assert_eq!(names_in(&bench.keys()), Vec::<String>::new(), "{when}");
}

#[tokio::test]
async fn a_yes_leads_the_reads_to_https() {
    let bench = before(&[(NAME, REPO)]).await;
    let record = bench.written(NAME);
    let yes = offered(&bench).await;
    let pin = bench.world().state().certs[0].pin();
    assert_eq!((yes.factory(), yes.pin()), (NAME, &pin));
    as_before(&bench, &record, "a look");

    let passed = begun(&bench, &yes).await;
    assert_eq!(passed, only(&[Did::PinLearned(pin), Did::Compared], &[]));
    bench.is_settled("the first step").await;
    assert!(!step_word(&bench).exists());
    let facts = bench.host().facts(NAME);
    assert!(facts.keys.iter().all(|k| k.ends.is_some()));

    // It is a first step once.
    let again = begun(&bench, &yes).await;
    assert_eq!(again, only(&[], &[Fault::NotMcp]));
    assert_eq!(
        bench.host().first_offer(NAME).await.unwrap_err(),
        Fault::NotMcp
    );
    bench.is_settled("a second yes").await;
}

/// Cut off at each step the record says MCP as it did, and one more try ends
/// with one key for each reader and nothing left over.
#[tokio::test]
async fn cut_anywhere_the_reads_stay_and_the_next_try_ends_it() {
    let (mut cuts, mut keys) = (0, 0);
    for at in 1.. {
        let bench = before(&[(NAME, REPO)]).await;
        let record = bench.written(NAME);
        let yes = offered(&bench).await;
        if bench.cut.at(at, begun(&bench, &yes)).await.is_some() {
            break;
        }
        cuts += 1;
        assert_eq!(bench.written(NAME), record, "cut at {at}");
        // A key that is left at the factory or in its place is known of.
        let has_key = !bench.world().state().keys.is_empty() || !names_in(&bench.keys()).is_empty();
        if has_key {
            assert!(step_word(&bench).exists(), "cut at {at}");
            assert!(Record::may_have_keys(&bench.records(), NAME, real_now()));
        }
        keys += usize::from(has_key);
        let yes = offered(&bench).await;
        assert_eq!(begun(&bench, &yes).await.faults, [], "cut at {at}");
        bench.is_settled(&format!("cut at {at}")).await;
    }
    assert!(
        cuts > 20 && keys > 5,
        "only {cuts} places, {keys} with a key"
    );
}

/// The factory names a certificate that its port does not show: no pin is
/// trusted, the key that was made is worth nothing and was sent to nobody.
#[tokio::test]
async fn a_certificate_that_the_port_does_not_show_gives_no_record() {
    let bench = before(&[(NAME, REPO)]).await;
    let record = bench.written(NAME);
    let args = ["read-cert", "make", "--json"].map(str::to_owned);
    factory_api::factory::Backend::run(&bench, NAME, &args)
        .await
        .unwrap();
    {
        let mut state = bench.world().state();
        (state.shows, state.current, state.next) = (Some(0), Some(1), None);
    }
    let yes = offered(&bench).await;
    let seen = Some(bench.world().state().certs[0].pin());
    let wrong = Fault::Probe(ProbeFault::WrongPin { seen });
    assert_eq!(begun(&bench, &yes).await, only(&[], &[wrong]));
    as_before(&bench, &record, "a wrong certificate");
    assert!(bench.world().state().sent.is_empty());
}

/// The console's key is not made, and the watch's stays nowhere.
#[tokio::test]
async fn a_failed_try_leaves_no_key_behind() {
    let bench = before(&[(NAME, REPO)]).await;
    let (record, yes) = (bench.written(NAME), offered(&bench).await);
    let make = format!("read-key make --name {}", world::names()[1]);
    bench.world().state().lies = vec![(make.leak(), Lie::Exits(1))];
    let failed = Fault::Unasked(Unasked::Refused(Command::KeyMake));
    assert_eq!(
        begun(&bench, &yes).await,
        only(&[], std::slice::from_ref(&failed))
    );
    assert_eq!(bench.world().count("read-key make"), 2);
    as_before(&bench, &record, "a second key that is not made");
    // How the make ended says nothing of the key.
    assert!(step_word(&bench).exists());

    // Each make was heard, and all of it is cleared.
    let bench = before(&[(NAME, REPO)]).await;
    let (record, yes) = (bench.written(NAME), offered(&bench).await);
    bench.world().state().says = Some(("503 Service Unavailable", "{}".into()));
    assert_eq!(begun(&bench, &yes).await.faults.len(), 1);
    as_before(&bench, &record, "a port that serves nobody");
    assert!(!step_word(&bench).exists());

    // Nor is the first one removed: the word stays with it.
    let bench = before(&[(NAME, REPO)]).await;
    let yes = offered(&bench).await;
    let make = format!("read-key make --name {}", world::names()[1]);
    bench.world().state().lies = vec![
        (make.leak(), Lie::Exits(1)),
        ("read-key remove", Lie::Exits(1)),
    ];
    let refused = Unasked::Refused(Command::KeyRemove);
    let stays = Fault::KeyMayStay(Reader::Watch, refused);
    assert_eq!(begun(&bench, &yes).await, only(&[], &[failed, stays]));
    assert!(!bench.world().state().keys.is_empty() && step_word(&bench).exists());
}

/// The make of a key gives no answer, and the key lands once the try has cleared all
/// that it saw. The word stays, by which others know of it, and the next try removes it.
#[tokio::test]
async fn a_key_that_lands_after_a_failed_try_is_known_of_and_goes_with_the_next() {
    for (lie, why) in [
        (Lie::NotRun, Unasked::NotRun),
        (Lie::Never, Unasked::Slow),
        (Lie::Killed, Unasked::Ended(None)),
        (Lie::Exits(255), Unasked::Ended(Some(255))),
        (Lie::Prints("junk".to_owned()), Unasked::NotUnderstood),
    ] {
        let bench = before(&[(NAME, REPO)]).await;
        let (record, yes) = (bench.written(NAME), offered(&bench).await);
        bench.world().state().lies = vec![("read-key make", lie)];
        // No connection is made before the first key, so no time is lost to one.
        tokio::time::pause();
        let failed = begun(&bench, &yes).await;
        tokio::time::resume();
        assert_eq!(failed, only(&[], &[Fault::Unasked(why)]));
        as_before(&bench, &record, "a make without an answer");
        // Another try at once is heard and fails: that says nothing of the first one's
        // key.
        bench.world().state().lies.clear();
        bench.world().state().says = Some(("503 Service Unavailable", "{}".into()));
        let port = begun(&bench, &yes).await.faults;
        assert!(matches!(port[..], [Fault::Probe(_)]), "{port:?}");
        bench.world().state().says = None;
        bench.world().lands_late(Reader::Watch);
        assert!(step_word(&bench).exists(), "{why:?}: nothing tells of it");
        assert!(Record::may_have_keys(&bench.records(), NAME, real_now()));

        assert_eq!(begun(&bench, &yes).await.faults, [], "{why:?}");
        bench.is_settled("the next try").await;
        // One more of the first try may land even now. The pass of an hour later ends it.
        assert!(step_word(&bench).exists(), "{why:?}: ended too soon");
        an_hour_later(&bench);
        assert_eq!(bench.host().pass(&bench.asked()).await.faults, []);
        assert!(!step_word(&bench).exists(), "{why:?}");
    }
}

/// The list of one factory's files names a file of another's: it stays.
#[tokio::test]
async fn a_list_that_names_anothers_file_removes_none_of_it() {
    let bench = before(&[(NAME, REPO), ("beta", "example/beta")]).await;
    let theirs = Reader::Session.key_file("beta", &KeyId::new("0a1b2c3d").unwrap());
    std::fs::write(bench.keys().join(&theirs), "").unwrap();
    *bench.strays.lock().unwrap() = vec![theirs.clone()];
    let yes = offered(&bench).await;
    assert_eq!(begun(&bench, &yes).await.faults, []);
    assert!(names_in(&bench.keys()).contains(&theirs), "it is gone");
}

#[tokio::test]
async fn before_its_server_ever_ran_a_factory_is_asked_and_given_nothing() {
    let bench = before(&[(NAME, REPO)]).await;
    {
        let mut state = bench.world().state();
        (state.current, state.word, state.written) = (None, "new", None);
    }
    let looked = bench.host().first_offer(NAME).await;
    assert_eq!(looked.unwrap_err(), Fault::NoCertificate);
    // A certificate or a key made now would need a person's word for the
    // server to start an hour later.
    for makes in ["read-cert make", "read-key make", "read confirm"] {
        assert_eq!(bench.world().count(makes), 0, "{makes}");
    }
}

#[tokio::test]
async fn what_the_first_step_refuses_makes_nothing() {
    let other = ("beta", "example/beta");
    let bench = before(&[(NAME, REPO), other]).await;
    let record = bench.written(NAME);
    let yes = offered(&bench).await;
    let made = || bench.world().count("read-key make");

    // Another factory's yes, also where it names this one's certificate for its
    // own, and one to a certificate that is gone.
    let at = bench.worlds[1].at;
    let show = ["read-cert", "show", "--json"].map(str::to_owned);
    let show = factory_api::factory::Backend::run(&bench, NAME, &show).await;
    let show = String::from_utf8(show.unwrap().stdout).unwrap();
    bench.worlds[1].state().lies = vec![("read-cert show", Lie::Prints(show))];
    let passed = bench.host().begin_https(&bench.asked_of(1), &yes, at).await;
    assert_eq!(passed, only(&[], &[Fault::Changed]));
    bench.worlds[1].state().lies.clear();
    let passed = bench.host().begin_https(&bench.asked_of(1), &yes, at).await;
    assert_eq!(passed, only(&[], &[Fault::Changed]));
    let ends = bench.world().state().certs[0].ends;
    bench.world().state().certs[0].ends = ends + chrono::TimeDelta::days(1);
    assert_eq!(begun(&bench, &yes).await, only(&[], &[Fault::Changed]));
    bench.world().state().certs[0].ends = ends;

    // The port waits for a person.
    bench.world().state().word = "old";
    let shut = [Fault::PortShut(crate::commands::PortWord::Old)];
    assert_eq!(begun(&bench, &yes).await.faults, shut);
    bench.world().state().word = "good";

    // Another factory's record trusts the pin that this one names.
    let theirs = bench.worlds[1].state().certs[0].pin();
    let passed = {
        let yes = bench.host().first_offer("beta").await.unwrap();
        bench.host().begin_https(&bench.asked_of(1), &yes, at).await
    };
    assert_eq!(passed.faults, []);
    let day = |days| crate::time::text(real_now() + chrono::TimeDelta::days(days));
    let show = format!(
        r#"{{"api":1,"now":"{}","state":{{"word":"good"}},"current":{{"pin":"{}","made":"{}","ends":"{}","certificate":"made up"}}}}"#,
        day(0),
        theirs.as_str(),
        day(-10),
        day(80),
    );
    bench.world().state().lies = vec![("read-cert show", Lie::Prints(show))];
    let taken = bench.host().first_offer(NAME).await.unwrap();
    let others = Fault::OthersPin {
        pin: theirs,
        factory: NAME.to_owned(),
        other: "beta".to_owned(),
    };
    assert_eq!(begun(&bench, &taken).await, only(&[], &[others]));
    bench.world().state().lies.clear();
    assert_eq!(made(), 0);
    assert_eq!(bench.written(NAME), record);

    // A record that is not there is not one of MCP.
    std::fs::remove_file(bench.records().join(NAME).join("record.json")).unwrap();
    let missing = Fault::Record(RecordError::Missing);
    assert_eq!(
        begun(&bench, &yes).await,
        only(&[], std::slice::from_ref(&missing))
    );
    assert_eq!(bench.host().first_offer(NAME).await.unwrap_err(), missing);
    assert_eq!(made(), 0);
}

const STEP: &str = "run this step of the factory's";

/// Written by hand from the factory's description. The factory's own samples
/// take its place when they are vendored.
fn closed_list(word: &str) -> Lie {
    Lie::Prints(format!(
        r#"{{"api": 1, "keys": [], "closed": {{"word": "{word}", "step": "{STEP}"}}}}"#
    ))
}

/// A closed store is looked at before any key or certificate is made or
/// removed. The keys that it does not list any more are not taken for gone.
#[tokio::test]
async fn a_closed_store_changes_no_key_and_no_certificate() {
    for (word, read) in [
        ("log-lost", ClosedWord::LogLost),
        ("a-word-of-later", ClosedWord::Unknown),
    ] {
        let bench = Bench::new().await;
        bench.all_due();
        let (keys, files) = (bench.road().keys, names_in(&bench.keys()));
        bench.world().state().lies = vec![("read-key list", closed_list(word))];
        let fault = Fault::StoreClosed(read);

        let passed = bench.host().pass(&bench.asked()).await;
        assert_eq!(
            passed,
            only(&[Did::Compared], std::slice::from_ref(&fault)),
            "{word}"
        );
        let passed = bench.host().renew_keys(&bench.asked()).await;
        assert_eq!(passed, only(&[], std::slice::from_ref(&fault)), "{word}");
        {
            let held = Writing::take_now(&bench.records(), NAME).unwrap();
            let served = bench.pins().remove(0);
            let (host, asked, at) = (bench.host(), bench.asked(), bench.world().at);
            let made = host.new_key(&held, &asked, Reader::Watch, at, &served);
            assert_eq!(made.await.unwrap_err(), fault, "{word}");
        }
        // The keys are refused too: that has the one cause.
        bench.world().state().says = Some(("401 Unauthorized", "{}".into()));
        let passed = bench.host().pass(&bench.asked()).await;
        assert_eq!(passed, only(&[], std::slice::from_ref(&fault)), "{word}");
        bench.world().state().says = None;

        for done in ["read-key make", "read-key remove", "read-cert make"] {
            assert_eq!(bench.world().count(done), 0, "{word}: {done}");
        }
        assert_eq!(bench.road().keys, keys, "{word}");
        assert_eq!(names_in(&bench.keys()), files, "{word}");
        assert!(!format!("{fault} {fault:?}").contains(STEP));
        let notes = bench.records().join(NAME).join("notes.json");
        let notes = std::fs::read_to_string(notes).unwrap();
        assert!(notes.contains("store-closed") && !notes.contains(STEP));
        assert_eq!(
            bench.host().facts(NAME).last.unwrap().faults,
            [fault],
            "{word}"
        );

        // Opened again, all that was due is done.
        bench.world().state().lies.clear();
        assert_eq!(bench.host().pass(&bench.asked()).await.faults, []);
        bench.is_settled(word).await;
    }
}

/// The renewal that waits behind an ended certificate does not go on either,
/// and a first step does not begin.
#[tokio::test]
async fn a_closed_store_stops_a_begun_renewal_and_a_first_step() {
    const DAYS: i64 = 21 * 24 * 60 * 60;
    let bench = Bench::new().await;
    bench.all_due();
    bench.world().state().lies = vec![("read-cert switch", Lie::Exits(1))];
    bench.host().pass(&bench.asked()).await;
    assert_eq!(bench.pins().len(), 2);
    bench.ahead.store(DAYS, std::sync::atomic::Ordering::SeqCst);
    bench.world().state().ahead = DAYS;
    bench.world().state().lies = vec![("read-key list", closed_list("log-lost"))];
    let passed = bench.host().pass(&bench.asked()).await;
    let closed = Fault::StoreClosed(ClosedWord::LogLost);
    let ended = Fault::Probe(ProbeFault::Ended);
    assert_eq!(passed, only(&[], &[closed.clone(), ended]));
    assert_eq!(bench.world().state().current, Some(0));

    let bench = before(&[(NAME, REPO)]).await;
    let (record, yes) = (bench.written(NAME), offered(&bench).await);
    bench.world().state().lies = vec![("read-key list", closed_list("log-lost"))];
    let looked = bench.host().first_offer(NAME).await;
    assert_eq!(looked.unwrap_err(), closed);
    assert_eq!(begun(&bench, &yes).await, only(&[], &[closed]));
    as_before(&bench, &record, "a closed store");
}
