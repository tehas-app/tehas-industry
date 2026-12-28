//! The readers' keys in the workshop's container, as factory-read's
//! [`KeyPlace`]: each step is one run of the container's own program, as the
//! user whose key it is (`industry-workshop read-keys`). The host keeps none.

use factory_read::{KeyId, KeyPlace, PlaceFault, Reader};
use provision::{Ended, Fault, Keep, Machines, Ran, Run, Secret, Service, Target};

use crate::machine::{Built, as_user};
use crate::workshop::{Mill, STATE, USER};

const PROGRAM: &str = "/usr/local/bin/industry-workshop";
/// The most that a step prints: the names of a folder.
const PRINTED: usize = 64 << 10;

/// The folder with the keys of the workshop's own readers, its watch and its
/// tickets' console.
pub fn keys_folder() -> String {
    format!("{STATE}/read-keys")
}

/// The keys of the readers in the container of `machines`' host. A step holds
/// its thread until it has ended: each factory is visited in one of its own.
pub struct ContainerKeys<'a, M>(pub &'a M);

/// Whose key it is and the folder it is in. A factory's session has a user and
/// a folder of its own, so no session reads another factory.
fn owner(reader: Reader, factory: &str) -> (String, String) {
    match reader {
        Reader::Watch | Reader::Console => (USER.to_owned(), keys_folder()),
        Reader::Session => {
            let mill = Mill::of(factory);
            (mill.user(), mill.read_keys())
        }
    }
}

/// The factory in the name of a key's file.
fn factory_of(file: &str) -> &str {
    file.split_once('.').map_or(file, |(factory, _)| factory)
}

fn step(reader: Reader, factory: &str, what: &str, name: &str) -> Built<Run> {
    let (user, folder) = owner(reader, factory);
    let cmd = [PROGRAM, "read-keys", what, "--folder", &folder, name];
    as_user(&user, "/", &[], &cmd)
}

/// What was printed, or why the step was not done. Nothing that it printed is
/// in the fault: a key may be in it. The numbers are the program's own.
fn told(ran: provision::Got<Ran>) -> Result<String, PlaceFault> {
    let ran = ran.map_err(|fault| match fault {
        Fault::NoAnswer { .. } => PlaceFault::Slow,
        _ => PlaceFault::Failed,
    })?;
    match ran.ended {
        Ended::Exit(0) => String::from_utf8(ran.stdout).map_err(|_| PlaceFault::Failed),
        Ended::Exit(65) => Err(PlaceFault::Damaged),
        Ended::Exit(66) => Err(PlaceFault::Missing),
        Ended::Exit(77) => Err(PlaceFault::Open),
        Ended::GuestLimit => Err(PlaceFault::Slow),
        _ => Err(PlaceFault::Failed),
    }
}

impl<M: Machines> ContainerKeys<'_, M> {
    fn ask(&self, reader: Reader, what: &str, name: &str) -> Result<String, PlaceFault> {
        let run = step(reader, factory_of(name), what, name).map_err(|_| PlaceFault::Failed)?;
        let run = Run {
            keep: Keep::UpTo(PRINTED),
            ..run
        };
        told(self.0.exec(&Target::Service(Service::Workshop), &run))
    }
}

impl<M: Machines + Sync> KeyPlace for ContainerKeys<'_, M> {
    async fn list(&self, reader: Reader, factory: &str) -> Result<Vec<String>, PlaceFault> {
        let names = self.ask(reader, "list", factory)?;
        Ok(names.lines().map(str::to_owned).collect())
    }

    async fn watch_key(&self, file: &str) -> Result<Secret, PlaceFault> {
        self.ask(Reader::Watch, "show", file).map(Secret::new)
    }

    async fn holds(&self, reader: Reader, file: &str, id: &KeyId) -> Result<(), PlaceFault> {
        // The program holds the key to the id in the name.
        if !file.ends_with(&format!(".{}", id.as_str())) {
            return Err(PlaceFault::Damaged);
        }
        self.ask(reader, "holds", file).map(drop)
    }

    async fn put(&self, reader: Reader, file: &str, key: &Secret) -> Result<(), PlaceFault> {
        let run = step(reader, factory_of(file), "put", file).map_err(|_| PlaceFault::Failed)?;
        let run = Run {
            stdin: Some(key.clone()),
            ..run
        };
        told(self.0.exec(&Target::Service(Service::Workshop), &run)).map(drop)
    }

    async fn remove(&self, reader: Reader, file: &str) -> Result<(), PlaceFault> {
        self.ask(reader, "remove", file).map(drop)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use provision::{Call, FakeMachines, Op, Presence, Said, Sent, Times, Who};

    use super::*;

    const WATCH: &str = "acme.watch.0a1b2c3d";
    const SESSION: &str = "acme.session.0a1b2c3e";
    const KEY: &str = "tehasr_0a1b2c3d_a-made-up-key";

    fn on() -> Target {
        Target::Service(Service::Workshop)
    }

    fn ran(code: i32, printed: &str) -> Ran {
        Ran {
            ended: Ended::Exit(code),
            stdout: printed.as_bytes().to_vec(),
            said: KEY.to_owned(),
        }
    }

    fn answers(m: &FakeMachines, reader: Reader, what: &str, name: &str, answer: Ran) {
        let run = step(reader, "acme", what, name).unwrap();
        m.answer(&on(), &run.who, &run.cmd, &[answer]);
    }

    fn container() -> FakeMachines {
        let m = FakeMachines::new();
        m.machine(&on(), Presence::Running);
        m
    }

    /// Each step is the reader's own user's, in that reader's own folder, and
    /// the key goes in by standard input alone.
    #[tokio::test]
    async fn each_step_is_run_as_the_reader_whose_key_it_is() {
        let m = container();
        let place = ContainerKeys(&m);
        let mill = Mill::of("acme");
        for (reader, file, user, folder) in [
            (Reader::Watch, WATCH, USER.to_owned(), keys_folder()),
            (Reader::Session, SESSION, mill.user(), mill.read_keys()),
        ] {
            answers(&m, reader, "put", file, ran(0, ""));
            answers(&m, reader, "remove", file, ran(0, ""));
            let two = format!("{file}\n{file}\n");
            answers(&m, reader, "list", "acme", ran(0, &two));
            place.put(reader, file, &Secret::new(KEY)).await.unwrap();
            place.remove(reader, file).await.unwrap();
            assert_eq!(place.list(reader, "acme").await.unwrap(), [file, file]);
            let calls = m.calls();
            for call in &calls[calls.len() - 3..] {
                let Call::Exec(at, run, _) = call else {
                    panic!("{call:?}");
                };
                assert_eq!(*at, on());
                assert!(matches!(&run.who, Who::User { name, session: None }
                                 if name.as_str() == user));
                assert!(format!("{:?}", run.cmd).contains(&folder), "{run:?}");
            }
            assert!(matches!(&calls[calls.len() - 3],
                             Call::Exec(_, _, Some(len)) if *len == KEY.len()));
        }
        assert!(!format!("{:?}", m.calls()).contains(KEY));
    }

    #[tokio::test]
    async fn only_the_watchs_key_comes_out() {
        let m = container();
        let place = ContainerKeys(&m);
        answers(
            &m,
            Reader::Watch,
            "show",
            WATCH,
            ran(0, &format!("{KEY}\n")),
        );
        let key = place.watch_key(WATCH).await.unwrap();
        assert_eq!(key.expose(), format!("{KEY}\n"));
        answers(&m, Reader::Session, "holds", SESSION, ran(0, ""));
        let id = |id| KeyId::new(id).unwrap();
        let holds = async |of: KeyId| place.holds(Reader::Session, SESSION, &of).await;
        assert_eq!(holds(id("0a1b2c3e")).await, Ok(()));
        assert_eq!(holds(id("0a1b2c3d")).await, Err(PlaceFault::Damaged));
    }

    /// What went wrong is told by its kind, and never by what was printed.
    #[tokio::test]
    async fn a_fault_says_its_kind_alone() {
        for (code, fault) in [
            (65, PlaceFault::Damaged),
            (66, PlaceFault::Missing),
            (77, PlaceFault::Open),
            (74, PlaceFault::Failed),
            (64, PlaceFault::Failed),
            (127, PlaceFault::Failed),
        ] {
            let m = container();
            answers(&m, Reader::Watch, "show", WATCH, ran(code, KEY));
            let said = ContainerKeys(&m).watch_key(WATCH).await.unwrap_err();
            assert_eq!(said, fault, "{code}");
            assert!(!format!("{said} {said:?}").contains(KEY));
        }
        let m = container();
        let slow = Fault::NoAnswer {
            op: Op::Exec,
            bound: Duration::from_secs(1),
            sent: Sent::Maybe,
            said: Said::new("made up"),
        };
        m.fail(Op::Exec, Times::Always, slow);
        let said = ContainerKeys(&m).remove(Reader::Watch, WATCH).await;
        assert_eq!(said, Err(PlaceFault::Slow));
        let gone = FakeMachines::new();
        let said = ContainerKeys(&gone).remove(Reader::Watch, WATCH).await;
        assert_eq!(said, Err(PlaceFault::Failed));
    }
}
