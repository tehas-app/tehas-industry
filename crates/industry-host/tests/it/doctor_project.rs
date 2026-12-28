//! The doctor, and the check an upgrade ends with, where the settings name an
//! Incus project and root's client has selected another: the commands that make
//! the workshop name no project, so it runs in the client's.

use std::cell::RefCell;

use industry_host::upgrade::run;
use industry_host::{HostRunner, doctor};
use provision::create::{OnProject, Runner};
use provision::layout::Layout;
use provision::{
    Ended, FakeMachines, GuestCommand, GuestPath, Output, Presence, Ran, Service, Target, Who,
};

use crate::common::Host;
use crate::host_upgrade::{
    host, release_package, release_package_bytes, signed, with_workshop_settings,
};

const NEW: &str = "v2.3.1";

/// Where the workshop runs, all applied.
#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    /// In the project that root's client has selected.
    Clients,
    /// In the one that is asked.
    Asked,
    /// There too, and stopped.
    Stopped,
    /// In neither.
    Gone,
}

fn put(on: &FakeMachines) {
    let t = Target::Service(Service::Workshop);
    on.machine(&t, Presence::Running);
    for file in [
        "/var/lib/industry-workshop.applied",
        "/var/lib/industry-workshop/applied",
    ] {
        on.file(&t, &GuestPath::new(file).unwrap(), b"ab\n");
    }
    let waits = "/run/systemd/system/industry-interface.service.d/zzzz-waits.conf";
    let no = Ran {
        ended: Ended::Exit(1),
        stdout: Vec::new(),
        said: String::new(),
    };
    let ask = GuestCommand::new("test", &["-e", waits]).unwrap();
    on.answer(&t, &Who::Root, &ask, &[no]);
}

/// A host whose client has `client` selected, by the name that reads, if one does;
/// the doctor and the upgrade run on the project `asked`. The client's machines, where it has another one, are
/// [`Host::elsewhere`]'s.
fn world(at: At, asked: Option<&str>, client: Option<&str>) -> (testing::TestDir, Layout, Host) {
    let (root, l, h) = host();
    with_workshop_settings(&l);
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let project = asked.map_or(String::new(), |p| format!("\nproject = \"{p}\""));
    let text = text.replacen("user = \"tehas\"", &format!("user = \"tehas\"{project}"), 1);
    std::fs::write(&toml, text).unwrap();
    let key = |of: &str| format!("value-of-{of}-0123456789abcdef0123456789");
    let secrets = format!(
        "INDUSTRY_ADAPTER_APP_KEY=a\nINDUSTRY_ADAPTER_CLIENT_ID=d\n\
         INDUSTRY_ADAPTER_CLIENT_SECRET=e\nINDUSTRY_GATEWAY_KEY_ACME_WEB={}\n\
         INDUSTRY_GATEWAY_KEY_MILLWRIGHT={}\nINDUSTRY_MCP_KEY_ACME_WEB={}\n",
        key("acme"),
        key("mill"),
        key("mcp")
    );
    h.answer("systemd-creds decrypt", 0, &secrets);
    if let Some(asked) = asked {
        h.on_project(asked);
    }
    h.port().with_project(client);
    release_package_bytes(&h, NEW, &release_package(NEW));
    let workshop = Target::Service(Service::Workshop);
    h.elsewhere();
    match at {
        At::Clients => put(h.elsewhere()),
        At::Asked => put(h.port()),
        At::Stopped => {
            h.port().machine(&workshop, Presence::Stopped);
        }
        At::Gone => {}
    }
    (root, l, h)
}

/// Caddy's names lead the annexes and the senders to their own port.
fn with_names(l: &Layout) {
    let mut a = provision::layout::load(l).unwrap().unwrap();
    a.names = Some("tehas".to_owned());
    provision::layout::save(l, &a).unwrap();
    let at = l.root.join("etc/caddy/Caddyfile");
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    let port = settings::bridge::ANNEXES_PORT;
    let text = format!("reverse_proxy {{\n name workshop.incus\n port {port}\n}}\n");
    std::fs::write(at, text).unwrap();
}

/// The lines `command` says of whether the workshop answers, and the check's
/// last one. It fails for none of them.
fn told<R: HostRunner>(r: &R, l: &Layout, command: &str) -> (Vec<String>, String) {
    let s = settings::load(&l.settings()).unwrap_or_else(|p| panic!("{:#?}", p.0));
    let mut said = Vec::new();
    let mut say = |x: &str| said.push(x.to_owned());
    let done = match command {
        "doctor" => doctor(r, l, &s, &mut say).map_err(|e| e.join("\n")),
        _ => run(r, l, "2.3.0", Some(NEW), false, signed, &mut say),
    };
    assert_eq!(done, Ok(()), "{said:#?}");
    let last = said.iter().find(|x| x.starts_with("the check passed"));
    let last = last.expect("the check ends").clone();
    let of = [
        "answers people",
        "people's requests wait",
        "no record of a whole run",
        "annexes and the senders",
        "MCP key",
    ];
    said.retain(|x| of.iter().any(|w| x.contains(w)));
    (said, last)
}

const PASSED: &str = "the check passed";
const BUT: &str = "the check passed, but for what it says of the workshop above";
/// The line's beginning, whatever follows of the client's project.
const NOT_KNOWN: &str = "whether the workshop answers people, annexes and senders is not known, \
    and nothing in its container was looked at: the container is not in the Incus project \
    \"lab\", where it was looked for, ";
const THERE: &str = "but in the one that the incus client has selected";

/// The workshop's container is in the project that the client has selected and
/// not in the one that was asked: one line says what is not known, and names no
/// command, whatever else is asked of the workshop. The client's project has its
/// name there where it reads.
#[test]
fn a_workshop_that_was_not_looked_at_is_not_told_as_down() {
    for command in ["doctor", "upgrade"] {
        for (client, name) in [(None, ""), (Some("default"), ", \"default\"")] {
            for names in [false, true] {
                let (_r, l, h) = world(At::Clients, Some("lab"), client);
                if names {
                    with_names(&l);
                }
                let (said, last) = told(&h, &l, command);
                let what = format!("{command}, {client:?}, names {names}");
                assert_eq!(said, [format!("{NOT_KNOWN}{THERE}{name}")], "{what}");
                assert_eq!(last, BUT, "{what}");
            }
        }
        let (_r, l, h) = world(At::Asked, Some("lab"), Some("default"));
        let (mut said, last) = told(&h, &l, command);
        // The stand-in's chat has no users to ask for its key.
        said.retain(|x| !x.contains("MCP key"));
        assert_eq!(said, [""; 0], "{command}: it runs");
        assert_eq!(last, if command == "doctor" { BUT } else { PASSED });
    }
}

/// Where the container is in neither project, or it is there and stopped, nobody
/// answers people, and one line says so with the command.
#[test]
fn a_workshop_that_was_looked_at_is_told_as_down() {
    for command in ["doctor", "upgrade"] {
        for (at, asked, client) in [
            (At::Gone, Some("lab"), Some("lab")),
            (At::Gone, Some("lab"), Some("default")),
            (At::Gone, Some("lab"), None),
            (At::Gone, None, Some("default")),
            (At::Stopped, Some("lab"), Some("default")),
        ] {
            let (_r, l, h) = world(at, asked, client);
            let (mut said, last) = told(&h, &l, command);
            // The keys of a chat whose container is stopped are not known.
            said.retain(|x| !x.contains("MCP key"));
            let what = format!("{command}, {at:?}, {asked:?}, {client:?}: {said:#?}");
            assert_eq!(said.len(), 1, "{what}");
            assert!(said[0].starts_with(NOBODY), "{what}");
            assert!(said[0].ends_with("sudo industry workshop create"), "{what}");
            assert_eq!(last, BUT, "{what}");
        }
    }
}

const NOBODY: &str = "nobody answers people: ";

/// A question for the container that fails is no word that it is not there. The
/// one of the client's project leaves it not known, with why. After the one of
/// the asked project the client's is not asked, and the other questions tell.
#[test]
fn a_question_that_fails_is_not_read_as_a_container_that_is_gone() {
    let shop = Target::Service(Service::Workshop);
    for command in ["doctor", "upgrade"] {
        let fails = || Err(provision::times_out(provision::Op::State));
        let (_r, l, h) = world(At::Clients, Some("lab"), None);
        h.elsewhere().exists_as(&shop, fails());
        let (said, last) = told(&h, &l, command);
        let why = provision::times_out(provision::Op::State);
        let line = format!(
            "{NOT_KNOWN}and whether it is in the one that the incus client has selected is not \
             known: {why}"
        );
        assert_eq!((said, last.as_str()), (vec![line], BUT), "{command}");

        let (_r, l, h) = world(At::Clients, Some("lab"), None);
        h.port().exists_as(&shop, fails());
        let (said, last) = told(&h, &l, command);
        assert_eq!(
            (said.len(), last.as_str()),
            (1, BUT),
            "{command}: {said:#?}"
        );
        assert!(said[0].starts_with(NOBODY), "{command}: {said:#?}");
        assert_eq!(h.elsewhere().calls(), [], "{command}");
    }
}

const GONE: &str = "Error: Instance not found";

/// The host, with the real adapter over a small Incus: the workshop is in the
/// project of a client that no line names, and in no other. A command in a
/// container that is not there ends with `exit`.
struct Lines<'a> {
    h: &'a Host,
    project: Option<String>,
    exit: i32,
    asked: &'a RefCell<Vec<String>>,
}

impl Runner for Lines<'_> {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        provision::over_runner(self)
    }

    fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    fn ask(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
        if program != "incus" {
            return self.h.ask(program, args);
        }
        let line = args.join(" ");
        let elsewhere = line.contains("project=");
        let (status, stdout, stderr) = match line.contains(" list ") || line.starts_with("list ") {
            true if elsewhere => (0, "", ""),
            true => (0, "workshop\n", ""),
            false if line.starts_with("query") && elsewhere => (1, "", GONE),
            false if elsewhere => (self.exit, "", GONE),
            false => (0, "", ""),
        };
        self.asked.borrow_mut().push(line);
        Ok(Output {
            status: Some(status),
            stdout: stdout.into(),
            stderr: stderr.to_owned(),
            stderr_bytes: stderr.len(),
        })
    }

    fn run(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
        self.ask(program, args)
    }
}

impl HostRunner for Lines<'_> {
    /// On the project that the program's own runner gives.
    fn on_clients_project(&self) -> impl Runner + '_ {
        let own = OnProject::new(self.project.clone());
        let project = own.on_clients_project().project().map(str::to_owned);
        Lines { project, ..*self }
    }

    fn host(&self) -> impl provision::MachineHost + provision::BridgeProbe + '_ {
        self.h.host()
    }
}

/// By the lines that Incus gets: the container is asked for in the project of the
/// run, then with none named, as `workshop create` asks. Incus's own refusals of
/// a container that is not there are read as no answer to any other question.
#[test]
fn incus_is_asked_for_the_workshop_with_the_project_and_then_with_none() {
    for exit in [1, 255] {
        let (_r, l, h) = world(At::Gone, Some("lab"), None);
        with_names(&l);
        let asked = RefCell::default();
        let on = Lines {
            h: &h,
            project: Some("lab".to_owned()),
            exit,
            asked: &asked,
        };
        let (said, last) = told(&on, &l, "doctor");
        assert_eq!(
            (said, last.as_str()),
            (vec![format!("{NOT_KNOWN}{THERE}")], BUT)
        );
        let asked = asked.borrow();
        let list = "list --format csv -c n ^workshop$";
        let first = format!("--project=lab {list}");
        let at = asked
            .windows(2)
            .any(|two| two[0] == first && two[1] == list);
        assert!(at, "{asked:#?}");
        let none: Vec<_> = asked.iter().filter(|a| !a.contains("project=")).collect();
        assert_eq!(none, [list], "nothing else goes to the client's project");
    }
}
