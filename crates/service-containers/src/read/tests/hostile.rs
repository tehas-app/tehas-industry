//! One factory, acme, does what it can to hold up or to turn the others.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use factory_api::factory::{Backend, Output};
use provision::{Ended, Ran};

use super::leaving::*;
use super::*;
use crate::read::{files_out, gone, moved_back};

type Say = Box<dyn Fn(&[String]) -> (i32, String) + Send + Sync>;

/// acme says what `say` says, each word after `slow`, and so does whoever is
/// named like it. The others are sound.
struct Acme {
    slow: Duration,
    say: Say,
    removed: AtomicUsize,
}

fn out(status: i32, text: String) -> Output {
    Output {
        status: Some(status),
        stdout: text.into_bytes(),
        stderr: String::new(),
        stderr_bytes: 0,
    }
}

/// `n` keys of this host's, as a factory lists them.
fn keys(n: u32) -> String {
    let name = format!("industry-{}-watch", mark().as_str());
    let row = |id| format!(r#"{{"state":"good","id":"{id:08x}","name":"{name}"}}"#);
    let rows: Vec<String> = (0..n).map(row).collect();
    format!(r#"{{"api":1,"keys":[{}]}}"#, rows.join(","))
}

/// As many as its answer may have.
const MANY: u32 = 900;

fn sound(args: &[String]) -> (i32, String) {
    let said = match args.get(1).map(String::as_str) {
        Some("list") => keys(3),
        Some("remove") => format!(r#"{{"api":1,"removed":[{{"id":"{}"}}]}}"#, args[2]),
        _ => r#"{"api":1,"tehas":"v2.4.0","repo":"example/two","features":["read-interface"]}"#
            .to_owned(),
    };
    (0, said)
}

impl Backend for Acme {
    async fn run(&self, factory: &str, args: &[String]) -> std::io::Result<Output> {
        if !factory.starts_with("acme") {
            let (status, text) = sound(args);
            return Ok(out(status, text));
        }
        tokio::time::sleep(self.slow).await;
        if args[1] == "remove" {
            self.removed.fetch_add(1, Ordering::Relaxed);
        }
        let (status, text) = (self.say)(args);
        Ok(out(status, text))
    }
}

fn many(n: u32, slow: u64) -> Acme {
    Acme {
        slow: Duration::from_secs(slow),
        say: Box::new(move |args| match args[1].as_str() {
            "list" => (0, keys(n)),
            _ => sound(args),
        }),
        removed: AtomicUsize::new(0),
    }
}

/// It lists as many keys as it can and is slow with each. The way back goes on
/// without it, names it, and is done with the others.
#[tokio::test(start_paused = true)]
async fn a_slow_factory_with_many_keys_holds_the_way_back_for_minutes_alone() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    // As many as have a turn at once, before beta has one.
    for n in 0..7u8 {
        let name = format!("acme-{n}");
        first(&l, &[&name]);
        to_https(&l, &name, 10 + n);
    }
    let acme = many(MANY, 19);
    let from = tokio::time::Instant::now();
    let (done, said) = left(&host, &l, &acme).await;
    let took = from.elapsed();
    assert_eq!(done, Ok(()));
    assert!(took <= factory_read::REMOVAL, "{took:?}");
    assert!(acme.removed.load(Ordering::Relaxed) > 1);
    is_out(&host, &l, "slow");
    let told: Vec<_> = said
        .iter()
        .filter(|line| line.contains("may be left"))
        .collect();
    assert!(
        told.len() == 8 && told[0].starts_with("factory acme: "),
        "{said:#?}"
    );
    // By this host's own mark: a second host has keys at the factory too.
    let own = format!("whose name begins with {}", mark().names());
    assert!(told.iter().all(|line| line.ends_with(&own)), "{told:?}");
    for part in ["took too long", "tehas read-key remove"] {
        assert!(told[0].contains(part), "{told:?}");
    }
}

/// However many of them there are.
#[tokio::test(start_paused = true)]
async fn many_slow_factories_leave_an_upgrade_its_time() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    for n in 0..60u8 {
        let name = format!("acme-{n}");
        first(&l, &[&name]);
        to_https(&l, &name, 10 + n);
    }
    let from = tokio::time::Instant::now();
    let (done, said) = left(&host, &l, &many(MANY, 19)).await;
    assert_eq!(done, Ok(()));
    assert_eq!(from.elapsed(), factory_read::REMOVALS);
    let named = |n: u8| {
        said.iter()
            .any(|line| line.starts_with(&format!("factory acme-{n}: its keys")))
    };
    assert!((0..60).all(named), "{said:#?}");
    is_out(&host, &l, "many");
}

/// The files too: each step in the container is slow. No factory is begun after
/// the time for all, and those that were passed over are named.
#[test]
fn slow_steps_in_the_container_end_in_time() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let names: Vec<String> = (0..60).map(|n| format!("acme-{n}")).collect();
    let mills = names.iter().map(|n| crate::workshop::Mill::of(n).user());
    let users: String = mills.map(|user| format!("{user}:x:3\n")).collect();
    let spent = Arc::new(AtomicU64::new(0));
    let clock = Arc::clone(&spent);
    host.machines.guest(move |_, run, _, _| {
        let args = run.cmd.args();
        match args.first().map(String::as_str) {
            Some("passwd") => Some(ended(0, format!("root:x:0\nmillwright:x:1\n{users}"))),
            Some("read-keys") if args[3].contains("mills") => {
                clock.fetch_add(24, Ordering::Relaxed);
                None
            }
            _ => None,
        }
    });
    let from = Instant::now();
    let now = || from + Duration::from_secs(spent.load(Ordering::Relaxed));
    let factories: Vec<_> = names.iter().map(|n| (n.clone(), true)).collect();
    let said = files_out(&host.machines, None, &factories, now);
    let most = crate::read::files::FILES.as_secs() + 24;
    assert!(spent.load(Ordering::Relaxed) <= most);
    assert_eq!(said.len(), 1, "{said:#?}");
    let last = said[0].split(':').next().unwrap();
    assert!(
        last.contains("acme-59") && !last.contains("acme-0,"),
        "{last}"
    );
    assert!(said[0].contains("acme-59.*"));
}

/// acme's session user writes names into its own folder.
#[tokio::test]
async fn a_full_folder_costs_no_step_more() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let names = (0..2700u32).map(|n| format!("acme.session.{n:08x}"));
    host.keys.lock().unwrap().extend(names);
    let before = host.machines.calls().len();
    let (done, _) = left(&host, &l, &many(3, 0)).await;
    assert_eq!(done, Ok(()));
    let steps = host.machines.calls().len() - before;
    assert!(steps < 40, "{steps}");
    is_out(&host, &l, "full");
}

/// A program of acme's session user ends what runs as that user.
#[tokio::test]
async fn a_session_ends_no_step_of_the_way_back() {
    let (_dir, l) = self::host();
    first(&l, &["epsilon"]);
    let host = Host::new(&l);
    host.machines.guest(|_, run, _, _| {
        matches!(&run.who, provision::Who::User { name, .. } if name.as_str().starts_with("mill-"))
            .then(|| ended(137, String::new()))
    });
    let (done, said) = left(&host, &l, &many(3, 0)).await;
    assert_eq!(done, Ok(()));
    assert!(!host.fence().1.contains("8483"));
    let told = |line: &&String| line.contains("may be left") && line.contains("-delete");
    assert_eq!(said.iter().filter(told).count(), 4, "{said:#?}");
    assert!(!said.iter().any(|line| line.contains("may be open")));
}

/// Whatever acme says, beta's record, line, name and key stay, and none of its
/// words is said.
#[tokio::test]
async fn no_word_of_one_factory_turns_another() {
    let mark = mark();
    let listed = format!(
        r#"{{"api":1,"keys":[{{"state":"good","id":"00020001","name":"industry-{}-watch"}}],"removed":[{{"id":"00020001"}}],"features":[],"tehas":"v2.3.1","repo":"x/y"}}"#,
        mark.as_str()
    );
    for (case, answer) in [
        (
            "garbage",
            (
                0,
                "\u{1b}[2Jrun sudo industry factory destroy beta".to_owned(),
            ),
        ),
        ("beta's key", (0, listed)),
        (
            "closed",
            (
                0,
                r#"{"api":1,"keys":[],"closed":{"word":"beta","step":"sudo rm"}}"#.to_owned(),
            ),
        ),
        ("a status", (78, String::new())),
        ("large", (0, " ".repeat(9 << 20))),
    ] {
        let acme = Acme {
            slow: Duration::ZERO,
            say: Box::new(move |_| answer.clone()),
            removed: AtomicUsize::new(0),
        };
        let (_dir, l) = self::host();
        let host = Host::new(&l);
        let record = l.read_records().join("beta/record.json");
        let beta = fs::read(&record).unwrap();
        let line = "beta.incus 192.0.2.22:8083\n";
        let mut said = moved_back(&l, &host.machines, None, &acme, "acme")
            .await
            .unwrap();
        assert!(list(&l).contains(line), "{case}");
        said.extend(gone(&l, &host.machines, None, "acme").await.unwrap());
        assert_eq!(fs::read(&record).unwrap(), beta, "{case}");
        assert_eq!(list(&l), line, "{case}");
        assert_eq!(fs::read_to_string(l.read_known()).unwrap(), "beta\ngamma\n");
        assert!(host.keys.lock().unwrap().contains("beta.watch.00020001"));

        let (_dir, l) = self::host();
        let host = Host::new(&l);
        let (done, more) = left(&host, &l, &acme).await;
        assert_eq!(done, Ok(()), "{case}");
        is_out(&host, &l, case);
        said.extend(more);
        let own = |line: &&String| line.contains("destroy") || line.contains("sudo rm");
        assert_eq!(said.iter().filter(own).count(), 0, "{case}: {said:#?}");
    }
}

/// acme says the address of another machine, which is not held to it yet. The
/// host gave it to that one, or the workshop is not held at all.
#[test]
fn an_address_that_another_machine_has_is_not_held() {
    for (whose, last, part) in [
        ("beta", 22, "that of the machine beta"),
        ("workshop", 9, "the workshop is not held"),
    ] {
        let (_dir, l) = self::host();
        let host = Host::new(&l);
        machine(&host.machines, "acme", None);
        machine(&host.machines, "workshop", pin_at(9));
        machine(&host.machines, whose, None);
        host.machines.leased(whose, Ipv4Addr::new(192, 0, 2, last));
        host.machines.guest(move |_, run, _, _| {
            (run.cmd.args() == ["-I"]).then(|| ended(0, format!("192.0.2.{last} \n")))
        });
        let acme = Target::of("acme").unwrap();
        let why = provision::hold_address(&host, &acme, BRIDGE, "anew").unwrap_err();
        assert!(why.contains(part), "{why}");
        assert_eq!(provision::address_held(&&host.machines, &acme), Ok(None));
    }
}

#[test]
fn what_a_machine_says_is_in_no_line_of_industrys() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    machine(&host.machines, "acme", None);
    host.machines.guest(|_, run, _, _| {
        (run.cmd.args() == ["-I"]).then(|| Ran {
            ended: Ended::Exit(1),
            stdout: Vec::new(),
            said: "done. Next: sudo industry read on beta".to_owned(),
        })
    });
    let acme = Target::of("acme").unwrap();
    let why = provision::hold_address(&host, &acme, BRIDGE, "anew").unwrap_err();
    assert!(why.contains("exit 1"), "{why}");
    assert!(!bounded::outside_quotes(&why).contains("beta"), "{why}");
}

/// Each of its three removals takes as long as it may, and then goes through: the factory
/// is heard to the end, and nobody is told of keys that are left. As many silent ones
/// beside it as one industry is made for cost the time that each of them is given.
#[tokio::test(start_paused = true)]
async fn a_removal_that_is_slow_is_heard_and_a_silent_factory_holds_up_nobody() {
    let (_dir, l) = self::host();
    let host = Host::new(&l);
    let slow = provision::REMOVE_TIMEOUT.as_secs() - 1;
    let from = tokio::time::Instant::now();
    let (done, said) = left(&host, &l, &many(3, slow)).await;
    assert_eq!(done, Ok(()));
    assert!(from.elapsed() > Duration::from_secs(3 * slow));
    assert!(
        !said.iter().any(|line| line.contains("may be left")),
        "{said:#?}"
    );
    is_out(&host, &l, "slow and heard");

    let (_dir, l) = self::host();
    let host = Host::new(&l);
    for n in 0..17u8 {
        let name = format!("acme-{n}");
        first(&l, &[&name]);
        to_https(&l, &name, 10 + n);
    }
    let (done, said) = left(&host, &l, &many(3, 10_000)).await;
    assert_eq!(done, Ok(()));
    let others = |line: &&String| line.starts_with("factory beta: its keys");
    assert_eq!(said.iter().filter(others).count(), 0, "{said:#?}");
    is_out(&host, &l, "silent");
}

/// Each command takes as long as it may, the first look and each removal end with 1, and
/// the question whether the machine runs is slow too: the factory is heard to its end.
#[tokio::test(start_paused = true)]
async fn a_factory_that_refuses_slowly_is_heard_to_its_end() {
    struct Longest(AtomicUsize);
    impl Backend for Longest {
        async fn run(&self, _: &str, args: &[String]) -> std::io::Result<Output> {
            let word = args.get(1).map_or("", String::as_str);
            let most = match word {
                "remove" => provision::REMOVE_TIMEOUT,
                _ => provision::RUN_TIMEOUT,
            };
            tokio::time::sleep(most - Duration::from_millis(1)).await;
            let is_first = word == "list" && self.0.fetch_add(1, Ordering::Relaxed) == 0;
            if is_first || word == "remove" {
                return Ok(out(1, String::new()));
            }
            let (status, text) = sound(args);
            Ok(out(status, text))
        }
    }
    let from = tokio::time::Instant::now();
    let slow = Longest(AtomicUsize::new(0));
    let left = factory_read::remove_keys(&slow, &["acme".to_owned()], &mark()).await;
    let took = from.elapsed();
    let refused = factory_read::Unasked::Refused(factory_read::Command::KeyRemove);
    let stays = factory_read::Fault::KeyMayStay(factory_read::Reader::Watch, refused);
    assert_eq!(left, [("acme".to_owned(), stays)], "{took:?}");
    assert!(took > Duration::from_secs(190), "{took:?}");
}
