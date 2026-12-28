//! A person's yes to a certificate, and their answer for a factory that stood.

use chrono::TimeDelta;

use super::*;
use crate::commands::{CertPin, PortWord};
use crate::host::{Answer, Port};

/// The steps after a private key was lost: the keys go, a new certificate is
/// served, a person says yes to it, and only then are there new keys.
#[tokio::test]
async fn a_person_learns_a_new_certificate_by_its_pin() {
    let bench = Bench::new().await;
    let host = bench.host();
    let old = bench.road().pins[0].clone();
    let offer = host.offer(NAME).await.unwrap();
    assert!(offer.is_held());

    let run = |line: &str| {
        let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
        let bench = &bench;
        async move {
            let out = factory_api::factory::Backend::run(bench, NAME, &args).await;
            assert!(out.unwrap().ok());
        }
    };
    bench.world().state().keys.clear();
    run("read-cert make --json").await;
    let new = bench.world().state().certs[1].pin();
    run(&format!("read-cert switch --to {} --json", new.as_str())).await;

    let before = bench.written(NAME);
    let offer = host.offer(NAME).await.unwrap();
    assert_eq!((&offer.held, &offer.pin), (&vec![old.clone()], &new));
    assert!(!offer.is_held());
    assert_eq!(bench.written(NAME), before, "a look changed the record");

    for no in [old.pin().clone(), CertPin::new(&"a".repeat(64)).unwrap()] {
        let learned = host.learn(&bench.asked(), &no).await;
        assert_eq!((learned.did.len(), learned.faults.len()), (0, 2));
        assert_eq!(learned.faults[1], Fault::Changed);
        assert_eq!(bench.written(NAME), before);
    }
    // New keys for a certificate that nobody said yes to are none.
    let passed = host.renew_keys(&bench.asked()).await;
    assert!(matches!(passed.faults[..], [Fault::StrangePin { .. }]));
    assert_eq!(bench.world().count("read-key make"), 0);

    let compared = bench.road().compared;
    let learned = host.learn(&bench.asked(), &new).await;
    let refused = Fault::Probe(ProbeFault::KeyRefused(401));
    assert_eq!(learned, only(&[Did::PinLearned(new.clone())], &[refused]));
    let road = bench.road();
    assert_eq!((road.pins.len(), road.pins[0].pin()), (1, &new));
    assert_eq!(road.compared, compared, "a refused read is no comparison");
    let passed = host.renew_keys(&bench.asked()).await;
    assert_eq!(passed.faults, []);
    bench.is_settled("a person learned the certificate").await;
}

#[tokio::test]
async fn a_certificate_learned_with_good_keys_is_compared_at_once() {
    let bench = Bench::new().await;
    let pin = bench.world().state().certs[0].pin();
    let learned = bench.host().learn(&bench.asked(), &pin).await;
    assert_eq!(learned, only(&[Did::PinLearned(pin), Did::Compared], &[]));
    bench.is_settled("learned again").await;

    let bench = Bench::new().await;
    bench.world().state().ahead = 600;
    let before = bench.written(NAME);
    let pin = bench.world().state().certs[0].pin();
    let learned = bench.host().learn(&bench.asked(), &pin).await;
    assert!(matches!(learned.faults[..], [Fault::ClocksApart(_)]));
    assert_eq!(bench.written(NAME), before);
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

    bench.world().state().lies = vec![("read-cert show", Lie::NotRun)];
    let ports = host.ports(&[NAME]).await;
    assert_eq!(ports, [(NAME, Err(Fault::Unasked(Unasked::NotRun)))]);
}
