//! What the factory's `tehas plugin take` answered, and what is done about
//! it. Its exit statuses are the factory's contract.

use std::time::Duration;

use crate::create::{Ids, Machine, Runner, tehas_cmd};
use crate::machines::{Ended, Machines as _, Ran};

/// How often a factory that is busy is asked in one push.
const TRIES: usize = 3;
/// How long a busy factory is left alone. Its own limit on one `take` is two
/// minutes, so three tries reach past one that runs.
const PAUSE: Duration = Duration::from_secs(60);

/// Sends a pack with `send` until the factory answers for good. What `send`
/// gives is the exit of `take`: a pipe the factory closed early says nothing.
/// `name` and `factory` are named in each reason.
pub(crate) fn hand_over(
    name: &str,
    factory: &str,
    mut send: impl FnMut() -> Result<Ran, String>,
    mut pause: impl FnMut(Duration),
) -> Result<(), String> {
    let what = format!("the code of plugin {name} for factory {factory}");
    for at in 1..=TRIES {
        let out = send().map_err(|e| format!("{what}: {}", super::heard(&e)))?;
        let said = super::heard(&out.failure());
        return Err(match out.ended {
            Ended::Exit(0) => return Ok(()),
            Ended::Exit(75) if at < TRIES => {
                pause(PAUSE);
                continue;
            }
            Ended::Exit(75) => format!(
                "{what}: the factory was busy {TRIES} times in a row, so it is left for the next push: {said}"
            ),
            Ended::Exit(3) => format!("{what}: the factory refused it: {said}"),
            _ => format!("{what}: the factory did not take it: {said}"),
        });
    }
    unreachable!("the last try answers")
}

/// How long one `take` may last: the factory ends its own after two minutes.
const BOUND: Duration = Duration::from_secs(150);

/// Gives the bytes of `pack` once to `tehas plugin take <name> <commit>` of
/// the factory on `m`, run as its own user. Err: the machine ran nothing, or
/// gave no answer.
pub(crate) fn send<R: Runner>(
    r: &R,
    m: &Machine<'_>,
    ids: Ids,
    (name, commit): (&str, &str),
    pack: &[u8],
) -> Result<Ran, String> {
    let args = factory_api::plugin_take_args(name, commit);
    let mut run = m.user_run(ids, &m.home(), &tehas_cmd(&args))?;
    run.within = crate::machines::Bound::Within(BOUND);
    r.machines()
        .exec_with(&m.target()?, &run, pack)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ended(ended: Ended) -> Result<Ran, String> {
        Ok(Ran {
            ended,
            stdout: Vec::new(),
            said: "its words".to_owned(),
        })
    }

    /// What comes of a factory that exits with each of `statuses` in turn,
    /// how often it was asked, and the pauses.
    fn told(statuses: &[i32]) -> (Result<(), String>, usize, Vec<Duration>) {
        let (mut asked, mut pauses) = (0, Vec::new());
        let got = hand_over(
            "notes",
            "site",
            || {
                asked += 1;
                ended(Ended::Exit(statuses[asked - 1]))
            },
            |time| pauses.push(time),
        );
        (got, asked, pauses)
    }

    #[test]
    fn a_pack_that_is_taken_is_sent_once() {
        assert_eq!(told(&[0]), (Ok(()), 1, vec![]));
    }

    #[test]
    fn a_busy_factory_is_asked_again_after_a_pause() {
        assert_eq!(told(&[75, 75, 0]), (Ok(()), 3, vec![PAUSE; 2]));
    }

    #[test]
    fn a_third_busy_answer_ends_it_and_names_the_plugin_and_the_factory() {
        let (got, asked, pauses) = told(&[75, 75, 75, 0]);
        let Err(why) = got else {
            panic!("{got:?}");
        };
        assert!(why.contains("plugin notes for factory site"), "{why}");
        assert_eq!((asked, pauses.len()), (3, 2));
    }

    #[test]
    fn any_other_answer_is_not_asked_again() {
        let (got, asked, _) = told(&[3, 0]);
        assert!(got.is_err(), "{got:?}");
        assert_eq!(asked, 1);
        for status in [1, 64, 78, 127] {
            let (got, asked, _) = told(&[status, 0]);
            assert!(got.is_err(), "{status}: {got:?}");
            assert_eq!(asked, 1, "{status}");
        }
    }

    #[test]
    fn no_answer_is_not_asked_again() {
        for none in [
            || ended(Ended::Signal),
            || ended(Ended::GuestLimit),
            || Err("it hung".to_owned()),
        ] {
            let mut asked = 0;
            let send = || {
                asked += 1;
                none()
            };
            let got = hand_over("notes", "site", send, |_| panic!("a pause"));
            assert!(got.is_err(), "{got:?}");
            assert_eq!(asked, 1);
        }
    }

    /// One command: its arguments, its standard input and its bound.
    type Asked = (Vec<String>, Vec<u8>, Duration);

    /// What a host with Incus was asked, and what it answers.
    struct Host {
        asked: std::cell::RefCell<Vec<Asked>>,
        answer: (i32, &'static str),
    }

    impl Runner for Host {
        fn machines(&self) -> impl crate::Machines + '_ {
            crate::over_runner(self)
        }
        fn machine_host(&self) -> impl crate::MachineHost + '_ {
            crate::over_runner(self)
        }
        fn ask(&self, _: &str, _: &[String]) -> std::io::Result<crate::Output> {
            unreachable!("the pack goes on standard input")
        }
        fn run(&self, _: &str, _: &[String]) -> std::io::Result<crate::Output> {
            unreachable!("the pack goes on standard input")
        }
        fn input_within(
            &self,
            _: &str,
            args: &[String],
            stdin: &[u8],
            bound: Duration,
        ) -> std::io::Result<crate::Output> {
            self.asked
                .borrow_mut()
                .push((args.to_vec(), stdin.to_vec(), bound));
            Ok(crate::Output {
                status: Some(self.answer.0),
                stdout: Vec::new(),
                stderr: self.answer.1.to_owned(),
                stderr_bytes: self.answer.1.len(),
            })
        }
    }

    fn sent(answer: (i32, &'static str)) -> (Result<Ran, String>, Host) {
        let host = Host {
            asked: Default::default(),
            answer,
        };
        let m = Machine {
            name: "site",
            user: "tehas",
            image: "",
            cpus: 1,
            memory_gib: 1,
        };
        let ids = Ids {
            uid: 1000,
            gid: 1000,
        };
        let commit = "a".repeat(40);
        let got = send(&host, &m, ids, ("notes", &commit), b"PACK\0\xff");
        (got, host)
    }

    #[test]
    fn the_bytes_go_to_the_factorys_own_command_as_its_user() {
        let (got, host) = sent((75, "busy"));
        assert_eq!(got.unwrap().ended, Ended::Exit(75));
        let asked = host.asked.borrow();
        let [(args, stdin, bound)] = &asked[..] else {
            panic!("{asked:?}");
        };
        assert_eq!(stdin, b"PACK\0\xff");
        assert_eq!(*bound, BOUND);
        let line = args.join(" ");
        let end = ["tehas", "plugin", "take", "notes", &"a".repeat(40)].join(" ");
        assert!(line.starts_with("exec site "), "{line}");
        assert!(line.contains("runuser -u tehas "), "{line}");
        assert!(line.ends_with(&end), "{line}");
    }

    /// The factory's exit 1 is its answer, and a machine that is not there
    /// is none.
    #[test]
    fn a_machine_that_ran_nothing_is_no_answer_of_the_factory() {
        assert!(sent((1, "Error: Instance is not running")).0.is_err());
        assert_eq!(sent((1, "a disk")).0.unwrap().ended, Ended::Exit(1));
    }
}
