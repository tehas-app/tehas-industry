//! A run at another tag after a way back to a release before 2.2 that was cut.

use super::ways::{Does, TWO_THREE, TWO_TWO, factory, run};
use super::*;

/// A move to another tag after a way back whose install began goes by that
/// record, not by its own target: until it has pushed settings of its own, no
/// failure names the undrain, wherever the factory stands and whatever the
/// target. After its push an upgrade to 2.2 names it as before, and one to a
/// release before 2.2 still names itself.
#[tokio::test]
async fn a_run_at_another_tag_after_a_cut_way_back_names_no_undrain_before_its_push() {
    let undrain = "or `industry factory undrain a`";
    for (from, to) in [
        (ON_TWO_TWO, ON_TWO_TWO),
        (ON_TWO_TWO, "v2.2.1"),
        (BACK_TO_TWO_ONE, "v2.2.1"),
        (BACK_TO_TWO_ONE, "v2.1.9"),
    ] {
        for (op, persons) in [
            (Op::Push, false),
            (Op::Push, true),
            (Op::SetNote, false),
            (Op::Exec, false),
        ] {
            let case = format!("{from} to {to}, {op:?}, a person's drain {persons}");
            let (f, d) = before_the_way_back(&upstream_block(), to);
            f.answer("tehas@a api --json", &[api(from), api(to)]);
            f.answer("tehas@a limit --json", &[a_drain()]);
            f.install_note("begun v2.1.8");
            if !persons {
                f.drain_note("upgrade");
            }
            let (_, fails) = moves_to(&f, to);
            if op == Op::Exec {
                *fails.lock().unwrap() = "update";
            } else {
                let full = Fault::Refused(Refusal::Invalid, Said::new("the disk is full"));
                // The first note is the upgrade's mark, where it sets one.
                let nth = usize::from(op == Op::SetNote);
                f.port().fail(op, Times::After(nth), full);
            }
            let (code, e) = outcome(run_tag(&f, &d, to).await.0);
            assert_eq!(code, 1, "{case}: {e}");
            // An update that fails comes after the push.
            let own = op == Op::Exec && to != "v2.1.9";
            assert_eq!(e.contains(undrain), own, "{case}: {e}");
            assert_eq!(e.contains(LEAVE_IT), !own, "{case}: {e}");
            // Until then the record still tells of the way back, for a third
            // run; after it, of this install.
            let of = if op == Op::Exec { to } else { "v2.1.8" };
            if op == Op::Exec || to != "v2.1.9" {
                assert_eq!(
                    provision::install_read(&f, "a"),
                    Ok(Some(provision::Install::Begun(of.to_owned()))),
                    "{case}"
                );
            }
        }
    }
}

/// The key goes to a factory at a release that knows no gateway also when
/// the run after a cut way back names another tag, and when a person drained
/// it and no record tells of its install.
#[tokio::test]
async fn a_factory_at_two_zero_gets_its_key_at_another_tag_and_without_a_record() {
    for (to, record) in [
        ("v2.0.2", Some("begun v2.0.1")),
        (BACK_TO_TWO_ONE, Some("begun v2.0.1")),
        (BACK_TO_TWO_ZERO, None),
    ] {
        let (f, d) = before_the_way_back("TEHAS_MAX_CYCLES=3\n", to);
        f.answer("tehas@a api --json", &[api(BACK_TO_TWO_ZERO), api(to)]);
        f.answer("tehas@a limit --json", &[a_drain()]);
        if let Some(text) = record {
            f.install_note(text);
        }
        update_wants_the_app_key(&f, to);
        let (code, e) = outcome(run_tag(&f, &d, to).await.0);
        assert_eq!(code, 0, "{to}, {record:?}: {e}");
        assert_eq!(
            keys_before_the_update(&f.calls(), to),
            1,
            "{to}, {record:?}"
        );
    }
}

/// A factory at its target before 2.2, drained by a person and with no record
/// of its install, is told to stay so and which command ends it.
#[tokio::test]
async fn a_drained_factory_before_two_two_with_no_record_names_the_same_command() {
    let (f, d) = before_the_way_back("TEHAS_MAX_CYCLES=3\n", BACK_TO_TWO_ONE);
    f.answer("tehas@a api --json", &[api(BACK_TO_TWO_ONE)]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    let (_, fails) = moves_to(&f, BACK_TO_TWO_ONE);
    *fails.lock().unwrap() = "update";
    let (code, e) = outcome(run_tag(&f, &d, BACK_TO_TWO_ONE).await.0);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains(LEAVE_IT), "{e}");
    assert!(!e.contains("undrain"), "{e}");
}

/// A run to 2.2 after a cut way back whose drain fails says to leave the
/// factory drained: the settings of that way back may be on its machine.
#[tokio::test]
async fn a_run_at_another_tag_whose_drain_fails_says_to_leave_it_drained() {
    for (record, own) in [("begun v2.1.8", true), ("done v2.1.8", false)] {
        let (f, d) = before_the_way_back(&upstream_block(), "v2.2.1");
        f.answer("tehas@a api --json", &[api(BACK_TO_TWO_ONE)]);
        f.answer("tehas@a limit --json", &[a_drain()]);
        f.install_note(record);
        f.drain_note("upgrade");
        f.answer("tehas@a drain", &[out(78, "", "tehas: not written")]);
        let (code, e) = outcome(run_tag(&f, &d, "v2.2.1").await.0);
        assert_eq!(code, 1, "{record}: {e}");
        assert_eq!(
            e.contains("leave the factory drained"),
            own,
            "{record}: {e}"
        );
        assert_eq!(e.contains("undrain a"), !own, "{record}: {e}");
    }
}

/// The key that such a run brings is that of the app its settings name: the
/// factory's own where it has one. A factory whose settings name the gateway's
/// client pair, or half of it, is given none.
#[tokio::test]
async fn a_run_at_another_tag_brings_the_key_of_the_factory_s_own_app_and_none_beside_a_pair() {
    let to = "v2.0.2";
    let mut brought = Vec::new();
    for (own, pair, keys) in [
        (false, &[][..], 1),
        (true, &[], 1),
        (false, &["cert", "key"], 0),
        (false, &["cert"], 0),
        (false, &["key"], 0),
    ] {
        let (f, mut d) = before_the_way_back("TEHAS_MAX_CYCLES=3\n", to);
        if !pair.is_empty() {
            (d, _) = asking_for_the_path_at(to, true);
            let a = d.settings.factories.get_mut("a").unwrap();
            let file = d.repo.join("factories/a/factory.toml");
            let mut toml = std::fs::read_to_string(&file).unwrap();
            for (half, line) in [
                ("cert", &mut a.adapter_client_cert),
                ("key", &mut a.adapter_client_key),
            ] {
                if !pair.contains(&half) {
                    *line = None;
                    let is = format!("adapter_client_{half} = ");
                    toml = toml
                        .lines()
                        .filter(|l| !l.starts_with(&is))
                        .map(|l| format!("{l}\n"))
                        .collect();
                }
            }
            std::fs::write(file, toml).unwrap();
        }
        if own {
            own_app(&mut d, &other_key_b64());
        }
        f.answer("tehas@a api --json", &[api(BACK_TO_TWO_ZERO), api(to)]);
        f.answer("tehas@a limit --json", &[a_drain()]);
        f.install_note(&format!("begun {BACK_TO_TWO_ZERO}"));
        let (_, fails) = moves_to(&f, to);
        *fails.lock().unwrap() = "update";
        let (code, e) = outcome(run_tag(&f, &d, to).await.0);
        assert_ne!(code, 0);
        assert_eq!(keys_before_the_update(&f.calls(), to), keys, "{e}");
        brought.push(key_at_end(&f));
    }
    assert!(brought[0].is_some() && brought[1].is_some());
    assert_ne!(brought[0], brought[1], "its own app's, not industry's");
    assert!(brought[2..].iter().all(Option::is_none));
}

/// What a run to 2.2 whose own push fails says, by the record that the factory's
/// last install left: only a way back to before 2.2 that did not finish, or may
/// not have, keeps the undrain out of the words and the record as it is.
#[tokio::test]
async fn only_a_way_back_that_may_not_have_finished_keeps_the_undrain_out() {
    let undrain = "or `industry factory undrain a`";
    for (from, record, named) in [
        (BACK_TO_TWO_ONE, "begun v2.1.8", false),
        (BACK_TO_TWO_ONE, "done v2.1.8", true),
        (BACK_TO_TWO_ONE, "begun v2.2.0", true),
        (BACK_TO_TWO_ONE, "begun main", true),
        (BACK_TO_TWO_ONE, "half way", false),
        (BACK_TO_TWO_ONE, "", false),
        (ON_TWO_TWO, "done v2.2.0", true),
        (ON_TWO_TWO, "half way", false),
        (ON_TWO_TWO, "", true),
    ] {
        let case = format!("{from}, {record:?}");
        let (f, d) = before_the_way_back(&upstream_block(), "v2.2.1");
        f.answer("tehas@a api --json", &[api(from)]);
        f.answer("tehas@a limit --json", &[a_drain()]);
        f.drain_note("upgrade");
        if !record.is_empty() {
            f.install_note(record);
        }
        let was = f.port().note(&name(), Note::Install);
        let full = Fault::Refused(Refusal::Invalid, Said::new("the disk is full"));
        f.port().fail(Op::Push, Times::Always, full);
        let (code, e) = outcome(run_tag(&f, &d, "v2.2.1").await.0);
        assert_eq!(code, 1, "{case}: {e}");
        assert_eq!(e.contains(undrain), named, "{case}: {e}");
        assert_eq!(e.contains(LEAVE_IT), !named, "{case}: {e}");
        let now = f.port().note(&name(), Note::Install);
        if record.is_empty() && !named {
            // One that had none has the release it runs.
            assert_eq!(now, Ok(Some(format!("begun {from}"))), "{case}");
        } else if !named {
            assert_eq!(now, was, "{case}");
        }
    }
}

/// A drain that a person set, on a factory before 2.2 with no record of an
/// install, is of no cut way back: a run whose push fails leaves the drain, and
/// says no more than that.
#[tokio::test]
async fn a_persons_own_drain_with_no_record_is_of_no_cut_way_back() {
    let (f, d) = before_the_way_back(&upstream_block(), "v2.2.1");
    f.answer("tehas@a api --json", &[api(BACK_TO_TWO_ONE)]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    let full = Fault::Refused(Refusal::Invalid, Said::new("the disk is full"));
    f.port().fail(Op::Push, Times::Always, full);
    let (code, e) = outcome(run_tag(&f, &d, "v2.2.1").await.0);
    assert_eq!(code, 1, "{e}");
    assert!(e.contains("the disk is full"), "{e}");
    assert!(e.contains("; the factory stays drained"), "{e}");
    assert!(!e.contains(LEAVE_IT), "{e}");
    assert!(!f.ran_part("limit clear"), "{:#?}", f.calls());
}

/// A run to 2.2 that is refused before it changes anything says the same: while
/// the settings of a cut way back may be on the machine, no undrain.
#[tokio::test]
async fn a_refused_run_after_a_cut_way_back_names_no_undrain() {
    let cap = "v2.3.0-alpha.3";
    for (record, from, named) in [
        ("begun v2.1.8", ON_TWO_TWO, false),
        ("begun v2.1.8", BACK_TO_TWO_ONE, false),
        ("half way", ON_TWO_TWO, false),
        ("", BACK_TO_TWO_ONE, true),
        ("done v2.1.8", BACK_TO_TWO_ONE, true),
        ("begun v2.2.0", ON_TWO_TWO, true),
        ("", ON_TWO_TWO, true),
    ] {
        for to in ["v2.2.1", cap] {
            let case = format!("{record:?}, {from} to {to}");
            let moved = out(
                0,
                &format!("{0}\tHEAD\n{0}\trefs/tags/v1.2.0\n", "2".repeat(40)),
                "",
            );
            let (f, d) = plugin_on_the_way_back(moved);
            if to == cap {
                f.answer("sh -c ulimit ", &[its_version_is_there()]);
                let file = d.repo.join("factories/a/instance.env");
                let env = std::fs::read_to_string(&file).unwrap();
                std::fs::write(file, env + "TEHAS_PLUGIN_COMPONENT_MAX=1024\n").unwrap();
            }
            f.answer("tehas@a api --json", &[api(from)]);
            f.answer("tehas@a limit --json", &[a_drain()]);
            f.drain_note("upgrade");
            if !record.is_empty() {
                f.install_note(record);
            }
            let (code, e) = outcome(run_tag(&f, &d, to).await.0);
            assert_eq!(code, 78, "{case}: {e}");
            assert_eq!(e.contains("TEHAS_PLUGIN_COMPONENT_MAX"), to == cap, "{e}");
            let still = "a is still drained by an upgrade that failed: ";
            assert!(e.contains(still), "{case}: {e}");
            assert_eq!(e.contains("factory undrain a"), named, "{case}: {e}");
            assert_eq!(e.contains("leave it drained"), !named, "{case}: {e}");
        }
    }
}

/// The plugins' part of the words names no other way than the rest: until the
/// run's own push the same command, after it the create.
#[tokio::test]
async fn a_run_after_a_cut_way_back_names_one_way_for_its_plugins() {
    for own in [false, true] {
        let (f, d) = plugin_on_the_way_back(its_version_is_there());
        f.answer("tehas@a limit --json", &[a_drain()]);
        f.drain_note("upgrade");
        f.install_note("begun v2.1.8");
        publish(&f, "v2.2.1");
        if own {
            user_exits(&f, &["bash", "-c", &update_script("v2.2.1")], &[1]);
        } else {
            // The settings are on the machine, and the record cannot be written.
            let full = Fault::Refused(Refusal::Invalid, Said::new("the disk is full"));
            f.port().fail(Op::SetNote, Times::After(1), full);
        }
        let (code, e) = outcome(run_tag(&f, &d, "v2.2.1").await.0);
        assert_eq!(code, 1, "{e}");
        let same =
            format!("{LEAVE_IT}; the plugins of a may be switched off until that has gone through");
        assert_eq!(e.ends_with(&same), !own, "{e}");
        assert_eq!(e.contains("factory create a does"), own, "{e}");
    }
}

/// An upgrade changes no machine that has no record of its install: whichever
/// call it is killed after, it has marked and drained the factory at most, or the
/// machine tells which install began. So a mark without a record is of a run
/// that had changed nothing else.
#[tokio::test(start_paused = true)]
async fn an_upgrade_records_its_install_before_it_changes_anything() {
    const HARMLESS: [&str; 8] = [
        "runuser -u industry -- git ",
        "sh -c ulimit ",
        "tehas@a api --json",
        "tehas@a limit --json",
        "tehas@a drain ",
        "port note a ",
        "port Ids(",
        "port exec a as Root within Within(25s): find /sys/fs/cgroup ",
    ];
    for (from, to, marked, first) in [
        (TWO_TWO, TWO_THREE, false, TWO_THREE),
        (TWO_TWO, TWO_THREE, true, TWO_THREE),
        (TWO_THREE, TWO_TWO, false, TWO_TWO),
        (TWO_TWO, BACK_TO_TWO_ONE, false, BACK_TO_TWO_ONE),
        (BACK_TO_TWO_ONE, TWO_TWO, false, TWO_TWO),
        // It may be of a way back that was cut, and says so till the push.
        (BACK_TO_TWO_ONE, TWO_TWO, true, BACK_TO_TWO_ONE),
    ] {
        let case = format!("{from} to {to}, marked {marked}");
        let (f, mut d, state) = factory(false, from, to, from);
        if marked {
            state.0.lock().unwrap().drained = true;
            f.drain_note("upgrade");
        }
        let (code, said) = run(&f, &mut d, &Does::Upgrade(to.to_owned())).await;
        assert_eq!(code, 0, "{case}: {said}");
        let calls = f.calls();
        let record = format!("port set note a Install begun {first}");
        let at = calls.iter().position(|c| *c == record);
        let at = at.unwrap_or_else(|| panic!("{case}: {calls:#?}"));
        let mark = "port set note a Drain upgrade";
        let marks = calls[..at].iter().position(|c| c == mark);
        let drains = calls[..at]
            .iter()
            .position(|c| c.starts_with("tehas@a drain"));
        assert!(marks.is_some() && marks < drains, "{case}: {calls:#?}");
        let changed = calls[..at].iter().find(|c| {
            *c != mark
                && !HARMLESS.iter().any(|h| c.starts_with(h))
                && !c.ends_with("/bin/tehas update --check")
        });
        assert_eq!(changed, None, "{case}");
        // Its own is written before the update, after the push that is its.
        let own = format!("port set note a Install begun {to}");
        let own = calls.iter().position(|c| *c == own).unwrap();
        let update = calls
            .iter()
            .position(|c| c.contains("/bin/tehas update --to "));
        assert!(Some(own) < update, "{case}: {calls:#?}");
    }
}
