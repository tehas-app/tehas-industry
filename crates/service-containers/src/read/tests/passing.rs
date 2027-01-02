//! The hourly pass, and what the doctor says after it.

use std::sync::{Condvar, Mutex};

use chrono::TimeDelta;
use factory_api::factory::{Backend, Output};
use factory_read::Mark;

use super::leaving::mark;
use super::town::{ACME, BETA, Pair, Town};
use super::*;
use crate::read::doctor::told_by;
use crate::read::words::NEXT;
use crate::read::{Pass, moved_back, pass};

pub(super) fn passed(town: &Town) -> Pass {
    let all = town.s.factories.values();
    let done = std::thread::scope(|threads| {
        let run = || pass(&town.l, &town.machines, None, town, &mark(), all);
        threads.spawn(run).join().unwrap()
    });
    for line in done.wrong.iter().chain(&done.waits) {
        assert_eq!(line.matches(NEXT).count(), 1, "{line}");
    }
    done
}

/// Another command holds the factory's lock while a person renews the keys: one line for
/// all three, which names the same command, and the doctor's names the pass.
#[tokio::test(flavor = "multi_thread")]
async fn one_cause_for_three_keys_is_told_once() {
    let town = both();
    town.of(ACME, |f| f.exits = vec![("read-key make", Some(75))]);
    let why = super::asking::keys(&town, 0).unwrap().0.unwrap_err();
    assert_eq!(why.lines().count(), 1, "{why}");
    let again = "Next: the same command again in a moment: sudo industry read keys acme-web";
    assert!(
        why.contains("ended with 75, as another command") && why.ends_with(again),
        "{why}"
    );
    // How a make ends says nothing of the key, so that is told beside the cause.
    let (wrong, _) = told(&town);
    assert_eq!(wrong.len(), 2, "{wrong:?}");
    let waits = |l: &String| l.ends_with("Next: none now, the next hourly pass looks again");
    assert!(wrong.iter().all(waits), "{wrong:?}");
    assert!(wrong[1].contains("may be good there still"), "{wrong:?}");
    town.of(ACME, |f| f.exits.clear());
    assert_eq!(super::asking::keys(&town, 0).unwrap().0, Ok(()));
    town.is_settled(ACME, "the lock is free");
}

/// Without a mark no pass runs, and the doctor names the step for that, but only on a host
/// that reads a factory over HTTPS.
#[tokio::test(flavor = "multi_thread")]
async fn the_doctor_names_a_host_without_an_id() {
    let asks = |town: &Town| told_by(town, &town.machines, &town.l, &town.s, || None).0;
    assert_eq!(asks(&Town::new()), Vec::<String>::new());
    let said = asks(&both());
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].ends_with("Next: sudo systemd-machine-id-setup"),
        "{said:?}"
    );
}

/// The doctor's lines, those that are wrong and those that are not. Each has one
/// next step.
pub(super) fn told(town: &Town) -> (Vec<String>, Vec<String>) {
    let (steps, (wrong, notes)) = (
        town.log().len(),
        told_by(town, &town.machines, &town.l, &town.s, || Some(mark())),
    );
    for line in wrong.iter().chain(&notes) {
        assert_eq!(line.matches(NEXT).count(), 1, "{line}");
        assert!(!line.contains('\n'), "{line}");
    }
    let asked = &town.log()[steps..];
    assert!(!asked.iter().any(|l| l.contains(": tehas ")), "{asked:?}");
    (wrong, notes)
}

/// Both read over HTTPS.
pub(super) fn both() -> Town {
    let town = Town::new();
    for name in [ACME, BETA] {
        assert_eq!(town.turned_on(name).0, Ok(()));
    }
    town
}

pub(super) fn compared(town: &Town, name: &str) -> DateTime<Utc> {
    match road(&town.l, name) {
        Ok(Road::Https(road)) => road.compared,
        other => panic!("{other:?}"),
    }
}

/// The record of `name` as it would be `days` ago.
pub(super) fn age(town: &Town, name: &str, days: i64) {
    let Ok(Road::Https(mut road)) = road(&town.l, name) else {
        panic!("not HTTPS");
    };
    road.compared -= TimeDelta::days(days);
    let held = Writing::take_now(&town.l.read_records(), name).unwrap();
    Record::https(name, road).write(&held, now()).unwrap();
}

/// One factory does not answer; the other is compared, and the list has both, since a
/// silence takes nobody's line.
#[tokio::test(flavor = "multi_thread")]
async fn a_silent_factory_holds_no_other_up() {
    let town = both();
    let two = list(&town.l);
    fs::remove_file(town.l.read_factories()).unwrap();
    fs::write(town.l.read_factories(), "").unwrap();
    for name in [ACME, BETA] {
        age(&town, name, 1);
    }
    town.of(ACME, |f| f.features = None);
    let done = passed(&town);
    let counts = (done.good, done.waits.len(), done.wrong.len());
    assert_eq!(counts, (1, 1, 0), "{done:?}");
    assert!(done.waits[0].starts_with("factory acme-web: the factory's command ended with 1, and"));
    assert!(now() - compared(&town, BETA) < TimeDelta::minutes(1));
    assert!(now() - compared(&town, ACME) > TimeDelta::hours(23));
    assert_eq!(list(&town.l), two);
    // The doctor has it from the notes, for that one alone.
    let (wrong, _) = told(&town);
    assert_eq!(wrong, done.waits);
    // Silent for so long that its readers have stopped, it wants a person.
    age(&town, ACME, 4);
    let old = passed(&town);
    assert_eq!((old.waits.len(), old.wrong), (0, done.waits));
}

/// A backend whose answers wait: how many are asked at once.
struct Waits {
    now: Mutex<(usize, usize)>,
    more: Condvar,
    want: usize,
}

impl Backend for Waits {
    async fn run(&self, _: &str, _: &[String]) -> std::io::Result<Output> {
        let mut now = self.now.lock().unwrap();
        now.0 += 1;
        now.1 = now.1.max(now.0);
        self.more.notify_all();
        let until = Duration::from_secs(5);
        let whole = |now: &mut (usize, usize)| now.1 < self.want;
        now = self.more.wait_timeout_while(now, until, whole).unwrap().0;
        // One more would come in now, where there was one.
        drop(now);
        std::thread::sleep(Duration::from_millis(50));
        self.now.lock().unwrap().0 -= 1;
        Err(std::io::Error::other("made up"))
    }
}

/// Eight at once and no more, each in a thread of its own: a step holds its thread.
#[test]
fn eight_factories_are_visited_at_once() {
    let (_dir, l) = host();
    let names: Vec<String> = (0..12).map(|n| format!("factory-{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    first(&l, &names);
    let m = FakeMachines::new();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let one = provision::layout::load_settings(&l, &example)
        .unwrap()
        .settings
        .factories[ACME]
        .clone();
    let mut all = Vec::new();
    for (n, name) in (1..).zip(&names) {
        to_https(&l, name, n);
        machine(&m, name, pin_at(20 + n));
        let mut f = one.clone();
        f.name = (*name).to_owned();
        all.push(f);
    }
    let waits = Waits {
        now: Mutex::default(),
        more: Condvar::new(),
        want: 8,
    };
    let own: Mark = mark();
    let done = pass(&l, &m, None, &waits, &own, &all);
    assert_eq!(waits.now.lock().unwrap().1, 8);
    let counts = (done.good, done.waits.len(), done.wrong.len());
    assert_eq!(counts, (0, 12, 0));
    // In the order of the settings, whoever was first.
    let first: Vec<_> = done
        .waits
        .iter()
        .map(|l| l.split(':').next().unwrap())
        .collect();
    let want: Vec<String> = names.iter().map(|n| format!("factory {n}")).collect();
    assert_eq!(first, want);
}

/// One over MCP is asked for the keys that it has alone, and on a host where none is read over HTTPS the pass
/// writes no list. A lost record is told and not made anew.
#[tokio::test(flavor = "multi_thread")]
async fn a_factory_of_mcp_is_left_alone() {
    let town = Town::new();
    let done = passed(&town);
    assert_eq!(done, Pass::default());
    let ran = town.of(ACME, |f| f.ran.clone());
    assert_eq!(ran, ["read-key list --json"]);
    assert!(!town.l.read_factories().exists());
    fs::remove_file(town.l.read_records().join("acme-web/record.json")).unwrap();
    let done = passed(&town);
    assert!(
        done.wrong[0].ends_with("Next: sudo industry read first acme-web"),
        "{done:?}"
    );
    assert_eq!(road(&town.l, ACME), Err(RecordError::Missing));
}

/// A first step that was cut off anywhere after its word: the factory is read by MCP,
/// and a key of it may be there, in a file or not. The doctor says so, and one pass
/// takes all of it away, but not under a person's command that is at work.
#[tokio::test(flavor = "multi_thread")]
async fn keys_that_a_cut_step_left_are_removed_by_the_pass() {
    let mut met = 0;
    for at in 1.. {
        let town = Town::new();
        if town.on_cut(at, ACME).is_some() {
            break;
        }
        let has_word = || Record::has_first_step(&town.l.read_records(), ACME);
        if is_https(&town.l, ACME) || !has_word() {
            assert!(is_https(&town.l, ACME) || town.files().is_empty());
            continue;
        }
        met += 1;
        let (wrong, _) = told(&town);
        let is_it =
            |l: &String| l.contains("left by a step that was cut off") && l.contains("acme-web");
        assert!(wrong.iter().any(is_it), "{wrong:?}");
        // No pass takes the line away before, so the wait is said with it.
        let waits = |l: &String| is_it(l) && l.contains("Next: wait ten minutes");
        assert!(wrong.iter().any(waits), "{wrong:?}");
        let before = (town.files(), town.of(ACME, |f| f.keys.len()));
        let held = Writing::take_now(&town.l.read_records(), ACME).unwrap();
        passed(&town);
        let after = (town.files(), town.of(ACME, |f| f.keys.len()));
        assert_eq!(after, before, "cut at {at}: taken from under a command");
        drop(held);
        // One more key may land just now, so the word stays though all is removed.
        passed(&town);
        assert_eq!(town.of(ACME, |f| f.keys.len()), 0, "cut at {at}");
        assert!(has_word(), "cut at {at}: it is ended too soon");
        assert!(told(&town).0[0].contains("Next: wait ten minutes"));
        town.an_hour_later(ACME);
        let line = &told(&town).0[0];
        assert!(
            line.contains("Next: sudo systemctl start") && !line.contains("wait"),
            "{line}"
        );
        let done = passed(&town);
        assert_eq!(done.wrong, Vec::<String>::new(), "cut at {at}");
        assert_eq!(done.waits, Vec::<String>::new(), "cut at {at}");
        assert_eq!(town.files(), Vec::<String>::new(), "cut at {at}");
        assert_eq!(town.of(ACME, |f| f.keys.len()), 0, "cut at {at}");
        assert!(!has_word(), "cut at {at}");
        assert_eq!(told(&town).0, Vec::<String>::new(), "cut at {at}");
    }
    assert!(met > 5, "{met}");
}

/// A factory refuses each removal. It is asked and named each time, until every key of
/// that step has ended by itself.
#[tokio::test(flavor = "multi_thread")]
async fn the_word_of_a_step_ends_when_its_keys_have_ended() {
    let town = Town::new();
    fs::write(town.l.read_records().join("acme-web/first-step"), "").unwrap();
    town.of(ACME, |f| f.exits = vec![("", Some(1))]);
    town.hours_later(ACME, 90 * 24);
    passed(&town);
    assert_eq!(told(&town).0.len(), 1);
    town.hours_later(ACME, 92 * 24);
    passed(&town);
    assert_eq!(told(&town).0, Vec::<String>::new());
}

/// A factory whose machine is off, whose store is busy or closed, or whose command is
/// killed has said nothing of the keys that a cut step left there. The files go, and
/// the word stays: the doctor names the factory until a pass has removed the keys.
#[tokio::test(flavor = "multi_thread")]
async fn no_end_of_a_command_is_the_last_word_on_keys() {
    let ends = [Some(1), Some(255), Some(75), Some(64), None].map(|status| vec![("", status)]);
    for exits in ends.into_iter().chain([Vec::new()]) {
        // With the word of a cut step, or with nothing but its files.
        for has_word in [true, false] {
            let when = format!("{exits:?}, {has_word}");
            let town = Town::new();
            assert_eq!(town.turned_on(ACME).0, Ok(()));
            let held = Writing::take_now(&town.l.read_records(), ACME).unwrap();
            let without = factory_read::Features::Without;
            assert_eq!(Record::back_to_mcp(&held, without, now()), Ok(()));
            fs::remove_file(town.l.read_records().join("acme-web/notes.json")).unwrap();
            if has_word {
                Record::first_step(&held).unwrap();
                town.an_hour_later(ACME);
            }
            drop(held);
            assert_eq!(town.of(ACME, |f| f.keys.len()), 3);

            // With no status it is the store that is closed.
            town.of(ACME, |f| {
                (f.exits, f.closed) = (exits.clone(), exits.is_empty())
            });
            // What passes by itself is asked again, and what a person mends fails the pass.
            let passes = exits.iter().any(|(_, status)| *status != Some(64));
            for _ in 0..2 {
                let done = passed(&town);
                let asks = |l: &String| l.contains("The next hourly pass asks it again");
                assert_eq!(done.said.iter().any(asks), passes, "{when}: {done:?}");
                assert_eq!(done.wrong.len(), usize::from(!passes), "{when}: {done:?}");
                let is_there = |l: &String| {
                    l.contains(&format!(
                        "{NEXT}as the factory's user in its machine: tehas"
                    ))
                };
                assert!(
                    exits.len() == 1 || done.wrong.iter().all(is_there),
                    "{done:?}"
                );
                assert_eq!(town.files(), Vec::<String>::new(), "{when}");
                let named = Record::may_have_keys(&town.l.read_records(), ACME, now());
                assert!(named, "{when}: nothing names the keys any more");
                let (wrong, _) = told(&town);
                assert_eq!(wrong.len(), 1, "{when}: {wrong:?}");
            }

            town.of(ACME, |f| (f.exits, f.closed) = (Vec::new(), false));
            town.an_hour_later(ACME);
            passed(&town);
            assert_eq!(town.of(ACME, |f| f.keys.len()), 0, "{when}");
            assert_eq!(told(&town).0, Vec::<String>::new(), "{when}");
            assert_eq!(passed(&town), Pass::default(), "{when}");
        }
    }
}

/// A key that was ordered just now may land yet. A pass that cannot ask the factory leaves
/// that as young as it was, or the next one would take the keys for settled too soon.
#[tokio::test(flavor = "multi_thread")]
async fn a_pass_that_hears_nothing_ages_no_order_of_a_key() {
    let town = Town::new();
    assert_eq!(town.turned_on(ACME).0, Ok(()));
    let records = town.l.read_records();
    let held = Writing::take_now(&records, ACME).unwrap();
    let without = factory_read::Features::Without;
    assert_eq!(Record::back_to_mcp(&held, without, now()), Ok(()));
    Record::first_step(&held).unwrap();
    drop(held);
    town.of(ACME, |f| f.exits = vec![("read-key", Some(64))]);
    assert!(Record::may_land(&records, ACME, now()));
    passed(&town);
    assert!(Record::may_land(&records, ACME, now()), "it was aged");
}

/// The factory has moved, and others can write in its folder: that wants a person, and
/// no line says that nothing is to be done.
#[tokio::test(flavor = "multi_thread")]
async fn a_move_that_wants_a_person_is_not_told_as_one_that_passes() {
    for is_down in [false, true] {
        let town = both();
        town.of(ACME, |f| f.features = Some("status"));
        let folder = town.l.read_records().join(ACME);
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o777)).unwrap();
        if is_down {
            let on = Target::Service(Service::Workshop);
            town.machines.machine(&on, Presence::Stopped);
        }
        let done = passed(&town);
        let [wrong] = done.wrong.as_slice() else {
            panic!("{done:?}");
        };
        assert!(wrong.contains(&format!("{NEXT}make ")), "{wrong}");
        let waits = done.waits.iter().any(|l| l.contains(ACME));
        assert!(!wrong.contains('\n') && !waits, "{done:?}");
        let files = done
            .said
            .iter()
            .filter(|l| l.contains("files with the keys"));
        assert_eq!(files.count(), usize::from(is_down), "{done:?}");
    }
}

/// A way back of a factory that was cut off just after its record said MCP: no factory
/// is read over HTTPS any more, and its line and its files are there. The release that
/// it runs knows no command for keys. The pass takes both away and is done with it.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_cut_move_back_left_is_cleaned_with_no_factory_over_https() {
    let town = Town::new();
    assert_eq!(town.turned_on(ACME).0, Ok(()));
    let held = Writing::take_now(&town.l.read_records(), ACME).unwrap();
    let without = factory_read::Features::Without;
    assert_eq!(Record::back_to_mcp(&held, without, now()), Ok(()));
    drop(held);
    town.of(ACME, |f| {
        f.stop();
        (f.features, f.knows_keys) = (Some("status"), false);
    });
    assert!(list(&town.l).contains(ACME) && !town.files().is_empty());
    let done = passed(&town);
    assert_eq!((done.waits.len(), done.wrong.len()), (0, 0), "{done:?}");
    assert!(
        done.said.iter().any(|l| l.contains("may be left there")),
        "{done:?}"
    );
    assert_eq!(list(&town.l), "");
    assert_eq!(town.files(), Vec::<String>::new());
    assert_eq!(passed(&town), Pass::default());
}

/// An upgrade to a release without the interface took the line away and has not moved
/// the factory: a pass in between puts the line back and leads nobody to MCP. Moved,
/// and cut off before the host knew, the pass does the rest.
#[tokio::test(flavor = "multi_thread")]
async fn a_pass_that_meets_a_move_back_goes_by_the_factorys_word() {
    let town = both();
    write_list(&town.l, &town.machines, But::Without(ACME), now()).unwrap();
    town.of(ACME, |f| f.stop());
    let done = passed(&town);
    assert_eq!((done.good, done.wrong.len()), (1, 1), "{done:?}");
    assert!(is_https(&town.l, ACME) && list(&town.l).contains(ACME));

    town.of(ACME, |f| f.features = Some("status"));
    let done = passed(&town);
    assert_eq!((done.good, done.wrong.len()), (1, 0), "{done:?}");
    assert!(
        done.said
            .iter()
            .any(|l| l == "acme-web is read by MCP again")
    );
    assert_eq!(road(&town.l, ACME), Ok(Road::Mcp));
    assert!(!list(&town.l).contains(ACME) && list(&town.l).contains(BETA));
    assert!(town.files().iter().all(|f| f.starts_with(BETA)));
    // The upgrade's own last step finds it done.
    let said = moved_back(&town.l, &town.machines, None, &town, ACME)
        .await
        .unwrap();
    assert_eq!(said, Vec::<String>::new());
}

/// Another writer has the record, as a create or a person's command: the pass waits
/// for it and changes nothing meanwhile. A factory that is made while the pass runs
/// gets its record all the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_pass_beside_a_create_or_a_persons_command_changes_nothing_of_theirs() {
    let town = both();
    age(&town, ACME, 1);
    age(&town, BETA, 1);
    let record = || fs::read(town.l.read_records().join("acme-web/record.json")).unwrap();
    let before = record();
    let held = Writing::take_now(&town.l.read_records(), ACME).unwrap();
    *town.before.lock().unwrap() = Some(Box::new(|town, line| {
        let is_it = line.starts_with(BETA);
        if is_it {
            assert_eq!(first(&town.l, &["gamma"]), Vec::<String>::new());
        }
        is_it
    }));
    let done = std::thread::scope(|threads| {
        let run = threads.spawn(|| passed(&town));
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while now() - compared(&town, BETA) > TimeDelta::minutes(1) {
            assert!(std::time::Instant::now() < until, "the other one waits too");
            std::thread::sleep(Duration::from_millis(20));
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(record(), before);
        drop(held);
        run.join().unwrap()
    });
    assert_eq!((done.good, done.wrong.len()), (2, 0), "{done:?}");
    assert_ne!(record(), before);
    assert_eq!(road(&town.l, "gamma"), Ok(Road::Mcp));
}

/// Each row: what is wrong with one factory of two, and the one line on it.
#[tokio::test(flavor = "multi_thread")]
async fn the_doctor_has_one_line_and_one_step_for_each_state() {
    type Harm = fn(&Town);
    let rows: [(&str, Harm, &str, &str); 15] = [
        (
            "a line of nobody",
            |t| {
                let more = format!("{}gamma.incus 192.0.2.30:8083\n", list(&t.l));
                fs::write(t.l.read_factories(), more).unwrap();
            },
            "leads to 1 read port of no factory",
            "sudo systemctl start industry-read-pass.service",
        ),
        (
            "a lost record",
            |t| fs::remove_file(t.l.read_records().join("acme-web/record.json")).unwrap(),
            "was lost or never written, so it is not read",
            "sudo industry read first acme-web",
        ),
        (
            "a damaged record",
            |t| fs::write(t.l.read_records().join("acme-web/record.json"), "{").unwrap(),
            "is damaged: ",
            "move ",
        ),
        (
            "no pin",
            |t| {
                t.of(ACME, |f| f.served = Some(Pair::make()));
                passed(t);
            },
            "the certificate that its record had is not its own any more",
            "sudo industry read learn acme-web, then sudo industry read keys acme-web",
        ),
        (
            "a yes that no read followed",
            |t| {
                t.of(ACME, |f| {
                    f.shows = f.served.clone();
                    f.served = Some(Pair::make());
                });
                let done = t.does(0, Some(&[true]), async |c, ask, _| {
                    c.learn(ACME, None, ask, &mut |_: &str| {}).await
                });
                assert!(done.unwrap().0.is_err());
            },
            "has not shown the certificate that a person said yes to. The last pass: ",
            "find out who answers",
        ),
        (
            "an old comparison",
            |t| {
                t.of(ACME, |f| f.features = None);
                passed(t);
                age(t, ACME, 4);
            },
            "that is good for three days. The last pass: the factory's command ended with 1, and",
            "sudo industry factory start acme-web",
        ),
        (
            "a port that is shut",
            |t| {
                t.of(ACME, |f| f.word = "old");
                passed(t);
            },
            "keeps its read port shut: it stood for more than an hour",
            "sudo industry read confirm",
        ),
        (
            "a server that is off",
            |t| {
                t.of(ACME, |f| f.stop());
                passed(t);
            },
            "its read port does not answer",
            "sudo industry read confirm, which starts",
        ),
        (
            "a key that is gone",
            |t| {
                t.of(ACME, |f| {
                    f.keys.retain(|(_, name)| !name.ends_with("console"))
                });
                passed(t);
            },
            "does not have the key console any more",
            "sudo industry read keys acme-web",
        ),
        (
            "a file that is gone",
            |t| {
                t.keys
                    .lock()
                    .unwrap()
                    .retain(|f, _| !f.starts_with("acme-web.session."));
                passed(t);
            },
            "the file with the key session is not there",
            "sudo industry read keys acme-web",
        ),
        (
            "a closed store",
            |t| {
                t.of(ACME, |f| f.closed = true);
                passed(t);
            },
            "store of the readers' keys is closed",
            "as the factory's user in its machine: tehas read-key remove --all, and run it again",
        ),
        (
            "no pass for a day",
            |t| {
                fs::remove_file(t.l.read_records().join("acme-web/notes.json")).unwrap();
                age(t, ACME, 1);
            },
            "no hourly pass has looked at its reads for 1 day and 0 hours",
            "sudo systemctl start industry-read-pass.service",
        ),
        (
            "no line",
            |t| {
                write_list(&t.l, &t.machines, But::Without(ACME), now()).unwrap();
            },
            "is not in the forwarder's list",
            "sudo systemctl start industry-read-pass.service",
        ),
        (
            "no address",
            |t| machine(&t.machines, ACME, None),
            "its machine is not held to one address",
            "sudo industry factory drain acme-web",
        ),
        (
            "lost names",
            |t| fs::remove_file(t.l.read_known()).unwrap(),
            "read-known is not there",
            "sudo industry read first acme-web",
        ),
    ];
    for (when, harm, wrong, next) in rows {
        let town = both();
        assert_eq!(told(&town), (Vec::new(), Vec::new()), "{when}");
        harm(&town);
        let (said, notes) = told(&town);
        // A record that does not read names none of the keys that it had.
        let is_unread = matches!(when, "a lost record" | "a damaged record");
        let (line, keys) = said.split_first().unwrap();
        assert_eq!(keys.len(), usize::from(is_unread), "{when}: {said:#?}");
        let after = "may be good there still. Next: mend its record first, then";
        assert!(keys.iter().all(|l| l.contains(after)), "{when}: {keys:?}");
        assert!(line.contains(wrong), "{when}: {line}");
        assert!(
            line.split_once(NEXT).unwrap().1.starts_with(next),
            "{when}: {line}"
        );
        assert!(
            !line.contains(BETA) && !line.contains("everything"),
            "{when}: {line}"
        );
        assert_eq!(notes, Vec::<String>::new(), "{when}");
    }
}

/// The host's own part is asked for only while a factory is read over HTTPS, and each
/// piece has its line.
#[tokio::test(flavor = "multi_thread")]
async fn the_doctor_names_what_the_workshop_lacks() {
    let on = Target::Service(Service::Workshop);
    let town = both();
    let rules = GuestPath::new("/etc/industry-fence.nft").unwrap();
    town.machines.file(&on, &rules, b"  tcp dport 80 accept\n");
    machine(&town.machines, "workshop", None);
    fs::remove_file(town.l.units().join(READ_FORWARD)).unwrap();
    let (wrong, _) = told(&town);
    assert_eq!(wrong.len(), 3, "{wrong:#?}");
    assert!(
        wrong
            .iter()
            .all(|l| l.ends_with("Next: sudo industry workshop create"))
    );
    // Where each factory is read by MCP nothing lacks.
    let mcp = Town::new();
    mcp.machines.file(&on, &rules, b"  tcp dport 80 accept\n");
    assert_eq!(told(&mcp).0, Vec::<String>::new());
    // Stopped, it is told by a line of its own elsewhere.
    town.machines.machine(&on, Presence::Stopped);
    assert_eq!(told(&town).0, Vec::<String>::new());
}

/// A factory that is read by MCP is named only where its release and the kit have the
/// word and the workshop reads it; that is no fault.
#[tokio::test(flavor = "multi_thread")]
async fn the_doctor_says_nothing_of_mcp_without_the_word() {
    let mut town = Town::new();
    let (wrong, notes) = told(&town);
    assert_eq!((wrong.len(), notes.len()), (0, 2), "{notes:?}");
    assert!(
        notes[0].contains("Next: sudo industry read on acme-web"),
        "{notes:?}"
    );
    town.s.factories.get_mut(ACME).unwrap().tag = "v2.3.1".to_owned();
    town.s.workshop.as_mut().unwrap().factories = vec![ACME.to_owned()];
    assert_eq!(told(&town), (Vec::new(), Vec::new()));
}

/// The mask stands at the outlet of all these lines, and changes none that industry says
/// itself: the ids of keys, the pins and the steps are what a person needs.
#[tokio::test(flavor = "multi_thread")]
async fn the_mask_changes_no_line_of_industrys_own() {
    let town = Town::new();
    let mut lines = Vec::new();
    let mut of = |(done, said, asked): super::town::Done| {
        lines.extend(done.err());
        lines.extend(said);
        lines.extend(asked);
    };
    of(town.turned_on(ACME));
    of(town.turned_on(BETA));
    let renew = async |c: &crate::read::Commands<'_, _, _, _>,
                       _: crate::read::Ask<'_>,
                       said: &mut Vec<String>| {
        c.renew(ACME, &mut |l: &str| said.push(l.to_owned())).await
    };
    of(town.does(0, None, renew).unwrap());
    // One with another certificate, whose keys are gone, and one that is silent.
    town.of(ACME, |f| {
        f.keys.clear();
        f.served = Some(Pair::make());
    });
    town.of(BETA, |f| f.exits = vec![("", Some(1))]);
    of(town.does(0, None, renew).unwrap());
    let done = passed(&town);
    lines.extend([done.said, done.waits, done.wrong].concat());
    let (wrong, notes) = told(&town);
    lines.extend([wrong, notes].concat());

    for part in [
        "its id is ",
        "the pin ",
        "its pin is ",
        "Next: sudo industry read ",
    ] {
        assert!(lines.iter().any(|l| l.contains(part)), "{part}: {lines:#?}");
    }
    for line in &lines {
        assert_eq!(&redact::mask(line), line);
    }
}

/// What only a person can mend ends no pass with good, and no line on it says that a pass
/// looks again; the doctor says the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_pass_is_not_good_where_only_a_person_mends() {
    type Harm = fn(&mut super::town::Factory);
    let harms: [(&str, Harm); 6] = [
        ("a broken certificate", |f| f.is_broken = true),
        ("a closed store", |f| f.closed = true),
        ("a closed store, and its server ended", |f| {
            f.closed = true;
            f.stop();
        }),
        ("a closed store, and it stood", |f| {
            f.closed = true;
            f.word = "old";
            f.stop();
        }),
        ("a broken list", |f| {
            f.exits = vec![("read-key list", Some(1))]
        }),
        ("no home", |f| f.exits = vec![("read-", Some(78))]),
    ];
    for (when, harm) in harms {
        let town = both();
        town.of(ACME, harm);
        let done = passed(&town);
        assert_eq!(
            (done.good, done.wrong.len(), done.waits.len()),
            (1, 1, 0),
            "{when}: {done:?}"
        );
        let line = &done.wrong[0];
        assert!(
            !line.contains("hourly pass") && !line.contains("factory start"),
            "{when}: {line}"
        );
        assert!(
            line.contains("as the factory's user in its machine: tehas"),
            "{when}: {line}"
        );
        assert_eq!(told(&town).0, done.wrong, "{when}");
        // One order wherever it is told.
        if when.contains("store") {
            let step = |line: &str| line.split_once(NEXT).unwrap().1.to_owned();
            let renewed = super::asking::keys(&town, 0).unwrap().0.unwrap_err();
            let confirmed = super::asking::confirm(&town, Some(&[])).0;
            assert_eq!(step(&renewed), step(line), "{when}");
            match when.contains("its server") || when.contains("stood") {
                true => assert_eq!(step(&confirmed.unwrap_err()), step(line), "{when}"),
                false => assert_eq!(confirmed, Ok(())),
            }
        }
    }
}
