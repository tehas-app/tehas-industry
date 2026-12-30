//! A factory that somebody else controls and that picks each answer when it is
//! asked.

use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, TimeDelta, Utc};
use factory_api::factory::{Backend, Output};
use serde_json::json;

use super::*;
use crate::client::tests::server::Pair;
use crate::commands::CertPin;
use crate::host::Host;
use crate::record::{Reader, Record, Road};
use crate::time;

/// What the factory prints to a command. None is the honest answer.
type Pick = Box<dyn FnMut(&str, &str) -> Option<String> + Send>;

struct Turns<'a> {
    bench: &'a Bench,
    pick: Mutex<Pick>,
    ran: Mutex<Vec<String>>,
}

impl<'a> Turns<'a> {
    fn new(
        bench: &'a Bench,
        pick: impl FnMut(&str, &str) -> Option<String> + Send + 'static,
    ) -> Turns<'a> {
        Turns {
            bench,
            pick: Mutex::new(Box::new(pick)),
            ran: Mutex::default(),
        }
    }

    fn host(&self) -> Host<'_, Turns<'a>, Bench> {
        self.bench.host_of(self, world::mark())
    }
}

impl Backend for Turns<'_> {
    async fn run(&self, factory: &str, args: &[String]) -> std::io::Result<Output> {
        let line = args.join(" ");
        self.ran.lock().unwrap().push(line.clone());
        let picked = (self.pick.lock().unwrap())(factory, &line);
        match picked {
            None => self.bench.run(factory, args).await,
            Some(text) => Ok(Output {
                status: Some(0),
                stdout: text.into_bytes(),
                ..Output::default()
            }),
        }
    }
}

fn days(n: i64) -> TimeDelta {
    TimeDelta::days(n)
}

/// When a certificate was made and when it ends.
type Dates = (DateTime<Utc>, DateTime<Utc>);

/// One certificate as JSON, without its closing brace. Its text is no
/// certificate and has signs that move a terminal.
fn cert(pin: &CertPin, (made, ends): Dates) -> String {
    format!(
        r#"{{"pin": "{}", "made": "{}", "ends": "{}", "certificate": "\u001b[2J\u202e""#,
        pin.as_str(),
        time::text(made),
        time::text(ends)
    )
}

fn show(now: DateTime<Utc>, current: (&CertPin, Dates), next: Option<(&CertPin, Dates)>) -> String {
    let now = time::text(now);
    let next = next.map(|(pin, dates)| format!(r#", "next": {}}}"#, cert(pin, dates)));
    format!(
        r#"{{"api": 1, "now": "{now}", "state": {{"word": "good"}}, "current": {}}}{}}}"#,
        cert(current.0, current.1),
        next.unwrap_or_default()
    )
}

fn made(pin: &CertPin, dates: Dates) -> String {
    format!(
        r#"{}, "api": 1, "as": "next", "new": true}}"#,
        cert(pin, dates)
    )
}

fn trusted(bench: &Bench, name: &str) -> CertPin {
    let record = Record::read(&bench.records(), name, real_now());
    match record.unwrap().road() {
        Road::Https(road) => road.pin.as_ref().unwrap().pin().clone(),
        Road::Mcp => panic!("{name} goes by MCP"),
    }
}

/// Beta gets a new certificate by its own steps. Gives its pin.
async fn beta_changes(bench: &Bench) -> CertPin {
    let run = async |line: String| {
        let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
        assert!(bench.run("beta", &args).await.unwrap().ok(), "{line}");
    };
    run("read-cert make --json".to_owned()).await;
    let new = bench.worlds[1].state().certs[1].pin();
    run(format!("read-cert switch --to {} --json", new.as_str())).await;
    new
}

/// Acme says that it serves the certificate with the pin `theirs`.
fn acme_claims(bench: &Bench, theirs: CertPin) -> Turns<'_> {
    let dates = (real_now(), real_now() + days(90));
    Turns::new(bench, move |factory, line| {
        let asked = factory == NAME && line == "read-cert show --json";
        asked.then(|| show(real_now(), (&theirs, dates), None))
    })
}

/// Beta got a new certificate by its own steps, and a person is about to say
/// yes to it. Acme sees it at beta's port and gives it for a renewal of its own.
/// The yes counts, and acme's record loses the pin with both names told.
#[tokio::test]
async fn a_factory_cannot_hold_the_pin_that_another_is_to_learn() {
    let bench = Bench::of(&[(NAME, REPO), ("beta", "example/beta")]).await;
    let new = beta_changes(&bench).await;
    let own = bench.world().state().certs[0].pin();
    // Due at any time, as it says that it was made long ago.
    let own_dates = (real_now() - days(3000), real_now() + days(80));
    let theirs = (real_now(), real_now() + days(360));
    let (stolen, mut held) = (new.clone(), false);
    let turns = Turns::new(&bench, move |factory, line| match line {
        _ if factory != NAME => None,
        "read-cert show --json" => {
            let next = held.then_some((&stolen, theirs));
            Some(show(real_now(), (&own, own_dates), next))
        }
        "read-cert make --json" => {
            held = true;
            Some(made(&stolen, theirs))
        }
        l if l.starts_with("read-cert switch") => Some("{}".to_owned()),
        _ => None,
    });
    let host = turns.host();
    host.pass(&bench.asked()).await;
    assert_eq!(
        *bench.road().waiting.unwrap().pin(),
        new,
        "nobody trusts it yet"
    );

    let beta = bench.asked_of(1);
    let offer = host.offer("beta").await.unwrap();
    let learned = host.learn(&beta, &offer).await;
    assert_eq!(learned.faults, []);
    assert_eq!(trusted(&bench, "beta"), new);

    let passed = host.pass(&bench.asked()).await;
    let others = Fault::OthersPin {
        pin: new.clone(),
        factory: NAME.to_owned(),
        other: "beta".to_owned(),
    };
    let did = [Did::PinDropped(new.clone()), Did::Compared];
    assert_eq!(passed, only(&did, std::slice::from_ref(&others)));
    let said = others.to_string();
    assert!(said.contains(NAME) && said.contains("beta"), "{said}");
    // It is not taken again, and neither stops the other.
    let passed = host.pass(&bench.asked()).await;
    assert_eq!(passed, only(&[Did::Compared], &[others]));
    assert_eq!(host.pass(&beta).await.faults, []);
    assert_eq!(bench.road().waiting, None);
}

/// Acme calls beta's new certificate its own and a person says yes to that
/// first. Its port never shows the private key, so beta is learned all the same,
/// and then no yes gives acme the pin.
#[tokio::test]
async fn a_yes_to_one_factory_keeps_the_pin_from_no_other() {
    let bench = Bench::of(&[(NAME, REPO), ("beta", "example/beta")]).await;
    let new = beta_changes(&bench).await;
    let turns = acme_claims(&bench, new.clone());
    let host = turns.host();
    let wrong = Fault::Probe(ProbeFault::WrongPin {
        seen: Some(trusted(&bench, NAME)),
    });
    let offer = host.offer(NAME).await.unwrap();
    let learned = host.learn(&bench.asked(), &offer).await;
    let did = [Did::PinLearned(new.clone())];
    assert_eq!(learned, only(&did, std::slice::from_ref(&wrong)));
    let passed = host.pass(&bench.asked()).await;
    assert_eq!(passed, only(&[], &[wrong]));
    assert_eq!(bench.road().pin, None, "acme has shown nothing");

    let theirs = host.offer("beta").await.unwrap();
    let learned = host.learn(&bench.asked_of(1), &theirs).await;
    assert_eq!(learned.faults, []);
    assert_eq!(trusted(&bench, "beta"), new);

    let others = Fault::OthersPin {
        pin: new.clone(),
        factory: NAME.to_owned(),
        other: "beta".to_owned(),
    };
    let learned = host.learn(&bench.asked(), &offer).await;
    assert_eq!(learned, only(&[], std::slice::from_ref(&others)));
    let passed = host.pass(&bench.asked()).await;
    assert_eq!(passed.did, [Did::PinDropped(new)]);
    assert_eq!(passed.faults[0], others);
    assert_eq!(bench.pins(), []);
    assert_eq!(host.pass(&bench.asked_of(1)).await.faults, []);
}

/// Beta is healthy and its renewal was cut off between the switch and the read.
/// A person's yes to acme for that certificate takes nothing out of beta's
/// record.
#[tokio::test]
async fn a_yes_to_one_factory_takes_no_pin_from_another() {
    let bench = Bench::of(&[(NAME, REPO), ("beta", "example/beta")]).await;
    {
        let mut state = bench.worlds[1].state();
        state.certs[0].made = real_now() - days(70);
        state.certs[0].ends = real_now() + days(20);
        // Its server shows the new one a little later.
        state.shows = Some(0);
    }
    bench.record_as_it_is(&bench.worlds[1]);
    let old = trusted(&bench, "beta");
    bench.host().pass(&bench.asked_of(1)).await;
    let new = bench.worlds[1].state().certs[1].pin();
    assert_eq!(trusted(&bench, "beta"), old, "the renewal was cut off");
    bench.worlds[1].state().shows = None;

    let turns = acme_claims(&bench, new.clone());
    let host = turns.host();
    let offer = host.offer(NAME).await.unwrap();
    let learned = host.learn(&bench.asked(), &offer).await;
    assert_eq!(learned.did, [Did::PinLearned(new.clone())]);

    let passed = host.pass(&bench.asked_of(1)).await;
    assert_eq!(passed, only(&[Did::PinDropped(old), Did::Compared], &[]));
    assert_eq!(trusted(&bench, "beta"), new);
}

/// The host's clock went far back for one pass, so that beta's dates make no
/// sense, and acme says the same time. It still cannot have beta's pin.
#[tokio::test]
async fn a_clock_that_was_wrong_for_one_pass_leaves_no_shared_pin() {
    const DAY: i64 = 24 * 60 * 60;
    let bench = Bench::of(&[(NAME, REPO), ("beta", "example/beta")]).await;
    let (own, beta) = (trusted(&bench, NAME), trusted(&bench, "beta"));
    let own_pin = own.clone();
    let ahead = Arc::clone(&bench.ahead);
    let theirs = beta.clone();
    let turns = Turns::new(&bench, move |factory, line| {
        let now = real_now() + TimeDelta::seconds(ahead.load(SeqCst));
        let dates = (now - days(3000), now + days(30));
        match line {
            _ if factory != NAME => None,
            "read-cert show --json" => Some(show(now, (&own, dates), None)),
            "read-cert make --json" => Some(made(&theirs, (now, now + days(360)))),
            l if l.starts_with("read-cert switch") => Some("{}".to_owned()),
            _ => None,
        }
    });
    let host = turns.host();
    let refused = |passed: Passed| {
        let others = |f: &Fault| matches!(f, Fault::OthersPin { pin, .. } if *pin == beta);
        assert!(passed.faults.iter().any(others), "{passed:?}");
    };
    // Its own end comes near, so that its record reads at the wrong time.
    refused(host.pass(&bench.asked()).await);
    bench.ahead.store(-300 * DAY, SeqCst);
    refused(host.pass(&bench.asked()).await);
    bench.ahead.store(0, SeqCst);
    assert_eq!(trusted(&bench, "beta"), beta);
    assert_eq!(host.pass(&bench.asked_of(1)).await.faults, []);
    assert_eq!(trusted(&bench, NAME), own_pin);
}

/// Dates that no certificate has take nothing for long, in a new certificate as
/// in the one that is served.
#[tokio::test]
async fn dates_that_do_not_fit_take_nothing_for_long() {
    let now = real_now();
    let year = |y: i32| chrono::TimeZone::with_ymd_and_hms(&Utc, y, 1, 1, 0, 0, 0).unwrap();
    for (dates, waits) in [
        ((now - days(99), now - days(9)), false),
        ((year(1), year(1)), false),
        ((now, year(9999)), false),
        ((now, now + days(7)), false),
        ((now, now + days(367)), false),
        ((now + days(200), now + days(90)), true),
        ((now, now + days(366)), true),
    ] {
        let bench = Bench::new().await;
        bench.all_due();
        let new = CertPin::new(&"cd".repeat(32)).unwrap();
        let turns = Turns::new(&bench, move |_, line| match line {
            "read-cert make --json" => Some(made(&new, dates)),
            l if l.starts_with("read-cert switch") => Some(format!(
                r#"{{"api": 1, "switched": true, "pin": "{}"}}"#,
                new.as_str()
            )),
            _ => None,
        });
        let served = trusted(&bench, NAME);
        turns.host().pass(&bench.asked()).await;
        assert_eq!(trusted(&bench, NAME), served, "{dates:?}");
        assert_eq!(bench.road().waiting.is_some(), waits, "{dates:?}");

        let bench = Bench::new().await;
        let (own, end) = (trusted(&bench, NAME), bench.pins()[0].ends());
        let served = own.clone();
        let turns = Turns::new(&bench, move |_, line| {
            (line == "read-cert show --json").then(|| show(real_now(), (&own, dates), None))
        });
        turns.host().pass(&bench.asked()).await;
        // It may have been renewed: the pin itself lasts no longer.
        for pin in bench.pins().iter().filter(|p| *p.pin() == served) {
            assert!(pin.ends() <= end, "{dates:?}");
        }
    }
}

/// How a factory of the tests is made to fail.
type Set = Box<dyn Fn(&Bench)>;

/// Twenty passes against each kind of failure leave what one leaves, and none
/// runs more commands than a bound.
#[tokio::test]
async fn passes_that_fail_pile_nothing_up() {
    let lies = |command, lie| move |b: &Bench| b.world().state().lies = vec![(command, lie)];
    let prints = |text: &str| Lie::Prints(text.to_owned());
    let kinds: [(&str, Set); 9] = [
        (
            "the old one is shown",
            Box::new(|b: &Bench| b.world().state().shows = Some(0)),
        ),
        (
            "a switch fails",
            again(lies("read-cert switch", Lie::Exits(1))),
        ),
        (
            "a make is nonsense",
            again(lies("read-cert make", prints("{"))),
        ),
        (
            "a key's make is nonsense",
            again(lies("read-key make", prints("{}"))),
        ),
        (
            "a removal fails",
            again(lies("read-key remove", Lie::Exits(1))),
        ),
        (
            "what is made ends soon",
            Box::new(|b: &Bench| b.world().state().life = 6),
        ),
        (
            "what is made is due at once",
            Box::new(|b: &Bench| b.world().state().life = 8),
        ),
        (
            "every key is refused",
            Box::new(|b: &Bench| b.world().state().says = Some(("401 Unauthorized", "{}".into()))),
        ),
        (
            "an empty list",
            again(lies("read-key list", prints(r#"{"api": 1, "keys": []}"#))),
        ),
    ];
    for (what, set) in kinds {
        let bench = Bench::new().await;
        bench.all_due();
        set(&bench);
        for _ in 0..20 {
            let before = bench.world().count("");
            bench.host().pass(&bench.asked()).await;
            let ran = bench.world().count("") - before;
            // One that ends with 1 costs the question whether the machine runs.
            assert!(ran <= 14, "{what}: {ran} commands");
            assert!(bench.pins().len() <= 2, "{what}");
            assert!(names_in(&bench.keys()).len() <= 6, "{what}: files");
            assert!(bench.world().state().keys.len() <= 6, "{what}: keys");
        }
        let records = names_in(&bench.records().join(NAME));
        // A key of a make that gave no answer may still land, and one that was not
        // removed opens: the word tells of it.
        let has_word = records.iter().any(|name| name == "first-step");
        let is_open = ["a key's make is nonsense", "a removal fails"].contains(&what);
        assert_eq!(has_word, is_open, "{what}: {records:?}");
        assert_eq!(
            records.len() - usize::from(has_word),
            3,
            "{what}: {records:?}"
        );
        bench.asked_no_mcp(what);
    }
}

/// `set`, whatever the lie in it can be done with once.
fn again(set: impl FnOnce(&Bench) + Clone + 'static) -> Set {
    Box::new(move |bench| set.clone()(bench))
}

/// A list as long as the bound, all in this host's names, the record's own keys
/// among them under the names of others: a bounded number goes, and none that
/// the record names.
#[tokio::test]
async fn a_list_at_the_bound_costs_a_bounded_pass() {
    let bench = Bench::new().await;
    let (own, names) = (bench.road().keys, world::names());
    let mut rows: Vec<_> = (0..450)
        .map(|n| json!({"state": "good", "id": format!("{n:08x}"), "name": names[n % 3]}))
        .collect();
    for (n, reader) in Reader::ALL.into_iter().enumerate() {
        rows.push(json!({"state": "good", "id": own.of(reader).as_str(),
            "name": names[(n + 1) % 3], "made": "0001-01-01T00:00:00Z",
            "ends": "9999-12-31T23:59:59Z"}));
    }
    let said = json!({"api": 1, "keys": rows}).to_string();
    assert!(said.len() < 64 << 10, "{}", said.len());
    let turns = Turns::new(&bench, move |_, line| match line {
        "read-key list --json" => Some(said.clone()),
        l => l.strip_prefix("read-key remove ").map(|rest| {
            let id = &rest[..8];
            format!(r#"{{"api": 1, "removed": [{{"id": "{id}"}}]}}"#)
        }),
    });
    let passed = turns.host().pass(&bench.asked()).await;
    let endless = Reader::ALL.map(Fault::KeyEnd);
    assert_eq!(passed, only(&[Did::Compared], &endless));
    let ran = turns.ran.lock().unwrap();
    assert!(ran.len() <= 30, "{} commands", ran.len());
    for reader in Reader::ALL {
        let id = own.of(reader).as_str();
        assert!(!ran.iter().any(|l| l.contains(id)), "{reader:?}");
    }
}

/// A key that another factory has, given as a new one, is not recorded.
#[tokio::test]
async fn a_made_key_that_is_anothers_is_not_recorded() {
    let bench = Bench::of(&[(NAME, REPO), ("beta", "example/beta")]).await;
    bench.all_due();
    let theirs = bench.worlds[1].state().keys[0].id.clone();
    let before = (bench.road().keys, bench.written("beta"));
    let said = format!(
        r#"{{"api": 1, "id": "{theirs}", "key": "{}", "made": "{}", "ends": "{}"}}"#,
        key(&theirs),
        time::text(real_now()),
        time::text(real_now() + days(90))
    );
    // Its port takes whatever key comes.
    bench.world().state().says = Some(("200 OK", status_of(REPO)));
    bench.world().state().lies = vec![("read-key make", Lie::Prints(said))];
    for _ in 0..3 {
        let passed = bench.host().pass(&bench.asked()).await;
        assert_eq!(passed.faults.len(), 3, "{passed:?}");
        assert_eq!(bench.road().keys, before.0);
        assert_eq!(bench.written("beta"), before.1);
    }
    assert!(names_in(&bench.keys()).len() <= 9);
    assert_eq!(bench.host().pass(&bench.asked_of(1)).await.faults, []);
}

/// The port shows the right certificate for the comparison and a stranger's
/// from the first new key on: each new key is taken back, and none is sent.
#[tokio::test]
async fn a_port_that_turns_after_the_comparison_gets_no_new_key() {
    let bench = Bench::new().await;
    bench.all_due();
    let world = Arc::clone(&bench.worlds[0]);
    {
        let mut state = world.state();
        let (made, ends) = (state.certs[0].made, state.certs[0].ends);
        let pair = Pair::make();
        state.certs.push(world::Made { pair, made, ends });
    }
    let turns = Turns::new(&bench, move |_, line| {
        let mut state = world.state();
        if line.starts_with("read-key make") {
            state.shows = Some(1);
        } else if line == "read-cert show --json" {
            state.shows = None;
        }
        let switch = line.starts_with("read-cert switch");
        switch.then(|| "{}".to_owned())
    });
    let before = bench.road().keys;
    for _ in 0..5 {
        let passed = turns.host().pass(&bench.asked()).await;
        assert_eq!((passed.did.len(), passed.faults.len()), (1, 4));
        assert_eq!(bench.world().state().keys.len(), 3);
        assert_eq!(names_in(&bench.keys()).len(), 3);
    }
    assert_eq!(bench.road().keys, before);
    let mut sent = bench.world().state().sent.clone();
    sent.dedup();
    assert_eq!(sent.len(), 1, "a new key was sent to a stranger");
}
