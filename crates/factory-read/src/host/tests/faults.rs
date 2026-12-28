//! A factory that lies, is silent or is another one, and clocks that are
//! wrong: the record stays as it is, and nothing leads to another road.

use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::Ordering::SeqCst;

use chrono::TimeDelta;
use factory_api::factory::Backend;

use super::*;
use crate::client::tests::server::Pair;
use crate::commands::{Place, PortWord};
use crate::host::{KeyPlace, PlaceFault};
use crate::record::{Reader, Record, RecordError, Road};
use crate::writing::Writing;

/// One pass, after which the record has the bytes it had, nothing was made or
/// switched, no reader was led to MCP and each fault is one plain line.
async fn left_alone(bench: &Bench, what: &str) -> Vec<Fault> {
    let before = bench.written(NAME);
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed.did, [], "{what}");
    assert_eq!(bench.written(NAME), before, "{what}: the record changed");
    for command in ["read-cert make", "read-cert switch", "read-key make"] {
        assert_eq!(bench.world().count(command), 0, "{what}: {command}");
    }
    bench.asked_no_mcp(what);
    for fault in &passed.faults {
        let line = fault.to_string();
        let plain = line.bytes().all(|b| matches!(b, b' '..=b'~'));
        assert!(plain && line.len() < 300, "{what}: {line:?}");
    }
    assert!(!passed.faults.is_empty(), "{what}: nothing was told");
    let told: Vec<_> = passed.faults.clone();
    if !matches!(told[0], Fault::Record(_)) {
        let last = bench.host().facts(NAME).last.unwrap();
        assert_eq!(last.faults, told, "{what}: the notes");
    }
    passed.faults
}

#[tokio::test]
async fn a_certificate_the_record_does_not_know_is_never_taken() {
    let bench = Bench::new().await;
    bench.all_due();
    let strange = {
        let mut state = bench.world().state();
        let (made, ends) = (state.certs[0].made, state.certs[0].ends);
        state.certs.push(world::Made {
            pair: Pair::make(),
            made,
            ends: ends + TimeDelta::days(60),
        });
        state.current = Some(1);
        state.certs[1].pin()
    };
    let told = left_alone(&bench, "the factory's word names another").await;
    let fault = Fault::StrangePin {
        pin: strange.clone(),
        place: Place::Current,
    };
    assert_eq!(told, [fault]);

    // Its word is as the record has it, and its port shows another.
    {
        let mut state = bench.world().state();
        (state.current, state.shows) = (Some(0), Some(1));
    }
    let told = left_alone(&bench, "the port shows another").await;
    let seen = Some(strange);
    assert_eq!(told, [Fault::Probe(ProbeFault::WrongPin { seen })]);
    let sent = bench.world().state().sent.clone();
    assert!(sent.is_empty(), "a key was sent: {sent:?}");
}

#[tokio::test]
async fn a_port_that_does_not_answer_well_is_told_and_changes_nothing() {
    let huge = format!(r#"{{"api": 1, "x": "{}"}}"#, "x".repeat(9 << 20));
    // A whole status that does not say of which repository it is.
    let nameless = status_of(REPO).replace(r#""repo""#, r#""other""#);
    for (status, body, fault) in [
        (
            "200 OK",
            status_of("example/other"),
            ProbeFault::OtherFactory,
        ),
        ("200 OK", "\u{1b}[2J".to_owned(), ProbeFault::NotUnderstood),
        (
            "200 OK",
            r#"{"api": 1}"#.to_owned(),
            ProbeFault::NotUnderstood,
        ),
        ("200 OK", nameless, ProbeFault::NotUnderstood),
        ("200 OK", huge, ProbeFault::TooLarge),
        ("403 Forbidden", String::new(), ProbeFault::KeyRefused(403)),
        ("404 Not Found", String::new(), ProbeFault::Declined(404)),
        ("302 Found", String::new(), ProbeFault::NotUnderstood),
    ] {
        let bench = Bench::new().await;
        bench.world().state().says = Some((status, body));
        let told = left_alone(&bench, status).await;
        assert_eq!(told, [Fault::Probe(fault)]);
    }
}

/// The three that the client waits for, side by side.
#[tokio::test]
async fn a_port_that_is_shut_or_silent_is_told() {
    let shut = async {
        let bench = Bench::new().await;
        bench.world().state().current = Some(0);
        let port = testing::Port::hold();
        let asked = crate::host::Asked {
            at: Some(port.at()),
            ..bench.asked()
        };
        let before = bench.written(NAME);
        let passed = bench.host().pass(&asked).await;
        assert_eq!(passed, only(&[], &[Fault::Probe(ProbeFault::Shut)]));
        assert_eq!(bench.written(NAME), before);
    };
    let silent = async {
        let bench = Bench::new().await;
        // It takes the connection and says nothing.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let asked = crate::host::Asked {
            at: Some(port.local_addr().unwrap()),
            ..bench.asked()
        };
        let before = bench.written(NAME);
        let passed = bench.host().pass(&asked).await;
        assert_eq!(passed, only(&[], &[Fault::Probe(ProbeFault::Slow)]));
        assert_eq!(bench.written(NAME), before);
    };
    tokio::join!(shut, silent);
}

#[tokio::test]
async fn a_command_that_does_not_answer_well_changes_nothing() {
    let huge = format!(r#"{{"api": 1, "x": "{}"}}"#, "x".repeat(65 << 10));
    let signs = "{\"api\": 1, \"now\": \"\u{1b}[2J\u{202e}\"}".to_owned();
    for (lie, fault) in [
        (Lie::Prints(huge), Unasked::TooLarge),
        (Lie::Prints(signs), Unasked::NotUnderstood),
        (Lie::Prints(String::new()), Unasked::NotUnderstood),
        (
            Lie::Prints(r#"{"api": 2}"#.to_owned()),
            Unasked::NotUnderstood,
        ),
        (Lie::Exits(75), Unasked::Ended(Some(75))),
        (Lie::NotRun, Unasked::NotRun),
    ] {
        let bench = Bench::new().await;
        bench.all_due();
        bench.world().state().lies = vec![("read-cert show", lie)];
        let told = left_alone(&bench, &format!("{fault:?}")).await;
        assert_eq!(told, [Fault::Unasked(fault)]);
        assert!(bench.world().state().sent.is_empty(), "{fault:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_command_that_never_ends_is_left() {
    let bench = Bench::new().await;
    bench.world().state().lies = vec![("read-cert show", Lie::Never)];
    let told = left_alone(&bench, "a command without end").await;
    assert_eq!(told, [Fault::Unasked(Unasked::Slow)]);
}

/// A port that is shut by the factory's own word, and a factory without a
/// certificate. The port is not asked.
#[tokio::test]
async fn a_factory_that_keeps_its_port_shut_is_told() {
    for (word, is) in [
        ("old", PortWord::Old),
        ("ahead", PortWord::Ahead),
        ("missing", PortWord::Missing),
        ("clock", PortWord::Clock),
        ("later", PortWord::Unknown),
    ] {
        let bench = Bench::new().await;
        bench.world().state().word = word;
        let told = left_alone(&bench, word).await;
        assert_eq!(told, [Fault::PortShut(is)]);
        assert!(bench.world().state().sent.is_empty(), "{word}");
        assert_eq!(bench.world().count("read confirm"), 0, "{word}");
    }
    let bench = Bench::new().await;
    bench.world().state().current = None;
    let told = left_alone(&bench, "no certificate").await;
    assert_eq!(told, [Fault::NoCertificate]);
}

#[tokio::test]
async fn nothing_is_trusted_while_two_clocks_differ() {
    const MINUTE: i64 = 60;
    for (factory, host, apart) in [
        (4 * MINUTE, 0, false),
        (-4 * MINUTE, 0, false),
        (6 * MINUTE, 0, true),
        (-6 * MINUTE, 0, true),
        (0, 20 * 24 * 60 * MINUTE, true),
        (0, -20 * 24 * 60 * MINUTE, true),
    ] {
        let bench = Bench::new().await;
        bench.world().state().ahead = factory;
        bench.ahead.store(host, SeqCst);
        if !apart {
            let passed = bench.host().pass(&bench.asked()).await;
            assert_eq!(passed, only(&[Did::Compared], &[]), "{factory}");
            continue;
        }
        let told = left_alone(&bench, "two clocks").await;
        let [Fault::ClocksApart(seconds)] = told[..] else {
            panic!("{factory} {host}: {told:?}");
        };
        assert!((seconds - (factory - host)).abs() < 30, "{seconds}");
    }

    // So far back that the pins of the record would be good for too long.
    let bench = Bench::new().await;
    bench.ahead.store(-400 * 24 * 60 * MINUTE, SeqCst);
    let told = left_alone(&bench, "a clock of last year").await;
    let damaged = RecordError::Damaged("a pin ends too late");
    assert_eq!(told, [Fault::Record(damaged)]);
    assert_eq!(bench.world().count(""), 0);
    bench.ahead.store(0, SeqCst);
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed, only(&[Did::Compared], &[]));
}

/// Both clocks went ahead together and came back: the comparison lies ahead,
/// which stops the readers, and the next pass puts it right.
#[tokio::test]
async fn a_comparison_that_lies_ahead_is_put_right() {
    const DAY: i64 = 24 * 60 * 60;
    let bench = Bench::new().await;
    bench.ahead.store(2 * DAY, SeqCst);
    bench.world().state().ahead = 2 * DAY;
    bench.host().pass(&bench.asked()).await;
    assert!(!bench.road().is_compared(real_now()));
    bench.ahead.store(0, SeqCst);
    bench.world().state().ahead = 0;
    assert_eq!(bench.host().facts(NAME).is_compared, Some(false));
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed, only(&[Did::Compared], &[]));
    bench.is_settled("the clocks are right again").await;
}

#[tokio::test]
async fn a_record_or_a_key_file_that_is_not_ones_own_is_not_used() {
    let bench = Bench::new().await;
    let file = bench.records().join(format!("{NAME}.json"));
    let mode = |file: &std::path::Path, mode| {
        std::fs::set_permissions(file, PermissionsExt::from_mode(mode)).unwrap();
    };
    mode(&file, 0o664);
    let told = left_alone(&bench, "a record that others write").await;
    assert_eq!(told, [Fault::Record(RecordError::Open)]);
    mode(&file, 0o644);
    mode(&bench.records(), 0o777);
    let told = left_alone(&bench, "a folder that others write").await;
    assert_eq!(told, [Fault::Record(RecordError::Open)]);
    mode(&bench.records(), 0o755);

    let own = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(&file).unwrap());
    for owner in [Some(own + 1), None] {
        let mut host = bench.host();
        host.owner = owner;
        // Root's own files are taken by every host, so this says nothing there.
        if own != 0 || owner.is_none() {
            let not_ours = RecordError::NotOurs;
            let passed = host.pass(&bench.asked()).await;
            assert_eq!(passed, only(&[], &[Fault::Record(not_ours)]));
            assert_eq!(host.facts(NAME).road, Err(not_ours));
        }
    }
    assert_eq!(bench.world().count(""), 0);

    let road = bench.road();
    let watch = Reader::Watch.key_file(NAME, &road.keys.watch);
    mode(&bench.keys().join(&watch), 0o640);
    let told = left_alone(&bench, "a key file that others read").await;
    assert_eq!(told, [Fault::KeyFile(Reader::Watch, PlaceFault::Open)]);
    mode(&bench.keys().join(&watch), 0o600);
    std::fs::write(bench.keys().join(&watch), key("0dd0dd00")).unwrap();
    let told = left_alone(&bench, "another key in the file").await;
    assert_eq!(told, [Fault::KeyFile(Reader::Watch, PlaceFault::Damaged)]);
    assert!(bench.world().state().sent.is_empty(), "a key was sent");

    // Another reader's file stops the comparison of nobody.
    let bench = Bench::new().await;
    let session = Reader::Session.key_file(NAME, &bench.road().keys.session);
    bench.remove(Reader::Session, &session).await.unwrap();
    let passed = bench.host().pass(&bench.asked()).await;
    let missing = Fault::KeyFile(Reader::Session, PlaceFault::Missing);
    assert_eq!(passed, only(&[Did::Compared], &[missing]));
}

#[tokio::test]
async fn one_factory_touches_no_other() {
    let bench = Bench::of(&[(NAME, REPO), ("beta", "example/beta")]).await;
    bench.all_due();
    let other = bench.written("beta");
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed.faults, []);
    assert_eq!(bench.written("beta"), other);
    assert_eq!(bench.worlds[1].count(""), 0);
    let left = names_in(&bench.keys());
    assert_eq!(left.iter().filter(|n| n.starts_with("beta.")).count(), 3);

    // One that answers with the certificate of the other is not taken for it,
    // not even by a person's yes.
    let certs = {
        let mut state = bench.worlds[1].state();
        std::mem::take(&mut state.certs)
    };
    let pin = certs[0].pin();
    let mut lie = r#"{"api": 1, "now": "NOW", "state": {"word": "good"}, "current":
        {"pin": "PIN", "made": "NOW", "ends": "ENDS", "certificate": ""}}"#
        .replace("PIN", pin.as_str());
    let ends = real_now() + TimeDelta::days(90);
    lie = lie.replace("ENDS", &crate::time::text(ends));
    lie = lie.replace("NOW", &crate::time::text(real_now()));
    bench.world().state().lies = vec![("read-cert show", Lie::Prints(lie))];
    let before = bench.written(NAME);
    let learned = bench.host().learn(&bench.asked(), &pin).await;
    let mixed = Fault::Record(RecordError::Mixed("a pin"));
    assert_eq!(learned, only(&[], &[mixed]));
    assert_eq!(
        (bench.written(NAME), bench.written("beta")),
        (before, other)
    );
}

#[tokio::test]
async fn a_factory_read_over_mcp_is_left_alone() {
    let bench = Bench::new().await;
    std::fs::remove_file(bench.records().join(format!("{NAME}.json"))).unwrap();
    let lost = bench.host().pass(&bench.asked()).await;
    let missing = Fault::Record(RecordError::Missing);
    assert_eq!(lost, only(&[], &[missing]));
    let held = Writing::take_now(&bench.records(), NAME).unwrap();
    Record::first_mcp(&held, real_now()).unwrap();
    drop(held);
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed, only(&[], &[]));
    let passed = bench.host().renew_keys(&bench.asked()).await;
    assert_eq!(passed, only(&[], &[Fault::NotHttps]));
    let facts = bench.host().facts(NAME);
    assert_eq!((facts.road, facts.is_compared), (Ok(Road::Mcp), None));
    assert!(facts.keys.is_empty() && facts.last.is_none());
    assert_eq!(bench.world().count(""), 0);
}

/// The doctor's facts, with the notes there, gone, damaged and another's.
#[tokio::test]
async fn the_facts_are_the_records_and_the_last_passes() {
    let bench = Bench::new().await;
    let host = bench.host();
    assert_eq!(host.facts(NAME).last, None);
    host.pass(&bench.asked()).await;
    let ends = bench.world().state().keys[1].ends;
    bench.world().state().lies = vec![("read-cert show", Lie::Exits(1))];
    let fault = Fault::Unasked(Unasked::Ended(Some(1)));
    assert_eq!(
        host.pass(&bench.asked()).await.faults,
        std::slice::from_ref(&fault)
    );

    let facts = host.facts(NAME);
    let last = facts.last.clone().unwrap();
    assert_eq!(last.faults, [fault]);
    assert!(real_now() - last.at < TimeDelta::minutes(2));
    assert_eq!(facts.compared(), Some(bench.road().compared));
    assert_eq!(facts.pins(), bench.road().pins);
    assert_eq!(facts.is_compared, Some(true));
    // What an earlier pass heard of the keys stands on.
    assert_eq!(facts.keys.len(), 3);
    assert_eq!(facts.keys[1].reader, Reader::Console);
    assert_eq!(facts.keys[1].ends, Some(ends));

    let notes = bench.records().join(format!("{NAME}.pass"));
    std::fs::write(&notes, "{").unwrap();
    let facts = host.facts(NAME);
    assert_eq!((facts.last, facts.keys[1].ends), (None, None));
    assert!(facts.road.is_ok());
    assert!(host.facts("../acme").road.is_err());
}

/// The fake prints what the real channel would: no test asks it by hand but
/// this one, which holds its key to the form that the client takes.
#[tokio::test]
async fn the_made_up_factory_speaks_the_factorys_form() {
    let bench = Bench::new().await;
    let args = ["read-key", "list", "--json"].map(str::to_owned);
    let out = bench.run(NAME, &args).await.unwrap();
    let list = crate::answers::Body::new(&out.stdout, 1 << 16).unwrap();
    assert_eq!(list.key_list().unwrap().keys.len(), 3);
    assert!(crate::commands::Key::new(&key("0dd0dd00")).is_some());
}
