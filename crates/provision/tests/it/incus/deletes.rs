//! How long a destroy waits for the delete, and what it says before it and of
//! one that gives no answer. The time is the fake's: a call that needs longer
//! than its bound ends at the bound, as the real runner ends it.

use std::cell::Cell;
use std::io;
use std::time::Duration;

use provision::create::{ASK_BOUND, Runner};
use provision::{Output, lifecycle};

const BEFORE: &str = "asking Incus to delete the machine and its disk; a big disk can take minutes";

/// A host with the machine `a`, whose delete needs `needs`.
struct Slow {
    state: &'static str,
    needs: Duration,
    /// How long the delete was waited for, None while it was not asked.
    waited: Cell<Option<Duration>>,
}

impl Runner for Slow {
    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask_within(program, args, ASK_BOUND)
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        let mut stdout = Vec::new();
        if args.iter().any(|a| a == "delete") {
            self.waited.set(Some(self.needs.min(bound)));
            if self.needs > bound {
                let said = format!("{program}: no answer in {bound:?}");
                return Err(io::Error::new(io::ErrorKind::TimedOut, said));
            }
        } else {
            stdout = format!(r#"{{"status":"{}"}}"#, self.state).into_bytes();
        }
        Ok(Output {
            status: Some(0),
            stdout,
            ..Output::default()
        })
    }
}

/// The factory's program, which answers no question.
struct Mute;

impl provision::Backend for Mute {
    async fn run(&self, _: &str, _: &[String]) -> io::Result<Output> {
        Err(io::Error::other("no answer"))
    }
}

/// A destroy of `a`: how it ended, what it said, how long it waited.
async fn destroyed(
    state: &'static str,
    needs: Duration,
) -> (Result<(), String>, Vec<String>, Option<Duration>) {
    let host = Slow {
        state,
        needs,
        waited: Cell::default(),
    };
    let mut said = Vec::new();
    let done = lifecycle::destroy(&host, &Mute, "a", true, &mut |m: &str| {
        said.push(m.to_owned())
    })
    .await;
    (done, said, host.waited.get())
}

#[tokio::test]
async fn a_delete_of_minutes_is_waited_for_and_said_before() {
    let two_minutes = Duration::from_secs(120);
    let (done, said, waited) = destroyed("Stopped", two_minutes).await;
    assert_eq!(done, Ok(()));
    assert_eq!(said, [BEFORE, "destroyed, with its disk"]);
    assert_eq!(waited, Some(two_minutes));
}

#[tokio::test]
async fn a_delete_without_an_answer_ends_and_names_the_way_on() {
    let (done, said, waited) = destroyed("Stopped", Duration::MAX).await;
    let waited = waited.expect("the delete is asked");
    assert!(waited <= Duration::from_secs(60 * 60), "waited {waited:?}");
    assert_eq!(said, [BEFORE]);
    assert_eq!(
        done.unwrap_err(),
        "incus: no answer in 1800s, the bound on a delete. Incus may still be deleting it: sudo \
         industry factory destroy a --delete-disk, run again, says whether it is gone"
    );
}

#[tokio::test]
async fn a_machine_that_runs_is_refused_without_a_delete() {
    let (done, said, waited) = destroyed("Running", Duration::MAX).await;
    let e = done.unwrap_err();
    assert!(
        e.contains("the machine runs: drain and stop it first"),
        "{e}"
    );
    assert_eq!((said, waited), (Vec::new(), None));
}
