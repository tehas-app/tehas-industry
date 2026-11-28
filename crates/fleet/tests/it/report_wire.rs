//! The report over ssh as it runs: what each read sends to the host, and
//! each answer's words as the report said them before its reads went
//! through the machine port (IND-G1 slice 12, R10). The lines are pinned
//! by their shape here and in full by the Incus adapter's own tests; the
//! texts are written out as they were.

use std::cell::RefCell;
use std::io;

use super::report::NOW;
use fleet::report::{Machine, Report, Reported, report};
use fleet::{Output, Runner};
use provision::backend::Incus;
use provision::{How, IncusMachines, Line, MachineName, MachineState, Target, Transport};
use testing::TestDir;

/// One industry, `tehas`, with one factory of the settings, `beta`.
fn settings() -> TestDir {
    super::report::settings("\n[fleet.tehas]\nfactories = [\"beta\"]\n")
}

/// An answer: what the command gave back, or the error it ended in.
#[derive(Clone)]
enum Answer {
    Out(Option<i32>, &'static str, &'static str),
    Io(io::ErrorKind, &'static str),
}

/// Answers by a part of the line, the first that matches, or exit 0 with
/// nothing; records every program and its words.
#[derive(Default)]
struct Wire {
    answers: Vec<(&'static str, Answer)>,
    asked: RefCell<Vec<(String, Vec<String>)>>,
}

impl Wire {
    /// The host answers its release and the state read says `Running`.
    fn up() -> Wire {
        Wire::default()
            .on(" industry version", Answer::Out(Some(0), "v0.10.1\n", ""))
            .on(STATE, Answer::Out(Some(0), r#"{"status":"Running"}"#, ""))
    }

    fn on(mut self, part: &'static str, a: Answer) -> Wire {
        self.answers.insert(0, (part, a));
        self
    }

    fn asked(&self) -> Vec<(String, Vec<String>)> {
        self.asked.borrow().clone()
    }
}

impl Runner for Wire {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        self.asked
            .borrow_mut()
            .push((program.to_owned(), args.to_vec()));
        let answer = self
            .answers
            .iter()
            .find(|(p, _)| line.contains(p))
            .map(|(_, a)| a.clone());
        match answer {
            Some(Answer::Io(kind, text)) => Err(io::Error::new(kind, text)),
            Some(Answer::Out(status, stdout, stderr)) => Ok(Output {
                status,
                stdout: stdout.as_bytes().to_vec(),
                stderr: stderr.to_owned(),
            }),
            None => Ok(Output {
                status: Some(0),
                stdout: Vec::new(),
                stderr: String::new(),
            }),
        }
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn input(&self, program: &str, _: &[String], _: &[u8]) -> io::Result<Output> {
        panic!("the report gave {program} a standard input");
    }
}

/// The part of the state read's line that names the machine.
const STATE: &str = "/1.0/instances/beta/state";
/// The part of the api read's line after the factory's command.
const API: &str = "/home/tehas/tehas/bin/tehas 'api' '--json'";

fn beta(r: &Report) -> &fleet::report::Factory {
    match r {
        Report::Read { industries, .. } => &industries[0].factories[0],
        Report::Settings(p) => panic!("the settings were refused: {p:?}"),
    }
}

fn machine(w: &Wire) -> Result<Machine, String> {
    beta(&report(w, &settings(), NOW)).machine.clone().unwrap()
}

fn running(w: &Wire) -> Reported {
    beta(&report(w, &settings(), NOW)).running.clone().unwrap()
}

/// Keeps the line the adapter asks, and answers that there is no machine.
#[derive(Default)]
struct Lines(RefCell<Vec<Line>>);

impl Transport for Lines {
    fn call(
        &self,
        line: &Line,
        _: Option<&[u8]>,
        _: How,
    ) -> io::Result<factory_api::factory::Output> {
        self.0.borrow_mut().push(line.clone());
        Ok(factory_api::factory::Output {
            status: Some(1),
            stdout: Vec::new(),
            stderr: "Error: Instance not found".to_owned(),
        })
    }
}

/// The adapter's line for the state of `name`.
fn state_line(name: &str) -> Vec<String> {
    let m = IncusMachines::new(Lines::default());
    m.state(&Target::Factory(MachineName::new(name).unwrap()))
        .unwrap();
    m.transport().0.borrow()[0].argv()
}

/// ssh to the host, sudo, and the adapter's line whole: the state's, and
/// the factory's command as its user, each argument quoted.
#[test]
fn each_line_is_the_adapter_s_after_ssh_and_sudo() {
    let w = Wire::up();
    report(&w, &settings(), NOW);
    let asked = w.asked();
    let then = |a: &[String]| [vec!["tehas".to_owned(), "sudo".to_owned()], a.to_vec()].concat();
    assert_eq!(asked[1].1, then(&state_line("beta")));
    let api = ["'api'".to_owned(), "'--json'".to_owned()];
    let user = Incus {
        user: "tehas".to_owned(),
        project: None,
    };
    assert_eq!(asked[2].1, then(&user.line("beta", &api).argv()));
}

#[test]
fn each_read_is_ssh_to_the_target_as_root_with_no_input() {
    let w = Wire::up().on(
        API,
        Answer::Out(
            Some(0),
            r#"{"api":1,"tehas":"v0.24.0","repo":"acme/a","features":["status"]}"#,
            "",
        ),
    );
    let r = report(&w, &settings(), NOW);
    assert_eq!(beta(&r).running, Some(Reported::Tag("v0.24.0".to_owned())));
    let asked = w.asked();
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert_eq!(asked[0].1, ["tehas", "industry", "version"]);
    for (program, args) in &asked {
        assert_eq!(program, "ssh");
        assert_eq!(args[0], "tehas");
    }
    let (state, api) = (&asked[1].1, &asked[2].1);
    assert_eq!(state[1], "sudo");
    assert_eq!(&state[3..], ["query", STATE]);
    assert_eq!(api[1], "sudo");
    let tail = [
        "--cwd",
        "/home/tehas",
        "--",
        "runuser",
        "-u",
        "tehas",
        "--",
        "/home/tehas/tehas/bin/tehas",
        "'api'",
        "'--json'",
    ];
    assert_eq!(&api[3..5], ["exec", "beta"]);
    assert_eq!(&api[5..], tail);
}

#[test]
fn a_state_read_says_as_before() {
    let cases: [(Answer, Result<Machine, &str>); 10] = [
        (
            Answer::Out(Some(1), "", "Error: Instance not found"),
            Ok(Machine::Missing),
        ),
        (
            Answer::Out(Some(0), r#"{"status":"Stopped"}"#, ""),
            Ok(Machine::Stopped),
        ),
        (
            Answer::Out(Some(1), "", "Error: boom"),
            Err("the machine's state: exit 1: Error: boom"),
        ),
        (
            Answer::Out(Some(1), "", ""),
            Err("the machine's state: exit 1"),
        ),
        (
            Answer::Out(None, "", ""),
            Err("the machine's state: ended by a signal"),
        ),
        (
            Answer::Out(
                Some(255),
                "",
                "ssh: connect to host tehas port 22: Connection refused",
            ),
            Err(
                "the machine's state: exit 255: ssh: connect to host tehas port 22: Connection refused",
            ),
        ),
        (
            Answer::Out(Some(0), r#"{"status":"Frozen"}"#, ""),
            Err("the machine's state is neither running nor stopped"),
        ),
        (
            Answer::Out(Some(0), r#"{"status":5}"#, ""),
            Err("the machine's state is neither running nor stopped"),
        ),
        (
            Answer::Out(Some(0), r#""Running""#, ""),
            Err("the machine's state is neither running nor stopped"),
        ),
        (
            Answer::Out(Some(0), "[]", ""),
            Err("the machine's state is neither running nor stopped"),
        ),
    ];
    for (answer, want) in cases {
        let w = Wire::up().on(STATE, answer);
        assert_eq!(machine(&w), want.map_err(str::to_owned));
    }
}

#[test]
fn a_state_read_that_ends_in_an_error_says_ssh_s_words() {
    for (kind, text) in [
        (io::ErrorKind::NotFound, "ssh: No such file or directory"),
        (io::ErrorKind::TimedOut, "no answer"),
        (io::ErrorKind::BrokenPipe, "Broken pipe"),
    ] {
        let w = Wire::up().on(STATE, Answer::Io(kind, text));
        assert_eq!(machine(&w), Err(format!("ssh: {text}")));
    }
}

#[test]
fn an_api_read_says_as_before() {
    let w = Wire::up().on(API, Answer::Out(Some(1), "", "Error: boom"));
    assert_eq!(
        running(&w),
        Reported::Unread("tehas api: exit 1: Error: boom".to_owned())
    );
    let w = Wire::up().on(API, Answer::Io(io::ErrorKind::BrokenPipe, "Broken pipe"));
    // IND-G3 S3: the reader's words name the command even when the command
    // did not run, as they do for every other way the read can fail.
    assert_eq!(
        running(&w),
        Reported::Unread("tehas api: ssh: Broken pipe".to_owned())
    );
    let w = Wire::up().on(API, Answer::Out(Some(0), "not json", ""));
    assert!(
        matches!(running(&w), Reported::Unread(e) if e.starts_with("tehas api: ")),
        "an answer that does not read is said as tehas api's"
    );
}

/// Not kept: before IND-G1 slice 12 this said `the machine's state:
/// expected ident at line 1 column 2`. The adapter's one reading of the
/// state answers both this and a status industry does not know as
/// `Fault::Unread`, and the report shows the words of neither.
#[test]
fn a_state_answer_that_is_not_json_is_not_shown_either() {
    let w = Wire::up().on(STATE, Answer::Out(Some(0), "not json", ""));
    assert_eq!(
        machine(&w),
        Err("the machine's state is neither running nor stopped".to_owned())
    );
}
