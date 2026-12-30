//! The record of a factory's reads: what the host writes, and what stops a
//! reader.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use chrono::{DateTime, TimeDelta, Utc};
use factory_read::{
    Before, Body, Cert, Choice, Features, HttpsRoad, KeyId, Keys, LastRead, NoRoad, NotTaken,
    Pinned, Reader, Record, RecordError, Recorded, Road, Writing, choose,
};
use serde_json::{Value, json};
use testing::TestDir;

use crate::samples::{MOST, answer};

fn now() -> DateTime<Utc> {
    "2026-12-27T22:30:00Z".parse().unwrap()
}

/// A certificate with the pin of 64 times `digit`.
fn cert(digit: &str, ends: DateTime<Utc>) -> Cert {
    let bytes = answer("read-cert-show.sample");
    let mut cert = Body::new(&bytes, MOST)
        .unwrap()
        .cert_show()
        .unwrap()
        .current
        .unwrap();
    cert.pin = factory_read::CertPin::new(&digit.repeat(64)).unwrap();
    cert.ends = ends;
    cert
}

fn pin(digit: &str) -> Pinned {
    Pinned::take(&cert(digit, now() + TimeDelta::days(90)), now()).unwrap()
}

fn keys(ids: [&str; 3]) -> Keys {
    let [watch, console, session] = ids.map(|id| KeyId::new(id).unwrap());
    Keys {
        watch,
        console,
        session,
    }
}

/// The first of `pins` is trusted, and the second one waits.
fn road(pins: Vec<Pinned>, ids: [&str; 3]) -> HttpsRoad {
    let mut pins = pins.into_iter();
    HttpsRoad {
        at: "192.0.2.40:8083".parse().unwrap(),
        pin: pins.next(),
        waiting: pins.next(),
        keys: keys(ids),
        compared: now(),
    }
}

const IDS: [&str; 3] = ["0a1b2c30", "0a1b2c31", "0a1b2c32"];
const OTHERS: [&str; 3] = ["4e4e4e40", "4e4e4e41", "4e4e4e42"];

fn acme() -> Record {
    Record::https("acme", road(vec![pin("a"), pin("b")], IDS))
}

/// The right to change the record of `factory`.
fn hold(folder: &Path, factory: &str) -> Writing {
    std::fs::set_permissions(folder, PermissionsExt::from_mode(0o755)).unwrap();
    Writing::take_now(folder, factory).unwrap()
}

fn files_in(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn read(folder: &Path, factory: &str) -> Result<Record, RecordError> {
    Record::read(folder, factory, now())
}

#[test]
fn a_record_is_read_as_it_was_written() {
    let dir = TestDir::new("factory-read-record");
    assert_eq!(read(&dir, "acme"), Err(RecordError::Missing));
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    assert_eq!(read(&dir, "acme"), Ok(acme()));
    let file = dir.join("acme/record.json");
    let written: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let ends = "2027-03-27T22:30:00Z";
    assert_eq!(
        written,
        json!({
            "record": 1,
            "factory": "acme",
            "road": "https",
            "https": {
                "at": "192.0.2.40:8083",
                "name": "acme.incus",
                "pin": {"pin": "a".repeat(64), "ends": ends},
                "waiting": {"pin": "b".repeat(64), "ends": ends},
                "keys": {
                    "watch": "acme.watch.0a1b2c30",
                    "console": "acme.console.0a1b2c31",
                    "session": "acme.session.0a1b2c32",
                },
                "compared": "2026-12-27T22:30:00Z",
            },
        })
    );
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o7777, 0o644);

    Record::back_to_mcp(&hold(&dir, "acme"), Features::Without, now()).unwrap();
    let record = read(&dir, "acme").unwrap();
    assert_eq!((record.factory(), record.road()), ("acme", &Road::Mcp));
    let files = files_in(&dir.join("acme"));
    assert_eq!(files, ["first-step", "lock", "record.json"]);
}

/// Each way to write a record leaves the word of a key that the one before it named, or may
/// have named, and none where every key is named still or there never was one.
#[test]
fn no_record_drops_a_key_without_a_word() {
    let dir = TestDir::new("factory-read-record");
    let has_word = || {
        let has = Record::has_first_step(&dir, "acme");
        Record::first_step_ended(&hold(&dir, "acme"));
        has
    };
    let gone = || std::fs::remove_file(dir.join("acme/record.json")).unwrap();
    let first = |before| Record::first_mcp(&hold(&dir, "acme"), before, now());
    let write = || acme().write(&hold(&dir, "acme"), now()).unwrap();
    first(Before::NoKey).unwrap();
    assert!(!has_word(), "a new factory");
    write();
    assert!(!has_word(), "the first keys");
    write();
    assert!(!has_word(), "the same keys");
    assert_eq!(first(Before::MayHaveKeys), Err(RecordError::Stands));
    assert!(!has_word(), "a record that stands");
    let others = ["0a1b2c30", "0a1b2c31", "0a1b2c3f"];
    let other = Record::https("acme", road(vec![pin("a")], others));
    other.write(&hold(&dir, "acme"), now()).unwrap();
    assert!(has_word(), "one key is another");
    Record::back_to_mcp(&hold(&dir, "acme"), Features::Without, now()).unwrap();
    assert!(has_word(), "back to MCP");
    write();
    has_word();
    assert_eq!(Record::leave(&hold(&dir, "acme"), now()), Ok(true));
    assert!(has_word(), "industry goes back");
    gone();
    first(Before::MayHaveKeys).unwrap();
    assert!(has_word(), "a lost record");
    std::fs::write(dir.join("acme/record.json"), "{").unwrap();
    write();
    assert!(has_word(), "a damaged record");
}

/// What the writer is not to write leaves the record as it was.
#[test]
fn a_record_that_would_not_read_is_not_written() {
    let dir = TestDir::new("factory-read-record");
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    let mut part = road(vec![pin("a")], IDS);
    part.compared += TimeDelta::milliseconds(1);
    let mut nowhere = road(vec![pin("a")], IDS);
    nowhere.at.set_port(0);
    for bad in [
        road(vec![pin("a"), pin("a")], IDS),
        road(vec![pin("a")], ["0a1b2c30", "0a1b2c30", "0a1b2c32"]),
        part,
        nowhere,
    ] {
        let e = Record::https("acme", bad)
            .write(&hold(&dir, "acme"), now())
            .unwrap_err();
        assert!(matches!(e, RecordError::Damaged(_)), "{e:?}");
    }
    for name in ["", "..", "a/b", "-a", "A", "a.b", &"a".repeat(64)] {
        assert!(Writing::take_now(&dir, name).is_err(), "{name:?}");
        assert!(read(&dir, name).is_err(), "{name:?}");
    }
    assert_eq!(read(&dir, "acme"), Ok(acme()));
    let gone = dir.join("gone");
    let e = Writing::take_now(&gone, "acme").unwrap_err();
    assert_eq!(e, RecordError::Missing);
    assert!(!gone.exists());
}

/// Every field changed, doubled, left out or of another kind stops the reader.
#[test]
fn a_damaged_record_does_not_read() {
    let dir = TestDir::new("factory-read-record");
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    let file = dir.join("acme/record.json");
    let good = std::fs::read_to_string(&file).unwrap();
    let whole: Value = serde_json::from_str(&good).unwrap();
    use RecordError::{Damaged, Mixed};
    let changes = [
        (
            "",
            json!([1, "acme", "https"]),
            Damaged("its road has no address"),
        ),
        ("/record", json!(2), Damaged("its version is not known")),
        ("/factory", json!("other"), Mixed("the factory's name")),
        ("/road", json!("http"), Damaged("it does not read")),
        ("/road", json!("HTTPS"), Damaged("it does not read")),
        ("/road", json!(null), Damaged("it does not read")),
        (
            "/road",
            json!({"https": null}),
            Damaged("it is not in the form it is written in"),
        ),
        ("/road", json!("mcp"), Damaged("it names two roads")),
        ("/https", json!(null), Damaged("it does not read")),
        ("/https/at", json!("192.0.2.40"), Damaged("the address")),
        (
            "/https/at",
            json!("factory.example:8083"),
            Damaged("the address"),
        ),
        ("/https/at", json!("0.0.0.0:8083"), Damaged("the address")),
        ("/https/at", json!("224.0.0.1:8083"), Damaged("the address")),
        ("/https/at", json!("192.0.2.40:0"), Damaged("the address")),
        (
            "/https/name",
            json!("other.incus"),
            Mixed("the name for the hello"),
        ),
        ("/https/pin", json!(null), Damaged("it does not read")),
        (
            "/https/pin",
            json!(["a".repeat(64), "2027-03-27T22:30:00Z"]),
            Damaged("it is not in the form it is written in"),
        ),
        (
            "/https/pin/pin",
            json!("b".repeat(64)),
            Damaged("it has one pin twice"),
        ),
        ("/https/pin/pin", json!("A".repeat(64)), Damaged("a pin")),
        ("/https/pin/pin", json!("a".repeat(63)), Damaged("a pin")),
        (
            "/https/pin/ends",
            json!("2027-12-29T22:30:00Z"),
            Damaged("a pin ends too late"),
        ),
        (
            "/https/pin/ends",
            json!("2027-03-27"),
            Damaged("a pin's end"),
        ),
        (
            "/https/keys/watch",
            json!("other.watch.0a1b2c30"),
            Mixed("the name of a key's file"),
        ),
        (
            "/https/keys/watch",
            json!("acme.console.0a1b2c30"),
            Mixed("the name of a key's file"),
        ),
        (
            "/https/keys/watch",
            json!("../acme.watch.0a1b2c30"),
            Mixed("the name of a key's file"),
        ),
        (
            "/https/keys/watch",
            json!("acme.watch.0a1b2c31"),
            Damaged("two readers have one key"),
        ),
        (
            "/https/compared",
            json!("yesterday"),
            Damaged("the time of the comparison"),
        ),
        (
            "/https/at",
            json!("[0:0::1]:8083"),
            Damaged("it is not in the form it is written in"),
        ),
    ];
    for (at, bad, error) in changes {
        let mut record = whole.clone();
        *record.pointer_mut(at).unwrap() = bad.clone();
        std::fs::write(&file, record.to_string()).unwrap();
        assert_eq!(read(&dir, "acme"), Err(error), "{at} {bad}");
    }
    for at in [
        "/record",
        "/factory",
        "/road",
        "/https",
        "/https/at",
        "/https/name",
        "/https/keys",
        "/https/compared",
        "/https/pin/pin",
        "/https/pin/ends",
        "/https/keys/watch",
        "/https/keys/console",
        "/https/keys/session",
    ] {
        let (parent, field) = at.rsplit_once('/').unwrap();
        let mut record = whole.clone();
        let fields = record.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        fields.remove(field).unwrap();
        std::fs::write(&file, record.to_string()).unwrap();
        assert!(read(&dir, "acme").is_err(), "without {at}");
        let fields = record.pointer_mut(parent).unwrap().as_object_mut().unwrap();
        fields.insert(field.to_owned(), whole.pointer(at).unwrap().clone());
        fields.insert("more".to_owned(), json!(1));
        std::fs::write(&file, record.to_string()).unwrap();
        assert!(read(&dir, "acme").is_err(), "with one more beside {at}");
    }
    let doubled = good.replacen("\"road\"", "\"road\": \"mcp\", \"road\"", 1);
    for text in [
        doubled.as_str(),
        &good[..good.len() - 3],
        "",
        "{}",
        &format!("{good}{good}"),
        &(good.clone() + &" ".repeat(17 << 10)),
    ] {
        std::fs::write(&file, text).unwrap();
        let got = read(&dir, "acme");
        assert!(matches!(got, Err(RecordError::Damaged(_))), "{got:?}");
    }
    std::fs::write(&file, &good).unwrap();
    assert_eq!(read(&dir, "acme"), Ok(acme()));
}

#[test]
fn a_record_that_others_can_change_does_not_read() {
    let dir = TestDir::new("factory-read-record");
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    let file = dir.join("acme/record.json");
    for (mode, reads) in [(0o600, true), (0o444, true), (0o664, false), (0o646, false)] {
        std::fs::set_permissions(&file, PermissionsExt::from_mode(mode)).unwrap();
        let got = read(&dir, "acme");
        assert_eq!(got.is_ok(), reads, "{mode:o}: {got:?}");
        assert!(reads || got == Err(RecordError::Open), "{mode:o}");
    }
    std::fs::set_permissions(&file, PermissionsExt::from_mode(0o644)).unwrap();
    std::fs::rename(&file, dir.join("kept")).unwrap();
    std::os::unix::fs::symlink(dir.join("kept"), &file).unwrap();
    assert_eq!(read(&dir, "acme"), Err(RecordError::Unreadable));
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert_eq!(read(&dir, "acme"), Err(RecordError::Unreadable));
}

/// The error of `factory`, which has `what` in common with `other`.
fn shared(what: &'static str, factory: &str, other: &str) -> RecordError {
    RecordError::Shared {
        what,
        factory: factory.to_owned(),
        other: other.to_owned(),
    }
}

/// A trusted pin or a key of one factory in the record of another stops both,
/// and the damaged record of one stops its own reads alone.
#[test]
fn two_factories_have_no_pin_and_no_key_in_common() {
    let dir = TestDir::new("factory-read-record");
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    let demo = Record::https("demo", road(vec![pin("c")], OTHERS));
    demo.write(&hold(&dir, "demo"), now()).unwrap();
    assert_eq!(
        (read(&dir, "acme"), read(&dir, "demo")),
        (Ok(acme()), Ok(demo.clone()))
    );

    for (pins, ids, what) in [
        (vec![pin("a")], OTHERS, "a pin"),
        (vec![pin("c")], ["4e4e4e40", "4e4e4e41", IDS[0]], "a key"),
    ] {
        demo.write(&hold(&dir, "demo"), now()).unwrap();
        let mixed = Record::https("demo", road(pins, ids));
        let e = shared(what, "demo", "acme");
        assert_eq!(mixed.write(&hold(&dir, "demo"), now()), Err(e.clone()));
        // Written where no other stands, and moved here.
        let apart = TestDir::new("factory-read-record");
        mixed.write(&hold(&apart, "demo"), now()).unwrap();
        std::fs::copy(apart.join("demo/record.json"), dir.join("demo/record.json")).unwrap();
        assert_eq!(read(&dir, "demo"), Err(e));
        assert_eq!(read(&dir, "acme"), Err(shared(what, "acme", "demo")));
        // Neither the clock of the host nor the dates of the other hide it.
        let past = now() - TimeDelta::days(300);
        let near = Pinned::take(&cert("c", past + TimeDelta::days(30)), past).unwrap();
        let mut early = road(vec![near], OTHERS);
        early.compared = past;
        let early = Record::https("beta", early);
        let e = early.write(&hold(&dir, "beta"), past).unwrap_err();
        assert!(matches!(e, RecordError::Shared { .. }), "{e:?}");
    }
    let said = shared("a pin", "acme", "demo").to_string();
    assert!(said.contains("acme") && said.contains("demo"), "{said}");
    std::fs::copy(dir.join("acme/record.json"), dir.join("demo/record.json")).unwrap();
    let e = RecordError::Mixed("the factory's name");
    assert_eq!(read(&dir, "demo"), Err(e));
    assert_eq!(read(&dir, "acme"), Ok(acme()));
}

/// A lost record, or a lost folder of them all, leads nowhere, whatever the
/// features and the last read say, and says so in its own words.
#[test]
fn a_lost_record_is_no_road() {
    let dir = TestDir::new("factory-read-record");
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    std::fs::remove_file(dir.join("acme/record.json")).unwrap();
    for folder in [dir.path().to_owned(), dir.join("gone")] {
        let lost = read(&folder, "acme");
        assert_eq!(lost, Err(RecordError::Missing));
        for features in [Features::Unread, Features::Without, Features::With] {
            for last in [LastRead::Nothing, LastRead::Worked, LastRead::Failed] {
                let choice = choose(features, Recorded::of(&lost), last);
                assert_eq!(
                    choice,
                    Choice::Stop(NoRoad::NoRecord),
                    "{features:?} {last:?}"
                );
            }
            let e = Writing::take_now(&folder, "acme")
                .and_then(|held| Record::back_to_mcp(&held, features, now()))
                .unwrap_err();
            assert_eq!(e, RecordError::Missing, "{features:?}");
        }
    }
    let said = NoRoad::NoRecord.to_string();
    assert!(said.contains("lost or never written"), "{said}");
    assert!(NoRoad::DamagedRecord.to_string().contains("cannot be used"));
}

/// The first record is written where nothing stands, and takes the place of
/// nothing: not of a sound record, nor of a damaged one, nor of a link.
#[test]
fn a_first_record_takes_no_place() {
    let dir = TestDir::new("factory-read-record");
    let file = dir.join("acme/record.json");
    let first = || Record::first_mcp(&hold(&dir, "acme"), Before::NoKey, now());
    first().unwrap();
    assert_eq!(read(&dir, "acme").unwrap().road(), &Road::Mcp);
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o7777, 0o644);
    assert_eq!(first(), Err(RecordError::Stands));
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    assert_eq!(first(), Err(RecordError::Stands));
    assert_eq!(read(&dir, "acme"), Ok(acme()));
    std::fs::write(&file, "damaged").unwrap();
    assert_eq!(first(), Err(RecordError::Stands));
    assert_eq!(std::fs::read(&file).unwrap(), b"damaged");
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(dir.join("nowhere"), &file).unwrap();
    assert_eq!(first(), Err(RecordError::Stands));
    assert_eq!(files_in(&dir.join("acme")), ["lock", "record.json"]);
}

/// Only features that were read and lack the word lead back from HTTPS, and
/// only a sound record; and no record of MCP is written in another way.
#[test]
fn only_the_missing_word_leads_back_to_mcp() {
    let dir = TestDir::new("factory-read-record");
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    let back = |features| Record::back_to_mcp(&hold(&dir, "acme"), features, now());
    for features in [Features::Unread, Features::With] {
        assert_eq!(back(features), Err(RecordError::Unchanged));
        assert_eq!(read(&dir, "acme"), Ok(acme()));
    }
    std::fs::write(dir.join("acme/record.json"), "damaged").unwrap();
    assert!(matches!(
        back(Features::Without),
        Err(RecordError::Damaged(_))
    ));
    assert_eq!(
        std::fs::read(dir.join("acme/record.json")).unwrap(),
        b"damaged"
    );
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    back(Features::Without).unwrap();
    assert_eq!(back(Features::Without), Err(RecordError::Unchanged));
    let mcp = read(&dir, "acme").unwrap();
    assert_eq!(mcp.road(), &Road::Mcp);
    assert_eq!(
        mcp.write(&hold(&dir, "acme"), now()),
        Err(RecordError::NotWritten)
    );
}

#[test]
fn a_pin_is_taken_for_a_year_and_a_day_at_most() {
    let second = TimeDelta::seconds(1);
    let (long, short) = (TimeDelta::days(366), TimeDelta::days(7));
    for (left, taken) in [
        (long, Ok(())),
        (long + second, Err(NotTaken::TooLong)),
        (TimeDelta::days(36_500), Err(NotTaken::TooLong)),
        (short + second, Ok(())),
        (short, Err(NotTaken::EndsSoon)),
        (-second, Err(NotTaken::EndsSoon)),
    ] {
        let got = Pinned::take(&cert("a", now() + left), now());
        assert_eq!(got.map(drop), taken, "{left}");
    }
}

#[test]
fn a_comparison_is_good_for_three_days() {
    let road = road(vec![pin("a")], IDS);
    let second = TimeDelta::seconds(1);
    let (days, ahead) = (TimeDelta::days(3), TimeDelta::minutes(5));
    for (age, good) in [
        (TimeDelta::zero(), true),
        (days - second, true),
        (days, false),
        (-ahead, true),
        (-ahead - second, false),
    ] {
        assert_eq!(road.is_compared(now() + age), good, "{age}");
    }
}

#[test]
fn a_keys_file_names_its_factory_its_reader_and_its_id() {
    let id = KeyId::new("0a1b2c3d").unwrap();
    let names = [Reader::Watch, Reader::Console, Reader::Session].map(|r| r.key_file("acme", &id));
    let own = ["watch", "console", "session"].map(|w| format!("acme.{w}.0a1b2c3d"));
    assert_eq!(names, own);
}

/// One writer at a time for a factory, and none waits for another factory's.
/// The readers wait for nobody.
#[test]
fn a_record_has_one_writer_at_a_time() {
    let dir = TestDir::new("factory-read-record");
    let held = hold(&dir, "acme");
    let busy = Writing::take_now(&dir, "acme").unwrap_err();
    assert_eq!(busy, RecordError::Busy);
    assert_eq!(read(&dir, "acme"), Err(RecordError::Missing));
    let other = hold(&dir, "demo");
    assert_eq!(
        acme().write(&other, now()),
        Err(RecordError::Mixed("the factory's name"))
    );
    acme().write(&held, now()).unwrap();
    assert_eq!(read(&dir, "acme"), Ok(acme()));
    let lock = std::fs::metadata(dir.join("acme/lock")).unwrap();
    assert_eq!(lock.permissions().mode() & 0o7777, 0o600);
    drop(held);
    assert!(Writing::take_now(&dir, "acme").is_ok());
}

/// A factory that is no more leaves nothing, not what a cut write staged and not
/// the lock. Whoever waited with that lock open has no right by it, and one of
/// the same name begins anew.
#[test]
fn a_removed_factory_leaves_nothing() {
    let dir = TestDir::new("factory-read-record");
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    let demo = Record::first_mcp(&hold(&dir, "demo"), Before::NoKey, now());
    demo.unwrap();
    assert_eq!(Record::all(&dir).unwrap(), ["acme", "demo"]);
    std::fs::write(dir.join("acme/.record.json.tmp.7.0"), "{").unwrap();
    let held = hold(&dir, "acme");
    let mode = std::fs::metadata(dir.join("acme")).unwrap().permissions();
    assert_eq!(mode.mode() & 0o7777, 0o755);
    Record::remove(held).unwrap();
    assert_eq!(files_in(&dir), ["demo"]);
    assert_eq!(read(&dir, "acme"), Err(RecordError::Missing));
    // A folder without a record is no factory of the records.
    Record::first_mcp(&hold(&dir, "acme"), Before::NoKey, now()).unwrap();
    std::fs::remove_file(dir.join("acme/record.json")).unwrap();
    assert_eq!(Record::all(&dir).unwrap(), ["demo"]);
    Record::remove(hold(&dir, "acme")).unwrap();
    // A link in the place of the folder is not written through.
    std::os::unix::fs::symlink(dir.join("demo"), dir.join("acme")).unwrap();
    let said = Writing::take_now(&dir, "acme").unwrap_err();
    assert_eq!(said, RecordError::Unreadable);
}

/// Factories of one name come and go at once. Nobody has the right to write by a
/// lock that was removed while it was waited for.
#[test]
fn a_removed_lock_gives_no_right() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let dir = TestDir::new("factory-read-record");
    drop(hold(&dir, "acme"));
    let (inside, taken) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let one = || {
        for _ in 0..3000 {
            let Ok(held) = Writing::take_now(&dir, "acme") else {
                continue;
            };
            assert_eq!(inside.fetch_add(1, SeqCst), 0, "two write at once");
            taken.fetch_add(1, SeqCst);
            inside.fetch_sub(1, SeqCst);
            let _ = Record::remove(held);
        }
    };
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(one);
        }
    });
    assert!(taken.load(SeqCst) > 100);
}

/// Of many first records at once one is written, and every other writer hears
/// that it stands.
#[test]
fn two_first_records_at_once_are_one() {
    let dir = TestDir::new("factory-read-record");
    drop(hold(&dir, "acme"));
    let first = || loop {
        match Writing::take_now(&dir, "acme") {
            Err(RecordError::Busy) => std::thread::yield_now(),
            held => break Record::first_mcp(&held.unwrap(), Before::NoKey, now()),
        }
    };
    let all: Vec<_> = std::thread::scope(|s| {
        let runs: Vec<_> = (0..8).map(|_| s.spawn(first)).collect();
        runs.into_iter().map(|r| r.join().unwrap()).collect()
    });
    assert_eq!(all.iter().filter(|r| r.is_ok()).count(), 1, "{all:?}");
    let stands = Err(RecordError::Stands);
    assert_eq!(all.iter().filter(|r| **r == stands).count(), 7, "{all:?}");
}

/// A folder that others can write is none of the host's.
#[test]
fn a_folder_that_others_can_write_has_no_writer() {
    let dir = TestDir::new("factory-read-record");
    std::fs::set_permissions(&*dir, PermissionsExt::from_mode(0o775)).unwrap();
    let e = Writing::take_now(&dir, "acme").unwrap_err();
    assert_eq!(e, RecordError::Open);
    assert!(files_in(&dir).is_empty());
}

/// A pin that waits is the word of one factory. It holds the pin for nobody.
#[test]
fn a_waiting_pin_keeps_no_other_factory_from_it() {
    let dir = TestDir::new("factory-read-record");
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    for pins in [vec![pin("c"), pin("b")], vec![pin("b")]] {
        let demo = Record::https("demo", road(pins, OTHERS));
        demo.write(&hold(&dir, "demo"), now()).unwrap();
        assert_eq!(read(&dir, "acme"), Ok(acme()));
        assert_eq!(read(&dir, "demo"), Ok(demo));
    }
}

/// A record whose pins were disowned is sound and says so. One that merely has
/// none is damaged.
#[test]
fn a_record_without_a_pin_says_that_it_is_stopped() {
    let dir = TestDir::new("factory-read-record");
    let none = Record::https("acme", road(vec![], IDS));
    none.write(&hold(&dir, "acme"), now()).unwrap();
    assert_eq!(read(&dir, "acme"), Ok(none));
    let file = dir.join("acme/record.json");
    let good = std::fs::read_to_string(&file).unwrap();
    assert!(good.contains(r#""stopped": "no pin""#), "{good}");
    let mut record: Value = serde_json::from_str(&good).unwrap();
    let fields = record["https"].as_object_mut().unwrap();
    fields.remove("stopped").unwrap();
    std::fs::write(&file, record.to_string()).unwrap();
    let damaged = |what| Err(RecordError::Damaged(what));
    assert_eq!(read(&dir, "acme"), damaged("it has no pin"));

    acme().write(&hold(&dir, "acme"), now()).unwrap();
    let whole = std::fs::read_to_string(&file).unwrap();
    let mut record: Value = serde_json::from_str(&whole).unwrap();
    record["https"]["stopped"] = json!("no pin");
    std::fs::write(&file, record.to_string()).unwrap();
    assert_eq!(read(&dir, "acme"), damaged("it has a pin and none"));
}

/// What two records have in common stays readable to nobody, and each can be
/// written anew with something else in its place.
#[test]
fn a_shared_pin_can_be_replaced() {
    let dir = TestDir::new("factory-read-record");
    acme().write(&hold(&dir, "acme"), now()).unwrap();
    let apart = TestDir::new("factory-read-record");
    let ids = [IDS[0], OTHERS[1], OTHERS[2]];
    let demo = Record::https("demo", road(vec![pin("a")], ids));
    demo.write(&hold(&apart, "demo"), now()).unwrap();
    drop(hold(&dir, "demo"));
    std::fs::copy(apart.join("demo/record.json"), dir.join("demo/record.json")).unwrap();
    // The key that both have already does not stand in the way of the pin.
    let demo = Record::https("demo", road(vec![pin("c")], ids));
    demo.write(&hold(&dir, "demo"), now()).unwrap();
    assert_eq!(read(&dir, "demo"), Err(shared("a key", "demo", "acme")));
    let demo = Record::https("demo", road(vec![pin("c")], OTHERS));
    demo.write(&hold(&dir, "demo"), now()).unwrap();
    assert_eq!(
        (read(&dir, "demo"), read(&dir, "acme")),
        (Ok(demo), Ok(acme()))
    );
}
