//! A workshop that is not handed its sockets stops before `workshop create` puts
//! its first file, and nobody takes a container that does not say for one.

use provision::Machines as _;

use super::*;

const SHOP: Target = Target::Service(Service::Workshop);
pub(super) const TOLD: &str = "stop the workshop, which is not handed its sockets: nobody is answered until \
                    sudo industry workshop create has gone through";

/// Whether `call` leaves something else in the container than it found: a file,
/// or what a command did there. The start of the container does not count.
fn changes(call: &Call) -> bool {
    !shown(call).0 && !matches!(call, Call::Start(_) | Call::WaitBooted(..))
}

/// The workshop's stop comes before any other change but those that forget what was
/// applied and leave it off at boot, also where the container was stopped or a run had ended on
/// the way. It is said in one line, and the workshop has its sockets at the end.
#[test]
fn a_workshop_without_its_sockets_stops_before_the_first_file() {
    for (what, before, stopped) in [
        ("of an earlier release", Earlier, false),
        ("that lost its sockets", Whole, false),
        ("in a stopped container", Earlier, true),
    ] {
        let w = named_world();
        let mut state = after(&w, before);
        state.files.remove(&GuestPath::new(HANDS_OVER).unwrap());
        let shared = Arc::new(Mutex::new(state));
        let f = host(&shared, &w, None);
        if stopped {
            f.port().stop(&SHOP).unwrap();
        }
        let from = f.port().calls().len();
        let said = run_on(&f, &w).unwrap();
        let calls = f.port().calls().split_off(from);
        let first = calls.iter().filter(|call| changes(call)).take(3);
        let first: Vec<String> = first.map(|c| shown(c).1).collect();
        assert_eq!(
            first,
            [
                "exec workshop: rm -f -- /var/lib/industry-workshop.applied".to_owned(),
                format!("exec workshop: systemctl disable {WORKSHOP}"),
                format!("exec workshop: systemctl stop {WORKSHOP}"),
            ],
            "{what}"
        );
        let told = said.iter().filter(|line| *line == TOLD).count();
        assert_eq!(told, 1, "{what}: {said:#?}");
        let end = shared.lock().unwrap().shop;
        assert_eq!(end, Shop::Handed, "{what}");
    }
}

/// A run that makes the container, and one on a workshop that has its sockets,
/// stop nothing for the want of them. A container that a run left without the
/// workshop's unit has nothing to stop either, and is made whole.
#[test]
fn a_new_workshop_a_whole_one_and_a_half_made_one_are_not_stopped() {
    for what in ["new", "whole", "half made"] {
        let w = named_world();
        let state = match what {
            "whole" => after(&w, Whole),
            _ => State {
                there: what == "half made",
                ..State::new()
            },
        };
        let shared = Arc::new(Mutex::new(state));
        let f = host(&shared, &w, None);
        let said = run_on(&f, &w).unwrap_or_else(|e| panic!("{what}: {e:?}"));
        assert!(!said.iter().any(|line| line == TOLD), "{what}: {said:#?}");
        assert_eq!(shared.lock().unwrap().shop, Shop::Handed, "{what}");
    }
}

/// The host's files but the lock's, which names the run that had it last.
fn but_the_lock(w: &World) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = tree(&w.l.root);
    files.retain(|path, _| !path.ends_with("run/industry-workshop.lock"));
    files
}

/// Where nobody can tell, the run ends with nothing changed, on the host and in
/// the container, and the workshop runs on.
#[test]
fn a_run_that_gets_no_answer_of_the_sockets_changes_nothing() {
    let (one, signal) = (Ended::Exit(1), Ended::Signal);
    for (op, ended) in [(Op::State, one), (Op::Exec, one), (Op::Exec, signal)] {
        for before in [Earlier, Whole] {
            let w = named_world();
            let state = after(&w, before);
            let was = but_the_lock(&w);
            let f = host_of(&state, &w);
            if op == Op::State {
                let fault = Fault::Refused(Refusal::Invalid, Said::new("Error: no answer"));
                f.port().fail(op, Times::Always, fault);
            } else {
                f.port().guest(move |t, run, _, _| {
                    let ours = exec_text(t, run).ends_with(&format!("test -e {HANDS_OVER}"));
                    ours.then(|| Ran {
                        ended,
                        stdout: Vec::new(),
                        said: "Error: no answer".to_owned(),
                    })
                });
            }
            let from = f.port().calls().len();
            let what = format!("{op:?} {ended:?} {before:?}");
            let Err(Stop::Failed(why)) = run_on(&f, &w) else {
                panic!("{what}: the run went on");
            };
            for words in [
                "does not say whether the workshop has its sockets: ",
                "Error: no answer",
                "The workshop was not changed",
            ] {
                assert!(why.contains(words), "{what}: {why}");
            }
            assert!(!why.contains("is stopped until"), "{what}: {why}");
            let calls = f.port().calls().split_off(from);
            let changed: Vec<_> = calls.iter().filter(|c| !shown(c).0).collect();
            assert!(changed.is_empty(), "{what}: {changed:#?}");
            let now = but_the_lock(&w);
            let other = now.iter().find(|(at, text)| was.get(*at) != Some(*text));
            assert!(now == was, "{what}: a file of the host changed: {other:?}");
        }
    }
}

/// A run that ends after the stop says that nobody is answered, and the next one
/// starts the workshop with its sockets.
#[test]
fn a_run_that_ends_after_the_stop_says_so() {
    let w = named_world();
    let state = after(&w, Earlier);
    let f = host_of(&state, &w);
    f.fail("systemctl restart caddy");
    let Err(Stop::Failed(why)) = run_on(&f, &w) else {
        panic!("the run went on");
    };
    let ends = "the workshop is stopped until a run of industry workshop create goes through";
    assert!(why.ends_with(ends), "{why}");
}
