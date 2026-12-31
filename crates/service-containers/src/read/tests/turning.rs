//! `industry read on`: whole, cut off at each step, and what it refuses.

use provision::layout::{READ_FORWARD, READ_PASS};

use super::town::{ACME, BETA, ON, Town};
use super::*;
use crate::read::words::NEXT;

/// Nothing of the way to HTTPS was begun: no unit was started, no key was made and
/// `name` is read by MCP.
fn is_untouched(town: &Town, name: &str, when: &str) {
    assert_eq!(road(&town.l, name), Ok(Road::Mcp), "{when}");
    let log = town.log();
    for begun in [ON, "read-key make", "read confirm", "systemctl "] {
        let of = |line: &&String| line.contains(begun) && !line.contains(" show ");
        assert_eq!(log.iter().find(of), None, "{when}");
    }
    assert!(!town.l.read_factories().exists(), "{when}");
    assert_eq!(town.files(), Vec::<String>::new(), "{when}");
}

/// A server that never ran: a yes to its start, then one to the certificate that
/// it made, which is shown before. The unit comes before any key, and systemd reads
/// the host's units before it starts them.
#[tokio::test(flavor = "multi_thread")]
async fn a_yes_leads_a_factory_to_https() {
    let town = Town::new();
    let (done, said, asked) = town.turned_on(ACME);
    assert_eq!(done, Ok(()), "{said:#?}");
    town.is_settled(ACME, "a yes");
    let pin = town.of(ACME, |f| f.served.as_ref().unwrap().pin.clone());
    let shown = said.iter().position(|l| l.contains(&pin)).unwrap();
    assert!(said[shown + 1].contains("is good until 20"), "{said:#?}");
    assert_eq!(asked.len(), 2, "{asked:#?}");
    assert!(asked[0].starts_with("start the read server") && asked[1].contains("never by MCP"));

    let log = town.log();
    let at = |what: &str| {
        let first = log.iter().position(|l| l.contains(what));
        first.unwrap_or_else(|| panic!("{what}: {log:#?}"))
    };
    let order = [
        "read-cert show",
        ON,
        "systemctl daemon-reload",
        "systemctl enable --now industry-read-forward.service",
        "systemctl enable --now industry-read-pass.timer",
        "workshop: timeout",
        "read-key make",
    ];
    assert!(
        order.windows(2).all(|two| at(two[0]) < at(two[1])),
        "{log:#?}"
    );
    // No key is in any line, and the other factory is as it was.
    let all = format!("{said:?}{asked:?}{log:?}");
    let ids = town.of(ACME, |f| f.keys.clone());
    assert!(
        ids.iter()
            .all(|(id, _)| !all.contains(&testing::read_key(id)))
    );
    assert_eq!(road(&town.l, BETA), Ok(Road::Mcp));
    assert_eq!(town.of(BETA, |f| f.ran.len()), 0);

    // Once more says so, asks nothing and starts nothing.
    let (steps, (done, said, asked)) = (log.len(), town.turned_on(ACME));
    assert_eq!((done, asked.len()), (Ok(()), 0));
    assert!(said[0].contains("over HTTPS already"), "{said:?}");
    assert_eq!(town.log().len(), steps);

    // A second factory beside it.
    assert_eq!(town.turned_on(BETA).0, Ok(()));
    town.is_settled(ACME, "beside another");
    town.is_settled(BETA, "a second one");
}

/// Ended at any step the factory is read by MCP as it was, or by HTTPS whole, and
/// the same command ends it.
#[tokio::test(flavor = "multi_thread")]
async fn cut_off_anywhere_the_reads_stay_and_the_same_command_goes_on() {
    let mut cuts = 0;
    for at in 1.. {
        let town = Town::new();
        if town.on_cut(at, ACME).is_some() {
            break;
        }
        cuts += 1;
        let when = format!("cut at {at}");
        match road(&town.l, ACME) {
            Ok(Road::Mcp) => {}
            _ => town.is_settled(ACME, &when),
        }
        let (done, said, _) = town.turned_on(ACME);
        assert_eq!(done, Ok(()), "{when}: {said:#?}");
        town.is_settled(ACME, &when);
        assert!(town.of(ACME, |f| !f.ran.contains(&"read confirm".to_owned())));
    }
    assert!(cuts > 40, "only {cuts} places");
}

/// Each thing that is not there stops it before anything is begun, in one line
/// with one next step.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_not_there_stops_it_before_it_begins() {
    type Harm = fn(&mut Town);
    let refused: [(&str, Harm, &str, &str); 15] = [
        (
            "not of the workshop",
            |t| t.s.workshop.as_mut().unwrap().factories = vec![BETA.to_owned()],
            "is not in [workshop] factories",
            "none is needed",
        ),
        (
            "no such release",
            |t| t.of(ACME, |f| f.features = Some("status")),
            "has no read interface",
            "sudo industry factory upgrade acme-web, to a release",
        ),
        (
            "a word that is none",
            |t| t.of(ACME, |f| f.api = Some("broken. Next: \u{1b}[2Jsudo \"sh\"")),
            "which release it runs: tehas api: it said \"broken. Next: \\u{1b}[2Jsudo 'sh'\"",
            "sudo industry factory start acme-web, where",
        ),
        (
            "no address of its own",
            |t| machine(&t.machines, ACME, None),
            "is not held to one address",
            "sudo industry factory drain acme-web, sudo industry factory create acme-web, then",
        ),
        (
            "an address of another",
            |t| machine(&t.machines, ACME, pin_at(254)),
            "which the settings give to another",
            "sudo industry factory drain acme-web",
        ),
        (
            "not switched on",
            |t| t.of(ACME, |f| f.is_set = false),
            "do not have TEHAS_READ_SERVER=on",
            "sudo industry factory drain acme-web",
        ),
        (
            "no workshop runs",
            |t| {
                let on = Target::Service(Service::Workshop);
                t.machines.machine(&on, Presence::Stopped);
            },
            "container does not run",
            "sudo industry workshop create",
        ),
        (
            "a shut fence",
            |t| {
                let on = Target::Service(Service::Workshop);
                let file = GuestPath::new("/etc/industry-fence.nft").unwrap();
                t.machines.file(&on, &file, b"  tcp dport 80 accept\n");
            },
            "does not let its sessions reach port 8483",
            "sudo industry workshop create",
        ),
        (
            "a workshop at any address",
            |t| machine(&t.machines, "workshop", None),
            "not held to one address, by which the way",
            "sudo industry workshop create",
        ),
        (
            "no forwarder",
            |t| fs::remove_file(t.l.units().join(READ_FORWARD)).unwrap(),
            "industry-read-forward.service is not on this host",
            "sudo industry workshop create",
        ),
        (
            "no pass",
            |t| fs::remove_file(t.l.units().join(READ_PASS[1])).unwrap(),
            "the units of the hourly pass",
            "sudo industry init --units-only",
        ),
        (
            "a closed store",
            |t| {
                t.of(ACME, |f| {
                    f.closed = true;
                    f.served = Some(super::town::Pair::make());
                    f.word = "good";
                });
            },
            "store of the readers' keys is closed",
            "as the factory's user in its machine: tehas read-key remove --all, and run it again",
        ),
        (
            "a state that may be old",
            |t| t.of(ACME, |f| f.word = "old"),
            "it stood for more than an hour",
            "sudo industry read confirm",
        ),
        (
            "a lost record",
            |t| fs::remove_file(t.l.read_records().join("acme-web/record.json")).unwrap(),
            "was lost or never written",
            "sudo industry read first acme-web",
        ),
        (
            "a damaged record",
            |t| fs::write(t.l.read_records().join("acme-web/record.json"), "{").unwrap(),
            "is damaged",
            "move ",
        ),
    ];
    for (when, harm, wrong, next) in refused {
        let mut town = Town::new();
        harm(&mut town);
        let (done, ..) = town.turned_on(ACME);
        let why = done.unwrap_err();
        assert!(why.contains(wrong), "{when}: {why}");
        assert!(
            !why.contains('\n') && !why.contains('\u{1b}'),
            "{when}: {why}"
        );
        assert!(
            !why.contains("everything"),
            "{when}: the store's own step: {why}"
        );
        let (_, step) = why.rsplit_once(NEXT).unwrap();
        assert!(step.starts_with(next), "{when}: {why}");
        if !when.ends_with(" record") {
            is_untouched(&town, ACME, when);
        }
        is_untouched(&town, BETA, when);
    }
    let town = Town::new();
    let (done, ..) = town.turned_on("gamma");
    assert_eq!(done, Err("no factory gamma in the settings".to_owned()));
}

/// Only a yes counts, given here or by the pin that is served. Where nobody can
/// answer nothing is begun, and it says how to.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_yes_to_the_pin_nothing_is_begun() {
    let on = |town: &Town, answers: Option<&[bool]>, yes: Option<String>| {
        let done = town.does(0, answers, async |c, ask, said| {
            c.on(ACME, yes.as_deref(), ask, &mut |l: &str| {
                said.push(l.to_owned())
            })
            .await
        });
        done.unwrap().0
    };
    let town = Town::new();
    for (answers, yes, wrong) in [
        (None, None, "Run it at a terminal"),
        (None, Some("0a".repeat(32)), "without --yes"),
        // At a terminal too: the pin that was given is of nothing yet.
        (Some(&[][..]), Some("0a".repeat(32)), "without --yes"),
        (Some(&[false][..]), None, "the answer was not yes"),
    ] {
        let why = on(&town, answers, yes).unwrap_err();
        assert!(
            why.contains(wrong) && why.contains("nothing was changed"),
            "{why}"
        );
        is_untouched(&town, ACME, wrong);
    }
    // Its server starts by the first yes; the second question is of the pin.
    let why = on(&town, Some(&[true, false]), None).unwrap_err();
    assert!(why.contains("answers nobody"), "{why}");
    assert_eq!(road(&town.l, ACME), Ok(Road::Mcp));
    assert_eq!(town.of(ACME, |f| f.keys.len()), 0);

    let pin = town.of(ACME, |f| f.served.as_ref().unwrap().pin.clone());
    for (yes, wrong) in [
        (None, "give the pin you say yes to with --yes"),
        (Some("0a".repeat(32)), "--yes names the pin 0a0a"),
    ] {
        let why = on(&town, None, yes).unwrap_err();
        assert!(why.contains(wrong), "{why}");
        assert_eq!(town.of(ACME, |f| f.keys.len()), 0);
    }
    assert_eq!(on(&town, None, Some(pin)), Ok(()));
    town.is_settled(ACME, "a yes by its pin");
}

/// A factory whose state may be an old one: its certificate is from before and its
/// server is off, or this host went back to an older release and up again.
fn may_be_old() -> [(&'static str, Town); 2] {
    let off = Town::new();
    off.of(ACME, |f| {
        f.served = Some(super::town::Pair::make());
        f.word = "good";
    });
    let back = Town::new();
    assert_eq!(back.turned_on(ACME).0, Ok(()));
    let held = Writing::take_now(&back.l.read_records(), ACME).unwrap();
    assert_eq!(Record::leave(&held, now()), Ok(true));
    drop(held);
    [("off", off), ("led back", back)]
}

/// Neither a pin that was given nor a silence is an answer to that, and nothing is
/// changed: no server is started, nothing is confirmed, no key is made. The steps of the
/// specification are said.
#[tokio::test(flavor = "multi_thread")]
async fn a_state_that_may_be_old_stops_a_yes_by_its_pin() {
    for (when, town) in may_be_old() {
        let pin = town.of(ACME, |f| f.served.as_ref().unwrap().pin.clone());
        let steps = town.log().len();
        let keys = town.files();
        for (answers, yes) in [
            (None, Some(pin.clone())),
            (Some(&[][..]), Some(pin)),
            (None, None),
            (Some(&[false][..]), None),
        ] {
            let done = town.does(0, answers, async |c, ask, said| {
                c.on(ACME, yes.as_deref(), ask, &mut |l: &str| {
                    said.push(l.to_owned())
                })
                .await
            });
            let why = done.unwrap().0.unwrap_err();
            assert!(why.contains("nothing was changed"), "{when}: {why}");
            assert_eq!(why.matches(NEXT).count(), 1, "{when}: {why}");
            let next = why.split_once(NEXT).unwrap().1;
            assert!(next.contains("read-key remove --all"), "{when}: {why}");
            assert!(
                next.contains("at a terminal, without --yes"),
                "{when}: {why}"
            );
        }
        assert_eq!(road(&town.l, ACME), Ok(Road::Mcp), "{when}");
        assert_eq!(town.files(), keys, "{when}");
        let begun = [ON, "read-key make", "read confirm", "systemctl enable"];
        let log = &town.log()[steps..];
        let of = |l: &&String| begun.iter().any(|b| l.contains(b));
        assert_eq!(log.iter().find(of), None, "{when}");
    }
}

/// Yes to the state and no to the certificate: the server was off and stays off.
#[tokio::test(flavor = "multi_thread")]
async fn a_no_to_the_pin_starts_no_server() {
    for (when, town) in may_be_old() {
        let runs = |town: &Town| town.of(ACME, |f| f.runs.is_some());
        let (steps, before) = (town.log().len(), runs(&town));
        let done = town.does(0, Some(&[true, false]), async |c, ask, said| {
            c.on(ACME, None, ask, &mut |l: &str| said.push(l.to_owned()))
                .await
        });
        let (done, _, asked) = done.unwrap();
        let why = done.unwrap_err();
        assert!(
            asked.len() == 2 && asked[1].contains("never by MCP"),
            "{when}: {asked:?}"
        );
        assert!(why.contains("nothing was changed"), "{when}: {why}");
        let log = &town.log()[steps..];
        for begun in ["enable", "read-key make", "read confirm"] {
            let of = |l: &&String| l.contains(begun);
            assert_eq!(log.iter().find(of), None, "{when}");
        }
        assert_eq!(
            (runs(&town), road(&town.l, ACME)),
            (before, Ok(Road::Mcp)),
            "{when}"
        );
    }
}

/// A person at a terminal is asked for just that, and then for the pin. The server
/// starts before any key.
#[tokio::test(flavor = "multi_thread")]
async fn a_person_may_say_that_a_state_is_not_old() {
    for (when, town) in may_be_old() {
        let steps = town.log().len();
        let (done, _, asked) = town.turned_on(ACME);
        assert_eq!((done, asked.len()), (Ok(()), 2), "{when}");
        assert!(asked[0].contains("restored, copied"), "{when}: {asked:?}");
        assert!(asked[1].contains("never by MCP"), "{when}: {asked:?}");
        town.is_settled(ACME, when);
        let log = &town.log()[steps..];
        let at = |what: &str| log.iter().position(|l| l.contains(what)).unwrap();
        assert!(at(ON) < at("read-key make"), "{when}: {log:#?}");
    }
}

/// A server that does not serve is told with its status and the factory's own words,
/// and industry confirms nothing for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_ends_is_told_in_the_factorys_words() {
    let town = Town::new();
    town.of(ACME, |f| {
        f.ends_with = Some(78);
        f.reasons = vec![
            "TEHAS_PLUGIN_GATE_ADDR has port 8083".to_owned(),
            "a\nNext: sudo \"sh\"".to_owned(),
        ];
    });
    let (done, ..) = town.turned_on(ACME);
    let why = done.unwrap_err();
    let words = "ended with 78. The factory's words: \"TEHAS_PLUGIN_GATE_ADDR has port 8083\", \
                 \"a\\nNext: sudo 'sh'\". Next: put that right, then sudo industry read on acme-web";
    assert!(why.ends_with(words), "{why}");
    assert_eq!(road(&town.l, ACME), Ok(Road::Mcp));
    let ran = town.of(ACME, |f| f.ran.clone());
    assert!(
        !ran.iter()
            .any(|l| l == "read confirm" || l.contains("make")),
        "{ran:?}"
    );
    // The cause is gone, and the same command goes on.
    town.of(ACME, |f| f.ends_with = None);
    assert_eq!(town.turned_on(ACME).0, Ok(()));
    town.is_settled(ACME, "after the cause went");
}

/// What fails after the start leaves no line for the factory and no key, and MCP as
/// it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_last_part_leaves_nothing_behind() {
    let town = Town::new();
    *town.is_reached.lock().unwrap() = false;
    let why = town.turned_on(ACME).0.unwrap_err();
    assert!(
        why.starts_with("acme-web is read by MCP as before. "),
        "{why}"
    );
    assert!(why.contains("does not reach 192.0.2.1:8483"), "{why}");
    assert_eq!(
        (road(&town.l, ACME), list(&town.l)),
        (Ok(Road::Mcp), String::new())
    );
    assert_eq!(town.of(ACME, |f| f.keys.len()), 0);

    // Somebody else answers at its port.
    *town.is_reached.lock().unwrap() = true;
    town.of(ACME, |f| f.shows = Some(super::town::Pair::make()));
    let why = town.turned_on(ACME).0.unwrap_err();
    assert!(
        why.contains("does not show the pinned certificate"),
        "{why}"
    );
    assert_eq!(
        (road(&town.l, ACME), list(&town.l)),
        (Ok(Road::Mcp), String::new())
    );
    assert_eq!(
        (town.of(ACME, |f| f.keys.len()), town.files().len()),
        (0, 0)
    );
}

/// An hourly pass that ends in the middle writes the list by the records, where
/// the factory still says MCP: its line is there in the end all the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_pass_in_the_middle_takes_no_line_away() {
    let town = Town::new();
    *town.before.lock().unwrap() = Some(Box::new(|town, line| {
        let is_it = line.contains("read-key make");
        if is_it {
            assert!(list(&town.l).contains(ACME));
            write_list(&town.l, &town.machines, But::None, now()).unwrap();
            assert!(!list(&town.l).contains(ACME));
        }
        is_it
    }));
    assert_eq!(town.turned_on(ACME).0, Ok(()));
    assert!(town.before.lock().unwrap().is_none(), "no pass came");
    town.is_settled(ACME, "a pass in the middle");
}

/// The record of HTTPS is in its place, and its folder could not be brought to the disk:
/// the step failed, and the record stands. Its keys are not taken away again, and nobody
/// is told that the factory is read by MCP. The same command goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_record_that_stands_keeps_its_keys_though_the_step_failed() {
    let town = Town::new();
    let folder = town.l.read_records().join(ACME);
    let mode = |mode| fs::Permissions::from_mode(mode);
    let shut = folder.clone();
    *town.before.lock().unwrap() = Some(Box::new(move |_, line| {
        let is_last = line.contains("read-key make") && line.contains("-session");
        if is_last {
            // A file can be put there, and the folder cannot be opened.
            fs::set_permissions(&shut, mode(0o300)).unwrap();
        }
        is_last
    }));
    let (done, ..) = town.turned_on(ACME);
    let is_shut = fs::File::open(&folder).is_err();
    fs::set_permissions(&folder, mode(0o755)).unwrap();
    // Root opens it all the same.
    if !is_shut {
        return;
    }
    let why = done.unwrap_err();
    assert!(is_https(&town.l, ACME), "{why}");
    assert_eq!(town.of(ACME, |f| f.keys.len()), 3, "{why}");
    assert!(
        why.starts_with("acme-web is read over HTTPS from now on"),
        "{why}"
    );
    assert_eq!(town.turned_on(ACME).0, Ok(()));
    town.is_settled(ACME, "the same command again");
}

/// The port of one factory leads to another's, which is read over HTTPS or by MCP. The
/// step fails and the factory is on MCP: no step is named that refuses such a one.
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_first_step_names_no_command_that_is_for_https() {
    for is_https in [true, false] {
        let town = Town::new();
        assert_eq!(town.turned_on(BETA).0, Ok(()));
        if !is_https {
            let held = Writing::take_now(&town.l.read_records(), BETA).unwrap();
            assert_eq!(Record::leave(&held, now()), Ok(true));
        }
        let to = town.at[BETA];
        let listener = town.of(ACME, |f| f.door.opens()).unwrap();
        let relay = tokio::spawn(async move {
            while let Ok((mut a, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut b = tokio::net::TcpStream::connect(to).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut a, &mut b).await;
                });
            }
        });
        let served = town.of(BETA, |f| f.served.clone());
        town.of(ACME, |f| {
            (f.served, f.word, f.runs) = (served, "good", Some(relay))
        });
        let why = town.turned_on(ACME).0.unwrap_err();
        assert_eq!(road(&town.l, ACME), Ok(Road::Mcp));
        assert!(why.contains("sudo industry read on acme-web"), "{why}");
        for refused in ["read keys", "read learn"] {
            assert!(!why.contains(refused), "{refused}: {why}");
        }
    }
}

/// systemd starts a server that ends with 1 again and again and never calls it failed.
/// The second end is told, with the disk that may be full. One end alone may pass.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_ends_with_1_is_told_and_one_that_comes_up_after_it_is_not() {
    let town = Town::new();
    town.of(ACME, |f| f.ends_with = Some(1));
    let why = town.turned_on(ACME).0.unwrap_err();
    assert!(why.contains("its read server ended with 1. "), "{why}");
    let next = "Next: as the factory's user in its machine: df -h, as its disk may be full; put \
                that right, then sudo industry read on acme-web";
    assert!(why.ends_with(next), "{why}");
    assert_eq!(road(&town.l, ACME), Ok(Road::Mcp));

    let mut town = Town::new();
    town.serves = Duration::from_secs(60);
    town.of(ACME, |f| f.fails = 1);
    town.turned_on(ACME).0.unwrap();
    assert_eq!(town.of(ACME, |f| f.fails), 0);
    town.is_settled(ACME, "one end");
}

/// It ended once, runs since and does not answer: what is told is that, and not an end that
/// has passed.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_came_up_and_does_not_answer_is_not_told_as_ended() {
    let mut town = Town::new();
    town.serves = Duration::from_secs(4);
    town.of(ACME, |f| (f.fails, f.starts_deaf) = (1, true));
    let why = town.turned_on(ACME).0.unwrap_err();
    assert!(why.contains("runs, and its port does not answer"), "{why}");
    assert!(
        why.contains("systemctl --user restart tehas-read.service") && !why.contains("df -h"),
        "{why}"
    );
}

/// A factory that writes a whole read key into its own words has it shown nowhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_key_in_a_factorys_own_words_is_not_shown() {
    let secret = "Zk3vQ9sLx1TfYb7RrWm2HdUe8KcNq5JpAo4GiVtBzXy";
    let words = format!("the key tehasr_0a1b2c3d_{secret} is refused");
    type Says = fn(&mut super::town::Factory, String);
    let says: [Says; 2] = [
        |f, words| (f.ends_with, f.reasons) = (Some(1), vec![words]),
        |f, words| f.api = Some(words.leak()),
    ];
    for says in says {
        let town = Town::new();
        town.of(ACME, |f| says(f, words.clone()));
        let (done, said, asked) = town.turned_on(ACME);
        let why = done.unwrap_err();
        assert!(why.contains("[hidden]"), "{why}");
        let all = [&[why][..], &said, &asked].concat();
        assert!(
            !all.iter().any(|line| line.contains(&secret[..8])),
            "{all:?}"
        );
    }

    // What a program in its machine says, which the step quotes.
    let town = Town::new();
    town.machines.guest(move |_, run, _, _| {
        let is_start = run.cmd.args().iter().any(|a| a == "enable");
        is_start.then(|| provision::Ran {
            said: words.clone(),
            ..super::leaving::ended(7, String::new())
        })
    });
    let why = town.turned_on(ACME).0.unwrap_err();
    assert!(why.contains("the machine said"), "{why}");
    assert!(
        why.contains("[hidden]") && !why.contains(&secret[..8]),
        "{why}"
    );
}

/// The question that is asked of a factory's settings, put to files of the test's own: a
/// switch is on by either of the words that the factory takes, and by no other line.
#[tokio::test(flavor = "multi_thread")]
async fn the_read_server_is_switched_on_by_each_word_for_on() {
    let town = Town::new();
    assert_eq!(town.turned_on(ACME).0, Ok(()));
    let asked = town
        .machines
        .calls()
        .into_iter()
        .find_map(|call| match call {
            provision::Call::Exec(_, run, _) if run.cmd.program() == "grep" => Some(run),
            _ => None,
        });
    let mut args = asked.unwrap().cmd.args().to_vec();
    let dir = TestDir::new("industry-read-switch");
    let file = dir.join("env");
    *args.last_mut().unwrap() = file.display().to_string();
    for (line, is_on) in [
        ("TEHAS_READ_SERVER=on", true),
        ("TEHAS_READ_SERVER=1", true),
        ("TEHAS_READ_SERVER=off", false),
        ("TEHAS_READ_SERVER=0", false),
        ("TEHAS_READ_SERVER=10", false),
        ("#TEHAS_READ_SERVER=on", false),
        ("", false),
    ] {
        fs::write(&file, format!("TEHAS_REPO=a/b\n{line}\n")).unwrap();
        let ran = std::process::Command::new("grep").args(&args).status();
        assert_eq!(ran.unwrap().success(), is_on, "{line}");
    }
}
