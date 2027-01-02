//! The adapter over today's runner asks what today's callers ask: the same
//! line, through the same `Runner` method, with the same input. Each case
//! runs today's function and the port's call on one recording runner and
//! compares what each asked (IND-G1, R10: a caller that moves changes no
//! command).

use std::cell::RefCell;
use std::io;
use std::path::Path;
use std::time::Duration;

use provision::Hold;
use provision::Output;
use provision::create::{self, Machine, Runner};
use provision::lifecycle;
use provision::{
    Bound, Bridge, BridgeProbe, BridgeSpec, EnvName, Force, GuestCommand, GuestFile, GuestPath,
    HostName, HostPath, Image, Keep, Kind, MachineHost, MachineName, MachineSpec, MachineState,
    Machines, NameSuffix, Nic, Note, Reach, Run, Service, Size, Status, Target, UserName, Who,
    over_runner,
};

/// One call of the runner: which method, the line, and its input.
pub(super) type Asked = (String, String, Option<Vec<u8>>);

/// An answer: what the command gave back, or the error it ended in.
#[derive(Clone)]
enum Answer {
    Out(Output),
    Io(io::ErrorKind, &'static str),
}

/// Records every call, and answers each line by the longest start it was
/// given, or exit 0 with nothing printed. A copy down of a folder that exits
/// 0 leaves an empty one at its target.
#[derive(Default)]
pub(super) struct Rec {
    asked: RefCell<Vec<Asked>>,
    answers: Vec<(String, Answer)>,
    project: Option<String>,
}

impl Rec {
    pub(super) fn answering(answers: &[(&str, i32, &str)]) -> Rec {
        let mut r = Rec::default();
        for (l, s, out) in answers {
            r = r.with(l, *s, out, "");
        }
        r
    }

    pub(super) fn with(mut self, line: &str, status: i32, stdout: &str, stderr: &str) -> Rec {
        self.answers.push((
            line.to_owned(),
            Answer::Out(Output {
                status: Some(status),
                stdout: stdout.as_bytes().to_vec(),
                stderr: stderr.to_owned(),
                stderr_bytes: 0,
            }),
        ));
        self
    }

    /// An answer whose output is `stdout`'s bytes, which need not be text.
    pub(super) fn with_bytes(mut self, line: &str, status: i32, stdout: &[u8]) -> Rec {
        self.answers.push((
            line.to_owned(),
            Answer::Out(Output {
                status: Some(status),
                stdout: stdout.to_vec(),
                stderr: String::new(),
                stderr_bytes: 0,
            }),
        ));
        self
    }

    pub(super) fn failing(mut self, line: &str, kind: io::ErrorKind, text: &'static str) -> Rec {
        self.answers.push((line.to_owned(), Answer::Io(kind, text)));
        self
    }

    /// The runner of a run that names the Incus project `name`.
    pub(super) fn in_project(mut self, name: &str) -> Rec {
        self.project = Some(name.to_owned());
        self
    }

    fn keep(
        &self,
        how: &str,
        program: &str,
        args: &[String],
        stdin: Option<&[u8]>,
    ) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        // As Incus 7.8 refuses it, whatever the test answers.
        let flagged = args.iter().any(|a| a.starts_with("--project"));
        if program == "incus" && flagged && args.iter().any(|a| a == "query") {
            self.asked.borrow_mut().push((how.to_owned(), line, None));
            return Ok(Output {
                status: Some(1),
                stderr: "Error: --project cannot be used with the query command".to_owned(),
                ..Output::default()
            });
        }
        let answer = self
            .answers
            .iter()
            .filter(|(l, _)| line.starts_with(l.as_str()))
            .max_by_key(|(l, _)| l.len())
            .map(|(_, a)| a.clone());
        self.asked
            .borrow_mut()
            .push((how.to_owned(), line, stdin.map(<[u8]>::to_vec)));
        match answer {
            None => {
                if args.iter().any(|a| a == "pull") && args.iter().any(|a| a == "--recursive") {
                    std::fs::create_dir(args.last().expect("a pull has a target"))?;
                }
                Ok(Output {
                    status: Some(0),
                    ..Output::default()
                })
            }
            Some(Answer::Out(o)) => Ok(o),
            Some(Answer::Io(kind, text)) => Err(io::Error::new(kind, text)),
        }
    }

    pub(super) fn take(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.asked.borrow_mut())
    }
}

impl Runner for Rec {
    fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self).with_project(self.project.clone())
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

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
    fn run_env_within(
        &self,
        program: &str,
        args: &[String],
        _: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        self.keep(&format!("run_env_within {bound:?}"), program, args, None)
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
    fn input_within(
        &self,
        program: &str,
        args: &[String],
        stdin: &[u8],
        bound: Duration,
    ) -> io::Result<Output> {
        self.keep(
            &format!("input_within {bound:?}"),
            program,
            args,
            Some(stdin),
        )
    }
    fn run_last_error_within(
        &self,
        program: &str,
        args: &[String],
        _: &[(String, String)],
        bound: Duration,
    ) -> io::Result<Output> {
        self.keep(
            &format!("run_last_error_within {bound:?}"),
            program,
            args,
            None,
        )
    }
    fn ask_within(&self, program: &str, args: &[String], bound: Duration) -> io::Result<Output> {
        self.keep(&format!("ask_within {bound:?}"), program, args, None)
    }
}

/// The parity laws run the destroy where the factory is never asked: the
/// machine is stopped, or its state answer already says what the port's
/// delete answers. This backend holds nothing and says so; it is never
/// reached, and it borrows no runner, so its answer crosses threads.
struct NoFactory;

impl provision::Backend for NoFactory {
    async fn run(&self, _factory: &str, _args: &[String]) -> io::Result<Output> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the parity laws ask the machine, not the factory",
        ))
    }
}

pub(super) fn m() -> Machine<'static> {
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

pub(super) fn quiet() -> impl FnMut(&str) {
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
        .map(|l| ("ask".to_owned(), (*l).to_owned(), None))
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
    provision::hold_read(&r, "a").unwrap();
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
    provision::hold_write(&r, "a", &h).unwrap();
    assert_eq!(r.take(), today);
    over_runner(&r).set_note(&name, Note::Hold, &text).unwrap();
    assert_eq!(r.take(), today);

    let today = asked(&["incus config unset a user.industry.hold"]);
    provision::clear(&r, "a").unwrap();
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
#[tokio::test]
async fn delete_asks_as_lifecycle_did() {
    let mut today = asked(&["incus query /1.0/instances/a/state", "incus delete a"]);
    today[1].0 = "ask_within 1800s".to_owned();
    let r = stopped();
    lifecycle::destroy(&r, &NoFactory, "a", true, &mut quiet())
        .await
        .unwrap();
    assert_eq!(r.take(), today);
    let port = over_runner(&r);
    port.state(&a()).unwrap();
    port.delete(&a(), Force::No).unwrap();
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
        .unwrap()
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
        .wait_booted(&a(), Duration::from_secs(300), &mut |_| {})
        .unwrap();
    assert_eq!(r.take(), today);
}

#[test]
fn a_size_reads_as_create_does() {
    let r = Rec::answering(&[
        ("incus config get a limits.cpu", 0, "4\n"),
        ("incus config get a limits.memory", 0, "8GiB\n"),
    ]);
    create::limits_off(&r, &m()).unwrap();
    let today = r.take();
    let size = over_runner(&r).limits(&a()).unwrap();
    assert_eq!(r.take(), today);
    assert_eq!(size, provision::Limits::of(Size::new(4, 8192).unwrap()));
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
    )
    .unwrap();
    let r = Rec::default();
    create::run_steps(&r, &[step], &mut quiet()).unwrap();
    let today = r.take();
    let path = "/home/tehas/tehas/bin:/home/tehas/.local/bin:/home/tehas/.cargo/bin:\
                /usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";
    let run = Run {
        alone: false,
        setup: None,
        who: Who::User {
            name: UserName::new("tehas").unwrap(),
            session: Some(1000),
        },
        cwd: Some(GuestPath::new("/home/tehas").unwrap()),
        env: vec![(EnvName::new("PATH").unwrap(), path.to_owned())],
        cmd: GuestCommand::new("tehas", &["setup"]).unwrap(),
        stdin: None,
        within: Bound::Within(provision::STEP_BOUND),
        guest_limit: provision::guest_limit(provision::STEP_BOUND),
        keep: Keep::Stream,
    };
    over_runner(&r).exec(&a(), &run).unwrap();
    assert_eq!(r.take(), today);
}

#[test]
fn a_push_of_a_tree_is_the_release_s() {
    let dir = Path::new("/tmp/release");
    let work = "/root/tehas-release.t7Hq2Nxv4P";
    let staging = "/var/lib/tehas-stage.k3Jd9QpX2a";
    let push: Vec<create::Step> = create::release_steps(&m(), dir, "v1.0.0", None, work, staging)
        .unwrap()
        .into_iter()
        .filter(|s| s.what == "push the release")
        .collect();
    let r = Rec::default();
    create::run_steps(&r, &push, &mut quiet()).unwrap();
    let today = r.take();
    let to = GuestFile {
        alone: false,
        after_setup: false,
        path: GuestPath::new(&format!("{work}/")).unwrap(),
        owner: None,
        mode: None,
    };
    over_runner(&r)
        .push(&a(), &HostPath::new(dir).unwrap(), &to, true)
        .unwrap();
    assert_eq!(r.take(), today);
}

// --- What a failure says --------------------------------------------------

pub(super) const BOOM: &str = "Error: boom";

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
    let want = format!("{what}: exit 1: it said \"{BOOM}\"");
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
                        provision::hold_read(r, "a").unwrap_err(),
                        port.note(&name, Note::Hold).unwrap_err(),
                    ),
                    "set" => (
                        provision::hold_write(r, "a", &h).unwrap_err(),
                        port.set_note(&name, Note::Hold, &text).unwrap_err(),
                    ),
                    _ => (
                        provision::clear(r, "a").unwrap_err(),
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
}

/// The delete failed on a stopped machine: lifecycle says it as the port
/// says it, and both as the words of before said it. (The destroy keeps
/// these words for its ordinary stop; its laws of a half-created machine
/// are in the lifecycle's own file.)
#[tokio::test]
async fn the_delete_fails_in_lifecycle_s_words() {
    let stopped = [(
        "incus query /1.0/instances/a/state",
        0,
        r#"{"status":"Stopped"}"#,
    )];
    let failed = Rec::answering(&stopped).with("incus delete a", 1, "", BOOM);
    let want = format!("incus delete: exit 1: it said \"{BOOM}\"");
    assert_eq!(
        lifecycle::destroy(&failed, &NoFactory, "a", true, &mut quiet())
            .await
            .unwrap_err(),
        want,
        "delete failed"
    );
    assert_eq!(
        over_runner(&failed)
            .delete(&a(), Force::No)
            .unwrap_err()
            .to_string(),
        want,
        "delete failed"
    );
    let broken = Rec::answering(&stopped).failing(
        "incus delete a",
        io::ErrorKind::BrokenPipe,
        "incus: broken",
    );
    assert_eq!(
        lifecycle::destroy(&broken, &NoFactory, "a", true, &mut quiet())
            .await
            .unwrap_err(),
        "incus: broken. Incus may still be deleting it: sudo industry factory destroy a \
         --delete-disk, run again, says whether it is gone",
        "delete broke"
    );
    assert_eq!(
        over_runner(&broken)
            .delete(&a(), Force::No)
            .unwrap_err()
            .to_string(),
        "incus: broken",
        "delete broke"
    );
}

#[test]
fn the_size_fails_in_create_s_words() {
    for key in ["limits.cpu", "limits.memory"] {
        let fine = [
            ("incus config get a limits.cpu", 0, "4\n"),
            ("incus config get a limits.memory", 0, "8GiB\n"),
        ];
        both_say(
            &format!("incus config get a {key}"),
            |r| create::limits_off(r, &m()).unwrap_err(),
            |r| over_runner(r).limits(&a()).unwrap_err().to_string(),
            &fine,
        );
    }
}

// --- create's machine part, as it asked and said at c40758f1 ---------------
//
// IND-G1 slice 5a moves these onto the port. Each line, the runner method it
// went through, each line said and each error is written out as it was at
// c40758f1, so the caller is held to them whichever way it asks.

/// Lines as the runner method of each asked them.
pub(super) fn by(lines: &[(&str, &str)]) -> Vec<Asked> {
    lines
        .iter()
        .map(|(how, l)| ((*how).to_owned(), (*l).to_owned(), None))
        .collect()
}

pub(super) fn run_saying(r: &Rec, steps: &[create::Step]) -> (Result<(), String>, Vec<String>) {
    let mut said = Vec::new();
    let done = create::run_steps(r, steps, &mut |l: &str| said.push(l.to_owned()));
    (done, said)
}

const LAUNCH: &str = "incus launch images:debian/13 a -c security.nesting=true \
     -c security.syscalls.intercept.mknod=true -c security.syscalls.intercept.setxattr=true \
     -c limits.cpu=4 -c limits.memory=8GiB --device eth0,security.port_isolation=true";
const BOOT: &str = "timeout --kill-after=2s 20s incus exec a -- systemctl is-system-running";

/// A machine not made yet: every step runs, in order.
fn fresh() -> Rec {
    Rec::answering(&[
        ("incus info a", 1, ""),
        ("incus exec a -- true", 1, ""),
        ("incus exec a -- id -u tehas", 1, ""),
        (
            "incus config device get a eth0 security.port_isolation",
            1,
            "",
        ),
    ])
}

#[test]
fn the_machine_steps_ask_and_say_as_at_c40758f1() {
    let r = fresh();
    let (done, said) = run_saying(&r, &create::machine_steps(&m()).unwrap());
    done.unwrap();
    assert_eq!(
        r.take(),
        by(&[
            ("ask", "incus info a"),
            // Ended at LAUNCH_BOUND, the 30 min of the runner's flat bound
            // it rode.
            ("run_env_within 1800s", LAUNCH),
            ("ask", "incus exec a -- true"),
            // IND-G1 slice 5a: the port's start, asked within its bound.
            ("ask", "incus start a"),
            ("ask", BOOT),
            ("ask", "incus exec a -- id -u tehas"),
            // IND-G1 slice 5a: streamed, and ended at USER_BOUND.
            (
                "run_env_within 120s",
                "incus exec a -- useradd --create-home --shell /bin/bash tehas"
            ),
            (
                "ask",
                "incus config device get a eth0 security.port_isolation"
            ),
            // Both ended at NIC_BOUND.
            (
                "run_env_within 120s",
                "incus config device override a eth0 security.port_isolation=true"
            ),
            (
                "run_env_within 120s",
                "incus config device set a eth0 security.port_isolation=true"
            ),
            // Ended at RELOAD_BOUND.
            (
                "run_env_within 120s",
                "incus exec a -- systemctl daemon-reload"
            ),
        ])
    );
    assert_eq!(
        said,
        [
            "make the container",
            "start it",
            "wait for systemd",
            "make the factory user",
            "give the machine its own network device",
            "isolate it from the other machines",
            "let systemd see the machine's size",
        ]
    );

    // A machine made before: what is there is said and skipped.
    let r = Rec::default();
    let (done, said) = run_saying(&r, &create::machine_steps(&m()).unwrap());
    done.unwrap();
    assert_eq!(
        r.take(),
        by(&[
            ("ask", "incus info a"),
            ("ask", "incus exec a -- true"),
            ("ask", BOOT),
            ("ask", "incus exec a -- id -u tehas"),
            (
                "ask",
                "incus config device get a eth0 security.port_isolation"
            ),
            (
                "run_env_within 120s",
                "incus config device set a eth0 security.port_isolation=true"
            ),
            // Ended at RELOAD_BOUND.
            (
                "run_env_within 120s",
                "incus exec a -- systemctl daemon-reload"
            ),
        ])
    );
    assert_eq!(
        said,
        [
            "make the container: already done",
            "start it: already done",
            "wait for systemd",
            "make the factory user: already done",
            "give the machine its own network device: already done",
            "isolate it from the other machines",
            "let systemd see the machine's size",
        ]
    );
}

#[test]
fn each_machine_step_fails_in_its_words_as_at_c40758f1() {
    // IND-G1 slice 5a: the start fails in the port's fuller words, and the
    // device's two writes in the first step's name, both one port call.
    let device = "give the machine its own network device";
    for (line, what, failed_as) in [
        ("incus launch", "make the container", ""),
        ("incus start a", "start it", "incus start: "),
        ("incus exec a -- useradd", "make the factory user", ""),
        ("incus config device override", device, ""),
        ("incus config device set", device, ""),
        (
            "incus exec a -- systemctl daemon-reload",
            "let systemd see the machine's size",
            "",
        ),
    ] {
        let failed = fresh().with(line, 1, "", BOOM);
        let (done, _) = run_saying(&failed, &create::machine_steps(&m()).unwrap());
        // Words of a command in the machine are the machine's.
        let who = if line.starts_with("incus exec") {
            "the machine"
        } else {
            "it"
        };
        assert_eq!(
            done.unwrap_err(),
            format!("{what}: {failed_as}exit 1: {who} said \"{BOOM}\"")
        );
        let broken = fresh().failing(line, io::ErrorKind::BrokenPipe, "incus: broken");
        let (done, _) = run_saying(&broken, &create::machine_steps(&m()).unwrap());
        assert_eq!(done.unwrap_err(), format!("{what}: incus: broken"));
    }
}

#[test]
fn the_boot_says_and_fails_as_at_c40758f1() {
    let degraded = Rec::default().with(BOOT, 1, "degraded\n", "");
    let (done, said) = run_saying(&degraded, &[create::boot_step("a")]);
    done.unwrap();
    assert_eq!(
        said,
        [
            "wait for systemd",
            "wait for systemd: a is degraded, a unit failed"
        ]
    );

    let stuck = Rec::default().with(BOOT, 1, "initializing\n", "");
    let (done, said) = run_saying(&stuck, &[create::boot_step("a")]);
    assert_eq!(
        done.unwrap_err(),
        "wait for systemd: container a has not booted after 300 seconds, last state: \
         initializing; `incus exec a -- systemctl list-jobs` shows what it waits for"
    );
    assert_eq!(said, ["wait for systemd", "wait for systemd: initializing"]);

    let broken = Rec::default().failing(BOOT, io::ErrorKind::TimedOut, "incus: no answer in 25s");
    let (done, _) = run_saying(&broken, &[create::boot_step("a")]);
    assert_eq!(
        done.unwrap_err(),
        "wait for systemd: a: incus: no answer in 25s"
    );
}

const CPU: &str = "incus config get a limits.cpu";
const MEMORY: &str = "incus config get a limits.memory";
const STATE: &str = "incus query /1.0/instances/a/state";
const LIST: &str = "incus list --format csv -c n ^a$";
const RUNNING: &str = r#"{"status":"Running"}"#;
const STOPPED: &str = r#"{"status":"Stopped"}"#;

/// A machine in `state` with these limits.
fn sized_in(state: &str, cpu: &str, memory: &str) -> Rec {
    Rec::answering(&[(STATE, 0, state), (CPU, 0, cpu), (MEMORY, 0, memory)])
}

fn sized(cpu: &str, memory: &str) -> Rec {
    sized_in(RUNNING, cpu, memory)
}

fn resize(r: &Rec) -> (Result<(), String>, Vec<String>) {
    let mut said = Vec::new();
    let done = create::resize(r, &m(), &mut |l: &str| said.push(l.to_owned()));
    (done, said)
}

// IND-G1 slice 5a: resize asks the machine's state once, in place of
// c40758f1's `info` and `exec -- true`, and reads the limits once; a memory
// limit is said in its largest whole unit. What it changes, and when it
// refuses, are as at c40758f1.

#[test]
fn a_resize_asks_and_says_as_at_c40758f1() {
    // Not made yet: left to the launch. The state says it is gone and the
    // strict read says the host's list has it not.
    let r = Rec::default()
        .with(STATE, 1, "", "Error: Instance not found")
        .with(LIST, 0, "", "");
    assert_eq!(resize(&r), (Ok(()), vec![]));
    assert_eq!(r.take(), by(&[("ask", STATE), ("ask", LIST)]));

    // The state says it is gone and the list says it is there: the size
    // check is not skipped on a pair that disagrees.
    let r = Rec::default()
        .with(STATE, 1, "", "Error: Instance not found")
        .with(LIST, 0, "a\n", "");
    assert_eq!(
        resize(&r).0,
        Err(
            "read the state of a: its state says it is not there and the host's list says it is"
                .to_owned()
        )
    );
    assert_eq!(r.take(), by(&[("ask", STATE), ("ask", LIST)]));

    // A strict read that cannot answer does not skip the check either.
    let r = Rec::default()
        .with(STATE, 1, "", "Error: Instance not found")
        .with(LIST, 1, "", BOOM);
    assert_eq!(
        resize(&r).0,
        Err("read the state of a: `incus list` exited 1: Error: boom".to_owned())
    );
    assert_eq!(r.take(), by(&[("ask", STATE), ("ask", LIST)]));

    let r = sized("4\n", "8GiB\n");
    assert_eq!(
        resize(&r),
        (Ok(()), vec!["the machine is at its size".to_owned()])
    );
    assert_eq!(
        r.take(),
        by(&[("ask", STATE), ("ask", CPU), ("ask", MEMORY)])
    );

    // More for a running machine: given at once.
    let r = sized("2\n", "4096MiB\n");
    assert_eq!(
        resize(&r),
        (
            Ok(()),
            vec![
                "give the machine its size (limits.cpu is \"2\", its size has 4; \
                 limits.memory is \"4GiB\", its size has 8GiB)"
                    .to_owned()
            ]
        )
    );
    assert_eq!(
        r.take(),
        by(&[
            ("ask", STATE),
            ("ask", CPU),
            ("ask", MEMORY),
            // Ended at RESIZE_BOUND.
            (
                "run_env_within 120s",
                "incus config set a limits.cpu=4 limits.memory=8GiB"
            ),
        ])
    );
}

#[test]
fn a_resize_refuses_and_fails_as_at_c40758f1() {
    let refused = |memory: &str| {
        format!(
            "limits.memory of a is {memory:?} and its size has 8GiB: less memory under a \
             running machine can kill its cycles. Drain it (industry factory drain a), stop it \
             (industry factory stop a), then create it again"
        )
    };
    // Less memory under a running machine waits for it to stop.
    let r = sized("4\n", "16GiB\n");
    assert_eq!(resize(&r).0, Err(refused("16GiB")));
    assert_eq!(
        r.take(),
        by(&[("ask", STATE), ("ask", CPU), ("ask", MEMORY)])
    );
    // A limit that is not set, pinned or a share reads as more than the
    // size: refused while it runs, given once it is stopped.
    for (cpu, memory) in [("", ""), ("0-3", "50%"), ("0,2", "")] {
        let r = sized(cpu, memory);
        assert_eq!(resize(&r).0, Err(refused(memory)));
        let r = sized_in(STOPPED, cpu, memory);
        let (done, said) = resize(&r);
        done.unwrap();
        assert_eq!(
            said,
            [format!(
                "give the machine its size (limits.cpu is {cpu:?}, its size has 4; \
                 limits.memory is {memory:?}, its size has 8GiB)"
            )]
        );
    }
    // A limit the host would not take stops it.
    let r = sized("4\n", "lots\n");
    assert_eq!(
        resize(&r).0,
        Err("read limits.memory of a: \"lots\" is not a memory limit".to_owned())
    );
    for line in [CPU, MEMORY] {
        let key = &line["incus config get a ".len()..];
        let failed = sized("2\n", "8GiB\n").with(line, 1, "", BOOM);
        assert_eq!(
            resize(&failed).0,
            Err(format!("read {key} of a: exit 1: it said \"{BOOM}\""))
        );
        let broken =
            sized("2\n", "8GiB\n").failing(line, io::ErrorKind::BrokenPipe, "incus: broken");
        assert_eq!(
            resize(&broken).0,
            Err(format!("read {key} of a: incus: broken"))
        );
    }
    // A state that cannot be read stops it: a machine that is there may
    // not be left at its old size.
    let failed = Rec::default().with(STATE, 1, "", BOOM);
    assert_eq!(
        resize(&failed).0,
        Err(format!(
            "read the state of a: the machine's state: exit 1: it said \"{BOOM}\""
        ))
    );
    assert_eq!(failed.take(), by(&[("ask", STATE)]));
    let frozen = sized_in(r#"{"status":"Frozen"}"#, "2\n", "8GiB\n");
    assert_eq!(
        resize(&frozen).0,
        Err(
            "read the state of a: the machine's state: Some(\"Frozen\") is neither \
             running nor stopped"
                .to_owned()
        )
    );
    let failed = sized("2\n", "8GiB\n").with("incus config set", 1, "", BOOM);
    assert_eq!(
        resize(&failed).0,
        Err(format!(
            "give the machine its size (limits.cpu is \"2\", its size has 4): exit 1: it said \"{BOOM}\""
        ))
    );
}

#[test]
fn the_slice_asks_and_fails_as_at_c40758f1() {
    const SHOW: &str = "incus exec a -- systemctl show tehas.slice -p MemoryMax --value";
    let r = Rec::answering(&[(SHOW, 0, "6442450944\n")]);
    create::check_slice(&r, &m()).unwrap();
    assert_eq!(r.take(), by(&[("ask", SHOW)]));
    let failed = Rec::default().with(SHOW, 1, "", BOOM);
    assert_eq!(
        create::check_slice(&failed, &m()).unwrap_err(),
        format!("read tehas.slice: exit 1: the machine said \"{BOOM}\"")
    );
    let refused = Rec::default().with(SHOW, 1, "", "Error: Instance is not running");
    assert_eq!(
        create::check_slice(&refused, &m()).unwrap_err(),
        "read tehas.slice: exit 1: it said \"Error: Instance is not running\""
    );
    let broken = Rec::default().failing(SHOW, io::ErrorKind::BrokenPipe, "incus: broken");
    assert_eq!(
        create::check_slice(&broken, &m()).unwrap_err(),
        "read tehas.slice: incus: broken"
    );
    let behind = Rec::answering(&[(SHOW, 0, "4294967296\n")]);
    assert_eq!(
        create::check_slice(&behind, &m()).unwrap_err(),
        "tehas.slice's MemoryMax is 4.0 GiB, not 75% of the size's 8 GiB (6.0 GiB): \
         systemd in the machine does not see its size"
    );
}

#[test]
fn ids_ask_and_fail_as_at_c40758f1() {
    let r = Rec::answering(&[("incus exec a -- id", 0, "1000\n")]);
    assert_eq!(
        create::ids(&r, &m()).unwrap(),
        create::Ids {
            uid: 1000,
            gid: 1000
        }
    );
    assert_eq!(
        r.take(),
        by(&[
            ("ask", "incus exec a -- id -u tehas"),
            ("ask", "incus exec a -- id -g tehas"),
        ])
    );
    for flag in ["-u", "-g"] {
        let line = format!("incus exec a -- id {flag} tehas");
        let fine = [("incus exec a -- id", 0, "1000\n")];
        let failed = Rec::answering(&fine).with(&line, 1, "", BOOM);
        assert_eq!(
            create::ids(&failed, &m()).unwrap_err(),
            format!("id {flag} tehas: exit 1: it said \"{BOOM}\"")
        );
        let broken =
            Rec::answering(&fine).failing(&line, io::ErrorKind::BrokenPipe, "incus: broken");
        assert_eq!(create::ids(&broken, &m()).unwrap_err(), "incus: broken");
        let odd = Rec::answering(&fine).with(&line, 0, "lots\n", "");
        assert_eq!(
            create::ids(&odd, &m()).unwrap_err(),
            format!("id {flag} tehas: not a number")
        );
    }
}

// The question whether the machine runs the release's tag is gone: what
// `~/tehas/current` points at is a link under the factory's own home, and
// nothing a login user can write decides what root runs
// (tehas-app/tehas-industry#2667). Its pin, the tag asked as at c40758f1,
// went with it.

// --- The host's side, as industry-host asked it at b76a24f5 ---------------
//
// Before industry-host moved onto the port (IND-G1 slice 10), init's
// preflight, its storage, its bridge and profile, the check's probe on the
// bridge and the doctor's read of a workshop file ran these lines, written
// out here so the port is held to them.

const PRESEED_AT_BASE: &str = "storage_pools:
- name: default
  driver: dir
profiles:
- name: default
  devices:
    root:
      path: /
      pool: default
      type: disk
";

/// The one line that asks the hosts of the code host, and which of them it
/// reached: before #2932 it asked the home page of one of them with wget.
const REACHED_SH: &str = "end=$(($(date +%s) + $1)); shift; for h do \
    (until timeout 3 nc -z -w 3 \"$h\" 443 2>/dev/null; \
    do [ \"$(date +%s)\" -lt \"$end\" ] || exit; sleep 1; done; echo \"$h\") & done; wait";

fn suffix() -> NameSuffix {
    NameSuffix::new("tehas").unwrap()
}

fn bridge_at() -> std::net::Ipv4Addr {
    "192.0.2.1".parse().unwrap()
}

#[test]
fn the_host_s_tools_and_storage_ask_as_init_did() {
    let r = Rec::default();
    let port = over_runner(&r);
    port.version().unwrap();
    port.pool().unwrap();
    assert_eq!(
        r.take(),
        asked(&["incus --version", "incus storage show default"])
    );
    port.init_storage().unwrap();
    assert_eq!(
        r.take(),
        vec![(
            "input".to_owned(),
            "incus admin init --preseed".to_owned(),
            Some(PRESEED_AT_BASE.as_bytes().to_vec()),
        )]
    );
}

#[test]
fn the_bridge_s_changes_ask_as_init_did() {
    let r = Rec::default();
    let port = over_runner(&r);
    let spec = |names| BridgeSpec {
        at: bridge_at(),
        prefix: 24,
        names,
    };
    port.create_bridge(&spec(None)).unwrap();
    port.create_bridge(&spec(Some(suffix()))).unwrap();
    port.set_bridge_names(&suffix(), bridge_at()).unwrap();
    assert!(port.profile_on_bridge().unwrap());
    port.attach_profile().unwrap();
    assert_eq!(
        r.take(),
        asked(&[
            "incus network create incusbr0 ipv4.address=192.0.2.1/24 ipv4.nat=true ipv6.address=none",
            "incus network create incusbr0 ipv4.address=192.0.2.1/24 ipv4.nat=true ipv6.address=none \
             raw.dnsmasq=address=/tehas/192.0.2.1\nlocal=/tehas/",
            "incus network set incusbr0 raw.dnsmasq=address=/tehas/192.0.2.1\nlocal=/tehas/",
            "incus profile device get default eth0 network",
            "incus profile device add default eth0 nic network=incusbr0 name=eth0",
        ])
    );
    let off = Rec::answering(&[("incus profile device get", 1, "")]);
    assert!(!over_runner(&off).profile_on_bridge().unwrap());
}

/// What the port says of a failure of `line`: the answer that failed, and
/// the call that broke, as init's `must` gave them. What init said in front
/// is its own.
fn port_says(line: &str, port: impl Fn(&Rec) -> String) {
    let failed = Rec::default().with(line, 1, "", BOOM);
    assert_eq!(
        port(&failed),
        format!("exit 1: it said \"{BOOM}\""),
        "{line} failed"
    );
    let broken = Rec::default().failing(line, io::ErrorKind::BrokenPipe, "incus: broken");
    assert_eq!(port(&broken), "incus: broken", "{line} broke");
}

#[test]
fn the_host_s_changes_fail_as_init_s_must_did() {
    let spec = BridgeSpec {
        at: bridge_at(),
        prefix: 24,
        names: None,
    };
    port_says("incus network create", |r| {
        over_runner(r).create_bridge(&spec).unwrap_err().to_string()
    });
    port_says("incus network set", |r| {
        over_runner(r)
            .set_bridge_names(&suffix(), bridge_at())
            .unwrap_err()
            .to_string()
    });
    port_says("incus profile device add", |r| {
        over_runner(r).attach_profile().unwrap_err().to_string()
    });
    port_says("incus admin init", |r| {
        over_runner(r).init_storage().unwrap_err().to_string()
    });
}

fn gateway() -> Reach {
    Reach::Gateway("192.0.2.1:8480".parse().unwrap())
}

fn code_host(name: &str) -> Reach {
    Reach::CodeHost(HostName::new(name).unwrap())
}

/// The hosts are asked in one line, and each has its own answer: what the
/// line printed, however it ended.
#[test]
fn the_probe_asks_all_hosts_in_one_line_and_tells_them_apart() {
    let nc = "incus exec industry-check -- nc -z -w 3 192.0.2.1 8480";
    let one = format!("incus exec industry-check -- sh -c {REACHED_SH} sh 18 git.example");
    let sh = format!("{one} files.example");
    let delete = "incus delete --force industry-check";
    let (git, files) = (code_host("git.example"), code_host("files.example"));
    // There already. The gateway is asked after the hosts, wherever it stands.
    let r = Rec::answering(&[(&sh, 0, "files.example\n")]);
    let reached = over_runner(&r)
        .reach(&[gateway(), git.clone(), files.clone()])
        .unwrap();
    assert_eq!(
        reached,
        vec![(gateway(), true), (git.clone(), false), (files, true)]
    );
    assert_eq!(
        r.take(),
        asked(&["incus info industry-check", &sh, nc, delete])
    );
    // Launched for the check, and the host out of reach.
    let r = Rec::answering(&[("incus info industry-check", 1, ""), (&one, 1, "")]);
    let reached = over_runner(&r).reach(std::slice::from_ref(&git)).unwrap();
    assert_eq!(reached, vec![(git.clone(), false)]);
    assert_eq!(
        r.take(),
        by(&[
            ("ask", "incus info industry-check"),
            (
                "run_last_error_within 300s",
                "incus launch images:alpine/3.22 industry-check --ephemeral --quiet"
            ),
            ("ask", &one),
            ("ask", delete),
        ])
    );
    // A line that got no answer reached nothing, and the probe still goes.
    let r = Rec::default().failing(&one, io::ErrorKind::TimedOut, "incus: no answer in 25s");
    let reached = over_runner(&r).reach(std::slice::from_ref(&git)).unwrap();
    assert_eq!(reached, vec![(git, false)]);
    assert_eq!(
        r.take(),
        asked(&["incus info industry-check", &one, delete])
    );
    // With no host to ask, only the gateway is.
    let r = Rec::default();
    over_runner(&r).reach(&[gateway()]).unwrap();
    assert_eq!(r.take(), asked(&["incus info industry-check", nc, delete]));
}

/// A name goes into a command of the machine, so it is a host's name and
/// nothing else: no sign a shell reads, no flag, no second word.
#[test]
fn a_host_with_a_shell_sign_is_no_host_to_ask() {
    for good in ["github.com", "a-1.b2.example", "localhost"] {
        assert_eq!(HostName::new(good).unwrap().as_str(), good);
    }
    for bad in [
        "",
        "$(id).example",
        "a;b",
        "a b",
        "a\nb",
        "-z",
        "a.example/x",
        "a.example:443",
        "A.example",
        "a..b",
        "`id`",
        "a\"b",
        "a'b",
        "*",
    ] {
        assert!(HostName::new(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_probe_that_cannot_launch_fails_as_the_check_did() {
    let start = "cannot start a container from images:alpine/3.22 on the bridge";
    let r = Rec::answering(&[("incus info industry-check", 1, "")]).with(
        "incus launch",
        1,
        "",
        "Error: Failed instance creation: no storage pool",
    );
    let e = over_runner(&r)
        .reach(&[code_host("git.example")])
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        format!("{start}: exit 1: it said \"Error: Failed instance creation: no storage pool\"")
    );
    assert_eq!(
        r.take(),
        by(&[
            ("ask", "incus info industry-check"),
            (
                "run_last_error_within 300s",
                "incus launch images:alpine/3.22 industry-check --ephemeral --quiet"
            ),
            ("ask", "incus delete --force industry-check"),
        ])
    );
    let r = Rec::answering(&[("incus info industry-check", 1, "")]).failing(
        "incus launch",
        io::ErrorKind::NotFound,
        "incus: No such file or directory",
    );
    let e = over_runner(&r)
        .reach(&[code_host("git.example")])
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        format!("{start}: incus: No such file or directory")
    );
}

#[test]
fn a_workshop_file_is_read_as_the_doctor_did() {
    let path = "/var/lib/industry-workshop/milestones/acme-web.extra";
    let r = Rec::answering(&[("incus exec workshop -- cat", 0, "0.11 Ruskea Ilves\n")]);
    let got = over_runner(&r)
        .read(
            &Target::Service(Service::Workshop),
            &GuestPath::new(path).unwrap(),
        )
        .unwrap();
    assert_eq!(got.as_deref(), Some(&b"0.11 Ruskea Ilves\n"[..]));
    assert_eq!(
        r.take(),
        by(&[(
            "ask_within 25s",
            format!("incus exec workshop -- cat {path}").as_str()
        )])
    );
}

#[test]
fn the_bridge_reads_as_init_read_it() {
    let at = "incus network get incusbr0 ipv4.address";
    let r = Rec::answering(&[(at, 0, "192.0.2.1/24\n")]);
    let port = over_runner(&r);
    assert_eq!(port.bridge(), Ok(Some(Bridge::At(bridge_at(), 24))));
    assert_eq!(r.take(), asked(&["incus network show incusbr0", at]));
    // An address that is no IPv4 one is said as the host says it.
    let r = Rec::answering(&[(at, 0, "none\n")]);
    let b = over_runner(&r).bridge().unwrap().unwrap();
    assert_eq!(b, Bridge::Other("none".to_owned()));
    assert_eq!(b.to_string(), "none");
    // Any failure to show it is no bridge: the create says why.
    for r in [
        Rec::answering(&[("incus network show", 1, "")]),
        Rec::default().failing(
            "incus network show",
            io::ErrorKind::NotFound,
            "incus: No such file or directory",
        ),
    ] {
        assert_eq!(over_runner(&r).bridge(), Ok(None));
        assert_eq!(r.take(), asked(&["incus network show incusbr0"]));
    }
    port_says(at, |r| over_runner(r).bridge().unwrap_err().to_string());
}

#[test]
fn the_bridge_s_names_read_as_init_read_them() {
    let get = "incus network get incusbr0 raw.dnsmasq";
    let r = Rec::answering(&[(get, 0, "address=/tehas/192.0.2.1\nlocal=/tehas/\n")]);
    assert_eq!(
        over_runner(&r).bridge_names(bridge_at()),
        Ok(Some(suffix()))
    );
    assert_eq!(r.take(), asked(&[get]));
    for other in [
        "\n",
        "address=/tehas/192.0.2.1\n",
        "address=/tehas/192.0.2.9\nlocal=/tehas/\n",
    ] {
        let r = Rec::answering(&[(get, 0, other)]);
        assert_eq!(
            over_runner(&r).bridge_names(bridge_at()),
            Ok(None),
            "{other:?}"
        );
    }
    port_says(get, |r| {
        over_runner(r)
            .bridge_names(bridge_at())
            .unwrap_err()
            .to_string()
    });
}

/// A probe the host could not be asked about is launched, as the check did:
/// the launch says what is wrong.
#[test]
fn a_probe_that_cannot_be_asked_about_is_launched() {
    let r = Rec::default().failing(
        "incus info industry-check",
        io::ErrorKind::TimedOut,
        "incus: no answer in 25s",
    );
    over_runner(&r).reach(&[code_host("git.example")]).unwrap();
    let asked: Vec<String> = r.take().into_iter().map(|(_, l, _)| l).collect();
    assert_eq!(
        asked[1],
        "incus launch images:alpine/3.22 industry-check --ephemeral --quiet"
    );
}

/// A launch's own words are kept whole behind what the check says, up to
/// the most a failure keeps.
#[test]
fn a_long_launch_failure_is_kept_behind_the_check_s_words() {
    let long = format!("Error: {}", "x".repeat(193));
    let r =
        Rec::answering(&[("incus info industry-check", 1, "")]).with("incus launch", 1, "", &long);
    let e = over_runner(&r)
        .reach(&[code_host("git.example")])
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        format!(
            "cannot start a container from images:alpine/3.22 on the bridge: exit 1: it said \"{long}\""
        )
    );
}

/// A gateway on any address is asked as the check asked it.
#[test]
fn a_gateway_on_ipv6_is_asked_as_the_check_did() {
    let r = Rec::default();
    let v6 = Reach::Gateway("[2001:db8::1]:8480".parse().unwrap());
    over_runner(&r).reach(&[v6]).unwrap();
    let asked: Vec<String> = r.take().into_iter().map(|(_, l, _)| l).collect();
    assert_eq!(
        asked[1],
        "incus exec industry-check -- nc -z -w 3 2001:db8::1 8480"
    );
}

/// The doctor's status: the state's line, a status the port does not name
/// kept by its word, and a state that does not read an error.
#[test]
fn a_status_asks_as_the_state_does() {
    let line = "incus query /1.0/instances/a/state";
    let r = Rec::answering(&[(line, 0, r#"{"status":"Frozen"}"#)]);
    assert_eq!(
        over_runner(&r).status(&a()),
        Ok(Status::Other("Frozen".to_owned()))
    );
    assert_eq!(r.take(), asked(&[line]));
    let r = Rec::answering(&[(line, 0, r#"{"status":"Running"}"#)]);
    assert_eq!(over_runner(&r).status(&a()), Ok(Status::Running));
    let r = Rec::default().with(line, 1, "", "Error: Instance not found");
    assert_eq!(over_runner(&r).status(&a()), Ok(Status::Missing));
    for doc in ["not json", "{}"] {
        let r = Rec::answering(&[(line, 0, doc)]);
        let e = over_runner(&r).status(&a()).unwrap_err();
        assert!(matches!(e, provision::Fault::Unread { .. }), "{doc}: {e:?}");
    }
}

/// A "not found" that is another thing's, such as a project that is not
/// there, is a fault and not an absence: the query is the same line, both
/// reads fault, and the wording is the port's, one line with the operation
/// in front and Incus's own line quoted behind it.
#[test]
fn a_project_not_found_faults_the_state_reads() {
    let line = "incus query /1.0/instances/a/state";
    let words = "the machine's state: exit 1: it said \"Error: Project not found\"";
    let r = Rec::default().with(line, 1, "", "Error: Project not found");
    let e = over_runner(&r).state(&a()).unwrap_err();
    assert!(
        matches!(e, provision::Fault::Refused(provision::Refusal::Invalid, _)),
        "{e:?}"
    );
    assert_eq!(e.to_string(), words);
    assert_eq!(r.take(), asked(&[line]));
    let r = Rec::default().with(line, 1, "", "Error: Project not found");
    let e = over_runner(&r).status(&a()).unwrap_err();
    assert!(
        matches!(e, provision::Fault::Refused(provision::Refusal::Invalid, _)),
        "{e:?}"
    );
    assert_eq!(e.to_string(), words);
    assert_eq!(r.take(), asked(&[line]));
}

/// A failure's own words are cut at the most a failure keeps.
#[test]
fn a_failure_past_the_most_kept_is_cut() {
    let long = format!("Error: {}", "x".repeat(300));
    let r = Rec::default().with("incus network create", 1, "", &long);
    let spec = BridgeSpec {
        at: bridge_at(),
        prefix: 24,
        names: None,
    };
    let e = over_runner(&r)
        .create_bridge(&spec)
        .unwrap_err()
        .to_string();
    let whole = format!("exit 1: it said \"{long}\"");
    assert_eq!(e.chars().count(), provision::SAID_MAX);
    assert_eq!(
        e,
        // The cut leaves room for the end of the quote.
        whole
            .chars()
            .take(provision::SAID_MAX - 4)
            .chain("...\"".chars())
            .collect::<String>()
    );
}

/// The containers launched for an annex: each machine whose mark is its own
/// name, and no other. A list that fails is a fault, never none.
#[test]
fn the_host_says_which_containers_were_launched_for_an_annex() {
    let line = "incus list --format csv -c n,config:user.industry.annex";
    let r = Rec::answering(&[(
        line,
        0,
        "acme-web,\nobeya,obeya\nother,sample\nsample,sample\nworkshop,\n",
    )]);
    let got = over_runner(&r).annexes().unwrap();
    assert_eq!(got.iter().map(|s| s.name()).collect::<Vec<_>>(), ["sample"]);
    assert_eq!(r.take(), asked(&[line]));
    let none = Rec::answering(&[(line, 0, "")]);
    assert_eq!(over_runner(&none).annexes(), Ok(Vec::new()));
    let failed = over_runner(&Rec::default().with(line, 1, "", BOOM)).annexes();
    assert_eq!(
        failed.unwrap_err().to_string(),
        "`incus list` exited 1: Error: boom"
    );
}

/// The lines asked, without how.
fn words(r: &Rec) -> Vec<String> {
    r.take().into_iter().map(|(_, line, _)| line).collect()
}

/// The card is taken out once: the machine's own goes and a device that is
/// none takes the place of the profile's, which a cut in between leaves.
#[test]
fn a_card_is_taken_out_once() {
    let sample = Target::of("sample").unwrap();
    let kind = "incus config device get sample eth0 type";
    let remove = "incus config device remove sample eth0";
    let none = "incus config device add sample eth0 none";
    let own = Rec::answering(&[(kind, 0, "nic\n"), (remove, 0, ""), (none, 0, "")]);
    assert_eq!(over_runner(&own).unplug(&sample), Ok(true));
    assert_eq!(words(&own), [kind, remove, none]);
    let cut_off = Rec::answering(&[(none, 0, "")]).with(
        kind,
        1,
        "",
        "Error: Device from profile(s) cannot be retrieved for individual instance",
    );
    assert_eq!(over_runner(&cut_off).unplug(&sample), Ok(true));
    assert_eq!(words(&cut_off), [kind, none]);
    let done = Rec::answering(&[(kind, 0, "none\n")]);
    assert_eq!(over_runner(&done).unplug(&sample), Ok(false));
    assert_eq!(words(&done), [kind]);
}

/// A folder is shown once, read only and not needed for a start. Where another
/// one is shown it goes first, which a cut in between leaves undone.
#[test]
fn a_folder_of_the_host_is_shown_read_only() {
    let on = Target::of("workshop").unwrap();
    let from = HostPath::new(Path::new("/var/lib/made-up")).unwrap();
    let at = GuestPath::new("/shown").unwrap();
    let source = "incus config device get workshop shown source";
    let path = "incus config device get workshop shown path";
    let only = "incus config device get workshop shown readonly";
    let remove = "incus config device remove workshop shown";
    let add = "incus config device add workshop shown disk source=/var/lib/made-up path=/shown \
               readonly=true required=false";
    let gone = "Error: Device doesn't exist";
    let none = Rec::answering(&[(add, 0, "")])
        .with(source, 1, "", gone)
        .with(path, 1, "", gone);
    assert_eq!(over_runner(&none).shown(&on), Ok(None));
    words(&none);
    assert_eq!(over_runner(&none).show(&on, &from, &at), Ok(()));
    assert_eq!(words(&none).last().unwrap(), add);
    let other = Rec::answering(&[
        (source, 0, "/var/lib/made-up\n"),
        (path, 0, "/else\n"),
        (only, 0, "true\n"),
        (remove, 0, ""),
        (add, 0, ""),
    ]);
    let elsewhere = GuestPath::new("/else").unwrap();
    let shown = over_runner(&other).shown(&on);
    assert_eq!(shown, Ok(Some((from.clone(), elsewhere))));
    words(&other);
    assert_eq!(over_runner(&other).show(&on, &from, &at), Ok(()));
    assert_eq!(words(&other), [source, remove, add]);
    // One that a person let the machine write in is not this one, and goes.
    for may in ["false\n", "\n"] {
        let open = Rec::answering(&[
            (source, 0, "/var/lib/made-up\n"),
            (path, 0, "/shown\n"),
            (only, 0, may),
            (remove, 0, ""),
            (add, 0, ""),
        ]);
        assert_eq!(over_runner(&open).shown(&on), Ok(None), "{may:?}");
        words(&open);
        assert_eq!(over_runner(&open).show(&on, &from, &at), Ok(()));
        assert_eq!(words(&open), [source, remove, add]);
    }
    let unread = Rec::answering(&[]).with(source, 1, "", "Error: boom");
    over_runner(&unread).show(&on, &from, &at).unwrap_err();
    assert_eq!(words(&unread), [source]);
}

/// Every address that the host gave out or holds, by the machine's name. One row
/// that does not read spoils the answer: its address would look like nobody's.
#[test]
fn the_host_says_which_addresses_it_gave() {
    let line = "incus network list-leases incusbr0 --format json";
    let rows = r#"[
        {"hostname":"incusbr0.gw","hwaddr":"","address":"192.0.2.1","type":"gateway","location":""},
        {"hostname":"workshop","hwaddr":"00:16:3e:00:00:01","address":"192.0.2.9","type":"static"},
        {"hostname":"acme","hwaddr":"00:16:3e:00:00:02","address":"192.0.2.21","type":"dynamic"},
        {"hostname":"acme","hwaddr":"00:16:3e:00:00:02","address":"2001:db8::2","type":"dynamic"},
        {"hostname":"beta","hwaddr":"00:16:3e:00:00:03","address":"none","type":"static"}]"#;
    let some = Rec::answering(&[(line, 0, rows)]);
    let got = over_runner(&some).leases().unwrap();
    let got: Vec<_> = got.iter().map(|l| (l.machine.as_str(), l.at)).collect();
    let at = |last| std::net::Ipv4Addr::new(192, 0, 2, last);
    let want = [
        ("incusbr0.gw", at(1)),
        ("workshop", at(9)),
        ("acme", at(21)),
    ];
    assert_eq!(got, want);
    for spoilt in [r#"[{"hostname":"acme","address":""}]"#, "[{}]", "", "null"] {
        let some = Rec::answering(&[(line, 0, spoilt)]);
        over_runner(&some).leases().unwrap_err();
    }
    let failed = Rec::default().with(line, 1, "", BOOM);
    over_runner(&failed).leases().unwrap_err();
}

/// The card comes back as the profile has it, and only where it was out.
#[test]
fn a_card_that_was_taken_out_is_put_back() {
    let sample = Target::of("sample").unwrap();
    let kind = "incus config device get sample eth0 type";
    let remove = "incus config device remove sample eth0";
    let out = Rec::answering(&[(kind, 0, "none\n"), (remove, 0, "")]);
    assert_eq!(over_runner(&out).plug_in(&sample), Ok(true));
    assert_eq!(words(&out), [kind, remove]);
    let own = Rec::answering(&[(kind, 0, "nic\n")]);
    assert_eq!(over_runner(&own).plug_in(&sample), Ok(false));
    assert_eq!(words(&own), [kind]);
}

/// A machine that is to stop in any case is asked first, and then forced.
#[test]
fn a_machine_that_does_not_shut_down_is_stopped_by_force() {
    let sample = Target::of("sample").unwrap();
    let clean = "incus stop sample --timeout 60";
    let force = "incus stop sample --force";
    // Each ended at STOP_BOUND, past the 60 s of the shutdown.
    let within = |l: &str| ("run_env_within 120s".to_owned(), l.to_owned(), None);
    let forced = ("ask_within 120s".to_owned(), force.to_owned(), None);
    let good = Rec::answering(&[(clean, 0, "")]);
    over_runner(&good).stop_hard(&sample).unwrap();
    assert_eq!(good.take(), [within(clean)]);
    let slow = Rec::answering(&[(force, 0, "")]).with(clean, 1, "", BOOM);
    over_runner(&slow).stop_hard(&sample).unwrap();
    assert_eq!(slow.take(), [within(clean), forced]);
    // It stopped by itself just then.
    let late = Rec::default().with(clean, 1, "", BOOM).with(
        force,
        1,
        "",
        "Error: The instance is already stopped",
    );
    over_runner(&late).stop_hard(&sample).unwrap();
    let stuck = Rec::default()
        .with(clean, 1, "", BOOM)
        .with(force, 1, "", BOOM);
    assert!(over_runner(&stuck).stop_hard(&sample).is_err());
}

#[test]
fn exists_asks_and_fails_as_the_concierge_check_did() {
    // The line and the words of `backend::container_there`, before the
    // check moved onto the port, written out: the upgrade's refusal quotes
    // them.
    let line = "incus list --format csv -c n ^concierge$";
    let concierge = Target::of("concierge").unwrap();
    let there = Rec::answering(&[(line, 0, "concierge\n")]);
    assert!(over_runner(&there).exists(&concierge).unwrap());
    assert_eq!(there.take(), asked(&[line]));
    let gone = Rec::answering(&[(line, 0, "")]);
    assert!(!over_runner(&gone).exists(&concierge).unwrap());
    let said = |r: &Rec| over_runner(r).exists(&concierge).unwrap_err().to_string();
    assert_eq!(
        said(&Rec::default().with(line, 1, "", BOOM)),
        "`incus list` exited 1: Error: boom"
    );
    assert_eq!(
        said(&Rec::default().with(line, 2, "", "")),
        "`incus list` exited 2"
    );
    assert_eq!(
        said(&Rec::default().failing(line, io::ErrorKind::NotFound, "exec: No such file")),
        "exec: No such file"
    );
    // A daemon that is down is unreachable, never a container not there.
    let down = Rec::default().with(line, 1, "", "Error: Failed to connect to local daemon");
    assert!(matches!(
        over_runner(&down).exists(&concierge),
        Err(provision::Fault::Unreachable(_))
    ));
}
