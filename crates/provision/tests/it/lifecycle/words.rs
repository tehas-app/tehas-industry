//! What a command says where a create at the settings' tag may be refused: the
//! way that goes at once stands first.

use super::ways::{Does, TWO_THREE, TWO_TWO, factory, run};
use super::*;

/// All of `parts` in `said`, in this order.
fn in_turn(said: &str, parts: &[&str]) {
    let mut rest = said;
    for part in parts {
        let Some((_, after)) = rest.split_once(part) else {
            panic!("{part}: {said}");
        };
        rest = after;
    }
}

/// A create at an older tag than the machine's release goes by what the factory
/// says it runs. An upgrade asks the factory first, so one that names none is
/// put right at that release before the way back. One that names a third release
/// is moved from there at once, and one that names the machine's goes back.
#[tokio::test(start_paused = true)]
async fn a_refused_create_goes_by_what_the_factory_says_it_runs() {
    let refused = "a create would install the older release over settings that it may not read; ";
    let none = [
        "a: its settings have the tag v2.2.2 and its machine holds tehas v2.3.0-alpha.3, which is \
         newer, but the factory does not say that it runs it: ",
        ". First put v2.3.0-alpha.3 right: take any line that it refuses out of the settings and \
         commit that, drain the factory if it answers (sudo industry factory drain a), set the tag \
         to v2.3.0-alpha.3, run sudo industry factory create a and then, unless you had drained it \
         yourself, sudo industry factory undrain a. To go back after that, set the tag to v2.2.2 \
         again and run sudo industry factory upgrade a --tag v2.2.2",
    ];
    let third = [
        "a: its settings have the tag v2.2.2 and its machine holds tehas v2.3.0-alpha.3, which is \
         newer, but the factory says that it runs v2.2.1: ",
        ". Run sudo industry factory upgrade a --tag v2.2.2, which moves it from v2.2.1 to v2.2.2",
    ];
    let holds = [
        "a: its settings have the tag v2.2.2 and it runs tehas v2.3.0-alpha.3, which is newer: ",
        ". To go back, run sudo industry factory upgrade a --tag v2.2.2; to stay, set the tag to \
         v2.3.0-alpha.3",
    ];
    for (silent, programs, [first, last]) in [
        (true, TWO_THREE, none),
        (false, "v2.2.1", third),
        (false, TWO_THREE, holds),
    ] {
        for stopped in [false, true] {
            let case = format!("silent {silent}, programs {programs}, stopped {stopped}");
            let (f, mut d, state) = factory(false, TWO_THREE, TWO_TWO, TWO_TWO);
            {
                let mut now = state.0.lock().unwrap();
                (now.silent, now.programs) = (silent, programs.to_owned());
            }
            if stopped {
                f.at(Presence::Stopped);
            }
            let pushed = pushed_envs(&f).len();
            let (code, said) = run(&f, &mut d, &Does::Create).await;
            assert_eq!(code, if stopped { 1 } else { 78 }, "{case}: {said}");
            let e = said.lines().last().unwrap();
            let changed = e
                .strip_prefix(&format!("{first}{refused}"))
                .and_then(|e| e.strip_suffix(last));
            let changed = changed.unwrap_or_else(|| panic!("{case}: {e}"));
            let says = match stopped {
                true => {
                    "nothing was installed, and the machine, which was stopped, runs now \
                     (sudo industry factory stop a stops it)"
                }
                false => "nothing was changed",
            };
            assert_eq!(changed, says, "{case}");
            assert_eq!(pushed_envs(&f).len(), pushed, "{case}");
        }
    }
}

/// A line in the settings that the newer release refuses silences its program on
/// the way back. The refused create's words lead out of it once that line is
/// out, and not before.
#[tokio::test(start_paused = true)]
async fn a_line_that_the_newer_release_refuses_comes_out_before_the_way_back() {
    const LINE: &str = "TEHAS_CONTROL_ISSUE_TITLE=x";
    for out in [true, false] {
        let (f, mut d, state) = factory(false, TWO_THREE, TWO_TWO, TWO_TWO);
        let file = d.repo.join("factories/a/instance.env");
        let without = std::fs::read_to_string(&file).unwrap();
        factory_sets(&d, Some(LINE));
        state.0.lock().unwrap().refuses = Some((TWO_THREE.to_owned(), LINE));
        let back = Does::Upgrade(TWO_TWO.to_owned());
        // Its own push silences the program, and the update never runs.
        assert_eq!(run(&f, &mut d, &back).await.0, 1);
        assert_eq!(run(&f, &mut d, &back).await.0, 1);
        assert_eq!(state.0.lock().unwrap().link, TWO_THREE);
        let (code, said) = run(&f, &mut d, &Does::Create).await;
        assert_eq!(code, 78, "{said}");
        in_turn(
            &said,
            &["take any line that it refuses out of the settings"],
        );
        if out {
            std::fs::write(&file, &without).unwrap();
        }
        let mut ends = Vec::new();
        for does in [
            Does::DrainIfItAnswers,
            Does::Tag(TWO_THREE.to_owned()),
            Does::Create,
            Does::Undrain,
            Does::Tag(TWO_TWO.to_owned()),
            back,
        ] {
            ends.push(run(&f, &mut d, &does).await.0);
        }
        assert_eq!(ends.iter().all(|code| *code == 0), out, "{ends:?}");
        let now = state.0.lock().unwrap();
        assert_eq!(now.programs == TWO_TWO && !now.drained, out, "{now:?}");
    }
}

/// The stop of a factory whose program is gone and whose cycles cannot be asked
/// about names a create, and says that it may refuse the tag.
#[tokio::test]
async fn a_stop_that_names_a_create_says_that_it_may_refuse_the_tag() {
    let f = no_program_but_an_instance();
    cycles_answer(&f, ran(1, b""), ran(1, b""));
    let e = stop(&f, &f, "a", asked(None), &mut |_: &str| {})
        .await
        .unwrap_err();
    let whole = [
        "whether a cycle runs cannot be told",
        "nothing was changed. Run this again, or put the program back first (sudo industry \
         factory create a; one that refuses the tag names the way). Where both fail and the \
         machine is to go, stop it (",
        "), which ends any cycle it runs, then destroy it (sudo industry factory destroy a \
         --delete-disk)",
    ];
    in_turn(&e, &whole);
}

/// A record of the install that does not read names what writes it anew, and
/// both the create and the way that a refused one names do write it.
#[tokio::test(start_paused = true)]
async fn what_an_unreadable_record_names_writes_it_anew() {
    for (tag, does) in [
        (TWO_THREE, Does::Create),
        (TWO_TWO, Does::Upgrade(TWO_TWO.to_owned())),
    ] {
        let (f, mut d, state) = factory(false, TWO_THREE, TWO_TWO, tag);
        state.0.lock().unwrap().drained = true;
        f.install_note("half way");
        let e = provision::install_read(&f, "a").unwrap_err();
        in_turn(
            &e,
            &[
                "the record of the install on a does not read",
                "sudo industry factory create a; one that refuses the tag names the way",
            ],
        );
        let (code, said) = run(&f, &mut d, &Does::Create).await;
        assert_eq!(code == 78, tag == TWO_TWO, "{said}");
        let (code, said) = run(&f, &mut d, &does).await;
        assert_eq!(code, 0, "{said}");
        let done = provision::Install::Done(tag.to_owned());
        assert_eq!(provision::install_read(&f, "a"), Ok(Some(done)));
    }
}

/// An upgrade to the release that the factory runs asks the record whether that
/// install ended. One that does not read stops it, with nothing changed, and the
/// words name the create that writes it anew, of a factory that is drained.
#[tokio::test]
async fn an_upgrade_to_its_own_release_over_an_unreadable_record_names_the_create() {
    let (f, d) = before_the_way_back(&upstream_block(), ON_TWO_TWO);
    f.install_note("half way");
    let (code, e) = outcome(run_tag(&f, &d, ON_TWO_TWO).await.0);
    assert_eq!(code, 1, "{e}");
    let told =
        format!("a runs {ON_TWO_TWO}, but whether its install was finished cannot be told: ");
    in_turn(
        &e,
        &[
            told.as_str(),
            "the record of the install on a does not read: \"half way\"; a create of the drained \
             factory writes it anew (sudo industry factory create a; one that refuses the tag \
             names the way)",
        ],
    );
    for never in ["tehas@a drain", "limit clear", "port pu"] {
        assert!(!f.ran_part(never), "{never}: {:#?}", f.calls());
    }
}

/// An undrain that cannot tell whether the install ended says why, and names the
/// way to do it again: a create takes a drained factory, so the drain comes
/// first where none stands any more. One with a record that ended says nothing.
#[tokio::test(start_paused = true)]
async fn an_undrain_that_cannot_tell_of_the_install_names_the_way_to_do_it_again() {
    const DRAIN: &str = "sudo industry factory drain a, ";
    const OFF: &str = "; the plugins of a may be switched off until that has gone through";
    let unread = "the record of the install on a does not read: \"half way\"";
    for (note, marked, fails, drain, off) in [
        ("half way", true, "", DRAIN, OFF),
        ("half way", false, "", DRAIN, ""),
        // The drain is gone, and the wait for a poll is all that failed.
        ("half way", true, "poll", DRAIN, ""),
        ("half way", true, "clear", "", ""),
        ("", false, "", DRAIN, ""),
        ("done v2.3.0-alpha.3", true, "", "", ""),
    ] {
        let case = format!("{note:?}, marked {marked}, fails {fails:?}");
        let f = Fake::default();
        *f.words.lock().unwrap() = Some(vec![factory_api::PLUGIN_FLEET]);
        f.answer("tehas@a limit --json", &[a_drain()]);
        match fails {
            "poll" => {
                f.answer("tehas@a status --json", &[stale(no_status_limit())]);
            }
            "clear" => f.fails.lock().unwrap().push("limit clear".to_owned()),
            _ => {}
        }
        if marked {
            f.drain_note("upgrade");
        }
        if note.is_empty() {
            // The mark is the first note that is read.
            let full = Fault::Refused(Refusal::Invalid, Said::new("no answer"));
            f.port().fail(Op::Note, Times::After(1), full);
        } else {
            f.install_note(note);
        }
        let mut said = Vec::new();
        let done = undrain_asked(&f, &f, "a", None, &mut |l: &str| said.push(l.to_owned())).await;
        assert_eq!(done.is_ok(), fails.is_empty(), "{case}: {done:?}");
        let line = said.iter().find(|l| l.contains("cannot be told"));
        if note.starts_with("done") {
            assert_eq!(line, None, "{case}");
            continue;
        }
        let line = line.unwrap_or_else(|| panic!("{case}: {said:?}"));
        let why = if note.is_empty() {
            let (_, why) = line.split_once("cannot be told: ").unwrap();
            why.split_once(". To do it again: ").unwrap().0
        } else {
            unread
        };
        assert!(!why.is_empty() && !why.contains("factory "), "{line}");
        assert_eq!(
            *line,
            format!(
                "whether the last install on a finished cannot be told: {why}. To do it again: \
                 {drain}sudo industry factory create a, then sudo industry factory undrain a; a \
                 create that refuses the tag names the way{off}"
            ),
            "{case}"
        );
    }
}

/// The way that such an undrain names leads out: done in its order, the install
/// has ended and the factory runs undrained.
#[tokio::test(start_paused = true)]
async fn the_way_that_an_undrain_names_does_the_install_again() {
    let (f, mut d, state) = factory(false, TWO_THREE, TWO_TWO, TWO_THREE);
    state.0.lock().unwrap().drained = true;
    f.install_note("half way");
    for does in [Does::Undrain, Does::Drain, Does::Create, Does::Undrain] {
        let (code, said) = run(&f, &mut d, &does).await;
        assert_eq!(code, 0, "{does:?}: {said}");
    }
    let done = provision::Install::Done(TWO_THREE.to_owned());
    assert_eq!(provision::install_read(&f, "a"), Ok(Some(done)));
    assert!(!state.0.lock().unwrap().drained);
}

/// An undrain that went through names the upgrade, which ends the install, also
/// where the program does not answer a moment later.
#[tokio::test(start_paused = true)]
async fn an_undrain_that_went_through_names_the_upgrade_and_no_create() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a api --json", &[out(1, "", "no answer")]);
    f.install_note("begun v2.31.0");
    let mut said = Vec::new();
    undrain_asked(&f, &f, "a", None, &mut |l: &str| said.push(l.to_owned()))
        .await
        .unwrap();
    let ends = "did not finish: sudo industry factory upgrade a --tag v2.31.0 finishes it";
    assert!(said.iter().any(|l| l.ends_with(ends)), "{said:?}");
    assert!(
        !said.iter().any(|l| l.contains("factory create")),
        "{said:?}"
    );
}
