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

/// One call of the runner: which method, and the line.
type Asked = (&'static str, String);

/// Records every call, and answers each line by the longest start it was
/// given, or exit 0 with nothing printed.
#[derive(Default)]
struct Rec {
    asked: RefCell<Vec<Asked>>,
    answers: Vec<(String, Output)>,
}

impl Rec {
    fn answering(answers: &[(&str, i32, &str)]) -> Rec {
        Rec {
            answers: answers
                .iter()
                .map(|(l, s, out)| {
                    (
                        (*l).to_owned(),
                        Output {
                            status: Some(*s),
                            stdout: out.as_bytes().to_vec(),
                            stderr: String::new(),
                        },
                    )
                })
                .collect(),
            ..Rec::default()
        }
    }

    fn keep(&self, how: &'static str, program: &str, args: &[String]) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        let out = self
            .answers
            .iter()
            .filter(|(l, _)| line.starts_with(l.as_str()))
            .max_by_key(|(l, _)| l.len())
            .map_or_else(
                || Output {
                    status: Some(0),
                    ..Output::default()
                },
                |(_, o)| o.clone(),
            );
        self.asked.borrow_mut().push((how, line));
        Ok(out)
    }

    fn take(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.asked.borrow_mut())
    }
}

impl Runner for Rec {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.keep("ask", program, args)
    }
    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.keep("run", program, args)
    }
    fn run_env(
        &self,
        program: &str,
        args: &[String],
        _: &[(String, String)],
    ) -> io::Result<Output> {
        self.keep("run_env", program, args)
    }
    fn run_last_error(
        &self,
        program: &str,
        args: &[String],
        _: &[(String, String)],
    ) -> io::Result<Output> {
        self.keep("run_last_error", program, args)
    }
    fn input(&self, program: &str, args: &[String], _: &[u8]) -> io::Result<Output> {
        self.keep("input", program, args)
    }
    fn ask_within(&self, program: &str, args: &[String], _: Duration) -> io::Result<Output> {
        self.keep("ask_within", program, args)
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

#[test]
fn state_asks_as_lifecycle_does() {
    let r = stopped();
    lifecycle::machine(&r, "a").unwrap();
    let today = r.take();
    over_runner(&r).state(&a()).unwrap();
    assert_eq!(r.take(), today);
}

#[test]
fn notes_ask_as_the_hold_does() {
    let r = Rec::default();
    let name = MachineName::new("a").unwrap();
    hold::read(&r, "a").unwrap();
    let today = r.take();
    over_runner(&r).note(&name, Note::Hold).unwrap();
    assert_eq!(r.take(), today);

    let h = Hold {
        since: "2026-11-25T00:00:00Z".to_owned(),
        by: "someone".to_owned(),
        reason: None,
        stopped: false,
    };
    hold::write(&r, "a", &h).unwrap();
    let today = r.take();
    let text = serde_json::to_string(&h).unwrap();
    over_runner(&r).set_note(&name, Note::Hold, &text).unwrap();
    assert_eq!(r.take(), today);

    hold::clear(&r, "a").unwrap();
    let today = r.take();
    over_runner(&r).clear_note(&name, Note::Hold).unwrap();
    assert_eq!(r.take(), today);
}

#[test]
fn start_and_delete_ask_as_lifecycle_does() {
    let r = stopped();
    lifecycle::start(&r, "a", &mut quiet()).unwrap();
    let start = r.take().into_iter().find(|(_, l)| l == "incus start a");
    over_runner(&r).start(&a()).unwrap();
    assert_eq!(r.take().first().cloned(), start);

    lifecycle::destroy(&r, "a", true, &mut quiet()).unwrap();
    let delete = r.take().into_iter().find(|(_, l)| l == "incus delete a");
    over_runner(&r).delete(&a(), Force::No).unwrap();
    assert_eq!(r.take().first().cloned(), delete);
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

#[test]
fn a_resize_sets_as_create_does() {
    let r = Rec::answering(&[
        ("incus config get a limits.cpu", 0, "2\n"),
        ("incus config get a limits.memory", 0, "8GiB\n"),
    ]);
    create::resize(&r, &m(), &mut quiet()).unwrap();
    let set = r
        .take()
        .into_iter()
        .find(|(_, l)| l.starts_with("incus config set"));
    over_runner(&r)
        .resize(&a(), Size::new(4, 8192).unwrap())
        .unwrap();
    assert_eq!(r.take().first().cloned(), set);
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
