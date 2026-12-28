//! The doctor, and the check an upgrade ends with, where the settings name an
//! Incus project and root's client has selected another: the commands that make
//! the workshop name no project, so it runs in the client's.

use industry_host::doctor;
use industry_host::upgrade::run;
use provision::layout::Layout;
use provision::{
    Ended, FakeMachines, GuestCommand, GuestPath, Presence, Ran, Service, Target, Who,
};
use settings::Settings;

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
    /// In the one the settings name.
    Settings,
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

/// The run's own project is that of the settings, as the doctor and the
/// upgrade take it; the client's is [`Host::elsewhere`].
fn world(at: At) -> (testing::TestDir, Layout, Host, Settings) {
    let (root, l, h) = host();
    with_workshop_settings(&l);
    let toml = l.settings().join("industry.toml");
    let text = std::fs::read_to_string(&toml).unwrap();
    let text = text.replacen("user = \"tehas\"", "user = \"tehas\"\nproject = \"lab\"", 1);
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
    h.on_project("lab");
    release_package_bytes(&h, NEW, &release_package(NEW));
    match at {
        At::Clients => put(h.elsewhere()),
        At::Settings => put(h.port()),
        At::Gone => {
            h.elsewhere();
        }
    }
    let s = settings::load(&l.settings()).unwrap_or_else(|p| panic!("{:#?}", p.0));
    (root, l, h, s)
}

/// How the command ends, and the lines it says of the workshop, the last of the
/// check among them.
fn told(at: At, command: &str) -> (Result<(), String>, Vec<String>) {
    let (_r, l, h, s) = world(at);
    let mut said = Vec::new();
    let mut say = |x: &str| said.push(x.to_owned());
    let done = match command {
        "doctor" => doctor(&h, &l, &s, &mut say).map_err(|e| e.join("\n")),
        _ => run(&h, &l, "2.3.0", Some(NEW), false, signed, &mut say),
    };
    let made = h
        .calls
        .borrow()
        .iter()
        .any(|c| c.starts_with("systemd-run") && c.contains(" workshop create --repo "));
    said.retain(|x| x.contains("workshop") || x.contains("the check passed"));
    println!("== {command}, the workshop {at:?}: {done:?}, it ran workshop create: {made}");
    said.iter().for_each(|x| println!("   {x}"));
    (done, said)
}

fn says_nobody(said: &[String]) -> bool {
    let words = ["nobody answers people", "there is no record of a whole run"];
    said.iter().any(|x| words.iter().any(|w| x.contains(w)))
}

fn law(command: &str) {
    let all = [At::Settings, At::Gone, At::Clients].map(|at| (at, told(at, command)));
    for (at, (done, said)) in &all {
        assert_eq!(done, &Ok(()), "{at:?}: {said:#?}");
        if *at != At::Gone {
            assert!(!says_nobody(said), "{at:?}, it runs: {said:#?}");
        }
    }
}

#[test]
fn the_doctor_says_of_no_workshop_that_runs_that_nobody_answers() {
    law("doctor");
}

#[test]
fn an_upgrade_says_of_no_workshop_that_runs_that_nobody_answers() {
    law("upgrade");
}
