//! `industry read learn`, `keys`, `first` and `confirm`.

use chrono::TimeDelta;

use super::passing::{age, compared};
use super::town::{ACME, BETA, Done, ON, Pair, Town};
use super::*;
use crate::read::moved_back;
use crate::read::words::NEXT;

pub(super) fn learn(
    town: &Town,
    cut: usize,
    answers: Option<&[bool]>,
    yes: Option<&str>,
) -> Option<Done> {
    town.does(cut, answers, async |c, ask, said| {
        c.learn(ACME, yes, ask, &mut |l: &str| said.push(l.to_owned()))
            .await
    })
}

pub(super) fn keys(town: &Town, cut: usize) -> Option<Done> {
    town.does(cut, None, async |c, _, said| {
        c.renew(ACME, &mut |l: &str| said.push(l.to_owned())).await
    })
}

pub(super) fn confirm(town: &Town, answers: Option<&[bool]>) -> Done {
    let done = town.does(0, answers, async |c, ask, said| {
        c.confirm(ask, &mut |l: &str| said.push(l.to_owned())).await
    });
    done.unwrap()
}

fn again(town: &Town, answers: Option<&[bool]>) -> Done {
    let done = town.does(0, answers, async |c, ask, said| {
        c.first(ACME, ask, &mut |l: &str| said.push(l.to_owned()))
            .await
    });
    done.unwrap()
}

/// A town whose first factory is read over HTTPS.
fn on() -> Town {
    let town = Town::new();
    assert_eq!(town.turned_on(ACME).0, Ok(()));
    town
}

/// The factory has another certificate and no key any more, as after its private key
/// was lost. Gives the pin.
fn another(town: &Town) -> String {
    town.of(ACME, |f| {
        f.keys.clear();
        f.served = Some(Pair::make());
        f.served.as_ref().unwrap().pin.clone()
    })
}

const KEYS: &str = "sudo industry read keys acme-web";

/// The old pin, the new one and its dates are shown, and only a yes to it changes the
/// record. What follows is always the word to renew the keys.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_certificate_is_learned_by_a_yes_and_leads_to_the_keys() {
    let town = on();
    let (done, said, asked) = learn(&town, 0, Some(&[]), None).unwrap();
    assert_eq!((done, asked.len()), (Ok(()), 0));
    assert!(
        said[0].contains("no other") && said[0].contains(KEYS),
        "{said:?}"
    );

    let old = town.of(ACME, |f| f.served.as_ref().unwrap().pin.clone());
    let record = fs::read(town.l.read_records().join("acme-web/record.json")).unwrap();
    let new = another(&town);
    for (answers, yes, wrong) in [
        (Some(&[false][..]), None, "the answer was not yes"),
        (None, None, "with --yes"),
        (None, Some(old.as_str()), "--yes names the pin"),
    ] {
        let (done, said, _) = learn(&town, 0, answers, yes).unwrap();
        let why = done.unwrap_err();
        assert!(
            why.contains(wrong) && why.contains("nothing was changed"),
            "{why}"
        );
        let shown = said.join("\n");
        assert!(shown.contains(&old) && shown.contains(&new), "{shown}");
        let now = fs::read(town.l.read_records().join("acme-web/record.json")).unwrap();
        assert_eq!(now, record, "{wrong}");
    }

    // Its keys went at the factory, so the read after the yes is refused.
    let (done, ..) = learn(&town, 0, Some(&[true]), None).unwrap();
    let why = done.unwrap_err();
    assert!(
        why.contains("The readers of acme-web are stopped until"),
        "{why}"
    );
    assert!(why.ends_with(&format!("{NEXT}{KEYS}")), "{why}");
    let Ok(Road::Https(stopped)) = road(&town.l, ACME) else {
        panic!("not HTTPS");
    };
    assert!(stopped.pin.is_none() && stopped.waiting.is_some());
    let (done, said, _) = keys(&town, 0).unwrap();
    assert_eq!(done, Ok(()), "{said:?}");
    town.is_settled(ACME, "learned, then its keys");
}

/// With the keys still good the readers read at once, and with somebody else at the
/// port they stay stopped. The word on the keys follows in each case.
#[tokio::test(flavor = "multi_thread")]
async fn after_learn_the_word_is_always_the_keys() {
    let town = on();
    town.of(ACME, |f| f.served = Some(Pair::make()));
    let (done, said, _) = learn(&town, 0, Some(&[true]), None).unwrap();
    assert_eq!(done, Ok(()));
    assert!(
        said.last().unwrap().ends_with(&format!("{NEXT}{KEYS}")),
        "{said:?}"
    );
    town.is_settled(ACME, "learned");

    let town = on();
    town.of(ACME, |f| {
        f.shows = f.served.clone();
        f.served = Some(Pair::make());
    });
    let why = learn(&town, 0, Some(&[true]), None).unwrap().0.unwrap_err();
    assert!(why.contains("are stopped until"), "{why}");
    let (_, step) = why.split_once(NEXT).unwrap();
    assert!(step.starts_with("find out who answers"), "{why}");
    assert!(step.ends_with(&format!(", then {KEYS}")), "{why}");
    let why = keys(&town, 0).unwrap().0.unwrap_err();
    assert!(why.lines().all(|l| l.contains(NEXT)), "{why}");
}

/// Ended at any step of `learn` or of `keys`, the two again end it, and nobody is
/// read by MCP in between.
#[tokio::test(flavor = "multi_thread")]
async fn a_cut_learn_and_cut_keys_are_ended_by_the_same_commands() {
    let (mut learns, mut renews) = (0, 0);
    for at in 1.. {
        let town = on();
        another(&town);
        let whole = learn(&town, at, Some(&[true]), None).is_some();
        assert!(
            matches!(road(&town.l, ACME), Ok(Road::Https(_))),
            "cut at {at}"
        );
        // Where the record has the pin already there is nothing to ask.
        let _ = learn(&town, 0, Some(&[true]), None);
        assert_eq!(keys(&town, 0).unwrap().0, Ok(()), "cut at {at}");
        town.is_settled(ACME, &format!("learn cut at {at}"));
        if whole {
            break;
        }
        learns += 1;
    }
    for at in 1.. {
        let town = on();
        town.of(ACME, |f| f.keys.clear());
        let whole = keys(&town, at).is_some();
        assert!(
            matches!(road(&town.l, ACME), Ok(Road::Https(_))),
            "cut at {at}"
        );
        assert_eq!(keys(&town, 0).unwrap().0, Ok(()), "cut at {at}");
        town.is_settled(ACME, &format!("keys cut at {at}"));
        if whole {
            break;
        }
        renews += 1;
    }
    assert!(learns >= 5 && renews > 20, "{learns} {renews}");
}

/// Two factories stood. Each is named with since when and for how long, each is asked
/// for by itself, and a yes to one confirms and starts that one alone.
#[tokio::test(flavor = "multi_thread")]
async fn each_factory_that_stood_is_asked_for_by_itself() {
    let town = on();
    assert_eq!(town.turned_on(BETA).0, Ok(()));
    let since = now() - TimeDelta::minutes(185);
    let stood = |name| {
        town.of(name, |f| {
            f.stop();
            (f.word, f.written) = ("old", Some(since));
        });
    };
    stood(ACME);
    stood(BETA);
    let confirms = |name| {
        town.of(name, |f| {
            f.ran.iter().filter(|l| *l == "read confirm").count()
        })
    };

    // Nobody can answer: each is named, and nothing is confirmed.
    let (done, said, _) = confirm(&town, None);
    let why = done.unwrap_err();
    assert_eq!(why.lines().count(), 2, "{why}");
    assert!(
        why.contains("run it at a terminal") && !why.contains("--yes"),
        "{why}"
    );
    let time = since.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    for name in [ACME, BETA] {
        let line = said
            .iter()
            .find(|l| l.starts_with(&format!("factory {name}: ")));
        let line = line.unwrap();
        assert!(
            line.contains(&time) && line.contains("3 hours and 5 minutes"),
            "{line}"
        );
        assert_eq!(confirms(name), 0);
    }

    let (done, _, asked) = confirm(&town, Some(&[true, false]));
    let why = done.unwrap_err();
    assert!(
        asked[0].contains("acme-web only") && asked[1].contains("beta only"),
        "{asked:?}"
    );
    assert_eq!((confirms(ACME), confirms(BETA)), (1, 0));
    assert!(
        why.starts_with("factory beta: nothing was confirmed"),
        "{why}"
    );
    assert!(why.contains("restored, copied or brought back"), "{why}");
    assert!(
        why.contains("read-key remove --all") && why.contains("read learn beta"),
        "{why}"
    );
    assert!(town.of(ACME, |f| f.runs.is_some()) && town.of(BETA, |f| f.runs.is_none()));
    town.is_settled(ACME, "confirmed");

    // The one that is well is not asked for again.
    let (done, _, asked) = confirm(&town, Some(&[true]));
    assert_eq!((done, asked.len()), (Ok(()), 1));
    let (done, said, asked) = confirm(&town, Some(&[]));
    assert_eq!((done, asked.len()), (Ok(()), 0));
    assert!(said[0].contains("no factory's read port waits"), "{said:?}");
}

/// A server that is off while nothing keeps its port shut is started by a yes and
/// confirmed by nobody. A clock that is not set is no question for a person, and a
/// factory that is read by MCP and never had a server is not named.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_only_off_is_started_and_not_confirmed() {
    let town = on();
    town.of(ACME, |f| f.stop());
    // Whether it is an old state comes before the start, and a no to either changes nothing.
    let steps = town.log().len();
    for (answers, next) in [
        (&[false][..], Some("read-key remove --all")),
        (&[true, false][..], None),
    ] {
        let (done, _, asked) = confirm(&town, Some(answers));
        let why = done.unwrap_err();
        assert!(why.contains("nothing was started"), "{why}");
        assert!(next.is_none_or(|next| why.contains(next)), "{why}");
        assert!(asked[0].contains("never restored, copied"), "{asked:?}");
        assert!(town.of(ACME, |f| f.runs.is_none()));
    }
    assert!(!town.log()[steps..].iter().any(|l| l.contains(ON)));
    let (done, said, asked) = confirm(&town, Some(&[true, true]));
    assert_eq!(done, Ok(()), "{said:?}");
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[1], "start the read server of acme-web?");
    assert!(town.of(ACME, |f| f.runs.is_some()));
    assert!(!town.log().iter().any(|l| l.ends_with("tehas read confirm")));
    assert!(!said.iter().any(|l| l.contains(BETA)), "{said:?}");

    town.of(ACME, |f| f.word = "clock");
    let (done, _, asked) = confirm(&town, Some(&[]));
    let why = done.unwrap_err();
    assert!(asked.is_empty() && why.contains("set the clock"), "{why}");
}

/// Reading that a person switched off at the factory is told as that before any question,
/// and a yes would not start it: its unit stays as it is, whether the port could open or its
/// state is an old one. Switched on again, the same command asks and starts it.
#[tokio::test(flavor = "multi_thread")]
async fn what_is_switched_off_is_told_before_a_question_and_not_started() {
    for word in ["good", "old"] {
        let town = on();
        town.of(ACME, |f| {
            f.stop();
            (f.is_set, f.word) = (false, word);
        });
        let steps = town.log().len();
        let (done, said, asked) = confirm(&town, Some(&[true, true]));
        let why = done.unwrap_err();
        assert!(
            why.contains("do not have TEHAS_READ_SERVER=on, so nothing was started")
                && why.contains("switched off on purpose, leave it so"),
            "{word}: {why}"
        );
        assert!(asked.is_empty(), "{word}: {asked:?}, {said:?}");
        let log = town.log();
        assert!(
            !log[steps..]
                .iter()
                .any(|l| l.contains(ON) || l.ends_with("tehas read confirm")),
            "{word}: {:#?}",
            &log[steps..]
        );
        assert!(town.of(ACME, |f| f.runs.is_none() && f.word == word));

        town.of(ACME, |f| f.is_set = true);
        assert_eq!(confirm(&town, Some(&[true, true])).0, Ok(()), "{word}");
        assert!(town.of(ACME, |f| f.runs.is_some()), "{word}");
    }
}

/// Settings that cannot be read are not taken for ones that switch reading off: a person is
/// asked as ever, and a yes starts the server.
#[tokio::test(flavor = "multi_thread")]
async fn settings_that_cannot_be_read_are_not_taken_for_switched_off() {
    let town = on();
    town.of(ACME, |f| {
        f.stop();
        f.hides_settings = true;
    });
    let (done, said, asked) = confirm(&town, Some(&[true, true]));
    assert_eq!((done, asked.len()), (Ok(()), 2), "{said:?}");
    assert!(town.of(ACME, |f| f.runs.is_some()));
}

/// A server that a yes started is read by the same command. What a person mends fails it
/// however well the read went, and so does what passes by itself where nothing was read.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_hides_nothing_that_the_read_after_it_found() {
    for (exits, is_read, words) in [
        (
            ("read-key list", Some(64)),
            true,
            "its release does not know it",
        ),
        (("read-cert show", Some(255)), false, "ended with 255"),
    ] {
        let town = on();
        age(&town, ACME, 1);
        town.of(ACME, |f| f.stop());
        let done = town.does(0, Some(&[]), async |c, _, said| {
            let mut yes = |question: &str| {
                if question.starts_with("start the read server") {
                    town.of(ACME, |f| f.exits = vec![exits]);
                }
                true
            };
            c.confirm(Some(&mut yes), &mut |l: &str| said.push(l.to_owned()))
                .await
        });
        let (done, said, _) = done.unwrap();
        let why = done.expect_err(words);
        assert!(why.contains(words), "{why}");
        let is_new = now() - compared(&town, ACME) < TimeDelta::minutes(1);
        assert_eq!(is_new, is_read, "{words}");
        assert!(!said.iter().any(|l| l.contains("it was read")), "{said:?}");
    }
}

/// A certificate that waits beside one that serves, and beside keys that work, is a
/// renewal under way: it stops no confirm and no start.
#[tokio::test(flavor = "multi_thread")]
async fn a_renewal_under_way_hinders_nobody() {
    for word in ["old", "good"] {
        let town = on();
        town.of(ACME, |f| {
            f.stop();
            f.comes_to("cert-waits");
            f.word = word;
            assert!(f.next.is_some());
        });
        let (done, said, _) = confirm(&town, Some(&[true, true]));
        assert_eq!(done, Ok(()), "{word}: {said:?}");
        assert!(town.of(ACME, |f| f.runs.is_some()), "{word}");
    }
}

/// The stand-in's port is its own while its server is off: nobody takes it before the next
/// start, however often it goes off.
#[tokio::test(flavor = "multi_thread")]
async fn a_port_that_is_shut_is_taken_by_nobody() {
    let town = on();
    let at = town.at[ACME];
    for _ in 0..3 {
        town.of(ACME, |f| {
            f.stop();
            f.stop();
        });
        assert!(std::net::TcpStream::connect(at).is_err());
        assert!(std::net::TcpListener::bind(at).is_err());
        assert_eq!(confirm(&town, Some(&[true, true])).0, Ok(()));
        assert!(std::net::TcpStream::connect(at).is_ok());
    }
}

/// A factory that a cut `read on` left for more than an hour is read by MCP. The
/// confirm opens it, and names the command that goes on.
#[tokio::test(flavor = "multi_thread")]
async fn a_factory_that_stood_before_its_first_yes_is_confirmed_too() {
    let town = Town::new();
    town.of(ACME, |f| {
        f.served = Some(Pair::make());
        (f.word, f.written) = ("missing", None);
    });
    let (done, said, _) = confirm(&town, Some(&[true]));
    assert_eq!(done, Ok(()), "{said:?}");
    assert!(
        said[0].contains("since when its read server stood is not known"),
        "{said:?}"
    );
    assert!(
        said.last()
            .unwrap()
            .ends_with("Next: sudo industry read on acme-web"),
        "{said:?}"
    );
    assert_eq!(road(&town.l, ACME), Ok(Road::Mcp));
    assert_eq!(town.turned_on(ACME).0, Ok(()));
}

/// A lost record is written anew by a person's yes, and says MCP. Nothing else is.
#[tokio::test(flavor = "multi_thread")]
async fn a_lost_record_is_written_anew_by_a_yes_alone() {
    let town = on();
    let file = town.l.read_records().join("acme-web/record.json");
    let whole = fs::read(&file).unwrap();
    let (done, said, asked) = again(&town, Some(&[]));
    assert_eq!((done, asked.len()), (Ok(()), 0));
    assert!(
        said[0].contains("a sound record") && said[0].contains("HTTPS"),
        "{said:?}"
    );
    assert_eq!(fs::read(&file).unwrap(), whole);

    fs::write(&file, "{").unwrap();
    let why = again(&town, Some(&[])).0.unwrap_err();
    assert!(
        why.contains(&format!("{NEXT}move {}", file.display())),
        "{why}"
    );
    assert_eq!(fs::read(&file).unwrap(), b"{");

    fs::remove_file(&file).unwrap();
    for answers in [None, Some(&[false][..])] {
        assert!(
            again(&town, answers)
                .0
                .unwrap_err()
                .contains("nothing was changed")
        );
        assert_eq!(road(&town.l, ACME), Err(RecordError::Missing));
    }
    let (done, said, _) = again(&town, Some(&[true]));
    assert_eq!(done, Ok(()));
    assert!(said[0].contains("a record that says MCP"), "{said:?}");
    // The keys that the lost record named are told, and what the read server does.
    let [.., goes_on, keys] = said.as_slice() else {
        panic!("{said:?}");
    };
    assert!(
        goes_on.contains("goes on. To stop it") && goes_on.contains("tehas-read.service"),
        "{goes_on}"
    );
    assert!(keys.contains("may be good there still"), "{keys}");
    assert_eq!(
        (road(&town.l, ACME), list(&town.l)),
        (Ok(Road::Mcp), String::new())
    );
    // The way to HTTPS clears the keys of before.
    assert_eq!(town.turned_on(ACME).0, Ok(()));
    town.is_settled(ACME, "on again");
}

/// A factory has moved to a release without the interface, and its record cannot be
/// held: the folder of the records is lost, or open to others. The step that the move
/// names is taken, and then the same command ends well.
#[tokio::test(flavor = "multi_thread")]
async fn the_step_that_a_move_names_mends_it() {
    for is_lost in [true, false] {
        let town = on();
        let records = town.l.read_records();
        town.of(ACME, |f| f.features = Some("status"));
        match is_lost {
            true => fs::remove_dir_all(&records).unwrap(),
            false => fs::set_permissions(&records, fs::Permissions::from_mode(0o777)).unwrap(),
        }
        let back = || moved_back(&town.l, &town.machines, None, &town, ACME);
        for _ in 0..2 {
            let why = back().await.unwrap_err();
            let step = why.split_once(NEXT).expect(&why).1;
            assert!(town.files().is_empty(), "{:?}", town.files());
            match is_lost {
                true => assert_eq!(step, "sudo industry read first acme-web"),
                false => assert!(
                    step.starts_with(&format!("make {} and ", records.display()))
                        && step.ends_with("then the same command again"),
                    "{step}"
                ),
            }
        }
        match is_lost {
            true => assert_eq!(again(&town, Some(&[true])).0, Ok(())),
            false => fs::set_permissions(&records, fs::Permissions::from_mode(0o755)).unwrap(),
        }
        let done = back().await;
        assert!(done.is_ok(), "the step mends nothing: {done:?}");
        assert_eq!(road(&town.l, ACME), Ok(Road::Mcp));
        assert_eq!(list(&town.l), "");
    }
}

/// Others can write in the folder of one factory. The step keeps the record, and with it
/// taken the same command ends well; so does it where the record is gone.
#[tokio::test(flavor = "multi_thread")]
async fn the_step_for_an_open_folder_loses_no_record() {
    let town = on();
    let folder = town.l.read_records().join(ACME);
    let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    let is_named = |why: &str| {
        let (_, step) = why.split_once(NEXT).expect(why);
        let names = step.starts_with("make ") && step.contains(folder.to_str().unwrap());
        assert!(names && !step.contains("record.json"), "{why}");
        assert!(step.ends_with("then the same command again"), "{why}");
    };
    mode(0o777);
    is_named(&keys(&town, 0).unwrap().0.unwrap_err());
    mode(0o755);
    assert_eq!(keys(&town, 0).unwrap().0, Ok(()));
    town.is_settled(ACME, "the folder is closed again");

    fs::remove_file(folder.join("record.json")).unwrap();
    mode(0o777);
    is_named(&again(&town, Some(&[true])).0.unwrap_err());
    mode(0o755);
    assert_eq!(again(&town, Some(&[true])).0, Ok(()));
    assert_eq!(road(&town.l, ACME), Ok(Road::Mcp));

    // The record itself is open, in a sound folder: it is moved away.
    let record = folder.join("record.json");
    fs::set_permissions(&record, fs::Permissions::from_mode(0o666)).unwrap();
    let why = again(&town, Some(&[])).0.unwrap_err();
    assert!(
        why.contains(&format!("{NEXT}move {}", record.display())),
        "{why}"
    );
}

/// The start of one factory's read server is that factory's own systemctl, which can
/// hang. A confirm that has others to ask for waits for it for minutes and not longer.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_hangs_is_left_in_minutes() {
    let town = on();
    let starts = town
        .machines
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            provision::Call::Exec(_, run, _) if run.cmd.args().join(" ") == ON => {
                let provision::Bound::Within(within) = run.within;
                Some(within)
            }
            _ => None,
        });
    let starts: Vec<Duration> = starts.collect();
    assert!(!starts.is_empty());
    let most = Duration::from_secs(5 * 60);
    assert!(starts.iter().all(|within| *within <= most), "{starts:?}");
}

/// Where the names of those with a record were lost, all of the settings count as
/// such: a second factory's lost record is not made anew by the first one's yes.
#[tokio::test(flavor = "multi_thread")]
async fn lost_names_come_back_and_hide_no_lost_record() {
    let town = on();
    fs::remove_file(town.l.read_known()).unwrap();
    fs::remove_file(town.l.read_records().join("beta/record.json")).unwrap();
    let record = fs::read(town.l.read_records().join("acme-web/record.json")).unwrap();
    let (done, said, asked) = again(&town, Some(&[true]));
    assert_eq!((done, asked.len()), (Ok(()), 1), "{said:?}");
    assert!(said[0].contains("read-known was lost"), "{said:?}");
    assert_eq!(
        fs::read_to_string(town.l.read_known()).unwrap(),
        "acme-web\nbeta\n"
    );
    assert_eq!(
        fs::read(town.l.read_records().join("acme-web/record.json")).unwrap(),
        record
    );
    assert_eq!(first(&town.l, &[ACME, BETA]), Vec::<String>::new());
    assert_eq!(road(&town.l, BETA), Err(RecordError::Missing));

    fs::write(town.l.read_known(), "acme-web\nbe").unwrap();
    let why = again(&town, Some(&[])).0.unwrap_err();
    assert!(why.contains("damaged") && why.contains(NEXT), "{why}");
}

/// The unit is not started where the state may be old, whatever command it is.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_starts_a_server_whose_state_may_be_old() {
    let town = on();
    town.of(ACME, |f| {
        f.stop();
        (f.word, f.written) = ("old", Some(now() - TimeDelta::hours(5)));
    });
    let starts = || town.log().iter().filter(|l| l.contains(ON)).count();
    let before = starts();
    let _ = keys(&town, 0);
    let _ = learn(&town, 0, Some(&[true]), None);
    let _ = town.turned_on(ACME);
    let _ = confirm(&town, Some(&[false]));
    assert_eq!(starts(), before);
    assert!(!town.log().iter().any(|l| l.ends_with("tehas read confirm")));
}

/// Another command has the record while a person writes the first one. No pass writes one,
/// so the line sends nobody to wait for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_first_record_that_is_held_is_asked_for_again() {
    let town = Town::new();
    let records = town.l.read_records();
    fs::remove_file(records.join(ACME).join("record.json")).unwrap();
    let held = Writing::take_now(&records, ACME).unwrap();
    let why = again(&town, Some(&[true])).0.unwrap_err();
    let next = "the same command again in some minutes";
    assert!(why.ends_with(&format!("{NEXT}{next}")), "{why}");
    drop(held);
    assert_eq!(again(&town, Some(&[true])).0, Ok(()));
}
