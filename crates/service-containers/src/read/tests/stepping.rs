//! Each step that a line names is taken, and it ends well: a person who goes by the
//! lines alone comes to reads that are good, and is sent round in no circle.

use super::asking::{confirm, keys, learn};
use super::passing::{both, passed, told};
use factory_read::Record;
use testing::READ_STATES;

use super::town::{ACME, BETA, Deaf, OTHERS, Pair, Town};
use crate::read::words::NEXT;

/// The ways to begin a command in a step, as it is typed, and a deed that no command does.
const TYPED: [&str; 16] = [
    "tehas read-key remove --all",
    "tehas read-key remove with the id of each",
    "sudo industry upgrade, to a release that knows what the factory says",
    "tehas read-cert make",
    "tehas read-cert switch --to ",
    "sudo industry read confirm",
    "sudo industry read learn acme-web",
    "sudo industry read keys acme-web",
    "sudo industry read on acme-web",
    "sudo industry factory start acme-web",
    "sudo industry factory create acme-web",
    "systemctl --user restart tehas-read.service",
    "set the clock of acme-web's machine",
    "df -h, as its disk may be full",
    "the setting or the home that is not there; put that right",
    "none now, the next hourly pass looks again",
];

/// Commands of a step that show something and change nothing, or that stand beside one of
/// [`TYPED`] which does the same here.
const LOOKS: [&str; 5] = [
    "tehas read-cert show",
    "tehas read-key list",
    "sudo industry factory drain acme-web",
    "sudo industry factory undrain acme-web",
    "tehas-read",
];

/// Types each command of `step` in its order, with a yes to each question, as far as the
/// first that fails, and gives what that said.
fn takes(town: &Town, step: &str) -> Vec<String> {
    // Whoever meets such a line here meets what lasts, and the same command again does not
    // help.
    let step = step
        .split_once("Where it lasts, ")
        .map_or(step, |(_, lasting)| lasting);
    let mut all: Vec<(usize, &str)> = Vec::new();
    for one in TYPED {
        all.extend(step.match_indices(one));
    }
    all.sort_unstable();
    assert!(!all.is_empty(), "nothing to type: {step}");
    // No command is passed over that this does not know: whoever reads the step types it.
    for start in ["tehas ", "sudo ", "systemctl "] {
        for (at, _) in step.match_indices(start) {
            let is_whole = at == 0 || step[..at].ends_with([' ', '(']);
            let is_known = all
                .iter()
                .any(|(from, one)| (*from..from + one.len()).contains(&at));
            let is_a_look = LOOKS.iter().any(|look| step[at..].starts_with(look));
            assert!(
                !is_whole || is_known || is_a_look,
                "not known here: {}",
                &step[at..]
            );
        }
    }
    let yes = Some(&[true, true, true][..]);
    for (at, one) in all {
        let rest = &step[at + one.len()..];
        let done = match one {
            "tehas read-key remove --all" => {
                assert!(rest.starts_with(", and run it again until it ends with 0"));
                assert_eq!(town.types(ACME, one), 0);
                Ok(())
            }
            "tehas read-key remove with the id of each" => {
                let ids = town.of(ACME, |f| {
                    let ids: Vec<_> = f.log_only.iter().map(|(id, _)| id.clone()).collect();
                    // Where a test names no key of the log, none is left there.
                    f.unlisted = f.unlisted.filter(|_| !ids.is_empty());
                    ids
                });
                for id in ids {
                    assert_eq!(town.types(ACME, &format!("tehas read-key remove {id}")), 0);
                }
                Ok(())
            }
            // A release that knows the word says the way out of it.
            "sudo industry upgrade, to a release that knows what the factory says" => {
                town.of(ACME, |f| (f.unlisted, f.ends_with) = (None, None));
                Ok(())
            }
            "tehas read-cert make" => {
                let is_anew = rest.starts_with(" --replace");
                let line = if is_anew {
                    "tehas read-cert make --replace"
                } else {
                    one
                };
                if town.types(ACME, line) == 0 {
                    continue;
                }
                // What is wrong then is all that a person puts right, by the same line.
                let only = "Where read-cert make ends with 1, put only that right: its disk is \
                            full, or its user has no rights in the read interface's folder";
                assert!(rest.contains(only), "{step}");
                town.of(ACME, |f| {
                    assert!(f.is_full || f.is_refused, "{step}");
                    (f.is_full, f.is_refused) = (false, false);
                });
                return Vec::new();
            }
            "tehas read-cert switch --to " => {
                let next = town.of(ACME, |f| f.next.as_ref().unwrap().pin.clone());
                assert!(rest.starts_with(&next) || rest.starts_with("with the pin"));
                assert_eq!(town.types(ACME, &format!("{one}{next}")), 0);
                Ok(())
            }
            "sudo industry read confirm" => confirm(town, yes).0,
            "sudo industry read learn acme-web" => learn(town, 0, yes, None).unwrap().0,
            "sudo industry read keys acme-web" => keys(town, 0).unwrap().0,
            "sudo industry read on acme-web" => town.turned_on(ACME).0,
            "sudo industry factory create acme-web" => {
                town.of(ACME, |f| f.is_set = true);
                Ok(())
            }
            "systemctl --user restart tehas-read.service" => {
                town.restarts(ACME);
                Ok(())
            }
            "set the clock of acme-web's machine" => {
                town.of(ACME, |f| {
                    assert_eq!(std::mem::replace(&mut f.word, "good"), "clock")
                });
                Ok(())
            }
            // The step names other things too, of which each is looked at.
            "df -h, as its disk may be full" => {
                town.of(ACME, |f| (f.is_full, f.is_still_open) = (false, false));
                Ok(())
            }
            "the setting or the home that is not there; put that right" => {
                town.of(ACME, |f| {
                    assert!(std::mem::take(&mut f.is_homeless), "{step}")
                });
                Ok(())
            }
            "none now, the next hourly pass looks again" => {
                if Record::has_first_step(&town.l.read_records(), ACME) {
                    town.an_hour_later(ACME);
                }
                Ok(())
            }
            _ => {
                town.of(ACME, |f| f.features = Some("status,read-interface"));
                Ok(())
            }
        };
        if let Err(why) = done {
            return vec![why];
        }
    }
    Vec::new()
}

/// Goes by the first line of `lines` that has a step, and by what comes of it, until
/// the pass finds nothing. Gives the steps.
fn goes_on(town: &Town, lines: Vec<String>, when: &str) -> Vec<String> {
    let (mut lines, mut steps) = (lines, Vec::<String>::new());
    while let Some(line) = lines.first() {
        let step = line.split_once(NEXT).expect(line).1.to_owned();
        let step = step.lines().next().unwrap().to_owned();
        assert!(!steps.contains(&step), "{when}: a circle: {steps:#?}");
        steps.push(step.clone());
        assert!(steps.len() < 7, "{when}: {steps:#?}");
        lines = takes(town, &step);
        if lines.is_empty() {
            let done = passed(town);
            lines = [done.wrong, done.waits].concat();
            lines.retain(|line| !line.contains("Next: none is needed"));
        }
    }
    town.is_settled(ACME, when);
    let left = told(town).0;
    assert!(
        left.iter()
            .all(|line| line.contains("Next: none is needed")),
        "{when}: {left:?}"
    );
    steps
}

type Harm = fn(&Town);

const YES: Option<&[bool]> = Some(&[true, true, true]);
/// How each line on a store of keys that is closed, lost or broken begins its step.
const ONE_ORDER: &str = "as the factory's user in its machine: tehas read-key remove --all, and \
                         run it again until it ends with 0; then ";

/// What a confirm is refused for, or a start ends of, and which no yes mends.
const HINDERS: [(&str, Harm); 6] = [
    ("closed", |t| {
        t.of(ACME, |f| f.closed = true);
    }),
    ("a lost store", |t| {
        t.of(ACME, |f| {
            f.keys.clear();
            f.unlisted = Some("list-lost");
        });
    }),
    ("a short store", |t| {
        t.of(ACME, |f| f.unlisted = Some("list-short"));
    }),
    ("a certificate waits and there is no key", |t| {
        t.of(ACME, |f| {
            f.keys.clear();
            f.next = Some(Pair::make());
        });
    }),
    ("a certificate waits and there is no other", |t| {
        t.of(ACME, |f| {
            f.next = f.served.take();
        });
    }),
    ("a broken certificate", |t| {
        t.of(ACME, |f| f.is_broken = true);
    }),
];

/// Whose server ended, for an hour or longer, and one more thing is wrong that a start or
/// a confirm goes by. No yes is asked for before it, and each line's step ends well.
#[tokio::test(flavor = "multi_thread")]
async fn a_confirm_that_is_refused_names_what_mends_it() {
    for (when, harm) in HINDERS {
        for word in ["good", "old"] {
            let town = both();
            town.of(ACME, |f| {
                f.stop();
                f.word = word;
            });
            harm(&town);
            // By the factory's sources these two hinder a confirm alone: its server
            // starts with a list that is short, and serves the certificate that it has.
            let starts = ["a short store", "a certificate waits and there is no key"];
            let when = match word == "good" && starts.contains(&when) {
                true => continue,
                false => format!("{when}, {word}"),
            };
            let (done, _, asked) = confirm(&town, Some(&[true, true]));
            let why = done.unwrap_err();
            assert_eq!(asked, Vec::<String>::new(), "{when}: {why}");
            assert!(!why.contains("factory start"), "{when}: {why}");
            assert!(
                why.contains("as the factory's user in its machine"),
                "{when}: {why}"
            );
            assert!(!town.of(ACME, |f| f.ran.contains(&"read confirm".to_owned())));
            goes_on(&town, vec![why], &when);
            assert!(town.of(BETA, |f| f.runs.is_some()));
        }
    }
}

/// The factory's words for its store of keys, and the state of its certificates.
const STORES: [(&str, Harm); 8] = [
    ("whole", |_| {}),
    ("closed", |t| t.of(ACME, |f| f.closed = true)),
    ("closed and empty", |t| {
        t.of(ACME, |f| {
            f.keys.clear();
            f.closed = true;
        });
    }),
    ("lost", |t| {
        t.of(ACME, |f| {
            f.keys.clear();
            f.unlisted = Some("list-lost");
        });
    }),
    ("short", |t| t.of(ACME, |f| f.unlisted = Some("list-short"))),
    ("a later word", |t| {
        t.of(ACME, |f| f.unlisted = Some("list-odd"));
    }),
    ("a later word, and it ends", |t| {
        t.of(ACME, |f| {
            (f.unlisted, f.ends_with) = (Some("list-odd"), Some(78))
        });
    }),
    ("unreadable", |t| t.of(ACME, |f| f.is_unreadable = true)),
];
const CERTS: [(&str, Harm); 5] = [
    ("served", |_| {}),
    ("broken", |t| t.of(ACME, |f| f.is_broken = true)),
    ("waits alone", |t| t.of(ACME, |f| f.next = f.served.take())),
    ("waits too", |t| {
        t.of(ACME, |f| f.next = Some(Pair::make()));
    }),
    ("none", |t| t.of(ACME, |f| f.served = None)),
];
/// Each word that keeps no port shut for a clock.
const WORDS: [&str; 4] = ["good", "old", "ahead", "missing"];

/// One factory in one of these states, whose server ended by it.
type State = (&'static str, Harm, &'static str, Harm, &'static str);

/// Whether the store is told with the one order of steps.
fn is_shut(store: &str) -> bool {
    ["closed", "closed and empty", "lost", "unreadable"].contains(&store)
}

/// Does `what` for each of `states`, thirty-two at once: most of the time is the wait at
/// a port that is shut.
fn for_each(states: &[State], what: impl Fn(&str, &State) + Sync) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let runtime = tokio::runtime::Handle::current();
    std::thread::scope(|threads| {
        for _ in 0..32 {
            threads.spawn(|| {
                let _on = runtime.enter();
                while let Some(state) = {
                    let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    states.get(n)
                } {
                    let (store, _, certs, _, word) = state;
                    what(
                        &format!("store {store}, certificate {certs}, {word}"),
                        state,
                    );
                }
            });
        }
    });
}

/// Each store at each word, and each certificate at the stores that differ for it.
fn states() -> Vec<State> {
    let mut all = Vec::new();
    for (store, harm) in STORES {
        for (certs, cert) in CERTS {
            for word in WORDS {
                let is_first = certs == "served";
                let differs = ["whole", "lost"].contains(&store) && ["good", "old"].contains(&word);
                if is_first || differs {
                    all.push((store, harm, certs, cert, word));
                }
            }
        }
    }
    all
}

/// A person at one command: the lines that it leaves them with.
type Opens = fn(&Town) -> Vec<String>;

/// The pass and each command of a factory over HTTPS.
const FIRST: [(&str, Opens); 4] = [
    ("pass", |t| {
        let done = passed(t);
        let lines = [done.wrong, done.waits].concat();
        // The doctor leads to a sound end too, though it may begin at the reads.
        let step = |line: &String| line.split_once(NEXT).unwrap().1.to_owned();
        let said = told(t).0;
        assert_eq!(said.len(), lines.len(), "{said:#?} {lines:#?}");
        if lines.iter().any(|line| line.contains("remove --all")) {
            assert_eq!(step(&said[0]), step(&lines[0]));
        }
        lines
    }),
    ("confirm", |t| confirm(t, YES).0.err().into_iter().collect()),
    ("keys", |t| {
        keys(t, 0).unwrap().0.err().into_iter().collect()
    }),
    ("learn", |t| {
        learn(t, 0, YES, None)
            .unwrap()
            .0
            .err()
            .into_iter()
            .collect()
    }),
];

/// From every state of the factory, and from every command that a person may type first,
/// the lines alone lead to reads that are good, in no circle. A store that lets no key be
/// good is told with one order of steps wherever it is told.
#[tokio::test(flavor = "multi_thread")]
async fn every_state_of_a_factory_is_led_out_of_from_every_command() {
    for_each(&states(), |when, (store, harm, certs, cert, word)| {
        for (command, opens) in FIRST {
            // The first command is of weight where the store or the word is.
            if command != "pass" && (*certs != "served" || !["good", "old"].contains(word)) {
                continue;
            }
            let when = format!("{when}, {command}");
            let town = both();
            town.of(ACME, |f| {
                f.stop();
                f.word = word;
            });
            harm(&town);
            cert(&town);
            let mut lines = opens(&town);
            // What another release's word shuts is found by a start alone.
            let is_told = is_shut(store) && command != "learn";
            // A certificate that is broken or gone is found before the keys.
            if is_told && !["broken", "none", "waits alone"].contains(certs) {
                let step = lines[0].split_once(NEXT).unwrap().1;
                assert!(step.starts_with(ONE_ORDER), "{when}: {lines:#?}");
            }
            if lines.is_empty() {
                let done = passed(&town);
                lines = [done.wrong, done.waits].concat();
            }
            lines.retain(|line| !line.contains("Next: none is needed"));
            goes_on(&town, lines, &when);
        }
    });
}

/// The same for a factory that is read by MCP: `read on` and what it names lead there. No
/// command is named that is for one over HTTPS, and no confirm that starts nothing.
#[tokio::test(flavor = "multi_thread")]
async fn every_state_of_a_factory_of_mcp_is_led_out_of() {
    for_each(&states(), |when, (store, harm, _, cert, word)| {
        for command in ["on", "confirm"] {
            let town = Town::new();
            town.of(ACME, |f| {
                f.served = Some(Pair::make());
                f.word = word;
            });
            harm(&town);
            cert(&town);
            let mut lines = Vec::new();
            if command == "confirm" {
                lines.extend(confirm(&town, YES).0.err());
            }
            let mut steps = Vec::new();
            loop {
                let line = match lines.pop() {
                    Some(line) => line,
                    None => match town.turned_on(ACME).0 {
                        Ok(()) => break,
                        Err(why) => why,
                    },
                };
                let step = line.split_once(NEXT).unwrap().1.to_owned();
                for refused in ["read keys", "read learn", "factory start", "hourly pass"] {
                    assert!(!step.contains(refused), "{when}, {command}: {line}");
                }
                // One that does not stand is passed over by a confirm.
                let is_passed_over = *word == "good" && step.contains("industry read confirm");
                assert!(!is_passed_over, "{when}, {command}: {line}");
                assert!(
                    !steps.contains(&step),
                    "{when}, {command}: a circle: {steps:#?} {step}"
                );
                assert!(steps.len() < 6, "{when}, {command}: {steps:#?}");
                if is_shut(store) && steps.is_empty() && step.contains("remove --all") {
                    assert!(step.starts_with(ONE_ORDER), "{when}: {line}");
                }
                lines = takes(&town, &step);
                steps.push(step);
                if lines.is_empty() && super::is_https(&town.l, ACME) {
                    break;
                }
            }
            town.is_settled(ACME, when);
        }
    });
}

/// What waits for the pass is what the pass does: a command that got no answer to what a
/// person asked for names itself, and done again it ends well.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_without_an_answer_is_named_again() {
    // `learn`, before anything was asked.
    let town = both();
    town.of(ACME, |f| {
        f.keys.clear();
        f.served = Some(Pair::make());
        f.exits = vec![("read-cert show", None)];
    });
    let why = learn(&town, 0, Some(&[]), None).unwrap().0.unwrap_err();
    town.of(ACME, |f| f.exits.clear());
    assert!(
        why.contains(&format!("{NEXT}sudo industry read learn acme-web")),
        "{why}"
    );
    goes_on(&town, vec![why], "learn");
    // `confirm`, after the yes, at a factory over HTTPS and at one over MCP.
    for is_https in [true, false] {
        let town = if is_https { both() } else { Town::new() };
        town.of(ACME, |f| {
            f.stop();
            f.served.get_or_insert_with(Pair::make);
            (f.word, f.exits) = ("old", vec![("read confirm", None)]);
        });
        let why = confirm(&town, YES).0.unwrap_err();
        town.of(ACME, |f| f.exits.clear());
        assert!(
            why.ends_with(&format!("{NEXT}sudo industry read confirm")),
            "{why}"
        );
        assert_eq!(confirm(&town, YES).0, Ok(()));
        assert!(town.of(ACME, |f| f.runs.is_some()));
    }
}

/// A server that runs and whose port does not answer: the pass leads to `confirm`, which
/// has nothing to confirm or to start, and says what there is to do.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_runs_and_does_not_answer_is_no_circle() {
    let town = both();
    town.of(ACME, |f| f.goes_deaf(Deaf::Refuses));
    let line = &passed(&town).wrong[0];
    assert!(line.contains("read confirm"), "{line}");
    let (done, _, asked) = confirm(&town, Some(&[]));
    let why = done.unwrap_err();
    assert!(
        asked.is_empty() && why.contains("runs, and its port does not answer"),
        "{why}"
    );
    assert!(
        why.contains("systemctl --user restart tehas-read.service"),
        "{why}"
    );
}

const HOW: [Deaf; 8] = [
    Deaf::Refuses,
    Deaf::Closes,
    Deaf::HangsUp,
    Deaf::IsSilent,
    Deaf::IsHalf,
    Deaf::Declines,
    Deaf::RefusesKeys,
    Deaf::IsOdd,
];
const RESTART: &str = "systemctl --user restart tehas-read.service";

/// A port that ends each connection is a person's to mend: the pass does not end well.
#[tokio::test(flavor = "multi_thread")]
async fn a_port_that_hangs_up_fails_the_pass() {
    for how in [Deaf::Closes, Deaf::HangsUp, Deaf::RefusesKeys] {
        let town = both();
        town.of(ACME, |f| f.goes_deaf(how));
        let done = passed(&town);
        assert_eq!(done.wrong.len(), 1, "{how:?}: {done:?}");
    }
}

/// Its server runs and answers nobody well, in each way that there is: from every command, over
/// HTTPS and over MCP, the lines lead to the restart, which alone mends it, and to good
/// reads after it. No start is taken for one, as the unit is active.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_answers_nobody_is_led_out_of_from_every_command() {
    let runtime = tokio::runtime::Handle::current();
    std::thread::scope(|threads| {
        for how in HOW {
            for (command, opens) in FIRST {
                let runtime = &runtime;
                threads.spawn(move || {
                    let _on = runtime.enter();
                    let when = format!("{how:?}, {command}");
                    let mut town = both();
                    town.step = std::time::Duration::from_millis(500);
                    town.of(ACME, |f| f.goes_deaf(how));
                    let mut lines = opens(&town);
                    if lines.is_empty() {
                        lines = first_of_a_pass(&town);
                    }
                    let steps = goes_on(&town, lines, &when);
                    assert!(
                        steps.last().unwrap().contains(RESTART),
                        "{when}: {steps:#?}"
                    );
                });
            }
            for command in ["on", "confirm"] {
                let runtime = &runtime;
                threads.spawn(move || {
                    let _on = runtime.enter();
                    let when = format!("{how:?}, {command} over MCP");
                    let mut town = Town::new();
                    town.step = std::time::Duration::from_millis(500);
                    town.of(ACME, |f| {
                        (f.served, f.word) = (Some(Pair::make()), "good");
                        f.goes_deaf(how);
                    });
                    if command == "confirm" {
                        let (done, said, _) = confirm(&town, Some(&[]));
                        assert_eq!(done, Ok(()), "{when}");
                        assert!(said[0].contains("no factory's read port waits"), "{when}");
                    }
                    let why = town.turned_on(ACME).0.unwrap_err();
                    let step = why.split_once(NEXT).unwrap().1;
                    assert!(
                        step.contains(RESTART) && step.ends_with("read on acme-web"),
                        "{when}: {why}"
                    );
                    assert_eq!(takes(&town, step), Vec::<String>::new(), "{when}");
                    town.is_settled(ACME, &when);
                });
            }
        }
    });
}

/// What a pass leaves a person to do, and what waits for the next.
fn first_of_a_pass(town: &Town) -> Vec<String> {
    let done = passed(town);
    let mut lines = [done.wrong, done.waits].concat();
    lines.retain(|line| !line.contains("Next: none is needed"));
    lines
}

/// Each state of the table of scenes, alone and with a time that grew old, over HTTPS and
/// over MCP, from the pass and from each command: a person who goes by the lines alone
/// comes to good reads. None is left out. The read server is off at the start. Two pass by themselves, as somebody else holds
/// the lock or no command is answered: they are over after the first line.
#[tokio::test(flavor = "multi_thread")]
async fn no_state_of_the_table_of_scenes_leads_round() {
    let has_word = |state: &str| {
        let of_the_word = ["new", "old", "ahead", "missing", "time-broken", "clock"];
        state.split('+').any(|part| of_the_word.contains(&part))
    };
    let mut all: Vec<(String, bool, &str)> = Vec::new();
    for state in READ_STATES {
        let old = (!has_word(state)).then(|| format!("{state}+old"));
        for state in [Some(state.to_owned()), old].into_iter().flatten() {
            all.extend(FIRST.map(|(command, _)| (state.clone(), true, command)));
            all.extend(["on", "confirm"].map(|command| (state.clone(), false, command)));
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let runtime = tokio::runtime::Handle::current();
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|threads| {
        for _ in 0..32 {
            threads.spawn(|| {
                let _on = runtime.enter();
                while let Some((state, is_https, command)) =
                    all.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let when = format!("{state}, {command}, https {is_https}");
                    let walks = std::panic::AssertUnwindSafe(|| {
                        walks(state, *is_https, command, &when);
                    });
                    if let Err(why) = std::panic::catch_unwind(walks) {
                        let text = why.downcast_ref::<String>().cloned();
                        wrong.lock().unwrap().push(format!("{when}: {text:?}"));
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
}

fn walks(state: &str, is_https: bool, command: &str, when: &str) {
    let town = if is_https { both() } else { Town::new() };
    town.of(ACME, |f| {
        f.stop();
        if !is_https {
            (f.served, f.word) = (Some(Pair::make()), "good");
            f.keys = ["0a0a0a0a", "0b0b0b0b"]
                .map(|id| (id.to_owned(), OTHERS.to_owned()))
                .to_vec();
        }
        f.comes_to(state);
        f.is_set = !state.contains("no-setting");
        if state.contains("silent") {
            f.exits = vec![("read", None)];
        }
    });
    let opens = FIRST.iter().find(|(name, _)| is_https && *name == command);
    let mut lines = match (opens, command) {
        (Some((_, opens)), _) => opens(&town),
        (None, "confirm") => confirm(&town, YES).0.err().into_iter().collect(),
        _ => town.turned_on(ACME).0.err().into_iter().collect(),
    };
    town.of(ACME, |f| {
        f.is_locked = false;
        f.exits.clear();
    });
    if is_https {
        if lines.is_empty() {
            lines = first_of_a_pass(&town);
        }
        lines.retain(|line| !line.contains("Next: none is needed"));
        goes_on(&town, lines, when);
        return;
    }
    let mut steps = Vec::<String>::new();
    while !super::is_https(&town.l, ACME) {
        let line = match lines.pop() {
            Some(line) => line,
            None => match town.turned_on(ACME).0 {
                Ok(()) => break,
                Err(why) => why,
            },
        };
        let step = line.split_once(NEXT).expect(&line).1.to_owned();
        assert!(!step.contains("hourly pass"), "{when}: {line}");
        assert!(
            !steps.contains(&step),
            "{when}: a circle: {steps:#?} {step}"
        );
        assert!(steps.len() < 7, "{when}: {steps:#?}");
        lines = takes(&town, &step);
        steps.push(step);
    }
    town.is_settled(ACME, when);
}

/// It turns after the question: the factory's refusal is told by its cause, and never
/// as a machine that is off.
#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_after_the_yes_is_told_by_its_cause() {
    for (when, harm) in HINDERS {
        let town = both();
        town.of(ACME, |f| {
            f.stop();
            f.word = "old";
        });
        *town.before.lock().unwrap() = Some(Box::new(move |town, line| {
            let is_it = line.ends_with("read confirm");
            if is_it {
                harm(town);
            }
            is_it
        }));
        let why = confirm(&town, Some(&[true])).0.unwrap_err();
        assert!(town.before.lock().unwrap().is_none(), "{when}: not asked");
        assert!(!why.contains("factory start"), "{when}: {why}");
        assert!(!why.contains("was not found from here"), "{when}: {why}");
        goes_on(&town, vec![why], when);
    }
    // One that nobody finds names where to look, and not the confirm by itself.
    let town = both();
    town.of(ACME, |f| {
        f.stop();
        (f.word, f.exits) = ("old", vec![("read confirm", Some(1))]);
    });
    let why = confirm(&town, Some(&[true])).0.unwrap_err();
    let step = why.split_once(NEXT).unwrap().1;
    assert!(step.starts_with("as the factory's user in its machine: tehas read-cert show and"));
}

/// A person says that a factory of MCP was restored, or its server ends after their yes:
/// the step that is named is not a confirm, which would pass it over.
#[tokio::test(flavor = "multi_thread")]
async fn a_confirm_that_starts_nothing_is_not_named() {
    let stood = || {
        let town = Town::new();
        town.of(ACME, |f| {
            f.served = Some(Pair::make());
            f.word = "old";
        });
        town
    };
    let last = |why: &str| why.rsplit_once("; then ").unwrap().1.to_owned();
    let town = stood();
    let why = confirm(&town, Some(&[false])).0.unwrap_err();
    assert!(
        last(&why).starts_with("sudo industry read on acme-web"),
        "{why}"
    );
    // The steps are done, and the server does not run.
    town.of(ACME, |f| f.word = "good");
    assert!(confirm(&town, Some(&[])).1[0].contains("no factory's read port waits"));
    assert_eq!(takes(&town, &last(&why)), Vec::<String>::new());
    town.is_settled(ACME, "restored");

    let town = stood();
    town.of(ACME, |f| f.ends_with = Some(78));
    let why = confirm(&town, Some(&[true])).0.unwrap_err();
    assert!(
        why.ends_with("put that right, then sudo industry read on acme-web"),
        "{why}"
    );
    town.of(ACME, |f| f.ends_with = None);
    assert_eq!(
        takes(&town, why.split_once(NEXT).unwrap().1),
        Vec::<String>::new()
    );
    town.is_settled(ACME, "put right");
}

/// A machine that is off and starts between a command and the question whether it runs:
/// nothing is called broken, and nobody is told to end the keys of a sound factory.
#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_starts_meanwhile_is_not_told_as_broken() {
    for command in ["read-cert show", "read-key list"] {
        let town = both();
        *town.before.lock().unwrap() = Some(Box::new(move |town, line| {
            let is_off = town.of(ACME, |f| f.features.is_none());
            if line.starts_with(&format!("{ACME}: {command}")) {
                town.of(ACME, |f| f.features = None);
            }
            let starts = is_off && line.starts_with(&format!("{ACME}: api"));
            if starts {
                town.of(ACME, |f| f.features = Some("status,read-interface"));
            }
            starts
        }));
        let done = passed(&town);
        assert!(
            town.before.lock().unwrap().is_none(),
            "{command}: not asked"
        );
        assert_eq!(
            (done.good, done.wrong.len(), done.waits.len()),
            (2, 0, 0),
            "{done:?}"
        );
    }
}

/// The time turns between the question and the start: what the factory shows after the
/// start is the cause, and its step is named.
#[tokio::test(flavor = "multi_thread")]
async fn a_time_that_turns_after_the_yes_is_the_cause_of_a_start_that_fails() {
    for (word, step) in [
        ("clock", "set the clock of acme-web's machine"),
        ("old", "sudo industry read confirm"),
        ("ahead", "sudo industry read confirm"),
        ("missing", "sudo industry read confirm"),
    ] {
        let town = both();
        town.of(ACME, |f| f.stop());
        let done = town.does(0, Some(&[]), async |c, _, said| {
            let mut yes = |question: &str| {
                if question.starts_with("start the read server") {
                    town.of(ACME, |f| f.word = word);
                }
                true
            };
            c.confirm(Some(&mut yes), &mut |l: &str| said.push(l.to_owned()))
                .await
        });
        let why = done.unwrap().0.unwrap_err();
        assert!(why.ends_with(&format!("{NEXT}{step}")), "{word}: {why}");
        assert!(why.contains("keeps its read port shut"), "{word}: {why}");
    }
}

/// The clock is not trusted any more when the yes is carried to the factory: that is the
/// cause of its refusal, and what a person sets.
#[tokio::test(flavor = "multi_thread")]
async fn a_clock_that_goes_wrong_after_the_yes_is_told() {
    let town = both();
    town.of(ACME, |f| {
        f.stop();
        f.word = "old";
    });
    *town.before.lock().unwrap() = Some(Box::new(|town, line| {
        let is_it = line.ends_with("read confirm");
        if is_it {
            town.of(ACME, |f| f.word = "clock");
        }
        is_it
    }));
    let why = confirm(&town, YES).0.unwrap_err();
    assert!(
        why.ends_with("Next: set the clock of acme-web's machine"),
        "{why}"
    );
}
