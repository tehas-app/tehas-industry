//! The group rules of [`bounded::Kill`]: the tty rule decides who gets a
//! group, and the bound ends it only while the child still leads it.

use std::time::Duration;

use bounded::{Kill, Out, run};

use super::support;

/// The rule the helper holds: a [`Kill::Group`] run gives the child a group
/// of its own, a [`Kill::Child`] run never moves its child so an interrupt
/// still reaches it, and the flag answers the tty question the environment
/// would. Driven through the internal path, so it pins the rule and not
/// the terminal the test process happens to have.
#[test]
fn the_group_flag_says_who_leads_a_group() {
    let d = support::dir("flag");
    let ours = support::group_of(std::process::id()).expect("our group");
    // `$$` is the script's own pid: the child of the run. Its cat is a
    // grandchild whose stat line names the group of both, so the group is
    // compared with the script's pid, never with the cat's.
    let says = |ran: bounded::Ran| {
        let out = String::from_utf8(ran.stdout).expect("the pid and the stat");
        let (own, stat) = out.split_once('\n').expect("the two lines");
        (
            own.trim()
                .parse::<u32>()
                .unwrap_or_else(|_| panic!("a pid, not {own:?}")),
            stat.to_owned(),
        )
    };

    // A grouped group run: the child leads its own group.
    let mut c = d.script("own", "echo $$; cat /proc/self/stat");
    let ran = bounded::run_with_group(
        "own",
        &mut c,
        None,
        Duration::from_secs(10),
        Kill::Group,
        Out::Capture(1 << 20),
        true,
    )
    .expect("it exits");
    let (child, stat) = says(ran);
    assert_eq!(support::group_in(&stat), child, "the child leads its group",);

    // A group kill with no group of its own: the child stays in ours, as
    // it must with a terminal, and the bound ends it alone.
    let mut c = d.script("kept", "echo $$; cat /proc/self/stat");
    let ran = bounded::run_with_group(
        "kept",
        &mut c,
        None,
        Duration::from_secs(10),
        Kill::Group,
        Out::Capture(1 << 20),
        false,
    )
    .expect("it exits");
    let (_, stat) = says(ran);
    assert_eq!(
        support::group_in(&stat),
        ours,
        "an ungrouped child stays in our group",
    );

    // A Kill::Child run never moves its child, even asked to group: the
    // flag is a group kill's to use.
    let mut c = d.script("child", "echo $$; cat /proc/self/stat");
    let ran = bounded::run_with_group(
        "child",
        &mut c,
        None,
        Duration::from_secs(10),
        Kill::Child,
        Out::Capture(1 << 20),
        true,
    )
    .expect("it exits");
    let (_, stat) = says(ran);
    assert_eq!(
        support::group_in(&stat),
        ours,
        "a child of a Kill::Child run stays where it was",
    );
}

/// [`run`] reads the group rule from the tty probe: it agrees with the
/// probe as this test process just read it. That is all it can pin on a
/// machine; the rule itself is the test above.
#[test]
fn a_group_run_follows_the_terminal_probe() {
    let d = support::dir("probe");
    let tty = support::on_a_terminal();
    let ours = support::group_of(std::process::id()).expect("our group");

    let mut c = d.script("run", "echo $$; cat /proc/self/stat");
    let ran = run(
        "probe",
        &mut c,
        None,
        Duration::from_secs(10),
        Kill::Group,
        Out::Capture(1 << 20),
    )
    .expect("it exits");
    let out = String::from_utf8(ran.stdout).expect("the pid and the stat");
    let (own, stat) = out.split_once('\n').expect("the two lines");
    let child: u32 = own.trim().parse().expect("a pid");
    assert_eq!(
        support::group_in(stat),
        if tty { ours } else { child },
        "the run agrees with the tty probe as the tests read it",
    );
}

/// The bound ends the whole group of a script: what it started dies with
/// it, which is the drift the two copies had on.
#[test]
fn the_bound_ends_the_whole_group() {
    let d = support::dir("whole");
    let said = d.path.join("late");
    let mut c = d.script("run", "(sleep 2; touch late) & sleep 30 & wait");
    c.current_dir(&d.path);
    // Driven grouped: the group kill is what this test is about, and the
    // environment's terminal must not decide whether it gets tested. The
    // script's pipes are ours or null, so a grouped child never touches the
    // terminal and no job stops on it.
    let e = bounded::run_with_group(
        "script",
        &mut c,
        None,
        support::SHORT,
        Kill::Group,
        Out::Capture(1 << 20),
        true,
    )
    .expect_err("the sleep outlives its bound");
    assert!(e.timed_out, "{e:?}");
    // The group was killed at the bound, so the two-second sleep never
    // reached its touch. Waiting past two seconds says it is really gone,
    // not merely slow.
    std::thread::sleep(Duration::from_millis(2_200));
    assert!(!said.exists(), "a child of the group outlived the bound");
}

/// The same script under [`Kill::Child`]: the child is ended and reaped,
/// and what it started lives on to do what it was told: the caller asked
/// for no group, and the bound says nothing about a group the helper never
/// owned.
#[test]
fn a_child_run_ends_the_child_alone() {
    let d = support::dir("alone");
    let said = d.path.join("late");
    let mut c = d.script("run", "(sleep 1; touch late) & sleep 30 & wait");
    c.current_dir(&d.path);
    // A second of bound, not the short one: the child must have started its
    // background jobs before the bound ends it, and a loaded machine takes
    // longer to start a shell. The jobs, not being the child, live on and
    // make the file; the long sleep keeps the child past the bound.
    let e = run(
        "script",
        &mut c,
        None,
        Duration::from_secs(1),
        Kill::Child,
        Out::Capture(1 << 20),
    )
    .expect_err("the sleep outlives its bound");
    assert!(e.timed_out, "{e:?}");
    assert!(
        support::waits_for(&said, Duration::from_secs(4)),
        "the group went down with a child a Kill::Child run does not own",
    );
}

/// With a terminal the child is given no group. One that made itself the
/// leader of a group, as `timeout` does, is ended with all it started, at the
/// bound and past the cap alike: nothing else would end that.
#[test]
fn a_child_that_leads_a_group_of_its_own_making_is_ended_with_it() {
    for (name, talk) in [("bound", ""), ("cap", "head -c 9000 /dev/zero >&2;")] {
        let d = support::dir(name);
        let mut c = d.script(
            "run",
            &format!("exec setsid sh -c '(sleep 2; touch late) & {talk} sleep 30 & wait'"),
        );
        c.current_dir(&d.path);
        let ran = bounded::run_with_group(
            "script",
            &mut c,
            None,
            Duration::from_secs(1),
            Kill::Group,
            Out::Capture(1000),
            false,
        );
        assert!(ran.is_err(), "{name}: {ran:?}");
        std::thread::sleep(Duration::from_secs(3));
        assert!(!d.path.join("late").exists(), "{name}: it went on");
    }
}
