//! A factory that lies, is silent or is another one, and clocks that are
//! wrong: the record stays as it is, and nothing leads to another road.

use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::Ordering::SeqCst;

use chrono::TimeDelta;
use factory_api::factory::Backend;

use super::*;
use crate::client::tests::server::Pair;
use crate::commands::{CertPin, Place, PortWord};
use crate::host::{Command, KeyPlace, PlaceFault};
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

/// A factory whose word or port names a certificate that is not in its record.
/// The renewal and the keys are due, and none is made.
async fn with_a_strange_one() -> (Bench, CertPin) {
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
        state.certs[1].pin()
    };
    (bench, strange)
}

/// The factory's word names another certificate, whatever else is wrong with
/// it: that one is not taken, and the one it has no more goes at once.
#[tokio::test]
async fn a_certificate_the_record_does_not_know_is_never_taken() {
    let clocks = |bench: &Bench| bench.world().state().ahead = -3600;
    let shut = |bench: &Bench| bench.world().state().word = "old";
    let good = |_: &Bench| {};
    for set in [good as fn(&Bench), clocks, shut] {
        let (bench, strange) = with_a_strange_one().await;
        let (old, before) = (bench.pins()[0].pin().clone(), bench.road());
        bench.world().state().current = Some(1);
        set(&bench);
        let passed = bench.host().pass(&bench.asked()).await;
        assert_eq!(passed.did, [Did::PinDropped(old)]);
        let fault = Fault::StrangePin {
            pin: strange,
            place: Place::Current,
        };
        assert_eq!(passed.faults.last(), Some(&fault));
        let after = bench.road();
        assert_eq!((&after.pin, &after.waiting), (&None, &None));
        assert_eq!((after.compared, after.keys), (before.compared, before.keys));
        for command in ["read-cert make", "read-cert switch", "read-key"] {
            assert_eq!(bench.world().count(command), 0, "{command}");
        }
        assert!(bench.world().state().sent.is_empty());
        assert!(bench.host().facts(NAME).pins().is_empty());
        bench.asked_no_mcp("a strange certificate");
        // It stays so, and the facts of the fault do too.
        let told = left_alone(&bench, "the same an hour later").await;
        assert_eq!(told.last(), Some(&fault));
    }
}

#[tokio::test]
async fn a_port_that_shows_another_certificate_gets_no_key() {
    let (bench, strange) = with_a_strange_one().await;
    bench.world().state().shows = Some(1);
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
    // It takes each connection and ends it: at once, or when it has heard the first word.
    let ends = async |hears: bool| {
        let bench = Bench::new().await;
        let port = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = port.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = port.accept().await {
                if hears {
                    use tokio::io::AsyncReadExt as _;
                    tokio::spawn(async move { stream.read(&mut [0; 1]).await });
                }
            }
        });
        let asked = crate::host::Asked {
            at: Some(at),
            ..bench.asked()
        };
        let fault = if hears {
            ProbeFault::Cut
        } else {
            ProbeFault::Shut
        };
        let passed = bench.host().pass(&asked).await;
        assert_eq!(passed, only(&[], &[Fault::Probe(fault)]));
        let keeps = crate::takes(at, std::time::Duration::from_secs(2)).await;
        assert_eq!(keeps, hears);
    };
    tokio::join!(shut, silent, ends(false), ends(true));
}

#[tokio::test]
async fn a_command_that_does_not_answer_well_changes_nothing() {
    let huge = format!(r#"{{"api": 1, "x": "{}"}}"#, "x".repeat(65 << 10));
    let signs = "{\"api\": 1, \"now\": \"\u{1b}[2J\u{202e}\"}".to_owned();
    for (lie, fault) in [
        (Lie::Prints(huge), Unasked::TooLarge),
        (Lie::TooLong, Unasked::TooLarge),
        (Lie::Prints(signs), Unasked::NotUnderstood),
        (Lie::Prints(String::new()), Unasked::NotUnderstood),
        (
            Lie::Prints(r#"{"api": 2}"#.to_owned()),
            Unasked::NotUnderstood,
        ),
        (Lie::Exits(75), Unasked::Busy),
        (Lie::NotRun, Unasked::NotRun),
        (Lie::TimedOut, Unasked::Slow),
    ] {
        let bench = Bench::new().await;
        bench.all_due();
        bench.world().state().lies = vec![("read-cert show", lie)];
        let told = left_alone(&bench, &format!("{fault:?}")).await;
        assert_eq!(told, [Fault::Unasked(fault)]);
        assert!(bench.world().state().sent.is_empty(), "{fault:?}");
    }
}

/// The command path is shut while the renewal is due, and the port shows a certificate
/// that is good in all but that no command named it. It is not taken, the renewal
/// stops, and it says why.
#[tokio::test]
async fn nothing_is_taken_from_the_network_while_the_command_path_is_shut() {
    for (lie, why) in [
        (Lie::NotRun, Unasked::NotRun),
        (Lie::TimedOut, Unasked::Slow),
    ] {
        let (bench, _) = with_a_strange_one().await;
        bench.world().state().shows = Some(1);
        bench.world().state().lies = vec![("", lie)];
        let keys = world::names_in(&bench.keys());
        let told = left_alone(&bench, &format!("{why:?}")).await;
        assert_eq!(told, [Fault::Unasked(why)]);
        assert!(told[0].to_string().starts_with("the factory's command "));
        assert_eq!(world::names_in(&bench.keys()), keys, "{why:?}");
        assert!(bench.world().state().sent.is_empty(), "{why:?}");
    }
}

/// It is shut behind the good read, as the new certificate is asked for.
#[tokio::test]
async fn a_certificate_that_no_command_gives_is_taken_from_nowhere() {
    let bench = Bench::new().await;
    bench.all_due();
    let before = bench.pins();
    bench.world().state().lies = vec![("read-cert make", Lie::NotRun)];
    let passed = bench.host().pass(&bench.asked()).await;
    assert_eq!(passed.faults, [Fault::Unasked(Unasked::NotRun)]);
    assert_eq!(bench.pins(), before);
    bench.readers_read("no new certificate").await;
    bench.world().state().lies.clear();
    assert_eq!(bench.host().pass(&bench.asked()).await.faults, []);
    assert_ne!(bench.pins(), before);
    bench.is_settled("the command path is open again").await;
}

/// What each exit of the factory's commands means, by its contract. Whether the machine
/// runs is asked after the two alone that the host's own way there gives too.
#[tokio::test]
async fn an_exit_has_the_meaning_that_the_contract_gives_it() {
    let refused = Unasked::Refused;
    for (command, status, up, off) in [
        (
            "read-cert show",
            1,
            refused(Command::CertShow),
            Unasked::Off(1),
        ),
        (
            "read-key list",
            1,
            refused(Command::KeyList),
            Unasked::Off(1),
        ),
        (
            "read-key make",
            1,
            refused(Command::KeyMake),
            Unasked::Off(1),
        ),
        (
            "read-cert make",
            1,
            refused(Command::CertMake),
            Unasked::Off(1),
        ),
        (
            "read-cert switch",
            1,
            refused(Command::CertSwitch),
            Unasked::Off(1),
        ),
        (
            "read-cert show",
            255,
            Unasked::Ended(Some(255)),
            Unasked::Off(255),
        ),
        ("read-cert show", 75, Unasked::Busy, Unasked::Busy),
        ("read-key make", 75, Unasked::Busy, Unasked::Busy),
        ("read-key list", 78, Unasked::Unset, Unasked::Unset),
        (
            "read-key list",
            64,
            Unasked::Ended(Some(64)),
            Unasked::Ended(Some(64)),
        ),
        (
            "read-key make",
            137,
            Unasked::Ended(None),
            Unasked::Ended(None),
        ),
        (
            "read-key list",
            2,
            Unasked::Ended(Some(2)),
            Unasked::Ended(Some(2)),
        ),
    ] {
        // A release that answers what nobody understands says nothing of the machine.
        for (is_up, api) in [
            (true, None),
            (false, Some(Lie::Exits(1))),
            (false, Some(Lie::Prints("junk".to_owned()))),
        ] {
            let when = format!("{command}, {status}, {is_up}");
            let bench = Bench::new().await;
            bench.all_due();
            let mut lies = vec![(command, Lie::Exits(status))];
            // The host's own word for each command, once the machine is off.
            lies.extend(api.map(|api| ("api", api)));
            bench.world().state().lies = lies;
            let faults = bench.host().pass(&bench.asked()).await.faults;
            let want = Fault::Unasked(if is_up { up } else { off });
            assert!(faults.contains(&want), "{when}: {faults:?}");
            let asked = bench.world().count("api");
            assert_eq!(asked > 0, matches!(status, 1 | 255), "{when}");
        }
    }
    let bench = Bench::new().await;
    bench.all_due();
    assert_eq!(bench.host().pass(&bench.asked()).await.faults, []);
    assert_eq!(bench.world().count("api"), 0, "a pass that is good");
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
    let passed = bench.host().pass(&bench.asked()).await;
    assert!(matches!(passed.did[..], [Did::PinDropped(_)]));
    assert_eq!(passed.faults, [Fault::NoCertificate]);
    assert!(bench.pins().is_empty());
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
    let file = bench.records().join(NAME).join("record.json");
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
            assert_eq!(passed, only(&[], &[Fault::Record(not_ours.clone())]));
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
    // The key that left the container is the watch's alone, each time.
    let taken = std::mem::take(&mut *bench.taken.lock().unwrap());
    assert!(taken.iter().all(|file| *file == watch), "{taken:?}");

    // Another reader's file stops the comparison of nobody.
    let bench = Bench::new().await;
    let session = Reader::Session.key_file(NAME, &bench.road().keys.session);
    bench.remove(Reader::Session, &session).await.unwrap();
    let passed = bench.host().pass(&bench.asked()).await;
    let missing = Fault::KeyFile(Reader::Session, PlaceFault::Missing);
    assert_eq!(
        passed,
        only(&[Did::Compared], std::slice::from_ref(&missing))
    );
    let console = Reader::Console.key_file(NAME, &bench.road().keys.console);
    std::fs::write(bench.keys().join(&console), key("0dd0dd00")).unwrap();
    let passed = bench.host().pass(&bench.asked()).await;
    let damaged = Fault::KeyFile(Reader::Console, PlaceFault::Damaged);
    assert_eq!(passed.faults, [damaged, missing]);
    let taken = bench.taken.lock().unwrap().clone();
    assert!(taken.iter().all(|f| f.contains(".watch.")), "{taken:?}");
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
    let offer = bench.host().offer(NAME).await.unwrap();
    assert_eq!(*offer.pin(), pin);
    let learned = bench.host().learn(&bench.asked(), &offer).await;
    let others = Fault::OthersPin {
        pin,
        factory: NAME.to_owned(),
        other: "beta".to_owned(),
    };
    assert_eq!(learned, only(&[], &[others]));
    assert_eq!(
        (bench.written(NAME), bench.written("beta")),
        (before, other)
    );
}

#[tokio::test]
async fn a_factory_read_over_mcp_is_left_alone() {
    let bench = Bench::new().await;
    std::fs::remove_file(bench.records().join(NAME).join("record.json")).unwrap();
    let lost = bench.host().pass(&bench.asked()).await;
    let missing = Fault::Record(RecordError::Missing);
    assert_eq!(lost, only(&[], &[missing]));
    let held = Writing::take_now(&bench.records(), NAME).unwrap();
    Record::first_mcp(&held, crate::Before::NoKey, real_now()).unwrap();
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
    let fault = Fault::Unasked(Unasked::Refused(Command::CertShow));
    assert_eq!(
        host.pass(&bench.asked()).await.faults,
        std::slice::from_ref(&fault)
    );

    let facts = host.facts(NAME);
    let last = facts.last.clone().unwrap();
    assert_eq!(last.faults, [fault]);
    assert!(real_now() - last.at < TimeDelta::minutes(2));
    assert_eq!(facts.compared(), Some(bench.road().compared));
    assert_eq!(facts.pins(), bench.pins().iter().collect::<Vec<_>>());
    assert_eq!(facts.is_compared, Some(true));
    // What an earlier pass heard of the keys stands on.
    assert_eq!(facts.keys.len(), 3);
    assert_eq!(facts.keys[1].reader, Reader::Console);
    assert_eq!(facts.keys[1].ends, Some(ends));

    let notes = bench.records().join(NAME).join("notes.json");
    let mode = std::fs::metadata(&notes).unwrap().permissions().mode();
    assert_eq!(mode & 0o7777, 0o600);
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
