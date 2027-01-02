//! The putting back of a create or upgrade that failed or was interrupted: how
//! long it takes, what is left on the machine, and what a person reads.

use super::*;
use provision::create::{EMPTY_GONE_SH, MOVE_BACK_SH};
use provision::{
    AFTER_INTERRUPT, AFTER_SETUP_SH, ALONE_SH, MachineState as _, OfSetup, PUT_BACK_BOUND, SETUP_SH,
};
use std::io::{BufRead as _, Write as _};

/// Where the previous files are kept on the machine, the factory's and the
/// client's.
const KEPT: &str = "/home/tehas/.config/tehas/industry-kept";
const CLIENT_KEPT: &str = "/etc/tehas/upstream-kept";

/// What a create that had run its plugins part says of it.
const ROOT_STANDS: &str = "; the root's unit carries what the plugins slice of tehas v2.31.0 \
    rendered, and the plugins part has left the adapter host and the operator installed, with \
    their units until the create or upgrade is run again, which puts it right";

/// What goes before the next command while a step may be at work.
fn wait_for_steps(project: Option<&str>) -> String {
    let see = provision::at_work_in(project, "acme-web");
    format!("wait until `{see}` prints nothing, as each line of it is a step at work, then run ")
}

/// What is said when a step may still be at work.
const STILL: &str = "; a step may still be at work in the machine";

/// The command that shows a person these places on the machine.
fn look(places: &[&str]) -> String {
    provision::look_in(None, "acme-web", places)
}

/// The commands the machine was asked to run, in order.
fn commands(fake: &Fake) -> Vec<Run> {
    let run = |c| match c {
        Call::Exec(_, run, _) => Some(run),
        _ => None,
    };
    fake.port.calls().into_iter().filter_map(run).collect()
}

/// The commands asked since the interrupt, the one it met first.
fn since(fake: &Fake) -> Vec<Run> {
    let before = &fake.port.calls()[..fake.met.get().unwrap()];
    let before = before.iter().filter(|c| matches!(c, Call::Exec(..)));
    commands(fake).split_off(before.count())
}

/// The turn of the first command whose line has `part` in a run of its own.
fn turn_of(
    machine: &impl Fn() -> Fake,
    run: &impl Fn(&Fake) -> Result<(), String>,
    part: &str,
) -> usize {
    let fake = machine();
    let _ = run(&fake);
    let lines: Vec<String> = commands(&fake).iter().map(command_line).collect();
    1 + call_at(&lines, part)
}

/// A factory whose client's files are root's on the machine too, to be made
/// again: a failure puts both groups back.
fn with_client_files(d: &Dirs) -> (Fake, settings::Settings) {
    let (fake, s) = on_the_key_path(d);
    holding_client_files(&fake);
    *fake.words.borrow_mut() = Some(upstream_open());
    (fake, s)
}

/// The machine of `old` as it is once it answers again.
fn awake(old: &Fake) -> Fake {
    let fake = Fake::default();
    publish_checked(&fake);
    *fake.words.borrow_mut() = old.words.borrow().clone();
    for (p, b) in old.port.files(&target()) {
        fake.port.file(&target(), &p, &b);
    }
    fake.guest.lock().unwrap().dirs = old.guest.lock().unwrap().dirs.clone();
    fake
}

/// What came of a run that was interrupted on a machine that then hung: it
/// ended in time, left each previous file in its place or among the kept ones,
/// and told of every place that still holds some.
fn in_time_and_told(fake: &Fake, before: &[(String, String)], e: &str, context: &str) {
    let wait = wait_for_steps(None);
    let spent = fake.spent();
    assert!(spent <= AFTER_INTERRUPT, "{context}: {spent:?}: {e}");
    for run in &since(fake)[1..] {
        let line = command_line(run);
        assert!(!line.contains(" start"), "{context}: it started {line}");
        if run.alone {
            assert!(run.guest_limit.is_some(), "{context}: no limit: {line}");
        }
    }
    let now = [CONFIG, "/etc/tehas"].map(|d| fake.files_under(d)).concat();
    for (path, text) in before {
        let there = now.iter().any(|(p, t)| {
            let p = p
                .replace("/industry-kept/", "/")
                .replace("/upstream-kept/", "/upstream/");
            p == *path && t == text
        });
        assert!(there, "{context}: {path} is lost: {now:#?}");
    }
    for place in [KEPT, CLIENT_KEPT] {
        if fake.paths().iter().any(|p| p.starts_with(place)) {
            assert!(e.contains(place), "{context}: {place} is not named: {e}");
            let (said, next) = e.rsplit_once(". Next: ").unwrap();
            let waits = next.strip_prefix(&wait);
            // An upgrade adds what to wait for at its own end.
            let told = said.contains(STILL) && !e.contains("run the upgrade again");
            assert_eq!(waits.is_some(), told, "{context}: {e}");
            let next = waits.unwrap_or(next);
            assert!(next.starts_with(&look(&[])), "{context}: {e}");
        }
    }
}

/// Wherever an interrupt meets a create or an upgrade from its keeping of the
/// previous files on, and whenever the machine then hangs, all that still
/// speaks to the machine ends within its share of the time, and the words tell
/// where the files are. The next create refuses and names the kept ones.
#[test]
fn a_machine_that_hangs_after_an_interrupt_ends_in_time_with_every_file_told_of() {
    let d = Dirs::new();
    let mut hung = 0;
    for (upgrade, refused) in [(false, false), (true, false), (false, true)] {
        let machine = || {
            let fake = running_factory();
            if refused {
                fake.exits(SETUP, 78, REFUSED);
            }
            fake
        };
        let run = |fake: &Fake| push_again(fake, &d, upgrade);
        let before = running_factory().files_under(CONFIG);
        let first = turn_of(&machine, &run, &format!("mkdir -m 700 -- {KEPT}"));
        let setup = turn_of(&machine, &run, SETUP);
        for at in first.. {
            let cut = |hangs: Option<usize>| {
                let fake = machine();
                fake.guest.lock().unwrap().cut = Some((at, true));
                if let Some(n) = hangs {
                    fake.hang_after(n);
                }
                let done = run(&fake);
                (fake, done)
            };
            let (whole, _) = cut(None);
            if whole.met.get().is_none() {
                break;
            }
            let all = commands(&whole).len();
            for n in all + 1 - since(&whole).len()..all {
                let (fake, done) = cut(Some(n));
                let context = format!("upgrade {upgrade}, cut at {at}, hung after {n}");
                let e = done.unwrap_err();
                // Once tehas took the new files the previous ones are not wanted.
                let wanted: &[_] = if at > setup { &[] } else { &before };
                in_time_and_told(&fake, wanted, &e, &context);
                hung += 1;
                if fake.paths().iter().any(|p| p.starts_with(KEPT)) {
                    let fake = awake(&fake);
                    let e = run_create(&fake, &d, &d.release()).unwrap_err();
                    let says = format!(
                        "Where that run said to put them back, put them back in {CONFIG}; where it said \
                 nothing, as one that was killed, compare them with the files in place first. Then \
                 remove {KEPT}, and run the same command again"
                    );
                    assert!(e.contains(&says), "{context}: {e}");
                }
            }
        }
    }
    assert!(hung > 20, "the machine hung {hung} times alone");
}

/// The first create of a factory takes away what it pushed and then lists what
/// is there: a machine that hangs in either ends it in time too, and it says
/// that the removal failed.
#[test]
fn a_hang_while_a_first_create_is_taken_back_ends_in_time_and_is_said() {
    let may = may_have_started();
    let wait = wait_for_steps(None);
    let d = Dirs::new();
    let run = |fake: &Fake| run_create(fake, &d, &d.release()).map(drop);
    let at = turn_of(&homeless_release_machine, &run, SETUP);
    let hung = |n: Option<usize>| {
        let fake = homeless_release_machine();
        fake.guest.lock().unwrap().cut = Some((at, true));
        if let Some(n) = n {
            fake.hang_after(n);
        }
        let e = run(&fake).unwrap_err();
        (fake, e)
    };
    let (whole, e) = hung(None);
    assert!(e.contains("; nothing was there before, so the files pushed and ~/.config/tehas are"));
    let after = since(&whole);
    let last = command_line(after.last().unwrap());
    assert!(last.starts_with("find "), "{last}");
    for n in at..at + after.len() - 1 {
        let (fake, e) = hung(Some(n));
        in_time_and_told(&fake, &[], &e, &format!("hung after {n}"));
        assert_eq!(since(&fake).len(), n - at + 2, "hung after {n}");
        assert!(
            e.contains("; removing the files pushed failed too ("),
            "{e}"
        );
        let again = "sudo industry factory create acme-web";
        // The last one only looks, and leaves nothing at work.
        let end = if n == at + after.len() - 2 {
            format!("{may}. Next: {again}")
        } else {
            format!("{STILL}{may}. Next: {wait}{again}")
        };
        assert!(e.ends_with(&end), "{e}");
    }
}

/// The same with the client's files beside the factory's: from the setup on
/// the hang meets each of the steps of both.
#[test]
fn a_hang_among_the_client_s_files_ends_in_time_with_both_places_told_of() {
    let d = Dirs::new();
    let machine = || with_client_files(&d).0;
    let (_, s) = with_client_files(&d);
    let run = |fake: &Fake| run_create(fake, &d, &s).map(drop);
    let whole = machine();
    let before = [CONFIG, CLIENT_DIR].map(|d| whole.files_under(d)).concat();
    let at = turn_of(&machine, &run, SETUP);
    whole.guest.lock().unwrap().cut = Some((at, true));
    let e = run(&whole).unwrap_err();
    assert!(
        e.contains("the client's files are as they were before the run"),
        "{e}"
    );
    let after = since(&whole).len();
    assert_eq!(after, 7, "the setup, three steps for each group");
    let mut both = 0;
    for n in at..at + after - 1 {
        let fake = machine();
        fake.guest.lock().unwrap().cut = Some((at, true));
        fake.hang_after(n);
        let e = run(&fake).unwrap_err();
        in_time_and_told(&fake, &before, &e, &format!("hung after {n}"));
        both += usize::from(e.contains(&format!("{},", look(&[KEPT, CLIENT_KEPT]))));
    }
    assert_eq!(both, 3, "hung among the factory's own files");
}

/// What a create says of a step of its own that hangs, met by an interrupt.
const HUNG: &str = "incus: no answer in 10800s";

/// Wherever a machine hangs in a create, or in an upgrade's install, and the
/// interrupt comes while that call runs: it ends with the time after the
/// interrupt, no step begins after it, and the last words are the one command
/// that comes next.
#[test]
fn a_machine_that_hangs_in_any_step_is_told_of_when_the_time_is_over() {
    let d = Dirs::new();
    let (_, s) = with_client_files(&d);
    let client = |fake: &Fake| run_create(fake, &d, &s).map(drop);
    let again = |upgrade| move |fake: &Fake, d: &Dirs| push_again(fake, d, upgrade);
    let first = |fake: &Fake, d: &Dirs| run_create(fake, d, &d.release()).map(drop);
    let held = || with_client_files(&d).0;
    let (create, upgrade) = (again(false), again(true));
    let mut over = 0;
    type Machines<'a> = &'a dyn Fn() -> Fake;
    type Work<'a> = &'a dyn Fn(&Fake) -> Result<(), String>;
    let roads: [(&str, Machines, Work, bool); 4] = [
        ("create", &running_factory, &|f| create(f, &d), false),
        ("upgrade", &running_factory, &|f| upgrade(f, &d), true),
        (
            "first create",
            &homeless_release_machine,
            &|f| first(f, &d),
            false,
        ),
        ("with a client", &held, &client, false),
    ];
    for (road, machine, run, upgrades) in roads {
        let whole = machine();
        let before = [CONFIG, CLIENT_DIR].map(|d| whole.files_under(d)).concat();
        run(&whole).unwrap();
        let lines: Vec<String> = commands(&whole).iter().map(command_line).collect();
        let setup = call_at(&lines, SETUP);
        for (n, line) in lines.iter().enumerate() {
            let fake = machine();
            fake.hang_after(n);
            fake.cut_in_hang.set(true);
            let done = run(&fake);
            let context = format!("{road}, hung in {line:?}");
            assert!(fake.spent() <= AFTER_INTERRUPT, "{context}: {done:?}");
            if fake.left() != Some(Duration::ZERO) {
                continue;
            }
            over += 1;
            let e = done.unwrap_err();
            assert_eq!(since(&fake).len(), 1, "{context}: {e}");
            let wanted: &[_] = if n > setup { &[] } else { &before };
            in_time_and_told(&fake, wanted, &e, &context);
            if !upgrades {
                assert!(
                    e.contains("; a step may still be at work in the machine"),
                    "{context}: {e}"
                );
                assert_eq!(e.matches(". Next: ").count(), 1, "{context}: {e}");
            }
        }
    }
    assert!(over > 40, "{over}");
}

/// The words of a hang in the setup and in a step before any file is kept.
#[test]
fn a_hang_in_a_step_of_a_create_names_what_stands_and_the_next_command() {
    let may = may_have_started();
    let wait = wait_for_steps(None);
    let d = Dirs::new();
    let run = |fake: &Fake| run_create(fake, &d, &d.release()).map(drop);
    let hung = |part: &str| {
        let fake = running_factory();
        fake.hang_after(turn_of(&running_factory, &run, part) - 1);
        fake.cut_in_hang.set(true);
        run(&fake).unwrap_err()
    };
    assert_eq!(
        hung(SETUP),
        format!(
            "tehas setup: {HUNG}{STILL}; putting the previous files back failed too (remove the \
             files this run pushed: not begun, with 0 seconds left after the interrupt): what is \
             not back of instance, env, instance-dir is in {KEPT} on acme-web{may}. Next: \
             {wait}{}, which shows what is kept there: put it back or remove it, remove the \
             place, and run the create again",
            look(&[KEPT])
        )
    );
    let e = hung(&format!("sh {RELEASE_FOLDER}/install"));
    assert!(
        e.ends_with(&format!(
            "{HUNG}{STILL}; remove the release directory: not begun, with 0 seconds left after \
             the interrupt; what was done till then stays as it is. Next: {wait}sudo industry \
             factory create acme-web"
        )),
        "{e}"
    );
}

/// A write that another step on the same files keeps waiting ends the create,
/// which names the machine and what to do; so does one that puts files back.
#[test]
fn a_step_kept_waiting_by_another_one_says_so() {
    let may = may_have_started();
    let d = Dirs::new();
    let fake = with_client_files(&d).0;
    let (_, s) = with_client_files(&d);
    let held = "another step on these files has not ended on acme-web";
    let fault = MachineFault::Refused(Refusal::Held, Said::new(held));
    fake.port.fail(MachineOp::Put, Times::Nth(1), fault);
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert!(
        e.starts_with(&format!(
            "push the tokens: {held}: wait for its end, then run the command again; the previous \
             files are back in place"
        )),
        "{e}"
    );
    // With the client's files too, which would go back next.
    let machine = || {
        let fake = with_client_files(&d).0;
        fake.exits(SETUP, 78, REFUSED);
        fake
    };
    let run = |fake: &Fake| run_create(fake, &d, &s).map(drop);
    let fake = machine();
    let at = turn_of(&machine, &run, SETUP);
    let fault = MachineFault::Refused(Refusal::Held, Said::new(held));
    fake.port.fail(MachineOp::Exec, Times::Nth(at), fault);
    let e = run(&fake).unwrap_err();
    assert!(
        e.contains(&format!(
            "failed too (remove the files this run pushed: {held}): what"
        )),
        "{e}"
    );
    assert!(e.contains(&format!("{STILL}{may}")), "{e}");
    assert_eq!(
        commands(&fake).len(),
        at + 1,
        "no step on the files after it"
    );
}

/// A machine that answers slowly takes no more than the share either: what
/// there is no time left for is not begun, and said.
#[test]
fn slow_steps_share_the_time_after_an_interrupt() {
    let d = Dirs::new();
    let (_, s) = with_client_files(&d);
    let machine = || with_client_files(&d).0;
    let run = |fake: &Fake| run_create(fake, &d, &s).map(drop);
    let before = [CONFIG, CLIENT_DIR]
        .map(|d| machine().files_under(d))
        .concat();
    let at = turn_of(&machine, &run, SETUP);
    let mut cut_short = 0;
    for pace in [20, 80, 100, 120, 145, 149] {
        let fake = machine();
        fake.guest.lock().unwrap().cut = Some((at, true));
        fake.guest.lock().unwrap().pace = Duration::from_secs(pace);
        let e = run(&fake).unwrap_err();
        in_time_and_told(&fake, &before, &e, &format!("{pace} s a step"));
        cut_short += usize::from(e.contains("failed too"));
        assert_eq!(e.contains("failed too"), pace >= 100, "{pace}: {e}");
    }
    assert_eq!(cut_short, 4);
}

/// With less left than a step's limit in the machine needs, no step on the
/// files begins, and the words say so.
#[test]
fn with_eighty_seconds_left_no_step_on_the_files_begins() {
    let may = may_have_started();
    let d = Dirs::new();
    let run = |fake: &Fake| run_create(fake, &d, &d.release()).map(drop);
    let at = turn_of(&running_factory, &run, SETUP);
    for (left, begins) in [(80, false), (90, false), (91, true)] {
        let fake = running_factory();
        fake.gone.set(AFTER_INTERRUPT - Duration::from_secs(left));
        fake.guest.lock().unwrap().cut = Some((at, true));
        let e = run(&fake).unwrap_err();
        assert_eq!(since(&fake).len() > 1, begins, "{left}: {e}");
        if !begins {
            assert_eq!(
                e,
                format!(
                    "tehas setup: exit 143: the machine said \"ended by a signal\"; putting the previous files back \
                     failed too (remove the files this run pushed: not begun, with {left} seconds \
                     left after the interrupt): what is not back of instance, env, instance-dir is \
                     in {KEPT} on acme-web{may}. Next: {}, which shows what \
                     is kept there: put it back or remove it, remove the place, and run the create \
                     again",
                    look(&[KEPT])
                )
            );
        }
    }
}

/// With no interrupt a run of the putting back has four minutes, 150 seconds
/// of them in the machine, and after one that ended by its time none begins on
/// any file: not the client's, and not that one again when an interrupt met it.
#[test]
fn without_an_interrupt_a_hang_costs_four_minutes_and_ends_the_putting_back() {
    let d = Dirs::new();
    let (_, s) = with_client_files(&d);
    let machine = || {
        let (fake, _) = with_client_files(&d);
        fake.exits(SETUP, 78, REFUSED);
        fake
    };
    let run = |fake: &Fake| run_create(fake, &d, &s).map(drop);
    let at = turn_of(&machine, &run, SETUP);
    // The machine's own limit ends the first, the host's bound the others.
    for (by_limit, cut) in [(true, false), (false, false), (false, true)] {
        let fake = machine();
        fake.cut_in_hang.set(cut);
        if by_limit {
            fake.answers_with(
                &format!("rm -rf -- {CONFIG}/instance"),
                Ran {
                    ended: Ended::GuestLimit,
                    ..ran(124, b"", "")
                },
            );
        } else {
            fake.hang_after(at);
        }
        let e = run(&fake).unwrap_err();
        let after = &commands(&fake)[at..];
        assert_eq!(after.len(), 1, "{after:#?}");
        assert_eq!(fake.interrupted(), cut);
        assert_eq!(after[0].within, provision::Bound::Within(PUT_BACK_BOUND));
        assert_eq!(after[0].guest_limit, Some(Duration::from_secs(150)));
        assert_eq!(PUT_BACK_BOUND, Duration::from_secs(240));
        assert!(
            e.contains(&format!(
                "putting the client's files back failed too (not begun, as the run before it \
                 ended by its time): what is not back is in {CLIENT_KEPT} on acme-web"
            )),
            "{e}"
        );
        assert!(
            e.contains(&format!("{},", look(&[KEPT, CLIENT_KEPT]))),
            "{e}"
        );
    }
}

/// The factory's files that cannot be put back do not keep the client's from
/// going back: the machine answered. Both are told of.
#[test]
fn files_that_fail_with_an_answer_leave_the_other_group_to_go_back() {
    let may = may_have_started();
    let d = Dirs::new();
    let (fake, s) = with_client_files(&d);
    let before = fake.files_under(CLIENT_DIR);
    fake.exits(SETUP, 78, REFUSED);
    let back = format!("sh -c {MOVE_BACK_SH} back {KEPT}");
    fake.exits(&back, 1, "not back: the disk is full");
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert_eq!(fake.files_under(CLIENT_DIR), before, "{e}");
    assert!(
        e.ends_with(&format!(
            "putting the previous files back failed too (put the previous files back: exit 1: the machine said \"not \
             back: the disk is full\"): what is not back of instance, env, instance-dir, \
             github-app.pem, adapter-app.pem is in {KEPT} on acme-web; the client's files are as they were before \
             the run{may}{ROOT_STANDS}. Next: {}, which shows what is kept \
             there: put it back or remove it, remove the place, and run the create again",
            look(&[KEPT])
        )),
        "{e}"
    );
}

/// All files back: the words of a create name what is back, its timers and the
/// command that goes on.
#[test]
fn files_that_are_back_are_told_with_the_timers_and_the_next_command() {
    let may = may_have_started();
    let d = Dirs::new();
    let (fake, s) = with_client_files(&d);
    fake.exits(SETUP, 78, REFUSED);
    let e = run_create(&fake, &d, &s).unwrap_err();
    assert_eq!(
        e,
        format!(
            "tehas setup: exit 78: the machine said \"{REFUSED}\"; the previous files are back in place (instance, env, \
             instance-dir, github-app.pem, adapter-app.pem); the client's files are as they were before the \
             run{may}{ROOT_STANDS}. Next: sudo industry factory create \
             acme-web"
        )
    );
}

/// The steps that change a factory's files or its client's run one at a time in
/// the machine, the writes among them; the setup and the work beside them do
/// not wait for each other.
#[test]
fn every_step_on_the_files_runs_alone_and_the_setup_does_not() {
    let d = Dirs::new();
    let (fake, s) = with_client_files(&d);
    fake.exits(SETUP, 78, REFUSED);
    run_create(&fake, &d, &s).unwrap_err();
    let mut alone = 0;
    for run in commands(&fake) {
        let line = command_line(&run);
        let writes = ["install -d", "mkdir", "cp -a", "rm ", "sh -c"];
        let on_files = [CONFIG, "/etc/tehas/upstream"]
            .iter()
            .any(|p| line.contains(p));
        let on_files = on_files && writes.iter().any(|w| line.starts_with(w));
        // The parents of the client's folder are made root's, and hold no file.
        let on_files = on_files && !line.contains(PARENTS_SH);
        // What only looks waits for nobody.
        let on_files = on_files && !line.contains(provision::create::LEFT_SH);
        assert_eq!(run.alone, on_files, "{line}");
        alone += usize::from(on_files);
    }
    assert!(alone > 10, "{alone}");
    for call in fake.port.calls() {
        match call {
            Call::Put(_, to, _) => assert!(to.alone, "{to:?}"),
            Call::Push(_, _, to, _) if to.path.as_str().starts_with(CONFIG) => {
                assert!(to.alone, "{to:?}");
            }
            _ => {}
        }
    }
}

/// `script` with `args`, as a step runs it, one at a time by `lock`.
fn alone(lock: &Path, script: &str, args: &[&Path]) -> Command {
    let mut c = Command::new("sh");
    c.args(["-c", ALONE_SH, "alone"]).arg(lock).arg("60");
    c.args(["sh", "-c", script, "step"]).args(args);
    c.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    c
}

/// Wherever an interrupt meets a create that moves a factory from its key onto
/// the gateway, the factory has one of the two: its settings name the gateway
/// and setup took them, or each previous file is back, both names of the key
/// among them.
#[test]
fn a_cut_move_to_the_gateway_leaves_the_key_or_the_gateway() {
    let d = Dirs::new();
    let (mut back, mut through) = (0, 0);
    for at in 1.. {
        let (fake, s) = with_client_files(&d);
        let before = fake.files_under(CONFIG);
        fake.guest.lock().unwrap().cut = Some((at, true));
        let done = run_create(&fake, &d, &s);
        if fake.met.get().is_none() {
            break;
        }
        let env = fake.files_under(CONFIG);
        let env = env.iter().find(|(p, _)| p == LIVE_ENV).unwrap();
        if env.1.contains("TEHAS_ADAPTER_UPSTREAM=") {
            let setup = commands(&fake)
                .iter()
                .any(|r| command_line(r).contains(SETUP));
            assert!(setup, "cut at {at}: {done:?}");
            through += 1;
        } else {
            let now = fake.files_under(CONFIG);
            assert_eq!(now, before, "cut at {at}: {done:?}");
            back += 1;
        }
    }
    assert!(back > 3 && through > 0, "{back} back, {through} through");
}

/// The real script takes away the names it is given and the copies whose names
/// it knows the beginning of, and nothing beside them. A link goes itself: what
/// it names stays, a file or a folder. Run again it finds nothing and is well.
#[test]
fn the_real_removal_takes_links_and_leaves_what_they_name() {
    let home = testing::TestDir::new("keys-gone");
    let config = home.join("tehas");
    std::fs::create_dir_all(config.join("folder")).unwrap();
    let stay = [
        "env",
        "own.pem",
        "adapter-app.client-id",
        "tehas-key.x",
        "folder/key",
    ];
    let go = common::KEY_FILES;
    for n in stay.iter().chain(&go) {
        std::fs::write(config.join(n), "a key\n").unwrap();
    }
    for (link, to) in [
        ("adapter-app.pem", "own.pem"),
        (".tehas-key.0a1b2c", "folder"),
    ] {
        std::fs::remove_file(config.join(link)).unwrap();
        std::os::unix::fs::symlink(config.join(to), config.join(link)).unwrap();
    }
    let mut args = vec![config.join(".tehas-key.")];
    args.extend(go[..10].iter().map(|n| config.join(n)));
    let args: Vec<&Path> = args.iter().map(PathBuf::as_path).collect();
    for _ in 0..2 {
        let out = alone(&home, provision::create::KEYS_GONE_SH, &args)
            .output()
            .unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
        for n in go {
            assert!(config.join(n).symlink_metadata().is_err(), "{n} stands");
        }
        for n in stay {
            assert_eq!(read(config.join(n)), "a key\n");
        }
    }
}

/// A home with the three files `names` kept aside and new ones in place.
fn kept_home(names: &[&str]) -> (testing::TestDir, PathBuf, PathBuf) {
    let home = testing::TestDir::new("put-back");
    let (to, from) = (home.join("tehas"), home.join("tehas/industry-kept"));
    std::fs::create_dir_all(&from).unwrap();
    for n in names {
        std::fs::write(from.join(n), format!("previous {n}\n")).unwrap();
        std::fs::write(to.join(n), "pushed\n").unwrap();
    }
    (home, to, from)
}

fn read(p: PathBuf) -> String {
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The real scripts, run as after a cut: names that are back already count, a
/// name in neither place is named with the others moved, and a place that is
/// gone counts as removed.
#[test]
fn putting_back_twice_gives_the_same_as_once() {
    let names = ["instance", "env", "a b"];
    let args = |from: &Path, to: &Path| {
        let mut args = vec![from.to_owned(), to.to_owned()];
        args.extend(names.map(PathBuf::from));
        args
    };
    let run = |home: &Path, script: &str, args: &[PathBuf]| {
        let args: Vec<&Path> = args.iter().map(PathBuf::as_path).collect();
        let out = alone(home, script, &args).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code(), said)
    };
    let good = (Some(0), String::new());
    // Cut after each number of names.
    for moved in 0..=names.len() {
        let (home, to, from) = kept_home(&names);
        for n in &names {
            std::fs::remove_file(to.join(n)).unwrap();
        }
        for n in &names[..moved] {
            std::fs::rename(from.join(n), to.join(n)).unwrap();
        }
        let args = args(&from, &to);
        for _ in 0..2 {
            assert_eq!(run(&home, MOVE_BACK_SH, &args), good, "cut after {moved}");
            for n in &names {
                assert_eq!(read(to.join(n)), format!("previous {n}\n"));
            }
        }
        for _ in 0..2 {
            assert_eq!(run(&home, EMPTY_GONE_SH, std::slice::from_ref(&from)), good);
            assert!(!from.exists());
        }
    }
    let (home, to, from) = kept_home(&names);
    for at in [&to, &from] {
        std::fs::remove_file(at.join("env")).unwrap();
    }
    let (code, said) = run(&home, MOVE_BACK_SH, &args(&from, &to));
    let missing = format!("not back in {}: env (in neither place)\n", to.display());
    assert_eq!((code, said), (Some(1), missing));
    assert_eq!(read(to.join("a b")), "previous a b\n");
    // A place that holds a file is not removed.
    std::fs::write(from.join("env"), "kept\n").unwrap();
    assert_ne!(
        run(&home, EMPTY_GONE_SH, std::slice::from_ref(&from)).0,
        Some(0)
    );
    assert_eq!(read(from.join("env")), "kept\n");
}

/// A removal that nobody waits for any more goes on in the machine: the step
/// that puts the files back waits for its end, and they are all there after it.
#[test]
fn a_removal_at_work_ends_before_the_files_go_back() {
    let names = ["instance", "env", "a b"];
    let (home, to, from) = kept_home(&names);
    let files: Vec<PathBuf> = names.iter().map(|n| to.join(n)).collect();
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    let mut rm = alone(&home, "echo at work; read -r go; rm -rf -- \"$@\"", &files)
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(rm.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line, "at work\n");
    let mut args = vec![from.as_path(), to.as_path()];
    args.extend(names.iter().map(Path::new));
    let mut back = alone(&home, MOVE_BACK_SH, &args).spawn().unwrap();
    // One that does not wait is done in this time; one that waits is not.
    for _ in 0..50 {
        if back.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    rm.stdin.take().unwrap().write_all(b"go\n").unwrap();
    assert!(rm.wait().unwrap().success());
    let out = back.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    for n in names {
        assert_eq!(read(to.join(n)), format!("previous {n}\n"));
    }
    assert_eq!(
        std::fs::read_dir(home.path()).unwrap().count(),
        1,
        "no file of the lock's"
    );
    // A step that is kept waiting past its time is not run, and tells why.
    let late = home.join("late");
    let mut long = alone(&home, "echo at work; read -r go", &[])
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(long.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let mut short = Command::new("sh");
    short
        .args(["-c", ALONE_SH, "alone"])
        .arg(home.path())
        .args(["1", "touch"]);
    assert_eq!(short.arg(&late).output().unwrap().status.code(), Some(75));
    assert!(!late.exists());
    drop(long.stdin.take());
    long.wait().unwrap();
    // The lock is free again with its step's end.
    let mut next = alone(&home, "exit 7", &[]);
    assert_eq!(next.output().unwrap().status.code(), Some(7));
}

/// A create and an upgrade that nothing stops ask the machine as often as they
/// have steps and questions. Where there is a bridge the machine is held to its
/// address on it: its device is read, the program and the address are asked for,
/// and the device is set.
#[test]
fn an_ordinary_create_or_upgrade_makes_no_call_more_or_less() {
    let d = Dirs::new();
    let count = |upgrade| {
        let fake = running_factory();
        push_again(&fake, &d, upgrade).unwrap();
        fake.port.calls().len()
    };
    let (fake, s) = with_client_files(&d);
    run_create(&fake, &d, &s).unwrap();
    assert_eq!(
        [count(false), count(true), fake.port.calls().len()],
        [47, 31, 67]
    );
}

/// The host's own runner: from the interrupt on its calls of the machine share
/// the time, and once it is over none is made.
#[test]
fn a_host_command_interrupted_long_ago_asks_no_machine() {
    let p = provision::create::OnProject::new(None);
    assert_eq!(p.left(), None);
    let long_ago = Instant::now().checked_sub(Duration::from_secs(13 * 60));
    p.interrupted.set(long_ago.unwrap()).unwrap();
    assert!(p.interrupted());
    assert_eq!(p.left(), Some(Duration::ZERO));
    let e = p.machines().exists(&target()).unwrap_err().to_string();
    assert!(
        e.contains("not asked: the time after the interrupt is over"),
        "{e}"
    );
}

/// A `tehas setup` begins under the lock on `lock`, as the machine runs it, and
/// says so; it goes on until its input ends.
fn setup_at_work(lock: &Path, script: &str) -> std::process::Child {
    let mut c = Command::new("sh");
    c.args(["-c", SETUP_SH, "setup"]).arg(lock);
    c.args(["sh", "-c", script]);
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.as_mut().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert_eq!(line, "at work\n");
    child
}

/// The first step on files of a later run, by `script`: how it ends, and
/// whether it did anything.
fn next_run(lock: &Path, script: &str) -> (Option<i32>, bool) {
    let made = lock.join("made");
    let mut c = Command::new("sh");
    c.args(["-c", script, "setup"])
        .arg(lock)
        .arg("touch")
        .arg(&made);
    let code = c.status().unwrap().code();
    (code, std::fs::remove_file(&made).is_ok())
}

/// While a setup is at work neither a step on files nor another setup begins,
/// also when it was told to end and has not; with its end they do. The steps
/// themselves keep none of the lock.
#[test]
fn a_setup_at_work_keeps_the_next_run_out() {
    let lock = testing::TestDir::new("setup-lock");
    let (free, held) = ((Some(0), true), (Some(113), false));
    assert_eq!(next_run(lock.path(), AFTER_SETUP_SH), free);
    // It takes no notice of the signal that a client hands on.
    let mut setup = setup_at_work(
        lock.path(),
        "trap '' TERM; echo at work; read -r go; exit 7",
    );
    for told in [false, true] {
        if told {
            let pid = setup.id().to_string();
            assert!(Command::new("kill").arg(&pid).status().unwrap().success());
        }
        assert_eq!(next_run(lock.path(), AFTER_SETUP_SH), held, "told: {told}");
        assert_eq!(next_run(lock.path(), SETUP_SH), held, "told: {told}");
    }
    setup.stdin.take().unwrap().write_all(b"go\n").unwrap();
    assert_eq!(setup.wait().unwrap().code(), Some(7), "its own end");
    assert_eq!(next_run(lock.path(), AFTER_SETUP_SH), free);
    assert_eq!(next_run(lock.path(), SETUP_SH), free);
    // One that is killed holds it no longer.
    let mut setup = setup_at_work(lock.path(), "echo at work; read -r go");
    setup.kill().unwrap();
    setup.wait().unwrap();
    assert_eq!(next_run(lock.path(), AFTER_SETUP_SH), free);
}

/// What a setup leaves running once it has ended does not keep the next run out.
#[test]
fn a_program_that_a_setup_left_running_holds_nothing() {
    let lock = testing::TestDir::new("setup-lock");
    let left = "sleep 60 < /dev/null > /dev/null 2>&1 & echo $! > \"$0\"; echo at work; read -r go";
    let pid = lock.join("pid");
    let script = left.replace("\"$0\"", &pid.display().to_string());
    let mut setup = setup_at_work(lock.path(), &script);
    drop(setup.stdin.take());
    setup.wait().unwrap();
    let pid = read(pid);
    let alive = |pid: &str| {
        Command::new("kill")
            .args(["-0", pid.trim()])
            .status()
            .unwrap()
    };
    assert!(alive(&pid).success(), "it runs on");
    assert_eq!(next_run(lock.path(), AFTER_SETUP_SH), (Some(0), true));
    assert_eq!(next_run(lock.path(), SETUP_SH), (Some(0), true));
    assert!(alive(&pid).success(), "it ran on all the while");
    Command::new("kill").arg(pid.trim()).status().unwrap();
}

/// On every road one run is the setup, and the first that changes anything of
/// a factory's or its client's is refused while a setup is at work: it comes
/// before the first push and before the installer.
#[test]
fn the_first_step_on_files_of_each_road_waits_for_no_setup_at_work() {
    let d = Dirs::new();
    let release = |machine: fn() -> Fake| {
        let fake = machine();
        run_create(&fake, &d, &d.release()).unwrap();
        fake
    };
    let (client, s) = with_client_files(&d);
    run_create(&client, &d, &s).unwrap();
    for (road, fake, first) in [
        (
            "a create",
            release(running_factory),
            "mktemp -d /root/tehas-release",
        ),
        (
            "a first create",
            release(homeless_release_machine),
            "mktemp -d /root/tehas-release",
        ),
        ("a create with a client", client, PARENTS_SH),
    ] {
        let runs = commands(&fake);
        let of = |setup| runs.iter().position(|r| r.setup == Some(setup)).unwrap();
        let (after, is) = (of(OfSetup::After), of(OfSetup::Is));
        assert!(
            command_line(&runs[after]).contains(first),
            "{road}: {:?}",
            runs[after]
        );
        assert!(command_line(&runs[is]).contains(SETUP), "{road}");
        assert_eq!(
            runs.iter().filter(|r| r.setup == Some(OfSetup::Is)).count(),
            1
        );
        for run in &runs[..after] {
            assert!(!run.alone, "{road}: {run:?} before it");
        }
        // Refused there, it goes no further, and says how to go on.
        let fake = if road == "a create" {
            running_factory()
        } else {
            continue;
        };
        let why = "a `tehas setup` that an earlier run began is still at work in acme-web";
        let fault = MachineFault::Refused(Refusal::Setup, Said::new(why));
        fake.port.fail(MachineOp::Exec, Times::Nth(after), fault);
        let e = run_create(&fake, &d, &d.release()).unwrap_err();
        assert_eq!(
            e,
            format!(
                "make the installer's release directory: {why}. {}",
                provision::past_a_setup(None, "acme-web")
            )
        );
        assert_eq!(commands(&fake).len(), after + 1, "nothing after it");
    }
}

/// The disk is full at each push of a create in turn: the last line names the
/// command that comes next, once, and that command ends the create.
#[test]
fn a_create_that_a_full_disk_stops_names_what_comes_next() {
    let d = Dirs::new();
    let next = ". Next: sudo industry factory create acme-web";
    let mut stopped = 0;
    loop {
        let fake = running_factory();
        let full = MachineFault::Refused(Refusal::Invalid, Said::new("the disk is full"));
        fake.port.fail(MachineOp::Push, Times::Nth(stopped), full);
        let Err(e) = run_create(&fake, &d, &d.release()) else {
            break;
        };
        assert!(e.contains("the disk is full"), "push {stopped}: {e}");
        assert!(e.ends_with(next), "push {stopped}: {e}");
        assert_eq!(e.matches(". Next: ").count(), 1, "push {stopped}: {e}");
        run_create(&fake, &d, &d.release()).unwrap_or_else(|e| panic!("push {stopped}: {e}"));
        stopped += 1;
    }
    assert!(
        stopped > 1,
        "the release and a file of the factory: {stopped}"
    );
}

/// The timers that a create may have started are told of from the beginning of
/// `tehas setup` on, also when a step after it fails; before it none is
/// started, an interrupt right before it included.
#[test]
fn a_create_tells_what_it_did_to_the_timers_by_whether_setup_began() {
    let may = may_have_started();
    let d = Dirs::new();
    let run = |fake: &Fake| run_create(fake, &d, &d.release()).map(drop);
    let at = turn_of(&running_factory, &run, SETUP);
    let cut = |turn: usize| {
        let fake = running_factory();
        fake.guest.lock().unwrap().cut = Some((turn, true));
        run(&fake).unwrap_err()
    };
    let none = "; this run started no timers. Next: ";
    // The plugins come between the push and the setup.
    let (_, client) = with_client_files(&d);
    let on_client = |fake: &Fake| run_create(fake, &d, &client).map(drop);
    let held = || with_client_files(&d).0;
    let plugins = turn_of(&held, &on_client, "bootstrap.sh plugins");
    let fake = held();
    let refused = MachineFault::Refused(Refusal::Invalid, Said::new("exit 1: no room"));
    fake.port
        .fail(MachineOp::Exec, Times::Nth(plugins - 1), refused);
    let e = on_client(&fake).unwrap_err();
    assert!(e.contains(none) && !e.contains(&may), "{e}");
    let e = cut(at);
    assert!(
        e.contains(&format!("{may}. Next: ")) && !e.contains(none),
        "{e}"
    );
    let fake = running_factory();
    fake.exits(&format!("rm -rf -- {KEPT}"), 1, "the disk is full");
    let e = run(&fake).unwrap_err();
    assert!(
        e.ends_with(&format!(
            "the new files are in place, and copies of the previous ones may be left in {KEPT} on \
             acme-web{may}. Next: {}, which shows what is kept there: remove {KEPT}, as the files \
             in place are the good ones and the copies may be partial, and run the create again",
            look(&[KEPT])
        )),
        "{e}"
    );
}

/// A keep step that is cut leaves the good files in place and a copy that may be
/// partial: the words say to remove the copy, and never to put it back.
#[test]
fn a_copy_that_was_cut_is_to_be_removed_and_not_put_back() {
    let wait = wait_for_steps(None);
    let d = Dirs::new();
    let (_, s) = with_client_files(&d);
    let own = |fake: &Fake| run_create(fake, &d, &d.release()).map(drop);
    let client = |fake: &Fake| run_create(fake, &d, &s).map(drop);
    let held = || with_client_files(&d).0;
    let good = "as the files in place are the good ones and the copies may be partial";
    let hung = |machine: &dyn Fn() -> Fake, run: &dyn Fn(&Fake) -> Result<(), String>, part| {
        let whole = machine();
        run(&whole).unwrap();
        let lines: Vec<String> = commands(&whole).iter().map(command_line).collect();
        let fake = machine();
        fake.hang_after(call_at(&lines, part));
        fake.cut_in_hang.set(true);
        run(&fake).unwrap_err()
    };
    let ends = |e: &str, places: &[&str], what: &str| {
        let next = format!(
            ". Next: {wait}{}, which shows what is kept there: {what}, and run the create again",
            look(places)
        );
        assert!(e.ends_with(&next), "{e}");
    };
    let e = hung(&running_factory, &own, "cp -a -- /home/tehas");
    ends(&e, &[KEPT], &format!("remove {KEPT}, {good}"));
    assert!(!e.contains("put it back"), "{e}");
    let e = hung(&held, &client, "cp -a -- /etc/tehas");
    ends(&e, &[CLIENT_KEPT], &format!("remove {CLIENT_KEPT}, {good}"));
    assert!(!e.contains("put it back"), "{e}");
    // The client's new files are in place by then, and their copy is whole.
    let e = hung(&held, &client, "cp -a -- /home/tehas");
    let both = format!(
        "remove {KEPT}, {good}; put back what {CLIENT_KEPT} holds or remove it, remove that place"
    );
    ends(&e, &[KEPT, CLIENT_KEPT], &both);
}

/// A create on the client's road stops at a copy that an earlier run kept, of
/// either group, before it touches the client's files or their copy.
#[test]
fn a_kept_copy_stops_a_create_before_the_client_s_files_are_touched() {
    let d = Dirs::new();
    for (place, home, code) in [(KEPT, CONFIG, 11), (CLIENT_KEPT, "/etc/tehas/upstream", 12)] {
        let (fake, s) = with_client_files(&d);
        let copy = format!("{CLIENT_KEPT}/tehas/client.key");
        fake.file(&copy, "the only good one\n");
        if place == KEPT {
            fake.file(&format!("{KEPT}/env"), "kept\n");
        }
        let before = fake.files_under("/etc/tehas");
        let e = run_create(&fake, &d, &s).unwrap_err();
        assert_eq!(
            e,
            format!(
                "look for previous files that an earlier run kept: exit {code}; {place} on \
                 acme-web holds previous files that a create or an upgrade kept and did not take \
                 away. Where that run said to put them back, put them back in {home}; where it said \
                 nothing, as one that was killed, compare them with the files in place first. Then \
                 remove {place}, and run the same command again"
            )
        );
        assert_eq!(fake.files_under("/etc/tehas"), before);
    }
    // The look itself, by the shell.
    let home = testing::TestDir::new("left");
    let (own, client) = (home.join("own"), home.join("client"));
    let look = || {
        let mut c = Command::new("sh");
        c.args(["-c", provision::create::LEFT_SH, "left"]);
        c.arg(&own).arg(&client).status().unwrap().code()
    };
    assert_eq!(look(), Some(0));
    std::os::unix::fs::symlink("nowhere", &client).unwrap();
    assert_eq!(look(), Some(12));
    std::fs::create_dir(&own).unwrap();
    assert_eq!(look(), Some(11));
}

/// A setup or a plugins step that the host's own bound ends, with no interrupt,
/// may go on in the machine: the words say so, and what to wait for.
#[test]
fn a_step_that_ran_out_of_its_bound_may_still_be_at_work() {
    let wait = wait_for_steps(None);
    let d = Dirs::new();
    let (_, s) = with_client_files(&d);
    let run = |fake: &Fake| run_create(fake, &d, &s).map(drop);
    let machine = || with_client_files(&d).0;
    for part in [SETUP, "bootstrap.sh plugins"] {
        let fake = machine();
        let at = turn_of(&machine, &run, part);
        fake.port.fail(
            MachineOp::Exec,
            Times::Nth(at - 1),
            provision::times_out(MachineOp::Exec),
        );
        let e = run(&fake).unwrap_err();
        assert!(!fake.interrupted());
        assert!(e.contains(&format!("no answer in 10800s{STILL}; ")), "{e}");
        assert!(e.contains("the previous files are back in place"), "{e}");
        assert_eq!(e.matches(STILL).count(), 1, "{e}");
        let next = format!(". Next: {wait}sudo industry factory create acme-web");
        assert!(e.ends_with(&next), "{e}");
    }
}

/// The next command is in the project of the run, and a step at work is told of
/// once, also when the steps that put the files back hang after the setup did.
#[test]
fn what_comes_next_is_in_the_project_of_the_run_and_said_once() {
    let wait = wait_for_steps(None);
    let d = Dirs::new();
    let run = |fake: &Fake| run_create(fake, &d, &d.release()).map(drop);
    let at = turn_of(&running_factory, &run, SETUP);
    let in_fleet = || {
        let fake = running_factory();
        fake.project.set("fleet".to_owned()).unwrap();
        fake
    };
    let fake = in_fleet();
    fake.exits(SETUP, 78, REFUSED);
    let e = run(&fake).unwrap_err();
    let next = ". Next: sudo industry factory create acme-web --project fleet";
    assert!(e.ends_with(next), "{e}");
    let fake = in_fleet();
    fake.hang_after(at - 1);
    let e = run(&fake).unwrap_err();
    assert!(
        e.starts_with(&format!("tehas setup: {HUNG}{STILL}; ")),
        "{e}"
    );
    assert!(e.contains("no answer in 240s"), "{e}");
    assert_eq!(e.matches(STILL).count(), 1, "{e}");
    let look = provision::look_in(Some("fleet"), "acme-web", &[KEPT]);
    let wait = &wait.replace("sudo incus", "sudo incus --project=fleet");
    assert!(e.contains(&format!(". Next: {wait}{look}, which")), "{e}");
}

/// The command that shows a step at work names a program under its limit, and
/// neither itself nor a program with none.
#[test]
fn the_look_for_steps_at_work_finds_them_and_not_itself() {
    let typed = provision::at_work_in(Some("p"), "acme-web");
    let look = typed.split_once(" -- ").unwrap().1;
    let found = |of: u32| {
        let out = Command::new("sh").args(["-c", look]).output().unwrap();
        let at = format!("/proc/{of}/cmdline");
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .any(|l| l == at)
    };
    let mut step = Command::new("timeout")
        .args(["--kill-after=30s", "60", "sleep", "60"])
        .spawn()
        .unwrap();
    // Another program's own grace is no step of industry's.
    let mut other = Command::new("timeout")
        .args(["--kill-after=5s", "60", "sleep", "60"])
        .spawn()
        .unwrap();
    // The words are there once the program has begun.
    for _ in 0..100 {
        if found(step.id()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(found(step.id()) && !found(other.id()));
    // Started in the place of its shell, so that its number is known.
    let grep = look.strip_prefix("sh -c \"").unwrap().trim_end_matches('"');
    let mut own = Command::new("sh")
        .args(["-c", &format!("exec {grep}")])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let id = own.id();
    let mut said = String::new();
    std::io::Read::read_to_string(own.stdout.as_mut().unwrap(), &mut said).unwrap();
    own.wait().unwrap();
    assert!(!said.contains(&format!("/proc/{id}/")), "{said}");
    for child in [&mut step, &mut other] {
        Command::new("kill")
            .arg(child.id().to_string())
            .status()
            .unwrap();
        child.wait().unwrap();
    }
}

/// A folder goes back over an empty one in its place and never into it; over one
/// that holds a file it does not go, and stays kept.
#[test]
fn a_kept_folder_never_goes_into_the_one_in_its_place() {
    for pushed in [false, true] {
        let home = testing::TestDir::new("put-back");
        let (to, from) = (home.join("tehas"), home.join("kept"));
        std::fs::create_dir_all(from.join("instance")).unwrap();
        std::fs::write(from.join("instance/a"), "previous\n").unwrap();
        std::fs::create_dir_all(to.join("instance")).unwrap();
        if pushed {
            std::fs::write(to.join("instance/b"), "pushed\n").unwrap();
        }
        let args = [from.as_path(), to.as_path(), Path::new("instance")];
        let out = alone(&home, MOVE_BACK_SH, &args).output().unwrap();
        assert!(!to.join("instance/instance").exists(), "{pushed}: {out:?}");
        let said = String::from_utf8(out.stderr).unwrap();
        if pushed {
            assert_eq!(out.status.code(), Some(1), "{said}");
            assert!(said.ends_with("instance (not moved)\n"), "{said}");
            assert_eq!(read(from.join("instance/a")), "previous\n");
        } else {
            assert_eq!((out.status.code(), &*said), (Some(0), ""));
            assert_eq!(read(to.join("instance/a")), "previous\n");
        }
    }
}
