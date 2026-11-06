//! What `doctor` says of each factory's machine against its size, on the
//! example settings: acme-web, size small, 4 CPUs and 16 GiB.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use industry::backend::Output;
use industry::create::Runner;
use industry::host::check::sizes;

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

    /// A machine at its size whose systemd sees it.
    fn sized() -> Fake {
        let f = Fake::default();
        f.answer("incus config get acme-web limits.cpu", 0, "4\n")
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
    f.answer("incus info acme-web", 1, "");
    let (failed, said) = check(&f);
    assert!(failed.is_empty(), "{failed:?}");
    assert!(
        said.iter().any(|l| l.contains("no machine yet")),
        "{said:?}"
    );

    let f = Fake::sized();
    f.answer("incus exec acme-web -- true", 1, "");
    let (failed, said) = check(&f);
    assert!(failed.is_empty(), "{failed:?}");
    assert!(said.iter().any(|l| l.contains("stopped")), "{said:?}");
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
