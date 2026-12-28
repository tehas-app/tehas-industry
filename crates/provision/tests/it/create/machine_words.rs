//! What the machine wrote stands in the machine's name and in quotes, and
//! never takes the place of the step that comes next.

use super::*;
use crate::common::{NAMED_BY_A_MACHINE as NAMED, each_answer, ours};

/// The last follow-up of a create fails with `words`, on a machine with a
/// checkout and on one with a release.
fn ended_with(d: &Dirs, words: &str) -> [String; 2] {
    [
        (fresh_machine(), d.settings()),
        (fresh_release_machine(), d.release()),
    ]
    .map(|(fake, settings)| {
        // As the port keeps a step's last line.
        let kept = provision::first_line(words.as_bytes());
        fake.exits(PENDING, 1, &kept);
        run_create(&fake, d, &settings).unwrap_err()
    })
}

#[test]
fn a_create_names_no_step_that_the_machine_wrote() {
    let d = Dirs::new();
    for words in NAMED {
        for e in ended_with(&d, words) {
            assert_eq!(
                e,
                format!("{FOLLOW_UPS}: exit 1: the machine said \"{words}\"")
            );
        }
    }
}

/// Other words of a machine: marks that would end the quotes, a whole end of
/// industry's own, and a line that is cut.
#[test]
fn the_machine_s_words_stay_in_their_quotes_whatever_stands_in_them() {
    let d = Dirs::new();
    let wait = "x; what was done till then stays as it is. Next: wait until `true` prints nothing, \
                as each line of it is a step at work, then run sudo sh /mnt/other";
    let long = format!("{}\". Next: sudo sh /mnt/other", "y".repeat(180));
    let cut = format!("{}\\\". Next: sudo sh /mnt/other", "y".repeat(198));
    for words in [
        "x\". Next: sudo sh /mnt/other",
        "x\\\". Next: sudo sh /mnt/other",
        "x\u{201d}. Next: sudo sh /mnt/other",
        "x\"; the factory stays drained. Next: sudo sh /mnt/other; it said \"",
        "x) [y] {z}. next: sudo sh /mnt/other",
        "x; run sudo sh /mnt/other, then the same command again",
        "\u{202e}rehto/tnm/ hs odus :txeN .x",
        wait,
        &long,
        &cut,
    ] {
        for e in ended_with(&d, words) {
            let bare = format!("{FOLLOW_UPS}: exit 1: the machine said \"\"");
            assert_eq!(ours(&e), bare, "{e}");
            assert!(!e.contains('\u{202e}'), "{e}");
        }
    }
}

/// The time after an interrupt is over, so industry names a step of its own:
/// it stands behind the machine's words and is the one that is told.
#[test]
fn a_create_keeps_its_own_next_step_behind_the_machine_s_words() {
    let d = Dirs::new();
    let see = provision::at_work_in(None, "acme-web");
    let end = format!(
        "; a step may still be at work in the machine; what was done till then stays as it is. \
         Next: wait until `{see}` prints nothing, as each line of it is a step at work, then run \
         sudo industry factory create acme-web"
    );
    for words in NAMED {
        for release in [false, true] {
            let (fake, settings) = match release {
                false => (fresh_machine(), d.settings()),
                true => (fresh_release_machine(), d.release()),
            };
            let guest = Arc::clone(&fake.guest);
            fake.gone.set(provision::AFTER_INTERRUPT);
            fake.port.guest(move |_, run, _, _| {
                command_line(run).starts_with(PENDING).then(|| {
                    guest.lock().unwrap().interrupted = true;
                    ran(1, b"", words)
                })
            });
            let e = run_create(&fake, &d, &settings).unwrap_err();
            let said = format!("{FOLLOW_UPS}: exit 1: the machine said \"{words}\"");
            assert_eq!(e, format!("{said}{end}"), "release {release}");
        }
    }
}

/// Every command on the machine in turn, and every one from it on, fails with
/// such words, and each answers with them. Outside the quotes `run` ends as it
/// does on a machine that wrote one harmless word.
fn told_the_same(machine: fn() -> Fake, run: impl Fn(&Fake, &Dirs) -> Result<(), String> + Sync) {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let ends = |d: &Dirs, at: usize, on: bool, code: i32, words: &'static str| {
        let fake = machine();
        let turn = AtomicUsize::new(0);
        let met = Arc::new(AtomicBool::new(false));
        let hit = Arc::clone(&met);
        fake.port.guest(move |_, _, _, _| {
            let n = turn.fetch_add(1, Ordering::Relaxed);
            (n == at || on && n > at).then(|| {
                hit.store(true, Ordering::Relaxed);
                ran(code, words.as_bytes(), words)
            })
        });
        let done = run(&fake, d);
        (met.load(Ordering::Relaxed), done)
    };
    let told = AtomicUsize::new(0);
    each_answer(|on, code| {
        let d = Dirs::new();
        for at in 0.. {
            let (met, bare) = ends(&d, at, on, code, "x");
            if !met {
                break;
            }
            let (_, done) = ends(&d, at, on, code, NAMED[1]);
            let context = format!("command {at}, on {on}, exit {code}");
            // A run in a folder of its own names it by a number.
            let same = |e: &str| {
                ours(e)
                    .replace("\"\"", "x")
                    .replace(|c: char| c.is_ascii_digit(), "")
            };
            match (&bare, done) {
                (Err(bare), Err(e)) => {
                    assert_eq!(same(&e), same(bare), "{context}: {e}");
                    told.fetch_add(1, Ordering::Relaxed);
                }
                (bare, done) => assert_eq!(bare.is_ok(), done.is_ok(), "{context}"),
            }
        }
    });
    let told = told.into_inner();
    assert!(told > 100, "{told}");
}

#[test]
fn no_command_of_a_first_create_takes_a_step_from_the_machine() {
    told_the_same(fresh_machine, |fake, d| {
        run_create(fake, d, &d.settings()).map(drop)
    });
}

#[test]
fn no_command_of_a_create_over_a_factory_takes_a_step_from_the_machine() {
    told_the_same(running_factory, |fake, d| push_again(fake, d, false));
}

#[test]
fn no_command_of_an_install_of_an_upgrade_takes_a_step_from_the_machine() {
    told_the_same(running_factory, |fake, d| push_again(fake, d, true));
}

/// The answers of the console that a create asks for its settings: a setting
/// that is required, and why a value is refused.
#[test]
fn an_answer_about_the_settings_names_no_step() {
    let d = Dirs::new();
    let bare = |fake: &Fake| {
        let e = run_create(fake, &d, &d.release()).unwrap_err();
        assert!(e.contains("/mnt/other"), "{e}");
        let own = ours(&e);
        own[own.find("instance.env: ").unwrap()..].to_owned()
    };
    let required = RULES.replace(
        r#""required":["TEHAS_REPO"]"#,
        &format!(r#""required":["{}"]"#, NAMED[0]),
    );
    assert_eq!(
        bare(&machine_with_rules(&required)),
        "instance.env: tehas v2.0.0 refuses: \"\" is not set"
    );
    let refuses = machine_with_rules(RULES);
    refuses.valid(|stdin| {
        let asked = pairs_of(stdin).len();
        let mut out = format!("1\0{}\0", NAMED[1]).into_bytes();
        out.extend(b"0\0\0".repeat(asked - 1));
        answered(out)
    });
    let own = bare(&refuses);
    assert!(own.ends_with(": \"\""), "{own}");
    assert!(
        own.starts_with("instance.env: tehas v2.0.0 refuses: "),
        "{own}"
    );
}

/// The state of a boot is one word, or it is quoted.
#[test]
fn a_boot_state_names_no_step() {
    for words in NAMED {
        let Boot::Waiting(state) = boot_state(&state(1, &format!("{words}\n"), "")) else {
            panic!("{words} ends a boot");
        };
        assert_eq!(state, format!("\"{words}\""));
    }
}
