//! A factory that says it is drained is held to what its machine says: no
//! command ends a cycle that the machine still names (AGENTS.md rule 3).

use super::*;

const CYCLE: &[&str] = &["tehas-cycle@12.service"];
const BY_HAND: &str = "stop the machine by hand (";
/// How the look for the cycles is named where it fails.
const LOOK: &str = "cannot be told: look which cycles run on a";

/// The machine of `f` shows its cycles by `looks`, in turn, the last one again.
fn lists(f: &Fake, looks: &[Ran]) {
    let left = Mutex::new(looks.iter().cloned().collect::<VecDeque<_>>());
    f.port().guest(move |_, run, _, _| {
        if run
            .cmd
            .args()
            .first()
            .is_none_or(|at| at != "/sys/fs/cgroup")
        {
            return None;
        }
        let mut left = left.lock().unwrap();
        let next = left.front().cloned();
        if left.len() > 1 {
            left.pop_front();
        }
        next
    });
}

/// A factory that answers `drained`, with no cycle that it names.
fn says_drained() -> Fake {
    let f = Fake::default();
    f.answer("tehas@a status --json", &[status(drained_limit())]);
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer("tehas@a drain", &[drain_answer(&[])]);
    f
}

fn asks(f: &Fake) -> usize {
    f.port()
        .calls()
        .iter()
        .filter(|c| told(c).contains("/sys/fs/cgroup"))
        .count()
}

#[tokio::test]
async fn a_stop_keeps_a_machine_that_names_a_cycle_or_does_not_answer() {
    for (units, says) in [
        (look(CYCLE), "#12 (tehas-cycle@12.service)"),
        (ran(1, b""), LOOK),
    ] {
        let f = says_drained();
        f.project.set("p".to_owned()).unwrap();
        lists(&f, &[units]);
        let e = stop(&f, &f, "a", asked(None), &mut quiet())
            .await
            .unwrap_err();
        for part in [says, BY_HAND, " --project=p stop a)"] {
            assert!(e.contains(part), "{part} in {e}");
        }
        assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
        assert_eq!(f.held("a"), None, "no note of a stop that was not made");
    }
}

/// A machine that is off is asked nothing, by a stop and by a destroy.
#[tokio::test]
async fn a_machine_that_is_off_is_not_asked_for_its_cycles() {
    let f = says_drained();
    lists(&f, &[look(CYCLE)]);
    f.at(Presence::Stopped);
    stop(&f, &f, "a", asked(None), &mut quiet()).await.unwrap();
    destroy(&f, &f, "a", true, &mut quiet()).await.unwrap();
    assert_eq!(f.port().presence(&a()), Presence::Missing);
    assert_eq!(asks(&f), 0);
}

#[tokio::test(start_paused = true)]
async fn a_drain_waits_for_the_cycle_that_the_machine_names() {
    let f = says_drained();
    lists(&f, &[look(CYCLE), look(CYCLE), look(&[])]);
    let began = tokio::time::Instant::now();
    let mut said = Vec::new();
    drain(&f, &f, "a", DRAIN_FOR, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert_eq!(
        said,
        [
            "draining; waiting for #12 (tehas-cycle@12.service) to finish",
            "drained: no cycle runs, and none starts until undrain",
        ]
    );
    let pause = Duration::from_secs(DRAIN_WAIT.into());
    assert_eq!(began.elapsed(), 2 * pause, "asked again after a pause");
}

/// The bound of the wait holds for a cycle that the machine alone names and for
/// a factory that cannot say, whose words claim no more than that.
#[tokio::test(start_paused = true)]
async fn a_drain_gives_up_at_its_bound_whoever_names_the_cycle() {
    for (answer, says) in [
        (
            drain_answer(&[]),
            "#12 (tehas-cycle@12.service) still running after 30m",
        ),
        (
            a_poll_runs(),
            "after 30m the factory cannot say yet which cycles run",
        ),
    ] {
        let f = says_drained();
        f.answer("tehas@a drain", &[answer]);
        lists(&f, &[look(CYCLE)]);
        let began = tokio::time::Instant::now();
        let mut said = Vec::new();
        let e = drain(&f, &f, "a", DRAIN_FOR, &mut |l: &str| {
            said.push(l.to_owned())
        })
        .await
        .unwrap_err();
        assert!(e.contains(says), "{e}");
        assert!(e.contains("no cycle was stopped"), "{e}");
        assert_eq!(began.elapsed(), DRAIN_FOR);
        assert!(
            !said.iter().any(|l| l.contains("waiting for  ")),
            "{said:?}"
        );
    }
}

#[tokio::test]
async fn a_drain_ends_with_the_reason_where_the_machine_does_not_answer() {
    let f = says_drained();
    lists(&f, &[ran(1, b"")]);
    let e = drain(&f, &f, "a", DRAIN_FOR, &mut quiet())
        .await
        .unwrap_err();
    assert!(e.contains(LOOK), "{e}");
    assert!(e.contains("the drain stays in place"), "{e}");
}

/// An upgrade waits for the cycle that the machine names, asks once more after
/// its archive, and moves nothing while one runs or no answer comes.
#[tokio::test(start_paused = true)]
async fn an_upgrade_moves_nothing_while_the_machine_names_a_cycle() {
    let none = || look(&[]);
    for (units, says) in [
        (vec![look(CYCLE)], Some("still running after 30m")),
        (vec![none(), look(CYCLE)], Some("before it moves")),
        (vec![none(), ran(1, b"")], Some("before it moves")),
        (vec![look(CYCLE), none()], None),
    ] {
        let d = Dirs::release("v2.31.0");
        let f = upgradable("v2.30.0", "v2.31.0");
        lists(&f, &units);
        let (code, e) = outcome(run_upgrade(&f, &d).await.0);
        let moved = f.ran_part(&update_cmd("v2.31.0"));
        assert_eq!((code == 0, moved), (says.is_none(), says.is_none()), "{e}");
        if let Some(says) = says {
            assert!(e.contains(says), "{e}");
            // It would make the drain a person's, which the next upgrade keeps.
            assert!(!e.contains("factory drain"), "{e}");
            assert_eq!(upgrade_marked(&f, "a"), Ok(true), "the drain is its own");
            assert_eq!(provision::install_read(&f, "a"), Ok(None));
        }
    }
}

/// A factory that says, by both of its reads, that it never came up.
fn says_it_never_ran() -> Fake {
    let f = Fake::default();
    f.answer("tehas@a status --json", &[no_health_status()]);
    f.answer("tehas@a limit --json", &[no_instance_limit()]);
    f
}

/// A factory at work that lost its health file and its settings says what one
/// says that never came up. The machine tells them apart: while it names a
/// cycle or does not answer, nothing ends it, and the words name the way by hand.
#[tokio::test]
async fn a_factory_that_says_it_never_ran_is_kept_while_a_cycle_may_run() {
    for (units, says) in [
        (look(CYCLE), "#12 (tehas-cycle@12.service)"),
        (ran(1, b""), LOOK),
    ] {
        let lost = || {
            let f = says_it_never_ran();
            f.project.set("p".to_owned()).unwrap();
            lists(&f, std::slice::from_ref(&units));
            f
        };
        let refused = |e: String| {
            for part in [says, "nothing was changed", " --project=p stop a)"] {
                assert!(e.contains(part), "{part} in {e}");
            }
        };
        let f = lost();
        refused(
            stop(&f, &f, "a", asked(None), &mut quiet())
                .await
                .unwrap_err(),
        );
        assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
        assert_eq!(f.held("a"), None);

        let f = lost();
        refused(destroy(&f, &f, "a", true, &mut quiet()).await.unwrap_err());
        assert!(f.port().never(|c| matches!(c, Call::Delete(..))));
        assert_eq!(f.port().presence(&a()), Presence::Running);

        let f = lost();
        refused(
            drain(&f, &f, "a", DRAIN_FOR, &mut quiet())
                .await
                .unwrap_err(),
        );
    }
}

/// `runuser`'s own words on a machine without the user of the settings.
fn no_user() -> Output {
    let words = "runuser: user tehas does not exist or the user entry does not contain all the \
                 required fields";
    out(1, "", words)
}

/// A create that was cut half way leaves a machine whose user has no program or
/// no instance. It is stopped and destroyed at once, and not while the look gets
/// no answer.
#[tokio::test]
async fn a_half_made_machine_is_stopped_and_destroyed() {
    let f = says_it_never_ran();
    stop(&f, &f, "a", asked(None), &mut quiet()).await.unwrap();
    assert!(f.did(&Call::Stop(a())));
    let f = says_it_never_ran();
    destroy(&f, &f, "a", true, &mut quiet()).await.unwrap();
    assert_eq!(f.port().presence(&a()), Presence::Missing);

    for silent in [ran(0, b""), ran(1, b"")] {
        let f = says_it_never_ran();
        lists(&f, &[silent]);
        let e = stop(&f, &f, "a", asked(None), &mut quiet()).await;
        assert!(e.unwrap_err().contains(LOOK));
        let e = destroy(&f, &f, "a", true, &mut quiet()).await;
        assert!(e.unwrap_err().contains(LOOK));
        assert_eq!(f.port().presence(&a()), Presence::Running);
    }
}

/// A machine without the user of the settings: the name is wrong, and a factory
/// may work there under another, or a create was cut before it made the user.
/// A stop, a destroy and a drain change nothing, whether a cycle shows or not,
/// and the way that they name ends well. An upgrade does not go on either.
#[tokio::test]
async fn a_machine_without_the_user_of_the_settings_is_kept() {
    for cycles in [&[][..], CYCLE] {
        let f = says_it_never_ran();
        f.project.set("p".to_owned()).unwrap();
        f.answer("tehas@a status --json", &[no_user()]);
        f.answer("tehas@a limit --json", &[no_user()]);
        lists(&f, &[look(cycles)]);
        let stopped = stop(&f, &f, "a", asked(None), &mut quiet()).await;
        let destroyed = destroy(&f, &f, "a", true, &mut quiet()).await;
        let drained = drain(&f, &f, "a", DRAIN_FOR, &mut quiet()).await;
        for e in [stopped, destroyed, drained].map(Result::unwrap_err) {
            for part in [
                "[backend] user in industry.toml",
                "nothing was changed",
                "put it right and run this again",
                " --project=p stop a)",
                "(sudo industry factory destroy a --delete-disk)",
            ] {
                assert!(e.contains(part), "{part} in {e}");
            }
            assert!(!e.contains("factory drain"), "{e}");
        }
        let ended = |c: &Call| matches!(c, Call::Stop(_) | Call::Delete(..));
        assert!(f.port().never(ended));
        assert_eq!(f.held("a"), None);

        // Stopped by hand, as the words say.
        f.at(Presence::Stopped);
        destroy(&f, &f, "a", true, &mut quiet()).await.unwrap();
        assert_eq!(f.port().presence(&a()), Presence::Missing);
    }

    for no_drain in [false, true] {
        let d = Dirs::release("v2.31.0");
        let f = upgradable("v2.30.0", "v2.31.0");
        for read in ["api", "status", "limit"] {
            f.answer(&format!("tehas@a {read} --json"), &[no_user()]);
        }
        let (code, e) = outcome(run_upgrade_with(&f, &d, no_drain).await.0);
        assert_ne!(code, 0, "{e}");
        assert!(!f.ran_part(&update_cmd("v2.31.0")));
    }
}

/// The settings name another user than the one the factory works as, who is
/// there and has no tehas. The cycle shows all the same, and neither a stop nor
/// a destroy ends it.
#[tokio::test]
async fn a_cycle_of_another_user_than_the_settings_name_is_kept() {
    let words =
        "runuser: failed to execute /home/ubuntu/tehas/bin/tehas: No such file or directory";
    let f = Fake::default();
    f.answer("tehas@a status --json", &[out(1, "", words)]);
    f.answer("tehas@a limit --json", &[out(1, "", words)]);
    let there = provision::create::instance_on_machine("ubuntu");
    let there = GuestCommand::new("test", &["-e", &there]).unwrap();
    f.port().answer(&a(), &Who::Root, &there, &[ran(1, b"")]);
    lists(&f, &[look(CYCLE)]);
    let e = stop(&f, &f, "a", asked(None), &mut quiet()).await;
    assert!(e.unwrap_err().contains("#12 (tehas-cycle@12.service)"));
    let e = destroy(&f, &f, "a", true, &mut quiet()).await;
    assert!(e.unwrap_err().contains("#12 (tehas-cycle@12.service)"));
    let ended = |c: &Call| matches!(c, Call::Stop(_) | Call::Delete(..));
    assert!(f.port().never(ended));
}

/// A factory that is not drained and names no cycle: a poll holds its lock, a
/// cycle ended without its record, or its store cannot be asked. While it says
/// so a stop, a destroy and an upgrade change nothing, and once it is drained
/// the stop and the upgrade go on, and the destroy of the stopped machine.
#[tokio::test(start_paused = true)]
async fn nothing_goes_on_while_a_factory_is_not_drained_and_names_no_cycle() {
    for goes_on in [false, true] {
        let mut answers = vec![a_poll_runs(); 3];
        if goes_on {
            answers.push(drain_answer(&[]));
        }
        let f = says_drained();
        f.answer("tehas@a drain", &answers);
        let e = destroy(&f, &f, "a", true, &mut quiet()).await.unwrap_err();
        assert!(e.contains("drain and stop it first"), "{e}");
        assert_eq!(f.port().presence(&a()), Presence::Running);
        let stopped = stop(&f, &f, "a", asked(None), &mut quiet()).await;
        assert_eq!(stopped.is_ok(), goes_on, "{stopped:?}");
        assert_eq!(f.did(&Call::Stop(a())), goes_on);
        if goes_on {
            destroy(&f, &f, "a", true, &mut quiet()).await.unwrap();
            assert_eq!(f.port().presence(&a()), Presence::Missing);
        }

        let d = Dirs::release("v2.31.0");
        let f = upgradable("v2.30.0", "v2.31.0");
        f.answer("tehas@a drain", &answers);
        let (code, e) = outcome(run_upgrade(&f, &d).await.0);
        let moved = f.ran_part(&update_cmd("v2.31.0"));
        assert_eq!((code == 0, moved), (goes_on, goes_on), "{e}");
        assert_eq!(e.contains("ended without its record"), !goes_on, "{e}");
    }
}

/// A factory that lost its `instance.env` alone: its status reads as before, and
/// only its limit says that it never came up. The way that the drain names, a
/// stop and then a destroy, goes to its end, and nowhere while a cycle shows.
#[tokio::test]
async fn a_factory_that_lost_its_settings_alone_is_drained_stopped_and_destroyed() {
    let lost = || {
        let f = says_drained();
        f.answer("tehas@a limit --json", &[no_instance_limit()]);
        f
    };
    let f = lost();
    let mut said = Vec::new();
    drain(&f, &f, "a", DRAIN_FOR, &mut |l: &str| {
        said.push(l.to_owned())
    })
    .await
    .unwrap();
    assert!(said[0].contains("stop and destroy it"), "{said:?}");
    let e = destroy(&f, &f, "a", true, &mut quiet()).await.unwrap_err();
    assert!(e.contains("industry factory stop a"), "{e}");
    stop(&f, &f, "a", asked(None), &mut quiet()).await.unwrap();
    destroy(&f, &f, "a", true, &mut quiet()).await.unwrap();
    assert_eq!(f.port().presence(&a()), Presence::Missing);

    let f = lost();
    lists(&f, &[look(CYCLE)]);
    let e = stop(&f, &f, "a", asked(None), &mut quiet()).await;
    assert!(e.unwrap_err().contains("#12 (tehas-cycle@12.service)"));
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
}

/// A look that failed, as where a unit went while it looked, is made again, and
/// three times at most. One that answered is not, whatever it says.
#[tokio::test]
async fn a_look_that_failed_is_made_again_and_an_answer_is_taken() {
    let failed = || ran(1, b"");
    for (looks, made, says) in [
        (vec![failed(), failed(), look(&[])], 3, None),
        (vec![failed(), failed(), failed(), look(&[])], 3, Some(LOOK)),
        (
            vec![failed(), look(CYCLE), look(&[])],
            2,
            Some("#12 (tehas-cycle@12.service)"),
        ),
        (vec![ran(0, b""), look(&[])], 1, Some(LOOK)),
        (
            vec![look(CYCLE), look(&[])],
            1,
            Some("#12 (tehas-cycle@12.service)"),
        ),
    ] {
        let f = says_drained();
        lists(&f, &looks);
        let stopped = stop(&f, &f, "a", asked(None), &mut quiet()).await;
        assert_eq!(asks(&f), made, "{stopped:?}");
        assert_eq!(f.did(&Call::Stop(a())), says.is_none());
        match says {
            None => stopped.unwrap(),
            Some(says) => assert!(stopped.unwrap_err().contains(says)),
        }
    }
}

/// A factory that says it is drained and names a cycle all the same is not
/// drained: a stop refuses it, and a drain waits.
#[tokio::test(start_paused = true)]
async fn a_factory_that_names_a_cycle_is_not_drained_whatever_it_says() {
    let f = says_drained();
    let v = json!({"api": 1, "drained": true, "running": [7],
        "limit": {"state": "ok", "cycles": 0, "plan": false, "reason": "draining"}});
    f.answer("tehas@a drain", &[out(0, &v.to_string(), "")]);
    let e = stop(&f, &f, "a", asked(None), &mut quiet()).await;
    assert!(e.unwrap_err().contains("cycles still run: #7"));
    assert!(f.port().never(|c| matches!(c, Call::Stop(_))));
    let e = drain(&f, &f, "a", DRAIN_FOR, &mut quiet()).await;
    assert!(e.unwrap_err().contains("#7 still running after 30m"));
}
