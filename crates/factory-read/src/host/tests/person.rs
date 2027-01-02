//! A person's yes to a certificate, and their answer for a factory that stood.

use chrono::TimeDelta;

use super::*;
use crate::commands::{CertPin, Place, PortWord};
use crate::host::{Answer, Port};
use crate::reads::ReadError;
use crate::record::{Reader, Record, RecordError};
use crate::writing::Writing;

/// Runs a command at the factory by hand.
async fn run(bench: &Bench, line: &str) {
    let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
    let out = factory_api::factory::Backend::run(bench, NAME, &args).await;
    assert!(out.unwrap().ok(), "{line}");
}

/// The keys go and a new certificate is served, as after a loss of the old
/// one's private key. Gives the new pin.
async fn steps_after_a_loss(bench: &Bench) -> CertPin {
    bench.world().state().keys.clear();
    a_new_certificate(bench).await
}

/// The factory serves a certificate that no renewal of the host made.
async fn a_new_certificate(bench: &Bench) -> CertPin {
    run(bench, "read-cert make --replace --json").await;
    let new = bench.world().state().certs.last().unwrap().pin();
    run(
        bench,
        &format!("read-cert switch --to {} --json", new.as_str()),
    )
    .await;
    new
}

/// The whole way after a private key was lost, with who has it at the port, who
/// takes any key and answers a good status. After the pass no reader asks it
/// anything, and it gets no key.
#[tokio::test]
async fn who_has_the_lost_private_key_gets_nothing_after_the_pass() {
    let bench = Bench::new().await;
    let host = bench.host();
    let old = bench.pins()[0].pin().clone();
    let new = steps_after_a_loss(&bench).await;
    {
        let mut state = bench.world().state();
        state.shows = Some(0);
        state.says = Some(("200 OK", status_of(REPO)));
    }
    // The harm is there until the pass has looked.
    bench.readers_read("before the pass").await;
    bench.world().state().sent.clear();

    let passed = host.pass(&bench.asked()).await;
    let strange = |pin: &CertPin| Fault::StrangePin {
        pin: pin.clone(),
        place: Place::Current,
    };
    assert_eq!(passed, only(&[Did::PinDropped(old)], &[strange(&new)]));
    assert_eq!(bench.pins(), []);
    let stopped = async |when: &str| {
        for reader in Reader::ALL {
            let factory = bench.reader(reader);
            assert_eq!(factory.reads().unwrap_err(), ReadError::NoPin, "{when}");
        }
        bench.asked_no_mcp(when);
    };
    stopped("after the pass").await;
    let passed = host.pass(&bench.asked()).await;
    assert_eq!(passed, only(&[], &[strange(&new)]));
    let passed = host.renew_keys(&bench.asked()).await;
    assert_eq!(passed, only(&[], &[strange(&new)]));

    // A person says yes, and gives new keys while it still stands there.
    let offer = host.offer(NAME).await.unwrap();
    assert_eq!((offer.held(), offer.pin()), (&[][..], &new));
    let wrong = || {
        let seen = Some(bench.world().state().certs[0].pin());
        Fault::Probe(ProbeFault::WrongPin { seen })
    };
    let learned = host.learn(&bench.asked(), &offer).await;
    assert_eq!(learned, only(&[Did::PinLearned(new.clone())], &[wrong()]));
    let passed = host.renew_keys(&bench.asked()).await;
    assert_eq!(passed, only(&[], &[wrong(), wrong(), wrong()]));
    assert!(bench.world().state().keys.is_empty());
    let sent = bench.world().state().sent.clone();
    assert!(sent.is_empty(), "a key was sent: {sent:?}");
    // The yes alone lets nobody read.
    stopped("after the yes").await;

    // It is gone.
    {
        let mut state = bench.world().state();
        (state.shows, state.says) = (None, None);
    }
    let passed = host.renew_keys(&bench.asked()).await;
    assert_eq!(passed.faults, []);
    bench.is_settled("the whole way").await;
}

/// The same without anybody at the port: what a look, a no and a yes do.
#[tokio::test]
async fn a_person_learns_a_new_certificate_by_its_pin() {
    let bench = Bench::new().await;
    let host = bench.host();
    let first = host.offer(NAME).await.unwrap();
    assert!(first.is_held());
    let old = bench.pins();
    let new = steps_after_a_loss(&bench).await;

    let before = bench.written(NAME);
    let offer = host.offer(NAME).await.unwrap();
    assert_eq!((offer.held(), offer.pin()), (&old[..], &new));
    assert!(!offer.is_held());
    assert_eq!(bench.written(NAME), before, "a look changed the record");
    let learned = host.learn(&bench.asked(), &first).await;
    assert_eq!(learned, only(&[], &[Fault::Changed]));
    assert_eq!(bench.written(NAME), before);

    let compared = bench.road().compared;
    let learned = host.learn(&bench.asked(), &offer).await;
    let refused = Fault::Probe(ProbeFault::KeyRefused(401));
    assert_eq!(learned, only(&[Did::PinLearned(new.clone())], &[refused]));
    let road = bench.road();
    assert_eq!(
        road.pin, None,
        "a refused read makes no pin the trusted one"
    );
    assert_eq!(road.waiting.unwrap().pin(), &new);
    assert_eq!(road.compared, compared, "a refused read is no comparison");
    assert!(!host.offer(NAME).await.unwrap().is_held());
    let passed = host.renew_keys(&bench.asked()).await;
    assert_eq!(passed.faults, []);
    bench.is_settled("a person learned the certificate").await;
    assert!(host.offer(NAME).await.unwrap().is_held());
}

/// A yes that is cut off at any step: the readers have the pin that a read
/// showed, or none. The next pass ends it once the pin is in the record, and
/// the same yes again ends it everywhere.
#[tokio::test]
async fn a_yes_cut_off_anywhere_is_ended_by_the_next() {
    for by_a_pass in [false, true] {
        let (mut cuts, mut waited) = (0, 0);
        for at in 1.. {
            let bench = Bench::new().await;
            let (host, asked) = (bench.host(), bench.asked());
            let new = a_new_certificate(&bench).await;
            let offer = host.offer(NAME).await.unwrap();
            let when = format!("cut at step {at}");
            let whole = bench.cut.at(at, host.learn(&asked, &offer)).await;
            if let Some(whole) = whole {
                assert_eq!(whole.faults, [], "{when}");
                bench.is_settled(&when).await;
                break;
            }
            cuts += 1;
            let waits = bench.road().waiting.is_some();
            if waits {
                waited += 1;
                for reader in Reader::ALL {
                    let reads = bench.reader(reader).reads();
                    assert_eq!(reads.unwrap_err(), ReadError::NoPin, "{when}");
                }
                bench.asked_no_mcp(&when);
            }
            if by_a_pass && waits {
                let passed = host.pass(&asked).await;
                assert_eq!(passed, only(&[Did::Compared], &[]), "{when}");
            } else {
                let learned = host.learn(&asked, &offer).await;
                let did = [Did::PinLearned(new), Did::Compared];
                assert_eq!(learned, only(&did, &[]), "{when}");
            }
            bench.is_settled(&when).await;
        }
        // Before and after the look at the certificates, and before the read.
        assert_eq!((cuts, waited), (3, 1));
    }
}

#[tokio::test]
async fn a_certificate_learned_with_good_keys_is_compared_at_once() {
    let bench = Bench::new().await;
    let host = bench.host();
    let offer = host.offer(NAME).await.unwrap();
    let learned = host.learn(&bench.asked(), &offer).await;
    let pin = offer.pin().clone();
    assert_eq!(learned, only(&[Did::PinLearned(pin), Did::Compared], &[]));
    bench.is_settled("learned again").await;

    // A read that fails takes nothing from a pin that was shown before.
    bench.world().state().says = Some(("404 Not Found", String::new()));
    let learned = host.learn(&bench.asked(), &offer).await;
    assert_eq!(learned.faults, [Fault::Probe(ProbeFault::Declined(404))]);
    bench.world().state().says = None;
    bench.readers_read("learned with a read that failed").await;

    let before = bench.written(NAME);
    bench.world().state().ahead = 600;
    let learned = host.learn(&bench.asked(), &offer).await;
    assert!(matches!(learned.faults[..], [Fault::ClocksApart(_)]));
    let looked = host.offer(NAME).await;
    assert!(matches!(looked, Err(Fault::ClocksApart(_))), "{looked:?}");
    assert_eq!(bench.written(NAME), before);
}

/// A yes is for the certificate as it was shown, for that factory alone. An end
/// that came nearer is taken, and that of a pin which is held is never put off.
#[tokio::test]
async fn a_yes_is_good_for_what_was_shown() {
    let bench = Bench::of(&[(NAME, REPO), ("beta", "example/beta")]).await;
    let host = bench.host();
    steps_after_a_loss(&bench).await;
    let offer = host.offer(NAME).await.unwrap();
    let before = bench.written(NAME);
    let day = TimeDelta::days(1);
    for (made, ends) in [(day, TimeDelta::zero()), (TimeDelta::zero(), day)] {
        let change = |sign: i32| {
            let mut state = bench.world().state();
            state.certs[1].made += made * sign;
            state.certs[1].ends += ends * sign;
        };
        change(1);
        let learned = host.learn(&bench.asked(), &offer).await;
        assert_eq!(learned, only(&[], &[Fault::Changed]));
        assert_eq!(bench.written(NAME), before);
        change(-1);
    }
    // Beta says the very same of itself.
    let args = ["read-cert", "show", "--json"].map(str::to_owned);
    let same = factory_api::factory::Backend::run(&bench, NAME, &args).await;
    let same = String::from_utf8(same.unwrap().stdout).unwrap();
    bench.worlds[1].state().lies = vec![("read-cert show", Lie::Prints(same))];
    let other = bench.written("beta");
    let learned = host.learn(&bench.asked_of(1), &offer).await;
    assert_eq!(learned, only(&[], &[Fault::Changed]));
    assert_eq!(bench.written("beta"), other);

    let nearer = offer.ends() - day;
    bench.world().state().certs[1].ends = nearer;
    host.learn(&bench.asked(), &offer).await;
    assert_eq!(bench.pins()[0].ends(), nearer);
    // The factory says a later one now, and a person is shown that.
    bench.world().state().certs[1].ends = nearer + day * 100;
    let offer = host.offer(NAME).await.unwrap();
    let learned = host.learn(&bench.asked(), &offer).await;
    assert_eq!(learned.did, [Did::PinLearned(offer.pin().clone())]);
    assert_eq!(bench.pins()[0].ends(), nearer);
}

/// Two records came to have a pin or a key in common. Both stop, and a person's
/// command for one of them puts it right for both.
#[tokio::test]
async fn a_person_mends_what_two_records_have_in_common() {
    let bench = Bench::of(&[(NAME, REPO), ("beta", "example/beta")]).await;
    let (host, beta) = (bench.host(), bench.asked_of(1));
    let good = String::from_utf8(bench.written("beta")).unwrap();
    let ids = |n: usize| bench.worlds[n].state().keys[0].id.clone();
    let pins = |n: usize| bench.worlds[n].state().certs[0].pin().as_str().to_owned();
    for (theirs, ours, by_a_yes) in [(pins(1), pins(0), true), (ids(1), ids(0), false)] {
        let mixed = good.replace(&theirs, &ours);
        assert_ne!(mixed, good);
        std::fs::write(bench.records().join("beta/record.json"), mixed).unwrap();
        for asked in [bench.asked(), beta] {
            let passed = host.pass(&asked).await;
            let shared = Fault::Record(RecordError::Shared {
                what: if by_a_yes { "a pin" } else { "a key" },
                factory: asked.name.to_owned(),
                other: if asked == beta { NAME } else { "beta" }.to_owned(),
            });
            assert_eq!(passed, only(&[], &[shared]));
        }
        let mended = if by_a_yes {
            let offer = host.offer("beta").await.unwrap();
            host.learn(&beta, &offer).await
        } else {
            host.renew_keys(&beta).await
        };
        assert_eq!(mended.faults, []);
        assert_eq!(host.pass(&bench.asked()).await.faults, []);
        assert_eq!(host.pass(&beta).await.faults, []);
    }
}

/// What another writer changed while a person's command waited stands.
#[tokio::test]
async fn a_command_reads_the_record_under_the_lock() {
    let bench = Bench::new().await;
    let host = bench.host();
    let offer = host.offer(NAME).await.unwrap();
    let held = Writing::take_now(&bench.records(), NAME).unwrap();
    let (at, served) = (bench.world().at, bench.pins()[0].clone());
    let asked = bench.asked();
    let other = async {
        // The command has begun and waits by now.
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let new = host.new_key(&held, &asked, Reader::Session, at, &served);
        let new = new.await.unwrap();
        let mut road = bench.road();
        road.keys.set(Reader::Session, new.clone());
        Record::https(NAME, road).write(&held, real_now()).unwrap();
        drop(held);
        new
    };
    let (learned, new) = tokio::join!(host.learn(&asked, &offer), other);
    assert_eq!(learned.faults, []);
    assert_eq!(
        bench.road().keys.session,
        new,
        "the new key was written over"
    );
}

/// A key is made under the lock of its own factory, in this host's folder.
#[tokio::test]
async fn a_new_key_wants_the_right_of_its_own_factory() {
    let bench = Bench::of(&[(NAME, REPO), ("beta", "example/beta")]).await;
    let elsewhere = Bench::new().await;
    let (at, served) = (bench.world().at, bench.pins()[0].clone());
    for held in [
        Writing::take_now(&bench.records(), "beta").unwrap(),
        Writing::take_now(&elsewhere.records(), NAME).unwrap(),
    ] {
        let host = bench.host();
        let asked = bench.asked();
        let made = host.new_key(&held, &asked, Reader::Watch, at, &served);
        assert_eq!(made.await, Err(Fault::Contradicts));
    }
    assert_eq!(bench.world().count(""), 0);
}

/// Each factory has an answer of its own, and it reaches no other.
#[tokio::test]
async fn a_factory_that_stood_is_confirmed_by_its_own_answer() {
    let names = [
        (NAME, REPO),
        ("beta", "example/beta"),
        ("gamma", "example/gamma"),
        ("delta", "example/delta"),
        ("epsilon", "example/epsilon"),
    ];
    let bench = Bench::of(&names).await;
    let host = bench.host();
    let since = real_now() - TimeDelta::hours(9);
    let words = ["old", "ahead", "missing", "clock", "good"];
    for (world, word) in bench.worlds.iter().zip(words) {
        let mut state = world.state();
        state.word = word;
        state.written = match word {
            "missing" => None,
            "ahead" => Some(real_now() + TimeDelta::hours(1)),
            _ => Some(since),
        };
    }
    let all = names.map(|(name, _)| name);
    let ports = host.ports(&all).await;
    let mut ports = ports.into_iter().map(|(name, port)| (name, port.unwrap()));
    let mut stood = Vec::new();
    for word in [PortWord::Old, PortWord::Ahead, PortWord::Missing] {
        let (name, port) = ports.next().unwrap();
        let Port::Stood(one) = port else {
            panic!("{name}: {port:?}");
        };
        assert_eq!((one.factory(), one.word()), (name, word));
        stood.push(one);
    }
    assert_eq!(ports.next().unwrap().1, Port::WaitsForClock);
    assert_eq!(ports.next().unwrap().1, Port::Open);
    let [old, ahead, missing] = <[_; 3]>::try_from(stood).unwrap();
    assert_eq!(old.since(), Some(since));
    assert_eq!(old.stood_for().unwrap().num_hours(), 9);
    assert_eq!((ahead.stood_for(), missing.since()), (None, None));

    let confirms = || bench.worlds.iter().map(|w| w.count("read confirm"));
    assert_eq!(host.confirm(ahead, Answer::BroughtBack).await, Ok(false));
    assert_eq!(host.confirm(missing, Answer::NotNow).await, Ok(false));
    assert_eq!(confirms().sum::<usize>(), 0);
    assert_eq!(host.confirm(old, Answer::OnlyOff).await, Ok(true));
    assert_eq!(confirms().collect::<Vec<_>>(), [1, 0, 0, 0, 0]);
    assert_eq!(host.port(NAME).await, Ok(Port::Open));
}

/// The factory stands otherwise than the person was told, or stays shut.
#[tokio::test]
async fn an_answer_for_a_factory_that_changed_is_not_carried() {
    let bench = Bench::new().await;
    let host = bench.host();
    let stood = || async {
        match host.port(NAME).await.unwrap() {
            Port::Stood(stood) => stood,
            port => panic!("{port:?}"),
        }
    };
    bench.world().state().word = "old";
    let one = stood().await;
    bench.world().state().written = Some(real_now() - TimeDelta::days(30));
    assert_eq!(
        host.confirm(one, Answer::OnlyOff).await,
        Err(Fault::Changed)
    );
    let one = stood().await;
    bench.world().state().word = "clock";
    assert_eq!(
        host.confirm(one, Answer::OnlyOff).await,
        Err(Fault::Changed)
    );
    assert_eq!(bench.world().count("read confirm"), 0);

    bench.world().state().word = "old";
    let one = stood().await;
    bench.world().state().lies = vec![("read confirm", Lie::Prints(String::new()))];
    let shut = Fault::PortShut(PortWord::Old);
    assert_eq!(host.confirm(one, Answer::OnlyOff).await, Err(shut));

    // The time for which it stood is judged by two clocks that agree. One that
    // says itself that its clock is not right is told as that.
    bench.world().state().ahead = 30 * 24 * 60 * 60;
    let port = host.port(NAME).await;
    assert!(matches!(port, Err(Fault::ClocksApart(_))), "{port:?}");
    bench.world().state().word = "clock";
    assert_eq!(host.port(NAME).await, Ok(Port::WaitsForClock));

    bench.world().state().lies = vec![("read-cert show", Lie::NotRun)];
    let ports = host.ports(&[NAME]).await;
    assert_eq!(ports, [(NAME, Err(Fault::Unasked(Unasked::NotRun)))]);
}
