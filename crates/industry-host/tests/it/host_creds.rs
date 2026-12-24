//! `industry secrets`: a layer is decrypted, changed and encrypted again,
//! the value only ever on standard input.

use std::cell::RefCell;
use std::io;
use std::path::Path;

use industry_host::creds::{doubts, layer, list, names, set, set_value, unset, unset_line};
use provision::create::Runner;
use provision::layout::Layout;
use provision::{
    Call, FakeMachines, Fault, GuestPath, Op, Output, Presence, Said, Service, Target, Times,
};

#[derive(Default)]
struct Fake {
    /// What `systemd-creds decrypt` prints.
    stored: RefCell<String>,
    argv: RefCell<Vec<String>>,
    stdin: RefCell<Vec<String>>,
    /// What each `systemctl try-restart` answers, in order, as an exit code
    /// and standard error; 0 once these run out.
    restarts: RefCell<std::collections::VecDeque<(i32, &'static str)>>,
    /// The exit code of `systemctl reset-failed`.
    reset_fails: bool,
    /// How `test -e` answers: None runs no probe at all (the runner fails),
    /// otherwise its exit code. 0 when not set.
    probe: Option<Option<i32>>,
    /// The exit code of `cp`.
    cp: i32,
    /// The exit code of `systemd-creds encrypt`.
    encrypt: i32,
    /// The units systemd has no unit file of, as before the first `init`:
    /// `systemctl show` says their load state is `not-found`.
    missing_units: Vec<&'static str>,
    /// The machines, the workshop's container among them.
    port: FakeMachines,
}

impl Runner for Fake {
    fn machines(&self) -> impl provision::Machines + '_ {
        &self.port
    }

    fn machine_host(&self) -> impl provision::MachineHost + '_ {
        provision::over_runner(self)
    }

    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.argv
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        let stdout = match (program, args.first().map(String::as_str)) {
            (_, Some("decrypt")) => self.stored.borrow().clone().into_bytes(),
            ("systemctl", Some("show")) => {
                let unit = args.last().map(String::as_str).unwrap_or_default();
                let state = if self.missing_units.contains(&unit) {
                    "not-found"
                } else {
                    "loaded"
                };
                format!("{state}\n").into_bytes()
            }
            _ => Vec::new(),
        };
        let (status, stderr) = match (program, args.first().map(String::as_str)) {
            ("test", _) => match self.probe {
                Some(None) => return Err(io::Error::other("test: timed out")),
                Some(Some(code)) => (code, ""),
                None => (0, ""),
            },
            ("cp", _) => (self.cp, if self.cp == 0 { "" } else { "No space left" }),
            ("systemd-creds", Some("encrypt")) if self.encrypt != 0 => (self.encrypt, "no TPM"),
            ("systemctl", Some("try-restart")) => {
                self.restarts.borrow_mut().pop_front().unwrap_or((0, ""))
            }
            ("systemctl", Some("reset-failed")) if self.reset_fails => (1, "no such unit"),
            _ => (0, ""),
        };
        Ok(Output {
            status: Some(status),
            stdout,
            stderr: stderr.to_owned(),
            stderr_bytes: 0,
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let text = String::from_utf8_lossy(stdin).into_owned();
        self.stdin.borrow_mut().push(text.clone());
        if args.first().map(String::as_str) == Some("encrypt") && self.encrypt == 0 {
            *self.stored.borrow_mut() = text;
        }
        self.ask(program, args)
    }
}

const SECRET: &str = "ghp_not_a_real_token_0123456789";

fn host() -> Layout {
    Layout::under(Path::new("/nonexistent-host"))
}

#[test]
fn set_value_appends_and_replaces() {
    let t = set_value("A=1\nB=2\n", "B", "3").unwrap();
    assert_eq!(t, "A=1\nB=3\n");
    let t = set_value("A=1\n", "C", "x").unwrap();
    assert_eq!(t, "A=1\nC=x\n");
    let t = set_value("", "C", "x").unwrap();
    assert_eq!(t, "C=x\n");
}

#[test]
fn set_value_keeps_value_verbatim() {
    for v in ["a=b c\"", "plain", "with space", "x$HOME", "back\\slash"] {
        let t = set_value("", "K", v).unwrap();
        assert_eq!(
            settings::envfile::value_of(&t, "K").as_deref(),
            Some(v),
            "{t}"
        );
    }
    assert_eq!(
        set_value("", "K", "with space").unwrap(),
        "K='with space'\n"
    );
}

#[test]
fn set_value_refuses_newline() {
    assert!(set_value("", "K", "a\nb").is_err());
    assert!(
        set_value("", "K", "it's").is_err(),
        "a single quote cannot be quoted for tehas's shell"
    );
    assert!(
        set_value("", "K", "").is_err(),
        "an empty value is not a secret"
    );
    assert!(set_value("", "not a name", "x").is_err());
}

#[test]
fn layers_are_named_as_the_code_reads_them() {
    assert_eq!(layer(None), "industry.env");
    assert_eq!(layer(Some("acme-web")), "acme-web.env");
    assert_eq!(layer(Some("millwright")), "millwright.env");
}

#[test]
fn secret_never_in_argv() {
    let r = Fake::default();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap();
    assert!(
        r.argv.borrow().iter().all(|a| !a.contains(SECRET)),
        "{:?}",
        r.argv.borrow()
    );
    assert!(r.stdin.borrow().iter().any(|s| s.contains(SECRET)));
    assert!(r.stored.borrow().contains(&format!("GH_TOKEN={SECRET}")));
    let argv = r.argv.borrow().join("\n");
    assert!(
        argv.contains("systemd-creds encrypt --name=industry.env - /nonexistent-host/etc/credstore.encrypted/industry.env"),
        "{argv}"
    );
}

#[test]
fn set_keeps_the_other_names() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "INDUSTRY_MODEL_TOKEN_MAIN=m\n".to_owned();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap();
    assert_eq!(
        names(&r.stored.borrow()),
        ["INDUSTRY_MODEL_TOKEN_MAIN", "GH_TOKEN"]
    );
}

#[test]
fn set_restarts_the_gateway_and_the_loop_for_the_shared_layer() {
    let r = Fake::default();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap();
    for unit in ["industry-gateway.service", "industry-loop.service"] {
        assert!(
            r.argv
                .borrow()
                .iter()
                .any(|a| *a == format!("systemctl try-restart {unit}")),
            "{unit}: {:?}",
            r.argv.borrow()
        );
    }
    let r = Fake::default();
    set(
        &r,
        &host(),
        Some("acme-web"),
        "GH_TOKEN",
        SECRET,
        &mut |_| {},
    )
    .unwrap();
    assert!(
        !r.argv
            .borrow()
            .iter()
            .any(|a| a.contains("industry-gateway")),
        "a factory's own layer is read by create, not by a running unit"
    );
}

#[test]
fn unset_removes_one_name_and_keeps_the_others() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "INDUSTRY_MODEL_TOKEN_MAIN=m\nGH_CYCLE_TOKEN=old\nB=2\n".to_owned();
    let mut said = Vec::new();
    unset(&r, &host(), None, &["GH_CYCLE_TOKEN"], &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    assert_eq!(*r.stored.borrow(), "INDUSTRY_MODEL_TOKEN_MAIN=m\nB=2\n");
    assert_eq!(
        said[0],
        "the previous industry.env is kept at \
         /nonexistent-host/etc/credstore.encrypted/industry.env.previous"
    );
    assert_eq!(said[2], "GH_CYCLE_TOKEN removed from industry.env");
    // The units that read the shared layer start again to see it, as for set.
    for unit in ["industry-gateway.service", "industry-loop.service"] {
        assert!(
            r.argv
                .borrow()
                .iter()
                .any(|a| *a == format!("systemctl try-restart {unit}")),
            "{unit}: {:?}",
            r.argv.borrow()
        );
    }
}

/// The names industry no longer uses are what unset is mostly for: each of
/// them is a name it takes out.
#[test]
fn unset_takes_out_each_name_industry_no_longer_uses() {
    for name in [
        "GH_CYCLE_TOKEN",
        "INDUSTRY_WORKSHOP_APP_KEY",
        "INDUSTRY_WORKSHOP_CLIENT_ID",
        "INDUSTRY_WORKSHOP_CLIENT_SECRET",
        "INDUSTRY_GITHUB_APP_ID",
        "INDUSTRY_GITHUB_APP_INSTALLATION",
    ] {
        let r = Fake::default();
        *r.stored.borrow_mut() = format!("INDUSTRY_GITHUB_APP_KEY=k\n{name}=old\n");
        unset(&r, &host(), None, &[name], &mut |_| {}).unwrap();
        assert_eq!(
            names(&r.stored.borrow()),
            ["INDUSTRY_GITHUB_APP_KEY"],
            "{name}"
        );
    }
}

#[test]
fn unset_of_a_name_that_is_not_there_is_an_error_and_writes_nothing() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let e = unset(&r, &host(), None, &["GH_CYCLE_TOKEN"], &mut |_| {}).unwrap_err();
    assert_eq!(e, "GH_CYCLE_TOKEN is not set in industry.env");
    let e = unset(&r, &host(), Some("acme-web"), &["B"], &mut |_| {}).unwrap_err();
    assert!(e.contains("acme-web.env"), "{e}");
    assert!(
        !r.argv
            .borrow()
            .iter()
            .any(|a| a.contains("encrypt ") || a.contains("try-restart")),
        "{:?}",
        r.argv.borrow()
    );
}

#[test]
fn unset_checks_the_name_and_the_layer_as_set_does() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let e = unset(&r, &host(), None, &["not a name"], &mut |_| {}).unwrap_err();
    assert!(e.contains("is not a variable name"), "{e}");
    let e = unset(&r, &host(), Some("../etc/x"), &["A"], &mut |_| {}).unwrap_err();
    assert!(e.contains("not a project"), "{e}");
    assert_eq!(*r.stored.borrow(), "A=1\n", "nothing written");
}

/// A layer under a name no factory may take is never written: it would be
/// read by no factory, or hold another caller's key.
#[test]
fn a_layer_for_a_reserved_name_is_refused() {
    let r = Fake::default();
    for name in ["industry", "gateway", "mcp-caller"] {
        let e = set(&r, &host(), Some(name), "A", "1", &mut |_| {}).unwrap_err();
        assert!(e.starts_with(&format!("{name}: ")), "{e}");
        let e = unset(&r, &host(), Some(name), &["A"], &mut |_| {}).unwrap_err();
        assert!(e.starts_with(&format!("{name}: ")), "{e}");
    }
    assert!(r.argv.borrow().is_empty(), "nothing ran");
}

/// Millwright's layer is read over the shared one, so it can be written
/// though no factory may take that name.
#[test]
fn millwrights_layer_can_be_set() {
    let r = Fake::default();
    set(&r, &host(), Some("millwright"), "A", "1", &mut |_| {}).unwrap();
    assert!(
        r.argv
            .borrow()
            .iter()
            .any(|a| a.ends_with("millwright.env")),
        "{:?}",
        r.argv.borrow()
    );
}

/// The 1.x concierge's layer is read by nothing: `concierge` is accepted
/// only as the upgrade-only layer, so a name can be unset from it but none
/// set in it.
#[test]
fn the_concierges_layer_takes_an_unset_and_no_set() {
    let r = Fake::default();
    let e = set(&r, &host(), Some("concierge"), "A", "1", &mut |_| {}).unwrap_err();
    assert!(e.starts_with("concierge: "), "{e}");
    assert!(r.argv.borrow().is_empty(), "nothing ran");
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    unset(&r, &host(), Some("concierge"), &["A"], &mut |_| {}).unwrap();
    assert_eq!(*r.stored.borrow(), "B=2\n");
    assert!(
        r.argv.borrow().iter().any(|a| a.ends_with("concierge.env")),
        "{:?}",
        r.argv.borrow()
    );
}

/// What `secrets set` writes is always inside the secrets file's grammar,
/// so a layer it made is never refused by a reader.
#[test]
fn set_value_writes_only_lines_the_grammar_takes() {
    let mut text = String::new();
    for (i, v) in [
        "plain",
        "with space",
        "x$HOME",
        "back\\slash",
        "a=b c\"",
        "~home",
        "semi;colon",
        "app[bot]",
        "tab\tin",
    ]
    .iter()
    .enumerate()
    {
        text = set_value(&text, &format!("K{i}"), v).unwrap();
        assert_eq!(
            settings::envfile::value_of(&text, &format!("K{i}")).as_deref(),
            Some(*v)
        );
    }
    assert!(settings::envfile::problems(&text).is_empty(), "{text}");
}

/// What systemctl says when a unit started too often in a short time.
const START_LIMIT: &str = "Job for industry-gateway.service failed because start of the \
                           service was attempted too often.";

#[test]
fn unset_takes_several_names_writes_once_and_restarts_each_reader_once() {
    let r = Fake::default();
    *r.stored.borrow_mut() =
        "INDUSTRY_GITHUB_APP_KEY=k\nGH_CYCLE_TOKEN=a\nINDUSTRY_GITHUB_APP_ID=1\n\
         INDUSTRY_GITHUB_APP_INSTALLATION=2\nB=2\n"
            .to_owned();
    let mut said = Vec::new();
    unset(
        &r,
        &host(),
        None,
        &[
            "GH_CYCLE_TOKEN",
            "INDUSTRY_GITHUB_APP_ID",
            "INDUSTRY_GITHUB_APP_INSTALLATION",
        ],
        &mut |l| said.push(l.to_owned()),
    )
    .unwrap();
    assert_eq!(*r.stored.borrow(), "INDUSTRY_GITHUB_APP_KEY=k\nB=2\n");
    let argv = r.argv.borrow();
    let count = |what: &str| argv.iter().filter(|a| a.starts_with(what)).count();
    assert_eq!(count("systemd-creds encrypt"), 1, "{argv:?}");
    for unit in ["industry-gateway.service", "industry-loop.service"] {
        assert_eq!(
            count(&format!("systemctl try-restart {unit}")),
            1,
            "{argv:?}"
        );
    }
    assert_eq!(
        said[2..5],
        [
            "GH_CYCLE_TOKEN removed from industry.env",
            "INDUSTRY_GITHUB_APP_ID removed from industry.env",
            "INDUSTRY_GITHUB_APP_INSTALLATION removed from industry.env",
        ]
    );
}

#[test]
fn unset_refuses_every_name_when_one_is_bad_and_writes_nothing() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    let e = unset(
        &r,
        &host(),
        None,
        &["A", "C", "not a name", "B"],
        &mut |_| {},
    )
    .unwrap_err();
    assert!(e.contains("C is not set in industry.env"), "{e}");
    assert!(e.contains("is not a variable name"), "{e}");
    assert!(
        !e.contains("A is not set") && !e.contains("B is not set"),
        "{e}"
    );
    assert_eq!(*r.stored.borrow(), "A=1\nB=2\n", "nothing written");
    assert!(
        !r.argv
            .borrow()
            .iter()
            .any(|a| a.contains("encrypt ") || a.contains("try-restart")),
        "{:?}",
        r.argv.borrow()
    );
    // No name at all is refused too.
    let e = unset(&r, &host(), None, &[], &mut |_| {}).unwrap_err();
    assert!(e.contains("no name"), "{e}");
}

#[test]
fn unset_takes_a_name_given_twice_once() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    let mut said = Vec::new();
    unset(&r, &host(), None, &["A", "A"], &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    assert_eq!(*r.stored.borrow(), "B=2\n");
    assert_eq!(
        said.iter().filter(|l| l.contains("removed from")).count(),
        1,
        "{said:?}"
    );
}

#[test]
fn a_unit_at_its_start_limit_is_reset_and_tried_once_more() {
    let r = Fake::default();
    r.restarts.borrow_mut().push_back((1, START_LIMIT));
    let mut said = Vec::new();
    set(&r, &host(), None, "GH_X", SECRET, &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    let argv = r.argv.borrow();
    let systemctl: Vec<&String> = argv.iter().filter(|a| a.starts_with("systemctl")).collect();
    assert_eq!(
        systemctl,
        [
            "systemctl try-restart industry-gateway.service",
            "systemctl reset-failed industry-gateway.service",
            "systemctl try-restart industry-gateway.service",
            "systemctl try-restart industry-loop.service",
        ],
        "{argv:?}"
    );
    assert!(said.iter().any(|l| l.contains("start limit")), "{said:?}");
    assert!(said.contains(&"industry-gateway.service restarted".to_owned()));
}

#[test]
fn a_unit_that_fails_again_after_the_reset_is_an_error() {
    let r = Fake::default();
    r.restarts
        .borrow_mut()
        .extend([(1, START_LIMIT), (1, START_LIMIT)]);
    let e = set(&r, &host(), None, "GH_X", SECRET, &mut |_| {}).unwrap_err();
    assert!(
        e.starts_with("industry-gateway.service did not restart") && e.contains("too often"),
        "{e}"
    );
    // Once more and no more: no loop of resets.
    let resets = r
        .argv
        .borrow()
        .iter()
        .filter(|a| a.contains("reset-failed"))
        .count();
    assert_eq!(resets, 1);
}

#[test]
fn a_reset_that_fails_is_said_with_the_restart() {
    let r = Fake {
        reset_fails: true,
        ..Fake::default()
    };
    r.restarts.borrow_mut().push_back((1, START_LIMIT));
    let e = set(&r, &host(), None, "GH_X", SECRET, &mut |_| {}).unwrap_err();
    assert!(
        e.contains("too often") && e.contains("reset-failed industry-gateway.service"),
        "{e}"
    );
}

#[test]
fn a_restart_that_fails_for_another_reason_is_not_retried() {
    let r = Fake::default();
    r.restarts
        .borrow_mut()
        .push_back((1, "Job for industry-gateway.service failed: exit-code"));
    let e = set(&r, &host(), None, "GH_X", SECRET, &mut |_| {}).unwrap_err();
    assert!(e.contains("did not restart"), "{e}");
    assert!(
        !r.argv.borrow().iter().any(|a| a.contains("reset-failed")),
        "{:?}",
        r.argv.borrow()
    );
}

#[test]
fn names_lists_names_only() {
    assert_eq!(names("A=secret\n# B=no\nexport C='x y'\n"), ["A", "C"]);
}

/// What `industry secrets list` of a layer with `text` shows, and says.
fn listed(text: &str) -> (Vec<String>, Vec<String>) {
    let r = Fake {
        stored: RefCell::new(text.to_owned()),
        ..Fake::default()
    };
    let (mut shown, mut said) = (Vec::new(), Vec::new());
    list(
        &r,
        &host(),
        Some("acme-web"),
        &mut |n: &str| shown.push(n.to_owned()),
        &mut |m: &str| said.push(m.to_owned()),
    )
    .unwrap();
    (shown, said)
}

/// What stands before the `=` of a refused line may be a part of a value:
/// the line is told by its number. Its name is still one `unset` takes out
/// (#3112).
#[test]
fn list_tells_a_refused_line_by_its_number_alone() {
    let text = "A=1\nc2VjcmV0=two words\nc2VjcmV0+/x=y\nGH_X=a b\nc2VjcmV0=x\r\nB_C=\n";
    let (shown, said) = listed(text);
    assert_eq!(shown, ["A", "B_C"]);
    assert_eq!(said.len(), 4, "{said:#?}");
    for (said, n) in said.iter().zip(2..) {
        let at = format!("acme-web.env: line {n}: ");
        assert!(said.starts_with(&at), "a refusal has no mark: {said}");
        assert!(!said.contains("c2Vj") && !said.contains("GH_X"), "{said}");
    }
    let r = Fake {
        stored: RefCell::new(text.to_owned()),
        ..Fake::default()
    };
    unset(&r, &host(), Some("acme-web"), &["GH_X"], &mut |_| {}).unwrap();
    assert!(!r.stored.borrow().contains("GH_X"));
}

/// Base64 ends in `=` and reads as a name with nothing after it, or only
/// more `=`. The line goes on to who reads the file, and a person is told
/// its number and nothing of it (#3112).
#[test]
fn a_bare_value_that_fits_the_grammar_is_told_by_its_number_alone() {
    for line in [
        "c2VjcmV0XZhbHVl=",
        "c2VjcmV0XZhbHVl==",
        "export c2VjcmV0XZhbHVl==",
        "\tc2VjcmV0XZhbHVl= ",
        "c2VjcmV0XZhbHVl= # 'from' the console",
        "c2VjcmV0_XZhbHVl==",
        "JBSWY3DPEHPK3PXP====",
    ] {
        let text = format!("A_B=1\n{line}\nC=2\n");
        let read = settings::envfile::checked("x", &text).map(settings::envfile::parse);
        assert_eq!(read.unwrap().len(), 3, "{line:?} is dropped");
        let doubts = doubts("acme-web.env", "acme-web.env", &text);
        assert_eq!(doubts.len(), 1, "{line:?}: {doubts:?}");
        assert!(doubts[0].starts_with(
            "note: acme-web.env: line 2: has nothing after its name's = but more = or what \
             begins with = or #,"
        ));
        let part = settings::envfile::sets(line).unwrap();
        assert!(!doubts[0].contains(part), "{line:?}: {doubts:?}");
        let (shown, said) = listed(&text);
        assert_eq!(shown, ["A_B", "C"], "{line:?}");
        assert_eq!(said, doubts, "{line:?}");
    }
}

/// The note says that the line stays in use, how far the layer goes, and the
/// command for that layer. It holds for one `=` and for two, and asks for
/// nothing that `secrets set` refuses, which takes no empty value (#3112).
#[test]
fn a_doubt_says_that_the_line_stays_in_use_and_what_can_be_done() {
    let note = |layer: &str, every: &str, of: &str| {
        format!(
            "note: {layer}: line 1: has nothing after its name's = but more = or what begins \
             with = or #, and may be a value with no name. It stays in use{every}. Leave it if \
             it is a name you set, whatever its value; if not, sudo industry secrets unset \
             --line 1{of} takes it out"
        )
    };
    for text in ["c2VjcmV0XZhbHVl=\n", "c2VjcmV0XZhbHVl==\n"] {
        for (layer, every, of) in [
            ("industry.env", " and goes on to every factory", ""),
            ("millwright.env", "", " --factory millwright"),
            ("acme-web.env", "", " --factory acme-web"),
        ] {
            assert_eq!(doubts(layer, layer, text), [note(layer, every, of)]);
        }
    }
    assert!(set_value("", "PAGER", "").is_err());
}

/// A line that the list tells by its number goes by that number, and
/// nothing of it is on a command line or said. Every other line stays as it
/// is, the last one with no line end too (#3112).
#[test]
fn unset_line_takes_out_a_line_by_its_number_and_shows_nothing_of_it() {
    let text = "A=1\r\nc2VjcmV0XZhbHVl==\nc2VjcmV0+/x=y\n# c\nB_C=2\nc2VjcmV0=two words";
    for (n, left) in [
        (2, "A=1\r\nc2VjcmV0+/x=y\n# c\nB_C=2\nc2VjcmV0=two words"),
        (
            3,
            "A=1\r\nc2VjcmV0XZhbHVl==\n# c\nB_C=2\nc2VjcmV0=two words",
        ),
        (6, "A=1\r\nc2VjcmV0XZhbHVl==\nc2VjcmV0+/x=y\n# c\nB_C=2\n"),
    ] {
        let r = Fake {
            stored: RefCell::new(text.to_owned()),
            ..Fake::default()
        };
        let mut said = Vec::new();
        unset_line(&r, &host(), None, n, &mut |m| said.push(m.to_owned())).unwrap();
        assert_eq!(*r.stored.borrow(), left, "line {n}");
        assert!(said.contains(&format!("line {n} removed from industry.env")));
        assert!(
            said.last()
                .unwrap()
                .contains("still holds the removed line;")
        );
        let argv = r.argv.borrow();
        let shown = said.iter().chain(argv.iter());
        assert!(
            !shown.clone().any(|m| m.contains("c2Vj")),
            "{said:?} {argv:?}"
        );
        let again = argv.iter().filter(|a| a.contains("try-restart")).count();
        assert_eq!(again, 2, "each reader once: {argv:?}");
    }
}

/// A number may be older than the layer: a line with a name of its own, a
/// comment, a blank line and no line at all are refused, nothing is written,
/// and nothing of the line is said (#3112).
#[test]
fn unset_line_refuses_a_line_that_the_list_does_not_tell_by_its_number() {
    let text = "GH_X=c2VjcmV0\n# c2VjcmV0=\n\nGH_PAGER=\nc2VjcmV0XZhbHVl=\n";
    for n in [0, 1, 2, 3, 4, 6, 7] {
        let r = Fake {
            stored: RefCell::new(text.to_owned()),
            ..Fake::default()
        };
        let e = unset_line(&r, &host(), Some("acme-web"), n, &mut |_| {}).unwrap_err();
        let why = "is not one that industry secrets list tells by its number";
        assert_eq!(e, format!("line {n} of acme-web.env {why}"));
        assert_eq!(*r.stored.borrow(), text, "line {n}");
        let argv = r.argv.borrow();
        assert!(!argv.iter().any(|a| a.contains("encrypt ")), "{argv:?}");
    }
    let r = Fake::default();
    let e = unset_line(&r, &host(), Some("gateway"), 1, &mut |_| {}).unwrap_err();
    assert!(e.starts_with("gateway: "), "{e}");
    assert!(r.argv.borrow().is_empty(), "nothing ran");
}

/// An empty value a person meant is no doubt: a name written as programs
/// write theirs, or quotes after the `=`.
#[test]
fn an_empty_value_under_a_programs_name_or_in_quotes_is_no_doubt() {
    for line in [
        "INDUSTRY_ADAPTER_APP_KEY=",
        "INDUSTRY_MCP_KEY_ACME_WEB==",
        "TEHAS_MODEL_KEY_MAIN=",
        "export GH_PAGER= # none",
        "https_proxy=",
        "PAGER=''",
        "PAGER=\"\"",
        "pad='='",
        "c2VjcmV0=x",
        "hunter=2",
    ] {
        assert!(doubts("a.env", "a.env", line).is_empty(), "{line:?}");
        let name = settings::envfile::sets(line).unwrap();
        assert_eq!(listed(line), (vec![name.to_owned()], vec![]), "{line:?}");
    }
    assert!(doubts("a.env", "a.env", "").is_empty());
    assert_eq!(listed("\n# A=\n  \n"), (vec![], vec![]));
}

/// Every shape of a key with no name, between good lines, in the shared
/// layer and in a factory's: the list shows the good names alone, tells each
/// such line by its number, and says no piece of a key. A key with no `=`
/// is refused; one with its `=` reads and is a doubt. Lower case and digits
/// alone, or upper case and digits with no `_`, are not written as programs
/// name variables. A name written so is still listed with an empty value.
#[test]
fn the_list_shows_no_shape_of_a_value_with_no_name() {
    let keys = [
        "aGVsbG8td29ybGQtdGhpcy1pcy1hLWZlcm5ldC1rZXk=",
        "c2VjcmV0LXZhbHVlLXRoaXJ0eS10d28tYnl0ZXMtbG9uZw==",
        "MIIBIjANBgkqhkiG9w0BAQ==",
        "q7v2k9x4m1p8w3z6=",
        "q7v2k9x4m1p8w3z6r5t0==",
        "7q2v9k4x1m8p3w6z==",
        "QWERTY12ASDF34ZX==",
    ];
    let mut shapes = Vec::new();
    for key in keys {
        let bare = key.trim_end_matches('=');
        shapes.extend([
            key.to_owned(),
            bare.to_owned(),
            format!("export {key}"),
            format!("{key} # pasted"),
        ]);
    }
    let good = [
        "GH_TOKEN=x",
        "pager=less",
        "NO_PROXY=",
        "MY_TOKEN=",
        "http_proxy=",
        "EDITOR='vi'",
    ];
    let mut text = String::new();
    let (mut wanted, mut at) = (Vec::new(), Vec::new());
    for (i, shape) in shapes.iter().enumerate() {
        let g = good[i % good.len()];
        text.push_str(&format!("{g}\n{shape}\n"));
        wanted.push(settings::envfile::sets(g).unwrap().to_owned());
        at.push(2 * i + 2);
    }
    text.push_str("LAST_ONE=1\n");
    wanted.push("LAST_ONE".to_owned());
    let pieces: Vec<&str> = keys
        .iter()
        .map(|k| k.trim_end_matches('='))
        .flat_map(|k| (0..=k.len() - 8).map(move |i| &k[i..i + 8]))
        .collect();
    for (factory, layer) in [(None, "industry.env"), (Some("acme-web"), "acme-web.env")] {
        let r = Fake {
            stored: RefCell::new(text.clone()),
            ..Fake::default()
        };
        let (mut shown, mut said) = (Vec::new(), Vec::new());
        list(
            &r,
            &host(),
            factory,
            &mut |n: &str| shown.push(n.to_owned()),
            &mut |m: &str| said.push(m.to_owned()),
        )
        .unwrap();
        assert_eq!(shown, wanted, "{layer}");
        let mut told: Vec<usize> = said
            .iter()
            .map(|m| {
                let rest = m.strip_prefix("note: ").unwrap_or(m);
                let rest = rest.strip_prefix(&format!("{layer}: line ")).unwrap();
                rest.split(':').next().unwrap().parse().unwrap()
            })
            .collect();
        told.sort_unstable();
        assert_eq!(told, at, "{layer}: {said:#?}");
        for piece in &pieces {
            for m in shown.iter().chain(said.iter()) {
                assert!(!m.contains(piece), "{layer}: {piece:?} in {m:?}");
            }
        }
    }
}

/// What `industry secrets list` of the shared layer, or of a factory's,
/// with `text` shows on standard output and says on standard error.
fn listed_in(factory: Option<&str>, text: &str) -> (Vec<String>, Vec<String>) {
    let r = Fake {
        stored: RefCell::new(text.to_owned()),
        ..Fake::default()
    };
    let (mut shown, mut said) = (Vec::new(), Vec::new());
    list(
        &r,
        &host(),
        factory,
        &mut |n: &str| shown.push(n.to_owned()),
        &mut |m: &str| said.push(m.to_owned()),
    )
    .unwrap();
    (shown, said)
}

/// The line number each message of the list tells, in order.
fn told_lines(layer: &str, said: &[String]) -> Vec<usize> {
    said.iter()
        .map(|m| {
            let rest = m.strip_prefix("note: ").unwrap_or(m);
            let rest = rest.strip_prefix(&format!("{layer}: line ")).unwrap();
            rest.split(':').next().unwrap().parse().unwrap()
        })
        .collect()
}

/// A key glued to a comment with no blank before its `#` reads as a name
/// with `=#...` for its value. Its `==` says it is a value with no name: the
/// list tells it by its number and shows no piece of it. With a blank in the
/// comment, or after the `#`, the grammar refuses the line, which is told by
/// its number as well.
#[test]
fn a_key_glued_to_a_comment_is_told_by_its_number_alone() {
    let keys = ["aGVsbG8gd29ybGQ", "c2VjcmV0LXZhbHVl", "Zm9vYmFy"];
    let text = "GH_TOKEN=x\naGVsbG8gd29ybGQ==#pasted\npager=less\n\
                c2VjcmV0LXZhbHVl==#x y\nMY_TOKEN=\nZm9vYmFy==# pasted\nLAST_ONE=1\n";
    let pieces: Vec<&str> = keys
        .iter()
        .flat_map(|k| (0..=k.len() - 8).map(move |i| &k[i..i + 8]))
        .collect();
    for (factory, layer) in [(None, "industry.env"), (Some("acme-web"), "acme-web.env")] {
        let (shown, said) = listed_in(factory, text);
        assert_eq!(
            shown,
            ["GH_TOKEN", "pager", "MY_TOKEN", "LAST_ONE"],
            "{layer}"
        );
        let mut told = told_lines(layer, &said);
        told.sort_unstable();
        assert_eq!(told, [2, 4, 6], "{layer}: {said:#?}");
        let notes: Vec<_> = said.iter().filter(|m| m.starts_with("note: ")).collect();
        assert_eq!(notes.len(), 1, "{layer}: {said:#?}");
        assert!(notes[0].starts_with(&format!("note: {layer}: line 2: ")));
        for piece in &pieces {
            for m in shown.iter().chain(said.iter()) {
                assert!(!m.contains(piece), "{layer}: {piece:?} in {m:?}");
            }
        }
    }
}

/// A key glued to a comment with one `=` before its `#` reads as a name with
/// `#...` for its value, as one with `==` does. A value that begins with `#`
/// says it may be a value with no name: the list tells it by its number and
/// shows no piece of it. A name written as programs name variables is still
/// listed; a lower-case name with such a value, as `pager=#less`, is noted.
#[test]
fn a_value_that_begins_with_a_comment_mark_is_a_doubt() {
    let text = "GH_TOKEN=x\nZm9vYmFy=#x\nMY_VAR=#x\nZm9vYmFy=#\nNO_PROXY=#x\n\
                aGVsbG8==#pasted\npager=#less\nLAST_ONE=1\n";
    let problems = settings::envfile::problems(text);
    assert!(problems.is_empty(), "every line reads: {problems:?}");
    let keys = ["Zm9vYmFy=", "aGVsbG8=="];
    let pieces: Vec<&str> = keys
        .iter()
        .flat_map(|k| (0..=k.len() - 8).map(move |i| &k[i..i + 8]))
        .collect();
    for (factory, layer) in [(None, "industry.env"), (Some("acme-web"), "acme-web.env")] {
        let (shown, said) = listed_in(factory, text);
        assert_eq!(
            shown,
            ["GH_TOKEN", "MY_VAR", "NO_PROXY", "LAST_ONE"],
            "{layer}"
        );
        assert_eq!(told_lines(layer, &said), [2, 4, 6, 7], "{layer}: {said:#?}");
        for m in &said {
            let words = "has nothing after its name's = but more = or what begins with = or #, \
                         and may be a value with no name. It stays in use";
            assert!(m.starts_with("note: "), "{layer}: {said:#?}");
            assert!(m.contains(words), "{layer}: {m:?}");
            assert!(!m.contains("pager") && !m.contains("less"), "{m:?}");
        }
        for piece in &pieces {
            for m in shown.iter().chain(said.iter()) {
                assert!(!m.contains(piece), "{layer}: {piece:?} in {m:?}");
            }
        }
    }
}

/// An empty value under a name in upper case with no `_` may be a key: only
/// a name with a `_` is written as programs name their variables.
#[test]
fn an_upper_case_name_with_no_underscore_and_an_empty_value_is_a_doubt() {
    let (shown, said) = listed_in(Some("acme-web"), "A_B=1\nABCDEF=\nAB_CD=\nC=2\n");
    assert_eq!(shown, ["A_B", "AB_CD", "C"]);
    assert_eq!(said.len(), 1, "{said:#?}");
    assert!(
        said[0].starts_with("note: acme-web.env: line 2: "),
        "{said:#?}"
    );
    assert!(!said[0].contains("ABCDEF"), "{said:#?}");
}

/// A refused line that would be a value with no name if it read is told
/// once, as refused, and is no note as well.
#[test]
fn a_refused_line_is_told_once_and_is_no_doubt() {
    let text = "A_B=1\nc2VjcmV0XZhbHVl==\r\nc2VjcmV0LXZhbHVl==#x y\nZm9vYmFy==# pasted\nC=2\n";
    assert!(doubts("acme-web.env", "acme-web.env", text).is_empty());
    let (shown, said) = listed_in(Some("acme-web"), text);
    assert_eq!(shown, ["A_B", "C"]);
    assert_eq!(told_lines("acme-web.env", &said), [2, 3, 4], "{said:#?}");
    for m in &said {
        assert!(!m.starts_with("note: "), "{said:#?}");
    }
}

#[test]
fn a_factory_layer_must_be_a_project_name() {
    let r = Fake::default();
    let e = set(
        &r,
        &host(),
        Some("../etc/x"),
        "GH_TOKEN",
        SECRET,
        &mut |_| {},
    )
    .unwrap_err();
    assert!(e.contains("not a project"), "{e}");
    assert!(r.argv.borrow().is_empty(), "nothing ran");
}

fn developers() -> std::collections::BTreeMap<String, settings::Developer> {
    let of = |name: &str, pool: &str| {
        let person = settings::Developer {
            name: name.to_owned(),
            project: "acme-web".to_owned(),
            pool: pool.to_owned(),
        };
        (name.to_owned(), person)
    };
    std::collections::BTreeMap::from([of("alice", "main"), of("bob", "lan")])
}

/// What `industry developer key <name>` prints: standard output, and the
/// lines beside it.
fn key_of(
    r: &Fake,
    name: &str,
    suffix: Result<Option<&str>, &str>,
) -> (Result<(), String>, String, Vec<String>) {
    let (mut out, mut said) = (Vec::new(), Vec::new());
    let done = industry_host::creds::developer_key(
        r,
        &host(),
        &developers(),
        name,
        suffix,
        &mut out,
        &mut |line| said.push(line.to_owned()),
    );
    (done, String::from_utf8(out).unwrap(), said)
}

#[test]
fn a_developer_key_is_made_stored_and_given_back_never_on_a_command_line() {
    let r = Fake::default();
    let (done, out, said) = key_of(&r, "alice", Ok(Some("tehas")));
    done.unwrap();
    let key = out.strip_suffix('\n').unwrap();
    assert!(key.len() >= settings::GATEWAY_KEY_MIN, "{key}");
    assert!(!key.contains(char::is_whitespace), "the key alone: {out:?}");
    assert_eq!(
        settings::envfile::value_of(&r.stored.borrow(), "INDUSTRY_GATEWAY_KEY_DEV_ALICE")
            .as_deref(),
        Some(key)
    );
    assert!(r.argv.borrow().iter().all(|a| !a.contains(key)));
    assert!(said.iter().all(|line| !line.contains(key)), "{said:#?}");
    assert!(
        r.argv
            .borrow()
            .iter()
            .any(|a| a == "systemctl try-restart industry-gateway.service"),
        "{:?}",
        r.argv.borrow()
    );
    let (_, again, _) = key_of(&r, "alice", Ok(Some("tehas")));
    assert_ne!(again, out, "a new key replaces the old one");
}

/// The lines after the key: the address of the person's pool, and how to
/// list its models.
#[test]
fn a_developer_key_comes_with_the_address_it_is_for() {
    let of = |name, suffix, n: usize| {
        let (done, out, said) = key_of(&Fake::default(), name, suffix);
        done.unwrap();
        assert_eq!(out.lines().count(), 1, "{out:?}");
        said[said.len() - n..].join("\n")
    };
    let last = |suffix, n| of("alice", suffix, n);
    let spec = include_str!("../../../../docs/specs/2026-11-02-developer-callers.md");
    let named = last(Ok(Some("tehas")), 3);
    assert_eq!(
        named,
        "base address for the pool main: http://gateway.tehas/main/v1\n\
         to list its models, run the next line by itself in bash or zsh. It waits and shows \
         nothing: paste the key then, and press Enter\n\
         (read -rs KEY && printf 'Authorization: Bearer %s' \"$KEY\" | \
         curl -sS -H @- http://gateway.tehas/main/v1/models)"
    );
    // The pool is the person's own.
    let lan = of("bob", Ok(Some("tehas")), 3);
    assert_eq!(lan, named.replace("main", "lan"));
    let lan = of("bob", Ok(None), 1);
    assert!(lan.starts_with("the key is for the pool lan. "), "{lan}");
    let unnamed = last(Ok(None), 1);
    assert_eq!(
        unnamed,
        "the key is for the pool main. The gateway has no name on the network, so there is no \
         address for it. To give it one, set `names` in /etc/industry/init.toml, or in the \
         file of --preseed, and run sudo industry init"
    );
    for line in named.lines().chain(unnamed.lines()) {
        let whole = line.starts_with(industry_host::creds::TO_COPY);
        let shown = format!("\n{}{line}\n", if whole { "" } else { "industry: " });
        assert!(spec.contains(&shown), "{shown}");
    }
    assert_eq!(
        last(Err("line 1: no"), 1),
        "the key is for the pool main. Its address is not known, as init's answers do not \
         read: line 1: no"
    );
}

/// What is said of a key that is stored and that nobody saw.
const UNSEEN: &str = ". A new key for alice was made, is stored and was not shown; running this \
                      again makes another";

/// A gateway that does not restart leaves the new key stored: nothing is on
/// standard output, and the error says that nobody saw the key.
#[test]
fn a_gateway_that_does_not_restart_leaves_a_key_nobody_saw() {
    let r = Fake::default();
    r.restarts.borrow_mut().push_back((1, "Job failed"));
    let (done, out, said) = key_of(&r, "alice", Ok(Some("tehas")));
    let e = done.unwrap_err();
    let why = "industry-gateway.service did not restart: ";
    assert!(e.starts_with(why) && e.ends_with(UNSEEN), "{e}");
    assert!(out.is_empty(), "{out:?}");
    let stored = r.stored.borrow();
    let key = settings::envfile::value_of(&stored, "INDUSTRY_GATEWAY_KEY_DEV_ALICE").unwrap();
    assert!(!e.contains(&*key) && said.iter().all(|l| !l.contains(&*key)));
    // One that was not stored is not said to be.
    let r = Fake {
        encrypt: 1,
        ..Fake::default()
    };
    let e = key_of(&r, "alice", Ok(None)).0.unwrap_err();
    assert!(!e.contains("A new key"), "{e}");
}

/// A key that could not be printed is said, with no address beside it.
#[test]
fn a_developer_key_that_is_not_printed_is_said() {
    struct Shut;
    impl io::Write for Shut {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut said = Vec::new();
    let e = industry_host::creds::developer_key(
        &Fake::default(),
        &host(),
        &developers(),
        "alice",
        Ok(Some("tehas")),
        &mut Shut,
        &mut |line| said.push(line.to_owned()),
    )
    .unwrap_err();
    assert!(e.starts_with("the key could not be printed: "), "{e}");
    assert!(e.ends_with(UNSEEN), "{e}");
    assert!(
        !said.iter().any(|l| l.contains("gateway.tehas")),
        "{said:?}"
    );
}

#[test]
fn a_key_for_someone_the_settings_do_not_name_is_not_made() {
    let r = Fake::default();
    let (done, out, said) = key_of(&r, "eve", Ok(Some("tehas")));
    let e = done.unwrap_err();
    assert!(e.contains("not a developer"), "{e}");
    assert!(out.is_empty() && said.is_empty(), "{out:?} {said:?}");
    assert!(r.argv.borrow().is_empty(), "nothing touched");
}

const KEPT: &str = "/nonexistent-host/etc/credstore.encrypted/industry.env.previous";

/// Whether anything was written or restarted.
fn touched(r: &Fake) -> bool {
    r.argv
        .borrow()
        .iter()
        .any(|a| a.contains("encrypt ") || a.contains("try-restart") || a.starts_with("cp "))
}

/// A probe that cannot run, or `test` failing other than "absent", stops
/// the command: the layer is not rewritten from an empty base.
#[test]
fn a_probe_that_fails_stops_set_and_unset_before_anything_is_touched() {
    for probe in [None, Some(2), Some(127)] {
        let r = Fake {
            probe: Some(probe),
            ..Fake::default()
        };
        *r.stored.borrow_mut() = "INDUSTRY_MODEL_TOKEN_MAIN=m\nA=1\n".to_owned();
        let e = set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap_err();
        assert!(
            e.contains("cannot read industry.env") && e.contains("cannot tell whether"),
            "{probe:?}: {e}"
        );
        let e = unset(&r, &host(), None, &["A"], &mut |_| {}).unwrap_err();
        assert!(e.contains("cannot read industry.env"), "{probe:?}: {e}");
        assert!(!touched(&r), "{probe:?}: {:?}", r.argv.borrow());
        assert_eq!(*r.stored.borrow(), "INDUSTRY_MODEL_TOKEN_MAIN=m\nA=1\n");
        let e = industry_host::creds::read(&r, &host(), "industry.env").unwrap_err();
        assert!(e.contains("industry.env"), "{e}");
    }
    let r = Fake {
        probe: Some(None),
        ..Fake::default()
    };
    let e = set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap_err();
    assert!(e.contains("timed out"), "the cause is named: {e}");
    let r = Fake {
        probe: Some(Some(2)),
        ..Fake::default()
    };
    let e = set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap_err();
    assert!(e.contains("exit 2"), "the cause is named: {e}");
}

/// `test` exiting 1 is a layer that is not there yet: it reads empty, and
/// set makes it, with nothing to keep.
#[test]
fn a_layer_that_is_not_there_reads_empty_and_set_makes_it() {
    let r = Fake {
        probe: Some(Some(1)),
        ..Fake::default()
    };
    assert_eq!(
        industry_host::creds::read(&r, &host(), "acme-web.env").unwrap(),
        ""
    );
    assert!(
        !r.argv.borrow().iter().any(|a| a.contains("decrypt")),
        "{:?}",
        r.argv.borrow()
    );
    let mut said = Vec::new();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    assert_eq!(*r.stored.borrow(), format!("GH_TOKEN={SECRET}\n"));
    assert!(
        !r.argv.borrow().iter().any(|a| a.starts_with("cp ")),
        "{:?}",
        r.argv.borrow()
    );
    assert!(!said.iter().any(|l| l.contains("previous")), "{said:?}");
}

#[test]
fn an_existing_layer_is_kept_before_it_is_replaced() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let mut said = Vec::new();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    let argv = r.argv.borrow();
    let cp = argv
        .iter()
        .position(|a| {
            *a == format!("cp -p -- /nonexistent-host/etc/credstore.encrypted/industry.env {KEPT}")
        })
        .unwrap_or_else(|| panic!("{argv:?}"));
    let encrypt = argv
        .iter()
        .position(|a| a.starts_with("systemd-creds encrypt"))
        .unwrap();
    assert!(cp < encrypt, "{argv:?}");
    assert!(
        said.contains(&format!("the previous industry.env is kept at {KEPT}")),
        "{said:?}"
    );
}

#[test]
fn a_copy_that_fails_stops_before_the_write() {
    let r = Fake {
        cp: 1,
        ..Fake::default()
    };
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    let e = set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap_err();
    assert!(
        e.contains("cannot keep the previous industry.env") && e.contains("No space left"),
        "{e}"
    );
    let e = unset(&r, &host(), None, &["A"], &mut |_| {}).unwrap_err();
    assert!(e.contains("cannot keep the previous"), "{e}");
    let argv = r.argv.borrow();
    assert!(
        !argv
            .iter()
            .any(|a| a.contains("encrypt ") || a.contains("try-restart")),
        "{argv:?}"
    );
    assert_eq!(*r.stored.borrow(), "A=1\nB=2\n");
}

#[test]
fn a_write_or_restart_that_fails_after_the_copy_names_it() {
    let r = Fake {
        encrypt: 1,
        ..Fake::default()
    };
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let e = set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap_err();
    assert!(
        e.starts_with("cannot encrypt industry.env") && e.ends_with(KEPT),
        "{e}"
    );
    assert!(
        !r.argv.borrow().iter().any(|a| a.contains("try-restart")),
        "{:?}",
        r.argv.borrow()
    );

    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    r.restarts
        .borrow_mut()
        .push_back((1, "Job for industry-gateway.service failed: exit-code"));
    let e = unset(&r, &host(), None, &["A"], &mut |_| {}).unwrap_err();
    assert!(e.contains("did not restart") && e.ends_with(KEPT), "{e}");
}

#[test]
fn an_unset_whose_write_fails_after_the_copy_names_it_and_restarts_nothing() {
    let r = Fake {
        encrypt: 1,
        ..Fake::default()
    };
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    let e = unset(&r, &host(), None, &["A"], &mut |_| {}).unwrap_err();
    assert!(
        e.starts_with("cannot encrypt industry.env") && e.ends_with(KEPT),
        "{e}"
    );
    assert!(
        !r.argv.borrow().iter().any(|a| a.contains("try-restart")),
        "{:?}",
        r.argv.borrow()
    );
}

#[test]
fn the_kept_copy_says_how_to_read_it_and_put_it_back() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let mut said = Vec::new();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |l| {
        said.push(l.to_owned())
    })
    .unwrap();
    assert!(
        said.iter().any(|l| l.contains(&format!(
            "systemd-creds decrypt --name=industry.env {KEPT} -"
        )) && l.contains(&format!(
            "mv {KEPT} /nonexistent-host/etc/credstore.encrypted/industry.env"
        )) && l.contains("industry-gateway.service and industry-loop.service")),
        "{said:?}"
    );
}

#[test]
fn an_unset_says_the_kept_copy_still_holds_the_removed_names() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\nB=2\n".to_owned();
    let mut said = Vec::new();
    unset(&r, &host(), None, &["A"], &mut |l| said.push(l.to_owned())).unwrap();
    assert_eq!(
        said.last().unwrap(),
        &format!(
            "{KEPT} still holds the removed names; delete it with rm {KEPT} once the units run"
        )
    );
}

/// `write`, which the GitHub App setup and `industry init` call after they
/// read and change a layer, keeps the previous layer first as `set` does
/// (#1462).
#[test]
fn a_direct_write_keeps_the_previous_layer_first() {
    let r = Fake::default();
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let mut said = Vec::new();
    industry_host::creds::write(&r, &host(), "industry.env", "A=2\n", &mut |m| {
        said.push(m.to_owned())
    })
    .unwrap();
    let argv = r.argv.borrow();
    let cp = argv
        .iter()
        .position(|a| {
            *a == format!("cp -p -- /nonexistent-host/etc/credstore.encrypted/industry.env {KEPT}")
        })
        .unwrap_or_else(|| panic!("{argv:?}"));
    let encrypt = argv
        .iter()
        .position(|a| a.starts_with("systemd-creds encrypt"))
        .unwrap();
    assert!(cp < encrypt, "{argv:?}");
    assert_eq!(*r.stored.borrow(), "A=2\n");
    // Where the copy is and how to put it back reach the caller's output.
    assert!(
        said.contains(&format!("the previous industry.env is kept at {KEPT}")),
        "{said:?}"
    );
    assert!(
        said.iter().any(
            |m| m.starts_with("to read it: systemd-creds decrypt --name=industry.env")
                && m.contains(&format!("mv {KEPT} "))
        ),
        "{said:?}"
    );
}

#[test]
fn a_direct_write_of_a_new_layer_keeps_nothing() {
    let r = Fake {
        probe: Some(Some(1)),
        ..Fake::default()
    };
    industry_host::creds::write(&r, &host(), "industry.env", "A=1\n", &mut |_| {}).unwrap();
    assert!(
        !r.argv.borrow().iter().any(|a| a.starts_with("cp ")),
        "{:?}",
        r.argv.borrow()
    );
    assert_eq!(*r.stored.borrow(), "A=1\n");
}

#[test]
fn a_direct_write_stops_when_the_copy_or_the_probe_fails() {
    let r = Fake {
        cp: 1,
        ..Fake::default()
    };
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let e =
        industry_host::creds::write(&r, &host(), "industry.env", "A=2\n", &mut |_| {}).unwrap_err();
    assert!(
        e.contains("cannot keep the previous industry.env") && e.contains("No space left"),
        "{e}"
    );
    assert!(
        !r.argv.borrow().iter().any(|a| a.contains("encrypt ")),
        "{:?}",
        r.argv.borrow()
    );
    for probe in [None, Some(2)] {
        let r = Fake {
            probe: Some(probe),
            ..Fake::default()
        };
        *r.stored.borrow_mut() = "A=1\n".to_owned();
        let e = industry_host::creds::write(&r, &host(), "industry.env", "A=2\n", &mut |_| {})
            .unwrap_err();
        assert!(e.contains("cannot tell whether"), "{probe:?}: {e}");
        assert!(
            !r.argv
                .borrow()
                .iter()
                .any(|a| a.starts_with("cp ") || a.contains("encrypt ")),
            "{probe:?}: {:?}",
            r.argv.borrow()
        );
        assert_eq!(*r.stored.borrow(), "A=1\n");
    }
}

#[test]
fn a_direct_write_that_fails_after_the_copy_names_it() {
    let r = Fake {
        encrypt: 1,
        ..Fake::default()
    };
    *r.stored.borrow_mut() = "A=1\n".to_owned();
    let e =
        industry_host::creds::write(&r, &host(), "industry.env", "A=2\n", &mut |_| {}).unwrap_err();
    assert!(
        e.starts_with("cannot encrypt industry.env") && e.ends_with(KEPT),
        "{e}"
    );
}

/// What systemctl says when a unit has no unit file, as on a host where
/// `industry init` has not run yet.
const NOT_FOUND: &str = "Failed to try-restart industry-gateway.service: Unit \
     industry-gateway.service not found.";

const READERS: [&str; 2] = ["industry-gateway.service", "industry-loop.service"];

/// Before the first `industry init` no unit reads the shared layer yet: a
/// set keeps the value, passes over each reader that is not there, as
/// `init` starts them with the layer as it stands, and ends well
/// (tehas-app/tehas-industry#3111).
#[test]
fn a_set_before_the_first_init_passes_over_the_units_that_are_not_there() {
    let r = Fake {
        probe: Some(Some(1)),
        missing_units: READERS.to_vec(),
        ..Fake::default()
    };
    r.restarts
        .borrow_mut()
        .extend([(5, NOT_FOUND), (5, NOT_FOUND)]);
    let mut said = Vec::new();
    set(
        &r,
        &host(),
        None,
        "INDUSTRY_ADAPTER_APP_KEY",
        SECRET,
        &mut |l| said.push(l.to_owned()),
    )
    .unwrap();
    assert_eq!(names(&r.stored.borrow()), ["INDUSTRY_ADAPTER_APP_KEY"]);
    assert!(
        said.contains(&"INDUSTRY_ADAPTER_APP_KEY set in industry.env".to_owned()),
        "{said:?}"
    );
    for unit in READERS {
        assert!(
            said.contains(&format!(
                "{unit} is not installed yet: sudo industry init starts it with the secrets as they are"
            )),
            "{unit}: {said:?}"
        );
        assert!(!said.contains(&format!("{unit} restarted")), "{said:?}");
    }
    assert!(!said.iter().any(|l| l.contains(SECRET)), "{said:?}");
}

/// A reader that is there and does not come up again is still the
/// command's error, as before: only a unit systemd has no file of is
/// passed over (tehas-app/tehas-industry#3111).
#[test]
fn a_set_whose_reader_is_there_and_does_not_restart_is_an_error() {
    let r = Fake::default();
    r.restarts
        .borrow_mut()
        .push_back((1, "Job for industry-gateway.service failed: exit-code"));
    let e = set(&r, &host(), None, "GH_X", SECRET, &mut |_| {}).unwrap_err();
    assert!(
        e.starts_with("industry-gateway.service did not restart: exit 1"),
        "{e}"
    );
    let argv = r.argv.borrow();
    assert!(
        argv.contains(
            &"systemctl show --property=LoadState --value industry-gateway.service".to_owned()
        ),
        "{argv:?}"
    );
    // The error stops the command at the first unit, as before.
    assert!(
        !argv.contains(&"systemctl try-restart industry-loop.service".to_owned()),
        "{argv:?}"
    );
}

fn workshop() -> Target {
    Target::Service(Service::Workshop)
}

fn at(path: &str) -> GuestPath {
    GuestPath::new(path).unwrap()
}

/// The paths in the workshop's container, named whole so a drift stops
/// here: the sign-in's folder and the record of what a run applied.
const KEYS: &str = "/var/lib/industry-workshop-keys";
const APPLIED: &str = "/var/lib/industry-workshop.applied";

/// Whether the workshop's service was restarted in its container.
fn workshop_restarted(r: &Fake) -> bool {
    r.port.calls().iter().any(|c| {
        matches!(c, Call::Exec(t, run, _)
            if *t == workshop()
                && run.cmd.program() == "systemctl"
                && run.cmd.args() == ["try-restart", "industry-workshop.service"])
    })
}

/// After an unset of the app's key or of its client ID, under either
/// spelling and from either layer the workshop reads, no copy of it is
/// left in the workshop's container, running or stopped, and the record
/// of what the workshop applied goes too, so the next `workshop create`
/// writes what the secrets hold then. A running workshop read its sign-in
/// when it started, so it is restarted; a stopped one reads the folder as
/// it is now when it starts (tehas-app/tehas-industry#3162).
#[test]
fn an_unset_takes_the_workshops_copy_of_its_sign_in_away() {
    let sign_in = [
        ("INDUSTRY_ADAPTER_APP_KEY", "INDUSTRY_ADAPTER_CLIENT_ID"),
        ("INDUSTRY_GITHUB_APP_KEY", "INDUSTRY_GITHUB_CLIENT_ID"),
        ("INDUSTRY_ADAPTER_CLIENT_ID", "INDUSTRY_ADAPTER_APP_KEY"),
        ("INDUSTRY_GITHUB_CLIENT_ID", "INDUSTRY_GITHUB_APP_KEY"),
    ];
    for (name, other) in sign_in {
        for presence in [Presence::Running, Presence::Stopped] {
            for factory in [None, Some("millwright")] {
                let case = format!("{name} {presence:?} {factory:?}");
                let r = Fake::default();
                *r.stored.borrow_mut() = format!("{name}=made-up-value\n{other}=made-up-too\n");
                r.port.machine(&workshop(), presence);
                let copy = at(&format!("{KEYS}/{name}"));
                let half = at(&format!("{KEYS}/.{name}.new"));
                let kept = at(&format!("{KEYS}/{other}"));
                for f in [&copy, &half, &kept] {
                    r.port.file(&workshop(), f, b"made-up-value\n");
                }
                r.port.file(&workshop(), &at(APPLIED), b"0123abcd\n");
                let mut said = Vec::new();
                unset(&r, &host(), factory, &[name], &mut |l| {
                    said.push(l.to_owned())
                })
                .unwrap_or_else(|e| panic!("{case}: {e}"));
                let files = r.port.files(&workshop());
                assert!(!files.contains_key(&copy), "{case}: {files:?}");
                assert!(!files.contains_key(&half), "{case}: {files:?}");
                assert!(!files.contains_key(&at(APPLIED)), "{case}: {files:?}");
                // The other half of the sign-in is not this unset's.
                assert!(files.contains_key(&kept), "{case}: {files:?}");
                assert_eq!(
                    workshop_restarted(&r),
                    presence == Presence::Running,
                    "{case}: {:?}",
                    r.port.calls()
                );
                assert!(
                    said.contains(&format!("{name} taken out of the workshop's container")),
                    "{case}: {said:?}"
                );
                assert!(
                    !said.iter().any(|l| l.contains("made-up")),
                    "{case}: {said:?}"
                );
            }
        }
    }
}

/// A name that is no sign-in of the workshop's, a layer the workshop does
/// not read, and a host with no workshop leave the machines alone, but for
/// the one question whether the container is there.
#[test]
fn an_unset_asks_the_workshop_only_for_its_sign_in() {
    let r = Fake::default();
    r.port.machine(&workshop(), Presence::Running);
    *r.stored.borrow_mut() = "GH_CYCLE_TOKEN=made-up\nB=2\n".to_owned();
    unset(&r, &host(), None, &["GH_CYCLE_TOKEN"], &mut |_| {}).unwrap();
    assert_eq!(r.port.calls(), []);

    let r = Fake::default();
    r.port.machine(&workshop(), Presence::Running);
    *r.stored.borrow_mut() = "INDUSTRY_ADAPTER_APP_KEY=made-up\nB=2\n".to_owned();
    unset(
        &r,
        &host(),
        Some("acme-web"),
        &["INDUSTRY_ADAPTER_APP_KEY"],
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(r.port.calls(), []);

    let r = Fake::default();
    *r.stored.borrow_mut() = "INDUSTRY_ADAPTER_APP_KEY=made-up\nB=2\n".to_owned();
    unset(
        &r,
        &host(),
        None,
        &["INDUSTRY_ADAPTER_APP_KEY"],
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(r.port.calls(), [Call::State(workshop())]);
}

/// A copy that cannot be taken away is the command's error, which says
/// that the workshop may still hold it, and nothing of its value.
#[test]
fn a_copy_that_cannot_be_taken_away_is_an_error() {
    let r = Fake::default();
    r.port.machine(&workshop(), Presence::Stopped);
    r.port.fail(
        Op::Remove,
        Times::Always,
        Fault::Unreachable(Said::new("cannot reach the machine host")),
    );
    *r.stored.borrow_mut() = "INDUSTRY_ADAPTER_CLIENT_ID=made-up\n".to_owned();
    let e = unset(
        &r,
        &host(),
        None,
        &["INDUSTRY_ADAPTER_CLIENT_ID"],
        &mut |_| {},
    )
    .unwrap_err();
    assert!(
        e.contains(
            "the workshop's container may still hold its copy of INDUSTRY_ADAPTER_CLIENT_ID"
        ) && e.contains("cannot reach the machine host")
            && !e.contains("made-up"),
        "{e}"
    );
    // The layer is written all the same: the name is out of it.
    assert_eq!(*r.stored.borrow(), "");
}
