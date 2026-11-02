//! `industry secrets`: a layer is decrypted, changed and encrypted again,
//! the value only ever on standard input.

use std::cell::RefCell;
use std::io;
use std::path::Path;

use industry::backend::Output;
use industry::create::Runner;
use industry::host::creds::{layer, names, set, set_value};
use industry::host::layout::Layout;

#[derive(Default)]
struct Fake {
    /// What `systemd-creds decrypt` prints.
    stored: RefCell<String>,
    argv: RefCell<Vec<String>>,
    stdin: RefCell<Vec<String>>,
}

impl Runner for Fake {
    fn ask(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.argv
            .borrow_mut()
            .push(format!("{program} {}", args.join(" ")));
        let stdout = if args.first().map(String::as_str) == Some("decrypt") {
            self.stored.borrow().clone().into_bytes()
        } else {
            Vec::new()
        };
        Ok(Output {
            status: Some(0),
            stdout,
            stderr: String::new(),
        })
    }

    fn run(&self, program: &str, args: &[String]) -> io::Result<Output> {
        self.ask(program, args)
    }

    fn input(&self, program: &str, args: &[String], stdin: &[u8]) -> io::Result<Output> {
        let text = String::from_utf8_lossy(stdin).into_owned();
        self.stdin.borrow_mut().push(text.clone());
        if args.first().map(String::as_str) == Some("encrypt") {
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
fn set_restarts_the_gateway_for_the_shared_layer() {
    let r = Fake::default();
    set(&r, &host(), None, "GH_TOKEN", SECRET, &mut |_| {}).unwrap();
    assert!(
        r.argv
            .borrow()
            .iter()
            .any(|a| a == "systemctl try-restart industry-gateway.service")
    );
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
fn names_lists_names_only() {
    assert_eq!(names("A=secret\n# B=no\nexport C='x y'\n"), ["A", "C"]);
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
    std::collections::BTreeMap::from([(
        "alice".to_owned(),
        settings::Developer {
            name: "alice".to_owned(),
            project: "acme-web".to_owned(),
            pool: "main".to_owned(),
        },
    )])
}

#[test]
fn a_developer_key_is_made_stored_and_given_back_never_on_a_command_line() {
    let r = Fake::default();
    let key =
        industry::host::creds::developer_key(&r, &host(), &developers(), "alice", &mut |_| {})
            .unwrap();
    assert!(key.len() >= settings::GATEWAY_KEY_MIN, "{key}");
    assert_eq!(
        settings::envfile::value_of(&r.stored.borrow(), "INDUSTRY_GATEWAY_KEY_DEV_ALICE")
            .as_deref(),
        Some(key.as_str())
    );
    assert!(r.argv.borrow().iter().all(|a| !a.contains(&key)));
    assert!(
        r.argv
            .borrow()
            .iter()
            .any(|a| a == "systemctl try-restart industry-gateway.service"),
        "{:?}",
        r.argv.borrow()
    );
    let again =
        industry::host::creds::developer_key(&r, &host(), &developers(), "alice", &mut |_| {})
            .unwrap();
    assert_ne!(again, key, "a new key replaces the old one");
}

#[test]
fn a_key_for_someone_the_settings_do_not_name_is_not_made() {
    let r = Fake::default();
    let e = industry::host::creds::developer_key(&r, &host(), &developers(), "eve", &mut |_| {})
        .unwrap_err();
    assert!(e.contains("not a developer"), "{e}");
    assert!(r.argv.borrow().is_empty(), "nothing touched");
}
