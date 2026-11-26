//! What `doctor` says of each factory's machine against its size, on the
//! example settings: acme-web, size small, 4 CPUs and 16 GiB.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use industry_host::check::{extra_milestones, sizes};
use provision::backend::Output;
use provision::create::Runner;

const STATE: &str = "incus query /1.0/instances/acme-web/state";

/// Answers by the start of the command line, the longest that matches;
/// anything else exits 0 with nothing printed.
#[derive(Default)]
struct Fake {
    answers: RefCell<BTreeMap<String, (i32, String)>>,
    calls: RefCell<Vec<String>>,
}

impl Fake {
    fn answer(&self, starts: &str, status: i32, stdout: &str) -> &Self {
        self.answers
            .borrow_mut()
            .insert(starts.to_owned(), (status, stdout.to_owned()));
        self
    }

    /// A running machine at its size whose systemd sees it.
    fn sized() -> Fake {
        let f = Fake::default();
        f.answer(STATE, 0, r#"{"status":"Running"}"#)
            .answer("incus config get acme-web limits.cpu", 0, "4\n")
            .answer("incus config get acme-web limits.memory", 0, "16GiB\n")
            .answer(
                "incus exec acme-web -- systemctl show tehas.slice -p MemoryMax --value",
                0,
                "12884901888\n",
            );
        f
    }
}

impl Runner for Fake {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        let line = format!("{program} {}", args.join(" "));
        self.calls.borrow_mut().push(line.clone());
        let answers = self.answers.borrow();
        let (status, stdout) = answers
            .iter()
            .filter(|(k, _)| line.starts_with(k.as_str()))
            .max_by_key(|(k, _)| k.len())
            .map(|(_, a)| a.clone())
            .unwrap_or((0, String::new()));
        Ok(Output {
            status: Some(status),
            stdout: stdout.into_bytes(),
            stderr: String::new(),
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }
}

fn example() -> settings::Settings {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../example");
    settings::load(&root).unwrap()
}

fn check(f: &Fake) -> (Vec<String>, Vec<String>) {
    let mut said = Vec::new();
    let failed = sizes(f, &example(), &mut |l: &str| said.push(l.to_owned()));
    (failed, said)
}

#[test]
fn a_machine_at_its_size_passes() {
    let f = Fake::sized();
    let (failed, _) = check(&f);
    assert!(failed.is_empty(), "{failed:?}");
    assert!(
        !f.calls
            .borrow()
            .iter()
            .any(|c| c.contains("config set") || c.contains("daemon-reload")),
        "doctor changes nothing"
    );
}

#[test]
fn limits_behind_the_size_are_reported_with_the_fix() {
    let f = Fake::sized();
    f.answer("incus config get acme-web limits.memory", 0, "8GiB\n")
        .answer("incus config get acme-web limits.cpu", 0, "2\n");
    let (failed, _) = check(&f);
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert!(failed[0].contains("limits.cpu is \"2\""), "{failed:?}");
    assert!(
        failed[1].contains("limits.memory is \"8GiB\""),
        "{failed:?}"
    );
    assert!(
        failed
            .iter()
            .all(|l| l.starts_with("acme-web: ")
                && l.ends_with("sudo industry factory create acme-web")),
        "{failed:?}"
    );
}

#[test]
fn a_slice_behind_the_size_is_reported() {
    // The slice still at 75% of the 8 GiB the machine was made with.
    let f = Fake::sized();
    f.answer(
        "incus exec acme-web -- systemctl show tehas.slice -p MemoryMax --value",
        0,
        "6442450944\n",
    );
    let (failed, _) = check(&f);
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(
        failed[0].contains("tehas.slice") && failed[0].contains("6.0 GiB"),
        "{failed:?}"
    );
}

#[test]
fn a_machine_not_made_or_stopped_is_said_not_failed() {
    let f = Fake::sized();
    f.answer(STATE, 1, "");
    let (failed, said) = check(&f);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(
        said,
        ["acme-web: no machine yet; its size is not checked"],
        "{said:?}"
    );

    let f = Fake::sized();
    f.answer(STATE, 0, r#"{"status":"Stopped"}"#);
    let (failed, said) = check(&f);
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(
        said,
        ["acme-web: the machine is stopped; its slice is not checked"],
        "{said:?}"
    );
}

#[test]
fn a_limit_that_cannot_be_read_fails() {
    let f = Fake::sized();
    f.answer("incus config get acme-web limits.cpu", 1, "");
    let (failed, _) = check(&f);
    assert!(
        failed.iter().any(|l| l.contains("read limits.cpu")),
        "{failed:?}"
    );
}

/// The example's acme-web with its tickets managed, so industry keeps its
/// milestones.
fn managed() -> settings::Settings {
    let mut s = example();
    s.factories.get_mut("acme-web").unwrap().tickets = Some(settings::Tickets::Managed);
    s
}

const EXTRA: &str =
    "incus exec workshop -- cat /var/lib/industry-workshop/milestones/acme-web.extra";

#[test]
fn doctor_names_each_extra_milestone_as_a_note() {
    let f = Fake::default();
    f.answer(EXTRA, 0, "0.11 Ruskea Ilves\n0.12 Ripeä Karhu\n");
    let mut said = Vec::new();
    extra_milestones(&f, &managed(), &mut |l: &str| said.push(l.to_owned()));
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[0].starts_with(
            "acme-web: milestone \"0.11 Ruskea Ilves\" sits between next and the backlog"
        ),
        "{said:?}"
    );
    assert!(said[1].contains("0.12 Ripeä Karhu"), "{said:?}");
}

#[test]
fn doctor_says_nothing_of_milestones_it_cannot_read_or_does_not_keep() {
    // None, or the file is not there.
    for (status, out) in [(0, ""), (1, "cat: no such file\n")] {
        let f = Fake::default();
        f.answer(EXTRA, status, out);
        let mut said = Vec::new();
        extra_milestones(&f, &managed(), &mut |l: &str| said.push(l.to_owned()));
        assert!(said.is_empty(), "{said:?}");
    }
    // Milestones kept by hand, or tickets by labels: nothing is asked.
    let mut by_hand = managed();
    by_hand.factories.get_mut("acme-web").unwrap().milestones = Some(settings::Milestones::Hand);
    for s in [by_hand, example()] {
        let f = Fake::default();
        f.answer(EXTRA, 0, "0.11 Ruskea Ilves\n");
        extra_milestones(&f, &s, &mut |_: &str| panic!("said something"));
        assert!(f.calls.borrow().is_empty());
    }
}
