//! The timers of a factory whose upgrade was interrupted, and what a person
//! reads of them.

use super::*;

/// The line that starts a factory's timers and paths.
const START: &str = "xargs -r systemctl --user start";

/// What goes before the next command while a step may be at work.
fn wait_for_steps() -> String {
    let see = provision::at_work_in(None, "a");
    format!("wait until `{see}` prints nothing, as each line of it is a step at work, then run ")
}

/// An upgrade that an interrupt meets in the setup, with `left` of the time
/// after it. A machine that `hangs` does so at the timers.
async fn interrupted_in_setup(left: Option<Duration>, hangs: bool) -> (Fake, String) {
    let run = async |hangs: Option<usize>| {
        let f = upgradable("v2.30.0", "v2.31.0");
        publish(&f, "v2.31.0");
        *f.left.lock().unwrap() = left;
        let cut = Arc::clone(&f.interrupted);
        f.port().guest(move |_, run, _, _| {
            if !run.cmd.args().iter().any(|a| a == "setup") {
                return None;
            }
            cut.store(true, Ordering::Relaxed);
            Some(ran(143, b""))
        });
        if let Some(n) = hangs {
            let fault = provision::times_out(Op::Exec);
            f.port().fail(Op::Exec, Times::After(n), fault);
        }
        let mut d = Dirs::release("v2.31.0");
        d.runs_plugins();
        let (code, e) = outcome(run_upgrade(&f, &d).await.0);
        assert_eq!(code, 1, "{e}");
        (f, e)
    };
    let (f, e) = run(None).await;
    if !hangs {
        return (f, e);
    }
    let runs = runs(&f);
    let at = runs.iter().position(started).unwrap();
    run(Some(at)).await
}

fn runs(f: &Fake) -> Vec<provision::Run> {
    let run = |c| match c {
        Call::Exec(_, run, _) => Some(run),
        _ => None,
    };
    f.port().calls().into_iter().filter_map(run).collect()
}

fn started(run: &provision::Run) -> bool {
    run.cmd.args().iter().any(|a| a.contains(START))
}

/// An interrupted upgrade leaves its factory drained and starts its timers
/// with what is left of the time, less than a step on files needs included.
/// The words say whether they run, and why not when they do not.
#[tokio::test]
async fn an_interrupted_upgrade_starts_the_timers_with_what_is_left_and_says_so() {
    let wait = wait_for_steps();
    let secs = Duration::from_secs;
    let started_words = "; its timers and paths are started";
    for (left, bound) in [(None, 240), (Some(200), 200), (Some(40), 40)] {
        let (f, e) = interrupted_in_setup(left.map(secs), false).await;
        assert!(e.contains("; the factory stays drained"), "{e}");
        assert!(e.ends_with(started_words), "{e}");
        assert_eq!(upgrade_marked(&f, "a"), Ok(true), "{e}");
        let runs = runs(&f);
        let timers: Vec<_> = runs.iter().filter(|r| started(r)).collect();
        assert_eq!(timers.len(), 1);
        assert_eq!(timers[0].within, provision::Bound::Within(secs(bound)));
    }
    let (f, e) = interrupted_in_setup(Some(secs(0)), false).await;
    assert!(!runs(&f).iter().any(started), "{e}");
    assert!(
        e.ends_with(&format!(
            "; starting its timers and paths failed too: start the enabled timers and paths: \
                 not begun, with 0 seconds left after the interrupt; a step may still be at work \
                 in the machine; what was done till then stays as it is. Next: {wait}the same \
                 command again"
        )),
        "{e}"
    );
    let (f, e) = interrupted_in_setup(Some(secs(200)), true).await;
    assert_eq!(runs(&f).iter().filter(|r| started(r)).count(), 1, "{e}");
    assert!(
        e.contains(
            "; starting its timers and paths failed too: start the enabled timers and paths: "
        ),
        "{e}"
    );
    assert!(e.ends_with("no answer in 200s"), "{e}");
}

/// An interrupt comes while a step of the upgrade itself hangs, its update or
/// its setup: once the time after it is over no step begins, and the last words
/// are the command that goes on. With no interrupt the update keeps its bound.
#[tokio::test]
async fn a_hang_in_a_step_of_an_upgrade_is_told_of_when_the_time_is_over() {
    let wait = wait_for_steps();
    let to = "v2.31.0";
    let run = async |hang: Option<(usize, usize)>| {
        let f = upgradable("v2.30.0", to);
        publish(&f, to);
        *f.left.lock().unwrap() = Some(Duration::ZERO);
        if let Some((calls, runs)) = hang {
            *f.cut_after.lock().unwrap() = Some(calls);
            let fault = provision::times_out(Op::Exec);
            f.port().fail(Op::Exec, Times::After(runs), fault);
        }
        let mut d = Dirs::release(to);
        d.runs_plugins();
        let done = outcome(run_upgrade(&f, &d).await.0);
        (f, done)
    };
    let (whole, done) = run(None).await;
    assert_eq!(done, (0, String::new()));
    let calls = whole.calls();
    for part in [update_cmd(to), "/bin/tehas setup ".to_owned()] {
        let at = at(&calls, &part);
        let nth = runs(&whole)
            .iter()
            .position(|r| common::words(r).contains(&part))
            .unwrap();
        let (f, (code, e)) = run(Some((at + 1, nth))).await;
        assert_eq!(code, 1, "{e}");
        assert_eq!(
            runs(&f).len(),
            nth + 1,
            "{part}: a step began after it: {e}"
        );
        assert_eq!(
            runs(&f)[nth].within,
            provision::Bound::Within(Duration::from_secs(10_800))
        );
        assert!(e.contains("no answer in 10800s"), "{e}");
        // While it may be at work no undrain is offered.
        assert!(
            e.contains("; the factory stays drained until an upgrade succeeds;"),
            "{e}"
        );
        assert!(!e.contains("undrain"), "{e}");
        assert!(
            e.contains("; a step may still be at work in the machine")
                && e.ends_with(&format!(". Next: {wait}the same command again")),
            "{e}"
        );
        assert_eq!(upgrade_marked(&f, "a"), Ok(true), "{e}");
    }
}

/// The first push of an upgrade is refused while a `tehas setup` is at work, and
/// so is the update of one without a drain, which pushes nothing. The words end
/// with what to wait for, after what is said of the drain.
#[tokio::test]
async fn an_upgrade_begins_nothing_beside_a_setup_at_work() {
    let to = "v2.31.0";
    let why = "a `tehas setup` that an earlier run began is still at work in a";
    let past = provision::past_a_setup(None, "a");
    let f = upgradable("v2.30.0", to);
    publish(&f, to);
    let fault = provision::Fault::Refused(provision::Refusal::Setup, provision::Said::new(why));
    f.port().fail(Op::Push, Times::Nth(0), fault.clone());
    let mut d = Dirs::release(to);
    d.runs_plugins();
    let (code, e) = outcome(run_upgrade(&f, &d).await.0);
    assert_eq!(code, 1, "{e}");
    assert!(
        e.contains(&format!(
            ": {why}. {}; ",
            past.split(". Next").next().unwrap()
        )),
        "{e}"
    );
    assert!(
        e.contains("; a drain stays; the factory stays drained until an upgrade succeeds"),
        "{e}"
    );
    // No cycle is to begin beside it.
    assert!(!e.contains("factory undrain"), "{e}");
    // Nor with the plugins switched off, which a create switches on.
    let (f, plugged) = upgradable_with_a_plugin();
    f.port().fail(Op::Push, Times::Nth(0), fault);
    let (code, e) = outcome(run_tag(&f, &plugged, to).await.0);
    assert_eq!(code, 1, "{e}");
    let create = "an undrain does not switch them on: sudo industry factory create a does. Next: ";
    assert!(e.contains(create), "{e}");
    assert!(!e.contains("factory undrain"), "{e}");
    assert!(
        e.ends_with(". Next: wait until the setup has ended, then run the same command again"),
        "{e}"
    );
    let f = upgradable("v2.30.0", to);
    publish(&f, to);
    let (code, e) = outcome(run_upgrade(&f, &d).await.0);
    assert_eq!((code, e), (0, String::new()));
    let pushes: Vec<bool> = f
        .port()
        .calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::Push(_, _, to, _) => Some(to.after_setup),
            _ => None,
        })
        .collect();
    assert!(pushes[0] && !pushes[1..].contains(&true), "{pushes:?}");
    let update = update_cmd(to);
    let run = runs(&f)
        .into_iter()
        .find(|r| common::words(r).contains(&update));
    assert_eq!(run.unwrap().setup, Some(provision::OfSetup::After));
}

/// An interrupt ends the wait for the poll that confirms an undrain, long before
/// its four minutes.
#[tokio::test(start_paused = true)]
async fn an_interrupt_ends_the_wait_for_the_poll_after_an_undrain() {
    let f = Fake::default();
    f.answer("tehas@a limit --json", &[a_drain()]);
    f.answer(
        "tehas@a status --json",
        &[before_the_clear(no_status_limit())],
    );
    let began = tokio::time::Instant::now();
    let cut = Arc::clone(&f.interrupted);
    let after = async {
        tokio::time::sleep(Duration::from_secs(20)).await;
        cut.store(true, Ordering::Relaxed);
        std::future::pending::<()>().await;
    };
    let mut say = quiet();
    let e = tokio::select! {
        done = undrain(&f, &f, "a", &mut say) => done.unwrap_err(),
        () = after => unreachable!(),
    };
    let took = tokio::time::Instant::now() - began;
    assert!(took < Duration::from_secs(21), "{took:?}");
    assert!(
        e.starts_with(
            "interrupted while the undrain waited for a poll: `tehas limit` shows no hold, but no \
             poll has written its status since the clear, so the undrain is not confirmed: "
        ),
        "{e}"
    );
    names_the_timer(&e);
}

/// What makes a run fail.
type Fails<'a> = &'a dyn Fn(&Fake);

/// The last sentence of a way back that was given no tag names the command with
/// the tag, as without it the way up may be taken again: beside a setup at
/// work, a step at work, and kept files that a failure left. With the tag given
/// it is the same command.
#[tokio::test]
async fn the_last_words_of_a_way_back_name_the_command_with_its_tag() {
    let to = BACK_TO_TWO_ONE;
    let why = provision::Said::new("a `tehas setup` is at work");
    let setup = provision::Fault::Refused(provision::Refusal::Setup, why);
    let tagged = format!("run sudo industry factory upgrade a --tag {to}");
    for given in [false, true] {
        let run = async |fail: &dyn Fn(&Fake)| {
            let (f, mut d) = before_the_way_back(&upstream_block(), to);
            if !given {
                // The file names the older release already.
                let a = d.settings.factories.get_mut("a").unwrap();
                to.clone_into(&mut a.tag);
                let file = d.repo.join("factories/a/factory.toml");
                let toml = std::fs::read_to_string(&file).unwrap();
                std::fs::write(file, toml.replace(ON_TWO_TWO, to)).unwrap();
            }
            fail(&f);
            let tag = given.then_some(to);
            (outcome(run_at(&f, &d, false, tag).await.0), f)
        };
        let ((code, e), whole) = run(&|_| {}).await;
        assert_eq!(code, 0, "{e}");
        let update = update_cmd(to);
        let turn = runs(&whole)
            .iter()
            .position(|r| common::words(r).contains(&update))
            .unwrap();
        let hung = || provision::times_out(Op::Exec);
        let same = "run the same command again";
        let fails: [(Fails<'_>, &str); 3] = [
            (
                &|f| {
                    f.port().fail(Op::Push, Times::Nth(0), setup.clone());
                },
                same,
            ),
            (
                &|f| {
                    f.port().fail(Op::Exec, Times::Nth(turn), hung());
                },
                same,
            ),
            (&|f| putting_back_fails(f, to), "run the upgrade again"),
        ];
        for (fail, with_tag) in fails {
            let ((code, e), _) = run(fail).await;
            assert_eq!(code, 1, "{e}");
            let (_, next) = e.rsplit_once(". Next: ").unwrap();
            let last = if given { with_tag } else { tagged.as_str() };
            assert!(next.ends_with(last), "{e}");
            assert!(given || !e.contains("run the same command again"), "{e}");
        }
    }
}
