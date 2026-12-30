//! What root does for the factories' reads: round a `factory` command, whose
//! work itself runs as the industry user while the records are root's, and in
//! the `read` commands.

use std::path::Path;

use provision::create::{OnProject, Runner};
use provision::layout::Layout;
use provision::{Incus, MachineState, Machines, Target};
use service_containers::{
    READ_NO_MARK, ReadAsk, ReadCommands, ReadWaits, first_records, is_https, leave_reads,
    moved_back, read_is_left_over, reads_gone, reads_pass,
};

use super::cli::{self, want_project};

/// What leaves the host of the reads: each line, question and error. A factory's own
/// words, or those of a program in its machine, can stand in one whatever way they came,
/// so what looks like a secret is hidden here once more.
fn out(text: &str) -> String {
    redact::mask(text)
}

fn say(line: &str) {
    cli::say(&out(line));
}

/// The command, as far as the reads go by it.
pub enum Reads {
    Nothing,
    /// The factory's machine is destroyed.
    Destroy(Machine),
    /// It moves to a release without the read interface.
    Back(Machine),
}

pub struct Machine {
    name: String,
    user: String,
    project: Option<String>,
}

impl Machine {
    fn on(&self) -> OnProject {
        OnProject::new(self.project.clone())
    }
}

/// The value of the flag `name` in `rest`.
fn flag<'a>(rest: &'a [String], name: &str) -> Option<&'a str> {
    let at = rest.iter().position(|word| word == name)?;
    rest.get(at + 1).map(String::as_str)
}

impl Reads {
    /// Before the command `rest`, after `factory`. An error stops it, with
    /// nothing changed. Settings that do not load are the command's to refuse.
    pub fn before(l: &Layout, dir: &Path, rest: &[String]) -> Result<Reads, String> {
        let (Some(op), Some(name)) = (rest.first(), rest.get(1)) else {
            return Ok(Reads::Nothing);
        };
        if !matches!(op.as_str(), "create" | "destroy" | "upgrade") {
            return Ok(Reads::Nothing);
        }
        let Ok(loaded) = provision::layout::load_settings(l, dir) else {
            return Ok(Reads::Nothing);
        };
        let s = &loaded.settings;
        let settings::Backend::Incus { user, .. } = &s.backend;
        let machine = Machine {
            name: name.clone(),
            user: user.clone(),
            project: want_project(flag(rest, "--project"), Some(s)),
        };
        // A factory that left the settings may still be destroyed.
        let factory = s.factories.get(name);
        match (op.as_str(), factory) {
            ("destroy", _) if settings::is_name(name) => Ok(Reads::Destroy(machine)),
            ("create", Some(_)) => {
                before_a_create(l, &machine.on().machines(), name)?;
                Ok(Reads::Nothing)
            }
            ("upgrade", Some(f)) => {
                let to = flag(rest, "--tag").unwrap_or(&f.tag);
                // One whose record is damaged or missing goes this way too, or
                // nobody is told that its reads stay stopped.
                let is_left = || read_is_left_over(l, name).unwrap_or(true);
                if !provision::create::before_the_reads(to) || !is_left() {
                    return Ok(Reads::Nothing);
                }
                // Nothing is changed here. The factory is drained first, for up
                // to half an hour, and is read all that time; the work switches
                // its read server off just before it moves. From then on its
                // reads stop, and only its own word leads them to MCP.
                if is_https(l, name) {
                    say(&format!(
                        "{name} is read over HTTPS until it moves, and by MCP once this command \
                         has ended. Where the terminal is lost before that, run the same command \
                         again when the work has ended: its reads stand still until then"
                    ));
                }
                Ok(Reads::Back(machine))
            }
            _ => Ok(Reads::Nothing),
        }
    }

    /// After it has ended, `well` or not.
    pub fn after(self, l: &Layout, well: bool) -> Result<(), String> {
        let Some((machine, back)) = self.left(well) else {
            return Ok(());
        };
        after_on(l, &machine.on().machines(), &machine, back)
    }

    /// The machine with something left to do, and whether it is one that moved back. A
    /// destroy that did not go `well` leaves nothing; a move is looked at however it ended.
    fn left(self, well: bool) -> Option<(Machine, bool)> {
        match self {
            Reads::Destroy(machine) if well => Some((machine, false)),
            Reads::Back(machine) => Some((machine, true)),
            Reads::Nothing | Reads::Destroy(_) => None,
        }
    }
}

/// What is left to do once the command on `machine` has ended: `back` is a factory that
/// moved to a release without the interface, else it is destroyed.
fn after_on(
    l: &Layout,
    machines: &(impl Machines + Sync),
    machine: &Machine,
    back: bool,
) -> Result<(), String> {
    let (name, project) = (machine.name.as_str(), machine.project.as_deref());
    let backend = Incus {
        user: machine.user.clone(),
        project: machine.project.clone(),
    };
    let said = alone(|| async {
        match back {
            true => moved_back(l, machines, project, &backend, name).await,
            false => reads_gone(l, machines, project, name).await.map_err(|e| {
                format!(
                    "{name} is destroyed, but the host still has how it was read: {e}. Run \
                     the same command again"
                )
            }),
        }
    })?;
    said.iter().for_each(|line| say(line));
    Ok(())
}

fn before_a_create(l: &Layout, machines: &impl MachineState, name: &str) -> Result<(), String> {
    let on = Target::of(name).map_err(|e| e.to_string())?;
    // Asked only where the answer counts. Names that do not read are said below.
    if read_is_left_over(l, name) == Ok(true) && machines.exists(&on) == Ok(false) {
        return Err(format!(
            "there is no machine of {name}, and the host still has part of how one was read: a \
             destroy was cut off, or its machine was deleted by hand. A new one would never be \
             read. Clear what is left of it first: sudo industry factory destroy {name} \
             --delete-disk, then run this again"
        ));
    }
    // Before there is a machine to read. It is nothing for a factory that ever
    // had a record, and what stops it stops no create: its reads stop, and the
    // doctor says so.
    first_records(l, [name]).iter().for_each(|line| say(line));
    Ok(())
}

/// `work` to its end, on a runtime and a thread of its own: the caller is on a
/// runtime already, where no other can be run. Its error is one for a person ([`out`]).
fn alone<T: Send, W: Future<Output = Result<T, String>>>(
    work: impl FnOnce() -> W + Send,
) -> Result<T, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    std::thread::scope(|s| {
        let done = s.spawn(move || runtime.block_on(work())).join();
        let done = done.unwrap_or_else(|_| Err("the work ended early".to_owned()));
        done.map_err(|why| out(&why))
    })
}

/// What `industry read` is asked to do, but for `leave`.
#[derive(Debug, PartialEq, Eq)]
pub enum Order {
    /// Lead a factory's reads to HTTPS. The pin is of the certificate that a
    /// person said yes to before.
    On(String, Option<String>),
    First(String),
    Learn(String, Option<String>),
    Keys(String),
    Confirm,
    /// What the timer runs.
    Pass,
}

impl Order {
    /// The order in `rest`, after `read`. None is no order of this command.
    pub fn parse(rest: &[String]) -> Option<Order> {
        let words: Vec<&str> = rest.iter().map(String::as_str).collect();
        let own = |name: &str| settings::is_name(name).then(|| name.to_owned());
        let pin = |pin: &str| {
            let pin = factory_read::CertPin::new(pin)?;
            Some(Some(pin.as_str().to_owned()))
        };
        Some(match words.as_slice() {
            ["on", name] => Order::On(own(name)?, None),
            ["on", name, "--yes", yes] => Order::On(own(name)?, pin(yes)?),
            ["first", name] => Order::First(own(name)?),
            ["learn", name] => Order::Learn(own(name)?, None),
            ["learn", name, "--yes", yes] => Order::Learn(own(name)?, pin(yes)?),
            ["keys", name] => Order::Keys(own(name)?),
            ["confirm"] => Order::Confirm,
            ["pass"] => Order::Pass,
            _ => return None,
        })
    }
}

/// Why an order did not go through.
pub enum Stop {
    /// The settings do not load, or init has not run.
    Settings(String),
    Failed(String),
}

/// Runs `order` as root on a host that init set up.
pub fn run(l: &Layout, order: &Order) -> Result<(), Stop> {
    let loaded = super::cli::host_settings(l).map_err(Stop::Settings)?;
    let loaded = loaded.ok_or_else(|| Stop::Settings("init has not run on this host".into()))?;
    let s = &loaded.settings;
    let settings::Backend::Incus { user, .. } = &s.backend;
    let project = want_project(None, Some(s));
    let backend = Incus {
        user: user.clone(),
        project: project.clone(),
    };
    let mark = factory_read::Mark::of_this_host();
    if *order == Order::Pass {
        let mark = mark.ok_or_else(|| Stop::Failed(READ_NO_MARK.to_owned()))?;
        let on = OnProject::new(project);
        let done = reads_pass(
            l,
            &on.machines(),
            on.project.as_deref(),
            &backend,
            &mark,
            s.factories.values(),
        );
        done.said
            .iter()
            .chain(&done.waits)
            .chain(&done.wrong)
            .for_each(|line| say(line));
        say(&format!(
            "factories read over HTTPS and found good: {}",
            done.good
        ));
        return match done.wrong.is_empty() {
            true => Ok(()),
            false => Err(Stop::Failed(
                "a person has to act on a factory's reads".into(),
            )),
        };
    }
    alone(|| async {
        let on = OnProject::new(project);
        let commands = ReadCommands {
            r: &on,
            machines: &on.machines(),
            backend: &backend,
            l,
            s,
            mark: mark.as_ref(),
            waits: ReadWaits::USUAL,
        };
        let mut typed = typed;
        let ask = asks(&mut typed);
        let mut say = |line: &str| say(line);
        match order {
            Order::On(name, yes) => commands.on(name, yes.as_deref(), ask, &mut say).await,
            Order::First(name) => commands.first(name, ask, &mut say).await,
            Order::Learn(name, yes) => commands.learn(name, yes.as_deref(), ask, &mut say).await,
            Order::Keys(name) => commands.renew(name, &mut say).await,
            Order::Confirm => commands.confirm(ask, &mut say).await,
            Order::Pass => Ok(()),
        }
    })
    .map_err(Stop::Failed)
}

/// `typed` where the answer is typed where the question is seen, or nobody.
fn asks(typed: &mut (dyn FnMut(&str) -> bool + Send)) -> ReadAsk<'_> {
    use std::io::IsTerminal;
    let is_terminal = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
    is_terminal.then_some(typed)
}

/// `question` as it stands on the terminal.
fn asked(question: &str) -> String {
    format!("industry: {} Type yes: ", provision::entry(&out(question)))
}

/// Puts `question` on the terminal, and whether the answer is yes.
fn typed(question: &str) -> bool {
    use nix::sys::termios::{FlushArg, tcflush};
    // What was typed before the question answers none.
    let empty = tcflush(std::io::stdin(), FlushArg::TCIFLUSH);
    eprint!("{}", asked(question));
    let mut answer = String::new();
    let read = std::io::stdin().read_line(&mut answer);
    empty.is_ok() && read.is_ok() && answer.trim_end_matches(['\r', '\n']) == "yes"
}

/// `industry read leave`: takes the read interface out of this host. An upgrade
/// to a release without it runs this first, from the program that is in place.
pub fn leave(l: &Layout) -> Result<(), String> {
    let loaded = super::cli::host_settings(l)?.ok_or("init has not run on this host")?;
    let s = &loaded.settings;
    let settings::Backend::Incus { user, .. } = &s.backend;
    let project = want_project(None, Some(s));
    let backend = Incus {
        user: user.clone(),
        project: project.clone(),
    };
    let mark = factory_read::Mark::of_this_host();
    alone(|| async {
        let on = OnProject::new(project);
        let machines = on.machines();
        let mut say = |line: &str| say(line);
        let mark = mark.as_ref();
        leave_reads(&on, &machines, l, s, &backend, mark, &mut say).await
    })
}

#[cfg(test)]
mod tests {
    use chrono::{TimeDelta, Utc};
    use factory_read::{
        Cert, CertPin, HttpsRoad, KeyId, Keys, Pinned, Record, RecordError, Road, Writing,
    };

    use super::*;

    const NAME: &str = "acme-web";

    /// A host with the example's settings, whose factory runs a release without
    /// the read interface.
    fn host() -> (testing::TestDir, Layout) {
        let dir = testing::TestDir::new("industry-reads");
        std::fs::create_dir_all(dir.join("var/lib")).unwrap();
        let l = Layout::under(&dir);
        (dir, l)
    }

    fn settings() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example")
    }

    fn before(l: &Layout, line: &str) -> Reads {
        let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
        Reads::before(l, &settings(), &words).unwrap()
    }

    fn road(l: &Layout) -> Result<Road, RecordError> {
        Record::read(&l.read_records(), NAME, Utc::now()).map(|r| r.road().clone())
    }

    fn to_https(l: &Layout) {
        let id = |n: u8| KeyId::new(&format!("0000000{n}")).unwrap();
        let now = chrono::DateTime::from_timestamp(Utc::now().timestamp(), 0).unwrap();
        let cert = Cert {
            pin: CertPin::new(&"0a".repeat(32)).unwrap(),
            made: now,
            ends: now + TimeDelta::days(90),
            certificate: "made up".to_owned(),
        };
        let road = HttpsRoad {
            at: "192.0.2.1:8483".parse().unwrap(),
            pin: Pinned::take(&cert, now).ok(),
            waiting: None,
            keys: Keys {
                watch: id(1),
                console: id(2),
                session: id(3),
            },
            compared: now,
        };
        let held = Writing::take_now(&l.read_records(), NAME).unwrap();
        Record::https(NAME, road).write(&held, now).unwrap();
    }

    /// A read key deep in what a machine said comes out hidden: in a line, in a question
    /// and in the error that a command ends with.
    #[test]
    fn a_key_in_any_text_of_the_reads_is_hidden_at_the_outlet() {
        let secret = "Zk3vQ9sLx1TfYb7RrWm2HdUe8KcNq5JpAo4GiVtBzXy";
        let deep = provision::Fault::Unreachable(provision::Said::new(&format!(
            "its program said tehasr_0a1b2c3d_{secret} is refused"
        )));
        let machines = provision::FakeMachines::new();
        let on = Target::of(NAME).unwrap();
        machines.exists_as(&on, Err(deep));
        let why = || machines.exists(&on).unwrap_err().to_string();
        assert!(why().contains(secret));

        cli::tests::said_by(
            || say(&why()),
            |lines| {
                assert_eq!(lines.len(), 1);
                assert!(lines[0].contains("[hidden]") && !lines[0].contains(&secret[..4]));
            },
        );
        let error = alone(|| async { Err::<(), _>(why()) }).unwrap_err();
        for text in [error, asked(&why())] {
            assert!(
                text.contains("[hidden]") && !text.contains(&secret[..4]),
                "{text}"
            );
        }
    }

    /// Set for the run of this program that a test starts as the one who asks.
    const ASKS: &str = "INDUSTRY_TEST_ASKS";

    /// Not a test by itself: asks one question as a `read` command does, and says on its
    /// standard output what it took for the answer.
    #[test]
    fn asks_once() {
        if std::env::var_os(ASKS).is_none() {
            return;
        }
        let mut typed = typed;
        let took = asks(&mut typed).map(|ask| ask("start it?"));
        println!("TOOK {took:?}.");
    }

    /// Asks in a process of its own whose standard input and error are a terminal, or a
    /// pipe where `false`, and types `answer` once the question stands there.
    fn took(input: bool, error: bool, answer: &str) -> String {
        use std::io::{Read as _, Write as _};
        use std::process::{Command, Stdio};
        // The two ends are open for each program that is started meanwhile.
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let nix::pty::OpenptyResult { master, slave } = nix::pty::openpty(None, None).unwrap();
        let mut terminal = std::fs::File::from(master.try_clone().unwrap());
        drop(master);
        let end = |is_terminal: bool| match is_terminal {
            true => Stdio::from(slave.try_clone().unwrap()),
            false => Stdio::piped(),
        };
        let mut me = Command::new(std::env::current_exe().unwrap());
        me.args(["--exact", "host::reads::tests::asks_once", "--nocapture"]);
        me.args(["--test-threads", "1"]).env(ASKS, "1");
        let mut me = me
            .stdin(end(input))
            .stderr(end(error))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        drop(slave);
        if let Some(mut pipe) = me.stdin.take() {
            pipe.write_all(answer.as_bytes()).unwrap();
        }
        if input {
            // Wherever the question comes out, or to the end of one that puts none.
            let mut shown = Vec::new();
            let mut pipe = me.stderr.take();
            while !String::from_utf8_lossy(&shown).contains("Type yes: ") {
                let mut some = [0; 256];
                let read = match &mut pipe {
                    Some(pipe) => pipe.read(&mut some),
                    None => terminal.read(&mut some),
                };
                match read {
                    Ok(n @ 1..) => shown.extend_from_slice(&some[..n]),
                    _ => break,
                }
            }
            terminal.write_all(answer.as_bytes()).unwrap();
        }
        let mut out = String::new();
        let mut printed = me.stdout.take().unwrap();
        printed.read_to_string(&mut out).unwrap();
        me.wait().unwrap();
        let took = out.split_once("TOOK ").expect(&out).1;
        took.split_once('.').unwrap().0.to_owned()
    }

    /// The word yes alone is a yes, on a real terminal.
    #[test]
    fn only_the_word_yes_is_a_yes() {
        assert_eq!(took(true, true, "yes\n"), "Some(true)");
        for answer in [
            "\n",
            "y\n",
            "Yes\n",
            "YES\n",
            "yes please\n",
            " yes\n",
            "yes \n",
            "ja\n",
            "no\n",
            "1\n",
            "\u{4}",
        ] {
            assert_eq!(took(true, true, answer), "Some(false)", "{answer:?}");
        }
    }

    /// Where the question is not seen, or the answer is not typed, nobody is asked, though
    /// a yes lies ready.
    #[test]
    fn nobody_is_asked_without_a_terminal() {
        for (input, error) in [(false, true), (true, false), (false, false)] {
            assert_eq!(took(input, error, "yes\n"), "None", "{input} {error}");
        }
    }

    #[test]
    fn an_order_names_its_factory_and_a_whole_pin() {
        let parse = |line: &str| {
            let words: Vec<String> = line.split(' ').map(str::to_owned).collect();
            Order::parse(&words)
        };
        let (name, pin) = (|| NAME.to_owned(), "0a".repeat(32));
        for (line, order) in [
            ("on acme-web".to_owned(), Order::On(name(), None)),
            (
                format!("on acme-web --yes {pin}"),
                Order::On(name(), Some(pin.clone())),
            ),
            (
                format!("learn acme-web --yes {pin}"),
                Order::Learn(name(), Some(pin.clone())),
            ),
            ("learn acme-web".to_owned(), Order::Learn(name(), None)),
            ("keys acme-web".to_owned(), Order::Keys(name())),
            ("first acme-web".to_owned(), Order::First(name())),
            ("confirm".to_owned(), Order::Confirm),
            ("pass".to_owned(), Order::Pass),
        ] {
            assert_eq!(parse(&line), Some(order), "{line}");
        }
        for line in [
            "on",
            "on ../x",
            "on acme-web --yes",
            "on acme-web --yes yes",
            // Neither takes an answer from before.
            "first acme-web --yes",
            &format!("first acme-web --yes {pin}"),
            &format!("confirm --yes {pin}"),
            "confirm acme-web",
            "keys acme-web --yes",
            "off acme-web",
        ] {
            assert_eq!(parse(line), None, "{line}");
        }
    }

    /// The first record is there before the work begins, and a second create
    /// writes none.
    #[test]
    fn a_create_gives_a_factory_its_first_record() {
        let (_dir, l) = host();
        assert!(matches!(before(&l, "create acme-web"), Reads::Nothing));
        assert_eq!(road(&l), Ok(Road::Mcp));
        std::fs::remove_file(l.read_records().join("acme-web/record.json")).unwrap();
        // Its machine is made up: the host that runs this test can have an incus.
        let there = provision::FakeMachines::new();
        there.machine(&Target::of(NAME).unwrap(), provision::Presence::Stopped);
        assert_eq!(before_a_create(&l, &there, NAME), Ok(()));
        assert_eq!(road(&l), Err(RecordError::Missing));
        // Another word, and a factory of no settings, get none.
        let (_dir, l) = host();
        for line in [
            "drain acme-web",
            "create no-such",
            "status",
            "upgrade no-such",
        ] {
            assert!(matches!(before(&l, line), Reads::Nothing), "{line}");
        }
        assert!(!l.read_records().exists());
    }

    /// A destroy that was cut off left the name of a factory and not its record:
    /// one made anew would never be read, and nothing would say so. Where there
    /// is a machine, or that is not known, no create is stopped.
    #[test]
    fn a_create_beside_what_a_cut_destroy_left_is_refused() {
        let (_dir, l) = host();
        before(&l, "create acme-web");
        let on = Target::of(NAME).unwrap();
        let none = provision::FakeMachines::new();
        assert_eq!(before_a_create(&l, &none, NAME), Ok(()));
        std::fs::remove_file(l.read_records().join("acme-web/record.json")).unwrap();
        let why = before_a_create(&l, &none, NAME).unwrap_err();
        assert!(
            why.contains("sudo industry factory destroy acme-web --delete-disk"),
            "{why}"
        );
        let there = provision::FakeMachines::new();
        there.machine(&on, provision::Presence::Stopped);
        assert_eq!(before_a_create(&l, &there, NAME), Ok(()));
        let silent = provision::FakeMachines::new();
        silent.unreachable();
        assert_eq!(before_a_create(&l, &silent, NAME), Ok(()));
    }

    /// Only a move of a factory over HTTPS to a release without it is followed.
    /// It is drained first, for up to half an hour, and read all that time: its
    /// line stays, and nothing has led its reads to MCP then.
    #[test]
    fn a_factory_that_leaves_the_interface_is_read_until_it_moves() {
        let (_dir, l) = host();
        before(&l, "create acme-web");
        let back = "upgrade acme-web --tag v2.3.1";
        assert!(matches!(before(&l, back), Reads::Nothing));
        to_https(&l);
        let line = "acme-web.incus 192.0.2.21:8083\n";
        std::fs::write(l.read_factories(), line).unwrap();
        for stays in [
            "upgrade acme-web --tag v2.4.1",
            "upgrade acme-web --tag main",
        ] {
            assert!(matches!(before(&l, stays), Reads::Nothing), "{stays}");
            assert_eq!(std::fs::read_to_string(l.read_factories()).unwrap(), line);
        }
        // The tag of the file counts where none is given.
        for goes in [back, "upgrade acme-web"] {
            std::fs::write(l.read_factories(), line).unwrap();
            assert!(matches!(before(&l, goes), Reads::Back(_)), "{goes}");
            assert_eq!(std::fs::read_to_string(l.read_factories()).unwrap(), line);
            assert!(matches!(road(&l), Ok(Road::Https(_))), "{goes}");
        }
        // Nor is a damaged or a lost record passed over: its reads stay stopped,
        // which is said after the move.
        let record = l.read_records().join("acme-web/record.json");
        std::fs::write(&record, "{").unwrap();
        assert!(matches!(before(&l, back), Reads::Back(_)));
        std::fs::remove_file(&record).unwrap();
        assert!(matches!(before(&l, back), Reads::Back(_)));
        assert!(matches!(
            before(&l, "destroy acme-web --delete-disk"),
            Reads::Destroy(_)
        ));
    }

    /// A move back is looked at however the command ended, and a command that has nothing to
    /// do with the reads never.
    #[test]
    fn a_move_back_is_looked_at_however_it_ended() {
        let (_dir, l) = host();
        before(&l, "create acme-web");
        to_https(&l);
        for well in [true, false] {
            let moved = before(&l, "upgrade acme-web --tag v2.3.1").left(well);
            let (machine, back) = moved.expect("the reads are to be led to MCP");
            assert_eq!((machine.name.as_str(), back), (NAME, true), "{well}");
            assert!(Reads::Nothing.left(well).is_none(), "{well}");
        }
    }

    /// A destroy that did not go through forgets nothing.
    #[test]
    fn a_failed_destroy_leaves_the_record() {
        let (_dir, l) = host();
        before(&l, "create acme-web");
        let reads = before(&l, "destroy acme-web --delete-disk");
        reads.after(&l, false).unwrap();
        assert_eq!(road(&l), Ok(Road::Mcp));
        // One over MCP has nothing in the container and no line.
        let well = before(&l, "destroy acme-web --delete-disk").left(true);
        let (machine, back) = well.expect("the record is left to clear");
        assert_eq!((machine.name.as_str(), back), (NAME, false));
        let none = provision::FakeMachines::new();
        after_on(&l, &none, &machine, back).unwrap();
        assert_eq!(road(&l), Err(RecordError::Missing));
        before(&l, "create acme-web");
        assert_eq!(road(&l), Ok(Road::Mcp));
    }
}
