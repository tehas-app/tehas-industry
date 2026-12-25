//! `industry_host::load_view_lists` reads the workshop's list file on the
//! machine port, as `doctor` reads the workshop's milestone files: what
//! the file says, an absent file as the empty list, a failed read as the
//! one `unreadable` entry, and settings that name no workshop as the
//! empty list with nothing asked. The read path is pinned here with the
//! file: the poll's directory has one owner, and a drift between the
//! poll's dir, the units and this reader stops a test.

use std::io;
use std::path::Path;

use industry_host::load_view_lists;
use provision::Output;
use provision::create::Runner;
use provision::{
    Call, FakeMachines, GuestPath, Machines, Op, Presence, Service, Target, Times, times_out,
};

/// The machines in a fake world; a command on the host is kept and
/// answered with exit 0 and nothing printed.
#[derive(Default)]
struct Fake {
    port: FakeMachines,
}

impl Runner for Fake {
    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn machines(&self) -> impl Machines + '_ {
        &self.port
    }

    fn ask(&self, _program: &str, _args: &[String]) -> io::Result<Output> {
        Ok(Output {
            status: Some(0),
            ..Output::default()
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }
}

fn workshop() -> Target {
    Target::Service(Service::Workshop)
}

/// The file as the workshop's poll writes it and the reader reads it, the
/// path named whole so a drift stops here.
fn lists() -> GuestPath {
    GuestPath::new("/var/lib/industry-workshop/view-lists.json").unwrap()
}

/// The example settings: no `[workshop]`, so nothing asks.
fn example() -> settings::Settings {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    let dir = testing::TestDir::new("host-view-example");
    // The example names the gateway's listener certificate at a host path
    // no test host has: the copy carries one that reads beside it.
    testing::copy_example(&root, &dir, settings::adapter_cert_set);
    let s = settings::load(&dir).unwrap();
    std::mem::forget(dir);
    s
}

/// The example settings with a workshop: the poll runs, so the file is
/// asked for.
fn with_workshop() -> settings::Settings {
    let mut s = example();
    assert!(s.workshop.is_none(), "the example now holds a workshop");
    s.workshop = Some(settings::Workshop {
        annexes: Vec::new(),
        listen: "0.0.0.0:8490".parse().unwrap(),
        factories: vec!["acme-web".to_owned()],
        pass_minutes: 10,
        shift_hours: settings::SHIFT_HOURS_DEFAULT,
        shift_context_tokens: settings::SHIFT_CONTEXT_TOKENS_DEFAULT,
        model: "qwen3.8-flash-next".to_owned(),
        pool: "main".to_owned(),
        public_text: false,
        url: None,
        tickets: settings::Tickets::Labels,
        senders: Default::default(),
    });
    s
}

fn entry() -> wire::view_list::Entry {
    wire::view_list::Entry {
        part: "obeya".to_owned(),
        views: Vec::new(),
        at: Some(1_700_000_000),
        fault: None,
    }
}

fn running(f: &Fake) -> &Fake {
    f.port.machine(&workshop(), Presence::Running);
    f
}

/// What the poll wrote reads back as the entries it holds, asked once at
/// the pinned path.
#[test]
fn the_file_the_poll_wrote_says_the_entries_it_holds() {
    let f = Fake::default();
    running(&f);
    let body = serde_json::to_vec(&[entry()]).unwrap();
    f.port.file(&workshop(), &lists(), &body);
    assert_eq!(
        load_view_lists(&f, Some(&with_workshop())),
        vec![entry()],
        "the file did not read back as it was written"
    );
    assert_eq!(f.port.calls(), [Call::Read(workshop(), lists())]);
}

/// An absent file is the empty list: a poll that has written nothing yet
/// is neither a failure nor a word.
#[test]
fn an_absent_file_is_the_empty_list() {
    let f = Fake::default();
    running(&f);
    assert!(load_view_lists(&f, Some(&with_workshop())).is_empty());
    assert_eq!(f.port.calls(), [Call::Read(workshop(), lists())]);
}

/// A file that is there and does not type is the one `unreadable` entry,
/// the same thing the poll's own reader says for such bytes.
#[test]
fn a_body_that_is_not_the_array_says_unreadable() {
    let f = Fake::default();
    running(&f);
    f.port
        .file(&workshop(), &lists(), b"{ the poll promised an array");
    assert_eq!(
        load_view_lists(&f, Some(&with_workshop())),
        vec![wire::view_list::unreadable()],
    );
}

/// A host that cannot reach the container says the same one entry as a
/// file that does not read: status is about the snapshot, and the field
/// says what it holds of its own.
#[test]
fn a_read_that_fails_says_the_one_unreadable_entry() {
    let f = Fake::default();
    running(&f);
    f.port.fail(Op::Read, Times::Always, times_out(Op::Read));
    assert_eq!(
        load_view_lists(&f, Some(&with_workshop())),
        vec![wire::view_list::unreadable()],
    );
}

/// Settings that name no workshop are the empty list with nothing asked:
/// no poll runs then, and the host has no workshop to knock on.
#[test]
fn settings_with_no_workshop_ask_nothing() {
    let f = Fake::default();
    running(&f);
    f.port.file(&workshop(), &lists(), b"[]");
    assert!(load_view_lists(&f, Some(&example())).is_empty());
    assert!(f.port.calls().is_empty(), "the workshop was asked");
}

/// No settings loaded: the empty list with nothing asked, as the reader
/// promises: with no settings the host knows of no workshop, and status
/// must not reach for a container it cannot name.
#[test]
fn no_settings_ask_nothing() {
    let f = Fake::default();
    running(&f);
    f.port.file(&workshop(), &lists(), b"[{}]");
    assert!(load_view_lists(&f, None).is_empty());
    assert!(f.port.calls().is_empty(), "the workshop was asked");
}

/// The host re-checks what the container wrote: kept text that hides
/// says the one `unreadable` entry, as a body that is not the array
/// does. The poll's own check should have refused such text; the
/// container is not trusted at this edge, and what it holds is not
/// printed.
#[test]
fn kept_text_that_hides_on_the_host_says_unreadable() {
    let mut e = entry();
    e.part = "o\u{1b}beya".to_owned(); // ESC
    let f = Fake::default();
    running(&f);
    f.port
        .file(&workshop(), &lists(), &serde_json::to_vec(&[e]).unwrap());
    assert_eq!(
        load_view_lists(&f, Some(&with_workshop())),
        vec![wire::view_list::unreadable()],
        "a part name with ESC printed as it is"
    );
    let f = Fake::default();
    running(&f);
    f.port.file(
        &workshop(),
        &lists(),
        br#"[{"part":"obeya","views":[{"id":"room","title":"R\u2066oom","place":{"kind":"factory-tab","order":1},"source":{"kind":"surface","path":"/x"},"for":"signed-in"}],"at":null,"fault":null}]"#,
    );
    assert_eq!(
        load_view_lists(&f, Some(&with_workshop())),
        vec![wire::view_list::unreadable()],
        "a title with a bidi isolate printed as it is"
    );
}

/// The three names of one place cannot part: the unit the list poll runs
/// in, the directory it writes, and the path the host reads. The
/// workshop's unit, filled as `workshop_units` fills it, names the very
/// directory this file's read is pinned to; the loop's unit names the
/// host's state and the `loop` under it, filled by provision from the
/// host's layout, not the workshop's directory.
#[test]
fn the_units_and_the_read_name_one_state() {
    let units = service_containers::workshop::workshop_units(
        "/etc/industry",
        "http://127.0.0.1:1",
        "https://code.example",
        [192, 0, 2, 1].into(),
        &[],
    );
    let unit = units
        .iter()
        .find(|(name, _)| name == "industry-workshop.service")
        .expect("the workshop unit is among them")
        .1
        .clone();
    assert!(
        !unit.contains("@STATE@"),
        "the fill left a placeholder: {unit}"
    );
    let started = unit
        .lines()
        .find(|l| l.starts_with("ExecStart="))
        .expect("the workshop unit runs something");
    let state = started
        .split_whitespace()
        .skip_while(|a| *a != "--state")
        .nth(1)
        .expect("the workshop unit names its --state: {started}");
    assert_eq!(
        state,
        service_containers::workshop::STATE,
        "the poll's directory parted from the reader's: {started}"
    );
    // The workshop starts as root and becomes the user itself, so systemd
    // must set no User= for it, and the ExecStart names the one keys folder
    // the puts write into beside that state. This reader needs neither: it
    // reads the ExecStart's --state alone.
    assert!(
        !unit.contains("User="),
        "systemd would set the user, and serve could never read the sign-in folder: {unit}"
    );
    assert!(
        started.contains(&format!(
            "--keys {} --user millwright",
            service_containers::workshop::KEYS
        )),
        "the sign-in folder parted from the one the puts write: {started}"
    );
    // The loop keeps its state under the host's own, filled by provision
    // from the host's layout: the same placeholder word, a different
    // filler, so the loop's unit must not name the workshop's directory.
    let loop_unit = include_str!("../../../../deploy/system/industry-loop.service");
    assert!(
        loop_unit.contains("--state @STATE@/loop"),
        "the loop's --state parted: {loop_unit}"
    );
    assert!(
        !loop_unit.contains(service_containers::workshop::STATE),
        "the loop's unit reached into the workshop's state: {loop_unit}"
    );
}

/// The doors the workshop keeps shut (#3225), read from its own file: each
/// annex gets its own reason and Obeya none. No file says nothing; one that
/// does not read, or hides text, says that for each annex but Obeya.
#[test]
fn a_shut_door_is_said_on_its_own_annex() {
    let annexes = || {
        ["obeya", "memo", "plans"].map(|name| wire::Annex {
            name: name.to_owned(),
            factories: Vec::new(),
            release: None,
            reachable: None,
            view_list_at: None,
            fault: None,
            plugins: Vec::new(),
            plugins_fault: None,
            door_fault: None,
        })
    };
    let at = GuestPath::new(&format!(
        "{}/{}",
        service_containers::workshop::STATE,
        wire::SHUT_DOORS_FILE
    ))
    .unwrap();
    let said = |body: Option<&[u8]>| {
        let f = Fake::default();
        running(&f);
        if let Some(body) = body {
            f.port.file(&workshop(), &at, body);
        }
        let got = industry_host::with_doors(&f, Some(&with_workshop()), annexes().into());
        got.into_iter().map(|a| a.door_fault).collect::<Vec<_>>()
    };
    assert_eq!(said(None), [None, None, None]);
    assert_eq!(said(Some(b"{}")), [None, None, None]);
    assert_eq!(
        said(Some(br#"{"plans":"no key","obeya":"never"}"#)),
        [None, None, Some("no key".to_owned())]
    );
    let unread = Some("not known, the workshop's file on it can't be read".to_owned());
    for body in [&b"{ no object"[..], br#"{"plans":"a\u001bb"}"#] {
        assert_eq!(said(Some(body)), [None, unread.clone(), unread.clone()]);
    }
    // A workshop that can't be asked leaves it not known, and not open.
    let got = industry_host::with_doors(&Fake::default(), Some(&with_workshop()), annexes().into());
    let got: Vec<_> = got.into_iter().map(|a| a.door_fault).collect();
    assert_eq!(got, [None, unread.clone(), unread]);
    // With Obeya alone, or with no workshop, nothing is asked.
    let [obeya, ..] = annexes();
    for (s, annexes) in [
        (Some(&with_workshop()), vec![obeya]),
        (Some(&example()), annexes().into()),
        (None, annexes().into()),
    ] {
        let f = Fake::default();
        running(&f);
        let got = industry_host::with_doors(&f, s, annexes);
        assert!(got.iter().all(|a| a.door_fault.is_none()));
        assert!(f.port.calls().is_empty(), "the workshop was asked");
    }
}
