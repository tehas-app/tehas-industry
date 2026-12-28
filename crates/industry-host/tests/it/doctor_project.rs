//! The doctor, and the check an upgrade ends with, where the settings name an
//! Incus project and root's client has selected another: the commands that make
//! the workshop name no project, so it runs in the client's.

use industry_host::upgrade::run;
use industry_host::{HostRunner, doctor};
use provision::create::Runner;
use provision::layout::Layout;
use provision::{
    Ended, FakeMachines, GuestCommand, GuestPath, IncusMachines, NoneRuns, Output, Presence, Ran,
    Service, Target, Who,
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

/// A host whose client has `client` selected; the doctor and the upgrade run on
/// the project `asked`. The client's machines, where it has another one, are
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
const NOT_KNOWN: &str = "whether the workshop answers people, annexes and senders is not known, \
    and nothing in its container was looked at: the container is not in the Incus project \
    \"lab\", where it was looked for, and the incus client has \"default\" selected";

/// The workshop's container is not in the project that was asked and the client
/// has another one: one line says what is not known, in both projects' names and
/// with no command, whatever else is asked of the workshop.
#[test]
fn a_workshop_that_was_not_looked_at_is_not_told_as_down() {
    for command in ["doctor", "upgrade"] {
        for at in [At::Clients, At::Gone] {
            for names in [false, true] {
                let (_r, l, h) = world(at, Some("lab"), Some("default"));
                if names {
                    with_names(&l);
                }
                let (said, last) = told(&h, &l, command);
                let what = format!("{command}, {at:?}, names {names}");
                assert_eq!(said, [NOT_KNOWN], "{what}");
                assert_eq!(last, BUT, "{what}");
            }
        }
        let (_r, l, h) = world(At::Asked, Some("lab"), Some("default"));
        let (said, last) = told(&h, &l, "upgrade");
        assert_eq!(
            (said, last.as_str()),
            (vec![], PASSED),
            "{command}: it runs"
        );
    }
}

/// Where no other project can have it, or it is there and stopped, nobody
/// answers people, and one line says so with the command.
#[test]
fn a_workshop_that_was_looked_at_is_told_as_down() {
    for command in ["doctor", "upgrade"] {
        for (at, asked, client) in [
            (At::Gone, Some("lab"), Some("lab")),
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
            assert!(said[0].starts_with("nobody answers people: "), "{what}");
            assert!(said[0].ends_with("sudo industry workshop create"), "{what}");
            assert_eq!(last, BUT, "{what}");
        }
    }
}

/// The host, with Incus's own refusals for its machines.
struct Refuses<'a>(&'a Host, NoneRuns);

impl Runner for Refuses<'_> {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        self.0.machine_host()
    }

    fn machines(&self) -> impl provision::Machines + '_ {
        IncusMachines::new(self.1)
    }

    fn project(&self) -> Option<&str> {
        self.0.project()
    }

    fn ask(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
        self.0.ask(program, args)
    }

    fn run(&self, program: &str, args: &[String]) -> std::io::Result<Output> {
        self.0.run(program, args)
    }
}

impl HostRunner for Refuses<'_> {
    fn host(&self) -> impl provision::MachineHost + provision::BridgeProbe + '_ {
        self.0.host()
    }
}

/// The same by Incus's own words for a container that is not there: none of the
/// questions put to it is read as an answer.
#[test]
fn incuss_refusals_are_no_answers_of_a_workshop_elsewhere() {
    for exit in [1, 255] {
        let (_r, l, h) = world(At::Clients, Some("lab"), Some("default"));
        with_names(&l);
        let none = NoneRuns {
            there: false,
            reads: true,
            exit,
        };
        let (said, last) = told(&Refuses(&h, none), &l, "doctor");
        assert_eq!((said, last.as_str()), (vec![NOT_KNOWN.to_owned()], BUT));
    }
}
