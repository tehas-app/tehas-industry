//! Keys of this host's that stay at a factory and that no reader uses: somebody tells of
//! them until they are gone, whatever becomes of the factory meanwhile.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::asking::{confirm, keys, learn};
use super::leaving::mark;
use super::passing::{both, passed, told};
use super::town::{ACME, BETA, Deaf, Pair, Town};
use super::*;
use crate::read::words::NEXT;
use crate::read::{leave, moved_back, pass};

type Harm = fn(&Town);

/// What stops a pass, each at another place of it.
const HARMS: [(&str, Harm); 14] = [
    ("nothing", |_| {}),
    ("its server ended", |t| t.of(ACME, |f| f.stop())),
    ("its machine is off", |t| t.of(ACME, |f| f.features = None)),
    ("no command is answered", |t| {
        t.of(ACME, |f| f.exits = vec![("read", None)]);
    }),
    ("no key can be removed", |t| {
        t.of(ACME, |f| f.exits = vec![("read-key remove", Some(1))]);
    }),
    ("another certificate", |t| {
        t.of(ACME, |f| f.served = Some(Pair::make()));
    }),
    ("a broken certificate", |t| {
        t.of(ACME, |f| f.is_broken = true)
    }),
    ("an old certificate", |t| {
        t.of(ACME, |f| f.comes_to("cert-ended"));
    }),
    ("it stood", |t| {
        t.of(ACME, |f| {
            f.stop();
            f.word = "old";
        });
    }),
    ("its clock is not trusted", |t| {
        t.of(ACME, |f| f.word = "clock")
    }),
    ("its store is closed", |t| t.of(ACME, |f| f.closed = true)),
    ("it refuses each read", |t| {
        t.of(ACME, |f| f.goes_deaf(Deaf::Declines));
    }),
    ("no address of its own", |t| {
        machine(&t.machines, ACME, None)
    }),
    ("its record is damaged", |t| {
        fs::write(t.l.read_records().join(ACME).join("record.json"), "{").unwrap();
    }),
];

/// The keys of this host's at the factory that are none of `own`.
fn strangers(town: &Town, own: &[String]) -> usize {
    let names = mark().names();
    let is_left = |(id, name): &&(String, String)| name.starts_with(&names) && !own.contains(id);
    town.of(ACME, |f| f.keys.iter().filter(is_left).count())
}

fn own(town: &Town) -> Vec<String> {
    match road(&town.l, ACME) {
        Ok(Road::Https(road)) => {
            let ids = [&road.keys.watch, &road.keys.console, &road.keys.session];
            ids.map(|id| id.as_str().to_owned()).to_vec()
        }
        _ => Vec::new(),
    }
}

/// How many of `lines` tell of a key that stays, one for each reader at the most.
fn tells(lines: &[String]) -> usize {
    let is_it =
        |l: &&String| l.contains("may be good there still") || l.contains("did not remove a key");
    lines.iter().filter(is_it).count()
}

/// `read keys` ends at each step that it has, or each removal is refused, or no reader can
/// read with its new key; and then each harm stops the pass. While a key is at the factory
/// that the record does not name, the host has the word of it, and the pass and the doctor
/// tell of it. When all is well again it goes, and nobody tells any more.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_that_no_reader_uses_is_told_whatever_stops_the_pass() {
    let mut steps = 0;
    while keys(&both(), steps + 1).is_none() {
        steps += 1;
    }
    assert!(steps > 20, "{steps}");
    let ways = (1..=steps)
        .map(|cut| (cut, ""))
        .chain([(0, "refused"), (0, "not read")]);
    let all: Vec<_> = ways.flat_map(|way| HARMS.map(|harm| (way, harm))).collect();
    let (next, met) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let (wrong, runtime) = (Mutex::new(Vec::new()), tokio::runtime::Handle::current());
    std::thread::scope(|threads| {
        for _ in 0..32 {
            threads.spawn(|| {
                let _on = runtime.enter();
                while let Some(((cut, how), (what, harm))) =
                    all.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let when = format!("step {cut} {how}, {what}");
                    let walks = std::panic::AssertUnwindSafe(|| is_told(*cut, how, *harm, &when));
                    match std::panic::catch_unwind(walks) {
                        Ok(is_met) => drop(met.fetch_add(usize::from(is_met), Ordering::Relaxed)),
                        Err(why) => {
                            let text = why.downcast_ref::<String>().cloned();
                            wrong.lock().unwrap().push(format!("{when}: {text:?}"));
                        }
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(
        wrong.is_empty(),
        "{} of {}: {wrong:#?}",
        wrong.len(),
        all.len()
    );
    let met = met.into_inner();
    assert!(met > 3 * HARMS.len(), "{met}");
}

/// Whether a key was left at all.
fn is_told(cut: usize, how: &str, harm: Harm, when: &str) -> bool {
    let town = both();
    let has_word = || Record::has_first_step(&town.l.read_records(), ACME);
    if !how.is_empty() {
        town.of(ACME, |f| f.exits = vec![("read-key remove", Some(1))]);
    }
    if how == "not read" {
        town.of(ACME, |f| f.goes_deaf(Deaf::RefusesKeys));
    }
    let done = keys(&town, cut);
    let ids = own(&town);
    if strangers(&town, &ids) == 0 {
        return false;
    }
    assert!(has_word(), "{when}: no word after the command");
    if let Some((done, said, _)) = done {
        let lines: Vec<String> = done.unwrap_err().lines().map(str::to_owned).collect();
        assert!(tells(&[lines, said].concat()) > 0, "{when}: the command");
    }
    town.of(ACME, |f| f.exits.clear());
    harm(&town);
    assert!(
        tells(&told(&town).0) > 0,
        "{when}: the doctor before a pass"
    );
    for _ in 0..2 {
        let done = passed(&town);
        let lines = [done.waits, done.wrong].concat();
        if strangers(&town, &ids) > 0 {
            assert!(has_word(), "{when}: no word after a pass");
            assert!(tells(&lines) > 0, "{when}: the pass: {lines:#?}");
            let doctor = told(&town).0;
            assert!(tells(&doctor) > 0, "{when}: the doctor: {doctor:#?}");
        }
    }
    true
}

/// Whatever ends the look before the factory's list of keys was read, the pass says that it
/// is not known whether a key of this host's is there, and says it nowhere else. It is no
/// fault, so the end of the pass is that of the fault alone.
#[tokio::test(flavor = "multi_thread")]
async fn a_pass_that_read_no_list_says_what_it_does_not_know() {
    let unknown = "factory acme-web: whether it has a key of this host's to its read port that \
                   no record names is not known. The next pass that can ask it looks";
    let says = |lines: &[String]| lines.iter().filter(|l| *l == unknown).count();
    let mut unlisted = Vec::new();
    for (what, harm) in HARMS {
        let town = both();
        harm(&town);
        let done = passed(&town);
        assert_eq!(says(&[done.waits, done.wrong].concat()), 0, "{what}");
        match says(&done.said) {
            0 => {}
            1 => unlisted.push(what),
            n => panic!("{what}: {n} times"),
        }
    }
    // A server that ended, one that stood and a read that is refused stop no look at the
    // list, and of a damaged record a line of its own tells.
    let all = [
        "its machine is off",
        "no command is answered",
        "another certificate",
        "a broken certificate",
        "its clock is not trusted",
        "its store is closed",
        "no address of its own",
    ];
    assert_eq!(unlisted, all);

    // Of a server that stood that is the fault, whether its list is answered or not.
    let stood = |exits: Vec<(&'static str, Option<i32>)>| {
        let town = both();
        town.of(ACME, |f| {
            f.stop();
            (f.word, f.exits) = ("old", exits);
        });
        let done = passed(&town);
        let unknown = says(&done.said);
        ([done.waits, done.wrong].concat(), unknown)
    };
    let (lines, unknown) = stood(Vec::new());
    assert_eq!((lines.len(), unknown), (1, 0), "{lines:#?}");
    assert_eq!(stood(vec![("read-key list", None)]), (lines, 1));

    // A key that is told of already is no question, in the look that finds it and in one
    // that reads no list. The list of a server that stood is held against the record too.
    let town = both();
    let name = format!("{}watch", mark().names());
    town.of(ACME, |f| {
        f.keys.push(("0c0c0c0c".to_owned(), name));
        f.stop();
        f.word = "old";
    });
    let done = passed(&town);
    let lines = [done.waits, done.wrong].concat();
    assert_eq!((tells(&lines), says(&done.said)), (1, 0), "{lines:#?}");
    town.of(ACME, |f| f.features = None);
    let done = passed(&town);
    let lines = [done.waits, done.wrong].concat();
    assert_eq!((tells(&lines), says(&done.said)), (1, 0), "{lines:#?}");
}

/// The line stands beside what stopped the pass, says no more than once that a key is left,
/// and has the pass for its step. Each command says it too, and after the pass that cleared
/// the key nobody does.
#[tokio::test(flavor = "multi_thread")]
async fn each_who_is_asked_tells_of_a_key_that_is_left() {
    let left = |town: &Town| {
        town.of(ACME, |f| f.exits = vec![("read-key remove", Some(1))]);
        let why = keys(town, 0).unwrap().0.unwrap_err();
        assert_eq!(tells(&[why]), 1);
        town.of(ACME, |f| f.exits.clear());
    };
    let town = both();
    left(&town);
    town.of(ACME, |f| f.features = None);
    let done = passed(&town);
    assert_eq!((done.waits.len(), tells(&done.waits)), (2, 1), "{done:?}");
    assert_eq!(done.good, 1);
    let line = &done.waits[1];
    assert!(
        line.starts_with("factory acme-web: ")
            && line.ends_with(&format!("{NEXT}none now, the next hourly pass looks again")),
        "{line}"
    );
    let doctor = told(&town).0;
    assert_eq!((doctor.len(), tells(&doctor)), (2, 1), "{doctor:?}");
    let (done, said, _) = learn(&town, 0, Some(&[true]), None).unwrap();
    assert!(done.is_err() && tells(&said) == 1, "{said:?}");
    // Off for long, its readers have stopped: the doctor has one line for that.
    super::passing::age(&town, ACME, 4);
    assert_eq!(tells(&told(&town).0), 1);
    town.of(ACME, |f| f.features = Some("status,read-interface"));

    // `confirm`, after its yes, at a server whose reads are not good.
    town.of(ACME, |f| f.stop());
    town.of(ACME, |f| f.shows = Some(Pair::make()));
    let (done, said, _) = confirm(&town, Some(&[true, true]));
    assert!(done.is_err() && tells(&said) == 1, "{said:?}");
    town.of(ACME, |f| f.shows = None);
    town.an_hour_later(ACME);
    let done = passed(&town);
    assert_eq!((done.wrong, done.waits), (Vec::new(), Vec::new()));
    assert_eq!(told(&town).0, Vec::<String>::new());
    town.is_settled(ACME, "the pass that is answered");

    // Once each key has ended by itself there is nothing to tell.
    let town = both();
    left(&town);
    town.of(ACME, |f| f.features = None);
    town.hours_later(ACME, 92 * 24);
    assert_eq!(tells(&passed(&town).waits), 0);
    assert_eq!(tells(&told(&town).0), 0);
}

/// `read on` that ends well just after a try whose key may still land: the word stays, and
/// the person is told. One whose new key can neither be read with nor removed is told both.
#[tokio::test(flavor = "multi_thread")]
async fn a_first_step_tells_of_the_keys_that_it_leaves() {
    let town = Town::new();
    town.of(ACME, |f| f.exits = vec![("read-key make", None)]);
    let (done, said, _) = town.turned_on(ACME);
    assert!(done.is_err() && tells(&said) == 1, "{done:?} {said:?}");
    town.of(ACME, |f| f.exits.clear());
    let (done, said, _) = town.turned_on(ACME);
    assert_eq!((done, tells(&said)), (Ok(()), 1), "{said:?}");
    town.an_hour_later(ACME);
    assert_eq!(passed(&town).waits, Vec::<String>::new());
    assert_eq!(told(&town).0, Vec::<String>::new());

    let town = Town::new();
    town.of(ACME, |f| {
        (f.served, f.word) = (Some(Pair::make()), "good");
        f.goes_deaf(Deaf::RefusesKeys);
        f.exits = vec![("read-key remove", Some(1))];
    });
    let (done, said, _) = town.turned_on(ACME);
    let why = done.unwrap_err();
    let lines: Vec<String> = why.lines().map(str::to_owned).collect();
    assert_eq!(
        (lines.len(), tells(&lines), tells(&said)),
        (2, 1, 0),
        "{why}"
    );
    assert!(lines[0].contains("refused") && lines[1].contains("may be good there still"));
}

/// Has the record of `ACME` refuse each write, as a full disk does, or puts it back.
fn refuses_the_record(town: &Town, is_refused: bool) {
    let own = town.l.read_records().join(ACME);
    let (record, kept) = (own.join("record.json"), own.join("kept"));
    if is_refused {
        fs::rename(&record, &kept).unwrap();
        fs::create_dir(&record).unwrap();
        fs::write(record.join("x"), "").unwrap();
    } else {
        fs::remove_dir_all(&record).unwrap();
        fs::rename(&kept, &record).unwrap();
    }
}

/// The record cannot be written once a new key is made, that of each reader in its turn: the
/// key opens and no record names it. The word stays, and it is told until a pass has removed
/// it.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_whose_record_is_refused_is_told() {
    for nth in 0..3 {
        let town = both();
        let made = AtomicUsize::new(0);
        *town.before.lock().unwrap() = Some(Box::new(move |town, line| {
            let is_make = line.starts_with(&format!("{ACME}: read-key make"));
            let is_it = is_make && made.fetch_add(1, Ordering::Relaxed) == nth;
            if is_it {
                refuses_the_record(town, true);
            }
            is_it
        }));
        let (done, said, _) = keys(&town, 0).unwrap();
        // Those before it are in the record that stood until then.
        refuses_the_record(&town, false);
        let when = format!("key {nth}");
        assert!(done.unwrap_err().contains("could not be written"), "{when}");
        assert!(strangers(&town, &own(&town)) > 0, "{when}");
        assert!(
            Record::has_first_step(&town.l.read_records(), ACME),
            "{when}"
        );
        assert_eq!(tells(&said), 1, "{when}: {said:?}");
        assert_eq!(tells(&told(&town).0), 1, "{when}");
        town.of(ACME, |f| f.features = None);
        assert_eq!(tells(&passed(&town).waits), 1, "{when}");
        town.of(ACME, |f| f.features = Some("status,read-interface"));
        passed(&town);
        assert_eq!(strangers(&town, &own(&town)), 0, "{when}");
        town.an_hour_later(ACME);
        assert_eq!(tells(&passed(&town).waits), 0, "{when}");
        assert_eq!(told(&town).0, Vec::<String>::new(), "{when}");
        town.is_settled(ACME, &when);
    }
}

/// Each command tells of a key that is left however early it ends.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_ends_early_tells_of_a_key_that_is_left() {
    let town = both();
    town.of(ACME, |f| f.exits = vec![("read-key remove", Some(1))]);
    assert!(keys(&town, 0).unwrap().0.is_err());
    town.of(ACME, |f| f.exits.clear());
    let one = |when: &str, said: Vec<String>| assert_eq!(tells(&said), 1, "{when}: {said:?}");
    one("nothing waits", confirm(&town, Some(&[])).1);
    one("over HTTPS already", town.turned_on(ACME).1);
    one(
        "its certificate is held",
        learn(&town, 0, Some(&[]), None).unwrap().1,
    );
    let first = town.does(0, Some(&[]), async |c, ask, said| {
        c.first(ACME, ask, &mut |l: &str| said.push(l.to_owned()))
            .await
    });
    one("a sound record", first.unwrap().1);
    town.of(ACME, |f| f.stop());
    one("no", confirm(&town, Some(&[false])).1);
    town.of(ACME, |f| f.features = None);
    one("its machine is off", confirm(&town, Some(&[])).1);
    machine(&town.machines, ACME, None);
    one("no address", keys(&town, 0).unwrap().1);

    let town = Town::new();
    town.of(ACME, |f| f.exits = vec![("read-key make", None)]);
    assert!(town.turned_on(ACME).0.is_err());
    town.of(ACME, |f| f.features = None);
    one(
        "a first step at a machine that is off",
        town.turned_on(ACME).1,
    );
}

/// A factory goes to a release without the interface, and comes back to one that has it: its
/// store has kept the keys, and they are good again. The word waited for that, no hour in
/// between was told of it, and the first pass after it removes them.
#[tokio::test(flavor = "multi_thread")]
async fn keys_that_are_good_again_after_a_way_back_are_removed() {
    let mut town = both();
    let tag = |town: &mut Town, tag: &str| {
        town.s.factories.get_mut(ACME).unwrap().tag = tag.to_owned();
    };
    town.of(ACME, |f| {
        (f.features, f.knows_keys) = (Some("status"), false)
    });
    tag(&mut town, "v2.3.2");
    passed(&town);
    let has_word = |town: &Town| Record::has_first_step(&town.l.read_records(), ACME);
    assert!(!super::is_https(&town.l, ACME) && has_word(&town));
    for _ in 0..2 {
        let done = passed(&town);
        assert_eq!((done.said, done.waits, done.wrong), Default::default());
        assert_eq!(told(&town).0, Vec::<String>::new());
        assert_eq!(tells(&confirm(&town, Some(&[])).1), 0);
        assert!(has_word(&town));
    }
    town.of(ACME, |f| {
        (f.features, f.knows_keys) = (Some("status,read-interface"), true);
    });
    tag(&mut town, "v2.4.0");
    assert_eq!(strangers(&town, &[]), 3);
    assert_eq!(told(&town).0.len(), 1);
    let done = passed(&town);
    assert_eq!((done.waits, done.wrong), Default::default());
    assert_eq!(strangers(&town, &[]), 0);
    assert!(!has_word(&town));
    assert_eq!(told(&town).0, Vec::<String>::new());
}

/// Others can write in the folder of a record, so the pass cannot remove what a cut step left:
/// it says so with a step, as the doctor sends a person to it for the cause.
#[tokio::test(flavor = "multi_thread")]
async fn a_pass_that_cannot_have_the_record_says_why() {
    let town = Town::new();
    town.of(ACME, |f| f.exits = vec![("read-key make", None)]);
    assert!(town.turned_on(ACME).0.is_err());
    town.of(ACME, |f| f.exits.clear());
    town.an_hour_later(ACME);
    let folder = town.l.read_records().join(ACME);
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o777)).unwrap();
    let wrong = passed(&town).wrong;
    assert_eq!(wrong.len(), 1, "{wrong:?}");
    let step = wrong[0].split_once(NEXT).unwrap().1;
    assert!(
        step.starts_with("make ") && step.ends_with(" can write in"),
        "{step}"
    );
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(passed(&town).wrong, Vec::<String>::new());
    assert_eq!(told(&town).0, Vec::<String>::new());
}

/// What a person or the hour does, and what is lost on the host.
const DEEDS: [&str; 9] = [
    "on", "first", "learn", "keys", "confirm", "pass", "away", "back", "leave",
];
const LOSSES: [&str; 5] = ["record", "records", "names", "files", "word"];

/// A release without the interface, or with it. Its store keeps the keys either way.
fn runs_a_release(town: &mut Town, has_reads: bool) {
    let (tag, features) = match has_reads {
        true => ("v2.4.0", "status,read-interface"),
        false => ("v2.3.2", "status"),
    };
    town.s.factories.get_mut(ACME).unwrap().tag = tag.to_owned();
    town.of(ACME, |f| {
        f.stop();
        (f.features, f.knows_keys) = (Some(features), has_reads);
    });
}

fn is_lost(town: &Town, what: &str) {
    let records = town.l.read_records();
    let _ = match what {
        "record" => fs::remove_file(records.join(ACME).join("record.json")),
        "records" => fs::remove_dir_all(records),
        "names" => fs::remove_file(town.l.read_known()),
        "files" => {
            town.keys.lock().unwrap_or_else(|e| e.into_inner()).clear();
            Ok(())
        }
        _ => fs::remove_file(records.join(ACME).join("first-step")),
    };
}

/// Does `what` and ends the host at the step `cut`, or at none.
fn is_done(town: &mut Town, what: &str, cut: usize) {
    match what {
        "away" | "back" => runs_a_release(town, what == "back"),
        "learn" => town.of(ACME, |f| {
            f.served = f.served.is_some().then(Pair::make);
        }),
        _ => {}
    }
    town.does(cut, Some(&[true; 8]), async |c, ask, said| {
        let mark = mark();
        let mut say = |l: &str| said.push(l.to_owned());
        let _ = match what {
            "on" => c.on(ACME, None, ask, &mut say).await,
            "first" => c.first(ACME, ask, &mut say).await,
            "learn" => c.learn(ACME, None, ask, &mut say).await,
            "keys" => c.renew(ACME, &mut say).await,
            "confirm" => c.confirm(ask, &mut say).await,
            "away" => moved_back(c.l, c.machines, None, c.backend, ACME)
                .await
                .map(drop),
            "leave" => leave(c.r, c.machines, c.l, c.s, c.backend, Some(&mark), &mut say).await,
            "pass" => {
                let all = c.s.factories.values();
                pass(c.l, c.machines, None, c.backend, &mark, all);
                Ok(())
            }
            _ => Ok(()),
        };
    });
    // A later release of industry is put in place.
    town.has_the_way();
}

/// A made-up order from `seed` with the losses `lost` in it. Then all is well at the factory
/// again, and a pass gets its list: by that list, and never by the record, each key of this
/// host's that no record names is gone, or the pass and the doctor tell of it, and it goes
/// once a person did the step that the pass names. The key of another host stands to the end.
/// Whether there was such a key before that pass.
fn is_kept(lost: &[&str], mut seed: u64) -> bool {
    let mut any = move |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % n
    };
    let mut town = Town::new();
    let others = ("0f0f0f0f".to_owned(), "industry-0f0f0f0f-watch".to_owned());
    town.of(ACME, |f| f.keys.push(others.clone()));
    let mut order = vec![("on", 0)];
    for _ in 0..5 {
        let cut = [0, 1 + any(60)][any(2)];
        order.push((DEEDS[any(DEEDS.len())], cut));
    }
    for what in lost {
        order.insert(1 + any(order.len()), (*what, 0));
    }
    for (what, cut) in &order {
        match LOSSES.contains(what) {
            true => is_lost(&town, what),
            false => is_done(&mut town, what, *cut),
        }
        let stands = town.of(ACME, |f| f.keys.contains(&others));
        assert!(stands, "{order:?}: {what} took the key of another host");
    }
    runs_a_release(&mut town, true);
    town.restarts(ACME);
    if super::is_https(&town.l, ACME) {
        learn(&town, 0, Some(&[true]), None);
    }
    let is_met = strangers(&town, &own(&town)) > 0;
    let lines = passed(&town);
    let lines = [lines.waits, lines.wrong].concat();
    if strangers(&town, &own(&town)) > 0 {
        assert!(tells(&lines) > 0, "{order:?}: the pass: {lines:#?}");
        let doctor = told(&town).0;
        assert!(tells(&doctor) > 0, "{order:?}: the doctor: {doctor:#?}");
        // The step that the line before it names.
        let step = match super::is_https(&town.l, ACME) {
            true => "keys",
            false => "first",
        };
        let named = format!("{NEXT}sudo industry read {step} {ACME}");
        assert!(
            lines.iter().any(|l| l.contains(&named)),
            "{order:?}: {lines:#?}"
        );
        is_done(&mut town, step, 0);
        let done = passed(&town);
        let left = strangers(&town, &own(&town));
        assert_eq!(left, 0, "{order:?}: after the step: {done:#?}");
    }
    assert!(town.of(ACME, |f| f.keys.contains(&others)), "{order:?}");
    is_met
}

/// Whatever is done and lost on the host, alone and two together, no key of its own stays at
/// a factory with nobody to tell of it.
#[tokio::test(flavor = "multi_thread")]
async fn no_loss_on_the_host_hides_a_key_that_is_left() {
    let mut all = vec![Vec::new()];
    for (n, one) in LOSSES.iter().enumerate() {
        all.push(vec![*one]);
        all.extend(LOSSES[n + 1..].iter().map(|two| vec![*one, *two]));
    }
    let walks: Vec<(usize, u64)> = (0..all.len())
        .flat_map(|lost| (0..24).map(move |seed| (lost, seed)))
        .collect();
    let next = AtomicUsize::new(0);
    let (wrong, met) = (Mutex::new(Vec::new()), Mutex::new(vec![0; all.len()]));
    let runtime = tokio::runtime::Handle::current();
    std::thread::scope(|threads| {
        for _ in 0..16 {
            threads.spawn(|| {
                let _on = runtime.enter();
                while let Some((lost, seed)) = walks.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let walk = std::panic::AssertUnwindSafe(|| {
                        is_kept(&all[*lost], *seed + 1000 * *lost as u64 + 1)
                    });
                    match std::panic::catch_unwind(walk) {
                        Ok(is_met) => met.lock().unwrap()[*lost] += usize::from(is_met),
                        Err(why) => {
                            let text = why.downcast_ref::<String>().cloned();
                            wrong
                                .lock()
                                .unwrap()
                                .push(format!("{:?}: {text:?}", all[*lost]));
                        }
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(
        wrong.is_empty(),
        "{} of {}: {wrong:#?}",
        wrong.len(),
        walks.len()
    );
    // Each loss met a key that no record named.
    let met = met.into_inner().unwrap();
    assert!(met.iter().all(|n| *n > 0), "{met:?}");
}

/// A factory of MCP whose word was lost, and one that never had a key: while it does not
/// answer nothing is changed, no line says that a key is there and none that there is none.
/// The first pass that is answered removes the key.
#[tokio::test(flavor = "multi_thread")]
async fn a_factory_of_mcp_that_does_not_answer_is_not_known() {
    for has_key in [true, false] {
        let town = Town::new();
        if has_key {
            town.of(ACME, |f| f.exits = vec![("read-key make --name", None)]);
            assert!(town.turned_on(ACME).0.is_err());
            let name = format!("{}watch", mark().names());
            town.of(ACME, |f| f.keys.push(("0c0c0c0c".to_owned(), name)));
            is_lost(&town, "word");
        }
        for exits in [vec![("", Some(1))], vec![("read-key", Some(75))]] {
            town.of(ACME, |f| f.exits = exits);
            for _ in 0..2 {
                let done = passed(&town);
                assert_eq!((done.waits, done.wrong), Default::default());
                assert_eq!(done.said.len(), 1, "{:?}", done.said);
                assert!(done.said[0].contains("is not known: "), "{:?}", done.said);
                assert!(!Record::has_first_step(&town.l.read_records(), ACME));
                assert_eq!(told(&town).0, Vec::<String>::new());
            }
        }
        assert_eq!(strangers(&town, &[]), usize::from(has_key));
        // One that is on the list and is not removed is known to be there.
        town.of(ACME, |f| {
            f.exits = vec![("read-key remove", Some(1))];
        });
        let done = passed(&town);
        let said = [done.said, done.waits, done.wrong].concat();
        let is_left = |l: &String| l.contains("its keys to the read port may be left there");
        assert_eq!(said.iter().any(is_left), has_key, "{said:?}");
        assert_eq!(told(&town).0.len(), usize::from(has_key));
        town.of(ACME, |f| f.exits.clear());
        assert_eq!(passed(&town).said, Vec::<String>::new());
        assert_eq!(strangers(&town, &[]), 0);
    }
}

/// A factory of the settings that never had a record has no key of this host's: the pass
/// says that it has no record, and nobody tells of a key. One whose record was lost had one.
#[tokio::test(flavor = "multi_thread")]
async fn a_factory_that_never_had_a_record_is_told_of_no_key() {
    for was_known in [true, false] {
        let town = Town::new();
        fs::remove_dir_all(town.l.read_records().join(ACME)).unwrap();
        if !was_known {
            fs::write(town.l.read_known(), format!("{BETA}\n")).unwrap();
        }
        let done = passed(&town);
        assert_eq!(done.wrong.len(), 1, "{done:?}");
        assert!(done.wrong[0].contains("was lost or never written"));
        assert_eq!(tells(&done.waits), usize::from(was_known), "{done:?}");
        assert_eq!(tells(&told(&town).0), usize::from(was_known));
    }
}
