//! The adapter over today's runner asks what today's callers ask: the same
//! line, through the same `Runner` method, with the same input. Each case
//! runs today's function and the port's call on one recording runner and
//! compares what each asked (IND-G1, R10: a caller that moves changes no
//! command).

use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::time::Duration;

use provision::backend::Output;
use provision::create::{self, Machine, Runner};
use provision::hold::{self, Hold};
use provision::lifecycle;
use provision::{
    Bound, EnvName, Force, GuestCommand, GuestFile, GuestPath, HostPath, Image, Keep, Kind,
    MachineName, MachineSpec, MachineState, Machines, Nic, Note, Run, Size, Target, UserName, Who,
    over_runner,
};

/// One call of the runner: which method, the line, and its input.
type Asked = (&'static str, String, Option<Vec<u8>>);

/// An answer: what the command gave back, or the error it ended in.
#[derive(Clone)]
enum Answer {
    Out(Output),
    Io(io::ErrorKind, &'static str),
}

/// Records every call, and answers each line by the longest start it was
/// given, or exit 0 with nothing printed.
#[derive(Default)]
struct Rec {
    asked: RefCell<Vec<Asked>>,
    answers: Vec<(String, Answer)>,
}

impl Rec {
    fn answering(answers: &[(&str, i32, &str)]) -> Rec {
        let mut r = Rec::default();
        for (l, s, out) in answers {
            r = r.with(l, *s, out, "");
        }
        r
    }

    fn with(mut self, line: &str, status: i32, stdout: &str, stderr: &str) -> Rec {
        self.answers.push((
            line.to_owned(),
            Answer::Out(Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: stderr.to_owned(),
            }),
        ));
        self
    }

    fn failing(mut self, line: &str, kind: io::ErrorKind, text: &'static str) -> Rec {
        self.answers.push((line.to_owned(), Answer::Io(kind, text)));
        self
    }

    fn keep(
        &self,
        how: &'static str,
        program: &str,
        args: &[String],
        stdin: Option<&[u8]>,
    ) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        let answer = self
            .answers
            .iter()
            .filter(|(l, _)| line.starts_with(l.as_str()))
            .max_by_key(|(l, _)| l.len())
            .map(|(_, a)| a.clone());
        self.asked
            .borrow_mut()
            .push((how, line, stdin.map(<[u8]>::to_vec)));
        match answer {
            None => Ok(Output {
                status: Some(0),
                ..Output::default()
            }),
            Some(Answer::Out(o)) => Ok(o),
            Some(Answer::Io(kind, text)) => Err(io::Error::new(kind, text)),
        }
    }

    fn take(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.asked.borrow_mut())
    }
}

impl Runner for Rec {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.keep("ask", program, args, None)
    }
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.keep("run", program, args, None)
    }
    fn run_env(
        &self,
        program: &str,
        args: &[String],
        _: &[(String, String)],
    ) -> io::Result<Output> {
        self.keep("run_env", program, args, None)
    }
    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        _: &[(String, String)],
    ) -> io::Result<Output> {
        self.keep("run_last_error", program, args, None)
    }
    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        self.keep("input", program, args, Some(stdin))
    }
    fn ask_within(&self, program: &str, args: &[String], _: Duration) -> io::Result<Output> {
        self.keep("ask_within", program, args, None)
    }
}

fn m() -> Machine<'static> {
    Machine {
        name: "a",
        user: "tehas",
        image: "images:debian/13",
        cpus: 4,
        memory_gib: 8,
    }
}

fn a() -> Target {
    Target::Factory(MachineName::new("a").unwrap())
}

fn quiet() -> impl FnMut(&str) {
    |_: &str| {}
}

fn stopped() -> Rec {
    Rec::answering(&[(
        "incus query /1.0/instances/a/state",
        0,
        r#"{"status":"Stopped"}"#,
    )])
}

/// Lines asked quietly, as hold and lifecycle asked them at add4c791,
/// before they moved onto the port: written out, so the callers and the
/// port are both held to them.
fn asked(lines: &[&str]) -> Vec<Asked> {
    lines
        .iter()
        .map(|l| ("ask", (*l).to_owned(), None))
        .collect()
}

#[test]
fn state_asks_as_lifecycle_did() {
    let today = asked(&["incus query /1.0/instances/a/state"]);
    let r = stopped();
    lifecycle::machine(&r, "a").unwrap();
    assert_eq!(r.take(), today);
    over_runner(&r).state(&a()).unwrap();
    assert_eq!(r.take(), today);
}

#[test]
fn notes_ask_as_the_hold_did() {
    let r = Rec::default();
    let name = MachineName::new("a").unwrap();
    let today = asked(&["incus config get a user.industry.hold"]);
    hold::read(&r, "a").unwrap();
    assert_eq!(r.take(), today);
    over_runner(&r).note(&name, Note::Hold).unwrap();
    assert_eq!(r.take(), today);

    let h = Hold {
        since: "2026-11-25T00:00:00Z".to_owned(),
        by: "someone".to_owned(),
        reason: None,
        stopped: false,
    };
    let text = serde_json::to_string(&h).unwrap();
    let set = format!("incus config set a user.industry.hold {text}");
    let today = asked(&[&set]);
    hold::write(&r, "a", &h).unwrap();
    assert_eq!(r.take(), today);
    over_runner(&r).set_note(&name, Note::Hold, &text).unwrap();
    assert_eq!(r.take(), today);

    let today = asked(&["incus config unset a user.industry.hold"]);
    hold::clear(&r, "a").unwrap();
    assert_eq!(r.take(), today);
    over_runner(&r).clear_note(&name, Note::Hold).unwrap();
    assert_eq!(r.take(), today);
}

/// The whole of what `lifecycle::start` asked: the state, the start and the
/// hold note, as the port's three calls.
#[test]
fn start_asks_as_lifecycle_did() {
    let today = asked(&[
        "incus query /1.0/instances/a/state",
        "incus start a",
        "incus config get a user.industry.hold",
    ]);
    let r = stopped();
    lifecycle::start(&r, "a", &mut quiet()).unwrap();
    assert_eq!(r.take(), today);
    let port = over_runner(&r);
    port.state(&a()).unwrap();
    port.start(&a()).unwrap();
    port.note(&MachineName::new("a").unwrap(), Note::Hold)
        .unwrap();
    assert_eq!(r.take(), today);
}

/// The whole of what `lifecycle::destroy` asked: the state, then the delete.
#[test]
fn delete_asks_as_lifecycle_did() {
    let today = asked(&["incus query /1.0/instances/a/state", "incus delete a"]);
    let r = stopped();
    lifecycle::destroy(&r, "a", true, &mut quiet()).unwrap();
    assert_eq!(r.take(), today);
    let port = over_runner(&r);
    port.state(&a()).unwrap();
    port.delete(&a(), Force::No).unwrap();
    assert_eq!(r.take(), today);
}

#[test]
fn ids_ask_as_create_does() {
    let r = Rec::answering(&[("incus exec a -- id", 0, "1000\n")]);
    create::ids(&r, &m()).unwrap();
    let today = r.take();
    over_runner(&r)
        .ids(&a(), &UserName::new("tehas").unwrap())
        .unwrap();
    assert_eq!(r.take(), today);
}

fn factory_spec() -> MachineSpec {
    MachineSpec {
        image: Image::new("images:debian/13").unwrap(),
        size: Size::new(4, 8192).unwrap(),
        apparmor: None,
        nic: Nic {
            port_isolated: true,
            ipv4: None,
            ipv4_filtered: false,
        },
        kind: Kind::Factory,
    }
}

fn steps_named(whats: &[&str]) -> Vec<create::Step> {
    create::machine_steps(&m())
        .into_iter()
        .filter(|s| whats.contains(&s.what.as_str()))
        .collect()
}

#[test]
fn launch_and_the_device_ask_as_the_machine_steps_do() {
    // Not there yet, and its device still the profile's.
    let r = Rec::answering(&[
        ("incus info a", 1, ""),
        ("incus config device get a eth0", 1, ""),
    ]);
    create::run_steps(&r, &steps_named(&["make the container"]), &mut quiet()).unwrap();
    let today = r.take();
    over_runner(&r).launch(&a(), &factory_spec()).unwrap();
    assert_eq!(r.take(), today);

    let device = steps_named(&[
        "give the machine its own network device",
        "isolate it from the other machines",
    ]);
    create::run_steps(&r, &device, &mut quiet()).unwrap();
    let today = r.take();
    over_runner(&r).set_nic(&a(), &factory_spec().nic).unwrap();
    assert_eq!(r.take(), today);
}

#[test]
fn the_boot_asks_as_the_boot_step_does() {
    let r = Rec::default();
    create::run_steps(&r, &[create::boot_step("a")], &mut quiet()).unwrap();
    let today = r.take();
    over_runner(&r)
        .wait_booted(&a(), Duration::from_secs(300))
        .unwrap();
    assert_eq!(r.take(), today);
}

/// `create::resize` reads the machine first in its own way (an `info`, and
/// `limits.memory` twice), which stays the caller's until slice 5a; every
/// write it makes is the port's resize, whole.
#[test]
fn a_resize_sets_as_create_does() {
    let r = Rec::answering(&[
        ("incus config get a limits.cpu", 0, "2\n"),
        ("incus config get a limits.memory", 0, "8GiB\n"),
    ]);
    create::resize(&r, &m(), &mut quiet()).unwrap();
    let writes: Vec<Asked> = r
        .take()
        .into_iter()
        .filter(|(how, ..)| *how != "ask")
        .collect();
    over_runner(&r)
        .resize(&a(), Size::new(4, 8192).unwrap())
        .unwrap();
    assert_eq!(r.take(), writes);
    assert_eq!(writes.len(), 1);
}

#[test]
fn a_size_reads_as_create_does() {
    let r = Rec::answering(&[
        ("incus config get a limits.cpu", 0, "4\n"),
        ("incus config get a limits.memory", 0, "8GiB\n"),
    ]);
    create::limits_off(&r, &m()).unwrap();
    let today = r.take();
    let size = over_runner(&r).size(&a()).unwrap();
    assert_eq!(r.take(), today);
    assert_eq!((size.cpus(), size.memory_mib()), (4, 8192));
}

#[test]
fn a_run_as_the_user_is_create_s_as_user() {
    let ids = create::Ids {
        uid: 1000,
        gid: 1000,
    };
    let step = create::as_user(
        &m(),
        ids,
        "/home/tehas",
        "set up tehas",
        &["tehas", "setup"],
    );
    let r = Rec::default();
    create::run_steps(&r, &[step], &mut quiet()).unwrap();
    let today = r.take();
    let path = "/home/tehas/tehas/bin:/home/tehas/.local/bin:/home/tehas/.cargo/bin:\
                /usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
    let run = Run {
        who: Who::User {
            name: UserName::new("tehas").unwrap(),
            session: Some(1000),
        },
        cwd: Some(GuestPath::new("/home/tehas").unwrap()),
        env: vec![(EnvName::new("PATH").unwrap(), path.to_owned())],
        cmd: GuestCommand::new("tehas", &["setup"]).unwrap(),
        stdin: None,
        within: Bound::Unbounded,
        guest_limit: None,
        keep: Keep::Stream,
    };
    over_runner(&r).exec(&a(), &run).unwrap();
    assert_eq!(r.take(), today);
}

#[test]
fn a_question_as_root_is_create_s() {
    let r = Rec::answering(&[("incus exec a -- systemctl show", 0, "6442450944\n")]);
    create::check_slice(&r, &m()).unwrap();
    let today = r.take();
    let words = &create::slice_memory_max(&m())[3..];
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let run = Run::new(
        Who::Root,
        GuestCommand::new(words[0], &words[1..]).unwrap(),
        Duration::from_secs(25),
    );
    over_runner(&r).exec(&a(), &run).unwrap();
    assert_eq!(r.take(), today);
}

#[test]
fn a_push_of_a_tree_is_the_release_s() {
    let dir = Path::new("/tmp/release");
    let push: Vec<create::Step> = create::release_steps(&m(), dir, "v1.0.0")
        .into_iter()
        .filter(|s| s.what == "push the release")
        .collect();
    let r = Rec::default();
    create::run_steps(&r, &push, &mut quiet()).unwrap();
    let today = r.take();
    let to = GuestFile {
        path: GuestPath::new("/var/tmp/").unwrap(),
        owner: None,
        mode: None,
    };
    over_runner(&r)
        .push(&a(), &HostPath::new(dir).unwrap(), &to, true)
        .unwrap();
    assert_eq!(r.take(), today);
}

// --- What a failure says --------------------------------------------------

const BOOM: &str = "Error: boom";

/// Today's error and the port's, for one failure of each kind: an answer
/// that failed, and a call that ended in an error.
fn both_say(
    line: &str,
    today: impl Fn(&Rec) -> String,
    port: impl Fn(&Rec) -> String,
    before: &[(&str, i32, &str)],
) {
    let failed = Rec::answering(before).with(line, 1, "", BOOM);
    assert_eq!(port(&failed), today(&failed), "{line} failed");
    let broken = Rec::answering(before).failing(line, io::ErrorKind::BrokenPipe, "incus: broken");
    assert_eq!(port(&broken), today(&broken), "{line} broke");
}

/// What a failure of `line` said at add4c791, before hold and lifecycle
/// moved onto the port, written out: the caller and the port must still
/// say it, so a change of wording fails here. `what` was in front of an
/// answer that failed, and `io` in front of a call that broke.
fn said_as_before(
    line: &str,
    what: &str,
    io: Option<&str>,
    say: impl Fn(&Rec) -> Vec<String>,
    before: &[(&str, i32, &str)],
) {
    let failed = Rec::answering(before).with(line, 1, "", BOOM);
    let want = format!("{what}: exit 1: {BOOM}");
    for got in say(&failed) {
        assert_eq!(got, want, "{line} failed");
    }
    let broken = Rec::answering(before).failing(line, io::ErrorKind::BrokenPipe, "incus: broken");
    let want = io.map_or("incus: broken".to_owned(), |w| {
        format!("{w}: incus: broken")
    });
    for got in say(&broken) {
        assert_eq!(got, want, "{line} broke");
    }
}

#[test]
fn the_hold_note_fails_in_the_hold_s_words() {
    let name = MachineName::new("a").unwrap();
    for verb in ["get", "set", "unset"] {
        let what = format!("the hold note: incus config {verb}");
        said_as_before(
            &format!("incus config {verb} a user.industry.hold"),
            &what,
            Some(&what),
            |r| {
                let port = over_runner(r);
                let h = Hold {
                    since: "2026-11-25T00:00:00Z".to_owned(),
                    by: "someone".to_owned(),
                    reason: None,
                    stopped: false,
                };
                let text = serde_json::to_string(&h).unwrap();
                let (caller, by_port) = match verb {
                    "get" => (
                        hold::read(r, "a").unwrap_err(),
                        port.note(&name, Note::Hold).unwrap_err(),
                    ),
                    "set" => (
                        hold::write(r, "a", &h).unwrap_err(),
                        port.set_note(&name, Note::Hold, &text).unwrap_err(),
                    ),
                    _ => (
                        hold::clear(r, "a").unwrap_err(),
                        port.clear_note(&name, Note::Hold).unwrap_err(),
                    ),
                };
                vec![caller, by_port.to_string()]
            },
            &[],
        );
    }
}

#[test]
fn the_state_and_the_verbs_fail_in_lifecycle_s_words() {
    let stopped = [(
        "incus query /1.0/instances/a/state",
        0,
        r#"{"status":"Stopped"}"#,
    )];
    said_as_before(
        "incus query /1.0/instances/a/state",
        "the machine's state",
        None,
        |r| {
            vec![
                lifecycle::machine(r, "a").unwrap_err(),
                over_runner(r).state(&a()).unwrap_err().to_string(),
            ]
        },
        &[],
    );
    // A status that is not text reads as none, in the words of before.
    let odd = Rec::answering(&[("incus query /1.0/instances/a/state", 0, r#"{"status":5}"#)]);
    let want = "the machine's state: None is neither running nor stopped";
    assert_eq!(over_runner(&odd).state(&a()).unwrap_err().to_string(), want);
    assert_eq!(lifecycle::machine(&odd, "a").unwrap_err(), want);
    said_as_before(
        "incus start a",
        "incus start",
        None,
        |r| {
            vec![
                lifecycle::start(r, "a", &mut quiet()).unwrap_err(),
                over_runner(r).start(&a()).unwrap_err().to_string(),
            ]
        },
        &stopped,
    );
    said_as_before(
        "incus delete a",
        "incus delete",
        None,
        |r| {
            vec![
                lifecycle::destroy(r, "a", true, &mut quiet()).unwrap_err(),
                over_runner(r)
                    .delete(&a(), Force::No)
                    .unwrap_err()
                    .to_string(),
            ]
        },
        &stopped,
    );
}

#[test]
fn ids_and_the_size_fail_in_create_s_words() {
    let tehas = UserName::new("tehas").unwrap();
    both_say(
        "incus exec a -- id -u tehas",
        |r| create::ids(r, &m()).unwrap_err(),
        |r| over_runner(r).ids(&a(), &tehas).unwrap_err().to_string(),
        &[],
    );
    // Incus refusing the exec reads in the same words.
    let refused = Rec::default().with(
        "incus exec a -- id -u tehas",
        1,
        "",
        "Error: Instance not found",
    );
    assert_eq!(
        over_runner(&refused)
            .ids(&a(), &tehas)
            .unwrap_err()
            .to_string(),
        create::ids(&refused, &m()).unwrap_err()
    );
    for key in ["limits.cpu", "limits.memory"] {
        let fine = [
            ("incus config get a limits.cpu", 0, "4\n"),
            ("incus config get a limits.memory", 0, "8GiB\n"),
        ];
        both_say(
            &format!("incus config get a {key}"),
            |r| create::limits_off(r, &m()).unwrap_err(),
            |r| over_runner(r).size(&a()).unwrap_err().to_string(),
            &fine,
        );
    }
}

/// fleet carries this line to a host over ssh: the factory's own command
/// as its user, the line fleet's `Ssh` backend wrote itself before.
#[test]
fn a_factory_s_line_is_fleet_s_of_before() {
    let incus = provision::backend::Incus {
        user: "tehas".to_owned(),
    };
    let args = ["'api'".to_owned(), "'--json'".to_owned()];
    assert_eq!(
        incus.line("beta", &args).argv(),
        [
            "incus",
            "exec",
            "beta",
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
        ]
    );
}
